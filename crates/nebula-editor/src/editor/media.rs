//! Imagens e anexos no editor: colar da área de transferência, soltar arquivos
//! do Finder/Nautilus, escolher pelo seletor do sistema, redimensionar,
//! legenda, tela cheia e abrir.

use std::path::PathBuf;

use gpui_kit::{
    ClipboardEntry, DragMoveEvent, ExternalPaths, ImageFormat, ObjectFit, PathPromptOptions,
    StyledImage as _, anchored, deferred, img, point, relative,
};
use nebula_model::{Align, AssetInfo, MIN_IMAGE_WIDTH};
use nebula_storage::Asset;

use super::*;

/// O que se arrasta pela borda de uma imagem para mudar a largura.
#[derive(Clone)]
pub(crate) struct ResizeImage {
    id: BlockId,
}

impl Render for ResizeImage {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        // Sem prévia: a própria imagem muda de tamanho enquanto se arrasta.
        div()
    }
}

/// De onde vem um arquivo a guardar.
pub(super) enum Source {
    Bytes { bytes: Vec<u8>, name: String },
    Path(PathBuf),
}

/// Onde entram os blocos novos.
#[derive(Clone, Copy)]
pub(super) enum Placement {
    /// No lugar de um bloco vazio.
    Replace(BlockId),
    Before(BlockId),
    After(BlockId),
    End,
}

fn info(asset: &Asset) -> AssetInfo {
    AssetInfo {
        id: asset.id.clone(),
        name: asset.name.clone(),
        size: asset.size,
        dimensions: asset.dimensions,
    }
}

fn image_extension(format: ImageFormat) -> &'static str {
    match format {
        ImageFormat::Png => "png",
        ImageFormat::Jpeg => "jpg",
        ImageFormat::Webp => "webp",
        ImageFormat::Gif => "gif",
        ImageFormat::Svg => "svg",
        ImageFormat::Bmp => "bmp",
        _ => "png",
    }
}

/// Tamanho legível: "812 KB", "3,4 MB".
pub(super) fn human_size(bytes: u64) -> String {
    const KB: f64 = 1024.;
    let bytes = bytes as f64;
    if bytes < KB {
        format!("{bytes} B")
    } else if bytes < KB * KB {
        format!("{:.0} KB", bytes / KB)
    } else if bytes < KB * KB * KB {
        format!("{:.1} MB", bytes / KB / KB).replace('.', ",")
    } else {
        format!("{:.1} GB", bytes / KB / KB / KB).replace('.', ",")
    }
}

impl PageEditor {
    /// Guarda os arquivos na biblioteca e cria um bloco de imagem (ou de anexo)
    /// para cada um. Depois o cursor vai para um parágrafo logo abaixo.
    pub(super) fn insert_files(
        &mut self,
        sources: Vec<Source>,
        placement: Placement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut assets = Vec::new();
        for source in sources {
            let imported = match source {
                Source::Bytes { bytes, name } => self.assets.import_bytes(&bytes, &name),
                Source::Path(path) => self.assets.import_file(&path),
            };
            match imported {
                Ok(asset) => assets.push(asset),
                Err(error) => cx.emit(EditorEvent::Error(
                    format!("Não foi possível anexar: {error:#}").into(),
                )),
            }
        }
        if assets.is_empty() {
            return;
        }

        self.doc.checkpoint();
        let mut index = match placement {
            Placement::Replace(id) | Placement::Before(id) => self.doc.index_of(id),
            Placement::After(id) => self.doc.index_of(id).map(|index| index + 1),
            Placement::End => None,
        }
        .unwrap_or(self.doc.len());
        let mut last = None;
        let mut created = Vec::new();
        for asset in &assets {
            let kind = if asset.is_image() {
                BlockKind::Image
            } else {
                BlockKind::File
            };
            if let Ok(id) = self.doc.insert_asset(index, kind, &info(asset)) {
                last = Some(id);
                created.push(id);
                index += 1;
            }
        }
        // Soltos junto de um bloco de coluna, entram na coluna dele.
        if let Placement::Replace(id) | Placement::Before(id) | Placement::After(id) = placement {
            self.doc.adopt_column(&created, id).ok();
        }
        if let Placement::Replace(id) = placement {
            self.doc.delete(id).ok();
        }
        // Continua escrevendo logo abaixo: usa um parágrafo vazio que já esteja
        // ali ou cria um.
        let below = last.and_then(|last| {
            let blocks = self.doc.blocks();
            let at = blocks.iter().position(|block| block.id == last)?;
            match blocks.get(at + 1) {
                Some(next) if next.kind == BlockKind::Paragraph && next.text.is_empty() => {
                    Some(next.id)
                }
                _ => self.doc.insert_after(last, BlockKind::Paragraph, "").ok(),
            }
        });
        self.doc.checkpoint();
        self.sync(window, cx);
        if let Some(below) = below {
            self.focus_block(below, Some(0), window, cx);
        }
        self.changed(cx);
    }

