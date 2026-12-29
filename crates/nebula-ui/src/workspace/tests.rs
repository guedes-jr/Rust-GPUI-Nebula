use super::*;
use gpui_kit::{
    KeyBinding, Modifiers, TestAppContext, WindowHandle, base::Root, px, size,
    test::TestWindowExt as _,
};

fn open(cx: &mut TestAppContext) -> (WindowHandle<Root>, Entity<Workspace>) {
    open_with(cx, Store::open_in_memory().unwrap())
}

fn test_assets() -> AssetLibrary {
    AssetLibrary::new(std::env::temp_dir().join(format!("nebula-ui-test-{}", PageId::new())))
}

fn open_with(cx: &mut TestAppContext, store: Store) -> (WindowHandle<Root>, Entity<Workspace>) {
    cx.update(gpui_kit::init);
    cx.update(nebula_editor::init);
    let mut workspace = None;
    let window = cx.open_window(size(px(1100.), px(760.)), |window, cx| {
        let view = cx.new(|cx| Workspace::new(store, test_assets(), window, cx));
        workspace = Some(view.clone());
        Root::new(view, window, cx)
    });
    (window, workspace.unwrap())
}

fn update<R>(
    cx: &mut TestAppContext,
    window: WindowHandle<Root>,
    workspace: &Entity<Workspace>,
    f: impl FnOnce(&mut Workspace, &mut Window, &mut Context<Workspace>) -> R,
) -> R {
    cx.update_window(window.into(), |_, window, cx| {
        let result = workspace.update(cx, |this, cx| f(this, window, cx));
        window.render_frame(cx);
        result
    })
    .unwrap()
}

fn saved(cx: &mut TestAppContext, workspace: &Entity<Workspace>) -> PageTree {
    cx.executor().advance_clock(AUTOSAVE_DELAY * 2);
    cx.run_until_parked();
    workspace.read_with(cx, |this, _| this.store.load_tree().unwrap())
}

#[gpui_kit::test]
async fn starts_with_the_starter_pages_saved(cx: &mut TestAppContext) {
    let (_, workspace) = open(cx);
    let (tree, route) = workspace.read_with(cx, |this, _| (this.tree.clone(), this.route()));
    assert_eq!(tree.roots().count(), 5);
    assert_eq!(route, tree.roots().next().map(|page| Route::Page(page.id)));
    assert_eq!(saved(cx, &workspace), tree);
}

#[gpui_kit::test]
async fn typing_the_title_renames_and_autosaves(cx: &mut TestAppContext) {
    let (window, workspace) = open(cx);
    let id = update(cx, window, &workspace, |this, window, cx| {
        this.new_page(None, window, cx);
        this.active_page().unwrap()
    });
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("page-title", cx);
        window.input("Notas de deploy", cx);
    })
    .unwrap();
    cx.run_until_parked();

    let title = workspace.read_with(cx, |this, _| this.tree.get(id).unwrap().title.clone());
    assert_eq!(title, "Notas de deploy");
    let stored = saved(cx, &workspace);
    assert_eq!(stored.get(id).unwrap().title, "Notas de deploy");
}

#[gpui_kit::test]
async fn trashing_the_open_page_goes_back_and_restore_returns_it(cx: &mut TestAppContext) {
    let (window, workspace) = open(cx);
    let (home, guide) = workspace.read_with(cx, |this, _| {
        let roots: Vec<PageId> = this.tree.roots().map(|page| page.id).collect();
        (roots[0], roots[1])
    });
    update(cx, window, &workspace, |this, window, cx| {
        this.open_page(guide, window, cx);
        this.trash_page(guide, window, cx);
        assert_eq!(this.route(), Some(Route::Page(home)));
        this.navigate(Route::Trash, window, cx);
    });
    update(cx, window, &workspace, |this, _, cx| {
        assert_eq!(this.tree.trashed().len(), 1);
        this.restore_page(guide, cx);
        assert!(this.tree.trashed().is_empty());
    });
    assert!(!saved(cx, &workspace).is_hidden(guide));
}

#[gpui_kit::test]
async fn deleting_from_the_trash_is_saved(cx: &mut TestAppContext) {
    let (window, workspace) = open(cx);
    let guide = workspace.read_with(cx, |this, _| this.tree.roots().nth(1).unwrap().id);
    update(cx, window, &workspace, |this, window, cx| {
        this.trash_page(guide, window, cx);
        this.navigate(Route::Trash, window, cx);
        this.empty_trash(window, cx);
    });
    let stored = saved(cx, &workspace);
    assert!(stored.get(guide).is_none());
    assert_eq!(stored.all().len(), 6);
}

#[gpui_kit::test]
async fn back_and_forward_follow_the_history(cx: &mut TestAppContext) {
    let (window, workspace) = open(cx);
    let roots: Vec<PageId> = workspace.read_with(cx, |this, _| {
        this.tree.roots().map(|page| page.id).collect()
    });
    update(cx, window, &workspace, |this, window, cx| {
        this.open_page(roots[1], window, cx);
        this.open_page(roots[2], window, cx);
        this.go_back(&GoBack, window, cx);
        assert_eq!(this.route(), Some(Route::Page(roots[1])));
        this.go_back(&GoBack, window, cx);
        assert_eq!(this.route(), Some(Route::Page(roots[0])));
        this.go_forward(&GoForward, window, cx);
        assert_eq!(this.route(), Some(Route::Page(roots[1])));
        // Abrir outra página descarta o "avançar".
        this.open_page(roots[3], window, cx);
        assert!(this.tabs.active().forward.is_empty());
    });
}

#[gpui_kit::test]
async fn clicking_a_sidebar_row_opens_the_page(cx: &mut TestAppContext) {
    let (window, workspace) = open(cx);
    let api = workspace.read_with(cx, |this, _| this.tree.roots().nth(2).unwrap().id);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click(SharedString::from(format!("tree-{api}")), cx);
    })
    .unwrap();
    let route = workspace.read_with(cx, |this, _| this.route());
    assert_eq!(route, Some(Route::Page(api)));
}

#[gpui_kit::test]
async fn dragging_a_row_onto_another_nests_it(cx: &mut TestAppContext) {
    let (window, workspace) = open(cx);
    let (guide, snippets) = workspace.read_with(cx, |this, _| {
        let roots: Vec<PageId> = this.tree.roots().map(|page| page.id).collect();
        (roots[1], roots[4])
    });
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.drag_to(
            SharedString::from(format!("tree-{snippets}")),
            SharedString::from(format!("drop-inside-{guide}")),
            cx,
        );
    })
    .unwrap();
    cx.run_until_parked();
    let parent = workspace.read_with(cx, |this, _| this.tree.get(snippets).unwrap().parent);
    assert_eq!(parent, Some(guide));
    assert_eq!(
        saved(cx, &workspace).get(snippets).unwrap().parent,
        Some(guide)
    );
}

#[gpui_kit::test]
async fn moving_into_a_descendant_is_ignored(cx: &mut TestAppContext) {
    let (window, workspace) = open(cx);
    update(cx, window, &workspace, |this, _, cx| {
        let guide = this.tree.roots().nth(1).unwrap().id;
        let child = this.tree.children_of(Some(guide)).next().unwrap().id;
        let before = this.tree.clone();
        this.move_page(guide, Placement::Inside(Some(child)), cx);
        assert_eq!(this.tree, before);
        let snippets = this.tree.roots().last().unwrap().id;
        this.move_page(snippets, Placement::Inside(Some(guide)), cx);
        assert_eq!(this.tree.get(snippets).unwrap().parent, Some(guide));
        assert!(this.expanded.contains(&guide));
    });
}

fn routes(cx: &mut TestAppContext, workspace: &Entity<Workspace>) -> (Vec<Option<Route>>, usize) {
    workspace.read_with(cx, |this, _| {
        (
            this.tabs.iter().map(|tab| tab.route).collect(),
            this.tabs.active_index(),
        )
    })
}

fn root_routes(cx: &mut TestAppContext, workspace: &Entity<Workspace>) -> Vec<Route> {
    workspace.read_with(cx, |this, _| {
        this.tree.roots().map(|page| Route::Page(page.id)).collect()
    })
}

#[gpui_kit::test]
async fn secondary_click_opens_a_page_in_a_new_tab(cx: &mut TestAppContext) {
    let (window, workspace) = open(cx);
    let p = root_routes(cx, &workspace);
    let Route::Page(api) = p[2] else {
        unreachable!()
    };
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click_with_modifiers(
            SharedString::from(format!("tree-{api}")),
            Modifiers::secondary_key(cx),
            cx,
        );
    })
    .unwrap();
    assert_eq!(routes(cx, &workspace), (vec![Some(p[0]), Some(p[2])], 1));
}

