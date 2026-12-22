//! Baixar, conferir e trocar o app instalado.

use std::{
    fs,
    io::{Read, Write as _},
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicU32, Ordering},
};

use anyhow::{Context as _, Result, bail};
use sha2::{Digest as _, Sha256};

use crate::release::{Installer, Release, Version, client};

/// Como esta cópia do app foi instalada.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Installation {
    /// Um `.app` no macOS.
    MacApp(PathBuf),
    /// Um AppImage no Linux.
    AppImage(PathBuf),
    /// Só dá para baixar à mão: `.deb`, build de desenvolvimento ou app
    /// aberto direto do `.dmg`.
    Manual,
}

impl Installation {
    pub fn detect() -> Self {
        let Ok(exe) = std::env::current_exe() else {
            return Self::Manual;
        };
        if cfg!(debug_assertions) {
            Self::Manual
        } else if cfg!(target_os = "macos") {
            mac_app(&exe).map_or(Self::Manual, Self::MacApp)
        } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
            let var = |name| std::env::var_os(name).map(PathBuf::from);
            app_image(&exe, var("APPIMAGE"), var("APPDIR")).map_or(Self::Manual, Self::AppImage)
        } else {
            Self::Manual
        }
    }

    /// O app instalado, para reabrir depois da troca.
    pub fn path(&self) -> Option<&Path> {
        match self {
            Self::MacApp(path) | Self::AppImage(path) => Some(path),
            Self::Manual => None,
        }
    }

    fn installer(&self, release: &Release) -> Option<Installer> {
        match self {
            Self::MacApp(_) => release.installer(".dmg"),
            Self::AppImage(_) => release.installer(".AppImage"),
            Self::Manual => None,
        }
    }

    /// O release já tem o instalador desta plataforma (a CI anexa um de cada
    /// vez, minutos depois de criar o release).
    pub fn can_install(&self, release: &Release) -> bool {
        self.installer(release).is_some()
    }
}

/// `X.app` a partir de `X.app/Contents/MacOS/nebula`, se dá para trocar ali:
/// não num `.dmg` montado nem na cópia temporária do Gatekeeper.
fn mac_app(exe: &Path) -> Option<PathBuf> {
    let app = exe.ancestors().nth(3)?;
    let temporary = app.starts_with("/Volumes")
        || app
            .components()
            .any(|part| part.as_os_str() == "AppTranslocation");
    (app.extension()? == "app" && exe.parent()?.ends_with("Contents/MacOS") && !temporary)
        .then(|| app.to_path_buf())
}

/// As variáveis podem ser de outro AppImage que abriu o Nebula: só valem se o
/// executável está dentro de `APPDIR`.
fn app_image(exe: &Path, image: Option<PathBuf>, mount: Option<PathBuf>) -> Option<PathBuf> {
    let (image, mount) = (image?, mount?);
    (image.is_absolute() && exe.starts_with(mount)).then_some(image)
}

/// A versão nova, conferida e ao lado da atual.
#[derive(Debug)]
pub struct Prepared {
    pub version: Version,
    staged: PathBuf,
    installed: PathBuf,
}

impl Prepared {
    /// Põe a versão nova no lugar da atual. O app em execução continua com os
    /// arquivos antigos até fechar.
    pub fn apply(self) -> Result<PathBuf> {
        swap(&self.staged, &self.installed)?;
        Ok(self.installed)
    }
}

/// `.nome.sufixo`, ao lado de `installed` (no mesmo disco, para renomear).
fn sibling(installed: &Path, suffix: &str) -> Result<PathBuf> {
    let name = installed.file_name().context("caminho do app sem nome")?;
    Ok(installed.with_file_name(format!(".{}.{suffix}", name.to_string_lossy())))
}

fn remove(path: &Path) -> Result<()> {
    let removed = match fs::symlink_metadata(path) {
        Err(_) => return Ok(()),
        Ok(meta) if meta.is_dir() => fs::remove_dir_all(path),
        Ok(_) => fs::remove_file(path),
    };
    removed.with_context(|| format!("apagando {}", path.display()))
}

/// Troca `installed` por `staged`; se não der, a versão atual volta.
fn swap(staged: &Path, installed: &Path) -> Result<()> {
    if !staged.exists() {
        bail!("a versão baixada sumiu; procure atualizações de novo");
    }
    let old = sibling(installed, "old")?;
    remove(&old)?;
    fs::rename(installed, &old).with_context(|| format!("movendo {}", installed.display()))?;
    if let Err(error) = fs::rename(staged, installed) {
        fs::rename(&old, installed).context("devolvendo a versão atual ao lugar")?;
        return Err(error).context("instalando a versão nova");
    }
    // Se sobrar, a próxima atualização apaga.
    remove(&old).ok();
    Ok(())
}

