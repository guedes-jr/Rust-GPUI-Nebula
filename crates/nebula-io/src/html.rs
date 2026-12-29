//! Páginas em HTML, com o estilo embutido (um arquivo abre sozinho no
//! navegador). Também a versão para imprimir, de onde sai o PDF.

use nebula_diagram::Chart;
use nebula_model::{Block, BlockKind, ChartKind, Marks, Span, TableView, code::language_label};

/// Como resolver o endereço de imagens, anexos e links de página.
pub trait Links {
    /// Caminho do asset `id` a partir desta página.
    fn asset(&self, id: &str) -> String;
    /// Caminho da página citada por `url` (`nebula://page/…`), se exportada.
    fn page(&self, url: &str) -> Option<String>;
}

pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            other => out.push(other),
        }
    }
    out
}

fn inline(text: &str, spans: &[Span], links: &dyn Links) -> String {
    let mut out = String::new();
    let mut position = 0;
    for span in spans {
        if span.range.start < position || span.range.end > text.len() {
            continue;
        }
        out.push_str(&escape(&text[position..span.range.start]).replace('\n', "<br>"));
        out.push_str(&marked(&text[span.range.clone()], &span.marks, links));
        position = span.range.end;
    }
    out.push_str(&escape(&text[position.min(text.len())..]).replace('\n', "<br>"));
    out
}

fn marked(text: &str, marks: &Marks, links: &dyn Links) -> String {
    let mut piece = escape(text);
    if marks.code {
        piece = format!("<code>{piece}</code>");
    }
    if marks.strike {
        piece = format!("<s>{piece}</s>");
    }
    if marks.italic {
        piece = format!("<em>{piece}</em>");
    }
    if marks.bold {
        piece = format!("<strong>{piece}</strong>");
    }
    if let Some(url) = &marks.link {
        if url.starts_with(nebula_model::PAGE_LINK_PREFIX) {
            piece = match links.page(url) {
                Some(href) => format!(
                    "<a class=\"page-link\" href=\"{}\">{piece}</a>",
                    escape(&href)
                ),
                None => format!("<span class=\"page-link\">{piece}</span>"),
            };
        } else {
            piece = format!("<a href=\"{}\">{piece}</a>", escape(url));
        }
    }
    piece
}

