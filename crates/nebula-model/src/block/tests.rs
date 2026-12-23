use super::*;

fn kinds_and_texts(doc: &PageDoc) -> Vec<(BlockKind, String)> {
    doc.blocks()
        .into_iter()
        .map(|block| (block.kind, block.text))
        .collect()
}

#[test]
fn new_page_has_one_empty_paragraph_and_nothing_to_undo() {
    let mut doc = PageDoc::new();
    assert_eq!(
        kinds_and_texts(&doc),
        [(BlockKind::Paragraph, String::new())]
    );
    assert!(!doc.undo());
}

#[test]
fn snapshot_round_trips() {
    let mut doc = PageDoc::with_blocks(&[
        (BlockKind::Heading1, 0, "Título"),
        (BlockKind::Todo, 1, "Tarefa"),
    ]);
    let todo = doc.blocks()[1].id;
    doc.set_checked(todo, true).unwrap();
    doc.set_lang(doc.blocks()[0].id, "rust").unwrap();
    let restored = PageDoc::from_snapshot(&doc.snapshot()).unwrap();
    assert_eq!(restored.blocks(), doc.blocks());
    assert!(restored.blocks()[1].checked);
    assert!(PageDoc::from_snapshot(b"lixo").is_err());
}

#[test]
fn set_text_applies_only_the_change() {
    let mut doc = PageDoc::with_blocks(&[(BlockKind::Paragraph, 0, "olá mundo")]);
    let id = doc.blocks()[0].id;
    for text in ["olá, mundo", "olá, mundão!", "", "ção 🚀 ok", "ção ok"] {
        doc.set_text(id, text).unwrap();
        assert_eq!(doc.block(id).unwrap().text, text);
    }
}

#[test]
fn changed_range_handles_multibyte_text() {
    assert_eq!(changed_range("abc", "abc"), (3, 3, 3));
    assert_eq!(changed_range("abc", "aXc"), (1, 2, 2));
    assert_eq!(changed_range("aaa", "aa"), (2, 3, 2));
    assert_eq!(changed_range("ação", "açõo"), (3, 5, 5));
    assert_eq!(changed_range("", "é"), (0, 0, 2));
}

#[test]
fn split_moves_the_tail_and_continues_lists() {
    let mut doc = PageDoc::with_blocks(&[
        (BlockKind::Heading2, 0, "Instalação rápida"),
        (BlockKind::Bullet, 1, "um dois"),
    ]);
    let blocks = doc.blocks();
    let below = doc.split(blocks[0].id, "Instalação".len()).unwrap();
    assert_eq!(doc.block(below).unwrap().kind, BlockKind::Paragraph);
    assert_eq!(doc.block(below).unwrap().text, " rápida");
    assert_eq!(doc.block(blocks[0].id).unwrap().text, "Instalação");

    let item = doc.split(blocks[1].id, 3).unwrap();
    let item = doc.block(item).unwrap();
    assert_eq!(
        (item.kind, item.indent, item.text.as_str()),
        (BlockKind::Bullet, 1, "dois")
    );
}

#[test]
fn split_at_start_pushes_the_block_down() {
    let mut doc = PageDoc::with_blocks(&[(BlockKind::Todo, 0, "tarefa")]);
    let id = doc.blocks()[0].id;
    doc.set_checked(id, true).unwrap();
    assert_eq!(doc.split(id, 0).unwrap(), id);
    let blocks = doc.blocks();
    assert_eq!(blocks.len(), 2);
    assert_eq!((blocks[0].text.as_str(), blocks[0].checked), ("", false));
    assert_eq!(blocks[1].id, id);
}

#[test]
fn merge_joins_text_and_removes_dividers() {
    let mut doc = PageDoc::with_blocks(&[
        (BlockKind::Paragraph, 0, "Olá"),
        (BlockKind::Paragraph, 0, " mundo"),
        (BlockKind::Divider, 0, ""),
        (BlockKind::Paragraph, 0, "fim"),
    ]);
    let blocks = doc.blocks();
    assert_eq!(doc.merge_with_previous(blocks[0].id).unwrap(), None);
    assert_eq!(
        doc.merge_with_previous(blocks[1].id).unwrap(),
        Some((blocks[0].id, 4))
    );
    assert_eq!(
        doc.merge_with_previous(blocks[3].id).unwrap(),
        Some((blocks[3].id, 0))
    );
    assert_eq!(
        kinds_and_texts(&doc),
        [
            (BlockKind::Paragraph, "Olá mundo".into()),
            (BlockKind::Paragraph, "fim".into())
        ]
    );
}

