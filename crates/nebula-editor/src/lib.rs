//! Editor de blocos do Nebula.
//!
//! [`PageEditor`] mostra e edita um [`nebula_model::PageDoc`]. Cada bloco de
//! texto é um campo do gpui-component; o editor cuida do que é entre blocos:
//! Enter quebra, Backspace no começo junta, Tab indenta, setas passam de um
//! bloco ao outro, atalhos Markdown mudam o tipo e ⌘Z desfaz pelo Loro.

mod editor;
mod slash;

pub use editor::{EditorEvent, PageEditor};
