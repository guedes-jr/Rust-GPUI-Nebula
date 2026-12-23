//! Células que não são só texto: caixa de marcar, seleção e data, com o
//! seletor que abre embaixo delas. O foco dessas células é do editor
//! (`cell_focus`), não de um campo.

use nebula_model::{ColumnKind, Date, fuzzy::fold, table::is_checked};

use super::*;

/// As cores das opções de uma seleção, na ordem delas.
const OPTION_COLORS: [u32; 8] = [
    0x8B5CF6, 0x3B82F6, 0x22C55E, 0xF59E0B, 0xEF4444, 0x14B8A6, 0xEC4899, 0xA3A3B5,
];

/// O seletor aberto numa célula de seleção ou de data.
pub(in crate::editor) struct CellPicker {
    pub(super) id: BlockId,
    pub(super) r: usize,
    pub(super) c: usize,
    input: Entity<InputState>,
    selected: usize,
    month: Date,
    _subscription: Subscription,
}

/// Uma linha do seletor de opções.
#[derive(Clone, Debug, PartialEq)]
enum Choice {
    Clear,
    Pick(String),
    Create(String),
}

pub(super) fn today() -> Date {
    let now = jiff::ZonedDateTime::now().date();
    Date::new(i32::from(now.year()), now.month() as u8, now.day() as u8)
        .expect("a data do sistema existe")
}

/// Uma etiqueta colorida com o valor de uma seleção.
pub(super) fn option_chip(options: &[String], value: &str) -> gpui_kit::Div {
    let at = options.iter().position(|option| option == value);
    let accent = color(OPTION_COLORS[at.unwrap_or(7) % OPTION_COLORS.len()]);
    div()
        .px_1p5()
        .rounded_sm()
        .max_w_full()
        .truncate()
        .text_xs()
        .line_height(px(20.))
        .bg(accent.opacity(0.2))
        .text_color(color(TEXT_PRIMARY))
        .child(value.to_string())
}

pub(super) fn check_box(checked: bool) -> gpui_kit::Div {
    div()
        .size(px(16.))
        .flex_none()
        .rounded(px(4.))
        .border_1()
        .flex()
        .items_center()
        .justify_center()
        .map(|this| {
            if checked {
                this.border_color(color(ACCENT_VIOLET))
                    .bg(accent_gradient())
                    .text_color(gpui_kit::white())
                    .child(Icon::new(IconName::Check).xsmall())
            } else {
                this.border_color(color(BORDER_STRONG))
            }
        })
}

impl PageEditor {
    /// A célula é um campo de texto (o cabeçalho sempre é).
    pub(super) fn is_text_cell(&self, id: BlockId, r: usize, c: usize) -> bool {
        r == 0
            || self.row(id).is_none_or(|row| {
                matches!(
                    row.block.table.kind(c),
                    ColumnKind::Text | ColumnKind::Number
                )
            })
    }

    pub(super) fn picker_at(&self, id: BlockId, r: usize, c: usize) -> bool {
        self.cell_picker
            .as_ref()
            .is_some_and(|picker| (picker.id, picker.r, picker.c) == (id, r, c))
    }

    /// Muda o valor de uma célula fora de um campo de texto.
    pub(super) fn set_table_value(
        &mut self,
        id: BlockId,
        r: usize,
        c: usize,
        value: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(block) = self.row(id).map(|row| row.block.clone()) else {
            return;
        };
        self.doc.checkpoint();
        let mut result = Ok(());
        if block.table.kind(c) == ColumnKind::Select {
            // Guarda as opções que só existiam nas células: sem isso, a última
            // célula a trocar de valor levaria a opção junto.
            let mut options = block.table.options(&block.cells, c);
            if !value.is_empty() && !options.iter().any(|option| option == value) {
                options.push(value.to_string());
            }
            if block
                .table
                .columns
                .get(c)
                .is_some_and(|column| column.options != options)
            {
                result = self.doc.update_table(id, |setup| {
                    setup.columns[c].options = options;
                });
            }
        }
        let result = result.and_then(|()| self.doc.set_cell(id, r, c, value));
        self.doc.checkpoint();
        if result.is_ok() {
            self.sync(window, cx);
            self.changed(cx);
        }
    }

