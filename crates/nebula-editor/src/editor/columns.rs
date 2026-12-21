//! Soltar blocos arrastados (antes, depois ou numa coluna ao lado) e desenhar
//! os grupos de colunas.

use super::*;

impl PageEditor {
    /// Solta o bloco arrastado antes ou depois de `anchor`.
    pub(super) fn drop_block(
        &mut self,
        dragged: BlockId,
        anchor: BlockId,
        after: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.doc.checkpoint();
        let moved = self
            .doc
            .move_with_children(dragged, anchor, after)
            .unwrap_or(false);
        self.doc.checkpoint();
        if moved {
            self.sync(window, cx);
            self.changed(cx);
        }
    }

    /// Solta o bloco arrastado numa coluna nova à direita de `anchor`.
    pub(super) fn drop_beside(
        &mut self,
        dragged: BlockId,
        anchor: BlockId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.doc.checkpoint();
        let moved = self.doc.move_beside(dragged, anchor).unwrap_or(false);
        self.doc.checkpoint();
        if moved {
            self.sync(window, cx);
            self.changed(cx);
        } else if self.row_index(anchor).is_some_and(|index| {
            self.group_of[index]
                .is_some_and(|group| self.groups[group].columns.len() >= nebula_model::MAX_COLUMNS)
        }) {
            cx.emit(EditorEvent::Error(
                format!("Um grupo aceita até {} colunas.", nebula_model::MAX_COLUMNS).into(),
            ));
        }
    }

    /// Um grupo de colunas: os blocos de cada coluna, um embaixo do outro, e
    /// as colunas lado a lado, com a mesma largura.
    pub(super) fn render_columns(
        &mut self,
        group: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let info = self.groups[group].clone();
        for index in info.range.clone() {
            self.materialize(index, window, cx);
        }
        let columns: Vec<AnyElement> = info
            .columns
            .iter()
            .enumerate()
            .map(|(column, indexes)| {
                v_flex()
                    .id(("column", info.range.start * 8 + column))
                    .test_support()
                    .flex_1()
                    .min_w_0()
                    .children(
                        indexes
                            .iter()
                            .filter(|&&index| !self.hidden.get(index).copied().unwrap_or(false))
                            .map(|&index| {
                                let number = self.numbers.get(index).copied().flatten();
                                self.render_frame(index, number, cx)
                            })
                            .collect::<Vec<_>>(),
                    )
                    .into_any_element()
            })
            .collect();
        h_flex()
            .id(("columns", info.range.start))
            .test_support()
            .w_full()
            .items_start()
            .gap(px(COLUMN_GAP))
            .children(columns)
            .into_any_element()
    }
}