#[test]
fn indent_is_limited_by_the_previous_block() {
    let mut doc = PageDoc::with_blocks(&[
        (BlockKind::Bullet, 0, "a"),
        (BlockKind::Bullet, 0, "b"),
        (BlockKind::Bullet, 0, "c"),
    ]);
    let ids: Vec<_> = doc.blocks().iter().map(|block| block.id).collect();
    assert!(!doc.indent(ids[0], 1).unwrap(), "o primeiro não indenta");
    assert!(doc.indent(ids[1], 1).unwrap());
    assert!(!doc.indent(ids[1], 1).unwrap(), "no máximo um nível abaixo");
    assert!(doc.indent(ids[2], 1).unwrap());
    assert!(doc.indent(ids[2], 1).unwrap());
    assert_eq!(doc.block(ids[2]).unwrap().indent, 2);
    assert!(doc.indent(ids[2], -1).unwrap());
    assert!(doc.indent(ids[2], -1).unwrap());
    assert!(!doc.indent(ids[2], -1).unwrap());
}

#[test]
fn delete_keeps_at_least_one_block_and_move_reorders() {
    let mut doc = PageDoc::with_blocks(&[
        (BlockKind::Paragraph, 0, "a"),
        (BlockKind::Paragraph, 0, "b"),
        (BlockKind::Paragraph, 0, "c"),
    ]);
    let ids: Vec<_> = doc.blocks().iter().map(|block| block.id).collect();
    doc.move_block(ids[0], 2).unwrap();
    assert_eq!(doc.plain_text(), "b\nc\na");
    for id in ids {
        doc.delete(id).unwrap();
    }
    assert_eq!(
        kinds_and_texts(&doc),
        [(BlockKind::Paragraph, String::new())]
    );
}

#[test]
fn undo_and_redo_restore_structure_and_text() {
    let mut doc = PageDoc::with_blocks(&[(BlockKind::Paragraph, 0, "Olá")]);
    let id = doc.blocks()[0].id;
    doc.set_text(id, "Olá mundo").unwrap();
    doc.checkpoint();
    let below = doc.split(id, 3).unwrap();
    doc.checkpoint();
    doc.set_kind(below, BlockKind::Quote).unwrap();
    assert_eq!(doc.len(), 2);

    assert!(doc.undo());
    assert_eq!(doc.block(below).unwrap().kind, BlockKind::Paragraph);
    assert!(doc.undo());
    assert_eq!(
        kinds_and_texts(&doc),
        [(BlockKind::Paragraph, "Olá mundo".into())]
    );
    assert!(doc.redo());
    assert_eq!(doc.len(), 2);
}

#[test]
fn welcome_page_has_content_and_no_history() {
    let mut doc = PageDoc::welcome();
    assert!(doc.len() > 5);
    assert_eq!(doc.blocks().last().unwrap().lang, "rust");
    let formatted = doc
        .blocks()
        .into_iter()
        .find(|block| block.text.starts_with("Selecione"))
        .unwrap();
    assert_eq!(formatted.spans.len(), 5);
    assert!(!doc.undo());
}

fn bold_ranges(doc: &PageDoc, id: BlockId) -> Vec<std::ops::Range<usize>> {
    doc.block(id)
        .unwrap()
        .spans
        .into_iter()
        .filter(|span| span.marks.bold)
        .map(|span| span.range)
        .collect()
}

#[test]
fn toggle_mark_marks_and_unmarks() {
    let mut doc = PageDoc::with_blocks(&[(BlockKind::Paragraph, 0, "ação rápida")]);
    let id = doc.blocks()[0].id;
    assert!(doc.toggle_mark(id, 0..5, Mark::Bold).unwrap());
    assert_eq!(bold_ranges(&doc, id), [0..5]);
    // Parte do trecho já em negrito: liga no resto. 9 cai no meio do "á"
    // e é arredondado para 8.
    assert!(doc.toggle_mark(id, 3..9, Mark::Bold).unwrap());
    assert_eq!(bold_ranges(&doc, id), [0..8]);
    // Tudo em negrito: desliga só o pedaço pedido.
    assert!(!doc.toggle_mark(id, 0..3, Mark::Bold).unwrap());
    assert_eq!(bold_ranges(&doc, id), [3..8]);
    assert!(
        !doc.toggle_mark(id, 4..4, Mark::Bold).unwrap(),
        "trecho vazio não faz nada"
    );
}

