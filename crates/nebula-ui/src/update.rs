//! Atualização automática na interface.
//!
//! Ao abrir e a cada 6 horas o app olha o último release no GitHub. Havendo
//! um mais novo, baixa e deixa pronto; a troca acontece ao clicar em
//! "Reiniciar" ou, sem clicar, ao fechar o app. Onde o app não consegue se
//! trocar (`.deb`, build de desenvolvimento), só avisa e abre a página.

use std::time::Duration;

use gpui_kit::{
    AnyElement, Context, IntoElement, ParentElement, SharedString, Styled, Task,
    component::{
        Sizable,
        button::{Button, ButtonVariants},
        v_flex,
    },
    div,
    prelude::*,
};
use nebula_theme::{color, palette::*};
use nebula_update::{Installation, Prepared, Version, current_version, latest, prepare};

use crate::{
    blocking::unblock,
    settings::{chip, section},
    workspace::Workspace,
};

/// `off` desliga a atualização automática (ligada por padrão).
const AUTO_SETTING: &str = "update.auto";
const FIRST_CHECK: Duration = Duration::from_secs(10);
const CHECK_EVERY: Duration = Duration::from_secs(6 * 60 * 60);

pub(crate) enum UpdateStatus {
    Idle,
    Checking,
    UpToDate,
    /// Há versão nova, para baixar à mão nesta página.
    Available {
        version: Version,
        page: String,
    },
    Downloading(Version),
    Ready(Prepared),
    Failed(SharedString),
}

pub(crate) struct UpdateState {
    pub(crate) auto: bool,
    pub(crate) status: UpdateStatus,
    _scheduler: Option<Task<()>>,
}

impl UpdateState {
    /// Sem agenda (workspace em memória, testes).
    pub(crate) fn idle() -> Self {
        Self {
            auto: true,
            status: UpdateStatus::Idle,
            _scheduler: None,
        }
    }

    fn busy(&self) -> bool {
        matches!(
            self.status,
            UpdateStatus::Checking | UpdateStatus::Downloading(_) | UpdateStatus::Ready(_)
        )
    }
}

