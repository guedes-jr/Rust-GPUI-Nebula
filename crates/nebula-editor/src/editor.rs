mod links;
mod media;
mod table;

pub use self::links::PageRef;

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

use self::{links::LinkMenu, media::Placement};
use crate::{
    field::Field,
    format::{self, EditLink, ToggleBold, ToggleCode, ToggleItalic, ToggleStrike},
    slash::{self, SlashItem},
};

/// Largura padrão da coluna de texto.
pub const DEFAULT_COLUMN_WIDTH: f32 = 760.;

/// Linhas que um bloco de código mostra inteiro; acima disso começa recolhido
/// nessa altura, com a opção de expandir.
const CODE_COLLAPSED_LINES: usize = 50;
/// Altura de uma linha de código.
const CODE_LINE_HEIGHT: f32 = 21.;

/// Faixa à esquerda dos blocos onde fica a alça de arrastar.
const HANDLE_GUTTER: f32 = 28.;
/// Espaço entre colunas. Cada bloco já termina `HANDLE_GUTTER` antes da
/// borda da coluna (é onde a alça do bloco ao lado fica), então o vão visível
/// é `COLUMN_GAP + HANDLE_GUTTER`.
const COLUMN_GAP: f32 = 16.;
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
const INDENT_WIDTH: f32 = 24.;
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
}

struct Row {
    block: Block,
    input: Field,
    /// Linhas visuais na última vez que o editor desenhou (código muda de
    /// altura quando elas mudam).
    drawn_rows: usize,
    /// Tabela: os campos das células (criados ao aparecer na tela).
    cells: Vec<Vec<self::table::Cell>>,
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
            list_state: ListState::new(2, ListAlignment::Top, px(800.)),
            header: None,
            footer: None,
            column_width: px(DEFAULT_COLUMN_WIDTH),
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
            block_selection: None,
            drag_select: None,
            press_in_content: false,
            pending_focus: None,
            focus_handle: cx.focus_handle(),
            language_picker: None,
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

    fn text_style(&self, kind: BlockKind) -> TextStyle {
        TextStyle::of(kind).scaled(self.text_scale)
    }