#[test]
fn marks_do_not_grow_when_typing_at_their_edge() {
    let mut doc = PageDoc::with_blocks(&[(BlockKind::Paragraph, 0, "ab cd")]);
    let id = doc.blocks()[0].id;
    doc.toggle_mark(id, 0..2, Mark::Bold).unwrap();
    doc.toggle_mark(id, 3..5, Mark::Code).unwrap();
    // Uma edição por vez, como o editor faz ao digitar.
    doc.set_text(id, "abX cd").unwrap();
    doc.set_text(id, "abX cdY").unwrap();
    let spans = doc.block(id).unwrap().spans;
    assert_eq!(spans[0].range, 0..2, "negrito não cresce");
    assert!(spans[0].marks.bold);
    assert_eq!(spans[1].range, 4..6, "código não cresce");
}

#[test]
fn links_are_set_and_removed() {
    let mut doc = PageDoc::with_blocks(&[(BlockKind::Paragraph, 0, "veja a doc")]);
    let id = doc.blocks()[0].id;
    doc.set_link(id, 7..10, Some("https://loro.dev")).unwrap();
    let spans = doc.block(id).unwrap().spans;
    assert_eq!(spans.len(), 1);
    assert_eq!(spans[0].range, 7..10);
    assert_eq!(spans[0].marks.link.as_deref(), Some("https://loro.dev"));
    doc.set_link(id, 7..10, None).unwrap();
    assert!(doc.block(id).unwrap().spans.is_empty());
}

#[test]
fn split_and_merge_keep_the_formatting() {
    let mut doc = PageDoc::with_blocks(&[(BlockKind::Paragraph, 0, "um dois três")]);
    let id = doc.blocks()[0].id;
    doc.toggle_mark(id, 3..7, Mark::Bold).unwrap(); // "dois"
    let below = doc.split(id, 5).unwrap(); // "um do" | "is três"
    assert_eq!(bold_ranges(&doc, id), [3..5]);
    assert_eq!(bold_ranges(&doc, below), [0..2]);
    let (target, _) = doc.merge_with_previous(below).unwrap().unwrap();
    assert_eq!(target, id);
    assert_eq!(doc.block(id).unwrap().text, "um dois três");
    assert_eq!(bold_ranges(&doc, id), [3..7]);
}

#[test]
fn formatting_survives_snapshots_and_undo() {
    let mut doc = PageDoc::with_blocks(&[(BlockKind::Paragraph, 0, "texto")]);
    let id = doc.blocks()[0].id;
    doc.checkpoint();
    doc.toggle_mark(id, 0..5, Mark::Italic).unwrap();
    let restored = PageDoc::from_snapshot(&doc.snapshot()).unwrap();
    assert!(restored.block(id).unwrap().spans[0].marks.italic);
    assert!(doc.undo());
    assert!(doc.block(id).unwrap().spans.is_empty());
}

fn outline(doc: &PageDoc) -> Vec<(u8, String)> {
    doc.blocks()
        .into_iter()
        .map(|block| (block.indent, block.text))
        .collect()
}

fn sample_outline() -> PageDoc {
    PageDoc::with_blocks(&[
        (BlockKind::Bullet, 0, "A"),
        (BlockKind::Bullet, 1, "A1"),
        (BlockKind::Bullet, 1, "A2"),
        (BlockKind::Bullet, 0, "B"),
        (BlockKind::Bullet, 0, "C"),
        (BlockKind::Bullet, 1, "C1"),
    ])
}

fn id_of(doc: &PageDoc, text: &str) -> BlockId {
    doc.blocks()
        .into_iter()
        .find(|block| block.text == text)
        .unwrap()
        .id
}

fn layout(doc: &PageDoc) -> Vec<Vec<Vec<String>>> {
    let blocks = doc.blocks();
    column_groups(&blocks)
        .into_iter()
        .map(|group| {
            group
                .columns
                .into_iter()
                .map(|column| column.into_iter().map(|i| blocks[i].text.clone()).collect())
                .collect()
        })
        .collect()
}

