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

use std::{collections::HashSet, fmt};

use loro::{
    Container, ExportMode, LoroDoc, LoroList, LoroMap, LoroMovableList, LoroText, LoroValue,
    UndoManager, ValueOrContainer,
};
use uuid::Uuid;

use crate::{
    markdown::ParsedBlock,
    marks::{self, Mark, Span},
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
}

impl BlockKind {
    pub const ALL: [BlockKind; 15] = [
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
            BlockKind::Divider | BlockKind::File | BlockKind::Table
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
    /// Código: nome do arquivo mostrado no cabeçalho (`src/main.rs`).
    pub filename: String,
    /// Imagem: alinhamento quando mais estreita que a coluna.
    pub align: Align,
    /// Tabela: o texto de cada célula, linha a linha (a primeira é o cabeçalho).
    pub cells: Vec<Vec<String>>,
    /// A coluna onde o bloco está, se estiver num grupo de colunas.
    pub column: Option<ColumnSlot>,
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
            if !parsed.lang.is_empty() {
                map.insert("lang", parsed.lang.as_str())?;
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
            filename: string("filename").unwrap_or_default(),
            align: Align::parse(&string("align").unwrap_or_default()),
            cells: match map.get("rows") {
                Some(ValueOrContainer::Container(Container::MovableList(rows))) => {
                    Self::read_cells(&rows)
                }
                _ => Vec::new(),
            },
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
                        .map(|row| row.join("\t"))
                        .collect::<Vec<_>>()
                        .join("\n"),
                ),
                kind if kind.has_text() => Some(block.text.clone()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    // Tabelas

    fn read_cells(rows: &LoroMovableList) -> Vec<Vec<String>> {
        (0..rows.len())
            .filter_map(|r| match rows.get(r) {
                Some(ValueOrContainer::Container(Container::List(row))) => Some(
                    (0..row.len())
                        .map(|c| match row.get(c) {
                            Some(ValueOrContainer::Container(Container::Text(text))) => {
                                text.to_string()
                            }
                            _ => String::new(),
                        })
                        .collect(),
                ),
                _ => None,
            })
            .collect()
    }

    fn rows_of(&self, id: BlockId) -> DocResult<LoroMovableList> {
        let (_, map) = self.map_of(id)?;
        match map.get("rows") {
            Some(ValueOrContainer::Container(Container::MovableList(rows))) => Ok(rows),
            _ => Ok(map.insert_container("rows", LoroMovableList::new())?),
        }
    }

    fn row_at(rows: &LoroMovableList, r: usize) -> Option<LoroList> {
        match rows.get(r)? {
            ValueOrContainer::Container(Container::List(row)) => Some(row),
            _ => None,
        }
    }

    fn insert_row_raw(rows: &LoroMovableList, at: usize, cells: &[String]) -> DocResult<()> {
        let row = rows.insert_container(at, LoroList::new())?;
        for (c, cell) in cells.iter().enumerate() {
            let text = row.insert_container(c, LoroText::new())?;
            if !cell.is_empty() {
                text.insert_utf8(0, cell)?;
            }
        }
        Ok(())
    }

    /// Bloco de tabela com estas células (todas as linhas com o mesmo tamanho).
    pub fn insert_table(&mut self, index: usize, cells: &[Vec<String>]) -> DocResult<BlockId> {
        let index = index.min(self.len());
        let id = self.insert_raw(index, BlockKind::Table, 0, "")?;
        let width = cells.iter().map(Vec::len).max().unwrap_or(0).max(1);
        let rows = self.rows_of(id)?;
        for (r, row) in cells.iter().enumerate() {
            let mut row = row.clone();
            row.resize(width, String::new());
            Self::insert_row_raw(&rows, r, &row)?;
        }
        self.commit();
        Ok(id)
    }

    /// Troca o texto de uma célula (só o trecho que mudou).
    pub fn set_cell(&mut self, id: BlockId, r: usize, c: usize, new: &str) -> DocResult<()> {
        let rows = self.rows_of(id)?;
        let Some(row) = Self::row_at(&rows, r) else {
            return Err(DocError::BlockNotFound(id));
        };
        let Some(ValueOrContainer::Container(Container::Text(text))) = row.get(c) else {
            return Err(DocError::BlockNotFound(id));
        };
        let old = text.to_string();
        if old == new {
            return Ok(());
        }
        let (start, old_end, new_end) = changed_range(&old, new);
        if old_end > start {
            text.delete_utf8(start, old_end - start)?;
        }
        if new_end > start {
            text.insert_utf8(start, &new[start..new_end])?;
        }
        self.commit();
        Ok(())
    }

    /// Linha vazia na posição `at`.
    pub fn insert_table_row(&mut self, id: BlockId, at: usize) -> DocResult<()> {
        let width = self
            .block(id)
            .map_or(1, |block| block.cells.first().map_or(1, Vec::len));
        let rows = self.rows_of(id)?;
        Self::insert_row_raw(&rows, at.min(rows.len()), &vec![String::new(); width])?;
        self.commit();
        Ok(())
    }

    /// Coluna vazia na posição `at`.
    pub fn insert_table_column(&mut self, id: BlockId, at: usize) -> DocResult<()> {
        let rows = self.rows_of(id)?;
        for r in 0..rows.len() {
            if let Some(row) = Self::row_at(&rows, r) {
                row.insert_container(at.min(row.len()), LoroText::new())?;
            }
        }
        self.commit();
        Ok(())
    }

    /// Tira a linha `r` (a tabela fica com pelo menos uma).
    pub fn delete_table_row(&mut self, id: BlockId, r: usize) -> DocResult<()> {
        let rows = self.rows_of(id)?;
        if rows.len() > 1 && r < rows.len() {
            rows.delete(r, 1)?;
            self.commit();
        }
        Ok(())
    }

    /// Tira a coluna `c` (a tabela fica com pelo menos uma).
    pub fn delete_table_column(&mut self, id: BlockId, c: usize) -> DocResult<()> {
        let rows = self.rows_of(id)?;
        for r in 0..rows.len() {
            if let Some(row) = Self::row_at(&rows, r)
                && row.len() > 1
                && c < row.len()
            {
                row.delete(c, 1)?;
            }
        }
        self.commit();
        Ok(())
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

    // Edição

    /// Insere um bloco na posição `index` (no fim, se passar do tamanho).
    pub fn insert_block(
        &mut self,
        index: usize,
        kind: BlockKind,
        indent: u8,
        text: &str,
    ) -> DocResult<BlockId> {
        let index = index.min(self.len());
        let id = self.insert_raw(index, kind, indent, text)?;
        self.commit();
        Ok(id)
    }

    /// Insere um bloco logo depois de `after`.
    pub fn insert_after(
        &mut self,
        after: BlockId,
        kind: BlockKind,
        text: &str,
    ) -> DocResult<BlockId> {
        let (index, _) = self.map_of(after)?;
        let source = self.block(after);
        let indent = source.as_ref().map_or(0, |block| block.indent);
        let index = index.min(self.len());
        let id = self.insert_raw(index + 1, kind, indent, text)?;
        Self::write_slot(&self.map_of(id)?.1, source.and_then(|block| block.column))?;
        self.commit();
        Ok(id)
    }

    /// Troca o texto do bloco por `new`, aplicando só o trecho que mudou (bom
    /// para o CRDT e para o histórico de desfazer).
    pub fn set_text(&mut self, id: BlockId, new: &str) -> DocResult<()> {
        let (_, map) = self.map_of(id)?;
        let text = Self::text_of(&map)?;
        let old = text.to_string();
        if old == new {
            return Ok(());
        }
        let (start, old_end, new_end) = changed_range(&old, new);
        if old_end > start {
            text.delete_utf8(start, old_end - start)?;
        }
        if new_end > start {
            text.insert_utf8(start, &new[start..new_end])?;
        }
        self.commit();
        Ok(())
    }

    pub fn set_kind(&mut self, id: BlockId, kind: BlockKind) -> DocResult<()> {
        let (_, map) = self.map_of(id)?;
        map.insert("kind", kind.as_str())?;
        if kind == BlockKind::Divider {
            Self::text_of(&map)?.delete_utf8(0, Self::text_of(&map)?.len_utf8())?;
        }
        self.commit();
        Ok(())
    }

    pub fn set_checked(&mut self, id: BlockId, checked: bool) -> DocResult<()> {
        let (_, map) = self.map_of(id)?;
        map.insert("checked", checked)?;
        self.commit();
        Ok(())
    }

    /// Bloco de imagem (ou de anexo) para `asset`, na posição `index`.
    pub fn insert_asset(
        &mut self,
        index: usize,
        kind: BlockKind,
        asset: &AssetInfo,
    ) -> DocResult<BlockId> {
        let index = index.min(self.len());
        let id = self.insert_raw(index, kind, 0, "")?;
        let (_, map) = self.map_of(id)?;
        Self::write_asset(&map, asset)?;
        self.commit();
        Ok(id)
    }

    fn write_asset(map: &LoroMap, asset: &AssetInfo) -> DocResult<()> {
        map.insert("asset", asset.id.as_str())?;
        map.insert("file_name", asset.name.as_str())?;
        map.insert("file_size", asset.size as i64)?;
        if let Some((width, height)) = asset.dimensions {
            map.insert("img_w", width as i64)?;
            map.insert("img_h", height as i64)?;
        }
        Ok(())
    }

    /// Largura da imagem como fração da coluna.
    pub fn set_image_width(&mut self, id: BlockId, width: f32) -> DocResult<()> {
        let (_, map) = self.map_of(id)?;
        map.insert("width", width.clamp(MIN_IMAGE_WIDTH, 1.) as f64)?;
        self.commit();
        Ok(())
    }

    /// Nome de arquivo de um bloco de código (vazio tira).
    pub fn set_filename(&mut self, id: BlockId, filename: &str) -> DocResult<()> {
        let (_, map) = self.map_of(id)?;
        map.insert("filename", filename.trim())?;
        self.commit();
        Ok(())
    }

    /// Alinhamento de uma imagem.
    pub fn set_align(&mut self, id: BlockId, align: Align) -> DocResult<()> {
        let (_, map) = self.map_of(id)?;
        map.insert("align", align.as_str())?;
        self.commit();
        Ok(())
    }

    /// Recolhe ou expande um toggle.
    pub fn set_collapsed(&mut self, id: BlockId, collapsed: bool) -> DocResult<()> {
        let (_, map) = self.map_of(id)?;
        map.insert("collapsed", collapsed)?;
        self.commit();
        Ok(())
    }

    /// Blocos escondidos por um toggle recolhido acima deles, por índice.
    pub fn hidden_blocks(blocks: &[Block]) -> Vec<bool> {
        let mut hidden = Vec::with_capacity(blocks.len());
        let mut below: Option<(u8, Option<ColumnSlot>)> = None;
        for block in blocks {
            if let Some((level, column)) = below {
                if block.indent > level && block.column == column {
                    hidden.push(true);
                    continue;
                }
                below = None;
            }
            if block.kind == BlockKind::Toggle && block.collapsed {
                below = Some((block.indent, block.column));
            }
            hidden.push(false);
        }
        hidden
    }

    pub fn set_wrap(&mut self, id: BlockId, wrap: bool) -> DocResult<()> {
        let (_, map) = self.map_of(id)?;
        map.insert("wrap", wrap)?;
        self.commit();
        Ok(())
    }

    pub fn set_lang(&mut self, id: BlockId, lang: &str) -> DocResult<()> {
        let (_, map) = self.map_of(id)?;
        map.insert("lang", lang)?;
        self.commit();
        Ok(())
    }

    /// Indenta (`delta > 0`) ou desindenta. Um bloco fica no máximo um nível
    /// abaixo do anterior; o primeiro bloco não indenta. Devolve se mudou.
    pub fn indent(&mut self, id: BlockId, delta: i8) -> DocResult<bool> {
        let (index, map) = self.map_of(id)?;
        let current = self.block(id).map_or(0, |block| block.indent);
        let limit = if index == 0 {
            0
        } else {
            let column = self.block(id).and_then(|block| block.column);
            self.map_at(index - 1)
                .and_then(|map| Self::read(&map))
                .filter(|previous| previous.column == column)
                .map_or(0, |previous| (previous.indent + 1).min(MAX_INDENT))
        };
        let wanted = (current as i16 + delta as i16).clamp(0, limit.max(current) as i16) as u8;
        let wanted = if delta > 0 { wanted.min(limit) } else { wanted };
        if wanted == current {
            return Ok(false);
        }
        map.insert("indent", wanted as i64)?;
        self.commit();
        Ok(true)
    }

    /// Quebra o bloco em `at` (offset UTF-8): o texto depois do cursor vai para
    /// um bloco novo logo abaixo, do tipo [`BlockKind::next_kind`]. Quebrar no
    /// início de um bloco com texto empurra o bloco para baixo e deixa um vazio
    /// do mesmo tipo em cima. Devolve o id do bloco que fica com o cursor.
    pub fn split(&mut self, id: BlockId, at: usize) -> DocResult<BlockId> {
        let block = self.block(id).ok_or(DocError::BlockNotFound(id))?;
        let (index, map) = self.map_of(id)?;
        let at = floor_char_boundary(&block.text, at);

        if at == 0 && !block.text.is_empty() {
            let id = self.insert_raw(index, block.kind, block.indent, "")?;
            Self::write_slot(&self.map_of(id)?.1, block.column)?;
            if block.kind == BlockKind::Todo {
                // O bloco vazio de cima não herda o "feito".
                self.map_of(id)?.1.insert("checked", false)?;
            }
            self.commit();
            // O cursor continua no bloco original, agora uma linha abaixo.
            return Ok(block.id);
        }

        let tail = block.text[at..].to_string();
        let tail_spans = marks::slice(&block.spans, at..block.text.len());
        if !tail.is_empty() {
            Self::text_of(&map)?.delete_utf8(at, tail.len())?;
        }
        let kind = block.kind.next_kind();
        let new = self.insert_raw(index + 1, kind, block.indent, &tail)?;
        let (_, new_map) = self.map_of(new)?;
        Self::write_slot(&new_map, block.column)?;
        Self::apply_spans(&Self::text_of(&new_map)?, &tail_spans, 0)?;
        if block.kind == BlockKind::Code {
            // Enter dentro de código é quebra de linha; quem chama decide.
        }
        self.commit();
        Ok(new)
    }

    /// Junta o bloco ao anterior (Backspace no início). Divisórias antes dele
    /// são apagadas. Devolve o bloco que ficou com o texto e o offset onde o
    /// cursor deve ir, ou `None` se é o primeiro bloco.
    pub fn merge_with_previous(&mut self, id: BlockId) -> DocResult<Option<(BlockId, usize)>> {
        let (index, map) = self.map_of(id)?;
        if index == 0 {
            return Ok(None);
        }
        let previous_map = self.map_at(index - 1).ok_or(DocError::BlockNotFound(id))?;
        let previous = Self::read(&previous_map).ok_or(DocError::BlockNotFound(id))?;
        let current = Self::read(&map).ok_or(DocError::BlockNotFound(id))?;
        if previous.column != current.column {
            // O bloco de cima é de outra coluna: não junta. Vazio, o bloco some
            // (e com ele a coluna, se era o único).
            if !current.text.is_empty() || !current.kind.has_text() {
                return Ok(None);
            }
            self.list().delete(index, 1)?;
            self.normalize_columns()?;
            self.commit();
            return Ok(Some((previous.id, previous.text.len())));
        }
        if previous.kind.has_asset() {
            // Imagens e anexos não recebem o texto (nem somem com Backspace).
            return Ok(None);
        }
        if !previous.kind.has_text() {
            // Uma divisória não recebe texto: some, e o cursor fica onde está.
            self.list().delete(index - 1, 1)?;
            self.normalize_columns()?;
            self.commit();
            return Ok(Some((id, 0)));
        }

        let source = Self::text_of(&map)?;
        let text = source.to_string();
        let spans = marks::read_spans(&source);
        let target = Self::text_of(&previous_map)?;
        let offset = target.len_utf8();
        if !text.is_empty() {
            target.insert_utf8(offset, &text)?;
            // O texto colado herdaria marcas que crescem (como o negrito no fim
            // do bloco de cima): limpa e reaplica as dele.
            let joined = target.to_string();
            Self::clear_marks(&target, &joined, offset..offset + text.len())?;
            Self::apply_spans(&target, &spans, offset)?;
        }
        self.list().delete(index, 1)?;
        self.normalize_columns()?;
        self.commit();
        Ok(Some((previous.id, offset)))
    }

    /// Apaga o bloco. Uma página sempre tem pelo menos um bloco: apagar o
    /// último deixa um parágrafo vazio.
    pub fn delete(&mut self, id: BlockId) -> DocResult<()> {
        let (index, _) = self.map_of(id)?;
        self.list().delete(index, 1)?;
        if self.list().is_empty() {
            self.insert_raw(0, BlockKind::Paragraph, 0, "")?;
        }
        self.normalize_columns()?;
        self.commit();
        Ok(())
    }

    /// Move o bloco para a posição `to` (índice final na lista).
    pub fn move_block(&mut self, id: BlockId, to: usize) -> DocResult<()> {
        let (from, _) = self.map_of(id)?;
        let to = to.min(self.len() - 1);
        if from != to {
            self.list().mov(from, to)?;
            self.normalize_columns()?;
            self.commit();
        }
        Ok(())
    }

    /// O bloco e os que vêm logo abaixo com indentação maior (os filhos dele),
    /// como faixa de índices.
    pub fn subtree(&self, id: BlockId) -> Option<std::ops::Range<usize>> {
        let blocks = self.blocks();
        let start = blocks.iter().position(|block| block.id == id)?;
        let indent = blocks[start].indent;
        let column = blocks[start].column;
        let end = blocks[start + 1..]
            .iter()
            .position(|block| block.indent <= indent || block.column != column)
            .map_or(blocks.len(), |offset| start + 1 + offset);
        Some(start..end)
    }

    /// Move o bloco, com os filhos, para antes ou depois de `anchor` (arrastar).
    /// Antes: fica no nível de `anchor`. Depois: logo abaixo da linha de
    /// `anchor`, no nível do primeiro filho dele se tiver filhos. Devolve se
    /// algo mudou; soltar dentro de si mesmo não faz nada.
    pub fn move_with_children(
        &mut self,
        id: BlockId,
        anchor: BlockId,
        after: bool,
    ) -> DocResult<bool> {
        let blocks = self.blocks();
        let moving = self.subtree(id).ok_or(DocError::BlockNotFound(id))?;
        let anchor_index = self
            .index_of(anchor)
            .ok_or(DocError::BlockNotFound(anchor))?;
        if moving.contains(&anchor_index) {
            return Ok(false);
        }
        let anchor_block = &blocks[anchor_index];
        let new_indent = match blocks.get(anchor_index + 1) {
            Some(next)
                if after
                    && next.indent > anchor_block.indent
                    && next.column == anchor_block.column =>
            {
                next.indent
            }
            _ => anchor_block.indent,
        };
        // Soltar ao lado de um bloco de uma coluna põe o grupo nela.
        let slot = anchor_block.column;

        // Ordem desejada: tira o grupo e põe junto da âncora.
        let group: Vec<BlockId> = blocks[moving.clone()]
            .iter()
            .map(|block| block.id)
            .collect();
        let mut order: Vec<BlockId> = blocks
            .iter()
            .map(|block| block.id)
            .filter(|block| !group.contains(block))
            .collect();
        let at = order
            .iter()
            .position(|block| *block == anchor)
            .expect("âncora fora do grupo")
            + usize::from(after);
        order.splice(at..at, group.iter().copied());

        let current: Vec<BlockId> = blocks.iter().map(|block| block.id).collect();
        let delta = new_indent as i16 - blocks[moving.start].indent as i16;
        let same_slot = blocks[moving.clone()]
            .iter()
            .all(|block| block.column == slot);
        if order == current && delta == 0 && same_slot {
            return Ok(false);
        }

        self.reorder(&current, &order)?;
        for block in &blocks[moving] {
            let (_, map) = self.map_of(block.id)?;
            if delta != 0 {
                let indent = (block.indent as i16 + delta).clamp(0, MAX_INDENT as i16);
                map.insert("indent", indent as i64)?;
            }
            if block.column != slot {
                Self::write_slot(&map, slot)?;
            }
        }
        self.normalize_columns()?;
        self.commit();
        Ok(true)
    }

    /// Move o bloco, com os filhos, para uma coluna nova logo à direita de
    /// `anchor` (arrastar para o lado). Se `anchor` não está em colunas, ele e
    /// os filhos viram a primeira coluna de um grupo novo. Devolve se algo
    /// mudou; um grupo já com [`MAX_COLUMNS`] colunas não recebe outra.
    pub fn move_beside(&mut self, id: BlockId, anchor: BlockId) -> DocResult<bool> {
        let blocks = self.blocks();
        let moving = self.subtree(id).ok_or(DocError::BlockNotFound(id))?;
        let anchor_index = self
            .index_of(anchor)
            .ok_or(DocError::BlockNotFound(anchor))?;
        if moving.contains(&anchor_index) {
            return Ok(false);
        }
        let anchor_block = blocks[anchor_index].clone();
        let groups = column_groups(&blocks);
        let current_group = groups
            .iter()
            .find(|group| group.range.contains(&anchor_index));

        // Os blocos que formam a coluna da âncora (a coluna inteira, ou o
        // bloco com os filhos se ainda não há colunas) e o slot da coluna nova.
        let (left, slot) = match (anchor_block.column, current_group) {
            (Some(anchor_slot), Some(group)) => {
                let moving_alone = group.columns.iter().any(|column| {
                    !column.is_empty() && column.iter().all(|index| moving.contains(index))
                });
                if group.columns.len() >= MAX_COLUMNS && !moving_alone {
                    return Ok(false);
                }
                let column = group
                    .columns
                    .iter()
                    .find(|column| column.contains(&anchor_index))
                    .expect("a âncora está numa coluna do grupo");
                (
                    column.clone(),
                    ColumnSlot {
                        group: anchor_slot.group,
                        index: anchor_slot.index.saturating_add(1),
                    },
                )
            }
            _ => {
                let range = self
                    .subtree(anchor)
                    .ok_or(DocError::BlockNotFound(anchor))?;
                (
                    range.collect(),
                    ColumnSlot {
                        group: Uuid::now_v7(),
                        index: 1,
                    },
                )
            }
        };
        if anchor_block.column.is_none() {
            let base = anchor_block.indent;
            for index in &left {
                let block = &blocks[*index];
                let (_, map) = self.map_of(block.id)?;
                Self::write_slot(
                    &map,
                    Some(ColumnSlot {
                        group: slot.group,
                        index: 0,
                    }),
                )?;
                if base > 0 {
                    map.insert("indent", (block.indent - base) as i64)?;
                }
            }
        } else {
            // Abre espaço: as colunas à direita da âncora andam uma casa.
            for (index, block) in blocks.iter().enumerate() {
                if let Some(other) = block.column
                    && other.group == slot.group
                    && other.index >= slot.index
                    && !moving.contains(&index)
                {
                    let (_, map) = self.map_of(block.id)?;
                    Self::write_slot(
                        &map,
                        Some(ColumnSlot {
                            group: other.group,
                            index: other.index + 1,
                        }),
                    )?;
                }
            }
        }

        // O bloco vai logo depois do último bloco da coluna da âncora.
        let last = blocks[*left.last().expect("coluna com blocos")].id;
        let group_ids: Vec<BlockId> = blocks[moving.clone()]
            .iter()
            .map(|block| block.id)
            .collect();
        let current: Vec<BlockId> = blocks.iter().map(|block| block.id).collect();
        let mut order: Vec<BlockId> = current
            .iter()
            .copied()
            .filter(|block| !group_ids.contains(block))
            .collect();
        let at = order
            .iter()
            .position(|block| *block == last)
            .expect("o último da coluna fica")
            + 1;
        order.splice(at..at, group_ids.iter().copied());
        self.reorder(&current, &order)?;
        let base = blocks[moving.start].indent;
        for block in &blocks[moving] {
            let (_, map) = self.map_of(block.id)?;
            Self::write_slot(&map, Some(slot))?;
            if base > 0 {
                map.insert("indent", (block.indent - base) as i64)?;
            }
        }
        self.normalize_columns()?;
        self.commit();
        Ok(true)
    }

    /// Leva os blocos da ordem `current` para a ordem `order`, movendo cada
    /// um para a posição final, do primeiro ao último.
    fn reorder(&self, current: &[BlockId], order: &[BlockId]) -> DocResult<()> {
        let list = self.list();
        let mut live = current.to_vec();
        for (target, id) in order.iter().enumerate() {
            let from = live
                .iter()
                .position(|block| block == id)
                .expect("bloco da lista");
            if from != target {
                list.mov(from, target)?;
                let moved = live.remove(from);
                live.insert(target, moved);
            }
        }
        Ok(())
    }

    /// Arruma as colunas depois de mover ou apagar blocos: cada grupo fica
    /// junto e em ordem de coluna, as colunas são numeradas 0, 1, 2… sem
    /// buracos, e um grupo que ficou com uma coluna só deixa de ser grupo.
    /// Não faz commit.
    fn normalize_columns(&mut self) -> DocResult<()> {
        let blocks = self.blocks();
        if blocks.iter().all(|block| block.column.is_none()) {
            return Ok(());
        }
        let current: Vec<BlockId> = blocks.iter().map(|block| block.id).collect();
        let mut order = Vec::with_capacity(blocks.len());
        let mut slots: Vec<(BlockId, Option<ColumnSlot>)> = Vec::new();
        let mut seen = HashSet::new();
        let mut start = 0;
        while start < blocks.len() {
            let Some(slot) = blocks[start].column else {
                order.push(blocks[start].id);
                start += 1;
                continue;
            };
            let end = blocks[start..]
                .iter()
                .position(|block| block.column.map(|other| other.group) != Some(slot.group))
                .map_or(blocks.len(), |offset| start + offset);
            // O mesmo grupo em dois trechos (edições de outro dispositivo): o
            // segundo vira um grupo à parte.
            let group = if seen.insert(slot.group) {
                slot.group
            } else {
                Uuid::now_v7()
            };
            let run = &blocks[start..end];
            let mut indexes: Vec<u8> = run
                .iter()
                .filter_map(|block| block.column.map(|slot| slot.index))
                .collect();
            indexes.sort_unstable();
            indexes.dedup();
            let mut sorted: Vec<&Block> = run.iter().collect();
            sorted.sort_by_key(|block| block.column.map_or(0, |slot| slot.index));
            for block in sorted {
                order.push(block.id);
                let wanted = (indexes.len() > 1).then(|| ColumnSlot {
                    group,
                    index: indexes
                        .iter()
                        .position(|index| Some(*index) == block.column.map(|slot| slot.index))
                        .unwrap_or(0) as u8,
                });
                if wanted != block.column {
                    slots.push((block.id, wanted));
                }
            }
            start = end;
        }
        if order != current {
            self.reorder(&current, &order)?;
        }
        for (id, slot) in slots {
            Self::write_slot(&self.map_of(id)?.1, slot)?;
        }
        Ok(())
    }

    // Formatação

    /// Reaplica `spans` em `text`, deslocados `offset` bytes.
    fn apply_spans(text: &LoroText, spans: &[Span], offset: usize) -> DocResult<()> {
        for span in spans {
            let range = span.range.start + offset..span.range.end + offset;
            for mark in Mark::ALL {
                if span.marks.has(mark) {
                    text.mark_utf8(range.clone(), mark.key(), true)?;
                }
            }
            if let Some(url) = &span.marks.link {
                text.mark_utf8(range.clone(), marks::LINK_KEY, url.as_str())?;
            }
        }
        Ok(())
    }

    /// Aplica `spans` ao texto do bloco, deslocados `offset` bytes (para colar
    /// texto formatado no meio de um bloco).
    pub fn add_spans(&mut self, id: BlockId, spans: &[Span], offset: usize) -> DocResult<()> {
        let (_, map) = self.map_of(id)?;
        Self::apply_spans(&Self::text_of(&map)?, spans, offset)?;
        self.commit();
        Ok(())
    }

    /// Tira todas as marcas de `range`.
    fn clear_marks(text: &LoroText, content: &str, range: std::ops::Range<usize>) -> DocResult<()> {
        let spans = marks::read_spans(text);
        for mark in Mark::ALL {
            if spans.iter().any(|span| span.marks.has(mark)) {
                Self::unmark(text, content, range.clone(), mark.key())?;
            }
        }
        if spans.iter().any(|span| span.marks.link.is_some()) {
            Self::unmark(text, content, range, marks::LINK_KEY)?;
        }
        Ok(())
    }

    /// `range` em fronteiras de caractere e dentro do texto, ou `None` se vazio.
    fn clamp_range(text: &str, range: std::ops::Range<usize>) -> Option<std::ops::Range<usize>> {
        let start = floor_char_boundary(text, range.start);
        let end = floor_char_boundary(text, range.end.max(range.start));
        (start < end).then_some(start..end)
    }

    fn unmark(
        text: &LoroText,
        content: &str,
        range: std::ops::Range<usize>,
        key: &str,
    ) -> DocResult<()> {
        // O Loro só desmarca em posições Unicode.
        let start = content[..range.start].chars().count();
        let end = start + content[range].chars().count();
        text.unmark(start..end, key)?;
        Ok(())
    }

    /// Liga a marca em `range` ou, se o trecho todo já a tem, desliga.
    /// Devolve se a marca ficou ligada.
    pub fn toggle_mark(
        &mut self,
        id: BlockId,
        range: std::ops::Range<usize>,
        mark: Mark,
    ) -> DocResult<bool> {
        let block = self.block(id).ok_or(DocError::BlockNotFound(id))?;
        let Some(range) = Self::clamp_range(&block.text, range) else {
            return Ok(false);
        };
        let (_, map) = self.map_of(id)?;
        let text = Self::text_of(&map)?;
        let on = !marks::covers(&block.spans, &range, |marks| marks.has(mark));
        if on {
            text.mark_utf8(range, mark.key(), true)?;
        } else {
            Self::unmark(&text, &block.text, range, mark.key())?;
        }
        self.commit();
        Ok(on)
    }

    /// Liga `range` a `url`, ou tira o link com `None`.
    pub fn set_link(
        &mut self,
        id: BlockId,
        range: std::ops::Range<usize>,
        url: Option<&str>,
    ) -> DocResult<()> {
        let block = self.block(id).ok_or(DocError::BlockNotFound(id))?;
        let Some(range) = Self::clamp_range(&block.text, range) else {
            return Ok(());
        };
        let (_, map) = self.map_of(id)?;
        let text = Self::text_of(&map)?;
        match url.map(str::trim).filter(|url| !url.is_empty()) {
            Some(url) => text.mark_utf8(range, marks::LINK_KEY, url)?,
            None => Self::unmark(&text, &block.text, range, marks::LINK_KEY)?,
        }
        self.commit();
        Ok(())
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

#[cfg(test)]
// Listas de faixas (`[3..8]`) são o resultado esperado, não um `Vec` da faixa.
#[allow(clippy::single_range_in_vec_init)]
mod tests {
    use super::*;

    fn kinds_and_texts(doc: &PageDoc) -> Vec<(BlockKind, String)> {
        doc.blocks()
            .into_iter()
            .map(|block| (block.kind, block.text))
            .collect()
    }

    #[test]
    fn new_page_has_one_empty_paragraph_and_nothing_to_undo() {
        let mut doc = PageDoc::new();
        assert_eq!(
            kinds_and_texts(&doc),
            [(BlockKind::Paragraph, String::new())]
        );
        assert!(!doc.undo());
    }

    #[test]
    fn snapshot_round_trips() {
        let mut doc = PageDoc::with_blocks(&[
            (BlockKind::Heading1, 0, "Título"),
            (BlockKind::Todo, 1, "Tarefa"),
        ]);
        let todo = doc.blocks()[1].id;
        doc.set_checked(todo, true).unwrap();
        doc.set_lang(doc.blocks()[0].id, "rust").unwrap();
        let restored = PageDoc::from_snapshot(&doc.snapshot()).unwrap();
        assert_eq!(restored.blocks(), doc.blocks());
        assert!(restored.blocks()[1].checked);
        assert!(PageDoc::from_snapshot(b"lixo").is_err());
    }

    #[test]
    fn set_text_applies_only_the_change() {
        let mut doc = PageDoc::with_blocks(&[(BlockKind::Paragraph, 0, "olá mundo")]);
        let id = doc.blocks()[0].id;
        for text in ["olá, mundo", "olá, mundão!", "", "ção 🚀 ok", "ção ok"] {
            doc.set_text(id, text).unwrap();
            assert_eq!(doc.block(id).unwrap().text, text);
        }
    }

    #[test]
    fn changed_range_handles_multibyte_text() {
        assert_eq!(changed_range("abc", "abc"), (3, 3, 3));
        assert_eq!(changed_range("abc", "aXc"), (1, 2, 2));
        assert_eq!(changed_range("aaa", "aa"), (2, 3, 2));
        assert_eq!(changed_range("ação", "açõo"), (3, 5, 5));
        assert_eq!(changed_range("", "é"), (0, 0, 2));
    }

    #[test]
    fn split_moves_the_tail_and_continues_lists() {
        let mut doc = PageDoc::with_blocks(&[
            (BlockKind::Heading2, 0, "Instalação rápida"),
            (BlockKind::Bullet, 1, "um dois"),
        ]);
        let blocks = doc.blocks();
        let below = doc.split(blocks[0].id, "Instalação".len()).unwrap();
        assert_eq!(doc.block(below).unwrap().kind, BlockKind::Paragraph);
        assert_eq!(doc.block(below).unwrap().text, " rápida");
        assert_eq!(doc.block(blocks[0].id).unwrap().text, "Instalação");

        let item = doc.split(blocks[1].id, 3).unwrap();
        let item = doc.block(item).unwrap();
        assert_eq!(
            (item.kind, item.indent, item.text.as_str()),
            (BlockKind::Bullet, 1, "dois")
        );
    }

    #[test]
    fn split_at_start_pushes_the_block_down() {
        let mut doc = PageDoc::with_blocks(&[(BlockKind::Todo, 0, "tarefa")]);
        let id = doc.blocks()[0].id;
        doc.set_checked(id, true).unwrap();
        assert_eq!(doc.split(id, 0).unwrap(), id);
        let blocks = doc.blocks();
        assert_eq!(blocks.len(), 2);
        assert_eq!((blocks[0].text.as_str(), blocks[0].checked), ("", false));
        assert_eq!(blocks[1].id, id);
    }

    #[test]
    fn merge_joins_text_and_removes_dividers() {
        let mut doc = PageDoc::with_blocks(&[
            (BlockKind::Paragraph, 0, "Olá"),
            (BlockKind::Paragraph, 0, " mundo"),
            (BlockKind::Divider, 0, ""),
            (BlockKind::Paragraph, 0, "fim"),
        ]);
        let blocks = doc.blocks();
        assert_eq!(doc.merge_with_previous(blocks[0].id).unwrap(), None);
        assert_eq!(
            doc.merge_with_previous(blocks[1].id).unwrap(),
            Some((blocks[0].id, 4))
        );
        assert_eq!(
            doc.merge_with_previous(blocks[3].id).unwrap(),
            Some((blocks[3].id, 0))
        );
        assert_eq!(
            kinds_and_texts(&doc),
            [
                (BlockKind::Paragraph, "Olá mundo".into()),
                (BlockKind::Paragraph, "fim".into())
            ]
        );
    }

    #[test]
    fn indent_is_limited_by_the_previous_block() {
        let mut doc = PageDoc::with_blocks(&[
            (BlockKind::Bullet, 0, "a"),
            (BlockKind::Bullet, 0, "b"),
            (BlockKind::Bullet, 0, "c"),
        ]);
        let ids: Vec<_> = doc.blocks().iter().map(|block| block.id).collect();
        assert!(!doc.indent(ids[0], 1).unwrap(), "o primeiro não indenta");
        assert!(doc.indent(ids[1], 1).unwrap());
        assert!(!doc.indent(ids[1], 1).unwrap(), "no máximo um nível abaixo");
        assert!(doc.indent(ids[2], 1).unwrap());
        assert!(doc.indent(ids[2], 1).unwrap());
        assert_eq!(doc.block(ids[2]).unwrap().indent, 2);
        assert!(doc.indent(ids[2], -1).unwrap());
        assert!(doc.indent(ids[2], -1).unwrap());
        assert!(!doc.indent(ids[2], -1).unwrap());
    }

    #[test]
    fn delete_keeps_at_least_one_block_and_move_reorders() {
        let mut doc = PageDoc::with_blocks(&[
            (BlockKind::Paragraph, 0, "a"),
            (BlockKind::Paragraph, 0, "b"),
            (BlockKind::Paragraph, 0, "c"),
        ]);
        let ids: Vec<_> = doc.blocks().iter().map(|block| block.id).collect();
        doc.move_block(ids[0], 2).unwrap();
        assert_eq!(doc.plain_text(), "b\nc\na");
        for id in ids {
            doc.delete(id).unwrap();
        }
        assert_eq!(
            kinds_and_texts(&doc),
            [(BlockKind::Paragraph, String::new())]
        );
    }

    #[test]
    fn undo_and_redo_restore_structure_and_text() {
        let mut doc = PageDoc::with_blocks(&[(BlockKind::Paragraph, 0, "Olá")]);
        let id = doc.blocks()[0].id;
        doc.set_text(id, "Olá mundo").unwrap();
        doc.checkpoint();
        let below = doc.split(id, 3).unwrap();
        doc.checkpoint();
        doc.set_kind(below, BlockKind::Quote).unwrap();
        assert_eq!(doc.len(), 2);

        assert!(doc.undo());
        assert_eq!(doc.block(below).unwrap().kind, BlockKind::Paragraph);
        assert!(doc.undo());
        assert_eq!(
            kinds_and_texts(&doc),
            [(BlockKind::Paragraph, "Olá mundo".into())]
        );
        assert!(doc.redo());
        assert_eq!(doc.len(), 2);
    }

    #[test]
    fn welcome_page_has_content_and_no_history() {
        let mut doc = PageDoc::welcome();
        assert!(doc.len() > 5);
        assert_eq!(doc.blocks().last().unwrap().lang, "rust");
        let formatted = doc
            .blocks()
            .into_iter()
            .find(|block| block.text.starts_with("Selecione"))
            .unwrap();
        assert_eq!(formatted.spans.len(), 5);
        assert!(!doc.undo());
    }

    fn bold_ranges(doc: &PageDoc, id: BlockId) -> Vec<std::ops::Range<usize>> {
        doc.block(id)
            .unwrap()
            .spans
            .into_iter()
            .filter(|span| span.marks.bold)
            .map(|span| span.range)
            .collect()
    }

    #[test]
    fn toggle_mark_marks_and_unmarks() {
        let mut doc = PageDoc::with_blocks(&[(BlockKind::Paragraph, 0, "ação rápida")]);
        let id = doc.blocks()[0].id;
        assert!(doc.toggle_mark(id, 0..5, Mark::Bold).unwrap());
        assert_eq!(bold_ranges(&doc, id), [0..5]);
        // Parte do trecho já em negrito: liga no resto. 9 cai no meio do "á"
        // e é arredondado para 8.
        assert!(doc.toggle_mark(id, 3..9, Mark::Bold).unwrap());
        assert_eq!(bold_ranges(&doc, id), [0..8]);
        // Tudo em negrito: desliga só o pedaço pedido.
        assert!(!doc.toggle_mark(id, 0..3, Mark::Bold).unwrap());
        assert_eq!(bold_ranges(&doc, id), [3..8]);
        assert!(
            !doc.toggle_mark(id, 4..4, Mark::Bold).unwrap(),
            "trecho vazio não faz nada"
        );
    }

    #[test]
    fn marks_do_not_grow_when_typing_at_their_edge() {
        let mut doc = PageDoc::with_blocks(&[(BlockKind::Paragraph, 0, "ab cd")]);
        let id = doc.blocks()[0].id;
        doc.toggle_mark(id, 0..2, Mark::Bold).unwrap();
        doc.toggle_mark(id, 3..5, Mark::Code).unwrap();
        // Uma edição por vez, como o editor faz ao digitar.
        doc.set_text(id, "abX cd").unwrap();
        doc.set_text(id, "abX cdY").unwrap();
        let spans = doc.block(id).unwrap().spans;
        assert_eq!(spans[0].range, 0..2, "negrito não cresce");
        assert!(spans[0].marks.bold);
        assert_eq!(spans[1].range, 4..6, "código não cresce");
    }

    #[test]
    fn links_are_set_and_removed() {
        let mut doc = PageDoc::with_blocks(&[(BlockKind::Paragraph, 0, "veja a doc")]);
        let id = doc.blocks()[0].id;
        doc.set_link(id, 7..10, Some("https://loro.dev")).unwrap();
        let spans = doc.block(id).unwrap().spans;
        assert_eq!(spans.len(), 1);
        assert_eq!(spans[0].range, 7..10);
        assert_eq!(spans[0].marks.link.as_deref(), Some("https://loro.dev"));
        doc.set_link(id, 7..10, None).unwrap();
        assert!(doc.block(id).unwrap().spans.is_empty());
    }

    #[test]
    fn split_and_merge_keep_the_formatting() {
        let mut doc = PageDoc::with_blocks(&[(BlockKind::Paragraph, 0, "um dois três")]);
        let id = doc.blocks()[0].id;
        doc.toggle_mark(id, 3..7, Mark::Bold).unwrap(); // "dois"
        let below = doc.split(id, 5).unwrap(); // "um do" | "is três"
        assert_eq!(bold_ranges(&doc, id), [3..5]);
        assert_eq!(bold_ranges(&doc, below), [0..2]);
        let (target, _) = doc.merge_with_previous(below).unwrap().unwrap();
        assert_eq!(target, id);
        assert_eq!(doc.block(id).unwrap().text, "um dois três");
        assert_eq!(bold_ranges(&doc, id), [3..7]);
    }

    #[test]
    fn formatting_survives_snapshots_and_undo() {
        let mut doc = PageDoc::with_blocks(&[(BlockKind::Paragraph, 0, "texto")]);
        let id = doc.blocks()[0].id;
        doc.checkpoint();
        doc.toggle_mark(id, 0..5, Mark::Italic).unwrap();
        let restored = PageDoc::from_snapshot(&doc.snapshot()).unwrap();
        assert!(restored.block(id).unwrap().spans[0].marks.italic);
        assert!(doc.undo());
        assert!(doc.block(id).unwrap().spans.is_empty());
    }

    fn outline(doc: &PageDoc) -> Vec<(u8, String)> {
        doc.blocks()
            .into_iter()
            .map(|block| (block.indent, block.text))
            .collect()
    }

    fn sample_outline() -> PageDoc {
        PageDoc::with_blocks(&[
            (BlockKind::Bullet, 0, "A"),
            (BlockKind::Bullet, 1, "A1"),
            (BlockKind::Bullet, 1, "A2"),
            (BlockKind::Bullet, 0, "B"),
            (BlockKind::Bullet, 0, "C"),
            (BlockKind::Bullet, 1, "C1"),
        ])
    }

    fn id_of(doc: &PageDoc, text: &str) -> BlockId {
        doc.blocks()
            .into_iter()
            .find(|block| block.text == text)
            .unwrap()
            .id
    }

    fn layout(doc: &PageDoc) -> Vec<Vec<Vec<String>>> {
        let blocks = doc.blocks();
        column_groups(&blocks)
            .into_iter()
            .map(|group| {
                group
                    .columns
                    .into_iter()
                    .map(|column| column.into_iter().map(|i| blocks[i].text.clone()).collect())
                    .collect()
            })
            .collect()
    }

    fn texts(doc: &PageDoc) -> Vec<String> {
        doc.blocks().into_iter().map(|block| block.text).collect()
    }

    #[test]
    fn dropping_beside_a_block_makes_two_columns() {
        let mut doc = PageDoc::with_blocks(&[
            (BlockKind::Paragraph, 0, "A"),
            (BlockKind::Paragraph, 0, "B"),
            (BlockKind::Paragraph, 0, "C"),
        ]);
        let (a, c) = (id_of(&doc, "A"), id_of(&doc, "C"));
        assert!(doc.move_beside(c, a).unwrap());
        assert_eq!(texts(&doc), ["A", "C", "B"]);
        assert_eq!(layout(&doc), vec![vec![vec!["A"], vec!["C"]]]);
        assert!(doc.block(id_of(&doc, "B")).unwrap().column.is_none());

        // Uma terceira coluna entre as duas.
        let b = id_of(&doc, "B");
        assert!(doc.move_beside(b, a).unwrap());
        assert_eq!(layout(&doc), vec![vec![vec!["A"], vec!["B"], vec!["C"]]]);
        assert_eq!(texts(&doc), ["A", "B", "C"]);

        // Sobrevive ao snapshot.
        let reopened = PageDoc::from_snapshot(&doc.snapshot()).unwrap();
        assert_eq!(layout(&reopened), layout(&doc));
    }

    #[test]
    fn blocks_join_and_leave_columns() {
        let mut doc = PageDoc::with_blocks(&[
            (BlockKind::Paragraph, 0, "A"),
            (BlockKind::Paragraph, 0, "B"),
            (BlockKind::Paragraph, 0, "C"),
            (BlockKind::Paragraph, 0, "D"),
        ]);
        let (a, b, c, d) = (
            id_of(&doc, "A"),
            id_of(&doc, "B"),
            id_of(&doc, "C"),
            id_of(&doc, "D"),
        );
        doc.move_beside(b, a).unwrap();
        // Soltar embaixo de um bloco de coluna entra na coluna.
        assert!(doc.move_with_children(c, a, true).unwrap());
        assert_eq!(layout(&doc), vec![vec![vec!["A", "C"], vec!["B"]]]);
        // Enter no fim de um bloco da coluna continua nela.
        let new = doc.insert_after(c, BlockKind::Paragraph, "E").unwrap();
        assert_eq!(doc.block(new).unwrap().column, doc.block(c).unwrap().column);
        assert_eq!(layout(&doc), vec![vec![vec!["A", "C", "E"], vec!["B"]]]);
        // Tirar o único bloco de uma coluna desfaz o grupo.
        assert!(doc.move_with_children(b, d, true).unwrap());
        assert!(layout(&doc).is_empty());
        assert!(doc.blocks().iter().all(|block| block.column.is_none()));
        assert_eq!(texts(&doc), ["A", "C", "E", "D", "B"]);
    }

    #[test]
    fn deleting_a_column_renumbers_the_rest() {
        let mut doc = PageDoc::with_blocks(&[
            (BlockKind::Paragraph, 0, "A"),
            (BlockKind::Paragraph, 0, "B"),
            (BlockKind::Paragraph, 0, "C"),
        ]);
        let (a, b, c) = (id_of(&doc, "A"), id_of(&doc, "B"), id_of(&doc, "C"));
        doc.move_beside(b, a).unwrap();
        doc.move_beside(c, b).unwrap();
        assert_eq!(layout(&doc), vec![vec![vec!["A"], vec!["B"], vec!["C"]]]);
        doc.delete(b).unwrap();
        assert_eq!(layout(&doc), vec![vec![vec!["A"], vec!["C"]]]);
        assert_eq!(doc.block(c).unwrap().column.unwrap().index, 1);
    }

    #[test]
    fn backspace_does_not_merge_across_columns() {
        let mut doc = PageDoc::with_blocks(&[
            (BlockKind::Paragraph, 0, "A"),
            (BlockKind::Paragraph, 0, "B"),
            (BlockKind::Paragraph, 0, ""),
        ]);
        let (a, b, empty) = (id_of(&doc, "A"), id_of(&doc, "B"), id_of(&doc, ""));
        doc.move_beside(b, a).unwrap();
        doc.move_with_children(empty, b, true).unwrap();
        assert_eq!(layout(&doc), vec![vec![vec!["A"], vec!["B", ""]]]);
        assert_eq!(doc.merge_with_previous(b).unwrap(), None);
        // O vazio de baixo junta com o B, na mesma coluna.
        assert_eq!(doc.merge_with_previous(empty).unwrap(), Some((b, 1)));
    }

    #[test]
    fn children_stay_with_their_column() {
        let mut doc = PageDoc::with_blocks(&[
            (BlockKind::Toggle, 0, "T"),
            (BlockKind::Paragraph, 1, "T1"),
            (BlockKind::Bullet, 0, "X"),
            (BlockKind::Bullet, 1, "X1"),
        ]);
        let (t, x) = (id_of(&doc, "T"), id_of(&doc, "X"));
        assert!(doc.move_beside(x, t).unwrap());
        assert_eq!(layout(&doc), vec![vec![vec!["T", "T1"], vec!["X", "X1"]]]);
        assert_eq!(doc.subtree(t), Some(0..2));
        doc.set_collapsed(t, true).unwrap();
        assert_eq!(
            PageDoc::hidden_blocks(&doc.blocks()),
            [false, true, false, false]
        );
        // O primeiro bloco de uma coluna não indenta sob a coluna vizinha.
        assert!(!doc.indent(x, 1).unwrap());
    }

    #[test]
    fn groups_have_at_most_max_columns() {
        let blocks: Vec<(BlockKind, u8, String)> = (0..=MAX_COLUMNS)
            .map(|n| (BlockKind::Paragraph, 0, n.to_string()))
            .collect();
        let refs: Vec<(BlockKind, u8, &str)> = blocks
            .iter()
            .map(|(k, i, t)| (*k, *i, t.as_str()))
            .collect();
        let mut doc = PageDoc::with_blocks(&refs);
        for n in 1..MAX_COLUMNS {
            let (left, right) = (
                id_of(&doc, &(n - 1).to_string()),
                id_of(&doc, &n.to_string()),
            );
            assert!(doc.move_beside(right, left).unwrap());
        }
        let last = id_of(&doc, &MAX_COLUMNS.to_string());
        assert!(!doc.move_beside(last, id_of(&doc, "0")).unwrap());
        assert_eq!(layout(&doc)[0].len(), MAX_COLUMNS);
    }

    #[test]
    fn subtree_spans_the_indented_children() {
        let doc = sample_outline();
        assert_eq!(doc.subtree(id_of(&doc, "A")), Some(0..3));
        assert_eq!(doc.subtree(id_of(&doc, "A1")), Some(1..2));
        assert_eq!(doc.subtree(id_of(&doc, "C")), Some(4..6));
    }

    #[test]
    fn moving_takes_the_children_along() {
        let mut doc = sample_outline();
        let (a, c) = (id_of(&doc, "A"), id_of(&doc, "C"));
        assert!(doc.move_with_children(a, c, false).unwrap());
        assert_eq!(
            outline(&doc),
            [
                (0, "B"),
                (0, "A"),
                (1, "A1"),
                (1, "A2"),
                (0, "C"),
                (1, "C1")
            ]
            .map(|(i, t)| (i, t.to_string()))
        );
    }

    #[test]
    fn dropping_after_a_parent_makes_a_first_child() {
        let mut doc = sample_outline();
        let (b, c) = (id_of(&doc, "B"), id_of(&doc, "C"));
        assert!(doc.move_with_children(b, c, true).unwrap());
        assert_eq!(
            outline(&doc),
            [
                (0, "A"),
                (1, "A1"),
                (1, "A2"),
                (0, "C"),
                (1, "B"),
                (1, "C1")
            ]
            .map(|(i, t)| (i, t.to_string()))
        );
        // E um filho arrastado para antes de uma raiz sobe de nível, com os filhos.
        let a1 = id_of(&doc, "A1");
        let a = id_of(&doc, "A");
        assert!(doc.move_with_children(a1, a, false).unwrap());
        assert_eq!(outline(&doc)[0], (0, "A1".to_string()));
    }

    #[test]
    fn dropping_into_itself_does_nothing() {
        let mut doc = sample_outline();
        let (a, a2, b) = (id_of(&doc, "A"), id_of(&doc, "A2"), id_of(&doc, "B"));
        assert!(!doc.move_with_children(a, a2, true).unwrap());
        assert!(!doc.move_with_children(a, a, false).unwrap());
        // B depois de A2 (sem filhos) entra no nível de A2: vira filho de A.
        assert!(doc.move_with_children(b, a2, true).unwrap());
        assert_eq!(outline(&doc)[3], (1, "B".to_string()));
    }

    #[test]
    fn asset_blocks_keep_their_file_and_size() {
        let mut doc = PageDoc::new();
        let asset = AssetInfo {
            id: "ab12.png".into(),
            name: "print.png".into(),
            size: 2048,
            dimensions: Some((800, 400)),
        };
        let id = doc.insert_asset(1, BlockKind::Image, &asset).unwrap();
        doc.set_text(id, "Tela inicial").unwrap();
        doc.set_image_width(id, 0.05).unwrap();
        let block = PageDoc::from_snapshot(&doc.snapshot())
            .unwrap()
            .block(id)
            .unwrap();
        assert_eq!(block.kind, BlockKind::Image);
        assert_eq!((block.asset.as_str(), block.file_size), ("ab12.png", 2048));
        assert_eq!(block.dimensions, Some((800, 400)));
        assert_eq!(block.width, MIN_IMAGE_WIDTH, "largura mínima");
        assert_eq!(
            doc.plain_text(),
            "\nTela inicial",
            "a legenda entra na busca"
        );
        assert!(BlockKind::Image.has_text() && !BlockKind::File.has_text());
    }

    #[test]
    fn linked_pages_are_found_in_links() {
        let (a, b) = (crate::PageId::new(), crate::PageId::new());
        let mut doc = PageDoc::with_blocks(&[
            (BlockKind::Paragraph, 0, "veja Alfa e Beta"),
            (BlockKind::Bullet, 0, "Alfa de novo, e um site"),
        ]);
        let ids: Vec<_> = doc.blocks().iter().map(|block| block.id).collect();
        doc.set_link(ids[0], 5..9, Some(&crate::page_link(a)))
            .unwrap();
        doc.set_link(ids[0], 12..16, Some(&crate::page_link(b)))
            .unwrap();
        doc.set_link(ids[1], 0..4, Some(&crate::page_link(a)))
            .unwrap();
        doc.set_link(ids[1], 19..23, Some("https://site")).unwrap();
        assert_eq!(doc.linked_pages(), [a, b]);
    }

    #[test]
    fn collapsed_toggles_hide_their_children() {
        let mut doc = PageDoc::with_blocks(&[
            (BlockKind::Toggle, 0, "Detalhes"),
            (BlockKind::Paragraph, 1, "escondido"),
            (BlockKind::Bullet, 2, "também"),
            (BlockKind::Paragraph, 0, "visível"),
        ]);
        let toggle = doc.blocks()[0].id;
        assert_eq!(PageDoc::hidden_blocks(&doc.blocks()), [false; 4]);
        doc.set_collapsed(toggle, true).unwrap();
        assert!(doc.block(toggle).unwrap().collapsed);
        assert_eq!(
            PageDoc::hidden_blocks(&doc.blocks()),
            [false, true, true, false]
        );
    }

    fn table() -> (PageDoc, BlockId) {
        let mut doc = PageDoc::new();
        let cells = vec![
            vec!["Nome".to_string(), "Porta".to_string()],
            vec!["api".to_string(), "8080".to_string()],
        ];
        let id = doc.insert_table(1, &cells).unwrap();
        (doc, id)
    }

    #[test]
    fn tables_store_cells_and_change_shape() {
        let (mut doc, id) = table();
        assert_eq!(doc.block(id).unwrap().cells[1], ["api", "8080"]);
        doc.set_cell(id, 1, 1, "9090").unwrap();
        doc.insert_table_row(id, 2).unwrap();
        doc.insert_table_column(id, 1).unwrap();
        let cells = doc.block(id).unwrap().cells;
        assert_eq!(
            cells,
            [["Nome", "", "Porta"], ["api", "", "9090"], ["", "", ""]]
        );
        doc.delete_table_column(id, 1).unwrap();
        doc.delete_table_row(id, 2).unwrap();
        assert_eq!(
            doc.block(id).unwrap().cells,
            [["Nome", "Porta"], ["api", "9090"]]
        );
        assert!(doc.plain_text().contains("api\t9090"), "entra na busca");
        let restored = PageDoc::from_snapshot(&doc.snapshot()).unwrap();
        assert_eq!(restored.block(id).unwrap().cells[1], ["api", "9090"]);
    }

    #[test]
    fn tables_keep_at_least_one_row_and_column() {
        let mut doc = PageDoc::new();
        let id = doc.insert_table(1, &[vec!["só".to_string()]]).unwrap();
        doc.delete_table_row(id, 0).unwrap();
        doc.delete_table_column(id, 0).unwrap();
        assert_eq!(doc.block(id).unwrap().cells, [["só"]]);
    }

    #[test]
    fn unknown_kinds_read_as_paragraphs() {
        assert_eq!(BlockKind::parse("kanban"), BlockKind::Paragraph);
        for kind in BlockKind::ALL {
            assert_eq!(BlockKind::parse(kind.as_str()), kind);
        }
    }

    #[test]
    fn markdown_shortcuts() {
        assert_eq!(
            markdown_shortcut("## Título"),
            Some((BlockKind::Heading2, 3, false))
        );
        assert_eq!(
            markdown_shortcut("- item"),
            Some((BlockKind::Bullet, 2, false))
        );
        assert_eq!(
            markdown_shortcut("[x] feito"),
            Some((BlockKind::Todo, 4, true))
        );
        assert_eq!(markdown_shortcut("```"), Some((BlockKind::Code, 3, false)));
        assert_eq!(
            markdown_shortcut("---"),
            Some((BlockKind::Divider, 3, false))
        );
        assert_eq!(markdown_shortcut("#sem espaço"), None);
        assert_eq!(markdown_shortcut("texto - normal"), None);
    }
}
