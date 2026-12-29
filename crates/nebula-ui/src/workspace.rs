mod pages;
mod persistence;
mod render;
#[cfg(test)]
mod tests;

use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};

use gpui_kit::{
    Action, Context, Entity, FocusHandle, Focusable, IntoElement, ParentElement, Render,
    SharedString, Styled, Subscription, Task, TestSupportExt as _, Window, actions,
    component::{
        Disableable, Icon, IconName, Sizable, TitleBar,
        button::{Button, ButtonVariants},
        h_flex,
        input::{InputEvent, InputState},
        v_flex,
    },
    div,
    prelude::*,
    px,
};
use nebula_editor::{EditorEvent, PageEditor, PageRef};
use nebula_model::{PageDoc, PageId, PageTree, Placement};
use nebula_storage::{AssetLibrary, Store};
use nebula_theme::{color, palette::*};

pub(crate) use crate::tabs::Route;
use crate::{WORKSPACE_CONTEXT, palette_view::CommandPalette, tabs::Tabs};

actions!(
    workspace,
    [
        ToggleSidebar,
        ToggleAiChat,
        NewPage,
        GoBack,
        GoForward,
        OpenTrash,
        NewTab,
        CloseTab,
        NextTab,
        PreviousTab,
        ToggleCommandPalette,
        OpenSettings
    ]
);

/// Ativa a aba nesta posição (0 = primeira). `⌘1`…`⌘9`.
#[derive(Action, Clone, PartialEq)]
#[action(namespace = workspace, no_json)]
pub struct ActivateTab(pub usize);

/// Espera depois da última mudança antes de gravar.
const AUTOSAVE_DELAY: Duration = Duration::from_millis(400);

/// Chave, em `settings`, das páginas recentes.
const RECENT_SETTING: &str = "session.recent";
/// Quantas páginas recentes guardar.
const MAX_RECENT: usize = 12;

/// Chave, em `settings`, das abas abertas.
const TABS_SETTING: &str = "session.tabs";

/// O editor de uma página aberta e a inscrição nos eventos dele.
pub(crate) struct OpenEditor {
    pub(crate) editor: Entity<PageEditor>,
    /// A versão do que está gravado, para o histórico.
    pub(crate) saved_version: Vec<u8>,
    /// Quando o histórico guardou uma versão pela última vez nesta sessão.
    pub(crate) recorded_at: Option<i64>,
    _subscription: Subscription,
}

/// A view raiz da janela.
pub struct Workspace {
    pub(crate) focus_handle: FocusHandle,
    pub(crate) tree: PageTree,
    pub(crate) store: Store,
    /// Onde ficam as imagens e os anexos das páginas.
    pub(crate) assets: AssetLibrary,
    pub(crate) tabs: Tabs,
    pub(crate) expanded: HashSet<PageId>,
    sidebar_open: bool,
    pub(crate) title_input: Entity<InputState>,
    save_task: Option<Task<()>>,
    pub(crate) save_error: Option<SharedString>,
    pub(crate) palette: Option<CommandPalette>,
    /// Páginas abertas há pouco, da mais recente para a mais antiga.
    pub(crate) recent: Vec<PageId>,
    /// Editores das páginas já abertas nesta sessão.
    pub(crate) editors: HashMap<PageId, OpenEditor>,
    /// Páginas cujo conteúdo não deu para ler. Não têm editor, para uma
    /// edição não gravar por cima do que ainda pode ser recuperado.
    pub(crate) unreadable: HashMap<PageId, SharedString>,
    /// Páginas com conteúdo ainda não gravado.
    pub(crate) dirty_content: HashSet<PageId>,
    /// Tamanho das páginas abertas, para o aviso de página grande.
    pub(crate) page_sizes: HashMap<PageId, nebula_model::size::PageSize>,
    /// Nível do aviso de página grande dispensado em cada página.
    pub(crate) size_dismissed: HashMap<PageId, u32>,
    /// Aviso curto na barra de título ("Exportado: 3 páginas").
    pub(crate) notice: Option<SharedString>,
    pub(crate) notice_reset: Option<Task<()>>,
    /// Seletor de ícone aberto na página atual.
    pub(crate) icon_picker: bool,
    /// Largura da página, tamanho e fonte do texto.
    pub(crate) settings: crate::settings::Settings,
    /// Backups automáticos e o Google Drive.
    pub(crate) backup: crate::backup::BackupState,
    /// O seletor de capa e as fotos do Unsplash.
    pub(crate) covers: crate::cover_picker::CoverState,
    /// As conexões com IA.
    pub(crate) ai: crate::ai::AiState,
    /// A conversa com a IA.
    pub(crate) chat: crate::chat::ChatState,
    /// A sincronização entre dispositivos.
    pub(crate) sync: crate::sync::SyncState,
    /// O painel aberto sobre a janela (histórico, IA, compartilhar).
    pub(crate) dialog: Option<crate::dialog::Dialog>,
    pub(crate) dialog_focus: FocusHandle,
    pub(crate) settings_tab: crate::settings::SettingsTab,
    /// Atualização automática do app.
    pub(crate) update: crate::update::UpdateState,
    /// A última lista de páginas enviada aos editores (para `[[`).
    page_refs: Vec<PageRef>,
    _subscriptions: Vec<Subscription>,
}

