mod ai;
mod code;
mod columns;
mod diagram;
mod find;
mod flow;
mod inline;
mod keys;
mod links;
mod media;
mod outline;
mod overlays;
mod paste;
mod render;
mod selection;
mod table;

#[cfg(test)]
mod perf;
#[cfg(test)]
pub(crate) mod tests;

pub use self::{
    ai::{AiPlacement, AiTarget, BlockEdit},
    links::PageRef,
};

use std::{
    collections::{HashMap, HashSet},
    ops::RangeInclusive,
    path::PathBuf,
    time::Duration,
};

use gpui_kit::{
    AnyElement, AnyView, App, ClipboardItem, Context, Entity, EventEmitter, ExternalPaths,
    FocusHandle, FontWeight, IntoElement, KeyDownEvent, ListAlignment, ListState, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, Render, SharedString,
    Styled, Subscription, Task, TestSupportExt as _, Window,
    component::{
        Icon, IconName, Sizable, h_flex,
        input::{
            Backspace, Editor, Enter, Escape, Indent, IndentInline, Input, InputEvent, InputState,
            MoveDown, MoveLeft, MoveRight, MoveUp, Outdent, OutdentInline, Paste, Redo, SelectAll,
            Textarea, Undo,
        },
        v_flex,
    },
    div, list,
    prelude::*,
    px,
};
use nebula_model::{
    Block, BlockId, BlockKind, ColumnGroup, Mark, PageDoc,
    code::{LANGUAGES, detect_language, language_label},
    column_groups, covers, inline_shortcut,
    markdown::{parse_pasted, to_markdown},
    markdown_shortcut,
};
use nebula_storage::AssetLibrary;
use nebula_theme::{MONO_FONT, accent_gradient, accent_gradient_alpha, color, palette::*};

use self::{
    links::LinkMenu,
    media::Placement,
    render::{TextStyle, placeholder, row_kind_is_paragraph},
};
use crate::{
    field::Field,
    format::{self, EditLink, ToggleBold, ToggleCode, ToggleItalic, ToggleStrike},
    slash::{self, SlashItem},
};

/// Largura padrão da coluna de texto.
pub const DEFAULT_COLUMN_WIDTH: f32 = 900.;

/// Linhas que um bloco de código mostra inteiro; acima disso começa recolhido
/// nessa altura, com a opção de expandir.
const CODE_COLLAPSED_LINES: usize = 50;
/// Altura de uma linha de código.
const CODE_LINE_HEIGHT: f32 = 21.;

/// Faixa à esquerda dos blocos onde fica a alça de arrastar.
const HANDLE_GUTTER: f32 = 28.;
/// Espaço entre colunas; a alça dos blocos da direita fica dentro dele.
const COLUMN_GAP: f32 = 44.;
/// Quanto a página toda alarga, por coluna além da primeira (até onde a janela
/// deixar): cada coluna fica tão larga quanto um bloco sozinho.
const COLUMN_GROWTH: f32 = 900.;
/// A partir desta largura de janela sobra uma margem extra dos dois lados.
const ROOMY_VIEWPORT: f32 = 1000.;
/// A margem extra (soma dos dois lados), além de `PAGE_MARGINS`.
const ROOMY_MARGINS: f32 = 96.;
/// Rolagem lateral de código menor que isto é um esbarrão no trackpad: volta
/// ao começo, para não cortar a primeira letra das linhas.
const CODE_SCROLL_SLACK: f32 = 12.;
const CODE_SETTLE_DELAY: std::time::Duration = std::time::Duration::from_millis(150);
/// Margens laterais da coluna de texto (`px_12` dos dois lados).
const PAGE_MARGINS: f32 = 96.;
/// Fração do bloco, à direita, que recebe um bloco arrastado para o lado.
const BESIDE_ZONE: f32 = 0.25;

/// O valor carregado ao arrastar um bloco pela alça.
#[derive(Clone)]
pub(crate) struct DraggedBlock {
    id: BlockId,
    label: SharedString,
}

impl Render for DraggedBlock {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .max_w(px(360.))
            .px_3()
            .py_1p5()
            .rounded_md()
            .border_1()
            .border_color(color(ACCENT_VIOLET))
            .bg(color(BG_ELEVATED))
            .shadow_lg()
            .text_sm()
            .text_color(color(TEXT_PRIMARY))
            .font_family(nebula_theme::UI_FONT)
            .opacity(0.94)
            .truncate()
            .child(self.label.clone())
    }
}