fn texts(doc: &PageDoc) -> Vec<String> {
    doc.blocks().into_iter().map(|block| block.text).collect()
}

#[test]
fn dropping_beside_a_block_makes_two_columns() {
    let mut doc = PageDoc::with_blocks(&[
        (BlockKind::Paragraph, 0, "A"),
        (BlockKind::Paragraph, 0, "B"),
        (BlockKind::Paragraph, 0, "C"),
    ]);
    let (a, c) = (id_of(&doc, "A"), id_of(&doc, "C"));
    assert!(doc.move_beside(c, a).unwrap());
    assert_eq!(texts(&doc), ["A", "C", "B"]);
    assert_eq!(layout(&doc), vec![vec![vec!["A"], vec!["C"]]]);
    assert!(doc.block(id_of(&doc, "B")).unwrap().column.is_none());

    // Uma terceira coluna entre as duas.
    let b = id_of(&doc, "B");
    assert!(doc.move_beside(b, a).unwrap());
    assert_eq!(layout(&doc), vec![vec![vec!["A"], vec!["B"], vec!["C"]]]);
    assert_eq!(texts(&doc), ["A", "B", "C"]);

    // Sobrevive ao snapshot.
    let reopened = PageDoc::from_snapshot(&doc.snapshot()).unwrap();
    assert_eq!(layout(&reopened), layout(&doc));
}

#[test]
fn blocks_join_and_leave_columns() {
    let mut doc = PageDoc::with_blocks(&[
        (BlockKind::Paragraph, 0, "A"),
        (BlockKind::Paragraph, 0, "B"),
        (BlockKind::Paragraph, 0, "C"),
        (BlockKind::Paragraph, 0, "D"),
    ]);
    let (a, b, c, d) = (
        id_of(&doc, "A"),
        id_of(&doc, "B"),
        id_of(&doc, "C"),
        id_of(&doc, "D"),
    );
    doc.move_beside(b, a).unwrap();
    // Soltar embaixo de um bloco de coluna entra na coluna.
    assert!(doc.move_with_children(c, a, true).unwrap());
    assert_eq!(layout(&doc), vec![vec![vec!["A", "C"], vec!["B"]]]);
    // Enter no fim de um bloco da coluna continua nela.
    let new = doc.insert_after(c, BlockKind::Paragraph, "E").unwrap();
    assert_eq!(doc.block(new).unwrap().column, doc.block(c).unwrap().column);
    assert_eq!(layout(&doc), vec![vec![vec!["A", "C", "E"], vec!["B"]]]);
    // Tirar o único bloco de uma coluna desfaz o grupo.
    assert!(doc.move_with_children(b, d, true).unwrap());
    assert!(layout(&doc).is_empty());
    assert!(doc.blocks().iter().all(|block| block.column.is_none()));
    assert_eq!(texts(&doc), ["A", "C", "E", "D", "B"]);
}

#[test]
fn deleting_a_column_renumbers_the_rest() {
    let mut doc = PageDoc::with_blocks(&[
        (BlockKind::Paragraph, 0, "A"),
        (BlockKind::Paragraph, 0, "B"),
        (BlockKind::Paragraph, 0, "C"),
    ]);
    let (a, b, c) = (id_of(&doc, "A"), id_of(&doc, "B"), id_of(&doc, "C"));
    doc.move_beside(b, a).unwrap();
    doc.move_beside(c, b).unwrap();
    assert_eq!(layout(&doc), vec![vec![vec!["A"], vec!["B"], vec!["C"]]]);
    doc.delete(b).unwrap();
    assert_eq!(layout(&doc), vec![vec![vec!["A"], vec!["C"]]]);
    assert_eq!(doc.block(c).unwrap().column.unwrap().index, 1);
}

#[test]
fn backspace_does_not_merge_across_columns() {
    let mut doc = PageDoc::with_blocks(&[
        (BlockKind::Paragraph, 0, "A"),
        (BlockKind::Paragraph, 0, "B"),
        (BlockKind::Paragraph, 0, ""),
    ]);
    let (a, b, empty) = (id_of(&doc, "A"), id_of(&doc, "B"), id_of(&doc, ""));
    doc.move_beside(b, a).unwrap();
    doc.move_with_children(empty, b, true).unwrap();
    assert_eq!(layout(&doc), vec![vec![vec!["A"], vec!["B", ""]]]);
    assert_eq!(doc.merge_with_previous(b).unwrap(), None);
    // O vazio de baixo junta com o B, na mesma coluna.
    assert_eq!(doc.merge_with_previous(empty).unwrap(), Some((b, 1)));
}

