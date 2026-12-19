//! Nebula: app desktop de documentação no estilo Notion.

use gpui_kit::{
    App, Bounds, KeyBinding, Menu, MenuItem, SystemMenuType, WindowBounds, WindowOptions, actions,
    component::TitleBar, prelude::*, px, size,
};
use nebula_editor::{EditLink, ToggleBold, ToggleCode, ToggleItalic, ToggleStrike};
use nebula_storage::{AssetLibrary, Store};
use nebula_ui::{
    ActivateTab, CloseTab, GoBack, GoForward, NewPage, NewTab, NextTab, OpenSettings, OpenTrash,
    PreviousTab, ToggleCommandPalette, ToggleSidebar, WORKSPACE_CONTEXT, Workspace,
};

actions!(nebula, [Quit]);

fn main() {
    gpui_kit::application()
        .with_assets(nebula_ui::Assets)
        .run(|cx: &mut App| {
            gpui_kit::init(cx);
            nebula_editor::init(cx);
            if let Err(error) = nebula_theme::init(cx) {
                eprintln!("nebula: falha ao aplicar o tema: {error:#}");
            }

            bind_keys(cx);
            set_menus(cx);
            open_main_window(cx);
            cx.activate(true);
        });
}

fn bind_keys(cx: &mut App) {
    cx.on_action(|_: &Quit, cx| cx.quit());
    cx.bind_keys([
        KeyBinding::new(keys::QUIT, Quit, None),
        KeyBinding::new(keys::TOGGLE_SIDEBAR, ToggleSidebar, Some(WORKSPACE_CONTEXT)),
        KeyBinding::new(keys::NEW_PAGE, NewPage, Some(WORKSPACE_CONTEXT)),
        KeyBinding::new(keys::GO_BACK, GoBack, Some(WORKSPACE_CONTEXT)),
        KeyBinding::new(keys::GO_FORWARD, GoForward, Some(WORKSPACE_CONTEXT)),
        KeyBinding::new(keys::PALETTE, ToggleCommandPalette, Some(WORKSPACE_CONTEXT)),
        KeyBinding::new(keys::NEW_TAB, NewTab, Some(WORKSPACE_CONTEXT)),
        KeyBinding::new(keys::SETTINGS, OpenSettings, Some(WORKSPACE_CONTEXT)),
        KeyBinding::new(keys::CLOSE_TAB, CloseTab, Some(WORKSPACE_CONTEXT)),
        KeyBinding::new("ctrl-tab", NextTab, Some(WORKSPACE_CONTEXT)),
        KeyBinding::new("ctrl-shift-tab", PreviousTab, Some(WORKSPACE_CONTEXT)),
        KeyBinding::new(keys::NEXT_TAB, NextTab, Some(WORKSPACE_CONTEXT)),
        KeyBinding::new(keys::PREVIOUS_TAB, PreviousTab, Some(WORKSPACE_CONTEXT)),
    ]);
    // Formatação: valem dentro do editor (o contexto dele é mais fundo que o
    // do workspace, então ⌘K ali edita o link; sem seleção, abre a palette).
    let editor = Some(nebula_editor::EDITOR_CONTEXT);
    cx.bind_keys([
        KeyBinding::new(keys::BOLD, ToggleBold, editor),
        KeyBinding::new(keys::ITALIC, ToggleItalic, editor),
        KeyBinding::new(keys::CODE, ToggleCode, editor),
        KeyBinding::new(keys::STRIKE, ToggleStrike, editor),
        KeyBinding::new(keys::PALETTE, EditLink, editor),
    ]);
    // ⌘1…⌘9 (Alt+1…9 no Linux): ⌘9 vai para a última aba.
    cx.bind_keys(
        keys::TAB_NUMBERS.iter().enumerate().map(|(index, keys)| {
            KeyBinding::new(keys, ActivateTab(index), Some(WORKSPACE_CONTEXT))
        }),
    );
}