#[gpui_kit::test]
async fn tab_bar_switches_closes_and_reorders(cx: &mut TestAppContext) {
    let (window, workspace) = open(cx);
    let p = root_routes(cx, &workspace);
    update(cx, window, &workspace, |this, window, cx| {
        this.open_in_new_tab(p[1], window, cx);
        this.open_in_new_tab(p[2], window, cx);
    });
    cx.update_window(window.into(), |_, window, cx| {
        window.click(("tab", 0usize), cx);
    })
    .unwrap();
    assert_eq!(routes(cx, &workspace).1, 0);
    assert_eq!(workspace.read_with(cx, |this, _| this.route()), Some(p[0]));

    cx.update_window(window.into(), |_, window, cx| {
        window.drag_to(("tab", 0usize), ("tab", 2usize), cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(
        routes(cx, &workspace),
        (vec![Some(p[1]), Some(p[2]), Some(p[0])], 2),
        "arrastar move a aba e ela continua ativa"
    );

    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click(("close-tab", 2usize), cx);
    })
    .unwrap();
    assert_eq!(routes(cx, &workspace), (vec![Some(p[1]), Some(p[2])], 1));

    cx.update_window(window.into(), |_, window, cx| {
        window.click("new-tab", cx);
    })
    .unwrap();
    assert_eq!(
        routes(cx, &workspace),
        (vec![Some(p[1]), Some(p[2]), Some(p[0])], 2),
        "a aba nova abre na primeira página"
    );
}

#[gpui_kit::test]
async fn keyboard_shortcuts_drive_the_tabs(cx: &mut TestAppContext) {
    let (window, workspace) = open(cx);
    cx.update(|cx| {
        cx.bind_keys([
            KeyBinding::new("cmd-t", NewTab, Some(WORKSPACE_CONTEXT)),
            KeyBinding::new("cmd-w", CloseTab, Some(WORKSPACE_CONTEXT)),
            KeyBinding::new("ctrl-tab", NextTab, Some(WORKSPACE_CONTEXT)),
            KeyBinding::new("cmd-1", ActivateTab(0), Some(WORKSPACE_CONTEXT)),
            KeyBinding::new("cmd-9", ActivateTab(8), Some(WORKSPACE_CONTEXT)),
        ])
    });
    let p = root_routes(cx, &workspace);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.press("cmd-t", cx);
        window.press("cmd-t", cx);
    })
    .unwrap();
    assert_eq!(routes(cx, &workspace).0.len(), 3);
    cx.update_window(window.into(), |_, window, cx| window.press("cmd-1", cx))
        .unwrap();
    assert_eq!(routes(cx, &workspace).1, 0);
    cx.update_window(window.into(), |_, window, cx| window.press("cmd-9", cx))
        .unwrap();
    assert_eq!(routes(cx, &workspace).1, 2);
    cx.update_window(window.into(), |_, window, cx| window.press("ctrl-tab", cx))
        .unwrap();
    assert_eq!(routes(cx, &workspace).1, 0, "dá a volta");
    cx.update_window(window.into(), |_, window, cx| window.press("cmd-w", cx))
        .unwrap();
    assert_eq!(routes(cx, &workspace), (vec![Some(p[0]), Some(p[0])], 0));
}

#[gpui_kit::test]
async fn trashing_a_page_fixes_every_tab_showing_it(cx: &mut TestAppContext) {
    let (window, workspace) = open(cx);
    let p = root_routes(cx, &workspace);
    let Route::Page(guide) = p[1] else {
        unreachable!()
    };
    update(cx, window, &workspace, |this, window, cx| {
        this.navigate(p[1], window, cx);
        this.open_in_new_tab(p[1], window, cx);
        this.open_in_new_tab(p[3], window, cx);
        this.trash_page(guide, window, cx);
    });
    assert_eq!(
        routes(cx, &workspace),
        (vec![Some(p[0]), Some(p[0]), Some(p[3])], 2)
    );
}

#[gpui_kit::test]
async fn open_tabs_are_saved_and_restored(cx: &mut TestAppContext) {
    let tree = PageTree::starter();
    let p: Vec<Route> = tree.roots().map(|page| Route::Page(page.id)).collect();
    let mut store = Store::open_in_memory().unwrap();
    store.save_tree(&tree).unwrap();
    let mut session = Tabs::new(Some(p[2]));
    session.open(Some(Route::Trash));
    session.open(Some(p[4]));
    session.activate(1);
    store.set_setting(TABS_SETTING, &session.encode()).unwrap();

    let (window, workspace) = open_with(cx, store);
    assert_eq!(
        routes(cx, &workspace),
        (vec![Some(p[2]), Some(Route::Trash), Some(p[4])], 1)
    );

    update(cx, window, &workspace, |this, window, cx| {
        this.close_tab(0, window, cx)
    });
    saved(cx, &workspace);
    let stored = workspace.read_with(cx, |this, _| this.store.setting(TABS_SETTING).unwrap());
    let restored = Tabs::decode(&stored.unwrap(), &tree).unwrap();
    assert_eq!(
        restored.iter().map(|tab| tab.route).collect::<Vec<_>>(),
        [Some(Route::Trash), Some(p[4])]
    );
    assert_eq!(restored.active_index(), 0);
}

fn bind_palette_keys(cx: &mut TestAppContext) {
    cx.update(|cx| {
        cx.bind_keys([KeyBinding::new(
            "cmd-k",
            ToggleCommandPalette,
            Some(WORKSPACE_CONTEXT),
        )])
    });
}

fn type_in_palette(cx: &mut TestAppContext, window: WindowHandle<Root>, keys: &[&str], text: &str) {
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        for key in keys {
            window.press(key, cx);
        }
        if !text.is_empty() {
            window.input(text, cx);
        }
    })
    .unwrap();
    cx.run_until_parked();
}

fn press(cx: &mut TestAppContext, window: WindowHandle<Root>, key: &str) {
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.press(key, cx);
    })
    .unwrap();
    cx.run_until_parked();
}

fn palette_open(cx: &mut TestAppContext, workspace: &Entity<Workspace>) -> bool {
    workspace.read_with(cx, |this, _| this.palette.is_some())
}

#[gpui_kit::test]
async fn palette_finds_a_page_and_opens_it_with_enter(cx: &mut TestAppContext) {
    let (window, workspace) = open(cx);
    bind_palette_keys(cx);
    type_in_palette(cx, window, &["cmd-k"], "decisoes");
    assert!(palette_open(cx, &workspace));
    press(cx, window, "enter");

    assert!(!palette_open(cx, &workspace));
    let title = workspace.read_with(cx, |this, _| {
        this.active_page()
            .and_then(|id| this.tree.get(id))
            .unwrap()
            .title
            .clone()
    });
    assert_eq!(title, "Decisões (ADRs)");
}

#[gpui_kit::test]
async fn palette_arrows_move_the_selection_and_escape_closes(cx: &mut TestAppContext) {
    let (window, workspace) = open(cx);
    bind_palette_keys(cx);
    type_in_palette(cx, window, &["cmd-k", "down", "down"], "");
    let selected =
        || move |this: &Workspace, _: &gpui_kit::App| this.palette.as_ref().unwrap().selected;
    assert_eq!(workspace.read_with(cx, selected()), 2);
    press(cx, window, "up");
    assert_eq!(workspace.read_with(cx, selected()), 1);
    press(cx, window, "up");
    press(cx, window, "up");
    let last = workspace.read_with(cx, |this, _| this.palette.as_ref().unwrap().items.len() - 1);
    assert_eq!(workspace.read_with(cx, selected()), last, "dá a volta");

    press(cx, window, "escape");
    assert!(!palette_open(cx, &workspace));
    let focused = cx
        .update_window(window.into(), |_, window, cx| {
            workspace.read(cx).focus_handle.is_focused(window)
        })
        .unwrap();
    assert!(focused, "o foco volta para o workspace");
}

