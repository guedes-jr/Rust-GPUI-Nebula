//! Envio dos backups ao Google Drive da pessoa, depois que ela autoriza.
//!
//! No Drive fica uma pasta "Nebula Backups" com os últimos backups do
//! workspace (os mesmos arquivos da pasta local) e uma subpasta `assets/` com
//! as imagens e anexos. Os assets têm o hash do conteúdo no nome e nunca
//! mudam: só os que ainda não estão lá são enviados, e nenhum é apagado (um
//! backup antigo pode precisar deles).

mod oauth;
mod token;

use std::{
    fmt, fs,
    path::Path,
    time::{Duration, Instant},
};

use anyhow::{Context as _, Result, bail};
use nebula_storage::AssetLibrary;
use reqwest::blocking::{Body, Client, Response};
use serde::Deserialize;
use serde_json::json;

pub use oauth::{AccessToken, Authorization, OAuthClient, SCOPE, Tokens, refresh, revoke};
pub use token::{delete_refresh_token, load_refresh_token, save_refresh_token};

use crate::local::parse_file_name;

const API: &str = "https://www.googleapis.com/drive/v3";
const UPLOAD_API: &str = "https://www.googleapis.com/upload/drive/v3";
const FOLDER_MIME: &str = "application/vnd.google-apps.folder";

/// A pasta dos backups no Drive.
pub const ROOT_FOLDER: &str = "Nebula Backups";
const ASSETS_FOLDER: &str = "assets";

/// A autorização foi revogada ou expirou: é preciso conectar de novo.
#[derive(Debug)]
pub struct AuthorizationLost;

impl fmt::Display for AuthorizationLost {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("o acesso ao Google Drive foi revogado ou expirou; conecte de novo")
    }
}

impl std::error::Error for AuthorizationLost {}

/// O cliente HTTP para o Google: sem limite total de tempo (um envio grande
/// demora), mas com limite para conectar.
pub fn http_client() -> Result<Client> {
    Client::builder()
        .connect_timeout(Duration::from_secs(20))
        .timeout(None)
        .user_agent(concat!("Nebula/", env!("CARGO_PKG_VERSION")))
        .build()
        .context("criando o cliente HTTP")
}

/// Passa respostas de sucesso; transforma as outras num erro com a mensagem
/// do Google.
pub(crate) fn google_error(response: Response) -> Result<Response> {
    let status = response.status();
    if status.is_success() {
        return Ok(response);
    }
    if status == reqwest::StatusCode::UNAUTHORIZED {
        return Err(AuthorizationLost.into());
    }
    let body = response.text().unwrap_or_default();
    let message = serde_json::from_str::<serde_json::Value>(&body)
        .ok()
        .and_then(|value| {
            let error = value.get("error")?;
            error
                .get("message")
                .or_else(|| value.get("error_description"))
                .or(Some(error))
                .and_then(|message| message.as_str().map(str::to_string))
        })
        .unwrap_or(body);
    bail!("o Google Drive respondeu {status}: {message}")
}

/// Um arquivo no Drive.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct DriveFile {
    pub id: String,
    pub name: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FileList {
    #[serde(default)]
    files: Vec<DriveFile>,
    next_page_token: Option<String>,
}

/// O Drive de uma conta já autorizada.
pub struct Drive {
    http: Client,
    client: OAuthClient,
    refresh_token: String,
    access: Option<AccessToken>,
}

impl Drive {
    pub fn new(client: OAuthClient, refresh_token: String) -> Result<Self> {
        Ok(Self {
            http: http_client()?,
            client,
            refresh_token,
            access: None,
        })
    }

    /// Um token de acesso válido, renovado quando falta menos de um minuto.
    fn bearer(&mut self) -> Result<String> {
        let fresh = self
            .access
            .as_ref()
            .is_some_and(|access| access.expires_at > Instant::now() + Duration::from_secs(60));
        if !fresh {
            self.access = Some(refresh(&self.http, &self.client, &self.refresh_token)?);
        }
        Ok(self
            .access
            .as_ref()
            .expect("acabou de ser renovado")
            .token
            .clone())
    }

