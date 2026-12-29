use super::*;
use gpui_kit::{TestAppContext, WindowHandle, base::Root, size, test::TestWindowExt as _};

pub(crate) fn open(
    cx: &mut TestAppContext,
    doc: PageDoc,
) -> (WindowHandle<Root>, Entity<PageEditor>) {
    cx.update(gpui_kit::init);
    cx.update(crate::init);
    let mut editor = None;
    let window = cx.open_window(size(px(900.), px(700.)), |window, cx| {
        let assets = AssetLibrary::new(std::env::temp_dir().join(format!(
            "nebula-editor-test-{}",
            nebula_model::PageId::new()
        )));
        let view = cx.new(|cx| PageEditor::new(doc, assets, window, cx));
        editor = Some(view.clone());
        let page = cx.new(|_| Page(view));
        Root::new(page, window, cx)
    });
    let editor = editor.unwrap();
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        editor.update(cx, |editor, cx| editor.focus_start(window, cx));
        window.render_frame(cx);
    })
    .unwrap();
    (window, editor)
}

/// O editor com a margem da página, como no app (a alça fica nela).
struct Page(Entity<PageEditor>);

impl Render for Page {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().pl_12().child(self.0.clone())
    }
}

/// Digita `text` e aperta `keys` em ordem; cada item é texto ou uma tecla
/// entre colchetes, como `"[enter]"`.
pub(crate) fn type_keys(cx: &mut TestAppContext, window: WindowHandle<Root>, steps: &[&str]) {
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

fn blocks(cx: &mut TestAppContext, editor: &Entity<PageEditor>) -> Vec<(BlockKind, u8, String)> {
    editor.read_with(cx, |editor, _| {
        editor
            .doc()
            .blocks()
            .into_iter()
            .map(|block| (block.kind, block.indent, block.text))
            .collect()
    })
}

fn p(text: &str) -> (BlockKind, u8, String) {
    (BlockKind::Paragraph, 0, text.into())
}

#[gpui_kit::test]
async fn typing_and_enter_create_blocks(cx: &mut TestAppContext) {
    let (window, editor) = open(cx, PageDoc::new());
    type_keys(
        cx,
        window,
        &["Primeira linha", "[enter]", "Segunda", "[enter]", "[enter]"],
    );
    assert_eq!(
        blocks(cx, &editor),
        [p("Primeira linha"), p("Segunda"), p(""), p("")]
    );
}

#[gpui_kit::test]
async fn enter_in_the_middle_splits_the_text(cx: &mut TestAppContext) {
    let (window, editor) = open(cx, PageDoc::new());
    type_keys(
        cx,
        window,
        &[
            "olámundo",
            "[left]",
            "[left]",
            "[left]",
            "[left]",
            "[left]",
            "[enter]",
        ],
    );
    assert_eq!(blocks(cx, &editor), [p("olá"), p("mundo")]);
    // O cursor fica no começo do bloco novo: Backspace junta de volta.
    type_keys(cx, window, &["[backspace]"]);
    assert_eq!(blocks(cx, &editor), [p("olámundo")]);
}

#[gpui_kit::test]
async fn markdown_shortcuts_change_the_block_kind(cx: &mut TestAppContext) {
    let (window, editor) = open(cx, PageDoc::new());
    type_keys(
        cx,
        window,
        &[
            "## ",
            "Instalação",
            "[enter]",
            "- ",
            "um",
            "[enter]",
            "dois",
        ],
    );
    assert_eq!(
        blocks(cx, &editor),
        [
            (BlockKind::Heading2, 0, "Instalação".into()),
            (BlockKind::Bullet, 0, "um".into()),
            (BlockKind::Bullet, 0, "dois".into()),
        ]
    );
    // Enter num item vazio sai da lista.
    type_keys(cx, window, &["[enter]", "[enter]", "fim"]);
    assert_eq!(blocks(cx, &editor).last(), Some(&p("fim")));
}

#[gpui_kit::test]
async fn divider_shortcut_inserts_a_divider_and_moves_on(cx: &mut TestAppContext) {
    let (window, editor) = open(cx, PageDoc::new());
    type_keys(cx, window, &["---", "depois"]);
    assert_eq!(
        blocks(cx, &editor),
        [(BlockKind::Divider, 0, String::new()), p("depois")]
    );
    // Backspace no começo do bloco depois da divisória apaga a divisória.
    type_keys(cx, window, &["[home]", "[home]", "[backspace]"]);
    assert_eq!(blocks(cx, &editor), [p("depois")]);
}

#[gpui_kit::test]
async fn tab_indents_lists_and_backspace_unwinds(cx: &mut TestAppContext) {
    let (window, editor) = open(cx, PageDoc::new());
    type_keys(cx, window, &["- ", "pai", "[enter]", "[tab]", "filho"]);
    assert_eq!(
        blocks(cx, &editor)[1],
        (BlockKind::Bullet, 1, "filho".into())
    );
    type_keys(cx, window, &["[shift-tab]"]);
    assert_eq!(blocks(cx, &editor)[1].1, 0);
    type_keys(cx, window, &["[tab]", "[home]", "[backspace]"]);
    assert_eq!(
        blocks(cx, &editor)[1],
        (BlockKind::Paragraph, 1, "filho".into()),
        "vira parágrafo"
    );
    type_keys(cx, window, &["[backspace]"]);
    assert_eq!(blocks(cx, &editor)[1], p("filho"), "desindenta");
    type_keys(cx, window, &["[backspace]"]);
    assert_eq!(
        blocks(cx, &editor),
        [(BlockKind::Bullet, 0, "paifilho".into())],
        "junta"
    );
}

#[gpui_kit::test]
async fn undo_and_redo_go_through_the_document(cx: &mut TestAppContext) {
    let (window, editor) = open(cx, PageDoc::new());
    type_keys(cx, window, &["abc", "[enter]", "def"]);
    assert_eq!(blocks(cx, &editor), [p("abc"), p("def")]);
    type_keys(cx, window, &["[secondary-z]"]);
    assert_eq!(blocks(cx, &editor), [p("abc"), p("")]);
    type_keys(cx, window, &["[secondary-z]"]);
    assert_eq!(blocks(cx, &editor), [p("abc")]);
    type_keys(cx, window, &["[secondary-shift-z]"]);
    assert_eq!(blocks(cx, &editor), [p("abc"), p("")]);
}

#[gpui_kit::test]
async fn arrows_move_between_blocks(cx: &mut TestAppContext) {
    let doc = PageDoc::with_blocks(&[
        (BlockKind::Paragraph, 0, "um"),
        (BlockKind::Divider, 0, ""),
        (BlockKind::Paragraph, 0, "dois"),
    ]);
    let ids: Vec<BlockId> = doc.blocks().iter().map(|block| block.id).collect();
    let (window, editor) = open(cx, doc);
    let focused =
        |cx: &mut TestAppContext| editor.read_with(cx, |editor, _| editor.focused_block());
    assert_eq!(focused(cx), Some(ids[0]));
    type_keys(cx, window, &["[down]"]);
    assert_eq!(focused(cx), Some(ids[2]), "pula a divisória");
    type_keys(cx, window, &["[up]"]);
    assert_eq!(focused(cx), Some(ids[0]));
    type_keys(cx, window, &["[right]"]);
    assert_eq!(
        focused(cx),
        Some(ids[2]),
        "↑ põe o cursor no fim; → no fim passa para o próximo"
    );
    type_keys(cx, window, &["X"]);
    assert_eq!(blocks(cx, &editor)[2], p("Xdois"));
}

#[gpui_kit::test]
async fn up_in_the_first_block_asks_for_the_title(cx: &mut TestAppContext) {
    let (window, editor) = open(cx, PageDoc::new());
    let events = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let seen = events.clone();
    cx.update(|cx| {
        cx.subscribe(&editor, move |_, event: &EditorEvent, _| {
            seen.borrow_mut().push(event.clone())
        })
        .detach()
    });
    type_keys(cx, window, &["[up]", "x"]);
    assert!(events.borrow().contains(&EditorEvent::FocusTitle));
    assert!(events.borrow().contains(&EditorEvent::Changed));
}

#[gpui_kit::test]
async fn clicking_a_checkbox_toggles_the_task(cx: &mut TestAppContext) {
    let doc = PageDoc::with_blocks(&[(BlockKind::Todo, 0, "revisar PR")]);
    let id = doc.blocks()[0].id;
    let (window, editor) = open(cx, doc);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click(("todo", 0usize), cx);
    })
    .unwrap();
    assert!(editor.read_with(cx, |editor, _| editor.doc().block(id).unwrap().checked));
}

