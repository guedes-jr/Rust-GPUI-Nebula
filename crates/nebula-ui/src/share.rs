//! Compartilhar uma página: uma cópia como documento do Google, que outras
//! pessoas abrem no navegador (só leitura).

use gpui_kit::{
    AnyElement, ClipboardItem, Context, Entity, IntoElement, ParentElement, SharedString, Styled,
    Window,
    component::{
        Sizable,
        button::{Button, ButtonVariants},
        h_flex,
        input::{Input, InputState},
        v_flex,
    },
    div,
    prelude::*,
};
use nebula_backup::drive::{self, AuthorizationLost, Drive, OAuthClient};
use nebula_model::{PageId, now_millis};
use nebula_storage::PageShare;
use nebula_theme::{color, palette::*};

use crate::{
    backup::{DriveStatus, ago},
    dialog::{Dialog, note, problem},
    settings::SettingsTab,
    workspace::Workspace,
};

pub(crate) struct SharePanel {
    page: PageId,
    email: Entity<InputState>,
    share: Option<PageShare>,
    busy: bool,
    error: Option<SharedString>,
}

/// O Drive da conta conectada.
pub(crate) fn connected_drive() -> anyhow::Result<Drive> {
    let client = OAuthClient::configured().ok_or(AuthorizationLost)?;
    Drive::new(
        client,
        drive::load_refresh_token()?.ok_or(AuthorizationLost)?,
    )
}

impl Workspace {
    pub(crate) fn open_share(&mut self, id: PageId, window: &mut Window, cx: &mut Context<Self>) {
        let panel = SharePanel {
            page: id,
            email: cx.new(|cx| InputState::new(window, cx).placeholder("pessoa@exemplo.com")),
            share: self.store.share(id).ok().flatten(),
            busy: false,
            error: None,
        };
        self.show_dialog(Dialog::Share(panel), window, cx);
    }

    fn share_panel(&mut self, page: PageId) -> Option<&mut SharePanel> {
        match &mut self.dialog {
            Some(Dialog::Share(panel)) if panel.page == page => Some(panel),
            _ => None,
        }
    }

    /// Cria ou atualiza a cópia. `with_email`: dá acesso só a quem está no
    /// campo; senão, a quem tem o link.
    fn share_page(&mut self, with_email: bool, cx: &mut Context<Self>) {
        let Some(Dialog::Share(panel)) = &mut self.dialog else {
            return;
        };
        let (id, previous) = (panel.page, panel.share.clone());
        let email = panel.email.read(cx).value().trim().to_string();
        if panel.busy {
            return;
        }
        if with_email && (!email.contains('@') || email.contains(char::is_whitespace)) {
            panel.error = Some("Digite um e-mail válido".into());
            cx.notify();
            return;
        }
        panel.busy = true;
        panel.error = None;
        let email = with_email.then_some(email);
        let Some(page) = self.export_pages(id, cx).into_iter().next() else {
            return;
        };
        let assets = self.assets.clone();
        let audience = match (&email, &previous) {
            (Some(email), Some(share)) if !share.audience.contains(email.as_str()) => {
                format!("{}, {email}", share.audience)
            }
            (_, Some(share)) if email.is_some() => share.audience.clone(),
            (Some(email), _) => email.clone(),
            (None, _) => "quem tem o link".into(),
        };
        self.background(
            cx,
            move || {
                let html = nebula_io::share_html(&page, &assets);
                let mut drive = connected_drive()?;
                let file = previous.as_ref().map(|share| share.file_id.as_str());
                let (file_id, link) = nebula_sync::drive::share(
                    &mut drive,
                    file,
                    &page.title,
                    &html,
                    email.as_deref(),
                )?;
                Ok(PageShare {
                    file_id,
                    link,
                    audience,
                    shared_at: now_millis(),
                })
            },
            move |this, result, cx| {
                let error = match result {
                    Ok(share) => {
                        this.store.set_share(id, Some(&share)).ok();
                        cx.write_to_clipboard(ClipboardItem::new_string(share.link.clone()));
                        this.notify_user("Compartilhada; o link foi copiado", cx);
                        if let Some(panel) = this.share_panel(id) {
                            panel.share = Some(share);
                        }
                        None
                    }
                    Err(error) => Some(format!("Não foi possível compartilhar: {error:#}")),
                };
                if let Some(panel) = this.share_panel(id) {
                    panel.busy = false;
                    panel.error = error.map(SharedString::from);
                }
            },
        );
        cx.notify();
    }

