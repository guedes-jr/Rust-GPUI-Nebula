//! Formatação inline (negrito, itálico, links) e o slash menu.

use super::*;

impl PageEditor {
    // Formatação

    pub(super) fn toggle_format(&mut self, mark: Mark, cx: &mut Context<Self>) {
        let Some((id, range)) = self.current_selection(cx) else {
            return;
        };
        self.doc.checkpoint();
        let result = self.doc.toggle_mark(id, range, mark);
        self.doc.checkpoint();
        if result.is_ok() {
            self.refresh_spans(id, cx);
            self.changed(cx);
        }
    }

    /// Bloco e trecho selecionados agora, lidos do campo com foco.
    pub(super) fn current_selection(
        &self,
        cx: &Context<Self>,
    ) -> Option<(BlockId, std::ops::Range<usize>)> {
        let id = self.focused?;
        let row = self.row(id)?;
        let range = row.input.selected_range(cx);
        (!range.is_empty()).then_some((id, range))
    }

    pub(super) fn edit_link(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((id, range)) = self
            .current_selection(cx)
            .or_else(|| self.selection.clone())
        else {
            cx.emit(EditorEvent::OpenCommandPalette);
            return;
        };
        let spans = self
            .row(id)
            .map(|row| row.block.spans.clone())
            .unwrap_or_default();
        if covers(&spans, &range, |marks| marks.link.is_some()) {
            // Já é link: ⌘K tira.
            self.doc.checkpoint();
            if self.doc.set_link(id, range, None).is_ok() {
                self.refresh_spans(id, cx);
                self.changed(cx);
            }
            return;
        }
        let input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Cole um link e aperte Enter"));
        let subscription =
            cx.subscribe_in(
                &input,
                window,
                |this, input, event, window, cx| match event {
                    InputEvent::PressEnter { .. } => {
                        let url = input.read(cx).value().to_string();
                        this.finish_link(Some(url), window, cx);
                    }
                    InputEvent::Blur => this.finish_link(None, window, cx),
                    InputEvent::Change | InputEvent::Focus => {}
                },
            );
        input.update(cx, |input, cx| input.focus(window, cx));
        self.selection = Some((id, range.clone()));
        self.link_edit = Some(LinkEdit {
            block: id,
            range,
            input,
            _subscription: subscription,
        });
        cx.notify();
    }

    /// Fecha a edição de link; com `Some(url)`, aplica.
    pub(super) fn finish_link(
        &mut self,
        url: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(edit) = self.link_edit.take() else {
            return;
        };
        if let Some(url) = url.filter(|url| !url.trim().is_empty()) {
            self.doc.checkpoint();
            if self
                .doc
                .set_link(edit.block, edit.range.clone(), Some(&url))
                .is_ok()
            {
                self.refresh_spans(edit.block, cx);
                self.changed(cx);
            }
        }
        self.selection = None;
        if let Some(index) = self.row_index(edit.block) {
            self.materialize(index, window, cx);
            let row = &self.rows[index];
            let range = edit.range.clone();
            row.input.focus(window, cx);
            row.input.select(range.end..range.end, cx);
            self.focused = Some(edit.block);
        }
        cx.notify();
    }

    pub(super) fn remove_link(
        &mut self,
        id: BlockId,
        range: std::ops::Range<usize>,
        cx: &mut Context<Self>,
    ) {
        self.doc.checkpoint();
        if self.doc.set_link(id, range, None).is_ok() {
            self.cursor_link = None;
            self.refresh_spans(id, cx);
            self.changed(cx);
        }
    }

    /// Abre, filtra ou fecha o slash menu depois de uma edição no bloco.
    pub(super) fn track_slash(&mut self, id: BlockId, old: &str, new: &str, cursor: usize) {
        match &mut self.slash {
            Some(menu) if menu.block == id => match slash::query(new, menu.start, cursor) {
                Some(query) => {
                    menu.items = slash::filter(query);
                    menu.selected = 0;
                    // Sem resultado e com espaço: a pessoa só estava escrevendo.
                    if menu.items.is_empty() && query.ends_with(' ') {
                        self.slash = None;
                    }
                }
                None => self.slash = None,
            },
            _ => {
                self.slash_scroll = gpui_kit::ScrollHandle::new();
                self.slash = slash::opened_at(old, new, cursor).map(|start| SlashMenu {
                    block: id,
                    start,
                    items: slash::filter(""),
                    selected: 0,
                });
            }
        }
    }

