use std::{
    collections::HashSet,
    fmt,
    time::{SystemTime, UNIX_EPOCH},
};

pub use uuid::Uuid;

/// Identificador de página: UUID v7 (ordenável por tempo de criação), gerado no
/// cliente, para que dispositivos diferentes criem páginas sem conflito quando o
/// sync existir.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PageId(pub Uuid);

impl PageId {
    pub fn new() -> Self {
        Self(Uuid::now_v7())
    }

    pub fn from_bytes(bytes: [u8; 16]) -> Self {
        Self(Uuid::from_bytes(bytes))
    }

    pub fn as_bytes(&self) -> &[u8; 16] {
        self.0.as_bytes()
    }
}

impl Default for PageId {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Display for PageId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// Prefixo dos links para outras páginas do workspace.
pub const PAGE_LINK_PREFIX: &str = "nebula://page/";

/// O endereço de um link para a página `id`.
pub fn page_link(id: PageId) -> String {
    format!("{PAGE_LINK_PREFIX}{id}")
}

/// A página de um link `nebula://page/…`.
pub fn parse_page_link(url: &str) -> Option<PageId> {
    let id = url.strip_prefix(PAGE_LINK_PREFIX)?;
    Uuid::parse_str(id).ok().map(PageId)
}

/// Milissegundos desde a época Unix.
pub fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as i64)
}

/// Metadados de uma página, sem o conteúdo.
#[derive(Clone, Debug, PartialEq)]
pub struct PageMeta {
    pub id: PageId,
    pub title: String,
    /// Emoji opcional mostrado antes do título.
    pub icon: Option<String>,
    pub parent: Option<PageId>,
    pub favorite: bool,
    /// Na lixeira. As descendentes de uma página na lixeira também ficam ocultas.
    pub trashed: bool,
    /// Capa no topo da página: `gradient:<n>`, `asset:<id>` ou
    /// `unsplash:<foto>`, com a posição vertical no fim (`#y=30`).
    pub cover: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

/// Separa a posição vertical (`#y=30`, em %) do fim de uma capa. Sem ela, a
/// imagem fica centralizada.
pub fn split_cover_position(cover: &str) -> (&str, f32) {
    cover
        .rsplit_once("#y=")
        .and_then(|(cover, y)| Some((cover, y.parse::<u8>().ok()?.min(100) as f32 / 100.)))
        .unwrap_or((cover, 0.5))
}

impl PageMeta {
    /// O arquivo da biblioteca que a capa usa, se ela for uma imagem enviada.
    pub fn cover_asset(&self) -> Option<&str> {
        let (cover, _) = split_cover_position(self.cover.as_deref()?);
        cover.strip_prefix("asset:")
    }

    pub fn new(title: impl Into<String>) -> Self {
        Self::with_id(PageId::new(), title)
    }

    pub fn with_id(id: PageId, title: impl Into<String>) -> Self {
        let now = now_millis();
        Self {
            id,
            title: title.into(),
            icon: None,
            parent: None,
            favorite: false,
            trashed: false,
            cover: None,
            created_at: now,
            updated_at: now,
        }
    }

    pub fn icon(mut self, icon: impl Into<String>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    pub fn parent(mut self, parent: PageId) -> Self {
        self.parent = Some(parent);
        self
    }

    pub fn favorite(mut self) -> Self {
        self.favorite = true;
        self
    }

    /// Título para exibição: páginas sem título aparecem como "Sem título".
    pub fn display_title(&self) -> &str {
        if self.title.trim().is_empty() {
            "Sem título"
        } else {
            &self.title
        }
    }

    fn touch(&mut self) {
        self.updated_at = now_millis();
    }
}

/// Erros das operações da árvore.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TreeError {
    NotFound(PageId),
    /// Mover a página para dentro dela mesma ou de uma descendente.
    WouldCycle,
}

impl fmt::Display for TreeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound(id) => write!(f, "página {id} não existe"),
            Self::WouldCycle => f.write_str("uma página não pode ficar dentro dela mesma"),
        }
    }
}

impl std::error::Error for TreeError {}

/// Para onde mover uma página.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Placement {
    /// Antes de `PageId`, com o mesmo pai.
    Before(PageId),
    /// Depois de `PageId`, com o mesmo pai.
    After(PageId),
    /// Última filha de `PageId`, ou última raiz com `None`.
    Inside(Option<PageId>),
}