    /// Apaga a cópia do Drive: os links param de funcionar.
    fn stop_sharing(&mut self, cx: &mut Context<Self>) {
        let Some(Dialog::Share(panel)) = &mut self.dialog else {
            return;
        };
        let (id, Some(share), false) = (panel.page, panel.share.clone(), panel.busy) else {
            return;
        };
        panel.busy = true;
        self.background(
            cx,
            move || connected_drive()?.delete(&share.file_id),
            move |this, result, cx| {
                if result.is_ok() {
                    this.store.set_share(id, None).ok();
                    this.notify_user("A página não está mais compartilhada", cx);
                }
                if let Some(panel) = this.share_panel(id) {
                    panel.busy = false;
                    match result {
                        Ok(()) => panel.share = None,
                        Err(error) => {
                            panel.error = Some(
                                format!("Não foi possível parar de compartilhar: {error:#}").into(),
                            )
                        }
                    }
                }
            },
        );
        cx.notify();
    }

    pub(crate) fn render_share(&self, panel: &SharePanel, cx: &mut Context<Self>) -> AnyElement {
        if !matches!(self.backup.drive, DriveStatus::Connected { .. }) {
            return v_flex()
                .gap_3()
                .items_start()
                .child(note(
                    "Para compartilhar, entre com a sua conta Google. A página vira um documento \
                     no seu Drive, que outras pessoas abrem no navegador.",
                ))
                .child(
                    Button::new("share-connect")
                        .primary()
                        .small()
                        .label("Abrir as conexões")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.close_dialog(window, cx);
                            this.open_settings_tab(SettingsTab::Connections, window, cx)
                        })),
                )
                .into_any_element();
        }
        let current = panel.share.clone().map(|share| {
            let link = share.link.clone();
            let page_link = share.link.clone();
            v_flex()
                .gap_2()
                .child(
                    div()
                        .text_sm()
                        .text_color(color(TEXT_SECONDARY))
                        .child(format!(
                            "Com {} · cópia de {}",
                            share.audience,
                            ago(share.shared_at, now_millis())
                        )),
                )
                .child(
                    h_flex()
                        .gap_2()
                        .child(
                            Button::new("share-copy")
                                .small()
                                .label("Copiar link")
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(link.clone()));
                                    this.notify_user("Link copiado", cx);
                                })),
                        )
                        .child(
                            Button::new("share-open")
                                .small()
                                .label("Abrir")
                                .on_click(move |_, _, cx| cx.open_url(&page_link)),
                        )
                        .child(
                            Button::new("share-stop")
                                .small()
                                .danger()
                                .label("Parar de compartilhar")
                                .on_click(cx.listener(|this, _, _, cx| this.stop_sharing(cx))),
                        ),
                )
        });
        v_flex()
            .gap_4()
            .child(note(
                "Cria uma cópia de leitura como documento no seu Google Drive. Mudanças feitas \
                 depois só aparecem quando você compartilhar de novo. As subpáginas não vão junto.",
            ))
            .children(current)
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .child(Input::new(&panel.email).id("share-email").small()),
                    )
                    .child(
                        Button::new("share-with")
                            .primary()
                            .small()
                            .label("Dar acesso")
                            .on_click(cx.listener(|this, _, _, cx| this.share_page(true, cx))),
                    ),
            )
            .child(
                h_flex().child(
                    Button::new("share-link")
                        .small()
                        .label("Qualquer pessoa com o link")
                        .on_click(cx.listener(|this, _, _, cx| this.share_page(false, cx))),
                ),
            )
            .when(panel.busy, |this| this.child(note("Falando com o Google…")))
            .children(panel.error.clone().map(problem))
            .into_any_element()
    }
}