    pub(super) fn slash_open_in(&self, id: BlockId) -> bool {
        self.slash
            .as_ref()
            .is_some_and(|menu| menu.block == id && !menu.items.is_empty())
    }

    pub(super) fn move_slash_selection(&mut self, delta: isize, cx: &mut Context<Self>) {
        if let Some(menu) = &mut self.slash {
            let len = menu.items.len() as isize;
            if len > 0 {
                menu.selected = (menu.selected as isize + delta).rem_euclid(len) as usize;
                // O item 0 da lista é o rótulo dela.
                self.slash_scroll.scroll_to_item(menu.selected + 1);
                cx.notify();
            }
        }
    }

    /// Aplica o item `index` do slash menu: tira `/consulta` do texto e muda o
    /// tipo do bloco (divisória e sumário entram como bloco novo).
    pub(super) fn apply_slash(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(menu) = self.slash.take() else {
            return;
        };
        let Some(item) = menu.items.get(index) else {
            return;
        };
        let id = menu.block;
        let Some(row) = self.row(id) else {
            return;
        };
        let cursor = row.input.cursor(cx);
        let mut text = row.block.text.clone();
        let end = cursor.clamp(menu.start + 1, text.len());
        text.replace_range(menu.start..end, "");

        if let slash::Extra::View(view) = item.extra {
            let (cells, setup) = nebula_model::TableSetup::preset(view);
            self.doc.checkpoint();
            let empty = text.trim().is_empty() && row_kind_is_paragraph(&self.doc, id);
            let at = self
                .doc
                .index_of(id)
                .map_or(0, |index| index + usize::from(!empty));
            let created = self
                .doc
                .set_text(id, &text)
                .and_then(|()| self.doc.insert_table_with(at, &cells, &setup))
                .and_then(|table| self.doc.adopt_column(&[table], id).map(|()| table));
            if empty {
                self.doc.delete(id).ok();
            }
            self.doc.checkpoint();
            if let Ok(table) = created {
                self.sync(window, cx);
                self.focus_cell(table, 0, 0, window, cx);
                self.changed(cx);
            }
            return;
        }
        if item.kind.has_asset() {
            // "/imagem" e "/arquivo" abrem o seletor; o bloco vazio dá lugar ao arquivo.
            self.doc.set_text(id, &text).ok();
            self.sync(window, cx);
            let placement = if text.trim().is_empty() && row_kind_is_paragraph(&self.doc, id) {
                Placement::Replace(id)
            } else {
                Placement::After(id)
            };
            self.pick_files(placement, window, cx);
            return;
        }

        if item.extra == slash::Extra::Ai {
            self.doc.set_text(id, &text).ok();
            self.sync(window, cx);
            self.changed(cx);
            cx.emit(EditorEvent::AskAi(AiTarget::insert_at(id)));
            return;
        }

        self.doc.checkpoint();
        let mut focus = (id, menu.start);
        let result = self.doc.set_text(id, &text).and_then(|()| {
            if matches!(item.kind, BlockKind::Divider | BlockKind::Toc) {
                let after = if text.trim().is_empty() {
                    self.doc.set_kind(id, item.kind)?;
                    id
                } else {
                    self.doc.insert_after(id, item.kind, "")?
                };
                focus = (self.doc.insert_after(after, BlockKind::Paragraph, "")?, 0);
                Ok(())
            } else {
                if let slash::Extra::Tone(tone) = item.extra {
                    self.doc.set_tone(id, tone)?;
                }
                if let slash::Extra::Toggle(level) = item.extra {
                    self.doc.set_toggle_level(id, level)?;
                }
                if let slash::Extra::Diagram(example) = item.extra {
                    self.doc.set_lang(id, nebula_diagram::LANGUAGE)?;
                    if text.trim().is_empty() {
                        self.doc.set_text(id, example)?;
                    }
                }
                self.doc.set_kind(id, item.kind)
            }
        });
        self.doc.checkpoint();
        if result.is_ok() {
            self.sync(window, cx);
            self.focus_block(focus.0, Some(focus.1), window, cx);
            self.changed(cx);
        }
    }
}
