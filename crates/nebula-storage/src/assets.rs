//! Imagens e anexos: arquivos numa pasta `assets/` ao lado do workspace,
//! endereçados pelo hash blake3 do conteúdo. O mesmo arquivo colado duas vezes
//! é guardado uma vez só, e o nome não muda nunca (bom para sincronizar).
//!
//! Estrutura: `assets/ab/abcdef….png`, com as duas primeiras letras do hash
//! como subpasta para nenhuma pasta crescer demais.

use std::{
    fs,
    io::Cursor,
    path::{Path, PathBuf},
};

use anyhow::{Context as _, Result, bail};

/// Maior arquivo aceito, em bytes.
pub const MAX_ASSET_SIZE: u64 = 200 * 1024 * 1024;

/// Extensões mostradas como imagem.
const IMAGE_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "gif", "webp", "bmp", "svg"];

/// Um arquivo guardado.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asset {
    /// `hash.ext`: o nome do arquivo na biblioteca e o que o bloco guarda.
    pub id: String,
    /// Nome original, para mostrar.
    pub name: String,
    pub size: u64,
    /// Largura e altura, para imagens que deu para ler.
    pub dimensions: Option<(u32, u32)>,
}

impl Asset {
    pub fn is_image(&self) -> bool {
        is_image_name(&self.id)
    }
}

/// O arquivo tem extensão de imagem.
pub fn is_image_name(name: &str) -> bool {
    extension(name).is_some_and(|ext| IMAGE_EXTENSIONS.contains(&ext.as_str()))
}

/// Extensão em minúsculas, só com letras e números (até 10).
fn extension(name: &str) -> Option<String> {
    let ext = Path::new(name).extension()?.to_str()?.to_lowercase();
    (!ext.is_empty() && ext.len() <= 10 && ext.chars().all(|c| c.is_ascii_alphanumeric()))
        .then_some(ext)
}

/// A pasta de assets de um workspace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AssetLibrary {
    dir: PathBuf,
}

