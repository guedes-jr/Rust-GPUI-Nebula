//! Ícone e capa da página: a grade de emojis, os gradientes de capa e as ações.

use gpui_kit::{
    AnyElement, Background, Context, Hsla, IntoElement, ObjectFit, ParentElement,
    PathPromptOptions, SharedString, Styled, StyledImage as _, TestSupportExt as _, Window,
    deferred, div, img, linear_color_stop, linear_gradient, prelude::*, px,
};
use nebula_covers::unsplash::{self, CoverPhoto};
use nebula_model::{PageId, PageMeta};
use nebula_theme::{color, palette::*};

use crate::{
    cover_picker::{CoverImage, PickerTab},
    workspace::Workspace,
};

/// Altura da faixa de capa.
pub(crate) const COVER_HEIGHT: f32 = 190.;

/// Emojis do seletor de ícone, pensados para documentação técnica.
pub(crate) const EMOJIS: &[&str] = &[
    "📄", "📘", "📗", "📙", "📕", "📝", "📌", "📎", "🗂️", "📁", "🧭", "🗺️", "🏠", "🏗️", "🧱", "📦",
    "🛠️", "⚙️", "🔧", "🧪", "🐛", "🧩", "🚀", "🔥", "💡", "✅", "⚠️", "❗", "🔒", "🔑", "🌐", "📡",
    "🖥️", "💾", "🧠", "📊", "📈", "🎯", "⭐", "💬",
];

/// Os gradientes de capa: pares de cores da paleta (e vizinhas), em 135°.
pub(crate) const GRADIENTS: &[(u32, u32)] = &[
    (ACCENT_VIOLET, ACCENT_BLUE),
    (ACCENT_INDIGO, 0x22D3EE),
    (0xF472B6, ACCENT_VIOLET),
    (ACCENT_BLUE, 0x14B8A6),
    (0xF59E0B, 0xF472B6),
    (0x334155, ACCENT_VIOLET),
];

/// O que a capa guarda: `gradient:<n>`, `asset:<id>` ou `unsplash:<foto>`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Cover {
    Gradient(usize),
    Asset(String),
    Unsplash(CoverPhoto),
}

impl Cover {
    pub(crate) fn parse(text: &str) -> Option<Self> {
        if let Some(index) = text.strip_prefix("gradient:") {
            return index
                .parse()
                .ok()
                .map(|index: usize| Cover::Gradient(index % GRADIENTS.len()));
        }
        if let Some(photo) = text.strip_prefix("unsplash:") {
            return CoverPhoto::decode(photo).map(Cover::Unsplash);
        }
        text.strip_prefix("asset:")
            .filter(|id| !id.is_empty())
            .map(|id| Cover::Asset(id.to_string()))
    }

    pub(crate) fn encode(&self) -> String {
        match self {
            Cover::Gradient(index) => format!("gradient:{index}"),
            Cover::Asset(id) => format!("asset:{id}"),
            Cover::Unsplash(photo) => format!("unsplash:{}", photo.encode()),
        }
    }
}

pub(crate) fn gradient(index: usize) -> Background {
    let (from, to) = GRADIENTS[index % GRADIENTS.len()];
    let hsla = |value: u32| -> Hsla { color(value) };
    linear_gradient(
        135.,
        linear_color_stop(hsla(from), 0.),
        linear_color_stop(hsla(to), 1.),
    )
}

/// Um botão pequeno e discreto que aparece sobre a capa ou acima do título.
fn chip(
    id: impl Into<SharedString>,
) -> gpui_kit::base::ObservedElement<gpui_kit::Stateful<gpui_kit::Div>> {
    div()
        .id(id.into())
        .test_support()
        .flex()
        .items_center()
        .gap_1()
        .px_2()
        .py_1()
        .rounded_md()
        .text_xs()
        .cursor_pointer()
        .text_color(color(TEXT_MUTED))
        .hover(|style| style.bg(color(BG_HOVER)).text_color(color(TEXT_PRIMARY)))
}

