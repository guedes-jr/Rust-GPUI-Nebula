use gpui_kit::{
    AnyElement, Context, IntoElement, MouseButton, MouseDownEvent, ParentElement, Render,
    SharedString, Styled, TestSupportExt as _, Window,
    component::{Icon, IconName, Sizable, h_flex},
    div,
    prelude::*,
    px,
};
use nebula_theme::{accent_gradient, color, palette::*};

use crate::workspace::{NewTab, Route, Workspace};

const TAB_BAR_HEIGHT: f32 = 38.;
const TAB_HEIGHT: f32 = 28.;

/// O valor carregado ao arrastar uma aba.
#[derive(Clone)]
pub(crate) struct DraggedTab {
    index: usize,
    label: SharedString,
}

impl Render for DraggedTab {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_3()
            .py_1()
            .rounded_md()
            .border_1()
            .border_color(color(ACCENT_VIOLET))
            .bg(color(BG_ELEVATED))
            .text_sm()
            .text_color(color(TEXT_PRIMARY))
            .font_family(nebula_theme::UI_FONT)
            .opacity(0.92)
            .child(self.label.clone())
    }
}

impl Workspace {
    /// Rótulo de uma rota: ícone e título da página, ou "Lixeira".
    fn route_label(&self, route: Option<Route>) -> (Option<SharedString>, SharedString) {
        match route {
            Some(Route::Trash) => (None, "Lixeira".into()),
            Some(Route::Settings) => (None, "Configurações".into()),
            Some(Route::Docs(slug)) => (
                None,
                crate::docs::find(slug)
                    .map_or("Docs", |doc| doc.title)
                    .into(),
            ),
            Some(Route::Page(id)) => match self.tree.get(id) {
                Some(page) => (
                    page.icon.clone().map(SharedString::from),
                    page.display_title().to_string().into(),
                ),
                None => (None, "Sem título".into()),
            },
            None => (None, "Sem páginas".into()),
        }
    }

    pub(crate) fn render_tab_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let closable = self.tabs.len() > 1;
        let tabs: Vec<_> = self
            .tabs
            .iter()
            .enumerate()
            .map(|(index, tab)| self.render_tab(index, tab.route, closable, cx))
            .collect();

        h_flex()
            .id("tab-bar")
            .test_support()
            .h(px(TAB_BAR_HEIGHT))
            .flex_none()
            .px_2()
            .gap_1()
            .bg(color(BG_SURFACE))
            .border_b_1()
            .border_color(color(BORDER_SUBTLE))
            .children(tabs)
            .child(
                div()
                    .id("new-tab")
                    .test_support()
                    .size(px(TAB_HEIGHT))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_md()
                    .text_color(color(TEXT_MUTED))
                    .cursor_pointer()
                    .hover(|style| style.bg(color(BG_HOVER)).text_color(color(TEXT_PRIMARY)))
                    .on_click(cx.listener(|this, _, window, cx| this.new_tab(&NewTab, window, cx)))
                    .child(Icon::new(IconName::Plus).small()),
            )
    }

    fn render_tab(
        &self,
        index: usize,
        route: Option<Route>,
        closable: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let active = index == self.tabs.active_index();
        let (icon, title) = self.route_label(route);
        let label: SharedString = match &icon {
            Some(icon) => format!("{icon} {title}").into(),
            None => title.clone(),
        };
        let group = SharedString::from(format!("tab-group-{index}"));

        h_flex()
            .id(("tab", index))
            .test_support()
            .group(group.clone())
            .relative()
            .h(px(TAB_HEIGHT))
            .flex_1()
            .min_w(px(90.))
            .max_w(px(220.))
            .pl_2p5()
            .pr_1()
            .gap_1p5()
            .rounded_md()
            .text_sm()
            .cursor_pointer()
            .map(|this| {
                if active {
                    this.bg(color(BG_BASE))
                        .border_1()
                        .border_color(color(BORDER))
                        .text_color(color(TEXT_PRIMARY))
                } else {
                    this.border_1()
                        .border_color(gpui_kit::transparent_black())
                        .text_color(color(TEXT_MUTED))
                        .hover(|style| style.bg(color(BG_HOVER)).text_color(color(TEXT_SECONDARY)))
                }
            })
            .on_click(cx.listener(move |this, _, window, cx| this.activate_tab(index, window, cx)))
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                    this.close_tab(index, window, cx)
                }),
            )
            .on_drag(
                DraggedTab {
                    index,
                    label: label.clone(),
                },
                |dragged, _, _, cx| cx.new(|_| dragged.clone()),
            )
            .drag_over::<DraggedTab>(|style, _, _, _| style.border_color(color(ACCENT_VIOLET)))
            .on_drop(cx.listener(move |this, dragged: &DraggedTab, _, cx| {
                this.move_tab(dragged.index, index, cx)
            }))
            // A aba ativa ganha um traço com o gradiente embaixo.
            .when(active, |this| {
                this.child(
                    div()
                        .absolute()
                        .left(px(10.))
                        .right(px(10.))
                        .bottom(px(-1.))
                        .h(px(2.))
                        .rounded_full()
                        .bg(accent_gradient()),
                )
            })
            .child(match icon {
                Some(icon) => div().flex_none().text_sm().child(icon).into_any_element(),
                None => div()
                    .flex_none()
                    .text_color(color(TEXT_MUTED))
                    .child(
                        Icon::new(if route == Some(Route::Trash) {
                            crate::assets::LucideIcon::Trash.into()
                        } else {
                            Icon::new(IconName::FileText)
                        })
                        .small(),
                    )
                    .into_any_element(),
            })
            .child(div().flex_1().min_w_0().truncate().child(title))
            .when(closable, |this| {
                this.child(
                    div()
                        .id(("close-tab", index))
                        .test_support()
                        .size(px(18.))
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_sm()
                        .text_color(color(TEXT_MUTED))
                        .when(!active, |this| {
                            this.opacity(0.)
                                .group_hover(group, |style| style.opacity(1.))
                        })
                        .hover(|style| style.bg(color(BORDER)).text_color(color(TEXT_PRIMARY)))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.close_tab(index, window, cx);
                        }))
                        .child(Icon::new(IconName::Close).xsmall()),
                )
            })
            .into_any_element()
    }
}
