//! Backups locais: cópias do arquivo do workspace numa pasta `backups/` ao
//! lado dele, guardando só as mais recentes.
//!
//! A cópia é feita com `VACUUM INTO` numa conexão própria, só de leitura: o
//! SQLite (em WAL) entrega um retrato consistente mesmo com o app gravando ao
//! mesmo tempo, e o arquivo sai compactado. Ela é gravada com um nome
//! temporário, conferida (`quick_check`) e só então renomeada, então um
//! backup pela metade nunca aparece na lista.

use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

use anyhow::{Context as _, Result, bail};
use rusqlite::{Connection, OpenFlags};

/// Prefixo e extensão dos arquivos de backup.
const PREFIX: &str = "workspace-";
const EXTENSION: &str = ".nebula";

/// Um arquivo de backup.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BackupFile {
    pub path: PathBuf,
    /// Quando foi feito (ms desde a época Unix, UTC), lido do nome.
    pub created_at: i64,
    pub size: u64,
}

impl BackupFile {
    pub fn name(&self) -> &str {
        self.path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default()
    }
}

/// A pasta de backups do workspace em `workspace`: `backups/` ao lado dele.
pub fn backup_dir(workspace: &Path) -> PathBuf {
    workspace.parent().unwrap_or(Path::new(".")).join("backups")
}

/// Faz um backup de `workspace` em `dir`, com o horário `now` (ms) no nome, e
/// apaga os mais antigos, deixando só `keep`.
pub fn create_backup(workspace: &Path, dir: &Path, now: i64, keep: usize) -> Result<BackupFile> {
    fs::create_dir_all(dir).with_context(|| format!("criando {}", dir.display()))?;
    // O nome guarda segundos: o horário do backup é o do nome.
    let now = now - now.rem_euclid(1000);
    let name = file_name(now);
    let path = dir.join(&name);
    let partial = dir.join(format!(".{name}.part"));
    // Sobra de uma tentativa que parou no meio: o VACUUM INTO não sobrescreve.
    fs::remove_file(&partial).ok();

    let source = Connection::open_with_flags(
        workspace,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .with_context(|| format!("abrindo {}", workspace.display()))?;
    source.busy_timeout(Duration::from_secs(10))?;
    let target = partial.to_str().context("caminho do backup não é UTF-8")?;
    source
        .execute("VACUUM INTO ?1", [target])
        .context("copiando o workspace")?;
    drop(source);

    let check = check_integrity(&partial);
    if let Err(error) = check {
        fs::remove_file(&partial).ok();
        return Err(error);
    }
    fs::rename(&partial, &path).with_context(|| format!("gravando {}", path.display()))?;
    prune(dir, keep)?;
    let size = fs::metadata(&path).map(|meta| meta.len()).unwrap_or(0);
    Ok(BackupFile {
        path,
        created_at: now,
        size,
    })
}

/// Começo do nome das cópias feitas antes de restaurar. Não contam no limite
/// de backups: só a pessoa apaga.
const SAFETY_PREFIX: &str = "antes-de-restaurar-";

/// As cópias guardadas antes de restaurar, da mais recente para a mais antiga.
pub fn list_safety_copies(dir: &Path) -> Vec<BackupFile> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut copies: Vec<BackupFile> = entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let created_at = parse_file_name(name.strip_prefix(SAFETY_PREFIX)?)?;
            Some(BackupFile {
                path: entry.path(),
                created_at,
                size: entry.metadata().ok()?.len(),
            })
        })
        .collect();
    copies.sort_by_key(|copy| std::cmp::Reverse(copy.created_at));
    copies
}

