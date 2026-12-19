//! Formatação dentro do texto: as ações de teclado e como cada marca é
//! desenhada no campo de texto.

use gpui_kit::{
    FontStyle, FontWeight, HighlightStyle, StrikethroughStyle, UnderlineStyle, actions,
    component::input::TextDecoration, px,
};
use nebula_model::{Marks, Span};
use nebula_theme::{color, palette::*};

actions!(
    editor,
    [
        /// ⌘B / Ctrl+B.
        ToggleBold,
        /// ⌘I / Ctrl+I.
        ToggleItalic,
        /// ⌘E / Ctrl+E: código inline.
        ToggleCode,
        /// ⌘⇧X / Ctrl+Shift+X.
        ToggleStrike,
        /// ⌘K / Ctrl+K com texto selecionado; sem seleção, abre a command palette.
        EditLink
    ]
);

/// As decorações do campo para os trechos formatados de um bloco.
pub(crate) fn decorations(spans: &[Span]) -> Vec<TextDecoration> {
    spans
        .iter()
        .map(|span| TextDecoration::new(span.range.clone(), style(&span.marks)))
        .collect()
}

fn style(marks: &Marks) -> HighlightStyle {
    let link = marks.link.is_some();
    // Links para outras páginas em violeta; para fora, em azul.
    let link_color = match &marks.link {
        Some(url) if url.starts_with(nebula_model::PAGE_LINK_PREFIX) => ACCENT_VIOLET_SOFT,
        _ => ACCENT_BLUE_SOFT,
    };
    HighlightStyle {
        font_weight: marks.bold.then_some(FontWeight::BOLD),
        font_style: marks.italic.then_some(FontStyle::Italic),
        color: if link {
            Some(color(link_color))
        } else if marks.code {
            Some(color(ACCENT_VIOLET_SOFT))
        } else {
            None
        },
        background_color: marks.code.then(|| color(BG_HOVER)),
        underline: link.then(|| UnderlineStyle {
            thickness: px(1.),
            color: Some(color(link_color).opacity(0.55)),
            wavy: false,
        }),
        strikethrough: marks.strike.then(|| StrikethroughStyle {
            thickness: px(1.),
            color: None,
        }),
        fade_out: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_mark_has_a_visible_style() {
        let marks = |f: fn(&mut Marks)| {
            let mut marks = Marks::default();
            f(&mut marks);
            style(&marks)
        };
        assert_eq!(marks(|m| m.bold = true).font_weight, Some(FontWeight::BOLD));
        assert_eq!(
            marks(|m| m.italic = true).font_style,
            Some(FontStyle::Italic)
        );
        assert!(marks(|m| m.code = true).background_color.is_some());
        assert!(marks(|m| m.strike = true).strikethrough.is_some());
        let link = marks(|m| m.link = Some("https://x".into()));
        assert!(link.underline.is_some() && link.color.is_some());
        assert_eq!(style(&Marks::default()), HighlightStyle::default());
    }
}
