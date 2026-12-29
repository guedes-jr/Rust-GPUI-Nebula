//! Conteúdo de uma página: uma lista de blocos sobre um documento Loro.
//!
//! A página é uma **lista plana** de blocos, cada um com um nível de
//! indentação. Listas aninhadas (e, depois, os filhos de um toggle) são blocos
//! com indentação maior logo abaixo do pai. Isso deixa o editor simples
//! (seleção, setas e arrastar andam numa lista só) e segue sendo um CRDT: o
//! Loro mescla edições concorrentes quando o sync existir.
//!
//! Esquema no Loro: `blocks` é uma `LoroMovableList` de `LoroMap`, cada um com
//! `id` (texto), `kind` (texto), `indent` (inteiro), `checked` (booleano),
//! `lang` (texto) e `text` (`LoroText`, que depois recebe as marcas inline).
//!
//! As posições de texto são offsets UTF-8 (bytes), como no campo de texto.
//!
//! Colunas (blocos lado a lado) também ficam na lista plana: cada bloco de um
//! grupo de colunas guarda `col_group` (o id do grupo) e `col` (a coluna, da
//! esquerda para a direita). Os blocos de um grupo ficam juntos na lista,
//! primeiro os da coluna 0, depois os da 1… Um grupo com uma coluna só deixa
//! de ser grupo.

mod columns;
mod edit;
mod format;
mod table;

#[cfg(test)]
// Listas de faixas (`[3..8]`) são o resultado esperado, não um `Vec` da faixa.
#[allow(clippy::single_range_in_vec_init)]
mod tests;

use std::{collections::HashSet, fmt};

use loro::{
    Container, ExportMode, LoroDoc, LoroList, LoroMap, LoroMovableList, LoroText, LoroValue,
    UndoManager, ValueOrContainer,
};
use uuid::Uuid;

use crate::{
    markdown::ParsedBlock,
    marks::{self, Mark, Span},
    table::{ChartKind, Column, ColumnKind, TableSetup, TableView},
};

/// Indentação máxima de um bloco.
pub const MAX_INDENT: u8 = 8;
/// Colunas que um grupo aceita, no máximo.
pub const MAX_COLUMNS: usize = 5;
/// Tempo em que edições seguidas viram um passo só de desfazer, em ms.
const UNDO_MERGE_INTERVAL_MS: i64 = 600;

/// Identificador de bloco, estável entre edições e dispositivos.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BlockId(pub Uuid);

impl BlockId {
    pub fn new() -> Self {
        Self(Uuid::now_v7())
    }
}

impl Default for BlockId {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Display for BlockId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// Tipo de bloco.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BlockKind {
    Paragraph,
    Heading1,
    Heading2,
    Heading3,
    Bullet,
    Numbered,
    Todo,
    Quote,
    Callout,
    Code,
    Divider,
    /// Imagem guardada na biblioteca de assets; o texto é a legenda.
    Image,
    /// Anexo (PDF, zip…) guardado na biblioteca de assets.
    File,
    /// Título que recolhe os blocos indentados logo abaixo dele.
    Toggle,
    /// Tabela de texto; a primeira linha é o cabeçalho.
    Table,
    /// Sumário: os títulos da página, montados na hora de mostrar.
    Toc,
}