/// Os arquivos que formam um banco em WAL: o próprio, `-wal` e `-shm`.
fn sidecar(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

/// Tira o workspace atual do lugar, guardando-o em `dir`. Vale também para um
/// arquivo corrompido, que o SQLite não consegue copiar: aí vão os arquivos
/// como estão. Ninguém pode estar com o workspace aberto.
pub fn set_aside(workspace: &Path, dir: &Path, now: i64) -> Result<Option<BackupFile>> {
    if !workspace.exists() {
        return Ok(None);
    }
    fs::create_dir_all(dir).with_context(|| format!("criando {}", dir.display()))?;
    let mut now = now - now.rem_euclid(1000);
    let target = loop {
        let target = dir.join(format!("{SAFETY_PREFIX}{}", file_name(now)));
        if !target.exists() {
            break target;
        }
        now += 1000;
    };
    // O -wal pode ter gravações que ainda não estão no arquivo principal:
    // vai junto, com o nome que o SQLite espera.
    for suffix in ["-wal", "-shm"] {
        let from = sidecar(workspace, suffix);
        if from.exists() {
            fs::copy(&from, sidecar(&target, suffix))
                .with_context(|| format!("copiando {}", from.display()))?;
        }
    }
    fs::copy(workspace, &target).with_context(|| format!("copiando {}", workspace.display()))?;
    for suffix in ["", "-wal", "-shm"] {
        let path = sidecar(workspace, suffix);
        if path.exists() {
            fs::remove_file(&path).with_context(|| format!("removendo {}", path.display()))?;
        }
    }
    let size = fs::metadata(&target).map(|meta| meta.len()).unwrap_or(0);
    Ok(Some(BackupFile {
        path: target,
        created_at: now,
        size,
    }))
}

/// Troca o workspace pelo backup em `backup`. O atual fica guardado em `dir`
/// (veja [`set_aside`]). Ninguém pode estar com o workspace aberto.
pub fn restore_backup(workspace: &Path, backup: &Path, dir: &Path, now: i64) -> Result<()> {
    let partial = sidecar(workspace, ".restaurando");
    // Primeiro uma cópia conferida do backup, com o que estiver no -wal dele:
    // se algo der errado aqui, o workspace atual nem foi tocado.
    for suffix in ["", "-wal", "-shm"] {
        fs::remove_file(sidecar(&partial, suffix)).ok();
        let from = sidecar(backup, suffix);
        if from.exists() {
            fs::copy(&from, sidecar(&partial, suffix))
                .with_context(|| format!("copiando {}", from.display()))?;
        }
    }
    let ready = (|| -> Result<()> {
        let conn = Connection::open_with_flags(&partial, OpenFlags::SQLITE_OPEN_READ_WRITE)
            .context("abrindo o backup")?;
        // Traz o -wal para o arquivo e deixa só ele.
        conn.pragma_update(None, "journal_mode", "DELETE")?;
        let pages: i64 = conn
            .query_row("SELECT count(*) FROM pages", [], |row| row.get(0))
            .context("o arquivo não é um backup do Nebula")?;
        drop(conn);
        if pages == 0 {
            bail!("o backup não tem nenhuma página");
        }
        check_integrity(&partial)
    })();
    if let Err(error) = ready {
        for suffix in ["", "-wal", "-shm"] {
            fs::remove_file(sidecar(&partial, suffix)).ok();
        }
        return Err(error);
    }
    let previous = set_aside(workspace, dir, now)?;
    if let Err(error) = fs::rename(&partial, workspace) {
        if let Some(previous) = previous {
            fs::copy(&previous.path, workspace).ok();
        }
        return Err(error).with_context(|| format!("gravando {}", workspace.display()));
    }
    Ok(())
}

/// Confere que o arquivo é um SQLite íntegro.
fn check_integrity(path: &Path) -> Result<()> {
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let result: String = conn.query_row("PRAGMA quick_check", [], |row| row.get(0))?;
    if result != "ok" {
        bail!("o backup saiu corrompido: {result}");
    }
    Ok(())
}

/// Os backups em `dir`, do mais recente para o mais antigo.
pub fn list_backups(dir: &Path) -> Vec<BackupFile> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut backups: Vec<BackupFile> = entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let created_at = parse_file_name(&name)?;
            let meta = entry.metadata().ok().filter(|meta| meta.is_file())?;
            Some(BackupFile {
                path: entry.path(),
                created_at,
                size: meta.len(),
            })
        })
        .collect();
    backups.sort_by(|a, b| b.created_at.cmp(&a.created_at).then(b.path.cmp(&a.path)));
    backups
}

