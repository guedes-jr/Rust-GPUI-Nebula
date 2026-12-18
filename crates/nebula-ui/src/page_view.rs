use gpui_kit::{
    AnyElement, Context, FontWeight, IntoElement, ParentElement, SharedString, Styled, Window,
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
use nebula_theme::{MONO_FONT, accent_gradient, color, palette::*};

use crate::{assets::LucideIcon, workspace::Workspace};

const PAGE_MAX_WIDTH: f32 = 760.;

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
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let Some(page) = self.tree.get(id) else {
            return div().flex_1().into_any_element();
        };
        let children: Vec<AnyElement> = self
            .tree
            .children_of(Some(page.id))
            .map(|child| child_page_card(child, cx))
            .collect();
        let is_home = self.tree.roots().next().map(|root| root.id) == Some(id);

        let (scroll, column) = page_column("page-scroll");
        scroll
            .child(
                column
                    .child(self.page_header(page))
                    .map(|this| {
                        if is_home {
                            this.child(welcome())
                        } else {
                            this.child(empty_page_hint())
                        }
                    })
                    .when(!children.is_empty(), |this| {
                        this.child(
                            v_flex()
                                .gap_1()
                                .child(
                                    div()
                                        .text_xs()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(color(TEXT_FAINT))
                                        .pb_1()
                                        .child("Subpáginas"),
                                )
                                .children(children),
                        )
                    }),
            )
            .into_any_element()
    }

    fn page_header(&self, page: &PageMeta) -> impl IntoElement {
        v_flex()
            .gap_3()
            .when_some(page.icon.clone(), |this, icon| {
                this.child(div().text_size(px(44.)).line_height(px(52.)).child(icon))
            })
            .child(
                Input::new(&self.title_input)
                    .id("page-title")
                    .appearance(false)
                    .text_size(px(36.))
                    .line_height(px(44.))
                    .h(px(48.))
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

fn empty_page_hint() -> impl IntoElement {
    paragraph(
        "Esta página ainda está vazia. O editor de blocos (texto, listas, código e imagens) chega na Fase 2.",
    )
}

fn welcome() -> impl IntoElement {
    v_flex()
        .gap_5()
        .child(paragraph(
            "Bem-vindo ao Nebula. Organize as páginas na sidebar: arraste para mover, \
             clique com o botão direito para renomear, favoritar ou mandar para a lixeira. \
             Tudo é salvo automaticamente. Abaixo, uma prévia de como blocos de código vão ficar.",
        ))
        .child(code_preview())
        .child(
            h_flex()
                .flex_wrap()
                .gap_2()
                .text_sm()
                .text_color(color(TEXT_MUTED))
                .child(shortcut("⌘N / Ctrl+N"))
                .child("nova página")
                .child(div().px_1().child("·"))
                .child(shortcut("⌘\\ / Ctrl+\\"))
                .child("sidebar")
                .child(div().px_1().child("·"))
                .child(shortcut("⌘[ ⌘] / Alt+← →"))
                .child("voltar e avançar"),
        )
}

fn shortcut(keys: &'static str) -> impl IntoElement {
    div()
        .px_1p5()
        .py_0p5()
        .rounded_sm()
        .border_1()
        .border_color(color(BORDER))
        .bg(color(BG_ELEVATED))
        .font_family(MONO_FONT)
        .text_xs()
        .text_color(color(TEXT_SECONDARY))
        .child(keys)
}

/// Prévia estática de um bloco de código. O highlight de verdade (tree-sitter)
/// chega na Fase 3; aqui só as cores do tema.
fn code_preview() -> impl IntoElement {
    const KEYWORD: u32 = ACCENT_VIOLET_SOFT;
    const FUNCTION: u32 = ACCENT_BLUE_SOFT;
    const STRING: u32 = 0x7DD3C0;
    const COMMENT: u32 = TEXT_FAINT;

    let line = |parts: &[(u32, &'static str)]| {
        h_flex().children(
            parts
                .iter()
                .map(|(fg, text)| div().text_color(color(*fg)).child(*text)),
        )
    };

    v_flex()
        .rounded_lg()
        .border_1()
        .border_color(color(BORDER))
        .bg(color(BG_SURFACE))
        .overflow_hidden()
        .child(
            h_flex()
                .justify_between()
                .px_3()
                .py_1p5()
                .border_b_1()
                .border_color(color(BORDER_SUBTLE))
                .text_xs()
                .text_color(color(TEXT_MUTED))
                .child(
                    h_flex()
                        .gap_2()
                        .child(div().size(px(8.)).rounded_full().bg(accent_gradient()))
                        .child("rust"),
                )
                .child(
                    h_flex()
                        .gap_1()
                        .child(Icon::new(IconName::Copy).xsmall())
                        .child("Copiar"),
                ),
        )
        .child(
            v_flex()
                .px_4()
                .py_3()
                .font_family(MONO_FONT)
                .text_size(px(13.))
                .line_height(px(21.))
                .text_color(color(TEXT_PRIMARY))
                .child(line(&[(COMMENT, "// Abre a janela principal do Nebula")]))
                .child(line(&[
                    (KEYWORD, "fn "),
                    (FUNCTION, "main"),
                    (TEXT_PRIMARY, "() {"),
                ]))
                .child(line(&[
                    (TEXT_PRIMARY, "    gpui_kit::"),
                    (FUNCTION, "application"),
                    (TEXT_PRIMARY, "().run(|cx| {"),
                ]))
                .child(line(&[
                    (TEXT_PRIMARY, "        nebula_theme::"),
                    (FUNCTION, "init"),
                    (TEXT_PRIMARY, "(cx);"),
                ]))
                .child(line(&[
                    (TEXT_PRIMARY, "        "),
                    (FUNCTION, "open_workspace"),
                    (TEXT_PRIMARY, "(cx, "),
                    (STRING, "\"Nebula\""),
                    (TEXT_PRIMARY, ");"),
                ]))
                .child(line(&[(TEXT_PRIMARY, "    });")]))
                .child(line(&[(TEXT_PRIMARY, "}")])),
        )
}

fn child_page_card(page: &PageMeta, cx: &mut Context<Workspace>) -> AnyElement {
    let id = page.id;
    h_flex()
        .id(SharedString::from(format!("child-{id}")))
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