impl BlockKind {
    pub const ALL: [BlockKind; 16] = [
        BlockKind::Paragraph,
        BlockKind::Heading1,
        BlockKind::Heading2,
        BlockKind::Heading3,
        BlockKind::Bullet,
        BlockKind::Numbered,
        BlockKind::Todo,
        BlockKind::Quote,
        BlockKind::Callout,
        BlockKind::Code,
        BlockKind::Divider,
        BlockKind::Image,
        BlockKind::File,
        BlockKind::Toggle,
        BlockKind::Table,
        BlockKind::Toc,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            BlockKind::Paragraph => "paragraph",
            BlockKind::Heading1 => "h1",
            BlockKind::Heading2 => "h2",
            BlockKind::Heading3 => "h3",
            BlockKind::Bullet => "bullet",
            BlockKind::Numbered => "numbered",
            BlockKind::Todo => "todo",
            BlockKind::Quote => "quote",
            BlockKind::Callout => "callout",
            BlockKind::Code => "code",
            BlockKind::Divider => "divider",
            BlockKind::Image => "image",
            BlockKind::File => "file",
            BlockKind::Toggle => "toggle",
            BlockKind::Table => "table",
            BlockKind::Toc => "toc",
        }
    }

    /// Tipos desconhecidos (de uma versão mais nova) viram parágrafo.
    pub fn parse(text: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|kind| kind.as_str() == text)
            .unwrap_or(BlockKind::Paragraph)
    }

    /// Itens de lista: Enter continua a lista, e Enter num item vazio sai dela.
    pub fn is_list(self) -> bool {
        matches!(
            self,
            BlockKind::Bullet | BlockKind::Numbered | BlockKind::Todo
        )
    }

    pub fn is_heading(self) -> bool {
        matches!(
            self,
            BlockKind::Heading1 | BlockKind::Heading2 | BlockKind::Heading3
        )
    }

    /// O bloco tem texto editável.
    pub fn has_text(self) -> bool {
        !matches!(
            self,
            BlockKind::Divider | BlockKind::File | BlockKind::Table | BlockKind::Toc
        )
    }

    /// Imagem ou anexo: o bloco aponta para um asset.
    pub fn has_asset(self) -> bool {
        matches!(self, BlockKind::Image | BlockKind::File)
    }

    /// Tipo do bloco criado com Enter no fim deste.
    pub fn next_kind(self) -> BlockKind {
        if self.is_list() {
            self
        } else {
            BlockKind::Paragraph
        }
    }
}

/// Um bloco lido do documento.
#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub id: BlockId,
    pub kind: BlockKind,
    pub indent: u8,
    pub text: String,
    /// Só para `Todo`.
    pub checked: bool,
    /// Linguagem de um bloco de código, `""` quando não definida.
    pub lang: String,
    /// Trechos formatados do texto (negrito, links…), em ordem.
    pub spans: Vec<Span>,
    /// Código: quebrar linhas longas em vez de rolar para o lado.
    pub wrap: bool,
    /// Imagem ou anexo: o id na biblioteca de assets (`hash.ext`).
    pub asset: String,
    /// Anexo: nome original e tamanho em bytes.
    pub file_name: String,
    pub file_size: u64,
    /// Imagem: largura como fração da coluna (0.15–1).
    pub width: f32,
    /// Imagem: largura e altura originais, para reservar o espaço.
    pub dimensions: Option<(u32, u32)>,
    /// Toggle: os filhos estão escondidos.
    pub collapsed: bool,
    /// Toggle: tamanho de título (1 a 3); 0 é o texto comum.
    pub level: u8,
    /// Código: nome do arquivo mostrado no cabeçalho (`src/main.rs`).
    pub filename: String,
    /// Imagem: alinhamento quando mais estreita que a coluna.
    pub align: Align,
    /// Destaque: dica, aviso…
    pub tone: Tone,
    /// Tabela: o texto de cada célula, linha a linha (a primeira é o cabeçalho).
    pub cells: Vec<Vec<String>>,
    /// Tabela: o tipo das colunas, o filtro, a ordem e a visão.
    pub table: TableSetup,
    /// A coluna onde o bloco está, se estiver num grupo de colunas.
    pub column: Option<ColumnSlot>,
}

impl Block {
    /// Nível de título (1 a 3) de um título ou de um título recolhível.
    pub fn heading_level(&self) -> Option<u8> {
        match self.kind {
            BlockKind::Heading1 => Some(1),
            BlockKind::Heading2 => Some(2),
            BlockKind::Heading3 => Some(3),
            BlockKind::Toggle if self.level > 0 => Some(self.level),
            _ => None,
        }
    }
}

/// Lugar de um bloco num grupo de colunas.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ColumnSlot {
    /// O grupo (as colunas lado a lado), comum a todos os blocos dele.
    pub group: Uuid,
    /// A coluna, da esquerda (0) para a direita.
    pub index: u8,
}

/// Um grupo de colunas na lista de blocos: a faixa de índices que ele ocupa e
/// os índices de cada coluna, da esquerda para a direita.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ColumnGroup {
    pub range: std::ops::Range<usize>,
    pub columns: Vec<Vec<usize>>,
}