fn slash_open(cx: &mut TestAppContext, editor: &Entity<PageEditor>) -> bool {
    editor.read_with(cx, |editor, _| editor.slash.is_some())
}

#[gpui_kit::test]
async fn slash_menu_filters_and_applies_with_enter(cx: &mut TestAppContext) {
    let (window, editor) = open(cx, PageDoc::new());
    type_keys(cx, window, &["/"]);
    assert!(slash_open(cx, &editor));
    type_keys(cx, window, &["tit", "[enter]", "Visão geral"]);
    assert!(!slash_open(cx, &editor));
    assert_eq!(
        blocks(cx, &editor),
        [(BlockKind::Heading1, 0, "Visão geral".into())]
    );
}

#[gpui_kit::test]
async fn slash_menu_arrows_choose_the_item(cx: &mut TestAppContext) {
    let (window, editor) = open(cx, PageDoc::new());
    type_keys(
        cx,
        window,
        &["/", "[down]", "[down]", "[up]", "[down]", "[enter]"],
    );
    assert_eq!(
        blocks(cx, &editor),
        [(BlockKind::Heading2, 0, String::new())]
    );
}

#[gpui_kit::test]
async fn slash_menu_keeps_the_text_before_the_slash(cx: &mut TestAppContext) {
    let (window, editor) = open(cx, PageDoc::new());
    type_keys(cx, window, &["veja ", "/", "codigo", "[enter]"]);
    assert_eq!(blocks(cx, &editor), [(BlockKind::Code, 0, "veja ".into())]);
}

#[gpui_kit::test]
async fn escape_closes_the_menu_and_keeps_the_text(cx: &mut TestAppContext) {
    let (window, editor) = open(cx, PageDoc::new());
    type_keys(cx, window, &["/", "tit", "[escape]"]);
    assert!(!slash_open(cx, &editor));
    type_keys(cx, window, &["[enter]"]);
    assert_eq!(blocks(cx, &editor), [p("/tit"), p("")]);
}

#[gpui_kit::test]
async fn slash_inside_a_word_does_not_open_the_menu(cx: &mut TestAppContext) {
    let (window, editor) = open(cx, PageDoc::new());
    type_keys(cx, window, &["e", "/", "ou"]);
    assert!(!slash_open(cx, &editor));
    assert_eq!(blocks(cx, &editor), [p("e/ou")]);
}

#[gpui_kit::test]
async fn slash_divider_adds_a_paragraph_below(cx: &mut TestAppContext) {
    let (window, editor) = open(cx, PageDoc::new());
    type_keys(cx, window, &["/", "divisoria", "[enter]", "depois"]);
    assert_eq!(
        blocks(cx, &editor),
        [(BlockKind::Divider, 0, String::new()), p("depois")]
    );
}

#[gpui_kit::test]
async fn clicking_a_slash_item_applies_it(cx: &mut TestAppContext) {
    let (window, editor) = open(cx, PageDoc::new());
    type_keys(cx, window, &["/"]);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        let block = window.find(("block", 0usize)).bounds();
        let menu = window.find("slash-menu").bounds();
        assert!(
            menu.top() >= block.top() + px(20.),
            "abaixo do bloco: {menu:?} {block:?}"
        );
        assert!(
            (menu.left() - block.left()).abs() < px(1.),
            "alinhado: {menu:?} {block:?}"
        );
        assert!(
            menu.size.height > px(200.) && menu.size.width == px(300.),
            "{menu:?}"
        );
        window.click(("slash-item", 6usize), cx);
    })
    .unwrap();
    cx.run_until_parked();
    type_keys(cx, window, &["comprar café"]);
    assert_eq!(
        blocks(cx, &editor),
        [(BlockKind::Todo, 0, "comprar café".into())]
    );
}

fn bind_format_keys(cx: &mut TestAppContext) {
    use gpui_kit::KeyBinding;
    let context = Some(crate::EDITOR_CONTEXT);
    cx.update(|cx| {
        cx.bind_keys([
            KeyBinding::new("cmd-b", ToggleBold, context),
            KeyBinding::new("cmd-i", ToggleItalic, context),
            KeyBinding::new("cmd-e", ToggleCode, context),
            KeyBinding::new("cmd-k", EditLink, context),
        ])
    });
}

fn spans(
    cx: &mut TestAppContext,
    editor: &Entity<PageEditor>,
    index: usize,
) -> Vec<nebula_model::Span> {
    editor.read_with(cx, |editor, _| editor.doc().blocks()[index].spans.clone())
}

#[gpui_kit::test]
async fn shortcuts_format_the_selection_and_draw_it(cx: &mut TestAppContext) {
    let (window, editor) = open(cx, PageDoc::new());
    bind_format_keys(cx);
    type_keys(
        cx,
        window,
        &[
            "um texto",
            "[shift-left]",
            "[shift-left]",
            "[shift-left]",
            "[shift-left]",
            "[shift-left]",
            "[cmd-b]",
            "[cmd-i]",
        ],
    );
    let spans = spans(cx, &editor, 0);
    assert_eq!(spans.len(), 1);
    assert_eq!(spans[0].range, 3..8);
    assert!(spans[0].marks.bold && spans[0].marks.italic);
    let drawn = editor.read_with(cx, |editor, cx| editor.rows[0].input.decorations_len(cx));
    assert_eq!(drawn, 1, "o campo desenha a marca");

    // De novo desliga; ⌘Z desfaz.
    type_keys(cx, window, &["[cmd-b]"]);
    assert!(!spans_of(cx, &editor)[0].marks.bold);
    type_keys(cx, window, &["[secondary-z]"]);
    assert!(spans_of(cx, &editor)[0].marks.bold);
}

fn spans_of(cx: &mut TestAppContext, editor: &Entity<PageEditor>) -> Vec<nebula_model::Span> {
    spans(cx, editor, 0)
}