#[test]
fn children_stay_with_their_column() {
    let mut doc = PageDoc::with_blocks(&[
        (BlockKind::Toggle, 0, "T"),
        (BlockKind::Paragraph, 1, "T1"),
        (BlockKind::Bullet, 0, "X"),
        (BlockKind::Bullet, 1, "X1"),
    ]);
    let (t, x) = (id_of(&doc, "T"), id_of(&doc, "X"));
    assert!(doc.move_beside(x, t).unwrap());
    assert_eq!(layout(&doc), vec![vec![vec!["T", "T1"], vec!["X", "X1"]]]);
    assert_eq!(doc.subtree(t), Some(0..2));
    doc.set_collapsed(t, true).unwrap();
    assert_eq!(
        PageDoc::hidden_blocks(&doc.blocks()),
        [false, true, false, false]
    );
    // O primeiro bloco de uma coluna não indenta sob a coluna vizinha.
    assert!(!doc.indent(x, 1).unwrap());
}

#[test]
fn groups_have_at_most_max_columns() {
    let blocks: Vec<(BlockKind, u8, String)> = (0..=MAX_COLUMNS)
        .map(|n| (BlockKind::Paragraph, 0, n.to_string()))
        .collect();
    let refs: Vec<(BlockKind, u8, &str)> = blocks
        .iter()
        .map(|(k, i, t)| (*k, *i, t.as_str()))
        .collect();
    let mut doc = PageDoc::with_blocks(&refs);
    for n in 1..MAX_COLUMNS {
        let (left, right) = (
            id_of(&doc, &(n - 1).to_string()),
            id_of(&doc, &n.to_string()),
        );
        assert!(doc.move_beside(right, left).unwrap());
    }
    let last = id_of(&doc, &MAX_COLUMNS.to_string());
    assert!(!doc.move_beside(last, id_of(&doc, "0")).unwrap());
    assert_eq!(layout(&doc)[0].len(), MAX_COLUMNS);
}

#[test]
fn subtree_spans_the_indented_children() {
    let doc = sample_outline();
    assert_eq!(doc.subtree(id_of(&doc, "A")), Some(0..3));
    assert_eq!(doc.subtree(id_of(&doc, "A1")), Some(1..2));
    assert_eq!(doc.subtree(id_of(&doc, "C")), Some(4..6));
}

#[test]
fn moving_takes_the_children_along() {
    let mut doc = sample_outline();
    let (a, c) = (id_of(&doc, "A"), id_of(&doc, "C"));
    assert!(doc.move_with_children(a, c, false).unwrap());
    assert_eq!(
        outline(&doc),
        [
            (0, "B"),
            (0, "A"),
            (1, "A1"),
            (1, "A2"),
            (0, "C"),
            (1, "C1")
        ]
        .map(|(i, t)| (i, t.to_string()))
    );
}

#[test]
fn dropping_after_a_parent_makes_a_first_child() {
    let mut doc = sample_outline();
    let (b, c) = (id_of(&doc, "B"), id_of(&doc, "C"));
    assert!(doc.move_with_children(b, c, true).unwrap());
    assert_eq!(
        outline(&doc),
        [
            (0, "A"),
            (1, "A1"),
            (1, "A2"),
            (0, "C"),
            (1, "B"),
            (1, "C1")
        ]
        .map(|(i, t)| (i, t.to_string()))
    );
    // E um filho arrastado para antes de uma raiz sobe de nível, com os filhos.
    let a1 = id_of(&doc, "A1");
    let a = id_of(&doc, "A");
    assert!(doc.move_with_children(a1, a, false).unwrap());
    assert_eq!(outline(&doc)[0], (0, "A1".to_string()));
}

