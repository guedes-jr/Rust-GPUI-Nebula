//! Os programas de IA já instalados no computador.
//!
//! O pedido vai pela entrada padrão, numa pasta vazia, sem ferramentas (ou só
//! leitura, onde não dá para desligar) e sem guardar a conversa.

use std::{
    ffi::OsString,
    io::{Read, Write as _},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

use anyhow::{Context as _, Result, bail};
use serde_json::Value;

use crate::{Provider, Request};

const TIMEOUT: Duration = Duration::from_secs(10 * 60);
/// O maior pedido que cabe num argumento de linha de comando no Linux.
const MAX_ARGUMENT: usize = 120_000;

/// Um programa encontrado.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Installed {
    pub provider: Provider,
    /// "Claude Code", "Codex"…
    pub name: &'static str,
    pub program: PathBuf,
    /// Contas do Claude Code: (nome, pasta de configuração). Só com mais de uma.
    pub profiles: Vec<(String, Option<PathBuf>)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    ClaudeCode,
    Codex,
    GeminiCli,
    Antigravity,
}

const PROGRAMS: [(&str, Kind, Provider, &str); 4] = [
    ("claude", Kind::ClaudeCode, Provider::Claude, "Claude Code"),
    ("codex", Kind::Codex, Provider::OpenAi, "Codex"),
    ("gemini", Kind::GeminiCli, Provider::Gemini, "Gemini CLI"),
    ("agy", Kind::Antigravity, Provider::Gemini, "Antigravity"),
];

fn kind_of(program: &Path) -> Option<Kind> {
    let name = program.file_name()?.to_str()?;
    PROGRAMS
        .iter()
        .find(|(command, ..)| *command == name)
        .map(|(_, kind, ..)| *kind)
}

/// As pastas onde procurar. Um app aberto pelo Finder recebe um PATH mínimo,
/// então os lugares comuns de instalação entram também.
fn search_path() -> Vec<PathBuf> {
    let mut folders: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|path| std::env::split_paths(&path).collect())
        .unwrap_or_default();
    if let Some(home) = dirs::home_dir() {
        for folder in [
            ".local/bin",
            ".claude/local",
            ".npm-global/bin",
            ".bun/bin",
            ".volta/bin",
            ".cargo/bin",
            "bin",
        ] {
            folders.push(home.join(folder));
        }
        // nvm: uma pasta por versão do Node, a mais nova primeiro.
        if let Ok(versions) = std::fs::read_dir(home.join(".nvm/versions/node")) {
            let mut versions: Vec<PathBuf> = versions.flatten().map(|entry| entry.path()).collect();
            versions.sort();
            folders.extend(versions.into_iter().rev().map(|path| path.join("bin")));
        }
    }
    for folder in ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin"] {
        folders.push(folder.into());
    }
    let mut seen = std::collections::HashSet::new();
    folders.retain(|folder| folder.is_absolute() && seen.insert(folder.clone()));
    folders
}

/// Os programas de IA instalados.
pub fn installed() -> Vec<Installed> {
    let folders = search_path();
    PROGRAMS
        .iter()
        .filter_map(|(command, kind, provider, name)| {
            let program = folders
                .iter()
                .map(|folder| folder.join(command))
                .find(|path| path.is_file())?;
            Some(Installed {
                provider: *provider,
                name,
                program,
                profiles: match (kind, dirs::home_dir()) {
                    (Kind::ClaudeCode, Some(home)) => claude_profiles(&home),
                    _ => Vec::new(),
                },
            })
        })
        .collect()
}

/// Quem usa várias contas no Claude Code tem uma pasta `~/.claude-<nome>` para
/// cada uma.
fn claude_profiles(home: &Path) -> Vec<(String, Option<PathBuf>)> {
    let Ok(entries) = std::fs::read_dir(home) else {
        return Vec::new();
    };
    let mut profiles: Vec<(String, Option<PathBuf>)> = entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let name = name.strip_prefix(".claude-")?.to_string();
            let path = entry.path();
            // Só pastas que o Claude Code já usou.
            path.join(".claude.json")
                .is_file()
                .then_some((name, Some(path)))
        })
        .collect();
    if profiles.is_empty() {
        return profiles;
    }
    profiles.sort();
    profiles.insert(0, ("Padrão".into(), None));
    profiles
}

