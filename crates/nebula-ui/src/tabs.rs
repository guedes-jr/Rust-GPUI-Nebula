//! Abas da área de conteúdo, cada uma com o próprio histórico de navegação.
//!
//! Só estado, sem GPUI: o [`Workspace`](crate::Workspace) desenha e chama estas
//! operações.

use nebula_model::{PageId, PageTree, Uuid};

/// O que uma aba mostra.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Route {
    Page(PageId),
    Trash,
    Settings,
    /// Um guia de [`crate::docs`], pelo slug.
    Docs(&'static str),
}

impl Route {
    /// A rota existe e está visível em `tree`.
    pub(crate) fn is_valid(self, tree: &PageTree) -> bool {
        match self {
            Route::Trash | Route::Settings | Route::Docs(_) => true,
            Route::Page(id) => tree.get(id).is_some() && !tree.is_hidden(id),
        }
    }

    fn encode(self) -> String {
        match self {
            Route::Page(id) => format!("page:{id}"),
            Route::Trash => "trash".into(),
            Route::Settings => "settings".into(),
            Route::Docs(slug) => format!("docs:{slug}"),
        }
    }

    fn decode(text: &str) -> Option<Self> {
        match text {
            "trash" => Some(Route::Trash),
            "settings" => Some(Route::Settings),
            _ => {
                if let Some(slug) = text.strip_prefix("docs:") {
                    return crate::docs::find(slug).map(|doc| Route::Docs(doc.slug));
                }
                let id = text.strip_prefix("page:")?;
                Uuid::parse_str(id)
                    .ok()
                    .map(|uuid| Route::Page(PageId(uuid)))
            }
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Tab {
    /// `None` só quando não há nenhuma página para mostrar.
    pub(crate) route: Option<Route>,
    pub(crate) back: Vec<Route>,
    pub(crate) forward: Vec<Route>,
}

impl Tab {
    fn new(route: Option<Route>) -> Self {
        Self {
            route,
            ..Self::default()
        }
    }
}

/// As abas abertas. Sempre há pelo menos uma.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Tabs {
    tabs: Vec<Tab>,
    active: usize,
}

impl Tabs {
    pub(crate) fn new(route: Option<Route>) -> Self {
        Self {
            tabs: vec![Tab::new(route)],
            active: 0,
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.tabs.len()
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = &Tab> {
        self.tabs.iter()
    }

    pub(crate) fn active_index(&self) -> usize {
        self.active
    }

    pub(crate) fn active(&self) -> &Tab {
        &self.tabs[self.active]
    }

    fn active_mut(&mut self) -> &mut Tab {
        &mut self.tabs[self.active]
    }

    pub(crate) fn route(&self) -> Option<Route> {
        self.active().route
    }

    /// Mostra `route` na aba ativa, guardando a anterior no histórico.
    /// Devolve `false` se já era a rota atual.
    pub(crate) fn navigate(&mut self, route: Route) -> bool {
        let tab = self.active_mut();
        if tab.route == Some(route) {
            return false;
        }
        if let Some(current) = tab.route.replace(route) {
            tab.back.push(current);
        }
        tab.forward.clear();
        true
    }

    /// Volta para a última rota válida do histórico da aba ativa.
    pub(crate) fn go_back(&mut self, tree: &PageTree) -> bool {
        let tab = self.active_mut();
        while let Some(route) = tab.back.pop() {
            if route.is_valid(tree) {
                if let Some(current) = tab.route.replace(route) {
                    tab.forward.push(current);
                }
                return true;
            }
        }
        false
    }

    pub(crate) fn go_forward(&mut self, tree: &PageTree) -> bool {
        let tab = self.active_mut();
        while let Some(route) = tab.forward.pop() {
            if route.is_valid(tree) {
                if let Some(current) = tab.route.replace(route) {
                    tab.back.push(current);
                }
                return true;
            }
        }
        false
    }

    /// Abre uma aba logo depois da ativa e a ativa.
    pub(crate) fn open(&mut self, route: Option<Route>) {
        self.active += 1;
        self.tabs.insert(self.active, Tab::new(route));
    }

    /// Fecha a aba `index`. A última aba não fecha. Ao fechar a ativa, ativa a
    /// da direita (ou a da esquerda, se era a última).
    pub(crate) fn close(&mut self, index: usize) -> bool {
        if self.tabs.len() <= 1 || index >= self.tabs.len() {
            return false;
        }
        self.tabs.remove(index);
        if index < self.active || self.active == self.tabs.len() {
            self.active -= 1;
        }
        true
    }

    pub(crate) fn activate(&mut self, index: usize) -> bool {
        if index >= self.tabs.len() || index == self.active {
            return false;
        }
        self.active = index;
        true
    }

    /// Ativa a aba `delta` posições adiante, dando a volta nas pontas.
    pub(crate) fn activate_relative(&mut self, delta: isize) -> bool {
        let len = self.tabs.len() as isize;
        let index = (self.active as isize + delta).rem_euclid(len) as usize;
        self.activate(index)
    }

    /// Move a aba `from` para a posição `to`, mantendo a mesma aba ativa.
    pub(crate) fn move_tab(&mut self, from: usize, to: usize) -> bool {
        let len = self.tabs.len();
        if from >= len || to >= len || from == to {
            return false;
        }
        let active = self.active;
        let tab = self.tabs.remove(from);
        self.tabs.insert(to, tab);
        self.active = if active == from {
            to
        } else if from < active && active <= to {
            active - 1
        } else if to <= active && active < from {
            active + 1
        } else {
            active
        };
        true
    }

    /// Depois de uma mudança na árvore: tira dos históricos as rotas que não
    /// existem mais e troca a rota das abas que ficaram inválidas pela última
    /// válida do histórico (ou `fallback`). Devolve `true` se a aba ativa mudou.
    pub(crate) fn repair(&mut self, tree: &PageTree, fallback: Option<Route>) -> bool {
        let before = self.route();
        for tab in &mut self.tabs {
            tab.back.retain(|route| route.is_valid(tree));
            tab.forward.retain(|route| route.is_valid(tree));
            if tab.route.is_some_and(|route| !route.is_valid(tree)) || tab.route.is_none() {
                tab.route = tab.back.pop().or(fallback);
            }
        }
        self.route() != before
    }

    /// Uma linha por aba e, na primeira, o índice da ativa: `1\npage:…\ntrash`.
    /// O histórico não é guardado.
    pub(crate) fn encode(&self) -> String {
        let mut lines = vec![self.active.to_string()];
        lines.extend(
            self.tabs
                .iter()
                .map(|tab| tab.route.map(Route::encode).unwrap_or_default()),
        );
        lines.join("\n")
    }

    /// Lê o que [`Tabs::encode`] gravou, descartando abas de páginas que não
    /// existem mais. `None` se não sobrar nenhuma.
    pub(crate) fn decode(text: &str, tree: &PageTree) -> Option<Self> {
        let mut lines = text.lines();
        let mut active: usize = lines.next()?.parse().ok()?;
        let mut tabs = Vec::new();
        for (index, line) in lines.enumerate() {
            match Route::decode(line).filter(|route| route.is_valid(tree)) {
                Some(route) => tabs.push(Tab::new(Some(route))),
                None if index < active => active -= 1,
                None => {}
            }
        }
        if tabs.is_empty() {
            return None;
        }
        Some(Self {
            active: active.min(tabs.len() - 1),
            tabs,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pages(tree: &PageTree) -> Vec<Route> {
        tree.roots().map(|page| Route::Page(page.id)).collect()
    }

    fn routes(tabs: &Tabs) -> Vec<Option<Route>> {
        tabs.iter().map(|tab| tab.route).collect()
    }

    #[test]
    fn navigation_is_per_tab() {
        let tree = PageTree::starter();
        let p = pages(&tree);
        let mut tabs = Tabs::new(Some(p[0]));
        assert!(tabs.navigate(p[1]));
        assert!(!tabs.navigate(p[1]));
        tabs.open(Some(p[2]));
        assert!(!tabs.go_back(&tree), "a aba nova não tem histórico");
        tabs.activate(0);
        assert!(tabs.go_back(&tree));
        assert_eq!(tabs.route(), Some(p[0]));
        assert!(tabs.go_forward(&tree));
        assert_eq!(tabs.route(), Some(p[1]));
    }

    #[test]
    fn open_inserts_after_the_active_tab() {
        let tree = PageTree::starter();
        let p = pages(&tree);
        let mut tabs = Tabs::new(Some(p[0]));
        tabs.open(Some(p[1]));
        tabs.activate(0);
        tabs.open(Some(p[2]));
        assert_eq!(routes(&tabs), [Some(p[0]), Some(p[2]), Some(p[1])]);
        assert_eq!(tabs.active_index(), 1);
    }

    #[test]
    fn closing_picks_a_neighbor_and_keeps_the_last_tab() {
        let tree = PageTree::starter();
        let p = pages(&tree);
        let mut tabs = Tabs::new(Some(p[0]));
        tabs.open(Some(p[1]));
        tabs.open(Some(p[2]));
        tabs.activate(1);
        assert!(tabs.close(1));
        assert_eq!(tabs.route(), Some(p[2]), "ativa a da direita");
        assert!(tabs.close(1));
        assert_eq!(tabs.route(), Some(p[0]), "sem direita, ativa a da esquerda");
        assert!(!tabs.close(0), "a última aba fica");

        tabs.open(Some(p[1]));
        assert!(tabs.close(0));
        assert_eq!((tabs.active_index(), tabs.route()), (0, Some(p[1])));
    }

    #[test]
    fn relative_activation_wraps() {
        let mut tabs = Tabs::new(Some(Route::Trash));
        tabs.open(Some(Route::Trash));
        tabs.open(Some(Route::Trash));
        assert!(tabs.activate_relative(1));
        assert_eq!(tabs.active_index(), 0);
        assert!(tabs.activate_relative(-1));
        assert_eq!(tabs.active_index(), 2);
    }

    #[test]
    fn moving_keeps_the_active_tab() {
        let tree = PageTree::starter();
        let p = pages(&tree);
        let mut tabs = Tabs::new(Some(p[0]));
        tabs.open(Some(p[1]));
        tabs.open(Some(p[2]));
        tabs.activate(1);
        assert!(tabs.move_tab(0, 2));
        assert_eq!(routes(&tabs), [Some(p[1]), Some(p[2]), Some(p[0])]);
        assert_eq!(tabs.route(), Some(p[1]));
        assert!(tabs.move_tab(0, 1));
        assert_eq!(tabs.route(), Some(p[1]));
        assert_eq!(tabs.active_index(), 1);
        assert!(tabs.move_tab(2, 0));
        assert_eq!(tabs.active_index(), 2);
        assert!(!tabs.move_tab(0, 9));
    }

    #[test]
    fn repair_drops_missing_pages() {
        let mut tree = PageTree::starter();
        let p = pages(&tree);
        let mut tabs = Tabs::new(Some(p[0]));
        tabs.navigate(p[1]);
        tabs.navigate(p[2]);
        tabs.open(Some(p[2]));

        let Route::Page(gone) = p[2] else {
            unreachable!()
        };
        tree.trash(gone).unwrap();
        assert!(tabs.repair(&tree, Some(p[0])));
        assert_eq!(routes(&tabs), [Some(p[1]), Some(p[0])]);
        assert_eq!(tabs.active().back, Vec::<Route>::new());
    }

    #[test]
    fn session_round_trips_and_skips_missing_pages() {
        let mut tree = PageTree::starter();
        let p = pages(&tree);
        let mut tabs = Tabs::new(Some(p[0]));
        tabs.open(Some(Route::Trash));
        tabs.open(Some(p[3]));
        tabs.navigate(p[4]);
        let encoded = tabs.encode();

        let decoded = Tabs::decode(&encoded, &tree).unwrap();
        assert_eq!(routes(&decoded), routes(&tabs));
        assert_eq!(decoded.active_index(), 2);

        let Route::Page(gone) = p[0] else {
            unreachable!()
        };
        tree.delete(gone).unwrap();
        let decoded = Tabs::decode(&encoded, &tree).unwrap();
        assert_eq!(routes(&decoded), [Some(Route::Trash), Some(p[4])]);
        assert_eq!(decoded.route(), Some(p[4]));

        assert_eq!(Tabs::decode("", &tree), None);
        assert_eq!(Tabs::decode("0\npage:lixo", &tree), None);
    }
}
