//! Operações nas páginas: criar, renomear, favoritar, mover, lixeira.

use super::*;

impl Workspace {
    // Operações nas páginas

    pub(super) fn new_root_page(
        &mut self,
        _: &NewPage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.new_page(None, window, cx);
    }

    /// Cria uma página vazia e foca o título.
    pub(crate) fn new_page(
        &mut self,
        parent: Option<PageId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Ok(id) = self.tree.create(parent) else {
            return;
        };
        if let Some(parent) = parent {
            self.expanded.insert(parent);
        }
        self.changed(cx);
        self.open_page(id, window, cx);
        self.focus_title(window, cx);
    }

    /// Abre a página e seleciona o título para editar.
    pub(crate) fn rename_page(&mut self, id: PageId, window: &mut Window, cx: &mut Context<Self>) {
        self.open_page(id, window, cx);
        self.focus_title(window, cx);
    }

    pub(super) fn focus_title(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.title_input.update(cx, |input, cx| {
            input.focus(window, cx);
            input.select_all(window, cx);
        });
    }

    pub(super) fn on_title_event(
        &mut self,
        input: &Entity<InputState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(id) = self.active_page() else {
            return;
        };
        match event {
            InputEvent::Change => {
                let value = input.read(cx).value();
                let unchanged = self
                    .tree
                    .get(id)
                    .is_none_or(|page| page.title == value.as_ref());
                if !unchanged && self.tree.rename(id, value.to_string()).is_ok() {
                    self.changed(cx);
                }
            }
            InputEvent::PressEnter { .. } => self.focus_editor(id, window, cx),
            InputEvent::Focus | InputEvent::Blur => {}
        }
    }

    pub(crate) fn toggle_favorite(&mut self, id: PageId, cx: &mut Context<Self>) {
        let favorite = self.tree.get(id).is_some_and(|page| page.favorite);
        if self.tree.set_favorite(id, !favorite).is_ok() {
            self.changed(cx);
        }
    }

    pub(crate) fn move_page(&mut self, id: PageId, placement: Placement, cx: &mut Context<Self>) {
        // Mover para dentro de si mesma é recusado pelo modelo; não há o que fazer.
        if self.tree.move_page(id, placement).is_ok() {
            if let Placement::Inside(Some(parent)) = placement {
                self.expanded.insert(parent);
            }
            self.changed(cx);
        }
    }

    pub(crate) fn trash_page(&mut self, id: PageId, window: &mut Window, cx: &mut Context<Self>) {
        if self.tree.trash(id).is_ok() {
            self.changed(cx);
            self.repair_tabs(window, cx);
        }
    }

    pub(crate) fn restore_page(&mut self, id: PageId, cx: &mut Context<Self>) {
        if self.tree.restore(id).is_ok() {
            self.changed(cx);
        }
    }

    pub(crate) fn delete_page(&mut self, id: PageId, window: &mut Window, cx: &mut Context<Self>) {
        if let Ok(removed) = self.tree.delete(id) {
            for id in &removed {
                self.expanded.remove(id);
                self.editors.remove(id);
                self.dirty_content.remove(id);
            }
            self.changed(cx);
            self.repair_tabs(window, cx);
        }
    }

    pub(crate) fn empty_trash(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let trashed: Vec<PageId> = self.tree.trashed().iter().map(|page| page.id).collect();
        for id in trashed {
            self.delete_page(id, window, cx);
        }
    }
}