/// Árvore de páginas de um workspace. A ordem do vetor é a ordem de exibição
/// entre irmãs.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PageTree {
    pages: Vec<PageMeta>,
}

impl PageTree {
    pub fn new(pages: Vec<PageMeta>) -> Self {
        Self { pages }
    }

    /// Todas as páginas, inclusive as da lixeira, na ordem de exibição.
    pub fn all(&self) -> &[PageMeta] {
        &self.pages
    }

    pub fn get(&self, id: PageId) -> Option<&PageMeta> {
        self.pages.iter().find(|page| page.id == id)
    }

    fn get_mut(&mut self, id: PageId) -> Result<&mut PageMeta, TreeError> {
        self.pages
            .iter_mut()
            .find(|page| page.id == id)
            .ok_or(TreeError::NotFound(id))
    }

    fn index_of(&self, id: PageId) -> Result<usize, TreeError> {
        self.pages
            .iter()
            .position(|page| page.id == id)
            .ok_or(TreeError::NotFound(id))
    }

    pub fn is_empty(&self) -> bool {
        self.pages.is_empty()
    }

    /// A página ou alguma ancestral está na lixeira.
    pub fn is_hidden(&self, id: PageId) -> bool {
        self.path(id).iter().any(|page| page.trashed)
    }

    /// Páginas visíveis no nível raiz.
    pub fn roots(&self) -> impl Iterator<Item = &PageMeta> {
        self.children_of(None)
    }

    /// Filhas diretas visíveis de `parent` (ou raízes, com `None`).
    pub fn children_of(&self, parent: Option<PageId>) -> impl Iterator<Item = &PageMeta> {
        self.pages
            .iter()
            .filter(move |page| page.parent == parent && !page.trashed)
    }

    pub fn has_children(&self, id: PageId) -> bool {
        self.children_of(Some(id)).next().is_some()
    }

    /// Favoritas que não estão na lixeira.
    pub fn favorites(&self) -> impl Iterator<Item = &PageMeta> {
        self.pages
            .iter()
            .filter(|page| page.favorite && !self.is_hidden(page.id))
    }

    /// Páginas enviadas para a lixeira, das mais recentes para as mais antigas.
    /// Descendentes de uma página na lixeira não aparecem: vão e voltam com ela.
    pub fn trashed(&self) -> Vec<&PageMeta> {
        let mut trashed: Vec<_> = self.pages.iter().filter(|page| page.trashed).collect();
        trashed.sort_by_key(|page| std::cmp::Reverse(page.updated_at));
        trashed
    }

    /// Caminho da raiz até `id`, inclusive. Vazio se a página não existe.
    /// Para em ciclos em vez de entrar em loop.
    pub fn path(&self, id: PageId) -> Vec<&PageMeta> {
        let mut path = Vec::new();
        let mut current = self.get(id);
        while let Some(page) = current {
            if path.iter().any(|seen: &&PageMeta| seen.id == page.id) {
                break;
            }
            path.push(page);
            current = page.parent.and_then(|parent| self.get(parent));
        }
        path.reverse();
        path
    }

    /// `id` e todas as suas descendentes (inclusive as da lixeira).
    pub fn subtree(&self, id: PageId) -> Vec<PageId> {
        let mut found = vec![id];
        let mut seen: HashSet<PageId> = HashSet::from([id]);
        let mut index = 0;
        while index < found.len() {
            let parent = found[index];
            for page in &self.pages {
                if page.parent == Some(parent) && seen.insert(page.id) {
                    found.push(page.id);
                }
            }
            index += 1;
        }
        found
    }

    /// Cria uma página vazia como última filha de `parent` e devolve o id.
    pub fn create(&mut self, parent: Option<PageId>) -> Result<PageId, TreeError> {
        if let Some(parent) = parent {
            self.index_of(parent)?;
        }
        let mut page = PageMeta::new("");
        page.parent = parent;
        let id = page.id;
        self.insert_at_end_of(parent, page);
        Ok(id)
    }

    /// Acrescenta uma página no fim da lista das suas irmãs.
    pub fn push(&mut self, page: PageMeta) {
        let parent = page.parent;
        self.insert_at_end_of(parent, page);
    }

    fn insert_at_end_of(&mut self, parent: Option<PageId>, page: PageMeta) {
        let index = self
            .pages
            .iter()
            .rposition(|other| other.parent == parent)
            .map_or(self.pages.len(), |last| last + 1);
        self.pages.insert(index, page);
    }

