//! Views do Nebula.
//!
//! [`Launch`] abre o workspace, ou mostra o que fazer se ele não abre.
//! [`Workspace`] é a view principal da janela: barra de título, sidebar com a árvore
//! de páginas e a página aberta (ou a lixeira). Guarda a árvore no
//! [`nebula_storage::Store`] com autosave.

mod ai;
pub mod assets;
mod backup;
mod blocking;
mod chat;
mod chrome;
mod cover;
mod cover_picker;
mod dialog;
mod docs;
mod history;
mod launch;
mod page_size;
mod page_view;
mod palette;
mod palette_view;
mod settings;
mod share;
mod sidebar;
mod sync;
mod tab_bar;
mod tabs;
mod transfer;
mod update;
mod workspace;

pub use assets::Assets;
pub use launch::Launch;
pub use workspace::{
    ActivateTab, CloseTab, GoBack, GoForward, NewPage, NewTab, NextTab, OpenSettings, OpenTrash,
    PreviousTab, ToggleAiChat, ToggleCommandPalette, ToggleSidebar, Workspace,
};

/// Contexto de teclado da view raiz, para os atalhos em `nebula-app`.
pub const WORKSPACE_CONTEXT: &str = "Workspace";
