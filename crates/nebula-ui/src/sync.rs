//! A sincronização na interface: quando rodar, e juntar o que chega com as
//! páginas abertas. O funcionamento está em [`nebula_sync`].

use std::{collections::HashSet, time::Duration};

use anyhow::Result;
use gpui_kit::{
    AnyElement, Context, IntoElement, ParentElement, SharedString, Styled, Task, Window, div,
    prelude::*,
};
use nebula_backup::drive::AuthorizationLost;
use nebula_model::{PageId, PageTree, Uuid, now_millis};
use nebula_storage::{Store, SyncRecord};
use nebula_sync::{Pulled, drive::DrivePages};
use nebula_theme::{color, palette::*};

use crate::{
    backup::DriveStatus, blocking::unblock, settings::SettingsTab, share::connected_drive,
    workspace::Workspace,
};

/// `on` sincroniza as páginas com a conta conectada.
const SYNC_SETTING: &str = "sync.enabled";
/// Quando foi a última sincronização (ms).
const LAST_SETTING: &str = "sync.last";
/// As páginas de exemplo como foram criadas, para tirá-las se este for o
/// segundo dispositivo.
const STARTER_SETTING: &str = "sync.starter";

/// Espera ao abrir o app.
const FIRST: Duration = Duration::from_secs(4);
/// De quanto em quanto tempo ver se há o que enviar.
const TICK: Duration = Duration::from_secs(10);
/// De quantas em quantas olhadas buscar o que mudou nos outros dispositivos.
const PULL_EVERY: u32 = 6;

pub(crate) struct SyncState {
    pub(crate) enabled: bool,
    pub(crate) running: bool,
    /// Há conteúdo gravado desde a última rodada.
    pub(crate) dirty: bool,
    pub(crate) last: Option<i64>,
    pub(crate) error: Option<SharedString>,
    _scheduler: Option<Task<()>>,
}

impl SyncState {
    pub(crate) fn idle() -> Self {
        Self {
            enabled: false,
            running: false,
            dirty: false,
            last: None,
            error: None,
            _scheduler: None,
        }
    }
}

fn page_mark(store: &Store, tree: &PageTree, id: PageId) -> Option<String> {
    let page = tree.get(id)?;
    let content = store.content_updated_at(id).ok()?.unwrap_or(0);
    Some(format!("{id} {} {content}", page.updated_at))
}

/// Anota como as páginas de exemplo foram criadas.
pub(crate) fn remember_starter(store: &mut Store, tree: &PageTree) {
    let marks: Vec<String> = tree
        .all()
        .iter()
        .filter_map(|page| page_mark(store, tree, page.id))
        .collect();
    store.set_setting(STARTER_SETTING, &marks.join("\n")).ok();
}

/// Um backup restaurado é uma volta no tempo de propósito: a sincronização
/// traria de volta o que está no Drive, então ela fica desligada.
pub(crate) fn pause_after_restore(store: &mut Store) -> Result<()> {
    store.set_setting(SYNC_SETTING, "off")?;
    store.clear_sync()
}

