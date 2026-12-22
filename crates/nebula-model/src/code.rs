//! Linguagens dos blocos de código: a lista do seletor e a detecção ao colar.

/// Uma linguagem: o id guardado no bloco (o nome do highlighter) e o rótulo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CodeLanguage {
    pub id: &'static str,
    pub label: &'static str,
}

const fn lang(id: &'static str, label: &'static str) -> CodeLanguage {
    CodeLanguage { id, label }
}

/// As linguagens do seletor, as mais usadas em documentação primeiro.
pub const LANGUAGES: &[CodeLanguage] = &[
    lang("", "Texto"),
    lang("rust", "Rust"),
    lang("python", "Python"),
    lang("typescript", "TypeScript"),
    lang("tsx", "TSX"),
    lang("javascript", "JavaScript"),
    lang("go", "Go"),
    lang("bash", "Bash"),
    lang("sql", "SQL"),
    lang("json", "JSON"),
    lang("yaml", "YAML"),
    lang("toml", "TOML"),
    lang("html", "HTML"),
    lang("css", "CSS"),
    lang("dockerfile", "Dockerfile"),
    lang("c", "C"),
    lang("cpp", "C++"),
    lang("java", "Java"),
    lang("markdown", "Markdown"),
    lang("diff", "Diff"),
    lang("mermaid", "Diagrama (Mermaid)"),
];

/// Rótulo da linguagem `id` (ou o próprio id, se for outra).
pub fn language_label(id: &str) -> &str {
    let id = normalize_language(id);
    LANGUAGES
        .iter()
        .find(|language| language.id == id)
        .map_or(id, |language| language.label)
}

/// Apelidos comuns (de cercas Markdown) para o id da lista.
pub fn normalize_language(id: &str) -> &str {
    match id.trim() {
        "rs" => "rust",
        "py" | "python3" => "python",
        "ts" => "typescript",
        "js" | "jsx" | "node" => "javascript",
        "sh" | "shell" | "zsh" | "console" => "bash",
        "yml" => "yaml",
        "golang" => "go",
        "c++" | "cc" | "hpp" => "cpp",
        "md" => "markdown",
        "Dockerfile" | "docker" => "dockerfile",
        "text" | "txt" | "plain" | "plaintext" => "",
        other => other,
    }
}