impl AssetLibrary {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    /// A pasta `assets/` ao lado do arquivo do workspace.
    pub fn for_workspace(workspace: &Path) -> Self {
        let parent = workspace.parent().unwrap_or(Path::new("."));
        Self::new(parent.join("assets"))
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Onde fica o asset `id`. Ids que não vieram da biblioteca (com `/` ou
    /// `..`) não saem da pasta.
    pub fn path(&self, id: &str) -> PathBuf {
        let valid = id.len() > 2
            && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '.')
            && !id.contains("..");
        if !valid {
            return self.dir.join("invalid");
        }
        self.dir.join(&id[..2]).join(id)
    }

    /// Guarda `bytes` (se ainda não estiver guardado) e devolve o asset.
    pub fn import_bytes(&self, bytes: &[u8], name: &str) -> Result<Asset> {
        if bytes.len() as u64 > MAX_ASSET_SIZE {
            bail!("arquivo grande demais ({} MB)", bytes.len() / 1024 / 1024);
        }
        let hash = blake3::hash(bytes).to_hex();
        let ext = extension(name).or_else(|| guess_image_extension(bytes));
        let id = match &ext {
            Some(ext) => format!("{hash}.{ext}"),
            None => hash.to_string(),
        };
        let path = self.path(&id);
        if !path.exists() {
            let folder = path.parent().expect("o asset fica numa subpasta");
            fs::create_dir_all(folder).with_context(|| format!("criando {}", folder.display()))?;
            // Escreve num temporário e renomeia: nunca fica um asset pela metade.
            let partial = folder.join(format!(".{id}.part"));
            fs::write(&partial, bytes)
                .with_context(|| format!("gravando {}", partial.display()))?;
            fs::rename(&partial, &path).with_context(|| format!("gravando {}", path.display()))?;
        }
        let dimensions = is_image_name(&id)
            .then(|| image_dimensions(bytes))
            .flatten();
        Ok(Asset {
            id,
            name: if name.trim().is_empty() {
                "arquivo".into()
            } else {
                name.to_string()
            },
            size: bytes.len() as u64,
            dimensions,
        })
    }

    /// Os ids de todos os arquivos guardados.
    pub fn list(&self) -> Vec<String> {
        let Ok(folders) = fs::read_dir(&self.dir) else {
            return Vec::new();
        };
        let mut ids = Vec::new();
        for folder in folders.flatten().filter(|entry| entry.path().is_dir()) {
            let Ok(files) = fs::read_dir(folder.path()) else {
                continue;
            };
            for file in files.flatten() {
                let name = file.file_name().to_string_lossy().into_owned();
                if !name.starts_with('.') && file.path().is_file() {
                    ids.push(name);
                }
            }
        }
        ids.sort();
        ids
    }

    /// Apaga os arquivos que não estão em `keep`. Devolve quantos e quantos bytes.
    pub fn remove_unused(&self, keep: &std::collections::HashSet<String>) -> Result<(usize, u64)> {
        let mut removed = (0, 0);
        for id in self.list() {
            if keep.contains(&id) {
                continue;
            }
            let path = self.path(&id);
            let size = fs::metadata(&path).map(|meta| meta.len()).unwrap_or(0);
            fs::remove_file(&path).with_context(|| format!("apagando {}", path.display()))?;
            removed.0 += 1;
            removed.1 += size;
        }
        Ok(removed)
    }

    /// Guarda uma cópia do arquivo em `path`.
    pub fn import_file(&self, path: &Path) -> Result<Asset> {
        let size = fs::metadata(path)
            .with_context(|| format!("lendo {}", path.display()))?
            .len();
        if size > MAX_ASSET_SIZE {
            bail!("arquivo grande demais ({} MB)", size / 1024 / 1024);
        }
        let bytes = fs::read(path).with_context(|| format!("lendo {}", path.display()))?;
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("arquivo");
        self.import_bytes(&bytes, name)
    }
}

fn guess_image_extension(bytes: &[u8]) -> Option<String> {
    let format = image::guess_format(bytes).ok()?;
    format.extensions_str().first().map(|ext| ext.to_string())
}

fn image_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?
        .into_dimensions()
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn library() -> (AssetLibrary, PathBuf) {
        let dir =
            std::env::temp_dir().join(format!("nebula-assets-{}", nebula_model::PageId::new()));
        (AssetLibrary::new(&dir), dir)
    }

    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = Vec::new();
        image::RgbaImage::new(width, height)
            .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
            .unwrap();
        bytes
    }

    #[test]
    fn same_content_is_stored_once() {
        let (library, dir) = library();
        let first = library.import_bytes(b"conteudo", "notas.txt").unwrap();
        let again = library.import_bytes(b"conteudo", "outro-nome.txt").unwrap();
        assert_eq!(first.id, again.id);
        assert!(first.id.ends_with(".txt"));
        assert_eq!(fs::read(library.path(&first.id)).unwrap(), b"conteudo");
        assert_eq!(again.name, "outro-nome.txt");
        let files = fs::read_dir(library.path(&first.id).parent().unwrap())
            .unwrap()
            .count();
        assert_eq!(files, 1, "sem temporários sobrando");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn images_get_their_dimensions_and_extension() {
        let (library, dir) = library();
        let pasted = library.import_bytes(&png(40, 20), "").unwrap();
        assert!(pasted.id.ends_with(".png"), "extensão vem do conteúdo");
        assert!(pasted.is_image());
        assert_eq!(pasted.dimensions, Some((40, 20)));
        assert_eq!(pasted.name, "arquivo");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn import_file_copies_it() {
        let (library, dir) = library();
        fs::create_dir_all(&dir).unwrap();
        let source = dir.join("relatório.pdf");
        fs::write(&source, b"%PDF-1.7").unwrap();
        let asset = library.import_file(&source).unwrap();
        assert_eq!((asset.name.as_str(), asset.size), ("relatório.pdf", 8));
        assert!(!asset.is_image());
        assert!(library.path(&asset.id).exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn paths_stay_inside_the_library() {
        let library = AssetLibrary::new("/tmp/lib");
        assert_eq!(
            library.path("../../etc/passwd"),
            PathBuf::from("/tmp/lib/invalid")
        );
        assert_eq!(library.path("ab/cd"), PathBuf::from("/tmp/lib/invalid"));
        assert_eq!(
            library.path("abc.png"),
            PathBuf::from("/tmp/lib/ab/abc.png")
        );
        assert_eq!(
            AssetLibrary::for_workspace(Path::new("/x/workspace.nebula")).dir(),
            Path::new("/x/assets")
        );
    }

    #[test]
    fn unused_files_are_removed() {
        let (library, dir) = library();
        let kept = library.import_bytes(b"usado", "a.txt").unwrap();
        let old = library.import_bytes(b"velho velho", "b.txt").unwrap();
        assert_eq!(library.list().len(), 2);
        let keep = std::collections::HashSet::from([kept.id.clone()]);
        assert_eq!(library.remove_unused(&keep).unwrap(), (1, 11));
        assert_eq!(library.list(), [kept.id]);
        assert!(!library.path(&old.id).exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn image_names() {
        assert!(is_image_name("print.PNG"));
        assert!(is_image_name("a.jpeg"));
        assert!(!is_image_name("doc.pdf"));
        assert!(!is_image_name("sem-extensao"));
    }
}
