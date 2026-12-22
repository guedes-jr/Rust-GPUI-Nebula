//! Sincronização das páginas entre os dispositivos da mesma conta Google.
//!
//! Cada página é um arquivo na pasta `Nebula/paginas` do Drive (veja
//! [`file`]). Não há servidor: cada dispositivo baixa o que mudou, junta com o
//! que tem e envia o resultado.
//!
//! - **Conteúdo**: um documento Loro (CRDT). As edições dos dois lados ficam.
//! - **Título, ícone, lugar na árvore…**: vale a mudança mais recente.
//! - **Exclusão**: fica uma marca no lugar da página; uma edição mais recente
//!   que a exclusão traz a página de volta.
//!
//! O Drive não tem "grave só se ninguém mudou": se dois dispositivos enviarem
//! ao mesmo tempo, o último cobre o outro. Por isso quem baixa compara os
//! históricos e reenvia quando a cópia do Drive não tem tudo o que é seu.
//!
//! Uma rodada é: [`pull`] (rede), [`merge`] (na thread de quem tem a árvore e
//! o arquivo), [`plan`] e [`push`] (rede), e [`finish`].

pub mod drive;
pub mod file;

use std::collections::{HashMap, HashSet};

use anyhow::Result;
use nebula_model::{DocError, Merged, PageDoc, PageId, PageMeta, PageTree};
use nebula_storage::{Store, SyncRecord};

pub use file::PageFile;

/// A marca local de uma página excluída.
const DELETED: &str = "deleted";

/// Um arquivo de página no Drive.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteFile {
    pub id: String,
    pub name: String,
    pub checksum: String,
}

/// Onde os arquivos ficam.
pub trait Remote {
    fn list(&mut self) -> Result<Vec<RemoteFile>>;
    fn download(&mut self, id: &str) -> Result<Vec<u8>>;
    /// Cria o arquivo, ou troca o conteúdo do `id`.
    fn save(&mut self, id: Option<&str>, name: &str, bytes: &[u8]) -> Result<RemoteFile>;
}

/// O que veio do Drive.
#[derive(Debug, Default)]
pub struct Pulled {
    /// Os arquivos que mudaram desde a última vez.
    pub changed: Vec<(RemoteFile, PageFile)>,
    /// Todos os arquivos de página que existem lá.
    pub present: HashSet<String>,
    /// Arquivos que não deu para ler (corrompidos ou de uma versão mais nova).
    pub unreadable: Vec<(PageId, String)>,
}

impl Pulled {
    /// As imagens e anexos que as páginas baixadas usam.
    pub fn assets(&self) -> HashSet<String> {
        self.changed
            .iter()
            .flat_map(|(_, file)| file.assets())
            .collect()
    }

    /// Há páginas (não excluídas) no que veio.
    pub fn has_pages(&self) -> bool {
        self.changed.iter().any(|(_, file)| file.page.is_some())
    }
}

/// Baixa o que mudou desde `records`.
pub fn pull(remote: &mut dyn Remote, records: &[SyncRecord]) -> Result<Pulled> {
    let known: HashMap<&str, &str> = records
        .iter()
        .map(|record| (record.remote_id.as_str(), record.checksum.as_str()))
        .collect();
    let mut pulled = Pulled::default();
    let mut seen = HashSet::new();
    for file in remote.list()? {
        let Some(id) = file::page_id(&file.name) else {
            continue;
        };
        // Dois arquivos da mesma página (dois envios ao mesmo tempo): vale o
        // primeiro da lista, que é o mais antigo.
        if !seen.insert(id) {
            continue;
        }
        pulled.present.insert(file.id.clone());
        if known.get(file.id.as_str()) == Some(&file.checksum.as_str()) {
            continue;
        }
        match PageFile::decode(&remote.download(&file.id)?) {
            Ok(page) if page.id == id => pulled.changed.push((file, page)),
            Ok(_) => pulled
                .unreadable
                .push((id, "o arquivo é de outra página".into())),
            Err(error) => pulled.unreadable.push((id, format!("{error:#}"))),
        }
    }
    Ok(pulled)
}

/// O resultado de juntar o que veio do Drive.
#[derive(Debug, Default)]
pub struct MergedPages {
    /// Páginas que ficaram iguais às do Drive: arquivo e checksum de lá.
    settled: HashMap<PageId, (String, String)>,
    /// Páginas que têm algo que falta no Drive, com o arquivo delas lá.
    ahead: HashMap<PageId, String>,
    /// Não mexer nelas nesta rodada.
    skipped: HashSet<PageId>,
    present: HashSet<String>,
    /// Páginas criadas ou alteradas aqui.
    pub changed: HashSet<PageId>,
    /// Páginas excluídas aqui.
    pub removed: Vec<PageId>,
    /// Problemas para avisar.
    pub errors: Vec<String>,
}

/// Quando a página mudou pela última vez (metadados ou conteúdo).
fn touched_at(store: &Store, page: &PageMeta) -> Result<i64> {
    Ok(page
        .updated_at
        .max(store.content_updated_at(page.id)?.unwrap_or(0)))
}

