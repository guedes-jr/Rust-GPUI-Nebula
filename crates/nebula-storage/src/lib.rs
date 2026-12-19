//! Persistência do Nebula: um arquivo SQLite (modo WAL) por workspace.
//!
//! Guarda a árvore de páginas, o conteúdo de cada página (snapshot Loro) e
//! configurações. Os assets e o índice FTS5 entram em migrações seguintes.

mod assets;

pub use assets::{Asset, AssetLibrary, MAX_ASSET_SIZE, THUMBNAIL_SIZE, is_image_name};

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use nebula_model::{PageId, PageMeta, PageTree};
use rusqlite::{Connection, OptionalExtension, params};

/// Nome do arquivo do workspace padrão.
pub const WORKSPACE_FILE: &str = "workspace.nebula";

/// Migrações em ordem. A posição + 1 é a versão em `PRAGMA user_version`.
const MIGRATIONS: &[&str] = &[
    // 1: árvore de páginas.
    "CREATE TABLE pages (
        id         BLOB PRIMARY KEY NOT NULL CHECK (length(id) = 16),
        parent     BLOB REFERENCES pages(id) DEFERRABLE INITIALLY DEFERRED,
        position   INTEGER NOT NULL,
        title      TEXT NOT NULL DEFAULT '',
        icon       TEXT,
        favorite   INTEGER NOT NULL DEFAULT 0,
        trashed    INTEGER NOT NULL DEFAULT 0,
        created_at INTEGER NOT NULL,
        updated_at INTEGER NOT NULL
    ) WITHOUT ROWID;
    CREATE INDEX pages_by_parent ON pages(parent, position);",
    // 2: configurações e estado da sessão (abas abertas etc.).
    "CREATE TABLE settings (
        key   TEXT PRIMARY KEY NOT NULL,
        value TEXT NOT NULL
    ) WITHOUT ROWID;",
    // 3: conteúdo das páginas (snapshot Loro) e o texto puro, para a busca.
    "CREATE TABLE page_content (
        page_id    BLOB PRIMARY KEY NOT NULL REFERENCES pages(id) ON DELETE CASCADE,
        snapshot   BLOB NOT NULL,
        plain_text TEXT NOT NULL DEFAULT '',
        updated_at INTEGER NOT NULL
    ) WITHOUT ROWID;",
    // 4: busca (FTS5, sem acentos), links entre páginas e capa. Triggers
    // mantêm o índice igual a pages e page_content.
    "CREATE VIRTUAL TABLE page_search USING fts5(
        page_id UNINDEXED, title, body,
        tokenize = 'unicode61 remove_diacritics 2'
    );
    INSERT INTO page_search (page_id, title, body)
        SELECT p.id, p.title, COALESCE(c.plain_text, '')
        FROM pages p LEFT JOIN page_content c ON c.page_id = p.id;
    CREATE TRIGGER pages_search_insert AFTER INSERT ON pages BEGIN
        INSERT INTO page_search (page_id, title, body) VALUES (new.id, new.title, '');
    END;
    CREATE TRIGGER pages_search_title AFTER UPDATE OF title ON pages BEGIN
        UPDATE page_search SET title = new.title WHERE page_id = new.id;
    END;
    CREATE TRIGGER pages_search_delete AFTER DELETE ON pages BEGIN
        DELETE FROM page_search WHERE page_id = old.id;
    END;
    CREATE TRIGGER content_search_insert AFTER INSERT ON page_content BEGIN
        UPDATE page_search SET body = new.plain_text WHERE page_id = new.page_id;
    END;
    CREATE TRIGGER content_search_update AFTER UPDATE OF plain_text ON page_content BEGIN
        UPDATE page_search SET body = new.plain_text WHERE page_id = new.page_id;
    END;
    CREATE TABLE page_links (
        source BLOB NOT NULL REFERENCES pages(id) ON DELETE CASCADE,
        target BLOB NOT NULL,
        PRIMARY KEY (source, target)
    ) WITHOUT ROWID;
    CREATE INDEX page_links_by_target ON page_links(target);
    ALTER TABLE pages ADD COLUMN cover TEXT;",
];

/// Marcas em volta dos termos encontrados no trecho de um resultado.
pub const MATCH_START: char = '\u{1}';
pub const MATCH_END: char = '\u{2}';

/// Um resultado da busca.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchHit {
    pub page: PageId,
    pub title: String,
    /// Trecho do texto em volta do que foi achado, com os termos entre
    /// [`MATCH_START`] e [`MATCH_END`]. Vazio se só o título bateu.
    pub snippet: String,
}

