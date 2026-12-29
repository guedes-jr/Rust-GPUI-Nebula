//! Ícone e capa da página: a grade de emojis, os gradientes de capa e as ações.

use std::{cell::Cell, rc::Rc, sync::Arc};

use gpui_kit::{
    AnyElement, App, Background, Bounds, Context, Hsla, ImgResourceLoader, IntoElement,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, PathPromptOptions,
    Pixels, RenderImage, Resource, SharedString, Styled, TestSupportExt as _, Window, canvas,
    deferred, div, fill, linear_color_stop, linear_gradient, point, prelude::*, px,
};
use nebula_covers::unsplash::{self, CoverPhoto};
use nebula_model::{PageId, PageMeta, split_cover_position};
use nebula_theme::{color, palette::*};

use crate::{
    cover_picker::{CoverImage, PickerTab},
    workspace::Workspace,
};

/// Altura máxima da faixa de capa.
const COVER_MAX_HEIGHT: f32 = 280.;

/// Altura da capa: 30% da janela, até `COVER_MAX_HEIGHT`.
pub(crate) fn cover_height(window: &Window) -> Pixels {
    (window.viewport_size().height * 0.3).min(px(COVER_MAX_HEIGHT))
}

/// Uma capa sendo reposicionada: arrastar a imagem muda a parte que aparece.
pub(crate) struct Reposition {
    page: PageId,
    /// Posição vertical ainda não salva, de 0 (topo) a 1 (base).
    position: f32,
    /// Onde o arrasto começou: a altura do mouse e a posição naquela hora.
    drag: Option<(Pixels, f32)>,
    /// Quanto da imagem sobra para fora da capa, medido ao desenhar.
    travel: Rc<Cell<Pixels>>,
}

