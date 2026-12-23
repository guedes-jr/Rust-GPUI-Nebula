//! Importar Markdown: um arquivo, uma pasta (vira uma árvore de páginas) ou o
//! export do Notion (Markdown & CSV, já descompactado).
//!
//! - O título vem do primeiro `# Título` do arquivo ou do nome dele. Do Notion,
//!   tira o id que vem no fim dos nomes ("Guia 1a2b…").
//! - Uma pasta com o mesmo nome de um `.md` guarda as subpáginas dele (é assim
//!   que o Notion exporta, com ou sem o id no nome da pasta); outras pastas
//!   viram páginas com as de dentro.
//! - Imagens e anexos com caminho relativo vão para a biblioteca de assets.
//! - Links para outros `.md` importados viram links entre páginas.
//! - `<aside>` do Notion vira destaque. Tabelas do Notion (CSV) viram páginas
//!   com um bloco de tabela.

use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context as _, Result, bail};
use nebula_model::{
    PageId, PageMeta,
    markdown::{ParsedBlock, parse_markdown},
    page_link,
};
use nebula_storage::AssetLibrary;

use crate::names::percent_decode;

/// Uma página lida, pronta para entrar na árvore.
#[derive(Clone, Debug)]
pub struct ImportedPage {
    pub meta: PageMeta,
    pub blocks: Vec<ParsedBlock>,
}

#[derive(Clone, Debug, Default)]
pub struct Imported {
    /// Mães antes das filhas.
    pub pages: Vec<ImportedPage>,
}

struct Node {
    title: String,
    /// O `.md` da página, se houver (uma pasta solta não tem).
    file: Option<PathBuf>,
    children: Vec<Node>,
}

/// Tira o id de 32 caracteres hexadecimais que o Notion põe no fim dos nomes.
pub fn notion_title(name: &str) -> String {
    let name = name.trim();
    if let Some((title, id)) = name.rsplit_once(' ')
        && id.len() == 32
        && id.chars().all(|c| c.is_ascii_hexdigit())
    {
        return title.trim().to_string();
    }
    name.to_string()
}

fn is_csv(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("csv"))
}

/// Lê CSV (vírgulas, aspas duplas, quebras de linha dentro de aspas).
pub fn parse_csv(text: &str) -> Vec<Vec<String>> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut cell = String::new();
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match (c, quoted) {
            ('"', true) if chars.peek() == Some(&'"') => {
                cell.push('"');
                chars.next();
            }
            ('"', true) => quoted = false,
            ('"', false) if cell.is_empty() => quoted = true,
            (',', false) => row.push(std::mem::take(&mut cell)),
            ('\r', false) => {}
            ('\n', false) => {
                row.push(std::mem::take(&mut cell));
                if row.iter().any(|cell| !cell.is_empty()) {
                    rows.push(std::mem::take(&mut row));
                } else {
                    row.clear();
                }
            }
            (other, _) => cell.push(other),
        }
    }
    if !cell.is_empty() || !row.is_empty() {
        row.push(cell);
        rows.push(row);
    }
    rows
}

fn is_markdown(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("md") || ext.eq_ignore_ascii_case("markdown"))
}

