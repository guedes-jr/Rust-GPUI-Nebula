//! Busca da command palette: páginas por título (aproximada, sem acentos e sem
//! diferenciar maiúsculas), comandos e "criar página". Só lógica, sem GPUI.

use nebula_model::{
    PageId, PageTree,
    fuzzy::{fold, score},
};

/// Quantas páginas aparecem com a busca vazia.
const EMPTY_QUERY_PAGES: usize = 8;
/// Máximo de páginas num resultado.
const MAX_PAGES: usize = 30;

/// Comandos que a palette executa.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Command {
    NewPage,
    NewTab,
    CloseTab,
    GoBack,
    GoForward,
    OpenTrash,
    ToggleSidebar,
}

impl Command {
    pub(crate) const ALL: [Command; 7] = [
        Command::NewPage,
        Command::NewTab,
        Command::CloseTab,
        Command::GoBack,
        Command::GoForward,
        Command::OpenTrash,
        Command::ToggleSidebar,
    ];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Command::NewPage => "Nova página",
            Command::NewTab => "Nova aba",
            Command::CloseTab => "Fechar aba",
            Command::GoBack => "Voltar",
            Command::GoForward => "Avançar",
            Command::OpenTrash => "Abrir a lixeira",
            Command::ToggleSidebar => "Mostrar/ocultar sidebar",
        }
    }

    /// Outros nomes pelos quais o comando é encontrado.
    fn keywords(self) -> &'static str {
        match self {
            Command::NewPage => "criar documento",
            Command::NewTab => "abrir",
            Command::CloseTab => "",
            Command::GoBack => "histórico anterior",
            Command::GoForward => "histórico próximo",
            Command::OpenTrash => "excluídas restaurar apagar",
            Command::ToggleSidebar => "painel lateral",
        }
    }

    /// Atalho para mostrar ao lado do comando.
    pub(crate) fn shortcut(self) -> &'static str {
        let mac = cfg!(target_os = "macos");
        match self {
            Command::NewPage => {
                if mac {
                    "⌘N"
                } else {
                    "Ctrl+N"
                }
            }
            Command::NewTab => {
                if mac {
                    "⌘T"
                } else {
                    "Ctrl+T"
                }
            }
            Command::CloseTab => {
                if mac {
                    "⌘W"
                } else {
                    "Ctrl+W"
                }
            }
            Command::GoBack => {
                if mac {
                    "⌘["
                } else {
                    "Alt+←"
                }
            }
            Command::GoForward => {
                if mac {
                    "⌘]"
                } else {
                    "Alt+→"
                }
            }
            Command::OpenTrash => "",
            Command::ToggleSidebar => {
                if mac {
                    "⌘\\"
                } else {
                    "Ctrl+\\"
                }
            }
        }
    }
}

/// Um resultado da palette.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum PaletteItem {
    Page {
        id: PageId,
        /// "Guia / Decisões", o caminho até a mãe; vazio na raiz.
        location: String,
    },
    Command(Command),
    /// Criar uma página com este título.
    CreatePage(String),
}

fn location(tree: &PageTree, id: PageId) -> String {
    let path = tree.path(id);
    path[..path.len().saturating_sub(1)]
        .iter()
        .map(|page| page.display_title())
        .collect::<Vec<_>>()
        .join(" / ")
}

/// Resultados para `query`: páginas, depois comandos e, se a busca não é vazia
/// e nenhuma página tem exatamente esse título, "criar página".
pub(crate) fn search(tree: &PageTree, query: &str) -> Vec<PaletteItem> {
    let trimmed = query.trim();
    let folded = fold(trimmed);
    let visible = tree.all().iter().filter(|page| !tree.is_hidden(page.id));

    let mut items: Vec<PaletteItem> = if folded.is_empty() {
        visible
            .take(EMPTY_QUERY_PAGES)
            .map(|page| PaletteItem::Page {
                id: page.id,
                location: location(tree, page.id),
            })
            .collect()
    } else {
        let mut pages: Vec<(i32, usize, PageId)> = visible
            .enumerate()
            .filter_map(|(order, page)| {
                score(&folded, page.display_title()).map(|score| (score, order, page.id))
            })
            .collect();
        // Melhor pontuação primeiro; empate fica na ordem da árvore.
        pages.sort_by_key(|(score, order, _)| (std::cmp::Reverse(*score), *order));
        pages
            .into_iter()
            .take(MAX_PAGES)
            .map(|(_, _, id)| PaletteItem::Page {
                id,
                location: location(tree, id),
            })
            .collect()
    };

    let mut commands: Vec<(i32, Command)> = Command::ALL
        .iter()
        .filter_map(|command| {
            let label = score(&folded, command.label());
            let keywords = score(&folded, command.keywords()).map(|score| score - 5);
            label.max(keywords).map(|score| (score, *command))
        })
        .collect();
    if !folded.is_empty() {
        commands.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
    }
    items.extend(
        commands
            .into_iter()
            .map(|(_, command)| PaletteItem::Command(command)),
    );

    let exact = tree
        .all()
        .iter()
        .any(|page| !tree.is_hidden(page.id) && fold(&page.title) == folded);
    if !folded.is_empty() && !exact {
        items.push(PaletteItem::CreatePage(trimmed.to_string()));
    }
    items
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page_titles(tree: &PageTree, items: &[PaletteItem]) -> Vec<String> {
        items
            .iter()
            .filter_map(|item| match item {
                PaletteItem::Page { id, .. } => Some(tree.get(*id).unwrap().title.clone()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn search_finds_pages_without_accents_with_their_location() {
        let tree = PageTree::starter();
        let items = search(&tree, "decisoes");
        let PaletteItem::Page { id, location } = &items[0] else {
            panic!("esperava uma página: {items:?}");
        };
        assert_eq!(tree.get(*id).unwrap().title, "Decisões (ADRs)");
        assert_eq!(location, "Guia de Arquitetura");
    }

    #[test]
    fn empty_search_lists_pages_then_every_command() {
        let tree = PageTree::starter();
        let items = search(&tree, "  ");
        assert_eq!(page_titles(&tree, &items).len(), EMPTY_QUERY_PAGES);
        let commands = items
            .iter()
            .filter(|item| matches!(item, PaletteItem::Command(_)))
            .count();
        assert_eq!(commands, Command::ALL.len());
        assert!(
            !items
                .iter()
                .any(|item| matches!(item, PaletteItem::CreatePage(_)))
        );
    }

    #[test]
    fn commands_match_by_keyword() {
        let tree = PageTree::starter();
        let items = search(&tree, "restaurar");
        assert!(items.contains(&PaletteItem::Command(Command::OpenTrash)));
    }

    #[test]
    fn offers_to_create_unless_the_title_exists() {
        let tree = PageTree::starter();
        let items = search(&tree, "Notas de deploy ");
        assert_eq!(
            items.last(),
            Some(&PaletteItem::CreatePage("Notas de deploy".into()))
        );
        let items = search(&tree, "snippets");
        assert!(
            !items
                .iter()
                .any(|item| matches!(item, PaletteItem::CreatePage(_)))
        );
    }

    #[test]
    fn trashed_pages_are_not_found() {
        let mut tree = PageTree::starter();
        let guide = tree.roots().nth(1).unwrap().id;
        tree.trash(guide).unwrap();
        let titles = page_titles(&tree, &search(&tree, "adr"));
        assert!(titles.is_empty(), "{titles:?}");
    }
}