#[gpui_kit::test]
async fn palette_creates_a_page_with_the_typed_title(cx: &mut TestAppContext) {
    let (window, workspace) = open(cx);
    bind_palette_keys(cx);
    type_in_palette(cx, window, &["cmd-k"], "Runbook de deploy");
    let last = workspace.read_with(cx, |this, _| {
        let palette = this.palette.as_ref().unwrap();
        assert_eq!(
            palette.items.last(),
            Some(&crate::palette::PaletteItem::CreatePage(
                "Runbook de deploy".into()
            ))
        );
        palette.items.len() - 1
    });
    update(cx, window, &workspace, |this, window, cx| {
        this.run_palette_item(last, false, window, cx)
    });
    let id = workspace.read_with(cx, |this, _| this.active_page().unwrap());
    assert_eq!(
        workspace.read_with(cx, |this, cx| this.title_input.read(cx).value()),
        "Runbook de deploy"
    );
    assert_eq!(
        saved(cx, &workspace).get(id).unwrap().title,
        "Runbook de deploy"
    );
}

#[gpui_kit::test]
async fn palette_secondary_enter_opens_in_a_new_tab(cx: &mut TestAppContext) {
    let (window, workspace) = open(cx);
    bind_palette_keys(cx);
    type_in_palette(cx, window, &["cmd-k"], "snippets");
    press(cx, window, "secondary-enter");
    let (routes, active) = routes(cx, &workspace);
    assert_eq!((routes.len(), active), (2, 1));
}

#[gpui_kit::test]
async fn palette_runs_commands_and_closes_on_outside_click(cx: &mut TestAppContext) {
    let (window, workspace) = open(cx);
    bind_palette_keys(cx);
    type_in_palette(cx, window, &["cmd-k"], "lixeira");
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click(("palette-item", 0usize), cx);
    })
    .unwrap();
    assert_eq!(
        workspace.read_with(cx, |this, _| this.route()),
        Some(Route::Trash)
    );
    assert!(!palette_open(cx, &workspace));

    cx.update_window(window.into(), |_, window, cx| {
        window.click("open-palette", cx);
    })
    .unwrap();
    assert!(palette_open(cx, &workspace));
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        let panel = window.find("command-palette").bounds();
        assert!(
            panel.size.height < px(560.),
            "o painel não estica: {panel:?}"
        );
        window.click_at("palette-backdrop", gpui_kit::point(px(20.), px(20.)), cx);
    })
    .unwrap();
    assert!(!palette_open(cx, &workspace), "clicar fora fecha");
}

fn stored_text(
    cx: &mut TestAppContext,
    workspace: &Entity<Workspace>,
    id: PageId,
) -> Option<String> {
    workspace.read_with(cx, |this, _| {
        this.store
            .load_content(id)
            .unwrap()
            .map(|snapshot| PageDoc::from_snapshot(&snapshot).unwrap().plain_text())
    })
}

/// Cada passo numa atualização própria, para os eventos chegarem entre um
/// e outro: texto, ou uma tecla entre colchetes (`"[enter]"`).
fn steps(cx: &mut TestAppContext, window: WindowHandle<Root>, steps: &[&str]) {
    for step in steps {
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            match step.strip_prefix('[').and_then(|key| key.strip_suffix(']')) {
                Some(key) => window.press(key, cx),
                None => window.input(step, cx),
            }
        })
        .unwrap();
        cx.run_until_parked();
    }
}

#[gpui_kit::test]
async fn new_workspace_saves_the_welcome_page(cx: &mut TestAppContext) {
    let (_, workspace) = open(cx);
    let home = workspace.read_with(cx, |this, _| this.tree.roots().next().unwrap().id);
    let text = stored_text(cx, &workspace, home).unwrap();
    assert!(text.starts_with("Bem-vindo ao Nebula"), "{text}");
}

#[gpui_kit::test]
async fn writing_a_page_saves_its_content(cx: &mut TestAppContext) {
    let (window, workspace) = open(cx);
    update(cx, window, &workspace, |this, window, cx| {
        this.new_page(None, window, cx)
    });
    steps(
        cx,
        window,
        &["Notas", "[enter]", "primeiro bloco", "[enter]", "- item"],
    );
    let id = workspace.read_with(cx, |this, _| this.active_page().unwrap());
    assert_eq!(
        workspace.read_with(cx, |this, _| this.tree.get(id).unwrap().title.clone()),
        "Notas",
        "Enter no título passa para o conteúdo"
    );
    saved(cx, &workspace);
    assert_eq!(
        stored_text(cx, &workspace, id).as_deref(),
        Some("primeiro bloco\nitem")
    );
}

#[gpui_kit::test]
async fn content_is_loaded_when_the_page_opens(cx: &mut TestAppContext) {
    let tree = PageTree::starter();
    let runbooks = tree.roots().nth(3).unwrap().id;
    let mut store = Store::open_in_memory().unwrap();
    store.save_tree(&tree).unwrap();
    let doc = PageDoc::with_blocks(&[(nebula_model::BlockKind::Heading1, 0, "Deploy")]);
    store
        .save_content(runbooks, &doc.snapshot(), &doc.plain_text())
        .unwrap();

    let (window, workspace) = open_with(cx, store);
    assert!(workspace.read_with(cx, |this, _| !this.editors.contains_key(&runbooks)));
    update(cx, window, &workspace, |this, window, cx| {
        this.open_page(runbooks, window, cx)
    });
    let text = workspace.read_with(cx, |this, cx| {
        this.editors[&runbooks].editor.read(cx).plain_text()
    });
    assert_eq!(text, "Deploy");
}

#[gpui_kit::test]
async fn up_from_the_first_block_returns_to_the_title(cx: &mut TestAppContext) {
    let (window, workspace) = open(cx);
    update(cx, window, &workspace, |this, window, cx| {
        this.new_page(None, window, cx)
    });
    steps(cx, window, &["[enter]", "texto", "[up]", "Título"]);
    let (title, text) = workspace.read_with(cx, |this, cx| {
        let id = this.active_page().unwrap();
        (
            this.tree.get(id).unwrap().title.clone(),
            this.editors[&id].editor.read(cx).plain_text(),
        )
    });
    assert_eq!((title.as_str(), text.as_str()), ("Título", "texto"));
}

#[gpui_kit::test]
async fn palette_finds_text_inside_pages(cx: &mut TestAppContext) {
    let (window, workspace) = open(cx);
    bind_palette_keys(cx);
    // "itálico" só aparece no texto da página Início, não em títulos.
    type_in_palette(cx, window, &["cmd-k"], "italico");
    let items = workspace.read_with(cx, |this, _| this.palette.as_ref().unwrap().items.clone());
    let content = items.iter().find_map(|item| match item {
        crate::palette::PaletteItem::Content { id, snippet, .. } => Some((*id, snippet.clone())),
        _ => None,
    });
    let (id, snippet) = content.expect("achou no conteúdo");
    let home = workspace.read_with(cx, |this, _| this.tree.roots().next().unwrap().id);
    assert_eq!(id, home);
    assert!(snippet.contains("\u{1}itálico\u{2}"), "{snippet:?}");
    press(cx, window, "enter");
    assert_eq!(
        workspace.read_with(cx, |this, _| this.active_page()),
        Some(home)
    );
    // O cursor vai para o bloco com o trecho achado.
    let focused_text = workspace.read_with(cx, |this, cx| {
        let editor = this.editors[&home].editor.read(cx);
        let block = editor.focused_block().expect("um bloco focado");
        editor.doc().block(block).unwrap().text
    });
    assert!(focused_text.contains("itálico"), "{focused_text:?}");
}

#[gpui_kit::test]
async fn templates_create_a_filled_page(cx: &mut TestAppContext) {
    let (window, workspace) = open(cx);
    update(cx, window, &workspace, |this, window, cx| {
        this.create_from_template(1, false, window, cx)
    });
    let id = workspace.read_with(cx, |this, _| this.active_page().unwrap());
    let (title, icon) = workspace.read_with(cx, |this, _| {
        let page = this.tree.get(id).unwrap();
        (page.title.clone(), page.icon.clone())
    });
    assert!(title.starts_with("ADR"), "{title}");
    assert_eq!(icon.as_deref(), Some("🧭"));
    saved(cx, &workspace);
    let text = stored_text(cx, &workspace, id).unwrap();
    assert!(
        text.contains("Contexto") && text.contains("Consequências"),
        "{text}"
    );
}

