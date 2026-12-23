//! O menu de uma coluna: tipo, ordem, filtro e opções.

use nebula_model::{Column, ColumnKind, table::CHECKED};

use super::{cell::option_chip, *};

pub(in crate::editor) struct ColumnMenu {
    id: BlockId,
    c: usize,
    filter: Entity<InputState>,
    _subscription: Subscription,
}

fn menu_item(active: bool) -> gpui_kit::Div {
    h_flex()
        .px_2()
        .py_1()
        .gap_2()
        .rounded_md()
        .text_sm()
        .cursor_pointer()
        .text_color(color(if active { TEXT_PRIMARY } else { TEXT_SECONDARY }))
        .when(active, |this| this.bg(accent_gradient_alpha(0.18)))
        .hover(|style| style.bg(color(BG_HOVER)))
}

fn section(label: &'static str) -> gpui_kit::Div {
    div()
        .px_2()
        .pt_1p5()
        .text_xs()
        .text_color(color(TEXT_FAINT))
        .child(label)
}

impl PageEditor {
    fn column_menu_at(&self, id: BlockId, c: usize) -> bool {
        self.column_menu
            .as_ref()
            .is_some_and(|menu| menu.id == id && menu.c == c)
    }

    /// Muda a configuração da tabela num passo de desfazer.
    pub(super) fn configure_table(
        &mut self,
        id: BlockId,
        change: impl FnOnce(&mut nebula_model::TableSetup),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.doc.checkpoint();
        let result = self.doc.update_table(id, change);
        self.doc.checkpoint();
        if result.is_ok() {
            self.fresh_row = None;
            self.sync(window, cx);
            self.changed(cx);
        }
    }

    fn change_column(
        &mut self,
        id: BlockId,
        c: usize,
        change: impl FnOnce(&mut Column),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.configure_table(
            id,
            |setup| {
                if let Some(column) = setup.columns.get_mut(c) {
                    change(column);
                }
            },
            window,
            cx,
        );
    }

    fn open_column_menu(
        &mut self,
        id: BlockId,
        c: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(column) = self
            .row(id)
            .and_then(|row| row.block.table.columns.get(c))
            .cloned()
        else {
            return;
        };
        let filter = cx.new(|cx| {
            let mut state = InputState::new(window, cx).placeholder(match column.kind {
                ColumnKind::Number => "10, >10, <=20",
                ColumnKind::Date => "12/2026, >31/12/2026",
                _ => "Contém…",
            });
            state.set_value(column.filter, window, cx);
            state
        });
        let subscription = cx.subscribe_in(
            &filter,
            window,
            move |this, input, event, window, cx| match event {
                InputEvent::Change => {
                    let filter = input.read(cx).value().to_string();
                    this.change_column(id, c, |column| column.filter = filter, window, cx);
                }
                InputEvent::PressEnter { .. } => {
                    this.column_menu = None;
                    cx.notify();
                }
                InputEvent::Focus | InputEvent::Blur => {}
            },
        );
        self.cell_picker = None;
        self.column_menu = Some(ColumnMenu {
            id,
            c,
            filter,
            _subscription: subscription,
        });
        cx.notify();
    }

    fn set_kind_of_column(
        &mut self,
        id: BlockId,
        c: usize,
        kind: ColumnKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.column_menu = None;
        self.doc.checkpoint();
        let result = self.doc.set_column_kind(id, c, kind);
        self.doc.checkpoint();
        if result.is_ok() {
            self.sync(window, cx);
            self.changed(cx);
        }
    }

    /// Tira uma opção; as células com ela ficam vazias.
    fn remove_option(
        &mut self,
        id: BlockId,
        c: usize,
        value: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(block) = self.row(id).map(|row| row.block.clone()) else {
            return;
        };
        self.doc.checkpoint();
        let mut options = block.table.options(&block.cells, c);
        options.retain(|option| option != value);
        for (r, row) in block.cells.iter().enumerate().skip(1) {
            if row.get(c).is_some_and(|cell| cell.trim() == value) {
                self.doc.set_cell(id, r, c, "").ok();
            }
        }
        self.doc
            .update_table(id, |setup| {
                let column = &mut setup.columns[c];
                column.options = options;
                if column.filter_values().any(|other| other == value) {
                    column.toggle_filter_value(value);
                }
            })
            .ok();
        self.doc.checkpoint();
        self.sync(window, cx);
        self.changed(cx);
    }

