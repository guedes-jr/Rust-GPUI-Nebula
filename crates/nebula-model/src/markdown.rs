//! Markdown dos blocos: para copiar e colar entre o Nebula e outros apps (e,
//! na Fase 6, importar e exportar arquivos).
//!
//! Cobre o que os blocos representam: títulos 1–3, listas (com indentação de
//! dois espaços por nível), tarefas, citações, destaques (`> 💡` e os alertas do
//! GitHub, `> [!TIP]`), sumário (`[TOC]`), código
//! cercado por ```` ``` ```` com linguagem, divisórias e, no texto, `**`, `*`,
//! `` ` ``, `~~` e `[texto](url)`.

use crate::{
    block::{Block, BlockKind, MAX_INDENT, Tone},
    marks::{Marks, Span},
    table::TableSetup,
};

/// Um bloco lido de Markdown, ainda fora de um documento.
#[derive(Clone, Debug, PartialEq)]
pub struct ParsedBlock {
    pub kind: BlockKind,
    pub indent: u8,
    pub text: String,
    pub spans: Vec<Span>,
    pub checked: bool,
    /// Toggle: tamanho de título (1 a 3); 0 é o texto comum.
    pub level: u8,
    pub lang: String,
    /// Destaque: dica, aviso…
    pub tone: Tone,
    /// Imagem ou anexo apontando para `assets/<id>`.
    pub asset: String,
    pub file_name: String,
    /// Código: `title="…"` da cerca.
    pub filename: String,
    /// Tabela: células, linha a linha (a primeira é o cabeçalho).
    pub cells: Vec<Vec<String>>,
    /// Tabela: tipos de coluna, filtro, ordem e visão, se não for só texto.
    pub table: Option<TableSetup>,
}

impl ParsedBlock {
    /// Um bloco de tabela com estas células.
    pub fn table(cells: Vec<Vec<String>>) -> Self {
        let mut block = Self::new(BlockKind::Table, 0, "");
        block.cells = cells;
        block
    }

    fn new(kind: BlockKind, indent: u8, text: &str) -> Self {
        let (text, spans) = parse_inline(text);
        Self {
            kind,
            indent,
            text,
            spans,
            checked: false,
            level: 0,
            lang: String::new(),
            tone: Tone::Note,
            asset: String::new(),
            file_name: String::new(),
            filename: String::new(),
            cells: Vec::new(),
            table: None,
        }
    }
}

/// Caminho, no Markdown, dos arquivos da biblioteca de assets.
pub const ASSETS_PREFIX: &str = "assets/";

// Escrita

/// Os blocos como Markdown.
pub fn to_markdown(blocks: &[Block]) -> String {
    let mut out = Vec::new();
    let mut counters: Vec<u32> = Vec::new();
    // Toggles abertos (nível de cada um): os filhos ficam dentro do <details>.
    let mut toggles: Vec<u8> = Vec::new();
    for block in blocks {
        while toggles.last().is_some_and(|level| *level >= block.indent) {
            toggles.pop();
            out.push(String::new());
            out.push("</details>".into());
        }
        // Dentro de um toggle a indentação conta a partir dele.
        let level = block.indent.saturating_sub(toggles.len() as u8) as usize;
        let pad = "  ".repeat(level);
        let text = inline_to_markdown(&block.text, &block.spans);
        let line = match block.kind {
            BlockKind::Paragraph => text,
            BlockKind::Heading1 => format!("# {text}"),
            BlockKind::Heading2 => format!("## {text}"),
            BlockKind::Heading3 => format!("### {text}"),
            BlockKind::Bullet => format!("{pad}- {text}"),
            BlockKind::Numbered => {
                counters.truncate(level + 1);
                counters.resize(level + 1, 0);
                counters[level] += 1;
                format!("{pad}{}. {text}", counters[level])
            }
            BlockKind::Todo => {
                format!("{pad}- [{}] {text}", if block.checked { "x" } else { " " })
            }
            BlockKind::Quote => quote(&text, ""),
            BlockKind::Callout => match alert(block.tone) {
                Some(alert) => quote(&format!("[!{alert}]\n{text}"), ""),
                None => quote(&text, "💡 "),
            },
            BlockKind::Code => {
                let title = if block.filename.is_empty() {
                    String::new()
                } else {
                    format!(" title=\"{}\"", block.filename.replace('"', "'"))
                };
                format!("```{}{title}\n{}\n```", block.lang, block.text)
            }
            BlockKind::Divider => "---".into(),
            BlockKind::Toc => "[TOC]".into(),
            BlockKind::Image => format!("![{}]({ASSETS_PREFIX}{})", block.text, block.asset),
            BlockKind::File => format!("[{}]({ASSETS_PREFIX}{})", block.file_name, block.asset),
            BlockKind::Table => {
                let table = table_markdown(&block.cells);
                match setup_comment(&block.table) {
                    Some(comment) => format!("{comment}\n{table}"),
                    None => table,
                }
            }
            BlockKind::Toggle => {
                toggles.push(block.indent);
                let text = match block.level {
                    0 => text,
                    level => format!("<h{level}>{text}</h{level}>"),
                };
                format!(
                    "<details{}><summary>{text}</summary>\n",
                    if block.collapsed { "" } else { " open" }
                )
            }
        };
        if block.kind != BlockKind::Numbered {
            counters.truncate(level);
        }
        // Sem a linha vazia, duas citações seguidas viram uma só.
        let quoted = matches!(block.kind, BlockKind::Quote | BlockKind::Callout);
        if quoted && out.last().is_some_and(|last| last.starts_with('>')) {
            out.push(String::new());
        }
        out.push(line);
    }
    for _ in toggles {
        out.push(String::new());
        out.push("</details>".into());
    }
    out.join("\n")
}

