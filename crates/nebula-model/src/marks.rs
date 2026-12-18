//! Formatação dentro do texto de um bloco: negrito, itálico, código, tachado e
//! links, guardados como marcas do `LoroText`.

use std::ops::Range;

use loro::{ExpandType, LoroText, LoroValue, StyleConfig, StyleConfigMap, TextDelta};

/// Uma marca liga/desliga.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Mark {
    Bold,
    Italic,
    Code,
    Strike,
}

impl Mark {
    pub const ALL: [Mark; 4] = [Mark::Bold, Mark::Italic, Mark::Code, Mark::Strike];

    pub(crate) fn key(self) -> &'static str {
        match self {
            Mark::Bold => "bold",
            Mark::Italic => "italic",
            Mark::Code => "code",
            Mark::Strike => "strike",
        }
    }
}

pub(crate) const LINK_KEY: &str = "link";

/// Nenhuma marca cresce quando se digita na borda dela: depois de
/// `**negrito**` (ou de um link), o texto seguinte volta a ser normal.
pub(crate) fn style_config() -> StyleConfigMap {
    let mut config = StyleConfigMap::new();
    for key in [
        Mark::Bold.key(),
        Mark::Italic.key(),
        Mark::Strike.key(),
        Mark::Code.key(),
        LINK_KEY,
    ] {
        config.insert(
            key.into(),
            StyleConfig {
                expand: ExpandType::None,
            },
        );
    }
    config
}

/// As marcas de um trecho.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Marks {
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
    pub strike: bool,
    pub link: Option<String>,
}

impl Marks {
    pub fn has(&self, mark: Mark) -> bool {
        match mark {
            Mark::Bold => self.bold,
            Mark::Italic => self.italic,
            Mark::Code => self.code,
            Mark::Strike => self.strike,
        }
    }

    fn set(&mut self, mark: Mark, on: bool) {
        match mark {
            Mark::Bold => self.bold = on,
            Mark::Italic => self.italic = on,
            Mark::Code => self.code = on,
            Mark::Strike => self.strike = on,
        }
    }

    pub fn is_plain(&self) -> bool {
        *self == Marks::default()
    }
}

/// Um trecho formatado, em offsets UTF-8 do texto do bloco.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Span {
    pub range: Range<usize>,
    pub marks: Marks,
}

/// Lê os trechos formatados de um texto (só os que têm alguma marca).
pub(crate) fn read_spans(text: &LoroText) -> Vec<Span> {
    let mut spans: Vec<Span> = Vec::new();
    let mut offset = 0;
    for delta in text.to_delta() {
        let TextDelta::Insert { insert, attributes } = delta else {
            continue;
        };
        let range = offset..offset + insert.len();
        offset = range.end;
        let mut marks = Marks::default();
        for (key, value) in attributes.into_iter().flatten() {
            let on = !matches!(value, LoroValue::Null | LoroValue::Bool(false));
            if key == LINK_KEY {
                if let LoroValue::String(url) = value {
                    marks.link = Some(url.as_ref().to_string());
                }
            } else if let Some(mark) = Mark::ALL.into_iter().find(|mark| mark.key() == key) {
                marks.set(mark, on);
            }
        }
        if marks.is_plain() {
            continue;
        }
        // Trechos vizinhos com as mesmas marcas viram um só.
        match spans.last_mut() {
            Some(last) if last.range.end == range.start && last.marks == marks => {
                last.range.end = range.end;
            }
            _ => spans.push(Span { range, marks }),
        }
    }
    spans
}

/// `range` inteiro tem a marca?
pub fn covers(spans: &[Span], range: &Range<usize>, test: impl Fn(&Marks) -> bool) -> bool {
    if range.is_empty() {
        return false;
    }
    let mut position = range.start;
    for span in spans {
        if span.range.end <= position || !test(&span.marks) {
            continue;
        }
        if span.range.start > position {
            return false;
        }
        position = span.range.end;
        if position >= range.end {
            return true;
        }
    }
    false
}

/// Marcas que valem no offset `at` (o trecho que contém o caractere antes dele).
pub fn marks_at(spans: &[Span], at: usize) -> Marks {
    spans
        .iter()
        .find(|span| span.range.start < at && at <= span.range.end)
        .map(|span| span.marks.clone())
        .unwrap_or_default()
}

/// Trechos que caem em `range`, recortados e deslocados para começar em 0.
pub(crate) fn slice(spans: &[Span], range: Range<usize>) -> Vec<Span> {
    spans
        .iter()
        .filter_map(|span| {
            let start = span.range.start.max(range.start);
            let end = span.range.end.min(range.end);
            (start < end).then(|| Span {
                range: start - range.start..end - range.start,
                marks: span.marks.clone(),
            })
        })
        .collect()
}

