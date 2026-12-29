//! Blocos de código: nome de arquivo, linguagem, quebra de linha, copiar e
//! recolher blocos longos.

use super::*;

/// Abaixo desta largura, o cabeçalho do código usa rótulos curtos.
const COMPACT_HEADER: f32 = 480.;

impl PageEditor {
    // Blocos de código

    /// Um campo auxiliar (link, nome de arquivo, menu de tabela) está aberto: as teclas são dele.
    pub(super) fn side_input_open(&self) -> bool {
        self.link_edit.is_some()
            || self.filename_edit.is_some()
            || self.cell_picker.is_some()
            || self.column_menu.is_some()
            || self.flow.as_ref().is_some_and(|flow| flow.typing)
    }

    pub(super) fn edit_filename(
        &mut self,
        id: BlockId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let current = self
            .row(id)
            .map(|row| row.block.filename.clone())
            .unwrap_or_default();
        let input = cx.new(|cx| {
            let mut state = InputState::new(window, cx).placeholder("src/main.rs");
            state.set_value(current, window, cx);
            state
        });
        let subscription = cx.subscribe_in(
            &input,
            window,
            move |this, input, event, window, cx| match event {
                InputEvent::PressEnter { .. } | InputEvent::Blur => {
                    let name = input.read(cx).value().to_string();
                    this.finish_filename(id, name, window, cx);
                }
                InputEvent::Change | InputEvent::Focus => {}
            },
        );
        input.update(cx, |input, cx| {
            input.focus(window, cx);
            input.select_all(window, cx);
        });
        self.filename_edit = Some((id, input, subscription));
        cx.notify();
    }

    pub(super) fn finish_filename(
        &mut self,
        id: BlockId,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.filename_edit.take().is_none() {
            return;
        }
        if self.doc.set_filename(id, &name).is_ok()
            && let Some(index) = self.row_index(id)
        {
            self.rows[index].block.filename = name.trim().to_string();
            self.changed(cx);
        }
        self.focus_block(id, None, window, cx);
        cx.notify();
    }

    pub(super) fn paragraph_after(
        &mut self,
        id: BlockId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.doc.checkpoint();
        if let Ok(new) = self.doc.insert_after(id, BlockKind::Paragraph, "") {
            self.doc.checkpoint();
            self.sync(window, cx);
            self.focus_block(new, Some(0), window, cx);
            self.changed(cx);
        }
    }

    pub(super) fn set_code_language(
        &mut self,
        id: BlockId,
        language: &str,
        cx: &mut Context<Self>,
    ) {
        self.language_picker = None;
        if self.doc.set_lang(id, language).is_ok()
            && let Some(index) = self.row_index(id)
        {
            self.rows[index].block.lang = language.to_string();
            self.rows[index].input.set_language(language, cx);
            self.changed(cx);
        }
    }

    pub(super) fn toggle_code_wrap(
        &mut self,
        id: BlockId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(index) = self.row_index(id) else {
            return;
        };
        let wrap = !self.rows[index].block.wrap;
        if self.doc.set_wrap(id, wrap).is_ok() {
            self.rows[index].block.wrap = wrap;
            self.rows[index].input.set_soft_wrap(wrap, window, cx);
            self.changed(cx);
        }
    }