/// `<h2>Título</h2>` num resumo: o nível e o texto. Sem a tag, nível 0.
fn heading_tag(summary: &str) -> (u8, &str) {
    (1..=3)
        .find_map(|level| {
            let text = summary
                .strip_prefix(&format!("<h{level}>"))?
                .strip_suffix(&format!("</h{level}>"))?;
            Some((level, text.trim()))
        })
        .unwrap_or((0, summary))
}

/// Antes de uma tabela com tipos de coluna ou outra visão: um comentário, que
/// os outros apps não mostram, para o Nebula ler tudo de volta.
const SETUP_PREFIX: &str = "<!-- nebula:table ";

fn setup_comment(setup: &TableSetup) -> Option<String> {
    if setup.is_plain() {
        return None;
    }
    // Um `-->` dentro de uma opção fecharia o comentário.
    let json = serde_json::to_string(setup).ok()?.replace('>', "\\u003e");
    Some(format!("{SETUP_PREFIX}{json} -->"))
}

fn parse_setup(line: &str) -> Option<TableSetup> {
    let json = line.strip_prefix(SETUP_PREFIX)?.strip_suffix("-->")?;
    serde_json::from_str(json.trim()).ok()
}

/// Tabela GFM: cabeçalho, separador e as outras linhas. `|` nas células vira `\|`.
fn table_markdown(cells: &[Vec<String>]) -> String {
    let width = cells.iter().map(Vec::len).max().unwrap_or(1).max(1);
    let line = |row: &[String]| {
        let mut parts: Vec<String> = row
            .iter()
            .map(|cell| cell.replace('|', "\\|").replace('\n', " "))
            .collect();
        parts.resize(width, String::new());
        format!("| {} |", parts.join(" | "))
    };
    let mut lines = Vec::new();
    let empty = vec![String::new(); width];
    let header = cells.first().unwrap_or(&empty);
    lines.push(line(header));
    lines.push(format!("|{}|", vec![" --- "; width].join("|")));
    for row in cells.iter().skip(1) {
        lines.push(line(row));
    }
    lines.join("\n")
}

/// `|---|:---:|` (a linha que separa o cabeçalho numa tabela GFM).
fn is_table_separator(line: &str) -> bool {
    let inner = line.trim().trim_start_matches('|').trim_end_matches('|');
    !inner.is_empty()
        && inner.split('|').all(|part| {
            let part = part.trim();
            part.contains('-') && part.chars().all(|c| c == '-' || c == ':')
        })
}

/// As células de uma linha `| a | b |`, com `\|` de volta a `|`.
fn table_cells(line: &str) -> Vec<String> {
    let inner = line.trim();
    let inner = inner.strip_prefix('|').unwrap_or(inner);
    let inner = inner.strip_suffix('|').unwrap_or(inner);
    let mut cells = Vec::new();
    let mut current = String::new();
    let mut chars = inner.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' if chars.peek() == Some(&'|') => {
                current.push('|');
                chars.next();
            }
            '|' => cells.push(std::mem::take(&mut current).trim().to_string()),
            other => current.push(other),
        }
    }
    cells.push(current.trim().to_string());
    cells
}

