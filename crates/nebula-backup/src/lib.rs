//! Backups do workspace do Nebula, sem dependência de interface.
//!
//! - [`local`]: cópias do arquivo do workspace numa pasta `backups/` ao lado
//!   dele, guardando as [`KEEP_BACKUPS`] mais recentes.
//! - [`drive`]: envio desses backups (e dos assets) ao Google Drive, depois
//!   que a pessoa autoriza.
//!
//! Tudo aqui bloqueia (disco, rede): quem usa roda numa thread à parte.

pub mod drive;
pub mod local;

pub use local::{
    BackupFile, backup_dir, create_backup, list_backups, list_safety_copies, restore_backup,
    set_aside,
};

/// Quantos backups guardar, no disco e no Drive.
pub const KEEP_BACKUPS: usize = 5;

/// Intervalo entre backups automáticos (ms).
pub const BACKUP_INTERVAL_MS: i64 = 24 * 60 * 60 * 1000;

/// Já é hora do backup automático? Sim sem nenhum backup, ou passado o
/// intervalo desde o último. Um último "no futuro" (relógio mudou) também
/// conta como vencido.
pub fn backup_due(last: Option<i64>, now: i64) -> bool {
    match last {
        None => true,
        Some(last) => now - last >= BACKUP_INTERVAL_MS || last > now,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backups_are_due_once_a_day() {
        let now = 1_797_863_405_000;
        assert!(backup_due(None, now));
        assert!(!backup_due(Some(now - 1000), now));
        assert!(!backup_due(Some(now - BACKUP_INTERVAL_MS + 1), now));
        assert!(backup_due(Some(now - BACKUP_INTERVAL_MS), now));
        assert!(backup_due(Some(now + BACKUP_INTERVAL_MS), now));
    }
}
