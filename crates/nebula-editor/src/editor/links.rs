//! Links entre páginas: `[[` abre a lista de páginas do workspace; a escolhida
//! vira o título dela com um link `nebula://page/…`.

use nebula_model::{
    PageId,
    fuzzy::{fold, score},
    page_link,
};

use super::*;

/// Quantas páginas a lista mostra.
const MAX_PAGES: usize = 8;

/// Uma página que pode ser citada.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageRef {
    pub id: PageId,
    pub title: String,
    pub icon: Option<String>,
}

/// A lista `[[` aberta num bloco.
pub(super) struct LinkMenu {
    pub(super) block: BlockId,
    /// Offset do primeiro `[` no texto do bloco.
    pub(super) start: usize,
    pub(super) items: Vec<PageRef>,
    pub(super) selected: usize,
}

/// As páginas cujo título combina com `query`, as mais parecidas primeiro.
pub(super) fn filter_pages(pages: &[PageRef], query: &str) -> Vec<PageRef> {
    let folded = fold(query.trim());
    let mut found: Vec<(i32, usize, &PageRef)> = pages
        .iter()
        .enumerate()
        .filter_map(|(order, page)| score(&folded, &page.title).map(|score| (score, order, page)))
        .collect();
    found.sort_by_key(|(score, order, _)| (std::cmp::Reverse(*score), *order));
    found
        .into_iter()
        .take(MAX_PAGES)
        .map(|(_, _, page)| page.clone())
        .collect()
}

/// `[[` acabou de ser digitado com o cursor logo depois: devolve onde começa.
pub(super) fn opened_at(old: &str, new: &str, cursor: usize) -> Option<usize> {
    let start = cursor.checked_sub(2)?;
    (new.get(start..cursor) == Some("[[") && new.len() == old.len() + 1).then_some(start)
}

/// O que foi digitado depois de `[[`, enquanto a lista segue aberta.
pub(super) fn query(text: &str, start: usize, cursor: usize) -> Option<&str> {
    if text.get(start..start + 2) != Some("[[") || cursor < start + 2 {
        return None;
    }
    let query = text.get(start + 2..cursor)?;
    (!query.contains('\n') && !query.contains("]]")).then_some(query)
}

impl PageEditor {
    /// Acrescenta no fim da página um parágrafo `prefix` + `label`, com
    /// `label` como link para `page` ("Continua em Guia (parte 2)").
    pub fn append_page_link(
        &mut self,
        prefix: &str,
        page: PageId,
        label: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self
            .doc
            .push_link_paragraph(prefix, label, &page_link(page))
        {
            Ok(_) => {
                self.sync(window, cx);
                self.changed(cx);
            }
            Err(error) => cx.emit(EditorEvent::Error(error.to_string().into())),
        }
    }

    /// As páginas que `[[` oferece (o workspace atualiza quando mudam).
    pub fn set_pages(&mut self, pages: Vec<PageRef>) {
        self.pages = pages;
    }

    /// Abre, filtra ou fecha a lista `[[` depois de uma edição no bloco.
    pub(super) fn track_link_menu(&mut self, id: BlockId, old: &str, new: &str, cursor: usize) {
        match &mut self.link_menu {
            Some(menu) if menu.block == id => match query(new, menu.start, cursor) {
                Some(text) => {
                    menu.items = filter_pages(&self.pages, text);
                    menu.selected = 0;
                }
                None => self.link_menu = None,
            },
            _ => {
                self.link_menu = opened_at(old, new, cursor).map(|start| LinkMenu {
                    block: id,
                    start,
                    items: filter_pages(&self.pages, ""),
                    selected: 0,
                });
            }
        }
    }

    pub(super) fn link_menu_open_in(&self, id: BlockId) -> bool {
        self.link_menu
            .as_ref()
            .is_some_and(|menu| menu.block == id && !menu.items.is_empty())
    }

    pub(super) fn move_link_selection(&mut self, delta: isize, cx: &mut Context<Self>) {
        if let Some(menu) = &mut self.link_menu {
            let len = menu.items.len() as isize;
            if len > 0 {
                menu.selected = (menu.selected as isize + delta).rem_euclid(len) as usize;
                cx.notify();
            }
        }
    }

    /// Troca `[[consulta` pelo título da página, com o link para ela.
    pub(super) fn apply_page_link(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(menu) = self.link_menu.take() else {
            return;
        };
        let Some(page) = menu.items.get(index).cloned() else {
            return;
        };
        let id = menu.block;
        let Some(row) = self.row(id) else {
            return;
        };
        let cursor = row.input.cursor(cx);
        let mut text = row.block.text.clone();
        let end = cursor.clamp(menu.start + 2, text.len());
        let title = if page.title.trim().is_empty() {
            "Sem título".to_string()
        } else {
            page.title.clone()
        };
        text.replace_range(menu.start..end, &title);
        let range = menu.start..menu.start + title.len();

        self.doc.checkpoint();
        let linked = self.doc.set_text(id, &text).and_then(|()| {
            self.doc
                .set_link(id, range.clone(), Some(&page_link(page.id)))
        });
        self.doc.checkpoint();
        if linked.is_ok() {
            self.sync(window, cx);
            self.focus_block(id, Some(range.end), window, cx);
            self.changed(cx);
        }
    }