/// O alerta do GitHub que corresponde a um tipo de destaque.
fn alert(tone: Tone) -> Option<&'static str> {
    match tone {
        Tone::Note => None,
        Tone::Info => Some("NOTE"),
        Tone::Tip => Some("TIP"),
        Tone::Warning => Some("WARNING"),
        Tone::Danger => Some("CAUTION"),
    }
}

/// O tipo de um destaque pela primeira linha da citação: `[!TIP]`.
fn alert_tone(line: &str) -> Option<Tone> {
    let name = line.trim().strip_prefix("[!")?.strip_suffix(']')?;
    match name.to_ascii_uppercase().as_str() {
        "NOTE" | "INFO" | "IMPORTANT" => Some(Tone::Info),
        "TIP" => Some(Tone::Tip),
        "WARNING" => Some(Tone::Warning),
        "CAUTION" | "DANGER" => Some(Tone::Danger),
        _ => None,
    }
}

fn quote(text: &str, prefix: &str) -> String {
    text.lines()
        .enumerate()
        .map(|(index, line)| format!("> {}{line}", if index == 0 { prefix } else { "" }))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Texto com os delimitadores das marcas. Cada trecho é escrito com as marcas
/// dele, abrindo e fechando em ordem fixa.
fn inline_to_markdown(text: &str, spans: &[Span]) -> String {
    let mut out = String::with_capacity(text.len() + spans.len() * 4);
    let mut position = 0;
    for span in spans {
        if span.range.start < position || span.range.end > text.len() {
            continue;
        }
        out.push_str(&text[position..span.range.start]);
        let inner = &text[span.range.clone()];
        let marks = &span.marks;
        let mut piece = inner.to_string();
        if marks.code {
            piece = format!("`{piece}`");
        }
        if marks.strike {
            piece = format!("~~{piece}~~");
        }
        if marks.italic {
            piece = format!("*{piece}*");
        }
        if marks.bold {
            piece = format!("**{piece}**");
        }
        if let Some(url) = &marks.link {
            piece = format!("[{piece}]({url})");
        }
        out.push_str(&piece);
        position = span.range.end;
    }
    out.push_str(&text[position.min(text.len())..]);
    out
}

// Leitura

/// Lê Markdown como blocos. Linhas em branco separam parágrafos e não viram
/// blocos.
pub fn parse_markdown(text: &str) -> Vec<ParsedBlock> {
    let mut blocks: Vec<ParsedBlock> = Vec::new();
    let mut lines = text.lines().peekable();
    // Toggles (<details>) abertos: o que vem dentro fica um nível abaixo.
    let mut depth: u8 = 0;
    let mut start = 0;
    // A configuração da tabela que vem logo abaixo.
    let mut setup: Option<TableSetup> = None;
    while let Some(raw) = lines.next() {
        // O que entrou na volta anterior ganha a profundidade dos toggles.
        for block in &mut blocks[start..] {
            block.indent = (block.indent + depth).min(MAX_INDENT);
        }
        start = blocks.len();
        let line = raw.trim_end();
        let trimmed = line.trim_start();
        if trimmed.is_empty() {
            continue;
        }

        if trimmed.starts_with("<details") {
            let open = trimmed.contains(" open");
            // O resumo costuma vir na mesma linha; se não, na seguinte.
            let mut summary_line = trimmed.to_string();
            if !summary_line.contains("<summary>")
                && let Some(next) = lines.next()
            {
                summary_line = next.trim().to_string();
            }
            let summary = summary_line
                .split_once("<summary>")
                .map(|(_, rest)| rest.split("</summary>").next().unwrap_or(rest))
                .unwrap_or("")
                .trim();
            let (level, summary) = heading_tag(summary);
            let mut block = ParsedBlock::new(BlockKind::Toggle, 0, summary);
            block.level = level;
            block.checked = !open;
            blocks.push(block);
            for block in &mut blocks[start..] {
                block.indent = (block.indent + depth).min(MAX_INDENT);
            }
            start = blocks.len();
            depth = depth.saturating_add(1);
            continue;
        }
        if trimmed == "</details>" {
            depth = depth.saturating_sub(1);
            continue;
        }

        if trimmed.starts_with(SETUP_PREFIX) {
            setup = parse_setup(trimmed);
            continue;
        }

        if let Some(info) = trimmed.strip_prefix("```") {
            // "rust title=\"src/main.rs\"": linguagem e nome do arquivo.
            let (lang, filename) = match info.split_once("title=") {
                Some((lang, title)) => (
                    lang.trim(),
                    title
                        .trim()
                        .trim_matches(|c| c == '"' || c == '\'')
                        .to_string(),
                ),
                None => (info.trim(), String::new()),
            };
            // Numa lista, a cerca e o código têm o recuo do item: ele sai.
            let margin = line.len() - line.trim_start().len();
            let mut code = Vec::new();
            for next in lines.by_ref() {
                if next.trim_start().starts_with("```") {
                    break;
                }
                let indent = next.len() - next.trim_start_matches([' ', '\t']).len();
                code.push(&next[indent.min(margin)..]);
            }
            blocks.push(ParsedBlock {
                kind: BlockKind::Code,
                indent: 0,
                text: code.join("\n"),
                spans: Vec::new(),
                checked: false,
                lang: crate::code::normalize_language(lang).to_string(),
                level: 0,
                tone: Tone::Note,
                asset: String::new(),
                file_name: String::new(),
                filename,
                cells: Vec::new(),
                table: None,
            });
            continue;
        }

        // Tabela: uma linha com | seguida do separador |---|.
        if trimmed.starts_with('|') && lines.peek().is_some_and(|next| is_table_separator(next)) {
            lines.next();
            let mut cells = vec![table_cells(trimmed)];
            while let Some(next) = lines.peek().map(|line| line.trim())
                && next.starts_with('|')
            {
                cells.push(table_cells(next));
                lines.next();
            }
            let mut block = ParsedBlock::new(BlockKind::Table, 0, "");
            block.cells = cells;
            block.table = setup.take();
            blocks.push(block);
            continue;
        }

        if matches!(trimmed, "---" | "***" | "___") {
            blocks.push(ParsedBlock::new(BlockKind::Divider, 0, ""));
            continue;
        }

        if matches!(trimmed, "[TOC]" | "[toc]" | "[[_TOC_]]") {
            blocks.push(ParsedBlock::new(BlockKind::Toc, 0, ""));
            continue;
        }

        if let Some(rest) = trimmed.strip_prefix('>') {
            // Citações seguidas viram um bloco só, com quebras de linha.
            let mut quoted = vec![rest.strip_prefix(' ').unwrap_or(rest).to_string()];
            while let Some(next) = lines.peek().map(|line| line.trim_start()) {
                let Some(more) = next.strip_prefix('>') else {
                    break;
                };
                // Um alerta começa outro bloco.
                if alert_tone(more).is_some() {
                    break;
                }
                quoted.push(more.strip_prefix(' ').unwrap_or(more).to_string());
                lines.next();
            }
            let joined = quoted.join("\n");
            let (first, rest) = joined.split_once('\n').unwrap_or((&joined, ""));
            if let Some(tone) = alert_tone(first) {
                let mut block = ParsedBlock::new(BlockKind::Callout, 0, rest);
                block.tone = tone;
                blocks.push(block);
                continue;
            }
            let (kind, body) = match joined.strip_prefix("💡") {
                Some(body) => (BlockKind::Callout, body.trim_start().to_string()),
                None => (BlockKind::Quote, joined),
            };
            blocks.push(ParsedBlock::new(kind, 0, &body));
            continue;
        }

        let spaces = line.len() - trimmed.len();
        let indent = ((spaces / 2) as u8).min(MAX_INDENT);
        blocks.push(parse_line(trimmed, indent));
    }
    for block in &mut blocks[start..] {
        block.indent = (block.indent + depth).min(MAX_INDENT);
    }
    blocks
}

/// `![legenda](assets/id)` ou `[nome](assets/id)` sozinhos na linha.
fn parse_asset(line: &str) -> Option<ParsedBlock> {
    let (image, rest) = match line.strip_prefix('!') {
        Some(rest) => (true, rest),
        None => (false, line),
    };
    let inner = rest.strip_prefix('[')?;
    let (label, target) = inner.split_once("](")?;
    let id = target.strip_suffix(')')?.strip_prefix(ASSETS_PREFIX)?;
    if id.is_empty() || id.contains(['/', ' ']) {
        return None;
    }
    let mut block = ParsedBlock::new(
        if image {
            BlockKind::Image
        } else {
            BlockKind::File
        },
        0,
        if image { label } else { "" },
    );
    block.asset = id.to_string();
    if !image {
        block.file_name = label.to_string();
    }
    Some(block)
}

fn parse_line(line: &str, indent: u8) -> ParsedBlock {
    if let Some(block) = parse_asset(line) {
        return block;
    }
    for (prefix, kind) in [
        ("### ", BlockKind::Heading3),
        ("## ", BlockKind::Heading2),
        ("# ", BlockKind::Heading1),
    ] {
        if let Some(rest) = line.strip_prefix(prefix) {
            return ParsedBlock::new(kind, 0, rest);
        }
    }
    for bullet in ["- ", "* ", "+ "] {
        if let Some(rest) = line.strip_prefix(bullet) {
            for (box_, checked) in [("[ ] ", false), ("[x] ", true), ("[X] ", true)] {
                if let Some(task) = rest.strip_prefix(box_) {
                    let mut block = ParsedBlock::new(BlockKind::Todo, indent, task);
                    block.checked = checked;
                    return block;
                }
            }
            return ParsedBlock::new(BlockKind::Bullet, indent, rest);
        }
    }
    let digits = line.chars().take_while(char::is_ascii_digit).count();
    if digits > 0
        && let Some(rest) = line[digits..]
            .strip_prefix(". ")
            .or_else(|| line[digits..].strip_prefix(") "))
    {
        return ParsedBlock::new(BlockKind::Numbered, indent, rest);
    }
    ParsedBlock::new(BlockKind::Paragraph, 0, line)
}

/// Lê texto colado: Markdown vira blocos; código sem cercas (de um editor ou
/// terminal) vira um bloco de código só, com a indentação intacta e a
/// linguagem detectada.
pub fn parse_pasted(text: &str) -> Vec<ParsedBlock> {
    let blocks = parse_markdown(text);
    let only_paragraphs = blocks
        .iter()
        .all(|block| block.kind == BlockKind::Paragraph);
    if only_paragraphs
        && blocks.len() > 1
        && let Some(lang) = crate::code::detect_language(text)
    {
        let code = text.trim_matches('\n').trim_end();
        return vec![ParsedBlock {
            kind: BlockKind::Code,
            indent: 0,
            text: code.to_string(),
            spans: Vec::new(),
            checked: false,
            level: 0,
            tone: Tone::Note,
            lang: lang.to_string(),
            asset: String::new(),
            file_name: String::new(),
            filename: String::new(),
            cells: Vec::new(),
            table: None,
        }];
    }
    blocks
}

/// Texto puro e trechos formatados de uma linha com marcas Markdown.
pub fn parse_inline(source: &str) -> (String, Vec<Span>) {
    let mut text = String::with_capacity(source.len());
    let mut spans: Vec<Span> = Vec::new();
    parse_into(source, &Marks::default(), &mut text, &mut spans);
    (text, spans)
}

fn push_text(text: &mut String, spans: &mut Vec<Span>, piece: &str, marks: &Marks) {
    if piece.is_empty() {
        return;
    }
    let start = text.len();
    text.push_str(piece);
    if marks.is_plain() {
        return;
    }
    match spans.last_mut() {
        Some(last) if last.range.end == start && last.marks == *marks => {
            last.range.end = text.len()
        }
        _ => spans.push(Span {
            range: start..text.len(),
            marks: marks.clone(),
        }),
    }
}

fn parse_into(source: &str, marks: &Marks, text: &mut String, spans: &mut Vec<Span>) {
    let mut rest = source;
    while !rest.is_empty() {
        // Próximo delimitador que abre e fecha.
        let found = find_markup(rest);
        let Some((start, open_len, inner, close_end, apply)) = found else {
            push_text(text, spans, rest, marks);
            return;
        };
        push_text(text, spans, &rest[..start], marks);
        let mut inner_marks = marks.clone();
        apply(&mut inner_marks);
        let inner_source = &rest[start + open_len..start + open_len + inner];
        if inner_marks.code {
            // Dentro de código o texto é literal.
            push_text(text, spans, inner_source, &inner_marks);
        } else {
            parse_into(inner_source, &inner_marks, text, spans);
        }
        rest = &rest[close_end..];
    }
}

type Apply = Box<dyn Fn(&mut Marks)>;

/// O primeiro trecho marcado em `source`: (início, tamanho da abertura,
/// tamanho do conteúdo, fim do fechamento, o que ele liga).
fn find_markup(source: &str) -> Option<(usize, usize, usize, usize, Apply)> {
    let mut best: Option<(usize, usize, usize, usize, Apply)> = None;
    let mut consider = |candidate: Option<(usize, usize, usize, usize, Apply)>| {
        if let Some(candidate) = candidate
            && best.as_ref().is_none_or(|best| candidate.0 < best.0)
        {
            best = Some(candidate);
        }
    };

    for (delimiter, apply) in [
        ("**", (|m: &mut Marks| m.bold = true) as fn(&mut Marks)),
        ("~~", |m: &mut Marks| m.strike = true),
        ("`", |m: &mut Marks| m.code = true),
        ("*", |m: &mut Marks| m.italic = true),
        ("_", |m: &mut Marks| m.italic = true),
    ] {
        consider(delimited(source, delimiter).map(|(start, inner)| {
            let len = delimiter.len();
            (
                start,
                len,
                inner,
                start + len + inner + len,
                Box::new(apply) as Apply,
            )
        }));
    }
    consider(link(source));
    best
}

/// `delimitador conteúdo delimitador`, com o conteúdo sem espaço nas bordas.
fn delimited(source: &str, delimiter: &str) -> Option<(usize, usize)> {
    let mut search = 0;
    while let Some(found) = source[search..].find(delimiter) {
        let start = search + found;
        let after = start + delimiter.len();
        search = after;
        // "*" não começa dentro de "**"; "_" só no começo de palavra.
        if delimiter == "*" && (source[after..].starts_with('*') || source[..start].ends_with('*'))
        {
            continue;
        }
        if delimiter == "_"
            && source[..start]
                .chars()
                .next_back()
                .is_some_and(char::is_alphanumeric)
        {
            continue;
        }
        let mut close = source[after..].find(delimiter)?;
        // Em "***" o "**" fecha no fim: "**a *b***" é negrito com itálico dentro.
        if delimiter == "**" {
            while source[after + close + delimiter.len()..].starts_with('*') {
                close += 1;
            }
        }
        let inner = &source[after..after + close];
        if inner.is_empty() || inner.starts_with(' ') || inner.ends_with(' ') {
            continue;
        }
        return Some((start, close));
    }
    None
}

fn link(source: &str) -> Option<(usize, usize, usize, usize, Apply)> {
    let start = source.find('[')?;
    let label_end = start + 1 + source[start + 1..].find("](")?;
    let url_start = label_end + 2;
    let url_end = url_start + source[url_start..].find(')')?;
    let url = source[url_start..url_end].trim().to_string();
    if url.is_empty() || label_end == start + 1 {
        return None;
    }
    let inner = label_end - start - 1;
    // O texto do link é [rótulo]; o "](url)" inteiro é o fechamento.
    Some((
        start,
        1,
        inner,
        url_end + 1,
        Box::new(move |marks: &mut Marks| marks.link = Some(url.clone())),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PageDoc;

    fn kinds(blocks: &[ParsedBlock]) -> Vec<(BlockKind, u8, &str)> {
        blocks
            .iter()
            .map(|block| (block.kind, block.indent, block.text.as_str()))
            .collect()
    }

    #[test]
    fn parses_block_structure() {
        let blocks = parse_markdown(
            "# Guia\n\nTexto inicial.\n\n## Passos\n1. instalar\n2. rodar\n   - detalhe\n- [ ] testar\n- [x] feito\n> nota\n> continua\n> 💡 dica\n---\n```rust\nfn main() {}\n\nlet x = 1;\n```\n",
        );
        assert_eq!(
            kinds(&blocks),
            [
                (BlockKind::Heading1, 0, "Guia"),
                (BlockKind::Paragraph, 0, "Texto inicial."),
                (BlockKind::Heading2, 0, "Passos"),
                (BlockKind::Numbered, 0, "instalar"),
                (BlockKind::Numbered, 0, "rodar"),
                (BlockKind::Bullet, 1, "detalhe"),
                (BlockKind::Todo, 0, "testar"),
                (BlockKind::Todo, 0, "feito"),
                (BlockKind::Quote, 0, "nota\ncontinua\n💡 dica"),
                (BlockKind::Divider, 0, ""),
                (BlockKind::Code, 0, "fn main() {}\n\nlet x = 1;"),
            ]
        );
        assert!(!blocks[6].checked && blocks[7].checked);
        assert_eq!(blocks[10].lang, "rust");
    }

    #[test]
    fn callout_needs_the_bulb_first() {
        let blocks = parse_markdown("> 💡 Atenção ao **cache**");
        assert_eq!(blocks[0].kind, BlockKind::Callout);
        assert_eq!(blocks[0].text, "Atenção ao cache");
        assert!(blocks[0].spans[0].marks.bold);
    }

    #[test]
    fn code_inside_a_list_loses_the_indentation_of_the_item() {
        let source = "- passo\n\n    ```yaml\n    a:\n      b: 1\n\n  curta\n    ```\n";
        let blocks = parse_markdown(source);
        assert_eq!(blocks[1].kind, BlockKind::Code);
        assert_eq!(blocks[1].text, "a:\n  b: 1\n\ncurta");
    }

    #[test]
    fn alerts_and_the_outline_survive_markdown() {
        let source =
            "[TOC]\n> [!TIP]\n> use **cache**\n> sempre\n> [!CAUTION]\n> apaga tudo\n\n> 💡 nota";
        let blocks = parse_markdown(source);
        let found: Vec<_> = blocks
            .iter()
            .map(|block| (block.kind, block.tone, block.text.as_str()))
            .collect();
        assert_eq!(
            found,
            [
                (BlockKind::Toc, Tone::Note, ""),
                (BlockKind::Callout, Tone::Tip, "use cache\nsempre"),
                (BlockKind::Callout, Tone::Danger, "apaga tudo"),
                (BlockKind::Callout, Tone::Note, "nota"),
            ]
        );
        let doc = crate::PageDoc::from_parsed(&blocks);
        assert_eq!(parse_markdown(&to_markdown(&doc.blocks())), blocks);
    }

    #[test]
    fn parses_inline_marks() {
        let (text, spans) =
            parse_inline("use **cargo** e `ls *.rs`, *não* ~~make~~, veja [a doc](https://x.dev)");
        assert_eq!(text, "use cargo e ls *.rs, não make, veja a doc");
        let marked: Vec<(&str, Marks)> = spans
            .iter()
            .map(|span| (&text[span.range.clone()], span.marks.clone()))
            .collect();
        assert_eq!(marked[0].0, "cargo");
        assert!(marked[0].1.bold);
        assert_eq!(marked[1].0, "ls *.rs");
        assert!(marked[1].1.code, "dentro de código é literal");
        assert!(marked[2].1.italic && marked[3].1.strike);
        assert_eq!(marked[4].0, "a doc");
        assert_eq!(marked[4].1.link.as_deref(), Some("https://x.dev"));
    }

    #[test]
    fn nested_marks_combine() {
        let (text, spans) = parse_inline("**muito *importante***");
        assert_eq!(text, "muito importante");
        assert!(
            spans
                .iter()
                .any(|span| span.marks.bold && span.marks.italic)
        );
    }

    #[test]
    fn plain_text_is_left_alone() {
        assert_eq!(
            parse_inline("2 * 3 * 4 e snake_case_x"),
            ("2 * 3 * 4 e snake_case_x".into(), vec![])
        );
        assert_eq!(parse_inline("[sem link] (x)").1, vec![]);
    }

    #[test]
    fn pasted_code_becomes_one_code_block() {
        let code = "fn main() {\n    let x = 1;\n    println!(\"{x}\");\n}\n";
        let blocks = parse_pasted(code);
        assert_eq!(blocks.len(), 1);
        assert_eq!(
            (blocks[0].kind, blocks[0].lang.as_str()),
            (BlockKind::Code, "rust")
        );
        assert_eq!(blocks[0].text, code.trim_end(), "indentação intacta");
        // Prosa e Markdown continuam como antes.
        assert_eq!(parse_pasted("Uma linha.\nOutra linha.").len(), 2);
        assert_eq!(parse_pasted("- a\n- b")[0].kind, BlockKind::Bullet);
    }

    #[test]
    fn images_and_files_round_trip() {
        let source = "![Tela de login](assets/ab12.png)\n[manual.pdf](assets/cd34.pdf)";
        let parsed = parse_markdown(source);
        assert_eq!(parsed[0].kind, BlockKind::Image);
        assert_eq!(
            (parsed[0].asset.as_str(), parsed[0].text.as_str()),
            ("ab12.png", "Tela de login")
        );
        assert_eq!(parsed[1].kind, BlockKind::File);
        assert_eq!(parsed[1].file_name, "manual.pdf");
        let doc = PageDoc::from_parsed(&parsed);
        assert_eq!(to_markdown(&doc.blocks()), source);
        // Imagem de fora da biblioteca não vira bloco de imagem.
        assert_eq!(
            parse_markdown("![x](https://site/x.png)")[0].kind,
            BlockKind::Paragraph
        );
    }

    #[test]
    fn tables_round_trip() {
        let source = "| Serviço | Porta |\n| --- | --- |\n| api | 8080 |\n| a \\| b | 9090 |";
        let parsed = parse_markdown(source);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].kind, BlockKind::Table);
        assert_eq!(parsed[0].cells[2], ["a | b", "9090"], "pipe escapado");
        let doc = PageDoc::from_parsed(&parsed);
        assert_eq!(to_markdown(&doc.blocks()), source);
        // Separador com alinhamento e sem bordas.
        let aligned = parse_markdown("a | b\n:---|---:\n1 | 2");
        assert_eq!(
            aligned[0].kind,
            BlockKind::Paragraph,
            "sem | no começo não é tabela"
        );
        let aligned = parse_markdown("| a | b |\n|:---|---:|\n| 1 | 2 |");
        assert_eq!(aligned[0].cells, [["a", "b"], ["1", "2"]]);
    }

    #[test]
    fn code_filenames_round_trip() {
        let source = "```rust title=\"src/main.rs\"\nfn main() {}\n```";
        let parsed = parse_markdown(source);
        assert_eq!(
            (parsed[0].lang.as_str(), parsed[0].filename.as_str()),
            ("rust", "src/main.rs")
        );
        let doc = PageDoc::from_parsed(&parsed);
        assert_eq!(to_markdown(&doc.blocks()), source);
    }

    #[test]
    fn toggles_round_trip_as_details() {
        let source = "<details open><summary>Detalhes</summary>\n\nTexto dentro\n- item\n  - sub\n\n</details>\nFora";
        let parsed = parse_markdown(source);
        assert_eq!(
            kinds(&parsed),
            [
                (BlockKind::Toggle, 0, "Detalhes"),
                (BlockKind::Paragraph, 1, "Texto dentro"),
                (BlockKind::Bullet, 1, "item"),
                (BlockKind::Bullet, 2, "sub"),
                (BlockKind::Paragraph, 0, "Fora"),
            ]
        );
        let doc = PageDoc::from_parsed(&parsed);
        assert_eq!(to_markdown(&doc.blocks()), source);
        // Fechado: sem "open", e volta recolhido.
        let closed = PageDoc::from_parsed(&parse_markdown(
            "<details><summary>X</summary>\n\ny\n\n</details>",
        ));
        assert!(closed.blocks()[0].collapsed);
    }

    #[test]
    fn toggle_headings_round_trip() {
        let source = "<details open><summary><h2>Processos</h2></summary>\n\ndentro\n\n</details>";
        let doc = PageDoc::from_parsed(&parse_markdown(source));
        let blocks = doc.blocks();
        assert_eq!(blocks[0].text, "Processos");
        assert_eq!(blocks[0].kind, BlockKind::Toggle);
        assert_eq!(blocks[0].heading_level(), Some(2));
        assert_eq!(to_markdown(&blocks), source);
    }

    #[test]
    fn writes_and_reads_back_the_same_blocks() {
        let source = "# Guia\nUm **ponto** com `code` e [link](https://loro.dev).\n- a\n  - b\n1. um\n2. dois\n- [x] feito\n> citação\n> 💡 dica\n---\n```rust\nfn main() {}\n```";
        let parsed = parse_markdown(source);
        let doc = PageDoc::from_parsed(&parsed);
        let markdown = to_markdown(&doc.blocks());
        assert_eq!(markdown, source);
        assert_eq!(parse_markdown(&markdown), parsed);
    }
}
