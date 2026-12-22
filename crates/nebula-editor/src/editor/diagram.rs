//! Blocos de código em Mermaid: o desenho aparece embaixo do código e se
//! refaz pouco depois de cada edição.

use std::sync::Arc;

use gpui_kit::{Image, ImageFormat, ObjectFit, StyledImage as _, img};
use nebula_diagram::{Diagram, LANGUAGE, Palette, render};

use super::*;

/// Espera depois da última tecla antes de desenhar.
const REDRAW_DELAY: Duration = Duration::from_millis(250);
/// Altura máxima do desenho na página.
const MAX_HEIGHT: f32 = 640.;

pub(super) struct Drawing {
    /// O código do desenho pedido por último.
    source: String,
    /// O último que deu certo: fica na tela enquanto a pessoa edita.
    image: Option<(Arc<Image>, f32, f32)>,
    error: Option<SharedString>,
    _task: Option<Task<()>>,
}

impl PageEditor {
    pub(super) fn request_diagram(&mut self, index: usize, cx: &mut Context<Self>) {
        let block = &self.rows[index].block;
        let id = block.id;
        if block.kind != BlockKind::Code || block.lang != LANGUAGE {
            self.diagrams.remove(&id);
            return;
        }
        let source = block.text.clone();
        let current = self.diagrams.get(&id);
        if current.is_some_and(|drawing| drawing.source == source) {
            return;
        }
        let wait = if current.is_some() {
            REDRAW_DELAY
        } else {
            Duration::ZERO
        };
        let task = cx.spawn({
            let source = source.clone();
            async move |this, cx| {
                cx.background_executor().timer(wait).await;
                let drawn = cx
                    .background_executor()
                    .spawn(async move { render(&source, Palette::Dark) })
                    .await;
                this.update(cx, |this, cx| this.show_diagram(id, drawn, cx))
                    .ok();
            }
        });
        let drawing = self.diagrams.entry(id).or_insert(Drawing {
            source: String::new(),
            image: None,
            error: None,
            _task: None,
        });
        drawing.source = source;
        drawing._task = Some(task);
    }

    fn show_diagram(
        &mut self,
        id: BlockId,
        drawn: Result<Diagram, impl std::fmt::Display>,
        cx: &mut Context<Self>,
    ) {
        let Some(drawing) = self.diagrams.get_mut(&id) else {
            return;
        };
        match drawn {
            Ok(diagram) => {
                let image = Image::from_bytes(ImageFormat::Svg, diagram.svg.into_bytes());
                drawing.image = Some((Arc::new(image), diagram.width, diagram.height));
                drawing.error = None;
            }
            Err(error) => drawing.error = Some(error.to_string().into()),
        }
        if let Some(index) = self.row_index(id) {
            self.remeasure_row(index);
        }
        cx.notify();
    }

    pub(super) fn render_diagram(&self, index: usize, block: &Block) -> Option<AnyElement> {
        let drawing = self.diagrams.get(&block.id)?;
        let room = (f32::from(self.column_width) - 160.).max(200.);
        let picture = drawing.image.as_ref().map(|(image, width, height)| {
            let scale = (room / width).min(MAX_HEIGHT / height).min(1.);
            img(image.clone())
                .w(px(width * scale))
                .h(px(height * scale))
                .max_w_full()
                .object_fit(ObjectFit::Contain)
        });
        Some(
            v_flex()
                .id(("diagram", index))
                .test_support()
                .w_full()
                .p_4()
                .gap_2()
                .items_center()
                .border_t_1()
                .border_color(color(BORDER_SUBTLE))
                .children(picture)
                .when_some(drawing.error.clone(), |this, error| {
                    this.child(
                        div()
                            .w_full()
                            .text_xs()
                            .font_family(nebula_theme::UI_FONT)
                            .text_color(color(TEXT_MUTED))
                            .child(format!("Diagrama incompleto: {error}")),
                    )
                })
                .into_any_element(),
        )
    }
}