/// O que o workspace pede à janela.
pub(crate) enum WorkspaceEvent {
    /// Trocar o workspace por este backup.
    Restore(std::path::PathBuf),
}

impl gpui_kit::EventEmitter<WorkspaceEvent> for Workspace {}

impl Workspace {
    /// Abre o workspace guardado em `store`, com as abas da última sessão. Num
    /// arquivo novo, cria as páginas iniciais.
    pub fn new(
        mut store: Store,
        assets: AssetLibrary,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus_handle = cx.focus_handle();
        focus_handle.focus(window, cx);

        let mut save_error = None;
        let tree = match store.load_tree() {
            Ok(tree) if store.is_new() && tree.is_empty() => {
                let tree = PageTree::starter();
                let welcome = PageDoc::welcome();
                let saved = store
                    .save_tree(&tree)
                    .and_then(|()| match tree.roots().next() {
                        Some(home) => {
                            store.save_content(home.id, &welcome.snapshot(), &welcome.plain_text())
                        }
                        None => Ok(()),
                    });
                crate::sync::remember_starter(&mut store, &tree);
                if let Err(error) = saved {
                    save_error = Some(format!("Não foi possível salvar: {error:#}").into());
                }
                tree
            }
            Ok(tree) => tree,
            Err(error) => {
                save_error = Some(format!("Não foi possível ler o workspace: {error:#}").into());
                // Solta o arquivo: gravar esta árvore vazia apagaria as páginas.
                store = Store::open_in_memory().expect("SQLite em memória sempre abre");
                PageTree::default()
            }
        };

        let first = tree.roots().next().map(|page| Route::Page(page.id));
        let settings = store
            .setting(crate::settings::SETTINGS_KEY)
            .ok()
            .flatten()
            .map(|text| crate::settings::Settings::decode(&text))
            .unwrap_or_default();
        let recent: Vec<PageId> = store
            .setting(RECENT_SETTING)
            .ok()
            .flatten()
            .map(|lines| {
                lines
                    .lines()
                    .filter_map(|line| nebula_model::Uuid::parse_str(line).ok().map(PageId))
                    .filter(|id| tree.get(*id).is_some())
                    .collect()
            })
            .unwrap_or_default();
        let size_dismissed = store
            .setting(crate::page_size::DISMISSED_SETTING)
            .ok()
            .flatten()
            .map(|text| crate::page_size::decode_dismissed(&text))
            .unwrap_or_default();
        let tabs = store
            .setting(TABS_SETTING)
            .ok()
            .flatten()
            .and_then(|session| Tabs::decode(&session, &tree))
            .unwrap_or_else(|| Tabs::new(first));

        let title_input = cx.new(|cx| InputState::new(window, cx).placeholder("Sem título"));
        let subscriptions = vec![
            cx.subscribe_in(&title_input, window, Self::on_title_event),
            cx.on_app_quit(|this, cx| {
                this.flush(cx);
                this.install_update_on_quit();
                async {}
            }),
        ];

        let mut this = Self {
            focus_handle,
            tree,
            store,
            assets,
            tabs,
            expanded: HashSet::new(),
            sidebar_open: true,
            title_input,
            save_task: None,
            save_error,
            palette: None,
            recent,
            editors: HashMap::new(),
            unreadable: HashMap::new(),
            dirty_content: HashSet::new(),
            ai: crate::ai::AiState::new(window, cx),
            chat: crate::chat::ChatState::new(window, cx),
            sync: crate::sync::SyncState::idle(),
            dialog: None,
            dialog_focus: cx.focus_handle(),
            settings_tab: Default::default(),
            page_sizes: HashMap::new(),
            size_dismissed,
            backup: crate::backup::BackupState::idle(),
            covers: crate::cover_picker::CoverState::new(window, cx),
            update: crate::update::UpdateState::idle(),
            page_refs: Vec::new(),
            icon_picker: false,
            settings,
            notice: None,
            notice_reset: None,
            _subscriptions: subscriptions,
        };
        this.show_active(window, cx);
        this.start_backups(cx);
        this.start_updates(cx);
        this.start_ai(cx);
        this.start_chat();
        this.start_sync(window, cx);
        this
    }

