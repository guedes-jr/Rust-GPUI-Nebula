//! O que a sincronização guarda no workspace: o que já foi enviado de cada
//! página, as páginas excluídas e as cópias compartilhadas.

use anyhow::Result;
use nebula_model::PageId;
use rusqlite::{OptionalExtension as _, params};

use crate::Store;

/// O estado de uma página na última sincronização.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyncRecord {
    pub page: PageId,
    /// O arquivo dela no Drive.
    pub remote_id: String,
    /// O MD5 do arquivo no Drive quando foi lido ou enviado.
    pub checksum: String,
    /// Marca do estado local (metadados e conteúdo) naquele momento.
    pub local: String,
}

/// Uma cópia compartilhada de uma página.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageShare {
    pub file_id: String,
    pub link: String,
    /// Com quem: um e-mail por linha, ou `*` para quem tem o link.
    pub audience: String,
    pub shared_at: i64,
}

impl Store {
    pub fn sync_records(&self) -> Result<Vec<SyncRecord>> {
        let mut statement = self
            .conn
            .prepare_cached("SELECT page_id, remote_id, checksum, local FROM page_sync")?;
        let records = statement
            .query_map([], |row| {
                Ok(SyncRecord {
                    page: PageId::from_bytes(row.get(0)?),
                    remote_id: row.get(1)?,
                    checksum: row.get(2)?,
                    local: row.get(3)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(records)
    }

    pub fn set_sync_record(&mut self, record: &SyncRecord) -> Result<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO page_sync (page_id, remote_id, checksum, local)
             VALUES (?1, ?2, ?3, ?4)",
            params![
                record.page.as_bytes(),
                record.remote_id,
                record.checksum,
                record.local
            ],
        )?;
        Ok(())
    }

    /// Esquece o que foi sincronizado (outra conta, ou depois de restaurar um
    /// backup): a próxima sincronização compara tudo de novo.
    pub fn clear_sync(&mut self) -> Result<()> {
        self.conn.execute("DELETE FROM page_sync", [])?;
        Ok(())
    }

    /// As páginas excluídas de vez e quando.
    pub fn deleted_pages(&self) -> Result<Vec<(PageId, i64)>> {
        let mut statement = self
            .conn
            .prepare_cached("SELECT page_id, deleted_at FROM deleted_pages")?;
        let pages = statement
            .query_map([], |row| Ok((PageId::from_bytes(row.get(0)?), row.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(pages)
    }

    /// A página excluída voltou (foi editada em outro dispositivo depois).
    pub fn forget_deleted(&mut self, id: PageId) -> Result<()> {
        self.conn.execute(
            "DELETE FROM deleted_pages WHERE page_id = ?1",
            [id.as_bytes()],
        )?;
        Ok(())
    }

    pub fn share(&self, id: PageId) -> Result<Option<PageShare>> {
        Ok(self
            .conn
            .query_row(
                "SELECT file_id, link, audience, shared_at FROM page_shares WHERE page_id = ?1",
                [id.as_bytes()],
                |row| {
                    Ok(PageShare {
                        file_id: row.get(0)?,
                        link: row.get(1)?,
                        audience: row.get(2)?,
                        shared_at: row.get(3)?,
                    })
                },
            )
            .optional()?)
    }

    pub fn set_share(&mut self, id: PageId, share: Option<&PageShare>) -> Result<()> {
        match share {
            Some(share) => self.conn.execute(
                "INSERT OR REPLACE INTO page_shares (page_id, file_id, link, audience, shared_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![
                    id.as_bytes(),
                    share.file_id,
                    share.link,
                    share.audience,
                    share.shared_at
                ],
            )?,
            None => self.conn.execute(
                "DELETE FROM page_shares WHERE page_id = ?1",
                [id.as_bytes()],
            )?,
        };
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nebula_model::PageTree;

    #[test]
    fn deleting_a_page_leaves_a_mark_and_keeps_the_record() {
        let mut store = Store::open_in_memory().unwrap();
        let mut tree = PageTree::starter();
        store.save_tree(&tree).unwrap();
        let id = tree.roots().last().unwrap().id;
        let record = SyncRecord {
            page: id,
            remote_id: "r".into(),
            checksum: "c".into(),
            local: "l".into(),
        };
        store.set_sync_record(&record).unwrap();
        tree.delete(id).unwrap();
        store.save_tree(&tree).unwrap();
        assert_eq!(store.deleted_pages().unwrap()[0].0, id);
        assert_eq!(store.sync_records().unwrap(), [record]);
        store.forget_deleted(id).unwrap();
        assert!(store.deleted_pages().unwrap().is_empty());
    }

    #[test]
    fn shares_are_saved_and_removed() {
        let mut store = Store::open_in_memory().unwrap();
        let tree = PageTree::starter();
        store.save_tree(&tree).unwrap();
        let id = tree.all()[0].id;
        let share = PageShare {
            file_id: "f".into(),
            link: "https://docs.google.com/x".into(),
            audience: "*".into(),
            shared_at: 3,
        };
        store.set_share(id, Some(&share)).unwrap();
        assert_eq!(store.share(id).unwrap(), Some(share));
        store.set_share(id, None).unwrap();
        assert_eq!(store.share(id).unwrap(), None);
    }
}