#[gpui_kit::test]
async fn inline_markdown_formats_and_stops_at_the_edge(cx: &mut TestAppContext) {
    let (window, editor) = open(cx, PageDoc::new());
    type_keys(
        cx,
        window,
        &["rode **", "cargo", "**", " e `", "ls", "`", " fim"],
    );
    assert_eq!(blocks(cx, &editor), [p("rode cargo e ls fim")]);
    let spans = spans_of(cx, &editor);
    assert_eq!(spans.len(), 2, "{spans:?}");
    assert_eq!((spans[0].range.clone(), spans[0].marks.bold), (5..10, true));
    assert_eq!(
        (spans[1].range.clone(), spans[1].marks.code),
        (13..15, true)
    );
}

#[gpui_kit::test]
async fn format_bar_appears_on_selection(cx: &mut TestAppContext) {
    let (window, editor) = open(cx, PageDoc::new());
    type_keys(cx, window, &["olá mundo"]);
    let bar = |cx: &mut TestAppContext| {
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.try_find("format-bar").is_some()
        })
        .unwrap()
    };
    assert!(!bar(cx));
    type_keys(
        cx,
        window,
        &[
            "[shift-left]",
            "[shift-left]",
            "[shift-left]",
            "[shift-left]",
            "[shift-left]",
        ],
    );
    assert!(bar(cx), "selecionar mostra a barra");
    cx.update_window(window.into(), |_, window, cx| {
        let bar = window.find("format-bar").bounds();
        let block = window.find(("block", 0usize)).bounds();
        assert!(
            bar.top() >= block.top() + px(20.),
            "abaixo da linha: {bar:?} {block:?}"
        );
        window.click("format-strike", cx);
    })
    .unwrap();
    cx.run_until_parked();
    let spans = spans_of(cx, &editor);
    assert_eq!(
        (spans[0].range.clone(), spans[0].marks.strike),
        (5..10, true)
    );
    type_keys(cx, window, &["[right]"]);
    assert!(!bar(cx), "sem seleção some");
}

#[gpui_kit::test]
async fn links_are_added_shown_and_removed(cx: &mut TestAppContext) {
    let (window, editor) = open(cx, PageDoc::new());
    bind_format_keys(cx);
    type_keys(
        cx,
        window,
        &[
            "veja a doc",
            "[shift-left]",
            "[shift-left]",
            "[shift-left]",
            "[cmd-k]",
        ],
    );
    assert!(editor.read_with(cx, |editor, _| editor.link_edit.is_some()));
    type_keys(cx, window, &["https://loro.dev", "[enter]"]);
    assert_eq!(
        blocks(cx, &editor),
        [p("veja a doc")],
        "Enter no link não quebra o bloco"
    );
    let spans = spans_of(cx, &editor);
    assert_eq!(spans[0].range, 7..10);
    assert_eq!(spans[0].marks.link.as_deref(), Some("https://loro.dev"));

    // Cursor dentro do link mostra o link; "Remover" tira.
    type_keys(cx, window, &["[left]"]);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("link-remove", cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert!(spans_of(cx, &editor).is_empty());
}

#[gpui_kit::test]
async fn cmd_k_without_selection_asks_for_the_palette(cx: &mut TestAppContext) {
    let (window, editor) = open(cx, PageDoc::new());
    bind_format_keys(cx);
    let events = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let seen = events.clone();
    cx.update(|cx| {
        cx.subscribe(&editor, move |_, event: &EditorEvent, _| {
            seen.borrow_mut().push(event.clone())
        })
        .detach()
    });
    type_keys(cx, window, &["texto", "[cmd-k]"]);
    assert!(events.borrow().contains(&EditorEvent::OpenCommandPalette));
    assert!(editor.read_with(cx, |editor, _| editor.link_edit.is_none()));
}

#[gpui_kit::test]
async fn dragging_the_handle_moves_the_block_with_its_children(cx: &mut TestAppContext) {
    let doc = PageDoc::with_blocks(&[
        (BlockKind::Bullet, 0, "A"),
        (BlockKind::Bullet, 1, "A1"),
        (BlockKind::Bullet, 0, "B"),
        (BlockKind::Paragraph, 0, "C"),
    ]);
    let (window, editor) = open(cx, doc);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(
            !window.find(("drag", 0usize)).visible(),
            "só aparece no hover"
        );
        window.hover(("frame", 0usize), cx);
        window.drag_to(("drag", 0usize), ("drop-after", 3usize), cx);
    })
    .unwrap();
    cx.run_until_parked();
    let texts: Vec<(u8, String)> = blocks(cx, &editor)
        .into_iter()
        .map(|(_, indent, text)| (indent, text))
        .collect();
    assert_eq!(
        texts,
        [(0, "B"), (0, "C"), (0, "A"), (1, "A1")].map(|(i, t)| (i, t.to_string()))
    );
    // ⌘Z desfaz o arrasto.
    type_keys(cx, window, &["[secondary-z]"]);
    assert_eq!(blocks(cx, &editor)[0].2, "A");
}

#[gpui_kit::test]
async fn dragging_to_the_side_makes_columns(cx: &mut TestAppContext) {
    let doc = PageDoc::with_blocks(&[
        (BlockKind::Paragraph, 0, "A"),
        (BlockKind::Paragraph, 0, "B"),
        (BlockKind::Paragraph, 0, "C"),
    ]);
    let (window, editor) = open(cx, doc);
    let drag = |cx: &mut TestAppContext, from: usize, to: (&'static str, usize)| {
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.hover(("frame", from), cx);
            window.drag_to(("drag", from), to, cx);
        })
        .unwrap();
        cx.run_until_parked();
    };
    // C para o lado de A: duas colunas, B continua embaixo.
    drag(cx, 2, ("drop-beside", 0));
    let texts: Vec<String> = blocks(cx, &editor).into_iter().map(|b| b.2).collect();
    assert_eq!(texts, ["A", "C", "B"]);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        let left = window.find(("frame", 0usize)).bounds();
        let right = window.find(("frame", 1usize)).bounds();
        assert!(
            right.left() > left.right(),
            "lado a lado: {left:?} {right:?}"
        );
        assert_eq!(left.top(), right.top());
        let below = window.find(("frame", 2usize)).bounds();
        assert!(below.top() >= left.bottom(), "B fica embaixo do grupo");
        assert!(window.try_find(("columns", 0usize)).is_some());
    })
    .unwrap();
    // B para baixo de C: entra na coluna da direita.
    drag(cx, 2, ("drop-after", 1));
    editor.read_with(cx, |editor, _| {
        assert_eq!(editor.groups.len(), 1);
        assert_eq!(editor.groups[0].columns, vec![vec![0], vec![1, 2]]);
    });
    // ⌘Z desfaz; desfazendo de novo, a página volta a ser uma coluna só.
    type_keys(cx, window, &["[secondary-z]", "[secondary-z]"]);
    editor.read_with(cx, |editor, _| assert!(editor.groups.is_empty()));
    let texts: Vec<String> = blocks(cx, &editor).into_iter().map(|b| b.2).collect();
    assert_eq!(texts, ["A", "B", "C"]);
}

