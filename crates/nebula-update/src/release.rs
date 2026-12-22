//! O último release no GitHub.

use std::{fmt, time::Duration};

use anyhow::{Context as _, Result};
use reqwest::blocking::Client;
use serde::Deserialize;

const LATEST: &str = "https://api.github.com/repos/guedes-jr/Rust-GPUI-Nebula/releases/latest";
/// De onde os instaladores podem vir.
const DOWNLOADS: &str = "https://github.com/guedes-jr/Rust-GPUI-Nebula/releases/download/";
const PAGES: &str = "https://github.com/guedes-jr/Rust-GPUI-Nebula/releases/";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(u32, u32, u32);

impl Version {
    /// `1.2.3` ou `v1.2.3`; versões de teste (`-beta`) não valem.
    pub fn parse(text: &str) -> Option<Self> {
        let mut parts = text.strip_prefix('v').unwrap_or(text).split('.');
        let mut number = || parts.next()?.parse().ok();
        let version = Self(number()?, number()?, number()?);
        parts.next().is_none().then_some(version)
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Installer {
    pub(crate) url: String,
    pub(crate) size: u64,
    pub(crate) sha256: String,
}

#[derive(Clone, Debug)]
pub struct Release {
    pub version: Version,
    /// A página do release, para baixar à mão.
    pub page: String,
    assets: Vec<AssetJson>,
}

impl Release {
    /// O instalador com esta extensão. `None` enquanto a CI ainda não o
    /// anexou, ou se o GitHub não publicou o hash.
    pub(crate) fn installer(&self, extension: &str) -> Option<Installer> {
        let asset = self.assets.iter().find(|asset| {
            asset.state == "uploaded"
                && asset.name.ends_with(extension)
                && asset.browser_download_url.starts_with(DOWNLOADS)
        })?;
        let sha256 = asset.digest.as_deref()?.strip_prefix("sha256:")?;
        Some(Installer {
            url: asset.browser_download_url.clone(),
            size: asset.size,
            sha256: sha256.to_ascii_lowercase(),
        })
    }
}

#[derive(Deserialize)]
struct ReleaseJson {
    tag_name: String,
    html_url: String,
    assets: Vec<AssetJson>,
}

#[derive(Clone, Debug, Deserialize)]
struct AssetJson {
    name: String,
    state: String,
    size: u64,
    digest: Option<String>,
    browser_download_url: String,
}

impl ReleaseJson {
    fn into_release(self) -> Result<Release> {
        Ok(Release {
            version: Version::parse(&self.tag_name)
                .with_context(|| format!("versão inesperada: {}", self.tag_name))?,
            page: if self.html_url.starts_with(PAGES) {
                self.html_url
            } else {
                PAGES.into()
            },
            assets: self.assets,
        })
    }
}

/// Sem limite total de tempo: o download depende da conexão da pessoa.
pub(crate) fn client() -> Result<Client> {
    Client::builder()
        .connect_timeout(Duration::from_secs(20))
        .timeout(None)
        .https_only(true)
        .user_agent(concat!("Nebula/", env!("CARGO_PKG_VERSION")))
        .build()
        .context("criando o cliente HTTP")
}

/// O último release publicado (rascunhos e pré-lançamentos ficam de fora).
pub fn latest() -> Result<Release> {
    client()?
        .get(LATEST)
        .timeout(Duration::from_secs(30))
        .header("Accept", "application/vnd.github+json")
        .send()
        .context("sem resposta do GitHub")?
        .error_for_status()
        .context("consultando os releases")?
        .json::<ReleaseJson>()
        .context("lendo o release")?
        .into_release()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_by_number() {
        let version = |text| Version::parse(text).unwrap();
        assert!(version("v0.10.0") > version("0.9.9"));
        assert_eq!(version("v1.2.3").to_string(), "1.2.3");
        for bad in ["", "1.2", "1.2.3.4", "1.2.3-beta", "vv1.2.3"] {
            assert_eq!(Version::parse(bad), None, "{bad}");
        }
    }

    fn release(url: &str, state: &str, digest: &str) -> Release {
        let json = format!(
            r#"{{"tag_name": "v0.2.0", "html_url": "https://example.com", "assets": [
                {{"name": "Nebula-0.2.0.dmg", "state": "{state}", "size": 10,
                  "digest": {digest}, "browser_download_url": "{url}"}}]}}"#
        );
        serde_json::from_str::<ReleaseJson>(&json)
            .unwrap()
            .into_release()
            .unwrap()
    }

    #[test]
    fn installers_need_the_right_origin_and_a_hash() {
        let url = format!("{DOWNLOADS}v0.2.0/Nebula-0.2.0.dmg");
        let good = release(&url, "uploaded", "\"sha256:AB\"");
        assert_eq!(good.page, PAGES, "página de outro site não é aberta");
        assert_eq!(good.installer(".dmg").unwrap().sha256, "ab");
        assert_eq!(good.installer(".AppImage"), None);
        assert_eq!(release(&url, "uploaded", "null").installer(".dmg"), None);
        assert_eq!(
            release(&url, "starter", "\"sha256:ab\"").installer(".dmg"),
            None
        );
        let elsewhere = release("https://example.com/a.dmg", "uploaded", "\"sha256:ab\"");
        assert_eq!(elsewhere.installer(".dmg"), None);
    }
}
