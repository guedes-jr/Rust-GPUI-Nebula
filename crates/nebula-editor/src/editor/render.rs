//! Desenho das linhas de bloco e da página.

use super::*;

impl PageEditor {
    /// A linha do bloco com a alça de arrastar à esquerda e as faixas que
    /// recebem um bloco arrastado (metade de cima: antes; de baixo: depois;
    /// a faixa da direita: numa coluna ao lado).
    pub(super) fn render_frame(
        &self,
        index: usize,
        number: Option<u32>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let block = &self.rows[index].block;
        let id = block.id;
        let style = self.text_style(block);
        let top = if block.kind == BlockKind::Divider {
            px(12. - 10.)
        } else {
            px(2. + style.space_above + (style.line_height - 20.) / 2.)
        };
        // A alça fica ao lado da tarefa, não da barra de progresso.
        let top = if self.progress.contains_key(&id) {
            top + px(outline::PROGRESS_HEIGHT)
        } else {
            top
        };
        let group = SharedString::from(format!("block-group-{index}"));
        let label: SharedString = match block.kind {
            BlockKind::Divider => "Divisória".into(),
            BlockKind::Toc => "Sumário".into(),
            _ if block.text.is_empty() => "Bloco vazio".into(),
            _ => block
                .text
                .lines()
                .next()
                .unwrap_or_default()
                .to_string()
                .into(),
        };

        let handle = div()
            .id(("drag", index))
            .test_support()
            .absolute()
            .left(px(block.indent as f32 * INDENT_WIDTH + 4.))
            .top(top)
            .size(px(20.))
            .flex()
            .items_center()
            .justify_center()
            .rounded_sm()
            .opacity(0.)
            .group_hover(group.clone(), |style| style.opacity(1.))
            .text_color(color(TEXT_FAINT))
            .cursor_grab()
            .hover(|style| style.bg(color(BG_HOVER)).text_color(color(TEXT_SECONDARY)))
            .on_drag(DraggedBlock { id, label }, |dragged, _, _, cx| {
                cx.new(|_| dragged.clone())
            })
            // Clicar na alça seleciona o bloco; com ⇧, estende a seleção.
            .on_click(
                cx.listener(move |this, event: &gpui_kit::ClickEvent, window, cx| {
                    let anchor = match (this.block_selection, event.modifiers().shift) {
                        (Some((anchor, _)), true) => anchor,
                        _ => index,
                    };
                    this.select_blocks(anchor, index, window, cx);
                }),
            )
            .child(Icon::new(gpui_kit::assets::IconName::GripVertical).xsmall());

        let row = self.render_row(index, number, cx);
        let zone = |name: &'static str, after: bool| {
            div()
                .id((name, index))
                .test_support()
                .absolute()
                .left(px(HANDLE_GUTTER))
                .right(gpui_kit::relative(BESIDE_ZONE))
                .h(gpui_kit::relative(0.5))
                .on_drop(
                    cx.listener(move |this, dragged: &DraggedBlock, window, cx| {
                        this.drop_block(dragged.id, id, after, window, cx)
                    }),
                )
                // Arquivos soltos do Finder entram antes ou depois deste bloco.
                .on_drop(cx.listener(move |this, paths: &ExternalPaths, window, cx| {
                    cx.stop_propagation();
                    let placement = if after {
                        Placement::After(id)
                    } else {
                        Placement::Before(id)
                    };
                    this.drop_paths(paths, placement, window, cx)
                }))
        };
        let line = color(ACCENT_VIOLET);

