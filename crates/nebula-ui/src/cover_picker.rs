//! O seletor de capa: a galeria do app, a busca no Unsplash e uma imagem do
//! computador.
//!
//! As fotos do Unsplash não são copiadas para os assets (a API deles exige
//! mostrar a imagem pelo endereço original): a capa guarda o endereço e o
//! crédito, e a imagem é baixada uma vez por sessão. Sem internet, a capa
//! mostra um gradiente.

use std::{collections::HashMap, sync::Arc};

use gpui_kit::{
    AnyElement, Context, Entity, Image, ImageFormat, IntoElement, ObjectFit, ParentElement,
    SharedString, Styled, StyledImage as _, Subscription, TestSupportExt as _, Window,
    component::{
        Sizable,
        button::{Button, ButtonVariants},
        h_flex,
        input::{Input, InputEvent, InputState},
        v_flex,
    },
    div, img,
    prelude::*,
    px,
};
use nebula_covers::{
    gallery::GALLERY,
    unsplash::{self, CoverPhoto, Found},
};
use nebula_model::PageId;
use nebula_theme::{color, palette::*};

use crate::{
    cover::{Cover, GRADIENTS, cover_height, gradient},
    settings::chip,
    workspace::Workspace,
};

/// Buscas prontas: (rótulo, termo). O Unsplash acha mais em inglês.
const SUGGESTIONS: &[(&str, &str)] = &[
    ("Montanhas", "mountains"),
    ("Floresta", "forest"),
    ("Mar", "ocean"),
    ("Tecnologia", "technology"),
    ("Arquitetura", "architecture"),
    ("Texturas", "abstract texture"),
];

const THUMB_WIDTH: f32 = 142.;
const THUMB_HEIGHT: f32 = 64.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PickerTab {
    Gallery,
    Unsplash,
}

/// A chave de acesso ao Unsplash.
#[derive(Clone, PartialEq, Eq)]
pub(crate) enum KeyState {
    /// Ainda não lida: o chaveiro só é aberto quando a aba do Unsplash é.
    Unread,
    Loading,
    Missing,
    Ready(String),
}

/// A imagem de uma capa do Unsplash nesta sessão.
pub(crate) enum CoverImage {
    Loading,
    Ready(Arc<Image>),
    Failed,
}

pub(crate) struct SearchResult {
    pub(crate) found: Found,
    pub(crate) thumb: Arc<Image>,
}

pub(crate) struct CoverState {
    /// A capa sendo reposicionada, se houver.
    pub(crate) reposition: Option<crate::cover::Reposition>,
    /// O seletor aberto, na página atual.
    pub(crate) open: Option<PickerTab>,
    pub(crate) key: KeyState,
    query_input: Entity<InputState>,
    key_input: Entity<InputState>,
    /// O termo da busca mostrada.
    query: String,
    pub(crate) results: Vec<SearchResult>,
    page: u32,
    total_pages: u32,
    searching: bool,
    /// Muda a cada busca nova: respostas de buscas antigas são ignoradas.
    generation: u32,
    error: Option<SharedString>,
    pub(crate) images: HashMap<String, CoverImage>,
    _subscriptions: [Subscription; 2],
}

impl CoverState {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Workspace>) -> Self {
        let query_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Buscar no Unsplash (em inglês)"));
        let key_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Access Key")
                .masked(true)
        });
        let subscriptions = [
            cx.subscribe_in(&query_input, window, |this, input, event, _, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    let query = input.read(cx).value().to_string();
                    this.search_unsplash(query, cx);
                }
            }),
            cx.subscribe_in(&key_input, window, |this, _, event, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.save_unsplash_key(window, cx);
                }
            }),
        ];
        Self {
            reposition: None,
            open: None,
            key: KeyState::Unread,
            query_input,
            key_input,
            query: String::new(),
            results: Vec::new(),
            page: 0,
            total_pages: 0,
            searching: false,
            generation: 0,
            error: None,
            images: HashMap::new(),
            _subscriptions: subscriptions,
        }
    }
}

fn jpeg(bytes: Vec<u8>) -> Arc<Image> {
    Arc::new(Image::from_bytes(ImageFormat::Jpeg, bytes))
}

