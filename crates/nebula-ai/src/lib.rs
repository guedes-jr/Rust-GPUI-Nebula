//! Conexões com IA, sem dependência de interface.
//!
//! Dois jeitos de conectar, à escolha da pessoa:
//!
//! - [`Via::App`]: o programa que ela já tem instalado (Claude Code, Codex,
//!   Gemini CLI, Antigravity), com o login que já fez nele. O Nebula só chama
//!   o programa; nunca lê nem guarda o login. Veja [`apps`].
//! - [`Via::Key`]: uma chave de API, guardada no chaveiro do sistema. Veja
//!   [`api`] e [`keys`].
//!
//! O texto das páginas vai como dado, a IA não recebe ferramentas e a resposta
//! volta como texto. Nos pedidos sobre um trecho, nada muda sem a pessoa
//! aceitar; no [`chat`], o app executa as ações pedidas e a pessoa pode desfazer.
//!
//! Tudo aqui bloqueia (processos, rede): quem usa roda numa thread à parte.

pub mod api;
pub mod apps;
pub mod chat;
pub mod keys;
pub mod organize;
pub mod tasks;

use std::{path::PathBuf, sync::atomic::AtomicBool};

use anyhow::Result;

pub use tasks::{Request, Task};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Provider {
    Claude,
    OpenAi,
    Gemini,
}

impl Provider {
    pub const ALL: [Provider; 3] = [Provider::Claude, Provider::OpenAi, Provider::Gemini];

    pub fn name(self) -> &'static str {
        match self {
            Provider::Claude => "Claude",
            Provider::OpenAi => "Codex / OpenAI",
            Provider::Gemini => "Gemini",
        }
    }

    /// Identificador guardado nas configurações.
    pub fn id(self) -> &'static str {
        match self {
            Provider::Claude => "claude",
            Provider::OpenAi => "openai",
            Provider::Gemini => "gemini",
        }
    }

    pub fn parse(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|provider| provider.id() == id)
    }

    /// O modelo usado com chave de API, se a pessoa não escolher outro.
    pub fn default_model(self) -> &'static str {
        match self {
            Provider::Claude => "claude-opus-5-6",
            Provider::OpenAi => "gpt-6.3-astra",
            Provider::Gemini => "gemini-3.8-flash",
        }
    }

    /// Onde criar uma chave de API.
    pub fn keys_page(self) -> &'static str {
        match self {
            Provider::Claude => "https://platform.claude.com/settings/keys",
            Provider::OpenAi => "https://platform.openai.com/api-keys",
            Provider::Gemini => "https://aistudio.google.com/api-keys",
        }
    }
}

/// Como falar com o provedor.
#[derive(Clone, PartialEq, Eq)]
pub enum Via {
    App {
        program: PathBuf,
        /// A pasta de configuração, para quem usa mais de uma conta no Claude
        /// Code (`CLAUDE_CONFIG_DIR`).
        profile: Option<PathBuf>,
    },
    Key(String),
}

#[derive(Clone, PartialEq, Eq)]
pub struct Connection {
    pub provider: Provider,
    pub via: Via,
    /// `None` usa o padrão (do app instalado, ou [`Provider::default_model`]).
    pub model: Option<String>,
}

/// Manda o pedido e espera a resposta em texto. `cancel` encerra o programa;
/// numa chamada de API, só vale antes de ela começar.
pub fn ask(connection: &Connection, request: &Request, cancel: &AtomicBool) -> Result<String> {
    let model = connection
        .model
        .as_deref()
        .filter(|model| !model.is_empty());
    let answer = match &connection.via {
        Via::App { program, profile } => {
            apps::ask(program, profile.as_deref(), model, request, cancel)?
        }
        Via::Key(key) => {
            let model = model.unwrap_or(connection.provider.default_model());
            api::ask(connection.provider, key, model, request)?
        }
    };
    let answer = answer.trim();
    if answer.is_empty() {
        anyhow::bail!("a IA respondeu vazio");
    }
    Ok(answer.to_string())
}
