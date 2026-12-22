//! As fotos que vêm embutidas no app. Todas são da NASA; as origens estão em
//! `assets/covers/CREDITS.md`.

/// Uma foto da galeria.
pub struct Photo {
    /// Nome do arquivo, sem extensão.
    pub slug: &'static str,
    pub title: &'static str,
    pub credit: &'static str,
    /// JPEG no tamanho da capa.
    pub image: &'static [u8],
    /// JPEG pequeno, para a grade.
    pub thumb: &'static [u8],
}

macro_rules! photo {
    ($slug:literal, $title:literal, $credit:literal) => {
        Photo {
            slug: $slug,
            title: $title,
            credit: $credit,
            image: include_bytes!(concat!("../../../assets/covers/", $slug, ".jpg")),
            thumb: include_bytes!(concat!("../../../assets/covers/thumbs/", $slug, ".jpg")),
        }
    };
}

pub const GALLERY: &[Photo] = &[
    photo!(
        "penhascos-cosmicos",
        "Penhascos Cósmicos",
        "NASA, ESA, CSA, STScI"
    ),
    photo!("nebulosa-da-aguia", "Nebulosa da Águia", "NASA/JPL-Caltech"),
    photo!("andromeda", "Andrômeda", "NASA/JPL/Caltech"),
    photo!("aurora", "Aurora", "NASA/JSC"),
    photo!("nascer-do-sol", "Nascer do sol", "NASA/JSC"),
    photo!("luzes-da-cidade", "Luzes da cidade", "NASA/JSC"),
    photo!("los-angeles", "Cidade à noite", "NASA/JSC"),
    photo!("mar-de-barents", "Mar de Barents", "NASA/GSFC"),
    photo!("himalaia", "Himalaia", "NASA/JSC"),
    photo!("geleiras", "Geleiras", "NASA/JSC"),
    photo!("dunas", "Dunas", "NASA/JSC"),
    photo!("deserto", "Deserto", "NASA/JSC"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn photos_are_unique_jpegs() {
        let mut slugs: Vec<_> = GALLERY.iter().map(|photo| photo.slug).collect();
        slugs.sort_unstable();
        slugs.dedup();
        assert_eq!(slugs.len(), GALLERY.len());
        for photo in GALLERY {
            for bytes in [photo.image, photo.thumb] {
                assert!(bytes.starts_with(&[0xFF, 0xD8, 0xFF]), "{}", photo.slug);
            }
            assert!(photo.thumb.len() < photo.image.len());
        }
    }
}