/// "Foto de Fulana no Unsplash", com links, no canto da capa.
fn cover_credit(photo: &CoverPhoto) -> AnyElement {
    let link = |id: &'static str, label: String, url: String| {
        div()
            .id(id)
            .test_support()
            .cursor_pointer()
            .underline()
            .on_click(move |_, _, cx| cx.open_url(&url))
            .child(label)
    };
    gpui_kit::component::h_flex()
        .absolute()
        .left(px(16.))
        .bottom(px(12.))
        .gap_1()
        .px_2()
        .py_0p5()
        .rounded_md()
        .bg(color(BG_ELEVATED).opacity(0.75))
        .text_xs()
        .text_color(color(TEXT_SECONDARY))
        .child("Foto de")
        .child(link(
            "cover-author",
            photo.author.clone(),
            photo.author_url.clone(),
        ))
        .child("no")
        .child(link(
            "cover-unsplash",
            "Unsplash".into(),
            unsplash::HOME_PAGE.into(),
        ))
        .into_any_element()
}

impl Workspace {
    pub(crate) fn set_page_icon(
        &mut self,
        id: PageId,
        icon: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.icon_picker = false;
        if self.tree.set_icon(id, icon).is_ok() {
            self.changed(cx);
        }
    }

    pub(crate) fn set_page_cover(
        &mut self,
        id: PageId,
        cover: Option<Cover>,
        cx: &mut Context<Self>,
    ) {
        if self
            .tree
            .set_cover(id, cover.map(|cover| cover.encode()))
            .is_ok()
        {
            if let Some(open) = self.editors.get(&id) {
                open.editor
                    .update(cx, |editor, cx| editor.refresh_chrome(cx));
            }
            self.load_cover_image(id, cx);
            self.changed(cx);
        }
    }

