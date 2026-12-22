//! Persistência: autosave com debounce da árvore, da sessão e do conteúdo.

use super::*;

impl Workspace {
    // Persistência

    /// As páginas visíveis, para a lista `[[` dos editores.
    pub(super) fn current_page_refs(&self) -> Vec<PageRef> {
        self.tree
            .all()
            .iter()
            .filter(|page| !self.tree.is_hidden(page.id))
            .map(|page| PageRef {
                id: page.id,
                title: page.title.clone(),
                icon: page.icon.clone(),
            })
            .collect()
    }

    /// Envia a lista de páginas aos editores abertos, se ela mudou.
    pub(super) fn push_page_refs(&mut self, cx: &mut Context<Self>) {
        let refs = self.current_page_refs();
        if refs == self.page_refs {
            return;
        }
        for open in self.editors.values() {
            let refs = refs.clone();
            open.editor.update(cx, |editor, cx| {
                editor.set_pages(refs);
                // Título, ícone, capa ou subpáginas podem ter mudado de altura.
                editor.refresh_chrome(cx);
            });
        }
        self.page_refs = refs;
    }

    /// Marca a árvore como alterada: redesenha e agenda o autosave.
    pub(crate) fn changed(&mut self, cx: &mut Context<Self>) {
        self.push_page_refs(cx);
        self.save_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(AUTOSAVE_DELAY).await;
            this.update(cx, |this, cx| this.flush(cx)).ok();
        }));
        cx.notify();
    }

    /// Grava agora, se houver algo pendente.
    pub(crate) fn flush(&mut self, cx: &mut Context<Self>) {
        if self.save_task.take().is_none() {
            return;
        }
        let session = self.tabs.encode();
        let recent: Vec<String> = self.recent.iter().map(PageId::to_string).collect();
        // A árvore primeiro: o conteúdo referencia a página.
        let mut result = self
            .store
            .save_tree(&self.tree)
            .and_then(|()| self.store.set_setting(TABS_SETTING, &session))
            .and_then(|()| self.store.set_setting(RECENT_SETTING, &recent.join("\n")));
        for id in std::mem::take(&mut self.dirty_content) {
            let Some(open) = self.editors.get(&id) else {
                continue;
            };
            if self.tree.get(id).is_none() {
                continue;
            }
            let (snapshot, text, links, blocks) = {
                let editor = open.editor.read(cx);
                (
                    editor.snapshot(),
                    editor.plain_text(),
                    editor.doc().linked_pages(),
                    editor.doc().len(),
                )
            };
            let size = nebula_model::size::PageSize {
                blocks,
                bytes: snapshot.len(),
            };
            self.note_page_size(id, size, cx);
            self.record_version(id, cx);
            self.sync.dirty = true;
            let version = self.editors[&id].editor.read(cx).doc().version();
            let saved = self
                .store
                .save_content(id, &snapshot, &text)
                .and_then(|()| self.store.set_links(id, &links));
            if let Err(error) = saved {
                // Fica pendente para a próxima tentativa.
                self.dirty_content.insert(id);
                result = result.and(Err(error));
            } else if let Some(open) = self.editors.get_mut(&id) {
                open.saved_version = version;
            }
        }
        let error = result
            .err()
            .map(|error| SharedString::from(format!("Não foi possível salvar: {error:#}")));
        if error.is_some() || self.save_error.is_some() {
            self.save_error = error;
            cx.notify();
        }
    }
}
