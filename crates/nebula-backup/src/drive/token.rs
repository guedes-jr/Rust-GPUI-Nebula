//! O refresh token do Google fica no chaveiro do sistema (Keychain no macOS,
//! Secret Service no Linux), nunca no arquivo do workspace: o workspace vai
//! para os backups, o token não.

use anyhow::{Context as _, Result};

const SERVICE: &str = "dev.nebula.Nebula";
const ACCOUNT: &str = "google-drive";

fn entry() -> Result<keyring::Entry> {
    keyring::Entry::new(SERVICE, ACCOUNT).context("abrindo o chaveiro do sistema")
}

/// Guarda o token (substitui o anterior).
pub fn save_refresh_token(token: &str) -> Result<()> {
    entry()?
        .set_password(token)
        .context("guardando o token do Google no chaveiro do sistema")
}

/// O token guardado, se houver.
pub fn load_refresh_token() -> Result<Option<String>> {
    match entry()?.get_password() {
        Ok(token) => Ok(Some(token)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(error) => Err(error).context("lendo o token do Google no chaveiro do sistema"),
    }
}

/// Apaga o token (ao desconectar). Sem token, não faz nada.
pub fn delete_refresh_token() -> Result<()> {
    match entry()?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(error) => Err(error).context("apagando o token do Google do chaveiro do sistema"),
    }
}
