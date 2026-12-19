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
    /// Páginas com conteúdo ainda não gravado.
    dirty_content: HashSet<PageId>,
    /// Aviso curto na barra de título ("Exportado: 3 páginas").
    pub(crate) notice: Option<SharedString>,
    pub(crate) notice_reset: Option<Task<()>>,
    /// Seletor de ícone aberto na página atual.
    pub(crate) icon_picker: bool,
    /// Largura da página, tamanho e fonte do texto.
    pub(crate) settings: crate::settings::Settings,
    /// A última lista de páginas enviada aos editores (para `[[`).
    page_refs: Vec<PageRef>,
    _subscriptions: Vec<Subscription>,
}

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
                if let Err(error) = saved {
                    save_error = Some(format!("Não foi possível salvar: {error:#}").into());
                }
                tree
            }
            Ok(tree) => tree,
            Err(error) => {
                save_error = Some(format!("Não foi possível ler o workspace: {error:#}").into());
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
            dirty_content: HashSet::new(),
            page_refs: Vec::new(),
            icon_picker: false,
            settings,
            notice: None,
            notice_reset: None,
            _subscriptions: subscriptions,
        };
        this.show_active(window, cx);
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
    fn show_active(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.icon_picker = false;
        if let Some(Route::Page(id)) = self.route() {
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
    fn repair_tabs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let fallback = self.first_page();
        if self.tabs.repair(&self.tree, fallback) {
            self.show_active(window, cx);
        }
    }

    // Editores

    /// Cria (na primeira vez) o editor da página, com o conteúdo gravado.
    fn ensure_editor(&mut self, id: PageId, window: &mut Window, cx: &mut Context<Self>) {
        if self.editors.contains_key(&id) {
            return;
        }
        let doc = match self.store.load_content(id) {
            Ok(Some(snapshot)) => match PageDoc::from_snapshot(&snapshot) {
                Ok(doc) => doc,
                Err(error) => {
                    self.save_error = Some(format!("{error}").into());
                    PageDoc::new()
                }
            },
            Ok(None) => PageDoc::new(),
            Err(error) => {
                self.save_error = Some(format!("Não foi possível ler a página: {error:#}").into());
                PageDoc::new()
            }
        };
        self.open_editor(id, doc, window, cx);
    }

    /// Cria o editor da página com `doc`.
    fn open_editor(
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

    /// Busca no título e no texto das páginas.
    pub(crate) fn store_search(
        &self,
        query: &str,
    ) -> anyhow::Result<Vec<nebula_storage::SearchHit>> {
        self.store.search(query, 20)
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

    // Operações nas páginas

    fn new_root_page(&mut self, _: &NewPage, window: &mut Window, cx: &mut Context<Self>) {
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

    fn focus_title(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.title_input.update(cx, |input, cx| {
            input.focus(window, cx);
            input.select_all(window, cx);
        });
    }

    fn on_title_event(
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

    // Persistência

    /// As páginas visíveis, para a lista `[[` dos editores.
    fn current_page_refs(&self) -> Vec<PageRef> {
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
    fn push_page_refs(&mut self, cx: &mut Context<Self>) {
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
            let (snapshot, text, links) = {
                let editor = open.editor.read(cx);
                (
                    editor.snapshot(),
                    editor.plain_text(),
                    editor.doc().linked_pages(),
                )
            };
            let saved = self
                .store
                .save_content(id, &snapshot, &text)
                .and_then(|()| self.store.set_links(id, &links));
            if let Err(error) = saved {
                // Fica pendente para a próxima tentativa.
                self.dirty_content.insert(id);
                result = result.and(Err(error));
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

    // Render

    fn render_title_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let path = match self.route() {
            Some(Route::Page(id)) => self.tree.path(id),
            _ => Vec::new(),
        };
        let last = path.len().saturating_sub(1);

        let breadcrumb = h_flex()
            .gap_1()
            .min_w_0()
            .text_sm()
            .when_some(
                match self.route() {
                    Some(Route::Trash) => Some("Lixeira"),
                    Some(Route::Settings) => Some("Configurações"),
                    _ => None,
                },
                |this, label| {
                    this.child(div().px_1p5().text_color(color(TEXT_PRIMARY)).child(label))
                },
            )
            .children(path.iter().enumerate().flat_map(|(index, page)| {
                let is_last = index == last;
                let separator = (index > 0).then(|| {
                    div()
                        .text_color(color(TEXT_FAINT))
                        .child("/")
                        .into_any_element()
                });
                let id = page.id;
                let crumb = div()
                    .id(("crumb", index))
                    .px_1p5()
                    .py_0p5()
                    .rounded_md()
                    .truncate()
                    .text_color(color(if is_last { TEXT_PRIMARY } else { TEXT_MUTED }))
                    .hover(|style| style.bg(color(BG_HOVER)))
                    .cursor_pointer()
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.open_page(id, window, cx)),
                    )
                    .child(match &page.icon {
                        Some(icon) => format!("{icon} {}", page.display_title()),
                        None => page.display_title().to_string(),
                    })
                    .into_any_element();
                separator.into_iter().chain([crumb])
            }));

        let nav_button =
            |id: &'static str, icon: IconName, tooltip: &'static str, enabled: bool| {
                Button::new(id)
                    .ghost()
                    .small()
                    .icon(Icon::new(icon))
                    .tooltip(tooltip)
                    .disabled(!enabled)
            };

        TitleBar::new().child(
            h_flex()
                .size_full()
                .gap_1()
                .pr_3()
                .child(
                    nav_button(
                        "toggle-sidebar",
                        if self.sidebar_open {
                            IconName::PanelLeftClose
                        } else {
                            IconName::PanelLeftOpen
                        },
                        "Mostrar/ocultar sidebar",
                        true,
                    )
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.toggle_sidebar(&ToggleSidebar, window, cx)
                    })),
                )
                .child(
                    nav_button(
                        "go-back",
                        IconName::ArrowLeft,
                        "Voltar",
                        !self.tabs.active().back.is_empty(),
                    )
                    .on_click(cx.listener(|this, _, window, cx| this.go_back(&GoBack, window, cx))),
                )
                .child(
                    nav_button(
                        "go-forward",
                        IconName::ArrowRight,
                        "Avançar",
                        !self.tabs.active().forward.is_empty(),
                    )
                    .on_click(
                        cx.listener(|this, _, window, cx| this.go_forward(&GoForward, window, cx)),
                    ),
                )
                .child(div().w_1())
                .child(breadcrumb)
                .child(div().flex_1())
                .child(
                    h_flex()
                        .id("open-palette")
                        .test_support()
                        .h(px(26.))
                        .w(px(220.))
                        .px_2p5()
                        .gap_2()
                        .rounded_md()
                        .border_1()
                        .border_color(color(BORDER))
                        .bg(color(BG_BASE))
                        .text_sm()
                        .text_color(color(TEXT_FAINT))
                        .cursor_pointer()
                        .hover(|style| style.border_color(color(BORDER_STRONG)))
                        .on_click(
                            cx.listener(|this, _, window, cx| this.toggle_palette(window, cx)),
                        )
                        .child(Icon::new(IconName::Search).xsmall())
                        .child(div().flex_1().child("Buscar…"))
                        .child(crate::palette_view::kbd(if cfg!(target_os = "macos") {
                            "⌘K"
                        } else {
                            "Ctrl+K"
                        })),
                )
                .child(div().w_2())
                .when_some(self.notice.clone(), |this, notice| {
                    this.child(
                        h_flex()
                            .gap_1()
                            .mr_2()
                            .text_xs()
                            .text_color(color(TEXT_MUTED))
                            .child(Icon::new(IconName::Check).xsmall())
                            .child(notice),
                    )
                })
                .when_some(self.save_error.clone(), |this, error| {
                    this.child(
                        h_flex()
                            .gap_1()
                            .text_xs()
                            .text_color(color(DANGER))
                            .child(Icon::new(IconName::TriangleAlert).xsmall())
                            .child(error),
                    )
                }),
        )
    }
}

impl Focusable for Workspace {
    fn focus_handle(&self, _: &gpui_kit::App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = self.render_palette(cx);
        v_flex()
            .relative()
            .size_full()
            .bg(color(BG_BASE))
            .text_color(color(TEXT_PRIMARY))
            .font_family(nebula_theme::UI_FONT)
            .key_context(WORKSPACE_CONTEXT)
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::toggle_sidebar))
            .on_action(cx.listener(Self::new_root_page))
            .on_action(cx.listener(Self::go_back))
            .on_action(cx.listener(Self::go_forward))
            .on_action(cx.listener(Self::open_trash))
            .on_action(cx.listener(Self::open_settings))
            .on_action(cx.listener(Self::new_tab))
            .on_action(cx.listener(Self::close_active_tab))
            .on_action(cx.listener(Self::next_tab))
            .on_action(cx.listener(Self::previous_tab))
            .on_action(cx.listener(Self::activate_tab_action))
            .on_action(cx.listener(Self::toggle_command_palette))
            .child(self.render_title_bar(cx))
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .when(self.sidebar_open, |this| {
                        this.child(self.render_sidebar(cx))
                    })
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .child(self.render_tab_bar(cx))
                            .child(match self.route() {
                                Some(Route::Trash) => self.render_trash(cx).into_any_element(),
                                Some(Route::Settings) => {
                                    self.render_settings(cx).into_any_element()
                                }
                                Some(Route::Page(id)) => {
                                    self.render_page(id, window, cx).into_any_element()
                                }
                                None => self.render_no_pages(cx).into_any_element(),
                            }),
                    ),
            )
            .children(palette)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{
        KeyBinding, Modifiers, TestAppContext, WindowHandle, base::Root, px, size,
        test::TestWindowExt as _,
    };

    fn open(cx: &mut TestAppContext) -> (WindowHandle<Root>, Entity<Workspace>) {
        open_with(cx, Store::open_in_memory().unwrap())
    }

    fn test_assets() -> AssetLibrary {
        AssetLibrary::new(std::env::temp_dir().join(format!("nebula-ui-test-{}", PageId::new())))
    }

    fn open_with(cx: &mut TestAppContext, store: Store) -> (WindowHandle<Root>, Entity<Workspace>) {
        cx.update(gpui_kit::init);
        cx.update(nebula_editor::init);
        let mut workspace = None;
        let window = cx.open_window(size(px(1100.), px(760.)), |window, cx| {
            let view = cx.new(|cx| Workspace::new(store, test_assets(), window, cx));
            workspace = Some(view.clone());
            Root::new(view, window, cx)
        });
        (window, workspace.unwrap())
    }

    fn update<R>(
        cx: &mut TestAppContext,
        window: WindowHandle<Root>,
        workspace: &Entity<Workspace>,
        f: impl FnOnce(&mut Workspace, &mut Window, &mut Context<Workspace>) -> R,
    ) -> R {
        cx.update_window(window.into(), |_, window, cx| {
            let result = workspace.update(cx, |this, cx| f(this, window, cx));
            window.render_frame(cx);
            result
        })
        .unwrap()
    }

    fn saved(cx: &mut TestAppContext, workspace: &Entity<Workspace>) -> PageTree {
        cx.executor().advance_clock(AUTOSAVE_DELAY * 2);
        cx.run_until_parked();
        workspace.read_with(cx, |this, _| this.store.load_tree().unwrap())
    }

    #[gpui_kit::test]
    async fn starts_with_the_starter_pages_saved(cx: &mut TestAppContext) {
        let (_, workspace) = open(cx);
        let (tree, route) = workspace.read_with(cx, |this, _| (this.tree.clone(), this.route()));
        assert_eq!(tree.roots().count(), 5);
        assert_eq!(route, tree.roots().next().map(|page| Route::Page(page.id)));
        assert_eq!(saved(cx, &workspace), tree);
    }

    #[gpui_kit::test]
    async fn typing_the_title_renames_and_autosaves(cx: &mut TestAppContext) {
        let (window, workspace) = open(cx);
        let id = update(cx, window, &workspace, |this, window, cx| {
            this.new_page(None, window, cx);
            this.active_page().unwrap()
        });
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.click("page-title", cx);
            window.input("Notas de deploy", cx);
        })
        .unwrap();
        cx.run_until_parked();

        let title = workspace.read_with(cx, |this, _| this.tree.get(id).unwrap().title.clone());
        assert_eq!(title, "Notas de deploy");
        let stored = saved(cx, &workspace);
        assert_eq!(stored.get(id).unwrap().title, "Notas de deploy");
    }

    #[gpui_kit::test]
    async fn trashing_the_open_page_goes_back_and_restore_returns_it(cx: &mut TestAppContext) {
        let (window, workspace) = open(cx);
        let (home, guide) = workspace.read_with(cx, |this, _| {
            let roots: Vec<PageId> = this.tree.roots().map(|page| page.id).collect();
            (roots[0], roots[1])
        });
        update(cx, window, &workspace, |this, window, cx| {
            this.open_page(guide, window, cx);
            this.trash_page(guide, window, cx);
            assert_eq!(this.route(), Some(Route::Page(home)));
            this.navigate(Route::Trash, window, cx);
        });
        update(cx, window, &workspace, |this, _, cx| {
            assert_eq!(this.tree.trashed().len(), 1);
            this.restore_page(guide, cx);
            assert!(this.tree.trashed().is_empty());
        });
        assert!(!saved(cx, &workspace).is_hidden(guide));
    }

    #[gpui_kit::test]
    async fn deleting_from_the_trash_is_saved(cx: &mut TestAppContext) {
        let (window, workspace) = open(cx);
        let guide = workspace.read_with(cx, |this, _| this.tree.roots().nth(1).unwrap().id);
        update(cx, window, &workspace, |this, window, cx| {
            this.trash_page(guide, window, cx);
            this.navigate(Route::Trash, window, cx);
            this.empty_trash(window, cx);
        });
        let stored = saved(cx, &workspace);
        assert!(stored.get(guide).is_none());
        assert_eq!(stored.all().len(), 6);
    }

    #[gpui_kit::test]
    async fn back_and_forward_follow_the_history(cx: &mut TestAppContext) {
        let (window, workspace) = open(cx);
        let roots: Vec<PageId> = workspace.read_with(cx, |this, _| {
            this.tree.roots().map(|page| page.id).collect()
        });
        update(cx, window, &workspace, |this, window, cx| {
            this.open_page(roots[1], window, cx);
            this.open_page(roots[2], window, cx);
            this.go_back(&GoBack, window, cx);
            assert_eq!(this.route(), Some(Route::Page(roots[1])));
            this.go_back(&GoBack, window, cx);
            assert_eq!(this.route(), Some(Route::Page(roots[0])));
            this.go_forward(&GoForward, window, cx);
            assert_eq!(this.route(), Some(Route::Page(roots[1])));
            // Abrir outra página descarta o "avançar".
            this.open_page(roots[3], window, cx);
            assert!(this.tabs.active().forward.is_empty());
        });
    }

    #[gpui_kit::test]
    async fn clicking_a_sidebar_row_opens_the_page(cx: &mut TestAppContext) {
        let (window, workspace) = open(cx);
        let api = workspace.read_with(cx, |this, _| this.tree.roots().nth(2).unwrap().id);
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.click(SharedString::from(format!("tree-{api}")), cx);
        })
        .unwrap();
        let route = workspace.read_with(cx, |this, _| this.route());
        assert_eq!(route, Some(Route::Page(api)));
    }

    #[gpui_kit::test]
    async fn dragging_a_row_onto_another_nests_it(cx: &mut TestAppContext) {
        let (window, workspace) = open(cx);
        let (guide, snippets) = workspace.read_with(cx, |this, _| {
            let roots: Vec<PageId> = this.tree.roots().map(|page| page.id).collect();
            (roots[1], roots[4])
        });
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.drag_to(
                SharedString::from(format!("tree-{snippets}")),
                SharedString::from(format!("drop-inside-{guide}")),
                cx,
            );
        })
        .unwrap();
        cx.run_until_parked();
        let parent = workspace.read_with(cx, |this, _| this.tree.get(snippets).unwrap().parent);
        assert_eq!(parent, Some(guide));
        assert_eq!(
            saved(cx, &workspace).get(snippets).unwrap().parent,
            Some(guide)
        );
    }

    #[gpui_kit::test]
    async fn moving_into_a_descendant_is_ignored(cx: &mut TestAppContext) {
        let (window, workspace) = open(cx);
        update(cx, window, &workspace, |this, _, cx| {
            let guide = this.tree.roots().nth(1).unwrap().id;
            let child = this.tree.children_of(Some(guide)).next().unwrap().id;
            let before = this.tree.clone();
            this.move_page(guide, Placement::Inside(Some(child)), cx);
            assert_eq!(this.tree, before);
            let snippets = this.tree.roots().last().unwrap().id;
            this.move_page(snippets, Placement::Inside(Some(guide)), cx);
            assert_eq!(this.tree.get(snippets).unwrap().parent, Some(guide));
            assert!(this.expanded.contains(&guide));
        });
    }

    fn routes(
        cx: &mut TestAppContext,
        workspace: &Entity<Workspace>,
    ) -> (Vec<Option<Route>>, usize) {
        workspace.read_with(cx, |this, _| {
            (
                this.tabs.iter().map(|tab| tab.route).collect(),
                this.tabs.active_index(),
            )
        })
    }

    fn root_routes(cx: &mut TestAppContext, workspace: &Entity<Workspace>) -> Vec<Route> {
        workspace.read_with(cx, |this, _| {
            this.tree.roots().map(|page| Route::Page(page.id)).collect()
        })
    }

    #[gpui_kit::test]
    async fn secondary_click_opens_a_page_in_a_new_tab(cx: &mut TestAppContext) {
        let (window, workspace) = open(cx);
        let p = root_routes(cx, &workspace);
        let Route::Page(api) = p[2] else {
            unreachable!()
        };
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.click_with_modifiers(
                SharedString::from(format!("tree-{api}")),
                Modifiers::secondary_key(cx),
                cx,
            );
        })
        .unwrap();
        assert_eq!(routes(cx, &workspace), (vec![Some(p[0]), Some(p[2])], 1));
    }

    #[gpui_kit::test]
    async fn tab_bar_switches_closes_and_reorders(cx: &mut TestAppContext) {
        let (window, workspace) = open(cx);
        let p = root_routes(cx, &workspace);
        update(cx, window, &workspace, |this, window, cx| {
            this.open_in_new_tab(p[1], window, cx);
            this.open_in_new_tab(p[2], window, cx);
        });
        cx.update_window(window.into(), |_, window, cx| {
            window.click(("tab", 0usize), cx);
        })
        .unwrap();
        assert_eq!(routes(cx, &workspace).1, 0);
        assert_eq!(workspace.read_with(cx, |this, _| this.route()), Some(p[0]));

        cx.update_window(window.into(), |_, window, cx| {
            window.drag_to(("tab", 0usize), ("tab", 2usize), cx);
        })
        .unwrap();
        cx.run_until_parked();
        assert_eq!(
            routes(cx, &workspace),
            (vec![Some(p[1]), Some(p[2]), Some(p[0])], 2),
            "arrastar move a aba e ela continua ativa"
        );

        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.click(("close-tab", 2usize), cx);
        })
        .unwrap();
        assert_eq!(routes(cx, &workspace), (vec![Some(p[1]), Some(p[2])], 1));

        cx.update_window(window.into(), |_, window, cx| {
            window.click("new-tab", cx);
        })
        .unwrap();
        assert_eq!(
            routes(cx, &workspace),
            (vec![Some(p[1]), Some(p[2]), Some(p[0])], 2),
            "a aba nova abre na primeira página"
        );
    }

    #[gpui_kit::test]
    async fn keyboard_shortcuts_drive_the_tabs(cx: &mut TestAppContext) {
        let (window, workspace) = open(cx);
        cx.update(|cx| {
            cx.bind_keys([
                KeyBinding::new("cmd-t", NewTab, Some(WORKSPACE_CONTEXT)),
                KeyBinding::new("cmd-w", CloseTab, Some(WORKSPACE_CONTEXT)),
                KeyBinding::new("ctrl-tab", NextTab, Some(WORKSPACE_CONTEXT)),
                KeyBinding::new("cmd-1", ActivateTab(0), Some(WORKSPACE_CONTEXT)),
                KeyBinding::new("cmd-9", ActivateTab(8), Some(WORKSPACE_CONTEXT)),
            ])
        });
        let p = root_routes(cx, &workspace);
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.press("cmd-t", cx);
            window.press("cmd-t", cx);
        })
        .unwrap();
        assert_eq!(routes(cx, &workspace).0.len(), 3);
        cx.update_window(window.into(), |_, window, cx| window.press("cmd-1", cx))
            .unwrap();
        assert_eq!(routes(cx, &workspace).1, 0);
        cx.update_window(window.into(), |_, window, cx| window.press("cmd-9", cx))
            .unwrap();
        assert_eq!(routes(cx, &workspace).1, 2);
        cx.update_window(window.into(), |_, window, cx| window.press("ctrl-tab", cx))
            .unwrap();
        assert_eq!(routes(cx, &workspace).1, 0, "dá a volta");
        cx.update_window(window.into(), |_, window, cx| window.press("cmd-w", cx))
            .unwrap();
        assert_eq!(routes(cx, &workspace), (vec![Some(p[0]), Some(p[0])], 0));
    }

    #[gpui_kit::test]
    async fn trashing_a_page_fixes_every_tab_showing_it(cx: &mut TestAppContext) {
        let (window, workspace) = open(cx);
        let p = root_routes(cx, &workspace);
        let Route::Page(guide) = p[1] else {
            unreachable!()
        };
        update(cx, window, &workspace, |this, window, cx| {
            this.navigate(p[1], window, cx);
            this.open_in_new_tab(p[1], window, cx);
            this.open_in_new_tab(p[3], window, cx);
            this.trash_page(guide, window, cx);
        });
        assert_eq!(
            routes(cx, &workspace),
            (vec![Some(p[0]), Some(p[0]), Some(p[3])], 2)
        );
    }

    #[gpui_kit::test]
    async fn open_tabs_are_saved_and_restored(cx: &mut TestAppContext) {
        let tree = PageTree::starter();
        let p: Vec<Route> = tree.roots().map(|page| Route::Page(page.id)).collect();
        let mut store = Store::open_in_memory().unwrap();
        store.save_tree(&tree).unwrap();
        let mut session = Tabs::new(Some(p[2]));
        session.open(Some(Route::Trash));
        session.open(Some(p[4]));
        session.activate(1);
        store.set_setting(TABS_SETTING, &session.encode()).unwrap();

        let (window, workspace) = open_with(cx, store);
        assert_eq!(
            routes(cx, &workspace),
            (vec![Some(p[2]), Some(Route::Trash), Some(p[4])], 1)
        );

        update(cx, window, &workspace, |this, window, cx| {
            this.close_tab(0, window, cx)
        });
        saved(cx, &workspace);
        let stored = workspace.read_with(cx, |this, _| this.store.setting(TABS_SETTING).unwrap());
        let restored = Tabs::decode(&stored.unwrap(), &tree).unwrap();
        assert_eq!(
            restored.iter().map(|tab| tab.route).collect::<Vec<_>>(),
            [Some(Route::Trash), Some(p[4])]
        );
        assert_eq!(restored.active_index(), 0);
    }

    fn bind_palette_keys(cx: &mut TestAppContext) {
        cx.update(|cx| {
            cx.bind_keys([KeyBinding::new(
                "cmd-k",
                ToggleCommandPalette,
                Some(WORKSPACE_CONTEXT),
            )])
        });
    }

    fn type_in_palette(
        cx: &mut TestAppContext,
        window: WindowHandle<Root>,
        keys: &[&str],
        text: &str,
    ) {
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            for key in keys {
                window.press(key, cx);
            }
            if !text.is_empty() {
                window.input(text, cx);
            }
        })
        .unwrap();
        cx.run_until_parked();
    }

    fn press(cx: &mut TestAppContext, window: WindowHandle<Root>, key: &str) {
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.press(key, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    fn palette_open(cx: &mut TestAppContext, workspace: &Entity<Workspace>) -> bool {
        workspace.read_with(cx, |this, _| this.palette.is_some())
    }

    #[gpui_kit::test]
    async fn palette_finds_a_page_and_opens_it_with_enter(cx: &mut TestAppContext) {
        let (window, workspace) = open(cx);
        bind_palette_keys(cx);
        type_in_palette(cx, window, &["cmd-k"], "decisoes");
        assert!(palette_open(cx, &workspace));
        press(cx, window, "enter");

        assert!(!palette_open(cx, &workspace));
        let title = workspace.read_with(cx, |this, _| {
            this.active_page()
                .and_then(|id| this.tree.get(id))
                .unwrap()
                .title
                .clone()
        });
        assert_eq!(title, "Decisões (ADRs)");
    }

    #[gpui_kit::test]
    async fn palette_arrows_move_the_selection_and_escape_closes(cx: &mut TestAppContext) {
        let (window, workspace) = open(cx);
        bind_palette_keys(cx);
        type_in_palette(cx, window, &["cmd-k", "down", "down"], "");
        let selected =
            || move |this: &Workspace, _: &gpui_kit::App| this.palette.as_ref().unwrap().selected;
        assert_eq!(workspace.read_with(cx, selected()), 2);
        press(cx, window, "up");
        assert_eq!(workspace.read_with(cx, selected()), 1);
        press(cx, window, "up");
        press(cx, window, "up");
        let last =
            workspace.read_with(cx, |this, _| this.palette.as_ref().unwrap().items.len() - 1);
        assert_eq!(workspace.read_with(cx, selected()), last, "dá a volta");

        press(cx, window, "escape");
        assert!(!palette_open(cx, &workspace));
        let focused = cx
            .update_window(window.into(), |_, window, cx| {
                workspace.read(cx).focus_handle.is_focused(window)
            })
            .unwrap();
        assert!(focused, "o foco volta para o workspace");
    }

    #[gpui_kit::test]
    async fn palette_creates_a_page_with_the_typed_title(cx: &mut TestAppContext) {
        let (window, workspace) = open(cx);
        bind_palette_keys(cx);
        type_in_palette(cx, window, &["cmd-k"], "Runbook de deploy");
        let last = workspace.read_with(cx, |this, _| {
            let palette = this.palette.as_ref().unwrap();
            assert_eq!(
                palette.items.last(),
                Some(&crate::palette::PaletteItem::CreatePage(
                    "Runbook de deploy".into()
                ))
            );
            palette.items.len() - 1
        });
        update(cx, window, &workspace, |this, window, cx| {
            this.run_palette_item(last, false, window, cx)
        });
        let id = workspace.read_with(cx, |this, _| this.active_page().unwrap());
        assert_eq!(
            workspace.read_with(cx, |this, cx| this.title_input.read(cx).value()),
            "Runbook de deploy"
        );
        assert_eq!(
            saved(cx, &workspace).get(id).unwrap().title,
            "Runbook de deploy"
        );
    }

    #[gpui_kit::test]
    async fn palette_secondary_enter_opens_in_a_new_tab(cx: &mut TestAppContext) {
        let (window, workspace) = open(cx);
        bind_palette_keys(cx);
        type_in_palette(cx, window, &["cmd-k"], "snippets");
        press(cx, window, "secondary-enter");
        let (routes, active) = routes(cx, &workspace);
        assert_eq!((routes.len(), active), (2, 1));
    }

    #[gpui_kit::test]
    async fn palette_runs_commands_and_closes_on_outside_click(cx: &mut TestAppContext) {
        let (window, workspace) = open(cx);
        bind_palette_keys(cx);
        type_in_palette(cx, window, &["cmd-k"], "lixeira");
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.click(("palette-item", 0usize), cx);
        })
        .unwrap();
        assert_eq!(
            workspace.read_with(cx, |this, _| this.route()),
            Some(Route::Trash)
        );
        assert!(!palette_open(cx, &workspace));

        cx.update_window(window.into(), |_, window, cx| {
            window.click("open-palette", cx);
        })
        .unwrap();
        assert!(palette_open(cx, &workspace));
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            let panel = window.find("command-palette").bounds();
            assert!(
                panel.size.height < px(560.),
                "o painel não estica: {panel:?}"
            );
            window.click_at("palette-backdrop", gpui_kit::point(px(20.), px(20.)), cx);
        })
        .unwrap();
        assert!(!palette_open(cx, &workspace), "clicar fora fecha");
    }

    fn stored_text(
        cx: &mut TestAppContext,
        workspace: &Entity<Workspace>,
        id: PageId,
    ) -> Option<String> {
        workspace.read_with(cx, |this, _| {
            this.store
                .load_content(id)
                .unwrap()
                .map(|snapshot| PageDoc::from_snapshot(&snapshot).unwrap().plain_text())
        })
    }

    /// Cada passo numa atualização própria, para os eventos chegarem entre um
    /// e outro: texto, ou uma tecla entre colchetes (`"[enter]"`).
    fn steps(cx: &mut TestAppContext, window: WindowHandle<Root>, steps: &[&str]) {
        for step in steps {
            cx.update_window(window.into(), |_, window, cx| {
                window.render_frame(cx);
                match step.strip_prefix('[').and_then(|key| key.strip_suffix(']')) {
                    Some(key) => window.press(key, cx),
                    None => window.input(step, cx),
                }
            })
            .unwrap();
            cx.run_until_parked();
        }
    }

    #[gpui_kit::test]
    async fn new_workspace_saves_the_welcome_page(cx: &mut TestAppContext) {
        let (_, workspace) = open(cx);
        let home = workspace.read_with(cx, |this, _| this.tree.roots().next().unwrap().id);
        let text = stored_text(cx, &workspace, home).unwrap();
        assert!(text.starts_with("Bem-vindo ao Nebula"), "{text}");
    }

    #[gpui_kit::test]
    async fn writing_a_page_saves_its_content(cx: &mut TestAppContext) {
        let (window, workspace) = open(cx);
        update(cx, window, &workspace, |this, window, cx| {
            this.new_page(None, window, cx)
        });
        steps(
            cx,
            window,
            &["Notas", "[enter]", "primeiro bloco", "[enter]", "- item"],
        );
        let id = workspace.read_with(cx, |this, _| this.active_page().unwrap());
        assert_eq!(
            workspace.read_with(cx, |this, _| this.tree.get(id).unwrap().title.clone()),
            "Notas",
            "Enter no título passa para o conteúdo"
        );
        saved(cx, &workspace);
        assert_eq!(
            stored_text(cx, &workspace, id).as_deref(),
            Some("primeiro bloco\nitem")
        );
    }

    #[gpui_kit::test]
    async fn content_is_loaded_when_the_page_opens(cx: &mut TestAppContext) {
        let tree = PageTree::starter();
        let runbooks = tree.roots().nth(3).unwrap().id;
        let mut store = Store::open_in_memory().unwrap();
        store.save_tree(&tree).unwrap();
        let doc = PageDoc::with_blocks(&[(nebula_model::BlockKind::Heading1, 0, "Deploy")]);
        store
            .save_content(runbooks, &doc.snapshot(), &doc.plain_text())
            .unwrap();

        let (window, workspace) = open_with(cx, store);
        assert!(workspace.read_with(cx, |this, _| !this.editors.contains_key(&runbooks)));
        update(cx, window, &workspace, |this, window, cx| {
            this.open_page(runbooks, window, cx)
        });
        let text = workspace.read_with(cx, |this, cx| {
            this.editors[&runbooks].editor.read(cx).plain_text()
        });
        assert_eq!(text, "Deploy");
    }

    #[gpui_kit::test]
    async fn up_from_the_first_block_returns_to_the_title(cx: &mut TestAppContext) {
        let (window, workspace) = open(cx);
        update(cx, window, &workspace, |this, window, cx| {
            this.new_page(None, window, cx)
        });
        steps(cx, window, &["[enter]", "texto", "[up]", "Título"]);
        let (title, text) = workspace.read_with(cx, |this, cx| {
            let id = this.active_page().unwrap();
            (
                this.tree.get(id).unwrap().title.clone(),
                this.editors[&id].editor.read(cx).plain_text(),
            )
        });
        assert_eq!((title.as_str(), text.as_str()), ("Título", "texto"));
    }

    #[gpui_kit::test]
    async fn palette_finds_text_inside_pages(cx: &mut TestAppContext) {
        let (window, workspace) = open(cx);
        bind_palette_keys(cx);
        // "itálico" só aparece no texto da página Início, não em títulos.
        type_in_palette(cx, window, &["cmd-k"], "italico");
        let items = workspace.read_with(cx, |this, _| this.palette.as_ref().unwrap().items.clone());
        let content = items.iter().find_map(|item| match item {
            crate::palette::PaletteItem::Content { id, snippet } => Some((*id, snippet.clone())),
            _ => None,
        });
        let (id, snippet) = content.expect("achou no conteúdo");
        let home = workspace.read_with(cx, |this, _| this.tree.roots().next().unwrap().id);
        assert_eq!(id, home);
        assert!(snippet.contains("\u{1}itálico\u{2}"), "{snippet:?}");
        press(cx, window, "enter");
        assert_eq!(
            workspace.read_with(cx, |this, _| this.active_page()),
            Some(home)
        );
    }

    #[gpui_kit::test]
    async fn templates_create_a_filled_page(cx: &mut TestAppContext) {
        let (window, workspace) = open(cx);
        update(cx, window, &workspace, |this, window, cx| {
            this.create_from_template(1, false, window, cx)
        });
        let id = workspace.read_with(cx, |this, _| this.active_page().unwrap());
        let (title, icon) = workspace.read_with(cx, |this, _| {
            let page = this.tree.get(id).unwrap();
            (page.title.clone(), page.icon.clone())
        });
        assert!(title.starts_with("ADR"), "{title}");
        assert_eq!(icon.as_deref(), Some("🧭"));
        saved(cx, &workspace);
        let text = stored_text(cx, &workspace, id).unwrap();
        assert!(
            text.contains("Contexto") && text.contains("Consequências"),
            "{text}"
        );
    }

    #[gpui_kit::test]
    async fn recent_pages_lead_the_empty_palette(cx: &mut TestAppContext) {
        let (window, workspace) = open(cx);
        let roots: Vec<PageId> = workspace.read_with(cx, |this, _| {
            this.tree.roots().map(|page| page.id).collect()
        });
        update(cx, window, &workspace, |this, window, cx| {
            this.open_page(roots[3], window, cx);
            this.open_page(roots[2], window, cx);
        });
        let recent = workspace.read_with(cx, |this, _| this.recent.clone());
        assert_eq!(&recent[..3], &[roots[2], roots[3], roots[0]]);
        let first = workspace.read_with(cx, |this, _| {
            crate::palette::search(&this.tree, "", &this.recent)[1].clone()
        });
        assert!(matches!(first, crate::palette::PaletteItem::Page { id, .. } if id == roots[3]));
        // A lista sobrevive ao reabrir o workspace.
        saved(cx, &workspace);
        let stored = workspace.read_with(cx, |this, _| this.store.setting(RECENT_SETTING).unwrap());
        assert!(stored.unwrap().starts_with(&roots[2].to_string()));
    }

    #[gpui_kit::test]
    async fn links_between_pages_show_backlinks_and_open(cx: &mut TestAppContext) {
        let (window, workspace) = open(cx);
        let roots: Vec<PageId> = workspace.read_with(cx, |this, _| {
            this.tree.roots().map(|page| page.id).collect()
        });
        let (source, target) = (roots[1], roots[3]);
        update(cx, window, &workspace, |this, window, cx| {
            this.open_page(source, window, cx);
            this.focus_editor(source, window, cx);
        });
        steps(cx, window, &["veja ", "[", "[", "runbo", "[enter]"]);
        saved(cx, &workspace);
        assert_eq!(
            workspace.read_with(cx, |this, _| this.backlinks(target)),
            [source]
        );

        // "Mencionada em" aparece na página citada.
        update(cx, window, &workspace, |this, window, cx| {
            this.open_page(target, window, cx)
        });
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            assert!(
                window
                    .try_find(SharedString::from(format!("backlink-{source}")))
                    .is_some()
            );
        })
        .unwrap();

        // O editor pede para abrir a página do link.
        let editor = workspace.read_with(cx, |this, _| this.editors[&source].editor.clone());
        cx.update(|cx| editor.update(cx, |_, cx| cx.emit(EditorEvent::OpenPage(source))));
        cx.run_until_parked();
        assert_eq!(
            workspace.read_with(cx, |this, _| this.active_page()),
            Some(source)
        );
    }

    #[gpui_kit::test]
    async fn icon_and_cover(cx: &mut TestAppContext) {
        let (window, workspace) = open(cx);
        let runbooks = workspace.read_with(cx, |this, _| this.tree.roots().nth(3).unwrap().id);
        update(cx, window, &workspace, |this, window, cx| {
            this.open_page(runbooks, window, cx);
            this.icon_picker = true;
        });
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.click(("emoji", 0usize), cx);
        })
        .unwrap();
        let icon = workspace.read_with(cx, |this, _| this.tree.get(runbooks).unwrap().icon.clone());
        assert_eq!(icon.as_deref(), Some(crate::cover::EMOJIS[0]));
        assert!(
            workspace.read_with(cx, |this, _| !this.icon_picker),
            "escolher fecha a grade"
        );

        update(cx, window, &workspace, |this, _, cx| {
            this.set_page_cover(runbooks, Some(crate::cover::Cover::Gradient(0)), cx)
        });
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            assert!(window.find("page-cover").visible());
        })
        .unwrap();
        let cover =
            workspace.read_with(cx, |this, _| this.tree.get(runbooks).unwrap().cover.clone());
        assert_eq!(cover.as_deref(), Some("gradient:0"));
        let stored = saved(cx, &workspace);
        assert_eq!(
            stored.get(runbooks).unwrap().cover.as_deref(),
            Some("gradient:0")
        );
    }

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("nebula-ui-{name}-{}", PageId::new()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[gpui_kit::test]
    async fn exports_the_page_tree_as_markdown(cx: &mut TestAppContext) {
        let (window, workspace) = open(cx);
        let guide = workspace.read_with(cx, |this, _| this.tree.roots().nth(1).unwrap().id);
        update(cx, window, &workspace, |this, window, cx| {
            this.open_page(guide, window, cx);
            this.focus_editor(guide, window, cx);
        });
        steps(cx, window, &["Visão geral do **sistema**"]);
        let dir = temp_dir("export");
        let exported = update(cx, window, &workspace, |this, _, cx| {
            this.export_page_to(guide, nebula_io::Format::Markdown, &dir, cx)
        })
        .unwrap();
        assert_eq!(exported.pages, 4, "o guia e as 3 páginas abaixo dele");
        let text = std::fs::read_to_string(&exported.entry).unwrap();
        assert!(text.starts_with("# 🏗️ Guia de Arquitetura\n"), "{text}");
        assert!(
            text.contains("Visão geral do **sistema**"),
            "texto ainda não salvo também vai: {text}"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[gpui_kit::test]
    async fn copies_the_page_as_markdown(cx: &mut TestAppContext) {
        let (window, workspace) = open(cx);
        let home = workspace.read_with(cx, |this, _| this.tree.roots().next().unwrap().id);
        update(cx, window, &workspace, |this, _, cx| {
            this.copy_page_markdown(home, cx)
        });
        let copied = cx.update(|cx| {
            cx.read_from_clipboard()
                .and_then(|item| item.text())
                .unwrap()
        });
        assert!(copied.starts_with("# 🏠 Início\n\nBem-vindo"), "{copied}");
        assert!(workspace.read_with(cx, |this, _| this.notice.is_some()));
    }

    #[gpui_kit::test]
    async fn imports_a_notion_style_folder(cx: &mut TestAppContext) {
        let (window, workspace) = open(cx);
        let dir = temp_dir("import");
        let root = dir.join("Wiki");
        let id = "1a2b3c4d5e6f7a8b9c0d1e2f3a4b5c6d";
        std::fs::create_dir_all(root.join(format!("Onboarding {id}"))).unwrap();
        std::fs::write(
            root.join(format!("Onboarding {id}.md")),
            "# Onboarding\n\n- [ ] ler o guia\n",
        )
        .unwrap();
        std::fs::write(
            root.join(format!("Onboarding {id}/Ferramentas {id}.md")),
            "# Ferramentas\n\n```bash\nbrew install git\n```\n",
        )
        .unwrap();
        std::fs::write(root.join("Tarefas.csv"), "a").unwrap();

        update(cx, window, &workspace, |this, window, cx| {
            this.import_paths(vec![root.clone()], window, cx)
        });
        let (wiki, onboarding, tools) = workspace.read_with(cx, |this, _| {
            let find = |title: &str| {
                this.tree
                    .all()
                    .iter()
                    .find(|page| page.title == title)
                    .map(|page| page.id)
            };
            (
                find("Wiki").unwrap(),
                find("Onboarding").unwrap(),
                find("Ferramentas").unwrap(),
            )
        });
        workspace.read_with(cx, |this, _| {
            assert_eq!(this.tree.get(onboarding).unwrap().parent, Some(wiki));
            assert_eq!(this.tree.get(tools).unwrap().parent, Some(onboarding));
            assert_eq!(
                this.active_page(),
                Some(wiki),
                "abre a primeira página importada"
            );
            let notice = this.notice.clone().unwrap();
            assert_eq!(
                notice.as_ref(),
                "Importadas 4 páginas",
                "a tabela virou página"
            );
            let table = this.tree.all().iter().find(|page| page.title == "Tarefas");
            assert!(table.is_some_and(|page| page.parent == Some(wiki)));
        });
        assert_eq!(
            stored_text(cx, &workspace, tools).as_deref(),
            Some("brew install git")
        );
        // Abrir carrega o conteúdo importado no editor.
        update(cx, window, &workspace, |this, window, cx| {
            this.open_page(onboarding, window, cx)
        });
        let text = workspace.read_with(cx, |this, cx| {
            this.editors[&onboarding].editor.read(cx).plain_text()
        });
        assert_eq!(text, "ler o guia");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[gpui_kit::test]
    async fn exported_markdown_imports_back(cx: &mut TestAppContext) {
        let (window, workspace) = open(cx);
        let home = workspace.read_with(cx, |this, _| this.tree.roots().next().unwrap().id);
        let dir = temp_dir("roundtrip");
        let exported = update(cx, window, &workspace, |this, _, cx| {
            this.export_page_to(home, nebula_io::Format::Markdown, &dir, cx)
        })
        .unwrap();
        let before = workspace.read_with(cx, |this, cx| this.page_blocks(home, cx).len());
        update(cx, window, &workspace, |this, window, cx| {
            this.import_paths(vec![exported.entry.clone()], window, cx)
        });
        let imported = workspace.read_with(cx, |this, _| this.active_page().unwrap());
        assert_ne!(imported, home);
        let (title, icon) = workspace.read_with(cx, |this, _| {
            let page = this.tree.get(imported).unwrap();
            (page.title.clone(), page.icon.clone())
        });
        assert_eq!(
            (title.as_str(), icon.as_deref()),
            ("Início", Some("🏠")),
            "o ícone volta separado"
        );
        let after = workspace.read_with(cx, |this, cx| this.page_blocks(imported, cx).len());
        assert_eq!(after, before);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[gpui_kit::test]
    async fn settings_apply_to_open_pages_and_persist(cx: &mut TestAppContext) {
        let (window, workspace) = open(cx);
        let home = workspace.read_with(cx, |this, _| this.tree.roots().next().unwrap().id);
        let height = |cx: &mut TestAppContext| {
            cx.update_window(window.into(), |_, window, cx| {
                window.render_frame(cx);
                window.find(("block", 1usize)).bounds().size.height
            })
            .unwrap()
        };
        let before = height(cx);
        update(cx, window, &workspace, |this, window, cx| {
            this.navigate(Route::Settings, window, cx)
        });
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.click("size-18", cx);
            window.click("width-Larga", cx);
        })
        .unwrap();
        let settings = workspace.read_with(cx, |this, _| this.settings);
        assert_eq!(settings.text_size, 18);
        assert_eq!(settings.width, crate::settings::PageWidth::Wide);
        update(cx, window, &workspace, |this, window, cx| {
            this.open_page(home, window, cx)
        });
        let after = height(cx);
        assert!(
            after > before,
            "o título cresce com o texto: {before:?} → {after:?}"
        );
        let stored = workspace.read_with(cx, |this, _| {
            this.store
                .setting(crate::settings::SETTINGS_KEY)
                .unwrap()
                .unwrap()
        });
        assert!(
            stored.contains("text_size=18") && stored.contains("width=wide"),
            "{stored}"
        );
    }

    #[gpui_kit::test]
    async fn cleaning_assets_keeps_what_pages_use(cx: &mut TestAppContext) {
        let (window, workspace) = open(cx);
        let (assets, roots) = workspace.read_with(cx, |this, _| {
            (
                this.assets.clone(),
                this.tree.roots().map(|page| page.id).collect::<Vec<_>>(),
            )
        });
        let used = assets.import_bytes(b"usada", "usada.png").unwrap();
        let in_trash = assets.import_bytes(b"na lixeira", "lixeira.png").unwrap();
        let cover = assets.import_bytes(b"capa", "capa.png").unwrap();
        let orphan = assets.import_bytes(b"orfa", "orfa.pdf").unwrap();
        let info = |asset: &nebula_storage::Asset| nebula_model::AssetInfo {
            id: asset.id.clone(),
            name: asset.name.clone(),
            size: asset.size,
            dimensions: None,
        };
        let (a, b) = (roots[3], roots[4]);
        update(cx, window, &workspace, |this, window, cx| {
            this.open_page(a, window, cx);
            this.open_page(b, window, cx);
            this.editors[&a].editor.update(cx, |editor, cx| {
                editor
                    .doc_mut()
                    .insert_asset(0, nebula_model::BlockKind::Image, &info(&used))
                    .unwrap();
                cx.notify();
            });
            this.editors[&b].editor.update(cx, |editor, cx| {
                editor
                    .doc_mut()
                    .insert_asset(0, nebula_model::BlockKind::File, &info(&in_trash))
                    .unwrap();
                cx.notify();
            });
            this.tree
                .set_cover(roots[0], Some(format!("asset:{}", cover.id)))
                .ok();
            this.trash_page(b, window, cx);
            this.clean_unused_assets(cx);
        });
        let left = assets.list();
        assert!(left.contains(&used.id) && left.contains(&in_trash.id) && left.contains(&cover.id));
        assert!(!left.contains(&orphan.id), "{left:?}");
        let notice = workspace.read_with(cx, |this, _| this.notice.clone().unwrap());
        assert!(notice.starts_with("1 arquivo"), "{notice}");
    }
}