    /// O e-mail da conta, para mostrar "Conectado como …".
    pub fn account_email(&mut self) -> Result<String> {
        let token = self.bearer()?;
        let response = self
            .http
            .get(format!("{API}/about"))
            .query(&[("fields", "user(emailAddress)")])
            .bearer_auth(token)
            .send()?;
        let about: serde_json::Value = google_error(response)?.json()?;
        Ok(about["user"]["emailAddress"]
            .as_str()
            .unwrap_or_default()
            .to_string())
    }

    /// A pasta `name` (dentro de `parent`, se houver), criada se não existe.
    pub fn folder(&mut self, name: &str, parent: Option<&str>) -> Result<String> {
        let mut query = format!(
            "name = '{}' and mimeType = '{FOLDER_MIME}' and trashed = false",
            escape(name)
        );
        if let Some(parent) = parent {
            query.push_str(&format!(" and '{}' in parents", escape(parent)));
        }
        if let Some(found) = self.search(&query)?.into_iter().next() {
            return Ok(found.id);
        }
        let token = self.bearer()?;
        let mut metadata = json!({ "name": name, "mimeType": FOLDER_MIME });
        if let Some(parent) = parent {
            metadata["parents"] = json!([parent]);
        }
        let response = self
            .http
            .post(format!("{API}/files"))
            .query(&[("fields", "id,name")])
            .bearer_auth(token)
            .json(&metadata)
            .send()?;
        Ok(google_error(response)?.json::<DriveFile>()?.id)
    }

    /// Os arquivos (não na lixeira) dentro de `folder`.
    pub fn list(&mut self, folder: &str) -> Result<Vec<DriveFile>> {
        self.search(&format!(
            "'{}' in parents and trashed = false",
            escape(folder)
        ))
    }

    fn search(&mut self, query: &str) -> Result<Vec<DriveFile>> {
        let mut files = Vec::new();
        let mut page: Option<String> = None;
        loop {
            let token = self.bearer()?;
            let mut request = self
                .http
                .get(format!("{API}/files"))
                .bearer_auth(token)
                .query(&[
                    ("q", query),
                    ("fields", "nextPageToken,files(id,name)"),
                    ("pageSize", "1000"),
                    ("spaces", "drive"),
                ]);
            if let Some(page) = &page {
                request = request.query(&[("pageToken", page)]);
            }
            let list: FileList = google_error(request.send()?)?.json()?;
            files.extend(list.files);
            match list.next_page_token {
                Some(next) => page = Some(next),
                None => return Ok(files),
            }
        }
    }

    /// Envia o arquivo em `path` para `folder` com o nome `name` (upload
    /// retomável: o arquivo vai direto do disco, sem passar todo pela memória).
    pub fn upload(
        &mut self,
        folder: &str,
        name: &str,
        path: &Path,
        mime: &str,
    ) -> Result<DriveFile> {
        let size = fs::metadata(path)
            .with_context(|| format!("lendo {}", path.display()))?
            .len();
        let token = self.bearer()?;
        let response = self
            .http
            .post(format!("{UPLOAD_API}/files"))
            .query(&[("uploadType", "resumable"), ("fields", "id,name")])
            .bearer_auth(&token)
            .header("X-Upload-Content-Type", mime)
            .header("X-Upload-Content-Length", size)
            .json(&json!({ "name": name, "parents": [folder] }))
            .send()?;
        let session = google_error(response)?
            .headers()
            .get(reqwest::header::LOCATION)
            .and_then(|value| value.to_str().ok())
            .context("o Google Drive não abriu o envio")?
            .to_string();
        let file = fs::File::open(path).with_context(|| format!("abrindo {}", path.display()))?;
        let response = self
            .http
            .put(session)
            .bearer_auth(&token)
            .header(reqwest::header::CONTENT_LENGTH, size)
            .body(Body::sized(file, size))
            .send()
            .with_context(|| format!("enviando {name}"))?;
        Ok(google_error(response)?.json()?)
    }

    pub fn delete(&mut self, id: &str) -> Result<()> {
        let token = self.bearer()?;
        let response = self
            .http
            .delete(format!("{API}/files/{id}"))
            .bearer_auth(token)
            .send()?;
        google_error(response)?;
        Ok(())
    }
}