fn stem(path: &Path) -> String {
    path.file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// A pasta com as subpáginas de `file`: a de mesmo nome ou, nos exports em que
/// só o arquivo leva o id ("Guia 1a2b….md" e "Guia/"), a do título. Se há
/// páginas de mesmo título ao lado, é a que tem links para dentro da pasta.
fn subpages_dir(file: &Path, siblings: &[PathBuf]) -> Option<PathBuf> {
    let exact = file.with_extension("");
    if exact.is_dir() {
        return Some(exact);
    }
    let name = stem(file);
    let title = notion_title(&name);
    if title == name {
        return None;
    }
    let folder = file.with_file_name(&title);
    if !folder.is_dir() {
        return None;
    }
    let same: Vec<&PathBuf> = siblings
        .iter()
        .filter(|other| is_markdown(other) && notion_title(&stem(other)) == title)
        .collect();
    let links_inside = |path: &Path| {
        fs::read_to_string(path)
            .is_ok_and(|text| percent_decode(&text).contains(&format!("]({title}/")))
    };
    let owner = match same.as_slice() {
        [] | [_] => return Some(folder),
        [first, ..] => same.iter().find(|path| links_inside(path)).unwrap_or(first),
    };
    (owner.as_path() == file).then_some(folder)
}

/// O que há na pasta, em ordem, sem os arquivos ocultos.
fn visible_entries(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut entries: Vec<PathBuf> = fs::read_dir(dir)
        .with_context(|| format!("lendo {}", dir.display()))?
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| {
            !path
                .file_name()
                .is_some_and(|name| name.to_string_lossy().starts_with('.'))
        })
        .collect();
    entries.sort();
    Ok(entries)
}

/// Lê a pasta em nós de página.
fn read_dir(dir: &Path) -> Result<Vec<Node>> {
    let entries = visible_entries(dir)?;
    let files: Vec<&PathBuf> = entries.iter().filter(|path| is_markdown(path)).collect();
    let mut nodes = Vec::new();
    let mut used = Vec::new();
    for file in &files {
        let children = match subpages_dir(file, &entries) {
            Some(folder) => {
                let children = read_dir(&folder)?;
                used.push(folder);
                children
            }
            None => Vec::new(),
        };
        nodes.push(Node {
            title: notion_title(&stem(file)),
            file: Some((*file).clone()),
            children,
        });
    }
    for path in &entries {
        if path.is_dir() {
            if !used.contains(path) {
                let children = read_dir(path)?;
                if !children.is_empty() {
                    nodes.push(Node {
                        title: notion_title(
                            &path.file_name().unwrap_or_default().to_string_lossy(),
                        ),
                        file: None,
                        children,
                    });
                }
            }
        } else if is_csv(path) {
            // Notion exporta "Tabela.csv" e "Tabela_all.csv"; fica a completa.
            let name = stem(path);
            let has_full = entries
                .iter()
                .any(|other| stem(other) == format!("{name}_all"));
            if has_full {
                continue;
            }
            nodes.push(Node {
                title: notion_title(name.trim_end_matches("_all")),
                file: Some(path.clone()),
                children: Vec::new(),
            });
        }
    }
    Ok(nodes)
}

/// A primeira linha de um `<aside>` como a de um destaque: o ícone do Notion
/// escolhe o tipo, e um que o Nebula não tem continua no texto.
fn callout_start(line: &str) -> String {
    for (icon, alert) in [("⚠️", "WARNING"), ("🚨", "CAUTION"), ("ℹ️", "NOTE")] {
        if let Some(rest) = line.strip_prefix(icon) {
            return format!("> [!{alert}]\n> {}", rest.trim_start());
        }
    }
    if line.starts_with('💡') {
        format!("> {line}")
    } else {
        format!("> 💡 {line}")
    }
}

/// Converte os `<aside>` do Notion em destaques.
fn notion_asides(text: &str) -> String {
    let mut out = Vec::new();
    let mut inside = false;
    let mut first = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed == "<aside>" {
            inside = true;
            first = true;
            // Separa de uma citação ou destaque logo acima.
            out.push(String::new());
            continue;
        }
        if trimmed == "</aside>" {
            inside = false;
            continue;
        }
        if inside {
            if !trimmed.is_empty() {
                out.push(if std::mem::take(&mut first) {
                    callout_start(trimmed)
                } else {
                    format!("> {trimmed}")
                });
            }
        } else {
            out.push(line.to_string());
        }
    }
    out.join("\n")
}

