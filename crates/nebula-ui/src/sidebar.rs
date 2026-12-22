use gpui_kit::{
    AnyElement, App, ClickEvent, Context, FontWeight, IntoElement, ParentElement, Render,
    SharedString, Styled, TestSupportExt as _, Window,
    component::{
        Icon, IconName, Sizable, h_flex,
        menu::{ContextMenuExt, PopupMenuItem},
        v_flex,
    },
    div,
    prelude::*,
    px,
};
use nebula_model::{PageId, PageMeta, Placement};
use nebula_theme::{accent_gradient, accent_gradient_alpha, color, palette::*};

use crate::{
    assets::LucideIcon,
    workspace::{Route, Workspace},
};

const SIDEBAR_WIDTH: f32 = 260.;
const ROW_HEIGHT: f32 = 28.;
const INDENT: f32 = 14.;
/// Altura das faixas de cima e de baixo de cada linha ao soltar uma página
/// arrastada: soltar nelas põe antes/depois; no meio, põe dentro.
const DROP_EDGE: f32 = 8.;

/// O valor carregado ao arrastar uma página da sidebar.
#[derive(Clone)]
pub(crate) struct DraggedPage {
    id: PageId,
    label: SharedString,
}

impl Render for DraggedPage {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_2()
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

/// Onde a linha da árvore aparece.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Section {
    Favorites,
    Tree,
}

impl Workspace {
    pub(crate) fn render_sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let favorites: Vec<AnyElement> = self
            .tree
            .favorites()
            .map(|page| self.render_page_row(Section::Favorites, page, 0, cx))
            .collect();

        let mut pages = Vec::new();
        for root in self.tree.roots() {
            self.render_tree(root, 0, &mut pages, cx);
        }
        let trash_count = self.tree.trashed().len();

