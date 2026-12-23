//! Autorização no Google: OAuth 2.0 para apps desktop, com PKCE e
//! redirecionamento para um servidor local (`http://127.0.0.1:<porta>`).
//!
//! 1. [`Authorization::start`] abre uma porta local e monta a URL de
//!    consentimento; quem chama abre essa URL no navegador.
//! 2. A pessoa entra na conta e autoriza (ou recusa) na página do Google.
//! 3. [`Authorization::finish`] recebe o redirecionamento na porta local,
//!    confere o `state` e troca o código pelos tokens.
//!
//! O escopo é só `drive.file`: o Nebula enxerga e mexe apenas nos arquivos
//! que ele mesmo criou no Drive da pessoa.

use std::{
    io::{Read as _, Write as _},
    net::{TcpListener, TcpStream},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

use anyhow::{Context as _, Result, bail};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use reqwest::blocking::Client;
use serde::Deserialize;
use sha2::{Digest as _, Sha256};

use super::{AuthorizationLost, google_error};

/// Só os arquivos criados pelo app.
pub const SCOPE: &str = "https://www.googleapis.com/auth/drive.file";

const AUTH_URL: &str = "https://accounts.google.com/o/oauth2/v2/auth";
const TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
const REVOKE_URL: &str = "https://oauth2.googleapis.com/revoke";

/// O cliente OAuth do Nebula no Google Cloud (tipo "App para computador").
/// Em apps desktop o "segredo" não é secreto (vai dentro do app); o que
/// protege a troca do código é o PKCE.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OAuthClient {
    pub id: String,
    pub secret: String,
}

impl OAuthClient {
    /// O cliente a usar, do primeiro lugar que tiver um: as variáveis
    /// `NEBULA_GOOGLE_CLIENT_ID` e `NEBULA_GOOGLE_CLIENT_SECRET` ao rodar, as
    /// mesmas na compilação, ou o arquivo local lido pelo `build.rs`. `None`
    /// se a build não tem um cliente configurado.
    pub fn configured() -> Option<Self> {
        let runtime = |name| std::env::var(name).ok();
        Self::first_of([
            (
                runtime("NEBULA_GOOGLE_CLIENT_ID"),
                runtime("NEBULA_GOOGLE_CLIENT_SECRET"),
            ),
            (
                option_env!("NEBULA_GOOGLE_CLIENT_ID").map(str::to_string),
                option_env!("NEBULA_GOOGLE_CLIENT_SECRET").map(str::to_string),
            ),
            (
                option_env!("NEBULA_GOOGLE_FILE_ID").map(str::to_string),
                option_env!("NEBULA_GOOGLE_FILE_SECRET").map(str::to_string),
            ),
        ])
    }

    /// O primeiro par com ID. O segredo vem sempre do mesmo lugar que o ID.
    fn first_of<const N: usize>(sources: [(Option<String>, Option<String>); N]) -> Option<Self> {
        sources.into_iter().find_map(|(id, secret)| {
            let id = id.unwrap_or_default().trim().to_string();
            (!id.is_empty()).then(|| Self {
                id,
                secret: secret.unwrap_or_default().trim().to_string(),
            })
        })
    }
}

/// Os tokens de uma autorização nova.
#[derive(Clone, Debug)]
pub struct Tokens {
    pub access_token: String,
    pub expires_in: Duration,
    /// Guardado no chaveiro: dá novos `access_token` sem pedir de novo.
    pub refresh_token: String,
}

/// Um token de acesso e até quando ele vale.
#[derive(Clone, Debug)]
pub struct AccessToken {
    pub token: String,
    pub expires_at: Instant,
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    #[serde(default)]
    expires_in: u64,
    #[serde(default)]
    refresh_token: Option<String>,
}

/// Uma autorização em andamento: a porta local aberta e a URL para o
/// navegador.
pub struct Authorization {
    client: OAuthClient,
    listener: TcpListener,
    redirect_uri: String,
    verifier: String,
    state: String,
    /// A página de consentimento do Google, para abrir no navegador.
    pub url: String,
}

