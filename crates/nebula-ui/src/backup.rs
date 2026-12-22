//! Backups na interface.
//!
//! - **Automático**: ao abrir (depois de alguns segundos) e a cada meia hora
//!   o app confere se já passou um dia desde o último backup; se passou, faz
//!   um. Ficam os [`KEEP_BACKUPS`] mais recentes, em `backups/` ao lado do
//!   workspace.
//! - **Google Drive**: só depois que a pessoa conecta a conta (autorizando no
//!   navegador, na página do Google) e com o envio ligado. Cada backup vai
//!   também para a pasta "Nebula" do Drive dela, junto com os assets.
//!
//! O trabalho de disco e rede roda numa thread à parte ([`unblock`]).

use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use anyhow::Result;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{
    AnyElement, Context, IntoElement, ParentElement, SharedString, Styled, Task, Window, div,
    prelude::*,
};
use nebula_backup::{
    BackupFile, KEEP_BACKUPS, backup_dir, backup_due, create_backup,
    drive::{
        self, Authorization, AuthorizationLost, Drive, OAuthClient, ROOT_FOLDER, UploadReport,
    },
    list_backups, list_safety_copies,
};
use nebula_model::now_millis;
use nebula_storage::AssetLibrary;
use nebula_theme::{color, palette::*};

use crate::{
    blocking::unblock,
    settings::{chip, section},
    workspace::{Workspace, WorkspaceEvent},
};

/// `off` desliga o backup automático (ligado por padrão).
const AUTO_SETTING: &str = "backup.auto";
/// `on` envia os backups ao Google Drive conectado.
const UPLOAD_SETTING: &str = "backup.drive_upload";
/// O e-mail da conta do Drive conectada.
const ACCOUNT_SETTING: &str = "backup.drive_account";
/// Quando foi o último envio ao Drive (ms).
const LAST_UPLOAD_SETTING: &str = "backup.drive_last_upload";

/// Espera ao abrir o app antes da primeira conferência (não atrasa a abertura).
const FIRST_CHECK: Duration = Duration::from_secs(20);
/// De quanto em quanto tempo conferir se já é hora do backup.
const CHECK_EVERY: Duration = Duration::from_secs(30 * 60);
/// Quanto esperar a pessoa autorizar no navegador.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5 * 60);

/// A conexão com o Google Drive.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum DriveStatus {
    /// Esta build não tem um cliente OAuth do Google.
    Unavailable,
    Disconnected,
    /// Esperando a pessoa autorizar no navegador.
    Connecting,
    Connected {
        account: String,
    },
}

/// O estado dos backups, para a tela de configurações.
pub(crate) struct BackupState {
    pub(crate) auto: bool,
    pub(crate) upload: bool,
    pub(crate) running: bool,
    pub(crate) last_backup: Option<i64>,
    pub(crate) last_upload: Option<i64>,
    pub(crate) error: Option<SharedString>,
    pub(crate) drive: DriveStatus,
    /// Os backups e as cópias de segurança, para restaurar.
    pub(crate) files: Vec<(BackupFile, bool)>,
    /// O que a pessoa pediu para restaurar e ainda não confirmou.
    confirm: Option<PathBuf>,
    cancel_connect: Option<Arc<AtomicBool>>,
    _scheduler: Option<Task<()>>,
}

impl BackupState {
    /// Sem agenda (workspace em memória, testes).
    pub(crate) fn idle() -> Self {
        Self {
            auto: true,
            upload: false,
            running: false,
            last_backup: None,
            last_upload: None,
            error: None,
            drive: DriveStatus::Unavailable,
            files: Vec::new(),
            confirm: None,
            cancel_connect: None,
            _scheduler: None,
        }
    }
}

/// O resultado de um backup (e do envio, se houve).
struct Outcome {
    backup: Result<BackupFile>,
    upload: Option<Result<UploadReport>>,
}

