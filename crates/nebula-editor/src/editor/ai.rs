//! O lado do editor dos pedidos de IA (quem conversa com a IA é o app), e as
//! mudanças que vêm de fora: outro dispositivo ou uma versão antiga.

use std::ops::Range;

use nebula_model::{
    DocResult, MAX_INDENT, Merged, Span,
    markdown::{ParsedBlock, parse_markdown},
};

use super::*;

/// Sobre o que é um pedido de IA, e onde a resposta entra.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AiTarget {
    pub block: BlockId,
    /// O trecho em Markdown; vazio para escrever do zero.
    pub text: String,
    /// O trecho selecionado, com o texto dele para conferir se continua lá.
    selection: Option<(Range<usize>, String)>,
    /// O pedido é sobre um bloco de código inteiro.
    pub code: bool,
}

/// Onde pôr a resposta.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AiPlacement {
    /// No lugar do trecho.
    Replace,
    /// Em blocos novos, depois do bloco.
    Below,
}

/// Uma mudança pedida pela IA no chat, em blocos.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BlockEdit {
    /// Põe Markdown depois do bloco e dos filhos dele, ou, com `inside`, como
    /// primeiro filho dele.
    After {
        block: BlockId,
        inside: bool,
        text: String,
    },
    Start(String),
    End(String),
    /// Troca os blocos por Markdown.
    Replace {
        blocks: Vec<BlockId>,
        text: String,
    },
    Delete(Vec<BlockId>),
}

impl AiTarget {
    /// Para escrever em `block`, sem nenhum trecho.
    pub fn insert_at(block: BlockId) -> Self {
        Self::about(block, String::new())
    }

    /// Sobre `text` (como a página toda), com a resposta depois de `block`.
    pub fn about(block: BlockId, text: String) -> Self {
        Self {
            block,
            text,
            selection: None,
            code: false,
        }
    }

    /// Dá para trocar o trecho pela resposta.
    pub fn can_replace(&self) -> bool {
        self.selection.is_some()
    }
}

/// O conteúdo de um bloco de código numa resposta em Markdown.
fn code_in(answer: &str) -> String {
    parse_markdown(answer)
        .into_iter()
        .find(|block| block.kind == BlockKind::Code)
        .map_or_else(|| answer.to_string(), |block| block.text)
}

impl PageEditor {
    pub(super) fn ask_ai_about_selection(&mut self, cx: &mut Context<Self>) {
        let Some((id, range)) = self.selection.clone() else {
            return;
        };
        let Some(block) = self.row(id).map(|row| &row.block) else {
            return;
        };
        let Some(plain) = block.text.get(range.clone()).map(str::to_string) else {
            return;
        };
        // Só o trecho, com a formatação e os links dele.
        let mut part = block.clone();
        part.kind = BlockKind::Paragraph;
        part.indent = 0;
        part.text = plain.clone();
        part.spans = block
            .spans
            .iter()
            .filter(|span| span.range.start < range.end && span.range.end > range.start)
            .map(|span| Span {
                range: span.range.start.max(range.start) - range.start
                    ..span.range.end.min(range.end) - range.start,
                marks: span.marks.clone(),
            })
            .collect();
        cx.emit(EditorEvent::AskAi(AiTarget {
            block: id,
            text: to_markdown(&[part]).trim().to_string(),
            selection: Some((range, plain)),
            code: false,
        }));
    }

    pub(super) fn ask_ai_about_code(&mut self, id: BlockId, cx: &mut Context<Self>) {
        let Some(block) = self.row(id).map(|row| &row.block) else {
            return;
        };
        let text = block.text.clone();
        cx.emit(EditorEvent::AskAi(AiTarget {
            block: id,
            text: to_markdown(std::slice::from_ref(block)).trim().to_string(),
            selection: Some((0..text.len(), text)),
            code: true,
        }));
    }

