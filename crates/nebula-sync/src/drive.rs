//! A pasta das páginas no Google Drive, as imagens e as cópias compartilhadas.

use std::collections::HashSet;

use anyhow::{Context as _, Result, bail};
use nebula_backup::drive::{ASSETS_FOLDER, Drive, DriveFile, ROOT_FOLDER};
use nebula_storage::AssetLibrary;

use crate::{Remote, RemoteFile};

const PAGES_FOLDER: &str = "paginas";
const SHARED_FOLDER: &str = "compartilhadas";
const BINARY: &str = "application/octet-stream";
const GOOGLE_DOC: &str = "application/vnd.google-apps.document";

/// A pasta `Nebula/paginas` do Drive.
pub struct DrivePages<'a> {
    drive: &'a mut Drive,
    folder: String,
}

impl<'a> DrivePages<'a> {
    pub fn open(drive: &'a mut Drive) -> Result<Self> {
        let root = drive.folder(ROOT_FOLDER, None)?;
        let folder = drive.folder(PAGES_FOLDER, Some(&root))?;
        Ok(Self { drive, folder })
    }
}

fn remote(file: DriveFile) -> Result<RemoteFile> {
    Ok(RemoteFile {
        checksum: file.checksum.context("o Drive não informou o MD5")?,
        id: file.id,
        name: file.name,
    })
}

impl Remote for DrivePages<'_> {
    fn list(&mut self) -> Result<Vec<RemoteFile>> {
        // Arquivos sem MD5 (documentos do Google) não são páginas.
        Ok(self
            .drive
            .list(&self.folder)?
            .into_iter()
            .filter_map(|file| remote(file).ok())
            .collect())
    }

    fn download(&mut self, id: &str) -> Result<Vec<u8>> {
        self.drive.download(id)
    }

    fn save(&mut self, id: Option<&str>, name: &str, bytes: &[u8]) -> Result<RemoteFile> {
        remote(match id {
            Some(id) => self.drive.replace(id, bytes, BINARY)?,
            None => self.drive.create(&self.folder, name, bytes, BINARY, None)?,
        })
    }
}

/// Envia as imagens e anexos de `wanted` que faltam no Drive e baixa os que
/// faltam aqui. Devolve quantos baixou.
pub fn sync_assets(
    drive: &mut Drive,
    library: &AssetLibrary,
    wanted: &HashSet<String>,
) -> Result<usize> {
    let root = drive.folder(ROOT_FOLDER, None)?;
    let folder = drive.folder(ASSETS_FOLDER, Some(&root))?;
    let remote = drive.list(&folder)?;
    let mut downloaded = 0;
    for id in wanted {
        let there = remote.iter().find(|file| &file.name == id);
        let here = library.path(id).exists();
        match (here, there) {
            (true, None) => {
                drive.upload(&folder, id, &library.path(id), BINARY)?;
            }
            (false, Some(file)) => {
                // O nome é o hash do conteúdo: confere o que chegou.
                let bytes = drive.download(&file.id)?;
                if library.import_bytes(&bytes, id)?.id != *id {
                    bail!("a imagem {id} chegou diferente do Drive");
                }
                downloaded += 1;
            }
            _ => {}
        }
    }
    Ok(downloaded)
}

/// Cria (ou atualiza, com `file`) a cópia compartilhada de uma página, como um
/// documento do Google que qualquer pessoa abre no navegador. Devolve o id e o
/// link.
pub fn share(
    drive: &mut Drive,
    file: Option<&str>,
    title: &str,
    html: &str,
    email: Option<&str>,
) -> Result<(String, String)> {
    let id = match file {
        Some(id) => drive.replace(id, html.as_bytes(), "text/html")?.id,
        None => {
            let root = drive.folder(ROOT_FOLDER, None)?;
            let folder = drive.folder(SHARED_FOLDER, Some(&root))?;
            drive
                .create(
                    &folder,
                    title,
                    html.as_bytes(),
                    "text/html",
                    Some(GOOGLE_DOC),
                )?
                .id
        }
    };
    drive.allow_reading(&id, email)?;
    let link = drive.web_link(&id)?;
    Ok((id, link))
}