#[gpui_kit::test]
async fn recent_pages_lead_the_empty_palette(cx: &mut TestAppContext) {
    let (window, workspace) = open(cx);
    let roots: Vec<PageId> = workspace.read_with(cx, |this, _| {
        this.tree.roots().map(|page| page.id).collect()
    });
    update(cx, window, &workspace, |this, window, cx| {
        this.open_page(roots[3], window, cx);
        this.open_page(roots[2], window, cx);
    });
    let recent = workspace.read_with(cx, |this, _| this.recent.clone());
    assert_eq!(&recent[..3], &[roots[2], roots[3], roots[0]]);
    let first = workspace.read_with(cx, |this, _| {
        crate::palette::search(&this.tree, "", &this.recent)[1].clone()
    });
    assert!(matches!(first, crate::palette::PaletteItem::Page { id, .. } if id == roots[3]));
    // A lista sobrevive ao reabrir o workspace.
    saved(cx, &workspace);
    let stored = workspace.read_with(cx, |this, _| this.store.setting(RECENT_SETTING).unwrap());
    assert!(stored.unwrap().starts_with(&roots[2].to_string()));
}

#[gpui_kit::test]
async fn links_between_pages_show_backlinks_and_open(cx: &mut TestAppContext) {
    let (window, workspace) = open(cx);
    let roots: Vec<PageId> = workspace.read_with(cx, |this, _| {
        this.tree.roots().map(|page| page.id).collect()
    });
    let (source, target) = (roots[1], roots[3]);
    update(cx, window, &workspace, |this, window, cx| {
        this.open_page(source, window, cx);
        this.focus_editor(source, window, cx);
    });
    steps(cx, window, &["veja ", "[", "[", "runbo", "[enter]"]);
    saved(cx, &workspace);
    assert_eq!(
        workspace.read_with(cx, |this, _| this.backlinks(target)),
        [source]
    );

    // "Mencionada em" aparece na página citada.
    update(cx, window, &workspace, |this, window, cx| {
        this.open_page(target, window, cx)
    });
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window
                .try_find(SharedString::from(format!("backlink-{source}")))
                .is_some()
        );
    })
    .unwrap();

    // O editor pede para abrir a página do link.
    let editor = workspace.read_with(cx, |this, _| this.editors[&source].editor.clone());
    cx.update(|cx| editor.update(cx, |_, cx| cx.emit(EditorEvent::OpenPage(source))));
    cx.run_until_parked();
    assert_eq!(
        workspace.read_with(cx, |this, _| this.active_page()),
        Some(source)
    );
}

#[gpui_kit::test]
async fn icon_and_cover(cx: &mut TestAppContext) {
    let (window, workspace) = open(cx);
    let runbooks = workspace.read_with(cx, |this, _| this.tree.roots().nth(3).unwrap().id);
    update(cx, window, &workspace, |this, window, cx| {
        this.open_page(runbooks, window, cx);
        this.icon_picker = true;
    });
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click(("emoji", 0usize), cx);
    })
    .unwrap();
    let icon = workspace.read_with(cx, |this, _| this.tree.get(runbooks).unwrap().icon.clone());
    assert_eq!(icon.as_deref(), Some(crate::cover::EMOJIS[0]));
    assert!(
        workspace.read_with(cx, |this, _| !this.icon_picker),
        "escolher fecha a grade"
    );

    update(cx, window, &workspace, |this, _, cx| {
        this.set_page_cover(runbooks, Some(crate::cover::Cover::Gradient(0)), cx)
    });
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("page-cover").visible());
    })
    .unwrap();
    let cover = workspace.read_with(cx, |this, _| this.tree.get(runbooks).unwrap().cover.clone());
    assert_eq!(cover.as_deref(), Some("gradient:0"));
    let stored = saved(cx, &workspace);
    assert_eq!(
        stored.get(runbooks).unwrap().cover.as_deref(),
        Some("gradient:0")
    );
}

#[gpui_kit::test]
async fn icon_and_title_line_up_with_the_blocks(cx: &mut TestAppContext) {
    let (window, workspace) = open(cx);
    let id = update(cx, window, &workspace, |this, window, cx| {
        this.new_page(None, window, cx);
        let id = this.active_page().unwrap();
        this.set_page_icon(id, Some("🚀".into()), cx);
        this.set_page_cover(id, Some(crate::cover::Cover::Gradient(0)), cx);
        id
    });
    let editor = workspace.read_with(cx, |this, _| this.editors[&id].editor.clone());
    let check = |cx: &mut TestAppContext| {
        cx.run_until_parked();
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.render_frame(cx);
            let block = window.find(("block", 0usize)).bounds();
            let icon = window.find("page-icon").bounds();
            let title = window.find("page-title").bounds();
            assert!(
                (icon.left() - block.left()).abs() < px(1.),
                "{icon:?} {block:?}"
            );
            assert!(
                (title.left() - block.left()).abs() < px(1.),
                "{title:?} {block:?}"
            );
            assert!((title.right() - block.right()).abs() < px(1.));
            block.size.width
        })
        .unwrap()
    };
    check(cx);
    // Com colunas a página alarga, e o título vai junto.
    let mut doc = editor.read_with(cx, |editor, _| {
        nebula_model::PageDoc::from_snapshot(&editor.snapshot()).unwrap()
    });
    let first = doc.blocks()[0].id;
    let second = doc
        .insert_after(first, nebula_model::BlockKind::Paragraph, "B")
        .unwrap();
    doc.move_beside(second, first).unwrap();
    let narrow = editor.read_with(cx, |editor, _| editor.page_width());
    update(cx, window, &workspace, |_, window, cx| {
        editor.update(cx, |editor, cx| {
            editor.set_column_width(500., cx);
            editor.merge(&doc.snapshot(), window, cx).unwrap();
        });
    });
    let title = |cx: &mut TestAppContext| {
        cx.run_until_parked();
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.render_frame(cx);
            window.find("page-title").bounds()
        })
        .unwrap()
    };
    let bounds = title(cx);
    let width = editor.read_with(cx, |editor, _| editor.page_width());
    assert!(width >= narrow, "alargou: {narrow:?} {width:?}");
    assert!(
        (bounds.size.width - (width - px(96.))).abs() < px(1.),
        "{bounds:?} {width:?}"
    );
}

#[gpui_kit::test]
async fn cover_position_is_saved_with_the_cover(cx: &mut TestAppContext) {
    use nebula_model::split_cover_position;

    let (window, workspace) = open(cx);
    let id = workspace.read_with(cx, |this, _| this.tree.roots().nth(3).unwrap().id);
    update(cx, window, &workspace, |this, window, cx| {
        this.open_page(id, window, cx);
        this.set_page_cover(id, Some(crate::cover::Cover::Asset("ab.png".into())), cx);
        this.tree
            .set_cover(id, Some("asset:ab.png#y=20".into()))
            .unwrap();
        this.changed(cx);
    });
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("cover-reposition", cx);
        window.render_frame(cx);
        window.click("cover-position-save", cx);
    })
    .unwrap();
    let page = workspace.read_with(cx, |this, _| this.tree.get(id).unwrap().clone());
    assert_eq!(page.cover_asset(), Some("ab.png"));
    assert_eq!(
        split_cover_position(page.cover.as_deref().unwrap()),
        ("asset:ab.png", 0.2)
    );
    // Trocar a capa volta ao centro.
    update(cx, window, &workspace, |this, _, cx| {
        this.set_page_cover(id, Some(crate::cover::Cover::Asset("cd.png".into())), cx)
    });
    let page = workspace.read_with(cx, |this, _| this.tree.get(id).unwrap().clone());
    assert_eq!(page.cover.as_deref(), Some("asset:cd.png"));
}

#[gpui_kit::test]
async fn picks_a_cover_from_the_gallery(cx: &mut TestAppContext) {
    use crate::cover_picker::{KeyState, PickerTab};

    let (window, workspace) = open(cx);
    let runbooks = workspace.read_with(cx, |this, _| this.tree.roots().nth(3).unwrap().id);
    update(cx, window, &workspace, |this, window, cx| {
        this.open_page(runbooks, window, cx);
        this.open_cover_picker(PickerTab::Gallery, cx);
    });
    let click = |cx: &mut TestAppContext, id: (&'static str, usize)| {
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.click(id, cx);
            window.render_frame(cx);
        })
        .unwrap();
        workspace
            .read_with(cx, |this, _| this.tree.get(runbooks).unwrap().cover.clone())
            .unwrap_or_default()
    };
    assert_eq!(click(cx, ("cover-gradient", 2)), "gradient:2");
    let cover = click(cx, ("cover-photo", 0));
    let id = cover.strip_prefix("asset:").expect("vira um asset");
    let stored = workspace.read_with(cx, |this, _| std::fs::read(this.assets.path(id)).unwrap());
    assert_eq!(stored, nebula_covers::gallery::GALLERY[0].image);

    // Sem chave, a aba do Unsplash pede uma; com chave, mostra a busca.
    for (key, shown) in [
        (KeyState::Missing, "cover-key"),
        (KeyState::Ready("chave".into()), "cover-query"),
    ] {
        update(cx, window, &workspace, |this, _, cx| {
            this.covers.key = key;
            this.open_cover_picker(PickerTab::Unsplash, cx);
        });
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            assert!(window.find(shown).visible(), "{shown}");
        })
        .unwrap();
    }

    // Trocar de página fecha o seletor.
    let home = workspace.read_with(cx, |this, _| this.tree.roots().next().unwrap().id);
    update(cx, window, &workspace, |this, window, cx| {
        this.open_page(home, window, cx);
        assert!(this.covers.open.is_none());
    });
}

