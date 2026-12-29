use gpui_kit::{
    AnyElement, Context, FontWeight, IntoElement, ParentElement, SharedString, Styled,
    TestSupportExt as _, Window,
    component::{
        Icon, IconName, Sizable,
        button::{Button, ButtonVariants},
        h_flex,
        input::Input,
        v_flex,
    },
    div,
    prelude::*,
    px,
};
use nebula_model::{PageId, PageMeta};
use nebula_theme::{accent_gradient, color, palette::*};

use crate::{assets::LucideIcon, workspace::Workspace};

const PAGE_MAX_WIDTH: f32 = 760.;
/// Lado do ícone da página.
const ICON_SIZE: f32 = 78.;
/// Quanto do ícone fica sobre a capa.
const ICON_OVERLAP: f32 = 42.;

/// Coluna central com a largura de leitura, rolável.
fn page_column(id: &'static str) -> (gpui_kit::Stateful<gpui_kit::Div>, gpui_kit::Div) {
    (
        div().id(id).flex_1().h_full().min_w_0().overflow_y_scroll(),
        v_flex()
            .mx_auto()
            .w_full()
            .max_w(px(PAGE_MAX_WIDTH))
            .px_12()
            .pt_16()
            .pb_24()
            .gap_6(),
    )
}

impl Workspace {
    pub(crate) fn render_page(
        &self,
        id: PageId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        // O editor ocupa a área toda e rola sozinho: capa, título e rodapé são
        // itens da lista dele (PageChrome), para a página ser uma rolagem só.
        match self.editors.get(&id) {
            Some(open) => div()
                .id("page-area")
                .relative()
                .flex_1()
                .h_full()
                .min_w_0()
                .child(open.editor.clone())
                .children(self.render_size_warning(id, cx))
                .children(self.render_cover_picker(id, window, cx))
                .into_any_element(),
            None => self.render_unreadable(id, cx),
        }
    }

