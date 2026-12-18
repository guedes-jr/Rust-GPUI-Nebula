//! Busca aproximada de texto: as letras da busca em ordem, sem diferenciar
//! maiúsculas nem acentos. Usada pela command palette e pelo slash menu.

/// Minúsculas e sem acentos, para comparar "decisoes" com "Decisões".
pub fn fold(text: &str) -> String {
    text.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ã' | 'ä' | 'å' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            'ñ' => 'n',
            other => other,
        })
        .collect()
}

/// Pontua `text` para `query` (já normalizada com [`fold`]): `None` se as
/// letras da busca não aparecem em ordem. Quanto maior, melhor: conta início
/// do texto, início de palavra, letras seguidas e o texto conter a busca inteira.
pub fn score(query: &str, text: &str) -> Option<i32> {
    let query: Vec<char> = query.chars().filter(|c| !c.is_whitespace()).collect();
    if query.is_empty() {
        return Some(0);
    }
    let folded = fold(text);
    let chars: Vec<char> = folded.chars().collect();

    let mut score = 0;
    let mut next = 0;
    let mut previous_match: Option<usize> = None;
    for (index, &c) in chars.iter().enumerate() {
        if next == query.len() {
            break;
        }
        if c != query[next] {
            continue;
        }
        score += 1;
        if index == 0 {
            score += 10;
        } else if !chars[index - 1].is_alphanumeric() {
            score += 8;
        }
        match previous_match {
            Some(previous) if previous + 1 == index => score += 5,
            Some(previous) => score -= (index - previous - 1).min(10) as i32,
            None => {}
        }
        previous_match = Some(index);
        next += 1;
    }
    if next < query.len() {
        return None;
    }
    let needle: String = query.iter().collect();
    if folded.replace(char::is_whitespace, "").contains(&needle) {
        score += 20;
    }
    Some(score)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fold_ignores_case_and_accents() {
        assert_eq!(fold("Decisões ÁÇÃO"), "decisoes acao");
    }

    #[test]
    fn score_requires_letters_in_order() {
        assert!(score("adr", "ADR-001: Rust + GPUI").is_some());
        assert!(score("rda", "ADR-001").is_none());
        assert_eq!(score("", "qualquer"), Some(0));
    }

    #[test]
    fn score_prefers_prefixes_word_starts_and_runs() {
        let prefix = score("api", "API Reference").unwrap();
        let word = score("api", "Guia da API").unwrap();
        let scattered = score("api", "Arquitetura principal").unwrap();
        assert!(prefix > word, "{prefix} > {word}");
        assert!(word > scattered, "{word} > {scattered}");
    }
}