impl Workspace {
    pub(crate) fn start_sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.store.path().is_none() {
            return;
        }
        self.sync.enabled = self.read_flag(SYNC_SETTING).as_deref() == Some("on");
        self.sync.last = self.read_flag(LAST_SETTING).and_then(|ms| ms.parse().ok());
        self.sync._scheduler = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(FIRST).await;
            let mut ticks = 0;
            loop {
                let ticked = this.update_in(cx, |this, window, cx| {
                    if this.sync.dirty || ticks % PULL_EVERY == 0 {
                        this.sync_now(false, window, cx);
                    }
                });
                if ticked.is_err() {
                    break;
                }
                ticks = ticks.wrapping_add(1);
                cx.background_executor().timer(TICK).await;
            }
        }));
    }

    pub(crate) fn set_sync(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.sync.enabled = on;
        self.sync.error = None;
        self.write_setting(SYNC_SETTING, if on { "on" } else { "off" });
        if on {
            self.sync_now(false, window, cx);
        }
        cx.notify();
    }

    /// Ao sair da conta: outra conta tem outros arquivos.
    pub(crate) fn stop_sync(&mut self, cx: &mut Context<Self>) {
        self.sync.enabled = false;
        self.sync.last = None;
        self.write_setting(SYNC_SETTING, "off");
        self.write_setting(LAST_SETTING, "");
        self.store.clear_sync().ok();
        cx.notify();
    }

    fn can_sync(&self) -> bool {
        self.sync.enabled && matches!(self.backup.drive, DriveStatus::Connected { .. })
    }

    /// Uma rodada. `manual` avisa o resultado.
    pub(crate) fn sync_now(&mut self, manual: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_sync() {
            if manual {
                self.open_settings_tab(SettingsTab::Connections, window, cx);
            }
            return;
        }
        if self.sync.running {
            return;
        }
        self.flush(cx);
        let records = match self.store.sync_records() {
            Ok(records) => records,
            Err(error) => return self.finish_sync(Err(error), manual, cx),
        };
        self.sync.running = true;
        self.sync.dirty = false;
        cx.notify();
        let library = self.assets.clone();
        let executor = cx.background_executor().clone();
        cx.spawn_in(window, async move |this, cx| {
            let result: Result<()> = async {
                let gone = || anyhow::anyhow!("erro interno");
                let assets = library.clone();
                let pulled = unblock(executor.clone(), move || {
                    let mut drive = connected_drive()?;
                    let pulled = nebula_sync::pull(&mut DrivePages::open(&mut drive)?, &records)?;
                    // As imagens antes: a página já aparece completa.
                    let wanted = pulled.assets();
                    if !wanted.is_empty() {
                        nebula_sync::drive::sync_assets(&mut drive, &assets, &wanted)?;
                    }
                    anyhow::Ok(pulled)
                })
                .await
                .ok_or_else(gone)??;
                let uploads =
                    this.update_in(cx, |this, window, cx| this.merge_remote(pulled, window, cx))??;
                if uploads.is_empty() {
                    return Ok(());
                }
                let (sent, error): (Vec<SyncRecord>, _) = unblock(executor, move || {
                    let mut drive = connected_drive()?;
                    let wanted = nebula_sync::upload_assets(&uploads);
                    if !wanted.is_empty() {
                        nebula_sync::drive::sync_assets(&mut drive, &library, &wanted)?;
                    }
                    let mut pages = DrivePages::open(&mut drive)?;
                    anyhow::Ok(nebula_sync::push(&mut pages, uploads))
                })
                .await
                .ok_or_else(gone)??;
                this.update(cx, |this, _| nebula_sync::finish(&mut this.store, &sent))??;
                error.map_or(Ok(()), Err)
            }
            .await;
            this.update(cx, |this, cx| this.finish_sync(result, manual, cx))
                .ok();
        })
        .detach();
    }

    fn finish_sync(&mut self, result: Result<()>, manual: bool, cx: &mut Context<Self>) {
        self.sync.running = false;
        match result {
            Ok(()) => {
                let now = now_millis();
                self.sync.last = Some(now);
                self.write_setting(LAST_SETTING, &now.to_string());
                if manual && self.sync.error.is_none() {
                    self.notify_user("Páginas sincronizadas", cx);
                }
            }
            Err(error) => {
                if error.downcast_ref::<AuthorizationLost>().is_some() {
                    self.forget_drive_account();
                    self.sync.error = Some("A conta Google saiu; entre de novo".into());
                } else {
                    self.sync.error = Some(format!("Não sincronizou: {error:#}").into());
                }
                // Tenta de novo na próxima olhada completa.
            }
        }
        cx.notify();
    }

    /// Junta o que veio do Drive e devolve o que enviar.
    pub(crate) fn merge_remote(
        &mut self,
        pulled: Pulled,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<Vec<nebula_sync::Upload>> {
        // O que foi digitado enquanto o download rodava.
        self.flush(cx);
        if pulled.has_pages() && self.store.sync_records()?.is_empty() {
            self.remove_untouched_starter()?;
        }
        let mut merged_open: Vec<(PageId, Vec<u8>)> = Vec::new();
        let Self {
            tree,
            store,
            editors,
            ..
        } = self;
        let merged = nebula_sync::merge(pulled, tree, store, |id, snapshot| {
            let open = editors.get(&id)?;
            let before = open.editor.read(cx).doc().version();
            let merged = open
                .editor
                .update(cx, |editor, cx| editor.merge(snapshot, window, cx));
            if merged.as_ref().is_ok_and(|merged| merged.changed) {
                merged_open.push((id, before));
            }
            Some(merged)
        });
        let merged = merged?;
        for (id, before) in merged_open {
            self.store
                .add_version(id, now_millis(), "Antes de sincronizar", &before)?;
            self.dirty_content.insert(id);
        }
        for id in &merged.removed {
            self.editors.remove(id);
            self.dirty_content.remove(id);
        }
        if let Some(id) = self.active_page()
            && merged.changed.contains(&id)
        {
            let title = self.tree.get(id).map(|page| page.title.clone());
            if let Some(title) = title
                && self.title_input.read(cx).value() != title.as_str()
            {
                self.title_input
                    .update(cx, |input, cx| input.set_value(title, window, cx));
            }
            self.load_cover_image(id, cx);
        }
        self.repair_tabs(window, cx);
        self.changed(cx);
        self.flush(cx);
        self.sync.dirty = false;
        if let Some(error) = &self.save_error {
            anyhow::bail!("{error}");
        }
        self.sync.error = merged
            .errors
            .first()
            .map(|error| format!("Uma página não sincronizou: {error}").into());
        nebula_sync::plan(&merged, &self.tree, &mut self.store)
    }

    /// Num segundo dispositivo, as páginas de exemplo que ninguém tocou dão
    /// lugar às da conta.
    fn remove_untouched_starter(&mut self) -> Result<()> {
        let Some(marks) = self.store.setting(STARTER_SETTING)? else {
            return Ok(());
        };
        let mut untouched: HashSet<PageId> = marks
            .lines()
            .filter_map(|mark| {
                let id = PageId(Uuid::parse_str(mark.split(' ').next()?).ok()?);
                (page_mark(&self.store, &self.tree, id).as_deref() == Some(mark)).then_some(id)
            })
            .collect();
        // Uma página com algo da pessoa dentro fica.
        loop {
            let kept: Vec<PageId> = untouched
                .iter()
                .copied()
                .filter(|id| {
                    self.tree
                        .children_of(Some(*id))
                        .any(|child| !untouched.contains(&child.id))
                })
                .collect();
            if kept.is_empty() {
                break;
            }
            for id in kept {
                untouched.remove(&id);
            }
        }
        for id in &untouched {
            self.tree.remove_single(*id);
            self.editors.remove(id);
            self.dirty_content.remove(id);
        }
        self.store.save_tree(&self.tree)?;
        for id in untouched {
            self.store.forget_deleted(id)?;
        }
        self.store.set_setting(STARTER_SETTING, "")
    }

    /// Um aviso discreto na barra de título quando algo deu errado.
    pub(crate) fn render_sync_status(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.sync.enabled.then_some(())?;
        self.sync.error.as_ref()?;
        Some(
            div()
                .id("sync-status")
                .mr_2()
                .text_xs()
                .cursor_pointer()
                .text_color(color(DANGER))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.open_settings_tab(SettingsTab::Connections, window, cx)
                }))
                .child("Sincronização parada")
                .into_any_element(),
        )
    }
}
