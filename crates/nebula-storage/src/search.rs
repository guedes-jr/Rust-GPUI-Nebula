//! Busca no título e no texto das páginas (inclusive código, tabelas e
//! legendas), sem diferenciar acentos nem maiúsculas.
//!
//! São dois índices FTS5 sobre o mesmo texto:
//!
//! - **palavras** (`page_search`, `unicode61`): cada palavra digitada é um
//!   prefixo e todas precisam aparecer. Ordena por relevância (bm25), com o
//!   título pesando mais.
//! - **trechos** (`page_search_trigram`, `trigram`): acha o texto digitado no
//!   meio de palavras e de código (`Store` em `AssetStore`, `::new`). Entra
//!   depois, para completar o que a busca por palavras não achou.
//!
//! A consulta aceita `"frases exatas"` e `-palavra` para excluir.

use anyhow::Result;
use nebula_model::PageId;
use rusqlite::params;

use crate::Store;

/// Marcas em volta dos termos encontrados no trecho de um resultado.
pub const MATCH_START: char = '\u{1}';
pub const MATCH_END: char = '\u{2}';

/// Menor trecho que o índice de trigramas acha.
const MIN_TRIGRAM_CHARS: usize = 3;

/// Um resultado da busca.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchHit {
    pub page: PageId,
    pub title: String,
    /// Trecho do texto em volta do que foi achado, com os termos entre
    /// [`MATCH_START`] e [`MATCH_END`]. Vazio se só o título bateu.
    pub snippet: String,
}

/// Um termo da consulta: uma palavra (ou pedaço de código) ou uma frase entre
/// aspas.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Term {
    text: String,
    phrase: bool,
}

/// O texto digitado na busca, já separado em termos.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SearchQuery {
    include: Vec<Term>,
    exclude: Vec<String>,
}

impl SearchQuery {
    /// Lê `"frases"`, `-exclusões` e palavras soltas. Aspas sem fechar vão até
    /// o fim do texto.
    pub fn parse(text: &str) -> Self {
        let mut query = Self::default();
        let mut rest = text;
        loop {
            rest = rest.trim_start();
            if rest.is_empty() {
                break;
            }
            if let Some(after) = rest.strip_prefix('"') {
                let (phrase, next) = after.split_once('"').unwrap_or((after, ""));
                query.push(phrase, true);
                rest = next;
                continue;
            }
            let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
            let (token, next) = rest.split_at(end);
            match token.strip_prefix('-') {
                Some(excluded) if !excluded.is_empty() => {
                    query.exclude.push(excluded.trim_matches('"').to_string());
                }
                _ => query.push(token, false),
            }
            rest = next;
        }
        query
    }

    fn push(&mut self, text: &str, phrase: bool) {
        let text = text.trim();
        if !text.is_empty() {
            self.include.push(Term {
                text: text.to_string(),
                phrase,
            });
        }
    }

    /// Nada a procurar (só espaços, ou só exclusões).
    pub fn is_empty(&self) -> bool {
        self.include.is_empty()
    }

    /// O que procurar dentro da página aberta para mostrar o resultado: os
    /// termos incluídos, na ordem digitada.
    pub fn highlights(&self) -> Vec<String> {
        self.include.iter().map(|term| term.text.clone()).collect()
    }

    /// Consulta para o índice de palavras. Um termo com símbolos
    /// (`cargo-build`, `foo::bar`) vira as palavras dele em sequência; fora de
    /// aspas a última é prefixo.
    fn words_match(&self) -> Option<String> {
        let include: Vec<String> = self
            .include
            .iter()
            .filter_map(|term| {
                let words = fts_words(&term.text)?;
                Some(if term.phrase {
                    words
                } else {
                    format!("{words}*")
                })
            })
            .collect();
        with_exclusions(
            include,
            self.exclude.iter().filter_map(|text| fts_words(text)),
        )
    }

    /// Consulta para o índice de trigramas: cada termo como um trecho. `None`
    /// se algum termo é curto demais para o índice achar.
    fn trigram_match(&self) -> Option<String> {
        if self
            .include
            .iter()
            .any(|term| term.text.chars().count() < MIN_TRIGRAM_CHARS)
        {
            return None;
        }
        let include = self.include.iter().map(|term| quoted(&term.text)).collect();
        let exclude = self
            .exclude
            .iter()
            .filter(|text| text.chars().count() >= MIN_TRIGRAM_CHARS)
            .map(|text| quoted(text));
        with_exclusions(include, exclude)
    }
}