/// Os grupos de colunas de `blocks`: blocos seguidos do mesmo grupo, com pelo
/// menos duas colunas (um grupo com uma coluna só é desenhado como blocos
/// comuns).
pub fn column_groups(blocks: &[Block]) -> Vec<ColumnGroup> {
    let mut groups = Vec::new();
    let mut start = 0;
    while start < blocks.len() {
        let Some(slot) = blocks[start].column else {
            start += 1;
            continue;
        };
        let end = blocks[start..]
            .iter()
            .position(|block| block.column.map(|other| other.group) != Some(slot.group))
            .map_or(blocks.len(), |offset| start + offset);
        let mut indexes: Vec<u8> = blocks[start..end]
            .iter()
            .filter_map(|block| block.column.map(|slot| slot.index))
            .collect();
        indexes.sort_unstable();
        indexes.dedup();
        if indexes.len() > 1 {
            let columns = indexes
                .iter()
                .map(|column| {
                    (start..end)
                        .filter(|&index| {
                            blocks[index].column.map(|slot| slot.index) == Some(*column)
                        })
                        .collect()
                })
                .collect();
            groups.push(ColumnGroup {
                range: start..end,
                columns,
            });
        }
        start = end;
    }
    groups
}

/// Alinhamento de uma imagem.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Align {
    Left,
    #[default]
    Center,
    Right,
}

impl Align {
    pub fn as_str(self) -> &'static str {
        match self {
            Align::Left => "left",
            Align::Center => "center",
            Align::Right => "right",
        }
    }

    pub fn parse(text: &str) -> Self {
        match text {
            "left" => Align::Left,
            "right" => Align::Right,
            _ => Align::Center,
        }
    }
}

/// Tipo de um destaque.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Tone {
    #[default]
    Note,
    Info,
    Tip,
    Warning,
    Danger,
}

impl Tone {
    pub const ALL: [Tone; 5] = [
        Tone::Note,
        Tone::Info,
        Tone::Tip,
        Tone::Warning,
        Tone::Danger,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Tone::Note => "note",
            Tone::Info => "info",
            Tone::Tip => "tip",
            Tone::Warning => "warning",
            Tone::Danger => "danger",
        }
    }

    pub fn parse(text: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|tone| tone.as_str() == text)
            .unwrap_or_default()
    }

    pub fn label(self) -> &'static str {
        match self {
            Tone::Note => "Destaque",
            Tone::Info => "Informação",
            Tone::Tip => "Dica",
            Tone::Warning => "Aviso",
            Tone::Danger => "Perigo",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Tone::Note => "💡",
            Tone::Info => "ℹ️",
            Tone::Tip => "✅",
            Tone::Warning => "⚠️",
            Tone::Danger => "🚫",
        }
    }
}

/// Um arquivo da biblioteca, para criar blocos de imagem ou anexo.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AssetInfo {
    pub id: String,
    pub name: String,
    pub size: u64,
    pub dimensions: Option<(u32, u32)>,
}

/// Largura mínima de uma imagem, como fração da coluna.
pub const MIN_IMAGE_WIDTH: f32 = 0.15;

/// Erros do documento.
#[derive(Debug)]
pub enum DocError {
    /// O bloco não existe (foi apagado, por exemplo, por outro dispositivo).
    BlockNotFound(BlockId),
    /// O snapshot não pôde ser lido.
    Corrupt(String),
    Loro(loro::LoroError),
}

impl fmt::Display for DocError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DocError::BlockNotFound(id) => write!(f, "bloco {id} não existe"),
            DocError::Corrupt(reason) => write!(f, "conteúdo da página ilegível: {reason}"),
            DocError::Loro(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for DocError {}

impl From<loro::LoroError> for DocError {
    fn from(error: loro::LoroError) -> Self {
        DocError::Loro(error)
    }
}

pub type DocResult<T> = Result<T, DocError>;

/// O conteúdo de uma página.
pub struct PageDoc {
    doc: LoroDoc,
    undo: UndoManager,
    /// A próxima edição abre um passo novo de desfazer.
    new_undo_step: bool,
}

/// O que [`PageDoc::merge`] encontrou.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Merged {
    /// A outra cópia tinha edições que faltavam aqui.
    pub changed: bool,
    /// Esta cópia tem edições que faltam na outra.
    pub ahead: bool,
}

impl fmt::Debug for PageDoc {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PageDoc")
            .field("blocks", &self.blocks())
            .finish()
    }
}

impl Default for PageDoc {
    fn default() -> Self {
        Self::new()
    }
}

impl PageDoc {
    /// Página nova, com um parágrafo vazio.
    pub fn new() -> Self {
        let this = Self::wrap(LoroDoc::new());
        this.insert_raw(0, BlockKind::Paragraph, 0, "")
            .expect("documento novo aceita um bloco");
        this.doc.commit();
        // O parágrafo inicial não é algo que se desfaça.
        Self::wrap_with_history(this.doc)
    }