    /// No lugar de uma página cujo conteúdo não deu para ler.
    fn render_unreadable(&self, id: PageId, cx: &mut Context<Self>) -> AnyElement {
        let Some(error) = self.unreadable.get(&id).cloned() else {
            return div().flex_1().into_any_element();
        };
        v_flex()
            .id("page-unreadable")
            .test_support()
            .flex_1()
            .items_center()
            .justify_center()
            .gap_3()
            .p_12()
            .child(div().text_lg().child("Não foi possível ler esta página"))
            .child(
                div()
                    .max_w(px(460.))
                    .text_sm()
                    .text_color(color(TEXT_MUTED))
                    .child(format!(
                        "Ela continua guardada como está, e o Nebula não grava por cima. \
                         Você pode restaurar um backup de antes do problema. ({error})"
                    )),
            )
            .child(
                Button::new("open-backups")
                    .primary()
                    .small()
                    .label("Ver backups")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_settings_tab(crate::settings::SettingsTab::Backup, window, cx)
                    })),
            )
            .into_any_element()
    }

    /// A largura que o editor dá aos blocos da página `id`: o topo e o rodapé
    /// usam a mesma, para tudo começar na mesma linha.
    fn page_width(&self, id: PageId, cx: &Context<Self>) -> gpui_kit::Pixels {
        self.editors
            .get(&id)
            .map_or(px(self.settings.page_width()), |open| {
                open.editor.read(cx).page_width()
            })
    }

    /// Capa, ícone e título da página, no topo da lista do editor.
    pub(crate) fn render_page_top(
        &self,
        id: PageId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(page) = self.tree.get(id) else {
            return div().into_any_element();
        };
        let cover = self.render_cover(page, window, cx);
        // Com capa, o ícone fica sobre a borda dela e o título logo abaixo.
        let top = match (cover.is_some(), page.icon.is_some()) {
            (true, true) => 0.,
            (true, false) => 16.,
            (false, _) => 64.,
        };
        v_flex()
            .w_full()
            .children(cover)
            .child(
                div().w_full().flex().justify_center().child(
                    div()
                        .w_full()
                        .max_w(self.page_width(id, cx))
                        .px_12()
                        .pt(px(top))
                        .pb_6()
                        .child(self.page_header(page, cx)),
                ),
            )
            .into_any_element()
    }

    /// Subpáginas e "Mencionada em", no fim da lista do editor.
    pub(crate) fn render_page_bottom(&self, id: PageId, cx: &mut Context<Self>) -> AnyElement {
        let children: Vec<AnyElement> = self
            .tree
            .children_of(Some(id))
            .map(|child| child_page_card("child", child, cx))
            .collect();
        let backlinks: Vec<AnyElement> = self
            .backlinks(id)
            .into_iter()
            .filter_map(|source| self.tree.get(source))
            .map(|source| child_page_card("backlink", source, cx))
            .collect();
        div()
            .w_full()
            .flex()
            .justify_center()
            .child(
                v_flex()
                    .w_full()
                    .max_w(self.page_width(id, cx))
                    .px_12()
                    .pt_6()
                    .pb_24()
                    .gap_6()
                    .child(page_list("Subpáginas", children))
                    .child(page_list("Mencionada em", backlinks)),
            )
            .into_any_element()
    }

    fn page_header(&self, page: &PageMeta, cx: &mut Context<Self>) -> impl IntoElement {
        let over_cover = page.cover.is_some() && page.icon.is_some();
        v_flex()
            .id("page-header")
            .group("page-header")
            .gap_3()
            .relative()
            // Com ícone e capa não há o que adicionar: a linha some.
            .when(!over_cover, |this| {
                this.child(self.render_header_actions(page, cx))
            })
            .when_some(page.icon.clone(), |this, icon| {
                this.child(
                    div()
                        .id("page-icon")
                        .test_support()
                        .w(px(ICON_SIZE))
                        .rounded_lg()
                        .cursor_pointer()
                        .hover(|style| style.bg(color(BG_HOVER)))
                        .when(over_cover, |this| this.mt(px(-ICON_OVERLAP)))
                        .mb_2()
                        .text_size(px(ICON_SIZE * 0.86))
                        .line_height(px(ICON_SIZE))
                        .flex()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.icon_picker = !this.icon_picker;
                            cx.notify();
                        }))
                        .child(icon),
                )
            })
            .when(self.icon_picker, |this| {
                this.child(self.render_icon_picker(page, cx))
            })
            .child(
                Input::new(&self.title_input)
                    .id("page-title")
                    .appearance(false)
                    .text_size(px(40.))
                    .line_height(px(48.))
                    .h(px(52.))
                    .px_0()
                    .font_weight(FontWeight::BOLD)
                    .text_color(color(TEXT_PRIMARY)),
            )
            .child(
                div()
                    .w(px(56.))
                    .h(px(3.))
                    .rounded_full()
                    .bg(accent_gradient()),
            )
    }

    pub(crate) fn render_trash(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let trashed = self.tree.trashed();
        let count = trashed.len();
        let rows: Vec<AnyElement> = trashed
            .into_iter()
            .map(|page| self.trash_row(page, cx))
            .collect();

        let (scroll, column) = page_column("trash-scroll");
        scroll.child(
            column
                .child(
                    v_flex()
                        .gap_3()
                        .child(
                            h_flex()
                                .justify_between()
                                .child(
                                    div()
                                        .text_size(px(36.))
                                        .line_height(px(44.))
                                        .font_weight(FontWeight::BOLD)
                                        .child("Lixeira"),
                                )
                                .when(count > 0, |this| {
                                    this.child(
                                        Button::new("empty-trash")
                                            .danger()
                                            .small()
                                            .label("Esvaziar lixeira")
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.empty_trash(window, cx)
                                            })),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .w(px(56.))
                                .h(px(3.))
                                .rounded_full()
                                .bg(accent_gradient()),
                        ),
                )
                .child(paragraph(if count == 0 {
                    "A lixeira está vazia."
                } else {
                    "Páginas na lixeira levam as subpáginas junto. Restaure para devolvê-las à árvore, ou exclua de vez."
                }))
                .child(v_flex().gap_1().children(rows)),
        )
    }

    fn trash_row(&self, page: &PageMeta, cx: &mut Context<Self>) -> AnyElement {
        let id = page.id;
        let parent: SharedString = page
            .parent
            .and_then(|parent| self.tree.get(parent))
            .map_or_else(
                || "na raiz".into(),
                |parent| format!("em {}", parent.display_title()).into(),
            );
        let subpages = self.tree.subtree(id).len() - 1;

        h_flex()
            .id(SharedString::from(format!("trash-{id}")))
            .gap_3()
            .px_3()
            .py_2()
            .rounded_md()
            .border_1()
            .border_color(color(BORDER_SUBTLE))
            .bg(color(BG_SURFACE))
            .child(match &page.icon {
                Some(icon) => div().child(icon.clone()).into_any_element(),
                None => div()
                    .text_color(color(TEXT_MUTED))
                    .child(Icon::new(IconName::FileText).small())
                    .into_any_element(),
            })
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .text_color(color(TEXT_PRIMARY))
                            .child(page.display_title().to_string()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(color(TEXT_MUTED))
                            .child(match subpages {
                                0 => parent.to_string(),
                                1 => format!("{parent} · 1 subpágina"),
                                n => format!("{parent} · {n} subpáginas"),
                            }),
                    ),
            )
            .child(
                Button::new(SharedString::from(format!("restore-{id}")))
                    .ghost()
                    .small()
                    .icon(Icon::new(IconName::Undo2))
                    .label("Restaurar")
                    .on_click(cx.listener(move |this, _, _, cx| this.restore_page(id, cx))),
            )
            .child(
                Button::new(SharedString::from(format!("delete-{id}")))
                    .ghost()
                    .small()
                    .icon(Icon::new(LucideIcon::Trash))
                    .tooltip("Excluir de vez")
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.delete_page(id, window, cx)),
                    ),
            )
            .into_any_element()
    }

    pub(crate) fn render_no_pages(&self, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .flex_1()
            .h_full()
            .items_center()
            .justify_center()
            .gap_4()
            .child(paragraph("Nenhuma página por aqui ainda."))
            .child(
                Button::new("first-page")
                    .primary()
                    .icon(Icon::new(IconName::Plus))
                    .label("Criar página")
                    .on_click(cx.listener(|this, _, window, cx| this.new_page(None, window, cx))),
            )
    }
}

