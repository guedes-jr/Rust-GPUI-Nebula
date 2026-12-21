//! Aviso de página grande: quando uma página passa dos limites de
//! [`nebula_model::size`], um cartão no rodapé dela oferece continuar numa
//! página nova (irmã, logo depois, com links de ida e volta) ou seguir na
//! mesma. Quem segue na mesma só volta a ver o aviso no próximo nível (o dobro
//! do limite, o triplo…).

use std::collections::HashMap;

use gpui_kit::{
    AnyElement, Context, FontWeight, IntoElement, ParentElement, Styled, TestSupportExt as _,
    Window,
    component::{
        Icon, IconName, Sizable,
        button::{Button, ButtonVariants},
        h_flex, v_flex,
    },
    div,
    prelude::*,
    px,
};
use nebula_model::{
    BlockKind, PageDoc, PageId, Placement, page_link,
    size::{PageSize, continuation_title},
};
use nebula_theme::{color, palette::*};

use crate::workspace::{Route, Workspace};

/// Chave, em `settings`, dos avisos dispensados: `id=nível` por linha.
pub(crate) const DISMISSED_SETTING: &str = "pages.size_dismissed";

pub(crate) fn decode_dismissed(text: &str) -> HashMap<PageId, u32> {
    text.lines()
        .filter_map(|line| {
            let (id, level) = line.split_once('=')?;
            let id = nebula_model::Uuid::parse_str(id.trim()).ok()?;
            Some((PageId(id), level.trim().parse().ok()?))
        })
        .collect()
}

fn encode_dismissed(dismissed: &HashMap<PageId, u32>) -> String {
    let mut lines: Vec<String> = dismissed
        .iter()
        .map(|(id, level)| format!("{id}={level}"))
        .collect();
    lines.sort();
    lines.join("\n")
}

impl Workspace {
    /// Anota o tamanho da página (ao abrir e a cada gravação) e redesenha se
    /// o aviso aparece ou some.
    pub(crate) fn note_page_size(&mut self, id: PageId, size: PageSize, cx: &mut Context<Self>) {
        let before = self.size_warning(id);
        self.page_sizes.insert(id, size);
        if self.size_warning(id).is_some() != before.is_some() {
            cx.notify();
        }
    }

    /// O tamanho da página, se ela merece o aviso agora.
    pub(crate) fn size_warning(&self, id: PageId) -> Option<PageSize> {
        let size = *self.page_sizes.get(&id)?;
        let dismissed = self.size_dismissed.get(&id).copied().unwrap_or(0);
        (size.level() > dismissed).then_some(size)
    }

    /// "Continuar aqui": some até a página chegar ao próximo nível.
    pub(crate) fn dismiss_size_warning(&mut self, id: PageId, cx: &mut Context<Self>) {
        let Some(size) = self.page_sizes.get(&id) else {
            return;
        };
        self.size_dismissed.insert(id, size.level());
        self.size_dismissed
            .retain(|page, _| self.tree.get(*page).is_some());
        if let Err(error) = self
            .store
            .set_setting(DISMISSED_SETTING, &encode_dismissed(&self.size_dismissed))
        {
            self.save_error = Some(format!("Não foi possível salvar: {error:#}").into());
        }
        cx.notify();
    }

    /// Cria a continuação de `id`: uma página irmã logo depois dela, com o
    /// título "… (parte N)", o mesmo ícone e um link de volta; `id` ganha no
    /// fim um link para ela. Abre a página nova com o cursor no fim.
    pub(crate) fn continue_in_new_page(
        &mut self,
        id: PageId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(page) = self.tree.get(id) else {
            return;
        };
        let (parent, icon) = (page.parent, page.icon.clone());
        let original = page.display_title().to_string();
        let title = continuation_title(&page.title);
        let Ok(next) = self.tree.create(parent) else {
            return;
        };
        self.tree.move_page(next, Placement::After(id)).ok();
        self.tree.rename(next, title.clone()).ok();
        self.tree.set_icon(next, icon).ok();

        let mut doc = PageDoc::new();
        let empty = doc.blocks()[0].id;
        let filled = doc
            .push_link_paragraph("Continuação de ", &original, &page_link(id))
            .and_then(|_| doc.delete(empty))
            .and_then(|()| {
                doc.insert_block(doc.len(), BlockKind::Paragraph, 0, "")
                    .map(drop)
            });
        if let Err(error) = filled {
            self.save_error = Some(format!("Não foi possível criar a página: {error}").into());
        }
        self.open_editor(next, doc, window, cx);
        self.dirty_content.insert(next);

        if let Some(open) = self.editors.get(&id) {
            open.editor.update(cx, |editor, cx| {
                editor.append_page_link("Continua em ", next, &title, window, cx)
            });
        }
        // A página original já foi continuada: não insiste neste nível.
        if self.size_warning(id).is_some() {
            self.dismiss_size_warning(id, cx);
        }
        self.changed(cx);
        self.navigate(Route::Page(next), window, cx);
        if let Some(open) = self.editors.get(&next) {
            open.editor
                .update(cx, |editor, cx| editor.focus_end(window, cx));
        }
        self.notify_user(format!("Continuando em \"{title}\""), cx);
    }

    /// O cartão do aviso, por cima do rodapé da página.
    pub(crate) fn render_size_warning(
        &self,
        id: PageId,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let size = self.size_warning(id)?;
        let card = h_flex()
            .id("size-warning")
            .test_support()
            .max_w(px(640.))
            .gap_3()
            .px_4()
            .py_3()
            .rounded_lg()
            .border_1()
            .border_color(color(BORDER))
            .bg(color(BG_ELEVATED))
            .shadow_lg()
            .child(
                Icon::new(IconName::TriangleAlert)
                    .small()
                    .text_color(color(ACCENT_VIOLET)),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::MEDIUM)
                            .child("Esta página está ficando grande"),
                    )
                    .child(div().text_xs().text_color(color(TEXT_MUTED)).child(format!(
                        "{}. Páginas menores abrem e salvam mais rápido.",
                        size.describe()
                    ))),
            )
            .child(
                Button::new("size-continue-here")
                    .ghost()
                    .small()
                    .label("Continuar aqui")
                    .on_click(cx.listener(move |this, _, _, cx| this.dismiss_size_warning(id, cx))),
            )
            .child(
                Button::new("size-new-page")
                    .primary()
                    .small()
                    .icon(Icon::new(IconName::Plus))
                    .label("Continuar em nova página")
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.continue_in_new_page(id, window, cx)
                    })),
            );
        Some(
            div()
                .absolute()
                .bottom_6()
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .px_6()
                .child(card)
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dismissed_levels_round_trip_and_ignore_junk() {
        let (a, b) = (PageId::new(), PageId::new());
        let dismissed = HashMap::from([(a, 1), (b, 3)]);
        assert_eq!(decode_dismissed(&encode_dismissed(&dismissed)), dismissed);
        assert!(decode_dismissed("lixo\nx=1\n=2").is_empty());
    }
}