        v_flex()
            .w(px(SIDEBAR_WIDTH))
            .h_full()
            .flex_none()
            .bg(color(BG_SURFACE))
            .border_r_1()
            .border_color(color(BORDER_SUBTLE))
            .child(self.render_workspace_header())
            .child(
                v_flex().px_2().pb_2().child(
                    action_row("new-page", IconName::Plus, "Nova página", None, false).on_click(
                        cx.listener(|this, _, window, cx| this.new_page(None, window, cx)),
                    ),
                ),
            )
            .child(
                div()
                    .id("sidebar-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px_2()
                    .pb_4()
                    .when(!favorites.is_empty(), |this| {
                        this.child(section_label("Favoritos")).children(favorites)
                    })
                    .child(
                        // Soltar sobre o título da seção manda a página para a raiz.
                        div()
                            .id("drop-root")
                            .rounded_md()
                            .drag_over::<DraggedPage>(|style, _, _, _| {
                                style.bg(color(ACCENT_VIOLET).opacity(0.12))
                            })
                            .on_drop(cx.listener(|this, dragged: &DraggedPage, _, cx| {
                                this.move_page(dragged.id, Placement::Inside(None), cx)
                            }))
                            .child(section_label("Páginas")),
                    )
                    .children(pages)
                    .when(self.tree.roots().next().is_none(), |this| {
                        this.child(
                            div()
                                .px_2()
                                .py_1()
                                .text_sm()
                                .text_color(color(TEXT_FAINT))
                                .child("Nenhuma página"),
                        )
                    }),
            )
            .child(
                v_flex()
                    .px_2()
                    .py_2()
                    .border_t_1()
                    .border_color(color(BORDER_SUBTLE))
                    .child(
                        action_row(
                            "open-trash",
                            LucideIcon::Trash,
                            "Lixeira",
                            (trash_count > 0).then(|| trash_count.to_string().into()),
                            self.route() == Some(Route::Trash),
                        )
                        .drag_over::<DraggedPage>(|style, _, _, _| {
                            style.bg(color(DANGER).opacity(0.14))
                        })
                        .on_drop(cx.listener(|this, dragged: &DraggedPage, window, cx| {
                            this.trash_page(dragged.id, window, cx)
                        }))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.navigate(Route::Trash, window, cx)
                        })),
                    )
                    .child(
                        action_row(
                            "open-settings",
                            IconName::Settings,
                            "Configurações",
                            None,
                            self.route() == Some(Route::Settings),
                        )
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.navigate(Route::Settings, window, cx)
                        })),
                    )
                    .child(
                        action_row(
                            "open-docs",
                            IconName::BookOpen,
                            "Docs",
                            None,
                            matches!(self.route(), Some(Route::Docs(_))),
                        )
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.navigate(Route::Docs(crate::docs::HOME), window, cx)
                        })),
                    )
                    .child(
                        div()
                            .px_2()
                            .pt_1()
                            .text_xs()
                            .text_color(color(TEXT_FAINT))
                            .child(concat!("Nebula v", env!("CARGO_PKG_VERSION"))),
                    ),
            )
    }

    fn render_workspace_header(&self) -> impl IntoElement {
        h_flex()
            .gap_2p5()
            .px_4()
            .pt_3()
            .pb_3()
            .child(
                div()
                    .size(px(26.))
                    .flex_none()
                    .rounded(px(7.))
                    .bg(accent_gradient())
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_sm()
                    .font_weight(FontWeight::BOLD)
                    .text_color(gpui_kit::white())
                    .child("N"),
            )
            .child(
                v_flex()
                    .min_w_0()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(color(TEXT_PRIMARY))
                            .child("Nebula"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(color(TEXT_MUTED))
                            .child("Workspace pessoal"),
                    ),
            )
    }

    /// Acrescenta `page` e, se aberta, suas filhas em `rows`.
    fn render_tree(
        &self,
        page: &PageMeta,
        depth: usize,
        rows: &mut Vec<AnyElement>,
        cx: &mut Context<Self>,
    ) {
        rows.push(self.render_page_row(Section::Tree, page, depth, cx));
        if self.expanded.contains(&page.id) {
            for child in self.tree.children_of(Some(page.id)) {
                self.render_tree(child, depth + 1, rows, cx);
            }
        }
    }

    fn render_page_row(
        &self,
        section: Section,
        page: &PageMeta,
        depth: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = page.id;
        let active = self.active_page() == Some(id);
        let in_tree = section == Section::Tree;
        let has_children = self.tree.has_children(id);
        let expanded = self.expanded.contains(&id);
        let prefix = match section {
            Section::Favorites => "fav",
            Section::Tree => "tree",
        };
        let row_id = SharedString::from(format!("{prefix}-{id}"));
        let group = SharedString::from(format!("row-{prefix}-{id}"));

        let disclosure = if in_tree && has_children {
            div()
                .id(SharedString::from(format!("toggle-{id}")))
                .size(px(18.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded_sm()
                .text_color(color(TEXT_MUTED))
                .hover(|style| style.bg(color(BORDER)).text_color(color(TEXT_PRIMARY)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.toggle_expanded(id, cx);
                }))
                .child(
                    Icon::new(if expanded {
                        IconName::ChevronDown
                    } else {
                        IconName::ChevronRight
                    })
                    .xsmall(),
                )
                .into_any_element()
        } else {
            div().size(px(18.)).flex_none().into_any_element()
        };

        // Botão "+" que aparece ao passar o mouse: cria uma subpágina.
        let add_child = div()
            .id(SharedString::from(format!("add-{prefix}-{id}")))
            .size(px(20.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded_sm()
            .opacity(0.)
            .group_hover(group.clone(), |style| style.opacity(1.))
            .text_color(color(TEXT_MUTED))
            .hover(|style| style.bg(color(BORDER)).text_color(color(TEXT_PRIMARY)))
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.new_page(Some(id), window, cx);
            }))
            .child(Icon::new(IconName::Plus).xsmall());

        let label: SharedString = match &page.icon {
            Some(icon) => format!("{icon} {}", page.display_title()).into(),
            None => page.display_title().to_string().into(),
        };
        let favorite = page.favorite;
        let this = cx.entity().downgrade();

        h_flex()
            .id(row_id)
            .test_support()
            .group(group)
            .relative()
            .h(px(ROW_HEIGHT))
            .pl(px(4. + depth as f32 * INDENT))
            .pr_1()
            .gap_1()
            .rounded_md()
            .text_sm()
            .cursor_pointer()
            .map(|this| {
                if active {
                    this.bg(accent_gradient_alpha(0.16))
                        .text_color(color(TEXT_PRIMARY))
                        .font_weight(FontWeight::MEDIUM)
                } else {
                    this.text_color(color(TEXT_SECONDARY))
                        .hover(|style| style.bg(color(BG_HOVER)).text_color(color(TEXT_PRIMARY)))
                }
            })
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                if event.modifiers().secondary(cx) {
                    this.open_in_new_tab(Route::Page(id), window, cx);
                } else {
                    this.open_page(id, window, cx);
                }
            }))
            .on_drag(
                DraggedPage {
                    id,
                    label: label.clone(),
                },
                |dragged, _, _, cx| cx.new(|_| dragged.clone()),
            )
            // Indicador da página ativa: barra fina com o gradiente.
            .when(active, |this| {
                this.child(
                    div()
                        .absolute()
                        .left_0()
                        .top(px(6.))
                        .bottom(px(6.))
                        .w(px(2.))
                        .rounded_full()
                        .bg(accent_gradient()),
                )
            })
            .child(disclosure)
            .child(page_icon(page))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(page.display_title().to_string()),
            )
            .child(add_child)
            .when(in_tree, |this| this.children(drop_zones(id, cx)))
            .context_menu(move |menu, _, _| {
                let action = |label: &'static str,
                              run: fn(
                    &mut Workspace,
                    PageId,
                    &mut Window,
                    &mut Context<Workspace>,
                )| {
                    let this = this.clone();
                    PopupMenuItem::new(label).on_click(move |_, window, cx: &mut App| {
                        this.update(cx, |workspace, cx| run(workspace, id, window, cx))
                            .ok();
                    })
                };
                menu.item(action("Abrir em nova aba", |ws, id, window, cx| {
                    ws.open_in_new_tab(Route::Page(id), window, cx)
                }))
                .separator()
                .item(
                    action("Nova subpágina", |ws, id, window, cx| {
                        ws.new_page(Some(id), window, cx)
                    })
                    .icon(IconName::Plus),
                )
                .item(
                    action("Renomear", |ws, id, window, cx| {
                        ws.rename_page(id, window, cx)
                    })
                    .icon(LucideIcon::Pencil),
                )
                .item(
                    action(
                        if favorite {
                            "Remover dos favoritos"
                        } else {
                            "Adicionar aos favoritos"
                        },
                        |ws, id, _, cx| ws.toggle_favorite(id, cx),
                    )
                    .icon(if favorite {
                        IconName::StarOff
                    } else {
                        IconName::Star
                    }),
                )
                .separator()
                .item(action("Pedir à IA…", |ws, id, window, cx| {
                    ws.open_ai_page(id, window, cx)
                }))
                .item(action("Histórico", |ws, id, window, cx| {
                    ws.open_history(id, window, cx)
                }))
                .item(action("Compartilhar…", |ws, id, window, cx| {
                    ws.open_share(id, window, cx)
                }))
                .separator()
                .item(action("Copiar como Markdown", |ws, id, _, cx| {
                    ws.copy_page_markdown(id, cx)
                }))
                .item(action("Exportar como Markdown…", |ws, id, window, cx| {
                    ws.export_page(id, nebula_io::Format::Markdown, window, cx)
                }))
                .item(action("Exportar como HTML…", |ws, id, window, cx| {
                    ws.export_page(id, nebula_io::Format::Html, window, cx)
                }))
                .item(action("Exportar como PDF…", |ws, id, _, cx| {
                    ws.export_pdf(id, cx)
                }))
                .separator()
                .item(
                    action("Mover para a lixeira", |ws, id, window, cx| {
                        ws.trash_page(id, window, cx)
                    })
                    .icon(LucideIcon::Trash)
                    .danger(),
                )
            })
            .into_any_element()
    }
}