/// Baixa e confere o release, e o deixa pronto para [`Prepared::apply`].
/// Demora: chame fora da thread da interface.
pub fn prepare(release: &Release, installation: &Installation) -> Result<Prepared> {
    let installer = installation
        .installer(release)
        .context("este release não tem um instalador para esta instalação")?;
    let installed = installation
        .path()
        .context("esta instalação não se atualiza sozinha")?;
    let staged = sibling(installed, "update")?;
    let result = remove(&staged).and_then(|()| match installation {
        Installation::MacApp(app) => stage_mac_app(&installer, release.version, app, &staged),
        _ => stage_app_image(&installer, &staged),
    });
    if let Err(error) = result {
        remove(&staged).ok();
        return Err(error);
    }
    Ok(Prepared {
        version: release.version,
        staged,
        installed: installed.to_path_buf(),
    })
}

fn download(installer: &Installer, target: &Path) -> Result<()> {
    let response = client()?
        .get(&installer.url)
        .send()
        .context("baixando a atualização")?
        .error_for_status()
        .context("baixando a atualização")?;
    save_verified(response, installer, target)
}

/// Grava `source` em `target` se o tamanho e o SHA-256 baterem.
fn save_verified(source: impl Read, installer: &Installer, target: &Path) -> Result<()> {
    let mut file =
        fs::File::create(target).with_context(|| format!("gravando {}", target.display()))?;
    // Um byte a mais que o esperado basta para saber que está errado.
    let mut source = source.take(installer.size + 1);
    let mut hash = Sha256::new();
    let mut size = 0;
    let mut buffer = vec![0; 64 * 1024];
    loop {
        let read = source.read(&mut buffer).context("baixando a atualização")?;
        if read == 0 {
            break;
        }
        hash.update(&buffer[..read]);
        file.write_all(&buffer[..read])?;
        size += read as u64;
    }
    file.sync_all()?;
    let digest: String = hash
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    if size != installer.size || digest != installer.sha256 {
        bail!("o arquivo baixado não confere com o publicado");
    }
    Ok(())
}

fn stage_app_image(installer: &Installer, staged: &Path) -> Result<()> {
    download(installer, staged)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        fs::set_permissions(staged, fs::Permissions::from_mode(0o755))?;
    }
    Ok(())
}

/// Roda um comando do sistema e devolve a saída (padrão e de erro).
fn run(program: &str, args: &[&std::ffi::OsStr]) -> Result<String> {
    let output = Command::new(program)
        .args(args)
        .output()
        .with_context(|| format!("rodando {program}"))?;
    let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&output.stderr));
    if !output.status.success() {
        bail!("{program} falhou: {}", text.trim());
    }
    Ok(text)
}

/// Uma pasta temporária só nossa, apagada no fim (com o `.dmg` desmontado).
struct Workdir {
    path: PathBuf,
    mounted: bool,
}

impl Workdir {
    fn new() -> Result<Self> {
        // O relógio sozinho repete em chamadas seguidas.
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "nebula-update-{}-{nanos}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).with_context(|| format!("criando {}", path.display()))?;
        Ok(Self {
            path,
            mounted: false,
        })
    }

    fn mount_point(&self) -> PathBuf {
        self.path.join("volume")
    }
}

impl Drop for Workdir {
    fn drop(&mut self) {
        if self.mounted {
            let detached = run(
                "/usr/bin/hdiutil",
                &[
                    "detach".as_ref(),
                    "-force".as_ref(),
                    self.mount_point().as_os_str(),
                ],
            );
            if detached.is_err() {
                return;
            }
        }
        fs::remove_dir_all(&self.path).ok();
    }
}

fn stage_mac_app(installer: &Installer, version: Version, app: &Path, staged: &Path) -> Result<()> {
    let mut workdir = Workdir::new()?;
    let dmg = workdir.path.join("Nebula.dmg");
    download(installer, &dmg)?;
    let volume = workdir.mount_point();
    fs::create_dir(&volume)?;
    run(
        "/usr/bin/hdiutil",
        &[
            "attach".as_ref(),
            "-readonly".as_ref(),
            "-nobrowse".as_ref(),
            "-noautoopen".as_ref(),
            "-mountpoint".as_ref(),
            volume.as_os_str(),
            dmg.as_os_str(),
        ],
    )?;
    workdir.mounted = true;
    let source = volume.join("Nebula.app");
    run("/usr/bin/ditto", &[source.as_os_str(), staged.as_os_str()])?;
    verify_mac_app(staged, version, app)
}

fn plist_value(app: &Path, key: &str) -> Result<String> {
    let value = run(
        "/usr/libexec/PlistBuddy",
        &[
            "-c".as_ref(),
            format!("Print :{key}").as_ref(),
            app.join("Contents/Info.plist").as_os_str(),
        ],
    )?;
    Ok(value.trim().to_string())
}

