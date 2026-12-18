use std::{collections::HashSet, time::Duration};

use gpui_kit::{
    Context, Entity, FocusHandle, Focusable, IntoElement, ParentElement, Render, SharedString,
    Styled, Subscription, Task, Window, actions,
    component::{
        Disableable, Icon, IconName, Sizable, TitleBar,
        button::{Button, ButtonVariants},
        h_flex,
        input::{InputEvent, InputState},
        v_flex,
    },
    div,
    prelude::*,
};
use nebula_model::{PageId, PageTree, Placement};
use nebula_storage::Store;
use nebula_theme::{color, palette::*};

use crate::WORKSPACE_CONTEXT;

actions!(
    workspace,
    [ToggleSidebar, NewPage, GoBack, GoForward, OpenTrash]
);

/// Espera depois da última mudança antes de gravar.
const AUTOSAVE_DELAY: Duration = Duration::from_millis(400);

/// O que a área de conteúdo mostra.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Route {
    Page(PageId),
    Trash,
}

/// A view raiz da janela.
pub struct Workspace {
    focus_handle: FocusHandle,
    pub(crate) tree: PageTree,
    store: Store,
    pub(crate) route: Option<Route>,
    back: Vec<Route>,
    forward: Vec<Route>,
    pub(crate) expanded: HashSet<PageId>,
    sidebar_open: bool,
    pub(crate) title_input: Entity<InputState>,
    save_task: Option<Task<()>>,
    pub(crate) save_error: Option<SharedString>,
    _subscriptions: Vec<Subscription>,
}