/// Recuo por nível de indentação.
/// Igual à largura do marcador com o espaço dele, para o que está dentro de um
/// item alinhar com o texto do item.
const INDENT_WIDTH: f32 = 26.;
/// Padding horizontal que o campo de texto mantém no tamanho XSmall.
const TEXTAREA_INSET: f32 = 4.;

/// O que o editor avisa a quem o hospeda.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EditorEvent {
    /// Algo deu errado (por exemplo, ao anexar um arquivo).
    Error(SharedString),
    /// O conteúdo mudou: grave quando puder.
    Changed,
    /// ⌘[ / ⌘] dentro de um bloco: o campo de texto usaria para indentar texto,
    /// mas no Nebula são voltar/avançar.
    NavigateBack,
    NavigateForward,
    /// ↑ no primeiro bloco: o foco sobe para o título da página.
    FocusTitle,
    /// ⌘K sem texto selecionado: quem hospeda abre a command palette.
    OpenCommandPalette,
    /// "Abrir página" num link `[[…]]`.
    OpenPage(nebula_model::PageId),
    /// Pedido de IA: sobre um trecho, um bloco de código ou para escrever ali.
    AskAi(AiTarget),
}

struct Row {
    block: Block,
    input: Field,
    /// Linhas visuais na última vez que o editor desenhou (código muda de
    /// altura quando elas mudam).
    drawn_rows: usize,
    /// Tabela: os campos das células (criados ao aparecer na tela).
    cells: Vec<Vec<self::table::Cell>>,
    /// Tabela: as linhas que aparecem, na ordem em que aparecem.
    order: Vec<usize>,
    /// Só depois que o campo existe (ao aparecer na tela ou ser focado).
    _subscriptions: Option<[Subscription; 2]>,
}

/// Edição do link de um trecho, no campo da barra de formatação.
struct LinkEdit {
    block: BlockId,
    range: std::ops::Range<usize>,
    input: Entity<InputState>,
    _subscription: Subscription,
}

