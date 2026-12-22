//! O painel sobre a janela: histórico, IA e compartilhar.

use gpui_kit::{
    AnyElement, Context, IntoElement, KeyDownEvent, MouseButton, ParentElement, SharedString,
    Styled, TestSupportExt as _, Window,
    component::{
        Icon, IconName, Sizable,
        button::{Button, ButtonVariants},
        h_flex,
        input::Escape,
        v_flex,
    },
    div,
    prelude::*,
    px,
};
use nebula_theme::{color, palette::*};

use crate::workspace::Workspace;

pub(crate) enum Dialog {
    History(crate::history::HistoryPanel),
    Ai(crate::ai::AiPanel),
    Share(crate::share::SharePanel),
}

impl Workspace {
    pub(crate) fn show_dialog(
        &mut self,
        dialog: Dialog,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_dialog(window, cx);
        self.dialog = Some(dialog);
        self.dialog_focus.focus(window, cx);
        cx.notify();
    }

    pub(crate) fn close_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Soltar o painel da IA cancela o que ela estiver fazendo.
        if self.dialog.take().is_some() {
            self.focus_handle.focus(window, cx);
            cx.notify();
        }
    }

    pub(crate) fn render_dialog(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (title, content): (SharedString, AnyElement) = match self.dialog.as_ref()? {
            Dialog::History(panel) => {
                ("Histórico da página".into(), self.render_history(panel, cx))
            }
            Dialog::Ai(panel) => (panel.title(), self.render_ai(panel, cx)),
            Dialog::Share(panel) => ("Compartilhar página".into(), self.render_share(panel, cx)),
        };
        let panel = v_flex()
            .id("dialog")
            .test_support()
            .track_focus(&self.dialog_focus)
            .mt(px(72.))
            .w(px(640.))
            .max_w_full()
            .max_h(px(620.))
            .p_4()
            .gap_4()
            .bg(color(BG_ELEVATED))
            .border_1()
            .border_color(color(BORDER))
            .rounded_lg()
            .shadow_lg()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .capture_action(cx.listener(|this, _: &Escape, window, cx| {
                cx.stop_propagation();
                this.close_dialog(window, cx);
            }))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    cx.stop_propagation();
                    this.close_dialog(window, cx);
                }
            }))
            .child(
                h_flex()
                    .justify_between()
                    .child(div().text_color(color(TEXT_PRIMARY)).child(title))
                    .child(
                        Button::new("dialog-close")
                            .ghost()
                            .xsmall()
                            .icon(Icon::new(IconName::Close))
                            .on_click(
                                cx.listener(|this, _, window, cx| this.close_dialog(window, cx)),
                            ),
                    ),
            )
            .child(content);
        Some(
            div()
                .id("dialog-backdrop")
                .absolute()
                .inset_0()
                .occlude()
                .flex()
                .justify_center()
                .items_start()
                .px_6()
                .bg(gpui_kit::black().opacity(0.45))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| this.close_dialog(window, cx)),
                )
                .child(panel)
                .into_any_element(),
        )
    }
}

/// Texto longo com rolagem própria.
pub(crate) fn text_box(id: &'static str, text: impl Into<SharedString>, height: f32) -> AnyElement {
    div()
        .id(id)
        .test_support()
        .w_full()
        .max_h(px(height))
        .overflow_y_scroll()
        .p_3()
        .rounded_md()
        .bg(color(BG_BASE))
        .text_sm()
        .text_color(color(TEXT_SECONDARY))
        .child(text.into())
        .into_any_element()
}

pub(crate) fn note(text: impl Into<SharedString>) -> AnyElement {
    div()
        .text_xs()
        .text_color(color(TEXT_MUTED))
        .child(text.into())
        .into_any_element()
}

pub(crate) fn problem(text: impl Into<SharedString>) -> AnyElement {
    div()
        .text_xs()
        .text_color(color(DANGER))
        .child(text.into())
        .into_any_element()
}