#[gpui_kit::test]
async fn columns_widen_the_whole_page_in_one_line(cx: &mut TestAppContext) {
    let doc = PageDoc::with_blocks(&[
        (BlockKind::Paragraph, 0, "A"),
        (BlockKind::Paragraph, 0, "B"),
        (BlockKind::Divider, 0, ""),
    ]);
    let ids: Vec<BlockId> = doc.blocks().iter().map(|block| block.id).collect();
    let (window, editor) = open(cx, doc);
    // Num texto estreito, sobra espaço dos lados na janela de teste.
    editor.update(cx, |editor, cx| editor.set_column_width(400., cx));
    let edges = |cx: &mut TestAppContext| {
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.render_frame(cx);
            let page = window.find("page-editor").bounds();
            let alone = window.find(("block", 2usize)).bounds();
            let group = window
                .try_find(("columns", 0usize))
                .map(|group| group.bounds());
            let last = window.find(("block", 1usize)).bounds();
            (page, alone, group, last)
        })
        .unwrap()
    };
    let (page, alone, _, _) = edges(cx);
    let margins = |page: gpui_kit::Bounds<gpui_kit::Pixels>,
                   block: gpui_kit::Bounds<gpui_kit::Pixels>| {
        (block.left() - page.left(), page.right() - block.right())
    };
    let (left, right) = margins(page, alone);
    assert!(
        (left - right).abs() < px(1.),
        "centralizado: {left:?} {right:?}"
    );
    let narrow = alone.size.width;

    editor.update(cx, |editor, cx| {
        editor.doc_mut().move_beside(ids[1], ids[0]).unwrap();
        cx.notify();
    });
    cx.update_window(window.into(), |_, window, cx| {
        editor.update(cx, |editor, cx| editor.sync(window, cx))
    })
    .unwrap();
    let (page, alone, group, last) = edges(cx);
    let group = group.expect("há um grupo de colunas");
    assert!(alone.size.width > narrow * 1.5, "a página toda alargou");
    assert!(
        (alone.left() - group.left()).abs() < px(1.),
        "{alone:?} {group:?}"
    );
    assert!((alone.right() - group.right()).abs() < px(1.));
    assert!(
        (last.right() - group.right()).abs() < px(1.),
        "o bloco da direita vai até a margem: {last:?} {group:?}"
    );
    assert!(group.left() >= page.left() && group.right() <= page.right());
}

#[gpui_kit::test]
async fn a_tiny_sideways_scroll_of_code_goes_back(cx: &mut TestAppContext) {
    let long = "x".repeat(600);
    let doc = PageDoc::with_blocks(&[(BlockKind::Code, 0, &long)]);
    let (window, editor) = open(cx, doc);
    let scroll = |cx: &mut TestAppContext, x: f32| {
        let state = editor.read_with(cx, |editor, _| editor.rows[0].input.code().unwrap().clone());
        state.update(cx, |state, cx| {
            state.set_scroll_offset(gpui_kit::point(px(x), px(0.)), cx)
        });
        for _ in 0..3 {
            cx.update_window(window.into(), |_, window, cx| window.render_frame(cx))
                .unwrap();
            cx.run_until_parked();
        }
        state.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(400));
        for _ in 0..3 {
            cx.run_until_parked();
            cx.update_window(window.into(), |_, window, cx| window.render_frame(cx))
                .unwrap();
        }
        state.read_with(cx, |state, _| state.scroll_offset().x)
    };
    cx.update_window(window.into(), |_, window, cx| window.render_frame(cx))
        .unwrap();
    assert_eq!(
        scroll(cx, -80.),
        px(-80.),
        "rolar de verdade continua valendo"
    );
    assert_eq!(scroll(cx, -3.), px(0.));
}

#[gpui_kit::test]
async fn slash_makes_a_toggle_heading(cx: &mut TestAppContext) {
    let doc = PageDoc::with_blocks(&[(BlockKind::Paragraph, 0, ""), (BlockKind::Toc, 0, "")]);
    let id = doc.blocks()[0].id;
    let (window, editor) = open(cx, doc);
    cx.update_window(window.into(), |_, window, cx| {
        editor.update(cx, |editor, cx| editor.focus_block(id, None, window, cx));
        window.render_frame(cx);
    })
    .unwrap();
    type_keys(cx, window, &["/", "recolhível 2", "[enter]", "Processos"]);
    editor.read_with(cx, |editor, _| {
        let block = &editor.rows[0].block;
        assert_eq!((block.kind, block.level), (BlockKind::Toggle, 2));
        assert_eq!(block.text, "Processos");
        assert_eq!(editor.outline.len(), 1, "aparece no sumário");
        let style = editor.text_style(block);
        assert_eq!(style.size, TextStyle::of(block).size);
        assert!(style.size > 20.);
    });
}

#[gpui_kit::test]
async fn enter_in_a_column_stays_in_the_column(cx: &mut TestAppContext) {
    let mut doc = PageDoc::with_blocks(&[
        (BlockKind::Paragraph, 0, "A"),
        (BlockKind::Paragraph, 0, "B"),
    ]);
    let ids: Vec<BlockId> = doc.blocks().iter().map(|block| block.id).collect();
    doc.move_beside(ids[1], ids[0]).unwrap();
    let (window, editor) = open(cx, doc);
    cx.update_window(window.into(), |_, window, cx| {
        editor.update(cx, |editor, cx| {
            editor.focus_block(ids[0], None, window, cx)
        });
        window.render_frame(cx);
    })
    .unwrap();
    type_keys(cx, window, &["[enter]", "novo"]);
    editor.read_with(cx, |editor, _| {
        let texts: Vec<&str> = editor
            .rows
            .iter()
            .map(|row| row.block.text.as_str())
            .collect();
        assert_eq!(texts, ["A", "novo", "B"]);
        assert_eq!(editor.groups[0].columns, vec![vec![0, 1], vec![2]]);
    });
}

fn set_clipboard(cx: &mut TestAppContext, text: &str) {
    let text = text.to_string();
    cx.update(|cx| cx.write_to_clipboard(ClipboardItem::new_string(text)));
}

fn clipboard(cx: &mut TestAppContext) -> String {
    cx.update(|cx| {
        cx.read_from_clipboard()
            .and_then(|item| item.text())
            .unwrap_or_default()
    })
}

#[gpui_kit::test]
async fn pasting_markdown_into_an_empty_block_creates_blocks(cx: &mut TestAppContext) {
    let (window, editor) = open(cx, PageDoc::new());
    set_clipboard(
        cx,
        "## Instalar\n- rode `cargo build`\n- [x] pronto\n```sh\nls -la\n```",
    );
    type_keys(cx, window, &["[secondary-v]"]);
    assert_eq!(
        blocks(cx, &editor),
        [
            (BlockKind::Heading2, 0, "Instalar".into()),
            (BlockKind::Bullet, 0, "rode cargo build".into()),
            (BlockKind::Todo, 0, "pronto".into()),
            (BlockKind::Code, 0, "ls -la".into()),
        ]
    );
    assert!(spans(cx, &editor, 1)[0].marks.code);
    // O cursor fica no fim do último bloco colado.
    type_keys(cx, window, &["!"]);
    assert_eq!(blocks(cx, &editor)[3].2, "ls -la!");
}

#[gpui_kit::test]
async fn pasting_in_the_middle_wraps_around_the_cursor(cx: &mut TestAppContext) {
    let (window, editor) = open(cx, PageDoc::new());
    type_keys(cx, window, &["antes depois"]);
    for _ in 0.."depois".len() {
        type_keys(cx, window, &["[left]"]);
    }
    set_clipboard(cx, "um\n- dois\ntrês");
    type_keys(cx, window, &["[secondary-v]"]);
    assert_eq!(
        blocks(cx, &editor),
        [
            p("antes um"),
            (BlockKind::Bullet, 0, "dois".into()),
            p("trêsdepois"),
        ]
    );
    // Uma linha só continua colando dentro do bloco.
    set_clipboard(cx, "X");
    type_keys(cx, window, &["[secondary-v]"]);
    assert_eq!(blocks(cx, &editor)[2], p("trêsXdepois"));
}