/// Conserta links que o Notion exporta de um jeito estranho: um e-mail dentro
/// de código vira `[a@b](mailto:a@b)`, e um link sem texto vira `[](url)`.
fn notion_links(text: &str) -> String {
    let mut in_code = false;
    let mut out = Vec::new();
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            in_code = !in_code;
            out.push(line.to_string());
        } else if in_code {
            out.push(plain_emails(line));
        } else {
            out.push(named_links(line));
        }
    }
    out.join("\n")
}

fn plain_emails(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(middle) = rest.find("](mailto:") {
        let after = &rest[middle + "](mailto:".len()..];
        let (Some(start), Some(end)) = (rest[..middle].rfind('['), after.find(')')) else {
            break;
        };
        let email = &rest[start + 1..middle];
        if email == &after[..end] {
            out.push_str(&rest[..start]);
            out.push_str(email);
        } else {
            out.push_str(&rest[..middle + "](mailto:".len() + end + 1]);
        }
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    out
}

fn named_links(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(start) = rest.find("[](") {
        let after = &rest[start + 3..];
        let Some(end) = after.find(')') else {
            break;
        };
        let url = &after[..end];
        out.push_str(&rest[..start]);
        // `![](…)` é uma imagem sem legenda.
        let label = if rest[..start].ends_with('!') {
            ""
        } else {
            url
        };
        out.push_str(&format!("[{label}]({url})"));
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    out
}

struct Rewriter<'a> {
    dir: &'a Path,
    pages: &'a HashMap<PathBuf, PageId>,
    assets: &'a AssetLibrary,
}

impl Rewriter<'_> {
    /// Ajusta o destino de cada `](…)`: arquivos locais viram assets, `.md`
    /// importados viram links de página.
    fn rewrite(&self, text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        let mut rest = text;
        while let Some(start) = rest.find("](") {
            out.push_str(&rest[..start + 2]);
            rest = &rest[start + 2..];
            let Some(end) = rest.find(')') else {
                break;
            };
            let target = &rest[..end];
            out.push_str(&self.target(target));
            rest = &rest[end..];
        }
        out.push_str(rest);
        out
    }

    fn target(&self, target: &str) -> String {
        let trimmed = target.trim();
        if trimmed.contains("://") || trimmed.starts_with('#') || trimmed.starts_with("mailto:") {
            return target.to_string();
        }
        let path = self.dir.join(percent_decode(trimmed));
        let Ok(path) = path.canonicalize() else {
            return target.to_string();
        };
        if let Some(id) = self.pages.get(&path) {
            return page_link(*id);
        }
        if path.is_file()
            && let Ok(asset) = self.assets.import_file(&path)
        {
            return format!("assets/{}", asset.id);
        }
        target.to_string()
    }
}

/// Separa um emoji no começo do título ("🏠 Início") para virar o ícone.
pub fn split_icon(title: &str) -> (Option<String>, String) {
    if let Some((first, rest)) = title.split_once(' ')
        && !first.is_empty()
        && !rest.trim().is_empty()
        && first.chars().count() <= 4
        && !first
            .chars()
            .any(|c| c.is_alphanumeric() || c.is_ascii_punctuation())
    {
        return (Some(first.to_string()), rest.trim().to_string());
    }
    (None, title.to_string())
}

/// O título no topo do arquivo (`# Título`), tirado do texto.
fn take_title(text: &str) -> (Option<String>, String) {
    let mut lines = text.lines();
    let first = lines.by_ref().find(|line| !line.trim().is_empty());
    match first.and_then(|line| line.trim().strip_prefix("# ")) {
        Some(title) => (
            Some(title.trim().to_string()),
            lines.collect::<Vec<_>>().join("\n"),
        ),
        None => (None, text.to_string()),
    }
}