/// Faixas invisíveis sobre a linha que recebem a página arrastada: a de cima põe
/// antes, a do meio põe dentro e a de baixo põe depois.
fn drop_zones(target: PageId, cx: &mut Context<Workspace>) -> Vec<AnyElement> {
    let zone = |name: &'static str, placement: Placement| {
        div()
            .id(SharedString::from(format!("drop-{name}-{target}")))
            .test_support()
            .absolute()
            .left_0()
            .right_0()
            .on_drop(cx.listener(move |this, dragged: &DraggedPage, _, cx| {
                this.move_page(dragged.id, placement, cx)
            }))
    };
    let line = |style: gpui_kit::StyleRefinement| style.border_color(color(ACCENT_VIOLET));
    vec![
        zone("before", Placement::Before(target))
            .top_0()
            .h(px(DROP_EDGE))
            .drag_over::<DraggedPage>(move |style, _, _, _| line(style.border_t_2()))
            .into_any_element(),
        zone("inside", Placement::Inside(Some(target)))
            .top(px(DROP_EDGE))
            .bottom(px(DROP_EDGE))
            .drag_over::<DraggedPage>(|style, _, _, _| style.bg(color(ACCENT_VIOLET).opacity(0.16)))
            .into_any_element(),
        zone("after", Placement::After(target))
            .bottom_0()
            .h(px(DROP_EDGE))
            .drag_over::<DraggedPage>(move |style, _, _, _| line(style.border_b_2()))
            .into_any_element(),
    ]
}