    /// Colar imagens (prints de tela) ou arquivos copiados no Finder.
    /// Devolve se havia algo assim para colar.
    pub(super) fn paste_files(
        &mut self,
        id: BlockId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(item) = cx.read_from_clipboard() else {
            return false;
        };
        let mut sources = Vec::new();
        for entry in item.entries() {
            match entry {
                ClipboardEntry::Image(image) => sources.push(Source::Bytes {
                    bytes: image.bytes.clone(),
                    name: format!("colado.{}", image_extension(image.format)),
                }),
                ClipboardEntry::ExternalPaths(paths) => {
                    sources.extend(paths.paths().iter().cloned().map(Source::Path))
                }
                ClipboardEntry::String(_) => {}
            }
        }
        if sources.is_empty() {
            return false;
        }
        let empty = self
            .row(id)
            .is_some_and(|row| row.block.kind == BlockKind::Paragraph && row.block.text.is_empty());
        let placement = if empty {
            Placement::Replace(id)
        } else {
            Placement::After(id)
        };
        self.insert_files(sources, placement, window, cx);
        true
    }

    /// Arquivos soltos sobre a página.
    pub(super) fn drop_paths(
        &mut self,
        paths: &ExternalPaths,
        placement: Placement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let sources = paths.paths().iter().cloned().map(Source::Path).collect();
        self.insert_files(sources, placement, window, cx);
    }