#[test]
fn dropping_into_itself_does_nothing() {
    let mut doc = sample_outline();
    let (a, a2, b) = (id_of(&doc, "A"), id_of(&doc, "A2"), id_of(&doc, "B"));
    assert!(!doc.move_with_children(a, a2, true).unwrap());
    assert!(!doc.move_with_children(a, a, false).unwrap());
    // B depois de A2 (sem filhos) entra no nível de A2: vira filho de A.
    assert!(doc.move_with_children(b, a2, true).unwrap());
    assert_eq!(outline(&doc)[3], (1, "B".to_string()));
}

#[test]
fn asset_blocks_keep_their_file_and_size() {
    let mut doc = PageDoc::new();
    let asset = AssetInfo {
        id: "ab12.png".into(),
        name: "print.png".into(),
        size: 2048,
        dimensions: Some((800, 400)),
    };
    let id = doc.insert_asset(1, BlockKind::Image, &asset).unwrap();
    doc.set_text(id, "Tela inicial").unwrap();
    doc.set_image_width(id, 0.05).unwrap();
    let block = PageDoc::from_snapshot(&doc.snapshot())
        .unwrap()
        .block(id)
        .unwrap();
    assert_eq!(block.kind, BlockKind::Image);
    assert_eq!((block.asset.as_str(), block.file_size), ("ab12.png", 2048));
    assert_eq!(block.dimensions, Some((800, 400)));
    assert_eq!(block.width, MIN_IMAGE_WIDTH, "largura mínima");
    assert_eq!(
        doc.plain_text(),
        "\nTela inicial",
        "a legenda entra na busca"
    );
    assert!(BlockKind::Image.has_text() && !BlockKind::File.has_text());
}

#[test]
fn linked_pages_are_found_in_links() {
    let (a, b) = (crate::PageId::new(), crate::PageId::new());
    let mut doc = PageDoc::with_blocks(&[
        (BlockKind::Paragraph, 0, "veja Alfa e Beta"),
        (BlockKind::Bullet, 0, "Alfa de novo, e um site"),
    ]);
    let ids: Vec<_> = doc.blocks().iter().map(|block| block.id).collect();
    doc.set_link(ids[0], 5..9, Some(&crate::page_link(a)))
        .unwrap();
    doc.set_link(ids[0], 12..16, Some(&crate::page_link(b)))
        .unwrap();
    doc.set_link(ids[1], 0..4, Some(&crate::page_link(a)))
        .unwrap();
    doc.set_link(ids[1], 19..23, Some("https://site")).unwrap();
    assert_eq!(doc.linked_pages(), [a, b]);
}

#[test]
fn collapsed_toggles_hide_their_children() {
    let mut doc = PageDoc::with_blocks(&[
        (BlockKind::Toggle, 0, "Detalhes"),
        (BlockKind::Paragraph, 1, "escondido"),
        (BlockKind::Bullet, 2, "também"),
        (BlockKind::Paragraph, 0, "visível"),
    ]);
    let toggle = doc.blocks()[0].id;
    assert_eq!(PageDoc::hidden_blocks(&doc.blocks()), [false; 4]);
    doc.set_collapsed(toggle, true).unwrap();
    assert!(doc.block(toggle).unwrap().collapsed);
    assert_eq!(
        PageDoc::hidden_blocks(&doc.blocks()),
        [false, true, true, false]
    );
}

fn table() -> (PageDoc, BlockId) {
    let mut doc = PageDoc::new();
    let cells = vec![
        vec!["Nome".to_string(), "Porta".to_string()],
        vec!["api".to_string(), "8080".to_string()],
    ];
    let id = doc.insert_table(1, &cells).unwrap();
    (doc, id)
}

#[test]
fn tables_store_cells_and_change_shape() {
    let (mut doc, id) = table();
    assert_eq!(doc.block(id).unwrap().cells[1], ["api", "8080"]);
    doc.set_cell(id, 1, 1, "9090").unwrap();
    doc.insert_table_row(id, 2).unwrap();
    doc.insert_table_column(id, 1).unwrap();
    let cells = doc.block(id).unwrap().cells;
    assert_eq!(
        cells,
        [["Nome", "", "Porta"], ["api", "", "9090"], ["", "", ""]]
    );
    doc.delete_table_column(id, 1).unwrap();
    doc.delete_table_row(id, 2).unwrap();
    assert_eq!(
        doc.block(id).unwrap().cells,
        [["Nome", "Porta"], ["api", "9090"]]
    );
    assert!(doc.plain_text().contains("api\t9090"), "entra na busca");
    let restored = PageDoc::from_snapshot(&doc.snapshot()).unwrap();
    assert_eq!(restored.block(id).unwrap().cells[1], ["api", "9090"]);
}

