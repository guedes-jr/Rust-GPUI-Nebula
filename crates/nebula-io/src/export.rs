//! Exportar uma página (e as subpáginas) para Markdown ou HTML, com as imagens
//! e anexos copiados ao lado.
//!
//! Estrutura: `<pasta>/<página>/` com `<página>.md`, uma pasta `<página>/` com
//! as subpáginas (e assim por diante) e `assets/` com os arquivos. Links entre
//! páginas exportadas viram links relativos entre os arquivos.

use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context as _, Result};
use nebula_model::{Block, PageId, markdown::to_markdown, parse_page_link};
use nebula_storage::AssetLibrary;

use crate::{
    html::{self, HtmlPage, Links},
    names::{NameSet, relative_link, slug},
};

/// Uma página a exportar, com o conteúdo já lido.
#[derive(Clone, Debug)]
pub struct ExportPage {
    pub id: PageId,
    pub parent: Option<PageId>,
    pub title: String,
    pub icon: Option<String>,
    pub cover: bool,
    pub blocks: Vec<Block>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Markdown,
    Html,
}

impl Format {
    fn extension(self) -> &'static str {
        match self {
            Format::Markdown => "md",
            Format::Html => "html",
        }
    }
}

/// O que foi exportado.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Exported {
    /// O arquivo da página principal.
    pub entry: PathBuf,
    pub pages: usize,
    pub assets: usize,
}

const ASSETS_DIR: &str = "assets";

/// Caminho (relativo à pasta da exportação) de cada página da árvore de `root`.
fn layout(pages: &[ExportPage], root: PageId, format: Format) -> Vec<(usize, PathBuf)> {
    let ext = format.extension();
    let mut out = Vec::new();
    let Some(root_index) = pages.iter().position(|page| page.id == root) else {
        return out;
    };
    // (índice da página, pasta onde ela fica)
    let mut queue = vec![(root_index, PathBuf::new())];
    let mut folders: HashMap<PathBuf, NameSet> = HashMap::new();
    while let Some((index, folder)) = queue.pop() {
        let page = &pages[index];
        let name = folders
            .entry(folder.clone())
            .or_default()
            .claim(&slug(&page.title));
        let path = folder.join(format!("{name}.{ext}"));
        let children_folder = folder.join(&name);
        // Em ordem inversa, para a pilha visitar na ordem original.
        for (child, _) in pages
            .iter()
            .enumerate()
            .filter(|(_, child)| child.parent == Some(page.id))
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
        {
            queue.push((child, children_folder.clone()));
        }
        out.push((index, path));
    }
    out
}

struct PageLinks<'a> {
    from: &'a Path,
    paths: &'a HashMap<PageId, PathBuf>,
}

impl Links for PageLinks<'_> {
    fn asset(&self, id: &str) -> String {
        relative_link(self.from, &Path::new(ASSETS_DIR).join(id))
    }

    fn page(&self, url: &str) -> Option<String> {
        let id = parse_page_link(url)?;
        self.paths.get(&id).map(|to| relative_link(self.from, to))
    }
}

/// Markdown da página: título, e os endereços de imagens e links ajustados.
fn page_markdown(page: &ExportPage, links: &PageLinks) -> String {
    let mut body = to_markdown(&page.blocks);
    let mut assets: HashSet<&str> = HashSet::new();
    let mut targets: Vec<String> = Vec::new();
    for block in &page.blocks {
        if !block.asset.is_empty() {
            assets.insert(&block.asset);
        }
        for span in &block.spans {
            if let Some(url) = &span.marks.link
                && url.starts_with(nebula_model::PAGE_LINK_PREFIX)
            {
                targets.push(url.clone());
            }
        }
    }
    for id in assets {
        body = body.replace(
            &format!("](assets/{id})"),
            &format!("]({})", links.asset(id)),
        );
    }
    for url in targets {
        if let Some(path) = links.page(&url) {
            body = body.replace(&format!("]({url})"), &format!("]({path})"));
        }
    }
    let heading = match &page.icon {
        Some(icon) => format!("# {icon} {}", page.title),
        None => format!("# {}", page.title),
    };
    format!("{heading}\n\n{body}\n")
}