    /// Abre o seletor de arquivos do sistema.
    pub(super) fn pick_files(
        &mut self,
        placement: Placement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Anexar".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = chosen.await {
                this.update_in(cx, |this, window, cx| {
                    let sources = paths.into_iter().map(Source::Path).collect();
                    this.insert_files(sources, placement, window, cx);
                })
                .ok();
            }
        })
        .detach();
    }

    /// Arrastando a borda: a imagem fica centrada, então a largura nova é o
    /// dobro da distância do mouse ao centro.
    fn resize_image(
        &mut self,
        id: BlockId,
        event: &DragMoveEvent<ResizeImage>,
        cx: &mut Context<Self>,
    ) {
        if event.drag(cx).id != id {
            return;
        }
        let Some(index) = self.row_index(id) else {
            return;
        };
        // A borda arrastada fica do lado livre: à direita (centrada ou à
        // esquerda) ou à esquerda (alinhada à direita).
        let bounds = event.bounds;
        let x = event.event.position.x;
        let span = match self.rows[index].block.align {
            Align::Left => x - bounds.left(),
            Align::Center => (x - bounds.center().x) * 2.,
            Align::Right => bounds.right() - x,
        };
        let width = (span / bounds.size.width).clamp(MIN_IMAGE_WIDTH, 1.);
        if (self.rows[index].block.width - width).abs() < 0.005 {
            return;
        }
        if self.doc.set_image_width(id, width).is_ok() {
            self.rows[index].block.width = width;
            self.changed(cx);
        }
    }

    /// A imagem (com a borda de redimensionar) e a legenda embaixo.
    /// Começa a gerar a miniatura da imagem `index`, se ela for grande.
    pub(super) fn request_thumbnail(&mut self, index: usize, cx: &mut Context<Self>) {
        let block = &self.rows[index].block;
        let asset = block.asset.clone();
        if self.thumbnails.contains_key(&asset)
            || !AssetLibrary::wants_thumbnail(&asset, block.dimensions)
        {
            return;
        }
        let ready = self.assets.thumbnail_path(&asset);
        if ready.exists() {
            self.thumbnails.insert(asset, Thumbnail::Ready(ready));
            return;
        }
        self.thumbnails.insert(asset.clone(), Thumbnail::Pending);
        let library = self.assets.clone();
        cx.spawn(async move |this, cx| {
            let id = asset.clone();
            let result = cx
                .background_executor()
                .spawn(async move { library.ensure_thumbnail(&id) })
                .await;
            this.update(cx, |this, cx| {
                let state = match result {
                    Ok(path) => Thumbnail::Ready(path),
                    // Sem miniatura (arquivo corrompido, formato raro): usa o original.
                    Err(_) => Thumbnail::Failed,
                };
                this.thumbnails.insert(asset, state);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// O que desenhar para a imagem: a miniatura pronta, nada enquanto ela é
    /// gerada, ou o original (pequeno, ou se a miniatura falhou).
    fn image_source(&self, asset: &str, original: PathBuf) -> Option<PathBuf> {
        match self.thumbnails.get(asset) {
            Some(Thumbnail::Ready(path)) => Some(path.clone()),
            Some(Thumbnail::Pending) => None,
            Some(Thumbnail::Failed) | None => Some(original),
        }
    }

    pub(super) fn render_image(
        &self,
        index: usize,
        caption: AnyElement,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let block = &self.rows[index].block;
        let id = block.id;
        let path = self.assets.path(&block.asset);
        let exists = path.exists();
        let group = SharedString::from(format!("image-group-{index}"));
        let ratio = block
            .dimensions
            .map(|(width, height)| width as f32 / height as f32);
        let lightbox = path.clone();

        let picture: AnyElement = if exists {
            // A caixa tem a proporção da imagem (o espaço fica reservado antes de
            // carregar) e a imagem preenche a caixa. Sem a proporção conhecida, a
            // imagem decide a altura.
            match (self.image_source(&block.asset, path), ratio) {
                (Some(source), Some(ratio)) => div()
                    .relative()
                    .w_full()
                    .aspect_ratio(ratio)
                    .child(picture_of(source).absolute().inset_0().size_full())
                    .into_any_element(),
                (Some(source), None) => picture_of(source).w_full().into_any_element(),
                // Gerando a miniatura: o espaço já fica reservado.
                (None, ratio) => div()
                    .id(("image-loading", index))
                    .test_support()
                    .w_full()
                    .aspect_ratio(ratio.unwrap_or(16. / 9.))
                    .rounded_md()
                    .bg(color(BG_SURFACE))
                    .into_any_element(),
            }
        } else {
            missing_image("Imagem não encontrada").into_any_element()
        };

        v_flex()
            .flex_1()
            .min_w_0()
            .gap_1()
            .child(
                h_flex()
                    .id(("image-box", index))
                    .test_support()
                    .w_full()
                    .map(|this| match block.align {
                        Align::Left => this.justify_start(),
                        Align::Center => this.justify_center(),
                        Align::Right => this.justify_end(),
                    })
                    .on_drag_move(cx.listener(
                        move |this, event: &DragMoveEvent<ResizeImage>, _, cx| {
                            this.resize_image(id, event, cx)
                        },
                    ))
                    .child(
                        div()
                            .id(("image", index))
                            .test_support()
                            .group(group.clone())
                            .relative()
                            .w(relative(block.width))
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.lightbox = Some(lightbox.clone());
                                cx.notify();
                            }))
                            .child(picture)
                            .child(self.render_align_buttons(
                                index,
                                id,
                                block.align,
                                group.clone(),
                                cx,
                            ))
                            .child(
                                // Borda direita: arrastar muda a largura.
                                div()
                                    .id(("image-resize", index))
                                    .test_support()
                                    .absolute()
                                    .top_0()
                                    .bottom_0()
                                    .map(|this| {
                                        if block.align == Align::Right {
                                            this.left(px(-6.))
                                        } else {
                                            this.right(px(-6.))
                                        }
                                    })
                                    .w(px(12.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_col_resize()
                                    .opacity(0.)
                                    .group_hover(group, |style| style.opacity(1.))
                                    .on_click(|_, _, cx| cx.stop_propagation())
                                    .on_drag(ResizeImage { id }, |dragged, _, _, cx| {
                                        cx.new(|_| dragged.clone())
                                    })
                                    .child(
                                        div()
                                            .w(px(4.))
                                            .h(px(40.))
                                            .rounded_full()
                                            .bg(accent_gradient()),
                                    ),
                            ),
                    ),
            )
            .child(caption)
            .into_any_element()
    }

    fn set_image_align(&mut self, id: BlockId, align: Align, cx: &mut Context<Self>) {
        if self.doc.set_align(id, align).is_ok()
            && let Some(index) = self.row_index(id)
        {
            self.rows[index].block.align = align;
            self.changed(cx);
        }
    }

    /// Esquerda / centro / direita, no canto da imagem ao passar o mouse.
    fn render_align_buttons(
        &self,
        index: usize,
        id: BlockId,
        current: Align,
        group: SharedString,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let buttons: Vec<AnyElement> = [
            (Align::Left, "◧"),
            (Align::Center, "▣"),
            (Align::Right, "◨"),
        ]
        .into_iter()
        .map(|(align, glyph)| {
            div()
                .id(SharedString::from(format!(
                    "align-{}-{index}",
                    align.as_str()
                )))
                .test_support()
                .size(px(24.))
                .flex()
                .items_center()
                .justify_center()
                .rounded_sm()
                .text_sm()
                .cursor_pointer()
                .text_color(color(if align == current {
                    TEXT_PRIMARY
                } else {
                    TEXT_MUTED
                }))
                .when(align == current, |this| {
                    this.bg(accent_gradient_alpha(0.25))
                })
                .hover(|style| style.bg(color(BG_HOVER)))
                .on_mouse_down(
                    gpui_kit::MouseButton::Left,
                    cx.listener(move |this, _: &gpui_kit::MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        this.set_image_align(id, align, cx);
                    }),
                )
                .child(glyph)
                .into_any_element()
        })
        .collect();
        h_flex()
            .absolute()
            .top(px(8.))
            .right(px(8.))
            .p_0p5()
            .gap_0p5()
            .rounded_md()
            .bg(color(BG_ELEVATED).opacity(0.92))
            .opacity(0.)
            .group_hover(group, |style| style.opacity(1.))
            .children(buttons)
    }

    /// Cartão de um anexo: nome, tamanho, abrir e mostrar na pasta.
    pub(super) fn render_file(&self, index: usize) -> AnyElement {
        let block = &self.rows[index].block;
        let path = self.assets.path(&block.asset);
        let exists = path.exists();
        let (open, reveal) = (path.clone(), path);
        let button = |name: &'static str, label: &'static str| {
            div()
                .id((name, index))
                .test_support()
                .px_2()
                .py_1()
                .rounded_md()
                .text_xs()
                .cursor_pointer()
                .text_color(color(TEXT_SECONDARY))
                .hover(|style| style.bg(color(BG_HOVER)).text_color(color(TEXT_PRIMARY)))
                .child(label)
        };
        h_flex()
            .flex_1()
            .min_w_0()
            .gap_3()
            .px_3()
            .py_2()
            .rounded_md()
            .border_1()
            .border_color(color(BORDER))
            .bg(color(BG_SURFACE))
            .child(
                div()
                    .size(px(32.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_md()
                    .bg(accent_gradient_alpha(0.18))
                    .text_color(color(ACCENT_VIOLET_SOFT))
                    .child(Icon::new(IconName::File).small()),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .text_sm()
                            .text_color(color(TEXT_PRIMARY))
                            .child(block.file_name.clone()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(color(if exists { TEXT_MUTED } else { DANGER }))
                            .child(if exists {
                                human_size(block.file_size)
                            } else {
                                "arquivo não encontrado".into()
                            }),
                    ),
            )
            .when(exists, |this| {
                this.child(
                    button("file-open", "Abrir")
                        .on_click(move |_, _, cx| cx.open_with_system(&open)),
                )
                .child(
                    button(
                        "file-reveal",
                        if cfg!(target_os = "macos") {
                            "Mostrar no Finder"
                        } else {
                            "Mostrar na pasta"
                        },
                    )
                    .on_click(move |_, _, cx| cx.reveal_path(&reveal)),
                )
            })
            .into_any_element()
    }

    /// A imagem em tela cheia, por cima de tudo. Clique ou Esc fecha.
    pub(super) fn render_lightbox(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let path = self.lightbox.clone()?;
        let size = window.viewport_size();
        Some(
            deferred(
                anchored().position(point(px(0.), px(0.))).child(
                    div()
                        .id("lightbox")
                        .test_support()
                        .w(size.width)
                        .h(size.height)
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(gpui_kit::black().opacity(0.86))
                        .occlude()
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.lightbox = None;
                            cx.notify();
                        }))
                        .child(
                            img(path)
                                .max_w(size.width * 0.92)
                                .max_h(size.height * 0.92)
                                .object_fit(ObjectFit::Contain)
                                .rounded_md(),
                        ),
                ),
            )
            .with_priority(2)
            .into_any_element(),
        )
    }
}

fn missing_image(text: &'static str) -> impl IntoElement {
    h_flex()
        .w_full()
        .h(px(120.))
        .justify_center()
        .rounded_md()
        .border_1()
        .border_color(color(BORDER))
        .bg(color(BG_SURFACE))
        .text_sm()
        .text_color(color(TEXT_MUTED))
        .child(text)
}

/// Estado da miniatura de uma imagem grande.
pub(super) enum Thumbnail {
    Pending,
    Ready(PathBuf),
    Failed,
}

fn picture_of(path: PathBuf) -> gpui_kit::Img {
    img(path)
        .object_fit(ObjectFit::Contain)
        .rounded_md()
        .with_fallback(|| missing_image("Não foi possível abrir a imagem").into_any_element())
}

#[cfg(test)]
mod tests {
    use super::super::tests::*;
    use super::human_size;
    use super::*;
    use gpui_kit::{ClipboardItem, Image, TestAppContext, test::TestWindowExt as _};

    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = Vec::new();
        image::RgbaImage::new(width, height)
            .write_to(
                &mut std::io::Cursor::new(&mut bytes),
                image::ImageFormat::Png,
            )
            .unwrap();
        bytes
    }

    fn kinds(cx: &mut TestAppContext, editor: &gpui_kit::Entity<PageEditor>) -> Vec<BlockKind> {
        editor.read_with(cx, |editor, _| {
            editor
                .doc()
                .blocks()
                .iter()
                .map(|block| block.kind)
                .collect()
        })
    }

    #[gpui_kit::test]
    async fn pasting_a_screenshot_creates_an_image_block(cx: &mut TestAppContext) {
        let (window, editor) = open(cx, PageDoc::new());
        let bytes = png(64, 32);
        cx.update(|cx| {
            cx.write_to_clipboard(ClipboardItem::new_image(&Image::from_bytes(
                ImageFormat::Png,
                bytes,
            )))
        });
        type_keys(cx, window, &["[secondary-v]"]);
        assert_eq!(kinds(cx, &editor), [BlockKind::Image, BlockKind::Paragraph]);
        let (block, path) = editor.read_with(cx, |editor, _| {
            let block = editor.doc().blocks()[0].clone();
            let path = editor.assets.path(&block.asset);
            (block, path)
        });
        assert!(path.exists(), "o print foi guardado em {path:?}");
        assert_eq!(block.dimensions, Some((64, 32)));
        // O cursor segue no parágrafo de baixo.
        type_keys(cx, window, &["depois"]);
        assert_eq!(
            editor.read_with(cx, |editor, _| editor.doc().blocks()[1].text.clone()),
            "depois"
        );
    }

    #[gpui_kit::test]
    async fn dropped_files_become_images_and_attachments(cx: &mut TestAppContext) {
        let doc = PageDoc::with_blocks(&[(BlockKind::Paragraph, 0, "texto")]);
        let first = doc.blocks()[0].id;
        let (window, editor) = open(cx, doc);
        let dir = std::env::temp_dir().join(format!("nebula-drop-{}", nebula_model::PageId::new()));
        std::fs::create_dir_all(&dir).unwrap();
        let picture = dir.join("diagrama.png");
        std::fs::write(&picture, png(10, 10)).unwrap();
        let manual = dir.join("manual.pdf");
        std::fs::write(&manual, b"%PDF-1.7 conteudo").unwrap();

        cx.update_window(window.into(), |_, window, cx| {
            editor.update(cx, |editor, cx| {
                let paths = ExternalPaths(vec![picture.clone(), manual.clone()].into());
                editor.drop_paths(&paths, Placement::After(first), window, cx);
            });
        })
        .unwrap();
        assert_eq!(
            kinds(cx, &editor),
            [
                BlockKind::Paragraph,
                BlockKind::Image,
                BlockKind::File,
                BlockKind::Paragraph
            ]
        );
        let file = editor.read_with(cx, |editor, _| editor.doc().blocks()[2].clone());
        assert_eq!(
            (file.file_name.as_str(), file.file_size),
            ("manual.pdf", 17)
        );
        // A imagem ocupa a largura toda: o anexo fica abaixo da janela, e a
        // lista só monta o que está visível. Rola até ele.
        editor.update(cx, |editor, _| editor.list_state.scroll_to_reveal_item(3));
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            assert!(window.try_find(("file-open", 2usize)).is_some());
        })
        .unwrap();
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[gpui_kit::test]
    async fn backspace_after_an_image_selects_it_before_deleting(cx: &mut TestAppContext) {
        let (window, editor) = open(cx, PageDoc::new());
        cx.update(|cx| {
            cx.write_to_clipboard(ClipboardItem::new_image(&Image::from_bytes(
                ImageFormat::Png,
                png(8, 8),
            )))
        });
        type_keys(cx, window, &["[secondary-v]"]);
        // A imagem é mais alta que a janela: a página rola até o cursor.
        cx.update_window(window.into(), |_, window, cx| window.render_frame(cx))
            .unwrap();
        cx.run_until_parked();
        type_keys(cx, window, &["[backspace]"]);
        assert_eq!(
            kinds(cx, &editor).len(),
            2,
            "o primeiro Backspace só seleciona"
        );
        assert_eq!(
            editor.read_with(cx, |editor, _| editor.selected_rows()),
            Some(0..=0)
        );
        type_keys(cx, window, &["[backspace]"]);
        assert_eq!(kinds(cx, &editor), [BlockKind::Paragraph]);
    }

    #[gpui_kit::test]
    async fn clicking_an_image_opens_it_full_screen(cx: &mut TestAppContext) {
        let (window, editor) = open(cx, PageDoc::new());
        cx.update(|cx| {
            cx.write_to_clipboard(ClipboardItem::new_image(&Image::from_bytes(
                ImageFormat::Png,
                png(8, 8),
            )))
        });
        type_keys(cx, window, &["[secondary-v]"]);
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.click(("image", 0usize), cx);
        })
        .unwrap();
        assert!(editor.read_with(cx, |editor, _| editor.lightbox.is_some()));
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            assert!(window.find("lightbox").visible());
            window.click("lightbox", cx);
        })
        .unwrap();
        assert!(editor.read_with(cx, |editor, _| editor.lightbox.is_none()));
    }

    #[gpui_kit::test]
    async fn big_images_show_a_thumbnail(cx: &mut TestAppContext) {
        let (window, editor) = open(cx, PageDoc::new());
        cx.update(|cx| {
            cx.write_to_clipboard(ClipboardItem::new_image(&Image::from_bytes(
                ImageFormat::Png,
                png(3000, 300),
            )))
        });
        type_keys(cx, window, &["[secondary-v]"]);
        let asset = editor.read_with(cx, |editor, _| editor.doc().blocks()[0].asset.clone());
        cx.run_until_parked();
        let ready = editor.read_with(cx, |editor, _| match editor.thumbnails.get(&asset) {
            Some(Thumbnail::Ready(path)) => Some(path.clone()),
            _ => None,
        });
        let path = ready.expect("miniatura pronta");
        assert_eq!(
            image::image_dimensions(&path).unwrap().0,
            nebula_storage::THUMBNAIL_SIZE
        );
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            assert!(window.try_find(("image-loading", 0usize)).is_none());
            assert!(window.try_find(("image", 0usize)).is_some());
        })
        .unwrap();
    }

    #[gpui_kit::test]
    async fn images_can_be_aligned(cx: &mut TestAppContext) {
        let (window, editor) = open(cx, PageDoc::new());
        cx.update(|cx| {
            cx.write_to_clipboard(ClipboardItem::new_image(&Image::from_bytes(
                ImageFormat::Png,
                png(40, 20),
            )))
        });
        type_keys(cx, window, &["[secondary-v]"]);
        let id = editor.read_with(cx, |editor, _| editor.doc().blocks()[0].id);
        editor.update(cx, |editor, _| editor.doc.set_image_width(id, 0.4).ok());
        editor.update(cx, |editor, cx| {
            editor.rows[0].block.width = 0.4;
            cx.notify();
        });
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.hover(("image", 0usize), cx);
            window.click("align-left-0", cx);
        })
        .unwrap();
        assert_eq!(
            editor.read_with(cx, |editor, _| editor.doc().blocks()[0].align),
            Align::Left
        );
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            let image = window.find(("image", 0usize)).bounds();
            let row = window.find(("image-box", 0usize)).bounds();
            assert!(
                (image.left() - row.left()).abs() < px(1.),
                "encostada à esquerda"
            );
        })
        .unwrap();
    }

    #[gpui_kit::test]
    async fn dragging_the_edge_resizes_the_image(cx: &mut TestAppContext) {
        let (window, editor) = open(cx, PageDoc::new());
        cx.update(|cx| {
            cx.write_to_clipboard(ClipboardItem::new_image(&Image::from_bytes(
                ImageFormat::Png,
                png(80, 40),
            )))
        });
        type_keys(cx, window, &["[secondary-v]"]);
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            let bounds = window.find(("image-box", 0usize)).bounds();
            window.hover(("image", 0usize), cx);
            let handle = window.find(("image-resize", 0usize)).bounds().center();
            // Metade da largura: o canto direito a 1/4 da coluna depois do centro.
            let target = gpui_kit::point(bounds.center().x + bounds.size.width * 0.25, handle.y);
            window.drag(handle, target, cx);
        })
        .unwrap();
        cx.run_until_parked();
        let width = editor.read_with(cx, |editor, _| editor.doc().blocks()[0].width);
        assert!((width - 0.5).abs() < 0.05, "{width}");
    }

    #[test]
    fn sizes_read_like_a_person_wrote_them() {
        assert_eq!(human_size(512), "512 B");
        assert_eq!(human_size(812 * 1024), "812 KB");
        assert_eq!(human_size(3_565_158), "3,4 MB");
    }
}
