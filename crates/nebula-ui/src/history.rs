//! Histórico de versões das páginas. Uma versão é um ponto do documento Loro,
//! que já guarda todas as edições: custa poucos bytes.
//!
//! Entra uma versão no começo de cada leva de edições (no máximo uma a cada
//! [`EVERY`]) e antes de mudanças grandes: IA, sincronização e restauração.

use gpui_kit::{
    AnyElement, Context, IntoElement, ParentElement, SharedString, Styled, TestSupportExt as _,
    Window,
    component::{
        Sizable,
        button::{Button, ButtonVariants},
        h_flex, v_flex,
    },
    div,
    prelude::*,
    px,
};
use nebula_model::{PageId, markdown::to_markdown, now_millis};
use nebula_storage::PageVersion;
use nebula_theme::{color, palette::*};

use crate::{
    backup::ago,
    dialog::{Dialog, note, text_box},
    workspace::Workspace,
};

/// Intervalo mínimo entre versões automáticas.
const EVERY: i64 = 10 * 60 * 1000;

pub(crate) struct HistoryPanel {
    page: PageId,
    versions: Vec<PageVersion>,
    selected: usize,
    preview: SharedString,
}

impl Workspace {
    /// Antes de gravar uma edição: guarda como a página estava, se já faz
    /// tempo desde a última versão.
    pub(crate) fn record_version(&mut self, id: PageId, _cx: &mut Context<Self>) {
        let now = now_millis();
        let Some(open) = self.editors.get_mut(&id) else {
            return;
        };
        if open.recorded_at.is_some_and(|at| now - at < EVERY) {
            return;
        }
        // Página que ainda não foi gravada não tem um "antes".
        let Ok(Some(saved_at)) = self.store.content_updated_at(id) else {
            return;
        };
        open.recorded_at = Some(now);
        self.store
            .add_version(id, saved_at, "Editada", &open.saved_version)
            .ok();
    }

    /// Guarda a página como está agora, antes de uma mudança grande.
    pub(crate) fn keep_version(&mut self, id: PageId, reason: &str, cx: &mut Context<Self>) {
        let Some(open) = self.editors.get(&id) else {
            return;
        };
        let version = open.editor.read(cx).doc().version();
        self.store
            .add_version(id, now_millis(), reason, &version)
            .ok();
    }

    pub(crate) fn open_history(&mut self, id: PageId, window: &mut Window, cx: &mut Context<Self>) {
        self.open_page(id, window, cx);
        self.flush(cx);
        let versions = self.store.versions(id).unwrap_or_default();
        let panel = HistoryPanel {
            page: id,
            versions,
            selected: 0,
            preview: SharedString::default(),
        };
        self.show_dialog(Dialog::History(panel), window, cx);
        self.select_version(0, cx);
    }

    fn select_version(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(Dialog::History(panel)) = &mut self.dialog else {
            return;
        };
        let (Some(version), Some(open)) =
            (panel.versions.get(index), self.editors.get(&panel.page))
        else {
            return;
        };
        panel.selected = index;
        panel.preview = match open.editor.read(cx).doc().at_version(&version.version) {
            Ok(doc) if doc.plain_text().trim().is_empty() => "(página vazia)".into(),
            Ok(doc) => to_markdown(&doc.blocks()).into(),
            Err(error) => format!("Não foi possível ler esta versão: {error}").into(),
        };
        cx.notify();
    }

    pub(crate) fn restore_selected_version(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Dialog::History(panel)) = &self.dialog else {
            return;
        };
        let Some(version) = panel.versions.get(panel.selected).cloned() else {
            return;
        };
        let page = panel.page;
        self.keep_version(page, "Antes de restaurar", cx);
        if let Some(open) = self.editors.get(&page) {
            let editor = open.editor.clone();
            let restored = editor.update(cx, |editor, cx| {
                editor.restore_version(&version.version, window, cx)
            });
            match restored {
                Ok(()) => self.notify_user("Versão restaurada", cx),
                Err(error) => {
                    self.save_error = Some(format!("Não foi possível restaurar: {error}").into())
                }
            }
        }
        self.close_dialog(window, cx);
    }

    pub(crate) fn render_history(
        &self,
        panel: &HistoryPanel,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if panel.versions.is_empty() {
            return note(
                "Ainda não há versões. O Nebula guarda uma quando você edita uma página que já \
                 existia, e antes de mudanças da IA ou da sincronização.",
            );
        }
        let now = now_millis();
        let rows: Vec<AnyElement> = panel
            .versions
            .iter()
            .enumerate()
            .map(|(index, version)| {
                v_flex()
                    .id(("version", index))
                    .test_support()
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .cursor_pointer()
                    .when(index == panel.selected, |this| this.bg(color(BG_HOVER)))
                    .hover(|style| style.bg(color(BG_HOVER)))
                    .on_click(cx.listener(move |this, _, _, cx| this.select_version(index, cx)))
                    .child(div().text_sm().child(ago(version.saved_at, now)))
                    .child(note(version.reason.clone()))
                    .into_any_element()
            })
            .collect();
        v_flex()
            .gap_4()
            .child(
                h_flex()
                    .items_start()
                    .gap_4()
                    .child(
                        div()
                            .id("versions")
                            .w(px(180.))
                            .flex_none()
                            .max_h(px(420.))
                            .overflow_y_scroll()
                            .children(rows),
                    )
                    .child(div().flex_1().min_w_0().child(text_box(
                        "version-preview",
                        panel.preview.clone(),
                        420.,
                    ))),
            )
            .child(
                h_flex()
                    .justify_between()
                    .child(note("A versão atual também fica guardada"))
                    .child(
                        Button::new("restore-version")
                            .primary()
                            .small()
                            .label("Restaurar esta versão")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.restore_selected_version(window, cx)
                            })),
                    ),
            )
            .into_any_element()
    }
}
