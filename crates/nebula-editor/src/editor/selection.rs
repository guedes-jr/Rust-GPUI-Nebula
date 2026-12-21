//! Seleção de blocos inteiros: Esc, ⇧↑/⇧↓, ⌘A, arrastar pela margem, copiar,
//! apagar e indentar vários blocos.

use super::*;

impl PageEditor {
    // Seleção de blocos

    pub(super) fn selected_rows(&self) -> Option<RangeInclusive<usize>> {
        let (anchor, head) = self.block_selection?;
        Some(anchor.min(head)..=anchor.max(head))
    }

    pub(super) fn is_block_selected(&self, index: usize) -> bool {
        self.selected_rows()
            .is_some_and(|rows| rows.contains(&index))
    }

    /// Seleciona blocos inteiros: tira o foco do texto e passa para o editor.
    /// O mouse passou pelo bloco `index`: com o arrasto pela margem em curso,
    /// a seleção vai do bloco onde ele começou até aqui.
    pub(super) fn drag_over(
        &mut self,
        index: usize,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((anchor, origin)) = self.drag_select else {
            return;
        };
        if event.pressed_button != Some(MouseButton::Left) {
            // O botão foi solto fora da janela.
            self.drag_select = None;
            return;
        }
        // Um tremor no clique não é arrasto.
        let moved = event.position - origin;
        if self.block_selection.is_none() && moved.x.abs().max(moved.y.abs()) < px(4.) {
            return;
        }
        if self.block_selection != Some((anchor, index)) {
            self.select_blocks(anchor, index, window, cx);
        }
    }

    pub(super) fn select_blocks(
        &mut self,
        anchor: usize,
        head: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.rows.is_empty() {
            return;
        }
        let last = self.rows.len() - 1;
        self.slash = None;
        self.selection = None;
        self.cursor_link = None;
        self.block_selection = Some((anchor.min(last), head.min(last)));
        self.focus_handle.focus(window, cx);
        cx.notify();
    }

    pub(super) fn selected_ids(&self) -> Vec<BlockId> {
        self.selected_rows()
            .map(|rows| {
                rows.filter_map(|index| self.rows.get(index))
                    .map(|row| row.block.id)
                    .collect()
            })
            .unwrap_or_default()
    }

    /// O Markdown dos blocos selecionados (com os filhos que estão no meio).
    pub(super) fn selection_markdown(&self) -> String {
        let blocks: Vec<Block> = self
            .selected_rows()
            .map(|rows| {
                rows.filter_map(|index| self.rows.get(index))
                    .map(|row| row.block.clone())
                    .collect()
            })
            .unwrap_or_default();
        to_markdown(&blocks)
    }

    pub(super) fn delete_selected_blocks(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(rows) = self.selected_rows() else {
            return;
        };
        let first = *rows.start();
        self.doc.checkpoint();
        for id in self.selected_ids() {
            self.doc.delete(id).ok();
        }
        self.doc.checkpoint();
        self.block_selection = None;
        self.sync(window, cx);
        // O cursor vai para o fim do bloco de cima (ou o primeiro que sobrou).
        let target = first
            .checked_sub(1)
            .and_then(|index| self.rows.get(index))
            .or_else(|| self.rows.get(first))
            .map(|row| (row.block.id, first > 0));
        if let Some((id, end)) = target {
            self.focus_block(id, if end { None } else { Some(0) }, window, cx);
        }
        self.changed(cx);
    }

    /// Teclas com blocos selecionados (o foco está no editor, não num campo).
    pub(super) fn on_selection_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Com o foco no próprio editor (depois de arrastar um bloco, por
        // exemplo), ⌘Z ainda desfaz. Num campo, quem desfaz é a ação Undo.
        if self.block_selection.is_none() && self.focus_handle.is_focused(window) {
            let keystroke = &event.keystroke;
            if keystroke.key == "z" && keystroke.modifiers.secondary(cx) {
                cx.stop_propagation();
                self.undo_or_redo(keystroke.modifiers.shift, window, cx);
            }
            return;
        }
        let Some((anchor, head)) = self.block_selection else {
            return;
        };
        let keystroke = &event.keystroke;
        let modifiers = &keystroke.modifiers;
        let secondary = modifiers.secondary(cx);
        let last = self.rows.len().saturating_sub(1);
        match (keystroke.key.as_str(), secondary, modifiers.shift) {
            ("up", false, false) => {
                let to = anchor.min(head).saturating_sub(1);
                self.select_blocks(to, to, window, cx);
            }
            ("down", false, false) => {
                let to = (anchor.max(head) + 1).min(last);
                self.select_blocks(to, to, window, cx);
            }
            ("up", false, true) => self.select_blocks(anchor, head.saturating_sub(1), window, cx),
            ("down", false, true) => self.select_blocks(anchor, (head + 1).min(last), window, cx),
            ("a", true, false) => self.select_blocks(0, last, window, cx),
            ("escape", false, false) => {
                self.block_selection = None;
                cx.notify();
            }
            ("enter", false, false) => {
                let row = self
                    .rows
                    .get(head)
                    .map(|row| (row.block.id, row.block.kind.has_text()));
                self.block_selection = None;
                if let Some((id, true)) = row {
                    self.focus_block(id, None, window, cx);
                }
                cx.notify();
            }
            ("backspace" | "delete", false, false) => self.delete_selected_blocks(window, cx),
            ("c" | "x", true, false) => {
                cx.write_to_clipboard(ClipboardItem::new_string(self.selection_markdown()));
                if keystroke.key == "x" {
                    self.delete_selected_blocks(window, cx);
                }
            }
            ("z", true, redo) => {
                self.block_selection = None;
                self.undo_or_redo(redo, window, cx);
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    /// Tab / Shift+Tab com blocos selecionados.
    pub(super) fn indent_selection(
        &mut self,
        delta: i8,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.block_selection.is_none() {
            return;
        }
        self.doc.checkpoint();
        let mut changed = false;
        for id in self.selected_ids() {
            changed |= self.doc.indent(id, delta).unwrap_or(false);
        }
        self.doc.checkpoint();
        if changed {
            self.sync(window, cx);
            self.changed(cx);
        }
    }
}