    /// Escolhe uma imagem do computador para a capa.
    pub(crate) fn pick_cover_image(
        &mut self,
        id: PageId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Usar como capa".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = chosen.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            this.update(cx, |this, cx| match this.assets.import_file(&path) {
                Ok(asset) if asset.is_image() => {
                    this.set_page_cover(id, Some(Cover::Asset(asset.id)), cx)
                }
                Ok(_) => {
                    this.save_error = Some("A capa precisa ser uma imagem".into());
                    cx.notify();
                }
                Err(error) => {
                    this.save_error =
                        Some(format!("Não foi possível usar a capa: {error:#}").into());
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// A faixa de capa, com as ações ao passar o mouse.
    pub(crate) fn render_cover(
        &self,
        page: &PageMeta,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let cover = page.cover.as_deref().and_then(Cover::parse)?;
        let id = page.id;
        let background: AnyElement = match &cover {
            Cover::Gradient(index) => div().size_full().bg(gradient(*index)).into_any_element(),
            Cover::Asset(asset) => img(self.assets.path(asset))
                .size_full()
                .object_fit(ObjectFit::Cover)
                .with_fallback(|| div().size_full().bg(gradient(0)).into_any_element())
                .into_any_element(),
            Cover::Unsplash(photo) => match self.covers.images.get(&photo.image_url) {
                Some(CoverImage::Ready(image)) => img(image.clone())
                    .size_full()
                    .object_fit(ObjectFit::Cover)
                    .with_fallback(|| div().size_full().bg(gradient(0)).into_any_element())
                    .into_any_element(),
                Some(CoverImage::Failed) => div().size_full().bg(gradient(0)).into_any_element(),
                _ => div().size_full().bg(color(BG_ELEVATED)).into_any_element(),
            },
        };
        let credit = match &cover {
            Cover::Unsplash(photo) => Some(cover_credit(photo)),
            _ => None,
        };
        Some(
            div()
                .id("page-cover")
                .test_support()
                .group("cover")
                .relative()
                .w_full()
                .h(px(COVER_HEIGHT))
                .flex_none()
                .overflow_hidden()
                .child(background)
                .children(credit)
                .child(
                    gpui_kit::component::h_flex()
                        .absolute()
                        .right(px(16.))
                        .bottom(px(12.))
                        .gap_1()
                        .p_0p5()
                        .rounded_lg()
                        .bg(color(BG_ELEVATED).opacity(0.9))
                        .opacity(0.)
                        .group_hover("cover", |style| style.opacity(1.))
                        .child(
                            chip("cover-change")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.open_cover_picker(PickerTab::Gallery, cx)
                                }))
                                .child("Trocar capa"),
                        )
                        .child(
                            chip("cover-remove")
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.covers.open = None;
                                    this.set_page_cover(id, None, cx)
                                }))
                                .child("Remover"),
                        ),
                )
                .into_any_element(),
        )
    }

    /// "Adicionar ícone" / "Adicionar capa", acima do título, ao passar o mouse.
    pub(crate) fn render_header_actions(
        &self,
        page: &PageMeta,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let id = page.id;
        gpui_kit::component::h_flex()
            .h(px(26.))
            .gap_1()
            .opacity(0.)
            .group_hover("page-header", |style| style.opacity(1.))
            .when(page.icon.is_none(), |this| {
                this.child(
                    chip("add-icon")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.icon_picker = !this.icon_picker;
                            cx.notify();
                        }))
                        .child("☺ Adicionar ícone"),
                )
            })
            .when(page.cover.is_none(), |this| {
                this.child(
                    chip("add-cover")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.set_page_cover(id, Some(Cover::Gradient(0)), cx);
                            this.open_cover_picker(PickerTab::Gallery, cx);
                        }))
                        .child("▭ Adicionar capa"),
                )
            })
    }

    /// A grade de emojis.
    pub(crate) fn render_icon_picker(
        &self,
        page: &PageMeta,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let id = page.id;
        let emojis: Vec<AnyElement> = EMOJIS
            .iter()
            .enumerate()
            .map(|(index, emoji)| {
                let icon = emoji.to_string();
                div()
                    .id(("emoji", index))
                    .test_support()
                    .size(px(34.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_md()
                    .text_size(px(20.))
                    .cursor_pointer()
                    .hover(|style| style.bg(color(BG_HOVER)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.set_page_icon(id, Some(icon.clone()), cx)
                    }))
                    .child(*emoji)
                    .into_any_element()
            })
            .collect();
        deferred(
            gpui_kit::component::v_flex()
                .id("icon-picker")
                .test_support()
                .absolute()
                .top(px(30.))
                .left_0()
                .w(px(8. * 36. + 16.))
                .p_2()
                .gap_2()
                .rounded_lg()
                .border_1()
                .border_color(color(BORDER))
                .bg(color(BG_ELEVATED))
                .shadow_lg()
                .occlude()
                .child(
                    gpui_kit::component::h_flex()
                        .justify_between()
                        .text_xs()
                        .text_color(color(TEXT_FAINT))
                        .child("Ícone")
                        .when(page.icon.is_some(), |this| {
                            this.child(
                                chip("icon-remove")
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.set_page_icon(id, None, cx)
                                    }))
                                    .child("Remover"),
                            )
                        }),
                )
                .child(div().flex().flex_wrap().gap_0p5().children(emojis)),
        )
        .with_priority(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn covers_parse_and_encode() {
        assert_eq!(Cover::parse("gradient:2"), Some(Cover::Gradient(2)));
        assert_eq!(
            Cover::parse("gradient:99"),
            Some(Cover::Gradient(99 % GRADIENTS.len()))
        );
        assert_eq!(
            Cover::parse("asset:ab.png"),
            Some(Cover::Asset("ab.png".into()))
        );
        assert_eq!(Cover::parse("asset:"), None);
        assert_eq!(Cover::parse("lixo"), None);
        let photo = Cover::Unsplash(CoverPhoto {
            image_url: "https://images.unsplash.com/photo-1?ixid=a".into(),
            author: "Ana Lima".into(),
            author_url: "https://unsplash.com/@ana".into(),
        });
        assert_eq!(Cover::parse(&photo.encode()), Some(photo));
        assert_eq!(Cover::parse("unsplash:https://example.com/a\nA\nB"), None);
        assert_eq!(Cover::Asset("x".into()).encode(), "asset:x");
    }
}