/// O que um envio fez.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UploadReport {
    /// Assets novos enviados.
    pub assets_sent: usize,
    /// Backups antigos apagados do Drive.
    pub removed: usize,
}

/// Envia o backup em `backup` para a pasta [`ROOT_FOLDER`], com os assets que
/// ainda não estão no Drive, e apaga de lá os backups além dos `keep` mais
/// recentes.
pub fn upload_backup(
    drive: &mut Drive,
    backup: &Path,
    assets: &AssetLibrary,
    keep: usize,
) -> Result<UploadReport> {
    let name = backup
        .file_name()
        .and_then(|name| name.to_str())
        .context("nome de backup inválido")?;
    let root = drive.folder(ROOT_FOLDER, None)?;
    let assets_folder = drive.folder(ASSETS_FOLDER, Some(&root))?;

    let mut report = UploadReport::default();
    let remote: Vec<DriveFile> = drive.list(&assets_folder)?;
    for id in missing_assets(&assets.list(), &remote) {
        drive.upload(
            &assets_folder,
            &id,
            &assets.path(&id),
            "application/octet-stream",
        )?;
        report.assets_sent += 1;
    }
    // O backup vai depois dos assets: um backup no Drive sempre tem os
    // arquivos dele lá.
    let existing = drive.list(&root)?;
    if !existing.iter().any(|file| file.name == name) {
        drive.upload(&root, name, backup, "application/vnd.sqlite3")?;
    }
    let backups = drive.list(&root)?;
    for old in stale_backups(&backups, keep) {
        drive.delete(&old.id)?;
        report.removed += 1;
    }
    Ok(report)
}

/// Os assets locais que não estão no Drive.
fn missing_assets(local: &[String], remote: &[DriveFile]) -> Vec<String> {
    let remote: std::collections::HashSet<&str> =
        remote.iter().map(|file| file.name.as_str()).collect();
    local
        .iter()
        .filter(|id| !remote.contains(id.as_str()))
        .cloned()
        .collect()
}

/// Os backups do Drive além dos `keep` mais recentes (pelo horário no nome).
/// Outros arquivos da pasta (como a subpasta `assets`) ficam.
fn stale_backups(files: &[DriveFile], keep: usize) -> Vec<&DriveFile> {
    let mut backups: Vec<(i64, &DriveFile)> = files
        .iter()
        .filter_map(|file| Some((parse_file_name(&file.name)?, file)))
        .collect();
    backups.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.name.cmp(&a.1.name)));
    backups
        .into_iter()
        .skip(keep)
        .map(|(_, file)| file)
        .collect()
}

/// Aspas simples e barras escapadas para as consultas do Drive.
fn escape(text: &str) -> String {
    text.replace('\\', "\\\\").replace('\'', "\\'")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::local::file_name;

    fn file(name: &str) -> DriveFile {
        DriveFile {
            id: format!("id-{name}"),
            name: name.into(),
        }
    }

    #[test]
    fn only_the_newest_backups_stay_on_drive() {
        let minute = 60_000;
        let mut files: Vec<DriveFile> = (0..7).map(|i| file(&file_name(i * minute))).collect();
        files.push(file("assets"));
        files.push(file("notas.txt"));
        files.reverse();
        let stale: Vec<&str> = stale_backups(&files, 5)
            .into_iter()
            .map(|file| file.name.as_str())
            .collect();
        assert_eq!(stale, [file_name(minute), file_name(0)]);
        assert!(stale_backups(&files[..3], 5).is_empty());
    }

    #[test]
    fn only_missing_assets_are_sent() {
        let local = vec!["aa.png".to_string(), "bb.pdf".to_string(), "cc".to_string()];
        let remote = vec![file("bb.pdf"), file("zz.png")];
        assert_eq!(missing_assets(&local, &remote), ["aa.png", "cc"]);
    }

    #[test]
    fn queries_escape_quotes() {
        assert_eq!(escape("Nebula's \\ backups"), "Nebula\\'s \\\\ backups");
    }
}
