//! O campo de um bloco: texto corrido (com marcas) ou editor de código (com
//! highlight e números de linha). As duas formas expõem as mesmas operações.

use std::ops::Range;

use gpui_kit::{
    App, AppContext as _, Entity, SharedString, Window,
    component::input::{EditorState, TabSize, TextDecoration, TextareaState},
};
use nebula_model::{Block, BlockKind, code::normalize_language};

/// Linhas máximas de um bloco de texto (na prática, sem limite).
const MAX_ROWS: usize = 100_000;

#[derive(Clone)]
pub(crate) enum Field {
    Text(Entity<TextareaState>),
    Code(Entity<EditorState>),
}

/// Roda `$body` com `$state` sendo o estado do campo, seja qual for o tipo.
macro_rules! with_state {
    ($field:expr, $state:ident => $body:expr) => {
        match $field {
            Field::Text($state) => $body,
            Field::Code($state) => $body,
        }
    };
}

impl Field {
    pub(crate) fn new(block: &Block, placeholder: &str, window: &mut Window, cx: &mut App) -> Self {
        let text = block.text.clone();
        if block.kind == BlockKind::Code {
            let language = normalize_language(&block.lang).to_string();
            let wrap = block.wrap;
            let placeholder = placeholder.to_string();
            Field::Code(cx.new(|cx| {
                let mut state = EditorState::new(window, cx)
                    .language(language)
                    .line_number(true)
                    .active_line_only_when_focused(true)
                    .indent_guides(false)
                    .folding(false)
                    .searchable(false)
                    .tab_size(TabSize {
                        tab_size: 4,
                        hard_tabs: false,
                    })
                    .soft_wrap(wrap)
                    .placeholder(placeholder);
                state.set_value(text, window, cx);
                state
            }))
        } else {
            let decorations = crate::format::decorations(&block.spans);
            let placeholder = placeholder.to_string();
            Field::Text(cx.new(|cx| {
                let mut state = TextareaState::new(window, cx)
                    .auto_grow(1, MAX_ROWS)
                    .soft_wrap(true)
                    .placeholder(placeholder);
                state.set_value(text, window, cx);
                state.set_decorations(decorations, cx);
                state
            }))
        }
    }

    pub(crate) fn is_code(&self) -> bool {
        matches!(self, Field::Code(_))
    }

    pub(crate) fn value(&self, cx: &App) -> SharedString {
        with_state!(self, state => state.read(cx).value())
    }

    pub(crate) fn cursor(&self, cx: &App) -> usize {
        with_state!(self, state => state.read(cx).cursor())
    }

    pub(crate) fn selected_range(&self, cx: &App) -> Range<usize> {
        with_state!(self, state => state.read(cx).selected_range())
    }

    /// O cursor está na primeira (`direction < 0`) ou na última linha visual.
    pub(crate) fn cursor_at_edge(&self, direction: isize, cx: &App) -> bool {
        with_state!(self, state => {
            let input = state.read(cx);
            let map = input.display_map();
            let row = map.offset_to_display_row(input.cursor(), false);
            if direction < 0 {
                row == 0
            } else {
                row + 1 >= map.display_row_count()
            }
        })
    }

    pub(crate) fn set_value(&self, text: String, window: &mut Window, cx: &mut App) {
        with_state!(self, state => state.update(cx, |input, cx| input.set_value(text, window, cx)))
    }

    pub(crate) fn set_placeholder(&self, text: &'static str, window: &mut Window, cx: &mut App) {
        with_state!(self, state => {
            state.update(cx, |input, cx| input.set_placeholder(text, window, cx))
        })
    }

    pub(crate) fn focus(&self, window: &mut Window, cx: &mut App) {
        with_state!(self, state => state.update(cx, |input, cx| input.focus(window, cx)))
    }

    pub(crate) fn select(&self, range: Range<usize>, cx: &mut App) {
        with_state!(self, state => {
            state.update(cx, |input, cx| input.set_selections(vec![(range, false)], cx))
        })
    }

    /// Marcas inline; blocos de código não têm.
    pub(crate) fn set_decorations(&self, decorations: Vec<TextDecoration>, cx: &mut App) {
        if let Field::Text(state) = self {
            state.update(cx, |input, cx| input.set_decorations(decorations, cx));
        }
    }

    #[cfg(test)]
    pub(crate) fn decorations_len(&self, cx: &App) -> usize {
        match self {
            Field::Text(state) => state.read(cx).decorations().len(),
            Field::Code(_) => 0,
        }
    }

    pub(crate) fn set_language(&self, language: &str, cx: &mut App) {
        if let Field::Code(state) = self {
            let language = normalize_language(language).to_string();
            state.update(cx, |input, cx| input.set_highlighter(language, cx));
        }
    }

    pub(crate) fn set_soft_wrap(&self, wrap: bool, window: &mut Window, cx: &mut App) {
        with_state!(self, state => {
            state.update(cx, |input, cx| input.set_soft_wrap(wrap, window, cx))
        })
    }

    /// Linhas visuais (com a quebra de linha), depois que o campo foi desenhado.
    pub(crate) fn display_rows(&self, cx: &App) -> usize {
        with_state!(self, state => state.read(cx).display_map().display_row_count())
    }

    /// Linhas do texto (pelo menos uma).
    pub(crate) fn line_count(&self, cx: &App) -> usize {
        let text = self.value(cx);
        text.split('\n').count().max(1)
    }
}