impl Workspace {
    /// Lê a preferência e agenda as verificações. Builds de desenvolvimento
    /// só verificam quando a pessoa pede.
    pub(crate) fn start_updates(&mut self, cx: &mut Context<Self>) {
        if self.store.path().is_none() {
            return;
        }
        self.update.auto =
            self.store.setting(AUTO_SETTING).ok().flatten().as_deref() != Some("off");
        if cfg!(debug_assertions) {
            return;
        }
        self.update._scheduler = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(FIRST_CHECK).await;
            loop {
                let checked = this.update(cx, |this, cx| {
                    if this.update.auto {
                        this.check_for_updates(false, cx);
                    }
                });
                if checked.is_err() {
                    break;
                }
                cx.background_executor().timer(CHECK_EVERY).await;
            }
        }));
    }

    pub(crate) fn set_auto_update(&mut self, on: bool, cx: &mut Context<Self>) {
        self.update.auto = on;
        if let Err(error) = self
            .store
            .set_setting(AUTO_SETTING, if on { "on" } else { "off" })
        {
            self.save_error = Some(format!("Não foi possível salvar: {error:#}").into());
        }
        cx.notify();
    }

    /// Procura uma versão nova e, se der, já baixa. Sem `manual`, uma falha ao
    /// consultar (sem internet, por exemplo) não aparece.
    pub(crate) fn check_for_updates(&mut self, manual: bool, cx: &mut Context<Self>) {
        if self.update.busy() {
            return;
        }
        self.update.status = UpdateStatus::Checking;
        cx.notify();
        let executor = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let installation = Installation::detect();
            let release = match unblock(executor.clone(), latest).await {
                Some(Ok(release)) => release,
                failed => {
                    let status = match failed {
                        Some(Err(error)) if manual => UpdateStatus::Failed(
                            format!("Não foi possível verificar: {error:#}").into(),
                        ),
                        _ => UpdateStatus::Idle,
                    };
                    this.update(cx, |this, cx| this.set_update_status(status, cx))
                        .ok();
                    return;
                }
            };
            let version = release.version;
            let next = if version <= current_version() {
                UpdateStatus::UpToDate
            } else if installation == Installation::Manual {
                UpdateStatus::Available {
                    version,
                    page: release.page.clone(),
                }
            } else if installation.can_install(&release) {
                UpdateStatus::Downloading(version)
            } else {
                // O instalador ainda está sendo gerado: fica para a próxima.
                UpdateStatus::UpToDate
            };
            let download = matches!(next, UpdateStatus::Downloading(_));
            if this
                .update(cx, |this, cx| this.set_update_status(next, cx))
                .is_err()
                || !download
            {
                return;
            }
            let prepared = unblock(executor, move || prepare(&release, &installation)).await;
            let status = match prepared {
                Some(Ok(prepared)) => UpdateStatus::Ready(prepared),
                Some(Err(error)) => {
                    UpdateStatus::Failed(format!("A atualização falhou: {error:#}").into())
                }
                None => UpdateStatus::Failed("A atualização parou no meio (erro interno)".into()),
            };
            this.update(cx, |this, cx| this.set_update_status(status, cx))
                .ok();
        })
        .detach();
    }

    fn set_update_status(&mut self, status: UpdateStatus, cx: &mut Context<Self>) {
        self.update.status = status;
        cx.notify();
    }

    /// Troca o app pela versão baixada e reabre.
    pub(crate) fn restart_to_update(&mut self, cx: &mut Context<Self>) {
        if !matches!(self.update.status, UpdateStatus::Ready(_)) {
            return;
        }
        // `changed` garante uma gravação de verdade: depois dela, um erro na
        // barra de título é desta gravação, e não um aviso antigo.
        self.changed(cx);
        self.flush(cx);
        if self.save_error.is_some() {
            // Não fecha com algo por gravar: o erro já está na barra de título.
            return;
        }
        let UpdateStatus::Ready(prepared) =
            std::mem::replace(&mut self.update.status, UpdateStatus::Idle)
        else {
            return;
        };
        match prepared.apply() {
            Ok(app) => {
                cx.set_restart_path(app);
                cx.restart();
            }
            Err(error) => self.set_update_status(
                UpdateStatus::Failed(format!("A atualização falhou: {error:#}").into()),
                cx,
            ),
        }
    }

    /// Ao fechar o app: instala o que já foi baixado, para a próxima abertura.
    pub(crate) fn install_update_on_quit(&mut self) {
        if !self.update.auto || !matches!(self.update.status, UpdateStatus::Ready(_)) {
            return;
        }
        if let UpdateStatus::Ready(prepared) =
            std::mem::replace(&mut self.update.status, UpdateStatus::Idle)
            && let Err(error) = prepared.apply()
        {
            eprintln!("nebula: a atualização falhou: {error:#}");
        }
    }

    /// O botão da barra de título, quando há versão nova.
    pub(crate) fn render_update_button(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let button = Button::new("update-now").primary().xsmall();
        match &self.update.status {
            UpdateStatus::Ready(prepared) => Some(
                button
                    .label(format!("Reiniciar para atualizar ({})", prepared.version))
                    .on_click(cx.listener(|this, _, _, cx| this.restart_to_update(cx)))
                    .into_any_element(),
            ),
            UpdateStatus::Available { version, page } => {
                let page = page.clone();
                Some(
                    button
                        .label(format!("Versão {version} disponível"))
                        .on_click(move |_, _, cx| cx.open_url(&page))
                        .into_any_element(),
                )
            }
            _ => None,
        }
    }

    pub(crate) fn render_update_section(&self, cx: &mut Context<Self>) -> AnyElement {
        let state = &self.update;
        let hint = match &state.status {
            UpdateStatus::Idle | UpdateStatus::Failed(_) => {
                "Baixa a versão nova sozinho e troca ao reiniciar ou fechar o app".to_string()
            }
            UpdateStatus::Checking => "Procurando atualizações…".into(),
            UpdateStatus::UpToDate => "Você está na versão mais recente".into(),
            UpdateStatus::Available { version, .. } => {
                format!("A versão {version} saiu; esta instalação precisa ser atualizada à mão")
            }
            UpdateStatus::Downloading(version) => format!("Baixando a versão {version}…"),
            UpdateStatus::Ready(prepared) => {
                format!("A versão {} está pronta para instalar", prepared.version)
            }
        };
        let mut options = vec![
            chip("update-auto-on".into(), "Automática".into(), state.auto)
                .on_click(cx.listener(|this, _, _, cx| this.set_auto_update(true, cx)))
                .into_any_element(),
            chip("update-auto-off".into(), "Desligada".into(), !state.auto)
                .on_click(cx.listener(|this, _, _, cx| this.set_auto_update(false, cx)))
                .into_any_element(),
        ];
        options.push(match &state.status {
            UpdateStatus::Ready(_) => chip(
                "update-restart".into(),
                "Reiniciar e atualizar".into(),
                false,
            )
            .on_click(cx.listener(|this, _, _, cx| this.restart_to_update(cx)))
            .into_any_element(),
            UpdateStatus::Available { page, .. } => {
                let page = page.clone();
                chip("update-page".into(), "Abrir a página".into(), false)
                    .on_click(move |_, _, cx| cx.open_url(&page))
                    .into_any_element()
            }
            _ => chip("update-check".into(), "Verificar agora".into(), false)
                .on_click(cx.listener(|this, _, _, cx| this.check_for_updates(true, cx)))
                .into_any_element(),
        });
        v_flex()
            .gap_2()
            .child(section(
                format!("Atualizações · Nebula {}", current_version()),
                hint,
                options,
            ))
            .when_some(
                match &state.status {
                    UpdateStatus::Failed(error) => Some(error.clone()),
                    _ => None,
                },
                |this, error| this.child(div().text_xs().text_color(color(DANGER)).child(error)),
            )
            .into_any_element()
    }
}