    /// Largura máxima da coluna de texto.
    pub fn set_column_width(&mut self, width: f32, cx: &mut Context<Self>) {
        self.column_width = px(width);
        self.list_state.remeasure();
        cx.notify();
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
                div().w_full().max_w(self.column_width).px_12().child(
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

    // Blocos de código

    /// Um campo auxiliar (link ou nome de arquivo) está aberto: as teclas são dele.
    fn side_input_open(&self) -> bool {
        self.link_edit.is_some() || self.filename_edit.is_some()
    }

    fn edit_filename(&mut self, id: BlockId, window: &mut Window, cx: &mut Context<Self>) {
        let current = self
            .row(id)
            .map(|row| row.block.filename.clone())
            .unwrap_or_default();
        let input = cx.new(|cx| {
            let mut state = InputState::new(window, cx).placeholder("src/main.rs");
            state.set_value(current, window, cx);
            state
        });
        let subscription = cx.subscribe_in(
            &input,
            window,
            move |this, input, event, window, cx| match event {
                InputEvent::PressEnter { .. } | InputEvent::Blur => {
                    let name = input.read(cx).value().to_string();
                    this.finish_filename(id, name, window, cx);
                }
                InputEvent::Change | InputEvent::Focus => {}
            },
        );
        input.update(cx, |input, cx| {
            input.focus(window, cx);
            input.select_all(window, cx);
        });
        self.filename_edit = Some((id, input, subscription));
        cx.notify();
    }

    fn finish_filename(
        &mut self,
        id: BlockId,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.filename_edit.take().is_none() {
            return;
        }
        if self.doc.set_filename(id, &name).is_ok()
            && let Some(index) = self.row_index(id)
        {
            self.rows[index].block.filename = name.trim().to_string();
            self.changed(cx);
        }
        self.focus_block(id, None, window, cx);
        cx.notify();
    }

    fn paragraph_after(&mut self, id: BlockId, window: &mut Window, cx: &mut Context<Self>) {
        self.doc.checkpoint();
        if let Ok(new) = self.doc.insert_after(id, BlockKind::Paragraph, "") {
            self.doc.checkpoint();
            self.sync(window, cx);
            self.focus_block(new, Some(0), window, cx);
            self.changed(cx);
        }
    }

    fn set_code_language(&mut self, id: BlockId, language: &str, cx: &mut Context<Self>) {
        self.language_picker = None;
        if self.doc.set_lang(id, language).is_ok()
            && let Some(index) = self.row_index(id)
        {
            self.rows[index].block.lang = language.to_string();
            self.rows[index].input.set_language(language, cx);
            self.changed(cx);
        }
    }

    fn toggle_code_wrap(&mut self, id: BlockId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.row_index(id) else {
            return;
        };
        let wrap = !self.rows[index].block.wrap;
        if self.doc.set_wrap(id, wrap).is_ok() {
            self.rows[index].block.wrap = wrap;
            self.rows[index].input.set_soft_wrap(wrap, window, cx);
            self.changed(cx);
        }
    }

    fn copy_code(&mut self, id: BlockId, cx: &mut Context<Self>) {
        let Some(row) = self.row(id) else {
            return;
        };
        cx.write_to_clipboard(ClipboardItem::new_string(row.block.text.clone()));
        self.copied = Some(id);
        self.copied_reset = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(1500))
                .await;
            this.update(cx, |this, cx| {
                this.copied = None;
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    fn toggle_code_expanded(&mut self, id: BlockId, cx: &mut Context<Self>) {
        if !self.expanded_code.remove(&id) {
            self.expanded_code.insert(id);
        }
        cx.notify();
    }

    fn render_code_header(
        &self,
        index: usize,
        block: &Block,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let id = block.id;
        let button = |name: &'static str| {
            h_flex()
                .id((name, index))
                .test_support()
                .h(px(22.))
                .px_1p5()
                .gap_1()
                .rounded_md()
                .cursor_pointer()
                .text_color(color(TEXT_MUTED))
                .hover(|style| style.bg(color(BG_HOVER)).text_color(color(TEXT_PRIMARY)))
        };
        let copied = self.copied == Some(id);
        h_flex()
            // Numa coluna estreita os botões descem para uma segunda linha.
            .flex_wrap()
            .px_2()
            .py_1()
            .gap_1()
            .border_b_1()
            .border_color(color(BORDER_SUBTLE))
            .text_xs()
            .child(
                button("code-language")
                    .on_mouse_down(
                        gpui_kit::MouseButton::Left,
                        cx.listener(move |this, _: &gpui_kit::MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            this.language_picker = (this.language_picker != Some(id)).then_some(id);
                            cx.notify();
                        }),
                    )
                    .child(div().size(px(8.)).rounded_full().bg(accent_gradient()))
                    .child(language_label(&block.lang).to_string())
                    .child(Icon::new(IconName::ChevronDown).xsmall()),
            )
            .child(match &self.filename_edit {
                Some((editing, input, _)) if *editing == id => div()
                    .w(px(220.))
                    .capture_action(cx.listener(move |this, _: &Escape, window, cx| {
                        cx.stop_propagation();
                        let name = this
                            .row(id)
                            .map(|row| row.block.filename.clone())
                            .unwrap_or_default();
                        this.finish_filename(id, name, window, cx);
                    }))
                    .child(
                        Input::new(input)
                            .id("code-filename-input")
                            .xsmall()
                            .font_family(MONO_FONT)
                            .text_xs(),
                    )
                    .into_any_element(),
                _ => button("code-filename")
                    .font_family(MONO_FONT)
                    .when(block.filename.is_empty(), |this| {
                        this.text_color(color(TEXT_FAINT))
                    })
                    .on_mouse_down(
                        gpui_kit::MouseButton::Left,
                        cx.listener(move |this, _: &gpui_kit::MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            this.edit_filename(id, window, cx);
                        }),
                    )
                    .child(if block.filename.is_empty() {
                        "+ nome do arquivo".to_string()
                    } else {
                        block.filename.clone()
                    })
                    .into_any_element(),
            })
            .child(div().flex_1())
            .child(
                button("code-wrap")
                    .when(block.wrap, |this| this.text_color(color(TEXT_PRIMARY)))
                    .on_mouse_down(
                        gpui_kit::MouseButton::Left,
                        cx.listener(move |this, _: &gpui_kit::MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            this.toggle_code_wrap(id, window, cx);
                        }),
                    )
                    .child(if block.wrap {
                        "Sem quebra"
                    } else {
                        "Quebrar linhas"
                    }),
            )
            .child(
                button("code-copy")
                    .when(copied, |this| this.text_color(color(SUCCESS)))
                    .on_mouse_down(
                        gpui_kit::MouseButton::Left,
                        cx.listener(move |this, _: &gpui_kit::MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            this.copy_code(id, cx);
                        }),
                    )
                    .child(
                        Icon::new(if copied {
                            IconName::Check
                        } else {
                            IconName::Copy
                        })
                        .xsmall(),
                    )
                    .child(if copied { "Copiado" } else { "Copiar" }),
            )
    }

    fn render_language_picker(
        &self,
        id: BlockId,
        current: &str,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let items: Vec<AnyElement> = LANGUAGES
            .iter()
            .enumerate()
            .map(|(index, language)| {
                let active = language.id == nebula_model::code::normalize_language(current);
                let lang = language.id;
                div()
                    .id(("language-item", index))
                    .test_support()
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .text_sm()
                    .cursor_pointer()
                    .text_color(color(if active { TEXT_PRIMARY } else { TEXT_SECONDARY }))
                    .when(active, |this| this.bg(accent_gradient_alpha(0.18)))
                    .hover(|style| style.bg(color(BG_HOVER)))
                    .on_mouse_down(
                        gpui_kit::MouseButton::Left,
                        cx.listener(move |this, _: &gpui_kit::MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            this.set_code_language(id, lang, cx);
                        }),
                    )
                    .child(language.label)
                    .into_any_element()
            })
            .collect();
        gpui_kit::deferred(
            v_flex()
                .id("language-picker")
                .test_support()
                .absolute()
                .top(px(30.))
                .left(px(4.))
                .w(px(180.))
                .max_h(px(300.))
                .overflow_y_scroll()
                .p_1()
                .rounded_lg()
                .border_1()
                .border_color(color(BORDER))
                .bg(color(BG_ELEVATED))
                .shadow_lg()
                .occlude()
                .font_family(nebula_theme::UI_FONT)
                .children(items),
        )
        .with_priority(1)
    }

    // Colar

    /// Colar texto de várias linhas cria blocos (lendo Markdown). Uma linha só
    /// fica para o campo de texto.
    fn on_paste(&mut self, id: BlockId, window: &mut Window, cx: &mut Context<Self>) {
        if self.link_edit.is_some() {
            return;
        }
        if self
            .row(id)
            .is_none_or(|row| row.block.kind == BlockKind::Code)
        {
            return;
        }
        // Imagens (prints) e arquivos copiados viram blocos de imagem/anexo.
        if self.paste_files(id, window, cx) {
            cx.stop_propagation();
            return;
        }
        let Some(pasted) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            return;
        };
        if !pasted.trim_end().contains('\n') {
            return;
        }
        let parsed = parse_pasted(&pasted);
        if parsed.is_empty() {
            return;
        }
        cx.stop_propagation();
        let Some(index) = self.row_index(id) else {
            return;
        };
        let block = self.rows[index].block.clone();
        let range = self.rows[index].input.selected_range(cx);
        if self.paste_blocks(&block, index, range, parsed).is_ok() {
            self.sync(window, cx);
            if let Some((last, offset)) = self.pending_focus.take() {
                self.focus_block(last, Some(offset), window, cx);
            }
            self.changed(cx);
        }
    }

    fn paste_blocks(
        &mut self,
        block: &Block,
        index: usize,
        range: std::ops::Range<usize>,
        mut parsed: Vec<nebula_model::markdown::ParsedBlock>,
    ) -> nebula_model::DocResult<()> {
        let id = block.id;
        let before = block.text[..range.start].to_string();
        let after = block.text[range.end..].to_string();
        let after_spans: Vec<nebula_model::Span> = block
            .spans
            .iter()
            .filter(|span| span.range.start >= range.end)
            .map(|span| nebula_model::Span {
                range: span.range.start - range.end..span.range.end - range.end,
                marks: span.marks.clone(),
            })
            .collect();
        self.doc.checkpoint();

        let mut last: Option<BlockId> = None;
        if block.text.is_empty() {
            // Bloco vazio: os blocos colados entram no lugar dele.
            let ids = self.doc.insert_parsed(index, &parsed)?;
            self.doc.adopt_column(&ids, id)?;
            self.doc.delete(id)?;
            last = ids.last().copied();
        } else {
            // A primeira linha, se for texto corrido, continua o bloco atual.
            self.doc.set_text(id, &before)?;
            if parsed[0].kind == BlockKind::Paragraph {
                let first = parsed.remove(0);
                self.doc.set_text(id, &format!("{before}{}", first.text))?;
                self.doc.add_spans(id, &first.spans, before.len())?;
                last = Some(id);
            }
            if !parsed.is_empty() {
                let ids = self.doc.insert_parsed(index + 1, &parsed)?;
                self.doc.adopt_column(&ids, id)?;
                last = ids.last().copied().or(last);
            }
        }

        // O que estava depois do cursor vai para o fim do último bloco colado.
        let target = last.unwrap_or(id);
        let target_block = self
            .doc
            .block(target)
            .ok_or(nebula_model::DocError::BlockNotFound(target))?;
        let offset = target_block.text.len();
        if !after.is_empty() {
            if target_block.kind.has_text() && target_block.kind != BlockKind::Code {
                self.doc
                    .set_text(target, &format!("{}{after}", target_block.text))?;
                self.doc.add_spans(target, &after_spans, offset)?;
            } else {
                let tail = self
                    .doc
                    .insert_after(target, BlockKind::Paragraph, &after)?;
                self.doc.add_spans(tail, &after_spans, 0)?;
            }
        }
        self.doc.checkpoint();
        self.pending_focus = Some((target, offset));
        Ok(())
    }

    // Seleção de blocos

    fn selected_rows(&self) -> Option<RangeInclusive<usize>> {
        let (anchor, head) = self.block_selection?;
        Some(anchor.min(head)..=anchor.max(head))
    }

    fn is_block_selected(&self, index: usize) -> bool {
        self.selected_rows()
            .is_some_and(|rows| rows.contains(&index))
    }

    /// Seleciona blocos inteiros: tira o foco do texto e passa para o editor.
    /// O mouse passou pelo bloco `index`: com o arrasto pela margem em curso,
    /// a seleção vai do bloco onde ele começou até aqui.
    fn drag_over(
        &mut self,
        index: usize,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((anchor, origin)) = self.drag_select else {
            return;
        };
        if event.pressed_button != Some(MouseButton::Left) {
            // O botão foi solto fora da janela.
            self.drag_select = None;
            return;
        }
        // Um tremor no clique não é arrasto.
        let moved = event.position - origin;
        if self.block_selection.is_none() && moved.x.abs().max(moved.y.abs()) < px(4.) {
            return;
        }
        if self.block_selection != Some((anchor, index)) {
            self.select_blocks(anchor, index, window, cx);
        }
    }

    fn select_blocks(
        &mut self,
        anchor: usize,
        head: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.rows.is_empty() {
            return;
        }
        let last = self.rows.len() - 1;
        self.slash = None;
        self.selection = None;
        self.cursor_link = None;
        self.block_selection = Some((anchor.min(last), head.min(last)));
        self.focus_handle.focus(window, cx);
        cx.notify();
    }

    fn selected_ids(&self) -> Vec<BlockId> {
        self.selected_rows()
            .map(|rows| {
                rows.filter_map(|index| self.rows.get(index))
                    .map(|row| row.block.id)
                    .collect()
            })
            .unwrap_or_default()
    }

    /// O Markdown dos blocos selecionados (com os filhos que estão no meio).
    fn selection_markdown(&self) -> String {
        let blocks: Vec<Block> = self
            .selected_rows()
            .map(|rows| {
                rows.filter_map(|index| self.rows.get(index))
                    .map(|row| row.block.clone())
                    .collect()
            })
            .unwrap_or_default();
        to_markdown(&blocks)
    }

    fn delete_selected_blocks(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(rows) = self.selected_rows() else {
            return;
        };
        let first = *rows.start();
        self.doc.checkpoint();
        for id in self.selected_ids() {
            self.doc.delete(id).ok();
        }
        self.doc.checkpoint();
        self.block_selection = None;
        self.sync(window, cx);
        // O cursor vai para o fim do bloco de cima (ou o primeiro que sobrou).
        let target = first
            .checked_sub(1)
            .and_then(|index| self.rows.get(index))
            .or_else(|| self.rows.get(first))
            .map(|row| (row.block.id, first > 0));
        if let Some((id, end)) = target {
            self.focus_block(id, if end { None } else { Some(0) }, window, cx);
        }
        self.changed(cx);
    }

    /// Teclas com blocos selecionados (o foco está no editor, não num campo).
    fn on_selection_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Com o foco no próprio editor (depois de arrastar um bloco, por
        // exemplo), ⌘Z ainda desfaz. Num campo, quem desfaz é a ação Undo.
        if self.block_selection.is_none() && self.focus_handle.is_focused(window) {
            let keystroke = &event.keystroke;
            if keystroke.key == "z" && keystroke.modifiers.secondary(cx) {
                cx.stop_propagation();
                self.undo_or_redo(keystroke.modifiers.shift, window, cx);
            }
            return;
        }
        let Some((anchor, head)) = self.block_selection else {
            return;
        };
        let keystroke = &event.keystroke;
        let modifiers = &keystroke.modifiers;
        let secondary = modifiers.secondary(cx);
        let last = self.rows.len().saturating_sub(1);
        match (keystroke.key.as_str(), secondary, modifiers.shift) {
            ("up", false, false) => {
                let to = anchor.min(head).saturating_sub(1);
                self.select_blocks(to, to, window, cx);
            }
            ("down", false, false) => {
                let to = (anchor.max(head) + 1).min(last);
                self.select_blocks(to, to, window, cx);
            }
            ("up", false, true) => self.select_blocks(anchor, head.saturating_sub(1), window, cx),
            ("down", false, true) => self.select_blocks(anchor, (head + 1).min(last), window, cx),
            ("a", true, false) => self.select_blocks(0, last, window, cx),
            ("escape", false, false) => {
                self.block_selection = None;
                cx.notify();
            }
            ("enter", false, false) => {
                let row = self
                    .rows
                    .get(head)
                    .map(|row| (row.block.id, row.block.kind.has_text()));
                self.block_selection = None;
                if let Some((id, true)) = row {
                    self.focus_block(id, None, window, cx);
                }
                cx.notify();
            }
            ("backspace" | "delete", false, false) => self.delete_selected_blocks(window, cx),
            ("c" | "x", true, false) => {
                cx.write_to_clipboard(ClipboardItem::new_string(self.selection_markdown()));
                if keystroke.key == "x" {
                    self.delete_selected_blocks(window, cx);
                }
            }
            ("z", true, redo) => {
                self.block_selection = None;
                self.undo_or_redo(redo, window, cx);
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    /// Tab / Shift+Tab com blocos selecionados.
    fn indent_selection(&mut self, delta: i8, window: &mut Window, cx: &mut Context<Self>) {
        if self.block_selection.is_none() {
            return;
        }
        self.doc.checkpoint();
        let mut changed = false;
        for id in self.selected_ids() {
            changed |= self.doc.indent(id, delta).unwrap_or(false);
        }
        self.doc.checkpoint();
        if changed {
            self.sync(window, cx);
            self.changed(cx);
        }
    }

    // Formatação

    fn toggle_format(&mut self, mark: Mark, cx: &mut Context<Self>) {
        let Some((id, range)) = self.current_selection(cx) else {
            return;
        };
        self.doc.checkpoint();
        let result = self.doc.toggle_mark(id, range, mark);
        self.doc.checkpoint();
        if result.is_ok() {
            self.refresh_spans(id, cx);
            self.changed(cx);
        }
    }

    /// Bloco e trecho selecionados agora, lidos do campo com foco.
    fn current_selection(&self, cx: &Context<Self>) -> Option<(BlockId, std::ops::Range<usize>)> {
        let id = self.focused?;
        let row = self.row(id)?;
        let range = row.input.selected_range(cx);
        (!range.is_empty()).then_some((id, range))
    }

    fn edit_link(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((id, range)) = self
            .current_selection(cx)
            .or_else(|| self.selection.clone())
        else {
            cx.emit(EditorEvent::OpenCommandPalette);
            return;
        };
        let spans = self
            .row(id)
            .map(|row| row.block.spans.clone())
            .unwrap_or_default();
        if covers(&spans, &range, |marks| marks.link.is_some()) {
            // Já é link: ⌘K tira.
            self.doc.checkpoint();
            if self.doc.set_link(id, range, None).is_ok() {
                self.refresh_spans(id, cx);
                self.changed(cx);
            }
            return;
        }
        let input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Cole um link e aperte Enter"));
        let subscription =
            cx.subscribe_in(
                &input,
                window,
                |this, input, event, window, cx| match event {
                    InputEvent::PressEnter { .. } => {
                        let url = input.read(cx).value().to_string();
                        this.finish_link(Some(url), window, cx);
                    }
                    InputEvent::Blur => this.finish_link(None, window, cx),
                    InputEvent::Change | InputEvent::Focus => {}
                },
            );
        input.update(cx, |input, cx| input.focus(window, cx));
        self.selection = Some((id, range.clone()));
        self.link_edit = Some(LinkEdit {
            block: id,
            range,
            input,
            _subscription: subscription,
        });
        cx.notify();
    }

    /// Fecha a edição de link; com `Some(url)`, aplica.
    fn finish_link(&mut self, url: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(edit) = self.link_edit.take() else {
            return;
        };
        if let Some(url) = url.filter(|url| !url.trim().is_empty()) {
            self.doc.checkpoint();
            if self
                .doc
                .set_link(edit.block, edit.range.clone(), Some(&url))
                .is_ok()
            {
                self.refresh_spans(edit.block, cx);
                self.changed(cx);
            }
        }
        self.selection = None;
        if let Some(index) = self.row_index(edit.block) {
            self.materialize(index, window, cx);
            let row = &self.rows[index];
            let range = edit.range.clone();
            row.input.focus(window, cx);
            row.input.select(range.end..range.end, cx);
            self.focused = Some(edit.block);
        }
        cx.notify();
    }

    fn remove_link(&mut self, id: BlockId, range: std::ops::Range<usize>, cx: &mut Context<Self>) {
        self.doc.checkpoint();
        if self.doc.set_link(id, range, None).is_ok() {
            self.cursor_link = None;
            self.refresh_spans(id, cx);
            self.changed(cx);
        }
    }

    /// Abre, filtra ou fecha o slash menu depois de uma edição no bloco.
    fn track_slash(&mut self, id: BlockId, old: &str, new: &str, cursor: usize) {
        match &mut self.slash {
            Some(menu) if menu.block == id => match slash::query(new, menu.start, cursor) {
                Some(query) => {
                    menu.items = slash::filter(query);
                    menu.selected = 0;
                    // Sem resultado e com espaço: a pessoa só estava escrevendo.
                    if menu.items.is_empty() && query.ends_with(' ') {
                        self.slash = None;
                    }
                }
                None => self.slash = None,
            },
            _ => {
                self.slash = slash::opened_at(old, new, cursor).map(|start| SlashMenu {
                    block: id,
                    start,
                    items: slash::filter(""),
                    selected: 0,
                });
            }
        }
    }

    fn slash_open_in(&self, id: BlockId) -> bool {
        self.slash
            .as_ref()
            .is_some_and(|menu| menu.block == id && !menu.items.is_empty())
    }

    fn move_slash_selection(&mut self, delta: isize, cx: &mut Context<Self>) {
        if let Some(menu) = &mut self.slash {
            let len = menu.items.len() as isize;
            if len > 0 {
                menu.selected = (menu.selected as isize + delta).rem_euclid(len) as usize;
                cx.notify();
            }
        }
    }

    /// Aplica o item `index` do slash menu: tira `/consulta` do texto e muda o
    /// tipo do bloco (a divisória entra como bloco novo).
    fn apply_slash(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = self.slash.take() else {
            return;
        };
        let Some(item) = menu.items.get(index) else {
            return;
        };
        let id = menu.block;
        let Some(row) = self.row(id) else {
            return;
        };
        let cursor = row.input.cursor(cx);
        let mut text = row.block.text.clone();
        let end = cursor.clamp(menu.start + 1, text.len());
        text.replace_range(menu.start..end, "");

        if item.kind == BlockKind::Table {
            let (rows, cols) = self::table::NEW_TABLE;
            let cells = vec![vec![String::new(); cols]; rows];
            self.doc.checkpoint();
            let empty = text.trim().is_empty() && row_kind_is_paragraph(&self.doc, id);
            let at = self
                .doc
                .index_of(id)
                .map_or(0, |index| index + usize::from(!empty));
            let created = self
                .doc
                .set_text(id, &text)
                .and_then(|()| self.doc.insert_table(at, &cells))
                .and_then(|table| self.doc.adopt_column(&[table], id).map(|()| table));
            if empty {
                self.doc.delete(id).ok();
            }
            self.doc.checkpoint();
            if let Ok(table) = created {
                self.sync(window, cx);
                self.focus_cell(table, 0, 0, window, cx);
                self.changed(cx);
            }
            return;
        }
        if item.kind.has_asset() {
            // "/imagem" e "/arquivo" abrem o seletor; o bloco vazio dá lugar ao arquivo.
            self.doc.set_text(id, &text).ok();
            self.sync(window, cx);
            let placement = if text.trim().is_empty() && row_kind_is_paragraph(&self.doc, id) {
                Placement::Replace(id)
            } else {
                Placement::After(id)
            };
            self.pick_files(placement, window, cx);
            return;
        }

        self.doc.checkpoint();
        let mut focus = (id, menu.start);
        let result = self.doc.set_text(id, &text).and_then(|()| {
            if item.kind == BlockKind::Divider {
                let after = if text.trim().is_empty() {
                    self.doc.set_kind(id, BlockKind::Divider)?;
                    id
                } else {
                    self.doc.insert_after(id, BlockKind::Divider, "")?
                };
                focus = (self.doc.insert_after(after, BlockKind::Paragraph, "")?, 0);
                Ok(())
            } else {
                self.doc.set_kind(id, item.kind)
            }
        });
        self.doc.checkpoint();
        if result.is_ok() {
            self.sync(window, cx);
            self.focus_block(focus.0, Some(focus.1), window, cx);
            self.changed(cx);
        }
    }

    /// Foca o bloco com o cursor em `offset` (UTF-8), ou no fim com `None`.
    fn focus_block(
        &mut self,
        id: BlockId,
        offset: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(index) = self.row_index(id) else {
            return;
        };
        if self.rows[index].block.kind == BlockKind::Table {
            // Vindo de cima entra na primeira linha; de baixo, na última.
            let last = self.rows[index].block.cells.len().saturating_sub(1);
            let r = if offset.is_some() { 0 } else { last };
            self.focus_cell(id, r, 0, window, cx);
            return;
        }
        self.materialize(index, window, cx);
        self.list_state
            .scroll_to_reveal_item(self.item_of(index) + 1);
        let row = &self.rows[index];
        let len = row.block.text.len();
        let offset = offset.unwrap_or(len).min(len);
        row.input.focus(window, cx);
        row.input.select(offset..offset, cx);
        self.focused = Some(id);
    }

    /// Bloco de texto vizinho (`-1` acima, `1` abaixo), pulando divisórias.
    fn neighbor(&self, id: BlockId, direction: isize) -> Option<BlockId> {
        let index = self.row_index(id)? as isize;
        let hidden = self.hidden_rows();
        let mut next = index + direction;
        while next >= 0 && (next as usize) < self.rows.len() {
            let row = &self.rows[next as usize];
            let reachable = row.block.kind.has_text() || row.block.kind == BlockKind::Table;
            if reachable && !hidden[next as usize] {
                return Some(row.block.id);
            }
            next += direction;
        }
        None
    }

    /// Blocos escondidos por toggles recolhidos.
    fn hidden_rows(&self) -> Vec<bool> {
        let mut hidden = Vec::with_capacity(self.rows.len());
        let mut below = None;
        for row in &self.rows {
            let block = &row.block;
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

    /// Recolhe ou expande o toggle; o foco não fica num bloco escondido.
    fn toggle_collapsed(&mut self, id: BlockId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.row_index(id) else {
            return;
        };
        let collapsed = !self.rows[index].block.collapsed;
        if self.doc.set_collapsed(id, collapsed).is_err() {
            return;
        }
        self.rows[index].block.collapsed = collapsed;
        if let Some(range) = self.doc.subtree(id) {
            self.list_state
                .remeasure_items(range.start + 1..range.end + 1);
            self.remeasure_row(range.start);
        }
        if collapsed
            && let Some(focused) = self.focused
            && self
                .row_index(focused)
                .is_some_and(|row| self.hidden_rows()[row])
        {
            self.focus_block(id, None, window, cx);
        }
        self.changed(cx);
    }

    // Teclas

    fn on_enter(
        &mut self,
        id: BlockId,
        action: &Enter,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // As teclas de um campo auxiliar (link, nome de arquivo) não são do bloco.
        if self.side_input_open() {
            return;
        }
        if self.slash_open_in(id) {
            cx.stop_propagation();
            let selected = self.slash.as_ref().map_or(0, |menu| menu.selected);
            self.apply_slash(selected, window, cx);
            return;
        }
        if self.link_menu_open_in(id) {
            cx.stop_propagation();
            let selected = self.link_menu.as_ref().map_or(0, |menu| menu.selected);
            self.apply_page_link(selected, window, cx);
            return;
        }
        let Some(row) = self.row(id) else {
            return;
        };
        let block = row.block.clone();
        // Enter na legenda de uma imagem continua num parágrafo abaixo.
        if block.kind == BlockKind::Image && !action.shift {
            cx.stop_propagation();
            self.paragraph_after(id, window, cx);
            return;
        }
        // ⌘Enter num bloco de código sai dele: um parágrafo novo logo abaixo.
        if block.kind == BlockKind::Code && action.secondary {
            cx.stop_propagation();
            self.paragraph_after(id, window, cx);
            return;
        }
        // Shift+Enter quebra a linha dentro do bloco; em código, Enter também.
        if action.shift || action.secondary || block.kind == BlockKind::Code {
            return;
        }
        cx.stop_propagation();

        if block.kind.is_list() && block.text.is_empty() {
            // Enter num item vazio sai da lista (ou de um nível dela).
            let result = if block.indent > 0 {
                self.doc.indent(id, -1).map(|_| ())
            } else {
                self.doc.set_kind(id, BlockKind::Paragraph)
            };
            if result.is_ok() {
                self.sync(window, cx);
                self.focus_block(id, Some(0), window, cx);
                self.changed(cx);
            }
            return;
        }

        let range = row.input.selected_range(cx);
        self.doc.checkpoint();
        if !range.is_empty() {
            let mut text = block.text.clone();
            text.replace_range(range.clone(), "");
            if self.doc.set_text(id, &text).is_err() {
                return;
            }
        }
        // Toggle recolhido: o que vem depois do cursor vai para depois dos
        // filhos escondidos, no mesmo nível.
        if block.kind == BlockKind::Toggle && block.collapsed {
            let text = self
                .doc
                .block(id)
                .map(|block| block.text)
                .unwrap_or_default();
            let at = range.start.min(text.len());
            let end = self.doc.subtree(id).map_or(0, |range| range.end);
            let created = self.doc.set_text(id, &text[..at]).and_then(|()| {
                let new =
                    self.doc
                        .insert_block(end, BlockKind::Paragraph, block.indent, &text[at..])?;
                self.doc.adopt_column(&[new], id)?;
                Ok(new)
            });
            self.doc.checkpoint();
            if let Ok(new) = created {
                self.sync(window, cx);
                self.focus_block(new, Some(0), window, cx);
                self.changed(cx);
            }
            return;
        }
        if let Ok(target) = self.doc.split(id, range.start) {
            // Toggle aberto: Enter no título cria o primeiro filho dentro dele.
            if block.kind == BlockKind::Toggle && target != id {
                self.doc.indent(target, 1).ok();
            }
            self.doc.checkpoint();
            self.sync(window, cx);
            self.focus_block(target, Some(0), window, cx);
            self.changed(cx);
        }
    }

    fn on_backspace(&mut self, id: BlockId, window: &mut Window, cx: &mut Context<Self>) {
        // As teclas de um campo auxiliar (link, nome de arquivo) não são do bloco.
        if self.side_input_open() {
            return;
        }
        let Some(row) = self.row(id) else {
            return;
        };
        let range = row.input.selected_range(cx);
        if !range.is_empty() || range.start > 0 {
            return;
        }
        cx.stop_propagation();
        let block = row.block.clone();
        let index = self.row_index(id).unwrap_or(0);
        // Imagens e anexos não se desfazem com Backspace: primeiro ficam
        // selecionados, e outro Backspace apaga.
        if block.kind == BlockKind::Image {
            self.select_blocks(index, index, window, cx);
            return;
        }
        if index > 0 && self.rows[index - 1].block.kind.has_asset() && block.text.is_empty() {
            self.select_blocks(index - 1, index - 1, window, cx);
            return;
        }

        self.doc.checkpoint();
        // No começo de um bloco: primeiro vira parágrafo, depois desindenta,
        // e só então junta com o de cima.
        let focus = if block.kind != BlockKind::Paragraph {
            self.doc
                .set_kind(id, BlockKind::Paragraph)
                .ok()
                .map(|()| (id, 0))
        } else if block.indent > 0 {
            self.doc.indent(id, -1).ok().map(|_| (id, 0))
        } else {
            self.doc.merge_with_previous(id).ok().flatten()
        };
        self.doc.checkpoint();
        if let Some((target, offset)) = focus {
            self.sync(window, cx);
            self.focus_block(target, Some(offset), window, cx);
            self.changed(cx);
        }
    }

    fn on_indent(&mut self, id: BlockId, delta: i8, window: &mut Window, cx: &mut Context<Self>) {
        // As teclas de um campo auxiliar (link, nome de arquivo) não são do bloco.
        if self.side_input_open() {
            return;
        }
        let Some(row) = self.row(id) else {
            return;
        };
        if row.block.kind == BlockKind::Code {
            return; // Tab indenta o código.
        }
        cx.stop_propagation();
        let cursor = row.input.selected_range(cx).start;
        if self.doc.indent(id, delta).unwrap_or(false) {
            self.sync(window, cx);
            self.focus_block(id, Some(cursor), window, cx);
            self.changed(cx);
        }
    }

    /// ↑/← no começo e ↓/→ no fim levam ao bloco vizinho.
    fn on_vertical(
        &mut self,
        id: BlockId,
        direction: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // As teclas de um campo auxiliar (link, nome de arquivo) não são do bloco.
        if self.side_input_open() {
            return;
        }
        if self.slash_open_in(id) {
            cx.stop_propagation();
            self.move_slash_selection(direction, cx);
            return;
        }
        if self.link_menu_open_in(id) {
            cx.stop_propagation();
            self.move_link_selection(direction, cx);
            return;
        }
        let Some(row) = self.row(id) else {
            return;
        };
        if !row.input.cursor_at_edge(direction, cx) || !row.input.selected_range(cx).is_empty() {
            return;
        }
        self.leave_block(id, direction, window, cx);
    }

    /// ⇧↑ na primeira linha (ou ⇧↓ na última) passa a selecionar blocos.
    fn on_shift_vertical(
        &mut self,
        id: BlockId,
        index: usize,
        direction: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.link_edit.is_some() || self.slash_open_in(id) {
            return;
        }
        let Some(row) = self.row(id) else {
            return;
        };
        let at_edge = row.input.cursor_at_edge(direction, cx);
        if !at_edge {
            return;
        }
        cx.stop_propagation();
        let head = if direction < 0 {
            index.saturating_sub(1)
        } else {
            (index + 1).min(self.rows.len().saturating_sub(1))
        };
        self.select_blocks(index, head, window, cx);
    }

    fn on_horizontal(
        &mut self,
        id: BlockId,
        direction: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // As teclas de um campo auxiliar (link, nome de arquivo) não são do bloco.
        if self.side_input_open() {
            return;
        }
        let Some(row) = self.row(id) else {
            return;
        };
        let range = row.input.selected_range(cx);
        let len = row.block.text.len();
        if self.slash.is_some() || self.link_menu.is_some() {
            self.slash = None;
            self.link_menu = None;
            cx.notify();
        }
        let at_edge = if direction < 0 {
            range.end == 0
        } else {
            range.start == len
        };
        if range.is_empty() && at_edge {
            self.leave_block(id, direction, window, cx);
        }
    }

    fn leave_block(
        &mut self,
        id: BlockId,
        direction: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.neighbor(id, direction) {
            Some(next) => {
                cx.stop_propagation();
                let offset = if direction < 0 { None } else { Some(0) };
                self.focus_block(next, offset, window, cx);
            }
            None if direction < 0 => {
                cx.stop_propagation();
                cx.emit(EditorEvent::FocusTitle);
            }
            // ↓ no fim de um bloco de código que é o último: abre espaço abaixo.
            None if self
                .row(id)
                .is_some_and(|row| row.block.kind == BlockKind::Code) =>
            {
                cx.stop_propagation();
                self.paragraph_after(id, window, cx);
            }
            None => {}
        }
    }

    fn undo_or_redo(&mut self, redo: bool, window: &mut Window, cx: &mut Context<Self>) {
        // As teclas de um campo auxiliar (link, nome de arquivo) não são do bloco.
        if self.side_input_open() {
            return;
        }
        cx.stop_propagation();
        let focused = self.focused;
        let changed = if redo {
            self.doc.redo()
        } else {
            self.doc.undo()
        };
        if !changed {
            return;
        }
        self.sync(window, cx);
        let target = focused
            .filter(|id| self.row(*id).is_some_and(|row| row.block.kind.has_text()))
            .or_else(|| self.text_rows().last().map(|row| row.block.id));
        if let Some(target) = target {
            self.focus_block(target, None, window, cx);
        }
        self.changed(cx);
    }

    pub(crate) fn toggle_checked(&mut self, id: BlockId, cx: &mut Context<Self>) {
        let checked = self.row(id).is_some_and(|row| row.block.checked);
        if self.doc.set_checked(id, !checked).is_ok() {
            if let Some(index) = self.row_index(id) {
                self.rows[index].block.checked = !checked;
            }
            self.changed(cx);
        }
    }

    // Render

    /// Solta o bloco arrastado antes ou depois de `anchor`.
    fn drop_block(
        &mut self,
        dragged: BlockId,
        anchor: BlockId,
        after: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.doc.checkpoint();
        let moved = self
            .doc
            .move_with_children(dragged, anchor, after)
            .unwrap_or(false);
        self.doc.checkpoint();
        if moved {
            self.sync(window, cx);
            self.changed(cx);
        }
    }

    /// Solta o bloco arrastado numa coluna nova à direita de `anchor`.
    fn drop_beside(
        &mut self,
        dragged: BlockId,
        anchor: BlockId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.doc.checkpoint();
        let moved = self.doc.move_beside(dragged, anchor).unwrap_or(false);
        self.doc.checkpoint();
        if moved {
            self.sync(window, cx);
            self.changed(cx);
        } else if self.row_index(anchor).is_some_and(|index| {
            self.group_of[index]
                .is_some_and(|group| self.groups[group].columns.len() >= nebula_model::MAX_COLUMNS)
        }) {
            cx.emit(EditorEvent::Error(
                format!("Um grupo aceita até {} colunas.", nebula_model::MAX_COLUMNS).into(),
            ));
        }
    }

    /// Um grupo de colunas: os blocos de cada coluna, um embaixo do outro, e
    /// as colunas lado a lado, com a mesma largura.
    fn render_columns(
        &mut self,
        group: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let info = self.groups[group].clone();
        for index in info.range.clone() {
            self.materialize(index, window, cx);
        }
        let columns: Vec<AnyElement> = info
            .columns
            .iter()
            .enumerate()
            .map(|(column, indexes)| {
                v_flex()
                    .id(("column", info.range.start * 8 + column))
                    .test_support()
                    .flex_1()
                    .min_w_0()
                    .children(
                        indexes
                            .iter()
                            .filter(|&&index| !self.hidden.get(index).copied().unwrap_or(false))
                            .map(|&index| {
                                let number = self.numbers.get(index).copied().flatten();
                                self.render_frame(index, number, cx)
                            })
                            .collect::<Vec<_>>(),
                    )
                    .into_any_element()
            })
            .collect();
        h_flex()
            .id(("columns", info.range.start))
            .test_support()
            .w_full()
            .items_start()
            .gap(px(COLUMN_GAP))
            .children(columns)
            .into_any_element()
    }

    /// A linha do bloco com a alça de arrastar à esquerda e as faixas que
    /// recebem um bloco arrastado (metade de cima: antes; de baixo: depois;
    /// a faixa da direita: numa coluna ao lado).
    fn render_frame(
        &self,
        index: usize,
        number: Option<u32>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let block = &self.rows[index].block;
        let id = block.id;
        let style = self.text_style(block.kind);
        let top = if block.kind == BlockKind::Divider {
            px(12. - 10.)
        } else {
            px(2. + style.space_above + (style.line_height - 20.) / 2.)
        };
        let group = SharedString::from(format!("block-group-{index}"));
        let label: SharedString = match block.kind {
            BlockKind::Divider => "Divisória".into(),
            _ if block.text.is_empty() => "Bloco vazio".into(),
            _ => block
                .text
                .lines()
                .next()
                .unwrap_or_default()
                .to_string()
                .into(),
        };

        let handle = div()
            .id(("drag", index))
            .test_support()
            .absolute()
            .left(px(block.indent as f32 * INDENT_WIDTH + 4.))
            .top(top)
            .size(px(20.))
            .flex()
            .items_center()
            .justify_center()
            .rounded_sm()
            .opacity(0.)
            .group_hover(group.clone(), |style| style.opacity(1.))
            .text_color(color(TEXT_FAINT))
            .cursor_grab()
            .hover(|style| style.bg(color(BG_HOVER)).text_color(color(TEXT_SECONDARY)))
            .on_drag(DraggedBlock { id, label }, |dragged, _, _, cx| {
                cx.new(|_| dragged.clone())
            })
            // Clicar na alça seleciona o bloco; com ⇧, estende a seleção.
            .on_click(
                cx.listener(move |this, event: &gpui_kit::ClickEvent, window, cx| {
                    let anchor = match (this.block_selection, event.modifiers().shift) {
                        (Some((anchor, _)), true) => anchor,
                        _ => index,
                    };
                    this.select_blocks(anchor, index, window, cx);
                }),
            )
            .child(Icon::new(gpui_kit::assets::IconName::GripVertical).xsmall());

        let row = self.render_row(index, number, cx);
        let zone = |name: &'static str, after: bool| {
            div()
                .id((name, index))
                .test_support()
                .absolute()
                .left(px(HANDLE_GUTTER))
                .right(gpui_kit::relative(BESIDE_ZONE))
                .h(gpui_kit::relative(0.5))
                .on_drop(
                    cx.listener(move |this, dragged: &DraggedBlock, window, cx| {
                        this.drop_block(dragged.id, id, after, window, cx)
                    }),
                )
                // Arquivos soltos do Finder entram antes ou depois deste bloco.
                .on_drop(cx.listener(move |this, paths: &ExternalPaths, window, cx| {
                    cx.stop_propagation();
                    let placement = if after {
                        Placement::After(id)
                    } else {
                        Placement::Before(id)
                    };
                    this.drop_paths(paths, placement, window, cx)
                }))
        };
        let line = color(ACCENT_VIOLET);

        div()
            .id(("frame", index))
            .test_support()
            .group(group)
            .relative()
            .w_full()
            .ml(px(-HANDLE_GUTTER))
            .pl(px(HANDLE_GUTTER))
            // ⇧+clique noutro bloco seleciona do bloco atual até ele.
            .capture_any_mouse_down(cx.listener(
                move |this, event: &gpui_kit::MouseDownEvent, window, cx| {
                    if event.button != gpui_kit::MouseButton::Left || !event.modifiers.shift {
                        return;
                    }
                    let anchor = match this.block_selection {
                        Some((anchor, _)) => Some(anchor),
                        None => this.focused.and_then(|id| this.row_index(id)),
                    };
                    if let Some(anchor) = anchor
                        && (anchor != index || this.block_selection.is_some())
                    {
                        cx.stop_propagation();
                        this.select_blocks(anchor, index, window, cx);
                    }
                },
            ))
            .when(self.is_block_selected(index), |this| {
                this.child(
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .left(px(HANDLE_GUTTER - 6.))
                        .right(px(-6.))
                        .rounded_md()
                        .bg(accent_gradient_alpha(0.14)),
                )
            })
            .child(handle)
            .child(row)
            .child(
                div()
                    .id(("drop-beside", index))
                    .test_support()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .right_0()
                    .w(gpui_kit::relative(BESIDE_ZONE))
                    .on_drop(
                        cx.listener(move |this, dragged: &DraggedBlock, window, cx| {
                            this.drop_beside(dragged.id, id, window, cx)
                        }),
                    )
                    .on_drop(cx.listener(move |this, paths: &ExternalPaths, window, cx| {
                        cx.stop_propagation();
                        this.drop_paths(paths, Placement::After(id), window, cx)
                    }))
                    .drag_over::<DraggedBlock>(move |style, dragged, _, _| {
                        if dragged.id == id {
                            style
                        } else {
                            style.border_r_2().border_color(line)
                        }
                    }),
            )
            .child(
                zone("drop-before", false)
                    .top_0()
                    .drag_over::<DraggedBlock>(move |style, _, _, _| {
                        style.border_t_2().border_color(line)
                    })
                    .drag_over::<ExternalPaths>(move |style, _, _, _| {
                        style.border_t_2().border_color(line)
                    }),
            )
            .child(
                zone("drop-after", true)
                    .bottom_0()
                    .drag_over::<DraggedBlock>(move |style, _, _, _| {
                        style.border_b_2().border_color(line)
                    })
                    .drag_over::<ExternalPaths>(move |style, _, _, _| {
                        style.border_b_2().border_color(line)
                    }),
            )
            .into_any_element()
    }

    fn render_row(&self, index: usize, number: Option<u32>, cx: &mut Context<Self>) -> AnyElement {
        let row = &self.rows[index];
        let block = &row.block;
        let id = block.id;
        let indent = px(block.indent as f32 * INDENT_WIDTH);

        if block.kind == BlockKind::Table {
            return self.render_table(index, cx);
        }
        if block.kind == BlockKind::File {
            return h_flex()
                .id(("block", index))
                .test_support()
                .pl(indent)
                .py_1()
                .child(self.render_file(index))
                .into_any_element();
        }
        if block.kind == BlockKind::Divider {
            return div()
                .id(("block", index))
                .test_support()
                .pl(indent)
                .py_3()
                .child(div().h(px(1.)).w_full().bg(color(BORDER)))
                .into_any_element();
        }

        let style = self.text_style(block.kind);
        // Menus abrem logo abaixo da primeira linha do bloco.
        let row_height = style.line_height + style.space_above;
        // XSmall é o menor padding interno do campo (4px dos lados, 0 em cima e
        // embaixo); a margem negativa alinha o texto com o título da página.
        let lines = row.input.display_rows(cx).max(row.input.line_count(cx));
        let collapsible = lines > CODE_COLLAPSED_LINES;
        let expanded = self.expanded_code.contains(&id);
        let text: AnyElement = match &row.input {
            Field::Text(state) => Textarea::new(state)
                .appearance(false)
                .xsmall()
                .p_0()
                .w_full()
                .text_size(px(style.size))
                .line_height(px(style.line_height))
                .font_weight(style.weight)
                .text_color(color(if block.checked {
                    TEXT_FAINT
                } else {
                    style.color
                }))
                .into_any_element(),
            Field::Code(state) => {
                let visible = if collapsible && !expanded {
                    CODE_COLLAPSED_LINES
                } else {
                    lines
                };
                Editor::new(state)
                    .appearance(false)
                    .xsmall()
                    .w_full()
                    .h(px(visible as f32 * CODE_LINE_HEIGHT + 4.))
                    .font_family(MONO_FONT)
                    .text_size(px(13.))
                    .line_height(px(CODE_LINE_HEIGHT))
                    .text_color(color(TEXT_PRIMARY))
                    .into_any_element()
            }
            // Não acontece (o campo é criado antes de desenhar), mas o texto
            // aparece mesmo assim.
            Field::Pending { text, .. } => div()
                .text_size(px(style.size))
                .line_height(px(style.line_height))
                .child(text.clone())
                .into_any_element(),
        };

        let marker: Option<AnyElement> = match block.kind {
            BlockKind::Bullet => Some(
                marker_box(style.line_height)
                    .text_color(color(TEXT_MUTED))
                    .child(["•", "◦", "▪"][block.indent as usize % 3])
                    .into_any_element(),
            ),
            BlockKind::Numbered => Some(
                marker_box(style.line_height)
                    .text_color(color(TEXT_MUTED))
                    .child(format!("{}.", number.unwrap_or(1)))
                    .into_any_element(),
            ),
            BlockKind::Toggle => Some(
                marker_box(style.line_height)
                    .child(
                        div()
                            .id(("toggle-arrow", index))
                            .test_support()
                            .size(px(20.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_sm()
                            .cursor_pointer()
                            .text_color(color(TEXT_MUTED))
                            .hover(|style| {
                                style.bg(color(BG_HOVER)).text_color(color(TEXT_PRIMARY))
                            })
                            .on_mouse_down(
                                gpui_kit::MouseButton::Left,
                                cx.listener(
                                    move |this, _: &gpui_kit::MouseDownEvent, window, cx| {
                                        cx.stop_propagation();
                                        this.toggle_collapsed(id, window, cx);
                                    },
                                ),
                            )
                            .child(
                                Icon::new(if block.collapsed {
                                    IconName::ChevronRight
                                } else {
                                    IconName::ChevronDown
                                })
                                .small(),
                            ),
                    )
                    .into_any_element(),
            ),
            BlockKind::Todo => Some(
                marker_box(style.line_height)
                    .child(
                        div()
                            .id(("todo", index))
                            .test_support()
                            .size(px(16.))
                            .rounded(px(4.))
                            .border_1()
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .map(|this| {
                                if block.checked {
                                    this.border_color(color(ACCENT_VIOLET))
                                        .bg(accent_gradient())
                                        .text_color(gpui_kit::white())
                                        .child(Icon::new(IconName::Check).xsmall())
                                } else {
                                    this.border_color(color(BORDER_STRONG))
                                        .hover(|style| style.border_color(color(ACCENT_VIOLET)))
                                }
                            })
                            .on_click(
                                cx.listener(move |this, _, _, cx| this.toggle_checked(id, cx)),
                            ),
                    )
                    .into_any_element(),
            ),
            _ => None,
        };

        let content = div().flex_1().min_w_0().ml(px(-TEXTAREA_INSET)).child(text);
        let body: AnyElement = match block.kind {
            BlockKind::Quote => h_flex()
                .flex_1()
                .items_stretch()
                .gap_3()
                .child(
                    div()
                        .w(px(3.))
                        .flex_none()
                        .rounded_full()
                        .bg(accent_gradient()),
                )
                .child(content)
                .into_any_element(),
            BlockKind::Callout => h_flex()
                .flex_1()
                .items_start()
                .gap_3()
                .px_4()
                .py_3()
                .rounded_md()
                .bg(color(BG_SURFACE))
                .border_1()
                .border_color(color(BORDER_SUBTLE))
                .child(
                    div()
                        .h(px(style.line_height))
                        .flex()
                        .items_center()
                        .child("💡"),
                )
                .child(content)
                .into_any_element(),
            BlockKind::Code => v_flex()
                .flex_1()
                .min_w_0()
                .relative()
                .rounded_lg()
                .border_1()
                .border_color(color(BORDER))
                .bg(color(BG_SURFACE))
                .child(self.render_code_header(index, block, cx))
                .child(
                    // O editor de código pinta um pouco além da altura pedida.
                    div().pl_1().pr_2().py_2().overflow_hidden().child(content),
                )
                .when(collapsible, |this| {
                    this.child(
                        div()
                            .id(("code-expand", index))
                            .test_support()
                            .px_3()
                            .py_1p5()
                            .border_t_1()
                            .border_color(color(BORDER_SUBTLE))
                            .text_xs()
                            .text_color(color(TEXT_MUTED))
                            .cursor_pointer()
                            .hover(|style| style.text_color(color(TEXT_PRIMARY)))
                            .on_mouse_down(
                                gpui_kit::MouseButton::Left,
                                cx.listener(move |this, _: &gpui_kit::MouseDownEvent, _, cx| {
                                    cx.stop_propagation();
                                    this.toggle_code_expanded(id, cx);
                                }),
                            )
                            .child(if expanded {
                                "Recolher".to_string()
                            } else {
                                format!("Mostrar todas as {lines} linhas")
                            }),
                    )
                })
                .when(self.language_picker == Some(id), |this| {
                    this.child(self.render_language_picker(id, &block.lang, cx))
                })
                .into_any_element(),
            BlockKind::Image => self.render_image(index, content.into_any_element(), cx),
            _ => content.into_any_element(),
        };

        h_flex()
            .id(("block", index))
            .test_support()
            .w_full()
            .items_start()
            .pl(indent)
            .py_0p5()
            .pt(px(2. + style.space_above))
            .gap_1()
            .capture_action(cx.listener(move |this, action: &Enter, window, cx| {
                this.on_enter(id, action, window, cx)
            }))
            .capture_action(
                cx.listener(move |this, _: &Backspace, window, cx| {
                    this.on_backspace(id, window, cx)
                }),
            )
            .capture_action(cx.listener(move |this, _: &IndentInline, window, cx| {
                this.on_indent(id, 1, window, cx)
            }))
            .capture_action(cx.listener(move |this, _: &OutdentInline, window, cx| {
                this.on_indent(id, -1, window, cx)
            }))
            .capture_action(cx.listener(|_, _: &Indent, _, cx| {
                cx.stop_propagation();
                cx.emit(EditorEvent::NavigateForward);
            }))
            .capture_action(cx.listener(|_, _: &Outdent, _, cx| {
                cx.stop_propagation();
                cx.emit(EditorEvent::NavigateBack);
            }))
            .capture_action(
                cx.listener(move |this, _: &MoveUp, window, cx| {
                    this.on_vertical(id, -1, window, cx)
                }),
            )
            .capture_action(cx.listener(move |this, _: &MoveDown, window, cx| {
                this.on_vertical(id, 1, window, cx)
            }))
            .capture_action(cx.listener(move |this, _: &MoveLeft, window, cx| {
                this.on_horizontal(id, -1, window, cx)
            }))
            .capture_action(cx.listener(move |this, _: &MoveRight, window, cx| {
                this.on_horizontal(id, 1, window, cx)
            }))
            .capture_action(cx.listener(move |this, _: &Escape, window, cx| {
                if this.slash.as_ref().is_some_and(|menu| menu.block == id) {
                    cx.stop_propagation();
                    this.slash = None;
                    cx.notify();
                } else if this.link_menu.as_ref().is_some_and(|menu| menu.block == id) {
                    cx.stop_propagation();
                    this.link_menu = None;
                    cx.notify();
                } else if this.link_edit.is_none() {
                    // Esc num bloco seleciona o bloco inteiro.
                    cx.stop_propagation();
                    this.select_blocks(index, index, window, cx);
                }
            }))
            .capture_action(
                cx.listener(move |this, _: &Paste, window, cx| this.on_paste(id, window, cx)),
            )
            .capture_action(cx.listener(move |this, _: &SelectAll, window, cx| {
                // ⌘A com o texto todo já selecionado seleciona todos os blocos.
                let Some(row) = this.row(id) else {
                    return;
                };
                let range = row.input.selected_range(cx);
                if range == (0..row.block.text.len()) {
                    cx.stop_propagation();
                    let last = this.rows.len().saturating_sub(1);
                    this.select_blocks(0, last, window, cx);
                }
            }))
            .capture_action(cx.listener(
                move |this, _: &gpui_kit::base::actions::SelectUp, window, cx| {
                    this.on_shift_vertical(id, index, -1, window, cx)
                },
            ))
            .capture_action(cx.listener(
                move |this, _: &gpui_kit::base::actions::SelectDown, window, cx| {
                    this.on_shift_vertical(id, index, 1, window, cx)
                },
            ))
            .relative()
            .children(marker)
            .child(body)
            .when(self.link_menu_open_in(id), |this| {
                this.child(self.render_link_menu(row_height + 6., cx))
            })
            .when(self.slash_open_in(id), |this| {
                this.child(self.render_slash_menu(row_height + 6., cx))
            })
            .when(
                self.selection
                    .as_ref()
                    .is_some_and(|(block, _)| *block == id)
                    || self.link_edit.as_ref().is_some_and(|edit| edit.block == id),
                |this| this.child(self.render_format_bar(row_height + 6., cx)),
            )
            .when_some(
                self.cursor_link
                    .clone()
                    .filter(|(block, _, _)| *block == id && self.selection.is_none()),
                |this, (_, range, url)| {
                    this.child(self.render_link_chip(id, range, url, row_height + 6., cx))
                },
            )
            .into_any_element()
    }

    fn render_slash_menu(&self, top: f32, cx: &mut Context<Self>) -> impl IntoElement {
        let menu = self.slash.as_ref().expect("só desenhado com o menu aberto");
        let selected = menu.selected;
        let items: Vec<AnyElement> = menu
            .items
            .iter()
            .enumerate()
            .map(|(index, item)| {
                let active = index == selected;
                h_flex()
                    .id(("slash-item", index))
                    .test_support()
                    .h(px(40.))
                    .px_2()
                    .gap_2p5()
                    .rounded_md()
                    .cursor_pointer()
                    .when(active, |this| this.bg(accent_gradient_alpha(0.18)))
                    .on_mouse_move(
                        cx.listener(move |this, _: &gpui_kit::MouseMoveEvent, _, cx| {
                            if let Some(menu) = &mut this.slash
                                && menu.selected != index
                            {
                                menu.selected = index;
                                cx.notify();
                            }
                        }),
                    )
                    // No mouse down, antes de o campo perder o foco.
                    .on_mouse_down(
                        gpui_kit::MouseButton::Left,
                        cx.listener(move |this, _: &gpui_kit::MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            this.apply_slash(index, window, cx);
                        }),
                    )
                    .child(
                        div()
                            .size(px(28.))
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_md()
                            .border_1()
                            .border_color(color(BORDER))
                            .bg(color(BG_SURFACE))
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(color(if active { TEXT_PRIMARY } else { TEXT_SECONDARY }))
                            .child(item.glyph),
                    )
                    .child(
                        v_flex()
                            .min_w_0()
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(color(TEXT_PRIMARY))
                                    .child(item.label),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(color(TEXT_MUTED))
                                    .child(item.hint),
                            ),
                    )
                    .into_any_element()
            })
            .collect();

        gpui_kit::deferred(
            v_flex()
                .id("slash-menu")
                .test_support()
                .absolute()
                .top(px(top))
                .left(px(0.))
                .w(px(300.))
                .max_h(px(330.))
                .overflow_y_scroll()
                .p_1()
                .gap_0p5()
                .rounded_lg()
                .border_1()
                .border_color(color(BORDER))
                .bg(color(BG_ELEVATED))
                .shadow_lg()
                .occlude()
                .font_family(nebula_theme::UI_FONT)
                .child(
                    div()
                        .px_2()
                        .pt_1()
                        .pb_0p5()
                        .text_xs()
                        .text_color(color(TEXT_FAINT))
                        .child("Blocos"),
                )
                .children(items),
        )
        .with_priority(1)
    }

    fn render_format_bar(&self, top: f32, cx: &mut Context<Self>) -> impl IntoElement {
        let (id, range) = self
            .selection
            .clone()
            .or_else(|| {
                self.link_edit
                    .as_ref()
                    .map(|edit| (edit.block, edit.range.clone()))
            })
            .expect("só desenhada com seleção");
        let spans = self
            .row(id)
            .map(|row| row.block.spans.clone())
            .unwrap_or_default();
        let active = |test: &dyn Fn(&nebula_model::Marks) -> bool| covers(&spans, &range, test);

        let button =
            |key: &'static str,
             label: AnyElement,
             on: bool,
             run: fn(&mut PageEditor, &mut Window, &mut Context<PageEditor>)| {
                div()
                    .id(SharedString::from(format!("format-{key}")))
                    .test_support()
                    .h(px(28.))
                    .min_w(px(28.))
                    .px_1p5()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_md()
                    .cursor_pointer()
                    .text_sm()
                    .text_color(color(if on { TEXT_PRIMARY } else { TEXT_SECONDARY }))
                    .when(on, |this| this.bg(accent_gradient_alpha(0.25)))
                    .hover(|style| style.bg(color(BG_HOVER)).text_color(color(TEXT_PRIMARY)))
                    .on_mouse_down(
                        gpui_kit::MouseButton::Left,
                        cx.listener(move |this, _: &gpui_kit::MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            run(this, window, cx);
                        }),
                    )
                    .child(label)
            };
        let text = |text: &'static str, weight: FontWeight| {
            div().font_weight(weight).child(text).into_any_element()
        };

        let content: AnyElement = match &self.link_edit {
            Some(edit) => h_flex()
                .w(px(320.))
                .px_2()
                .gap_2()
                .text_color(color(TEXT_MUTED))
                .child(Icon::new(IconName::ExternalLink).xsmall())
                .child(
                    div().flex_1().child(
                        Input::new(&edit.input)
                            .id("link-input")
                            .appearance(false)
                            .xsmall()
                            .text_sm()
                            .text_color(color(TEXT_PRIMARY)),
                    ),
                )
                .into_any_element(),
            None => h_flex()
                .gap_0p5()
                .child(button(
                    "bold",
                    text("B", FontWeight::BOLD),
                    active(&|m| m.bold),
                    |this, _, cx| this.toggle_format(Mark::Bold, cx),
                ))
                .child(button(
                    "italic",
                    div().italic().child("I").into_any_element(),
                    active(&|m| m.italic),
                    |this, _, cx| this.toggle_format(Mark::Italic, cx),
                ))
                .child(button(
                    "strike",
                    div().line_through().child("S").into_any_element(),
                    active(&|m| m.strike),
                    |this, _, cx| this.toggle_format(Mark::Strike, cx),
                ))
                .child(button(
                    "code",
                    div()
                        .font_family(MONO_FONT)
                        .text_xs()
                        .child("</>")
                        .into_any_element(),
                    active(&|m| m.code),
                    |this, _, cx| this.toggle_format(Mark::Code, cx),
                ))
                .child(div().w(px(1.)).h(px(18.)).mx_1().bg(color(BORDER)))
                .child(button(
                    "link",
                    h_flex()
                        .gap_1()
                        .child(Icon::new(IconName::ExternalLink).xsmall())
                        .child("Link")
                        .into_any_element(),
                    active(&|m| m.link.is_some()),
                    |this, window, cx| this.edit_link(window, cx),
                ))
                .into_any_element(),
        };

        gpui_kit::deferred(
            h_flex()
                .id("format-bar")
                .test_support()
                .absolute()
                .top(px(top))
                .left(px(0.))
                .h(px(36.))
                .px_1()
                .rounded_lg()
                .border_1()
                .border_color(color(BORDER))
                .bg(color(BG_ELEVATED))
                .shadow_lg()
                .occlude()
                .font_family(nebula_theme::UI_FONT)
                .capture_action(cx.listener(|this, _: &Escape, window, cx| {
                    cx.stop_propagation();
                    this.finish_link(None, window, cx);
                }))
                .child(content),
        )
        .with_priority(1)
    }

    fn render_link_chip(
        &self,
        id: BlockId,
        range: std::ops::Range<usize>,
        url: String,
        top: f32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let page = nebula_model::parse_page_link(&url);
        let label = match page {
            Some(page) => format!("📄 {}", self.page_title(page).unwrap_or("Página")),
            None => url.clone(),
        };
        let open = url.clone();
        gpui_kit::deferred(
            h_flex()
                .id("link-chip")
                .test_support()
                .absolute()
                .top(px(top))
                .left(px(0.))
                .h(px(32.))
                .max_w(px(420.))
                .pl_2p5()
                .pr_1()
                .gap_2()
                .rounded_lg()
                .border_1()
                .border_color(color(BORDER))
                .bg(color(BG_ELEVATED))
                .shadow_lg()
                .occlude()
                .text_xs()
                .font_family(nebula_theme::UI_FONT)
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_color(color(if page.is_some() {
                            ACCENT_VIOLET_SOFT
                        } else {
                            ACCENT_BLUE_SOFT
                        }))
                        .child(label),
                )
                .child(
                    div()
                        .id("link-open")
                        .test_support()
                        .px_2()
                        .py_1()
                        .rounded_md()
                        .cursor_pointer()
                        .text_color(color(TEXT_PRIMARY))
                        .hover(|style| style.bg(color(BG_HOVER)))
                        .on_mouse_down(
                            gpui_kit::MouseButton::Left,
                            cx.listener(move |_, _: &gpui_kit::MouseDownEvent, _, cx| {
                                cx.stop_propagation();
                                // Link para outra página abre dentro do app.
                                match page {
                                    Some(page) => cx.emit(EditorEvent::OpenPage(page)),
                                    None => cx.open_url(&open),
                                }
                            }),
                        )
                        .child(if page.is_some() {
                            "Abrir página"
                        } else {
                            "Abrir"
                        }),
                )
                .child(
                    div()
                        .id("link-remove")
                        .test_support()
                        .px_2()
                        .py_1()
                        .rounded_md()
                        .cursor_pointer()
                        .text_color(color(TEXT_MUTED))
                        .hover(|style| style.bg(color(BG_HOVER)))
                        .on_mouse_down(
                            gpui_kit::MouseButton::Left,
                            cx.listener(move |this, _: &gpui_kit::MouseDownEvent, _, cx| {
                                cx.stop_propagation();
                                this.remove_link(id, range.clone(), cx);
                            }),
                        )
                        .child("Remover"),
                ),
        )
        .with_priority(1)
    }
}