    /// Enter, espaço ou clique numa célula sem campo: marca a caixa ou abre o
    /// seletor. `typed` é o que a pessoa já começou a escrever.
    fn activate_cell(
        &mut self,
        id: BlockId,
        r: usize,
        c: usize,
        typed: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(block) = self.row(id).map(|row| &row.block) else {
            return;
        };
        let value = block
            .cells
            .get(r)
            .and_then(|row| row.get(c))
            .cloned()
            .unwrap_or_default();
        let kind = block.table.kind(c);
        // Abre na opção atual: Enter sem escolher nada não troca o valor.
        let selected = block
            .table
            .options(&block.cells, c)
            .iter()
            .position(|option| typed.is_none() && option == value.trim())
            .unwrap_or(0);
        self.focus_cell(id, r, c, window, cx);
        if kind == ColumnKind::Checkbox {
            let next = if is_checked(&value) {
                ""
            } else {
                nebula_model::table::CHECKED
            };
            self.set_table_value(id, r, c, next, window, cx);
            return;
        }
        let date = Date::parse(&value);
        let typing = typed.is_some();
        let text = typed.unwrap_or_else(|| match kind {
            ColumnKind::Date => kind.display(&value),
            _ => String::new(),
        });
        let input = cx.new(|cx| {
            let mut state = InputState::new(window, cx).placeholder(match kind {
                ColumnKind::Date => "dd/mm/aaaa",
                _ => "Buscar ou criar opção",
            });
            state.set_value(text, window, cx);
            state
        });
        let subscription =
            cx.subscribe_in(
                &input,
                window,
                |this, input, event, window, cx| match event {
                    InputEvent::Change => {
                        let date = Date::parse(&input.read(cx).value());
                        if let Some(picker) = &mut this.cell_picker {
                            picker.selected = 0;
                            picker.month = date.unwrap_or(picker.month);
                        }
                        cx.notify();
                    }
                    InputEvent::PressEnter { .. } => this.commit_picker(true, window, cx),
                    InputEvent::Focus | InputEvent::Blur => {}
                },
            );
        input.update(cx, |input, cx| {
            input.focus(window, cx);
            let end = input.value().len();
            let start = if typing { end } else { 0 };
            input.set_selections(vec![(start..end, false)], cx);
        });
        self.column_menu = None;
        self.cell_picker = Some(CellPicker {
            id,
            r,
            c,
            input,
            selected,
            month: date.unwrap_or_else(today),
            _subscription: subscription,
        });
        cx.notify();
    }

    fn picker_choices(&self, picker: &CellPicker, cx: &App) -> Vec<Choice> {
        let Some(block) = self.row(picker.id).map(|row| &row.block) else {
            return Vec::new();
        };
        let typed = ColumnKind::Select.normalize(&picker.input.read(cx).value());
        let query = fold(&typed);
        let options = block.table.options(&block.cells, picker.c);
        let exists = options.iter().any(|option| fold(option) == query);
        let mut choices: Vec<Choice> = options
            .into_iter()
            .filter(|option| fold(option).contains(&query))
            .map(Choice::Pick)
            .collect();
        if query.is_empty() {
            let filled = block
                .cells
                .get(picker.r)
                .and_then(|row| row.get(picker.c))
                .is_some_and(|value| !value.is_empty());
            if filled {
                choices.push(Choice::Clear);
            }
        } else if !exists {
            choices.push(Choice::Create(typed));
        }
        choices
    }