#[gpui_kit::test]
async fn escape_selects_blocks_to_copy_and_delete(cx: &mut TestAppContext) {
    let doc = PageDoc::with_blocks(&[
        (BlockKind::Heading1, 0, "Título"),
        (BlockKind::Bullet, 0, "um"),
        (BlockKind::Bullet, 0, "dois"),
    ]);
    let (window, editor) = open(cx, doc);
    let selection =
        |cx: &mut TestAppContext| editor.read_with(cx, |editor, _| editor.selected_rows());
    type_keys(cx, window, &["[escape]"]);
    assert_eq!(selection(cx), Some(0..=0));
    type_keys(cx, window, &["[shift-down]", "[secondary-c]"]);
    assert_eq!(selection(cx), Some(0..=1));
    assert_eq!(clipboard(cx), "# Título\n- um");

    type_keys(cx, window, &["[backspace]"]);
    assert_eq!(blocks(cx, &editor), [(BlockKind::Bullet, 0, "dois".into())]);
    assert_eq!(selection(cx), None);
    type_keys(cx, window, &["[secondary-z]"]);
    assert_eq!(blocks(cx, &editor).len(), 3, "⌘Z devolve os blocos");
}

#[gpui_kit::test]
async fn cmd_a_twice_selects_every_block(cx: &mut TestAppContext) {
    let doc = PageDoc::with_blocks(&[
        (BlockKind::Paragraph, 0, "um"),
        (BlockKind::Paragraph, 0, "dois"),
        (BlockKind::Paragraph, 0, "três"),
    ]);
    let (window, editor) = open(cx, doc);
    type_keys(cx, window, &["[secondary-a]"]);
    assert_eq!(
        editor.read_with(cx, |editor, _| editor.selected_rows()),
        None,
        "1º ⌘A: o texto"
    );
    type_keys(cx, window, &["[secondary-a]"]);
    assert_eq!(
        editor.read_with(cx, |editor, _| editor.selected_rows()),
        Some(0..=2)
    );
    type_keys(cx, window, &["[secondary-x]"]);
    assert_eq!(clipboard(cx), "um\ndois\ntrês");
    assert_eq!(blocks(cx, &editor), [p("")]);
}

#[gpui_kit::test]
async fn toggles_hold_children_and_collapse(cx: &mut TestAppContext) {
    let (window, editor) = open(cx, PageDoc::new());
    type_keys(
        cx,
        window,
        &["/", "recolh", "[enter]", "Detalhes", "[enter]", "escondido"],
    );
    assert_eq!(
        blocks(cx, &editor),
        [
            (BlockKind::Toggle, 0, "Detalhes".into()),
            (BlockKind::Paragraph, 1, "escondido".into()),
        ],
        "Enter no título cria um filho dentro"
    );
    // Sai do toggle e escreve um bloco depois dele.
    type_keys(cx, window, &["[enter]", "[backspace]", "fora"]);
    assert_eq!(
        blocks(cx, &editor).last(),
        Some(&p("fora")),
        "Backspace desindenta"
    );
    type_keys(cx, window, &["[enter]", "depois"]);

    click(cx, window, ("toggle-arrow", 0));
    let visible = |cx: &mut TestAppContext| {
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.try_find(("block", 1usize)).is_some()
        })
        .unwrap()
    };
    assert!(editor.read_with(cx, |editor, _| editor.doc().blocks()[0].collapsed));
    assert!(!visible(cx), "o filho some");
    // Do último bloco, ↑↑ chega ao toggle pulando o filho escondido.
    type_keys(cx, window, &["[up]", "[up]"]);
    let first = editor.read_with(cx, |editor, _| editor.doc().blocks()[0].id);
    assert_eq!(
        editor.read_with(cx, |editor, _| editor.focused_block()),
        Some(first)
    );
    // Enter no toggle recolhido continua depois dos filhos.
    type_keys(cx, window, &["[enter]", "novo"]);
    let all = blocks(cx, &editor);
    assert_eq!(all[2], p("novo"), "{all:?}");
    click(cx, window, ("toggle-arrow", 0));
    assert!(visible(cx), "expandir mostra de novo");
}

#[gpui_kit::test]
async fn code_blocks_get_a_filename(cx: &mut TestAppContext) {
    let doc = PageDoc::with_blocks(&[(BlockKind::Code, 0, "fn main() {}")]);
    let (window, editor) = open(cx, doc);
    click(cx, window, ("code-filename", 0));
    assert!(editor.read_with(cx, |editor, _| editor.filename_edit.is_some()));
    // Backspace e Enter no campo do nome não mexem no bloco de código.
    type_keys(cx, window, &["src/mainx", "[backspace]", ".rs", "[enter]"]);
    let block = editor.read_with(cx, |editor, _| editor.doc().blocks()[0].clone());
    assert_eq!(
        (block.kind, block.filename.as_str()),
        (BlockKind::Code, "src/main.rs")
    );
    assert_eq!(block.text, "fn main() {}");
    assert!(editor.read_with(cx, |editor, _| editor.filename_edit.is_none()));
}

#[gpui_kit::test]
async fn dragging_in_the_margin_selects_blocks(cx: &mut TestAppContext) {
    let doc = PageDoc::with_blocks(&[
        (BlockKind::Paragraph, 0, "um"),
        (BlockKind::Paragraph, 0, "dois"),
        (BlockKind::Paragraph, 0, "três"),
        (BlockKind::Paragraph, 0, "quatro"),
    ]);
    let (window, editor) = open(cx, doc);
    let selected =
        |cx: &mut TestAppContext| editor.read_with(cx, |editor, _| editor.selected_rows());
    let center = |window: &mut Window, id: (&'static str, usize)| window.find(id).bounds().center();
    // Um ponto na margem esquerda ou direita da linha `index`.
    let margin = |window: &mut Window, side: &str, index: usize| {
        let row = window.find(("row", index)).bounds();
        let x = if side == "left" {
            row.left() + px(12.)
        } else {
            row.right() - px(12.)
        };
        gpui_kit::point(x, row.center().y)
    };

    // Um clique na margem não seleciona nada.
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        let at = margin(window, "left", 1);
        window.drag(at, at, cx);
    })
    .unwrap();
    assert_eq!(selected(cx), None);

    // Da margem esquerda do 2º bloco até o texto do 4º.
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        let from = margin(window, "left", 1);
        let to = center(window, ("block", 3));
        window.drag(from, to, cx);
    })
    .unwrap();
    assert_eq!(selected(cx), Some(1..=3));
    // De baixo para cima, pela margem direita.
    cx.update_window(window.into(), |_, window, cx| {
        let from = margin(window, "right", 2);
        let to = margin(window, "right", 0);
        window.drag(from, to, cx);
    })
    .unwrap();
    assert_eq!(selected(cx), Some(0..=2));
    // Com a seleção feita pelo mouse, o teclado age nos blocos.
    type_keys(cx, window, &["[backspace]"]);
    let texts: Vec<String> = editor.read_with(cx, |editor, _| {
        editor.doc().blocks().into_iter().map(|b| b.text).collect()
    });
    assert_eq!(texts, ["quatro"]);
}