/// Tenta descobrir a linguagem de um trecho de código colado. Heurística:
/// procura marcas fortes de cada linguagem e fica com a que somar mais.
pub fn detect_language(code: &str) -> Option<&'static str> {
    let text = code.trim();
    if text.is_empty() {
        return None;
    }
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    let starts = |prefix: &str| lines.iter().filter(|line| line.starts_with(prefix)).count();
    let has = |needle: &str| text.contains(needle);
    let first = lines[0];

    if first.starts_with("#!") {
        if first.contains("python") {
            return Some("python");
        }
        if first.contains("node") {
            return Some("javascript");
        }
        if first.contains("sh") {
            return Some("bash");
        }
    }
    if (text.starts_with('{') || text.starts_with('['))
        && (has("\":") || text.starts_with("[]") || text.starts_with("{}"))
        && !has(";")
    {
        return Some("json");
    }
    if first.starts_with("<!DOCTYPE") || first.starts_with("<html") {
        return Some("html");
    }
    if lines
        .iter()
        .any(|line| line.starts_with("diff --git") || line.starts_with("@@ "))
    {
        return Some("diff");
    }

    let upper = text.to_uppercase();
    let mut scores: Vec<(&'static str, usize)> = vec![
        (
            "rust",
            3 * (starts("fn ") + starts("pub fn ") + starts("impl ") + starts("use crate::"))
                + 2 * (has("let mut ") as usize + has("::") as usize + has("-> ") as usize)
                + has("println!") as usize * 3
                + has("#[derive") as usize * 3,
        ),
        (
            "python",
            3 * (starts("def ") + starts("class ") + starts("from ") + starts("elif "))
                + 2 * (starts("import ") + has("self.") as usize + has("print(") as usize)
                + lines.iter().filter(|line| line.ends_with(':')).count(),
        ),
        (
            "typescript",
            3 * (starts("interface ") + starts("type ") + starts("export interface "))
                + 2 * (has(": string") as usize + has(": number") as usize)
                + has("=> ") as usize,
        ),
        (
            "javascript",
            2 * (starts("const ") + starts("function ") + starts("export ") + starts("import "))
                + has("=> ") as usize
                + has("console.log") as usize * 2
                + has("require(") as usize * 2,
        ),
        (
            "go",
            4 * starts("package ")
                + 3 * starts("func ")
                + 2 * has(":= ") as usize
                + has("fmt.") as usize * 2,
        ),
        (
            "bash",
            2 * (starts("$ ")
                + starts("sudo ")
                + starts("echo ")
                + starts("export ")
                + starts("cd "))
                + starts("apt")
                + starts("brew ")
                + starts("cargo ")
                + starts("npm ")
                + starts("git ")
                + has(" && ") as usize
                + has(" | ") as usize,
        ),
        (
            "sql",
            3 * (upper.contains("SELECT ") as usize + upper.contains("CREATE TABLE") as usize)
                + 2 * (upper.contains(" FROM ") as usize
                    + upper.contains("INSERT INTO") as usize
                    + upper.contains(" WHERE ") as usize),
        ),
        (
            "yaml",
            lines
                .iter()
                .filter(|line| {
                    let key = line.split(": ").next().unwrap_or_default();
                    (line.ends_with(':') || line.contains(": "))
                        && !line.contains('(')
                        && !line.contains('{')
                        && !key.contains(' ')
                })
                .count()
                + starts("- ")
                + 3 * starts("---"),
        ),
        (
            "toml",
            3 * lines
                .iter()
                .filter(|line| line.starts_with('[') && line.ends_with(']'))
                .count()
                + lines.iter().filter(|line| line.contains(" = ")).count(),
        ),
        (
            "css",
            2 * lines
                .iter()
                .filter(|line| line.ends_with('{') && !line.contains('('))
                .count()
                + lines
                    .iter()
                    .filter(|line| line.contains(": ") && line.ends_with(';'))
                    .count(),
        ),
        (
            "html",
            3 * (has("</div>") as usize + has("<div") as usize + has("</") as usize),
        ),
        (
            "dockerfile",
            3 * (starts("FROM ")
                + starts("RUN ")
                + starts("WORKDIR ")
                + starts("COPY ")
                + starts("CMD ")),
        ),
    ];
    // Ordenação estável: num empate fica a que vem antes (TypeScript antes de
    // JavaScript, por exemplo).
    scores.sort_by_key(|(_, score)| std::cmp::Reverse(*score));
    let (best, score) = scores[0];
    (score >= 3).then_some(best)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_common_languages() {
        let cases = [
            (
                "rust",
                "fn main() {\n    let mut x = 1;\n    println!(\"{x}\");\n}",
            ),
            (
                "python",
                "def soma(a, b):\n    return a + b\n\nprint(soma(1, 2))",
            ),
            (
                "typescript",
                "interface User {\n  name: string;\n  age: number;\n}",
            ),
            ("javascript", "const x = require('fs');\nconsole.log(x);"),
            (
                "go",
                "package main\n\nfunc main() {\n\tx := 1\n\tfmt.Println(x)\n}",
            ),
            (
                "bash",
                "sudo apt-get update && sudo apt-get install -y git\ncd repo",
            ),
            ("sql", "SELECT id, name FROM users WHERE active = 1;"),
            ("json", "{\n  \"name\": \"nebula\",\n  \"version\": 1\n}"),
            (
                "yaml",
                "name: CI\non:\n  push:\n    branches: [main]\njobs:\n  build:\n    runs-on: ubuntu",
            ),
            ("toml", "[package]\nname = \"nebula\"\nversion = \"0.1.0\""),
            ("css", ".page {\n  color: red;\n  margin: 0;\n}"),
            ("html", "<div class=\"x\">\n  <p>oi</p>\n</div>"),
            (
                "dockerfile",
                "FROM rust:1.80\nWORKDIR /app\nCOPY . .\nRUN cargo build",
            ),
            ("diff", "diff --git a/x b/x\n@@ -1 +1 @@\n-a\n+b"),
            ("bash", "#!/bin/bash\nset -e"),
        ];
        for (expected, code) in cases {
            assert_eq!(detect_language(code), Some(expected), "{code}");
        }
    }

    #[test]
    fn plain_text_is_not_guessed() {
        assert_eq!(detect_language(""), None);
        assert_eq!(detect_language("só uma frase qualquer"), None);
    }

    #[test]
    fn aliases_and_labels() {
        assert_eq!(normalize_language("rs"), "rust");
        assert_eq!(normalize_language("yml"), "yaml");
        assert_eq!(normalize_language("txt"), "");
        assert_eq!(language_label("sh"), "Bash");
        assert_eq!(language_label(""), "Texto");
        assert_eq!(language_label("elixir"), "elixir");
    }
}
