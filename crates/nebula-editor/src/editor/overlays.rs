//! Menus flutuantes do editor: slash menu, barra de formatação e o chip de link.

use super::*;

impl PageEditor {
    pub(super) fn render_slash_menu(&self, top: f32, cx: &mut Context<Self>) -> impl IntoElement {
        let menu = self.slash.as_ref().expect("só desenhado com o menu aberto");
        let selected = menu.selected;
        let items: Vec<AnyElement> = menu
            .items
            .iter()
            .enumerate()
            .map(|(index, item)| {
                let active = index == selected;
                h_flex()
                    .id(("slash-item", index))
                    .test_support()
                    .h(px(40.))
                    .px_2()
                    .gap_2p5()
                    .rounded_md()
                    .cursor_pointer()
                    .when(active, |this| this.bg(accent_gradient_alpha(0.18)))
                    .on_mouse_move(
                        cx.listener(move |this, _: &gpui_kit::MouseMoveEvent, _, cx| {
                            if let Some(menu) = &mut this.slash
                                && menu.selected != index
                            {
                                menu.selected = index;
                                cx.notify();
                            }
                        }),
                    )
                    // No mouse down, antes de o campo perder o foco.
                    .on_mouse_down(
                        gpui_kit::MouseButton::Left,
                        cx.listener(move |this, _: &gpui_kit::MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            this.apply_slash(index, window, cx);
                        }),
                    )
                    .child(
                        div()
                            .size(px(28.))
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_md()
                            .border_1()
                            .border_color(color(BORDER))
                            .bg(color(BG_SURFACE))
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(color(if active { TEXT_PRIMARY } else { TEXT_SECONDARY }))
                            .child(item.glyph),
                    )
                    .child(
                        v_flex()
                            .min_w_0()
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(color(TEXT_PRIMARY))
                                    .child(item.label),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(color(TEXT_MUTED))
                                    .child(item.hint),
                            ),
                    )
                    .into_any_element()
            })
            .collect();

        gpui_kit::deferred(
            v_flex()
                .id("slash-menu")
                .test_support()
                .absolute()
                .top(px(top))
                .left(px(0.))
                .w(px(300.))
                .max_h(px(330.))
                .overflow_y_scroll()
                .track_scroll(&self.slash_scroll)
                .p_1()
                .gap_0p5()
                .rounded_lg()
                .border_1()
                .border_color(color(BORDER))
                .bg(color(BG_ELEVATED))
                .shadow_lg()
                .occlude()
                .font_family(nebula_theme::UI_FONT)
                .child(
                    div()
                        .px_2()
                        .pt_1()
                        .pb_0p5()
                        .text_xs()
                        .text_color(color(TEXT_FAINT))
                        .child("Blocos"),
                )
                .children(items),
        )
        .with_priority(1)
    }

    pub(super) fn render_format_bar(&self, top: f32, cx: &mut Context<Self>) -> impl IntoElement {
        let (id, range) = self
            .selection
            .clone()
            .or_else(|| {
                self.link_edit
                    .as_ref()
                    .map(|edit| (edit.block, edit.range.clone()))
            })
            .expect("só desenhada com seleção");
        let spans = self
            .row(id)
            .map(|row| row.block.spans.clone())
            .unwrap_or_default();
        let active = |test: &dyn Fn(&nebula_model::Marks) -> bool| covers(&spans, &range, test);

        let button =
            |key: &'static str,
             label: AnyElement,
             on: bool,
             run: fn(&mut PageEditor, &mut Window, &mut Context<PageEditor>)| {
                div()
                    .id(SharedString::from(format!("format-{key}")))
                    .test_support()
                    .h(px(28.))
                    .min_w(px(28.))
                    .px_1p5()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_md()
                    .cursor_pointer()
                    .text_sm()
                    .text_color(color(if on { TEXT_PRIMARY } else { TEXT_SECONDARY }))
                    .when(on, |this| this.bg(accent_gradient_alpha(0.25)))
                    .hover(|style| style.bg(color(BG_HOVER)).text_color(color(TEXT_PRIMARY)))
                    .on_mouse_down(
                        gpui_kit::MouseButton::Left,
                        cx.listener(move |this, _: &gpui_kit::MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            run(this, window, cx);
                        }),
                    )
                    .child(label)
            };
        let text = |text: &'static str, weight: FontWeight| {
            div().font_weight(weight).child(text).into_any_element()
        };

        let content: AnyElement = match &self.link_edit {
            Some(edit) => h_flex()
                .w(px(320.))
                .px_2()
                .gap_2()
                .text_color(color(TEXT_MUTED))
                .child(Icon::new(IconName::ExternalLink).xsmall())
                .child(
                    div().flex_1().child(
                        Input::new(&edit.input)
                            .id("link-input")
                            .appearance(false)
                            .xsmall()
                            .text_sm()
                            .text_color(color(TEXT_PRIMARY)),
                    ),
                )
                .into_any_element(),
            None => h_flex()
                .gap_0p5()
                .child(button(
                    "bold",
                    text("B", FontWeight::BOLD),
                    active(&|m| m.bold),
                    |this, _, cx| this.toggle_format(Mark::Bold, cx),
                ))
                .child(button(
                    "italic",
                    div().italic().child("I").into_any_element(),
                    active(&|m| m.italic),
                    |this, _, cx| this.toggle_format(Mark::Italic, cx),
                ))
                .child(button(
                    "strike",
                    div().line_through().child("S").into_any_element(),
                    active(&|m| m.strike),
                    |this, _, cx| this.toggle_format(Mark::Strike, cx),
                ))
                .child(button(
                    "code",
                    div()
                        .font_family(MONO_FONT)
                        .text_xs()
                        .child("</>")
                        .into_any_element(),
                    active(&|m| m.code),
                    |this, _, cx| this.toggle_format(Mark::Code, cx),
                ))
                .child(div().w(px(1.)).h(px(18.)).mx_1().bg(color(BORDER)))
                .child(button(
                    "link",
                    h_flex()
                        .gap_1()
                        .child(Icon::new(IconName::ExternalLink).xsmall())
                        .child("Link")
                        .into_any_element(),
                    active(&|m| m.link.is_some()),
                    |this, window, cx| this.edit_link(window, cx),
                ))
                .child(button(
                    "ai",
                    h_flex().gap_1().child("✨").child("IA").into_any_element(),
                    false,
                    |this, _, cx| this.ask_ai_about_selection(cx),
                ))
                .into_any_element(),
        };

        gpui_kit::deferred(
            h_flex()
                .id("format-bar")
                .test_support()
                .absolute()
                .top(px(top))
                .left(px(0.))
                .h(px(36.))
                .px_1()
                .rounded_lg()
                .border_1()
                .border_color(color(BORDER))
                .bg(color(BG_ELEVATED))
                .shadow_lg()
                .occlude()
                .font_family(nebula_theme::UI_FONT)
                .capture_action(cx.listener(|this, _: &Escape, window, cx| {
                    cx.stop_propagation();
                    this.finish_link(None, window, cx);
                }))
                .child(content),
        )
        .with_priority(1)
    }

    pub(super) fn render_link_chip(
        &self,
        id: BlockId,
        range: std::ops::Range<usize>,
        url: String,
        top: f32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let page = nebula_model::parse_page_link(&url);
        let label = match page {
            Some(page) => format!("📄 {}", self.page_title(page).unwrap_or("Página")),
            None => url.clone(),
        };
        let open = url.clone();
        gpui_kit::deferred(
            h_flex()
                .id("link-chip")
                .test_support()
                .absolute()
                .top(px(top))
                .left(px(0.))
                .h(px(32.))
                .max_w(px(420.))
                .pl_2p5()
                .pr_1()
                .gap_2()
                .rounded_lg()
                .border_1()
                .border_color(color(BORDER))
                .bg(color(BG_ELEVATED))
                .shadow_lg()
                .occlude()
                .text_xs()
                .font_family(nebula_theme::UI_FONT)
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_color(color(if page.is_some() {
                            ACCENT_VIOLET_SOFT
                        } else {
                            ACCENT_BLUE_SOFT
                        }))
                        .child(label),
                )
                .child(
                    div()
                        .id("link-open")
                        .test_support()
                        .px_2()
                        .py_1()
                        .rounded_md()
                        .cursor_pointer()
                        .text_color(color(TEXT_PRIMARY))
                        .hover(|style| style.bg(color(BG_HOVER)))
                        .on_mouse_down(
                            gpui_kit::MouseButton::Left,
                            cx.listener(move |_, _: &gpui_kit::MouseDownEvent, _, cx| {
                                cx.stop_propagation();
                                // Link para outra página abre dentro do app.
                                match page {
                                    Some(page) => cx.emit(EditorEvent::OpenPage(page)),
                                    None => cx.open_url(&open),
                                }
                            }),
                        )
                        .child(if page.is_some() {
                            "Abrir página"
                        } else {
                            "Abrir"
                        }),
                )
                .child(
                    div()
                        .id("link-remove")
                        .test_support()
                        .px_2()
                        .py_1()
                        .rounded_md()
                        .cursor_pointer()
                        .text_color(color(TEXT_MUTED))
                        .hover(|style| style.bg(color(BG_HOVER)))
                        .on_mouse_down(
                            gpui_kit::MouseButton::Left,
                            cx.listener(move |this, _: &gpui_kit::MouseDownEvent, _, cx| {
                                cx.stop_propagation();
                                this.remove_link(id, range.clone(), cx);
                            }),
                        )
                        .child("Remover"),
                ),
        )
        .with_priority(1)
    }
}