/// Exporta `root` e as subpáginas para uma pasta nova dentro de `out_dir`.
pub fn export(
    pages: &[ExportPage],
    root: PageId,
    format: Format,
    assets: &AssetLibrary,
    out_dir: &Path,
) -> Result<Exported> {
    let layout = layout(pages, root, format);
    let Some((root_index, root_path)) = layout.first().cloned() else {
        anyhow::bail!("a página a exportar não existe");
    };
    // Uma pasta nova para não misturar com o que já estiver lá.
    let base = slug(&pages[root_index].title);
    let mut dir = out_dir.join(&base);
    let mut n = 2;
    while dir.exists() {
        dir = out_dir.join(format!("{base}-{n}"));
        n += 1;
    }

    let paths: HashMap<PageId, PathBuf> = layout
        .iter()
        .map(|(index, path)| (pages[*index].id, path.clone()))
        .collect();
    let mut copied: HashSet<String> = HashSet::new();
    for (index, path) in &layout {
        let page = &pages[*index];
        let links = PageLinks {
            from: path,
            paths: &paths,
        };
        let contents = match format {
            Format::Markdown => page_markdown(page, &links),
            Format::Html => {
                let children = layout
                    .iter()
                    .filter(|(child, _)| pages[*child].parent == Some(page.id))
                    .map(|(child, child_path)| {
                        (pages[*child].title.clone(), relative_link(path, child_path))
                    })
                    .collect();
                html::page_html(&HtmlPage {
                    title: &page.title,
                    icon: page.icon.as_deref(),
                    cover: page.cover,
                    body: html::blocks_to_html(&page.blocks, &links),
                    children,
                    print: false,
                })
            }
        };
        let file = dir.join(path);
        if let Some(folder) = file.parent() {
            fs::create_dir_all(folder).with_context(|| format!("criando {}", folder.display()))?;
        }
        fs::write(&file, contents).with_context(|| format!("gravando {}", file.display()))?;

        for block in &page.blocks {
            if block.asset.is_empty() || !copied.insert(block.asset.clone()) {
                continue;
            }
            let source = assets.path(&block.asset);
            if source.exists() {
                let target = dir.join(ASSETS_DIR).join(&block.asset);
                fs::create_dir_all(dir.join(ASSETS_DIR))?;
                fs::copy(&source, &target)
                    .with_context(|| format!("copiando {}", source.display()))?;
            }
        }
    }

    Ok(Exported {
        entry: dir.join(root_path),
        pages: layout.len(),
        assets: copied.len(),
    })
}

/// Markdown de uma página só (para copiar), com os endereços originais.
pub fn page_as_markdown(title: &str, icon: Option<&str>, blocks: &[Block]) -> String {
    let page = ExportPage {
        id: PageId::new(),
        parent: None,
        title: title.to_string(),
        icon: icon.map(str::to_string),
        cover: false,
        blocks: blocks.to_vec(),
    };
    let paths = HashMap::new();
    let links = PageLinks {
        from: Path::new("pagina.md"),
        paths: &paths,
    };
    page_markdown(&page, &links)
}

/// Links de uma página que vai sozinha: as imagens dentro do próprio HTML.
struct Embedded<'a>(&'a AssetLibrary);

impl Links for Embedded<'_> {
    fn asset(&self, id: &str) -> String {
        use base64::Engine as _;
        let mime = match id.rsplit('.').next().unwrap_or_default() {
            "png" => "image/png",
            "jpg" | "jpeg" => "image/jpeg",
            "gif" => "image/gif",
            "webp" => "image/webp",
            "svg" => "image/svg+xml",
            _ => "application/octet-stream",
        };
        fs::read(self.0.path(id))
            .map(|bytes| {
                let data = base64::engine::general_purpose::STANDARD.encode(bytes);
                format!("data:{mime};base64,{data}")
            })
            .unwrap_or_default()
    }

    fn page(&self, _: &str) -> Option<String> {
        None
    }
}

/// A página num HTML só, para virar um documento do Google.
pub fn share_html(page: &ExportPage, assets: &AssetLibrary) -> String {
    let mut blocks = page.blocks.clone();
    for block in &mut blocks {
        // O Google Docs descarta SVG: o diagrama vai como código.
        if block.lang == nebula_diagram::LANGUAGE {
            block.lang.clear();
        }
    }
    html::page_html(&HtmlPage {
        title: &page.title,
        icon: page.icon.as_deref(),
        cover: false,
        body: html::blocks_to_html(&blocks, &Embedded(assets)),
        children: Vec::new(),
        print: false,
    })
}