#[gpui_kit::test]
async fn dragging_inside_the_text_selects_text_not_blocks(cx: &mut TestAppContext) {
    let doc = PageDoc::with_blocks(&[
        (BlockKind::Paragraph, 0, "um texto comprido"),
        (BlockKind::Paragraph, 0, "dois"),
    ]);
    let (window, editor) = open(cx, doc);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        let from = window.find(("block", 0usize)).bounds().center();
        let to = window.find(("block", 1usize)).bounds().center();
        window.drag(from, to, cx);
    })
    .unwrap();
    assert_eq!(
        editor.read_with(cx, |editor, _| editor.selected_rows()),
        None
    );
}

#[gpui_kit::test]
async fn shift_click_selects_a_range_of_blocks(cx: &mut TestAppContext) {
    let doc = PageDoc::with_blocks(&[
        (BlockKind::Paragraph, 0, "um"),
        (BlockKind::Paragraph, 0, "dois"),
        (BlockKind::Paragraph, 0, "três"),
        (BlockKind::Paragraph, 0, "quatro"),
    ]);
    let (window, editor) = open(cx, doc);
    let shift = gpui_kit::Modifiers {
        shift: true,
        ..Default::default()
    };
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click_with_modifiers(("block", 2usize), shift, cx);
    })
    .unwrap();
    assert_eq!(
        editor.read_with(cx, |editor, _| editor.selected_rows()),
        Some(0..=2)
    );
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click_with_modifiers(("block", 3usize), shift, cx);
    })
    .unwrap();
    assert_eq!(
        editor.read_with(cx, |editor, _| editor.selected_rows()),
        Some(0..=3),
        "estende"
    );
    type_keys(cx, window, &["[backspace]"]);
    assert_eq!(blocks(cx, &editor), [p("")]);
}

#[gpui_kit::test]
async fn shift_arrows_at_the_edge_start_a_block_selection(cx: &mut TestAppContext) {
    let doc = PageDoc::with_blocks(&[
        (BlockKind::Bullet, 0, "a"),
        (BlockKind::Bullet, 0, "b"),
        (BlockKind::Bullet, 0, "c"),
    ]);
    let (window, editor) = open(cx, doc);
    type_keys(cx, window, &["[down]", "[shift-down]"]);
    assert_eq!(
        editor.read_with(cx, |editor, _| editor.selected_rows()),
        Some(1..=2)
    );
    type_keys(cx, window, &["[tab]"]);
    let indents: Vec<u8> = blocks(cx, &editor).iter().map(|block| block.1).collect();
    assert_eq!(indents, [0, 1, 1]);
    type_keys(cx, window, &["[enter]", "!"]);
    assert_eq!(
        blocks(cx, &editor)[2].2,
        "c!",
        "Enter volta a editar a ponta"
    );
}

fn code_lang(cx: &mut TestAppContext, editor: &Entity<PageEditor>, index: usize) -> String {
    editor.read_with(cx, |editor, _| editor.doc().blocks()[index].lang.clone())
}

fn click(cx: &mut TestAppContext, window: WindowHandle<Root>, id: (&'static str, usize)) {
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click(id, cx);
    })
    .unwrap();
    cx.run_until_parked();
}

#[gpui_kit::test]
async fn code_blocks_use_the_code_editor_and_keep_newlines(cx: &mut TestAppContext) {
    let (window, editor) = open(cx, PageDoc::new());
    type_keys(cx, window, &["```", "let x = 1;", "[enter]", "let y = 2;"]);
    assert!(editor.read_with(cx, |editor, _| editor.rows[0].input.is_code()));
    assert_eq!(
        blocks(cx, &editor),
        [(BlockKind::Code, 0, "let x = 1;\nlet y = 2;".into())]
    );
    // ⌘Enter sai do código para um parágrafo novo.
    type_keys(cx, window, &["[secondary-enter]", "depois"]);
    assert_eq!(blocks(cx, &editor)[1], p("depois"));
}

#[gpui_kit::test]
async fn arrow_down_at_the_end_of_a_last_code_block_adds_a_paragraph(cx: &mut TestAppContext) {
    let doc = PageDoc::with_blocks(&[(BlockKind::Code, 0, "a\nb")]);
    let (window, editor) = open(cx, doc);
    type_keys(cx, window, &["[down]", "[down]", "fim"]);
    assert_eq!(blocks(cx, &editor).last(), Some(&p("fim")));
}

#[gpui_kit::test]
async fn clicking_below_the_last_block_continues_the_page(cx: &mut TestAppContext) {
    let click_below = |cx: &mut TestAppContext, window: WindowHandle<Root>| {
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            // Bem abaixo do conteúdo, numa janela de 900 x 700.
            window.click_at("page-editor", gpui_kit::point(px(400.), px(650.)), cx);
            window.render_frame(cx);
        })
        .unwrap();
        cx.run_until_parked();
    };
    // Depois de um código, abre um parágrafo; clicar de novo não cria outro.
    let (window, editor) = open(cx, PageDoc::with_blocks(&[(BlockKind::Code, 0, "a\nb")]));
    click_below(cx, window);
    click_below(cx, window);
    type_keys(cx, window, &["depois"]);
    assert_eq!(
        blocks(cx, &editor),
        [(BlockKind::Code, 0, "a\nb".into()), p("depois")]
    );
    // Depois de um texto, continua nele.
    let (window, editor) = open(cx, PageDoc::with_blocks(&[(BlockKind::Paragraph, 0, "oi")]));
    click_below(cx, window);
    type_keys(cx, window, &["!"]);
    assert_eq!(blocks(cx, &editor), [p("oi!")]);
    // Clicar dentro do código não cria nada.
    let (window, editor) = open(cx, PageDoc::with_blocks(&[(BlockKind::Code, 0, "a\nb")]));
    cx.update_window(window.into(), |_, window, cx| {
        window.click(("block", 0usize), cx);
    })
    .unwrap();
    assert_eq!(blocks(cx, &editor).len(), 1);
}

#[gpui_kit::test]
async fn pasting_code_detects_the_language(cx: &mut TestAppContext) {
    let (window, editor) = open(cx, PageDoc::new());
    type_keys(cx, window, &["```"]);
    set_clipboard(
        cx,
        "fn main() {\n    let mut total = 0;\n    println!(\"{total}\");\n}",
    );
    type_keys(cx, window, &["[secondary-v]"]);
    assert_eq!(
        blocks(cx, &editor).len(),
        1,
        "colar dentro do código não cria blocos"
    );
    assert_eq!(code_lang(cx, &editor, 0), "rust");
}

#[gpui_kit::test]
async fn pasting_code_into_a_paragraph_makes_a_code_block(cx: &mut TestAppContext) {
    let (window, editor) = open(cx, PageDoc::new());
    set_clipboard(cx, "def soma(a, b):\n    return a + b\n\nprint(soma(1, 2))");
    type_keys(cx, window, &["[secondary-v]"]);
    assert_eq!(
        blocks(cx, &editor),
        [(
            BlockKind::Code,
            0,
            "def soma(a, b):\n    return a + b\n\nprint(soma(1, 2))".into()
        )]
    );
    assert_eq!(code_lang(cx, &editor, 0), "python");
}

