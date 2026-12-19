//! Nomes de arquivo a partir de títulos, e o caminho entre dois arquivos.

use std::{
    collections::HashSet,
    path::{Component, Path, PathBuf},
};

use nebula_model::fuzzy::fold;

/// Nome de arquivo para um título: minúsculas, sem acentos, só letras,
/// números e hífens. "Decisões (ADRs)" vira "decisoes-adrs".
pub fn slug(title: &str) -> String {
    let mut slug = String::new();
    for c in fold(title).chars() {
        if c.is_ascii_alphanumeric() {
            slug.push(c);
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let slug = slug.trim_end_matches('-');
    let slug: String = slug.chars().take(60).collect();
    if slug.is_empty() {
        "pagina".into()
    } else {
        slug
    }
}

/// Distribui nomes sem repetir dentro de uma mesma pasta.
#[derive(Default)]
pub struct NameSet {
    used: HashSet<String>,
}

impl NameSet {
    /// `base`, ou `base-2`, `base-3`… se já foi usado.
    pub fn claim(&mut self, base: &str) -> String {
        let mut name = base.to_string();
        let mut n = 2;
        while !self.used.insert(name.clone()) {
            name = format!("{base}-{n}");
            n += 1;
        }
        name
    }
}

/// Caminho de `to` visto da pasta de `from` (os dois relativos à mesma raiz),
/// com barras `/` e espaços codificados, pronto para um link.
pub fn relative_link(from: &Path, to: &Path) -> String {
    let from_dir: Vec<Component> = from
        .parent()
        .map(|p| p.components().collect())
        .unwrap_or_default();
    let to_parts: Vec<Component> = to.components().collect();
    let common = from_dir
        .iter()
        .zip(&to_parts)
        .take_while(|(a, b)| a == b)
        .count();
    let mut path = PathBuf::new();
    for _ in common..from_dir.len() {
        path.push("..");
    }
    for part in &to_parts[common..] {
        path.push(part);
    }
    path.components()
        .map(|part| part.as_os_str().to_string_lossy().replace(' ', "%20"))
        .collect::<Vec<_>>()
        .join("/")
}

/// Desfaz `%20` e outros escapes de um link.
pub fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%'
            && index + 2 < bytes.len()
            && let Ok(value) = u8::from_str_radix(&text[index + 1..index + 3], 16)
        {
            out.push(value);
            index += 3;
            continue;
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugs() {
        assert_eq!(slug("Decisões (ADRs)"), "decisoes-adrs");
        assert_eq!(slug("ADR-001: Rust + GPUI"), "adr-001-rust-gpui");
        assert_eq!(slug("  "), "pagina");
        assert_eq!(slug("🚀"), "pagina");
    }

    #[test]
    fn names_do_not_repeat() {
        let mut names = NameSet::default();
        assert_eq!(names.claim("notas"), "notas");
        assert_eq!(names.claim("notas"), "notas-2");
        assert_eq!(names.claim("notas"), "notas-3");
    }

    #[test]
    fn relative_links_between_files() {
        let link = |from: &str, to: &str| relative_link(Path::new(from), Path::new(to));
        assert_eq!(link("guia.md", "assets/ab/x.png"), "assets/ab/x.png");
        assert_eq!(
            link("guia/adrs/adr.md", "assets/x.png"),
            "../../assets/x.png"
        );
        assert_eq!(link("guia/visao.md", "guia/adrs.md"), "adrs.md");
        assert_eq!(link("a/b.md", "c d.md"), "../c%20d.md");
    }

    #[test]
    fn decodes_percent_escapes() {
        assert_eq!(percent_decode("Minha%20P%C3%A1gina.md"), "Minha Página.md");
        assert_eq!(percent_decode("100%"), "100%");
    }
}
