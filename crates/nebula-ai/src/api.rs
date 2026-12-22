//! As APIs, com a chave da pessoa: o SDK oficial para o Claude e HTTP para as
//! outras (que não têm SDK oficial em Rust).

use std::time::Duration;

use anthropic::{
    ApiErrorKind, CallError, Client,
    types::{
        beta::messages::{
            BetaEffortLevel, BetaFallbacksParam, BetaMessageParam, BetaOutputConfig,
            BetaStopReason, MessageCreateParams,
        },
        models::ModelListParams,
    },
};
use anyhow::{Context as _, Result, anyhow, bail};
use serde_json::{Value, json};

use crate::{Provider, Request};

const OPENAI: &str = "https://api.openai.com/v1";
const GEMINI: &str = "https://generativelanguage.googleapis.com/v1beta";
/// Maior resposta: um documento longo cabe folgado.
const MAX_TOKENS: i64 = 16_000;
const TIMEOUT: Duration = Duration::from_secs(10 * 60);

pub(crate) fn ask(provider: Provider, key: &str, model: &str, request: &Request) -> Result<String> {
    match provider {
        Provider::Claude => run(claude(key, model, request)),
        Provider::OpenAi => {
            let response = http()?
                .post(format!("{OPENAI}/responses"))
                .bearer_auth(key)
                .json(&json!({
                    "model": model,
                    "instructions": request.system,
                    "input": request.prompt,
                    "max_output_tokens": MAX_TOKENS,
                    // As páginas da pessoa não ficam guardadas lá.
                    "store": false,
                }))
                .send()
                .context("falando com a OpenAI")?;
            openai_text(&success(response)?)
        }
        Provider::Gemini => {
            let response = http()?
                .post(format!("{GEMINI}/models/{model}:generateContent"))
                .header("x-goog-api-key", key)
                .json(&json!({
                    "systemInstruction": { "parts": [{ "text": request.system }] },
                    "contents": [{ "role": "user", "parts": [{ "text": request.prompt }] }],
                    "generationConfig": { "maxOutputTokens": MAX_TOKENS },
                }))
                .send()
                .context("falando com o Gemini")?;
            gemini_text(&success(response)?)
        }
    }
}

/// Confere a chave listando os modelos (não gera texto, não é cobrado).
pub fn check_key(provider: Provider, key: &str) -> Result<()> {
    let request = match provider {
        Provider::Claude => {
            return run(async {
                let client = Client::new(key).context("preparando o acesso ao Claude")?;
                client
                    .models()
                    .list(ModelListParams::default())
                    .await
                    .map(|_| ())
                    .map_err(claude_error)
            });
        }
        Provider::OpenAi => http()?.get(format!("{OPENAI}/models")).bearer_auth(key),
        Provider::Gemini => http()?
            .get(format!("{GEMINI}/models"))
            .header("x-goog-api-key", key),
    };
    success(request.send().context("conferindo a chave")?)?;
    Ok(())
}

fn run<T>(work: impl Future<Output = Result<T>>) -> Result<T> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("preparando a chamada")?
        .block_on(work)
}

async fn claude(key: &str, model: &str, request: &Request) -> Result<String> {
    let client = Client::new(key).context("preparando o acesso ao Claude")?;
    // Se o filtro de segurança do modelo recusar por engano, a própria API
    // tenta com outro modelo do Claude.
    let params = MessageCreateParams::new(
        model,
        [BetaMessageParam::user(request.prompt.as_str())],
        MAX_TOKENS,
    )
    .system(request.system.as_str())
    .output_config(BetaOutputConfig::new().effort(BetaEffortLevel::Medium))
    .add_beta("server-side-fallback-2026-07-01")
    .fallbacks(BetaFallbacksParam::Default);
    let message = client
        .beta()
        .messages()
        .create(params)
        .await
        .map_err(claude_error)?;
    match message.stop_reason {
        Some(BetaStopReason::Refusal) => bail!("o Claude recusou este pedido"),
        Some(BetaStopReason::MaxTokens) => bail!(TOO_LONG),
        _ => Ok(message.text().to_string()),
    }
}

