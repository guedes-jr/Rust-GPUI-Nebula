//! O que uma linha mostra a partir das outras: o sumário da página, o
//! progresso de um checklist e o tipo dos destaques.

use gpui_kit::ListOffset;
use nebula_model::Tone;

use super::*;

/// Altura da barra de progresso acima do primeiro item de um checklist.
pub(super) const PROGRESS_HEIGHT: f32 = 24.;

/// Um título no sumário.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Heading {
    pub(super) id: BlockId,
    /// Recuo, a partir do título mais alto da página.
    level: u8,
    text: SharedString,
}

/// Os títulos com texto, em ordem.
fn headings<'a>(blocks: impl Iterator<Item = &'a Block>) -> Vec<Heading> {
    let mut found: Vec<Heading> = blocks
        .filter(|block| !block.text.trim().is_empty())
        .filter_map(|block| {
            let level = match block.kind {
                BlockKind::Heading1 => 0,
                BlockKind::Heading2 => 1,
                BlockKind::Heading3 => 2,
                _ => return None,
            };
            Some(Heading {
                id: block.id,
                level,
                text: block.text.replace('\n', " ").into(),
            })
        })
        .collect();
    let top = found.iter().map(|heading| heading.level).min().unwrap_or(0);
    for heading in &mut found {
        heading.level -= top;
    }
    found
}

/// `(feitas, total)` na primeira tarefa de cada checklist: tarefas seguidas,
/// na mesma coluna. Uma tarefa sozinha não tem progresso.
fn progress(blocks: &[&Block]) -> HashMap<BlockId, (usize, usize)> {
    let mut found = HashMap::new();
    for run in blocks.chunk_by(|a, b| a.kind == b.kind && a.column == b.column) {
        if run[0].kind == BlockKind::Todo && run.len() > 1 {
            let done = run.iter().filter(|block| block.checked).count();
            found.insert(run[0].id, (done, run.len()));
        }
    }
    found
}

fn tone_color(tone: Tone) -> u32 {
    match tone {
        Tone::Note => ACCENT_VIOLET,
        Tone::Info => INFO,
        Tone::Tip => SUCCESS,
        Tone::Warning => WARNING,
        Tone::Danger => DANGER,
    }
}

impl PageEditor {
    /// Refaz o sumário e o progresso, e mede de novo as linhas que mudaram de
    /// altura por causa deles.
    pub(super) fn refresh_derived(&mut self) {
        let blocks: Vec<&Block> = self.rows.iter().map(|row| &row.block).collect();
        let outline = headings(blocks.iter().copied());
        let progress = progress(&blocks);
        let outline_changed = outline != self.outline;
        let resized: Vec<usize> = blocks
            .iter()
            .enumerate()
            .filter(|(_, block)| {
                (outline_changed && block.kind == BlockKind::Toc)
                    || progress.contains_key(&block.id) != self.progress.contains_key(&block.id)
            })
            .map(|(index, _)| index)
            .collect();
        self.outline = outline;
        self.progress = progress;
        for index in resized {
            self.remeasure_row(index);
        }
    }

    /// Leva ao título `id`, no alto da janela.
    fn go_to_heading(&mut self, id: BlockId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.row_index(id) else {
            return;
        };
        self.expand_ancestors(index, window, cx);
        self.focus_block(id, Some(0), window, cx);
        self.list_state.scroll_to(ListOffset {
            item_ix: self.item_of(index) + 1,
            offset_in_item: px(0.),
        });
        cx.notify();
    }

    pub(super) fn render_toc(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let items = self.outline.iter().enumerate().map(|(position, heading)| {
            let id = heading.id;
            div()
                .id(("toc-item", position))
                .test_support()
                .pl(px(8. + heading.level as f32 * 18.))
                .pr_2()
                .py(px(3.))
                .rounded_md()
                .truncate()
                .text_sm()
                .text_color(color(if heading.level == 0 {
                    TEXT_SECONDARY
                } else {
                    TEXT_MUTED
                }))
                .cursor_pointer()
                .hover(|style| style.bg(color(BG_HOVER)).text_color(color(TEXT_PRIMARY)))
                .on_click(
                    cx.listener(move |this, _, window, cx| this.go_to_heading(id, window, cx)),
                )
                .child(heading.text.clone())
        });
        v_flex()
            .id(("toc", index))
            .test_support()
            .w_full()
            .min_w_0()
            .py_1()
            .pl_2()
            .border_l_2()
            .border_color(color(BORDER))
            .children(items)
            .when(self.outline.is_empty(), |this| {
                this.child(
                    div()
                        .px_2()
                        .text_sm()
                        .text_color(color(TEXT_FAINT))
                        .child("Os títulos da página aparecem aqui"),
                )
            })
            .into_any_element()
    }