impl Render for PageEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lightbox = self.render_lightbox(window, cx);
        // Numeração das listas: conta por nível; outro tipo de bloco no mesmo
        // nível (ou acima) recomeça a contagem.
        let mut counters: Vec<u32> = Vec::new();
        let mut column = None;
        let numbers: Vec<Option<u32>> = self
            .rows
            .iter()
            .map(|row| {
                if row.block.column != column {
                    // Cada coluna numera as listas dela.
                    column = row.block.column;
                    counters.clear();
                }
                let level = row.block.indent as usize;
                if row.block.kind == BlockKind::Numbered {
                    counters.truncate(level + 1);
                    counters.resize(level + 1, 0);
                    counters[level] += 1;
                    Some(counters[level])
                } else {
                    counters.truncate(level);
                    None
                }
            })
            .collect();

        self.numbers = numbers;
        self.hidden = self.hidden_rows();
        if self.group_of.len() != self.rows.len() {
            self.refresh_layout();
        }
        let render_item =
            cx.processor(|this, ix: usize, window, cx| this.render_item(ix, window, cx));

        v_flex()
            .id("page-editor")
            .test_support()
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, _| this.drag_select = None),
            )
            .key_context(if self.block_selection.is_some() {
                // Mais fundo que o Root: Tab indenta em vez de passar o foco.
                concat!("PageEditor", " ", "BlockSelection")
            } else {
                crate::EDITOR_CONTEXT
            })
            .capture_action(cx.listener(|this, _: &Escape, _, cx| {
                if this.lightbox.take().is_some() {
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            // Arquivos soltos fora dos blocos vão para o fim da página.
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                this.drop_paths(paths, Placement::End, window, cx)
            }))
            .on_action(cx.listener(|this, _: &crate::IndentBlocks, window, cx| {
                this.indent_selection(1, window, cx)
            }))
            .on_action(cx.listener(|this, _: &crate::OutdentBlocks, window, cx| {
                this.indent_selection(-1, window, cx)
            }))
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::on_selection_key))
            .size_full()
            .font_family(self.font_family.clone())
            .on_action(
                cx.listener(|this, _: &ToggleBold, _, cx| this.toggle_format(Mark::Bold, cx)),
            )
            .on_action(
                cx.listener(|this, _: &ToggleItalic, _, cx| this.toggle_format(Mark::Italic, cx)),
            )
            .on_action(
                cx.listener(|this, _: &ToggleCode, _, cx| this.toggle_format(Mark::Code, cx)),
            )
            .on_action(
                cx.listener(|this, _: &ToggleStrike, _, cx| this.toggle_format(Mark::Strike, cx)),
            )
            .on_action(cx.listener(|this, _: &EditLink, window, cx| this.edit_link(window, cx)))
            .capture_action(
                cx.listener(|this, _: &Undo, window, cx| this.undo_or_redo(false, window, cx)),
            )
            .capture_action(
                cx.listener(|this, _: &Redo, window, cx| this.undo_or_redo(true, window, cx)),
            )
            .child(list(self.list_state.clone(), render_item).size_full())
            .children(lightbox)
    }
}