/// As palavras de `text` como uma frase do FTS5 (`"a b"`), ou `None` se não
/// há palavras.
fn fts_words(text: &str) -> Option<String> {
    let words: Vec<&str> = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();
    (!words.is_empty()).then(|| quoted(&words.join(" ")))
}

fn quoted(text: &str) -> String {
    format!("\"{}\"", text.replace('"', "\"\""))
}

/// `(a AND b) NOT (x OR y)`; `None` sem nada a incluir.
fn with_exclusions(include: Vec<String>, exclude: impl Iterator<Item = String>) -> Option<String> {
    if include.is_empty() {
        return None;
    }
    let include = include.join(" AND ");
    let exclude: Vec<String> = exclude.collect();
    Some(if exclude.is_empty() {
        include
    } else {
        format!("({include}) NOT ({})", exclude.join(" OR "))
    })
}

impl Store {
    /// Busca `text` em todas as páginas. Veja [`Store::search_with`].
    pub fn search(&self, text: &str, limit: usize) -> Result<Vec<SearchHit>> {
        self.search_with(&SearchQuery::parse(text), limit, |_| true)
    }

    /// Até `limit` resultados aceitos por `accept` (por exemplo, só páginas
    /// fora da lixeira): primeiro os da busca por palavras, por relevância;
    /// depois os achados só como trecho. O filtro roda antes do limite, então
    /// páginas recusadas não tomam o lugar das outras.
    pub fn search_with(
        &self,
        query: &SearchQuery,
        limit: usize,
        mut accept: impl FnMut(PageId) -> bool,
    ) -> Result<Vec<SearchHit>> {
        let mut hits: Vec<SearchHit> = Vec::new();
        if let Some(words) = query.words_match() {
            self.collect_hits(
                "SELECT page_id, title,
                        snippet(page_search, 2, char(1), char(2), '…', 12)
                 FROM page_search WHERE page_search MATCH ?1
                 ORDER BY bm25(page_search, 0.0, 8.0, 1.0)",
                &words,
                limit,
                &mut accept,
                &mut hits,
            )?;
        }
        if hits.len() < limit
            && let Some(trigrams) = query.trigram_match()
        {
            self.collect_hits(
                // Num índice de trigramas cada "token" é uma posição: 48
                // dão um trecho do tamanho do trecho da busca por palavras.
                "SELECT page_id, title,
                        snippet(page_search_trigram, 2, char(1), char(2), '…', 48)
                 FROM page_search_trigram WHERE page_search_trigram MATCH ?1
                 ORDER BY bm25(page_search_trigram, 0.0, 8.0, 1.0)",
                &trigrams,
                limit,
                &mut accept,
                &mut hits,
            )?;
        }
        Ok(hits)
    }