#[gpui_kit::test]
async fn language_picker_copy_and_wrap(cx: &mut TestAppContext) {
    let doc = PageDoc::with_blocks(&[(BlockKind::Code, 0, "print('oi')")]);
    let (window, editor) = open(cx, doc);
    click(cx, window, ("code-language", 0));
    assert!(editor.read_with(cx, |editor, _| editor.language_picker.is_some()));
    let python = LANGUAGES
        .iter()
        .position(|language| language.id == "python")
        .unwrap();
    click(cx, window, ("language-item", python));
    assert_eq!(code_lang(cx, &editor, 0), "python");
    assert!(editor.read_with(cx, |editor, _| editor.language_picker.is_none()));

    click(cx, window, ("code-copy", 0));
    assert_eq!(clipboard(cx), "print('oi')");
    assert!(editor.read_with(cx, |editor, _| editor.copied.is_some()));
    cx.executor().advance_clock(Duration::from_secs(2));
    cx.run_until_parked();
    assert!(
        editor.read_with(cx, |editor, _| editor.copied.is_none()),
        "o aviso some"
    );

    click(cx, window, ("code-wrap", 0));
    assert!(editor.read_with(cx, |editor, _| editor.doc().blocks()[0].wrap));
}

#[gpui_kit::test]
async fn code_blocks_up_to_the_limit_show_every_line(cx: &mut TestAppContext) {
    let code: Vec<String> = (1..=CODE_COLLAPSED_LINES)
        .map(|n| format!("linha {n}"))
        .collect();
    let code = code.join("\n");
    let doc = PageDoc::with_blocks(&[(BlockKind::Code, 0, code.as_str())]);
    let (window, _) = open(cx, doc);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        let height = window.find(("block", 0usize)).bounds().size.height;
        let lines = CODE_COLLAPSED_LINES as f32;
        assert!(height > px(lines * CODE_LINE_HEIGHT), "{height:?}");
        assert!(
            window.try_find(("code-expand", 0usize)).is_none(),
            "sem botão de expandir"
        );
    })
    .unwrap();
}

#[gpui_kit::test]
async fn long_code_blocks_start_collapsed(cx: &mut TestAppContext) {
    let total = CODE_COLLAPSED_LINES + 30;
    let code: Vec<String> = (1..=total).map(|n| format!("linha {n}")).collect();
    let code = code.join("\n");
    let doc = PageDoc::with_blocks(&[(BlockKind::Code, 0, code.as_str())]);
    let (window, editor) = open(cx, doc);
    let height = |cx: &mut TestAppContext| {
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.find(("block", 0usize)).bounds().size.height
        })
        .unwrap()
    };
    let limit = CODE_COLLAPSED_LINES as f32;
    let collapsed = height(cx);
    assert!(
        collapsed < px((limit + 5.) * CODE_LINE_HEIGHT),
        "{collapsed:?}"
    );
    // O botão fica abaixo da janela de teste: confere que existe e expande.
    cx.update_window(window.into(), |_, window, _| {
        assert!(window.try_find(("code-expand", 0usize)).is_some());
    })
    .unwrap();
    editor.update(cx, |editor, cx| {
        let id = editor.rows[0].block.id;
        editor.toggle_code_expanded(id, cx);
    });
    let open = height(cx);
    assert!(open > px(total as f32 * CODE_LINE_HEIGHT), "{open:?}");
    assert!(editor.read_with(cx, |editor, _| !editor.expanded_code.is_empty()));
}

#[gpui_kit::test]
async fn code_blocks_do_not_scroll_past_the_last_line(cx: &mut TestAppContext) {
    // Um bloco inteiro visível não rola; um recolhido para na última linha.
    for (total, hidden) in [(5, 0), (CODE_COLLAPSED_LINES + 30, 30)] {
        let code: Vec<String> = (1..=total).map(|n| format!("linha {n}")).collect();
        let doc = PageDoc::with_blocks(&[(BlockKind::Code, 0, code.join("\n").as_str())]);
        let (window, editor) = open(cx, doc);
        cx.update_window(window.into(), |_, window, cx| {
            let down = gpui_kit::ScrollDelta::Lines(gpui_kit::point(0., -500.));
            window.scroll(("block", 0usize), down, cx);
            window.render_frame(cx);
        })
        .unwrap();
        let scrolled = editor.read_with(cx, |editor, cx| match &editor.rows[0].input {
            Field::Code(state) => -state.read(cx).scroll_offset().y,
            _ => panic!("esperava um bloco de código"),
        });
        let end = px(hidden as f32 * CODE_LINE_HEIGHT);
        assert!(
            scrolled <= end && scrolled >= end - px(CODE_LINE_HEIGHT),
            "{total} linhas: rolou {scrolled:?}, o fim é {end:?}"
        );
    }
}

#[gpui_kit::test]
async fn ai_answers_replace_the_selection_or_go_below(cx: &mut TestAppContext) {
    let doc = PageDoc::with_blocks(&[
        (BlockKind::Paragraph, 0, "um texto ruim aqui"),
        (BlockKind::Code, 0, "let x = 1"),
    ]);
    let (window, editor) = open(cx, doc);
    let asked: std::rc::Rc<std::cell::RefCell<Vec<AiTarget>>> = Default::default();
    let _subscription = cx.update({
        let asked = asked.clone();
        let editor = editor.clone();
        move |cx| {
            cx.subscribe(&editor, move |_, event, _| {
                if let EditorEvent::AskAi(target) = event {
                    asked.borrow_mut().push(target.clone());
                }
            })
        }
    });
    let ids: Vec<BlockId> = editor.read_with(cx, |editor, _| {
        editor.doc().blocks().iter().map(|b| b.id).collect()
    });
    cx.update_window(window.into(), |_, window, cx| {
        editor.update(cx, |editor, cx| {
            editor.selection = Some((ids[0], 3..13));
            editor.ask_ai_about_selection(cx);
            editor.ask_ai_about_code(ids[1], cx);
        });
        window.render_frame(cx);
    })
    .unwrap();
    cx.run_until_parked();
    let targets = asked.borrow().clone();
    assert_eq!(targets[0].text, "texto ruim");
    assert!(targets[1].code && targets[1].text.contains("```"));

    cx.update_window(window.into(), |_, window, cx| {
        editor.update(cx, |editor, cx| {
            assert!(editor.apply_ai(
                &targets[0],
                "texto **bom**",
                AiPlacement::Replace,
                window,
                cx
            ));
            // O trecho não está mais lá: não troca nada.
            assert!(!editor.apply_ai(&targets[0], "x", AiPlacement::Replace, window, cx));
            let code = "```rust\nlet x = 2;\n```";
            assert!(editor.apply_ai(&targets[1], code, AiPlacement::Replace, window, cx));
            assert!(editor.apply_ai(
                &targets[1],
                "# Título\n\n- item",
                AiPlacement::Below,
                window,
                cx
            ));
        });
    })
    .unwrap();
    assert_eq!(
        blocks(cx, &editor),
        [
            p("um texto bom aqui"),
            (BlockKind::Code, 0, "let x = 2;".into()),
            (BlockKind::Heading1, 0, "Título".into()),
            (BlockKind::Bullet, 0, "item".into()),
        ]
    );
}

#[gpui_kit::test]
async fn the_slash_menu_creates_a_diagram_that_is_drawn(cx: &mut TestAppContext) {
    let (window, editor) = open(cx, PageDoc::new());
    type_keys(cx, window, &["/", "diagr", "[enter]"]);
    let block = editor.read_with(cx, |editor, _| editor.doc().blocks()[0].clone());
    assert_eq!(
        (block.kind, block.lang.as_str()),
        (BlockKind::Code, "mermaid")
    );
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find(("diagram", 0usize)).bounds().size.height > px(60.));
    })
    .unwrap();
}