fn temp_dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("nebula-ui-{name}-{}", PageId::new()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[gpui_kit::test]
async fn exports_the_page_tree_as_markdown(cx: &mut TestAppContext) {
    let (window, workspace) = open(cx);
    let guide = workspace.read_with(cx, |this, _| this.tree.roots().nth(1).unwrap().id);
    update(cx, window, &workspace, |this, window, cx| {
        this.open_page(guide, window, cx);
        this.focus_editor(guide, window, cx);
    });
    steps(cx, window, &["Visão geral do **sistema**"]);
    let dir = temp_dir("export");
    let exported = update(cx, window, &workspace, |this, _, cx| {
        this.export_page_to(guide, nebula_io::Format::Markdown, &dir, cx)
    })
    .unwrap();
    assert_eq!(exported.pages, 4, "o guia e as 3 páginas abaixo dele");
    let text = std::fs::read_to_string(&exported.entry).unwrap();
    assert!(text.starts_with("# 🏗️ Guia de Arquitetura\n"), "{text}");
    assert!(
        text.contains("Visão geral do **sistema**"),
        "texto ainda não salvo também vai: {text}"
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[gpui_kit::test]
async fn copies_the_page_as_markdown(cx: &mut TestAppContext) {
    let (window, workspace) = open(cx);
    let home = workspace.read_with(cx, |this, _| this.tree.roots().next().unwrap().id);
    update(cx, window, &workspace, |this, _, cx| {
        this.copy_page_markdown(home, cx)
    });
    let copied = cx.update(|cx| {
        cx.read_from_clipboard()
            .and_then(|item| item.text())
            .unwrap()
    });
    assert!(copied.starts_with("# 🏠 Início\n\nBem-vindo"), "{copied}");
    assert!(workspace.read_with(cx, |this, _| this.notice.is_some()));
}

#[gpui_kit::test]
async fn imports_a_notion_style_folder(cx: &mut TestAppContext) {
    let (window, workspace) = open(cx);
    let dir = temp_dir("import");
    let root = dir.join("Wiki");
    let id = "1a2b3c4d5e6f7a8b9c0d1e2f3a4b5c6d";
    std::fs::create_dir_all(root.join(format!("Onboarding {id}"))).unwrap();
    std::fs::write(
        root.join(format!("Onboarding {id}.md")),
        "# Onboarding\n\n- [ ] ler o guia\n",
    )
    .unwrap();
    std::fs::write(
        root.join(format!("Onboarding {id}/Ferramentas {id}.md")),
        "# Ferramentas\n\n```bash\nbrew install git\n```\n",
    )
    .unwrap();
    std::fs::write(root.join("Tarefas.csv"), "a").unwrap();

    update(cx, window, &workspace, |this, window, cx| {
        this.import_paths(vec![root.clone()], window, cx)
    });
    let (wiki, onboarding, tools) = workspace.read_with(cx, |this, _| {
        let find = |title: &str| {
            this.tree
                .all()
                .iter()
                .find(|page| page.title == title)
                .map(|page| page.id)
        };
        (
            find("Wiki").unwrap(),
            find("Onboarding").unwrap(),
            find("Ferramentas").unwrap(),
        )
    });
    workspace.read_with(cx, |this, _| {
        assert_eq!(this.tree.get(onboarding).unwrap().parent, Some(wiki));
        assert_eq!(this.tree.get(tools).unwrap().parent, Some(onboarding));
        assert_eq!(
            this.active_page(),
            Some(wiki),
            "abre a primeira página importada"
        );
        let notice = this.notice.clone().unwrap();
        assert_eq!(
            notice.as_ref(),
            "Importadas 4 páginas",
            "a tabela virou página"
        );
        let table = this.tree.all().iter().find(|page| page.title == "Tarefas");
        assert!(table.is_some_and(|page| page.parent == Some(wiki)));
    });
    assert_eq!(
        stored_text(cx, &workspace, tools).as_deref(),
        Some("brew install git")
    );
    // Abrir carrega o conteúdo importado no editor.
    update(cx, window, &workspace, |this, window, cx| {
        this.open_page(onboarding, window, cx)
    });
    let text = workspace.read_with(cx, |this, cx| {
        this.editors[&onboarding].editor.read(cx).plain_text()
    });
    assert_eq!(text, "ler o guia");
    std::fs::remove_dir_all(dir).unwrap();
}

#[gpui_kit::test]
async fn exported_markdown_imports_back(cx: &mut TestAppContext) {
    let (window, workspace) = open(cx);
    let home = workspace.read_with(cx, |this, _| this.tree.roots().next().unwrap().id);
    let dir = temp_dir("roundtrip");
    let exported = update(cx, window, &workspace, |this, _, cx| {
        this.export_page_to(home, nebula_io::Format::Markdown, &dir, cx)
    })
    .unwrap();
    let before = workspace.read_with(cx, |this, cx| this.page_blocks(home, cx).len());
    update(cx, window, &workspace, |this, window, cx| {
        this.import_paths(vec![exported.entry.clone()], window, cx)
    });
    let imported = workspace.read_with(cx, |this, _| this.active_page().unwrap());
    assert_ne!(imported, home);
    let (title, icon) = workspace.read_with(cx, |this, _| {
        let page = this.tree.get(imported).unwrap();
        (page.title.clone(), page.icon.clone())
    });
    assert_eq!(
        (title.as_str(), icon.as_deref()),
        ("Início", Some("🏠")),
        "o ícone volta separado"
    );
    let after = workspace.read_with(cx, |this, cx| this.page_blocks(imported, cx).len());
    assert_eq!(after, before);
    std::fs::remove_dir_all(dir).unwrap();
}

#[gpui_kit::test]
async fn settings_apply_to_open_pages_and_persist(cx: &mut TestAppContext) {
    let (window, workspace) = open(cx);
    let home = workspace.read_with(cx, |this, _| this.tree.roots().next().unwrap().id);
    let height = |cx: &mut TestAppContext| {
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.find(("block", 1usize)).bounds().size.height
        })
        .unwrap()
    };
    let before = height(cx);
    update(cx, window, &workspace, |this, window, cx| {
        this.navigate(Route::Settings, window, cx)
    });
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("size-18", cx);
        window.click("width-Larga", cx);
    })
    .unwrap();
    let settings = workspace.read_with(cx, |this, _| this.settings);
    assert_eq!(settings.text_size, 18);
    assert_eq!(settings.width, crate::settings::PageWidth::Wide);
    update(cx, window, &workspace, |this, window, cx| {
        this.open_page(home, window, cx)
    });
    let after = height(cx);
    assert!(
        after > before,
        "o título cresce com o texto: {before:?} → {after:?}"
    );
    let stored = workspace.read_with(cx, |this, _| {
        this.store
            .setting(crate::settings::SETTINGS_KEY)
            .unwrap()
            .unwrap()
    });
    assert!(
        stored.contains("text_size=18") && stored.contains("width=wide"),
        "{stored}"
    );
}

