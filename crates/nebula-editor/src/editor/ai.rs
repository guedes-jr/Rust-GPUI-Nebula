//! O lado do editor dos pedidos de IA (quem conversa com a IA é o app), e as
//! mudanças que vêm de fora: outro dispositivo ou uma versão antiga.

use std::ops::Range;

use nebula_model::{DocResult, Merged, Span, markdown::parse_markdown};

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