/// Lê `path` (um `.md` ou uma pasta) como páginas debaixo de `parent`.
pub fn import(path: &Path, parent: Option<PageId>, assets: &AssetLibrary) -> Result<Imported> {
    let roots = if path.is_dir() {
        let children = read_dir(path)?;
        if children.is_empty() {
            bail!("nenhum arquivo Markdown em {}", path.display());
        }
        vec![Node {
            title: notion_title(&path.file_name().unwrap_or_default().to_string_lossy()),
            file: None,
            children,
        }]
    } else if is_markdown(path) {
        let siblings = path
            .parent()
            .and_then(|dir| visible_entries(dir).ok())
            .unwrap_or_default();
        vec![Node {
            title: notion_title(&stem(path)),
            file: Some(path.to_path_buf()),
            // As subpáginas vêm junto.
            children: match subpages_dir(path, &siblings) {
                Some(folder) => read_dir(&folder)?,
                None => Vec::new(),
            },
        }]
    } else {
        bail!("{} não é um arquivo Markdown", path.display());
    };

    // Primeiro os ids de todas as páginas, para os links entre elas.
    let mut flat: Vec<(Node, Option<usize>)> = Vec::new();
    let mut stack: Vec<(Node, Option<usize>)> =
        roots.into_iter().rev().map(|node| (node, None)).collect();
    while let Some((mut node, parent_index)) = stack.pop() {
        let children = std::mem::take(&mut node.children);
        let index = flat.len();
        flat.push((node, parent_index));
        for child in children.into_iter().rev() {
            stack.push((child, Some(index)));
        }
    }
    let ids: Vec<PageId> = flat.iter().map(|_| PageId::new()).collect();
    let by_path: HashMap<PathBuf, PageId> = flat
        .iter()
        .zip(&ids)
        .filter_map(|((node, _), id)| {
            node.file
                .as_ref()
                .and_then(|file| file.canonicalize().ok())
                .map(|file| (file, *id))
        })
        .collect();

    let mut pages = Vec::with_capacity(flat.len());
    for (index, (node, parent_index)) in flat.iter().enumerate() {
        let mut title = node.title.clone();
        let blocks = match &node.file {
            Some(file) if is_csv(file) => {
                let text = fs::read_to_string(file)
                    .with_context(|| format!("lendo {}", file.display()))?;
                let cells = parse_csv(&text);
                let mut table = ParsedBlock::table(cells);
                if table.cells.is_empty() {
                    table.cells = vec![vec![String::new()]];
                }
                vec![table]
            }
            Some(file) => {
                let text = fs::read_to_string(file)
                    .with_context(|| format!("lendo {}", file.display()))?;
                let (heading, body) = take_title(&text);
                if let Some(heading) = heading {
                    title = heading;
                }
                let rewriter = Rewriter {
                    dir: file.parent().unwrap_or(Path::new(".")),
                    pages: &by_path,
                    assets,
                };
                parse_markdown(&rewriter.rewrite(&notion_links(&notion_asides(&body))))
            }
            None => Vec::new(),
        };
        let (icon, title) = split_icon(&title);
        let mut meta = PageMeta::with_id(ids[index], title);
        meta.icon = icon;
        meta.parent = match parent_index {
            Some(parent_index) => Some(ids[*parent_index]),
            None => parent,
        };
        pages.push(ImportedPage { meta, blocks });
    }
    Ok(Imported { pages })
}