    /// Põe a resposta (em Markdown) na página, num passo só de desfazer.
    /// `false` se o trecho mudou ou sumiu enquanto a IA respondia.
    pub fn apply_ai(
        &mut self,
        target: &AiTarget,
        answer: &str,
        placement: AiPlacement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(index) = self.row_index(target.block) else {
            return false;
        };
        let block = self.rows[index].block.clone();
        let result = match (placement, &target.selection) {
            (AiPlacement::Replace, None) => return false,
            (AiPlacement::Replace, Some((range, plain))) => {
                if block.text.get(range.clone()) != Some(plain.as_str()) {
                    return false;
                }
                if target.code {
                    self.doc.checkpoint();
                    let result = self.doc.set_text(target.block, &code_in(answer));
                    self.doc.checkpoint();
                    result
                } else {
                    let parsed = parse_markdown(answer);
                    if parsed.is_empty() {
                        return false;
                    }
                    self.paste_blocks(&block, index, range.clone(), parsed)
                }
            }
            (AiPlacement::Below, _) => {
                let parsed = parse_markdown(answer);
                if parsed.is_empty() {
                    return false;
                }
                self.doc.checkpoint();
                // Um parágrafo vazio dá lugar à resposta.
                let empty = block.text.trim().is_empty() && block.kind == BlockKind::Paragraph;
                let result = self
                    .doc
                    .insert_parsed(index + usize::from(!empty), &parsed)
                    .and_then(|ids| {
                        self.doc.adopt_column(&ids, target.block)?;
                        if empty {
                            self.doc.delete(target.block)?;
                        }
                        Ok(())
                    });
                self.doc.checkpoint();
                result
            }
        };
        self.pending_focus = None;
        self.sync(window, cx);
        self.changed(cx);
        result.is_ok()
    }

    /// Faz uma mudança do chat, num passo só de desfazer. `Ok(false)` se um dos
    /// blocos não existe mais ou o texto está vazio.
    pub fn edit_blocks(
        &mut self,
        edit: &BlockEdit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> DocResult<bool> {
        let known = |id: &BlockId| self.row_index(*id).is_some();
        let (text, exists) = match edit {
            BlockEdit::After { block, text, .. } => (Some(text), known(block)),
            BlockEdit::Start(text) | BlockEdit::End(text) => (Some(text), true),
            BlockEdit::Replace { blocks, text } => {
                (Some(text), !blocks.is_empty() && blocks.iter().all(known))
            }
            BlockEdit::Delete(blocks) => (None, !blocks.is_empty() && blocks.iter().all(known)),
        };
        let parsed = text.map(|text| parse_markdown(text)).unwrap_or_default();
        if !exists || (text.is_some() && parsed.is_empty()) {
            return Ok(false);
        }
        self.doc.checkpoint();
        let result = self.write_blocks(edit, parsed);
        self.doc.checkpoint();
        self.pending_focus = None;
        self.sync(window, cx);
        self.changed(cx);
        result.map(|()| true)
    }

    fn write_blocks(&mut self, edit: &BlockEdit, mut parsed: Vec<ParsedBlock>) -> DocResult<()> {
        // O texto novo começa no nível do lugar onde entra.
        let mut set_indent = |base: u8| {
            let least = parsed.iter().map(|block| block.indent).min().unwrap_or(0);
            for block in &mut parsed {
                block.indent = (block.indent - least + base).min(MAX_INDENT);
            }
        };
        match edit {
            BlockEdit::After { block, inside, .. } => {
                let Some(range) = self.doc.subtree(*block) else {
                    return Ok(());
                };
                set_indent(self.rows[range.start].block.indent + u8::from(*inside));
                let at = if *inside { range.start + 1 } else { range.end };
                let ids = self.doc.insert_parsed(at, &parsed)?;
                self.doc.adopt_column(&ids, *block)
            }
            BlockEdit::Start(_) => self.doc.insert_parsed(0, &parsed).map(|_| ()),
            BlockEdit::End(_) => {
                // Um parágrafo vazio no fim dá lugar ao texto.
                let blank = self.rows.last().map(|row| &row.block).filter(|block| {
                    block.kind == BlockKind::Paragraph
                        && block.text.trim().is_empty()
                        && block.column.is_none()
                });
                let blank = blank.map(|block| block.id);
                self.doc.insert_parsed(self.rows.len(), &parsed)?;
                blank.map_or(Ok(()), |id| self.doc.delete(id))
            }
            BlockEdit::Replace { blocks, .. } => {
                let first = blocks[0];
                let index = self.row_index(first).unwrap_or(0);
                set_indent(self.rows[index].block.indent);
                let ids = self.doc.insert_parsed(index, &parsed)?;
                self.doc.adopt_column(&ids, first)?;
                blocks.iter().try_for_each(|id| self.doc.delete(*id))
            }
            BlockEdit::Delete(blocks) => blocks.iter().try_for_each(|id| self.doc.delete(*id)),
        }
    }

    /// Junta as edições de outro dispositivo; o cursor fica onde está.
    pub fn merge(
        &mut self,
        snapshot: &[u8],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> DocResult<Merged> {
        let merged = self.doc.merge(snapshot)?;
        if merged.changed {
            self.sync(window, cx);
        }
        Ok(merged)
    }

    /// Volta a página a uma versão do histórico (dá para desfazer).
    pub fn restore_version(
        &mut self,
        version: &[u8],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> DocResult<()> {
        self.doc.restore_version(version)?;
        self.sync(window, cx);
        self.changed(cx);
        Ok(())
    }
}
