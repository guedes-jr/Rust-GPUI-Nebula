//! Tabelas no editor: uma grade de campos, com a primeira linha de cabeçalho.
//! Tab e Shift+Tab andam entre células, Enter desce (criando linha no fim),
//! ↑/↓ mudam de linha e saem da tabela pelas bordas.
//!
//! As células com tipo ficam em [`cell`], o menu das colunas em [`column`] e o
//! quadro, o calendário e o gráfico em [`views`]. Com filtro ou ordem, a linha
//! desenhada não é a linha do documento: `Row::order` faz a ligação, e `r` é
//! sempre a linha do documento.

pub(super) mod cell;
pub(super) mod column;
pub(super) mod views;

use gpui_kit::{
    Entity, Subscription,
    component::input::{Input, InputEvent, InputState},
};

use nebula_model::{ColumnKind, TableView};

use super::*;

/// Largura mínima de uma coluna: abaixo disso a tabela rola para o lado.
const MIN_CELL_WIDTH: f32 = 120.;
const CHECKBOX_WIDTH: f32 = 90.;

/// Um menu flutuante, para pôr com `deferred` por cima do resto.
fn popover(id: &'static str, width: Pixels) -> gpui_kit::Stateful<gpui_kit::Div> {
    v_flex()
        .absolute()
        .w(width)
        .p_1()
        .gap_0p5()
        .rounded_lg()
        .border_1()
        .border_color(color(BORDER))
        .bg(color(BG_ELEVATED))
        .shadow_lg()
        .occlude()
        .font_family(nebula_theme::UI_FONT)
        .id(id)
}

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
        self.refresh_chart(index);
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
        self.refresh_order(index);
    }

    /// Refaz a ordem das linhas. Digitar numa célula não chama isto, para a
    /// linha não fugir no meio da edição.
    fn refresh_order(&mut self, index: usize) {
        let block = &self.rows[index].block;
        let mut order = block.table.visible_rows(&block.cells);
        // Uma linha recém-criada aparece mesmo que o filtro não a aceite ainda.
        if let Some((id, r)) = self.fresh_row
            && id == block.id
            && r < block.cells.len()
            && !order.contains(&r)
        {
            order.push(r);
        }
        self.rows[index].order = order;
    }

    /// Depois de uma mudança no documento: o texto das células que mudou.
    pub(super) fn sync_table(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.refresh_order(index);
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
        self.list_state
            .scroll_to_reveal_item(self.item_of(index) + 1);
        // Nas outras visões, só as células da ficha estão na tela.
        if self.rows[index].block.table.view != TableView::Table && self.record != Some((id, r)) {
            if r == 0 || r >= self.rows[index].block.cells.len() {
                self.select_blocks(index, index, window, cx);
                return;
            }
            self.open_record(id, r, window, cx);
        }
        if !self.is_text_cell(id, r, c) {
            self.cell_focus.focus(window, cx);
            self.focused = Some(id);
            self.table_cursor = Some((id, r, c));
            cx.notify();
            return;
        }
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
        let Some(row) = self.row(id) else {
            return;
        };
        let cols = row.block.cells.first().map_or(1, Vec::len);
        if self.record == Some((id, r)) {
            // Na ficha as colunas ficam uma embaixo da outra.
            let next = c as isize + dr + dc;
            if (0..cols as isize).contains(&next) {
                self.focus_cell(id, r, next as usize, window, cx);
            }
            return;
        }
        // As linhas como aparecem: o cabeçalho e depois a ordem atual.
        let mut shown = vec![0];
        shown.extend(&row.order);
        let place = shown.iter().position(|other| *other == r).unwrap_or(0);
        let (mut place, mut c) = (place as isize, c as isize);
        if dc != 0 {
            c += dc;
            if c >= cols as isize {
                c = 0;
                place += 1;
            } else if c < 0 {
                c = cols as isize - 1;
                place -= 1;
            }
        }
        place += dr;
        if place < 0 {
            self.leave_block(id, -1, window, cx);
            return;
        }
        let r = match shown.get(place as usize) {
            Some(r) => *r,
            // Enter ou Tab depois da última célula: linha nova. ↓: sai.
            None if grow => {
                let end = self.row(id).map_or(0, |row| row.block.cells.len());
                self.doc.checkpoint();
                if self.doc.insert_table_row(id, end).is_err() {
                    return;
                }
                self.doc.checkpoint();
                self.fresh_row = Some((id, end));
                self.sync(window, cx);
                self.changed(cx);
                end
            }
            None => {
                self.leave_block(id, 1, window, cx);
                return;
            }
        };
        self.focus_cell(id, r, c.max(0) as usize, window, cx);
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
        let (mut r, c) = self.table_target(id);
        self.cell_picker = None;
        self.column_menu = None;
        self.fresh_row = None;
        if let Some(block) = self.row(id).map(|row| &row.block) {
            match change {
                // Ordenada ou filtrada, a tabela não tem um "logo abaixo".
                TableChange::AddRow
                    if block.table.has_filter() || block.table.sort_column().is_some() =>
                {
                    r = block.cells.len() - 1;
                    self.fresh_row = Some((id, r + 1));
                }
                // Sem o cabeçalho, a primeira linha de dados tomaria o lugar dele.
                TableChange::RemoveRow if r == 0 && !block.table.is_plain() => return,
                _ => {}
            }
        }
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
        let frame = v_flex()
            .id(("block", index))
            .test_support()
            .group(group.clone())
            .w_full()
            .min_w_0()
            .pl(px(row.block.indent as f32 * INDENT_WIDTH))
            .py_1()
            .gap_1()
            .capture_action(cx.listener(move |this, _: &Escape, window, cx| {
                cx.stop_propagation();
                // Esc fecha o que estiver aberto antes de selecionar o bloco.
                if let Some(picker) = this.cell_picker.take() {
                    this.focus_cell(id, picker.r, picker.c, window, cx);
                } else if this.column_menu.take().is_none() {
                    this.close_record(cx);
                    this.select_blocks(index, index, window, cx);
                }
                cx.notify();
            }));
        if row.block.table.view != TableView::Table {
            return frame
                .child(self.render_table_view(index, cx))
                .into_any_element();
        }
        let lines: Vec<AnyElement> = std::iter::once(0)
            .chain(row.order.iter().copied())
            .map(|r| {
                let cells: Vec<AnyElement> = (0..columns)
                    .map(|c| {
                        div()
                            .map(|this| {
                                // Uma caixa não precisa de tanto espaço quanto um texto.
                                if row.block.table.kind(c) == ColumnKind::Checkbox {
                                    this.w(px(CHECKBOX_WIDTH)).flex_none()
                                } else {
                                    this.flex_1().min_w(px(MIN_CELL_WIDTH))
                                }
                            })
                            .px_2()
                            .py_1()
                            .border_r_1()
                            .border_color(color(BORDER))
                            .when(r == 0, |this| {
                                this.bg(color(BG_SURFACE)).font_weight(FontWeight::SEMIBOLD)
                            })
                            .child(if r == 0 {
                                self.render_column_header(index, c, cx)
                            } else {
                                self.render_cell(index, r, c, cx)
                            })
                            .into_any_element()
                    })
                    .collect();
                h_flex()
                    .items_stretch()
                    .border_b_1()
                    .border_color(color(BORDER))
                    .children(cells)
                    .into_any_element()
            })
            .collect();

        let note = self.render_filter_note(index, cx);
        let view_bar = self.render_view_bar(index, cx);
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

        frame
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
            .children(note)
            .child(
                h_flex()
                    .flex_wrap()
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
                    ))
                    .child(div().flex_1())
                    .child(view_bar),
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

    fn table_of(cx: &mut TestAppContext, editor: &Entity<PageEditor>) -> Block {
        editor.read_with(cx, |editor, _| {
            editor
                .doc()
                .blocks()
                .into_iter()
                .find(|block| block.kind == BlockKind::Table)
                .expect("há uma tabela")
        })
    }

    fn click(
        cx: &mut TestAppContext,
        window: gpui_kit::WindowHandle<gpui_kit::base::Root>,
        id: impl Into<gpui_kit::ElementId>,
    ) {
        let id = id.into();
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.click(id, cx);
            window.render_frame(cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    /// O botão do menu só aparece com o mouse no cabeçalho.
    fn open_menu(
        cx: &mut TestAppContext,
        window: gpui_kit::WindowHandle<gpui_kit::base::Root>,
        c: usize,
    ) {
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.hover(named(&format!("cell-1-0-{c}")), cx);
        })
        .unwrap();
        click(cx, window, named(&format!("column-menu-1-{c}")));
    }

    fn named(id: &str) -> SharedString {
        SharedString::from(id.to_string())
    }

    fn grid(rows: &[&[&str]]) -> Vec<Vec<String>> {
        rows.iter()
            .map(|row| row.iter().map(|cell| cell.to_string()).collect())
            .collect()
    }

    /// Uma página com um parágrafo e a tabela (no índice 1).
    fn page(rows: &[&[&str]], kinds: &[nebula_model::ColumnKind], view: TableView) -> PageDoc {
        let mut doc = PageDoc::new();
        let id = doc.insert_table(1, &grid(rows)).unwrap();
        for (c, kind) in kinds.iter().enumerate() {
            doc.set_column_kind(id, c, *kind).unwrap();
        }
        doc.update_table(id, |setup| setup.view = view).unwrap();
        doc
    }

    use nebula_model::ColumnKind::{Checkbox, Date, Number, Select, Text};

    #[gpui_kit::test]
    async fn typed_cells_work_from_the_keyboard(cx: &mut TestAppContext) {
        let doc = page(
            &[&["Nome", "Status", "Prazo", "Ok"], &["", "", "", ""]],
            &[Text, Select, Date, Checkbox],
            TableView::Table,
        );
        let (window, editor) = open(cx, doc);
        // Desce para a tabela, preenche o nome e segue com Tab.
        type_keys(cx, window, &["[down]", "[down]", "Site", "[tab]"]);
        // Enter abre o seletor; o texto cria a opção.
        type_keys(cx, window, &["[enter]", "Em curso", "[enter]"]);
        assert_eq!(cells(cx, &editor)[1], ["Site", "Em curso", "", ""]);
        assert_eq!(table_of(cx, &editor).table.columns[1].options, ["Em curso"]);
        // Tab no meio do seletor grava e anda.
        type_keys(
            cx,
            window,
            &["[tab]", "[enter]", "22/12/2026", "[tab]", "[space]"],
        );
        assert_eq!(
            cells(cx, &editor)[1],
            ["Site", "Em curso", "2026-12-22", "x"]
        );
        type_keys(cx, window, &["[space]"]);
        assert_eq!(cells(cx, &editor)[1][3], "");
        // ⌘Z numa célula sem campo também desfaz, e o foco fica nela.
        type_keys(cx, window, &["[secondary-z]"]);
        assert_eq!(cells(cx, &editor)[1][3], "x");
        type_keys(cx, window, &["[backspace]", "[shift-tab]", "[backspace]"]);
        assert_eq!(cells(cx, &editor)[1], ["Site", "Em curso", "", ""]);
        // Tab na última célula cria uma linha, como nas de texto.
        type_keys(cx, window, &["[tab]", "[tab]", "App"]);
        assert_eq!(cells(cx, &editor)[2][0], "App");
    }

    #[gpui_kit::test]
    async fn half_typed_values_change_nothing(cx: &mut TestAppContext) {
        let doc = page(
            &[
                &["Status", "Prazo"],
                &["Feito", "2026-12-22"],
                &["Novo", ""],
            ],
            &[Select, Date],
            TableView::Table,
        );
        let (window, editor) = open(cx, doc);
        let before = cells(cx, &editor);
        click(cx, window, named("cell-1-1-1"));
        type_keys(cx, window, &["12/20", "[enter]"]);
        assert_eq!(cells(cx, &editor), before, "data pela metade");
        click(cx, window, named("cell-1-1-0"));
        type_keys(cx, window, &["Outro", "[escape]"]);
        assert_eq!(cells(cx, &editor), before, "Esc desiste");
        // Abrir e confirmar sem escolher mantém o valor, mesmo não sendo o primeiro.
        click(cx, window, named("cell-1-2-0"));
        type_keys(cx, window, &["[enter]"]);
        assert_eq!(cells(cx, &editor), before);
        // Abrir e passar com Tab não troca o valor.
        type_keys(cx, window, &["[enter]", "[tab]"]);
        assert_eq!(cells(cx, &editor), before);
    }

    #[gpui_kit::test]
    async fn picks_with_the_mouse(cx: &mut TestAppContext) {
        let doc = page(
            &[
                &["Status", "Prazo", "Ok"],
                &["Feito", "2026-12-22", ""],
                &["", "", ""],
            ],
            &[Select, Date, Checkbox],
            TableView::Table,
        );
        let (window, editor) = open(cx, doc);
        click(cx, window, named("cell-1-2-0"));
        click(cx, window, ("cell-option", 0usize));
        click(cx, window, named("cell-1-1-1"));
        click(cx, window, "picker-next");
        click(cx, window, named("pick-2027-01-05"));
        click(cx, window, named("cell-1-2-2"));
        assert_eq!(
            cells(cx, &editor)[1..],
            [["Feito", "2027-01-05", ""], ["Feito", "", "x"]]
        );
    }

    #[gpui_kit::test]
    async fn the_column_menu_sets_kind_order_and_filter(cx: &mut TestAppContext) {
        let doc = page(
            &[&["Nome", "Preço"], &["b", "10"], &["a", "9"], &["c", "100"]],
            &[],
            TableView::Table,
        );
        let (window, editor) = open(cx, doc);
        let order = |cx: &mut TestAppContext| {
            editor.read_with(cx, |editor, _| editor.rows[1].order.clone())
        };
        let menu = |cx: &mut TestAppContext, item: (&'static str, usize)| {
            open_menu(cx, window, 1);
            click(cx, window, item);
        };
        menu(cx, ("column-kind", 1));
        assert_eq!(table_of(cx, &editor).table.kind(1), Number);
        menu(cx, ("column-sort", 1));
        assert_eq!(order(cx), [3, 1, 2]);
        menu(cx, ("column-sort", 0));
        assert_eq!(order(cx), [2, 1, 3]);

        // As setas seguem a ordem da tela, e digitar não tira a linha do lugar.
        click(cx, window, named("cell-1-2-1"));
        type_keys(cx, window, &["[down]", "0"]);
        assert_eq!(cells(cx, &editor)[1][1], "100");
        assert_eq!(order(cx), [2, 1, 3]);
        type_keys(cx, window, &["[backspace]"]);

        open_menu(cx, window, 1);
        click(cx, window, "column-filter");
        type_keys(cx, window, &[">9"]);
        assert_eq!(order(cx), [1, 3]);
        type_keys(cx, window, &["[escape]"]);
        // Uma linha nova aparece mesmo fora do filtro.
        click(cx, window, named("cell-1-3-1"));
        type_keys(cx, window, &["[enter]"]);
        assert_eq!(order(cx), [1, 3, 4]);
        click(cx, window, ("table-clear-filters", 1usize));
        assert_eq!(order(cx), [2, 1, 3, 4], "a vazia fica no fim");
        menu(cx, ("column-sort", 0));
        assert_eq!(order(cx), [1, 2, 3, 4], "de volta à ordem da tabela");
    }

    #[gpui_kit::test]
    async fn select_columns_filter_and_drop_options(cx: &mut TestAppContext) {
        let doc = page(
            &[
                &["Nome", "Status"],
                &["a", "Feito"],
                &["b", ""],
                &["c", "Novo"],
            ],
            &[Text, Select],
            TableView::Table,
        );
        let (window, editor) = open(cx, doc);
        open_menu(cx, window, 1);
        click(cx, window, ("column-filter-option", 0usize));
        click(cx, window, ("column-filter-option", 2usize));
        editor.read_with(cx, |editor, _| assert_eq!(editor.rows[1].order, [1, 2]));
        click(cx, window, ("column-option-remove", 0usize));
        let block = table_of(cx, &editor);
        assert_eq!(block.cells[1][1], "");
        assert_eq!(block.table.columns[1].options, ["Novo"]);
        editor.read_with(cx, |editor, _| assert_eq!(editor.rows[1].order, [1, 2]));
    }

    #[gpui_kit::test]
    async fn a_board_moves_and_creates_cards(cx: &mut TestAppContext) {
        let (window, editor) = open(cx, PageDoc::new());
        type_keys(cx, window, &["/", "kanban", "[enter]"]);
        let block = table_of(cx, &editor);
        assert_eq!(block.table.view, TableView::Board);
        let index = editor.read_with(cx, |editor, _| editor.row_index(block.id).unwrap());
        // "+ Novo" abre a ficha com o cursor no nome.
        click(cx, window, named(&format!("lane-add-{index}-0")));
        type_keys(cx, window, &["Lançar site"]);
        assert_eq!(cells(cx, &editor)[1], ["Lançar site", "A fazer", ""]);
        // Na ficha, Tab desce pelas colunas e não cria linhas.
        type_keys(
            cx,
            window,
            &["[tab]", "[tab]", "[tab]", "[enter]", "1/2/2027", "[enter]"],
        );
        assert_eq!(cells(cx, &editor).len(), 2);
        assert_eq!(cells(cx, &editor)[1][2], "2027-02-01");
        click(cx, window, ("record-close", index));
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.drag_to(
                named(&format!("card-{index}-1")),
                named(&format!("lane-{index}-2")),
                cx,
            );
        })
        .unwrap();
        cx.run_until_parked();
        assert_eq!(cells(cx, &editor)[1][1], "Feito");
        assert_eq!(
            table_of(cx, &editor).table.columns[1].options,
            nebula_model::table::STATUS
        );
        click(cx, window, named(&format!("card-{index}-1")));
        click(cx, window, ("record-delete", index));
        assert_eq!(cells(cx, &editor).len(), 1);
    }

    #[gpui_kit::test]
    async fn a_calendar_shows_and_moves_rows(cx: &mut TestAppContext) {
        let doc = page(
            &[
                &["Nome", "Quando"],
                &["Entrega", "2026-12-22"],
                &["Ideia", ""],
            ],
            &[Text, Date],
            TableView::Calendar,
        );
        let (window, editor) = open(cx, doc);
        editor.update(cx, |editor, _| {
            let id = editor.rows[1].block.id;
            let month = nebula_model::Date::new(2026, 12, 1).unwrap();
            editor.months.insert(id, month);
        });
        for (card, day) in [
            ("card-1-1", "day-1-2026-12-24"),
            ("card-1-2", "day-1-2026-12-01"),
        ] {
            cx.update_window(window.into(), |_, window, cx| {
                window.render_frame(cx);
                window.drag_to(named(card), named(day), cx);
            })
            .unwrap();
            cx.run_until_parked();
        }
        let dates = |cx: &mut TestAppContext| -> Vec<String> {
            cells(cx, &editor)[1..]
                .iter()
                .map(|row| row[1].clone())
                .collect()
        };
        assert_eq!(dates(cx), ["2026-12-24", "2026-12-01"]);
        click(cx, window, ("calendar-next", 1usize));
        click(cx, window, named("day-add-1-2027-01-10"));
        type_keys(cx, window, &["Reunião"]);
        assert_eq!(cells(cx, &editor)[3], ["Reunião", "2027-01-10"]);
    }

    #[gpui_kit::test]
    async fn views_switch_and_create_what_they_need(cx: &mut TestAppContext) {
        let doc = page(
            &[&["Nome", "Horas"], &["a", "2"], &["b", "3"]],
            &[Text, Number],
            TableView::Table,
        );
        let (window, editor) = open(cx, doc);
        click(cx, window, named("table-view-1-3"));
        let points = |cx: &mut TestAppContext| {
            let block = table_of(cx, &editor);
            block.table.chart_points(&block.cells)
        };
        assert_eq!(points(cx), [("a".into(), 1.), ("b".into(), 1.)]);
        click(cx, window, ("chart-value", 1usize));
        click(cx, window, named("chart-kind-1-2"));
        assert_eq!(points(cx), [("a".into(), 2.), ("b".into(), 3.)]);
        editor.read_with(cx, |editor, _| {
            assert!(editor.charts.contains_key(&editor.rows[1].block.id))
        });
        // Com o gráfico na tela, as setas passam direto por ele.
        type_keys(cx, window, &["[down]"]);

        click(cx, window, named("table-view-1-1"));
        let block = table_of(cx, &editor);
        assert_eq!(block.cells[0], ["Nome", "Horas", "Status"]);
        assert_eq!(block.table.group_column(), Some(2));
        // Voltar e repetir não cria outra coluna.
        click(cx, window, named("table-view-1-0"));
        click(cx, window, named("table-view-1-1"));
        assert_eq!(table_of(cx, &editor).cells[0].len(), 3);
        click(cx, window, named("table-view-1-2"));
        assert_eq!(table_of(cx, &editor).cells[0][3], "Data");
    }
}