/// Apaga os backups além dos `keep` mais recentes. Devolve os apagados.
pub fn prune(dir: &Path, keep: usize) -> Result<Vec<PathBuf>> {
    let mut removed = Vec::new();
    for old in list_backups(dir).into_iter().skip(keep) {
        fs::remove_file(&old.path).with_context(|| format!("apagando {}", old.path.display()))?;
        removed.push(old.path);
    }
    Ok(removed)
}

/// `workspace-20261221-143005.nebula` para o horário `ms` (UTC): ordenar pelo
/// nome é ordenar pela data.
pub fn file_name(ms: i64) -> String {
    let (date, time) = utc_parts(ms);
    format!(
        "{PREFIX}{:04}{:02}{:02}-{:02}{:02}{:02}{EXTENSION}",
        date.0, date.1, date.2, time.0, time.1, time.2
    )
}

/// O horário no nome de um backup, se o nome é de backup.
pub fn parse_file_name(name: &str) -> Option<i64> {
    let stamp = name.strip_prefix(PREFIX)?.strip_suffix(EXTENSION)?;
    let (date, time) = stamp.split_once('-')?;
    if date.len() != 8
        || time.len() != 6
        || !(date.chars().chain(time.chars())).all(|c| c.is_ascii_digit())
    {
        return None;
    }
    let number = |text: &str| text.parse::<i64>().ok();
    let (year, month, day) = (
        number(&date[..4])?,
        number(&date[4..6])?,
        number(&date[6..])?,
    );
    let (hour, minute, second) = (
        number(&time[..2])?,
        number(&time[2..4])?,
        number(&time[4..])?,
    );
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > 23
        || minute > 59
        || second > 59
    {
        return None;
    }
    let days = days_from_civil(year, month, day);
    Some(((days * 24 + hour) * 60 + minute) * 60_000 + second * 1000)
}

/// Data (ano, mês, dia) e hora (h, min, s) UTC de `ms`.
fn utc_parts(ms: i64) -> ((i64, i64, i64), (i64, i64, i64)) {
    let seconds = ms.div_euclid(1000);
    let days = seconds.div_euclid(86_400);
    let rest = seconds.rem_euclid(86_400);
    (
        civil_from_days(days),
        (rest / 3600, rest % 3600 / 60, rest % 60),
    )
}

