//! Tema do Nebula.
//!
//! - [`palette`]: as cores, em constantes.
//! - [`theme_config`]: o tema do gpui-component gerado a partir da paleta, com o
//!   gradiente violeta → azul nos botões primários.
//! - [`init`]: carrega as fontes embutidas e aplica o tema. Chame depois de
//!   `gpui_kit::init`.
//! - Helpers ([`accent_gradient`], [`color`]) para views próprias.

pub mod palette;

use std::{borrow::Cow, rc::Rc};

use anyhow::{Context as _, Result};
use gpui_kit::{
    App, Background, Hsla,
    component::{Theme, ThemeConfig},
    linear_color_stop, linear_gradient, rgb,
};
use palette::*;

/// Família usada na interface e no texto dos documentos.
pub const UI_FONT: &str = "Inter";
/// Família usada em código.
pub const MONO_FONT: &str = "JetBrains Mono";
/// Tamanho base do texto, em px.
pub const FONT_SIZE: f32 = 15.;
/// Tamanho base do código, em px.
pub const MONO_FONT_SIZE: f32 = 13.;

const FONTS: &[&[u8]] = &[
    include_bytes!("../../../assets/fonts/inter/Inter-Regular.ttf"),
    include_bytes!("../../../assets/fonts/inter/Inter-Italic.ttf"),
    include_bytes!("../../../assets/fonts/inter/Inter-Medium.ttf"),
    include_bytes!("../../../assets/fonts/inter/Inter-SemiBold.ttf"),
    include_bytes!("../../../assets/fonts/inter/Inter-Bold.ttf"),
    include_bytes!("../../../assets/fonts/jetbrains-mono/JetBrainsMono-Regular.ttf"),
    include_bytes!("../../../assets/fonts/jetbrains-mono/JetBrainsMono-Italic.ttf"),
    include_bytes!("../../../assets/fonts/jetbrains-mono/JetBrainsMono-Bold.ttf"),
];

/// Carrega as fontes embutidas e aplica o tema escuro do Nebula.
pub fn init(cx: &mut App) -> Result<()> {
    cx.text_system()
        .add_fonts(FONTS.iter().map(|bytes| Cow::Borrowed(*bytes)).collect())
        .context("carregando as fontes embutidas")?;

    let config = Rc::new(theme_config()?);
    Theme::update(cx, |theme| theme.apply_config(&config));
    Ok(())
}

/// Cor da paleta como [`Hsla`].
pub fn color(value: u32) -> Hsla {
    rgb(value).into()
}

/// O gradiente de destaque (violeta → azul) para fundos.
pub fn accent_gradient() -> Background {
    linear_gradient(
        GRADIENT_ANGLE,
        linear_color_stop(color(ACCENT_VIOLET), 0.),
        linear_color_stop(color(ACCENT_BLUE), 1.),
    )
}

/// O gradiente de destaque com transparência, para realces sutis.
pub fn accent_gradient_alpha(alpha: f32) -> Background {
    linear_gradient(
        GRADIENT_ANGLE,
        linear_color_stop(color(ACCENT_VIOLET).opacity(alpha), 0.),
        linear_color_stop(color(ACCENT_BLUE).opacity(alpha), 1.),
    )
}

/// O tema "Nebula Dark" no formato do gpui-component.
pub fn theme_config() -> Result<ThemeConfig> {
    serde_json::from_value(theme_json()).context("tema Nebula Dark inválido")
}

