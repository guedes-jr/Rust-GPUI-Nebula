//! Desenho da janela: barra de título, sidebar e a página aberta.

use super::*;
use crate::assets::LucideIcon;
use gpui_kit::component::Selectable as _;

impl Workspace {
    // Render

    pub(super) fn render_title_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let path = match self.route() {
            Some(Route::Page(id)) => self.tree.path(id),
            _ => Vec::new(),
        };
        let last = path.len().saturating_sub(1);

        let breadcrumb = h_flex()
            .gap_1()
            .min_w_0()
            .text_sm()
            .when_some(
                match self.route() {
                    Some(Route::Trash) => Some("Lixeira"),
                    Some(Route::Settings) => Some("Configurações"),
                    Some(Route::Docs(_)) => Some("Docs"),
                    _ => None,
                },
                |this, label| {
                    this.child(div().px_1p5().text_color(color(TEXT_PRIMARY)).child(label))
                },
            )
            .children(path.iter().enumerate().flat_map(|(index, page)| {
                let is_last = index == last;
                let separator = (index > 0).then(|| {
                    div()
                        .text_color(color(TEXT_FAINT))
                        .child("/")
                        .into_any_element()
                });
                let id = page.id;
                let crumb = div()
                    .id(("crumb", index))
                    .px_1p5()
                    .py_0p5()
                    .rounded_md()
                    .truncate()
                    .text_color(color(if is_last { TEXT_PRIMARY } else { TEXT_MUTED }))
                    .hover(|style| style.bg(color(BG_HOVER)))
                    .cursor_pointer()
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.open_page(id, window, cx)),
                    )
                    .child(match &page.icon {
                        Some(icon) => format!("{icon} {}", page.display_title()),
                        None => page.display_title().to_string(),
                    })
                    .into_any_element();
                separator.into_iter().chain([crumb])
            }));

        let nav_button =
            |id: &'static str, icon: IconName, tooltip: &'static str, enabled: bool| {
                Button::new(id)
                    .ghost()
                    .small()
                    .icon(Icon::new(icon))
                    .tooltip(tooltip)
                    .disabled(!enabled)
            };

        TitleBar::new().child(
            h_flex()
                .size_full()
                .gap_1()
                .pr_3()
                .child(
                    nav_button(
                        "toggle-sidebar",
                        if self.sidebar_open {
                            IconName::PanelLeftClose
                        } else {
                            IconName::PanelLeftOpen
                        },
                        "Mostrar/ocultar sidebar",
                        true,
                    )
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.toggle_sidebar(&ToggleSidebar, window, cx)
                    })),
                )
                .child(
                    nav_button(
                        "go-back",
                        IconName::ArrowLeft,
                        "Voltar",
                        !self.tabs.active().back.is_empty(),
                    )
                    .on_click(cx.listener(|this, _, window, cx| this.go_back(&GoBack, window, cx))),
                )
                .child(
                    nav_button(
                        "go-forward",
                        IconName::ArrowRight,
                        "Avançar",
                        !self.tabs.active().forward.is_empty(),
                    )
                    .on_click(
                        cx.listener(|this, _, window, cx| this.go_forward(&GoForward, window, cx)),
                    ),
                )
                .child(div().w_1())
                .child(breadcrumb)
                .child(div().flex_1())
                .child(
                    h_flex()
                        .id("open-palette")
                        .test_support()
                        .h(px(26.))
                        .w(px(220.))
                        .px_2p5()
                        .gap_2()
                        .rounded_md()
                        .border_1()
                        .border_color(color(BORDER))
                        .bg(color(BG_BASE))
                        .text_sm()
                        .text_color(color(TEXT_FAINT))
                        .cursor_pointer()
                        .hover(|style| style.border_color(color(BORDER_STRONG)))
                        .on_click(
                            cx.listener(|this, _, window, cx| this.toggle_palette(window, cx)),
                        )
                        .child(Icon::new(IconName::Search).xsmall())
                        .child(div().flex_1().child("Buscar…"))
                        .child(crate::palette_view::kbd(if cfg!(target_os = "macos") {
                            "⌘K"
                        } else {
                            "Ctrl+K"
                        })),
                )
                .child(
                    Button::new("toggle-ai-chat")
                        .ghost()
                        .small()
                        .icon(Icon::new(LucideIcon::Sparkles).text_color(color(ACCENT_VIOLET_SOFT)))
                        .selected(self.chat.open)
                        .tooltip(if cfg!(target_os = "macos") {
                            "Chat com a IA (⌘J)"
                        } else {
                            "Chat com a IA (Ctrl+J)"
                        })
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.toggle_ai_chat(&ToggleAiChat, window, cx)
                        })),
                )
                .child(div().w_2())
                .children(self.render_sync_status(cx))
                .children(self.render_update_button(cx))
                .when_some(self.notice.clone(), |this, notice| {
                    this.child(
                        h_flex()
                            .gap_1()
                            .mr_2()
                            .text_xs()
                            .text_color(color(TEXT_MUTED))
                            .child(Icon::new(IconName::Check).xsmall())
                            .child(notice),
                    )
                })
                .when_some(self.save_error.clone(), |this, error| {
                    this.child(
                        h_flex()
                            .gap_1()
                            .text_xs()
                            .text_color(color(DANGER))
                            .child(Icon::new(IconName::TriangleAlert).xsmall())
                            .child(error),
                    )
                }),
        )
    }
}

impl Focusable for Workspace {
    fn focus_handle(&self, _: &gpui_kit::App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = self.render_palette(cx);
        let dialog = self.render_dialog(cx);
        v_flex()
            .relative()
            .size_full()
            .bg(color(BG_BASE))
            .text_color(color(TEXT_PRIMARY))
            .font_family(nebula_theme::UI_FONT)
            .key_context(WORKSPACE_CONTEXT)
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::toggle_sidebar))
            .on_action(cx.listener(Self::toggle_ai_chat))
            .on_action(cx.listener(Self::new_root_page))
            .on_action(cx.listener(Self::go_back))
            .on_action(cx.listener(Self::go_forward))
            .on_action(cx.listener(Self::open_trash))
            .on_action(cx.listener(Self::open_settings))
            .on_action(cx.listener(Self::new_tab))
            .on_action(cx.listener(Self::close_active_tab))
            .on_action(cx.listener(Self::next_tab))
            .on_action(cx.listener(Self::previous_tab))
            .on_action(cx.listener(Self::activate_tab_action))
            .on_action(cx.listener(Self::toggle_command_palette))
            .child(self.render_title_bar(cx))
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .when(
                        self.sidebar_open && !self.chat.hides_sidebar(window),
                        |this| this.child(self.render_sidebar(cx)),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .child(self.render_tab_bar(cx))
                            .child(match self.route() {
                                Some(Route::Trash) => self.render_trash(cx).into_any_element(),
                                Some(Route::Docs(slug)) => self.render_docs(slug, cx),
                                Some(Route::Settings) => {
                                    self.render_settings(cx).into_any_element()
                                }
                                Some(Route::Page(id)) => {
                                    self.render_page(id, window, cx).into_any_element()
                                }
                                None => self.render_no_pages(cx).into_any_element(),
                            }),
                    )
                    .when(self.chat.open, |this| this.child(self.render_chat(cx))),
            )
            .children(dialog)
            .children(palette)
    }
}