    /// Nome de uma página citada, para o aviso de link.
    pub(super) fn page_title(&self, id: PageId) -> Option<&str> {
        self.pages
            .iter()
            .find(|page| page.id == id)
            .map(|page| page.title.as_str())
    }

    pub(super) fn render_link_menu(&self, top: f32, cx: &mut Context<Self>) -> impl IntoElement {
        let menu = self
            .link_menu
            .as_ref()
            .expect("só desenhada com a lista aberta");
        let items: Vec<AnyElement> = menu
            .items
            .iter()
            .enumerate()
            .map(|(index, page)| {
                let active = index == menu.selected;
                h_flex()
                    .id(("page-link-item", index))
                    .test_support()
                    .h(px(32.))
                    .px_2()
                    .gap_2()
                    .rounded_md()
                    .cursor_pointer()
                    .text_sm()
                    .text_color(color(if active { TEXT_PRIMARY } else { TEXT_SECONDARY }))
                    .when(active, |this| this.bg(accent_gradient_alpha(0.18)))
                    .on_mouse_move(
                        cx.listener(move |this, _: &gpui_kit::MouseMoveEvent, _, cx| {
                            if let Some(menu) = &mut this.link_menu
                                && menu.selected != index
                            {
                                menu.selected = index;
                                cx.notify();
                            }
                        }),
                    )
                    .on_mouse_down(
                        gpui_kit::MouseButton::Left,
                        cx.listener(move |this, _: &gpui_kit::MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            this.apply_page_link(index, window, cx);
                        }),
                    )
                    .child(match &page.icon {
                        Some(icon) => div().w(px(18.)).child(icon.clone()).into_any_element(),
                        None => div()
                            .w(px(18.))
                            .text_color(color(TEXT_MUTED))
                            .child(Icon::new(IconName::FileText).small())
                            .into_any_element(),
                    })
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .child(if page.title.trim().is_empty() {
                                "Sem título".to_string()
                            } else {
                                page.title.clone()
                            }),
                    )
                    .into_any_element()
            })
            .collect();

        gpui_kit::deferred(
            v_flex()
                .id("page-link-menu")
                .test_support()
                .absolute()
                .top(px(top))
                .left(px(0.))
                .w(px(300.))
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
                        .child("Link para página"),
                )
                .children(items),
        )
        .with_priority(1)
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::*;
    use super::*;
    use gpui_kit::TestAppContext;

    #[gpui_kit::test]
    async fn double_bracket_links_a_page(cx: &mut TestAppContext) {
        let (window, editor) = open(cx, PageDoc::new());
        let runbooks = page("Runbooks");
        let target = runbooks.id;
        editor.update(cx, |editor, _| {
            editor.set_pages(vec![page("Início"), runbooks])
        });
        type_keys(cx, window, &["veja ", "[", "[", "run"]);
        assert!(editor.read_with(cx, |editor, _| editor.link_menu.is_some()));
        type_keys(cx, window, &["[enter]", " depois"]);
        let block = editor.read_with(cx, |editor, _| editor.doc().blocks()[0].clone());
        assert_eq!(block.text, "veja Runbooks depois");
        assert_eq!(block.spans.len(), 1);
        assert_eq!(block.spans[0].range, 5..13);
        assert_eq!(
            block.spans[0].marks.link.as_deref(),
            Some(page_link(target).as_str())
        );
        assert_eq!(
            editor.read_with(cx, |editor, _| editor.doc().linked_pages()),
            [target]
        );
    }

    #[gpui_kit::test]
    async fn escape_closes_the_page_list(cx: &mut TestAppContext) {
        let (window, editor) = open(cx, PageDoc::new());
        editor.update(cx, |editor, _| editor.set_pages(vec![page("Runbooks")]));
        type_keys(cx, window, &["[", "[", "[escape]", "x"]);
        assert!(editor.read_with(cx, |editor, _| editor.link_menu.is_none()));
        assert_eq!(
            editor.read_with(cx, |editor, _| editor.doc().blocks()[0].text.clone()),
            "[[x"
        );
    }

    fn page(title: &str) -> PageRef {
        PageRef {
            id: PageId::new(),
            title: title.into(),
            icon: None,
        }
    }

    #[test]
    fn opens_after_two_brackets_and_follows_the_query() {
        assert_eq!(opened_at("veja [", "veja [[", 7), Some(5));
        assert_eq!(opened_at("[", "[[", 2), Some(0));
        assert_eq!(opened_at("", "[[", 2), None, "colado de uma vez");
        assert_eq!(query("veja [[adr", 5, 10), Some("adr"));
        assert_eq!(query("veja [[adr]]", 5, 12), None);
        assert_eq!(query("veja adr", 5, 8), None);
    }

    #[test]
    fn filters_titles_without_accents() {
        let pages = [
            page("Decisões (ADRs)"),
            page("API Reference"),
            page("Runbooks"),
        ];
        let found = filter_pages(&pages, "decisoes");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].title, "Decisões (ADRs)");
        assert_eq!(filter_pages(&pages, "").len(), 3);
    }
}