    pub(super) fn render_progress(&self, index: usize) -> Option<AnyElement> {
        let (done, total) = *self.progress.get(&self.rows[index].block.id)?;
        let complete = done == total;
        Some(
            h_flex()
                .id(("todo-progress", index))
                .test_support()
                .h(px(PROGRESS_HEIGHT))
                .gap_2()
                .items_center()
                .child(
                    div()
                        .w(px(140.))
                        .h(px(4.))
                        .rounded_full()
                        .bg(color(BORDER))
                        .child(
                            div()
                                .h_full()
                                .w(gpui_kit::relative(done as f32 / total as f32))
                                .rounded_full()
                                .map(|this| {
                                    if complete {
                                        this.bg(color(SUCCESS))
                                    } else {
                                        this.bg(accent_gradient())
                                    }
                                }),
                        ),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(color(if complete { SUCCESS } else { TEXT_MUTED }))
                        .child(format!("{done} de {total}")),
                )
                .into_any_element(),
        )
    }

    pub(super) fn render_callout(
        &self,
        index: usize,
        line_height: f32,
        content: AnyElement,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let block = &self.rows[index].block;
        let id = block.id;
        let accent = color(tone_color(block.tone));
        let plain = block.tone == Tone::Note;
        h_flex()
            .flex_1()
            .min_w_0()
            .relative()
            .items_start()
            .gap_3()
            .px_4()
            .py_3()
            .rounded_md()
            .border_1()
            .map(|this| {
                if plain {
                    this.bg(color(BG_SURFACE))
                        .border_color(color(BORDER_SUBTLE))
                } else {
                    this.bg(accent.opacity(0.09))
                        .border_color(accent.opacity(0.35))
                }
            })
            .child(
                div()
                    .id(("callout-tone", index))
                    .test_support()
                    .h(px(line_height))
                    .flex()
                    .items_center()
                    .rounded_md()
                    .cursor_pointer()
                    .hover(|style| style.bg(color(BG_HOVER)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            this.tone_picker = (this.tone_picker != Some(id)).then_some(id);
                            cx.notify();
                        }),
                    )
                    .child(block.tone.icon()),
            )
            .child(content)
            .when(self.tone_picker == Some(id), |this| {
                this.child(self.render_tone_picker(id, block.tone, line_height, cx))
            })
            .into_any_element()
    }

    fn render_tone_picker(
        &self,
        id: BlockId,
        current: Tone,
        line_height: f32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let items = Tone::ALL.into_iter().enumerate().map(|(position, tone)| {
            h_flex()
                .id(("tone-item", position))
                .test_support()
                .px_2()
                .py_1()
                .gap_2()
                .rounded_md()
                .text_sm()
                .cursor_pointer()
                .text_color(color(TEXT_PRIMARY))
                .when(tone == current, |this| this.bg(accent_gradient_alpha(0.18)))
                .hover(|style| style.bg(color(BG_HOVER)))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        this.set_tone(id, tone, window, cx);
                    }),
                )
                .child(tone.icon())
                .child(tone.label())
        });
        gpui_kit::deferred(
            v_flex()
                .id("tone-picker")
                .test_support()
                .absolute()
                .top(px(line_height + 16.))
                .left(px(8.))
                .w(px(170.))
                .p_1()
                .rounded_lg()
                .border_1()
                .border_color(color(BORDER))
                .bg(color(BG_ELEVATED))
                .shadow_lg()
                .occlude()
                .on_mouse_down_out(cx.listener(|this, _: &MouseDownEvent, _, cx| {
                    this.tone_picker = None;
                    cx.notify();
                }))
                .children(items),
        )
        .with_priority(1)
    }

    fn set_tone(&mut self, id: BlockId, tone: Tone, window: &mut Window, cx: &mut Context<Self>) {
        self.tone_picker = None;
        self.doc.checkpoint();
        if self.doc.set_tone(id, tone).is_ok() {
            self.doc.checkpoint();
            self.sync(window, cx);
            self.changed(cx);
        }
    }
}
