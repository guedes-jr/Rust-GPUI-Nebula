//! Tabelas no editor: uma grade de campos, com a primeira linha de cabeçalho.
//! Tab e Shift+Tab andam entre células, Enter desce (criando linha no fim),
//! ↑/↓ mudam de linha e saem da tabela pelas bordas.

use gpui_kit::{
    Entity, Subscription,
    component::input::{Input, InputEvent, InputState},
};

use super::*;

/// Largura mínima de uma coluna: abaixo disso a tabela rola para o lado.
const MIN_CELL_WIDTH: f32 = 120.;
/// Linhas e colunas de uma tabela nova (com o cabeçalho).
pub(super) const NEW_TABLE: (usize, usize) = (3, 3);

/// O campo de uma célula.
pub(super) struct Cell {
    pub(super) input: Entity<InputState>,
    _subscription: Subscription,
}

impl PageEditor {
    /// Cria os campos das células, se ainda não existem (ou o formato mudou).
    pub(super) fn materialize_table(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let block = self.rows[index].block.clone();
        let same_shape = self.rows[index].cells.len() == block.cells.len()
            && self.rows[index]
                .cells
                .iter()
                .zip(&block.cells)
                .all(|(fields, cells)| fields.len() == cells.len());
        if same_shape && !self.rows[index].cells.is_empty() {
            return;
        }
        let id = block.id;
        let mut grid = Vec::with_capacity(block.cells.len());
        for (r, row) in block.cells.iter().enumerate() {
            let mut fields = Vec::with_capacity(row.len());
            for (c, text) in row.iter().enumerate() {
                let text = text.clone();
                let input = cx.new(|cx| {
                    let mut state = InputState::new(window, cx);
                    state.set_value(text, window, cx);
                    state
                });
                let subscription =
                    cx.subscribe_in(&input, window, move |this, input, event, window, cx| {
                        this.on_cell_event(id, r, c, input, event, window, cx)
                    });
                fields.push(Cell {
                    input,
                    _subscription: subscription,
                });
            }
            grid.push(fields);
        }
        self.rows[index].cells = grid;
    }