    /// Página com estes blocos (para conteúdo inicial e testes).
    pub fn with_blocks(blocks: &[(BlockKind, u8, &str)]) -> Self {
        let doc = LoroDoc::new();
        let this = Self::wrap(doc);
        for (index, (kind, indent, text)) in blocks.iter().enumerate() {
            this.insert_raw(index, *kind, *indent, text)
                .expect("documento novo aceita blocos");
        }
        if blocks.is_empty() {
            this.insert_raw(0, BlockKind::Paragraph, 0, "")
                .expect("documento novo aceita um bloco");
        }
        this.doc.commit();
        Self::wrap_with_history(this.doc)
    }

    /// Conteúdo da página de boas-vindas de um workspace novo.
    pub fn welcome() -> Self {
        use BlockKind::*;
        let mod_key = if cfg!(target_os = "macos") {
            "⌘"
        } else {
            "Ctrl+"
        };
        let search = format!("{mod_key}K busca páginas e comandos; {mod_key}T abre uma aba nova");
        let undo = format!("{mod_key}Z desfaz e {mod_key}⇧Z refaz, inclusive mudanças de bloco");
        let format = format!(
            "Selecione texto para negrito, itálico, código, tachado ou link \
             ({mod_key}B {mod_key}I {mod_key}E {mod_key}K)"
        );
        let doc = Self::with_blocks(&[
            (
                Paragraph,
                0,
                "Bem-vindo ao Nebula, um lugar para escrever documentação técnica. Esta página é \
                 editável: experimente.",
            ),
            (Heading2, 0, "Escrevendo"),
            (Bullet, 0, "Digite / para escolher o tipo de bloco"),
            (Bullet, 0, format.as_str()),
            (Bullet, 0, "# , ## ou ### seguidos de espaço viram títulos"),
            (Bullet, 0, "- vira lista, 1. lista numerada e [] tarefa"),
            (
                Bullet,
                1,
                "Tab e Shift+Tab indentam; Enter num item vazio sai da lista",
            ),
            (
                Bullet,
                0,
                "> vira citação, ! destaque, ``` código e --- divisória",
            ),
            (
                Bullet,
                0,
                "Arraste pela alça ⋮⋮ à esquerda para mover; Esc seleciona o bloco inteiro",
            ),
            (
                Bullet,
                0,
                "Cole Markdown e ele vira blocos; copie blocos e eles viram Markdown",
            ),
            (Todo, 0, "Marque esta tarefa"),
            (Heading2, 0, "Atalhos"),
            (Numbered, 0, &search),
            (Numbered, 0, &undo),
            (Numbered, 0, "Arraste páginas na sidebar para organizá-las"),
            (
                Callout,
                0,
                "O highlight de código e as imagens chegam nas próximas fases.",
            ),
            (Code, 0, "fn main() {\n    println!(\"Olá, Nebula!\");\n}"),
        ]);
        let mut doc = doc;
        let blocks = doc.blocks();
        if let Some(code) = blocks.last() {
            doc.set_lang(code.id, "rust")
                .expect("o bloco acabou de ser criado");
        }
        // Cada palavra do item de formatação aparece com a marca que descreve.
        if let Some(item) = blocks
            .iter()
            .find(|block| block.text.starts_with("Selecione"))
        {
            let marks: [(&str, Option<Mark>); 5] = [
                ("negrito", Some(Mark::Bold)),
                ("itálico", Some(Mark::Italic)),
                ("código", Some(Mark::Code)),
                ("tachado", Some(Mark::Strike)),
                ("link", None),
            ];
            for (word, mark) in marks {
                let Some(start) = item.text.find(word) else {
                    continue;
                };
                let range = start..start + word.len();
                match mark {
                    Some(mark) => doc.toggle_mark(item.id, range, mark).map(|_| ()),
                    None => doc.set_link(item.id, range, Some("https://loro.dev")),
                }
                .expect("o bloco acabou de ser criado");
            }
        }
        Self::wrap_with_history(doc.doc)
    }

    /// Página com os blocos lidos de Markdown.
    pub fn from_parsed(blocks: &[ParsedBlock]) -> Self {
        let mut this = Self::wrap(LoroDoc::new());
        if this.insert_parsed(0, blocks).is_err() || this.is_empty() {
            this.insert_raw(0, BlockKind::Paragraph, 0, "")
                .expect("documento novo aceita um bloco");
        }
        this.doc.commit();
        Self::wrap_with_history(this.doc)
    }

