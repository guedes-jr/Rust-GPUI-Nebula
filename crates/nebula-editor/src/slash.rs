//! Slash menu: os tipos de bloco que `/` oferece, e quando ele abre.

use nebula_model::{
    BlockKind,
    fuzzy::{fold, score},
};

/// Um item do slash menu.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct SlashItem {
    pub(crate) kind: BlockKind,
    pub(crate) label: &'static str,
    pub(crate) hint: &'static str,
    /// Marca curta mostrada no quadradinho à esquerda.
    pub(crate) glyph: &'static str,
    keywords: &'static str,
}

pub(crate) const ITEMS: [SlashItem; 15] = [
    SlashItem {
        kind: BlockKind::Paragraph,
        label: "Texto",
        hint: "Parágrafo simples",
        glyph: "T",
        keywords: "paragrafo normal",
    },
    SlashItem {
        kind: BlockKind::Heading1,
        label: "Título 1",
        hint: "Título de seção grande",
        glyph: "H1",
        keywords: "h1 heading cabecalho",
    },
    SlashItem {
        kind: BlockKind::Heading2,
        label: "Título 2",
        hint: "Título de seção médio",
        glyph: "H2",
        keywords: "h2 heading subtitulo",
    },
    SlashItem {
        kind: BlockKind::Heading3,
        label: "Título 3",
        hint: "Título de seção pequeno",
        glyph: "H3",
        keywords: "h3 heading",
    },
    SlashItem {
        kind: BlockKind::Bullet,
        label: "Lista",
        hint: "Lista com marcadores",
        glyph: "•",
        keywords: "bullet marcadores topicos",
    },
    SlashItem {
        kind: BlockKind::Numbered,
        label: "Lista numerada",
        hint: "Lista com números",
        glyph: "1.",
        keywords: "numbered ordenada passos",
    },
    SlashItem {
        kind: BlockKind::Todo,
        label: "Tarefa",
        hint: "Item com caixa de marcar",
        glyph: "☐",
        keywords: "todo checklist checkbox",
    },
    SlashItem {
        kind: BlockKind::Toggle,
        label: "Lista recolhível",
        hint: "Título que mostra ou esconde o que vem dentro",
        glyph: "▸",
        keywords: "toggle recolher expandir detalhes sanfona",
    },
    SlashItem {
        kind: BlockKind::Quote,
        label: "Citação",
        hint: "Trecho em destaque lateral",
        glyph: "❝",
        keywords: "quote blockquote",
    },
    SlashItem {
        kind: BlockKind::Callout,
        label: "Destaque",
        hint: "Caixa com observação",
        glyph: "💡",
        keywords: "callout nota aviso dica",
    },
    SlashItem {
        kind: BlockKind::Code,
        label: "Código",
        hint: "Bloco de código",
        glyph: "{}",
        keywords: "code snippet programa",
    },
    SlashItem {
        kind: BlockKind::Table,
        label: "Tabela",
        hint: "Grade de linhas e colunas",
        glyph: "▦",
        keywords: "table grade planilha colunas linhas",
    },
    SlashItem {
        kind: BlockKind::Image,
        label: "Imagem",
        hint: "Enviar uma imagem (ou cole um print)",
        glyph: "🖼",
        keywords: "foto print screenshot png jpg figura",
    },
    SlashItem {
        kind: BlockKind::File,
        label: "Arquivo",
        hint: "Anexar um arquivo",
        glyph: "📎",
        keywords: "anexo pdf zip documento upload",
    },
    SlashItem {
        kind: BlockKind::Divider,
        label: "Divisória",
        hint: "Linha separando seções",
        glyph: "—",
        keywords: "divider separador linha hr",
    },
];

/// Itens para `query` (o texto depois da `/`), dos mais parecidos aos menos.
pub(crate) fn filter(query: &str) -> Vec<&'static SlashItem> {
    let query = fold(query.trim());
    if query.is_empty() {
        return ITEMS.iter().collect();
    }
    let mut found: Vec<(i32, usize, &SlashItem)> = ITEMS
        .iter()
        .enumerate()
        .filter_map(|(order, item)| {
            let label = score(&query, item.label);
            let keywords = score(&query, item.keywords).map(|score| score - 5);
            label.max(keywords).map(|score| (score, order, item))
        })
        .collect();
    found.sort_by_key(|(score, order, _)| (std::cmp::Reverse(*score), *order));
    found.into_iter().map(|(_, _, item)| item).collect()
}

/// Se a edição de `old` para `new` foi digitar uma `/` (com o cursor logo
/// depois dela) no começo do texto ou depois de um espaço, devolve onde a
/// barra ficou.
pub(crate) fn opened_at(old: &str, new: &str, cursor: usize) -> Option<usize> {
    let slash = cursor.checked_sub(1)?;
    if new.len() != old.len() + 1 || new.get(slash..cursor) != Some("/") {
        return None;
    }
    if new.get(..slash)? != old.get(..slash)? || new.get(cursor..)? != old.get(slash..)? {
        return None;
    }
    let after_space = new[..slash]
        .chars()
        .next_back()
        .is_none_or(char::is_whitespace);
    after_space.then_some(slash)
}

/// O texto digitado depois da barra em `start`, enquanto o menu segue aberto.
/// `None` fecha o menu: a barra sumiu, o cursor voltou para antes dela ou a
/// busca passou para outra linha.
pub(crate) fn query(text: &str, start: usize, cursor: usize) -> Option<&str> {
    if text.get(start..start + 1) != Some("/") || cursor <= start {
        return None;
    }
    let query = text.get(start + 1..cursor)?;
    (!query.contains('\n')).then_some(query)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(items: &[&SlashItem]) -> Vec<BlockKind> {
        items.iter().map(|item| item.kind).collect()
    }

    #[test]
    fn empty_query_lists_everything_in_order() {
        assert_eq!(filter("").len(), ITEMS.len());
        assert_eq!(filter(" ")[0].kind, BlockKind::Paragraph);
    }

    #[test]
    fn filter_matches_labels_and_keywords_without_accents() {
        assert_eq!(kinds(&filter("titulo 2"))[0], BlockKind::Heading2);
        assert_eq!(kinds(&filter("cod"))[0], BlockKind::Code);
        assert_eq!(kinds(&filter("checklist")), [BlockKind::Todo]);
        assert_eq!(kinds(&filter("h3"))[0], BlockKind::Heading3);
        assert!(filter("xyzw").is_empty());
    }

    #[test]
    fn opens_only_after_a_space_or_at_the_start() {
        assert_eq!(opened_at("", "/", 1), Some(0));
        assert_eq!(opened_at("olá ", "olá /", 6), Some(5));
        assert_eq!(opened_at("ab", "a/b", 2), None, "no meio de uma palavra");
        assert_eq!(opened_at("a", "a/", 2), None);
        assert_eq!(opened_at("", "//", 2), None, "colou mais de um caractere");
        assert_eq!(opened_at("x", "/x", 1), Some(0));
    }

    #[test]
    fn query_follows_the_cursor() {
        assert_eq!(query("/tit", 0, 4), Some("tit"));
        assert_eq!(query("olá /có", 5, 9), Some("có"));
        assert_eq!(query("/tit", 0, 0), None, "cursor antes da barra");
        assert_eq!(query("tit", 0, 3), None, "a barra foi apagada");
        assert_eq!(query("/a\nb", 0, 4), None);
    }
}
