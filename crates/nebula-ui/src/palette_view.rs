use gpui_kit::{
    AnyElement, ClickEvent, Context, Entity, FontWeight, IntoElement, MouseButton, MouseDownEvent,
    MouseMoveEvent, ParentElement, ScrollHandle, SharedString, Styled, Subscription,
    TestSupportExt as _, Window,
    component::{
        Icon, IconName, Sizable, h_flex,
        input::{Escape, Input, InputEvent, InputState, MoveDown, MoveUp},
        v_flex,
    },
    div,
    prelude::*,
    px,
};
use nebula_model::PageMeta;
use nebula_theme::{MONO_FONT, accent_gradient, accent_gradient_alpha, color, palette::*};

use crate::{
    assets::LucideIcon,
    palette::{Command, PaletteItem, search},
    workspace::{CloseTab, GoBack, GoForward, NewTab, Route, ToggleSidebar, Workspace},
};

const PALETTE_WIDTH: f32 = 600.;
const LIST_MAX_HEIGHT: f32 = 380.;
const ROW_HEIGHT: f32 = 36.;

/// Estado da palette aberta.
pub(crate) struct CommandPalette {
    pub(crate) input: Entity<InputState>,
    pub(crate) items: Vec<PaletteItem>,
    pub(crate) selected: usize,
    scroll: ScrollHandle,
    _subscription: Subscription,
}