    /// Insere blocos lidos de Markdown a partir de `index`. Devolve os ids.
    pub fn insert_parsed(
        &mut self,
        index: usize,
        blocks: &[ParsedBlock],
    ) -> DocResult<Vec<BlockId>> {
        let mut ids = Vec::with_capacity(blocks.len());
        let start = index.min(self.len());
        for (offset, parsed) in blocks.iter().enumerate() {
            let id = self.insert_raw(start + offset, parsed.kind, parsed.indent, &parsed.text)?;
            let (_, map) = self.map_of(id)?;
            if parsed.checked {
                // Num toggle, "checked" do Markdown quer dizer recolhido.
                let key = if parsed.kind == BlockKind::Toggle {
                    "collapsed"
                } else {
                    "checked"
                };
                map.insert(key, true)?;
            }
            if parsed.level > 0 {
                map.insert("level", parsed.level as i64)?;
            }
            if !parsed.lang.is_empty() {
                map.insert("lang", parsed.lang.as_str())?;
            }
            if parsed.tone != Tone::Note {
                map.insert("tone", parsed.tone.as_str())?;
            }
            if !parsed.filename.is_empty() {
                map.insert("filename", parsed.filename.as_str())?;
            }
            if parsed.kind == BlockKind::Table {
                let rows = map.insert_container("rows", LoroMovableList::new())?;
                let width = parsed.cells.iter().map(Vec::len).max().unwrap_or(1).max(1);
                for (r, row) in parsed.cells.iter().enumerate() {
                    let mut row = row.clone();
                    row.resize(width, String::new());
                    Self::insert_row_raw(&rows, r, &row)?;
                }
                if let Some(setup) = &parsed.table {
                    Self::write_setup(&map, &TableSetup::default(), setup, width)?;
                }
            }
            if !parsed.asset.is_empty() {
                Self::write_asset(
                    &map,
                    &AssetInfo {
                        id: parsed.asset.clone(),
                        name: parsed.file_name.clone(),
                        size: 0,
                        dimensions: None,
                    },
                )?;
            }
            Self::apply_spans(&Self::text_of(&map)?, &parsed.spans, 0)?;
            ids.push(id);
        }
        self.commit();
        Ok(ids)
    }

    /// Lê o snapshot gravado por [`PageDoc::snapshot`].
    pub fn from_snapshot(bytes: &[u8]) -> DocResult<Self> {
        let doc =
            LoroDoc::from_snapshot(bytes).map_err(|error| DocError::Corrupt(error.to_string()))?;
        let this = Self::wrap_with_history(doc);
        if this.list().is_empty() {
            this.insert_raw(0, BlockKind::Paragraph, 0, "")?;
            this.doc.commit();
        }
        Ok(this)
    }

    fn wrap(doc: LoroDoc) -> Self {
        doc.config_text_style(marks::style_config());
        let undo = UndoManager::new(&doc);
        Self {
            doc,
            undo,
            new_undo_step: false,
        }
    }

    fn wrap_with_history(doc: LoroDoc) -> Self {
        let mut this = Self::wrap(doc);
        this.undo.set_merge_interval(UNDO_MERGE_INTERVAL_MS);
        this.undo.set_max_undo_steps(500);
        this
    }

    /// O estado completo, para gravar.
    pub fn snapshot(&self) -> Vec<u8> {
        self.doc.commit();
        self.doc
            .export(ExportMode::Snapshot)
            .expect("exportar um snapshot não falha")
    }

    // Versões e junção

    /// A versão atual do documento, para voltar a ela com
    /// [`PageDoc::restore_version`]. São poucos bytes: o histórico inteiro já
    /// está no snapshot.
    pub fn version(&self) -> Vec<u8> {
        self.doc.commit();
        self.doc.state_frontiers().encode()
    }

    /// O documento como era em `version`, para mostrar.
    pub fn at_version(&self, version: &[u8]) -> DocResult<PageDoc> {
        self.doc.commit();
        let frontiers = loro::Frontiers::decode(version)?;
        Ok(Self::wrap(self.doc.fork_at(&frontiers)?))
    }