/// Dias desde 1970-01-01 para a data (algoritmo de Howard Hinnant).
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year - era * 400;
    let month_index = (month + 9) % 12;
    let day_of_year = (153 * month_index + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

/// A data de `days` dias desde 1970-01-01.
fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let days = days + 719_468;
    let era = days.div_euclid(146_097);
    let day_of_era = days - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nebula-backup-{name}-{}", std::process::id()));
        fs::remove_dir_all(&dir).ok();
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Um workspace de verdade, com uma página e conteúdo.
    fn workspace(dir: &Path) -> PathBuf {
        let path = dir.join("workspace.nebula");
        let mut store = nebula_storage::Store::open(&path).unwrap();
        let tree = nebula_model::PageTree::starter();
        store.save_tree(&tree).unwrap();
        let home = tree.all()[0].id;
        store
            .save_content(home, b"snapshot", "texto da página")
            .unwrap();
        path
    }

    #[test]
    fn names_carry_the_time_and_sort_by_it() {
        // 2026-12-21 14:30:05 UTC.
        let ms = 1_797_863_405_000;
        assert_eq!(file_name(ms), "workspace-20261221-143005.nebula");
        assert_eq!(parse_file_name(&file_name(ms)), Some(ms));
        assert_eq!(file_name(0), "workspace-19700101-000000.nebula");
        assert!(file_name(ms) > file_name(ms - 1000));
        for bad in [
            "workspace.nebula",
            "workspace-2026122-143005.nebula",
            "workspace-20261321-143005.nebula",
            "workspace-20261221-143005.nebula.part",
            "outro-20261221-143005.nebula",
        ] {
            assert_eq!(parse_file_name(bad), None, "{bad}");
        }
    }

    #[test]
    fn backups_are_readable_copies_and_only_the_newest_stay() {
        let dir = temp_dir("rotate");
        let path = workspace(&dir);
        let backups = backup_dir(&path);
        let start = 1_797_863_405_000;
        for i in 0..7 {
            create_backup(&path, &backups, start + i * 60_000, 5).unwrap();
        }
        let kept = list_backups(&backups);
        assert_eq!(kept.len(), 5);
        assert_eq!(
            kept[0].created_at,
            start + 6 * 60_000,
            "o mais recente primeiro"
        );
        assert_eq!(kept[4].created_at, start + 2 * 60_000);
        assert!(kept.iter().all(|backup| backup.size > 0));

        // O backup abre como um workspace, com o mesmo conteúdo.
        let copy = nebula_storage::Store::open(&kept[0].path).unwrap();
        let tree = copy.load_tree().unwrap();
        assert_eq!(
            tree.all().len(),
            nebula_model::PageTree::starter().all().len()
        );
        let home = tree.all()[0].id;
        assert_eq!(copy.load_content(home).unwrap().unwrap(), b"snapshot");
        assert_eq!(copy.search("pagina", 5).unwrap().len(), 1);

        // Nada de temporários sobrando.
        let names: Vec<String> = fs::read_dir(&backups)
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        assert!(
            names.iter().all(|name| !name.ends_with(".part")),
            "{names:?}"
        );
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn restoring_swaps_the_workspace_and_keeps_the_current_one() {
        let dir = temp_dir("restore");
        let path = workspace(&dir);
        let backups = backup_dir(&path);
        let now = 1_797_863_405_000;
        let backup = create_backup(&path, &backups, now, 5).unwrap();
        {
            let mut store = nebula_storage::Store::open(&path).unwrap();
            let mut tree = store.load_tree().unwrap();
            let home = tree.all()[0].id;
            tree.rename(home, "Editada depois").unwrap();
            store.save_tree(&tree).unwrap();
        }
        let title = |path: &Path| {
            let store = nebula_storage::Store::open(path).unwrap();
            store.load_tree().unwrap().all()[0].title.clone()
        };
        let original = title(&backup.path);
        restore_backup(&path, &backup.path, &backups, now + 5000).unwrap();
        assert_eq!(title(&path), original);

        // Dá para voltar atrás com a cópia guardada, que não conta como backup.
        let copies = list_safety_copies(&backups);
        assert_eq!(copies.len(), 1);
        assert_eq!(list_backups(&backups).len(), 1);
        restore_backup(&path, &copies[0].path, &backups, now + 9000).unwrap();
        assert_eq!(title(&path), "Editada depois");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_corrupt_workspace_is_replaced_and_a_bad_backup_refused() {
        let dir = temp_dir("corrupt");
        let path = workspace(&dir);
        let backups = backup_dir(&path);
        let backup = create_backup(&path, &backups, 0, 5).unwrap();
        fs::write(&path, b"isto nao e um banco").unwrap();
        assert!(nebula_storage::Store::open(&path).is_err());

        let bad = dir.join("ruim.nebula");
        fs::write(&bad, b"lixo").unwrap();
        assert!(restore_backup(&path, &bad, &backups, 1000).is_err());
        fs::write(&bad, b"").unwrap();
        assert!(restore_backup(&path, &bad, &backups, 1000).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"isto nao e um banco", "intocado");

        restore_backup(&path, &backup.path, &backups, 1000).unwrap();
        assert!(nebula_storage::Store::open(&path).is_ok());
        let kept = &list_safety_copies(&backups)[0];
        assert_eq!(fs::read(&kept.path).unwrap(), b"isto nao e um banco");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_missing_workspace_is_an_error() {
        let dir = temp_dir("missing");
        let error = create_backup(&dir.join("nada.nebula"), &dir.join("backups"), 0, 5);
        assert!(error.is_err());
        assert!(list_backups(&dir.join("backups")).is_empty());
        fs::remove_dir_all(&dir).ok();
    }
}