        div()
            .id(("frame", index))
            .test_support()
            .group(group)
            .relative()
            // Sem largura fixa: a margem negativa estica o bloco para a esquerda
            // e a borda direita continua na margem da página.
            .ml(px(-HANDLE_GUTTER))
            .pl(px(HANDLE_GUTTER))
            // ⇧+clique noutro bloco seleciona do bloco atual até ele.
            .capture_any_mouse_down(cx.listener(
                move |this, event: &gpui_kit::MouseDownEvent, window, cx| {
                    if event.button != gpui_kit::MouseButton::Left || !event.modifiers.shift {
                        return;
                    }
                    let anchor = match this.block_selection {
                        Some((anchor, _)) => Some(anchor),
                        None => this.focused.and_then(|id| this.row_index(id)),
                    };
                    if let Some(anchor) = anchor
                        && (anchor != index || this.block_selection.is_some())
                    {
                        cx.stop_propagation();
                        this.select_blocks(anchor, index, window, cx);
                    }
                },
            ))
            .when(self.is_block_selected(index), |this| {
                this.child(
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .left(px(HANDLE_GUTTER - 6.))
                        .right(px(-6.))
                        .rounded_md()
                        .bg(accent_gradient_alpha(0.14)),
                )
            })
            .child(handle)
            .child(row)
            .child(
                div()
                    .id(("drop-beside", index))
                    .test_support()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .right_0()
                    .w(gpui_kit::relative(BESIDE_ZONE))
                    .on_drop(
                        cx.listener(move |this, dragged: &DraggedBlock, window, cx| {
                            this.drop_beside(dragged.id, id, window, cx)
                        }),
                    )
                    .on_drop(cx.listener(move |this, paths: &ExternalPaths, window, cx| {
                        cx.stop_propagation();
                        this.drop_paths(paths, Placement::After(id), window, cx)
                    }))
                    .drag_over::<DraggedBlock>(move |style, dragged, _, _| {
                        if dragged.id == id {
                            style
                        } else {
                            style.border_r_2().border_color(line)
                        }
                    }),
            )
            .child(
                zone("drop-before", false)
                    .top_0()
                    .drag_over::<DraggedBlock>(move |style, _, _, _| {
                        style.border_t_2().border_color(line)
                    })
                    .drag_over::<ExternalPaths>(move |style, _, _, _| {
                        style.border_t_2().border_color(line)
                    }),
            )
            .child(
                zone("drop-after", true)
                    .bottom_0()
                    .drag_over::<DraggedBlock>(move |style, _, _, _| {
                        style.border_b_2().border_color(line)
                    })
                    .drag_over::<ExternalPaths>(move |style, _, _, _| {
                        style.border_b_2().border_color(line)
                    }),
            )
            .into_any_element()
    }

    pub(super) fn render_row(
        &self,
        index: usize,
        number: Option<u32>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let row = &self.rows[index];
        let block = &row.block;
        let id = block.id;
        let indent = px(block.indent as f32 * INDENT_WIDTH);

        if block.kind == BlockKind::Table {
            return self.render_table(index, cx);
        }
        if block.kind == BlockKind::File {
            return h_flex()
                .id(("block", index))
                .test_support()
                .pl(indent)
                .py_1()
                .child(self.render_file(index))
                .into_any_element();
        }
        if block.kind == BlockKind::Divider {
            return div()
                .id(("block", index))
                .test_support()
                .pl(indent)
                .py_3()
                .child(div().h(px(1.)).w_full().bg(color(BORDER)))
                .into_any_element();
        }

        if block.kind == BlockKind::Toc {
            return div()
                .id(("block", index))
                .test_support()
                .w_full()
                .pl(indent)
                .py_1()
                .child(self.render_toc(index, cx))
                .into_any_element();
        }

        let style = self.text_style(block);
        // Menus abrem logo abaixo da primeira linha do bloco.
        let row_height = style.line_height + style.space_above;
        // XSmall é o menor padding interno do campo (4px dos lados, 0 em cima e
        // embaixo); a margem negativa alinha o texto com o título da página.
        let lines = row.input.display_rows(cx).max(row.input.line_count(cx));
        let collapsible = lines > CODE_COLLAPSED_LINES;
        let expanded = self.expanded_code.contains(&id);
        let text: AnyElement = match &row.input {
            Field::Text(state) => Textarea::new(state)
                .appearance(false)
                .xsmall()
                .p_0()
                .w_full()
                .text_size(px(style.size))
                .line_height(px(style.line_height))
                .font_weight(style.weight)
                .text_color(color(if block.checked {
                    TEXT_FAINT
                } else {
                    style.color
                }))
                .into_any_element(),
            Field::Code(state) => {
                let visible = if collapsible && !expanded {
                    CODE_COLLAPSED_LINES
                } else {
                    lines
                };
                Editor::new(state)
                    .appearance(false)
                    .xsmall()
                    .w_full()
                    .h(px(visible as f32 * CODE_LINE_HEIGHT + 4.))
                    .font_family(MONO_FONT)
                    .text_size(px(13.))
                    .line_height(px(CODE_LINE_HEIGHT))
                    .text_color(color(TEXT_PRIMARY))
                    .into_any_element()
            }
            // Não acontece (o campo é criado antes de desenhar), mas o texto
            // aparece mesmo assim.
            Field::Pending { text, .. } => div()
                .text_size(px(style.size))
                .line_height(px(style.line_height))
                .child(text.clone())
                .into_any_element(),
        };

        let marker: Option<AnyElement> = match block.kind {
            BlockKind::Bullet => Some(
                marker_box(style.line_height)
                    .text_color(color(TEXT_MUTED))
                    .child(["•", "◦", "▪"][block.indent as usize % 3])
                    .into_any_element(),
            ),
            BlockKind::Numbered => Some(
                marker_box(style.line_height)
                    .text_color(color(TEXT_MUTED))
                    .child(format!("{}.", number.unwrap_or(1)))
                    .into_any_element(),
            ),
            BlockKind::Toggle => Some(
                marker_box(style.line_height)
                    .child(
                        div()
                            .id(("toggle-arrow", index))
                            .test_support()
                            .size(px(20.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_sm()
                            .cursor_pointer()
                            .text_color(color(TEXT_MUTED))
                            .hover(|style| {
                                style.bg(color(BG_HOVER)).text_color(color(TEXT_PRIMARY))
                            })
                            .on_mouse_down(
                                gpui_kit::MouseButton::Left,
                                cx.listener(
                                    move |this, _: &gpui_kit::MouseDownEvent, window, cx| {
                                        cx.stop_propagation();
                                        this.toggle_collapsed(id, window, cx);
                                    },
                                ),
                            )
                            .child(toggle_triangle(block.collapsed)),
                    )
                    .into_any_element(),
            ),
            BlockKind::Todo => Some(
                marker_box(style.line_height)
                    .child(
                        div()
                            .id(("todo", index))
                            .test_support()
                            .size(px(16.))
                            .rounded(px(4.))
                            .border_1()
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .map(|this| {
                                if block.checked {
                                    this.border_color(color(ACCENT_VIOLET))
                                        .bg(accent_gradient())
                                        .text_color(gpui_kit::white())
                                        .child(Icon::new(IconName::Check).xsmall())
                                } else {
                                    this.border_color(color(BORDER_STRONG))
                                        .hover(|style| style.border_color(color(ACCENT_VIOLET)))
                                }
                            })
                            .on_click(
                                cx.listener(move |this, _, _, cx| this.toggle_checked(id, cx)),
                            ),
                    )
                    .into_any_element(),
            ),
            _ => None,
        };

        let content = div().flex_1().min_w_0().ml(px(-TEXTAREA_INSET)).child(text);
        let body: AnyElement = match block.kind {
            BlockKind::Quote => h_flex()
                .flex_1()
                .items_stretch()
                .gap_3()
                .child(
                    div()
                        .w(px(3.))
                        .flex_none()
                        .rounded_full()
                        .bg(accent_gradient()),
                )
                .child(content)
                .into_any_element(),
            BlockKind::Callout => {
                self.render_callout(index, style.line_height, content.into_any_element(), cx)
            }
            BlockKind::Code => v_flex()
                .flex_1()
                .min_w_0()
                .relative()
                .group(format!("code-{index}"))
                .rounded_lg()
                .bg(color(BG_SURFACE))
                .child(self.render_code_header(index, block, cx))
                .child(
                    // O editor de código pinta um pouco além da altura pedida.
                    div()
                        .pl_2()
                        .pr(px(22.))
                        .pt_1()
                        .pb(px(22.))
                        .overflow_hidden()
                        .child(content),
                )
                .children(self.render_diagram(index, block, cx))
                .when(collapsible, |this| {
                    this.child(
                        div()
                            .id(("code-expand", index))
                            .test_support()
                            .px_3()
                            .py_1p5()
                            .border_t_1()
                            .border_color(color(BORDER_SUBTLE))
                            .text_xs()
                            .text_color(color(TEXT_MUTED))
                            .cursor_pointer()
                            .hover(|style| style.text_color(color(TEXT_PRIMARY)))
                            .on_mouse_down(
                                gpui_kit::MouseButton::Left,
                                cx.listener(move |this, _: &gpui_kit::MouseDownEvent, _, cx| {
                                    cx.stop_propagation();
                                    this.toggle_code_expanded(id, cx);
                                }),
                            )
                            .child(if expanded {
                                "Recolher".to_string()
                            } else {
                                format!("Mostrar todas as {lines} linhas")
                            }),
                    )
                })
                .when(self.language_picker == Some(id), |this| {
                    this.child(self.render_language_picker(id, &block.lang, cx))
                })
                .into_any_element(),
            BlockKind::Image => self.render_image(index, content.into_any_element(), cx),
            _ => content.into_any_element(),
        };

        let line =
            h_flex()
                .id(("block", index))
                .test_support()
                .w_full()
                .items_start()
                .pl(indent)
                .py_0p5()
                .pt(px(2. + style.space_above))
                .gap_1()
                .capture_action(cx.listener(move |this, action: &Enter, window, cx| {
                    this.on_enter(id, action, window, cx)
                }))
                .capture_action(cx.listener(move |this, _: &Backspace, window, cx| {
                    this.on_backspace(id, window, cx)
                }))
                .capture_action(cx.listener(move |this, _: &IndentInline, window, cx| {
                    this.on_indent(id, 1, window, cx)
                }))
                .capture_action(cx.listener(move |this, _: &OutdentInline, window, cx| {
                    this.on_indent(id, -1, window, cx)
                }))
                .capture_action(cx.listener(|_, _: &Indent, _, cx| {
                    cx.stop_propagation();
                    cx.emit(EditorEvent::NavigateForward);
                }))
                .capture_action(cx.listener(|_, _: &Outdent, _, cx| {
                    cx.stop_propagation();
                    cx.emit(EditorEvent::NavigateBack);
                }))
                .capture_action(cx.listener(move |this, _: &MoveUp, window, cx| {
                    this.on_vertical(id, -1, window, cx)
                }))
                .capture_action(cx.listener(move |this, _: &MoveDown, window, cx| {
                    this.on_vertical(id, 1, window, cx)
                }))
                .capture_action(cx.listener(move |this, _: &MoveLeft, window, cx| {
                    this.on_horizontal(id, -1, window, cx)
                }))
                .capture_action(cx.listener(move |this, _: &MoveRight, window, cx| {
                    this.on_horizontal(id, 1, window, cx)
                }))
                .capture_action(cx.listener(move |this, _: &Escape, window, cx| {
                    if this.slash.as_ref().is_some_and(|menu| menu.block == id) {
                        cx.stop_propagation();
                        this.slash = None;
                        cx.notify();
                    } else if this.link_menu.as_ref().is_some_and(|menu| menu.block == id) {
                        cx.stop_propagation();
                        this.link_menu = None;
                        cx.notify();
                    } else if this.link_edit.is_none() {
                        // Esc num bloco seleciona o bloco inteiro.
                        cx.stop_propagation();
                        this.select_blocks(index, index, window, cx);
                    }
                }))
                .capture_action(
                    cx.listener(move |this, _: &Paste, window, cx| this.on_paste(id, window, cx)),
                )
                .capture_action(cx.listener(move |this, _: &SelectAll, window, cx| {
                    // ⌘A com o texto todo já selecionado seleciona todos os blocos.
                    let Some(row) = this.row(id) else {
                        return;
                    };
                    let range = row.input.selected_range(cx);
                    if range == (0..row.block.text.len()) {
                        cx.stop_propagation();
                        let last = this.rows.len().saturating_sub(1);
                        this.select_blocks(0, last, window, cx);
                    }
                }))
                .capture_action(cx.listener(
                    move |this, _: &gpui_kit::base::actions::SelectUp, window, cx| {
                        this.on_shift_vertical(id, index, -1, window, cx)
                    },
                ))
                .capture_action(cx.listener(
                    move |this, _: &gpui_kit::base::actions::SelectDown, window, cx| {
                        this.on_shift_vertical(id, index, 1, window, cx)
                    },
                ))
                .relative()
                .children(marker)
                .child(body)
                .when(self.link_menu_open_in(id), |this| {
                    this.child(self.render_link_menu(row_height + 6., cx))
                })
                .when(self.slash_open_in(id), |this| {
                    this.child(self.render_slash_menu(row_height + 6., cx))
                })
                .when(
                    self.selection
                        .as_ref()
                        .is_some_and(|(block, _)| *block == id)
                        || self.link_edit.as_ref().is_some_and(|edit| edit.block == id),
                    |this| this.child(self.render_format_bar(row_height + 6., cx)),
                )
                .when_some(
                    self.cursor_link
                        .clone()
                        .filter(|(block, _, _)| *block == id && self.selection.is_none()),
                    |this, (_, range, url)| {
                        this.child(self.render_link_chip(id, range, url, row_height + 6., cx))
                    },
                );
        match self.render_progress(index) {
            Some(progress) => v_flex()
                .w_full()
                .child(div().pl(indent).child(progress))
                .child(line)
                .into_any_element(),
            None => line.into_any_element(),
        }
    }
}

impl Render for PageEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.track_viewport(window, cx);
        let lightbox = self.render_lightbox(window, cx);
        // Numeração das listas: conta por nível; outro tipo de bloco no mesmo
        // nível (ou acima) recomeça a contagem.
        let mut counters: Vec<u32> = Vec::new();
        let mut column = None;
        let numbers: Vec<Option<u32>> = self
            .rows
            .iter()
            .map(|row| {
                if row.block.column != column {
                    // Cada coluna numera as listas dela.
                    column = row.block.column;
                    counters.clear();
                }
                let level = row.block.indent as usize;
                if row.block.kind == BlockKind::Numbered {
                    counters.truncate(level + 1);
                    counters.resize(level + 1, 0);
                    counters[level] += 1;
                    Some(counters[level])
                } else {
                    counters.truncate(level);
                    None
                }
            })
            .collect();

        self.numbers = numbers;
        self.hidden = self.hidden_rows();
        if self.group_of.len() != self.rows.len() {
            self.refresh_layout();
        }
        // Criar ou desfazer colunas muda a largura (e a altura) de tudo.
        let width = self.page_width();
        if width != self.laid_width {
            self.laid_width = width;
            self.list_state.remeasure();
        }
        let render_item =
            cx.processor(|this, ix: usize, window, cx| this.render_item(ix, window, cx));

        v_flex()
            .id("page-editor")
            .test_support()
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, _| this.drag_select = None),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    // O item 0 da lista é o topo da página.
                    let last = this.list_state.bounds_for_item(this.rows.len());
                    if !event.modifiers.shift
                        && last.is_some_and(|last| event.position.y > last.bottom())
                    {
                        // Sem isto o foco iria para a página, não para o texto.
                        window.prevent_default();
                        this.continue_at_end(window, cx);
                    }
                }),
            )
            .key_context(if self.block_selection.is_some() {
                // Mais fundo que o Root: Tab indenta em vez de passar o foco.
                concat!("PageEditor", " ", "BlockSelection")
            } else {
                crate::EDITOR_CONTEXT
            })
            .capture_action(cx.listener(|this, _: &Escape, _, cx| {
                if this.lightbox.take().is_some() {
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            // Arquivos soltos fora dos blocos vão para o fim da página.
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                this.drop_paths(paths, Placement::End, window, cx)
            }))
            .on_action(cx.listener(|this, _: &crate::IndentBlocks, window, cx| {
                this.indent_selection(1, window, cx)
            }))
            .on_action(cx.listener(|this, _: &crate::OutdentBlocks, window, cx| {
                this.indent_selection(-1, window, cx)
            }))
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::on_selection_key))
            .size_full()
            .font_family(self.font_family.clone())
            .on_action(
                cx.listener(|this, _: &ToggleBold, _, cx| this.toggle_format(Mark::Bold, cx)),
            )
            .on_action(
                cx.listener(|this, _: &ToggleItalic, _, cx| this.toggle_format(Mark::Italic, cx)),
            )
            .on_action(
                cx.listener(|this, _: &ToggleCode, _, cx| this.toggle_format(Mark::Code, cx)),
            )
            .on_action(
                cx.listener(|this, _: &ToggleStrike, _, cx| this.toggle_format(Mark::Strike, cx)),
            )
            .on_action(cx.listener(|this, _: &EditLink, window, cx| this.edit_link(window, cx)))
            .capture_action(
                cx.listener(|this, _: &Undo, window, cx| this.undo_or_redo(false, window, cx)),
            )
            .capture_action(
                cx.listener(|this, _: &Redo, window, cx| this.undo_or_redo(true, window, cx)),
            )
            .child(list(self.list_state.clone(), render_item).size_full())
            .children(lightbox)
    }
}