fn row_kind_is_paragraph(doc: &PageDoc, id: BlockId) -> bool {
    doc.block(id)
        .is_some_and(|block| block.kind == BlockKind::Paragraph)
}

fn marker_box(line_height: f32) -> gpui_kit::Div {
    div()
        .w(px(22.))
        .h(px(line_height))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
}

/// Tipografia de cada tipo de bloco.
struct TextStyle {
    size: f32,
    line_height: f32,
    weight: FontWeight,
    color: u32,
    space_above: f32,
}

impl TextStyle {
    fn scaled(self, scale: f32) -> Self {
        Self {
            size: (self.size * scale).round(),
            line_height: (self.line_height * scale).round(),
            space_above: (self.space_above * scale).round(),
            ..self
        }
    }

    fn of(kind: BlockKind) -> Self {
        let body = Self {
            size: 15.,
            line_height: 26.,
            weight: FontWeight::NORMAL,
            color: TEXT_PRIMARY,
            space_above: 0.,
        };
        match kind {
            BlockKind::Heading1 => Self {
                size: 30.,
                line_height: 38.,
                weight: FontWeight::BOLD,
                space_above: 18.,
                ..body
            },
            BlockKind::Heading2 => Self {
                size: 23.,
                line_height: 31.,
                weight: FontWeight::SEMIBOLD,
                space_above: 14.,
                ..body
            },
            BlockKind::Heading3 => Self {
                size: 18.,
                line_height: 27.,
                weight: FontWeight::SEMIBOLD,
                space_above: 8.,
                ..body
            },
            BlockKind::Quote => Self {
                color: TEXT_SECONDARY,
                ..body
            },
            BlockKind::Image => Self {
                size: 13.,
                line_height: 20.,
                color: TEXT_MUTED,
                ..body
            },
            BlockKind::Code => Self {
                size: 13.,
                line_height: 21.,
                space_above: 4.,
                ..body
            },
            _ => body,
        }
    }
}