/// A busca do FTS5 para o texto digitado: cada palavra é um prefixo, e todas
/// precisam aparecer.
fn fts_query(text: &str) -> Option<String> {
    let terms: Vec<String> = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(|word| format!("\"{}\"*", word.replace('"', "\"\"")))
        .collect();
    (!terms.is_empty()).then(|| terms.join(" "))
}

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
        Self::init(conn)
    }

    /// Workspace só em memória, para testes ou quando o arquivo não abre.
    pub fn open_in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Self> {
        conn.pragma_update(None, "foreign_keys", "ON")?;
        let mut store = Self {
            conn,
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
            for id in ids {
                if tree.get(PageId::from_bytes(id)).is_none() {
                    delete.execute([id])?;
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

    /// Busca em títulos e no texto das páginas (inclusive código e legendas),
    /// sem diferenciar acentos. Títulos pesam mais.
    pub fn search(&self, text: &str, limit: usize) -> Result<Vec<SearchHit>> {
        let Some(query) = fts_query(text) else {
            return Ok(Vec::new());
        };
        let mut statement = self.conn.prepare_cached(
            "SELECT page_id, title,
                    snippet(page_search, 2, char(1), char(2), '…', 12)
             FROM page_search WHERE page_search MATCH ?1
             ORDER BY bm25(page_search, 0.0, 8.0, 1.0) LIMIT ?2",
        )?;
        let hits = statement
            .query_map(params![query, limit as i64], |row| {
                let id: [u8; 16] = row.get(0)?;
                let snippet: String = row.get(2)?;
                Ok(SearchHit {
                    page: PageId::from_bytes(id),
                    title: row.get(1)?,
                    snippet: if snippet.contains(MATCH_START) {
                        snippet
                    } else {
                        String::new()
                    },
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(hits)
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

    fn titles(hits: &[SearchHit]) -> Vec<&str> {
        hits.iter().map(|hit| hit.title.as_str()).collect()
    }

    #[test]
    fn search_finds_titles_and_text_without_accents() {
        let (mut store, tree) = seeded();
        let runbooks = tree.roots().nth(3).unwrap().id;
        store
            .save_content(
                runbooks,
                b"x",
                "Rode cargo build --release\nDepois reinicie o serviço",
            )
            .unwrap();
        assert_eq!(
            titles(&store.search("decisoes", 10).unwrap()),
            ["Decisões (ADRs)"]
        );
        let hits = store.search("servico", 10).unwrap();
        assert_eq!(titles(&hits), ["Runbooks"]);
        assert!(
            hits[0].snippet.contains("\u{1}serviço\u{2}"),
            "{:?}",
            hits[0].snippet
        );
        // Prefixos, várias palavras e código.
        assert_eq!(titles(&store.search("carg rel", 10).unwrap()), ["Runbooks"]);
        assert!(store.search("   ", 10).unwrap().is_empty());
        assert!(
            store.search("\"*)(", 10).unwrap().is_empty(),
            "aspas e símbolos não quebram"
        );
    }

    #[test]
    fn search_follows_renames_and_deletions() {
        let (mut store, mut tree) = seeded();
        let snippets = tree.roots().nth(4).unwrap().id;
        tree.rename(snippets, "Trechos úteis").unwrap();
        store.save_tree(&tree).unwrap();
        assert_eq!(
            titles(&store.search("uteis", 5).unwrap()),
            ["Trechos úteis"]
        );
        assert!(store.search("snippets", 5).unwrap().is_empty());
        tree.delete(snippets).unwrap();
        store.save_tree(&tree).unwrap();
        assert!(store.search("uteis", 5).unwrap().is_empty());
    }

    #[test]
    fn titles_weigh_more_than_text() {
        let (mut store, tree) = seeded();
        let home = tree.roots().next().unwrap().id;
        store
            .save_content(home, b"x", "fala de endpoints de passagem")
            .unwrap();
        let hits = store.search("endpoints", 5).unwrap();
        assert_eq!(titles(&hits)[0], "Endpoints");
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
        let mut store = Store::init(conn).unwrap();
        assert!(!store.is_new());
        assert_eq!(store.schema_version().unwrap(), MIGRATIONS.len());
        store.set_setting("k", "v").unwrap();
    }

    #[test]
    fn refuses_newer_schemas() {
        let conn = Connection::open_in_memory().unwrap();
        conn.pragma_update(None, "user_version", 999).unwrap();
        let error = Store::init(conn).err().unwrap();
        assert!(error.to_string().contains("versão mais nova"));
    }
}
