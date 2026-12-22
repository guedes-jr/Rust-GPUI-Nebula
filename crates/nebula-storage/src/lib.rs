//! Persistência do Nebula: um arquivo SQLite (modo WAL) por workspace.
//!
//! Guarda a árvore de páginas, o conteúdo de cada página (snapshot Loro),
//! configurações, o índice de busca e os links entre páginas. Imagens e anexos
//! ficam em [`AssetLibrary`], numa pasta ao lado do arquivo.

mod assets;
mod history;
mod migrations;
mod search;
mod sync;

pub use assets::{Asset, AssetLibrary, MAX_ASSET_SIZE, THUMBNAIL_SIZE, is_image_name};
pub use history::{MAX_VERSIONS, PageVersion};
pub use search::{MATCH_END, MATCH_START, SearchHit, SearchQuery};
pub use sync::{PageShare, SyncRecord};

use migrations::MIGRATIONS;

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use nebula_model::{PageId, PageMeta, PageTree};
use rusqlite::{Connection, OptionalExtension, params};

/// Nome do arquivo do workspace padrão.
pub const WORKSPACE_FILE: &str = "workspace.nebula";

/// Onde fica o workspace padrão: `$NEBULA_WORKSPACE`, ou a pasta de dados do
/// usuário (`~/Library/Application Support/Nebula` no macOS,
/// `~/.local/share/nebula` no Linux).
pub fn default_workspace_path() -> Result<PathBuf> {
    if let Some(path) = std::env::var_os("NEBULA_WORKSPACE") {
        return Ok(PathBuf::from(path));
    }
    let base = dirs::data_dir().context("pasta de dados do usuário não encontrada")?;
    let folder = if cfg!(target_os = "macos") {
        "Nebula"
    } else {
        "nebula"
    };
    Ok(base.join(folder).join(WORKSPACE_FILE))
}

fn user_version(conn: &Connection) -> Result<usize> {
    let version: i64 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
    Ok(usize::try_from(version).unwrap_or(usize::MAX))
}

/// Conexão com o arquivo de um workspace.
pub struct Store {
    conn: Connection,
    /// O arquivo do workspace (`None` em memória).
    path: Option<PathBuf>,
    /// O arquivo acabou de ser criado (não tinha schema).
    created: bool,
}