/// Texto de ajuda de um bloco vazio. Parágrafos só mostram com o foco, para a
/// página não ficar cheia de dicas.
fn placeholder(kind: BlockKind, focused: bool) -> &'static str {
    match kind {
        BlockKind::Heading1 => "Título 1",
        BlockKind::Heading2 => "Título 2",
        BlockKind::Heading3 => "Título 3",
        BlockKind::Bullet | BlockKind::Numbered => "Item",
        BlockKind::Todo => "Tarefa",
        BlockKind::Quote => "Citação",
        BlockKind::Callout => "Destaque",
        BlockKind::Toggle => "Lista recolhível",
        BlockKind::Code => "Código",
        BlockKind::Paragraph if focused => "Escreva, ou digite / para escolher o tipo de bloco",
        BlockKind::Image if focused => "Escreva uma legenda",
        BlockKind::Paragraph
        | BlockKind::Divider
        | BlockKind::Image
        | BlockKind::File
        | BlockKind::Table => "",
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use gpui_kit::{TestAppContext, WindowHandle, base::Root, size, test::TestWindowExt as _};

    pub(crate) fn open(
        cx: &mut TestAppContext,
        doc: PageDoc,
    ) -> (WindowHandle<Root>, Entity<PageEditor>) {
        cx.update(gpui_kit::init);
        cx.update(crate::init);
        let mut editor = None;
        let window = cx.open_window(size(px(900.), px(700.)), |window, cx| {
            let assets = AssetLibrary::new(std::env::temp_dir().join(format!(
                "nebula-editor-test-{}",
                nebula_model::PageId::new()
            )));
            let view = cx.new(|cx| PageEditor::new(doc, assets, window, cx));
            editor = Some(view.clone());
            let page = cx.new(|_| Page(view));
            Root::new(page, window, cx)
        });
        let editor = editor.unwrap();
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            editor.update(cx, |editor, cx| editor.focus_start(window, cx));
            window.render_frame(cx);
        })
        .unwrap();
        (window, editor)
    }

    /// O editor com a margem da página, como no app (a alça fica nela).
    struct Page(Entity<PageEditor>);

    impl Render for Page {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().pl_12().child(self.0.clone())
        }
    }

    /// Digita `text` e aperta `keys` em ordem; cada item é texto ou uma tecla
    /// entre colchetes, como `"[enter]"`.
    pub(crate) fn type_keys(cx: &mut TestAppContext, window: WindowHandle<Root>, steps: &[&str]) {
        for step in steps {
            cx.update_window(window.into(), |_, window, cx| {
                window.render_frame(cx);
                match step.strip_prefix('[').and_then(|key| key.strip_suffix(']')) {
                    Some(key) => window.press(key, cx),
                    None => window.input(step, cx),
                }
            })
            .unwrap();
            cx.run_until_parked();
        }
    }

    fn blocks(
        cx: &mut TestAppContext,
        editor: &Entity<PageEditor>,
    ) -> Vec<(BlockKind, u8, String)> {
        editor.read_with(cx, |editor, _| {
            editor
                .doc()
                .blocks()
                .into_iter()
                .map(|block| (block.kind, block.indent, block.text))
                .collect()
        })
    }

    fn p(text: &str) -> (BlockKind, u8, String) {
        (BlockKind::Paragraph, 0, text.into())
    }

    #[gpui_kit::test]
    async fn typing_and_enter_create_blocks(cx: &mut TestAppContext) {
        let (window, editor) = open(cx, PageDoc::new());
        type_keys(
            cx,
            window,
            &["Primeira linha", "[enter]", "Segunda", "[enter]", "[enter]"],
        );
        assert_eq!(
            blocks(cx, &editor),
            [p("Primeira linha"), p("Segunda"), p(""), p("")]
        );
    }

    #[gpui_kit::test]
    async fn enter_in_the_middle_splits_the_text(cx: &mut TestAppContext) {
        let (window, editor) = open(cx, PageDoc::new());
        type_keys(
            cx,
            window,
            &[
                "olámundo",
                "[left]",
                "[left]",
                "[left]",
                "[left]",
                "[left]",
                "[enter]",
            ],
        );
        assert_eq!(blocks(cx, &editor), [p("olá"), p("mundo")]);
        // O cursor fica no começo do bloco novo: Backspace junta de volta.
        type_keys(cx, window, &["[backspace]"]);
        assert_eq!(blocks(cx, &editor), [p("olámundo")]);
    }

    #[gpui_kit::test]
    async fn markdown_shortcuts_change_the_block_kind(cx: &mut TestAppContext) {
        let (window, editor) = open(cx, PageDoc::new());
        type_keys(
            cx,
            window,
            &[
                "## ",
                "Instalação",
                "[enter]",
                "- ",
                "um",
                "[enter]",
                "dois",
            ],
        );
        assert_eq!(
            blocks(cx, &editor),
            [
                (BlockKind::Heading2, 0, "Instalação".into()),
                (BlockKind::Bullet, 0, "um".into()),
                (BlockKind::Bullet, 0, "dois".into()),
            ]
        );
        // Enter num item vazio sai da lista.
        type_keys(cx, window, &["[enter]", "[enter]", "fim"]);
        assert_eq!(blocks(cx, &editor).last(), Some(&p("fim")));
    }

    #[gpui_kit::test]
    async fn divider_shortcut_inserts_a_divider_and_moves_on(cx: &mut TestAppContext) {
        let (window, editor) = open(cx, PageDoc::new());
        type_keys(cx, window, &["---", "depois"]);
        assert_eq!(
            blocks(cx, &editor),
            [(BlockKind::Divider, 0, String::new()), p("depois")]
        );
        // Backspace no começo do bloco depois da divisória apaga a divisória.
        type_keys(cx, window, &["[home]", "[home]", "[backspace]"]);
        assert_eq!(blocks(cx, &editor), [p("depois")]);
    }

    #[gpui_kit::test]
    async fn tab_indents_lists_and_backspace_unwinds(cx: &mut TestAppContext) {
        let (window, editor) = open(cx, PageDoc::new());
        type_keys(cx, window, &["- ", "pai", "[enter]", "[tab]", "filho"]);
        assert_eq!(
            blocks(cx, &editor)[1],
            (BlockKind::Bullet, 1, "filho".into())
        );
        type_keys(cx, window, &["[shift-tab]"]);
        assert_eq!(blocks(cx, &editor)[1].1, 0);
        type_keys(cx, window, &["[tab]", "[home]", "[backspace]"]);
        assert_eq!(
            blocks(cx, &editor)[1],
            (BlockKind::Paragraph, 1, "filho".into()),
            "vira parágrafo"
        );
        type_keys(cx, window, &["[backspace]"]);
        assert_eq!(blocks(cx, &editor)[1], p("filho"), "desindenta");
        type_keys(cx, window, &["[backspace]"]);
        assert_eq!(
            blocks(cx, &editor),
            [(BlockKind::Bullet, 0, "paifilho".into())],
            "junta"
        );
    }

    #[gpui_kit::test]
    async fn undo_and_redo_go_through_the_document(cx: &mut TestAppContext) {
        let (window, editor) = open(cx, PageDoc::new());
        type_keys(cx, window, &["abc", "[enter]", "def"]);
        assert_eq!(blocks(cx, &editor), [p("abc"), p("def")]);
        type_keys(cx, window, &["[secondary-z]"]);
        assert_eq!(blocks(cx, &editor), [p("abc"), p("")]);
        type_keys(cx, window, &["[secondary-z]"]);
        assert_eq!(blocks(cx, &editor), [p("abc")]);
        type_keys(cx, window, &["[secondary-shift-z]"]);
        assert_eq!(blocks(cx, &editor), [p("abc"), p("")]);
    }

    #[gpui_kit::test]
    async fn arrows_move_between_blocks(cx: &mut TestAppContext) {
        let doc = PageDoc::with_blocks(&[
            (BlockKind::Paragraph, 0, "um"),
            (BlockKind::Divider, 0, ""),
            (BlockKind::Paragraph, 0, "dois"),
        ]);
        let ids: Vec<BlockId> = doc.blocks().iter().map(|block| block.id).collect();
        let (window, editor) = open(cx, doc);
        let focused =
            |cx: &mut TestAppContext| editor.read_with(cx, |editor, _| editor.focused_block());
        assert_eq!(focused(cx), Some(ids[0]));
        type_keys(cx, window, &["[down]"]);
        assert_eq!(focused(cx), Some(ids[2]), "pula a divisória");
        type_keys(cx, window, &["[up]"]);
        assert_eq!(focused(cx), Some(ids[0]));
        type_keys(cx, window, &["[right]"]);
        assert_eq!(
            focused(cx),
            Some(ids[2]),
            "↑ põe o cursor no fim; → no fim passa para o próximo"
        );
        type_keys(cx, window, &["X"]);
        assert_eq!(blocks(cx, &editor)[2], p("Xdois"));
    }

    #[gpui_kit::test]
    async fn up_in_the_first_block_asks_for_the_title(cx: &mut TestAppContext) {
        let (window, editor) = open(cx, PageDoc::new());
        let events = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let seen = events.clone();
        cx.update(|cx| {
            cx.subscribe(&editor, move |_, event: &EditorEvent, _| {
                seen.borrow_mut().push(event.clone())
            })
            .detach()
        });
        type_keys(cx, window, &["[up]", "x"]);
        assert!(events.borrow().contains(&EditorEvent::FocusTitle));
        assert!(events.borrow().contains(&EditorEvent::Changed));
    }

    #[gpui_kit::test]
    async fn clicking_a_checkbox_toggles_the_task(cx: &mut TestAppContext) {
        let doc = PageDoc::with_blocks(&[(BlockKind::Todo, 0, "revisar PR")]);
        let id = doc.blocks()[0].id;
        let (window, editor) = open(cx, doc);
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.click(("todo", 0usize), cx);
        })
        .unwrap();
        assert!(editor.read_with(cx, |editor, _| editor.doc().block(id).unwrap().checked));
    }

    fn slash_open(cx: &mut TestAppContext, editor: &Entity<PageEditor>) -> bool {
        editor.read_with(cx, |editor, _| editor.slash.is_some())
    }

    #[gpui_kit::test]
    async fn slash_menu_filters_and_applies_with_enter(cx: &mut TestAppContext) {
        let (window, editor) = open(cx, PageDoc::new());
        type_keys(cx, window, &["/"]);
        assert!(slash_open(cx, &editor));
        type_keys(cx, window, &["tit", "[enter]", "Visão geral"]);
        assert!(!slash_open(cx, &editor));
        assert_eq!(
            blocks(cx, &editor),
            [(BlockKind::Heading1, 0, "Visão geral".into())]
        );
    }

    #[gpui_kit::test]
    async fn slash_menu_arrows_choose_the_item(cx: &mut TestAppContext) {
        let (window, editor) = open(cx, PageDoc::new());
        type_keys(
            cx,
            window,
            &["/", "[down]", "[down]", "[up]", "[down]", "[enter]"],
        );
        assert_eq!(
            blocks(cx, &editor),
            [(BlockKind::Heading2, 0, String::new())]
        );
    }

    #[gpui_kit::test]
    async fn slash_menu_keeps_the_text_before_the_slash(cx: &mut TestAppContext) {
        let (window, editor) = open(cx, PageDoc::new());
        type_keys(cx, window, &["veja ", "/", "codigo", "[enter]"]);
        assert_eq!(blocks(cx, &editor), [(BlockKind::Code, 0, "veja ".into())]);
    }

    #[gpui_kit::test]
    async fn escape_closes_the_menu_and_keeps_the_text(cx: &mut TestAppContext) {
        let (window, editor) = open(cx, PageDoc::new());
        type_keys(cx, window, &["/", "tit", "[escape]"]);
        assert!(!slash_open(cx, &editor));
        type_keys(cx, window, &["[enter]"]);
        assert_eq!(blocks(cx, &editor), [p("/tit"), p("")]);
    }

    #[gpui_kit::test]
    async fn slash_inside_a_word_does_not_open_the_menu(cx: &mut TestAppContext) {
        let (window, editor) = open(cx, PageDoc::new());
        type_keys(cx, window, &["e", "/", "ou"]);
        assert!(!slash_open(cx, &editor));
        assert_eq!(blocks(cx, &editor), [p("e/ou")]);
    }

    #[gpui_kit::test]
    async fn slash_divider_adds_a_paragraph_below(cx: &mut TestAppContext) {
        let (window, editor) = open(cx, PageDoc::new());
        type_keys(cx, window, &["/", "divisoria", "[enter]", "depois"]);
        assert_eq!(
            blocks(cx, &editor),
            [(BlockKind::Divider, 0, String::new()), p("depois")]
        );
    }

    #[gpui_kit::test]
    async fn clicking_a_slash_item_applies_it(cx: &mut TestAppContext) {
        let (window, editor) = open(cx, PageDoc::new());
        type_keys(cx, window, &["/"]);
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            let block = window.find(("block", 0usize)).bounds();
            let menu = window.find("slash-menu").bounds();
            assert!(
                menu.top() >= block.top() + px(20.),
                "abaixo do bloco: {menu:?} {block:?}"
            );
            assert!(
                (menu.left() - block.left()).abs() < px(1.),
                "alinhado: {menu:?} {block:?}"
            );
            assert!(
                menu.size.height > px(200.) && menu.size.width == px(300.),
                "{menu:?}"
            );
            window.click(("slash-item", 6usize), cx);
        })
        .unwrap();
        cx.run_until_parked();
        type_keys(cx, window, &["comprar café"]);
        assert_eq!(
            blocks(cx, &editor),
            [(BlockKind::Todo, 0, "comprar café".into())]
        );
    }

    fn bind_format_keys(cx: &mut TestAppContext) {
        use gpui_kit::KeyBinding;
        let context = Some(crate::EDITOR_CONTEXT);
        cx.update(|cx| {
            cx.bind_keys([
                KeyBinding::new("cmd-b", ToggleBold, context),
                KeyBinding::new("cmd-i", ToggleItalic, context),
                KeyBinding::new("cmd-e", ToggleCode, context),
                KeyBinding::new("cmd-k", EditLink, context),
            ])
        });
    }

    fn spans(
        cx: &mut TestAppContext,
        editor: &Entity<PageEditor>,
        index: usize,
    ) -> Vec<nebula_model::Span> {
        editor.read_with(cx, |editor, _| editor.doc().blocks()[index].spans.clone())
    }

    #[gpui_kit::test]
    async fn shortcuts_format_the_selection_and_draw_it(cx: &mut TestAppContext) {
        let (window, editor) = open(cx, PageDoc::new());
        bind_format_keys(cx);
        type_keys(
            cx,
            window,
            &[
                "um texto",
                "[shift-left]",
                "[shift-left]",
                "[shift-left]",
                "[shift-left]",
                "[shift-left]",
                "[cmd-b]",
                "[cmd-i]",
            ],
        );
        let spans = spans(cx, &editor, 0);
        assert_eq!(spans.len(), 1);
        assert_eq!(spans[0].range, 3..8);
        assert!(spans[0].marks.bold && spans[0].marks.italic);
        let drawn = editor.read_with(cx, |editor, cx| editor.rows[0].input.decorations_len(cx));
        assert_eq!(drawn, 1, "o campo desenha a marca");

        // De novo desliga; ⌘Z desfaz.
        type_keys(cx, window, &["[cmd-b]"]);
        assert!(!spans_of(cx, &editor)[0].marks.bold);
        type_keys(cx, window, &["[secondary-z]"]);
        assert!(spans_of(cx, &editor)[0].marks.bold);
    }

    fn spans_of(cx: &mut TestAppContext, editor: &Entity<PageEditor>) -> Vec<nebula_model::Span> {
        spans(cx, editor, 0)
    }

    #[gpui_kit::test]
    async fn inline_markdown_formats_and_stops_at_the_edge(cx: &mut TestAppContext) {
        let (window, editor) = open(cx, PageDoc::new());
        type_keys(
            cx,
            window,
            &["rode **", "cargo", "**", " e `", "ls", "`", " fim"],
        );
        assert_eq!(blocks(cx, &editor), [p("rode cargo e ls fim")]);
        let spans = spans_of(cx, &editor);
        assert_eq!(spans.len(), 2, "{spans:?}");
        assert_eq!((spans[0].range.clone(), spans[0].marks.bold), (5..10, true));
        assert_eq!(
            (spans[1].range.clone(), spans[1].marks.code),
            (13..15, true)
        );
    }

    #[gpui_kit::test]
    async fn format_bar_appears_on_selection(cx: &mut TestAppContext) {
        let (window, editor) = open(cx, PageDoc::new());
        type_keys(cx, window, &["olá mundo"]);
        let bar = |cx: &mut TestAppContext| {
            cx.update_window(window.into(), |_, window, cx| {
                window.render_frame(cx);
                window.try_find("format-bar").is_some()
            })
            .unwrap()
        };
        assert!(!bar(cx));
        type_keys(
            cx,
            window,
            &[
                "[shift-left]",
                "[shift-left]",
                "[shift-left]",
                "[shift-left]",
                "[shift-left]",
            ],
        );
        assert!(bar(cx), "selecionar mostra a barra");
        cx.update_window(window.into(), |_, window, cx| {
            let bar = window.find("format-bar").bounds();
            let block = window.find(("block", 0usize)).bounds();
            assert!(
                bar.top() >= block.top() + px(20.),
                "abaixo da linha: {bar:?} {block:?}"
            );
            window.click("format-strike", cx);
        })
        .unwrap();
        cx.run_until_parked();
        let spans = spans_of(cx, &editor);
        assert_eq!(
            (spans[0].range.clone(), spans[0].marks.strike),
            (5..10, true)
        );
        type_keys(cx, window, &["[right]"]);
        assert!(!bar(cx), "sem seleção some");
    }

    #[gpui_kit::test]
    async fn links_are_added_shown_and_removed(cx: &mut TestAppContext) {
        let (window, editor) = open(cx, PageDoc::new());
        bind_format_keys(cx);
        type_keys(
            cx,
            window,
            &[
                "veja a doc",
                "[shift-left]",
                "[shift-left]",
                "[shift-left]",
                "[cmd-k]",
            ],
        );
        assert!(editor.read_with(cx, |editor, _| editor.link_edit.is_some()));
        type_keys(cx, window, &["https://loro.dev", "[enter]"]);
        assert_eq!(
            blocks(cx, &editor),
            [p("veja a doc")],
            "Enter no link não quebra o bloco"
        );
        let spans = spans_of(cx, &editor);
        assert_eq!(spans[0].range, 7..10);
        assert_eq!(spans[0].marks.link.as_deref(), Some("https://loro.dev"));

        // Cursor dentro do link mostra o link; "Remover" tira.
        type_keys(cx, window, &["[left]"]);
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.click("link-remove", cx);
        })
        .unwrap();
        cx.run_until_parked();
        assert!(spans_of(cx, &editor).is_empty());
    }

    #[gpui_kit::test]
    async fn cmd_k_without_selection_asks_for_the_palette(cx: &mut TestAppContext) {
        let (window, editor) = open(cx, PageDoc::new());
        bind_format_keys(cx);
        let events = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let seen = events.clone();
        cx.update(|cx| {
            cx.subscribe(&editor, move |_, event: &EditorEvent, _| {
                seen.borrow_mut().push(event.clone())
            })
            .detach()
        });
        type_keys(cx, window, &["texto", "[cmd-k]"]);
        assert!(events.borrow().contains(&EditorEvent::OpenCommandPalette));
        assert!(editor.read_with(cx, |editor, _| editor.link_edit.is_none()));
    }

    #[gpui_kit::test]
    async fn dragging_the_handle_moves_the_block_with_its_children(cx: &mut TestAppContext) {
        let doc = PageDoc::with_blocks(&[
            (BlockKind::Bullet, 0, "A"),
            (BlockKind::Bullet, 1, "A1"),
            (BlockKind::Bullet, 0, "B"),
            (BlockKind::Paragraph, 0, "C"),
        ]);
        let (window, editor) = open(cx, doc);
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            assert!(
                !window.find(("drag", 0usize)).visible(),
                "só aparece no hover"
            );
            window.hover(("frame", 0usize), cx);
            window.drag_to(("drag", 0usize), ("drop-after", 3usize), cx);
        })
        .unwrap();
        cx.run_until_parked();
        let texts: Vec<(u8, String)> = blocks(cx, &editor)
            .into_iter()
            .map(|(_, indent, text)| (indent, text))
            .collect();
        assert_eq!(
            texts,
            [(0, "B"), (0, "C"), (0, "A"), (1, "A1")].map(|(i, t)| (i, t.to_string()))
        );
        // ⌘Z desfaz o arrasto.
        type_keys(cx, window, &["[secondary-z]"]);
        assert_eq!(blocks(cx, &editor)[0].2, "A");
    }

    #[gpui_kit::test]
    async fn dragging_to_the_side_makes_columns(cx: &mut TestAppContext) {
        let doc = PageDoc::with_blocks(&[
            (BlockKind::Paragraph, 0, "A"),
            (BlockKind::Paragraph, 0, "B"),
            (BlockKind::Paragraph, 0, "C"),
        ]);
        let (window, editor) = open(cx, doc);
        let drag = |cx: &mut TestAppContext, from: usize, to: (&'static str, usize)| {
            cx.update_window(window.into(), |_, window, cx| {
                window.render_frame(cx);
                window.hover(("frame", from), cx);
                window.drag_to(("drag", from), to, cx);
            })
            .unwrap();
            cx.run_until_parked();
        };
        // C para o lado de A: duas colunas, B continua embaixo.
        drag(cx, 2, ("drop-beside", 0));
        let texts: Vec<String> = blocks(cx, &editor).into_iter().map(|b| b.2).collect();
        assert_eq!(texts, ["A", "C", "B"]);
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            let left = window.find(("frame", 0usize)).bounds();
            let right = window.find(("frame", 1usize)).bounds();
            assert!(
                right.left() > left.right(),
                "lado a lado: {left:?} {right:?}"
            );
            assert_eq!(left.top(), right.top());
            let below = window.find(("frame", 2usize)).bounds();
            assert!(below.top() >= left.bottom(), "B fica embaixo do grupo");
            assert!(window.try_find(("columns", 0usize)).is_some());
        })
        .unwrap();
        // B para baixo de C: entra na coluna da direita.
        drag(cx, 2, ("drop-after", 1));
        editor.read_with(cx, |editor, _| {
            assert_eq!(editor.groups.len(), 1);
            assert_eq!(editor.groups[0].columns, vec![vec![0], vec![1, 2]]);
        });
        // ⌘Z desfaz; desfazendo de novo, a página volta a ser uma coluna só.
        type_keys(cx, window, &["[secondary-z]", "[secondary-z]"]);
        editor.read_with(cx, |editor, _| assert!(editor.groups.is_empty()));
        let texts: Vec<String> = blocks(cx, &editor).into_iter().map(|b| b.2).collect();
        assert_eq!(texts, ["A", "B", "C"]);
    }

    #[gpui_kit::test]
    async fn enter_in_a_column_stays_in_the_column(cx: &mut TestAppContext) {
        let mut doc = PageDoc::with_blocks(&[
            (BlockKind::Paragraph, 0, "A"),
            (BlockKind::Paragraph, 0, "B"),
        ]);
        let ids: Vec<BlockId> = doc.blocks().iter().map(|block| block.id).collect();
        doc.move_beside(ids[1], ids[0]).unwrap();
        let (window, editor) = open(cx, doc);
        cx.update_window(window.into(), |_, window, cx| {
            editor.update(cx, |editor, cx| {
                editor.focus_block(ids[0], None, window, cx)
            });
            window.render_frame(cx);
        })
        .unwrap();
        type_keys(cx, window, &["[enter]", "novo"]);
        editor.read_with(cx, |editor, _| {
            let texts: Vec<&str> = editor
                .rows
                .iter()
                .map(|row| row.block.text.as_str())
                .collect();
            assert_eq!(texts, ["A", "novo", "B"]);
            assert_eq!(editor.groups[0].columns, vec![vec![0, 1], vec![2]]);
        });
    }

    fn set_clipboard(cx: &mut TestAppContext, text: &str) {
        let text = text.to_string();
        cx.update(|cx| cx.write_to_clipboard(ClipboardItem::new_string(text)));
    }

    fn clipboard(cx: &mut TestAppContext) -> String {
        cx.update(|cx| {
            cx.read_from_clipboard()
                .and_then(|item| item.text())
                .unwrap_or_default()
        })
    }

    #[gpui_kit::test]
    async fn pasting_markdown_into_an_empty_block_creates_blocks(cx: &mut TestAppContext) {
        let (window, editor) = open(cx, PageDoc::new());
        set_clipboard(
            cx,
            "## Instalar\n- rode `cargo build`\n- [x] pronto\n```sh\nls -la\n```",
        );
        type_keys(cx, window, &["[secondary-v]"]);
        assert_eq!(
            blocks(cx, &editor),
            [
                (BlockKind::Heading2, 0, "Instalar".into()),
                (BlockKind::Bullet, 0, "rode cargo build".into()),
                (BlockKind::Todo, 0, "pronto".into()),
                (BlockKind::Code, 0, "ls -la".into()),
            ]
        );
        assert!(spans(cx, &editor, 1)[0].marks.code);
        // O cursor fica no fim do último bloco colado.
        type_keys(cx, window, &["!"]);
        assert_eq!(blocks(cx, &editor)[3].2, "ls -la!");
    }

    #[gpui_kit::test]
    async fn pasting_in_the_middle_wraps_around_the_cursor(cx: &mut TestAppContext) {
        let (window, editor) = open(cx, PageDoc::new());
        type_keys(cx, window, &["antes depois"]);
        for _ in 0.."depois".len() {
            type_keys(cx, window, &["[left]"]);
        }
        set_clipboard(cx, "um\n- dois\ntrês");
        type_keys(cx, window, &["[secondary-v]"]);
        assert_eq!(
            blocks(cx, &editor),
            [
                p("antes um"),
                (BlockKind::Bullet, 0, "dois".into()),
                p("trêsdepois"),
            ]
        );
        // Uma linha só continua colando dentro do bloco.
        set_clipboard(cx, "X");
        type_keys(cx, window, &["[secondary-v]"]);
        assert_eq!(blocks(cx, &editor)[2], p("trêsXdepois"));
    }

    #[gpui_kit::test]
    async fn escape_selects_blocks_to_copy_and_delete(cx: &mut TestAppContext) {
        let doc = PageDoc::with_blocks(&[
            (BlockKind::Heading1, 0, "Título"),
            (BlockKind::Bullet, 0, "um"),
            (BlockKind::Bullet, 0, "dois"),
        ]);
        let (window, editor) = open(cx, doc);
        let selection =
            |cx: &mut TestAppContext| editor.read_with(cx, |editor, _| editor.selected_rows());
        type_keys(cx, window, &["[escape]"]);
        assert_eq!(selection(cx), Some(0..=0));
        type_keys(cx, window, &["[shift-down]", "[secondary-c]"]);
        assert_eq!(selection(cx), Some(0..=1));
        assert_eq!(clipboard(cx), "# Título\n- um");

        type_keys(cx, window, &["[backspace]"]);
        assert_eq!(blocks(cx, &editor), [(BlockKind::Bullet, 0, "dois".into())]);
        assert_eq!(selection(cx), None);
        type_keys(cx, window, &["[secondary-z]"]);
        assert_eq!(blocks(cx, &editor).len(), 3, "⌘Z devolve os blocos");
    }

    #[gpui_kit::test]
    async fn cmd_a_twice_selects_every_block(cx: &mut TestAppContext) {
        let doc = PageDoc::with_blocks(&[
            (BlockKind::Paragraph, 0, "um"),
            (BlockKind::Paragraph, 0, "dois"),
            (BlockKind::Paragraph, 0, "três"),
        ]);
        let (window, editor) = open(cx, doc);
        type_keys(cx, window, &["[secondary-a]"]);
        assert_eq!(
            editor.read_with(cx, |editor, _| editor.selected_rows()),
            None,
            "1º ⌘A: o texto"
        );
        type_keys(cx, window, &["[secondary-a]"]);
        assert_eq!(
            editor.read_with(cx, |editor, _| editor.selected_rows()),
            Some(0..=2)
        );
        type_keys(cx, window, &["[secondary-x]"]);
        assert_eq!(clipboard(cx), "um\ndois\ntrês");
        assert_eq!(blocks(cx, &editor), [p("")]);
    }

    #[gpui_kit::test]
    async fn toggles_hold_children_and_collapse(cx: &mut TestAppContext) {
        let (window, editor) = open(cx, PageDoc::new());
        type_keys(
            cx,
            window,
            &["/", "recolh", "[enter]", "Detalhes", "[enter]", "escondido"],
        );
        assert_eq!(
            blocks(cx, &editor),
            [
                (BlockKind::Toggle, 0, "Detalhes".into()),
                (BlockKind::Paragraph, 1, "escondido".into()),
            ],
            "Enter no título cria um filho dentro"
        );
        // Sai do toggle e escreve um bloco depois dele.
        type_keys(cx, window, &["[enter]", "[backspace]", "fora"]);
        assert_eq!(
            blocks(cx, &editor).last(),
            Some(&p("fora")),
            "Backspace desindenta"
        );
        type_keys(cx, window, &["[enter]", "depois"]);

        click(cx, window, ("toggle-arrow", 0));
        let visible = |cx: &mut TestAppContext| {
            cx.update_window(window.into(), |_, window, cx| {
                window.render_frame(cx);
                window.try_find(("block", 1usize)).is_some()
            })
            .unwrap()
        };
        assert!(editor.read_with(cx, |editor, _| editor.doc().blocks()[0].collapsed));
        assert!(!visible(cx), "o filho some");
        // Do último bloco, ↑↑ chega ao toggle pulando o filho escondido.
        type_keys(cx, window, &["[up]", "[up]"]);
        let first = editor.read_with(cx, |editor, _| editor.doc().blocks()[0].id);
        assert_eq!(
            editor.read_with(cx, |editor, _| editor.focused_block()),
            Some(first)
        );
        // Enter no toggle recolhido continua depois dos filhos.
        type_keys(cx, window, &["[enter]", "novo"]);
        let all = blocks(cx, &editor);
        assert_eq!(all[2], p("novo"), "{all:?}");
        click(cx, window, ("toggle-arrow", 0));
        assert!(visible(cx), "expandir mostra de novo");
    }

    #[gpui_kit::test]
    async fn code_blocks_get_a_filename(cx: &mut TestAppContext) {
        let doc = PageDoc::with_blocks(&[(BlockKind::Code, 0, "fn main() {}")]);
        let (window, editor) = open(cx, doc);
        click(cx, window, ("code-filename", 0));
        assert!(editor.read_with(cx, |editor, _| editor.filename_edit.is_some()));
        // Backspace e Enter no campo do nome não mexem no bloco de código.
        type_keys(cx, window, &["src/mainx", "[backspace]", ".rs", "[enter]"]);
        let block = editor.read_with(cx, |editor, _| editor.doc().blocks()[0].clone());
        assert_eq!(
            (block.kind, block.filename.as_str()),
            (BlockKind::Code, "src/main.rs")
        );
        assert_eq!(block.text, "fn main() {}");
        assert!(editor.read_with(cx, |editor, _| editor.filename_edit.is_none()));
    }

    #[gpui_kit::test]
    async fn dragging_in_the_margin_selects_blocks(cx: &mut TestAppContext) {
        let doc = PageDoc::with_blocks(&[
            (BlockKind::Paragraph, 0, "um"),
            (BlockKind::Paragraph, 0, "dois"),
            (BlockKind::Paragraph, 0, "três"),
            (BlockKind::Paragraph, 0, "quatro"),
        ]);
        let (window, editor) = open(cx, doc);
        let selected =
            |cx: &mut TestAppContext| editor.read_with(cx, |editor, _| editor.selected_rows());
        let center =
            |window: &mut Window, id: (&'static str, usize)| window.find(id).bounds().center();
        // Um ponto na margem esquerda ou direita da linha `index`.
        let margin = |window: &mut Window, side: &str, index: usize| {
            let row = window.find(("row", index)).bounds();
            let x = if side == "left" {
                row.left() + px(12.)
            } else {
                row.right() - px(12.)
            };
            gpui_kit::point(x, row.center().y)
        };

        // Um clique na margem não seleciona nada.
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            let at = margin(window, "left", 1);
            window.drag(at, at, cx);
        })
        .unwrap();
        assert_eq!(selected(cx), None);

        // Da margem esquerda do 2º bloco até o texto do 4º.
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            let from = margin(window, "left", 1);
            let to = center(window, ("block", 3));
            window.drag(from, to, cx);
        })
        .unwrap();
        assert_eq!(selected(cx), Some(1..=3));
        // De baixo para cima, pela margem direita.
        cx.update_window(window.into(), |_, window, cx| {
            let from = margin(window, "right", 2);
            let to = margin(window, "right", 0);
            window.drag(from, to, cx);
        })
        .unwrap();
        assert_eq!(selected(cx), Some(0..=2));
        // Com a seleção feita pelo mouse, o teclado age nos blocos.
        type_keys(cx, window, &["[backspace]"]);
        let texts: Vec<String> = editor.read_with(cx, |editor, _| {
            editor.doc().blocks().into_iter().map(|b| b.text).collect()
        });
        assert_eq!(texts, ["quatro"]);
    }

    #[gpui_kit::test]
    async fn dragging_inside_the_text_selects_text_not_blocks(cx: &mut TestAppContext) {
        let doc = PageDoc::with_blocks(&[
            (BlockKind::Paragraph, 0, "um texto comprido"),
            (BlockKind::Paragraph, 0, "dois"),
        ]);
        let (window, editor) = open(cx, doc);
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            let from = window.find(("block", 0usize)).bounds().center();
            let to = window.find(("block", 1usize)).bounds().center();
            window.drag(from, to, cx);
        })
        .unwrap();
        assert_eq!(
            editor.read_with(cx, |editor, _| editor.selected_rows()),
            None
        );
    }

    #[gpui_kit::test]
    async fn shift_click_selects_a_range_of_blocks(cx: &mut TestAppContext) {
        let doc = PageDoc::with_blocks(&[
            (BlockKind::Paragraph, 0, "um"),
            (BlockKind::Paragraph, 0, "dois"),
            (BlockKind::Paragraph, 0, "três"),
            (BlockKind::Paragraph, 0, "quatro"),
        ]);
        let (window, editor) = open(cx, doc);
        let shift = gpui_kit::Modifiers {
            shift: true,
            ..Default::default()
        };
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.click_with_modifiers(("block", 2usize), shift, cx);
        })
        .unwrap();
        assert_eq!(
            editor.read_with(cx, |editor, _| editor.selected_rows()),
            Some(0..=2)
        );
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.click_with_modifiers(("block", 3usize), shift, cx);
        })
        .unwrap();
        assert_eq!(
            editor.read_with(cx, |editor, _| editor.selected_rows()),
            Some(0..=3),
            "estende"
        );
        type_keys(cx, window, &["[backspace]"]);
        assert_eq!(blocks(cx, &editor), [p("")]);
    }

    #[gpui_kit::test]
    async fn shift_arrows_at_the_edge_start_a_block_selection(cx: &mut TestAppContext) {
        let doc = PageDoc::with_blocks(&[
            (BlockKind::Bullet, 0, "a"),
            (BlockKind::Bullet, 0, "b"),
            (BlockKind::Bullet, 0, "c"),
        ]);
        let (window, editor) = open(cx, doc);
        type_keys(cx, window, &["[down]", "[shift-down]"]);
        assert_eq!(
            editor.read_with(cx, |editor, _| editor.selected_rows()),
            Some(1..=2)
        );
        type_keys(cx, window, &["[tab]"]);
        let indents: Vec<u8> = blocks(cx, &editor).iter().map(|block| block.1).collect();
        assert_eq!(indents, [0, 1, 1]);
        type_keys(cx, window, &["[enter]", "!"]);
        assert_eq!(
            blocks(cx, &editor)[2].2,
            "c!",
            "Enter volta a editar a ponta"
        );
    }

    fn code_lang(cx: &mut TestAppContext, editor: &Entity<PageEditor>, index: usize) -> String {
        editor.read_with(cx, |editor, _| editor.doc().blocks()[index].lang.clone())
    }

    fn click(cx: &mut TestAppContext, window: WindowHandle<Root>, id: (&'static str, usize)) {
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.click(id, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    #[gpui_kit::test]
    async fn code_blocks_use_the_code_editor_and_keep_newlines(cx: &mut TestAppContext) {
        let (window, editor) = open(cx, PageDoc::new());
        type_keys(cx, window, &["```", "let x = 1;", "[enter]", "let y = 2;"]);
        assert!(editor.read_with(cx, |editor, _| editor.rows[0].input.is_code()));
        assert_eq!(
            blocks(cx, &editor),
            [(BlockKind::Code, 0, "let x = 1;\nlet y = 2;".into())]
        );
        // ⌘Enter sai do código para um parágrafo novo.
        type_keys(cx, window, &["[secondary-enter]", "depois"]);
        assert_eq!(blocks(cx, &editor)[1], p("depois"));
    }

    #[gpui_kit::test]
    async fn arrow_down_at_the_end_of_a_last_code_block_adds_a_paragraph(cx: &mut TestAppContext) {
        let doc = PageDoc::with_blocks(&[(BlockKind::Code, 0, "a\nb")]);
        let (window, editor) = open(cx, doc);
        type_keys(cx, window, &["[down]", "[down]", "fim"]);
        assert_eq!(blocks(cx, &editor).last(), Some(&p("fim")));
    }

    #[gpui_kit::test]
    async fn pasting_code_detects_the_language(cx: &mut TestAppContext) {
        let (window, editor) = open(cx, PageDoc::new());
        type_keys(cx, window, &["```"]);
        set_clipboard(
            cx,
            "fn main() {\n    let mut total = 0;\n    println!(\"{total}\");\n}",
        );
        type_keys(cx, window, &["[secondary-v]"]);
        assert_eq!(
            blocks(cx, &editor).len(),
            1,
            "colar dentro do código não cria blocos"
        );
        assert_eq!(code_lang(cx, &editor, 0), "rust");
    }

    #[gpui_kit::test]
    async fn pasting_code_into_a_paragraph_makes_a_code_block(cx: &mut TestAppContext) {
        let (window, editor) = open(cx, PageDoc::new());
        set_clipboard(cx, "def soma(a, b):\n    return a + b\n\nprint(soma(1, 2))");
        type_keys(cx, window, &["[secondary-v]"]);
        assert_eq!(
            blocks(cx, &editor),
            [(
                BlockKind::Code,
                0,
                "def soma(a, b):\n    return a + b\n\nprint(soma(1, 2))".into()
            )]
        );
        assert_eq!(code_lang(cx, &editor, 0), "python");
    }

    #[gpui_kit::test]
    async fn language_picker_copy_and_wrap(cx: &mut TestAppContext) {
        let doc = PageDoc::with_blocks(&[(BlockKind::Code, 0, "print('oi')")]);
        let (window, editor) = open(cx, doc);
        click(cx, window, ("code-language", 0));
        assert!(editor.read_with(cx, |editor, _| editor.language_picker.is_some()));
        let python = LANGUAGES
            .iter()
            .position(|language| language.id == "python")
            .unwrap();
        click(cx, window, ("language-item", python));
        assert_eq!(code_lang(cx, &editor, 0), "python");
        assert!(editor.read_with(cx, |editor, _| editor.language_picker.is_none()));

        click(cx, window, ("code-copy", 0));
        assert_eq!(clipboard(cx), "print('oi')");
        assert!(editor.read_with(cx, |editor, _| editor.copied.is_some()));
        cx.executor().advance_clock(Duration::from_secs(2));
        cx.run_until_parked();
        assert!(
            editor.read_with(cx, |editor, _| editor.copied.is_none()),
            "o aviso some"
        );

        click(cx, window, ("code-wrap", 0));
        assert!(editor.read_with(cx, |editor, _| editor.doc().blocks()[0].wrap));
    }

    #[gpui_kit::test]
    async fn code_blocks_up_to_the_limit_show_every_line(cx: &mut TestAppContext) {
        let code: Vec<String> = (1..=CODE_COLLAPSED_LINES)
            .map(|n| format!("linha {n}"))
            .collect();
        let code = code.join("\n");
        let doc = PageDoc::with_blocks(&[(BlockKind::Code, 0, code.as_str())]);
        let (window, _) = open(cx, doc);
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            let height = window.find(("block", 0usize)).bounds().size.height;
            let lines = CODE_COLLAPSED_LINES as f32;
            assert!(height > px(lines * CODE_LINE_HEIGHT), "{height:?}");
            assert!(
                window.try_find(("code-expand", 0usize)).is_none(),
                "sem botão de expandir"
            );
        })
        .unwrap();
    }

    #[gpui_kit::test]
    async fn long_code_blocks_start_collapsed(cx: &mut TestAppContext) {
        let total = CODE_COLLAPSED_LINES + 30;
        let code: Vec<String> = (1..=total).map(|n| format!("linha {n}")).collect();
        let code = code.join("\n");
        let doc = PageDoc::with_blocks(&[(BlockKind::Code, 0, code.as_str())]);
        let (window, editor) = open(cx, doc);
        let height = |cx: &mut TestAppContext| {
            cx.update_window(window.into(), |_, window, cx| {
                window.render_frame(cx);
                window.find(("block", 0usize)).bounds().size.height
            })
            .unwrap()
        };
        let limit = CODE_COLLAPSED_LINES as f32;
        let collapsed = height(cx);
        assert!(
            collapsed < px((limit + 5.) * CODE_LINE_HEIGHT),
            "{collapsed:?}"
        );
        // O botão fica abaixo da janela de teste: confere que existe e expande.
        cx.update_window(window.into(), |_, window, _| {
            assert!(window.try_find(("code-expand", 0usize)).is_some());
        })
        .unwrap();
        editor.update(cx, |editor, cx| {
            let id = editor.rows[0].block.id;
            editor.toggle_code_expanded(id, cx);
        });
        let open = height(cx);
        assert!(open > px(total as f32 * CODE_LINE_HEIGHT), "{open:?}");
        assert!(editor.read_with(cx, |editor, _| !editor.expanded_code.is_empty()));
    }
}