    /// Depois de uma mudança no documento: o texto das células que mudou.
    pub(super) fn sync_table(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let block = self.rows[index].block.clone();
        let row = &mut self.rows[index];
        let same_shape = row.cells.len() == block.cells.len()
            && row
                .cells
                .iter()
                .zip(&block.cells)
                .all(|(fields, cells)| fields.len() == cells.len());
        if !same_shape {
            // Formato novo: os campos são refeitos ao desenhar.
            row.cells.clear();
            return;
        }
        for (fields, cells) in row.cells.iter().zip(&block.cells) {
            for (field, text) in fields.iter().zip(cells) {
                if field.input.read(cx).value().as_ref() != text {
                    let text = text.clone();
                    field
                        .input
                        .update(cx, |input, cx| input.set_value(text, window, cx));
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn on_cell_event(
        &mut self,
        id: BlockId,
        r: usize,
        c: usize,
        input: &Entity<InputState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::Change => {
                let value = input.read(cx).value().to_string();
                let Some(index) = self.row_index(id) else {
                    return;
                };
                if self.rows[index]
                    .block
                    .cells
                    .get(r)
                    .and_then(|row| row.get(c))
                    == Some(&value)
                {
                    return;
                }
                if self.doc.set_cell(id, r, c, &value).is_ok() {
                    if let Some(cell) = self.rows[index]
                        .block
                        .cells
                        .get_mut(r)
                        .and_then(|row| row.get_mut(c))
                    {
                        *cell = value;
                    }
                    self.list_state.remeasure_items(index + 1..index + 2);
                    self.changed(cx);
                }
            }
            InputEvent::Focus => {
                self.focused = Some(id);
                self.table_cursor = Some((id, r, c));
                if self.block_selection.take().is_some() {
                    cx.notify();
                }
            }
            InputEvent::PressEnter { .. } => self.move_in_table(id, r, c, 1, 0, true, window, cx),
            InputEvent::Blur => {}
        }
    }

    /// Foca a célula `(r, c)`, criando os campos se preciso.
    pub(super) fn focus_cell(
        &mut self,
        id: BlockId,
        r: usize,
        c: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(index) = self.row_index(id) else {
            return;
        };
        self.materialize_table(index, window, cx);
        self.list_state.scroll_to_reveal_item(index + 1);
        let Some(cell) = self.rows[index].cells.get(r).and_then(|row| row.get(c)) else {
            return;
        };
        cell.input.update(cx, |input, cx| {
            input.focus(window, cx);
            let end = input.value().len();
            input.set_selections(vec![(end..end, false)], cx);
        });
        self.focused = Some(id);
        self.table_cursor = Some((id, r, c));
    }

    /// Anda `dr` linhas e `dc` colunas. Passando da última célula, `grow` (Enter,
    /// Tab) cria uma linha; sem ele (↓), sai da tabela. ↑ na primeira linha sai.
    #[allow(clippy::too_many_arguments)]
    fn move_in_table(
        &mut self,
        id: BlockId,
        r: usize,
        c: usize,
        dr: isize,
        dc: isize,
        grow: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(block) = self.row(id).map(|row| row.block.clone()) else {
            return;
        };
        let rows = block.cells.len();
        let cols = block.cells.first().map_or(1, Vec::len);
        let (mut r, mut c) = (r as isize, c as isize);
        if dc != 0 {
            c += dc;
            if c >= cols as isize {
                c = 0;
                r += 1;
            } else if c < 0 {
                c = cols as isize - 1;
                r -= 1;
            }
        }
        r += dr;
        if r < 0 {
            self.leave_block(id, -1, window, cx);
            return;
        }
        if r >= rows as isize {
            // Enter ou Tab depois da última célula: linha nova. ↓: sai.
            if !grow {
                self.leave_block(id, 1, window, cx);
                return;
            }
            self.doc.checkpoint();
            if self.doc.insert_table_row(id, rows).is_err() {
                return;
            }
            self.doc.checkpoint();
            self.sync(window, cx);
            self.changed(cx);
        }
        self.focus_cell(id, r as usize, c.max(0) as usize, window, cx);
    }

    fn table_target(&self, id: BlockId) -> (usize, usize) {
        match self.table_cursor {
            Some((table, r, c)) if table == id => (r, c),
            _ => {
                let block = self.row(id).map(|row| &row.block);
                let rows = block.map_or(1, |block| block.cells.len());
                let cols = block
                    .and_then(|block| block.cells.first())
                    .map_or(1, Vec::len);
                (rows.saturating_sub(1), cols.saturating_sub(1))
            }
        }
    }

    fn change_table(
        &mut self,
        id: BlockId,
        change: TableChange,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (r, c) = self.table_target(id);
        self.doc.checkpoint();
        let result = match change {
            TableChange::AddRow => self.doc.insert_table_row(id, r + 1),
            TableChange::AddColumn => self.doc.insert_table_column(id, c + 1),
            TableChange::RemoveRow => self.doc.delete_table_row(id, r),
            TableChange::RemoveColumn => self.doc.delete_table_column(id, c),
        };
        self.doc.checkpoint();
        if result.is_ok() {
            self.table_cursor = None;
            self.sync(window, cx);
            self.changed(cx);
            let (rows, cols) = self
                .row(id)
                .map(|row| {
                    (
                        row.block.cells.len(),
                        row.block.cells.first().map_or(1, Vec::len),
                    )
                })
                .unwrap_or((1, 1));
            let (r, c) = match change {
                TableChange::AddRow => (r + 1, c),
                TableChange::AddColumn => (r, c + 1),
                _ => (r.min(rows - 1), c.min(cols - 1)),
            };
            self.focus_cell(id, r, c, window, cx);
        }
    }

    pub(super) fn render_table(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let row = &self.rows[index];
        let id = row.block.id;
        let group = SharedString::from(format!("table-group-{index}"));
        let columns = row.block.cells.first().map_or(1, Vec::len);
        let lines: Vec<AnyElement> = row
            .cells
            .iter()
            .enumerate()
            .map(|(r, fields)| {
                let cells: Vec<AnyElement> = fields
                    .iter()
                    .enumerate()
                    .map(|(c, field)| {
                        div()
                            .id(SharedString::from(format!("cell-{index}-{r}-{c}")))
                            .test_support()
                            .flex_1()
                            .min_w(px(MIN_CELL_WIDTH))
                            .px_2()
                            .py_1()
                            .border_r_1()
                            .border_color(color(BORDER))
                            .when(r == 0, |this| {
                                this.bg(color(BG_SURFACE)).font_weight(FontWeight::SEMIBOLD)
                            })
                            .capture_action(cx.listener(
                                move |this, _: &IndentInline, window, cx| {
                                    cx.stop_propagation();
                                    this.move_in_table(id, r, c, 0, 1, true, window, cx);
                                },
                            ))
                            .capture_action(cx.listener(
                                move |this, _: &OutdentInline, window, cx| {
                                    cx.stop_propagation();
                                    this.move_in_table(id, r, c, 0, -1, false, window, cx);
                                },
                            ))
                            .capture_action(cx.listener(move |this, _: &MoveUp, window, cx| {
                                cx.stop_propagation();
                                this.move_in_table(id, r, c, -1, 0, false, window, cx);
                            }))
                            .capture_action(cx.listener(move |this, _: &MoveDown, window, cx| {
                                cx.stop_propagation();
                                this.move_in_table(id, r, c, 1, 0, false, window, cx);
                            }))
                            .child(
                                Input::new(&field.input)
                                    .appearance(false)
                                    .xsmall()
                                    .text_sm()
                                    .text_color(color(TEXT_PRIMARY)),
                            )
                            .into_any_element()
                    })
                    .collect();
                h_flex()
                    .border_b_1()
                    .border_color(color(BORDER))
                    .children(cells)
                    .into_any_element()
            })
            .collect();

        let control = |name: &'static str, label: &'static str, change: TableChange| {
            div()
                .id((name, index))
                .test_support()
                .px_2()
                .py_0p5()
                .rounded_md()
                .text_xs()
                .cursor_pointer()
                .text_color(color(TEXT_MUTED))
                .hover(|style| style.bg(color(BG_HOVER)).text_color(color(TEXT_PRIMARY)))
                .on_mouse_down(
                    gpui_kit::MouseButton::Left,
                    cx.listener(move |this, _: &gpui_kit::MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        this.change_table(id, change, window, cx);
                    }),
                )
                .child(label)
        };

        v_flex()
            .id(("block", index))
            .test_support()
            .group(group.clone())
            .pl(px(row.block.indent as f32 * INDENT_WIDTH))
            .py_1()
            .gap_1()
            .capture_action(cx.listener(move |this, _: &Escape, window, cx| {
                cx.stop_propagation();
                this.select_blocks(index, index, window, cx);
            }))
            .child(
                div()
                    .id(("table-scroll", index))
                    .w_full()
                    .overflow_x_scroll()
                    .child(
                        v_flex()
                            .w_full()
                            .min_w(px(columns as f32 * MIN_CELL_WIDTH))
                            .border_l_1()
                            .border_t_1()
                            .border_color(color(BORDER))
                            .rounded_md()
                            .children(lines),
                    ),
            )
            .child(
                h_flex()
                    .gap_1()
                    .opacity(0.)
                    .group_hover(group, |style| style.opacity(1.))
                    .child(control("table-add-row", "+ Linha", TableChange::AddRow))
                    .child(control(
                        "table-add-column",
                        "+ Coluna",
                        TableChange::AddColumn,
                    ))
                    .child(control(
                        "table-remove-row",
                        "Remover linha",
                        TableChange::RemoveRow,
                    ))
                    .child(control(
                        "table-remove-column",
                        "Remover coluna",
                        TableChange::RemoveColumn,
                    )),
            )
            .into_any_element()
    }
}

#[derive(Clone, Copy)]
enum TableChange {
    AddRow,
    AddColumn,
    RemoveRow,
    RemoveColumn,
}

#[cfg(test)]
mod tests {
    use super::super::tests::*;
    use super::*;
    use gpui_kit::{TestAppContext, test::TestWindowExt as _};

    fn cells(cx: &mut TestAppContext, editor: &Entity<PageEditor>) -> Vec<Vec<String>> {
        editor.read_with(cx, |editor, _| {
            editor
                .doc()
                .blocks()
                .into_iter()
                .find(|block| block.kind == BlockKind::Table)
                .map(|block| block.cells)
                .unwrap_or_default()
        })
    }

    #[gpui_kit::test]
    async fn typing_moves_through_the_cells(cx: &mut TestAppContext) {
        let (window, editor) = open(cx, PageDoc::new());
        type_keys(cx, window, &["/", "tabela", "[enter]"]);
        assert_eq!(cells(cx, &editor).len(), 3);
        type_keys(
            cx,
            window,
            &[
                "Serviço",
                "[tab]",
                "Porta",
                "[enter]",
                "8080",
                "[shift-tab]",
                "api",
            ],
        );
        let grid = cells(cx, &editor);
        assert_eq!(grid[0][..2], ["Serviço", "Porta"]);
        assert_eq!(
            grid[1][..2],
            ["api", "8080"],
            "Enter desceu para a linha de baixo, na mesma coluna"
        );
        // Tab na última célula cria uma linha.
        type_keys(cx, window, &["[down]", "[tab]", "[tab]", "[tab]", "novo"]);
        let grid = cells(cx, &editor);
        assert_eq!(grid.len(), 4, "{grid:?}");
        assert_eq!(grid[3][0], "novo");
        // ⌘Z desfaz pelo documento e as células acompanham.
        type_keys(cx, window, &["[secondary-z]"]);
        assert_ne!(
            cells(cx, &editor).get(3).map(|row| row[0].clone()),
            Some("novo".into())
        );
    }

    #[gpui_kit::test]
    async fn arrows_leave_the_table_at_the_edges(cx: &mut TestAppContext) {
        let mut doc = PageDoc::with_blocks(&[(BlockKind::Paragraph, 0, "antes")]);
        doc.insert_table(
            1,
            &[vec!["a".into(), "b".into()], vec!["1".into(), "2".into()]],
        )
        .unwrap();
        doc.insert_block(2, BlockKind::Paragraph, 0, "depois")
            .unwrap();
        let ids: Vec<BlockId> = doc.blocks().iter().map(|block| block.id).collect();
        let (window, editor) = open(cx, doc);
        let focused =
            |cx: &mut TestAppContext| editor.read_with(cx, |editor, _| editor.focused_block());
        type_keys(cx, window, &["[down]"]);
        assert_eq!(focused(cx), Some(ids[1]), "↓ entra na tabela");
        type_keys(cx, window, &["[down]", "[down]"]);
        assert_eq!(focused(cx), Some(ids[2]), "↓ na última linha sai");
        type_keys(cx, window, &["[up]"]);
        assert_eq!(focused(cx), Some(ids[1]), "↑ volta para a última linha");
        type_keys(cx, window, &["[up]", "[up]"]);
        assert_eq!(focused(cx), Some(ids[0]), "↑ na primeira linha sai");
    }

    #[gpui_kit::test]
    async fn rows_and_columns_from_the_controls(cx: &mut TestAppContext) {
        let mut doc = PageDoc::new();
        doc.insert_table(
            1,
            &[vec!["a".into(), "b".into()], vec!["1".into(), "2".into()]],
        )
        .unwrap();
        let (window, editor) = open(cx, doc);
        let click_control = |cx: &mut TestAppContext, name: &'static str| {
            cx.update_window(window.into(), |_, window, cx| {
                window.render_frame(cx);
                window.hover(("block", 1usize), cx);
                window.click((name, 1usize), cx);
            })
            .unwrap();
            cx.run_until_parked();
        };
        click_control(cx, "table-add-column");
        assert_eq!(cells(cx, &editor), [["a", "b", ""], ["1", "2", ""]]);
        click_control(cx, "table-add-row");
        assert_eq!(cells(cx, &editor).len(), 3);
        click_control(cx, "table-remove-row");
        click_control(cx, "table-remove-column");
        assert_eq!(cells(cx, &editor), [["a", "b"], ["1", "2"]]);
    }

    #[gpui_kit::test]
    async fn pasting_a_markdown_table_creates_one(cx: &mut TestAppContext) {
        let (window, editor) = open(cx, PageDoc::new());
        cx.update(|cx| {
            cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(
                "| Nome | Papel |\n| --- | --- |\n| Ana | dev |".into(),
            ))
        });
        type_keys(cx, window, &["[secondary-v]"]);
        assert_eq!(cells(cx, &editor), [["Nome", "Papel"], ["Ana", "dev"]]);
    }
}