    pub(super) fn copy_code(&mut self, id: BlockId, cx: &mut Context<Self>) {
        let Some(row) = self.row(id) else {
            return;
        };
        cx.write_to_clipboard(ClipboardItem::new_string(row.block.text.clone()));
        self.copied = Some(id);
        self.copied_reset = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(1500))
                .await;
            this.update(cx, |this, cx| {
                this.copied = None;
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    pub(super) fn toggle_code_expanded(&mut self, id: BlockId, cx: &mut Context<Self>) {
        if !self.expanded_code.remove(&id) {
            self.expanded_code.insert(id);
        }
        cx.notify();
    }

    pub(super) fn render_code_header(
        &self,
        index: usize,
        block: &Block,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let id = block.id;
        let button = |name: &'static str| {
            h_flex()
                .id((name, index))
                .test_support()
                .h(px(22.))
                .px_1p5()
                .gap_1()
                .rounded_md()
                .cursor_pointer()
                .text_color(color(TEXT_MUTED))
                .hover(|style| style.bg(color(BG_HOVER)).text_color(color(TEXT_PRIMARY)))
        };
        let copied = self.copied == Some(id);
        // Os botões aparecem com o mouse sobre o bloco, ou enquanto em uso.
        let in_use = copied
            || self.language_picker == Some(id)
            || matches!(&self.filename_edit, Some((editing, _, _)) if *editing == id);
        let quiet = move |this: gpui_kit::Div| {
            this.when(!in_use, |this| {
                this.opacity(0.)
                    .group_hover(format!("code-{index}"), |style| style.opacity(1.))
            })
        };
        let named = !block.filename.is_empty();
        // Numa coluna estreita os rótulos encurtam para caber numa linha só.
        let compact = self.content_width(index) < COMPACT_HEADER;
        h_flex()
            // Numa coluna estreita os botões descem para uma segunda linha.
            .flex_wrap()
            .px_2()
            .py_1()
            .gap_1()
            .text_xs()
            .child(
                quiet(div()).child(
                    button("code-language")
                        .on_mouse_down(
                            gpui_kit::MouseButton::Left,
                            cx.listener(move |this, _: &gpui_kit::MouseDownEvent, _, cx| {
                                cx.stop_propagation();
                                this.language_picker =
                                    (this.language_picker != Some(id)).then_some(id);
                                cx.notify();
                            }),
                        )
                        .child(div().size(px(8.)).rounded_full().bg(accent_gradient()))
                        .child(language_label(&block.lang).to_string())
                        .child(Icon::new(IconName::ChevronDown).xsmall()),
                ),
            )
            // Um nome de arquivo preenchido fica sempre à vista.
            .child(
                (if named { div() } else { quiet(div()) }).child(match &self.filename_edit {
                    Some((editing, input, _)) if *editing == id => div()
                        .w(px(220.))
                        .capture_action(cx.listener(move |this, _: &Escape, window, cx| {
                            cx.stop_propagation();
                            let name = this
                                .row(id)
                                .map(|row| row.block.filename.clone())
                                .unwrap_or_default();
                            this.finish_filename(id, name, window, cx);
                        }))
                        .child(
                            Input::new(input)
                                .id("code-filename-input")
                                .xsmall()
                                .font_family(MONO_FONT)
                                .text_xs(),
                        )
                        .into_any_element(),
                    _ => button("code-filename")
                        .font_family(MONO_FONT)
                        .when(block.filename.is_empty(), |this| {
                            this.text_color(color(TEXT_FAINT))
                        })
                        .on_mouse_down(
                            gpui_kit::MouseButton::Left,
                            cx.listener(move |this, _: &gpui_kit::MouseDownEvent, window, cx| {
                                cx.stop_propagation();
                                this.edit_filename(id, window, cx);
                            }),
                        )
                        .child(if block.filename.is_empty() {
                            if compact {
                                "+ nome"
                            } else {
                                "+ nome do arquivo"
                            }
                            .to_string()
                        } else {
                            block.filename.clone()
                        })
                        .into_any_element(),
                }),
            )
            .child(div().flex_1())
            .child(
                quiet(h_flex().gap_1())
                    .child(
                        button("code-ai")
                            .on_mouse_down(
                                gpui_kit::MouseButton::Left,
                                cx.listener(move |this, _: &gpui_kit::MouseDownEvent, _, cx| {
                                    cx.stop_propagation();
                                    this.ask_ai_about_code(id, cx);
                                }),
                            )
                            .child("✨ IA"),
                    )
                    .child(
                        button("code-wrap")
                            .when(block.wrap, |this| this.text_color(color(TEXT_PRIMARY)))
                            .on_mouse_down(
                                gpui_kit::MouseButton::Left,
                                cx.listener(
                                    move |this, _: &gpui_kit::MouseDownEvent, window, cx| {
                                        cx.stop_propagation();
                                        this.toggle_code_wrap(id, window, cx);
                                    },
                                ),
                            )
                            .child(if block.wrap {
                                "Sem quebra"
                            } else {
                                if compact { "Quebrar" } else { "Quebrar linhas" }
                            }),
                    )
                    .child(
                        button("code-copy")
                            .when(copied, |this| this.text_color(color(SUCCESS)))
                            .on_mouse_down(
                                gpui_kit::MouseButton::Left,
                                cx.listener(move |this, _: &gpui_kit::MouseDownEvent, _, cx| {
                                    cx.stop_propagation();
                                    this.copy_code(id, cx);
                                }),
                            )
                            .child(
                                Icon::new(if copied {
                                    IconName::Check
                                } else {
                                    IconName::Copy
                                })
                                .xsmall(),
                            )
                            .when(!compact, |this| {
                                this.child(if copied { "Copiado" } else { "Copiar" })
                            }),
                    ),
            )
    }

    pub(super) fn render_language_picker(
        &self,
        id: BlockId,
        current: &str,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let items: Vec<AnyElement> = LANGUAGES
            .iter()
            .enumerate()
            .map(|(index, language)| {
                let active = language.id == nebula_model::code::normalize_language(current);
                let lang = language.id;
                div()
                    .id(("language-item", index))
                    .test_support()
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .text_sm()
                    .cursor_pointer()
                    .text_color(color(if active { TEXT_PRIMARY } else { TEXT_SECONDARY }))
                    .when(active, |this| this.bg(accent_gradient_alpha(0.18)))
                    .hover(|style| style.bg(color(BG_HOVER)))
                    .on_mouse_down(
                        gpui_kit::MouseButton::Left,
                        cx.listener(move |this, _: &gpui_kit::MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            this.set_code_language(id, lang, cx);
                        }),
                    )
                    .child(language.label)
                    .into_any_element()
            })
            .collect();
        gpui_kit::deferred(
            v_flex()
                .id("language-picker")
                .test_support()
                .absolute()
                .top(px(30.))
                .left(px(4.))
                .w(px(180.))
                .max_h(px(300.))
                .overflow_y_scroll()
                .p_1()
                .rounded_lg()
                .border_1()
                .border_color(color(BORDER))
                .bg(color(BG_ELEVATED))
                .shadow_lg()
                .occlude()
                .font_family(nebula_theme::UI_FONT)
                .children(items),
        )
        .with_priority(1)
    }
}