impl Authorization {
    /// Abre a porta local e monta a URL de consentimento.
    pub fn start(client: OAuthClient) -> Result<Self> {
        let listener =
            TcpListener::bind("127.0.0.1:0").context("abrindo a porta local da autorização")?;
        listener.set_nonblocking(true)?;
        let redirect_uri = format!("http://127.0.0.1:{}", listener.local_addr()?.port());
        let verifier = random_token(32)?;
        let state = random_token(16)?;
        let url = consent_url(&client, &redirect_uri, &verifier, &state);
        Ok(Self {
            client,
            listener,
            redirect_uri,
            verifier,
            state,
            url,
        })
    }

    /// Espera o navegador voltar, por até `timeout` ou até `cancel`, e troca o
    /// código pelos tokens.
    pub fn finish(self, http: &Client, timeout: Duration, cancel: &AtomicBool) -> Result<Tokens> {
        let deadline = Instant::now() + timeout;
        let code = loop {
            if cancel.load(Ordering::Relaxed) {
                bail!("autorização cancelada");
            }
            if Instant::now() > deadline {
                bail!("o tempo para autorizar no navegador acabou");
            }
            match self.listener.accept() {
                Ok((stream, _)) => {
                    if let Some(code) = self.answer(stream)? {
                        break code;
                    }
                }
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(100));
                }
                Err(error) => return Err(error).context("esperando o navegador"),
            }
        };
        let response = http
            .post(TOKEN_URL)
            .form(&[
                ("code", code.as_str()),
                ("client_id", self.client.id.as_str()),
                ("client_secret", self.client.secret.as_str()),
                ("redirect_uri", self.redirect_uri.as_str()),
                ("grant_type", "authorization_code"),
                ("code_verifier", self.verifier.as_str()),
            ])
            .send()
            .context("falando com o Google")?;
        let tokens: TokenResponse = google_error(response)?.json()?;
        Ok(Tokens {
            access_token: tokens.access_token,
            expires_in: Duration::from_secs(tokens.expires_in),
            refresh_token: tokens
                .refresh_token
                .context("o Google não devolveu um refresh token")?,
        })
    }

    /// Responde a uma conexão na porta local. `Some(código)` quando é o
    /// redirecionamento com a autorização; `None` para outros pedidos (como o
    /// `favicon.ico`).
    fn answer(&self, mut stream: TcpStream) -> Result<Option<String>> {
        stream.set_nonblocking(false)?;
        stream.set_read_timeout(Some(Duration::from_secs(5)))?;
        let mut request = Vec::new();
        let mut buffer = [0; 2048];
        while !request.windows(4).any(|window| window == b"\r\n\r\n") && request.len() < 16_384 {
            match stream.read(&mut buffer) {
                Ok(0) | Err(_) => break,
                Ok(read) => request.extend_from_slice(&buffer[..read]),
            }
        }
        let request = String::from_utf8_lossy(&request);
        let line = request.lines().next().unwrap_or_default();
        match parse_callback(line) {
            Callback::Code { code, state } if state == self.state => {
                respond(&mut stream, "200 OK", PAGE_DONE);
                Ok(Some(code))
            }
            Callback::Code { .. } => {
                respond(&mut stream, "400 Bad Request", PAGE_FAILED);
                bail!("a resposta do Google não é desta autorização (state diferente)")
            }
            Callback::Denied(error) => {
                respond(&mut stream, "200 OK", PAGE_DENIED);
                if error == "access_denied" {
                    bail!("o acesso ao Google Drive não foi autorizado");
                }
                bail!("o Google recusou a autorização: {error}")
            }
            Callback::Other => {
                respond(&mut stream, "404 Not Found", "");
                Ok(None)
            }
        }
    }
}

/// Um `access_token` novo a partir do `refresh_token`.
pub fn refresh(http: &Client, client: &OAuthClient, refresh_token: &str) -> Result<AccessToken> {
    let response = http
        .post(TOKEN_URL)
        .form(&[
            ("client_id", client.id.as_str()),
            ("client_secret", client.secret.as_str()),
            ("refresh_token", refresh_token),
            ("grant_type", "refresh_token"),
        ])
        .send()
        .context("falando com o Google")?;
    if response.status() == reqwest::StatusCode::BAD_REQUEST {
        let body = response.text().unwrap_or_default();
        if body.contains("invalid_grant") {
            return Err(AuthorizationLost.into());
        }
        bail!("o Google recusou o token: {body}");
    }
    let tokens: TokenResponse = google_error(response)?.json()?;
    Ok(AccessToken {
        token: tokens.access_token,
        expires_at: Instant::now() + Duration::from_secs(tokens.expires_in),
    })
}