    pub(crate) fn route(&self) -> Option<Route> {
        self.tabs.route()
    }

    pub(crate) fn active_page(&self) -> Option<PageId> {
        match self.route() {
            Some(Route::Page(id)) => Some(id),
            _ => None,
        }
    }

    fn first_page(&self) -> Option<Route> {
        self.tree.roots().next().map(|page| Route::Page(page.id))
    }

    // Navegação

    /// Mostra `route` na aba ativa, guardando a atual no histórico.
    pub(crate) fn navigate(&mut self, route: Route, window: &mut Window, cx: &mut Context<Self>) {
        if route.is_valid(&self.tree) && self.tabs.navigate(route) {
            self.show_active(window, cx);
        }
    }

    pub(crate) fn open_page(&mut self, id: PageId, window: &mut Window, cx: &mut Context<Self>) {
        self.navigate(Route::Page(id), window, cx);
    }

    /// Abre `route` numa aba nova, logo depois da atual.
    pub(crate) fn open_in_new_tab(
        &mut self,
        route: Route,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if route.is_valid(&self.tree) {
            self.tabs.open(Some(route));
            self.show_active(window, cx);
        }
    }

    /// Sincroniza a interface com a rota da aba ativa: o campo de título, a
    /// árvore aberta até a página, e agenda a gravação da sessão.
    pub(crate) fn show_active(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.icon_picker = false;
        self.covers.open = None;
        self.covers.reposition = None;
        if let Some(Route::Page(id)) = self.route() {
            self.load_cover_image(id, cx);
            self.ensure_editor(id, window, cx);
            self.recent.retain(|recent| *recent != id);
            self.recent.insert(0, id);
            self.recent.truncate(MAX_RECENT);
            // Garante que a página fique visível na árvore.
            let ancestors: Vec<PageId> = self
                .tree
                .path(id)
                .iter()
                .map(|page| page.id)
                .filter(|ancestor| *ancestor != id)
                .collect();
            self.expanded.extend(ancestors);
            let title = self
                .tree
                .get(id)
                .map(|page| page.title.clone())
                .unwrap_or_default();
            self.title_input
                .update(cx, |input, cx| input.set_value(title, window, cx));
        }
        self.changed(cx);
    }

    pub(crate) fn go_back(&mut self, _: &GoBack, window: &mut Window, cx: &mut Context<Self>) {
        if self.tabs.go_back(&self.tree) {
            self.show_active(window, cx);
        }
    }

    pub(crate) fn go_forward(
        &mut self,
        _: &GoForward,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.tabs.go_forward(&self.tree) {
            self.show_active(window, cx);
        }
    }