/// Editor de blocos de uma página.
pub struct PageEditor {
    doc: PageDoc,
    rows: Vec<Row>,
    focused: Option<BlockId>,
    slash: Option<SlashMenu>,
    /// Texto selecionado no bloco com foco: mostra a barra de formatação.
    selection: Option<(BlockId, std::ops::Range<usize>)>,
    /// Link sob o cursor (sem seleção): mostra o link com "Abrir".
    cursor_link: Option<(BlockId, std::ops::Range<usize>, String)>,
    link_edit: Option<LinkEdit>,
    /// Célula da tabela com o foco (bloco, linha, coluna).
    table_cursor: Option<(BlockId, usize, usize)>,
    /// Foco das células sem campo de texto (caixa, seleção, data).
    cell_focus: FocusHandle,
    cell_picker: Option<self::table::cell::CellPicker>,
    column_menu: Option<self::table::column::ColumnMenu>,
    /// Quadro ou calendário: a linha aberta na ficha.
    record: Option<(BlockId, usize)>,
    /// Linha criada há pouco: aparece mesmo fora do filtro.
    fresh_row: Option<(BlockId, usize)>,
    /// O mês aberto em cada calendário.
    months: HashMap<BlockId, nebula_model::Date>,
    charts: HashMap<BlockId, self::table::views::DrawnChart>,
    /// Edição do nome de arquivo de um bloco de código.
    filename_edit: Option<(BlockId, Entity<InputState>, Subscription)>,
    /// Blocos inteiros selecionados (Esc, ⇧↑/⇧↓, ⌘A duas vezes), por índice:
    /// `(âncora, ponta)`.
    block_selection: Option<(usize, usize)>,
    /// Arrastando o mouse pela margem: o bloco e o ponto onde o arrasto começou.
    drag_select: Option<(usize, gpui_kit::Point<Pixels>)>,
    /// O clique em curso caiu no conteúdo de um bloco (não na margem).
    press_in_content: bool,
    /// Onde pôr o cursor depois de colar.
    pending_focus: Option<(BlockId, usize)>,
    /// Foco do próprio editor, para os atalhos da seleção de blocos.
    focus_handle: FocusHandle,
    /// Bloco de código com o seletor de linguagem aberto.
    language_picker: Option<BlockId>,
    /// Destaque com a escolha de tipo aberta.
    tone_picker: Option<BlockId>,
    slash_scroll: gpui_kit::ScrollHandle,
    /// Os títulos da página, para o sumário.
    outline: Vec<self::outline::Heading>,
    /// Progresso de cada checklist, na primeira tarefa dele.
    progress: HashMap<BlockId, (usize, usize)>,
    /// Bloco de código copiado há pouco ("Copiado" no botão).
    copied: Option<BlockId>,
    copied_reset: Option<Task<()>>,
    /// Blocos de código longos abertos por inteiro.
    expanded_code: HashSet<BlockId>,
    /// Onde ficam as imagens e os anexos.
    assets: AssetLibrary,
    /// Imagem aberta em tela cheia.
    lightbox: Option<PathBuf>,
    /// Miniaturas das imagens grandes, por asset (geradas em segundo plano).
    thumbnails: HashMap<String, self::media::Thumbnail>,
    /// Páginas que `[[` oferece.
    pages: Vec<PageRef>,
    /// A página como lista virtualizada: o cabeçalho, os blocos e o rodapé. Só
    /// os itens visíveis são montados.
    list_state: ListState,
    /// Capa, ícone e título (do workspace), antes dos blocos.
    header: Option<AnyView>,
    /// Subpáginas e "Mencionada em", depois dos blocos.
    footer: Option<AnyView>,
    /// Largura máxima da coluna de texto.
    column_width: Pixels,
    /// Largura da área da página no último desenho; zero antes do primeiro.
    viewport_width: Pixels,
    /// Altura da janela no último desenho (a capa depende dela).
    window_height: Pixels,
    /// Largura da página com que os itens da lista foram medidos.
    laid_width: Pixels,
    /// Bloco que acabou de receber o foco, a conferir depois do desenho.
    reveal: Option<BlockId>,
    /// Espera a rolagem lateral de um código parar.
    code_settle: Option<gpui_kit::Task<()>>,
    /// Numeração das listas, calculada uma vez por frame.
    numbers: Vec<Option<u32>>,
    /// Blocos dentro de toggles recolhidos, calculado uma vez por frame.
    hidden: Vec<bool>,
    /// Grupos de colunas (blocos lado a lado), refeitos a cada sync.
    groups: Vec<ColumnGroup>,
    /// O grupo de colunas de cada bloco, por índice.
    group_of: Vec<Option<usize>>,
    /// Escala do texto (1 = 15px no texto corrido).
    text_scale: f32,
    /// Fonte do texto corrido (o código continua monoespaçado).
    font_family: SharedString,
    link_menu: Option<LinkMenu>,
    /// Os desenhos dos blocos Mermaid.
    diagrams: HashMap<BlockId, self::diagram::Drawing>,
    /// Fluxograma em edição no desenho.
    flow: Option<self::flow::FlowEdit>,
}

/// Slash menu aberto num bloco.
struct SlashMenu {
    block: BlockId,
    /// Offset da `/` no texto do bloco.
    start: usize,
    items: Vec<&'static SlashItem>,
    selected: usize,
}

impl EventEmitter<EditorEvent> for PageEditor {}

impl PageEditor {
    /// Editor para `doc`, guardando imagens e anexos em `assets`.
    pub fn new(
        doc: PageDoc,
        assets: AssetLibrary,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut this = Self {
            doc,
            assets,
            lightbox: None,
            thumbnails: HashMap::new(),
            pages: Vec::new(),
            link_menu: None,
            diagrams: HashMap::new(),
            flow: None,
            list_state: ListState::new(2, ListAlignment::Top, px(800.)),
            header: None,
            footer: None,
            column_width: px(DEFAULT_COLUMN_WIDTH),
            viewport_width: px(0.),
            window_height: px(0.),
            laid_width: px(0.),
            reveal: None,
            code_settle: None,
            numbers: Vec::new(),
            hidden: Vec::new(),
            groups: Vec::new(),
            group_of: Vec::new(),
            text_scale: 1.,
            font_family: nebula_theme::UI_FONT.into(),
            rows: Vec::new(),
            focused: None,
            slash: None,
            selection: None,
            cursor_link: None,
            link_edit: None,
            filename_edit: None,
            table_cursor: None,
            cell_focus: cx.focus_handle(),
            cell_picker: None,
            column_menu: None,
            record: None,
            fresh_row: None,
            months: HashMap::new(),
            charts: HashMap::new(),
            block_selection: None,
            drag_select: None,
            press_in_content: false,
            pending_focus: None,
            focus_handle: cx.focus_handle(),
            language_picker: None,
            tone_picker: None,
            slash_scroll: gpui_kit::ScrollHandle::new(),
            outline: Vec::new(),
            progress: HashMap::new(),
            copied: None,
            copied_reset: None,
            expanded_code: HashSet::new(),
        };
        this.sync(window, cx);
        this
    }