/// Revoga a autorização no Google (ao desconectar).
pub fn revoke(http: &Client, token: &str) -> Result<()> {
    let response = http
        .post(REVOKE_URL)
        .form(&[("token", token)])
        .send()
        .context("falando com o Google")?;
    google_error(response)?;
    Ok(())
}

fn consent_url(client: &OAuthClient, redirect_uri: &str, verifier: &str, state: &str) -> String {
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    let mut url = url::Url::parse(AUTH_URL).expect("URL fixa válida");
    url.query_pairs_mut()
        .append_pair("client_id", &client.id)
        .append_pair("redirect_uri", redirect_uri)
        .append_pair("response_type", "code")
        .append_pair("scope", SCOPE)
        .append_pair("code_challenge", &challenge)
        .append_pair("code_challenge_method", "S256")
        .append_pair("state", state)
        // `offline` + `consent` garantem um refresh token também ao reconectar.
        .append_pair("access_type", "offline")
        .append_pair("prompt", "consent");
    url.into()
}

/// `bytes` aleatórios em base64 para URL.
fn random_token(bytes: usize) -> Result<String> {
    let mut buffer = vec![0; bytes];
    getrandom::fill(&mut buffer)
        .map_err(|error| anyhow::anyhow!("sem números aleatórios: {error}"))?;
    Ok(URL_SAFE_NO_PAD.encode(buffer))
}

#[derive(Debug, PartialEq, Eq)]
enum Callback {
    Code { code: String, state: String },
    Denied(String),
    Other,
}

/// Lê a linha de pedido do redirecionamento (`GET /?code=…&state=… HTTP/1.1`).
fn parse_callback(request_line: &str) -> Callback {
    let mut parts = request_line.split_whitespace();
    let (Some("GET"), Some(target)) = (parts.next(), parts.next()) else {
        return Callback::Other;
    };
    let Ok(url) = url::Url::parse(&format!("http://127.0.0.1{target}")) else {
        return Callback::Other;
    };
    if url.path() != "/" {
        return Callback::Other;
    }
    let pair = |key: &str| {
        url.query_pairs()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value.into_owned())
    };
    if let Some(error) = pair("error") {
        return Callback::Denied(error);
    }
    match (pair("code"), pair("state")) {
        (Some(code), Some(state)) => Callback::Code { code, state },
        _ => Callback::Other,
    }
}

fn respond(stream: &mut TcpStream, status: &str, body: &str) {
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(response.as_bytes()).ok();
}

const PAGE_DONE: &str = "<!doctype html><meta charset=utf-8><title>Nebula</title>\
<body style=\"font-family:system-ui;background:#0E0E11;color:#E7E7EC;display:grid;\
place-items:center;height:90vh\"><div><h2>Nebula conectado ao Google Drive</h2>\
<p>Pode fechar esta aba e voltar ao app.</p></div>";

const PAGE_DENIED: &str = "<!doctype html><meta charset=utf-8><title>Nebula</title>\
<body style=\"font-family:system-ui;background:#0E0E11;color:#E7E7EC;display:grid;\
place-items:center;height:90vh\"><div><h2>Acesso não autorizado</h2>\
<p>Nada foi enviado. Pode fechar esta aba.</p></div>";