/// Atalhos com o modificador principal da plataforma: ⌘ no macOS, Ctrl no Linux.
#[cfg(target_os = "macos")]
mod keys {
    pub const QUIT: &str = "cmd-q";
    pub const TOGGLE_SIDEBAR: &str = "cmd-\\";
    pub const NEW_PAGE: &str = "cmd-n";
    pub const GO_BACK: &str = "cmd-[";
    pub const GO_FORWARD: &str = "cmd-]";
    pub const PALETTE: &str = "cmd-k";
    pub const BOLD: &str = "cmd-b";
    pub const ITALIC: &str = "cmd-i";
    pub const CODE: &str = "cmd-e";
    pub const STRIKE: &str = "cmd-shift-x";
    pub const NEW_TAB: &str = "cmd-t";
    pub const SETTINGS: &str = "cmd-,";
    pub const CLOSE_TAB: &str = "cmd-w";
    pub const NEXT_TAB: &str = "cmd-shift-]";
    pub const PREVIOUS_TAB: &str = "cmd-shift-[";
    pub const TAB_NUMBERS: [&str; 9] = [
        "cmd-1", "cmd-2", "cmd-3", "cmd-4", "cmd-5", "cmd-6", "cmd-7", "cmd-8", "cmd-9",
    ];
}

#[cfg(not(target_os = "macos"))]
mod keys {
    pub const QUIT: &str = "ctrl-q";
    pub const TOGGLE_SIDEBAR: &str = "ctrl-\\";
    pub const NEW_PAGE: &str = "ctrl-n";
    pub const GO_BACK: &str = "alt-left";
    pub const GO_FORWARD: &str = "alt-right";
    pub const PALETTE: &str = "ctrl-k";
    pub const BOLD: &str = "ctrl-b";
    pub const ITALIC: &str = "ctrl-i";
    pub const CODE: &str = "ctrl-e";
    pub const STRIKE: &str = "ctrl-shift-x";
    pub const NEW_TAB: &str = "ctrl-t";
    pub const SETTINGS: &str = "ctrl-,";
    pub const CLOSE_TAB: &str = "ctrl-w";
    pub const NEXT_TAB: &str = "ctrl-pagedown";
    pub const PREVIOUS_TAB: &str = "ctrl-pageup";
    pub const TAB_NUMBERS: [&str; 9] = [
        "alt-1", "alt-2", "alt-3", "alt-4", "alt-5", "alt-6", "alt-7", "alt-8", "alt-9",
    ];
}

fn set_menus(cx: &mut App) {
    cx.set_menus([
        Menu::new("Nebula").items([
            MenuItem::os_submenu("Services", SystemMenuType::Services),
            MenuItem::separator(),
            MenuItem::action("Configurações…", OpenSettings),
            MenuItem::separator(),
            MenuItem::action("Sair do Nebula", Quit),
        ]),
        Menu::new("Arquivo").items([
            MenuItem::action("Nova página", NewPage),
            MenuItem::action("Nova aba", NewTab),
            MenuItem::separator(),
            MenuItem::action("Fechar aba", CloseTab),
        ]),
        Menu::new("Visualizar").items([
            MenuItem::action("Buscar páginas e comandos", ToggleCommandPalette),
            MenuItem::separator(),
            MenuItem::action("Mostrar/ocultar sidebar", ToggleSidebar),
            MenuItem::separator(),
            MenuItem::action("Voltar", GoBack),
            MenuItem::action("Avançar", GoForward),
            MenuItem::separator(),
            MenuItem::action("Lixeira", OpenTrash),
        ]),
        Menu::new("Janela").items([
            MenuItem::action("Próxima aba", NextTab),
            MenuItem::action("Aba anterior", PreviousTab),
        ]),
    ]);
}

/// Abre o workspace padrão e a pasta de assets ao lado dele. Se o arquivo não
/// abrir, segue só em memória (com assets numa pasta temporária) para o app
/// continuar usável, e avisa no terminal.
fn open_store() -> (Store, AssetLibrary) {
    let opened = nebula_storage::default_workspace_path()
        .and_then(|path| Ok((Store::open(&path)?, AssetLibrary::for_workspace(&path))));
    match opened {
        Ok(opened) => opened,
        Err(error) => {
            eprintln!("nebula: workspace indisponível, usando um temporário: {error:#}");
            (
                Store::open_in_memory().expect("SQLite em memória sempre abre"),
                AssetLibrary::new(std::env::temp_dir().join("nebula-assets")),
            )
        }
    }
}

fn open_main_window(cx: &mut App) {
    let bounds = Bounds::centered(None, size(px(1280.), px(820.)), cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(720.), px(480.))),
        app_id: Some("dev.nebula.Nebula".into()),
        ..TitleBar::window_options()
    };

    gpui_kit::open_window(options, cx, |window, cx| {
        window.set_window_title("Nebula");
        let (store, assets) = open_store();
        cx.new(|cx| Workspace::new(store, assets, window, cx))
    })
    .detach_and_log_err(cx);
}