#[gpui_kit::test]
async fn cleaning_assets_keeps_what_pages_use(cx: &mut TestAppContext) {
    let (window, workspace) = open(cx);
    let (assets, roots) = workspace.read_with(cx, |this, _| {
        (
            this.assets.clone(),
            this.tree.roots().map(|page| page.id).collect::<Vec<_>>(),
        )
    });
    let used = assets.import_bytes(b"usada", "usada.png").unwrap();
    let in_trash = assets.import_bytes(b"na lixeira", "lixeira.png").unwrap();
    let cover = assets.import_bytes(b"capa", "capa.png").unwrap();
    let orphan = assets.import_bytes(b"orfa", "orfa.pdf").unwrap();
    let info = |asset: &nebula_storage::Asset| nebula_model::AssetInfo {
        id: asset.id.clone(),
        name: asset.name.clone(),
        size: asset.size,
        dimensions: None,
    };
    let (a, b) = (roots[3], roots[4]);
    update(cx, window, &workspace, |this, window, cx| {
        this.open_page(a, window, cx);
        this.open_page(b, window, cx);
        this.editors[&a].editor.update(cx, |editor, cx| {
            editor
                .doc_mut()
                .insert_asset(0, nebula_model::BlockKind::Image, &info(&used))
                .unwrap();
            cx.notify();
        });
        this.editors[&b].editor.update(cx, |editor, cx| {
            editor
                .doc_mut()
                .insert_asset(0, nebula_model::BlockKind::File, &info(&in_trash))
                .unwrap();
            cx.notify();
        });
        this.tree
            .set_cover(roots[0], Some(format!("asset:{}", cover.id)))
            .ok();
        this.trash_page(b, window, cx);
        this.clean_unused_assets(cx);
    });
    let left = assets.list();
    assert!(left.contains(&used.id) && left.contains(&in_trash.id) && left.contains(&cover.id));
    assert!(!left.contains(&orphan.id), "{left:?}");
    let notice = workspace.read_with(cx, |this, _| this.notice.clone().unwrap());
    assert!(notice.starts_with("1 arquivo"), "{notice}");
}

#[gpui_kit::test]
async fn large_pages_offer_to_continue_in_a_new_page(cx: &mut TestAppContext) {
    use nebula_model::size::{LARGE_PAGE_BLOCKS, PageSize};
    let (window, workspace) = open(cx);
    let id = update(cx, window, &workspace, |this, window, cx| {
        this.new_page(None, window, cx);
        let id = this.active_page().unwrap();
        this.tree.rename(id, "Guia").unwrap();
        let size = PageSize {
            blocks: LARGE_PAGE_BLOCKS,
            bytes: 0,
        };
        this.note_page_size(id, size, cx);
        id
    });
    assert!(workspace.read_with(cx, |this, _| this.size_warning(id).is_some()));

    let next = update(cx, window, &workspace, |this, window, cx| {
        this.continue_in_new_page(id, window, cx);
        this.active_page().unwrap()
    });
    assert_ne!(next, id);
    let tree = saved(cx, &workspace);
    assert_eq!(tree.get(next).unwrap().title, "Guia (parte 2)");
    let siblings: Vec<PageId> = tree.roots().map(|page| page.id).collect();
    let at = siblings.iter().position(|page| *page == id).unwrap();
    assert_eq!(siblings.get(at + 1), Some(&next), "logo depois da original");

    let back = stored_text(cx, &workspace, next).unwrap();
    assert!(back.starts_with("Continuação de Guia"), "{back:?}");
    let forward = stored_text(cx, &workspace, id).unwrap();
    assert!(
        forward.ends_with("Continua em Guia (parte 2)"),
        "{forward:?}"
    );
    workspace.read_with(cx, |this, cx| {
        assert_eq!(this.store.backlinks(next).unwrap(), [id]);
        assert_eq!(this.store.backlinks(id).unwrap(), [next]);
        assert!(this.size_warning(id).is_none(), "a original não insiste");
        // O cursor fica no parágrafo vazio do fim da página nova.
        let editor = this.editors[&next].editor.read(cx);
        let focused = editor.focused_block().unwrap();
        assert_eq!(editor.doc().blocks().last().unwrap().id, focused);
    });
}

#[gpui_kit::test]
async fn dismissed_size_warnings_return_at_the_next_level(cx: &mut TestAppContext) {
    use nebula_model::size::{LARGE_PAGE_BYTES, PageSize};
    let (window, workspace) = open(cx);
    let id = workspace.read_with(cx, |this, _| this.active_page().unwrap());
    let size = |times: usize| PageSize {
        blocks: 10,
        bytes: times * LARGE_PAGE_BYTES,
    };
    update(cx, window, &workspace, |this, _, cx| {
        this.note_page_size(id, size(1), cx);
        this.dismiss_size_warning(id, cx);
        assert!(this.size_warning(id).is_none());
        let stored = this
            .store
            .setting(crate::page_size::DISMISSED_SETTING)
            .unwrap()
            .unwrap();
        assert_eq!(stored, format!("{id}=1"));
        this.note_page_size(id, size(1), cx);
        assert!(this.size_warning(id).is_none());
        this.note_page_size(id, size(2), cx);
        assert!(this.size_warning(id).is_some(), "o dobro avisa de novo");
    });
}

#[gpui_kit::test]
async fn opening_a_long_page_measures_it(cx: &mut TestAppContext) {
    use nebula_model::{BlockKind, size::LARGE_PAGE_BLOCKS};
    let mut store = Store::open_in_memory().unwrap();
    let tree = PageTree::starter();
    store.save_tree(&tree).unwrap();
    let home = tree.roots().next().unwrap().id;
    let blocks: Vec<(BlockKind, u8, &str)> = (0..LARGE_PAGE_BLOCKS)
        .map(|_| (BlockKind::Paragraph, 0, "linha"))
        .collect();
    let doc = PageDoc::with_blocks(&blocks);
    store
        .save_content(home, &doc.snapshot(), &doc.plain_text())
        .unwrap();
    let (_, workspace) = open_with(cx, store);
    let warning = workspace.read_with(cx, |this, _| this.size_warning(home));
    assert_eq!(warning.map(|size| size.blocks), Some(LARGE_PAGE_BLOCKS));
}

/// Espera o backup em andamento (que roda numa thread de verdade).
fn wait_for_backup(cx: &mut TestAppContext, workspace: &Entity<Workspace>) {
    for _ in 0..500 {
        cx.executor().advance_clock(Duration::from_millis(100));
        cx.run_until_parked();
        if !workspace.read_with(cx, |this, _| this.backup.running) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("o backup não terminou");
}

#[gpui_kit::test]
async fn backups_are_made_on_request(cx: &mut TestAppContext) {
    let dir = temp_dir("backup");
    let path = dir.join("workspace.nebula");
    let (window, workspace) = open_with(cx, Store::open(&path).unwrap());
    // Texto ainda não gravado entra no backup.
    let home = workspace.read_with(cx, |this, _| this.active_page().unwrap());
    update(cx, window, &workspace, |this, window, cx| {
        this.editors[&home].editor.update(cx, |editor, cx| {
            editor.append_page_link("Veja ", home, "esta página", window, cx)
        });
    });
    update(cx, window, &workspace, |this, _, cx| {
        this.run_backup(true, cx)
    });
    assert!(workspace.read_with(cx, |this, _| this.backup.running));
    wait_for_backup(cx, &workspace);

    let backups = nebula_backup::list_backups(&dir.join("backups"));
    assert_eq!(backups.len(), 1);
    workspace.read_with(cx, |this, _| {
        assert_eq!(this.backup.error, None);
        assert_eq!(this.backup.last_backup, Some(backups[0].created_at));
        assert_eq!(
            this.notice.as_ref().map(|n| n.to_string()),
            Some("Backup feito".into())
        );
    });
    let copy = Store::open(&backups[0].path).unwrap();
    let text = PageDoc::from_snapshot(&copy.load_content(home).unwrap().unwrap())
        .unwrap()
        .plain_text();
    assert!(text.contains("Veja esta página"), "{text}");
    std::fs::remove_dir_all(&dir).ok();
}

#[gpui_kit::test]
async fn backup_preferences_are_saved(cx: &mut TestAppContext) {
    let dir = temp_dir("backup-prefs");
    let path = dir.join("workspace.nebula");
    let (window, workspace) = open_with(cx, Store::open(&path).unwrap());
    update(cx, window, &workspace, |this, _, cx| {
        assert!(this.backup.auto, "ligado por padrão");
        this.set_auto_backup(false, cx);
        this.set_drive_upload(true, cx);
    });
    cx.update(|_| ());
    let store = Store::open(&path).unwrap();
    assert_eq!(
        store.setting("backup.auto").unwrap().as_deref(),
        Some("off")
    );
    assert_eq!(
        store.setting("backup.drive_upload").unwrap().as_deref(),
        Some("on")
    );
    drop(workspace);
    std::fs::remove_dir_all(&dir).ok();
}

#[gpui_kit::test]
async fn in_memory_workspaces_have_no_backups(cx: &mut TestAppContext) {
    let (window, workspace) = open(cx);
    update(cx, window, &workspace, |this, _, cx| {
        this.run_backup(true, cx)
    });
    assert!(!workspace.read_with(cx, |this, _| this.backup.running));
}

/// Muda o texto da página aberta e grava.
fn write(
    cx: &mut TestAppContext,
    window: WindowHandle<Root>,
    workspace: &Entity<Workspace>,
    text: &str,
) {
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        workspace.update(cx, |this, cx| {
            let id = this.active_page().unwrap();
            this.focus_editor(id, window, cx);
        });
        window.render_frame(cx);
        window.input(text, cx);
    })
    .unwrap();
    cx.run_until_parked();
    saved(cx, workspace);
}

