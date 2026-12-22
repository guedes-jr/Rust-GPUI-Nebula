//! Importar e exportar páginas pela interface: escolher a pasta, chamar o
//! `nebula-io` e avisar como foi.

use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use anyhow::Result;
use gpui_kit::{App, ClipboardItem, Context, PathPromptOptions, SharedString, Window};
use nebula_io::{ExportPage, Exported, Format};
use nebula_model::{Block, PageDoc, PageId};

use crate::workspace::{Route, Workspace};

/// Quanto tempo um aviso fica na barra de título.
const NOTICE_TIME: Duration = Duration::from_secs(6);

impl Workspace {
    /// Mostra um aviso curto na barra de título.
    pub(crate) fn notify_user(&mut self, message: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.notice = Some(message.into());
        self.notice_reset = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(NOTICE_TIME).await;
            this.update(cx, |this, cx| {
                this.notice = None;
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    /// O conteúdo atual da página: do editor aberto ou do que está gravado.
    pub(crate) fn page_blocks(&self, id: PageId, cx: &App) -> Vec<Block> {
        if let Some(open) = self.editors.get(&id) {
            return open.editor.read(cx).doc().blocks();
        }
        self.store
            .load_content(id)
            .ok()
            .flatten()
            .and_then(|snapshot| PageDoc::from_snapshot(&snapshot).ok())
            .map(|doc| doc.blocks())
            .unwrap_or_default()
    }

    /// A página e as subpáginas visíveis, prontas para exportar.
    pub(crate) fn export_pages(&self, root: PageId, cx: &App) -> Vec<ExportPage> {
        self.tree
            .subtree(root)
            .into_iter()
            .filter(|id| !self.tree.is_hidden(*id) || *id == root)
            .filter_map(|id| self.tree.get(id))
            .map(|page| ExportPage {
                id: page.id,
                parent: (page.id != root).then_some(page.parent).flatten(),
                title: page.display_title().to_string(),
                icon: page.icon.clone(),
                cover: page.cover.is_some(),
                blocks: self.page_blocks(page.id, cx),
            })
            .collect()
    }

    /// Exporta para uma pasta já escolhida.
    pub(crate) fn export_page_to(
        &mut self,
        id: PageId,
        format: Format,
        dir: &Path,
        cx: &mut Context<Self>,
    ) -> Result<Exported> {
        self.flush(cx);
        let pages = self.export_pages(id, cx);
        nebula_io::export(&pages, id, format, &self.assets, dir)
    }

    /// Pergunta a pasta e exporta; no fim mostra o arquivo no Finder.
    pub(crate) fn export_page(
        &mut self,
        id: PageId,
        format: Format,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Exportar aqui".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = chosen.await else {
                return;
            };
            let Some(dir) = paths.into_iter().next() else {
                return;
            };
            this.update(cx, |this, cx| {
                match this.export_page_to(id, format, &dir, cx) {
                    Ok(exported) => {
                        cx.reveal_path(&exported.entry);
                        let pages = match exported.pages {
                            1 => "1 página".to_string(),
                            n => format!("{n} páginas"),
                        };
                        this.notify_user(format!("Exportado: {pages}"), cx);
                    }
                    Err(error) => {
                        this.save_error =
                            Some(format!("Não foi possível exportar: {error:#}").into());
                        cx.notify();
                    }
                }
            })
            .ok();
        })
        .detach();
    }

    /// Abre a página no navegador pronta para imprimir ("Salvar como PDF").
    pub(crate) fn export_pdf(&mut self, id: PageId, cx: &mut Context<Self>) {
        self.flush(cx);
        let Some(page) = self.export_pages(id, cx).into_iter().next() else {
            return;
        };
        let dir = std::env::temp_dir()
            .join("nebula-print")
            .join(PageId::new().to_string());
        match nebula_io::export_print(&page, &self.assets, &dir) {
            Ok(file) => {
                cx.open_with_system(&file);
                self.notify_user("No navegador, escolha \"Salvar como PDF\"", cx);
            }
            Err(error) => {
                self.save_error = Some(format!("Não foi possível gerar o PDF: {error:#}").into());
                cx.notify();
            }
        }
    }

