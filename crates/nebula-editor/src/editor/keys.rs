//! Teclado e navegação entre blocos: Enter, Backspace, Tab, setas, desfazer.

use super::*;

impl PageEditor {
    /// Foca o bloco com o cursor em `offset` (UTF-8), ou no fim com `None`.
    pub(super) fn focus_block(
        &mut self,
        id: BlockId,
        offset: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(index) = self.row_index(id) else {
            return;
        };
        if self.rows[index].block.kind == BlockKind::Table {
            // Vindo de cima entra na primeira linha; de baixo, na última.
            let last = self.rows[index].order.last().copied().unwrap_or(0);
            let r = if offset.is_some() { 0 } else { last };
            self.focus_cell(id, r, 0, window, cx);
            return;
        }
        self.materialize(index, window, cx);
        self.list_state
            .scroll_to_reveal_item(self.item_of(index) + 1);
        let row = &self.rows[index];
        let len = row.block.text.len();
        let offset = offset.unwrap_or(len).min(len);
        row.input.focus(window, cx);
        row.input.select(offset..offset, cx);
        self.focused = Some(id);
        self.reveal = Some(id);
    }

    /// Um bloco novo (uma imagem colada logo acima) só tem altura depois de
    /// desenhado: confere de novo, para o cursor não ficar fora da tela, onde o
    /// que se digita não chega.
    pub(super) fn reveal_focused(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.reveal.take() else {
            return;
        };
        let Some(index) = self.row_index(id).filter(|_| self.focused == Some(id)) else {
            return;
        };
        let item = self.item_of(index) + 1;
        let view = self.list_state.viewport_bounds();
        let below = self
            .list_state
            .bounds_for_item(item)
            .is_none_or(|bounds| bounds.top() >= view.bottom());
        if below {
            self.list_state.scroll_to_reveal_item(item);
            cx.notify();
        }
    }

    /// Bloco de texto vizinho (`-1` acima, `1` abaixo), pulando divisórias.
    pub(super) fn neighbor(&self, id: BlockId, direction: isize) -> Option<BlockId> {
        let index = self.row_index(id)? as isize;
        let hidden = self.hidden_rows();
        let mut next = index + direction;
        while next >= 0 && (next as usize) < self.rows.len() {
            let row = &self.rows[next as usize];
            // Quadro, calendário e gráfico não têm onde pôr o cursor.
            let reachable = row.block.kind.has_text()
                || (row.block.kind == BlockKind::Table
                    && row.block.table.view == nebula_model::TableView::Table);
            if reachable && !hidden[next as usize] {
                return Some(row.block.id);
            }
            next += direction;
        }
        None
    }

    /// Blocos escondidos por toggles recolhidos.
    pub(super) fn hidden_rows(&self) -> Vec<bool> {
        let mut hidden = Vec::with_capacity(self.rows.len());
        let mut below = None;
        for row in &self.rows {
            let block = &row.block;
            if let Some((level, column)) = below {
                if block.indent > level && block.column == column {
                    hidden.push(true);
                    continue;
                }
                below = None;
            }
            if block.kind == BlockKind::Toggle && block.collapsed {
                below = Some((block.indent, block.column));
            }
            hidden.push(false);
        }
        hidden
    }

    /// Recolhe ou expande o toggle; o foco não fica num bloco escondido.
    pub(super) fn toggle_collapsed(
        &mut self,
        id: BlockId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(index) = self.row_index(id) else {
            return;
        };
        let collapsed = !self.rows[index].block.collapsed;
        if self.doc.set_collapsed(id, collapsed).is_err() {
            return;
        }
        self.rows[index].block.collapsed = collapsed;
        if let Some(range) = self.doc.subtree(id) {
            self.list_state
                .remeasure_items(range.start + 1..range.end + 1);
            self.remeasure_row(range.start);
        }
        if collapsed
            && let Some(focused) = self.focused
            && self
                .row_index(focused)
                .is_some_and(|row| self.hidden_rows()[row])
        {
            self.focus_block(id, None, window, cx);
        }
        self.changed(cx);
    }

    // Teclas