/// Uma página em HTML que abre o diálogo de impressão ao carregar: no
/// navegador, "Salvar como PDF". Grava em `dir` com as imagens ao lado.
pub fn export_print(page: &ExportPage, assets: &AssetLibrary, dir: &Path) -> Result<PathBuf> {
    fs::create_dir_all(dir).with_context(|| format!("criando {}", dir.display()))?;
    let path = PathBuf::from(format!("{}.html", slug(&page.title)));
    let paths = HashMap::new();
    let links = PageLinks {
        from: &path,
        paths: &paths,
    };
    let html = html::page_html(&HtmlPage {
        title: &page.title,
        icon: page.icon.as_deref(),
        cover: page.cover,
        body: html::blocks_to_html(&page.blocks, &links),
        children: Vec::new(),
        print: true,
    });
    for block in &page.blocks {
        let source = assets.path(&block.asset);
        if !block.asset.is_empty() && source.exists() {
            fs::create_dir_all(dir.join(ASSETS_DIR))?;
            fs::copy(&source, dir.join(ASSETS_DIR).join(&block.asset))?;
        }
    }
    let file = dir.join(&path);
    fs::write(&file, html)?;
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;
    use nebula_model::{AssetInfo, BlockKind, PageDoc, markdown::parse_markdown, page_link};

    fn temp(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("nebula-export-{name}-{}", PageId::new()))
    }

    fn page(title: &str, parent: Option<PageId>, markdown: &str) -> ExportPage {
        ExportPage {
            id: PageId::new(),
            parent,
            title: title.into(),
            icon: None,
            cover: false,
            blocks: PageDoc::from_parsed(&parse_markdown(markdown)).blocks(),
        }
    }

    #[test]
    fn a_shared_page_carries_its_images() {
        let assets = AssetLibrary::new(temp("share"));
        let picture = assets.import_bytes(b"\x89PNG fake", "foto.png").unwrap();
        let mut doc = PageDoc::from_parsed(&parse_markdown("Oi\n\n```mermaid\nflowchart LR\n```"));
        doc.insert_asset(
            0,
            BlockKind::Image,
            &AssetInfo {
                id: picture.id.clone(),
                name: picture.name.clone(),
                size: picture.size,
                dimensions: None,
            },
        )
        .unwrap();
        let page = ExportPage {
            blocks: doc.blocks(),
            ..page("Guia", None, "")
        };
        let html = share_html(&page, &assets);
        assert!(html.contains("data:image/png;base64,iVBOR"));
        assert!(html.contains("flowchart LR") && !html.contains("<svg"));
    }

    #[test]
    fn exports_a_tree_with_assets_and_relative_links() {
        let root_dir = temp("tree");
        let assets = AssetLibrary::new(root_dir.join("library"));
        let picture = assets
            .import_bytes(b"\x89PNG fake", "diagrama.png")
            .unwrap();

        let guide = page("Guia de Arquitetura", None, "Visão do sistema.");
        let adrs = page("Decisões (ADRs)", Some(guide.id), "");
        let mut adr = page("ADR-001", Some(adrs.id), "veja o Guia");
        // Uma imagem e um link de volta para o guia na página mais funda.
        let mut doc = PageDoc::from_parsed(&parse_markdown("veja o Guia"));
        let first = doc.blocks()[0].id;
        doc.set_link(first, 7..11, Some(&page_link(guide.id)))
            .unwrap();
        doc.insert_asset(
            1,
            BlockKind::Image,
            &AssetInfo {
                id: picture.id.clone(),
                name: picture.name.clone(),
                size: picture.size,
                dimensions: None,
            },
        )
        .unwrap();
        adr.blocks = doc.blocks();
        let pages = vec![guide.clone(), adrs, adr];

        let out = root_dir.join("saida");
        let exported = export(&pages, guide.id, Format::Markdown, &assets, &out).unwrap();
        assert_eq!((exported.pages, exported.assets), (3, 1));
        let folder = out.join("guia-de-arquitetura");
        assert_eq!(exported.entry, folder.join("guia-de-arquitetura.md"));
        let deep = fs::read_to_string(folder.join("guia-de-arquitetura/decisoes-adrs/adr-001.md"))
            .unwrap();
        assert!(deep.starts_with("# ADR-001\n"), "{deep}");
        assert!(
            deep.contains("[Guia](../../guia-de-arquitetura.md)"),
            "{deep}"
        );
        assert!(
            deep.contains(&format!("](../../assets/{})", picture.id)),
            "{deep}"
        );
        assert!(folder.join("assets").join(&picture.id).exists());

        // HTML: mesma estrutura, com as subpáginas no fim.
        let html = export(&pages, guide.id, Format::Html, &assets, &out).unwrap();
        assert!(
            html.entry.starts_with(out.join("guia-de-arquitetura-2")),
            "pasta nova"
        );
        let index = fs::read_to_string(&html.entry).unwrap();
        assert!(
            index.contains("href=\"guia-de-arquitetura/decisoes-adrs.html\""),
            "{index}"
        );
        fs::remove_dir_all(root_dir).unwrap();
    }

    #[test]
    fn copy_as_markdown_keeps_the_title() {
        let blocks = PageDoc::from_parsed(&parse_markdown("- um\n- dois")).blocks();
        assert_eq!(
            page_as_markdown("Lista", Some("📝"), &blocks),
            "# 📝 Lista\n\n- um\n- dois\n"
        );
    }

    #[test]
    fn print_html_opens_the_print_dialog() {
        let dir = temp("print");
        let assets = AssetLibrary::new(dir.join("library"));
        let file = export_print(&page("Runbook", None, "## Passos"), &assets, &dir).unwrap();
        let html = fs::read_to_string(&file).unwrap();
        assert!(html.contains("window.print()") && html.contains("<h2>Passos</h2>"));
        fs::remove_dir_all(dir).unwrap();
    }
}
