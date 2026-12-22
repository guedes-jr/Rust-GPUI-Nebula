//! Busca de fotos no Unsplash, pelas regras da API deles: as imagens vêm
//! sempre dos endereços que a API devolve (nada de cópia própria), quem
//! fotografou recebe crédito com link, e usar uma foto avisa o endpoint de
//! download.
//!
//! A chave de acesso precisa ficar em segredo, então não vai na build: quem
//! usa cola a sua, que fica no chaveiro do sistema.

use std::{io::Read as _, time::Duration};

use anyhow::{Context as _, Result, bail};
use reqwest::{StatusCode, Url, blocking::Client};
use serde::Deserialize;

const API: &str = "https://api.unsplash.com";
const PER_PAGE: &str = "12";
/// Maior imagem aceita.
const MAX_IMAGE_SIZE: u64 = 20 * 1024 * 1024;
/// Identifica o app nos links para o Unsplash (exigido por eles).
const UTM: &str = "utm_source=nebula&utm_medium=referral";

/// Onde se cria a chave de acesso.
pub const KEYS_PAGE: &str = "https://unsplash.com/oauth/applications";
pub const HOME_PAGE: &str = "https://unsplash.com/?utm_source=nebula&utm_medium=referral";

const SERVICE: &str = "dev.nebula.Nebula";
const ACCOUNT: &str = "unsplash";

/// Uma foto do Unsplash usada como capa: o que é preciso para mostrar a
/// imagem e o crédito.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CoverPhoto {
    pub image_url: String,
    pub author: String,
    pub author_url: String,
}

impl CoverPhoto {
    /// Uma linha por campo.
    pub fn encode(&self) -> String {
        let line = |text: &str| text.replace(['\n', '\r'], " ");
        format!(
            "{}\n{}\n{}",
            line(&self.image_url),
            line(&self.author),
            line(&self.author_url)
        )
    }

    /// `None` se faltar algo ou os links não forem do Unsplash (um workspace
    /// de outra pessoa não faz o app acessar outros sites).
    pub fn decode(text: &str) -> Option<Self> {
        let mut lines = text.lines();
        let photo = Self {
            image_url: lines.next()?.into(),
            author: lines.next()?.into(),
            author_url: lines.next()?.into(),
        };
        (is_unsplash(&photo.image_url) && is_unsplash(&photo.author_url)).then_some(photo)
    }
}

/// Um resultado da busca.
#[derive(Clone, Debug)]
pub struct Found {
    pub cover: CoverPhoto,
    pub thumb_url: String,
    /// Endpoint que conta o uso da foto.
    pub download_location: String,
}

#[derive(Clone, Debug)]
pub struct Page {
    pub photos: Vec<Found>,
    pub total_pages: u32,
}

#[derive(Deserialize)]
struct SearchResponse {
    total_pages: u32,
    results: Vec<PhotoJson>,
}

#[derive(Deserialize)]
struct PhotoJson {
    urls: Urls,
    links: PhotoLinks,
    user: User,
}

#[derive(Deserialize)]
struct Urls {
    raw: String,
    small: String,
}

#[derive(Deserialize)]
struct PhotoLinks {
    download_location: String,
}

#[derive(Deserialize)]
struct User {
    name: String,
    links: UserLinks,
}

#[derive(Deserialize)]
struct UserLinks {
    html: String,
}

fn is_unsplash(url: &str) -> bool {
    Url::parse(url).is_ok_and(|url| {
        url.scheme() == "https"
            && url
                .host_str()
                .is_some_and(|host| host == "unsplash.com" || host.ends_with(".unsplash.com"))
    })
}

fn with_params(url: &str, params: &str) -> String {
    let separator = if url.contains('?') { '&' } else { '?' };
    format!("{url}{separator}{params}")
}

impl SearchResponse {
    fn into_page(self) -> Page {
        let photos = self
            .results
            .into_iter()
            .map(|photo| Found {
                cover: CoverPhoto {
                    // Os parâmetros que já vêm na URL (`ixid`) precisam ficar.
                    image_url: with_params(&photo.urls.raw, "w=1920&fit=max&q=80&fm=jpg"),
                    author: photo.user.name,
                    author_url: with_params(&photo.user.links.html, UTM),
                },
                thumb_url: photo.urls.small,
                download_location: photo.links.download_location,
            })
            .filter(|found| {
                is_unsplash(&found.cover.image_url)
                    && is_unsplash(&found.cover.author_url)
                    && is_unsplash(&found.thumb_url)
            })
            .collect();
        Page {
            photos,
            total_pages: self.total_pages,
        }
    }
}

fn client() -> Result<Client> {
    Client::builder()
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(60))
        .user_agent(concat!("Nebula/", env!("CARGO_PKG_VERSION")))
        .build()
        .context("criando o cliente HTTP")
}

/// A chave não vai para outros sites: redirecionamentos não são seguidos.
fn api_client() -> Result<Client> {
    Client::builder()
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(30))
        .redirect(reqwest::redirect::Policy::none())
        .user_agent(concat!("Nebula/", env!("CARGO_PKG_VERSION")))
        .build()
        .context("criando o cliente HTTP")
}