fn theme_json() -> serde_json::Value {
    let gradient = css_gradient(ACCENT_VIOLET, ACCENT_BLUE);
    let gradient_hover = css_gradient(ACCENT_VIOLET_SOFT, 0x60A5FA);
    let gradient_active = css_gradient(0x7C3AED, 0x2563EB);

    let colors: Vec<(&str, String)> = vec![
        ("background", hex(BG_BASE)),
        ("foreground", hex(TEXT_PRIMARY)),
        ("border", hex(BORDER)),
        ("window.border", hex(BORDER)),
        ("overlay", hex_alpha(0x000000, 0.6)),
        ("accent.background", hex(BG_HOVER)),
        ("accent.foreground", hex(TEXT_PRIMARY)),
        ("muted.background", hex(BG_ELEVATED)),
        ("muted.foreground", hex(TEXT_MUTED)),
        ("primary.background", gradient.clone()),
        ("primary.hover.background", gradient_hover.clone()),
        ("primary.active.background", gradient_active.clone()),
        ("primary.foreground", "#FFFFFF".to_string()),
        ("secondary.background", hex(BG_ELEVATED)),
        ("secondary.hover.background", hex(BG_HOVER)),
        ("secondary.active.background", hex(BORDER)),
        ("secondary.foreground", hex(TEXT_PRIMARY)),
        ("button.background", hex(BG_ELEVATED)),
        ("button.hover.background", hex(BG_HOVER)),
        ("button.active.background", hex(BORDER)),
        ("button.foreground", hex(TEXT_PRIMARY)),
        ("button.primary.background", gradient.clone()),
        ("button.primary.hover.background", gradient_hover.clone()),
        ("button.primary.active.background", gradient_active.clone()),
        ("button.primary.foreground", "#FFFFFF".to_string()),
        ("popover.background", hex(BG_ELEVATED)),
        ("popover.foreground", hex(TEXT_PRIMARY)),
        ("input.border", hex(BORDER)),
        ("ring", hex(ACCENT_VIOLET)),
        ("caret", hex(ACCENT_VIOLET_SOFT)),
        ("selection.background", hex_alpha(ACCENT_VIOLET, 0.3)),
        ("link", hex(ACCENT_BLUE_SOFT)),
        ("link.hover", "#B3CCFF".to_string()),
        ("link.active", hex(ACCENT_BLUE)),
        ("list.background", hex(BG_BASE)),
        ("list.hover.background", hex(BG_HOVER)),
        ("list.active.background", hex_alpha(ACCENT_VIOLET, 0.14)),
        ("list.active.border", hex(ACCENT_VIOLET)),
        ("list.even.background", hex(BG_SURFACE)),
        ("list.head.background", hex(BG_SURFACE)),
        ("list.highlight.foreground", hex(ACCENT_VIOLET_SOFT)),
        ("sidebar.background", hex(BG_SURFACE)),
        ("sidebar.foreground", hex(TEXT_SECONDARY)),
        ("sidebar.border", hex(BORDER_SUBTLE)),
        ("sidebar.accent.background", hex(BG_ELEVATED)),
        ("sidebar.accent.foreground", hex(TEXT_PRIMARY)),
        ("sidebar.primary.background", hex(ACCENT_VIOLET)),
        ("sidebar.primary.foreground", "#FFFFFF".to_string()),
        ("title_bar.background", hex(BG_SURFACE)),
        ("title_bar.border", hex(BORDER_SUBTLE)),
        ("status_bar.background", hex(BG_SURFACE)),
        ("status_bar.border", hex(BORDER_SUBTLE)),
        ("tab_bar.background", hex(BG_SURFACE)),
        ("tab.background", hex(BG_SURFACE)),
        ("tab.foreground", hex(TEXT_MUTED)),
        ("tab.active.background", hex(BG_BASE)),
        ("tab.active.foreground", hex(TEXT_PRIMARY)),
        ("scrollbar.background", hex_alpha(0x000000, 0.0)),
        ("scrollbar.thumb.background", hex(0x2E2E38)),
        ("scrollbar.thumb.hover.background", hex(BORDER_STRONG)),
        ("switch.background", hex(BORDER_STRONG)),
        ("slider.background", hex(ACCENT_VIOLET)),
        ("slider.thumb.background", "#FFFFFF".to_string()),
        ("progress.bar.background", hex(ACCENT_VIOLET)),
        ("skeleton.background", hex(BG_ELEVATED)),
        ("drag.border", hex(ACCENT_VIOLET)),
        ("drop_target.background", hex_alpha(ACCENT_VIOLET, 0.12)),
        ("info.background", hex(INFO)),
        ("info.foreground", "#FFFFFF".to_string()),
        ("success.background", hex(SUCCESS)),
        ("success.foreground", "#FFFFFF".to_string()),
        ("warning.background", hex(WARNING)),
        ("warning.foreground", "#111111".to_string()),
        ("danger.background", hex(DANGER)),
        ("danger.foreground", "#FFFFFF".to_string()),
        ("chart.1", hex(ACCENT_VIOLET)),
        ("chart.2", hex(ACCENT_BLUE)),
        ("chart.3", hex(ACCENT_INDIGO)),
        ("chart.4", "#22D3EE".to_string()),
        ("chart.5", "#F472B6".to_string()),
    ];
    let colors: serde_json::Map<String, serde_json::Value> = colors
        .into_iter()
        .map(|(key, value)| (key.to_string(), value.into()))
        .collect();

    serde_json::json!({
        "name": "Nebula Dark",
        "mode": "dark",
        "is_default": true,
        "font.family": UI_FONT,
        "font.size": FONT_SIZE,
        "mono_font.family": MONO_FONT,
        "mono_font.size": MONO_FONT_SIZE,
        "radius": 6,
        "radius.lg": 10,
        "shadow": true,
        "colors": colors,
        "highlight": highlight_json(),
    })
}