impl Workspace {
    /// Abre o workspace guardado em `store`. Num arquivo novo, cria as páginas
    /// iniciais.
    pub fn new(mut store: Store, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus_handle = cx.focus_handle();
        focus_handle.focus(window, cx);

        let mut save_error = None;
        let tree = match store.load_tree() {
            Ok(tree) if store.is_new() && tree.is_empty() => {
                let tree = PageTree::starter();
                if let Err(error) = store.save_tree(&tree) {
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
            route: None,
            back: Vec::new(),
            forward: Vec::new(),
            expanded: HashSet::new(),
            sidebar_open: true,
            title_input,
            save_task: None,
            save_error,
            _subscriptions: subscriptions,
        };
        let first = this.first_page();
        this.set_route(first.map(Route::Page), window, cx);
        this
    }

    pub(crate) fn active_page(&self) -> Option<PageId> {
        match self.route {
            Some(Route::Page(id)) => Some(id),
            _ => None,
        }
    }

    fn first_page(&self) -> Option<PageId> {
        self.tree.roots().next().map(|page| page.id)
    }

    fn route_is_valid(&self, route: Route) -> bool {
        match route {
            Route::Trash => true,
            Route::Page(id) => self.tree.get(id).is_some() && !self.tree.is_hidden(id),
        }
    }

    // Navegação

    /// Mostra `route`, guardando a atual no histórico.
    pub(crate) fn navigate(&mut self, route: Route, window: &mut Window, cx: &mut Context<Self>) {
        if self.route == Some(route) || !self.route_is_valid(route) {
            return;
        }
        if let Some(current) = self.route {
            self.back.push(current);
        }
        self.forward.clear();
        self.set_route(Some(route), window, cx);
    }

    pub(crate) fn open_page(&mut self, id: PageId, window: &mut Window, cx: &mut Context<Self>) {
        self.navigate(Route::Page(id), window, cx);
    }

    fn set_route(&mut self, route: Option<Route>, window: &mut Window, cx: &mut Context<Self>) {
        self.route = route;
        if let Some(Route::Page(id)) = route {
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
        cx.notify();
    }

    fn go_back(&mut self, _: &GoBack, window: &mut Window, cx: &mut Context<Self>) {
        while let Some(route) = self.back.pop() {
            if self.route_is_valid(route) {
                if let Some(current) = self.route {
                    self.forward.push(current);
                }
                self.set_route(Some(route), window, cx);
                return;
            }
        }
    }

    fn go_forward(&mut self, _: &GoForward, window: &mut Window, cx: &mut Context<Self>) {
        while let Some(route) = self.forward.pop() {
            if self.route_is_valid(route) {
                if let Some(current) = self.route {
                    self.back.push(current);
                }
                self.set_route(Some(route), window, cx);
                return;
            }
        }
    }

    fn open_trash(&mut self, _: &OpenTrash, window: &mut Window, cx: &mut Context<Self>) {
        self.navigate(Route::Trash, window, cx);
    }

    /// Sai de uma página que deixou de existir ou foi para a lixeira.
    fn leave_invalid_route(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.route.is_some_and(|route| !self.route_is_valid(route)) {
            let fallback = self
                .back
                .iter()
                .rev()
                .copied()
                .find(|route| self.route_is_valid(*route))
                .or_else(|| self.first_page().map(Route::Page));
            self.set_route(fallback, window, cx);
        }
    }

    pub(crate) fn toggle_expanded(&mut self, id: PageId, cx: &mut Context<Self>) {
        if !self.expanded.remove(&id) {
            self.expanded.insert(id);
        }
        cx.notify();
    }

    fn toggle_sidebar(&mut self, _: &ToggleSidebar, _: &mut Window, cx: &mut Context<Self>) {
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
            InputEvent::PressEnter { .. } => self.focus_handle.focus(window, cx),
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
            self.leave_invalid_route(window, cx);
        }
    }

    pub(crate) fn restore_page(&mut self, id: PageId, cx: &mut Context<Self>) {
        if self.tree.restore(id).is_ok() {
            self.changed(cx);
        }
    }

    pub(crate) fn delete_page(&mut self, id: PageId, cx: &mut Context<Self>) {
        if let Ok(removed) = self.tree.delete(id) {
            for id in &removed {
                self.expanded.remove(id);
            }
            let keep = |route: &Route| match route {
                Route::Page(id) => !removed.contains(id),
                Route::Trash => true,
            };
            self.back.retain(keep);
            self.forward.retain(keep);
            self.changed(cx);
        }
    }

    pub(crate) fn empty_trash(&mut self, cx: &mut Context<Self>) {
        let trashed: Vec<PageId> = self.tree.trashed().iter().map(|page| page.id).collect();
        for id in trashed {
            self.delete_page(id, cx);
        }
    }

    // Persistência

    /// Marca a árvore como alterada: redesenha e agenda o autosave.
    fn changed(&mut self, cx: &mut Context<Self>) {
        self.save_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(AUTOSAVE_DELAY).await;
            this.update(cx, |this, cx| this.flush(cx)).ok();
        }));
        cx.notify();
    }

    /// Grava agora, se houver algo pendente.
    fn flush(&mut self, cx: &mut Context<Self>) {
        if self.save_task.take().is_none() {
            return;
        }
        let error = self
            .store
            .save_tree(&self.tree)
            .err()
            .map(|error| SharedString::from(format!("Não foi possível salvar: {error:#}")));
        if error.is_some() || self.save_error.is_some() {
            self.save_error = error;
            cx.notify();
        }
    }

    // Render

    fn render_title_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let path = match self.route {
            Some(Route::Page(id)) => self.tree.path(id),
            _ => Vec::new(),
        };
        let last = path.len().saturating_sub(1);

        let breadcrumb = h_flex()
            .gap_1()
            .min_w_0()
            .text_sm()
            .when(self.route == Some(Route::Trash), |this| {
                this.child(
                    div()
                        .px_1p5()
                        .text_color(color(TEXT_PRIMARY))
                        .child("Lixeira"),
                )
            })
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
                        !self.back.is_empty(),
                    )
                    .on_click(cx.listener(|this, _, window, cx| this.go_back(&GoBack, window, cx))),
                )
                .child(
                    nav_button(
                        "go-forward",
                        IconName::ArrowRight,
                        "Avançar",
                        !self.forward.is_empty(),
                    )
                    .on_click(
                        cx.listener(|this, _, window, cx| this.go_forward(&GoForward, window, cx)),
                    ),
                )
                .child(div().w_1())
                .child(breadcrumb)
                .child(div().flex_1())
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
        v_flex()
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
            .child(self.render_title_bar(cx))
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .when(self.sidebar_open, |this| {
                        this.child(self.render_sidebar(cx))
                    })
                    .child(match self.route {
                        Some(Route::Trash) => self.render_trash(cx).into_any_element(),
                        Some(Route::Page(id)) => {
                            self.render_page(id, window, cx).into_any_element()
                        }
                        None => self.render_no_pages(cx).into_any_element(),
                    }),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{TestAppContext, WindowHandle, base::Root, px, size, test::TestWindowExt as _};

    fn open(cx: &mut TestAppContext) -> (WindowHandle<Root>, Entity<Workspace>) {
        cx.update(gpui_kit::init);
        let store = Store::open_in_memory().unwrap();
        let mut workspace = None;
        let window = cx.open_window(size(px(1100.), px(760.)), |window, cx| {
            let view = cx.new(|cx| Workspace::new(store, window, cx));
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
        let (tree, route) = workspace.read_with(cx, |this, _| (this.tree.clone(), this.route));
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
            assert_eq!(this.route, Some(Route::Page(home)));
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
            this.empty_trash(cx);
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
            assert_eq!(this.route, Some(Route::Page(roots[1])));
            this.go_back(&GoBack, window, cx);
            assert_eq!(this.route, Some(Route::Page(roots[0])));
            this.go_forward(&GoForward, window, cx);
            assert_eq!(this.route, Some(Route::Page(roots[1])));
            // Abrir outra página descarta o "avançar".
            this.open_page(roots[3], window, cx);
            assert!(this.forward.is_empty());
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
        let route = workspace.read_with(cx, |this, _| this.route);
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
}