/// Busca fotos na horizontal. `page` começa em 1.
pub fn search(key: &str, query: &str, page: u32) -> Result<Page> {
    let response = api_client()?
        .get(format!("{API}/search/photos"))
        .query(&[
            ("query", query),
            ("page", &page.to_string()),
            ("per_page", PER_PAGE),
            ("orientation", "landscape"),
            ("content_filter", "high"),
        ])
        .header("Authorization", format!("Client-ID {key}"))
        .header("Accept-Version", "v1")
        .send()
        .context("sem resposta do Unsplash")?;
    match response.status() {
        status if status.is_success() => {}
        StatusCode::UNAUTHORIZED => bail!("o Unsplash recusou a chave de acesso"),
        StatusCode::FORBIDDEN | StatusCode::TOO_MANY_REQUESTS => {
            bail!("limite de buscas por hora do Unsplash atingido; tente mais tarde")
        }
        status => bail!("o Unsplash respondeu {status}"),
    }
    Ok(response
        .json::<SearchResponse>()
        .context("lendo a resposta do Unsplash")?
        .into_page())
}

/// Avisa o Unsplash que a foto foi usada (conta para quem fotografou).
pub fn track_download(key: &str, download_location: &str) -> Result<()> {
    // A chave vai junto: só para a API mesmo.
    if !download_location.starts_with(&format!("{API}/")) {
        bail!("endereço de download inesperado");
    }
    api_client()?
        .get(download_location)
        .header("Authorization", format!("Client-ID {key}"))
        .header("Accept-Version", "v1")
        .send()?
        .error_for_status()?;
    Ok(())
}

/// Baixa uma imagem do Unsplash.
pub fn fetch_image(url: &str) -> Result<Vec<u8>> {
    fetch_with(&client()?, url)
}

/// Baixa várias ao mesmo tempo, na mesma ordem.
pub fn fetch_images(urls: &[String]) -> Result<Vec<Result<Vec<u8>>>> {
    let client = client()?;
    Ok(std::thread::scope(|scope| {
        let threads: Vec<_> = urls
            .iter()
            .map(|url| scope.spawn(|| fetch_with(&client, url)))
            .collect();
        threads
            .into_iter()
            .map(|thread| {
                thread
                    .join()
                    .unwrap_or_else(|_| bail!("o download parou no meio"))
            })
            .collect()
    }))
}

fn fetch_with(client: &Client, url: &str) -> Result<Vec<u8>> {
    if !is_unsplash(url) {
        bail!("a imagem não é do Unsplash");
    }
    let response = client.get(url).send()?.error_for_status()?;
    let mut bytes = Vec::new();
    response.take(MAX_IMAGE_SIZE + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_IMAGE_SIZE {
        bail!("imagem grande demais");
    }
    Ok(bytes)
}

fn entry() -> Result<keyring::Entry> {
    keyring::Entry::new(SERVICE, ACCOUNT).context("abrindo o chaveiro do sistema")
}

pub fn save_key(key: &str) -> Result<()> {
    entry()?
        .set_password(key)
        .context("guardando a chave do Unsplash no chaveiro do sistema")
}

/// A chave de `NEBULA_UNSPLASH_ACCESS_KEY` (desenvolvimento) ou do chaveiro.
pub fn load_key() -> Result<Option<String>> {
    if let Ok(key) = std::env::var("NEBULA_UNSPLASH_ACCESS_KEY")
        && !key.trim().is_empty()
    {
        return Ok(Some(key.trim().to_string()));
    }
    match entry()?.get_password() {
        Ok(key) => Ok(Some(key)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(error) => Err(error).context("lendo a chave do Unsplash no chaveiro do sistema"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RESPONSE: &str = r#"{"total": 2, "total_pages": 7, "results": [
        {"id": "a", "urls": {"raw": "https://images.unsplash.com/photo-1?ixid=abc&ixlib=rb",
                             "small": "https://images.unsplash.com/photo-1?w=400"},
         "links": {"download_location": "https://api.unsplash.com/photos/a/download?ixid=abc"},
         "user": {"name": "Ana Lima", "links": {"html": "https://unsplash.com/@ana"}}},
        {"id": "b", "urls": {"raw": "https://example.com/x", "small": "https://example.com/y"},
         "links": {"download_location": "https://example.com/d"},
         "user": {"name": "X", "links": {"html": "https://example.com"}}}
    ]}"#;

    #[test]
    fn reads_the_search_response() {
        let page = serde_json::from_str::<SearchResponse>(RESPONSE)
            .unwrap()
            .into_page();
        assert_eq!(page.total_pages, 7);
        assert_eq!(page.photos.len(), 1, "só endereços do Unsplash");
        let cover = &page.photos[0].cover;
        assert!(cover.image_url.contains("ixid=abc") && cover.image_url.contains("&w=1920"));
        assert_eq!(
            cover.author_url,
            "https://unsplash.com/@ana?utm_source=nebula&utm_medium=referral"
        );
        assert_eq!(CoverPhoto::decode(&cover.encode()).as_ref(), Some(cover));
    }

    #[test]
    fn other_sites_are_refused() {
        for url in [
            "http://images.unsplash.com/a",
            "https://unsplash.com.evil.dev/a",
            "https://evilunsplash.com/a",
            "file:///etc/passwd",
        ] {
            assert!(!is_unsplash(url), "{url}");
            assert!(fetch_image(url).is_err());
            assert!(CoverPhoto::decode(&format!("{url}\nA\nhttps://unsplash.com/@a")).is_none());
        }
        assert!(track_download("chave", "https://api.unsplash.com.evil.dev/x").is_err());
        assert!(CoverPhoto::decode("https://images.unsplash.com/a").is_none());
    }
}
