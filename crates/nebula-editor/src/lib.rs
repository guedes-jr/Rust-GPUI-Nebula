//! Editor de blocos do Nebula.
//!
//! [`PageEditor`] mostra e edita um [`nebula_model::PageDoc`]. Cada bloco de
//! texto é um campo do gpui-component; o editor cuida do que é entre blocos:
//! Enter quebra, Backspace no começo junta, Tab indenta, setas passam de um
//! bloco ao outro, atalhos Markdown mudam o tipo e ⌘Z desfaz pelo Loro.

mod editor;
mod field;
mod format;
mod slash;

pub use editor::{
    AiPlacement, AiTarget, BlockEdit, DEFAULT_COLUMN_WIDTH, EditorEvent, PageEditor, PageRef,
};
pub use format::{EditLink, ToggleBold, ToggleCode, ToggleItalic, ToggleStrike};

/// Contexto de teclado do editor, para os atalhos de formatação.
pub const EDITOR_CONTEXT: &str = "PageEditor";

/// Contexto de teclado com blocos inteiros selecionados.
pub const BLOCK_SELECTION_CONTEXT: &str = "BlockSelection";

/// Contexto de teclado de uma célula de tabela sem campo de texto.
pub const TABLE_CELL_CONTEXT: &str = "TableCell";

gpui_kit::actions!(
    editor,
    [
        /// Tab com blocos selecionados.
        IndentBlocks,
        /// Shift+Tab com blocos selecionados.
        OutdentBlocks,
        /// Tab numa célula de tabela sem campo de texto.
        NextCell,
        /// Shift+Tab numa célula de tabela sem campo de texto.
        PreviousCell
    ]
);

/// Registra os atalhos próprios do editor. Chame depois de `gpui_kit::init`.
pub fn init(cx: &mut gpui_kit::App) {
    let selection = Some(BLOCK_SELECTION_CONTEXT);
    cx.bind_keys([
        gpui_kit::KeyBinding::new("tab", IndentBlocks, selection),
        gpui_kit::KeyBinding::new("shift-tab", OutdentBlocks, selection),
        gpui_kit::KeyBinding::new("tab", NextCell, Some(TABLE_CELL_CONTEXT)),
        gpui_kit::KeyBinding::new("shift-tab", PreviousCell, Some(TABLE_CELL_CONTEXT)),
    ]);
    // No Linux o gpui-component só liga o refazer ao Ctrl+Y; Ctrl+Shift+Z
    // também é o costume por lá.
    #[cfg(not(target_os = "macos"))]
    cx.bind_keys([gpui_kit::KeyBinding::new(
        "ctrl-shift-z",
        gpui_kit::component::input::Redo,
        Some(EDITOR_CONTEXT),
    )]);
}
