//! As outras visões de uma tabela: quadro, calendário e gráfico, e a ficha
//! que edita uma linha inteira nelas.

use std::sync::Arc;

use gpui_kit::{Image, ImageFormat, ObjectFit, StyledImage as _, img};
use nebula_diagram::{Chart, Palette, chart};
use nebula_model::{
    ChartKind, Column, ColumnKind, Date, TableSetup, TableView,
    table::{CHECKED, STATUS, is_checked},
};

use super::{
    cell::{check_box, option_chip, today},
    *,
};

const BOARD_COLUMN_WIDTH: f32 = 220.;

/// Um gráfico pronto e os dados de onde ele saiu.
pub(in crate::editor) struct DrawnChart {
    source: (ChartKind, Vec<(String, f64)>),
    image: Option<(Arc<Image>, f32, f32)>,
}

/// Uma linha arrastada no quadro ou no calendário.
#[derive(Clone)]
struct DraggedRow {
    table: BlockId,
    r: usize,
    label: SharedString,
}

impl Render for DraggedRow {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .max_w(px(BOARD_COLUMN_WIDTH))
            .px_3()
            .py_1p5()
            .rounded_md()
            .border_1()
            .border_color(color(ACCENT_VIOLET))
            .bg(color(BG_ELEVATED))
            .shadow_lg()
            .text_sm()
            .text_color(color(TEXT_PRIMARY))
            .font_family(nebula_theme::UI_FONT)
            .truncate()
            .child(self.label.clone())
    }
}

fn chip(active: bool) -> gpui_kit::Div {
    div()
        .px_2()
        .py_0p5()
        .rounded_md()
        .text_xs()
        .cursor_pointer()
        .text_color(color(if active { TEXT_PRIMARY } else { TEXT_MUTED }))
        .when(active, |this| this.bg(accent_gradient_alpha(0.22)))
        .hover(|style| style.bg(color(BG_HOVER)).text_color(color(TEXT_PRIMARY)))
}

/// O candidato depois de `current`, dando a volta.
fn next_of(candidates: &[usize], current: Option<usize>) -> Option<usize> {
    let at = candidates.iter().position(|c| Some(*c) == current);
    candidates
        .get(at.map_or(0, |at| (at + 1) % candidates.len()))
        .copied()
}

fn column_name(block: &Block, c: usize) -> String {
    match block.cells.first().and_then(|row| row.get(c)) {
        Some(name) if !name.trim().is_empty() => name.clone(),
        _ => format!("Coluna {}", c + 1),
    }
}

impl PageEditor {
    fn row_label(&self, index: usize, r: usize) -> SharedString {
        let block = &self.rows[index].block;
        let first = block
            .cells
            .get(r)
            .and_then(|row| row.first())
            .map_or("", |text| text.trim());
        if first.is_empty() {
            "Sem nome".into()
        } else {
            block.table.kind(0).display(first).into()
        }
    }

    /// Mostra a tabela de outro jeito. O quadro e o calendário criam a coluna
    /// de que precisam, se ela não existir.
    fn show_view(
        &mut self,
        id: BlockId,
        view: TableView,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(block) = self.row(id).map(|row| row.block.clone()) else {
            return;
        };
        let missing = match view {
            TableView::Board if block.table.group_column().is_none() => {
                Some(("Status", ColumnKind::Select))
            }
            TableView::Calendar if block.table.date_column().is_none() => {
                Some(("Data", ColumnKind::Date))
            }
            _ => None,
        };
        self.cell_picker = None;
        self.column_menu = None;
        self.record = None;
        self.table_cursor = None;
        self.doc.checkpoint();
        let mut result = Ok(());
        if let Some((name, kind)) = missing {
            let c = block.cells.first().map_or(0, Vec::len);
            result = self
                .doc
                .insert_table_column(id, c)
                .and_then(|()| self.doc.set_cell(id, 0, c, name))
                .and_then(|()| {
                    self.doc.update_table(id, |setup| {
                        let column = &mut setup.columns[c];
                        column.kind = kind;
                        if kind == ColumnKind::Select {
                            column.options = STATUS.map(str::to_string).to_vec();
                        }
                    })
                });
        }
        let result = result.and_then(|()| self.doc.update_table(id, |setup| setup.view = view));
        self.doc.checkpoint();
        if result.is_ok() {
            self.fresh_row = None;
            self.sync(window, cx);
            self.changed(cx);
        }
    }