    /// Lê os resultados de `sql` até completar `limit`, pulando páginas já
    /// achadas e as que `accept` recusa.
    fn collect_hits(
        &self,
        sql: &str,
        matching: &str,
        limit: usize,
        accept: &mut impl FnMut(PageId) -> bool,
        hits: &mut Vec<SearchHit>,
    ) -> Result<()> {
        let mut statement = self.conn.prepare_cached(sql)?;
        let mut rows = statement.query(params![matching])?;
        while hits.len() < limit {
            let Some(row) = rows.next()? else {
                break;
            };
            let page = PageId::from_bytes(row.get(0)?);
            if hits.iter().any(|hit| hit.page == page) || !accept(page) {
                continue;
            }
            let snippet: String = row.get(2)?;
            hits.push(SearchHit {
                page,
                title: row.get(1)?,
                snippet: if snippet.contains(MATCH_START) {
                    snippet
                } else {
                    String::new()
                },
            });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nebula_model::PageTree;

    fn seeded() -> (Store, PageTree) {
        let mut store = Store::open_in_memory().unwrap();
        let tree = PageTree::starter();
        store.save_tree(&tree).unwrap();
        (store, tree)
    }

    fn titles(hits: &[SearchHit]) -> Vec<&str> {
        hits.iter().map(|hit| hit.title.as_str()).collect()
    }

    fn term(text: &str, phrase: bool) -> Term {
        Term {
            text: text.into(),
            phrase,
        }
    }

    #[test]
    fn queries_have_phrases_and_exclusions() {
        let query = SearchQuery::parse(r#"  deploy "cargo build" -staging -"#);
        assert_eq!(
            query.include,
            [
                term("deploy", false),
                term("cargo build", true),
                term("-", false)
            ]
        );
        assert_eq!(query.exclude, ["staging"]);
        assert_eq!(
            query.words_match().unwrap(),
            r#"("deploy"* AND "cargo build") NOT ("staging")"#
        );
        // Aspas sem fechar vão até o fim; só exclusões não buscam nada.
        assert_eq!(
            SearchQuery::parse(r#""meio da fra"#).include,
            [term("meio da fra", true)]
        );
        assert!(SearchQuery::parse("-tudo -isso").is_empty());
        assert_eq!(
            SearchQuery::parse("foo::bar").words_match().unwrap(),
            r#""foo bar"*"#
        );
    }

    #[test]
    fn short_terms_skip_the_trigram_index() {
        assert_eq!(SearchQuery::parse("ab cde").trigram_match(), None);
        assert_eq!(
            SearchQuery::parse("::new -ab").trigram_match().unwrap(),
            r#""::new""#
        );
    }

    #[test]
    fn search_finds_titles_and_text_without_accents() {
        let (mut store, tree) = seeded();
        let runbooks = tree.roots().nth(3).unwrap().id;
        store
            .save_content(
                runbooks,
                b"x",
                "Rode cargo build --release\nDepois reinicie o serviço",
            )
            .unwrap();
        assert_eq!(
            titles(&store.search("decisoes", 10).unwrap()),
            ["Decisões (ADRs)"]
        );
        let hits = store.search("servico", 10).unwrap();
        assert_eq!(titles(&hits), ["Runbooks"]);
        assert!(
            hits[0].snippet.contains("\u{1}serviço\u{2}"),
            "{:?}",
            hits[0].snippet
        );
        // Prefixos, várias palavras e código.
        assert_eq!(titles(&store.search("carg rel", 10).unwrap()), ["Runbooks"]);
        assert!(store.search("   ", 10).unwrap().is_empty());
        assert!(
            store.search("\"*)(", 10).unwrap().is_empty(),
            "aspas e símbolos não quebram"
        );
    }

    #[test]
    fn finds_pieces_of_words_and_code() {
        let (mut store, tree) = seeded();
        let snippets = tree.roots().nth(4).unwrap().id;
        store
            .save_content(
                snippets,
                b"x",
                "let store = AssetStore::new(dir);\nfn snake_case_name() {}",
            )
            .unwrap();
        // "Store" no meio de "AssetStore", e trechos com símbolos.
        for text in ["Store", "::new(", "case_na", "assetstore"] {
            let hits = store.search(text, 5).unwrap();
            assert_eq!(titles(&hits), ["Snippets"], "{text}");
            assert!(hits[0].snippet.contains(MATCH_START), "{text}: {hits:?}");
        }
        assert!(store.search("AssetStore -snake", 5).unwrap().is_empty());
    }

    #[test]
    fn phrases_need_the_words_together() {
        let (mut store, tree) = seeded();
        let home = tree.roots().next().unwrap().id;
        store
            .save_content(home, b"x", "rode o build e depois o cargo")
            .unwrap();
        assert!(!store.search("cargo build", 5).unwrap().is_empty());
        assert!(store.search("\"cargo build\"", 5).unwrap().is_empty());
        assert!(!store.search("\"depois o cargo\"", 5).unwrap().is_empty());
    }

    #[test]
    fn rejected_pages_do_not_use_up_the_limit() {
        let (mut store, tree) = seeded();
        let ids: Vec<PageId> = tree.roots().map(|page| page.id).collect();
        for id in &ids {
            store.save_content(*id, b"x", "kubernetes").unwrap();
        }
        let last = *ids.last().unwrap();
        let hits = store
            .search_with(&SearchQuery::parse("kubernetes"), 1, |page| page == last)
            .unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].page, last);
    }

    #[test]
    fn search_follows_renames_and_deletions() {
        let (mut store, mut tree) = seeded();
        let snippets = tree.roots().nth(4).unwrap().id;
        tree.rename(snippets, "Trechos úteis").unwrap();
        store.save_tree(&tree).unwrap();
        assert_eq!(
            titles(&store.search("uteis", 5).unwrap()),
            ["Trechos úteis"]
        );
        assert!(store.search("snippets", 5).unwrap().is_empty());
        assert!(
            store.search("ppets", 5).unwrap().is_empty(),
            "trigramas também"
        );
        tree.delete(snippets).unwrap();
        store.save_tree(&tree).unwrap();
        assert!(store.search("uteis", 5).unwrap().is_empty());
        assert!(store.search("echos", 5).unwrap().is_empty());
    }

    #[test]
    fn titles_weigh_more_than_text() {
        let (mut store, tree) = seeded();
        let home = tree.roots().next().unwrap().id;
        store
            .save_content(home, b"x", "fala de endpoints de passagem")
            .unwrap();
        let hits = store.search("endpoints", 5).unwrap();
        assert_eq!(titles(&hits)[0], "Endpoints");
    }
}