    pub fn rename(&mut self, id: PageId, title: impl Into<String>) -> Result<(), TreeError> {
        let title = title.into();
        let page = self.get_mut(id)?;
        if page.title != title {
            page.title = title;
            page.touch();
        }
        Ok(())
    }

    pub fn set_icon(&mut self, id: PageId, icon: Option<String>) -> Result<(), TreeError> {
        let page = self.get_mut(id)?;
        page.icon = icon;
        page.touch();
        Ok(())
    }

    pub fn set_cover(&mut self, id: PageId, cover: Option<String>) -> Result<(), TreeError> {
        let page = self.get_mut(id)?;
        page.cover = cover;
        page.touch();
        Ok(())
    }

    pub fn set_favorite(&mut self, id: PageId, favorite: bool) -> Result<(), TreeError> {
        let page = self.get_mut(id)?;
        page.favorite = favorite;
        page.touch();
        Ok(())
    }

    /// Move `id` (com as descendentes) para `placement`.
    pub fn move_page(&mut self, id: PageId, placement: Placement) -> Result<(), TreeError> {
        let (parent, anchor) = match placement {
            Placement::Before(anchor) | Placement::After(anchor) => {
                if anchor == id {
                    return Ok(());
                }
                (
                    self.get(anchor).ok_or(TreeError::NotFound(anchor))?.parent,
                    Some(anchor),
                )
            }
            Placement::Inside(parent) => (parent, None),
        };
        self.index_of(id)?;
        if let Some(parent) = parent {
            self.index_of(parent)?;
            if self.subtree(id).contains(&parent) {
                return Err(TreeError::WouldCycle);
            }
        }

        let mut page = self.pages.remove(self.index_of(id)?);
        page.parent = parent;
        page.touch();
        match (placement, anchor) {
            (Placement::Before(_), Some(anchor)) => {
                let index = self.index_of(anchor)?;
                self.pages.insert(index, page);
            }
            (Placement::After(_), Some(anchor)) => {
                let index = self.index_of(anchor)?;
                self.pages.insert(index + 1, page);
            }
            _ => self.insert_at_end_of(parent, page),
        }
        Ok(())
    }

    /// Manda a página (e, com ela, as descendentes) para a lixeira.
    pub fn trash(&mut self, id: PageId) -> Result<(), TreeError> {
        let page = self.get_mut(id)?;
        page.trashed = true;
        page.touch();
        Ok(())
    }

    /// Tira a página da lixeira. Se a mãe não existe mais ou também está na
    /// lixeira, a página volta para a raiz.
    pub fn restore(&mut self, id: PageId) -> Result<(), TreeError> {
        let parent = self.get(id).ok_or(TreeError::NotFound(id))?.parent;
        let parent_gone =
            parent.is_some_and(|parent| self.get(parent).is_none() || self.is_hidden(parent));
        if parent_gone {
            self.move_page(id, Placement::Inside(None))?;
        }
        let page = self.get_mut(id)?;
        page.trashed = false;
        page.touch();
        Ok(())
    }

    /// Exclui de vez a página e todas as descendentes. Devolve os ids removidos.
    pub fn delete(&mut self, id: PageId) -> Result<Vec<PageId>, TreeError> {
        self.index_of(id)?;
        let removed = self.subtree(id);
        self.pages.retain(|page| !removed.contains(&page.id));
        Ok(removed)
    }

    /// Tira só `id` da árvore; as filhas vão para a raiz. Para uma exclusão
    /// vinda de outro dispositivo, que já traz as descendentes que saíram.
    pub fn remove_single(&mut self, id: PageId) {
        self.pages.retain(|page| page.id != id);
        for page in &mut self.pages {
            if page.parent == Some(id) {
                page.parent = None;
                page.touch();
            }
        }
    }

    /// A irmã logo antes de `id` (contando as da lixeira), para guardar a
    /// posição da página sem depender de índices.
    pub fn previous_sibling(&self, id: PageId) -> Option<PageId> {
        let index = self.index_of(id).ok()?;
        let parent = self.pages[index].parent;
        self.pages[..index]
            .iter()
            .rev()
            .find(|page| page.parent == parent)
            .map(|page| page.id)
    }