/// A imagem da capa, na largura toda, mostrando a parte em `position`.
fn cover_image(
    load: impl Fn(&mut Window, &mut App) -> Option<Result<Arc<RenderImage>, ()>> + 'static,
    position: f32,
    travel: Option<Rc<Cell<Pixels>>>,
) -> AnyElement {
    canvas(
        move |_, window, cx| load(window, cx),
        move |bounds, image, window, _| {
            let image = match image {
                Some(Ok(image)) => image,
                // Não deu para ler: um gradiente no lugar.
                Some(Err(())) => return window.paint_quad(fill(bounds, gradient(0))),
                None => return window.paint_quad(fill(bounds, color(BG_ELEVATED))),
            };
            let size = image.size(0);
            let (width, height) = (size.width.0 as f32, size.height.0 as f32);
            if width <= 0. || height <= 0. {
                return;
            }
            let scale = (bounds.size.width / width).max(bounds.size.height / height);
            let drawn = gpui_kit::size(scale * width, scale * height);
            let over = drawn - bounds.size;
            if let Some(travel) = travel {
                travel.set(over.height);
            }
            let origin = bounds.origin - point(over.width * 0.5, over.height * position);
            window
                .paint_image(
                    bounds,
                    Bounds::new(origin, drawn),
                    Default::default(),
                    image,
                    0,
                    false,
                )
                .ok();
        },
    )
    .size_full()
    .into_any_element()
}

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
        let (text, _) = split_cover_position(text);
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
        self.covers.reposition = None;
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

    fn start_reposition(&mut self, page: PageId, position: f32, cx: &mut Context<Self>) {
        self.covers.open = None;
        self.covers.reposition = Some(Reposition {
            page,
            position,
            drag: None,
            travel: Rc::default(),
        });
        cx.notify();
    }

    fn drag_cover(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(moving) = &mut self.covers.reposition else {
            return;
        };
        if event.pressed_button != Some(MouseButton::Left) {
            moving.drag = None;
            return;
        }
        let travel = moving.travel.get();
        if let Some((from, position)) = moving.drag
            && travel > px(0.)
        {
            moving.position = (position - (event.position.y - from) / travel).clamp(0., 1.);
            cx.notify();
        }
    }

    /// Guarda a posição escolhida no fim do texto da capa.
    fn save_cover_position(&mut self, cx: &mut Context<Self>) {
        let Some(moving) = self.covers.reposition.take() else {
            return;
        };
        let Some(cover) = self
            .tree
            .get(moving.page)
            .and_then(|page| page.cover.as_deref())
        else {
            return;
        };
        let (base, _) = split_cover_position(cover);
        let cover = match (moving.position * 100.).round() as u8 {
            50 => base.to_string(),
            y => format!("{base}#y={y}"),
        };
        if self.tree.set_cover(moving.page, Some(cover)).is_ok() {
            self.changed(cx);
        }
    }

    /// A faixa de capa, com as ações ao passar o mouse.
    pub(crate) fn render_cover(
        &self,
        page: &PageMeta,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let stored = page.cover.as_deref()?;
        let cover = Cover::parse(stored)?;
        let id = page.id;
        let moving = self
            .covers
            .reposition
            .as_ref()
            .filter(|moving| moving.page == id);
        let repositioning = moving.is_some();
        let saved_position = split_cover_position(stored).1;
        let position = moving.map_or(saved_position, |moving| moving.position);
        let travel = moving.map(|moving| moving.travel.clone());
        let movable = !matches!(cover, Cover::Gradient(_));
        let background: AnyElement = match &cover {
            Cover::Gradient(index) => div().size_full().bg(gradient(*index)).into_any_element(),
            Cover::Asset(asset) => {
                let file = Resource::Path(self.assets.path(asset).into());
                cover_image(
                    move |window, cx| {
                        let loaded = window.use_asset::<ImgResourceLoader>(&file, cx)?;
                        Some(loaded.map_err(|_| ()))
                    },
                    position,
                    travel,
                )
            }
            Cover::Unsplash(photo) => match self.covers.images.get(&photo.image_url) {
                Some(CoverImage::Ready(image)) => {
                    let image = image.clone();
                    cover_image(
                        move |window, cx| image.clone().use_render_image(window, cx).map(Ok),
                        position,
                        travel,
                    )
                }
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
                .h(cover_height(window))
                .flex_none()
                .overflow_hidden()
                .child(background)
                .children(credit)
                .when(repositioning, |this| {
                    this.cursor_grab()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, event: &MouseDownEvent, _, cx| {
                                cx.stop_propagation();
                                if let Some(moving) = &mut this.covers.reposition {
                                    moving.drag = Some((event.position.y, moving.position));
                                }
                            }),
                        )
                        .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                            this.drag_cover(event, cx)
                        }))
                        .on_mouse_up(
                            MouseButton::Left,
                            cx.listener(|this, _: &MouseUpEvent, _, _| {
                                if let Some(moving) = &mut this.covers.reposition {
                                    moving.drag = None;
                                }
                            }),
                        )
                        .child(
                            div()
                                .absolute()
                                .inset_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(
                                    div()
                                        .px_3()
                                        .py_1()
                                        .rounded_md()
                                        .bg(color(BG_ELEVATED).opacity(0.8))
                                        .text_xs()
                                        .text_color(color(TEXT_PRIMARY))
                                        .child("Arraste a imagem para reposicionar"),
                                ),
                        )
                        .child(
                            gpui_kit::component::h_flex()
                                .absolute()
                                .right(px(16.))
                                .bottom(px(12.))
                                .gap_1()
                                .p_0p5()
                                .rounded_lg()
                                .bg(color(BG_ELEVATED).opacity(0.9))
                                .child(
                                    chip("cover-position-save")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.save_cover_position(cx)
                                        }))
                                        .child("Salvar posição"),
                                )
                                .child(
                                    chip("cover-position-cancel")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.covers.reposition = None;
                                            cx.notify();
                                        }))
                                        .child("Cancelar"),
                                ),
                        )
                })
                .when(!repositioning, |this| {
                    this.child(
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
                            .when(movable, |this| {
                                this.child(
                                    chip("cover-reposition")
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.start_reposition(id, saved_position, cx)
                                        }))
                                        .child("Reposicionar"),
                                )
                            })
                            .child(
                                chip("cover-remove")
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.covers.open = None;
                                        this.set_page_cover(id, None, cx)
                                    }))
                                    .child("Remover"),
                            ),
                    )
                })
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
        assert_eq!(
            Cover::parse("asset:ab.png#y=30"),
            Some(Cover::Asset("ab.png".into())),
            "a posição não faz parte do arquivo"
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