    pub(super) fn on_enter(
        &mut self,
        id: BlockId,
        action: &Enter,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // As teclas de um campo auxiliar (link, nome de arquivo) não são do bloco.
        if self.side_input_open() {
            return;
        }
        if self.slash_open_in(id) {
            cx.stop_propagation();
            let selected = self.slash.as_ref().map_or(0, |menu| menu.selected);
            self.apply_slash(selected, window, cx);
            return;
        }
        if self.link_menu_open_in(id) {
            cx.stop_propagation();
            let selected = self.link_menu.as_ref().map_or(0, |menu| menu.selected);
            self.apply_page_link(selected, window, cx);
            return;
        }
        let Some(row) = self.row(id) else {
            return;
        };
        let block = row.block.clone();
        // Enter na legenda de uma imagem continua num parágrafo abaixo.
        if block.kind == BlockKind::Image && !action.shift {
            cx.stop_propagation();
            self.paragraph_after(id, window, cx);
            return;
        }
        // ⌘Enter num bloco de código sai dele: um parágrafo novo logo abaixo.
        if block.kind == BlockKind::Code && action.secondary {
            cx.stop_propagation();
            self.paragraph_after(id, window, cx);
            return;
        }
        // Shift+Enter quebra a linha dentro do bloco; em código, Enter também.
        if action.shift || action.secondary || block.kind == BlockKind::Code {
            return;
        }
        cx.stop_propagation();

        if block.kind.is_list() && block.text.is_empty() {
            // Enter num item vazio sai da lista (ou de um nível dela).
            let result = if block.indent > 0 {
                self.doc.indent(id, -1).map(|_| ())
            } else {
                self.doc.set_kind(id, BlockKind::Paragraph)
            };
            if result.is_ok() {
                self.sync(window, cx);
                self.focus_block(id, Some(0), window, cx);
                self.changed(cx);
            }
            return;
        }

        let range = row.input.selected_range(cx);
        self.doc.checkpoint();
        if !range.is_empty() {
            let mut text = block.text.clone();
            text.replace_range(range.clone(), "");
            if self.doc.set_text(id, &text).is_err() {
                return;
            }
        }
        // Toggle recolhido: o que vem depois do cursor vai para depois dos
        // filhos escondidos, no mesmo nível.
        if block.kind == BlockKind::Toggle && block.collapsed {
            let text = self
                .doc
                .block(id)
                .map(|block| block.text)
                .unwrap_or_default();
            let at = range.start.min(text.len());
            let end = self.doc.subtree(id).map_or(0, |range| range.end);
            let created = self.doc.set_text(id, &text[..at]).and_then(|()| {
                let new =
                    self.doc
                        .insert_block(end, BlockKind::Paragraph, block.indent, &text[at..])?;
                self.doc.adopt_column(&[new], id)?;
                Ok(new)
            });
            self.doc.checkpoint();
            if let Ok(new) = created {
                self.sync(window, cx);
                self.focus_block(new, Some(0), window, cx);
                self.changed(cx);
            }
            return;
        }
        if let Ok(target) = self.doc.split(id, range.start) {
            // Toggle aberto: Enter no título cria o primeiro filho dentro dele.
            if block.kind == BlockKind::Toggle && target != id {
                self.doc.indent(target, 1).ok();
            }
            self.doc.checkpoint();
            self.sync(window, cx);
            self.focus_block(target, Some(0), window, cx);
            self.changed(cx);
        }
    }

    pub(super) fn on_backspace(
        &mut self,
        id: BlockId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // As teclas de um campo auxiliar (link, nome de arquivo) não são do bloco.
        if self.side_input_open() {
            return;
        }
        let Some(row) = self.row(id) else {
            return;
        };
        let range = row.input.selected_range(cx);
        if !range.is_empty() || range.start > 0 {
            return;
        }
        cx.stop_propagation();
        let block = row.block.clone();
        let index = self.row_index(id).unwrap_or(0);
        // Imagens e anexos não se desfazem com Backspace: primeiro ficam
        // selecionados, e outro Backspace apaga.
        if block.kind == BlockKind::Image {
            self.select_blocks(index, index, window, cx);
            return;
        }
        if index > 0 && self.rows[index - 1].block.kind.has_asset() && block.text.is_empty() {
            self.select_blocks(index - 1, index - 1, window, cx);
            return;
        }

        self.doc.checkpoint();
        // No começo de um bloco: primeiro vira parágrafo, depois desindenta,
        // e só então junta com o de cima.
        let focus = if block.kind != BlockKind::Paragraph {
            self.doc
                .set_kind(id, BlockKind::Paragraph)
                .ok()
                .map(|()| (id, 0))
        } else if block.indent > 0 {
            self.doc.indent(id, -1).ok().map(|_| (id, 0))
        } else {
            self.doc.merge_with_previous(id).ok().flatten()
        };
        self.doc.checkpoint();
        if let Some((target, offset)) = focus {
            self.sync(window, cx);
            self.focus_block(target, Some(offset), window, cx);
            self.changed(cx);
        }
    }

    pub(super) fn on_indent(
        &mut self,
        id: BlockId,
        delta: i8,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // As teclas de um campo auxiliar (link, nome de arquivo) não são do bloco.
        if self.side_input_open() {
            return;
        }
        let Some(row) = self.row(id) else {
            return;
        };
        if row.block.kind == BlockKind::Code {
            return; // Tab indenta o código.
        }
        cx.stop_propagation();
        let cursor = row.input.selected_range(cx).start;
        if self.doc.indent(id, delta).unwrap_or(false) {
            self.sync(window, cx);
            self.focus_block(id, Some(cursor), window, cx);
            self.changed(cx);
        }
    }