    pub fn doc(&self) -> &PageDoc {
        &self.doc
    }

    /// O documento para mudanças feitas de fora (o editor relê ao desenhar).
    #[doc(hidden)]
    pub fn doc_mut(&mut self) -> &mut PageDoc {
        &mut self.doc
    }

    /// Estado para gravar.
    pub fn snapshot(&self) -> Vec<u8> {
        self.doc.snapshot()
    }

    pub fn plain_text(&self) -> String {
        self.doc.plain_text()
    }

    /// Bloco com o foco, se algum.
    pub fn focused_block(&self) -> Option<BlockId> {
        self.focused
    }

    /// Foca o começo do primeiro bloco de texto.
    pub fn focus_start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let first = self.text_rows().next().map(|row| row.block.id);
        if let Some(id) = first {
            self.focus_block(id, Some(0), window, cx);
        }
    }

    /// Clique abaixo do último bloco: continua o texto dele ou, depois de um
    /// bloco de onde não se sai com Enter (código, tabela, imagem, colunas…),
    /// abre um parágrafo novo.
    fn continue_at_end(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let hidden = self.hidden_rows();
        let last = self
            .rows
            .iter()
            .zip(hidden)
            .rev()
            .find(|(_, hidden)| !hidden);
        let continues = last.is_some_and(|(row, _)| {
            row.block.kind.has_text()
                && !matches!(
                    row.block.kind,
                    BlockKind::Code | BlockKind::Image | BlockKind::Callout
                )
                && row.block.column.is_none()
        });
        if let Some((row, _)) = last.filter(|_| continues) {
            let id = row.block.id;
            self.focus_block(id, None, window, cx);
            return;
        }
        self.doc.checkpoint();
        let end = self.doc.len();
        if let Ok(new) = self.doc.insert_block(end, BlockKind::Paragraph, 0, "") {
            self.doc.checkpoint();
            self.sync(window, cx);
            self.focus_block(new, Some(0), window, cx);
            self.changed(cx);
        }
    }

    /// Foca o fim do último bloco de texto.
    pub fn focus_end(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let last = self.text_rows().last().map(|row| row.block.id);
        if let Some(id) = last {
            self.focus_block(id, None, window, cx);
        }
    }

    fn text_rows(&self) -> impl Iterator<Item = &Row> {
        self.rows.iter().filter(|row| row.block.kind.has_text())
    }

    fn row(&self, id: BlockId) -> Option<&Row> {
        self.rows.iter().find(|row| row.block.id == id)
    }

    fn row_index(&self, id: BlockId) -> Option<usize> {
        self.rows.iter().position(|row| row.block.id == id)
    }

    /// Refaz os grupos de colunas a partir das linhas.
    fn refresh_layout(&mut self) {
        let blocks: Vec<Block> = self.rows.iter().map(|row| row.block.clone()).collect();
        self.groups = column_groups(&blocks);
        self.group_of = vec![None; self.rows.len()];
        for (group, info) in self.groups.iter().enumerate() {
            for index in info.range.clone() {
                self.group_of[index] = Some(group);
            }
        }
    }

    /// O item da lista que desenha o bloco `index` (sem contar o cabeçalho):
    /// os blocos de um grupo de colunas são desenhados juntos, no item do
    /// primeiro bloco do grupo.
    fn item_of(&self, index: usize) -> usize {
        self.group_of
            .get(index)
            .copied()
            .flatten()
            .and_then(|group| self.groups.get(group))
            .map_or(index, |group| group.range.start)
    }

    /// O bloco `index` mudou de altura: mede de novo o item que o desenha.
    fn remeasure_row(&mut self, index: usize) {
        let item = self.item_of(index);
        self.list_state.remeasure_items(item + 1..item + 2);
        if item != index {
            self.list_state.remeasure_items(index + 1..index + 2);
        }
    }

    /// Refaz as linhas a partir do documento, reaproveitando os campos dos
    /// blocos que continuam.
    fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let old_ids: Vec<BlockId> = self.rows.iter().map(|row| row.block.id).collect();
        let mut changed: Vec<BlockId> = Vec::new();
        let mut old: HashMap<BlockId, Row> =
            self.rows.drain(..).map(|row| (row.block.id, row)).collect();
        let blocks = self.doc.blocks();
        let mut rows = Vec::with_capacity(blocks.len());
        for block in blocks {
            // Virar código (ou deixar de ser) troca o tipo de campo.
            let reusable = old
                .remove(&block.id)
                .filter(|row| row.input.is_code() == (block.kind == BlockKind::Code));
            let row = match reusable {
                Some(mut row) => {
                    if row.block != block {
                        changed.push(block.id);
                    }
                    if row.input.value(cx).as_ref() != block.text {
                        row.input.set_value(block.text.clone(), window, cx);
                    }
                    row.input
                        .set_decorations(format::decorations(&block.spans), cx);
                    if row.block.kind != block.kind {
                        let placeholder = placeholder(block.kind, self.focused == Some(block.id));
                        row.input.set_placeholder(placeholder, window, cx);
                    }
                    if row.block.lang != block.lang {
                        row.input.set_language(&block.lang, cx);
                    }
                    if row.block.wrap != block.wrap {
                        row.input.set_soft_wrap(block.wrap, window, cx);
                    }
                    row.block = block;
                    row
                }
                None => Self::make_row(block, window, cx),
            };
            rows.push(row);
        }
        self.rows = rows;
        if self.focused.is_some_and(|id| self.row(id).is_none()) {
            self.focused = None;
        }
        for index in 0..self.rows.len() {
            if self.rows[index].block.kind == BlockKind::Table {
                self.sync_table(index, window, cx);
            }
        }
        self.refresh_layout();
        self.update_list(&old_ids, &changed, cx);
        self.refresh_derived();
        cx.notify();
    }

    /// Conta à lista o que mudou: só o trecho entre o começo e o fim iguais é
    /// trocado, e blocos alterados são medidos de novo (a rolagem fica onde está).
    fn update_list(&mut self, old_ids: &[BlockId], changed: &[BlockId], cx: &App) {
        let new_ids: Vec<BlockId> = self.rows.iter().map(|row| row.block.id).collect();
        let prefix = old_ids
            .iter()
            .zip(&new_ids)
            .take_while(|(a, b)| a == b)
            .count();
        let suffix = old_ids[prefix..]
            .iter()
            .rev()
            .zip(new_ids[prefix..].iter().rev())
            .take_while(|(a, b)| a == b)
            .count();
        let old_range = prefix..old_ids.len() - suffix;
        let new_range = prefix..new_ids.len() - suffix;
        if !old_range.is_empty() || !new_range.is_empty() {
            // O item 0 é o cabeçalho.
            let handles: Vec<Option<gpui_kit::FocusHandle>> = self.rows[new_range.clone()]
                .iter()
                .map(|row| row.input.focus_handle(cx))
                .collect();
            self.list_state
                .splice_focusable(old_range.start + 1..old_range.end + 1, handles);
        }
        for id in changed {
            if let Some(index) = self.row_index(*id) {
                self.remeasure_row(index);
            }
        }
    }

    /// Capa/título e rodapé da página, desenhados por quem hospeda o editor.
    pub fn set_chrome(
        &mut self,
        header: Option<AnyView>,
        footer: Option<AnyView>,
        cx: &mut Context<Self>,
    ) {
        self.header = header;
        self.footer = footer;
        self.list_state.remeasure_items(0..1);
        let last = self.rows.len() + 1;
        self.list_state.remeasure_items(last..last + 1);
        cx.notify();
    }

    /// O topo ou o rodapé mudaram de altura (capa nova, subpáginas…).
    pub fn refresh_chrome(&mut self, cx: &mut Context<Self>) {
        self.list_state.remeasure_items(0..1);
        let last = self.rows.len() + 1;
        self.list_state.remeasure_items(last..last + 1);
        cx.notify();
    }

    /// Tamanho do texto corrido, em px; títulos e código acompanham.
    pub fn set_text_size(&mut self, size: f32, cx: &mut Context<Self>) {
        let scale = size / 15.;
        if (scale - self.text_scale).abs() > f32::EPSILON {
            self.text_scale = scale;
            self.list_state.remeasure();
            cx.notify();
        }
    }

    pub fn set_font_family(&mut self, family: &'static str, cx: &mut Context<Self>) {
        if self.font_family.as_ref() != family {
            self.font_family = family.into();
            self.list_state.remeasure();
            cx.notify();
        }
    }

    fn text_style(&self, block: &Block) -> TextStyle {
        TextStyle::of(block).scaled(self.text_scale)
    }

    /// Largura máxima da coluna de texto.
    pub fn set_column_width(&mut self, width: f32, cx: &mut Context<Self>) {
        self.column_width = px(width);
        self.list_state.remeasure();
        cx.notify();
    }

    /// Largura da página com as margens, igual para o título e todos os blocos:
    /// é o que mantém tudo na mesma linha. Uma página com colunas alarga até
    /// onde a janela deixar.
    pub fn page_width(&self) -> Pixels {
        let extra = self
            .groups
            .iter()
            .map(|group| group.columns.len().saturating_sub(1))
            .max()
            .unwrap_or(0);
        let width = self.column_width + px(COLUMN_GROWTH) * extra as f32;
        if self.viewport_width <= px(0.) {
            return width;
        }
        let room = if self.viewport_width >= px(ROOMY_VIEWPORT) {
            self.viewport_width - px(ROOMY_MARGINS)
        } else {
            self.viewport_width
        };
        width.min(room)
    }

    fn group_at(&self, index: usize) -> Option<&nebula_model::ColumnGroup> {
        let group = self.group_of.get(index).copied().flatten()?;
        self.groups.get(group)
    }

    /// Espaço que o conteúdo do bloco `index` tem de verdade, para desenhos
    /// que são escalados antes do layout.
    fn content_width(&self, index: usize) -> f32 {
        let width = f32::from(self.page_width()) - PAGE_MARGINS;
        match self.group_at(index) {
            Some(group) => {
                let count = group.columns.len() as f32;
                (width - COLUMN_GAP * (count - 1.)) / count
            }
            None => width,
        }
    }

    /// A janela mudou de tamanho: mede de novo a página e os desenhos escalados.
    fn track_viewport(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Depois deste desenho, quando a lista já sabe o tamanho dela.
        cx.defer_in(window, |this, _, cx| {
            let width = this.list_state.viewport_bounds().size.width;
            if width != this.viewport_width {
                this.viewport_width = width;
                this.list_state.remeasure();
                cx.notify();
            }
            this.reveal_focused(cx);
        });
        let height = window.viewport_size().height;
        if height != self.window_height {
            self.window_height = height;
            self.list_state.remeasure_items(0..1);
        }
    }

    /// Desfaz uma rolagem lateral mínima do código quando ela para.
    fn settle_code_scroll(&mut self, id: BlockId, cx: &mut Context<Self>) {
        let slipped = move |this: &Self, cx: &App| {
            let state = this.row(id)?.input.code()?.clone();
            let offset = state.read(cx).scroll_offset();
            (offset.x < px(0.) && offset.x > px(-CODE_SCROLL_SLACK)).then_some((state, offset))
        };
        if slipped(self, cx).is_none() {
            return;
        }
        self.code_settle = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(CODE_SETTLE_DELAY).await;
            this.update(cx, |this, cx| {
                if let Some((state, offset)) = slipped(this, cx) {
                    state.update(cx, |state, cx| {
                        state.set_scroll_offset(gpui_kit::point(px(0.), offset.y), cx)
                    });
                }
            })
            .ok();
        }));
    }

    /// Um item da lista: cabeçalho, bloco ou rodapé.
    fn render_item(
        &mut self,
        ix: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let count = self.rows.len();
        if ix == 0 || ix > count {
            let view = if ix == 0 { &self.header } else { &self.footer };
            return match view {
                Some(view) => view.clone().into_any_element(),
                None => div()
                    .h(px(if ix == 0 { 24. } else { 96. }))
                    .into_any_element(),
            };
        }
        let index = ix - 1;
        if self.hidden.get(index).copied().unwrap_or(false) {
            return div().into_any_element();
        }
        let frame = match self.group_of.get(index).copied().flatten() {
            // Os outros blocos do grupo aparecem no item do primeiro.
            Some(group) if self.groups[group].range.start != index => {
                return div().into_any_element();
            }
            Some(group) => self.render_columns(group, window, cx),
            None => {
                self.materialize(index, window, cx);
                let number = self.numbers.get(index).copied().flatten();
                self.render_frame(index, number, cx)
            }
        };
        // Fora do conteúdo (nas margens da coluna) o mouse começa a seleção por
        // arrasto. O conteúdo recebe o clique antes e avisa que foi nele.
        div()
            .id(("row", index))
            .test_support()
            .w_full()
            .flex()
            .justify_center()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    if std::mem::take(&mut this.press_in_content) {
                        return;
                    }
                    this.drag_select = Some((index, event.position));
                    // Tira o foco do texto; a seleção só aparece quando o mouse anda.
                    this.select_blocks(index, index, window, cx);
                    this.block_selection = None;
                }),
            )
            .on_mouse_move(
                cx.listener(move |this, event: &MouseMoveEvent, window, cx| {
                    this.drag_over(index, event, window, cx)
                }),
            )
            .child(
                div().w_full().max_w(self.page_width()).px_12().child(
                    div()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _: &MouseDownEvent, _, _| {
                                this.press_in_content = true;
                            }),
                        )
                        .child(frame),
                ),
            )
            .into_any_element()
    }

    fn make_row(block: Block, _: &mut Window, _: &mut Context<Self>) -> Row {
        Row {
            input: Field::pending(&block),
            block,
            drawn_rows: 0,
            cells: Vec::new(),
            order: Vec::new(),
            _subscriptions: None,
        }
    }

    /// Cria o campo do bloco `index`, se ainda não existir.
    fn materialize(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .rows
            .get(index)
            .is_some_and(|row| row.block.kind == BlockKind::Image)
        {
            self.request_thumbnail(index, cx);
        }
        self.request_diagram(index, cx);
        let Some(row) = self.rows.get(index) else {
            return;
        };
        if row.block.kind == BlockKind::Table {
            self.materialize_table(index, window, cx);
            return;
        }
        if !row.input.is_pending() {
            return;
        }
        let block = row.block.clone();
        let focused = self.focused == Some(block.id);
        let input = Field::new(&block, placeholder(block.kind, focused), window, cx);
        let id = block.id;
        // O campo avisa as edições e, ao notificar, que a seleção ou o cursor mudaram.
        let subscriptions = match &input {
            Field::Text(state) => Some([
                cx.subscribe_in(state, window, move |this, _, event, window, cx| {
                    this.on_input_event(id, event, window, cx)
                }),
                cx.observe(state, move |this, _, cx| this.selection_changed(id, cx)),
            ]),
            Field::Code(state) => Some([
                cx.subscribe_in(state, window, move |this, _, event, window, cx| {
                    this.on_input_event(id, event, window, cx)
                }),
                cx.observe(state, move |this, _, cx| this.selection_changed(id, cx)),
            ]),
            Field::Pending { .. } => None,
        };
        let row = &mut self.rows[index];
        row.input = input;
        row._subscriptions = subscriptions;
    }

    fn on_input_event(
        &mut self,
        id: BlockId,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::Change => {
                let Some(value) = self.row(id).map(|row| row.input.value(cx).to_string()) else {
                    return;
                };
                self.text_changed(id, value, window, cx);
            }
            InputEvent::Focus => {
                self.focused = Some(id);
                if self.block_selection.take().is_some() {
                    cx.notify();
                }
                if self.slash.as_ref().is_some_and(|menu| menu.block != id) {
                    self.slash = None;
                }
                if self.link_menu.as_ref().is_some_and(|menu| menu.block != id) {
                    self.link_menu = None;
                }
                self.update_placeholder(id, true, window, cx);
            }
            InputEvent::Blur => {
                if self.focused == Some(id) {
                    self.focused = None;
                }
                if self.link_edit.is_none() {
                    self.selection = None;
                    self.cursor_link = None;
                    cx.notify();
                }
                self.update_placeholder(id, false, window, cx);
            }
            InputEvent::PressEnter { .. } => {}
        }
    }

    fn update_placeholder(
        &mut self,
        id: BlockId,
        focused: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(row) = self.row(id) {
            let text = placeholder(row.block.kind, focused);
            row.input.set_placeholder(text, window, cx);
        }
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        cx.emit(EditorEvent::Changed);
        cx.notify();
    }

    fn text_changed(
        &mut self,
        id: BlockId,
        value: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(index) = self.row_index(id) else {
            return;
        };
        if self.rows[index].block.text == value {
            return;
        }

        // Atalhos Markdown no começo de um parágrafo: "## ", "- ", "[] "…
        // Blocos de código e divisórias só com o atalho sozinho no bloco.
        if self.rows[index].block.kind == BlockKind::Paragraph
            && let Some((kind, prefix, checked)) = markdown_shortcut(&value)
            && (!matches!(kind, BlockKind::Code | BlockKind::Divider) || value.len() == prefix)
        {
            self.doc.checkpoint();
            let mut focus = id;
            let result = self
                .doc
                .set_text(id, &value[prefix..])
                .and_then(|()| self.doc.set_kind(id, kind))
                .and_then(|()| {
                    if checked {
                        self.doc.set_checked(id, true)
                    } else {
                        Ok(())
                    }
                })
                .and_then(|()| {
                    if kind == BlockKind::Divider {
                        focus = self.doc.insert_after(id, BlockKind::Paragraph, "")?;
                    }
                    Ok(())
                });
            self.doc.checkpoint();
            if result.is_ok() {
                self.sync(window, cx);
                self.focus_block(focus, Some(0), window, cx);
                self.changed(cx);
            }
            return;
        }

        let cursor = self.rows[index].input.cursor(cx);
        // Código colado num bloco vazio sem linguagem: tenta descobrir qual é.
        if self.rows[index].block.kind == BlockKind::Code
            && self.rows[index].block.lang.is_empty()
            && self.rows[index].block.text.is_empty()
            && value.contains('\n')
            && let Some(language) = detect_language(&value)
        {
            self.doc.set_lang(id, language).ok();
            self.rows[index].block.lang = language.to_string();
            self.rows[index].input.set_language(language, cx);
        }
        // Atalhos inline: **negrito**, *itálico*, `código`, ~~tachado~~.
        if self.rows[index].block.kind != BlockKind::Code
            && let Some(shortcut) = inline_shortcut(&value, cursor)
        {
            self.doc.checkpoint();
            let marked = self.doc.set_text(id, &shortcut.text).and_then(|()| {
                let on = self
                    .doc
                    .toggle_mark(id, shortcut.range.clone(), shortcut.mark)?;
                if !on {
                    self.doc
                        .toggle_mark(id, shortcut.range.clone(), shortcut.mark)?;
                }
                Ok(())
            });
            self.doc.checkpoint();
            if marked.is_ok() {
                self.slash = None;
                self.sync(window, cx);
                self.focus_block(id, Some(shortcut.range.end), window, cx);
                self.changed(cx);
            }
            return;
        }

        let old = self.rows[index].block.text.clone();
        self.track_slash(id, &old, &value, cursor);
        self.track_link_menu(id, &old, &value, cursor);
        if self.doc.set_text(id, &value).is_ok() {
            self.rows[index].block.text = value;
            self.refresh_spans(id, cx);
            self.remeasure_row(index);
            if self.rows[index].block.heading_level().is_some() {
                self.refresh_derived();
            }
            self.changed(cx);
        }
    }

    /// Relê do documento os trechos formatados do bloco e redesenha as marcas.
    fn refresh_spans(&mut self, id: BlockId, cx: &mut Context<Self>) {
        let Some(spans) = self.doc.block(id).map(|block| block.spans) else {
            return;
        };
        let Some(index) = self.row_index(id) else {
            return;
        };
        if self.rows[index].block.spans != spans {
            let decorations = format::decorations(&spans);
            self.rows[index].input.set_decorations(decorations, cx);
            self.rows[index].block.spans = spans;
        }
    }

    /// A seleção ou o cursor do campo mudaram: atualiza a barra de formatação
    /// e o aviso de link.
    fn selection_changed(&mut self, id: BlockId, cx: &mut Context<Self>) {
        if let Some(index) = self.row_index(id)
            && self.rows[index].input.is_code()
        {
            self.settle_code_scroll(id, cx);
            let rows = self.rows[index].input.display_rows(cx);
            if rows != self.rows[index].drawn_rows {
                self.rows[index].drawn_rows = rows;
                cx.notify();
            }
        }
        if self.focused != Some(id) || self.link_edit.is_some() {
            return;
        }
        let Some(row) = self.row(id) else {
            return;
        };
        let range = row.input.selected_range(cx);
        let selection =
            (!range.is_empty() && row.block.kind != BlockKind::Code).then(|| (id, range.clone()));
        let cursor_link = if range.is_empty() {
            row.block
                .spans
                .iter()
                .find(|span| span.range.start < range.start && range.start < span.range.end)
                .and_then(|span| {
                    span.marks
                        .link
                        .clone()
                        .map(|url| (id, span.range.clone(), url))
                })
        } else {
            None
        };
        if selection != self.selection || cursor_link != self.cursor_link {
            self.selection = selection;
            self.cursor_link = cursor_link;
            cx.notify();
        }
    }
}