/// Os argumentos, e o que mandar pela entrada padrão.
fn arguments(kind: Kind, model: Option<&str>, request: &Request) -> Result<(Vec<String>, String)> {
    let together = format!("{}\n\n{}", request.system, request.prompt);
    let mut args: Vec<String> = Vec::new();
    let mut add = |list: &[&str]| args.extend(list.iter().map(|arg| arg.to_string()));
    let input = match kind {
        Kind::ClaudeCode => {
            add(&["-p", "--output-format", "json", "--no-session-persistence"]);
            // Sem ferramentas e sem os plugins, hooks e MCPs da pessoa.
            add(&["--safe-mode", "--strict-mcp-config", "--tools", ""]);
            add(&["--system-prompt", &request.system]);
            request.prompt.clone()
        }
        Kind::Codex => {
            add(&["exec", "--ephemeral", "--skip-git-repo-check"]);
            add(&["--ignore-user-config", "--sandbox", "read-only"]);
            together
        }
        Kind::GeminiCli => {
            add(&[
                "--output-format",
                "json",
                "--approval-mode",
                "plan",
                "--skip-trust",
            ]);
            // O texto de --prompt entra depois da entrada padrão.
            add(&["--prompt", "Responda ao pedido acima."]);
            together
        }
        Kind::Antigravity => {
            if together.len() > MAX_ARGUMENT {
                bail!("texto grande demais para o Antigravity; use uma chave de API");
            }
            add(&["--output-format", "json", "--sandbox", "-p", &together]);
            String::new()
        }
    };
    if let Some(model) = model {
        add(&["--model", model]);
    }
    if kind == Kind::Codex {
        add(&["-"]);
    }
    Ok((args, input))
}

pub(crate) fn ask(
    program: &Path,
    profile: Option<&Path>,
    model: Option<&str>,
    request: &Request,
    cancel: &AtomicBool,
) -> Result<String> {
    let kind = kind_of(program).context("programa de IA desconhecido")?;
    let (args, input) = arguments(kind, model, request)?;
    let folder = std::env::temp_dir().join("nebula-ia");
    std::fs::create_dir_all(&folder).context("criando a pasta temporária")?;

    let mut command = Command::new(program);
    command
        .args(args)
        .current_dir(folder)
        .env("PATH", child_path(program))
        // O Nebula pode ter sido aberto de dentro de uma sessão do Claude Code.
        .env_remove("CLAUDECODE");
    if let Some(profile) = profile {
        command.env("CLAUDE_CONFIG_DIR", profile);
    } else if kind == Kind::ClaudeCode {
        command.env_remove("CLAUDE_CONFIG_DIR");
    }
    let (ok, stdout, stderr) = run(command, input, cancel)?;
    read_answer(kind, ok, &stdout, &stderr)
}

/// Os programas em Node procuram o `node` no PATH.
fn child_path(program: &Path) -> OsString {
    let folders = program
        .parent()
        .map(Path::to_path_buf)
        .into_iter()
        .chain(search_path());
    std::env::join_paths(folders).unwrap_or_else(|_| std::env::var_os("PATH").unwrap_or_default())
}