    /// Linha nova no fim, com um valor já preenchido, aberta na ficha.
    fn add_record(
        &mut self,
        id: BlockId,
        value: Option<(usize, String)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(r) = self.row(id).map(|row| row.block.cells.len()) else {
            return;
        };
        self.doc.checkpoint();
        let result = self
            .doc
            .insert_table_row(id, r)
            .and_then(|()| match &value {
                Some((c, value)) => self.doc.set_cell(id, r, *c, value),
                None => Ok(()),
            });
        self.doc.checkpoint();
        if result.is_ok() {
            self.fresh_row = Some((id, r));
            self.sync(window, cx);
            self.changed(cx);
            self.open_record(id, r, window, cx);
            self.focus_cell(id, r, 0, window, cx);
        }
    }

    pub(in crate::editor) fn open_record(
        &mut self,
        id: BlockId,
        r: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.cell_picker = None;
        self.record = Some((id, r));
        if let Some(index) = self.row_index(id) {
            self.materialize_table(index, window, cx);
            self.remeasure_row(index);
        }
        cx.notify();
    }

    pub(super) fn close_record(&mut self, cx: &mut Context<Self>) {
        self.cell_picker = None;
        if let Some((id, _)) = self.record.take()
            && let Some(index) = self.row_index(id)
        {
            self.remeasure_row(index);
        }
        cx.notify();
    }

    fn delete_record(
        &mut self,
        id: BlockId,
        r: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_record(cx);
        self.doc.checkpoint();
        let result = self.doc.delete_table_row(id, r);
        self.doc.checkpoint();
        if result.is_ok() {
            self.fresh_row = None;
            self.table_cursor = None;
            self.sync(window, cx);
            self.changed(cx);
        }
    }