const PAGE_FAILED: &str = "<!doctype html><meta charset=utf-8><title>Nebula</title>\
<body style=\"font-family:system-ui\"><h2>Não foi possível conectar</h2>\
<p>Tente de novo pelo Nebula.</p>";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_client_comes_whole_from_the_first_source_that_has_one() {
        let pair = |id: &str, secret: &str| (Some(id.to_string()), Some(secret.to_string()));
        let found = OAuthClient::first_of([
            (None, Some("sem id".into())),
            pair(" ", "vazio, como um secret que falta no GitHub"),
            pair("id\n", "segredo"),
            pair("outro", "outro"),
        ]);
        assert_eq!(
            found,
            Some(OAuthClient {
                id: "id".into(),
                secret: "segredo".into()
            })
        );
        assert_eq!(OAuthClient::first_of([(None, None)]), None);
    }

    #[test]
    fn callbacks_are_parsed() {
        assert_eq!(
            parse_callback("GET /?state=abc&code=4%2F0Ab&scope=x HTTP/1.1"),
            Callback::Code {
                code: "4/0Ab".into(),
                state: "abc".into()
            }
        );
        assert_eq!(
            parse_callback("GET /?error=access_denied&state=abc HTTP/1.1"),
            Callback::Denied("access_denied".into())
        );
        assert_eq!(parse_callback("GET /favicon.ico HTTP/1.1"), Callback::Other);
        assert_eq!(
            parse_callback("POST /?code=1&state=2 HTTP/1.1"),
            Callback::Other
        );
        assert_eq!(parse_callback(""), Callback::Other);
    }

    #[test]
    fn the_consent_url_asks_only_for_app_files_with_pkce() {
        let client = OAuthClient {
            id: "123.apps.googleusercontent.com".into(),
            secret: String::new(),
        };
        let url = consent_url(&client, "http://127.0.0.1:5000", "verificador", "estado");
        let url = url::Url::parse(&url).unwrap();
        let pairs: std::collections::HashMap<String, String> =
            url.query_pairs().into_owned().collect();
        assert_eq!(pairs["scope"], SCOPE);
        assert_eq!(pairs["redirect_uri"], "http://127.0.0.1:5000");
        assert_eq!(pairs["code_challenge_method"], "S256");
        assert_eq!(pairs["state"], "estado");
        // RFC 7636, apêndice B.
        let rfc = consent_url(
            &client,
            "x",
            "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk",
            "s",
        );
        assert!(rfc.contains("code_challenge=E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"));
    }

    #[test]
    fn the_local_server_answers_the_redirect() {
        let client = OAuthClient {
            id: "id".into(),
            secret: String::new(),
        };
        let authorization = Authorization::start(client).unwrap();
        let port = authorization.listener.local_addr().unwrap().port();
        let state = authorization.state.clone();
        let browser = std::thread::spawn(move || {
            let mut favicon = TcpStream::connect(("127.0.0.1", port)).unwrap();
            favicon
                .write_all(b"GET /favicon.ico HTTP/1.1\r\n\r\n")
                .unwrap();
            let mut ignored = String::new();
            favicon.read_to_string(&mut ignored).unwrap();
            let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
            write!(
                stream,
                "GET /?code=abc&state={state} HTTP/1.1\r\nHost: x\r\n\r\n"
            )
            .unwrap();
            let mut page = String::new();
            stream.read_to_string(&mut page).unwrap();
            (ignored, page)
        });
        // Sem trocar o código (isso iria ao Google): só o servidor local.
        let deadline = Instant::now() + Duration::from_secs(5);
        let code = loop {
            assert!(Instant::now() < deadline, "o navegador não chegou");
            match authorization.listener.accept() {
                Ok((stream, _)) => {
                    if let Some(code) = authorization.answer(stream).unwrap() {
                        break code;
                    }
                }
                Err(_) => std::thread::sleep(Duration::from_millis(10)),
            }
        };
        assert_eq!(code, "abc");
        let (favicon, page) = browser.join().unwrap();
        assert!(favicon.starts_with("HTTP/1.1 404"));
        assert!(page.contains("Nebula conectado"), "{page}");
    }

    #[test]
    fn a_cancelled_authorization_stops_waiting() {
        let client = OAuthClient {
            id: "id".into(),
            secret: String::new(),
        };
        let authorization = Authorization::start(client).unwrap();
        let cancel = AtomicBool::new(true);
        let error = authorization
            .finish(&Client::new(), Duration::from_secs(5), &cancel)
            .unwrap_err();
        assert!(error.to_string().contains("cancelada"));
    }
}