fn paragraph(text: &'static str) -> impl IntoElement {
    div()
        .text_color(color(TEXT_SECONDARY))
        .line_height(px(26.))
        .child(text)
}

/// Lista de páginas com um título pequeno; vazia, não aparece.
fn page_list(label: &'static str, pages: Vec<AnyElement>) -> impl IntoElement {
    v_flex().gap_1().when(!pages.is_empty(), |this| {
        this.child(
            div()
                .text_xs()
                .font_weight(FontWeight::MEDIUM)
                .text_color(color(TEXT_FAINT))
                .pb_1()
                .child(label),
        )
        // Clicar na lista não é clicar no espaço vazio abaixo do texto.
        .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| {
            cx.stop_propagation()
        })
        .children(pages)
    })
}

fn child_page_card(
    prefix: &'static str,
    page: &PageMeta,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let id = page.id;
    h_flex()
        .id(SharedString::from(format!("{prefix}-{id}")))
        .test_support()
        .gap_2()
        .px_2()
        .py_1p5()
        .rounded_md()
        .text_color(color(TEXT_SECONDARY))
        .cursor_pointer()
        .hover(|style| style.bg(color(BG_HOVER)).text_color(color(TEXT_PRIMARY)))
        .on_click(cx.listener(move |this, _, window, cx| this.open_page(id, window, cx)))
        .child(match &page.icon {
            Some(icon) => div().child(icon.clone()).into_any_element(),
            None => div()
                .text_color(color(TEXT_MUTED))
                .child(Icon::new(IconName::FileText).small())
                .into_any_element(),
        })
        .child(
            div()
                .border_b_1()
                .border_color(color(BORDER))
                .child(page.display_title().to_string()),
        )
        .into_any_element()
}