/// Roda o programa até o fim, o prazo ou o cancelamento.
fn run(mut command: Command, input: String, cancel: &AtomicBool) -> Result<(bool, String, String)> {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("abrindo o programa de IA")?;
    // Cada ponta numa thread: um cano cheio travaria os dois lados.
    let mut stdin = child.stdin.take().context("sem entrada padrão")?;
    let writer = std::thread::spawn(move || {
        stdin.write_all(input.as_bytes()).ok();
    });
    fn reader(mut pipe: impl Read + Send + 'static) -> std::thread::JoinHandle<String> {
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            pipe.read_to_end(&mut bytes).ok();
            String::from_utf8_lossy(&bytes).into_owned()
        })
    }
    let stdout = reader(child.stdout.take().context("sem saída padrão")?);
    let stderr = reader(child.stderr.take().context("sem saída de erros")?);

    let deadline = Instant::now() + TIMEOUT;
    let status = loop {
        if let Some(status) = child.try_wait().context("esperando o programa de IA")? {
            break status;
        }
        let cancelled = cancel.load(Ordering::Relaxed);
        if cancelled || Instant::now() > deadline {
            child.kill().ok();
            child.wait().ok();
            if cancelled {
                bail!("cancelado");
            }
            bail!("a IA demorou demais para responder");
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    writer.join().ok();
    Ok((
        status.success(),
        stdout.join().unwrap_or_default(),
        stderr.join().unwrap_or_default(),
    ))
}

fn read_answer(kind: Kind, ok: bool, stdout: &str, stderr: &str) -> Result<String> {
    let json: Option<Value> = serde_json::from_str(stdout.trim()).ok();
    let field = |name: &str| {
        json.as_ref()
            .and_then(|json| json[name].as_str())
            .map(str::to_string)
    };
    let (answer, failed) = match kind {
        Kind::ClaudeCode => (
            field("result"),
            json.as_ref().is_some_and(|json| json["is_error"] == true),
        ),
        Kind::Codex => (Some(stdout.to_string()), false),
        Kind::GeminiCli => (
            field("response"),
            json.as_ref().is_some_and(|json| !json["error"].is_null()),
        ),
        Kind::Antigravity => (
            field("response"),
            field("status").is_some_and(|status| status != "SUCCESS"),
        ),
    };
    if ok
        && !failed
        && let Some(answer) = answer
    {
        return Ok(answer);
    }
    // A explicação vem no JSON (quando há) ou no fim da saída de erros.
    let explanation = field("result")
        .or_else(|| {
            let error = &json.as_ref()?["error"];
            error["message"]
                .as_str()
                .or(error.as_str())
                .map(str::to_string)
        })
        .filter(|text| !text.trim().is_empty())
        .or_else(|| {
            let line = stderr.lines().rev().find(|line| !line.trim().is_empty())?;
            Some(line.trim().to_string())
        })
        .unwrap_or_else(|| "o programa fechou sem explicar".into());
    let explanation: String = explanation.chars().take(300).collect();
    let name = PROGRAMS
        .iter()
        .find(|(_, other, ..)| *other == kind)
        .map_or("IA", |(.., name)| *name);
    bail!("{name}: {explanation}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request() -> Request {
        Request {
            system: "sistema".into(),
            prompt: "pedido".into(),
        }
    }

    #[test]
    fn page_text_goes_through_stdin_without_tools() {
        let (args, input) = arguments(Kind::ClaudeCode, Some("opus"), &request()).unwrap();
        let tools = args.iter().position(|arg| arg == "--tools").unwrap();
        assert_eq!(args[tools + 1], "");
        assert_eq!(input, "pedido");
        assert!(!args.contains(&"pedido".to_string()));
        assert_eq!(args.last().unwrap(), "opus");

        let (args, input) = arguments(Kind::Codex, None, &request()).unwrap();
        assert!(args.contains(&"read-only".to_string()));
        assert_eq!(args.last().unwrap(), "-");
        assert!(input.contains("sistema") && input.contains("pedido"));

        let big = Request {
            prompt: "x".repeat(MAX_ARGUMENT + 1),
            ..request()
        };
        assert!(arguments(Kind::Antigravity, None, &big).is_err());
    }

    #[test]
    fn reads_answers_and_explains_failures() {
        let read = |kind, ok, out: &str, err: &str| {
            read_answer(kind, ok, out, err).map_err(|error| error.to_string())
        };
        assert_eq!(
            read(
                Kind::ClaudeCode,
                true,
                r#"{"is_error":false,"result":"oi"}"#,
                ""
            )
            .unwrap(),
            "oi"
        );
        let error = read(
            Kind::ClaudeCode,
            false,
            r#"{"is_error":true,"result":"Please run /login"}"#,
            "",
        );
        assert_eq!(error.unwrap_err(), "Claude Code: Please run /login");
        assert_eq!(
            read(Kind::GeminiCli, true, r#"{"response":"oi"}"#, "").unwrap(),
            "oi"
        );
        let error = read(Kind::Codex, false, "", "aviso\nnot logged in\n");
        assert_eq!(error.unwrap_err(), "Codex: not logged in");
        let error = read(
            Kind::Antigravity,
            true,
            r#"{"status":"ERROR","response":"","error":"sem cota"}"#,
            "",
        );
        assert_eq!(error.unwrap_err(), "Antigravity: sem cota");
    }

    #[cfg(unix)]
    #[test]
    fn a_running_program_can_be_cancelled_and_large_input_does_not_hang() {
        let cat = Command::new("cat");
        let text = "linha\n".repeat(100_000);
        let (ok, out, _) = run(cat, text.clone(), &AtomicBool::new(false)).unwrap();
        assert!(ok && out == text);

        let mut sleep = Command::new("sleep");
        sleep.arg("30");
        let start = Instant::now();
        let error = run(sleep, String::new(), &AtomicBool::new(true)).unwrap_err();
        assert_eq!(error.to_string(), "cancelado");
        assert!(start.elapsed() < Duration::from_secs(5));
    }

    /// Chama o Claude Code instalado de verdade (usa a conta da pessoa):
    /// `NEBULA_CLAUDE_PROFILE=… cargo test -p nebula-ai -- --ignored`.
    #[test]
    #[ignore = "usa a conta de quem roda"]
    fn asks_the_installed_claude_code() {
        let claude = installed()
            .into_iter()
            .find(|app| app.provider == Provider::Claude)
            .expect("Claude Code instalado");
        let profile = std::env::var_os("NEBULA_CLAUDE_PROFILE").map(PathBuf::from);
        let request = Request {
            system: "Responda só com o resultado.".into(),
            prompt: "Quanto é 2 + 3? Só o número.".into(),
        };
        let answer = ask(
            &claude.program,
            profile.as_deref(),
            None,
            &request,
            &AtomicBool::new(false),
        );
        assert_eq!(answer.unwrap().trim(), "5");
    }
}