impl Workspace {
    pub(crate) fn open_cover_picker(&mut self, tab: PickerTab, cx: &mut Context<Self>) {
        self.covers.open = Some(tab);
        self.covers.error = None;
        if tab == PickerTab::Unsplash && self.covers.key == KeyState::Unread {
            self.covers.key = KeyState::Loading;
            self.background(cx, unsplash::load_key, |this, key, _| {
                this.covers.key = match key {
                    Ok(Some(key)) => KeyState::Ready(key),
                    Ok(None) => KeyState::Missing,
                    Err(error) => {
                        this.covers.error = Some(format!("{error:#}").into());
                        KeyState::Missing
                    }
                };
            });
        }
        cx.notify();
    }

    fn close_cover_picker(&mut self, cx: &mut Context<Self>) {
        self.covers.open = None;
        cx.notify();
    }

    fn save_unsplash_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let key = self.covers.key_input.read(cx).value().trim().to_string();
        if key.is_empty() {
            return;
        }
        self.covers
            .key_input
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.covers.key = KeyState::Loading;
        self.covers.error = None;
        self.background(
            cx,
            move || unsplash::save_key(&key).map(|()| key),
            |this, saved, _| match saved {
                Ok(key) => this.covers.key = KeyState::Ready(key),
                Err(error) => {
                    this.covers.key = KeyState::Missing;
                    this.covers.error = Some(format!("{error:#}").into());
                }
            },
        );
        cx.notify();
    }

    fn search_unsplash(&mut self, query: String, cx: &mut Context<Self>) {
        let query = query.trim().to_string();
        if query.is_empty() {
            return;
        }
        self.covers.query = query;
        self.covers.results.clear();
        self.covers.page = 0;
        self.covers.total_pages = 0;
        self.covers.generation += 1;
        self.covers.searching = false;
        self.load_search_page(cx);
    }

    /// A próxima página da busca atual.
    fn load_search_page(&mut self, cx: &mut Context<Self>) {
        let KeyState::Ready(key) = self.covers.key.clone() else {
            return;
        };
        if self.covers.searching {
            return;
        }
        self.covers.searching = true;
        self.covers.error = None;
        let (query, page) = (self.covers.query.clone(), self.covers.page + 1);
        let generation = self.covers.generation;
        self.background(
            cx,
            move || {
                let found = unsplash::search(&key, &query, page)?;
                let urls: Vec<String> = found
                    .photos
                    .iter()
                    .map(|photo| photo.thumb_url.clone())
                    .collect();
                let results: Vec<SearchResult> = found
                    .photos
                    .into_iter()
                    .zip(unsplash::fetch_images(&urls)?)
                    .filter_map(|(found, thumb)| {
                        Some(SearchResult {
                            found,
                            thumb: jpeg(thumb.ok()?),
                        })
                    })
                    .collect();
                Ok((results, found.total_pages))
            },
            move |this, loaded, _| {
                if this.covers.generation != generation {
                    return;
                }
                this.covers.searching = false;
                match loaded {
                    Ok((results, total_pages)) => {
                        this.covers.page = page;
                        this.covers.total_pages = total_pages;
                        this.covers.results.extend(results);
                    }
                    Err(error) => this.covers.error = Some(format!("{error:#}").into()),
                }
            },
        );
        cx.notify();
    }

    /// Usa a foto `index` da galeria (copiada para os assets do workspace).
    pub(crate) fn use_gallery_cover(&mut self, id: PageId, index: usize, cx: &mut Context<Self>) {
        let Some(photo) = GALLERY.get(index) else {
            return;
        };
        match self
            .assets
            .import_bytes(photo.image, &format!("{}.jpg", photo.slug))
        {
            Ok(asset) => self.set_page_cover(id, Some(Cover::Asset(asset.id)), cx),
            Err(error) => {
                self.covers.error = Some(format!("Não foi possível usar a capa: {error:#}").into());
                cx.notify();
            }
        }
    }

    fn use_unsplash_cover(&mut self, id: PageId, index: usize, cx: &mut Context<Self>) {
        let Some(result) = self.covers.results.get(index) else {
            return;
        };
        let cover = result.found.cover.clone();
        let location = result.found.download_location.clone();
        self.set_page_cover(id, Some(Cover::Unsplash(cover)), cx);
        if let KeyState::Ready(key) = self.covers.key.clone() {
            // É só a contagem de uso deles: se falhar, a capa vale assim mesmo.
            self.background(
                cx,
                move || unsplash::track_download(&key, &location),
                |_, _, _| {},
            );
        }
    }

    /// Baixa a imagem da capa da página, se ela for do Unsplash e ainda não
    /// estiver na memória.
    pub(crate) fn load_cover_image(&mut self, id: PageId, cx: &mut Context<Self>) {
        let cover = self
            .tree
            .get(id)
            .and_then(|page| page.cover.as_deref())
            .and_then(Cover::parse);
        let Some(Cover::Unsplash(CoverPhoto { image_url, .. })) = cover else {
            return;
        };
        if matches!(
            self.covers.images.get(&image_url),
            Some(CoverImage::Loading | CoverImage::Ready(_))
        ) {
            return;
        }
        self.covers
            .images
            .insert(image_url.clone(), CoverImage::Loading);
        let url = image_url.clone();
        self.background(
            cx,
            move || unsplash::fetch_image(&url),
            move |this, bytes, cx| {
                let image = match bytes {
                    Ok(bytes) => CoverImage::Ready(jpeg(bytes)),
                    Err(_) => CoverImage::Failed,
                };
                this.covers.images.insert(image_url, image);
                for open in this.editors.values() {
                    open.editor
                        .update(cx, |editor, cx| editor.refresh_chrome(cx));
                }
            },
        );
    }

    /// O painel do seletor, sobre a página, logo abaixo da capa.
    pub(crate) fn render_cover_picker(
        &self,
        id: PageId,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let tab = self.covers.open?;
        let header = h_flex()
            .gap_2()
            .child(
                chip(
                    "cover-tab-gallery".into(),
                    "Galeria".into(),
                    tab == PickerTab::Gallery,
                )
                .on_click(
                    cx.listener(|this, _, _, cx| this.open_cover_picker(PickerTab::Gallery, cx)),
                ),
            )
            .child(
                chip(
                    "cover-tab-unsplash".into(),
                    "Unsplash".into(),
                    tab == PickerTab::Unsplash,
                )
                .on_click(
                    cx.listener(|this, _, _, cx| this.open_cover_picker(PickerTab::Unsplash, cx)),
                ),
            )
            .child(div().flex_1())
            .child(
                chip("cover-file".into(), "Do computador…".into(), false).on_click(
                    cx.listener(move |this, _, window, cx| this.pick_cover_image(id, window, cx)),
                ),
            );
        let content = match tab {
            PickerTab::Gallery => self.render_gallery(id, cx),
            PickerTab::Unsplash => self.render_unsplash(id, cx),
        };
        Some(
            v_flex()
                .id("cover-picker")
                .test_support()
                .absolute()
                .top(cover_height(window) + px(8.))
                .right(px(16.))
                .w(px(3. * THUMB_WIDTH + 2. * 8. + 24. + 2.))
                .p_3()
                .gap_3()
                .rounded_lg()
                .border_1()
                .border_color(color(BORDER))
                .bg(color(BG_ELEVATED))
                .shadow_lg()
                .occlude()
                .on_mouse_down_out(cx.listener(|this, _, _, cx| this.close_cover_picker(cx)))
                .child(header)
                .child(content)
                .when_some(self.covers.error.clone(), |this, error| {
                    this.child(div().text_xs().text_color(color(DANGER)).child(error))
                })
                .into_any_element(),
        )
    }

    fn render_gallery(&self, id: PageId, cx: &mut Context<Self>) -> AnyElement {
        let gradients: Vec<AnyElement> = (0..GRADIENTS.len())
            .map(|index| {
                div()
                    .id(("cover-gradient", index))
                    .test_support()
                    .w(px(65.))
                    .h(px(28.))
                    .rounded_md()
                    .cursor_pointer()
                    .bg(gradient(index))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.set_page_cover(id, Some(Cover::Gradient(index)), cx)
                    }))
                    .into_any_element()
            })
            .collect();
        let photos: Vec<AnyElement> =
            GALLERY
                .iter()
                .enumerate()
                .map(|(index, photo)| {
                    v_flex()
                        .w(px(THUMB_WIDTH))
                        .gap_0p5()
                        .child(
                            thumbnail(
                                ("cover-photo", index),
                                img(SharedString::from(format!(
                                    "covers/thumbs/{}.jpg",
                                    photo.slug
                                ))),
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| this.use_gallery_cover(id, index, cx),
                            )),
                        )
                        .child(caption(photo.title))
                        .into_any_element()
                })
                .collect();
        v_flex()
            .gap_3()
            .child(h_flex().gap_2().children(gradients))
            .child(grid("cover-gallery", photos))
            .child(caption("Fotos: NASA"))
            .into_any_element()
    }

    fn render_unsplash(&self, id: PageId, cx: &mut Context<Self>) -> AnyElement {
        match &self.covers.key {
            KeyState::Unread | KeyState::Loading => return caption("Carregando…"),
            KeyState::Missing => return self.render_key_form(cx),
            KeyState::Ready(_) => {}
        }
        let state = &self.covers;
        let photos: Vec<AnyElement> = state
            .results
            .iter()
            .enumerate()
            .map(|(index, result)| {
                let author_url = result.found.cover.author_url.clone();
                v_flex()
                    .w(px(THUMB_WIDTH))
                    .gap_0p5()
                    .child(
                        thumbnail(("unsplash-photo", index), img(result.thumb.clone())).on_click(
                            cx.listener(move |this, _, _, cx| {
                                this.use_unsplash_cover(id, index, cx)
                            }),
                        ),
                    )
                    .child(
                        div()
                            .id(("unsplash-author", index))
                            .cursor_pointer()
                            .hover(|style| style.underline())
                            .on_click(move |_, _, cx| cx.open_url(&author_url))
                            .child(caption(result.found.cover.author.clone())),
                    )
                    .into_any_element()
            })
            .collect();
        let suggestions: Vec<AnyElement> = SUGGESTIONS
            .iter()
            .map(|(label, query)| {
                chip(
                    SharedString::from(format!("cover-search-{query}")),
                    (*label).into(),
                    state.query == *query,
                )
                .on_click(
                    cx.listener(move |this, _, _, cx| this.search_unsplash(query.to_string(), cx)),
                )
                .into_any_element()
            })
            .collect();
        let status = if state.searching {
            Some("Buscando…")
        } else if state.page > 0 && state.results.is_empty() {
            Some("Nenhuma foto encontrada")
        } else {
            None
        };
        let more = !state.searching && state.page > 0 && state.page < state.total_pages;
        v_flex()
            .gap_3()
            .child(Input::new(&state.query_input).id("cover-query").small())
            .child(h_flex().flex_wrap().gap_1().children(suggestions))
            .when(!photos.is_empty(), |this| {
                this.child(grid("cover-results", photos))
            })
            .children(status.map(caption))
            .child(
                h_flex()
                    .gap_2()
                    .when(more, |this| {
                        this.child(
                            Button::new("cover-more")
                                .ghost()
                                .small()
                                .label("Mais fotos")
                                .on_click(cx.listener(|this, _, _, cx| this.load_search_page(cx))),
                        )
                    })
                    .child(div().flex_1())
                    .child(
                        Button::new("cover-change-key")
                            .ghost()
                            .small()
                            .label("Trocar chave")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.covers.key = KeyState::Missing;
                                this.covers.error = None;
                                cx.notify();
                            })),
                    ),
            )
            .into_any_element()
    }

    fn render_key_form(&self, cx: &mut Context<Self>) -> AnyElement {
        v_flex()
            .gap_3()
            .child(div().text_sm().text_color(color(TEXT_SECONDARY)).child(
                "Para buscar no Unsplash, crie um app gratuito na página de \
                 desenvolvedores deles e cole aqui a Access Key. Ela fica no \
                 chaveiro do sistema.",
            ))
            .child(Input::new(&self.covers.key_input).id("cover-key").small())
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("cover-save-key")
                            .primary()
                            .small()
                            .label("Salvar chave")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.save_unsplash_key(window, cx)
                            })),
                    )
                    .child(
                        Button::new("cover-get-key")
                            .ghost()
                            .small()
                            .label("Criar chave no Unsplash")
                            .on_click(|_, _, cx| cx.open_url(unsplash::KEYS_PAGE)),
                    ),
            )
            .into_any_element()
    }
}

fn thumbnail(
    id: (&'static str, usize),
    image: gpui_kit::Img,
) -> impl gpui_kit::StatefulInteractiveElement + IntoElement {
    div()
        .id(id)
        .test_support()
        .w(px(THUMB_WIDTH))
        .h(px(THUMB_HEIGHT))
        .rounded_md()
        .overflow_hidden()
        .cursor_pointer()
        .hover(|style| style.opacity(0.8))
        .child(image.size_full().object_fit(ObjectFit::Cover))
}

fn grid(id: &'static str, items: Vec<AnyElement>) -> AnyElement {
    div()
        .id(id)
        .max_h(px(280.))
        .overflow_y_scroll()
        .child(div().flex().flex_wrap().gap_2().children(items))
        .into_any_element()
}

fn caption(text: impl Into<SharedString>) -> AnyElement {
    div()
        .text_xs()
        .truncate()
        .text_color(color(TEXT_MUTED))
        .child(text.into())
        .into_any_element()
}