fn active_text(cx: &mut TestAppContext, workspace: &Entity<Workspace>) -> String {
    workspace.read_with(cx, |this, cx| {
        let id = this.active_page().unwrap();
        this.editors[&id].editor.read(cx).plain_text()
    })
}

#[gpui_kit::test]
async fn the_history_restores_an_earlier_version(cx: &mut TestAppContext) {
    let (window, workspace) = open(cx);
    let original = active_text(cx, &workspace);
    write(cx, window, &workspace, "novidade ");
    assert!(active_text(cx, &workspace).contains("novidade"));
    update(cx, window, &workspace, |this, window, cx| {
        let id = this.active_page().unwrap();
        this.open_history(id, window, cx);
    });
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("dialog").visible());
        window.click("restore-version", cx);
        window.render_frame(cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(active_text(cx, &workspace), original);
    // O que estava antes de restaurar também ficou guardado.
    let reasons: Vec<String> = workspace.read_with(cx, |this, _| {
        let id = this.active_page().unwrap();
        let versions = this.store.versions(id).unwrap();
        versions.into_iter().map(|version| version.reason).collect()
    });
    assert_eq!(reasons, ["Antes de restaurar", "Editada"]);
}

#[gpui_kit::test]
async fn an_unreadable_page_is_never_overwritten(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    let mut tree = PageTree::default();
    let id = tree.create(None).unwrap();
    store.save_tree(&tree).unwrap();
    store.save_content(id, b"estragado", "").unwrap();
    let (window, workspace) = open_with(cx, store);
    update(cx, window, &workspace, |this, window, cx| {
        assert!(this.unreadable.contains_key(&id));
        this.dirty_content.insert(id);
        this.show_active(window, cx);
        this.clean_unused_assets(cx);
        assert!(this.save_error.is_some());
    });
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("page-unreadable").visible());
    })
    .unwrap();
    saved(cx, &workspace);
    workspace.read_with(cx, |this, _| {
        assert_eq!(this.store.load_content(id).unwrap().unwrap(), b"estragado");
    });
}

/// Liga uma IA de mentira.
fn with_ai(
    cx: &mut TestAppContext,
    workspace: &Entity<Workspace>,
    fake: fn(&nebula_ai::Request) -> anyhow::Result<String>,
) {
    workspace.update(cx, |this, _| {
        this.ai.choice = Some(crate::ai::Choice::Key(nebula_ai::Provider::Claude));
        this.ai.fake = Some(fake);
    });
}

#[gpui_kit::test]
async fn an_ai_answer_only_changes_the_page_when_accepted(cx: &mut TestAppContext) {
    let (window, workspace) = open(cx);
    with_ai(cx, &workspace, |request| {
        assert!(request.prompt.contains("<texto>"));
        Ok("```markdown\n## Resumo\n\nCurto.\n```".into())
    });
    let before = active_text(cx, &workspace);
    update(cx, window, &workspace, |this, window, cx| {
        let id = this.active_page().unwrap();
        this.open_ai_page(id, window, cx);
        this.run_ai_task(nebula_ai::Task::Summarize, cx);
    });
    cx.run_until_parked();
    assert_eq!(active_text(cx, &workspace), before);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("ai-answer").visible());
        window.click("ai-below", cx);
        window.render_frame(cx);
    })
    .unwrap();
    cx.run_until_parked();
    let after = active_text(cx, &workspace);
    assert!(
        after.starts_with(before.trim_end()) && after.contains("Resumo\nCurto."),
        "{after}"
    );
    workspace.read_with(cx, |this, _| {
        assert!(this.dialog.is_none());
        let id = this.active_page().unwrap();
        assert_eq!(this.store.versions(id).unwrap()[0].reason, "Antes da IA");
    });
}

#[gpui_kit::test]
async fn questions_send_only_the_checked_pages(cx: &mut TestAppContext) {
    let (window, workspace) = open(cx);
    with_ai(cx, &workspace, |request| {
        assert!(request.prompt.contains("sincronizado"));
        Ok("Está lá [1].".into())
    });
    write(cx, window, &workspace, "sincronizado ");
    let home = workspace.read_with(cx, |this, _| this.active_page().unwrap());
    update(cx, window, &workspace, |this, window, cx| {
        this.open_ai_question(window, cx);
        this.find_sources("o que está sincronizado?", cx);
    });
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("ai-ask", cx);
        window.render_frame(cx);
        window.click("ai-cited-0", cx);
        window.render_frame(cx);
    })
    .unwrap();
    workspace.read_with(cx, |this, _| assert_eq!(this.active_page(), Some(home)));
}

#[gpui_kit::test]
async fn organizing_applies_only_what_is_checked(cx: &mut TestAppContext) {
    let (window, workspace) = open(cx);
    with_ai(cx, &workspace, |_| {
        Ok(r#"{"sugestoes": [
            {"tipo": "renomear", "pagina": 1, "titulo": "Início novo", "motivo": "a"},
            {"tipo": "renomear", "pagina": 2, "titulo": "Não quero", "motivo": "b"},
            {"tipo": "ligar", "pagina": 1, "para": 2, "motivo": "c"}
        ]}"#
        .into())
    });
    update(cx, window, &workspace, |this, window, cx| {
        this.open_ai_organizer(window, cx);
        this.analyze_pages(cx);
    });
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click(("ai-suggestion", 1usize), cx);
        window.render_frame(cx);
        window.click("ai-apply", cx);
        window.render_frame(cx);
    })
    .unwrap();
    cx.run_until_parked();
    let tree = saved(cx, &workspace);
    assert_eq!(tree.all()[0].title, "Início novo");
    assert_ne!(tree.all()[1].title, "Não quero");
    workspace.read_with(cx, |this, _| {
        let links = this.store.backlinks(tree.all()[1].id).unwrap();
        assert!(links.contains(&tree.all()[0].id));
    });
}

fn chat(
    cx: &mut TestAppContext,
    window: WindowHandle<Root>,
    workspace: &Entity<Workspace>,
    text: &str,
) {
    update(cx, window, workspace, |this, window, cx| {
        this.open_chat(window, cx);
        this.send_chat(text.into(), window, cx);
    });
    cx.run_until_parked();
}