    /// Os botões Tabela, Quadro… e as escolhas da visão atual.
    pub(super) fn render_view_bar(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let block = &self.rows[index].block;
        let id = block.id;
        let table = &block.table;
        let views = TableView::ALL
            .into_iter()
            .enumerate()
            .map(|(position, view)| {
                chip(view == table.view)
                    .id(SharedString::from(format!("table-view-{index}-{position}")))
                    .test_support()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            this.show_view(id, view, window, cx);
                        }),
                    )
                    .child(view.label())
            });

        // Cada escolha passa para a próxima coluna que serve, a cada clique.
        type Apply = fn(&mut TableSetup, String);
        let choice = |name: &'static str, label: String, next: Option<usize>, apply: Apply| {
            chip(false)
                .id((name, index))
                .test_support()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        this.configure_table(
                            id,
                            |setup| {
                                let column = next
                                    .and_then(|c| setup.columns.get(c))
                                    .map(|column| column.id.clone())
                                    .unwrap_or_default();
                                apply(setup, column);
                            },
                            window,
                            cx,
                        );
                    }),
                )
                .child(label)
                .into_any_element()
        };
        let mut choices: Vec<AnyElement> = Vec::new();
        match table.view {
            TableView::Table => {}
            TableView::Board => {
                let current = table.group_column();
                let candidates = table.group_candidates();
                if let Some(c) = current.filter(|_| candidates.len() > 1) {
                    choices.push(choice(
                        "board-group",
                        format!("Separar por: {}", column_name(block, c)),
                        next_of(&candidates, current),
                        |setup, column| setup.group = column,
                    ));
                }
            }
            TableView::Calendar => {
                let current = table.date_column();
                let candidates = table.date_candidates();
                if let Some(c) = current.filter(|_| candidates.len() > 1) {
                    choices.push(choice(
                        "calendar-date",
                        format!("Data: {}", column_name(block, c)),
                        next_of(&candidates, current),
                        |setup, column| setup.date = column,
                    ));
                }
            }
            TableView::Chart => {
                for (position, kind) in ChartKind::ALL.into_iter().enumerate() {
                    choices.push(
                        chip(kind == table.chart)
                            .id(SharedString::from(format!("chart-kind-{index}-{position}")))
                            .test_support()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                                    cx.stop_propagation();
                                    this.configure_table(
                                        id,
                                        |setup| setup.chart = kind,
                                        window,
                                        cx,
                                    );
                                }),
                            )
                            .child(kind.label())
                            .into_any_element(),
                    );
                }
                let label = table.label_column();
                choices.push(choice(
                    "chart-label",
                    format!("Por: {}", column_name(block, label)),
                    next_of(&table.label_candidates(), Some(label)),
                    |setup, column| setup.label = column,
                ));
                // Contagem, depois cada coluna de número, e volta à contagem.
                let candidates = table.value_candidates();
                let next = match table.value_column() {
                    None => candidates.first().copied(),
                    Some(c) => candidates.iter().copied().find(|other| *other > c),
                };
                choices.push(choice(
                    "chart-value",
                    match table.value_column() {
                        Some(c) => format!("Valor: soma de {}", column_name(block, c)),
                        None => "Valor: contagem".into(),
                    },
                    next,
                    |setup, column| setup.value = column,
                ));
            }
        }
        h_flex()
            .flex_wrap()
            .gap_0p5()
            .children(views)
            .when(!choices.is_empty(), |this| {
                this.child(div().w(px(1.)).h(px(14.)).mx_1().bg(color(BORDER)))
            })
            .children(choices)
            .into_any_element()
    }

    /// A tabela no quadro, calendário ou gráfico.
    pub(super) fn render_table_view(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let block = &self.rows[index].block;
        let id = block.id;
        let body = match block.table.view {
            TableView::Board => self.render_board(index, cx),
            TableView::Calendar => self.render_calendar(index, cx),
            _ => self.render_chart(index),
        };
        let record = self
            .record
            .filter(|(table, r)| *table == id && (1..block.cells.len()).contains(r))
            .map(|(_, r)| self.render_record(index, r, cx));
        v_flex()
            .w_full()
            .min_w_0()
            .gap_2()
            .child(self.render_view_bar(index, cx))
            .child(body)
            .children(record)
            .children(self.render_filter_note(index, cx))
            .into_any_element()
    }

    /// Os valores de uma linha, menos o nome e a coluna `skip`.
    fn render_details(&self, index: usize, r: usize, skip: usize) -> Vec<AnyElement> {
        let block = &self.rows[index].block;
        let Some(row) = block.cells.get(r) else {
            return Vec::new();
        };
        row.iter()
            .enumerate()
            .skip(1)
            .filter(|(c, value)| *c != skip && !value.trim().is_empty())
            .map(|(c, value)| {
                let kind = block.table.kind(c);
                match kind {
                    ColumnKind::Select => {
                        option_chip(&block.table.options(&block.cells, c), value.trim())
                            .into_any_element()
                    }
                    ColumnKind::Checkbox => h_flex()
                        .gap_1()
                        .child(check_box(is_checked(value)))
                        .child(column_name(block, c))
                        .into_any_element(),
                    _ => div()
                        .max_w_full()
                        .truncate()
                        .child(kind.display(value))
                        .into_any_element(),
                }
            })
            .collect()
    }

    /// Um cartão que abre a ficha ao clicar e pode ser arrastado.
    fn render_card(
        &self,
        index: usize,
        r: usize,
        details: Vec<AnyElement>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = self.rows[index].block.id;
        let label = self.row_label(index, r);
        let open = self.record == Some((id, r));
        v_flex()
            .id(SharedString::from(format!("card-{index}-{r}")))
            .test_support()
            .w_full()
            .min_w_0()
            .px_2()
            .py_1()
            .gap_1()
            .rounded_md()
            .border_1()
            .border_color(color(if open { ACCENT_VIOLET } else { BORDER }))
            .bg(color(BG_ELEVATED))
            .cursor_pointer()
            .hover(|style| style.bg(color(BG_HOVER)))
            .on_drag(
                DraggedRow {
                    table: id,
                    r,
                    label: label.clone(),
                },
                |dragged, _, _, cx| cx.new(|_| dragged.clone()),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                if this.record == Some((id, r)) {
                    this.close_record(cx);
                } else {
                    this.open_record(id, r, window, cx);
                }
            }))
            .child(
                div()
                    .text_sm()
                    .truncate()
                    .text_color(color(TEXT_PRIMARY))
                    .child(label),
            )
            .when(!details.is_empty(), |this| {
                this.child(
                    h_flex()
                        .flex_wrap()
                        .gap_1p5()
                        .text_xs()
                        .text_color(color(TEXT_MUTED))
                        .children(details),
                )
            })
            .into_any_element()
    }

    fn render_board(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let row = &self.rows[index];
        let block = &row.block;
        let id = block.id;
        let Some(group) = block.table.group_column() else {
            return empty_view("O quadro precisa de uma coluna de seleção ou de caixa de marcar.");
        };
        let checkbox = block.table.kind(group) == ColumnKind::Checkbox;
        let options = block.table.options(&block.cells, group);
        let value_of = |r: usize| {
            let value = block
                .cells
                .get(r)
                .and_then(|row| row.get(group))
                .map_or("", |value| value.trim());
            if checkbox {
                ColumnKind::Checkbox.normalize(value)
            } else {
                value.to_string()
            }
        };
        let lanes: Vec<String> = if checkbox {
            vec![String::new(), CHECKED.into()]
        } else {
            let missing = row.order.iter().any(|r| value_of(*r).is_empty());
            options
                .iter()
                .cloned()
                .chain((missing || options.is_empty()).then(String::new))
                .collect()
        };
        let lanes = lanes.into_iter().enumerate().map(|(lane, value)| {
            let cards: Vec<usize> = row
                .order
                .iter()
                .copied()
                .filter(|r| value_of(*r) == value)
                .collect();
            let title = match (checkbox, value.is_empty()) {
                (true, true) => div().child("Não marcado"),
                (true, false) => div().child("Marcado"),
                (false, true) => div().child("Sem valor"),
                (false, false) => option_chip(&options, &value),
            };
            let count = cards.len();
            let dropped = value.clone();
            v_flex()
                .id(SharedString::from(format!("lane-{index}-{lane}")))
                .test_support()
                .w(px(BOARD_COLUMN_WIDTH))
                .flex_none()
                .min_h(px(120.))
                .p_1p5()
                .gap_1p5()
                .rounded_lg()
                .border_1()
                .border_color(color(BORDER_SUBTLE))
                .bg(color(BG_SURFACE))
                .drag_over::<DraggedRow>(move |style, dragged, _, _| {
                    if dragged.table == id {
                        style.border_color(color(ACCENT_VIOLET))
                    } else {
                        style
                    }
                })
                .on_drop(cx.listener(move |this, dragged: &DraggedRow, window, cx| {
                    if dragged.table == id {
                        cx.stop_propagation();
                        this.set_table_value(id, dragged.r, group, &dropped, window, cx);
                    }
                }))
                .child(
                    h_flex()
                        .px_1()
                        .gap_2()
                        .text_xs()
                        .text_color(color(TEXT_SECONDARY))
                        .child(title)
                        .child(div().text_color(color(TEXT_FAINT)).child(count.to_string())),
                )
                .children(
                    cards
                        .into_iter()
                        .map(|r| {
                            let details = self.render_details(index, r, group);
                            self.render_card(index, r, details, cx)
                        })
                        .collect::<Vec<_>>(),
                )
                .child(
                    chip(false)
                        .id(SharedString::from(format!("lane-add-{index}-{lane}")))
                        .test_support()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                                cx.stop_propagation();
                                window.prevent_default();
                                this.add_record(id, Some((group, value.clone())), window, cx);
                            }),
                        )
                        .child("+ Novo"),
                )
        });
        h_flex()
            .id(("board", index))
            .test_support()
            .w_full()
            .items_start()
            .gap_2()
            .overflow_x_scroll()
            .children(lanes.collect::<Vec<_>>())
            .into_any_element()
    }

    fn render_calendar(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let row = &self.rows[index];
        let block = &row.block;
        let id = block.id;
        let Some(column) = block.table.date_column() else {
            return empty_view("O calendário precisa de uma coluna de data.");
        };
        let today = today();
        let month = self.months.get(&id).copied().unwrap_or(today);
        let date_of = |r: usize| {
            block
                .cells
                .get(r)
                .and_then(|row| row.get(column))
                .and_then(|value| Date::parse(value))
        };
        let undated: Vec<usize> = row
            .order
            .iter()
            .copied()
            .filter(|r| date_of(*r).is_none())
            .collect();
        let go = |name: &'static str, label: &'static str, to: Date, cx: &mut Context<Self>| {
            chip(false)
                .id((name, index))
                .test_support()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        this.months.insert(id, to);
                        if let Some(index) = this.row_index(id) {
                            this.remeasure_row(index);
                        }
                        cx.notify();
                    }),
                )
                .child(label)
        };
        let names = ["dom", "seg", "ter", "qua", "qui", "sex", "sáb"].map(|name| {
            div()
                .flex_1()
                .px_1()
                .text_xs()
                .text_color(color(TEXT_FAINT))
                .child(name)
        });
        let weeks: Vec<AnyElement> = month
            .weeks()
            .into_iter()
            .map(|week| {
                let days: Vec<AnyElement> = week
                    .into_iter()
                    .map(|day| {
                        let cell = div()
                            .flex_1()
                            .min_w_0()
                            .min_h(px(72.))
                            .p_1()
                            .border_r_1()
                            .border_b_1()
                            .border_color(color(BORDER_SUBTLE));
                        let Some(day) = day else {
                            return cell.bg(color(BG_SURFACE)).into_any_element();
                        };
                        let cards: Vec<AnyElement> = row
                            .order
                            .iter()
                            .copied()
                            .filter(|r| date_of(*r) == Some(day))
                            .map(|r| self.render_card(index, r, Vec::new(), cx))
                            .collect();
                        cell.id(SharedString::from(format!("day-{index}-{}", day.iso())))
                            .test_support()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .drag_over::<DraggedRow>(move |style, dragged, _, _| {
                                if dragged.table == id {
                                    style.bg(color(ACCENT_VIOLET).opacity(0.15))
                                } else {
                                    style
                                }
                            })
                            .on_drop(cx.listener(move |this, dragged: &DraggedRow, window, cx| {
                                if dragged.table == id {
                                    cx.stop_propagation();
                                    this.set_table_value(
                                        id,
                                        dragged.r,
                                        column,
                                        &day.iso(),
                                        window,
                                        cx,
                                    );
                                }
                            }))
                            .child(
                                // O número do dia cria uma linha nele.
                                div()
                                    .id(SharedString::from(format!(
                                        "day-add-{index}-{}",
                                        day.iso()
                                    )))
                                    .test_support()
                                    .w_full()
                                    .px_1()
                                    .rounded_sm()
                                    .text_xs()
                                    .cursor_pointer()
                                    .text_color(color(if day == today {
                                        ACCENT_VIOLET_SOFT
                                    } else {
                                        TEXT_MUTED
                                    }))
                                    .when(day == today, |this| this.font_weight(FontWeight::BOLD))
                                    .hover(|style| style.bg(color(BG_HOVER)))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                                            cx.stop_propagation();
                                            window.prevent_default();
                                            this.add_record(
                                                id,
                                                Some((column, day.iso())),
                                                window,
                                                cx,
                                            );
                                        }),
                                    )
                                    .child(day.day().to_string()),
                            )
                            .children(cards)
                            .into_any_element()
                    })
                    .collect();
                h_flex().items_stretch().children(days).into_any_element()
            })
            .collect();
        v_flex()
            .id(("calendar", index))
            .test_support()
            .w_full()
            .gap_1()
            .child(
                h_flex()
                    .gap_1()
                    .child(
                        div()
                            .flex_1()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(color(TEXT_PRIMARY))
                            .child(month.month_label()),
                    )
                    .child(go("calendar-previous", "‹", month.shift_month(-1), cx))
                    .child(go("calendar-today", "Hoje", today, cx))
                    .child(go("calendar-next", "›", month.shift_month(1), cx)),
            )
            .child(h_flex().children(names))
            .child(
                v_flex()
                    .border_l_1()
                    .border_t_1()
                    .border_color(color(BORDER_SUBTLE))
                    .children(weeks),
            )
            .when(!undated.is_empty(), |this| {
                this.child(
                    div()
                        .text_xs()
                        .text_color(color(TEXT_MUTED))
                        .child("Sem data (arraste para um dia)"),
                )
                .child(
                    h_flex().flex_wrap().gap_1().children(
                        undated
                            .into_iter()
                            .map(|r| {
                                div()
                                    .w(px(160.))
                                    .child(self.render_card(index, r, Vec::new(), cx))
                            })
                            .collect::<Vec<_>>(),
                    ),
                )
            })
            .into_any_element()
    }

    /// Refaz o desenho do gráfico se os dados dele mudaram.
    pub(super) fn refresh_chart(&mut self, index: usize) {
        let block = &self.rows[index].block;
        if block.table.view != TableView::Chart {
            self.charts.remove(&block.id);
            return;
        }
        let source = (block.table.chart, block.table.chart_points(&block.cells));
        if self
            .charts
            .get(&block.id)
            .is_some_and(|drawn| drawn.source == source)
        {
            return;
        }
        let kind = match source.0 {
            ChartKind::Bar => Chart::Bar,
            ChartKind::Line => Chart::Line,
            ChartKind::Pie => Chart::Pie,
        };
        let image = chart(kind, &source.1, Palette::Dark).map(|drawn| {
            let image = Image::from_bytes(ImageFormat::Svg, drawn.svg.into_bytes());
            (Arc::new(image), drawn.width, drawn.height)
        });
        self.charts.insert(block.id, DrawnChart { source, image });
    }

    fn render_chart(&self, index: usize) -> AnyElement {
        let id = self.rows[index].block.id;
        let Some((image, width, height)) =
            self.charts.get(&id).and_then(|drawn| drawn.image.as_ref())
        else {
            return empty_view("Nada para mostrar ainda. Preencha as linhas em “Tabela”.");
        };
        let room = (f32::from(self.column_width) - 130.).max(200.);
        let scale = (room / width).min(1.);
        div()
            .id(("chart", index))
            .test_support()
            .w_full()
            .flex()
            .justify_center()
            .child(
                img(image.clone())
                    .w(px(width * scale))
                    .h(px(height * scale))
                    .max_w_full()
                    .object_fit(ObjectFit::Contain),
            )
            .into_any_element()
    }

    /// A ficha: todas as colunas da linha `r`, uma embaixo da outra.
    fn render_record(&self, index: usize, r: usize, cx: &mut Context<Self>) -> AnyElement {
        let block = &self.rows[index].block;
        let id = block.id;
        let columns: &[Column] = &block.table.columns;
        let fields: Vec<AnyElement> = (0..columns.len())
            .map(|c| {
                h_flex()
                    .gap_2()
                    .child(
                        div()
                            .w(px(130.))
                            .flex_none()
                            .truncate()
                            .text_xs()
                            .text_color(color(TEXT_MUTED))
                            .child(column_name(block, c)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .rounded_sm()
                            .bg(color(BG_ELEVATED))
                            .child(self.render_cell(index, r, c, cx)),
                    )
                    .into_any_element()
            })
            .collect();
        v_flex()
            .id(("record", index))
            .test_support()
            .w_full()
            .p_3()
            .gap_1p5()
            .rounded_lg()
            .border_1()
            .border_color(color(BORDER))
            .bg(color(BG_SURFACE))
            .children(fields)
            .child(
                h_flex()
                    .justify_end()
                    .gap_1()
                    .child(
                        chip(false)
                            .id(("record-delete", index))
                            .test_support()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                                    cx.stop_propagation();
                                    this.delete_record(id, r, window, cx);
                                }),
                            )
                            .child("Apagar linha"),
                    )
                    .child(
                        chip(true)
                            .id(("record-close", index))
                            .test_support()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                                    cx.stop_propagation();
                                    this.close_record(cx);
                                }),
                            )
                            .child("Pronto"),
                    ),
            )
            .into_any_element()
    }
}

fn empty_view(text: &'static str) -> AnyElement {
    div()
        .w_full()
        .py_6()
        .flex()
        .justify_center()
        .text_sm()
        .text_color(color(TEXT_FAINT))
        .child(text)
        .into_any_element()
}