    /// Fecha o seletor, gravando o que está escolhido. Com `refocus`, o foco
    /// volta para a célula.
    pub(super) fn commit_picker(
        &mut self,
        refocus: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(picker) = self.cell_picker.take() else {
            return;
        };
        let kind = self
            .row(picker.id)
            .map_or(ColumnKind::Text, |row| row.block.table.kind(picker.c));
        let text = picker.input.read(cx).value().trim().to_string();
        let value = match kind {
            ColumnKind::Date if text.is_empty() => Some(String::new()),
            // Uma data pela metade não apaga a que já estava lá.
            ColumnKind::Date => Date::parse(&text).map(Date::iso),
            // Só abrir e sair não escolhe nada; Enter sim.
            _ if text.is_empty() && picker.selected == 0 && !refocus => None,
            _ => self
                .picker_choices(&picker, cx)
                .into_iter()
                .nth(picker.selected)
                .map(|choice| match choice {
                    Choice::Clear => String::new(),
                    Choice::Pick(value) | Choice::Create(value) => value,
                }),
        };
        let (id, r, c) = (picker.id, picker.r, picker.c);
        if let Some(value) = value {
            self.set_table_value(id, r, c, &value, window, cx);
        }
        if refocus {
            self.focus_cell(id, r, c, window, cx);
        }
        cx.notify();
    }

    fn pick(&mut self, value: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(picker) = self.cell_picker.take() {
            let (id, r, c) = (picker.id, picker.r, picker.c);
            self.set_table_value(id, r, c, value, window, cx);
            self.focus_cell(id, r, c, window, cx);
            cx.notify();
        }
    }

    pub(super) fn move_picker(&mut self, delta: isize, cx: &mut Context<Self>) {
        let count = self
            .cell_picker
            .as_ref()
            .map_or(0, |picker| self.picker_choices(picker, cx).len());
        if let Some(picker) = &mut self.cell_picker
            && count > 0
        {
            picker.selected =
                (picker.selected as isize + delta).rem_euclid(count as isize) as usize;
            cx.notify();
        }
    }

    /// Teclas numa célula sem campo de texto.
    fn on_cell_key(
        &mut self,
        (id, r, c): (BlockId, usize, usize),
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.cell_focus.is_focused(window) {
            return;
        }
        let keystroke = &event.keystroke;
        let secondary = keystroke.modifiers.secondary(cx);
        match keystroke.key.as_str() {
            "z" if secondary => self.undo_or_redo(keystroke.modifiers.shift, window, cx),
            _ if secondary || keystroke.modifiers.control || keystroke.modifiers.alt => return,
            "enter" | "space" => self.activate_cell(id, r, c, None, window, cx),
            "backspace" | "delete" => self.set_table_value(id, r, c, "", window, cx),
            "up" => self.move_in_table(id, r, c, -1, 0, false, window, cx),
            "down" => self.move_in_table(id, r, c, 1, 0, false, window, cx),
            "left" => self.move_in_table(id, r, c, 0, -1, false, window, cx),
            "right" => self.move_in_table(id, r, c, 0, 1, false, window, cx),
            "escape" => {
                if let Some(index) = self.row_index(id) {
                    self.select_blocks(index, index, window, cx);
                }
            }
            _ => {
                let checkbox = self
                    .row(id)
                    .is_some_and(|row| row.block.table.kind(c) == ColumnKind::Checkbox);
                match &keystroke.key_char {
                    Some(typed) if !checkbox && !typed.trim().is_empty() => {
                        self.activate_cell(id, r, c, Some(typed.clone()), window, cx)
                    }
                    _ => return,
                }
            }
        }
        cx.stop_propagation();
    }

