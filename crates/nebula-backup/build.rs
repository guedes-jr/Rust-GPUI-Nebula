//! Coloca na build o cliente OAuth do Google guardado neste computador, para
//! não precisar definir variáveis a cada compilação.
//!
//! O arquivo é o JSON que o Google Cloud oferece ao criar o cliente, em
//! `~/.config/nebula/google-oauth.json` (ou onde `NEBULA_GOOGLE_CLIENT_FILE`
//! apontar). Fica fora do repositório, que é público. Sem ele, valem as
//! variáveis `NEBULA_GOOGLE_CLIENT_ID` e `NEBULA_GOOGLE_CLIENT_SECRET`.

use std::path::{Path, PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=NEBULA_GOOGLE_CLIENT_FILE");
    let Some(path) = client_file() else {
        return;
    };
    // Observar um caminho que não existe recompilaria sempre: a pasta basta
    // para notar quando o arquivo aparecer.
    if let Some(folder) = path.parent().filter(|folder| folder.is_dir()) {
        println!("cargo:rerun-if-changed={}", folder.display());
    }
    if !path.exists() {
        return;
    }
    println!("cargo:rerun-if-changed={}", path.display());
    match read_client(&path) {
        Ok((id, secret)) => {
            println!("cargo:rustc-env=NEBULA_GOOGLE_FILE_ID={id}");
            println!("cargo:rustc-env=NEBULA_GOOGLE_FILE_SECRET={secret}");
        }
        // Só o motivo: o conteúdo do arquivo não vai para o terminal.
        Err(reason) => println!("cargo:warning={}: {reason}", path.display()),
    }
}

fn client_file() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("NEBULA_GOOGLE_CLIENT_FILE").filter(|p| !p.is_empty()) {
        return Some(path.into());
    }
    let home = std::env::var_os("HOME")?;
    Some(Path::new(&home).join(".config/nebula/google-oauth.json"))
}

fn read_client(path: &Path) -> Result<(String, String), &'static str> {
    let text = std::fs::read_to_string(path).map_err(|_| "não foi possível ler o arquivo")?;
    let json: serde_json::Value =
        serde_json::from_str(&text).map_err(|_| "o arquivo não é um JSON válido")?;
    let client = json
        .get("installed")
        .ok_or("o cliente precisa ser do tipo \"App para computador\"")?;
    let field = |name: &str| {
        client
            .get(name)
            .and_then(|value| value.as_str())
            .map(str::trim)
            .filter(|value| !value.is_empty() && !value.contains(['\n', '\r']))
            .map(str::to_string)
    };
    Ok((
        field("client_id").ok_or("falta o client_id")?,
        field("client_secret").ok_or("falta o client_secret")?,
    ))
}
