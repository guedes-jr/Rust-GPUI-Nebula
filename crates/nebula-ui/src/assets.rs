//! Assets do app: os ícones padrão do gpui-kit mais os poucos ícones Lucide
//! extras que o Nebula usa, embutidos no binário (sem carregar o catálogo todo).

use std::borrow::Cow;

use gpui_kit::{AssetSource, Result, SharedString};
use nebula_covers::gallery::GALLERY;

pub use gpui_kit::assets::IconName as LucideIcon;

/// Ícones Lucide fora do conjunto padrão. Licença em `assets/icons/LICENSE-LUCIDE`.
const EXTRA: &[(&str, &[u8])] = &[
    (
        "icons/trash.svg",
        include_bytes!("../../../assets/icons/trash.svg"),
    ),
    (
        "icons/pencil.svg",
        include_bytes!("../../../assets/icons/pencil.svg"),
    ),
    (
        "icons/grip-vertical.svg",
        include_bytes!("../../../assets/icons/grip-vertical.svg"),
    ),
    (
        "icons/sparkles.svg",
        include_bytes!("../../../assets/icons/sparkles.svg"),
    ),
    (
        "icons/square-pen.svg",
        include_bytes!("../../../assets/icons/square-pen.svg"),
    ),
    (
        "icons/square.svg",
        include_bytes!("../../../assets/icons/square.svg"),
    ),
];

/// Fonte de assets do Nebula. Passe para `Application::with_assets`.
pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if let Some((_, bytes)) = EXTRA.iter().find(|(extra, _)| *extra == path) {
            return Ok(Some(Cow::Borrowed(bytes)));
        }
        if let Some(name) = path.strip_prefix("covers/thumbs/") {
            let photo = GALLERY
                .iter()
                .find(|photo| name.strip_suffix(".jpg") == Some(photo.slug));
            return Ok(photo.map(|photo| Cow::Borrowed(photo.thumb)));
        }
        gpui_kit::assets::Assets.load(path)
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut paths = gpui_kit::assets::Assets.list(path)?;
        paths.extend(
            EXTRA
                .iter()
                .filter(|(extra, _)| extra.starts_with(path))
                .map(|(extra, _)| SharedString::from(*extra)),
        );
        Ok(paths)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extra_icons_match_their_lucide_names() {
        for icon in [
            LucideIcon::Trash,
            LucideIcon::Pencil,
            LucideIcon::GripVertical,
            LucideIcon::Sparkles,
            LucideIcon::SquarePen,
            LucideIcon::Square,
        ] {
            let path = icon.path();
            let loaded = Assets.load(&path).unwrap();
            assert!(loaded.is_some_and(|svg| svg.starts_with(b"<svg")), "{path}");
        }
    }

    #[test]
    fn gallery_thumbnails_load() {
        for photo in GALLERY {
            let path = format!("covers/thumbs/{}.jpg", photo.slug);
            assert!(Assets.load(&path).unwrap().is_some(), "{path}");
        }
        assert!(Assets.load("covers/thumbs/nada.jpg").unwrap().is_none());
    }

    #[test]
    fn falls_back_to_the_default_icons() {
        assert!(Assets.load("icons/plus.svg").unwrap().is_some());
    }
}