    /// O conteúdo de uma célula, conforme o tipo da coluna.
    pub(super) fn render_cell(
        &self,
        index: usize,
        r: usize,
        c: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let row = &self.rows[index];
        let block = &row.block;
        let id = block.id;
        let shell = div()
            .id(SharedString::from(format!("cell-{index}-{r}-{c}")))
            .test_support()
            .w_full()
            .min_h(px(24.))
            .flex()
            .items_center()
            .relative()
            .capture_action(cx.listener(move |this, _: &IndentInline, window, cx| {
                cx.stop_propagation();
                this.commit_picker(false, window, cx);
                this.move_in_table(id, r, c, 0, 1, true, window, cx);
            }))
            .capture_action(cx.listener(move |this, _: &OutdentInline, window, cx| {
                cx.stop_propagation();
                this.commit_picker(false, window, cx);
                this.move_in_table(id, r, c, 0, -1, false, window, cx);
            }))
            .capture_action(cx.listener(move |this, _: &MoveUp, window, cx| {
                cx.stop_propagation();
                if this.picker_at(id, r, c) {
                    this.move_picker(-1, cx);
                } else {
                    this.move_in_table(id, r, c, -1, 0, false, window, cx);
                }
            }))
            .capture_action(cx.listener(move |this, _: &MoveDown, window, cx| {
                cx.stop_propagation();
                if this.picker_at(id, r, c) {
                    this.move_picker(1, cx);
                } else {
                    this.move_in_table(id, r, c, 1, 0, false, window, cx);
                }
            }));

        if self.is_text_cell(id, r, c) {
            return shell
                .children(row.cells.get(r).and_then(|row| row.get(c)).map(|field| {
                    Input::new(&field.input)
                        .appearance(false)
                        .xsmall()
                        .text_sm()
                        .text_color(color(TEXT_PRIMARY))
                }))
                .into_any_element();
        }

        let value = block
            .cells
            .get(r)
            .and_then(|row| row.get(c))
            .map_or("", String::as_str);
        let content = match block.table.kind(c) {
            ColumnKind::Checkbox => check_box(is_checked(value)),
            ColumnKind::Select if value.is_empty() => div(),
            ColumnKind::Select => option_chip(&block.table.options(&block.cells, c), value.trim()),
            kind => div()
                .text_sm()
                .truncate()
                .text_color(color(if value.is_empty() || Date::parse(value).is_some() {
                    TEXT_PRIMARY
                } else {
                    // Texto que não é uma data (a coluna mudou de tipo).
                    WARNING
                }))
                .child(kind.display(value)),
        };
        let current = self.table_cursor == Some((id, r, c));
        shell
            .px_1()
            .rounded_sm()
            .cursor_pointer()
            .hover(|style| style.bg(color(BG_HOVER)))
            .when(current, |this| {
                this.key_context(crate::TABLE_CELL_CONTEXT)
                    .track_focus(&self.cell_focus)
                    .focus(|style| style.bg(color(ACCENT_VIOLET).opacity(0.22)))
                    .on_action(cx.listener(move |this, _: &crate::NextCell, window, cx| {
                        this.move_in_table(id, r, c, 0, 1, true, window, cx);
                    }))
                    .on_action(
                        cx.listener(move |this, _: &crate::PreviousCell, window, cx| {
                            this.move_in_table(id, r, c, 0, -1, false, window, cx);
                        }),
                    )
                    .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                        this.on_cell_key((id, r, c), event, window, cx)
                    }))
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                    // O foco vai para a célula, não para o editor atrás dela.
                    window.prevent_default();
                    if this.picker_at(id, r, c) {
                        return;
                    }
                    this.activate_cell(id, r, c, None, window, cx);
                }),
            )
            .child(content)
            .when(self.picker_at(id, r, c), |this| {
                this.child(self.render_picker(cx))
            })
            .into_any_element()
    }

    fn render_picker(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(picker) = &self.cell_picker else {
            return div().into_any_element();
        };
        let block = self.row(picker.id).map(|row| &row.block);
        let kind = block.map_or(ColumnKind::Text, |block| block.table.kind(picker.c));
        let body = if kind == ColumnKind::Date {
            self.render_date_picker(picker, cx)
        } else {
            let options = block
                .map(|block| block.table.options(&block.cells, picker.c))
                .unwrap_or_default();
            let items = self
                .picker_choices(picker, cx)
                .into_iter()
                .enumerate()
                .map(|(position, choice)| {
                    let value = match &choice {
                        Choice::Clear => String::new(),
                        Choice::Pick(value) | Choice::Create(value) => value.clone(),
                    };
                    h_flex()
                        .id(("cell-option", position))
                        .test_support()
                        .px_2()
                        .py_1()
                        .gap_2()
                        .rounded_md()
                        .text_sm()
                        .text_color(color(TEXT_MUTED))
                        .when(position == picker.selected, |this| {
                            this.bg(accent_gradient_alpha(0.18))
                        })
                        .hover(|style| style.bg(color(BG_HOVER)))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                                cx.stop_propagation();
                                window.prevent_default();
                                this.pick(&value, window, cx);
                            }),
                        )
                        .map(|this| match &choice {
                            Choice::Clear => this.child("Limpar"),
                            Choice::Pick(value) => this.child(option_chip(&options, value)),
                            Choice::Create(value) => {
                                this.child("Criar").child(option_chip(&options, value))
                            }
                        })
                })
                .collect::<Vec<_>>();
            v_flex()
                .id("cell-options")
                .max_h(px(240.))
                .overflow_y_scroll()
                .children(items)
                .into_any_element()
        };
        popover("cell-picker", px(240.))
            .top(px(28.))
            .left_0()
            .on_mouse_down(
                MouseButton::Left,
                // O clique não chega à célula, que reabriria o seletor.
                cx.listener(|_, _: &MouseDownEvent, _, cx| cx.stop_propagation()),
            )
            .on_mouse_down_out(cx.listener(|this, _: &MouseDownEvent, _, cx| {
                this.cell_picker = None;
                cx.notify();
            }))
            .child(
                Input::new(&picker.input)
                    .id("cell-picker-input")
                    .xsmall()
                    .text_sm(),
            )
            .child(body)
            .map(|this| gpui_kit::deferred(this).with_priority(2))
            .into_any_element()
    }

    fn render_date_picker(&self, picker: &CellPicker, cx: &mut Context<Self>) -> AnyElement {
        let chosen = Date::parse(&picker.input.read(cx).value());
        let today = today();
        let arrow = |name: &'static str, icon: IconName, delta: i32| {
            div()
                .id(name)
                .test_support()
                .p_1()
                .rounded_md()
                .cursor_pointer()
                .hover(|style| style.bg(color(BG_HOVER)))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        window.prevent_default();
                        if let Some(picker) = &mut this.cell_picker {
                            picker.month = picker.month.shift_month(delta);
                            cx.notify();
                        }
                    }),
                )
                .child(Icon::new(icon).xsmall())
        };
        let day_cell = || {
            div()
                .flex_1()
                .h(px(26.))
                .flex()
                .items_center()
                .justify_center()
                .rounded_md()
                .text_xs()
        };
        let weeks = picker.month.weeks().into_iter().map(|week| {
            h_flex().children(week.into_iter().map(|day| {
                match day {
                    None => day_cell().into_any_element(),
                    Some(day) => day_cell()
                        .id(SharedString::from(format!("pick-{}", day.iso())))
                        .test_support()
                        .cursor_pointer()
                        .text_color(color(if day == today {
                            ACCENT_VIOLET_SOFT
                        } else {
                            TEXT_SECONDARY
                        }))
                        .hover(|style| style.bg(color(BG_HOVER)))
                        .when(chosen == Some(day), |this| {
                            this.bg(accent_gradient()).text_color(gpui_kit::white())
                        })
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                                cx.stop_propagation();
                                window.prevent_default();
                                this.pick(&day.iso(), window, cx);
                            }),
                        )
                        .child(day.day().to_string())
                        .into_any_element(),
                }
            }))
        });
        let action = |name: &'static str, label: &'static str, value: String| {
            div()
                .id(name)
                .test_support()
                .px_2()
                .py_0p5()
                .rounded_md()
                .text_xs()
                .text_color(color(TEXT_MUTED))
                .cursor_pointer()
                .hover(|style| style.bg(color(BG_HOVER)).text_color(color(TEXT_PRIMARY)))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        window.prevent_default();
                        this.pick(&value, window, cx);
                    }),
                )
                .child(label)
        };
        v_flex()
            .gap_0p5()
            .child(
                h_flex()
                    .px_1()
                    .justify_between()
                    .text_xs()
                    .text_color(color(TEXT_SECONDARY))
                    .child(arrow("picker-previous", IconName::ChevronLeft, -1))
                    .child(picker.month.month_label())
                    .child(arrow("picker-next", IconName::ChevronRight, 1)),
            )
            .child(
                h_flex().children(
                    ["D", "S", "T", "Q", "Q", "S", "S"]
                        .map(|name| day_cell().text_color(color(TEXT_FAINT)).child(name)),
                ),
            )
            .children(weeks)
            .child(
                h_flex()
                    .justify_between()
                    .child(action("pick-today", "Hoje", today.iso()))
                    .child(action("pick-clear", "Limpar", String::new())),
            )
            .into_any_element()
    }
}