    /// Volta o conteúdo ao que era em `version`. É uma edição como as outras:
    /// dá para desfazer, e o que veio depois continua no histórico.
    pub fn restore_version(&mut self, version: &[u8]) -> DocResult<()> {
        let frontiers = loro::Frontiers::decode(version)?;
        self.checkpoint();
        self.doc.revert_to(&frontiers)?;
        self.commit();
        self.checkpoint();
        Ok(())
    }

    /// Junta as edições de outra cópia desta página (outro dispositivo). As
    /// edições dos dois lados ficam.
    pub fn merge(&mut self, snapshot: &[u8]) -> DocResult<Merged> {
        self.doc.commit();
        let before = self.doc.oplog_vv();
        let other = LoroDoc::from_snapshot(snapshot)
            .map_err(|error| DocError::Corrupt(error.to_string()))?;
        let theirs = other.oplog_vv();
        self.doc
            .import(snapshot)
            .map_err(|error| DocError::Corrupt(error.to_string()))?;
        let after = self.doc.oplog_vv();
        Ok(Merged {
            changed: after != before,
            ahead: after != theirs,
        })
    }

    fn list(&self) -> LoroMovableList {
        self.doc.get_movable_list("blocks")
    }

    fn map_at(&self, index: usize) -> Option<LoroMap> {
        match self.list().get(index)? {
            ValueOrContainer::Container(Container::Map(map)) => Some(map),
            _ => None,
        }
    }

    fn text_of(map: &LoroMap) -> DocResult<LoroText> {
        match map.get("text") {
            Some(ValueOrContainer::Container(Container::Text(text))) => Ok(text),
            _ => Ok(map.insert_container("text", LoroText::new())?),
        }
    }

    fn read(map: &LoroMap) -> Option<Block> {
        let string = |key: &str| match map.get(key) {
            Some(ValueOrContainer::Value(LoroValue::String(value))) => {
                Some(value.as_ref().to_string())
            }
            _ => None,
        };
        let int = |key: &str| match map.get(key) {
            Some(ValueOrContainer::Value(LoroValue::I64(value))) => Some(value),
            _ => None,
        };
        let id = Uuid::parse_str(&string("id")?).ok().map(BlockId)?;
        let indent = match map.get("indent") {
            Some(ValueOrContainer::Value(LoroValue::I64(value))) => {
                value.clamp(0, MAX_INDENT as i64) as u8
            }
            _ => 0,
        };
        let checked = matches!(
            map.get("checked"),
            Some(ValueOrContainer::Value(LoroValue::Bool(true)))
        );
        let (text, spans) = match map.get("text") {
            Some(ValueOrContainer::Container(Container::Text(text))) => {
                (text.to_string(), marks::read_spans(&text))
            }
            _ => (String::new(), Vec::new()),
        };
        let cells = match map.get("rows") {
            Some(ValueOrContainer::Container(Container::MovableList(rows))) => {
                Self::read_cells(&rows)
            }
            _ => Vec::new(),
        };
        Some(Block {
            id,
            kind: BlockKind::parse(&string("kind").unwrap_or_default()),
            indent,
            text,
            checked,
            lang: string("lang").unwrap_or_default(),
            spans,
            wrap: matches!(
                map.get("wrap"),
                Some(ValueOrContainer::Value(LoroValue::Bool(true)))
            ),
            asset: string("asset").unwrap_or_default(),
            file_name: string("file_name").unwrap_or_default(),
            file_size: int("file_size").unwrap_or(0).max(0) as u64,
            width: match map.get("width") {
                Some(ValueOrContainer::Value(LoroValue::Double(width))) => {
                    (width as f32).clamp(MIN_IMAGE_WIDTH, 1.)
                }
                _ => 1.,
            },
            dimensions: match (int("img_w"), int("img_h")) {
                (Some(w), Some(h)) if w > 0 && h > 0 => Some((w as u32, h as u32)),
                _ => None,
            },
            collapsed: matches!(
                map.get("collapsed"),
                Some(ValueOrContainer::Value(LoroValue::Bool(true)))
            ),
            level: int("level").unwrap_or(0).clamp(0, 3) as u8,
            filename: string("filename").unwrap_or_default(),
            align: Align::parse(&string("align").unwrap_or_default()),
            tone: Tone::parse(&string("tone").unwrap_or_default()),
            table: Self::read_setup(map, cells.first().map_or(0, Vec::len)),
            cells,
            column: Self::read_slot(map),
        })
    }