#[test]
fn tables_keep_at_least_one_row_and_column() {
    let mut doc = PageDoc::new();
    let id = doc.insert_table(1, &[vec!["só".to_string()]]).unwrap();
    doc.delete_table_row(id, 0).unwrap();
    doc.delete_table_column(id, 0).unwrap();
    assert_eq!(doc.block(id).unwrap().cells, [["só"]]);
}

#[test]
fn unknown_kinds_read_as_paragraphs() {
    assert_eq!(BlockKind::parse("kanban"), BlockKind::Paragraph);
    for kind in BlockKind::ALL {
        assert_eq!(BlockKind::parse(kind.as_str()), kind);
    }
}

#[test]
fn markdown_shortcuts() {
    assert_eq!(
        markdown_shortcut("## Título"),
        Some((BlockKind::Heading2, 3, false))
    );
    assert_eq!(
        markdown_shortcut("- item"),
        Some((BlockKind::Bullet, 2, false))
    );
    assert_eq!(
        markdown_shortcut("[x] feito"),
        Some((BlockKind::Todo, 4, true))
    );
    assert_eq!(markdown_shortcut("```"), Some((BlockKind::Code, 3, false)));
    assert_eq!(
        markdown_shortcut("---"),
        Some((BlockKind::Divider, 3, false))
    );
    assert_eq!(markdown_shortcut("#sem espaço"), None);
    assert_eq!(markdown_shortcut("texto - normal"), None);
}

#[test]
fn link_paragraphs_go_to_the_end() {
    let mut doc = PageDoc::with_blocks(&[(BlockKind::Paragraph, 0, "texto")]);
    let url = crate::page_link(crate::PageId::new());
    let id = doc
        .push_link_paragraph("Continua em ", "Guia (parte 2)", &url)
        .unwrap();
    let blocks = doc.blocks();
    assert_eq!(blocks.last().unwrap().id, id);
    assert_eq!(blocks[1].text, "Continua em Guia (parte 2)");
    let linked: Vec<_> = blocks[1]
        .spans
        .iter()
        .filter(|span| span.marks.link.as_deref() == Some(url.as_str()))
        .map(|span| span.range.clone())
        .collect();
    assert_eq!(linked, [12..26]);
    assert_eq!(doc.linked_pages().len(), 1);
}

#[test]
fn versions_can_be_seen_and_restored() {
    let mut doc = PageDoc::with_blocks(&[(BlockKind::Paragraph, 0, "antes")]);
    let id = doc.blocks()[0].id;
    let version = doc.version();
    doc.set_text(id, "depois").unwrap();
    doc.insert_after(id, BlockKind::Heading1, "novo").unwrap();

    // O histórico vai junto no snapshot.
    let mut doc = PageDoc::from_snapshot(&doc.snapshot()).unwrap();
    assert_eq!(
        doc.at_version(&version).unwrap().plain_text().trim(),
        "antes"
    );
    assert!(doc.plain_text().contains("novo"));

    doc.restore_version(&version).unwrap();
    assert_eq!(doc.plain_text().trim(), "antes");
    assert!(doc.undo());
    assert!(doc.plain_text().contains("depois"));
    assert!(doc.restore_version(b"lixo").is_err());
}

#[test]
fn merging_keeps_the_edits_of_both_sides() {
    let base = PageDoc::with_blocks(&[(BlockKind::Paragraph, 0, "base")]);
    let id = base.blocks()[0].id;
    let mut a = PageDoc::from_snapshot(&base.snapshot()).unwrap();
    let mut b = PageDoc::from_snapshot(&base.snapshot()).unwrap();
    a.insert_after(id, BlockKind::Paragraph, "do A").unwrap();
    b.set_text(id, "base editada no B").unwrap();

    let merged = a.merge(&b.snapshot()).unwrap();
    assert_eq!(
        merged,
        Merged {
            changed: true,
            ahead: true
        }
    );
    assert!(a.plain_text().contains("do A") && a.plain_text().contains("editada no B"));

    let merged = b.merge(&a.snapshot()).unwrap();
    assert_eq!(
        merged,
        Merged {
            changed: true,
            ahead: false
        }
    );
    assert_eq!(a.plain_text(), b.plain_text());
    let again = b.merge(&a.snapshot()).unwrap();
    assert_eq!(
        again,
        Merged {
            changed: false,
            ahead: false
        }
    );
    assert!(b.merge(b"lixo").is_err());
}