    /// Põe na árvore a versão de uma página vinda de outro dispositivo, com os
    /// horários dela, logo depois de `after` (ou no começo, sem `after`). Uma
    /// mãe que não existe aqui, ou que formaria um ciclo, vira a raiz.
    pub fn apply_remote(&mut self, mut page: PageMeta, after: Option<PageId>) {
        let known = self.index_of(page.id).is_ok();
        page.parent = page.parent.filter(|parent| {
            self.index_of(*parent).is_ok() && !(known && self.subtree(page.id).contains(parent))
        });
        self.pages.retain(|other| other.id != page.id);
        let anchor = after.and_then(|after| {
            self.pages
                .iter()
                .position(|other| other.id == after && other.parent == page.parent)
        });
        let index = match (anchor, after) {
            (Some(anchor), _) => anchor + 1,
            // A irmã de referência não está aqui: vai para o fim.
            (None, Some(_)) => {
                let parent = page.parent;
                self.insert_at_end_of(parent, page);
                return;
            }
            (None, None) => self
                .pages
                .iter()
                .position(|other| other.parent == page.parent)
                .unwrap_or(self.pages.len()),
        };
        self.pages.insert(index, page);
    }

    /// Workspace inicial, criado na primeira vez que o app abre.
    pub fn starter() -> Self {
        let mut tree = Self::default();
        let mut add = |page: PageMeta| {
            let id = page.id;
            tree.push(page);
            id
        };
        add(PageMeta::new("Início").icon("🏠").favorite());
        let guide = add(PageMeta::new("Guia de Arquitetura").icon("🏗️").favorite());
        add(PageMeta::new("Visão geral").parent(guide));
        let adrs = add(PageMeta::new("Decisões (ADRs)").parent(guide));
        add(PageMeta::new("ADR-001: Rust + GPUI").parent(adrs));
        let api = add(PageMeta::new("API Reference").icon("📡"));
        add(PageMeta::new("Autenticação").parent(api));
        add(PageMeta::new("Endpoints").parent(api));
        add(PageMeta::new("Runbooks").icon("🛠️"));
        add(PageMeta::new("Snippets").icon("🧩"));
        tree
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn titles<'a>(pages: impl IntoIterator<Item = &'a PageMeta>) -> Vec<&'a str> {
        pages.into_iter().map(|page| page.display_title()).collect()
    }

    fn find(tree: &PageTree, title: &str) -> PageId {
        tree.all()
            .iter()
            .find(|page| page.title == title)
            .unwrap_or_else(|| panic!("sem página {title}"))
            .id
    }

    #[test]
    fn roots_and_children() {
        let tree = PageTree::starter();
        assert_eq!(
            titles(tree.roots()),
            [
                "Início",
                "Guia de Arquitetura",
                "API Reference",
                "Runbooks",
                "Snippets"
            ]
        );
        let guide = find(&tree, "Guia de Arquitetura");
        assert_eq!(
            titles(tree.children_of(Some(guide))),
            ["Visão geral", "Decisões (ADRs)"]
        );
        assert!(tree.has_children(find(&tree, "Decisões (ADRs)")));
        assert!(!tree.has_children(find(&tree, "ADR-001: Rust + GPUI")));
    }

    #[test]
    fn path_goes_from_root_to_page() {
        let tree = PageTree::starter();
        let adr = find(&tree, "ADR-001: Rust + GPUI");
        assert_eq!(
            titles(tree.path(adr)),
            [
                "Guia de Arquitetura",
                "Decisões (ADRs)",
                "ADR-001: Rust + GPUI"
            ]
        );
        assert!(tree.path(PageId::new()).is_empty());
    }

    #[test]
    fn path_stops_on_cycles() {
        let a = PageId::new();
        let b = PageId::new();
        let tree = PageTree::new(vec![
            PageMeta::with_id(a, "A").parent(b),
            PageMeta::with_id(b, "B").parent(a),
        ]);
        assert_eq!(tree.path(a).len(), 2);
    }

    #[test]
    fn empty_titles_get_a_placeholder() {
        assert_eq!(PageMeta::new("  ").display_title(), "Sem título");
    }

    #[test]
    fn ids_are_unique_and_time_ordered() {
        let first = PageId::new();
        let second = PageId::new();
        assert_ne!(first, second);
        assert!(first < second);
        assert_eq!(PageId::from_bytes(*first.as_bytes()), first);
    }

    #[test]
    fn create_appends_after_siblings() {
        let mut tree = PageTree::starter();
        let guide = find(&tree, "Guia de Arquitetura");
        let child = tree.create(Some(guide)).unwrap();
        assert_eq!(
            tree.children_of(Some(guide)).last().map(|p| p.id),
            Some(child)
        );
        let root = tree.create(None).unwrap();
        assert_eq!(tree.roots().last().map(|p| p.id), Some(root));
    }

    #[test]
    fn create_under_missing_parent_fails() {
        let mut tree = PageTree::starter();
        let missing = PageId::new();
        assert_eq!(
            tree.create(Some(missing)),
            Err(TreeError::NotFound(missing))
        );
    }

    #[test]
    fn page_links_round_trip() {
        let id = PageId::new();
        assert_eq!(parse_page_link(&page_link(id)), Some(id));
        assert_eq!(parse_page_link("https://loro.dev"), None);
        assert_eq!(parse_page_link("nebula://page/lixo"), None);
    }

    #[test]
    fn rename_and_favorite() {
        let mut tree = PageTree::starter();
        let runbooks = find(&tree, "Runbooks");
        tree.rename(runbooks, "Operação").unwrap();
        assert_eq!(tree.get(runbooks).unwrap().title, "Operação");
        tree.set_favorite(runbooks, true).unwrap();
        assert_eq!(
            titles(tree.favorites()),
            ["Início", "Guia de Arquitetura", "Operação"]
        );
    }

    #[test]
    fn move_reorders_and_reparents() {
        let mut tree = PageTree::starter();
        let snippets = find(&tree, "Snippets");
        let home = find(&tree, "Início");
        tree.move_page(snippets, Placement::Before(home)).unwrap();
        assert_eq!(titles(tree.roots()).first(), Some(&"Snippets"));

        let api = find(&tree, "API Reference");
        let auth = find(&tree, "Autenticação");
        tree.move_page(snippets, Placement::After(auth)).unwrap();
        assert_eq!(
            titles(tree.children_of(Some(api))),
            ["Autenticação", "Snippets", "Endpoints"]
        );

        tree.move_page(snippets, Placement::Inside(None)).unwrap();
        assert_eq!(titles(tree.roots()).last(), Some(&"Snippets"));
        assert_eq!(tree.get(snippets).unwrap().parent, None);
    }

    #[test]
    fn move_into_own_subtree_is_rejected() {
        let mut tree = PageTree::starter();
        let guide = find(&tree, "Guia de Arquitetura");
        let adr = find(&tree, "ADR-001: Rust + GPUI");
        let before = tree.clone();
        assert_eq!(
            tree.move_page(guide, Placement::Inside(Some(adr))),
            Err(TreeError::WouldCycle)
        );
        assert_eq!(
            tree.move_page(guide, Placement::Inside(Some(guide))),
            Err(TreeError::WouldCycle)
        );
        assert_eq!(tree, before);
        // Mover para perto de si mesma não faz nada.
        tree.move_page(guide, Placement::Before(guide)).unwrap();
        assert_eq!(tree, before);
    }

    #[test]
    fn trash_hides_the_subtree_and_restore_brings_it_back() {
        let mut tree = PageTree::starter();
        let guide = find(&tree, "Guia de Arquitetura");
        let adr = find(&tree, "ADR-001: Rust + GPUI");
        tree.trash(guide).unwrap();
        assert!(!titles(tree.roots()).contains(&"Guia de Arquitetura"));
        assert!(tree.is_hidden(adr));
        assert_eq!(titles(tree.favorites()), ["Início"]);
        assert_eq!(titles(tree.trashed()), ["Guia de Arquitetura"]);

        tree.restore(guide).unwrap();
        assert!(!tree.is_hidden(adr));
        assert!(tree.trashed().is_empty());
        assert_eq!(titles(tree.roots())[1], "Guia de Arquitetura");
    }

    #[test]
    fn restore_moves_to_root_when_parent_is_in_trash() {
        let mut tree = PageTree::starter();
        let guide = find(&tree, "Guia de Arquitetura");
        let adrs = find(&tree, "Decisões (ADRs)");
        tree.trash(adrs).unwrap();
        tree.trash(guide).unwrap();
        tree.restore(adrs).unwrap();
        assert_eq!(tree.get(adrs).unwrap().parent, None);
        assert!(!tree.is_hidden(adrs));
        assert!(tree.is_hidden(guide));
    }

    #[test]
    fn delete_removes_descendants() {
        let mut tree = PageTree::starter();
        let guide = find(&tree, "Guia de Arquitetura");
        let removed = tree.delete(guide).unwrap();
        assert_eq!(removed.len(), 4);
        assert_eq!(tree.all().len(), 6);
        assert!(tree.get(guide).is_none());
    }
}
