use super::tests::*;
use super::*;
use gpui_kit::{TestAppContext, test::TestWindowExt as _};
use std::time::Instant;

fn long_doc(blocks: usize) -> PageDoc {
    let mut markdown = String::new();
    for n in 0..blocks / 10 {
        markdown.push_str(&format!(
                "## Seção {n}\nParágrafo com **negrito** e `código` número {n}, longo o bastante para quebrar em mais de uma linha quando a janela é estreita.\n- item a\n- item b\n  - sub item\n1. passo\n- [ ] tarefa\n> citação\n```rust\nfn f{n}() {{ println!(\"{n}\"); }}\n```\nFim da seção.\n"
            ));
    }
    PageDoc::from_parsed(&nebula_model::markdown::parse_markdown(&markdown))
}

#[gpui_kit::test]
#[ignore = "medição: cargo test -p nebula-editor --release perf -- --ignored --nocapture"]
async fn open_time_for_long_pages(cx: &mut TestAppContext) {
    for blocks in [200, 2000] {
        let doc = long_doc(blocks);
        let count = doc.len();
        let start = Instant::now();
        let (window, _editor) = open(cx, doc);
        let opened = start.elapsed();
        let start = Instant::now();
        cx.update_window(window.into(), |_, window, cx| window.render_frame(cx))
            .unwrap();
        let frame = start.elapsed();
        eprintln!("MEDIÇÃO {count} blocos: abrir {opened:?}, um frame {frame:?}");
    }
}
