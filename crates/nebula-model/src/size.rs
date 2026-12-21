//! Tamanho de uma página e o limite a partir do qual vale sugerir continuar
//! numa página nova.
//!
//! O editor aguenta bem páginas longas (2000 blocos abrem em ~70 ms), mas cada
//! gravação exporta o documento inteiro e o histórico do Loro só cresce.
//! Páginas menores abrem, salvam e sincronizam mais rápido, e ficam mais
//! fáceis de achar e de ligar entre si.

/// Blocos a partir dos quais a página é "grande".
pub const LARGE_PAGE_BLOCKS: usize = 1_000;

/// Tamanho gravado (snapshot do Loro, com o histórico) a partir do qual a
/// página é "grande". Imagens e anexos não contam: ficam fora do documento.
pub const LARGE_PAGE_BYTES: usize = 4 * 1024 * 1024;

/// O tamanho de uma página.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PageSize {
    pub blocks: usize,
    pub bytes: usize,
}

impl PageSize {
    /// Quantas vezes a página passou de um dos limites: 0 abaixo deles, 1 ao
    /// passar, 2 ao chegar no dobro… Quem dispensa o aviso num nível só volta
    /// a ver no seguinte.
    pub fn level(&self) -> u32 {
        let by_blocks = self.blocks / LARGE_PAGE_BLOCKS;
        let by_bytes = self.bytes / LARGE_PAGE_BYTES;
        u32::try_from(by_blocks.max(by_bytes)).unwrap_or(u32::MAX)
    }

    pub fn is_large(&self) -> bool {
        self.level() > 0
    }

    /// "1.234 blocos · 4,2 MB".
    pub fn describe(&self) -> String {
        let megabytes = self.bytes as f64 / 1024. / 1024.;
        format!(
            "{} blocos · {} MB",
            thousands(self.blocks),
            format!("{megabytes:.1}").replace('.', ",")
        )
    }
}

/// `1234` → `"1.234"`.
fn thousands(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push('.');
        }
        out.push(digit);
    }
    out
}

/// Título da página que continua `title`: "Guia" → "Guia (parte 2)",
/// "Guia (parte 2)" → "Guia (parte 3)".
pub fn continuation_title(title: &str) -> String {
    let title = title.trim();
    if let Some(start) = title.rfind(" (parte ")
        && let Some(number) = title[start + " (parte ".len()..].strip_suffix(')')
        && let Ok(number) = number.parse::<u32>()
    {
        return format!("{} (parte {})", &title[..start], number + 1);
    }
    let title = if title.is_empty() {
        "Sem título"
    } else {
        title
    };
    format!("{title} (parte 2)")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_grow_with_each_multiple_of_a_limit() {
        let size = |blocks, bytes| PageSize { blocks, bytes };
        assert_eq!(size(10, 1024).level(), 0);
        assert!(!size(LARGE_PAGE_BLOCKS - 1, LARGE_PAGE_BYTES - 1).is_large());
        assert_eq!(size(LARGE_PAGE_BLOCKS, 0).level(), 1);
        assert_eq!(size(0, LARGE_PAGE_BYTES).level(), 1);
        assert_eq!(size(2 * LARGE_PAGE_BLOCKS + 5, LARGE_PAGE_BYTES).level(), 2);
        assert_eq!(size(10, 3 * LARGE_PAGE_BYTES).level(), 3);
    }

    #[test]
    fn sizes_are_described_in_portuguese() {
        let size = PageSize {
            blocks: 1234,
            bytes: 4 * 1024 * 1024 + 200 * 1024,
        };
        assert_eq!(size.describe(), "1.234 blocos · 4,2 MB");
        assert_eq!(thousands(999), "999");
        assert_eq!(thousands(1_000_000), "1.000.000");
    }

    #[test]
    fn continuation_titles_count_the_parts() {
        assert_eq!(continuation_title("Guia"), "Guia (parte 2)");
        assert_eq!(continuation_title("Guia (parte 2)"), "Guia (parte 3)");
        assert_eq!(continuation_title("Guia (parte 9)"), "Guia (parte 10)");
        assert_eq!(continuation_title("  "), "Sem título (parte 2)");
        assert_eq!(
            continuation_title("Notas (parte x)"),
            "Notas (parte x) (parte 2)"
        );
    }
}