#[gpui_kit::test]
async fn the_chat_changes_pages_and_undoes_it_all(cx: &mut TestAppContext) {
    let (window, workspace) = open(cx);
    with_ai(cx, &workspace, |request| {
        assert!(
            request
                .prompt
                .contains("Página aberta:\n<pagina numero=\"1\"")
        );
        // Primeiro lê outra página; com o resultado, age.
        if !request.prompt.contains("<resultado>") {
            return Ok("Vou ler.\n```nebula\n[{\"acao\":\"ler\",\"pagina\":2}]\n```".into());
        }
        assert!(request.prompt.contains("<pagina numero=\"2\""));
        Ok(r##"Pronto, veja [Deploy](pagina:d).
```nebula
[{"acao":"criar_pagina","titulo":"Deploy","icone":"🚀","texto":"# Passos\n- um","dentro_de":1,"apelido":"d"},
 {"acao":"trocar","pagina":1,"de":1,"texto":"Começo novo, com [Deploy](pagina:d)"},
 {"acao":"inserir","pagina":1,"texto":"Fim novo"},
 {"acao":"renomear","pagina":1,"titulo":"Casa"},
 {"acao":"mover","pagina":3,"dentro_de":"d"},
 {"acao":"excluir","pagina":2}]
```"##
            .into())
    });
    let before = saved(cx, &workspace);
    let ids: Vec<PageId> = workspace.read_with(cx, |this, _| {
        this.tree
            .all()
            .iter()
            .filter(|page| !this.tree.is_hidden(page.id))
            .map(|page| page.id)
            .collect()
    });
    let text = active_text(cx, &workspace);
    chat(cx, window, &workspace, "arrume tudo");

    let tree = saved(cx, &workspace);
    let new = tree.all().iter().find(|page| page.title == "Deploy");
    let new = new.expect("a página nova").clone();
    assert_eq!(new.parent, Some(ids[0]));
    assert_eq!(new.icon.as_deref(), Some("🚀"));
    assert_eq!(tree.get(ids[0]).unwrap().title, "Casa");
    assert_eq!(tree.get(ids[2]).unwrap().parent, Some(new.id));
    assert!(tree.get(ids[1]).unwrap().trashed);
    let changed = active_text(cx, &workspace);
    assert!(changed.starts_with("Começo novo, com Deploy"), "{changed}");
    assert!(changed.trim_end().ends_with("Fim novo"), "{changed}");
    workspace.read_with(cx, |this, cx| {
        assert_eq!(this.title_input.read(cx).value().as_ref(), "Casa");
        assert!(this.store.backlinks(new.id).unwrap().contains(&ids[0]));
        assert_eq!(
            this.store.versions(ids[0]).unwrap()[0].reason,
            "Antes da IA"
        );
        let conversation = this.read_flag("ai.chat").unwrap();
        assert!(conversation.contains("nebula://page/"), "{conversation}");
    });

    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click(("chat-undo", 1usize), cx);
        window.render_frame(cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(active_text(cx, &workspace), text);
    let tree = saved(cx, &workspace);
    assert!(tree.get(new.id).unwrap().trashed);
    let place = |tree: &PageTree| -> Vec<_> {
        tree.all()
            .iter()
            .filter(|page| page.id != new.id)
            .map(|page| (page.id, page.title.clone(), page.parent, page.trashed))
            .collect()
    };
    assert_eq!(place(&tree), place(&before));
}

#[gpui_kit::test]
async fn the_chat_reports_failed_actions_to_the_ai(cx: &mut TestAppContext) {
    let (window, workspace) = open(cx);
    with_ai(cx, &workspace, |request| {
        if request.prompt.contains("FALHOU: leia a página antes") {
            assert!(request.prompt.contains("FALHOU: não existe a página"));
            return Ok("Não consegui.".into());
        }
        Ok(r#"```nebula
[{"acao":"apagar_blocos","pagina":2,"de":1},{"acao":"excluir","pagina":99}]
```"#
            .into())
    });
    let before = saved(cx, &workspace);
    chat(cx, window, &workspace, "apague");
    assert_eq!(saved(cx, &workspace), before);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find(("chat-answer", 1usize)).visible());
    })
    .unwrap();
}

#[gpui_kit::test]
async fn undoing_the_chat_keeps_later_edits(cx: &mut TestAppContext) {
    let (window, workspace) = open(cx);
    with_ai(cx, &workspace, |_| {
        Ok(
            "Feito.\n```nebula\n[{\"acao\":\"inserir\",\"pagina\":1,\"texto\":\"Da IA\"}]\n```"
                .into(),
        )
    });
    chat(cx, window, &workspace, "escreva");
    write(cx, window, &workspace, "minha edição ");
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click(("chat-undo", 1usize), cx);
        window.render_frame(cx);
    })
    .unwrap();
    cx.run_until_parked();
    let text = active_text(cx, &workspace);
    assert!(
        text.contains("minha edição") && text.contains("Da IA"),
        "{text}"
    );
    workspace.read_with(cx, |this, _| {
        assert!(this.notice.as_ref().unwrap().contains("histórico"));
    });
}

#[gpui_kit::test]
async fn the_chat_opens_from_the_title_bar_and_sends_with_enter(cx: &mut TestAppContext) {
    let (window, workspace) = open(cx);
    with_ai(cx, &workspace, |request| {
        assert!(request.prompt.contains("não anexou"));
        assert!(request.prompt.ends_with("Pedido da pessoa: oi"));
        Ok("Olá!".into())
    });
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("toggle-ai-chat", cx);
        window.render_frame(cx);
        assert!(window.find("ai-chat").visible());
        window.click("chat-attach", cx);
        window.render_frame(cx);
        window.click("toggle-ai-chat", cx);
        window.render_frame(cx);
        window.click("toggle-ai-chat", cx);
        window.render_frame(cx);
        window.input("oi", cx);
        window.press("enter", cx);
        window.render_frame(cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find(("chat-answer", 1usize)).visible());
        window.click("chat-new", cx);
        window.render_frame(cx);
        assert!(window.find("chat-suggestion-0").visible());
    })
    .unwrap();
}

/// Um Drive na memória, para dois workspaces.
#[derive(Default)]
struct FakeDrive(Vec<(nebula_sync::RemoteFile, Vec<u8>)>, usize);

impl nebula_sync::Remote for FakeDrive {
    fn list(&mut self) -> anyhow::Result<Vec<nebula_sync::RemoteFile>> {
        Ok(self.0.iter().map(|(file, _)| file.clone()).collect())
    }
    fn download(&mut self, id: &str) -> anyhow::Result<Vec<u8>> {
        Ok(self
            .0
            .iter()
            .find(|(file, _)| file.id == id)
            .unwrap()
            .1
            .clone())
    }
    fn save(
        &mut self,
        id: Option<&str>,
        name: &str,
        bytes: &[u8],
    ) -> anyhow::Result<nebula_sync::RemoteFile> {
        self.1 += 1;
        let file = nebula_sync::RemoteFile {
            id: id.unwrap_or(name).into(),
            name: name.into(),
            checksum: self.1.to_string(),
        };
        self.0.retain(|(other, _)| other.id != file.id);
        self.0.push((file.clone(), bytes.to_vec()));
        Ok(file)
    }
}

fn sync(
    cx: &mut TestAppContext,
    window: WindowHandle<Root>,
    workspace: &Entity<Workspace>,
    drive: &mut FakeDrive,
) {
    update(cx, window, workspace, |this, window, cx| {
        let pulled = nebula_sync::pull(drive, &this.store.sync_records().unwrap()).unwrap();
        let uploads = this.merge_remote(pulled, window, cx).unwrap();
        let (sent, error) = nebula_sync::push(drive, uploads);
        assert!(error.is_none());
        nebula_sync::finish(&mut this.store, &sent).unwrap();
    });
    cx.run_until_parked();
}

#[gpui_kit::test]
async fn two_devices_share_pages_even_while_open(cx: &mut TestAppContext) {
    let mut drive = FakeDrive::default();
    let (window_a, a) = open(cx);
    write(cx, window_a, &a, "do primeiro ");
    sync(cx, window_a, &a, &mut drive);

    // O segundo começa com páginas de exemplo próprias, que dão lugar às da conta.
    let (window_b, b) = open(cx);
    sync(cx, window_b, &b, &mut drive);
    let tree = a.read_with(cx, |this, _| this.tree.clone());
    b.read_with(cx, |this, _| {
        let ids =
            |tree: &PageTree| -> HashSet<PageId> { tree.all().iter().map(|p| p.id).collect() };
        assert_eq!(ids(&this.tree), ids(&tree));
    });
    let home = tree.roots().next().unwrap().id;
    update(cx, window_b, &b, |this, window, cx| {
        this.open_page(home, window, cx)
    });
    write(cx, window_b, &b, "do segundo ");
    write(cx, window_a, &a, "mais um ");
    sync(cx, window_b, &b, &mut drive);
    sync(cx, window_a, &a, &mut drive);
    sync(cx, window_b, &b, &mut drive);
    let (text_a, text_b) = (active_text(cx, &a), active_text(cx, &b));
    assert_eq!(text_a, text_b);
    for part in ["do primeiro", "do segundo", "mais um"] {
        assert!(text_a.contains(part), "{part}: {text_a}");
    }

    // Excluída num, some no outro, mesmo aberta.
    update(cx, window_a, &a, |this, window, cx| {
        this.delete_page(home, window, cx)
    });
    sync(cx, window_a, &a, &mut drive);
    sync(cx, window_b, &b, &mut drive);
    b.read_with(cx, |this, _| {
        assert!(this.tree.get(home).is_none());
        assert_ne!(this.active_page(), Some(home));
    });
}

#[gpui_kit::test]
async fn the_docs_open_from_the_sidebar_and_go_back(cx: &mut TestAppContext) {
    let (window, workspace) = open(cx);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("open-docs", cx);
        window.render_frame(cx);
        window.click("doc-novidades", cx);
        window.render_frame(cx);
        assert!(window.find("docs").visible());
    })
    .unwrap();
    update(cx, window, &workspace, |this, window, cx| {
        assert_eq!(this.route(), Some(Route::Docs("novidades")));
        // A sessão guardada volta no mesmo guia.
        let tabs = Tabs::decode(&this.tabs.encode(), &this.tree).unwrap();
        assert_eq!(tabs.route(), Some(Route::Docs("novidades")));
        this.go_back(&GoBack, window, cx);
        assert_eq!(this.route(), Some(Route::Docs(crate::docs::HOME)));
    });
}