pub(super) fn row_kind_is_paragraph(doc: &PageDoc, id: BlockId) -> bool {
    doc.block(id)
        .is_some_and(|block| block.kind == BlockKind::Paragraph)
}

/// O triângulo de um toggle: para baixo aberto, para a direita recolhido.
fn toggle_triangle(collapsed: bool) -> impl IntoElement {
    gpui_kit::canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let at = |x: f32, y: f32| {
                bounds.origin + gpui_kit::point(bounds.size.width * x, bounds.size.height * y)
            };
            let corners = if collapsed {
                [at(0.15, 0.), at(0.95, 0.5), at(0.15, 1.)]
            } else {
                [at(0., 0.15), at(1., 0.15), at(0.5, 0.95)]
            };
            let mut path = gpui_kit::PathBuilder::fill();
            path.move_to(corners[0]);
            path.line_to(corners[1]);
            path.line_to(corners[2]);
            path.close();
            if let Ok(path) = path.build() {
                window.paint_path(path, color(TEXT_SECONDARY));
            }
        },
    )
    .size(px(10.))
}

pub(super) fn marker_box(line_height: f32) -> gpui_kit::Div {
    div()
        .w(px(22.))
        .h(px(line_height))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
}

/// Tipografia de cada tipo de bloco.
pub(super) struct TextStyle {
    pub(super) size: f32,
    pub(super) line_height: f32,
    pub(super) weight: FontWeight,
    pub(super) color: u32,
    pub(super) space_above: f32,
}