impl Workspace {
    fn backup_folder(&self) -> Option<PathBuf> {
        self.store.path().map(backup_dir)
    }

    pub(crate) fn read_flag(&self, key: &str) -> Option<String> {
        self.store.setting(key).ok().flatten()
    }

    pub(crate) fn write_setting(&mut self, key: &str, value: &str) {
        if let Err(error) = self.store.set_setting(key, value) {
            self.backup.error = Some(format!("Não foi possível salvar: {error:#}").into());
        }
    }

    /// Lê as preferências de backup e agenda o automático. Só para workspaces
    /// num arquivo.
    pub(crate) fn start_backups(&mut self, cx: &mut Context<Self>) {
        let Some(folder) = self.backup_folder() else {
            return;
        };
        let account = self
            .read_flag(ACCOUNT_SETTING)
            .filter(|account| !account.is_empty());
        self.backup.auto = self.read_flag(AUTO_SETTING).as_deref() != Some("off");
        self.backup.upload = self.read_flag(UPLOAD_SETTING).as_deref() == Some("on");
        self.backup.last_upload = self
            .read_flag(LAST_UPLOAD_SETTING)
            .and_then(|ms| ms.parse().ok());
        self.backup.last_backup = list_backups(&folder)
            .first()
            .map(|backup| backup.created_at);
        self.backup.drive = match (OAuthClient::configured(), account) {
            (None, _) => DriveStatus::Unavailable,
            (Some(_), Some(account)) => DriveStatus::Connected { account },
            (Some(_), None) => DriveStatus::Disconnected,
        };
        self.backup._scheduler = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(FIRST_CHECK).await;
            loop {
                if this.update(cx, |this, cx| this.backup_if_due(cx)).is_err() {
                    break;
                }
                cx.background_executor().timer(CHECK_EVERY).await;
            }
        }));
    }

    fn backup_if_due(&mut self, cx: &mut Context<Self>) {
        if self.backup.auto
            && !self.backup.running
            && backup_due(self.backup.last_backup, now_millis())
        {
            self.run_backup(false, cx);
        }
    }

    fn will_upload(&self) -> bool {
        self.backup.upload && matches!(self.backup.drive, DriveStatus::Connected { .. })
    }

    /// Faz um backup agora (e envia ao Drive, se ligado). `manual` avisa o
    /// resultado na barra de título.
    pub(crate) fn run_backup(&mut self, manual: bool, cx: &mut Context<Self>) {
        let (Some(workspace), Some(folder)) =
            (self.store.path().map(PathBuf::from), self.backup_folder())
        else {
            return;
        };
        if self.backup.running {
            return;
        }
        // O que está no editor e ainda não foi gravado entra no backup.
        self.flush(cx);
        self.backup.running = true;
        self.backup.error = None;
        cx.notify();

        let assets: AssetLibrary = self.assets.clone();
        let client = self.will_upload().then(OAuthClient::configured).flatten();
        let executor = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let outcome = unblock(executor, move || {
                let backup = create_backup(&workspace, &folder, now_millis(), KEEP_BACKUPS);
                let upload = match (&backup, client) {
                    (Ok(file), Some(client)) => Some(send_to_drive(client, file, &assets)),
                    _ => None,
                };
                Outcome { backup, upload }
            })
            .await;
            this.update(cx, |this, cx| this.finish_backup(outcome, manual, cx))
                .ok();
        })
        .detach();
    }

    fn finish_backup(&mut self, outcome: Option<Outcome>, manual: bool, cx: &mut Context<Self>) {
        self.backup.running = false;
        let Some(outcome) = outcome else {
            self.backup.error = Some("O backup parou no meio (erro interno)".into());
            cx.notify();
            return;
        };
        match outcome.backup {
            Ok(file) => {
                self.backup.last_backup = Some(file.created_at);
                self.refresh_backups();
            }
            Err(error) => {
                self.backup.error = Some(format!("O backup falhou: {error:#}").into());
                cx.notify();
                return;
            }
        }
        let sent = match outcome.upload {
            None => false,
            Some(Ok(_)) => {
                let now = now_millis();
                self.backup.last_upload = Some(now);
                self.write_setting(LAST_UPLOAD_SETTING, &now.to_string());
                true
            }
            Some(Err(error)) => {
                if error.downcast_ref::<AuthorizationLost>().is_some() {
                    self.forget_drive_account();
                }
                self.backup.error =
                    Some(format!("Backup feito, mas o envio ao Drive falhou: {error:#}").into());
                false
            }
        };
        if manual && self.backup.error.is_none() {
            let message = if sent {
                "Backup feito e enviado ao Google Drive"
            } else {
                "Backup feito"
            };
            self.notify_user(message, cx);
        }
        cx.notify();
    }

    pub(crate) fn set_auto_backup(&mut self, on: bool, cx: &mut Context<Self>) {
        self.backup.auto = on;
        self.write_setting(AUTO_SETTING, if on { "on" } else { "off" });
        cx.notify();
    }

    pub(crate) fn set_drive_upload(&mut self, on: bool, cx: &mut Context<Self>) {
        self.backup.upload = on;
        self.write_setting(UPLOAD_SETTING, if on { "on" } else { "off" });
        cx.notify();
    }

    /// Abre a página de autorização do Google no navegador e espera a pessoa
    /// autorizar. Autorizado, liga o envio e manda o primeiro backup.
    pub(crate) fn connect_drive(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(client) = OAuthClient::configured() else {
            return;
        };
        let authorization = match Authorization::start(client.clone()) {
            Ok(authorization) => authorization,
            Err(error) => {
                self.backup.error = Some(format!("Não foi possível conectar: {error:#}").into());
                cx.notify();
                return;
            }
        };
        cx.open_url(&authorization.url);
        let cancel = Arc::new(AtomicBool::new(false));
        self.backup.cancel_connect = Some(cancel.clone());
        self.backup.drive = DriveStatus::Connecting;
        self.backup.error = None;
        cx.notify();

        let executor = cx.background_executor().clone();
        cx.spawn_in(window, async move |this, cx| {
            let connected = unblock(executor, move || -> Result<String> {
                let http = drive::http_client()?;
                let tokens = authorization.finish(&http, CONNECT_TIMEOUT, &cancel)?;
                drive::save_refresh_token(&tokens.refresh_token)?;
                let mut drive = Drive::new(client, tokens.refresh_token)?;
                // A pasta aparece no Drive já ao conectar.
                drive.folder(ROOT_FOLDER, None)?;
                drive.account_email()
            })
            .await;
            this.update_in(cx, |this, window, cx| {
                this.backup.cancel_connect = None;
                match connected {
                    Some(Ok(account)) => {
                        this.write_setting(ACCOUNT_SETTING, &account);
                        this.backup.drive = DriveStatus::Connected { account };
                        this.set_drive_upload(true, cx);
                        this.set_sync(true, window, cx);
                        this.run_backup(false, cx);
                    }
                    Some(Err(error)) => {
                        this.backup.drive = DriveStatus::Disconnected;
                        if !error.to_string().contains("cancelada") {
                            this.backup.error =
                                Some(format!("Não foi possível conectar: {error:#}").into());
                        }
                    }
                    None => this.backup.drive = DriveStatus::Disconnected,
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn cancel_drive_connect(&mut self, cx: &mut Context<Self>) {
        if let Some(cancel) = self.backup.cancel_connect.take() {
            cancel.store(true, Ordering::Relaxed);
        }
        self.backup.drive = DriveStatus::Disconnected;
        cx.notify();
    }

    /// Esquece a conta: apaga o token do chaveiro e revoga a autorização no
    /// Google. Os backups que já estão no Drive ficam lá.
    pub(crate) fn disconnect_drive(&mut self, cx: &mut Context<Self>) {
        self.forget_drive_account();
        self.set_drive_upload(false, cx);
        self.stop_sync(cx);
        let executor = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let result = unblock(executor, || -> Result<()> {
                let token = drive::load_refresh_token()?;
                drive::delete_refresh_token()?;
                if let Some(token) = token {
                    // Sem rede, a revogação falha; o token já saiu do chaveiro.
                    drive::revoke(&drive::http_client()?, &token).ok();
                }
                Ok(())
            })
            .await;
            if let Some(Err(error)) = result {
                this.update(cx, |this, cx| {
                    this.backup.error =
                        Some(format!("Não foi possível desconectar: {error:#}").into());
                    cx.notify();
                })
                .ok();
            }
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn forget_drive_account(&mut self) {
        self.write_setting(ACCOUNT_SETTING, "");
        self.backup.drive = match OAuthClient::configured() {
            Some(_) => DriveStatus::Disconnected,
            None => DriveStatus::Unavailable,
        };
    }

    pub(crate) fn refresh_backups(&mut self) {
        let Some(folder) = self.backup_folder() else {
            return;
        };
        let backups = list_backups(&folder).into_iter().map(|file| (file, false));
        let copies = list_safety_copies(&folder)
            .into_iter()
            .map(|file| (file, true));
        self.backup.files = backups.chain(copies).collect();
        self.backup.confirm = None;
    }

    /// Pede à janela para trocar o workspace pelo backup.
    pub(crate) fn request_restore(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if self.backup.running || self.sync.running {
            self.notify_user("Espere o backup ou a sincronização terminar", cx);
            return;
        }
        cx.emit(WorkspaceEvent::Restore(path));
    }

    fn render_restore(&self, cx: &mut Context<Self>) -> gpui_kit::Div {
        let now = now_millis();
        let rows: Vec<AnyElement> = self
            .backup
            .files
            .iter()
            .enumerate()
            .map(|(index, (file, safety))| {
                let path = file.path.clone();
                let asked = self.backup.confirm.as_ref() == Some(&path);
                let what = if *safety {
                    "Cópia de antes de restaurar"
                } else {
                    "Backup"
                };
                let button = chip(
                    SharedString::from(format!("restore-{index}")),
                    if asked {
                        "Confirmar: trocar tudo por este"
                    } else {
                        "Restaurar"
                    }
                    .into(),
                    asked,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    if asked {
                        this.request_restore(path.clone(), cx);
                    } else {
                        this.backup.confirm = Some(path.clone());
                        cx.notify();
                    }
                }));
                h_flex()
                    .justify_between()
                    .py_1()
                    .text_sm()
                    .text_color(color(TEXT_SECONDARY))
                    .child(format!(
                        "{what} · {} · {:.1} MB",
                        ago(file.created_at, now),
                        file.size as f64 / 1024. / 1024.
                    ))
                    .child(button)
                    .into_any_element()
            })
            .collect();
        section(
            "Restaurar",
            if rows.is_empty() {
                "Os backups aparecem aqui"
            } else {
                "O estado atual é guardado antes, e também aparece nesta lista"
            },
            Vec::new(),
        )
        .child(v_flex().children(rows))
    }

    /// Abre a pasta dos backups no Finder/gerenciador de arquivos.
    pub(crate) fn open_backup_folder(&mut self, cx: &mut Context<Self>) {
        if let Some(folder) = self.backup_folder() {
            std::fs::create_dir_all(&folder).ok();
            cx.open_with_system(&folder);
        }
    }

    /// A conta Google: entrar, sincronizar e enviar os backups.
    pub(crate) fn render_google_card(&self, cx: &mut Context<Self>) -> AnyElement {
        let state = &self.backup;
        let now = now_millis();
        let error = |error: &Option<SharedString>| {
            error
                .clone()
                .map(|error| div().text_xs().text_color(color(DANGER)).child(error))
        };
        if self.store.path().is_none() {
            return section(
                "Conta Google",
                "Este workspace está só na memória",
                Vec::new(),
            )
            .into_any_element();
        }
        let account = match &state.drive {
            DriveStatus::Connected { account } => account.clone(),
            other => {
                let (hint, button) = match other {
                    DriveStatus::Unavailable => (
                        "Esta versão do Nebula foi compilada sem o acesso ao Google \
                         (NEBULA_GOOGLE_CLIENT_ID)",
                        None,
                    ),
                    DriveStatus::Connecting => (
                        "Termine de entrar na página do Google que abriu no navegador",
                        Some(
                            chip("drive-cancel".into(), "Cancelar".into(), false)
                                .on_click(
                                    cx.listener(|this, _, _, cx| this.cancel_drive_connect(cx)),
                                )
                                .into_any_element(),
                        ),
                    ),
                    _ => {
                        (
                            "Entre com a mesma conta nos seus computadores e as páginas aparecem em \
                         todos. Elas ficam na pasta \"Nebula\" do seu Drive, e o Nebula só \
                         enxerga os arquivos que ele mesmo cria lá.",
                            Some(
                                chip("drive-connect".into(), "Entrar com o Google".into(), true)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.connect_drive(window, cx)
                                    }))
                                    .into_any_element(),
                            ),
                        )
                    }
                };
                return section("Conta Google", hint, button.into_iter().collect())
                    .children(error(&state.error))
                    .into_any_element();
            }
        };
        let switch = |on_id: &'static str, off_id: &'static str, active: bool| {
            (
                chip(on_id.into(), "Ligado".into(), active),
                chip(off_id.into(), "Desligado".into(), !active),
            )
        };
        let (sync_on, sync_off) = switch("sync-on", "sync-off", self.sync.enabled);
        let (upload_on, upload_off) = switch("drive-upload-on", "drive-upload-off", state.upload);
        v_flex()
            .gap_5()
            .child(section(
                format!("Conta Google · {account}"),
                "Sair não apaga nada: as páginas ficam aqui e no Drive",
                vec![
                    chip("drive-disconnect".into(), "Sair da conta".into(), false)
                        .on_click(cx.listener(|this, _, _, cx| this.disconnect_drive(cx)))
                        .into_any_element(),
                ],
            ))
            .child(
                section(
                    "Sincronizar as páginas",
                    match (self.sync.running, self.sync.last) {
                        (true, _) => "Sincronizando…".to_string(),
                        (_, Some(at)) => format!("Última vez: {}", ago(at, now)),
                        _ => "Entre os computadores que usam esta conta".into(),
                    },
                    vec![
                        sync_on
                            .on_click(
                                cx.listener(|this, _, window, cx| this.set_sync(true, window, cx)),
                            )
                            .into_any_element(),
                        sync_off
                            .on_click(
                                cx.listener(|this, _, window, cx| this.set_sync(false, window, cx)),
                            )
                            .into_any_element(),
                        chip("sync-now".into(), "Sincronizar agora".into(), false)
                            .on_click(
                                cx.listener(|this, _, window, cx| this.sync_now(true, window, cx)),
                            )
                            .into_any_element(),
                    ],
                )
                .children(error(&self.sync.error)),
            )
            .child(
                section(
                    "Enviar os backups ao Drive",
                    match state.last_upload {
                        Some(at) => format!("Último envio: {}", ago(at, now)),
                        None => "Uma cópia do workspace inteiro, além das páginas".into(),
                    },
                    vec![
                        upload_on
                            .on_click(cx.listener(|this, _, _, cx| this.set_drive_upload(true, cx)))
                            .into_any_element(),
                        upload_off
                            .on_click(
                                cx.listener(|this, _, _, cx| this.set_drive_upload(false, cx)),
                            )
                            .into_any_element(),
                    ],
                )
                .children(error(&state.error)),
            )
            .into_any_element()
    }

    pub(crate) fn render_backup_section(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(folder) = self.backup_folder() else {
            return section(
                "Backup",
                "Este workspace está só na memória: não há o que copiar",
                Vec::new(),
            )
            .into_any_element();
        };
        let state = &self.backup;
        let now = now_millis();
        let toggle = |id: &'static str, label: &'static str, active: bool| {
            chip(id.into(), label.into(), active)
        };

        let auto = vec![
            toggle("backup-auto-on", "Ligado", state.auto)
                .on_click(cx.listener(|this, _, _, cx| this.set_auto_backup(true, cx)))
                .into_any_element(),
            toggle("backup-auto-off", "Desligado", !state.auto)
                .on_click(cx.listener(|this, _, _, cx| this.set_auto_backup(false, cx)))
                .into_any_element(),
        ];
        let actions = vec![
            chip(
                "backup-now".into(),
                if state.running {
                    "Fazendo backup…".into()
                } else {
                    "Fazer backup agora".into()
                },
                false,
            )
            .on_click(cx.listener(|this, _, _, cx| this.run_backup(true, cx)))
            .into_any_element(),
            toggle("backup-folder", "Abrir pasta", false)
                .on_click(cx.listener(|this, _, _, cx| this.open_backup_folder(cx)))
                .into_any_element(),
        ];
        let last = match state.last_backup {
            Some(at) => format!("Último backup: {}", ago(at, now)),
            None => "Nenhum backup ainda".into(),
        };

        v_flex()
            .gap_8()
            .child(section(
                "Backup automático",
                format!(
                    "Uma cópia do workspace por dia, guardando as {KEEP_BACKUPS} mais recentes em {}",
                    folder.display()
                ),
                auto,
            ))
            .child(section(last, "Imagens e anexos ficam na pasta assets, ao lado", actions))
            .child(self.render_restore(cx))
            .when_some(state.error.clone(), |this, error| {
                this.child(div().text_xs().text_color(color(DANGER)).child(error))
            })
            .into_any_element()
    }
}

/// Envia `backup` ao Drive com o token guardado no chaveiro.
fn send_to_drive(
    client: OAuthClient,
    backup: &BackupFile,
    assets: &AssetLibrary,
) -> Result<UploadReport> {
    let token = drive::load_refresh_token()?.ok_or(AuthorizationLost)?;
    let mut drive = Drive::new(client, token)?;
    drive::upload_backup(&mut drive, &backup.path, assets, KEEP_BACKUPS)
}

/// "agora há pouco", "há 5 minutos", "há 3 horas", "há 2 dias".
pub(crate) fn ago(then: i64, now: i64) -> String {
    let minutes = (now - then).max(0) / 60_000;
    let plural = |n: i64, one: &str, many: &str| {
        if n == 1 {
            format!("há 1 {one}")
        } else {
            format!("há {n} {many}")
        }
    };
    match minutes {
        0 => "agora há pouco".into(),
        1..=59 => plural(minutes, "minuto", "minutos"),
        60..=1439 => plural(minutes / 60, "hora", "horas"),
        _ => plural(minutes / 1440, "dia", "dias"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_relative() {
        let now = 1_797_863_405_000;
        let minute = 60_000;
        assert_eq!(ago(now, now), "agora há pouco");
        assert_eq!(ago(now + minute, now), "agora há pouco");
        assert_eq!(ago(now - minute, now), "há 1 minuto");
        assert_eq!(ago(now - 45 * minute, now), "há 45 minutos");
        assert_eq!(ago(now - 60 * minute, now), "há 1 hora");
        assert_eq!(ago(now - 23 * 60 * minute, now), "há 23 horas");
        assert_eq!(ago(now - 3 * 1440 * minute, now), "há 3 dias");
    }
}
