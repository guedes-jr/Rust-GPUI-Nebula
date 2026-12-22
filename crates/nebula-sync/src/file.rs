//! O arquivo de uma página no Drive: `NEBULA1\n`, o tamanho do cabeçalho
//! (u32, little-endian), o cabeçalho em JSON e o snapshot Loro do conteúdo.

use anyhow::{Context as _, Result, bail};
use nebula_model::{PageDoc, PageId, PageMeta, Uuid};
use serde::{Deserialize, Serialize};

const MAGIC: &[u8] = b"NEBULA1\n";
const EXTENSION: &str = ".nebula-page";

/// `<id>.nebula-page`.
pub fn file_name(id: PageId) -> String {
    format!("{id}{EXTENSION}")
}

/// A página de um nome de arquivo.
pub fn page_id(name: &str) -> Option<PageId> {
    Uuid::parse_str(name.strip_suffix(EXTENSION)?)
        .ok()
        .map(PageId)
}

/// Uma página como vai para o Drive.
#[derive(Clone, Debug, PartialEq)]
pub struct PageFile {
    pub id: PageId,
    /// A última mudança (metadados ou conteúdo), ou quando foi excluída.
    pub changed_at: i64,
    /// `None` se a página foi excluída.
    pub page: Option<PageMeta>,
    /// A irmã que vem logo antes dela.
    pub after: Option<PageId>,
    /// Vazio se a página ainda não tem conteúdo.
    pub snapshot: Vec<u8>,
}

#[derive(Serialize, Deserialize)]
struct Header {
    id: String,
    changed_at: i64,
    #[serde(default)]
    page: Option<Meta>,
}

#[derive(Serialize, Deserialize)]
struct Meta {
    title: String,
    #[serde(default)]
    icon: Option<String>,
    #[serde(default)]
    parent: Option<String>,
    #[serde(default)]
    after: Option<String>,
    #[serde(default)]
    favorite: bool,
    #[serde(default)]
    trashed: bool,
    #[serde(default)]
    cover: Option<String>,
    created_at: i64,
    updated_at: i64,
}

fn parse_id(text: &str) -> Result<PageId> {
    Uuid::parse_str(text).map(PageId).context("id inválido")
}

impl PageFile {
    /// A marca de uma página excluída.
    pub fn deleted(id: PageId, at: i64) -> Self {
        Self {
            id,
            changed_at: at,
            page: None,
            after: None,
            snapshot: Vec::new(),
        }
    }

    /// Os assets que a página usa: a capa, as imagens e os anexos.
    pub fn assets(&self) -> Vec<String> {
        let cover = self
            .page
            .as_ref()
            .and_then(|page| page.cover.as_deref()?.strip_prefix("asset:"))
            .map(str::to_string);
        let blocks = PageDoc::from_snapshot(&self.snapshot)
            .map(|doc| doc.blocks())
            .unwrap_or_default();
        cover
            .into_iter()
            .chain(blocks.into_iter().map(|block| block.asset))
            // Um id vindo de fora vira nome de arquivo: só `hash.extensão`.
            .filter(|id| !id.is_empty() && !id.contains(['/', '\\']) && !id.starts_with('.'))
            .collect()
    }

    pub fn encode(&self) -> Vec<u8> {
        let header = Header {
            id: self.id.to_string(),
            changed_at: self.changed_at,
            page: self.page.as_ref().map(|page| Meta {
                title: page.title.clone(),
                icon: page.icon.clone(),
                parent: page.parent.map(|id| id.to_string()),
                after: self.after.map(|id| id.to_string()),
                favorite: page.favorite,
                trashed: page.trashed,
                cover: page.cover.clone(),
                created_at: page.created_at,
                updated_at: page.updated_at,
            }),
        };
        let header = serde_json::to_vec(&header).expect("o cabeçalho sempre vira JSON");
        let mut bytes = MAGIC.to_vec();
        bytes.extend((header.len() as u32).to_le_bytes());
        bytes.extend(header);
        bytes.extend(&self.snapshot);
        bytes
    }

    pub fn decode(bytes: &[u8]) -> Result<Self> {
        let Some(rest) = bytes.strip_prefix(MAGIC) else {
            if bytes.starts_with(b"NEBULA") {
                bail!("foi enviada por uma versão mais nova do Nebula; atualize este app");
            }
            bail!("o arquivo no Drive não é uma página do Nebula");
        };
        let (size, rest) = rest
            .split_first_chunk::<4>()
            .context("arquivo incompleto")?;
        let size = u32::from_le_bytes(*size) as usize;
        let header = rest.get(..size).context("arquivo incompleto")?;
        let header: Header = serde_json::from_slice(header).context("cabeçalho inválido")?;
        let id = parse_id(&header.id)?;
        let mut after = None;
        let page = match header.page {
            None => None,
            Some(meta) => {
                after = meta.after.as_deref().map(parse_id).transpose()?;
                Some(PageMeta {
                    id,
                    title: meta.title,
                    icon: meta.icon,
                    parent: meta.parent.as_deref().map(parse_id).transpose()?,
                    favorite: meta.favorite,
                    trashed: meta.trashed,
                    cover: meta.cover,
                    created_at: meta.created_at,
                    updated_at: meta.updated_at,
                })
            }
        };
        Ok(Self {
            id,
            changed_at: header.changed_at,
            page,
            after,
            snapshot: rest[size..].to_vec(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_round_trip_and_reject_junk() {
        let page = PageMeta::new("Título").icon("🚀").favorite();
        let file = PageFile {
            id: page.id,
            changed_at: 7,
            after: Some(PageId::new()),
            page: Some(page),
            snapshot: vec![0, 1, 2, 255],
        };
        let bytes = file.encode();
        assert_eq!(PageFile::decode(&bytes).unwrap(), file);
        let gone = PageFile::deleted(file.id, 9);
        assert_eq!(PageFile::decode(&gone.encode()).unwrap(), gone);
        for bad in [&b""[..], b"lixo", b"NEBULA2\n....", &bytes[..20]] {
            assert!(PageFile::decode(bad).is_err());
        }
        assert_eq!(page_id(&file_name(file.id)), Some(file.id));
        assert_eq!(page_id("notas.txt"), None);
    }
}