    /// ↑/← no começo e ↓/→ no fim levam ao bloco vizinho.
    pub(super) fn on_vertical(
        &mut self,
        id: BlockId,
        direction: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // As teclas de um campo auxiliar (link, nome de arquivo) não são do bloco.
        if self.side_input_open() {
            return;
        }
        if self.slash_open_in(id) {
            cx.stop_propagation();
            self.move_slash_selection(direction, cx);
            return;
        }
        if self.link_menu_open_in(id) {
            cx.stop_propagation();
            self.move_link_selection(direction, cx);
            return;
        }
        let Some(row) = self.row(id) else {
            return;
        };
        if !row.input.cursor_at_edge(direction, cx) || !row.input.selected_range(cx).is_empty() {
            return;
        }
        self.leave_block(id, direction, window, cx);
    }

    /// ⇧↑ na primeira linha (ou ⇧↓ na última) passa a selecionar blocos.
    pub(super) fn on_shift_vertical(
        &mut self,
        id: BlockId,
        index: usize,
        direction: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.link_edit.is_some() || self.slash_open_in(id) {
            return;
        }
        let Some(row) = self.row(id) else {
            return;
        };
        let at_edge = row.input.cursor_at_edge(direction, cx);
        if !at_edge {
            return;
        }
        cx.stop_propagation();
        let head = if direction < 0 {
            index.saturating_sub(1)
        } else {
            (index + 1).min(self.rows.len().saturating_sub(1))
        };
        self.select_blocks(index, head, window, cx);
    }

    pub(super) fn on_horizontal(
        &mut self,
        id: BlockId,
        direction: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // As teclas de um campo auxiliar (link, nome de arquivo) não são do bloco.
        if self.side_input_open() {
            return;
        }
        let Some(row) = self.row(id) else {
            return;
        };
        let range = row.input.selected_range(cx);
        let len = row.block.text.len();
        if self.slash.is_some() || self.link_menu.is_some() {
            self.slash = None;
            self.link_menu = None;
            cx.notify();
        }
        let at_edge = if direction < 0 {
            range.end == 0
        } else {
            range.start == len
        };
        if range.is_empty() && at_edge {
            self.leave_block(id, direction, window, cx);
        }
    }

    pub(super) fn leave_block(
        &mut self,
        id: BlockId,
        direction: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.neighbor(id, direction) {
            Some(next) => {
                cx.stop_propagation();
                let offset = if direction < 0 { None } else { Some(0) };
                self.focus_block(next, offset, window, cx);
            }
            None if direction < 0 => {
                cx.stop_propagation();
                cx.emit(EditorEvent::FocusTitle);
            }
            // ↓ no fim de um bloco de código que é o último: abre espaço abaixo.
            None if self
                .row(id)
                .is_some_and(|row| row.block.kind == BlockKind::Code) =>
            {
                cx.stop_propagation();
                self.paragraph_after(id, window, cx);
            }
            None => {}
        }
    }

    pub(super) fn undo_or_redo(&mut self, redo: bool, window: &mut Window, cx: &mut Context<Self>) {
        // As teclas de um campo auxiliar (link, nome de arquivo) não são do bloco.
        if self.side_input_open() {
            return;
        }
        cx.stop_propagation();
        let focused = self.focused;
        let changed = if redo {
            self.doc.redo()
        } else {
            self.doc.undo()
        };
        if !changed {
            return;
        }
        self.sync(window, cx);
        // Numa tabela o cursor fica na célula, se ela ainda existir.
        if let Some((id, r, c)) = self.table_cursor
            && focused == Some(id)
            && let Some(row) = self.row(id)
        {
            let there = row.block.cells.get(r).is_some_and(|cells| c < cells.len());
            let (r, c) = if there { (r, c) } else { (0, 0) };
            self.focus_cell(id, r, c, window, cx);
            self.changed(cx);
            return;
        }
        let target = focused
            .filter(|id| self.row(*id).is_some_and(|row| row.block.kind.has_text()))
            .or_else(|| self.text_rows().last().map(|row| row.block.id));
        if let Some(target) = target {
            self.focus_block(target, None, window, cx);
        }
        self.changed(cx);
    }

    pub(crate) fn toggle_checked(&mut self, id: BlockId, cx: &mut Context<Self>) {
        let checked = self.row(id).is_some_and(|row| row.block.checked);
        if self.doc.set_checked(id, !checked).is_ok() {
            if let Some(index) = self.row_index(id) {
                self.rows[index].block.checked = !checked;
            }
            self.refresh_derived();
            self.changed(cx);
        }
    }
}