#[cfg(test)]
mod tests {
    use super::*;
    use nebula_model::{BlockKind, parse_page_link};

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nebula-import-{name}-{}", PageId::new()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn leading_emoji_becomes_the_icon() {
        assert_eq!(
            split_icon("🏠 Início"),
            (Some("🏠".into()), "Início".into())
        );
        assert_eq!(
            split_icon("🛠️ Runbooks"),
            (Some("🛠️".into()), "Runbooks".into())
        );
        assert_eq!(split_icon("ADR-001 Rust"), (None, "ADR-001 Rust".into()));
        assert_eq!(split_icon("— nota"), (Some("—".into()), "nota".into()));
        assert_eq!(split_icon("🏠"), (None, "🏠".into()));
    }

    #[test]
    fn notion_ids_are_removed_from_names() {
        assert_eq!(
            notion_title("Guia 1a2b3c4d5e6f7a8b9c0d1e2f3a4b5c6d"),
            "Guia"
        );
        assert_eq!(notion_title("Plano de 2025"), "Plano de 2025");
    }

    #[test]
    fn imports_a_single_file_with_its_title_and_images() {
        let dir = temp("file");
        let assets = AssetLibrary::new(dir.join("library"));
        fs::write(dir.join("print.png"), b"\x89PNG fake").unwrap();
        fs::write(
            dir.join("notas.md"),
            "# Notas de deploy\n\nRode **sempre** os testes.\n\n![Tela](print.png)\n",
        )
        .unwrap();
        let imported = import(&dir.join("notas.md"), None, &assets).unwrap();
        assert_eq!(imported.pages.len(), 1);
        let page = &imported.pages[0];
        assert_eq!(page.meta.title, "Notas de deploy");
        assert_eq!(page.blocks[0].text, "Rode sempre os testes.");
        assert_eq!(page.blocks[1].kind, BlockKind::Image);
        assert!(
            assets.path(&page.blocks[1].asset).exists(),
            "a imagem foi para a biblioteca"
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn imports_a_notion_export_as_a_tree_with_links() {
        let dir = temp("notion");
        let root = dir.join("Export-abc");
        let guide_id = "1a2b3c4d5e6f7a8b9c0d1e2f3a4b5c6d";
        let child_id = "aaaabbbbccccddddeeeeffff00001111";
        fs::create_dir_all(root.join(format!("Guia {guide_id}"))).unwrap();
        fs::write(
            root.join(format!("Guia {guide_id}.md")),
            format!(
                "# Guia\n\n<aside>\n💡 Leia antes de tudo\n</aside>\n\nVeja [Instalação](Guia%20{guide_id}/Instala%C3%A7%C3%A3o%20{child_id}.md).\n"
            ),
        )
        .unwrap();
        fs::write(
            root.join(format!("Guia {guide_id}/Instalação {child_id}.md")),
            "# Instalação\n\n```bash\ncargo build\n```\n",
        )
        .unwrap();
        fs::write(
            root.join("Tarefas 0123456789abcdef0123456789abcdef.csv"),
            "a,b",
        )
        .unwrap();

        let assets = AssetLibrary::new(dir.join("library"));
        let parent = PageId::new();
        let imported = import(&root, Some(parent), &assets).unwrap();
        let titles: Vec<&str> = imported
            .pages
            .iter()
            .map(|page| page.meta.title.as_str())
            .collect();
        assert_eq!(titles, ["Export-abc", "Guia", "Instalação", "Tarefas"]);
        assert_eq!(imported.pages[0].meta.parent, Some(parent));
        assert_eq!(
            imported.pages[1].meta.parent,
            Some(imported.pages[0].meta.id)
        );
        assert_eq!(
            imported.pages[2].meta.parent,
            Some(imported.pages[1].meta.id)
        );
        let table = &imported.pages[3].blocks[0];
        assert_eq!(table.kind, BlockKind::Table);
        assert_eq!(table.cells, [["a", "b"]]);

        let guide = &imported.pages[1].blocks;
        assert_eq!(guide[0].kind, BlockKind::Callout);
        assert_eq!(guide[0].text, "Leia antes de tudo");
        let link = guide[1].spans[0].marks.link.as_deref().unwrap();
        assert_eq!(
            parse_page_link(link),
            Some(imported.pages[2].meta.id),
            "link virou [[…]]"
        );
        assert_eq!(imported.pages[2].blocks[0].lang, "bash");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn notion_folders_without_the_id_belong_to_their_page() {
        let dir = temp("notion-short");
        let assets = AssetLibrary::new(dir.join("library"));
        let root = dir.join("Export");
        let (a, b, c) = ("a".repeat(32), "b".repeat(32), "c".repeat(32));
        fs::create_dir_all(root.join("Guia/Uso")).unwrap();
        // Duas páginas "Guia": a pasta é da que tem links para dentro dela.
        fs::write(root.join(format!("Guia {a}.md")), "# Guia\n\nOutra").unwrap();
        fs::write(
            root.join(format!("Guia {b}.md")),
            format!("# Guia\n\n[Uso](Guia/Uso%20{c}.md)"),
        )
        .unwrap();
        fs::write(root.join(format!("Guia/Uso {c}.md")), "# Uso\n\nTexto").unwrap();
        fs::write(root.join(format!("Guia/Uso/Fim {a}.md")), "# Fim").unwrap();

        let tree = |path: &Path| -> Vec<(String, Option<usize>)> {
            let pages = import(path, None, &assets).unwrap().pages;
            pages
                .iter()
                .map(|page| {
                    let parent = page.meta.parent;
                    let parent = parent.and_then(|id| pages.iter().position(|p| p.meta.id == id));
                    (page.meta.title.clone(), parent)
                })
                .collect()
        };
        let page = |title: &str, parent| (title.to_string(), parent);
        assert_eq!(
            tree(&root),
            [
                page("Export", None),
                page("Guia", Some(0)),
                page("Guia", Some(0)),
                page("Uso", Some(2)),
                page("Fim", Some(3)),
            ]
        );
        // Escolhendo só o arquivo, as subpáginas vêm junto.
        assert_eq!(
            tree(&root.join(format!("Guia {b}.md"))),
            [
                page("Guia", None),
                page("Uso", Some(0)),
                page("Fim", Some(1))
            ]
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn odd_notion_links_are_fixed() {
        let source = "[a@b.c](mailto:a@b.c) [](https://x.dev) ![](foto.png)\n```\nssh [a@b.c](mailto:a@b.c) -p1 [x](mailto:y)\n```";
        assert_eq!(
            notion_links(source),
            "[a@b.c](mailto:a@b.c) [https://x.dev](https://x.dev) ![](foto.png)\n```\nssh a@b.c -p1 [x](mailto:y)\n```"
        );
    }

    #[test]
    fn asides_become_callouts_with_any_icon() {
        use nebula_model::Tone;
        let source = "<aside>\n🔑 **Site:** x\nUsuário: y\n\n</aside>\n\n    <aside>\n    ⚠️ cuidado\n    </aside>\n<aside>\nsem ícone\n</aside>";
        let blocks = parse_markdown(&notion_asides(source));
        let found: Vec<_> = blocks
            .iter()
            .map(|block| (block.kind, block.tone, block.text.as_str()))
            .collect();
        assert_eq!(
            found,
            [
                (BlockKind::Callout, Tone::Note, "🔑 Site: x\nUsuário: y"),
                (BlockKind::Callout, Tone::Warning, "cuidado"),
                (BlockKind::Callout, Tone::Note, "sem ícone"),
            ]
        );
    }

    #[test]
    fn csv_handles_quotes_commas_and_newlines() {
        let rows = parse_csv(
            "\u{feff}Nome,Notas\r\n\"Silva, Ana\",\"disse \"\"oi\"\"\nde novo\"\n\n,\nfim,x",
        );
        assert_eq!(
            rows,
            [
                vec!["Nome", "Notas"],
                vec!["Silva, Ana", "disse \"oi\"\nde novo"],
                vec!["fim", "x"],
            ]
        );
    }

    #[test]
    fn rejects_other_files() {
        let dir = temp("bad");
        fs::write(dir.join("planilha.xlsx"), b"x").unwrap();
        let assets = AssetLibrary::new(dir.join("library"));
        assert!(import(&dir.join("planilha.xlsx"), None, &assets).is_err());
        assert!(import(&dir, None, &assets).is_err(), "pasta sem Markdown");
        fs::remove_dir_all(dir).unwrap();
    }
}