/// Junta o que veio do Drive com a árvore e o arquivo do workspace.
///
/// `open_page` junta o conteúdo no editor de uma página aberta (`None` se não
/// está aberta). O conteúdo das outras é gravado aqui; a árvore e as abertas
/// ficam para quem chama gravar, antes de [`plan`].
pub fn merge(
    pulled: Pulled,
    tree: &mut PageTree,
    store: &mut Store,
    mut open_page: impl FnMut(PageId, &[u8]) -> Option<Result<Merged, DocError>>,
) -> Result<MergedPages> {
    let mut out = MergedPages {
        present: pulled.present,
        ..MergedPages::default()
    };
    for (id, error) in pulled.unreadable {
        out.errors.push(format!("página {id}: {error}"));
        out.skipped.insert(id);
    }
    let deleted: HashMap<PageId, i64> = store.deleted_pages()?.into_iter().collect();

    let mut live: Vec<(RemoteFile, PageFile)> = Vec::new();
    for (remote, file) in pulled.changed {
        let id = file.id;
        let Some(theirs) = &file.page else {
            // Excluída em outro dispositivo.
            match tree.get(id) {
                Some(page) if touched_at(store, page)? > file.changed_at => {
                    out.ahead.insert(id, remote.id);
                }
                Some(_) => {
                    tree.remove_single(id);
                    out.removed.push(id);
                    out.settled.insert(id, (remote.id, remote.checksum));
                }
                None => {
                    out.settled.insert(id, (remote.id, remote.checksum));
                }
            }
            continue;
        };
        if let Some(at) = deleted.get(&id)
            && tree.get(id).is_none()
        {
            if *at >= file.changed_at {
                // A exclusão daqui é mais nova: vai para o Drive.
                out.ahead.insert(id, remote.id);
                continue;
            }
            store.forget_deleted(id)?;
        }
        if tree.get(id).is_none() {
            // Entra na raiz por enquanto, para as filhas acharem a mãe.
            let mut page = theirs.clone();
            page.parent = None;
            page.updated_at = i64::MIN;
            tree.push(page);
        }
        live.push((remote, file));
    }

    // Metadados: cada página depois da irmã que vem antes dela.
    let mut waiting: Vec<(PageMeta, Option<PageId>)> = live
        .iter()
        .filter_map(|(_, file)| Some((file.page.clone()?, file.after)))
        .filter(|(theirs, _)| {
            tree.get(theirs.id)
                .is_some_and(|mine| theirs.updated_at > mine.updated_at)
        })
        .collect();
    let mut orphans = HashSet::new();
    while !waiting.is_empty() {
        let pending: HashSet<PageId> = waiting.iter().map(|(page, _)| page.id).collect();
        let ready = waiting
            .iter()
            .position(|(_, after)| after.is_none_or(|after| !pending.contains(&after)))
            .unwrap_or(0);
        let (page, after) = waiting.remove(ready);
        if page.parent.is_some_and(|parent| tree.get(parent).is_none()) {
            orphans.insert(page.id);
        }
        out.changed.insert(page.id);
        tree.apply_remote(page, after);
    }
    // O conteúdo aponta para as páginas: elas precisam existir no arquivo.
    store.save_tree(tree)?;

    for (remote, file) in live {
        let id = file.id;
        let theirs = file.page.as_ref().expect("só páginas vivas");
        let mut ahead = tree
            .get(id)
            .is_some_and(|mine| mine.updated_at > theirs.updated_at);
        if file.snapshot.is_empty() {
            ahead |= store.content_updated_at(id)?.is_some();
        } else {
            let merged = match open_page(id, &file.snapshot) {
                Some(merged) => merged.map_err(anyhow::Error::from),
                None => merge_stored(store, id, &file.snapshot),
            };
            match merged {
                Ok(merged) => {
                    ahead |= merged.ahead;
                    if merged.changed {
                        out.changed.insert(id);
                    }
                }
                Err(error) => {
                    out.errors
                        .push(format!("{}: {error:#}", theirs.display_title()));
                    out.skipped.insert(id);
                    continue;
                }
            }
        }
        if ahead {
            out.ahead.insert(id, remote.id);
        } else if orphans.contains(&id) {
            // A mãe ainda não chegou: lê de novo na próxima rodada.
            out.skipped.insert(id);
        } else {
            out.settled.insert(id, (remote.id, remote.checksum));
        }
    }
    Ok(out)
}

/// Junta o conteúdo de uma página que não está aberta.
fn merge_stored(store: &mut Store, id: PageId, snapshot: &[u8]) -> Result<Merged> {
    let (doc, merged) = match store.load_content(id)? {
        Some(mine) => {
            let mut doc = PageDoc::from_snapshot(&mine)?;
            let before = doc.version();
            let merged = doc.merge(snapshot)?;
            if merged.changed {
                let at = store.content_updated_at(id)?.unwrap_or(0);
                store.add_version(id, at, "Antes de sincronizar", &before)?;
            }
            (doc, merged)
        }
        None => (
            PageDoc::from_snapshot(snapshot)?,
            Merged {
                changed: true,
                ahead: false,
            },
        ),
    };
    if merged.changed {
        store.save_content(id, &doc.snapshot(), &doc.plain_text())?;
        store.set_links(id, &doc.linked_pages())?;
    }
    Ok(merged)
}

