//! Colar: texto de várias linhas vira blocos (lido como Markdown).

use super::*;

impl PageEditor {
    // Colar

    /// Colar texto de várias linhas cria blocos (lendo Markdown). Uma linha só
    /// fica para o campo de texto.
    pub(super) fn on_paste(&mut self, id: BlockId, window: &mut Window, cx: &mut Context<Self>) {
        if self.link_edit.is_some() {
            return;
        }
        if self
            .row(id)
            .is_none_or(|row| row.block.kind == BlockKind::Code)
        {
            return;
        }
        // Imagens (prints) e arquivos copiados viram blocos de imagem/anexo.
        if self.paste_files(id, window, cx) {
            cx.stop_propagation();
            return;
        }
        let Some(pasted) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            return;
        };
        if !pasted.trim_end().contains('\n') {
            return;
        }
        let parsed = parse_pasted(&pasted);
        if parsed.is_empty() {
            return;
        }
        cx.stop_propagation();
        let Some(index) = self.row_index(id) else {
            return;
        };
        let block = self.rows[index].block.clone();
        let range = self.rows[index].input.selected_range(cx);
        if self.paste_blocks(&block, index, range, parsed).is_ok() {
            self.sync(window, cx);
            if let Some((last, offset)) = self.pending_focus.take() {
                self.focus_block(last, Some(offset), window, cx);
            }
            self.changed(cx);
        }
    }

    pub(super) fn paste_blocks(
        &mut self,
        block: &Block,
        index: usize,
        range: std::ops::Range<usize>,
        mut parsed: Vec<nebula_model::markdown::ParsedBlock>,
    ) -> nebula_model::DocResult<()> {
        let id = block.id;
        let before = block.text[..range.start].to_string();
        let after = block.text[range.end..].to_string();
        let after_spans: Vec<nebula_model::Span> = block
            .spans
            .iter()
            .filter(|span| span.range.start >= range.end)
            .map(|span| nebula_model::Span {
                range: span.range.start - range.end..span.range.end - range.end,
                marks: span.marks.clone(),
            })
            .collect();
        self.doc.checkpoint();

        let mut last: Option<BlockId> = None;
        if block.text.is_empty() {
            // Bloco vazio: os blocos colados entram no lugar dele.
            let ids = self.doc.insert_parsed(index, &parsed)?;
            self.doc.adopt_column(&ids, id)?;
            self.doc.delete(id)?;
            last = ids.last().copied();
        } else {
            // A primeira linha, se for texto corrido, continua o bloco atual.
            self.doc.set_text(id, &before)?;
            if parsed[0].kind == BlockKind::Paragraph {
                let first = parsed.remove(0);
                self.doc.set_text(id, &format!("{before}{}", first.text))?;
                self.doc.add_spans(id, &first.spans, before.len())?;
                last = Some(id);
            }
            if !parsed.is_empty() {
                let ids = self.doc.insert_parsed(index + 1, &parsed)?;
                self.doc.adopt_column(&ids, id)?;
                last = ids.last().copied().or(last);
            }
        }

        // O que estava depois do cursor vai para o fim do último bloco colado.
        let target = last.unwrap_or(id);
        let target_block = self
            .doc
            .block(target)
            .ok_or(nebula_model::DocError::BlockNotFound(target))?;
        let offset = target_block.text.len();
        if !after.is_empty() {
            if target_block.kind.has_text() && target_block.kind != BlockKind::Code {
                self.doc
                    .set_text(target, &format!("{}{after}", target_block.text))?;
                self.doc.add_spans(target, &after_spans, offset)?;
            } else {
                let tail = self
                    .doc
                    .insert_after(target, BlockKind::Paragraph, &after)?;
                self.doc.add_spans(tail, &after_spans, 0)?;
            }
        }
        self.doc.checkpoint();
        self.pending_focus = Some((target, offset));
        Ok(())
    }
}