impl Workspace {
    pub(crate) fn toggle_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.palette.is_some() {
            self.close_palette(window, cx);
        } else {
            self.open_palette(window, cx);
        }
    }

    fn open_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Buscar páginas e comandos…"));
        let subscription = cx.subscribe_in(&input, window, Self::on_palette_event);
        input.update(cx, |input, cx| input.focus(window, cx));
        self.palette = Some(CommandPalette {
            input,
            items: search(&self.tree, ""),
            selected: 0,
            scroll: ScrollHandle::new(),
            _subscription: subscription,
        });
        cx.notify();
    }

    pub(crate) fn close_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.palette.take().is_some() {
            self.focus_handle.focus(window, cx);
            cx.notify();
        }
    }

    fn on_palette_event(
        &mut self,
        input: &Entity<InputState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::Change => {
                let query = input.read(cx).value();
                if let Some(palette) = &mut self.palette {
                    palette.items = search(&self.tree, &query);
                    palette.selected = 0;
                    palette.scroll.scroll_to_item(0);
                    cx.notify();
                }
            }
            InputEvent::PressEnter { secondary, .. } => {
                if let Some(selected) = self.palette.as_ref().map(|palette| palette.selected) {
                    self.run_palette_item(selected, *secondary, window, cx);
                }
            }
            InputEvent::Focus | InputEvent::Blur => {}
        }
    }

    /// Move a seleção `delta` itens, dando a volta nas pontas.
    pub(crate) fn move_palette_selection(&mut self, delta: isize, cx: &mut Context<Self>) {
        let Some(palette) = &mut self.palette else {
            return;
        };
        let len = palette.items.len() as isize;
        if len == 0 {
            return;
        }
        palette.selected = (palette.selected as isize + delta).rem_euclid(len) as usize;
        let child = list_child_index(&palette.items, palette.selected);
        palette.scroll.scroll_to_item(child);
        cx.notify();
    }

    /// Executa o item `index`. Com `secondary` (⌘/Ctrl), páginas abrem numa aba
    /// nova.
    pub(crate) fn run_palette_item(
        &mut self,
        index: usize,
        secondary: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(item) = self
            .palette
            .as_ref()
            .and_then(|palette| palette.items.get(index).cloned())
        else {
            return;
        };
        self.close_palette(window, cx);
        match item {
            PaletteItem::Page { id, .. } => self.open_route(Route::Page(id), secondary, window, cx),
            PaletteItem::CreatePage(title) => {
                let Ok(id) = self.tree.create(None) else {
                    return;
                };
                self.tree.rename(id, title).ok();
                self.changed(cx);
                self.open_route(Route::Page(id), secondary, window, cx);
            }
            PaletteItem::Command(command) => self.run_command(command, window, cx),
        }
    }

    fn open_route(
        &mut self,
        route: Route,
        new_tab: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if new_tab {
            self.open_in_new_tab(route, window, cx);
        } else {
            self.navigate(route, window, cx);
        }
    }

    fn run_command(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) {
        match command {
            Command::NewPage => self.new_page(None, window, cx),
            Command::NewTab => self.new_tab(&NewTab, window, cx),
            Command::CloseTab => self.close_active_tab(&CloseTab, window, cx),
            Command::GoBack => self.go_back(&GoBack, window, cx),
            Command::GoForward => self.go_forward(&GoForward, window, cx),
            Command::OpenTrash => self.navigate(Route::Trash, window, cx),
            Command::ToggleSidebar => self.toggle_sidebar(&ToggleSidebar, window, cx),
        }
    }

    pub(crate) fn render_palette(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let palette = self.palette.as_ref()?;

        let mut rows: Vec<AnyElement> = Vec::new();
        let mut last_group = None;
        for (index, item) in palette.items.iter().enumerate() {
            let group = group_of(item);
            if group != last_group {
                if let Some(label) = group {
                    rows.push(group_label(label).into_any_element());
                }
                last_group = group;
            }
            rows.push(self.render_palette_row(index, item, index == palette.selected, cx));
        }

        let panel = v_flex()
            .id("command-palette")
            .test_support()
            .key_context("CommandPalette")
            .mt(px(88.))
            .w(px(PALETTE_WIDTH))
            .max_w_full()
            .bg(color(BG_ELEVATED))
            .border_1()
            .border_color(color(BORDER))
            .rounded_lg()
            .shadow_lg()
            .overflow_hidden()
            .font_family(nebula_theme::UI_FONT)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            // O campo de busca consome ↑/↓/Esc; a palette os pega antes, na captura.
            .capture_action(cx.listener(|this, _: &MoveUp, _, cx| {
                cx.stop_propagation();
                this.move_palette_selection(-1, cx);
            }))
            .capture_action(cx.listener(|this, _: &MoveDown, _, cx| {
                cx.stop_propagation();
                this.move_palette_selection(1, cx);
            }))
            .capture_action(cx.listener(|this, _: &Escape, window, cx| {
                cx.stop_propagation();
                this.close_palette(window, cx);
            }))
            .child(
                h_flex()
                    .px_4()
                    .h(px(52.))
                    .gap_3()
                    .text_color(color(TEXT_MUTED))
                    .child(Icon::new(IconName::Search).small())
                    .child(
                        div().flex_1().child(
                            Input::new(&palette.input)
                                .id("palette-input")
                                .appearance(false)
                                .px_0()
                                .text_size(px(16.))
                                .text_color(color(TEXT_PRIMARY)),
                        ),
                    ),
            )
            .child(div().h(px(1.)).bg(color(BORDER_SUBTLE)))
            .child(
                div()
                    .id("palette-list")
                    .test_support()
                    .max_h(px(LIST_MAX_HEIGHT))
                    .overflow_y_scroll()
                    .track_scroll(&palette.scroll)
                    .p_1p5()
                    .when(rows.is_empty(), |this| {
                        this.child(
                            div()
                                .px_3()
                                .py_4()
                                .text_sm()
                                .text_color(color(TEXT_MUTED))
                                .child("Nada encontrado."),
                        )
                    })
                    .children(rows),
            )
            .child(
                h_flex()
                    .px_4()
                    .h(px(34.))
                    .gap_4()
                    .border_t_1()
                    .border_color(color(BORDER_SUBTLE))
                    .text_xs()
                    .text_color(color(TEXT_FAINT))
                    .child(hint("↑↓", "navegar"))
                    .child(hint("↵", "abrir"))
                    .child(hint(
                        if cfg!(target_os = "macos") {
                            "⌘↵"
                        } else {
                            "Ctrl+↵"
                        },
                        "em nova aba",
                    ))
                    .child(hint("esc", "fechar")),
            );

        Some(
            div()
                .id("palette-backdrop")
                .test_support()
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
                    cx.listener(|this, _: &MouseDownEvent, window, cx| {
                        this.close_palette(window, cx)
                    }),
                )
                .child(panel)
                .into_any_element(),
        )
    }

    fn render_palette_row(
        &self,
        index: usize,
        item: &PaletteItem,
        selected: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (icon, title, detail): (AnyElement, SharedString, Option<AnyElement>) = match item {
            PaletteItem::Page { id, location } => {
                let page = self.tree.get(*id);
                (
                    page_icon(page),
                    page.map_or("Sem título".into(), |page| {
                        page.display_title().to_string().into()
                    }),
                    (!location.is_empty()).then(|| {
                        div()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .text_color(color(TEXT_FAINT))
                            .child(location.clone())
                            .into_any_element()
                    }),
                )
            }
            PaletteItem::Command(command) => (
                command_icon(*command).into_any_element(),
                command.label().into(),
                (!command.shortcut().is_empty())
                    .then(|| kbd(command.shortcut()).into_any_element()),
            ),
            PaletteItem::CreatePage(title) => (
                div()
                    .text_color(color(ACCENT_VIOLET_SOFT))
                    .child(Icon::new(IconName::Plus).small())
                    .into_any_element(),
                format!("Criar página “{title}”").into(),
                None,
            ),
        };

        h_flex()
            .id(("palette-item", index))
            .test_support()
            .relative()
            .h(px(ROW_HEIGHT))
            .px_3()
            .gap_2p5()
            .rounded_md()
            .text_sm()
            .cursor_pointer()
            .map(|this| {
                if selected {
                    this.bg(accent_gradient_alpha(0.18))
                        .text_color(color(TEXT_PRIMARY))
                } else {
                    this.text_color(color(TEXT_SECONDARY))
                }
            })
            .when(selected, |this| {
                this.child(
                    div()
                        .absolute()
                        .left_0()
                        .top(px(8.))
                        .bottom(px(8.))
                        .w(px(2.))
                        .rounded_full()
                        .bg(accent_gradient()),
                )
            })
            .on_mouse_move(cx.listener(move |this, _: &MouseMoveEvent, _, cx| {
                if let Some(palette) = &mut this.palette
                    && palette.selected != index
                {
                    palette.selected = index;
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                let secondary = event.modifiers().secondary(cx);
                this.run_palette_item(index, secondary, window, cx);
            }))
            .child(
                div()
                    .w(px(18.))
                    .flex_none()
                    .flex()
                    .justify_center()
                    .child(icon),
            )
            .child(div().flex_none().max_w(px(320.)).truncate().child(title))
            .child(div().flex_1())
            .children(detail)
            .into_any_element()
    }
}