/// Um arquivo para enviar.
#[derive(Debug)]
pub struct Upload {
    page: PageId,
    remote_id: Option<String>,
    local: String,
    assets: Vec<String>,
    bytes: Vec<u8>,
}

/// As imagens e anexos das páginas em `uploads`.
pub fn upload_assets(uploads: &[Upload]) -> HashSet<String> {
    uploads
        .iter()
        .flat_map(|upload| upload.assets.iter().cloned())
        .collect()
}

/// O estado local de uma página: muda quando os metadados ou o conteúdo mudam.
fn local_mark(store: &Store, page: &PageMeta) -> Result<String> {
    let content = store.content_updated_at(page.id)?.unwrap_or(0);
    Ok(format!("{}:{content}", page.updated_at))
}

/// O que enviar ao Drive depois de [`merge`]. Tudo já precisa estar gravado em
/// `store`.
pub fn plan(merged: &MergedPages, tree: &PageTree, store: &mut Store) -> Result<Vec<Upload>> {
    let records: HashMap<PageId, SyncRecord> = store
        .sync_records()?
        .into_iter()
        .map(|record| (record.page, record))
        .collect();
    let mut uploads = Vec::new();
    for page in tree.all() {
        if merged.skipped.contains(&page.id) {
            continue;
        }
        let local = local_mark(store, page)?;
        if let Some((remote_id, checksum)) = merged.settled.get(&page.id) {
            store.set_sync_record(&SyncRecord {
                page: page.id,
                remote_id: remote_id.clone(),
                checksum: checksum.clone(),
                local,
            })?;
            continue;
        }
        // Um arquivo apagado à mão no Drive é criado de novo.
        let record = records
            .get(&page.id)
            .filter(|record| merged.present.contains(&record.remote_id));
        let ahead = merged.ahead.get(&page.id);
        if ahead.is_none() && record.is_some_and(|record| record.local == local) {
            continue;
        }
        let file = PageFile {
            id: page.id,
            changed_at: touched_at(store, page)?,
            after: tree.previous_sibling(page.id),
            page: Some(page.clone()),
            snapshot: store.load_content(page.id)?.unwrap_or_default(),
        };
        // Um conteúdo corrompido aqui não pode cobrir o que está bom no Drive.
        if !file.snapshot.is_empty() && PageDoc::from_snapshot(&file.snapshot).is_err() {
            continue;
        }
        uploads.push(Upload {
            assets: file.assets(),
            page: page.id,
            remote_id: ahead
                .cloned()
                .or(record.map(|record| record.remote_id.clone())),
            local,
            bytes: file.encode(),
        });
    }
    for (id, deleted_at) in store.deleted_pages()? {
        if tree.get(id).is_some() || merged.skipped.contains(&id) {
            continue;
        }
        if let Some((remote_id, checksum)) = merged.settled.get(&id) {
            store.set_sync_record(&SyncRecord {
                page: id,
                remote_id: remote_id.clone(),
                checksum: checksum.clone(),
                local: DELETED.into(),
            })?;
            continue;
        }
        let record = records
            .get(&id)
            .filter(|record| record.local != DELETED && merged.present.contains(&record.remote_id));
        let Some(remote_id) = merged
            .ahead
            .get(&id)
            .cloned()
            .or(record.map(|record| record.remote_id.clone()))
        else {
            // Nunca foi enviada: não há o que excluir lá.
            continue;
        };
        uploads.push(Upload {
            page: id,
            remote_id: Some(remote_id),
            local: DELETED.into(),
            assets: Vec::new(),
            bytes: PageFile::deleted(id, deleted_at).encode(),
        });
    }
    Ok(uploads)
}

/// Envia os arquivos. Devolve o que foi enviado (mesmo se um deles falhar) e
/// o primeiro erro.
pub fn push(
    remote: &mut dyn Remote,
    uploads: Vec<Upload>,
) -> (Vec<SyncRecord>, Option<anyhow::Error>) {
    let mut sent = Vec::new();
    for upload in uploads {
        let name = file::file_name(upload.page);
        match remote.save(upload.remote_id.as_deref(), &name, &upload.bytes) {
            Ok(file) => sent.push(SyncRecord {
                page: upload.page,
                remote_id: file.id,
                checksum: file.checksum,
                local: upload.local,
            }),
            Err(error) => return (sent, Some(error)),
        }
    }
    (sent, None)
}

/// Guarda o que foi enviado.
pub fn finish(store: &mut Store, sent: &[SyncRecord]) -> Result<()> {
    for record in sent {
        store.set_sync_record(record)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