    pub(crate) fn copy_page_markdown(&mut self, id: PageId, cx: &mut Context<Self>) {
        let Some(page) = self.tree.get(id) else {
            return;
        };
        let markdown = nebula_io::page_as_markdown(
            page.display_title(),
            page.icon.as_deref(),
            &self.page_blocks(id, cx),
        );
        cx.write_to_clipboard(ClipboardItem::new_string(markdown));
        self.notify_user("Página copiada como Markdown", cx);
    }

    /// Apaga da pasta de assets o que nenhuma página (nem na lixeira) e
    /// nenhuma capa usa.
    pub(crate) fn clean_unused_assets(&mut self, cx: &mut Context<Self>) {
        self.flush(cx);
        // Não dá para saber o que uma página ilegível usa.
        let unreadable = self.tree.all().iter().any(|page| {
            !self.editors.contains_key(&page.id)
                && match self.store.load_content(page.id) {
                    Ok(Some(snapshot)) => PageDoc::from_snapshot(&snapshot).is_err(),
                    Ok(None) => false,
                    Err(_) => true,
                }
        });
        if unreadable {
            self.save_error = Some("Há uma página ilegível: nada foi apagado".into());
            cx.notify();
            return;
        }
        let mut keep = std::collections::HashSet::new();
        for page in self.tree.all() {
            if let Some(asset) = page
                .cover
                .as_deref()
                .and_then(|cover| cover.strip_prefix("asset:"))
            {
                keep.insert(asset.to_string());
            }
            for block in self.page_blocks(page.id, cx) {
                if !block.asset.is_empty() {
                    keep.insert(block.asset);
                }
            }
        }
        match self.assets.remove_unused(&keep) {
            Ok((0, _)) => self.notify_user("Nenhum arquivo sem uso", cx),
            Ok((count, bytes)) => {
                let size = bytes as f64 / 1024. / 1024.;
                self.notify_user(
                    format!("{count} arquivo(s) sem uso removidos ({size:.1} MB)")
                        .replace('.', ","),
                    cx,
                );
            }
            Err(error) => {
                self.save_error = Some(format!("Não foi possível limpar: {error:#}").into());
                cx.notify();
            }
        }
    }

    /// Pergunta os arquivos ou pastas e importa.
    pub(crate) fn import_markdown(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: true,
            multiple: true,
            prompt: Some("Importar".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = chosen.await {
                this.update_in(cx, |this, window, cx| this.import_paths(paths, window, cx))
                    .ok();
            }
        })
        .detach();
    }

    /// Importa arquivos `.md` ou pastas (inclusive o export do Notion) para a
    /// raiz do workspace e abre a primeira página importada.
    pub(crate) fn import_paths(
        &mut self,
        paths: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut first = None;
        let mut count = 0;
        for path in paths {
            let imported = match nebula_io::import(&path, None, &self.assets) {
                Ok(imported) => imported,
                Err(error) => {
                    self.save_error = Some(format!("Não foi possível importar: {error:#}").into());
                    continue;
                }
            };
            for page in &imported.pages {
                self.tree.push(page.meta.clone());
            }
            // A árvore primeiro (o conteúdo aponta para as páginas), depois o
            // conteúdo direto no arquivo: os editores carregam ao abrir.
            if let Err(error) = self.store.save_tree(&self.tree) {
                self.save_error = Some(format!("Não foi possível importar: {error:#}").into());
                continue;
            }
            for page in imported.pages {
                let doc = PageDoc::from_parsed(&page.blocks);
                let saved = self
                    .store
                    .save_content(page.meta.id, &doc.snapshot(), &doc.plain_text())
                    .and_then(|()| self.store.set_links(page.meta.id, &doc.linked_pages()));
                if let Err(error) = saved {
                    self.save_error = Some(format!("Não foi possível importar: {error:#}").into());
                }
                first.get_or_insert(page.meta.id);
                count += 1;
            }
        }
        if count == 0 {
            cx.notify();
            return;
        }
        self.changed(cx);
        if let Some(first) = first {
            self.navigate(Route::Page(first), window, cx);
        }
        let message = match count {
            1 => "Importada 1 página".to_string(),
            n => format!("Importadas {n} páginas"),
        };
        self.notify_user(message, cx);
    }
}