/// Grupo de um item, para os títulos da lista. "Criar página" não tem título.
fn group_of(item: &PaletteItem) -> Option<&'static str> {
    match item {
        PaletteItem::Page { .. } => Some("Páginas"),
        PaletteItem::Command(_) => Some("Comandos"),
        PaletteItem::CreatePage(_) => None,
    }
}

/// Posição do item `selected` entre os filhos da lista, contando os títulos
/// de grupo, para rolar até ele.
fn list_child_index(items: &[PaletteItem], selected: usize) -> usize {
    let mut child = 0;
    let mut last_group = None;
    for (index, item) in items.iter().enumerate() {
        let group = group_of(item);
        if group != last_group {
            if group.is_some() {
                child += 1;
            }
            last_group = group;
        }
        if index == selected {
            return child;
        }
        child += 1;
    }
    child
}

fn group_label(label: &'static str) -> impl IntoElement {
    div()
        .px_3()
        .pt_2()
        .pb_1()
        .text_xs()
        .font_weight(FontWeight::MEDIUM)
        .text_color(color(TEXT_FAINT))
        .child(label)
}

fn page_icon(page: Option<&PageMeta>) -> AnyElement {
    match page.and_then(|page| page.icon.clone()) {
        Some(emoji) => div().text_sm().child(emoji).into_any_element(),
        None => div()
            .text_color(color(TEXT_MUTED))
            .child(Icon::new(IconName::FileText).small())
            .into_any_element(),
    }
}

fn command_icon(command: Command) -> impl IntoElement {
    let icon: Icon = match command {
        Command::NewPage => Icon::new(IconName::Plus),
        Command::NewTab => Icon::new(IconName::Plus),
        Command::CloseTab => Icon::new(IconName::Close),
        Command::GoBack => Icon::new(IconName::ArrowLeft),
        Command::GoForward => Icon::new(IconName::ArrowRight),
        Command::OpenTrash => Icon::new(LucideIcon::Trash),
        Command::ToggleSidebar => Icon::new(IconName::PanelLeft),
    };
    div().text_color(color(TEXT_MUTED)).child(icon.small())
}

pub(crate) fn kbd(keys: &'static str) -> impl IntoElement {
    div()
        .px_1p5()
        .py_0p5()
        .rounded_sm()
        .border_1()
        .border_color(color(BORDER))
        .bg(color(BG_SURFACE))
        .font_family(MONO_FONT)
        .text_xs()
        .text_color(color(TEXT_MUTED))
        .child(keys)
}

fn hint(keys: &'static str, label: &'static str) -> impl IntoElement {
    h_flex().gap_1p5().child(kbd(keys)).child(label)
}

#[cfg(test)]
mod tests {
    use super::*;
    use nebula_model::PageId;

    #[test]
    fn child_index_counts_group_labels() {
        let page = || PaletteItem::Page {
            id: PageId::new(),
            location: String::new(),
        };
        let items = vec![
            page(),
            page(),
            PaletteItem::Command(Command::NewTab),
            PaletteItem::CreatePage("x".into()),
        ];
        // [Páginas] p p [Comandos] c create
        assert_eq!(list_child_index(&items, 0), 1);
        assert_eq!(list_child_index(&items, 1), 2);
        assert_eq!(list_child_index(&items, 2), 4);
        assert_eq!(list_child_index(&items, 3), 5);
    }
}