const TOO_LONG: &str = "a resposta ficou longa demais e foi cortada; peça algo menor";

fn claude_error(error: CallError) -> anyhow::Error {
    if let CallError::Api(api) = &error {
        match api.kind() {
            ApiErrorKind::Authentication => return anyhow!("a chave não foi aceita"),
            ApiErrorKind::RateLimit => {
                return anyhow!("limite de uso atingido; tente daqui a pouco");
            }
            _ => {}
        }
    }
    anyhow!("o Claude respondeu com erro: {error}")
}

fn http() -> Result<reqwest::blocking::Client> {
    reqwest::blocking::Client::builder()
        .connect_timeout(Duration::from_secs(20))
        .timeout(TIMEOUT)
        .user_agent(concat!("Nebula/", env!("CARGO_PKG_VERSION")))
        .build()
        .context("criando o cliente HTTP")
}

fn success(response: reqwest::blocking::Response) -> Result<Value> {
    let status = response.status();
    let body = response.text().context("lendo a resposta")?;
    if status.is_success() {
        return serde_json::from_str(&body).context("a resposta não é JSON");
    }
    match status.as_u16() {
        401 | 403 => bail!("a chave não foi aceita"),
        429 => bail!("limite de uso ou de créditos atingido; tente daqui a pouco"),
        _ => {}
    }
    let message = serde_json::from_str::<Value>(&body)
        .ok()
        .and_then(|value| value["error"]["message"].as_str().map(str::to_string))
        .unwrap_or_else(|| body.chars().take(200).collect());
    bail!("o serviço respondeu {status}: {message}")
}

/// O texto de uma resposta da Responses API: os `output_text` das mensagens.
fn openai_text(response: &Value) -> Result<String> {
    if response["status"] == "incomplete" {
        bail!(TOO_LONG);
    }
    let mut text = String::new();
    for item in response["output"].as_array().into_iter().flatten() {
        if item["type"] != "message" {
            continue;
        }
        for part in item["content"].as_array().into_iter().flatten() {
            match part["type"].as_str() {
                Some("output_text") => text.push_str(part["text"].as_str().unwrap_or_default()),
                Some("refusal") => bail!("a OpenAI recusou este pedido"),
                _ => {}
            }
        }
    }
    Ok(text)
}

fn gemini_text(response: &Value) -> Result<String> {
    if !response["promptFeedback"]["blockReason"].is_null() {
        bail!("o Gemini recusou este pedido");
    }
    let candidate = &response["candidates"][0];
    match candidate["finishReason"].as_str() {
        None | Some("STOP") => {}
        Some("MAX_TOKENS") => bail!(TOO_LONG),
        Some(reason) => bail!("o Gemini parou antes do fim ({reason})"),
    }
    Ok(candidate["content"]["parts"]
        .as_array()
        .into_iter()
        .flatten()
        // As partes marcadas como `thought` são raciocínio, não resposta.
        .filter(|part| part["thought"] != true)
        .filter_map(|part| part["text"].as_str())
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_openai_answers() {
        let response = json!({ "status": "completed", "output": [
            { "type": "reasoning", "summary": [] },
            { "type": "message", "content": [{ "type": "output_text", "text": "Olá" }] },
        ]});
        assert_eq!(openai_text(&response).unwrap(), "Olá");
        assert!(openai_text(&json!({ "status": "incomplete" })).is_err());
        let refusal = json!({ "output": [{ "type": "message",
            "content": [{ "type": "refusal", "refusal": "não" }] }]});
        assert!(openai_text(&refusal).is_err());
    }

    #[test]
    fn reads_gemini_answers() {
        let response = json!({ "candidates": [{ "finishReason": "STOP", "content": { "parts": [
            { "text": "pensando", "thought": true }, { "text": "Olá" }, { "text": "!" },
        ]}}]});
        assert_eq!(gemini_text(&response).unwrap(), "Olá!");
        assert!(gemini_text(&json!({ "promptFeedback": { "blockReason": "SAFETY" } })).is_err());
        assert!(gemini_text(&json!({ "candidates": [{ "finishReason": "MAX_TOKENS" }] })).is_err());
    }
}