/// Cores de sintaxe dos blocos de código, da mesma paleta: palavras-chave em
/// violeta, strings em azul, funções em lavanda e comentários apagados.
fn highlight_json() -> serde_json::Value {
    const KEYWORD: u32 = ACCENT_VIOLET_SOFT;
    const STRING: u32 = 0x7DD3FC;
    const FUNCTION: u32 = 0xC4B5FD;
    const TYPE: u32 = 0xF0ABFC;
    const NUMBER: u32 = 0xFBBF77;
    const PROPERTY: u32 = 0xCBD5E1;
    const TAG: u32 = ACCENT_BLUE_SOFT;
    let color = |value: u32| serde_json::json!({ "color": hex(value) });
    serde_json::json!({
        "editor.foreground": hex(TEXT_PRIMARY),
        "editor.background": hex(BG_SURFACE),
        "editor.active_line.background": hex_alpha(0xFFFFFF, 0.03),
        "editor.line_number": hex(TEXT_FAINT),
        "editor.active_line_number": hex(TEXT_MUTED),
        "syntax": {
            "keyword": color(KEYWORD),
            "string": color(STRING),
            "string.escape": color(0x67E8F9),
            "string.regex": color(0x67E8F9),
            "string.special": color(STRING),
            "string.special.symbol": color(STRING),
            "function": color(FUNCTION),
            "function.method": color(FUNCTION),
            "constructor": color(TYPE),
            "type": color(TYPE),
            "type.builtin": color(TYPE),
            "number": color(NUMBER),
            "boolean": color(NUMBER),
            "constant": color(NUMBER),
            "comment": { "color": hex(TEXT_FAINT), "font_style": "italic" },
            "comment.doc": { "color": hex(TEXT_MUTED), "font_style": "italic" },
            "property": color(PROPERTY),
            "variable.special": color(KEYWORD),
            "attribute": color(TAG),
            "tag": color(TAG),
            "operator": color(TEXT_SECONDARY),
            "punctuation": color(TEXT_MUTED),
            "punctuation.bracket": color(TEXT_MUTED),
            "punctuation.delimiter": color(TEXT_MUTED),
            "title": { "color": hex(KEYWORD), "font_weight": 600 },
            "emphasis": { "font_style": "italic" },
            "emphasis.strong": { "font_weight": 700 },
            "text.literal": color(STRING),
            "link_uri": color(TAG),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn theme_config_parses() {
        let config = theme_config().expect("o tema deve ser válido");
        assert_eq!(config.name.as_ref(), "Nebula Dark");
        assert!(config.mode.is_dark());
        assert_eq!(config.font_family.as_deref(), Some(UI_FONT));
        assert_eq!(config.mono_font_family.as_deref(), Some(MONO_FONT));
    }

    #[test]
    fn primary_uses_the_accent_gradient() {
        let json = theme_json();
        let primary = json["colors"]["primary.background"].as_str().unwrap();
        assert!(primary.starts_with("linear-gradient("));
        assert!(primary.contains("#8B5CF6") && primary.contains("#3B82F6"));
    }

    #[test]
    fn syntax_colors_come_from_the_palette() {
        let config = theme_config().expect("o tema deve ser válido");
        assert!(config.highlight.is_some(), "o tema traz cores de sintaxe");
        let json = theme_json();
        assert_eq!(
            json["highlight"]["syntax"]["keyword"]["color"],
            hex(ACCENT_VIOLET_SOFT)
        );
    }

    #[test]
    fn embedded_fonts_are_present() {
        assert_eq!(FONTS.len(), 8);
        assert!(FONTS.iter().all(|font| font.len() > 10_000));
    }
}