impl TextStyle {
    pub(super) fn scaled(self, scale: f32) -> Self {
        Self {
            size: (self.size * scale).round(),
            line_height: (self.line_height * scale).round(),
            space_above: (self.space_above * scale).round(),
            ..self
        }
    }

    pub(super) fn of(block: &Block) -> Self {
        let body = Self {
            size: 15.,
            line_height: 26.,
            weight: FontWeight::NORMAL,
            color: TEXT_PRIMARY,
            space_above: 0.,
        };
        // Um título recolhível tem o tamanho do título do nível dele.
        let kind = match block.heading_level() {
            Some(1) => BlockKind::Heading1,
            Some(2) => BlockKind::Heading2,
            Some(3) => BlockKind::Heading3,
            _ => block.kind,
        };
        match kind {
            BlockKind::Heading1 => Self {
                size: 30.,
                line_height: 38.,
                weight: FontWeight::BOLD,
                space_above: 18.,
                ..body
            },
            BlockKind::Heading2 => Self {
                size: 23.,
                line_height: 31.,
                weight: FontWeight::SEMIBOLD,
                space_above: 14.,
                ..body
            },
            BlockKind::Heading3 => Self {
                size: 18.,
                line_height: 27.,
                weight: FontWeight::SEMIBOLD,
                space_above: 8.,
                ..body
            },
            BlockKind::Quote => Self {
                color: TEXT_SECONDARY,
                ..body
            },
            BlockKind::Image => Self {
                size: 13.,
                line_height: 20.,
                color: TEXT_MUTED,
                ..body
            },
            BlockKind::Code => Self {
                size: 13.,
                line_height: 21.,
                space_above: 4.,
                ..body
            },
            _ => body,
        }
    }
}

/// Texto de ajuda de um bloco vazio. Parágrafos só mostram com o foco, para a
/// página não ficar cheia de dicas.
pub(super) fn placeholder(kind: BlockKind, focused: bool) -> &'static str {
    match kind {
        BlockKind::Heading1 => "Título 1",
        BlockKind::Heading2 => "Título 2",
        BlockKind::Heading3 => "Título 3",
        BlockKind::Bullet | BlockKind::Numbered => "Item",
        BlockKind::Todo => "Tarefa",
        BlockKind::Quote => "Citação",
        BlockKind::Callout => "Destaque",
        BlockKind::Toggle => "Lista recolhível",
        BlockKind::Code => "Código",
        BlockKind::Paragraph if focused => "Escreva, ou digite / para escolher o tipo de bloco",
        BlockKind::Image if focused => "Escreva uma legenda",
        BlockKind::Paragraph
        | BlockKind::Divider
        | BlockKind::Image
        | BlockKind::File
        | BlockKind::Table
        | BlockKind::Toc => "",
    }
}
