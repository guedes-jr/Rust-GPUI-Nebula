//! Paleta do Nebula: a única fonte de verdade para cores.
//!
//! Tons de cinza neutro, levemente frios, com o gradiente violeta → azul usado só
//! como destaque. Os valores são `0xRRGGBB`, prontos para [`gpui_kit::rgb`].

// Superfícies (do fundo para a frente)
/// Fundo da janela e da área de conteúdo.
pub const BG_BASE: u32 = 0x0E0E11;
/// Sidebar, barra de título e painéis.
pub const BG_SURFACE: u32 = 0x16161B;
/// Menus, popovers, blocos de código.
pub const BG_ELEVATED: u32 = 0x1E1E25;
/// Hover sobre itens em superfícies elevadas.
pub const BG_HOVER: u32 = 0x24242D;

// Bordas
pub const BORDER_SUBTLE: u32 = 0x23232B;
pub const BORDER: u32 = 0x2A2A33;
pub const BORDER_STRONG: u32 = 0x3A3A46;

// Texto
pub const TEXT_PRIMARY: u32 = 0xE7E7EC;
pub const TEXT_SECONDARY: u32 = 0xB4B4BF;
pub const TEXT_MUTED: u32 = 0x8E8E9A;
pub const TEXT_FAINT: u32 = 0x5E5E6A;

// Destaque: o gradiente vai de VIOLET a BLUE passando por INDIGO.
pub const ACCENT_VIOLET: u32 = 0x8B5CF6;
pub const ACCENT_INDIGO: u32 = 0x6366F1;
pub const ACCENT_BLUE: u32 = 0x3B82F6;
/// Violeta claro, para texto e ícones em destaque sobre fundo escuro.
pub const ACCENT_VIOLET_SOFT: u32 = 0xA78BFA;
/// Azul claro, para links.
pub const ACCENT_BLUE_SOFT: u32 = 0x8FB4FF;

// Estados
pub const SUCCESS: u32 = 0x22C55E;
pub const WARNING: u32 = 0xF59E0B;
pub const DANGER: u32 = 0xEF4444;
pub const INFO: u32 = ACCENT_BLUE;

/// Ângulo padrão do gradiente de destaque, em graus.
pub const GRADIENT_ANGLE: f32 = 135.;

/// `#RRGGBB` para o formato de tema do gpui-component.
pub fn hex(color: u32) -> String {
    format!("#{color:06X}")
}

/// `#RRGGBBAA`, com `alpha` entre 0.0 e 1.0.
pub fn hex_alpha(color: u32, alpha: f32) -> String {
    let a = (alpha.clamp(0., 1.) * 255.).round() as u32;
    format!("#{color:06X}{a:02X}")
}

/// O gradiente de destaque no formato CSS que o tema entende.
pub fn css_gradient(from: u32, to: u32) -> String {
    format!(
        "linear-gradient({}deg, {}, {})",
        GRADIENT_ANGLE,
        hex(from),
        hex(to)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_hex() {
        assert_eq!(hex(ACCENT_VIOLET), "#8B5CF6");
        assert_eq!(hex(0x00000A), "#00000A");
        assert_eq!(hex_alpha(ACCENT_VIOLET, 0.3), "#8B5CF64D");
        assert_eq!(hex_alpha(0xFFFFFF, 2.0), "#FFFFFFFF");
    }

    #[test]
    fn formats_gradient() {
        assert_eq!(
            css_gradient(ACCENT_VIOLET, ACCENT_BLUE),
            "linear-gradient(135deg, #8B5CF6, #3B82F6)"
        );
    }
}