impl Store {
    /// Abre (ou cria) o workspace em `path`, aplicando as migrações pendentes.
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("criando {}", parent.display()))?;
        }
        let conn = Connection::open(path).with_context(|| format!("abrindo {}", path.display()))?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        Self::init(conn, Some(path.to_path_buf()))
    }

    /// Workspace só em memória, para testes ou quando o arquivo não abre.
    pub fn open_in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?, None)
    }

    fn init(conn: Connection, path: Option<PathBuf>) -> Result<Self> {
        conn.pragma_update(None, "foreign_keys", "ON")?;
        let mut store = Self {
            conn,
            path,
            created: false,
        };
        store.migrate()?;
        Ok(store)
    }

    fn migrate(&mut self) -> Result<()> {
        let version = user_version(&self.conn)?;
        self.created = version == 0;
        if version > MIGRATIONS.len() {
            bail!("o workspace foi criado por uma versão mais nova do Nebula (schema {version})");
        }
        let tx = self.conn.transaction()?;
        for (index, sql) in MIGRATIONS.iter().enumerate().skip(version) {
            tx.execute_batch(sql)
                .with_context(|| format!("migração {}", index + 1))?;
        }
        tx.pragma_update(None, "user_version", MIGRATIONS.len() as i64)?;
        tx.commit()?;
        Ok(())
    }

    /// O arquivo do workspace; `None` num workspace só em memória.
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// O arquivo foi criado agora, nesta abertura.
    pub fn is_new(&self) -> bool {
        self.created
    }

    /// Versão do schema.
    pub fn schema_version(&self) -> Result<usize> {
        user_version(&self.conn)
    }

    /// Lê a árvore de páginas. Vazia num workspace novo.
    pub fn load_tree(&self) -> Result<PageTree> {
        let mut statement = self.conn.prepare(
            "SELECT id, parent, title, icon, favorite, trashed, created_at, updated_at, cover
             FROM pages ORDER BY position",
        )?;
        let pages = statement
            .query_map([], |row| {
                let id: [u8; 16] = row.get(0)?;
                let parent: Option<[u8; 16]> = row.get(1)?;
                Ok(PageMeta {
                    id: PageId::from_bytes(id),
                    parent: parent.map(PageId::from_bytes),
                    title: row.get(2)?,
                    icon: row.get(3)?,
                    favorite: row.get(4)?,
                    trashed: row.get(5)?,
                    created_at: row.get(6)?,
                    updated_at: row.get(7)?,
                    cover: row.get(8)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(PageTree::new(pages))
    }

    /// Grava a árvore inteira numa transação: atualiza o que mudou e apaga as
    /// páginas que saíram dela.
    pub fn save_tree(&mut self, tree: &PageTree) -> Result<()> {
        let tx = self.conn.transaction()?;
        {
            let mut upsert = tx.prepare_cached(
                "INSERT INTO pages
                    (id, parent, position, title, icon, favorite, trashed, created_at, updated_at,
                     cover)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
                 ON CONFLICT (id) DO UPDATE SET
                    parent = excluded.parent, position = excluded.position,
                    title = excluded.title, icon = excluded.icon,
                    favorite = excluded.favorite, trashed = excluded.trashed,
                    updated_at = excluded.updated_at, cover = excluded.cover
                 WHERE (parent, position, title, icon, favorite, trashed, updated_at, cover)
                    IS NOT (excluded.parent, excluded.position, excluded.title, excluded.icon,
                            excluded.favorite, excluded.trashed, excluded.updated_at,
                            excluded.cover)",
            )?;
            for (position, page) in tree.all().iter().enumerate() {
                upsert.execute(params![
                    page.id.as_bytes(),
                    page.parent.as_ref().map(PageId::as_bytes),
                    position as i64,
                    page.title,
                    page.icon,
                    page.favorite,
                    page.trashed,
                    page.created_at,
                    page.updated_at,
                    page.cover,
                ])?;
            }

            let ids: Vec<[u8; 16]> = {
                let mut statement = tx.prepare_cached("SELECT id FROM pages")?;
                statement
                    .query_map([], |row| row.get(0))?
                    .collect::<rusqlite::Result<_>>()?
            };
            let mut delete = tx.prepare_cached("DELETE FROM pages WHERE id = ?1")?;
            // A sincronização exclui também nos outros dispositivos.
            let mut bury = tx.prepare_cached(
                "INSERT INTO deleted_pages (page_id, deleted_at) VALUES (?1, ?2)
                 ON CONFLICT (page_id) DO NOTHING",
            )?;
            for id in ids {
                if tree.get(PageId::from_bytes(id)).is_none() {
                    delete.execute([id])?;
                    bury.execute(params![id, nebula_model::now_millis()])?;
                }
            }
        }
        tx.commit().context("gravando a árvore de páginas")?;
        Ok(())
    }

    /// Valor guardado em `key`, se houver.
    pub fn setting(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row("SELECT value FROM settings WHERE key = ?1", [key], |row| {
                row.get(0)
            })
            .optional()?)
    }

    /// Guarda `value` em `key`, substituindo o anterior.
    pub fn set_setting(&mut self, key: &str, value: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)
             ON CONFLICT (key) DO UPDATE SET value = excluded.value
             WHERE value IS NOT excluded.value",
            [key, value],
        )?;
        Ok(())
    }

    /// Snapshot do conteúdo da página, se já foi gravado.
    pub fn load_content(&self, id: PageId) -> Result<Option<Vec<u8>>> {
        Ok(self
            .conn
            .query_row(
                "SELECT snapshot FROM page_content WHERE page_id = ?1",
                [id.as_bytes()],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// Grava o conteúdo da página. A página precisa já existir em `pages`.
    pub fn save_content(&mut self, id: PageId, snapshot: &[u8], plain_text: &str) -> Result<()> {
        self.conn
            .execute(
                "INSERT INTO page_content (page_id, snapshot, plain_text, updated_at)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (page_id) DO UPDATE SET
                    snapshot = excluded.snapshot, plain_text = excluded.plain_text,
                    updated_at = excluded.updated_at",
                params![
                    id.as_bytes(),
                    snapshot,
                    plain_text,
                    nebula_model::now_millis()
                ],
            )
            .context("gravando o conteúdo da página")?;
        Ok(())
    }

    /// Guarda para quais páginas `source` aponta (os links `[[…]]` dela).
    pub fn set_links(&mut self, source: PageId, targets: &[PageId]) -> Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "DELETE FROM page_links WHERE source = ?1",
            [source.as_bytes()],
        )?;
        {
            let mut insert = tx.prepare_cached(
                "INSERT OR IGNORE INTO page_links (source, target) VALUES (?1, ?2)",
            )?;
            for target in targets {
                insert.execute([source.as_bytes(), target.as_bytes()])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Páginas com um link para `target`.
    pub fn backlinks(&self, target: PageId) -> Result<Vec<PageId>> {
        let mut statement = self
            .conn
            .prepare_cached("SELECT source FROM page_links WHERE target = ?1")?;
        let sources = statement
            .query_map([target.as_bytes()], |row| {
                let id: [u8; 16] = row.get(0)?;
                Ok(PageId::from_bytes(id))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(sources)
    }

    /// Lê uma página pelo id.
    pub fn page_title(&self, id: PageId) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row(
                "SELECT title FROM pages WHERE id = ?1",
                [id.as_bytes()],
                |row| row.get(0),
            )
            .optional()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nebula_model::Placement;

    #[test]
    fn new_workspace_is_empty_and_migrated() {
        let store = Store::open_in_memory().unwrap();
        assert_eq!(store.schema_version().unwrap(), MIGRATIONS.len());
        assert!(store.is_new());
        assert!(store.load_tree().unwrap().is_empty());
    }

    #[test]
    fn round_trips_the_tree() {
        let mut store = Store::open_in_memory().unwrap();
        let tree = PageTree::starter();
        store.save_tree(&tree).unwrap();
        assert_eq!(store.load_tree().unwrap(), tree);
    }

    #[test]
    fn saves_changes_and_deletions() {
        let mut store = Store::open_in_memory().unwrap();
        let mut tree = PageTree::starter();
        store.save_tree(&tree).unwrap();

        let roots: Vec<PageId> = tree.roots().map(|page| page.id).collect();
        let (home, guide, snippets) = (roots[0], roots[1], roots[4]);
        tree.rename(home, "Home").unwrap();
        tree.move_page(snippets, Placement::Before(home)).unwrap();
        tree.trash(roots[3]).unwrap();
        tree.delete(guide).unwrap();
        store.save_tree(&tree).unwrap();

        let loaded = store.load_tree().unwrap();
        assert_eq!(loaded, tree);
        assert_eq!(store.page_title(home).unwrap().as_deref(), Some("Home"));
        assert_eq!(store.page_title(guide).unwrap(), None);
    }

    #[test]
    fn persists_on_disk() {
        let dir = std::env::temp_dir().join(format!("nebula-test-{}", PageId::new()));
        let path = dir.join(WORKSPACE_FILE);
        let tree = PageTree::starter();
        {
            let mut store = Store::open(&path).unwrap();
            store.save_tree(&tree).unwrap();
        }
        let store = Store::open(&path).unwrap();
        assert!(!store.is_new());
        assert_eq!(store.load_tree().unwrap(), tree);
        drop(store);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn content_is_saved_and_removed_with_the_page() {
        let mut store = Store::open_in_memory().unwrap();
        let mut tree = PageTree::starter();
        store.save_tree(&tree).unwrap();
        let guide = tree.roots().nth(1).unwrap().id;
        let child = tree.children_of(Some(guide)).next().unwrap().id;
        assert_eq!(store.load_content(child).unwrap(), None);

        store.save_content(child, b"v1", "texto").unwrap();
        store.save_content(child, b"v2", "texto novo").unwrap();
        assert_eq!(
            store.load_content(child).unwrap().as_deref(),
            Some(&b"v2"[..])
        );

        tree.delete(guide).unwrap();
        store.save_tree(&tree).unwrap();
        assert_eq!(store.load_content(child).unwrap(), None);
        assert!(
            store.save_content(child, b"x", "").is_err(),
            "página precisa existir"
        );
    }

    fn seeded() -> (Store, PageTree) {
        let mut store = Store::open_in_memory().unwrap();
        let tree = PageTree::starter();
        store.save_tree(&tree).unwrap();
        (store, tree)
    }
    #[test]
    fn links_and_backlinks() {
        let (mut store, tree) = seeded();
        let roots: Vec<PageId> = tree.roots().map(|page| page.id).collect();
        store.set_links(roots[0], &[roots[1], roots[2]]).unwrap();
        store.set_links(roots[3], &[roots[1]]).unwrap();
        let mut back = store.backlinks(roots[1]).unwrap();
        back.sort();
        let mut expected = vec![roots[0], roots[3]];
        expected.sort();
        assert_eq!(back, expected);
        store.set_links(roots[0], &[]).unwrap();
        assert_eq!(store.backlinks(roots[1]).unwrap(), [roots[3]]);
    }

    #[test]
    fn covers_are_saved() {
        let (mut store, mut tree) = seeded();
        let home = tree.roots().next().unwrap().id;
        tree.set_cover(home, Some("gradient:2".into())).unwrap();
        store.save_tree(&tree).unwrap();
        assert_eq!(
            store
                .load_tree()
                .unwrap()
                .get(home)
                .unwrap()
                .cover
                .as_deref(),
            Some("gradient:2")
        );
    }

    #[test]
    fn settings_are_upserted() {
        let mut store = Store::open_in_memory().unwrap();
        assert_eq!(store.setting("tabs").unwrap(), None);
        store.set_setting("tabs", "0\ntrash").unwrap();
        store.set_setting("tabs", "1\ntrash\ntrash").unwrap();
        assert_eq!(
            store.setting("tabs").unwrap().as_deref(),
            Some("1\ntrash\ntrash")
        );
    }

    #[test]
    fn upgrades_a_version_1_workspace() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(MIGRATIONS[0]).unwrap();
        conn.pragma_update(None, "user_version", 1).unwrap();
        let mut store = Store::init(conn, None).unwrap();
        assert!(!store.is_new());
        assert_eq!(store.schema_version().unwrap(), MIGRATIONS.len());
        store.set_setting("k", "v").unwrap();
    }

    #[test]
    fn refuses_newer_schemas() {
        let conn = Connection::open_in_memory().unwrap();
        conn.pragma_update(None, "user_version", 999).unwrap();
        let error = Store::init(conn, None).err().unwrap();
        assert!(error.to_string().contains("versão mais nova"));
    }
}