    /// Cabeçalho da coluna `c`: o nome, a marca do tipo e o botão do menu.
    pub(super) fn render_column_header(
        &self,
        index: usize,
        c: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let block = &self.rows[index].block;
        let id = block.id;
        let kind = block.table.kind(c);
        let filtered = block
            .table
            .columns
            .get(c)
            .is_some_and(|column| !column.filter.is_empty());
        let sorted = block.table.sort_column() == Some(c);
        let open = self.column_menu_at(id, c);
        let group = SharedString::from(format!("column-{index}-{c}"));
        let mark = match (sorted, block.table.descending) {
            (true, true) => "↓",
            (true, false) => "↑",
            _ if filtered => "●",
            _ => "",
        };
        h_flex()
            .group(group.clone())
            .relative()
            .w_full()
            .gap_1()
            .when(kind != ColumnKind::Text, |this| {
                this.child(
                    div()
                        .text_xs()
                        .text_color(color(TEXT_FAINT))
                        .child(kind.glyph()),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(self.render_cell(index, 0, c, cx)),
            )
            .child(
                h_flex()
                    .id(SharedString::from(format!("column-menu-{index}-{c}")))
                    .test_support()
                    .flex_none()
                    .px_0p5()
                    .h(px(20.))
                    .rounded_sm()
                    .cursor_pointer()
                    .text_xs()
                    .text_color(color(if mark.is_empty() {
                        TEXT_MUTED
                    } else {
                        ACCENT_VIOLET_SOFT
                    }))
                    .when(!open && mark.is_empty(), |this| {
                        this.opacity(0.)
                            .group_hover(group, |style| style.opacity(1.))
                    })
                    .hover(|style| style.bg(color(BG_HOVER)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            window.prevent_default();
                            this.open_column_menu(id, c, window, cx);
                        }),
                    )
                    .child(mark)
                    .child(Icon::new(IconName::ChevronDown).xsmall()),
            )
            .when(open, |this| this.child(self.render_column_menu(index, cx)))
            .into_any_element()
    }

    fn render_column_menu(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let Some(menu) = &self.column_menu else {
            return div().into_any_element();
        };
        let (id, c) = (menu.id, menu.c);
        let block = &self.rows[index].block;
        let table = &block.table;
        let Some(column) = table.columns.get(c) else {
            return div().into_any_element();
        };
        let kinds = ColumnKind::ALL
            .into_iter()
            .enumerate()
            .map(|(position, kind)| {
                menu_item(kind == column.kind)
                    .id(("column-kind", position))
                    .test_support()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            this.set_kind_of_column(id, c, kind, window, cx);
                        }),
                    )
                    .child(
                        div()
                            .w(px(14.))
                            .text_color(color(TEXT_MUTED))
                            .child(kind.glyph()),
                    )
                    .child(kind.label())
            });
        let sorted = table.sort_column() == Some(c);
        let sorts = [("Crescente", "↑", false), ("Decrescente", "↓", true)]
            .into_iter()
            .enumerate()
            .map(|(position, (label, glyph, descending))| {
                let active = sorted && table.descending == descending;
                menu_item(active)
                    .id(("column-sort", position))
                    .test_support()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            this.column_menu = None;
                            // Clicar na ordem ativa volta à ordem da tabela.
                            this.configure_table(
                                id,
                                |setup| {
                                    setup.sort = if active {
                                        String::new()
                                    } else {
                                        setup.columns[c].id.clone()
                                    };
                                    setup.descending = descending && !active;
                                },
                                window,
                                cx,
                            );
                        }),
                    )
                    .child(div().w(px(14.)).text_color(color(TEXT_MUTED)).child(glyph))
                    .child(label)
            });

        let filter: AnyElement = match column.kind {
            ColumnKind::Select => {
                let options = table.options(&block.cells, c);
                let values = options.iter().cloned().chain([String::new()]);
                v_flex()
                    .children(values.enumerate().map(|(position, value)| {
                        let on = column.filter_values().any(|other| other == value);
                        let toggled = value.clone();
                        let removed = value.clone();
                        menu_item(false)
                            .id(("column-filter-option", position))
                            .test_support()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                                    cx.stop_propagation();
                                    this.change_column(
                                        id,
                                        c,
                                        |column| column.toggle_filter_value(&toggled),
                                        window,
                                        cx,
                                    );
                                }),
                            )
                            .child(super::cell::check_box(on))
                            .child(div().flex_1().min_w_0().flex().map(|this| {
                                if value.is_empty() {
                                    this.child("Sem valor")
                                } else {
                                    this.child(option_chip(&options, &value))
                                }
                            }))
                            .when(!value.is_empty(), |this| {
                                this.child(
                                    div()
                                        .id(("column-option-remove", position))
                                        .test_support()
                                        .px_1()
                                        .rounded_sm()
                                        .text_xs()
                                        .text_color(color(TEXT_FAINT))
                                        .hover(|style| style.text_color(color(DANGER)))
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(
                                                move |this, _: &MouseDownEvent, window, cx| {
                                                    cx.stop_propagation();
                                                    this.remove_option(id, c, &removed, window, cx);
                                                },
                                            ),
                                        )
                                        .child("Apagar"),
                                )
                            })
                    }))
                    .into_any_element()
            }
            ColumnKind::Checkbox => v_flex()
                .children(
                    [("Todas", ""), ("Marcadas", CHECKED), ("Não marcadas", "-")]
                        .into_iter()
                        .enumerate()
                        .map(|(position, (label, value))| {
                            menu_item(column.filter == value)
                                .id(("column-filter-option", position))
                                .test_support()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                                        cx.stop_propagation();
                                        this.change_column(
                                            id,
                                            c,
                                            |column| column.filter = value.into(),
                                            window,
                                            cx,
                                        );
                                    }),
                                )
                                .child(label)
                        }),
                )
                .into_any_element(),
            _ => div()
                .px_1()
                .py_1()
                .child(
                    Input::new(&menu.filter)
                        .id("column-filter")
                        .xsmall()
                        .text_sm(),
                )
                .into_any_element(),
        };

        let last = c > 0 && c + 1 == table.columns.len();
        popover("column-menu", px(220.))
            .top(px(28.))
            .map(|this| if last { this.right_0() } else { this.left_0() })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, _: &MouseDownEvent, _, cx| cx.stop_propagation()),
            )
            .on_mouse_down_out(cx.listener(|this, _: &MouseDownEvent, _, cx| {
                this.column_menu = None;
                cx.notify();
            }))
            .font_weight(FontWeight::NORMAL)
            .child(section("Tipo"))
            .children(kinds)
            .child(section("Ordenar"))
            .children(sorts)
            .child(section("Filtrar"))
            .child(filter)
            .map(|this| gpui_kit::deferred(this).with_priority(2))
            .into_any_element()
    }

    /// "3 de 8 linhas · Limpar filtros", com algum filtro ligado.
    pub(super) fn render_filter_note(
        &self,
        index: usize,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let row = &self.rows[index];
        let id = row.block.id;
        if !row.block.table.has_filter() {
            return None;
        }
        Some(
            h_flex()
                .gap_2()
                .text_xs()
                .text_color(color(TEXT_MUTED))
                .child(format!(
                    "{} de {} linhas",
                    row.order.len(),
                    row.block.cells.len().saturating_sub(1)
                ))
                .child(
                    div()
                        .id(("table-clear-filters", index))
                        .test_support()
                        .cursor_pointer()
                        .text_color(color(ACCENT_VIOLET_SOFT))
                        .hover(|style| style.text_color(color(TEXT_PRIMARY)))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                                cx.stop_propagation();
                                this.configure_table(
                                    id,
                                    |setup| {
                                        for column in &mut setup.columns {
                                            column.filter.clear();
                                        }
                                    },
                                    window,
                                    cx,
                                );
                            }),
                        )
                        .child("Limpar filtros"),
                )
                .into_any_element(),
        )
    }
}
