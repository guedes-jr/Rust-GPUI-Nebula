//! Atualização do app pelos releases do GitHub.
//!
//! 1. [`latest`] lê o último release publicado;
//! 2. [`Installation::detect`] diz se esta cópia do app sabe se trocar (o
//!    `.app` no macOS e o AppImage no Linux; um `.deb` precisa de root);
//! 3. [`prepare`] baixa o instalador, confere o SHA-256 que o GitHub publica
//!    e deixa a versão nova pronta ao lado da atual;
//! 4. [`Prepared::apply`] troca uma pela outra (rápido: só renomeia).
//!
//! O SHA-256 vem do mesmo GitHub que o arquivo: pega download corrompido, não
//! um release malicioso. Se o app instalado tem assinatura de um time da
//! Apple, o novo precisa ter a do mesmo time.

mod install;
mod release;

pub use install::{Installation, Prepared, prepare};
pub use release::{Release, Version, latest};

/// A versão desta build.
pub fn current_version() -> Version {
    Version::parse(env!("CARGO_PKG_VERSION")).expect("a versão do Cargo.toml é x.y.z")
}
