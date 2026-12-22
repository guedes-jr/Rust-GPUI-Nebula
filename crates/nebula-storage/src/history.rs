//! Histórico das páginas: pontos do documento aos quais dá para voltar.

use anyhow::Result;
use nebula_model::PageId;
use rusqlite::params;

use crate::Store;

/// Quantas versões guardar de cada página.
pub const MAX_VERSIONS: usize = 100;

/// Um ponto do histórico de uma página.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageVersion {
    /// Quando o conteúdo era esse (ms).
    pub saved_at: i64,
    /// Por que foi guardada ("Antes da IA"); vazio nas automáticas.
    pub reason: String,
    /// Para [`nebula_model::PageDoc::at_version`].
    pub version: Vec<u8>,
}

impl Store {
    /// Guarda uma versão da página, a não ser que seja igual à última. Apaga
    /// as mais antigas além de [`MAX_VERSIONS`].
    pub fn add_version(
        &mut self,
        id: PageId,
        saved_at: i64,
        reason: &str,
        version: &[u8],
    ) -> Result<()> {
        let latest = self.versions(id)?.into_iter().next();
        if latest.is_some_and(|latest| latest.version == version) {
            return Ok(());
        }
        self.conn.execute(
            "INSERT OR REPLACE INTO page_versions (page_id, saved_at, reason, version)
             VALUES (?1, ?2, ?3, ?4)",
            params![id.as_bytes(), saved_at, reason, version],
        )?;
        self.conn.execute(
            "DELETE FROM page_versions WHERE page_id = ?1 AND saved_at NOT IN
                (SELECT saved_at FROM page_versions WHERE page_id = ?1
                 ORDER BY saved_at DESC LIMIT ?2)",
            params![id.as_bytes(), MAX_VERSIONS as i64],
        )?;
        Ok(())
    }

    /// As versões da página, da mais recente para a mais antiga.
    pub fn versions(&self, id: PageId) -> Result<Vec<PageVersion>> {
        let mut statement = self.conn.prepare_cached(
            "SELECT saved_at, reason, version FROM page_versions
             WHERE page_id = ?1 ORDER BY saved_at DESC",
        )?;
        let versions = statement
            .query_map([id.as_bytes()], |row| {
                Ok(PageVersion {
                    saved_at: row.get(0)?,
                    reason: row.get(1)?,
                    version: row.get(2)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(versions)
    }

    /// Quando o conteúdo da página foi gravado pela última vez (ms).
    pub fn content_updated_at(&self, id: PageId) -> Result<Option<i64>> {
        use rusqlite::OptionalExtension as _;
        Ok(self
            .conn
            .query_row(
                "SELECT updated_at FROM page_content WHERE page_id = ?1",
                [id.as_bytes()],
                |row| row.get(0),
            )
            .optional()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nebula_model::PageTree;

    #[test]
    fn versions_are_deduplicated_and_limited() {
        let mut store = Store::open_in_memory().unwrap();
        let tree = PageTree::starter();
        store.save_tree(&tree).unwrap();
        let id = tree.all()[0].id;
        store.add_version(id, 1, "", b"a").unwrap();
        store.add_version(id, 2, "", b"a").unwrap();
        assert_eq!(store.versions(id).unwrap().len(), 1);
        for at in 0..MAX_VERSIONS as i64 + 5 {
            store
                .add_version(id, 10 + at, "x", &at.to_le_bytes())
                .unwrap();
        }
        let versions = store.versions(id).unwrap();
        assert_eq!(versions.len(), MAX_VERSIONS);
        assert_eq!(versions[0].saved_at, 10 + MAX_VERSIONS as i64 + 4);
    }
}