/// O corpo HTML dos blocos. Itens de lista seguidos viram uma lista, e a
/// indentação vira listas aninhadas.
pub fn blocks_to_html(blocks: &[Block], links: &dyn Links) -> String {
    let mut out = String::new();
    // Listas abertas: (tag com atributos, nível).
    let mut open: Vec<(&'static str, u8)> = Vec::new();
    // Toggles abertos (nível de cada um).
    let mut toggles: Vec<u8> = Vec::new();

    // Só páginas com sumário precisam de âncoras nos títulos.
    let anchored = blocks.iter().any(|block| block.kind == BlockKind::Toc);
    let anchor = |index: usize| {
        if anchored {
            format!(" id=\"secao-{index}\"")
        } else {
            String::new()
        }
    };

    for (index, block) in blocks.iter().enumerate() {
        // Sair de um toggle: fecha as listas de dentro dele e o <details>.
        while toggles.last().is_some_and(|level| *level >= block.indent) {
            close_lists(&mut out, &mut open, 0);
            toggles.pop();
            out.push_str("</div></details>\n");
        }
        let list_tag = match block.kind {
            BlockKind::Bullet => Some("ul"),
            BlockKind::Todo => Some("ul class=\"tasks\""),
            BlockKind::Numbered => Some("ol"),
            _ => None,
        };
        let text = inline(&block.text, &block.spans, links);
        match list_tag {
            Some(tag) => {
                let level = block.indent;
                // Fecha listas mais fundas que este item (ou de outro tipo no mesmo nível).
                while let Some(&(open_tag, open_level)) = open.last() {
                    if open_level > level || (open_level == level && open_tag != tag) {
                        let keep = open.len() - 1;
                        close_lists(&mut out, &mut open, keep);
                    } else {
                        break;
                    }
                }
                match open.last() {
                    Some(&(_, open_level)) if open_level == level => out.push_str("</li>"),
                    _ => {
                        out.push_str(&format!("<{tag}>"));
                        open.push((tag, level));
                    }
                }
                let item = if block.kind == BlockKind::Todo {
                    format!(
                        "<li><input type=\"checkbox\" disabled{}> {text}",
                        if block.checked { " checked" } else { "" }
                    )
                } else {
                    format!("<li>{text}")
                };
                out.push_str(&item);
                continue;
            }
            None => close_lists(&mut out, &mut open, 0),
        }
        let html = match block.kind {
            BlockKind::Paragraph => format!("<p>{text}</p>"),
            BlockKind::Heading1 => format!("<h1{}>{text}</h1>", anchor(index)),
            BlockKind::Heading2 => format!("<h2{}>{text}</h2>", anchor(index)),
            BlockKind::Heading3 => format!("<h3{}>{text}</h3>", anchor(index)),
            BlockKind::Quote => format!("<blockquote>{text}</blockquote>"),
            BlockKind::Callout => {
                format!(
                    "<aside class=\"callout {}\"><span>{}</span><div>{text}</div></aside>",
                    block.tone.as_str(),
                    block.tone.icon()
                )
            }
            BlockKind::Code
                if block.lang == nebula_diagram::LANGUAGE
                    && let Ok(diagram) =
                        nebula_diagram::render(&block.text, nebula_diagram::Palette::Light) =>
            {
                format!("<figure class=\"image\">{}</figure>", diagram.svg)
            }
            BlockKind::Code => format!(
                "<figure class=\"code\"><figcaption>{}</figcaption><pre><code class=\"language-{}\">{}</code></pre></figure>",
                if block.filename.is_empty() {
                    escape(language_label(&block.lang))
                } else {
                    format!(
                        "{} · {}",
                        escape(&block.filename),
                        escape(language_label(&block.lang))
                    )
                },
                escape(&block.lang),
                escape(&block.text)
            ),
            BlockKind::Divider => "<hr>".into(),
            BlockKind::Toc => toc(blocks),
            BlockKind::Image => format!(
                "<figure class=\"image\" style=\"width:{:.0}%;{}\"><img src=\"{}\" alt=\"{}\">{}</figure>",
                block.width * 100.,
                match block.align {
                    nebula_model::Align::Left => "margin-left:0",
                    nebula_model::Align::Center => "",
                    nebula_model::Align::Right => "margin-right:0",
                },
                escape(&links.asset(&block.asset)),
                escape(&block.text),
                if block.text.is_empty() {
                    String::new()
                } else {
                    format!("<figcaption>{text}</figcaption>")
                }
            ),
            BlockKind::File => format!(
                "<p class=\"file\">📎 <a href=\"{}\">{}</a></p>",
                escape(&links.asset(&block.asset)),
                escape(&block.file_name)
            ),
            BlockKind::Table => table(block),
            BlockKind::Toggle => {
                toggles.push(block.indent);
                format!(
                    "<details class=\"toggle\"{}><summary{}>{text}</summary><div class=\"toggle-body\">",
                    if block.collapsed { "" } else { " open" },
                    match block.level {
                        0 => String::new(),
                        level => format!(" class=\"h{level}\"{}", anchor(index)),
                    }
                )
            }
            BlockKind::Bullet | BlockKind::Numbered | BlockKind::Todo => {
                unreachable!("tratado acima")
            }
        };
        out.push_str(&html);
        out.push('\n');
    }
    close_lists(&mut out, &mut open, 0);
    for _ in toggles {
        out.push_str("</div></details>\n");
    }
    out
}

/// Uma tabela como aparece no app: só as linhas do filtro, na ordem escolhida.
/// Um gráfico sai como desenho; o quadro e o calendário, como tabela.
fn table(block: &Block) -> String {
    let setup = &block.table;
    if setup.view == TableView::Chart {
        let kind = match setup.chart {
            ChartKind::Bar => Chart::Bar,
            ChartKind::Line => Chart::Line,
            ChartKind::Pie => Chart::Pie,
        };
        let points = setup.chart_points(&block.cells);
        if let Some(drawn) = nebula_diagram::chart(kind, &points, nebula_diagram::Palette::Light) {
            return format!("<figure class=\"image\">{}</figure>", drawn.svg);
        }
    }
    let head: String = block
        .cells
        .first()
        .into_iter()
        .flatten()
        .map(|cell| format!("<th>{}</th>", escape(cell)))
        .collect();
    let body: String = setup
        .visible_rows(&block.cells)
        .into_iter()
        .map(|r| {
            let cells: String = block.cells[r]
                .iter()
                .enumerate()
                .map(|(c, cell)| format!("<td>{}</td>", escape(&setup.kind(c).display(cell))))
                .collect();
            format!("<tr>{cells}</tr>")
        })
        .collect();
    format!("<table><thead><tr>{head}</tr></thead><tbody>{body}</tbody></table>")
}

/// O sumário, com links para as âncoras dos títulos.
fn toc(blocks: &[Block]) -> String {
    let items: String = blocks
        .iter()
        .enumerate()
        .filter(|(_, block)| block.heading_level().is_some() && !block.text.trim().is_empty())
        .map(|(index, block)| {
            format!(
                "<li class=\"h{}\"><a href=\"#secao-{index}\">{}</a></li>",
                block.heading_level().unwrap_or(1),
                escape(&block.text)
            )
        })
        .collect();
    format!("<nav class=\"toc\"><ul>{items}</ul></nav>")
}

/// Fecha as listas abertas até sobrarem `keep`. A tag de fechamento leva só o
/// nome (`ul class="tasks"` fecha com `</ul>`).
fn close_lists(out: &mut String, open: &mut Vec<(&'static str, u8)>, keep: usize) {
    while open.len() > keep {
        let (tag, _) = open.pop().expect("lista aberta");
        let name = tag.split(' ').next().unwrap_or(tag);
        out.push_str(&format!("</li></{name}>"));
    }
}

const STYLE: &str = r#"
:root { color-scheme: light; }
body { margin: 0; background: #fff; color: #1f2230;
  font: 16px/1.65 Inter, -apple-system, "Segoe UI", system-ui, sans-serif; }
main { max-width: 760px; margin: 0 auto; padding: 56px 32px 96px; }
.cover { height: 280px; background: linear-gradient(135deg, #8B5CF6, #3B82F6); }
.icon { font-size: 48px; line-height: 1; margin-bottom: 8px; }
h1.title { font-size: 36px; line-height: 1.2; margin: 0 0 4px; }
.bar { width: 56px; height: 3px; border-radius: 3px; margin: 12px 0 28px;
  background: linear-gradient(135deg, #8B5CF6, #3B82F6); }
h1, h2, h3 { line-height: 1.3; margin: 1.6em 0 .4em; }
p { margin: .35em 0; }
a { color: #3B6FE0; }
a.page-link, span.page-link { color: #7C4DE0; }
code { font: .88em "JetBrains Mono", ui-monospace, monospace; background: #f1eefb;
  color: #6D3FD8; padding: .1em .35em; border-radius: 4px; }
figure.code { margin: 1em 0; border: 1px solid #e4e4ea; border-radius: 10px; overflow: hidden; }
figure.code figcaption { font-size: 12px; color: #6b6b78; padding: 6px 12px;
  border-bottom: 1px solid #ececf1; background: #fafafc; }
pre { margin: 0; padding: 12px 16px; overflow-x: auto; background: #fafafc; }
pre code { background: none; color: #1f2230; padding: 0; font-size: 13px; line-height: 1.6; }
blockquote { margin: .6em 0; padding: .1em 0 .1em 14px; border-left: 3px solid #8B5CF6; color: #4b4b58; }
aside.callout { display: flex; gap: 12px; margin: .8em 0; padding: 12px 16px;
  border: 1px solid #ececf1; border-radius: 8px; background: #f8f7fc; }
aside.callout.info { background: #eef4ff; border-color: #c5d8fb; }
aside.callout.tip { background: #ecfaf1; border-color: #bce8cd; }
aside.callout.warning { background: #fff7e8; border-color: #f7dca6; }
aside.callout.danger { background: #fdeeee; border-color: #f5c2c2; }
nav.toc { margin: 1em 0; padding-left: 14px; border-left: 2px solid #e4e4ea; font-size: 14px; }
nav.toc ul { list-style: none; margin: 0; padding: 0; }
nav.toc li.h2 { padding-left: 1.2em; }
nav.toc li.h3 { padding-left: 2.4em; }
hr { border: none; border-top: 1px solid #e4e4ea; margin: 1.4em 0; }
ul.tasks { list-style: none; padding-left: 1.2em; }
figure.image { margin: 1em auto; }
figure.image img { width: 100%; border-radius: 6px; }
figure.image figcaption { font-size: 13px; color: #6b6b78; margin-top: 4px; }
table { border-collapse: collapse; margin: 1em 0; font-size: 14px; width: 100%; }
th, td { border: 1px solid #e4e4ea; padding: 6px 10px; text-align: left; vertical-align: top; }
th { background: #fafafc; font-weight: 600; }
details.toggle { margin: .4em 0; }
details.toggle summary { cursor: pointer; }
summary.h1, summary.h2, summary.h3 { font-weight: 650; }
summary.h1 { font-size: 1.9em; }
summary.h2 { font-size: 1.5em; }
summary.h3 { font-size: 1.2em; }
.toggle-body { padding-left: 1.4em; }
nav.children { margin-top: 40px; font-size: 14px; }
nav.children h4 { color: #8e8e9a; font-weight: 500; margin: 0 0 6px; }
@media print {
  main { padding: 0; max-width: none; }
  .cover { -webkit-print-color-adjust: exact; print-color-adjust: exact; }
  figure.code, pre { break-inside: avoid; }
}
"#;

/// A página inteira: capa, ícone, título, conteúdo e links para as subpáginas.
pub struct HtmlPage<'a> {
    pub title: &'a str,
    pub icon: Option<&'a str>,
    pub cover: bool,
    pub body: String,
    /// (título, endereço) das subpáginas.
    pub children: Vec<(String, String)>,
    /// Abre o diálogo de impressão ao carregar (para salvar em PDF).
    pub print: bool,
}

pub fn page_html(page: &HtmlPage) -> String {
    let children = if page.children.is_empty() {
        String::new()
    } else {
        let items: String = page
            .children
            .iter()
            .map(|(title, href)| {
                format!(
                    "<li><a href=\"{}\">{}</a></li>",
                    escape(href),
                    escape(title)
                )
            })
            .collect();
        format!("<nav class=\"children\"><h4>Subpáginas</h4><ul>{items}</ul></nav>")
    };
    format!(
        "<!DOCTYPE html>\n<html lang=\"pt-BR\">\n<head>\n<meta charset=\"utf-8\">\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<title>{title}</title>\n<style>{STYLE}</style>\n</head>\n<body>\n{cover}<main>\n{icon}<h1 class=\"title\">{title}</h1>\n<div class=\"bar\"></div>\n{body}{children}</main>\n{print}</body>\n</html>\n",
        title = escape(page.title),
        cover = if page.cover {
            "<div class=\"cover\"></div>\n"
        } else {
            ""
        },
        icon = page
            .icon
            .map(|icon| format!("<div class=\"icon\">{}</div>\n", escape(icon)))
            .unwrap_or_default(),
        body = page.body,
        print = if page.print {
            "<script>window.addEventListener('load', () => setTimeout(() => window.print(), 300));</script>\n"
        } else {
            ""
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use nebula_model::{PageDoc, PageId, markdown::parse_markdown, page_link};

    struct Plain;
    impl Links for Plain {
        fn asset(&self, id: &str) -> String {
            format!("assets/{id}")
        }
        fn page(&self, _: &str) -> Option<String> {
            Some("outra.html".into())
        }
    }

    fn html(markdown: &str) -> String {
        let doc = PageDoc::from_parsed(&parse_markdown(markdown));
        blocks_to_html(&doc.blocks(), &Plain)
    }

    #[test]
    fn lists_nest_and_close() {
        let out = html("- a\n  - b\n- c\n1. um\n\nfim");
        assert_eq!(
            out,
            "<ul><li>a<ul><li>b</li></ul></li><li>c</li></ul><ol><li>um</li></ol><p>fim</p>\n"
        );
    }

    #[test]
    fn inline_marks_and_escaping() {
        let out = html("Use **<b>** e `a && b` em [docs](https://x.dev?a=1&b=2)");
        assert!(out.contains("<strong>&lt;b&gt;</strong>"), "{out}");
        assert!(out.contains("<code>a &amp;&amp; b</code>"), "{out}");
        assert!(
            out.contains("<a href=\"https://x.dev?a=1&amp;b=2\">docs</a>"),
            "{out}"
        );
    }

    #[test]
    fn code_tasks_images_and_page_links() {
        let mut doc = PageDoc::from_parsed(&parse_markdown(
            "```rust\nfn x() {}\n```\n- [x] feito\n![Tela](assets/ab.png)\nveja Guia",
        ));
        let last = doc.blocks().last().unwrap().id;
        doc.set_link(last, 5..9, Some(&page_link(PageId::new())))
            .unwrap();
        let out = blocks_to_html(&doc.blocks(), &Plain);
        assert!(
            out.contains("<code class=\"language-rust\">fn x() {}</code>"),
            "{out}"
        );
        assert!(out.contains("<figcaption>Rust</figcaption>"), "{out}");
        assert!(
            out.contains("<input type=\"checkbox\" disabled checked> feito"),
            "{out}"
        );
        assert!(
            out.contains("<img src=\"assets/ab.png\" alt=\"Tela\">"),
            "{out}"
        );
        assert!(
            out.contains("<a class=\"page-link\" href=\"outra.html\">Guia</a>"),
            "{out}"
        );
    }

    #[test]
    fn tables_become_html_tables() {
        let out = html("| a | b |\n| --- | --- |\n| 1 | <2> |");
        assert_eq!(
            out,
            "<table><thead><tr><th>a</th><th>b</th></tr></thead><tbody><tr><td>1</td><td>&lt;2&gt;</td></tr></tbody></table>\n"
        );
    }

    #[test]
    fn toggles_wrap_their_children() {
        let out = html("<details open><summary>Mais</summary>\n\n- dentro\n\n</details>\nfora");
        assert_eq!(
            out,
            "<details class=\"toggle\" open><summary>Mais</summary><div class=\"toggle-body\">\n<ul><li>dentro</li></ul></div></details>\n<p>fora</p>\n"
        );
    }

    #[test]
    fn full_page_has_title_and_print_script() {
        let page = page_html(&HtmlPage {
            title: "Guia & cia",
            icon: Some("📘"),
            cover: true,
            body: "<p>oi</p>".into(),
            children: vec![("Filha".into(), "guia/filha.html".into())],
            print: true,
        });
        assert!(page.contains("<title>Guia &amp; cia</title>"));
        assert!(page.contains("class=\"cover\""));
        assert!(page.contains("href=\"guia/filha.html\""));
        assert!(page.contains("window.print()"));
    }

    #[test]
    fn typed_tables_export_what_is_on_screen() {
        use nebula_model::{ColumnKind, PageDoc, TableView};
        let mut doc = PageDoc::new();
        let row = |cells: [&str; 3]| cells.map(str::to_string).to_vec();
        let id = doc
            .insert_table(
                0,
                &[
                    row(["Nome", "Prazo", "Ok"]),
                    row(["b", "22/12/2026", "sim"]),
                    row(["a", "", ""]),
                    row(["c", "01/12/2026", ""]),
                ],
            )
            .unwrap();
        doc.set_column_kind(id, 1, ColumnKind::Date).unwrap();
        doc.set_column_kind(id, 2, ColumnKind::Checkbox).unwrap();
        doc.update_table(id, |setup| {
            setup.sort = setup.columns[1].id.clone();
            setup.columns[1].filter = "2026".into();
        })
        .unwrap();
        let html = table(&doc.block(id).unwrap());
        assert!(
            html.ends_with(
                "<tbody><tr><td>c</td><td>01/12/2026</td><td>☐</td></tr>\
             <tr><td>b</td><td>22/12/2026</td><td>☑</td></tr></tbody></table>"
            ),
            "{html}"
        );
        doc.update_table(id, |setup| setup.view = TableView::Chart)
            .unwrap();
        assert!(table(&doc.block(id).unwrap()).contains("<svg"));
    }
}