    fn toggle_command_palette(
        &mut self,
        _: &ToggleCommandPalette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_palette(window, cx);
    }

    fn open_trash(&mut self, _: &OpenTrash, window: &mut Window, cx: &mut Context<Self>) {
        self.navigate(Route::Trash, window, cx);
    }

    fn open_settings(&mut self, _: &OpenSettings, window: &mut Window, cx: &mut Context<Self>) {
        self.navigate(Route::Settings, window, cx);
    }

    /// Depois de uma mudança na árvore, tira as abas de páginas que sumiram.
    pub(crate) fn repair_tabs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let fallback = self.first_page();
        if self.tabs.repair(&self.tree, fallback) {
            self.show_active(window, cx);
        }
    }

    // Editores

    /// Cria (na primeira vez) o editor da página, com o conteúdo gravado.
    pub(crate) fn ensure_editor(
        &mut self,
        id: PageId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.editors.contains_key(&id) {
            return;
        }
        self.unreadable.remove(&id);
        let doc = match self.store.load_content(id) {
            Ok(Some(snapshot)) => match PageDoc::from_snapshot(&snapshot) {
                Ok(doc) => {
                    let size = nebula_model::size::PageSize {
                        blocks: doc.len(),
                        bytes: snapshot.len(),
                    };
                    self.note_page_size(id, size, cx);
                    doc
                }
                Err(error) => {
                    self.unreadable.insert(id, format!("{error}").into());
                    return;
                }
            },
            Ok(None) => PageDoc::new(),
            Err(error) => {
                self.unreadable.insert(id, format!("{error:#}").into());
                return;
            }
        };
        self.open_editor(id, doc, window, cx);
    }

    /// Cria o editor da página com `doc`.
    pub(crate) fn open_editor(
        &mut self,
        id: PageId,
        doc: PageDoc,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let assets = self.assets.clone();
        let pages = self.current_page_refs();
        let settings = self.settings;
        // Topo e rodapé da página entram na lista do editor (uma rolagem só).
        let workspace = cx.entity().downgrade();
        let mut chrome = |part| {
            cx.new(|_| crate::chrome::PageChrome {
                workspace: workspace.clone(),
                page: id,
                part,
            })
        };
        let top = chrome(crate::chrome::Part::Top);
        let bottom = chrome(crate::chrome::Part::Bottom);
        let saved_version = doc.version();
        let editor = cx.new(|cx| {
            let mut editor = PageEditor::new(doc, assets, window, cx);
            editor.set_pages(pages);
            editor.set_chrome(Some(top.into()), Some(bottom.into()), cx);
            editor.set_column_width(settings.page_width(), cx);
            editor.set_text_size(settings.text_size as f32, cx);
            editor.set_font_family(settings.font_family(), cx);
            editor
        });
        let subscription = cx.subscribe_in(&editor, window, move |this, _, event, window, cx| {
            this.on_editor_event(id, event.clone(), window, cx)
        });
        self.editors.insert(
            id,
            OpenEditor {
                editor,
                saved_version,
                recorded_at: None,
                _subscription: subscription,
            },
        );
    }

    fn on_editor_event(
        &mut self,
        id: PageId,
        event: EditorEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            EditorEvent::Error(message) => {
                self.save_error = Some(message);
                cx.notify();
            }
            EditorEvent::Changed => {
                self.dirty_content.insert(id);
                self.changed(cx);
            }
            EditorEvent::OpenCommandPalette => self.toggle_palette(window, cx),
            EditorEvent::AskAi(target) => self.open_ai_writer(id, target, window, cx),
            EditorEvent::OpenPage(page) => self.open_page(page, window, cx),
            EditorEvent::NavigateBack => self.go_back(&GoBack, window, cx),
            EditorEvent::NavigateForward => self.go_forward(&GoForward, window, cx),
            EditorEvent::FocusTitle => {
                self.title_input.update(cx, |input, cx| {
                    let end = input.value().len();
                    input.focus(window, cx);
                    input.set_selections(vec![(end..end, false)], cx);
                });
            }
        }
    }

    /// Busca no título e no texto das páginas visíveis (fora da lixeira),
    /// sem repetir as de `skip`.
    pub(crate) fn store_search(
        &self,
        query: &nebula_storage::SearchQuery,
        limit: usize,
        skip: &[PageId],
    ) -> anyhow::Result<Vec<nebula_storage::SearchHit>> {
        self.store.search_with(query, limit, |page| {
            !skip.contains(&page) && self.tree.get(page).is_some() && !self.tree.is_hidden(page)
        })
    }

    /// Mostra na página `id` o trecho com `terms` (um resultado da busca).
    pub(crate) fn reveal_in_page(
        &mut self,
        id: PageId,
        terms: &[String],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(open) = self.editors.get(&id) {
            open.editor
                .update(cx, |editor, cx| editor.reveal_text(terms, window, cx));
        }
    }

    /// Páginas (visíveis) com link para `id`.
    pub(crate) fn backlinks(&self, id: PageId) -> Vec<PageId> {
        self.store
            .backlinks(id)
            .unwrap_or_default()
            .into_iter()
            .filter(|source| {
                *source != id && self.tree.get(*source).is_some() && !self.tree.is_hidden(*source)
            })
            .collect()
    }

    /// Página nova a partir do modelo `index` de [`TEMPLATES`].
    pub(crate) fn create_from_template(
        &mut self,
        index: usize,
        new_tab: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(template) = nebula_model::templates::TEMPLATES.get(index) else {
            return;
        };
        let Ok(id) = self.tree.create(None) else {
            return;
        };
        self.tree.rename(id, template.title).ok();
        self.tree.set_icon(id, Some(template.icon.to_string())).ok();
        self.open_editor(id, template.doc(), window, cx);
        self.dirty_content.insert(id);
        self.changed(cx);
        if new_tab {
            self.open_in_new_tab(Route::Page(id), window, cx);
        } else {
            self.open_page(id, window, cx);
        }
    }

    /// Foca o começo do conteúdo da página.
    fn focus_editor(&mut self, id: PageId, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(open) = self.editors.get(&id) {
            open.editor
                .update(cx, |editor, cx| editor.focus_start(window, cx));
        }
    }

    // Abas

    pub(crate) fn new_tab(&mut self, _: &NewTab, window: &mut Window, cx: &mut Context<Self>) {
        self.tabs.open(self.first_page());
        self.show_active(window, cx);
    }

    pub(crate) fn close_active_tab(
        &mut self,
        _: &CloseTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let index = self.tabs.active_index();
        self.close_tab(index, window, cx);
    }

    pub(crate) fn close_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.tabs.close(index) {
            self.show_active(window, cx);
        }
    }

    pub(crate) fn activate_tab(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.tabs.activate(index) {
            self.show_active(window, cx);
        }
    }

    fn activate_tab_action(
        &mut self,
        action: &ActivateTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // ⌘9 vai sempre para a última, como nos navegadores.
        let index = if action.0 >= 8 {
            self.tabs.len() - 1
        } else {
            action.0
        };
        self.activate_tab(index, window, cx);
    }

    fn next_tab(&mut self, _: &NextTab, window: &mut Window, cx: &mut Context<Self>) {
        if self.tabs.activate_relative(1) {
            self.show_active(window, cx);
        }
    }

    fn previous_tab(&mut self, _: &PreviousTab, window: &mut Window, cx: &mut Context<Self>) {
        if self.tabs.activate_relative(-1) {
            self.show_active(window, cx);
        }
    }

    pub(crate) fn move_tab(&mut self, from: usize, to: usize, cx: &mut Context<Self>) {
        if self.tabs.move_tab(from, to) {
            self.changed(cx);
        }
    }

    pub(crate) fn toggle_expanded(&mut self, id: PageId, cx: &mut Context<Self>) {
        if !self.expanded.remove(&id) {
            self.expanded.insert(id);
        }
        cx.notify();
    }

    pub(crate) fn toggle_sidebar(
        &mut self,
        _: &ToggleSidebar,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sidebar_open = !self.sidebar_open;
        cx.notify();
    }
}
