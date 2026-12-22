//! As chaves de API no chaveiro do sistema: nunca no arquivo do workspace, que
//! vai para os backups.

use anyhow::{Context as _, Result};

use crate::Provider;

const SERVICE: &str = "dev.nebula.Nebula";

fn entry(provider: Provider) -> Result<keyring::Entry> {
    keyring::Entry::new(SERVICE, &format!("ai-{}", provider.id()))
        .context("abrindo o chaveiro do sistema")
}

pub fn save(provider: Provider, key: &str) -> Result<()> {
    entry(provider)?
        .set_password(key)
        .context("guardando a chave no chaveiro do sistema")
}

pub fn load(provider: Provider) -> Result<Option<String>> {
    match entry(provider)?.get_password() {
        Ok(key) => Ok(Some(key)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(error) => Err(error).context("lendo a chave no chaveiro do sistema"),
    }
}

pub fn delete(provider: Provider) -> Result<()> {
    match entry(provider)?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(error) => Err(error).context("apagando a chave do chaveiro do sistema"),
    }
}