#[cfg(test)]
mod perf {
    use super::tests::*;
    use super::*;
    use gpui_kit::{TestAppContext, test::TestWindowExt as _};
    use std::time::Instant;

    fn long_doc(blocks: usize) -> PageDoc {
        let mut markdown = String::new();
        for n in 0..blocks / 10 {
            markdown.push_str(&format!(
                "## Seção {n}\nParágrafo com **negrito** e `código` número {n}, longo o bastante para quebrar em mais de uma linha quando a janela é estreita.\n- item a\n- item b\n  - sub item\n1. passo\n- [ ] tarefa\n> citação\n```rust\nfn f{n}() {{ println!(\"{n}\"); }}\n```\nFim da seção.\n"
            ));
        }
        PageDoc::from_parsed(&nebula_model::markdown::parse_markdown(&markdown))
    }

    #[gpui_kit::test]
    #[ignore = "medição: cargo test -p nebula-editor --release perf -- --ignored --nocapture"]
    async fn open_time_for_long_pages(cx: &mut TestAppContext) {
        for blocks in [200, 2000] {
            let doc = long_doc(blocks);
            let count = doc.len();
            let start = Instant::now();
            let (window, _editor) = open(cx, doc);
            let opened = start.elapsed();
            let start = Instant::now();
            cx.update_window(window.into(), |_, window, cx| window.render_frame(cx))
                .unwrap();
            let frame = start.elapsed();
            eprintln!("MEDIÇÃO {count} blocos: abrir {opened:?}, um frame {frame:?}");
        }
    }
}
