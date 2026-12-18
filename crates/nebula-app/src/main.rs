//! Nebula: app desktop de documentação no estilo Notion.

use gpui_kit::{
    App, Bounds, KeyBinding, Menu, MenuItem, SystemMenuType, WindowBounds, WindowOptions, actions,
    component::TitleBar, prelude::*, px, size,
};
use nebula_storage::Store;
use nebula_ui::{
    GoBack, GoForward, NewPage, OpenTrash, ToggleSidebar, WORKSPACE_CONTEXT, Workspace,
};

actions!(nebula, [Quit]);

fn main() {
    gpui_kit::application()
        .with_assets(nebula_ui::Assets)
        .run(|cx: &mut App| {
            gpui_kit::init(cx);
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
    ]);
}

/// Atalhos com o modificador principal da plataforma: ⌘ no macOS, Ctrl no Linux.
#[cfg(target_os = "macos")]
mod keys {
    pub const QUIT: &str = "cmd-q";
    pub const TOGGLE_SIDEBAR: &str = "cmd-\\";
    pub const NEW_PAGE: &str = "cmd-n";
    pub const GO_BACK: &str = "cmd-[";
    pub const GO_FORWARD: &str = "cmd-]";
}

#[cfg(not(target_os = "macos"))]
mod keys {
    pub const QUIT: &str = "ctrl-q";
    pub const TOGGLE_SIDEBAR: &str = "ctrl-\\";
    pub const NEW_PAGE: &str = "ctrl-n";
    pub const GO_BACK: &str = "alt-left";
    pub const GO_FORWARD: &str = "alt-right";
}

fn set_menus(cx: &mut App) {
    cx.set_menus([
        Menu::new("Nebula").items([
            MenuItem::os_submenu("Services", SystemMenuType::Services),
            MenuItem::separator(),
            MenuItem::action("Sair do Nebula", Quit),
        ]),
        Menu::new("Arquivo").items([MenuItem::action("Nova página", NewPage)]),
        Menu::new("Visualizar").items([
            MenuItem::action("Mostrar/ocultar sidebar", ToggleSidebar),
            MenuItem::separator(),
            MenuItem::action("Voltar", GoBack),
            MenuItem::action("Avançar", GoForward),
            MenuItem::separator(),
            MenuItem::action("Lixeira", OpenTrash),
        ]),
    ]);
}

/// Abre o workspace padrão. Se o arquivo não abrir, segue só em memória para o
/// app continuar usável, e avisa no terminal.
fn open_store() -> Store {
    let opened = nebula_storage::default_workspace_path().and_then(|path| Store::open(&path));
    match opened {
        Ok(store) => store,
        Err(error) => {
            eprintln!("nebula: workspace indisponível, usando um temporário: {error:#}");
            Store::open_in_memory().expect("SQLite em memória sempre abre")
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
        let store = open_store();
        cx.new(|cx| Workspace::new(store, window, cx))
    })
    .detach_and_log_err(cx);
}