#[gpui_kit::test]
async fn edits_from_another_device_appear_in_the_open_page(cx: &mut TestAppContext) {
    let doc = PageDoc::with_blocks(&[(BlockKind::Paragraph, 0, "base")]);
    let mut other = PageDoc::from_snapshot(&doc.snapshot()).unwrap();
    let id = other.blocks()[0].id;
    other
        .insert_after(id, BlockKind::Paragraph, "de lá")
        .unwrap();
    let (window, editor) = open(cx, doc);
    type_keys(cx, window, &["daqui "]);
    cx.update_window(window.into(), |_, window, cx| {
        editor.update(cx, |editor, cx| {
            assert!(editor.merge(&other.snapshot(), window, cx).unwrap().changed);
        });
        window.render_frame(cx);
    })
    .unwrap();
    assert_eq!(blocks(cx, &editor), [p("daqui base"), p("de lá")]);
    type_keys(cx, window, &["e mais "]);
    assert_eq!(blocks(cx, &editor)[0], p("daqui e mais base"));
}

#[gpui_kit::test]
async fn the_outline_follows_the_headings_and_leads_to_them(cx: &mut TestAppContext) {
    let mut content = vec![(BlockKind::Toc, 0, ""), (BlockKind::Heading2, 0, "Um")];
    content.extend([(BlockKind::Paragraph, 0, "texto"); 60]);
    content.push((BlockKind::Heading3, 0, "Dois"));
    content.extend([(BlockKind::Paragraph, 0, "fim"); 60]);
    let (window, editor) = open(cx, PageDoc::with_blocks(&content));
    let height = |cx: &mut TestAppContext| {
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.find(("toc", 0usize)).bounds().size.height
        })
        .unwrap()
    };
    let before = height(cx);
    // Um título novo entra no sumário, e a linha dele cresce.
    editor.update(cx, |editor, _| {
        let id = editor.doc().blocks()[2].id;
        editor.doc_mut().set_kind(id, BlockKind::Heading2).unwrap();
    });
    cx.update_window(window.into(), |_, window, cx| {
        editor.update(cx, |editor, cx| editor.sync(window, cx));
    })
    .unwrap();
    assert!(height(cx) > before);
    cx.update_window(window.into(), |_, window, cx| {
        window.click(("toc-item", 2usize), cx);
        window.render_frame(cx);
        assert!(window.find(("block", 62usize)).visible());
    })
    .unwrap();
    editor.read_with(cx, |editor, _| {
        let id = editor.doc().blocks()[62].id;
        assert_eq!(editor.focused_block(), Some(id));
    });
}

#[gpui_kit::test]
async fn checklists_show_their_progress(cx: &mut TestAppContext) {
    let (window, editor) = open(cx, PageDoc::new());
    type_keys(cx, window, &["[] ", "um"]);
    editor.read_with(cx, |editor, _| assert!(editor.progress.is_empty()));
    type_keys(cx, window, &["[enter]", "dois", "[enter]", "três"]);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click(("todo", 1usize), cx);
        window.render_frame(cx);
        assert!(window.find(("todo-progress", 0usize)).visible());
    })
    .unwrap();
    editor.read_with(cx, |editor, _| {
        let id = editor.doc().blocks()[0].id;
        assert_eq!(editor.progress.get(&id), Some(&(1, 3)));
        assert_eq!(editor.progress.len(), 1);
    });
}

#[gpui_kit::test]
async fn callouts_have_types(cx: &mut TestAppContext) {
    let (window, editor) = open(cx, PageDoc::new());
    let tone = |cx: &mut TestAppContext| {
        editor.read_with(cx, |editor, _| {
            let block = editor.doc().blocks()[0].clone();
            (block.kind, block.tone)
        })
    };
    type_keys(cx, window, &["/", "aviso", "[enter]"]);
    assert_eq!(tone(cx), (BlockKind::Callout, nebula_model::Tone::Warning));
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click(("callout-tone", 0usize), cx);
        window.render_frame(cx);
        window.click(("tone-item", 4usize), cx);
        window.render_frame(cx);
    })
    .unwrap();
    assert_eq!(tone(cx), (BlockKind::Callout, nebula_model::Tone::Danger));
}

#[gpui_kit::test]
async fn chat_edits_keep_nesting_and_columns(cx: &mut TestAppContext) {
    let doc = PageDoc::from_parsed(&nebula_model::markdown::parse_markdown(
        "- a\n  - filho\n- b\n\nesquerda\n\ndireita",
    ));
    let (window, editor) = open(cx, doc);
    let edit = |cx: &mut TestAppContext, edit: BlockEdit| {
        cx.update_window(window.into(), |_, window, cx| {
            let done = editor.update(cx, |editor, cx| editor.edit_blocks(&edit, window, cx));
            window.render_frame(cx);
            done.unwrap()
        })
        .unwrap()
    };
    let ids: Vec<BlockId> = editor.update(cx, |editor, _| {
        let ids: Vec<BlockId> = editor.doc().blocks().iter().map(|block| block.id).collect();
        editor.doc_mut().move_beside(ids[4], ids[3]).unwrap();
        ids
    });
    let text = |text: &str| text.to_string();
    // Depois de "a" quer dizer depois do filho dele; dentro, antes do filho.
    assert!(edit(
        cx,
        BlockEdit::After {
            block: ids[0],
            inside: false,
            text: text("- depois")
        }
    ));
    assert!(edit(
        cx,
        BlockEdit::After {
            block: ids[0],
            inside: true,
            text: text("- dentro")
        }
    ));
    assert!(edit(
        cx,
        BlockEdit::Replace {
            blocks: vec![ids[1]],
            text: text("- novo\n  - neto")
        }
    ));
    // Na coluna da direita, o texto novo continua nela.
    assert!(edit(
        cx,
        BlockEdit::Replace {
            blocks: vec![ids[4]],
            text: text("# Um\n\ndois")
        }
    ));
    assert!(edit(cx, BlockEdit::Start(text("começo"))));
    assert!(edit(cx, BlockEdit::End(text("fim"))));
    assert!(edit(cx, BlockEdit::Delete(vec![ids[2]])));
    // Um bloco que não existe mais, ou nada para escrever: não muda nada.
    assert!(!edit(cx, BlockEdit::Delete(vec![ids[2]])));
    assert!(!edit(cx, BlockEdit::End(text("  "))));

    let found: Vec<(String, u8, Option<u8>)> = editor.read_with(cx, |editor, _| {
        editor
            .doc()
            .blocks()
            .into_iter()
            .map(|block| {
                (
                    block.text,
                    block.indent,
                    block.column.map(|slot| slot.index),
                )
            })
            .collect()
    });
    let expected = [
        ("começo", 0, None),
        ("a", 0, None),
        ("dentro", 1, None),
        ("novo", 1, None),
        ("neto", 2, None),
        ("depois", 0, None),
        ("esquerda", 0, Some(0)),
        ("Um", 0, Some(1)),
        ("dois", 0, Some(1)),
        ("fim", 0, None),
    ]
    .map(|(text, indent, column)| (text.to_string(), indent, column));
    assert_eq!(found, expected);
}