fn page_icon(page: &PageMeta) -> AnyElement {
    match &page.icon {
        Some(emoji) => div()
            .w(px(18.))
            .flex_none()
            .text_sm()
            .child(emoji.clone())
            .into_any_element(),
        None => div()
            .w(px(18.))
            .flex_none()
            .flex()
            .justify_center()
            .text_color(color(TEXT_MUTED))
            .child(Icon::new(IconName::FileText).small())
            .into_any_element(),
    }
}

fn section_label(label: &'static str) -> impl IntoElement {
    div()
        .px_2()
        .pt_4()
        .pb_1()
        .text_xs()
        .font_weight(FontWeight::MEDIUM)
        .text_color(color(TEXT_FAINT))
        .child(label)
}

fn action_row(
    id: &'static str,
    icon: impl Into<Icon>,
    label: &'static str,
    badge: Option<SharedString>,
    active: bool,
) -> gpui_kit::base::ObservedElement<gpui_kit::Stateful<gpui_kit::Div>> {
    h_flex()
        .id(id)
        .test_support()
        .h(px(ROW_HEIGHT))
        .px_2()
        .gap_2()
        .rounded_md()
        .text_sm()
        .cursor_pointer()
        .map(|this| {
            if active {
                this.bg(accent_gradient_alpha(0.16))
                    .text_color(color(TEXT_PRIMARY))
            } else {
                this.text_color(color(TEXT_SECONDARY))
                    .hover(|style| style.bg(color(BG_HOVER)).text_color(color(TEXT_PRIMARY)))
            }
        })
        .child(
            div()
                .w(px(18.))
                .flex()
                .justify_center()
                .child(icon.into().small()),
        )
        .child(div().flex_1().child(label))
        .when_some(badge, |this, badge| {
            this.child(
                div()
                    .px_1p5()
                    .rounded_full()
                    .bg(color(BG_HOVER))
                    .text_xs()
                    .text_color(color(TEXT_MUTED))
                    .child(badge),
            )
        })
}