#[test]
fn typed_columns_follow_the_cells() {
    use crate::table::{ColumnKind, TableView};
    let mut doc = PageDoc::new();
    let cells = [
        vec!["Nome".to_string(), "Prazo".into()],
        vec!["Site".into(), "22/12/2026".into()],
        vec!["App".into(), "depois".into()],
    ];
    let id = doc.insert_table(1, &cells).unwrap();
    assert!(doc.block(id).unwrap().table.is_plain());

    doc.set_column_kind(id, 1, ColumnKind::Date).unwrap();
    let block = doc.block(id).unwrap();
    assert_eq!(block.cells[1][1], "2026-12-22");
    assert_eq!(block.cells[2][1], "depois", "o que não é data fica");
    assert_eq!(block.table.kind(1), ColumnKind::Date);
    assert!(doc.plain_text().contains("22/12/2026"));

    doc.update_table(id, |setup| {
        setup.view = TableView::Calendar;
        setup.date = setup.columns[1].id.clone();
        setup.sort = setup.columns[1].id.clone();
    })
    .unwrap();
    // Uma coluna nova antes dela não troca a coluna escolhida.
    doc.insert_table_column(id, 0).unwrap();
    let table = doc.block(id).unwrap().table;
    assert_eq!(table.columns.len(), 3);
    assert_eq!(table.date_column(), Some(2));
    assert_eq!(table.sort_column(), Some(2));
    doc.delete_table_column(id, 2).unwrap();
    let table = doc.block(id).unwrap().table;
    assert_eq!(table.date_column(), None);
    assert_eq!(table.sort_column(), None);

    let copy = PageDoc::from_snapshot(&doc.snapshot()).unwrap();
    assert_eq!(copy.block(id), doc.block(id));
}

#[test]
fn typed_tables_survive_markdown() {
    use crate::{
        markdown::{parse_markdown, to_markdown},
        table::{TableSetup, TableView},
    };
    let (mut cells, mut setup) = TableSetup::preset(TableView::Board);
    cells.push(vec![
        "Site".into(),
        "Feito --> já".into(),
        "2026-12-22".into(),
    ]);
    setup.columns[1].options.push("Feito --> já".into());
    let mut doc = PageDoc::new();
    let id = doc.insert_table_with(0, &cells, &setup).unwrap();
    let block = doc.block(id).unwrap();
    assert_eq!(block.table, setup);
    let markdown = to_markdown(std::slice::from_ref(&block));
    let read = PageDoc::from_parsed(&parse_markdown(&markdown)).blocks();
    assert_eq!(read.len(), 1);
    assert_eq!(read[0].table, setup);
    assert_eq!(read[0].cells, cells);
    // Um comentário estragado não atrapalha a tabela.
    let broken = markdown.replacen('{', "", 1);
    let read = PageDoc::from_parsed(&parse_markdown(&broken)).blocks();
    assert!(read[0].table.is_plain());
    assert_eq!(read[0].cells, cells);
}

#[test]
fn edits_to_column_and_cells_merge() {
    use crate::table::ColumnKind;
    let mut doc = PageDoc::new();
    let id = doc
        .insert_table(
            0,
            &[
                vec!["a".to_string(), "b".into()],
                vec!["".into(), "".into()],
            ],
        )
        .unwrap();
    doc.set_column_kind(id, 0, ColumnKind::Number).unwrap();
    let mut other = PageDoc::from_snapshot(&doc.snapshot()).unwrap();
    doc.insert_table_column(id, 0).unwrap();
    other.set_column_kind(id, 1, ColumnKind::Checkbox).unwrap();
    other.set_cell(id, 1, 0, "7").unwrap();
    doc.merge(&other.snapshot()).unwrap();
    let block = doc.block(id).unwrap();
    assert_eq!(block.cells[1], ["", "7", ""]);
    let kinds: Vec<ColumnKind> = block.table.columns.iter().map(|c| c.kind).collect();
    assert_eq!(
        kinds,
        [ColumnKind::Text, ColumnKind::Number, ColumnKind::Checkbox]
    );
}