/// Um atalho Markdown inline acabou de ser fechado: `**negrito**`, `*itálico*`,
/// `_itálico_`, `` `código` `` ou `~~tachado~~`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InlineShortcut {
    /// O texto já sem os delimitadores.
    pub text: String,
    /// Onde fica o trecho formatado em `text`.
    pub range: Range<usize>,
    pub mark: Mark,
}

/// Reconhece um atalho inline que termina no cursor (logo depois do
/// delimitador de fechamento).
pub fn inline_shortcut(text: &str, cursor: usize) -> Option<InlineShortcut> {
    const DELIMITERS: [(&str, Mark); 5] = [
        ("**", Mark::Bold),
        ("~~", Mark::Strike),
        ("`", Mark::Code),
        ("*", Mark::Italic),
        ("_", Mark::Italic),
    ];
    let before = text.get(..cursor)?;
    for (delimiter, mark) in DELIMITERS {
        let Some(head) = before.strip_suffix(delimiter) else {
            continue;
        };
        // "**" fechando não é um "*" de itálico.
        if delimiter == "*" && head.ends_with('*') {
            continue;
        }
        let Some(open) = head.rfind(delimiter) else {
            continue;
        };
        let inner = &head[open + delimiter.len()..];
        if inner.is_empty()
            || inner.starts_with(char::is_whitespace)
            || inner.ends_with(char::is_whitespace)
            || (delimiter.len() == 1 && inner.contains(delimiter))
        {
            continue;
        }
        let preceding = head[..open].chars().next_back();
        if delimiter == "*" && preceding == Some('*') {
            continue;
        }
        // "_" só abre no começo de uma palavra (não quebra snake_case).
        if delimiter == "_" && preceding.is_some_and(|c| c.is_alphanumeric()) {
            continue;
        }
        let mut result = String::with_capacity(text.len());
        result.push_str(&head[..open]);
        let start = result.len();
        result.push_str(inner);
        let end = result.len();
        result.push_str(&text[cursor..]);
        return Some(InlineShortcut {
            text: result,
            range: start..end,
            mark,
        });
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn span(range: Range<usize>, bold: bool) -> Span {
        Span {
            range,
            marks: Marks {
                bold,
                ..Marks::default()
            },
        }
    }

    #[test]
    fn covers_needs_every_byte() {
        let spans = [span(0..3, true), span(3..6, true), span(8..10, true)];
        assert!(covers(&spans, &(1..6), |m| m.bold));
        assert!(!covers(&spans, &(1..9), |m| m.bold), "buraco em 6..8");
        assert!(!covers(&spans, &(4..4), |m| m.bold));
    }

    #[test]
    fn slice_clips_and_shifts() {
        let spans = [span(2..6, true), span(8..10, true)];
        assert_eq!(slice(&spans, 4..9), [span(0..2, true), span(4..5, true)]);
    }

    #[test]
    fn marks_at_uses_the_character_before() {
        let spans = [span(2..5, true)];
        assert!(!marks_at(&spans, 2).bold);
        assert!(marks_at(&spans, 3).bold);
        assert!(marks_at(&spans, 5).bold);
        assert!(!marks_at(&spans, 6).bold);
    }

    #[test]
    fn inline_shortcuts() {
        let shortcut = inline_shortcut("um **forte** x", 12).unwrap();
        assert_eq!(shortcut.text, "um forte x");
        assert_eq!((shortcut.range, shortcut.mark), (3..8, Mark::Bold));

        let code = inline_shortcut("rode `cargo test`", 17).unwrap();
        assert_eq!(
            (code.text.as_str(), code.mark),
            ("rode cargo test", Mark::Code)
        );
        assert_eq!(&code.text[code.range], "cargo test");

        assert_eq!(inline_shortcut("*ênfase*", 9).unwrap().mark, Mark::Italic);
        assert_eq!(inline_shortcut("~~velho~~", 9).unwrap().mark, Mark::Strike);
        assert_eq!(inline_shortcut("_ok_", 4).unwrap().mark, Mark::Italic);
    }

    #[test]
    fn inline_shortcuts_ignore_lookalikes() {
        assert_eq!(inline_shortcut("snake_case_name", 10), None);
        assert_eq!(
            inline_shortcut("2 * 3 *", 7),
            None,
            "espaço dentro das bordas"
        );
        assert_eq!(inline_shortcut("**", 2), None);
        assert_eq!(inline_shortcut("a**b*", 5), None, "um * não fecha **");
        assert_eq!(inline_shortcut("texto", 5), None);
    }
}