/// O time que assinou o app; `None` numa assinatura ad hoc.
fn signing_team(app: &Path) -> Result<Option<String>> {
    let details = run("/usr/bin/codesign", &["-dv".as_ref(), app.as_os_str()])?;
    Ok(details
        .lines()
        .find_map(|line| line.strip_prefix("TeamIdentifier="))
        .filter(|team| *team != "not set")
        .map(str::to_string))
}

fn verify_mac_app(staged: &Path, version: Version, installed: &Path) -> Result<()> {
    run(
        "/usr/bin/codesign",
        &[
            "--verify".as_ref(),
            "--deep".as_ref(),
            "--strict".as_ref(),
            staged.as_os_str(),
        ],
    )?;
    for (key, expected) in [
        (
            "CFBundleIdentifier",
            plist_value(installed, "CFBundleIdentifier")?,
        ),
        ("CFBundleShortVersionString", version.to_string()),
    ] {
        let found = plist_value(staged, key)?;
        if found != expected {
            bail!("o app baixado tem {key} {found}, e não {expected}");
        }
    }
    if let Some(team) = signing_team(installed)?
        && signing_team(staged)? != Some(team)
    {
        bail!("o app baixado não foi assinado por quem assinou o atual");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder() -> Workdir {
        Workdir::new().unwrap()
    }

    #[test]
    fn finds_the_mac_app() {
        let exe = |app: &str| PathBuf::from(format!("{app}/Contents/MacOS/nebula"));
        assert_eq!(
            mac_app(&exe("/Applications/Nebula.app")),
            Some("/Applications/Nebula.app".into())
        );
        for app in [
            "/Volumes/Nebula/Nebula.app",
            "/private/var/folders/x/AppTranslocation/ID/d/Nebula.app",
            "/opt/nebula",
        ] {
            assert_eq!(mac_app(&exe(app)), None, "{app}");
        }
        assert_eq!(mac_app(Path::new("/src/target/release/nebula")), None);
    }

    #[test]
    fn app_image_variables_must_be_ours() {
        let image = Some(PathBuf::from("/home/a/Nebula.AppImage"));
        let mount = Some(PathBuf::from("/tmp/.mount_Neb"));
        let exe = Path::new("/tmp/.mount_Neb/usr/bin/nebula");
        assert_eq!(app_image(exe, image.clone(), mount.clone()), image);
        assert_eq!(
            app_image(Path::new("/usr/bin/nebula"), image.clone(), mount),
            None
        );
        assert_eq!(app_image(exe, image, None), None);
    }

    #[test]
    fn swaps_folders_and_files() {
        let dir = folder();
        let installed = dir.path.join("Nebula.app");
        let staged = sibling(&installed, "update").unwrap();
        for (path, text) in [(&installed, "velho"), (&staged, "novo")] {
            fs::create_dir(path).unwrap();
            fs::write(path.join("versao"), text).unwrap();
        }
        swap(&staged, &installed).unwrap();
        assert_eq!(
            fs::read_to_string(installed.join("versao")).unwrap(),
            "novo"
        );
        assert_eq!(fs::read_dir(&dir.path).unwrap().count(), 1, "sem sobras");

        assert!(swap(&staged, &installed).is_err(), "nada preparado");
        assert!(installed.exists(), "a versão atual fica");
    }

    #[test]
    fn corrupted_downloads_are_refused() {
        let dir = folder();
        let target = dir.path.join("a");
        let installer = |size, sha256: &str| Installer {
            url: String::new(),
            size,
            sha256: sha256.into(),
        };
        let hash = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert!(save_verified(&b"abc"[..], &installer(3, hash), &target).is_ok());
        assert_eq!(fs::read(&target).unwrap(), b"abc");
        assert!(save_verified(&b"abd"[..], &installer(3, hash), &target).is_err());
        assert!(save_verified(&b"abcd"[..], &installer(3, hash), &target).is_err());
        assert!(save_verified(&b"ab"[..], &installer(3, hash), &target).is_err());
    }

    /// Baixa o release de verdade e troca uma cópia do app:
    /// `NEBULA_TEST_APP=/tmp/x/Nebula.app cargo test -p nebula-update -- --ignored`
    #[test]
    #[ignore = "usa a rede e uma cópia do app"]
    fn updates_a_real_app() {
        let app = PathBuf::from(std::env::var_os("NEBULA_TEST_APP").expect("NEBULA_TEST_APP"));
        let release = crate::latest().unwrap();
        let installation = Installation::MacApp(app.clone());
        assert!(installation.can_install(&release));
        let prepared = prepare(&release, &installation).unwrap();
        assert_eq!(prepared.apply().unwrap(), app);
        verify_mac_app(&app, release.version, &app).unwrap();
        assert!(!sibling(&app, "update").unwrap().exists());
        assert!(!sibling(&app, "old").unwrap().exists());
    }
}