    /// Só a coluna do bloco, sem ler o resto.
    fn read_slot(map: &LoroMap) -> Option<ColumnSlot> {
        let group = match map.get("col_group")? {
            ValueOrContainer::Value(LoroValue::String(group)) => Uuid::parse_str(&group).ok()?,
            _ => return None,
        };
        let index = match map.get("col") {
            Some(ValueOrContainer::Value(LoroValue::I64(index))) => index.clamp(0, u8::MAX as i64),
            _ => 0,
        };
        Some(ColumnSlot {
            group,
            index: index as u8,
        })
    }

    /// Todos os blocos, em ordem.
    pub fn blocks(&self) -> Vec<Block> {
        let list = self.list();
        (0..list.len())
            .filter_map(|index| self.map_at(index).and_then(|map| Self::read(&map)))
            .collect()
    }

    pub fn len(&self) -> usize {
        self.list().len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn index_of(&self, id: BlockId) -> Option<usize> {
        let list = self.list();
        let wanted = id.to_string();
        (0..list.len()).find(|&index| {
            self.map_at(index).is_some_and(|map| {
                matches!(
                    map.get("id"),
                    Some(ValueOrContainer::Value(LoroValue::String(value))) if value.as_ref() == wanted.as_str()
                )
            })
        })
    }

    pub fn block(&self, id: BlockId) -> Option<Block> {
        let index = self.index_of(id)?;
        self.map_at(index).and_then(|map| Self::read(&map))
    }

    fn map_of(&self, id: BlockId) -> DocResult<(usize, LoroMap)> {
        let index = self.index_of(id).ok_or(DocError::BlockNotFound(id))?;
        let map = self.map_at(index).ok_or(DocError::BlockNotFound(id))?;
        Ok((index, map))
    }

    /// Páginas citadas por links `nebula://page/…`, sem repetir, na ordem em
    /// que aparecem.
    pub fn linked_pages(&self) -> Vec<crate::PageId> {
        let mut pages = Vec::new();
        for block in self.blocks() {
            for span in &block.spans {
                if let Some(page) = span.marks.link.as_deref().and_then(crate::parse_page_link)
                    && !pages.contains(&page)
                {
                    pages.push(page);
                }
            }
        }
        pages
    }

    /// Texto de todos os blocos, um por linha (para busca e exportação).
    pub fn plain_text(&self) -> String {
        self.blocks()
            .iter()
            .filter_map(|block| match block.kind {
                // Tabelas entram na busca: células separadas por tab.
                BlockKind::Table => Some(
                    block
                        .cells
                        .iter()
                        .enumerate()
                        .map(|(r, row)| {
                            // Datas são achadas como aparecem na tela.
                            let texts =
                                row.iter()
                                    .enumerate()
                                    .map(|(c, text)| match block.table.kind(c) {
                                        ColumnKind::Date if r > 0 => ColumnKind::Date.display(text),
                                        ColumnKind::Checkbox if r > 0 => String::new(),
                                        _ => text.clone(),
                                    });
                            texts.collect::<Vec<_>>().join("\t")
                        })
                        .collect::<Vec<_>>()
                        .join("\n"),
                ),
                kind if kind.has_text() => Some(block.text.clone()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn insert_raw(
        &self,
        index: usize,
        kind: BlockKind,
        indent: u8,
        text: &str,
    ) -> DocResult<BlockId> {
        let id = BlockId::new();
        // Entre dois blocos da mesma coluna, o bloco novo fica nela.
        let slot_at = |at: usize| self.map_at(at).and_then(|map| Self::read_slot(&map));
        let inside = match index.checked_sub(1) {
            Some(previous) => slot_at(previous).filter(|slot| slot_at(index) == Some(*slot)),
            None => None,
        };
        let map = self.list().insert_container(index, LoroMap::new())?;
        map.insert("id", id.to_string())?;
        map.insert("kind", kind.as_str())?;
        map.insert("indent", indent.min(MAX_INDENT) as i64)?;
        let content = map.insert_container("text", LoroText::new())?;
        if !text.is_empty() {
            content.insert_utf8(0, text)?;
        }
        if inside.is_some() {
            Self::write_slot(&map, inside)?;
        }
        Ok(id)
    }

    fn write_slot(map: &LoroMap, slot: Option<ColumnSlot>) -> DocResult<()> {
        match slot {
            Some(slot) => {
                map.insert("col_group", slot.group.to_string())?;
                map.insert("col", slot.index as i64)?;
            }
            None => {
                if map.get("col_group").is_some() {
                    map.delete("col_group")?;
                }
                if map.get("col").is_some() {
                    map.delete("col")?;
                }
            }
        }
        Ok(())
    }

    /// Põe `ids` na mesma coluna de `from` (ou fora de colunas, se `from` não
    /// estiver em uma). Para blocos criados antes ou no lugar de `from`.
    pub fn adopt_column(&mut self, ids: &[BlockId], from: BlockId) -> DocResult<()> {
        let slot = self
            .block(from)
            .ok_or(DocError::BlockNotFound(from))?
            .column;
        for id in ids {
            let (_, map) = self.map_of(*id)?;
            if Self::read(&map).is_some_and(|block| block.column != slot) {
                Self::write_slot(&map, slot)?;
            }
        }
        self.normalize_columns()?;
        self.commit();
        Ok(())
    }

    fn commit(&mut self) {
        if self.new_undo_step {
            // Com intervalo zero, este commit não se junta ao passo anterior.
            self.undo.set_merge_interval(0);
            self.doc.commit();
            self.undo.set_merge_interval(UNDO_MERGE_INTERVAL_MS);
            self.new_undo_step = false;
        } else {
            self.doc.commit();
        }
    }

    // Desfazer

    pub fn undo(&mut self) -> bool {
        self.commit();
        self.undo.undo().unwrap_or(false)
    }

    pub fn redo(&mut self) -> bool {
        self.commit();
        self.undo.redo().unwrap_or(false)
    }

    pub fn can_undo(&self) -> bool {
        self.undo.can_undo()
    }

    /// Fecha o passo de desfazer atual: a próxima edição vira um passo novo
    /// mesmo que venha logo em seguida (ex.: depois de um Enter).
    pub fn checkpoint(&mut self) {
        self.doc.commit();
        self.new_undo_step = true;
    }
}

/// Maior fronteira de caractere `<= index`.
fn floor_char_boundary(text: &str, index: usize) -> usize {
    let mut index = index.min(text.len());
    while !text.is_char_boundary(index) {
        index -= 1;
    }
    index
}

/// Trecho que mudou entre `old` e `new`: `(início, fim em old, fim em new)`, em
/// bytes, sempre em fronteiras de caractere.
fn changed_range(old: &str, new: &str) -> (usize, usize, usize) {
    let prefix = old
        .char_indices()
        .zip(new.chars())
        .find(|((_, a), b)| a != b)
        .map_or(old.len().min(new.len()), |((index, _), _)| index);
    let prefix = floor_char_boundary(old, prefix).min(floor_char_boundary(new, prefix));

    let max_suffix = old.len().min(new.len()) - prefix;
    let suffix = old[prefix..]
        .chars()
        .rev()
        .zip(new[prefix..].chars().rev())
        .take_while(|(a, b)| a == b)
        .map(|(c, _)| c.len_utf8())
        .scan(0, |total, len| {
            *total += len;
            Some(*total)
        })
        .take_while(|total| *total <= max_suffix)
        .last()
        .unwrap_or(0);
    (prefix, old.len() - suffix, new.len() - suffix)
}

/// Atalho Markdown digitado no começo de um parágrafo: o tipo e quantos bytes
/// do começo removem-se. `"## "` vira título 2, `"- "` lista, `"[] "` tarefa…
pub fn markdown_shortcut(text: &str) -> Option<(BlockKind, usize, bool)> {
    const SHORTCUTS: &[(&str, BlockKind, bool)] = &[
        ("# ", BlockKind::Heading1, false),
        ("## ", BlockKind::Heading2, false),
        ("### ", BlockKind::Heading3, false),
        ("- ", BlockKind::Bullet, false),
        ("* ", BlockKind::Bullet, false),
        ("+ ", BlockKind::Bullet, false),
        ("1. ", BlockKind::Numbered, false),
        ("1) ", BlockKind::Numbered, false),
        ("[] ", BlockKind::Todo, false),
        ("[ ] ", BlockKind::Todo, false),
        ("[x] ", BlockKind::Todo, true),
        ("> ", BlockKind::Quote, false),
        ("! ", BlockKind::Callout, false),
        ("```", BlockKind::Code, false),
        ("---", BlockKind::Divider, false),
    ];
    SHORTCUTS
        .iter()
        .filter(|(prefix, _, _)| text.starts_with(prefix))
        .max_by_key(|(prefix, _, _)| prefix.len())
        .map(|(prefix, kind, checked)| (*kind, prefix.len(), *checked))
}
