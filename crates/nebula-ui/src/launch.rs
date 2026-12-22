//! A view raiz da janela: abre o workspace ou, se não der, explica o problema
//! e oferece saídas que não perdem nada. Também troca o workspace por um backup.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use gpui_kit::{
    AnyElement, Context, Entity, IntoElement, ParentElement, Render, SharedString, Styled,
    Subscription, TestSupportExt as _, Window,
    component::{
        Sizable, TitleBar,
        button::{Button, ButtonVariants},
        h_flex, v_flex,
    },
    div,
    prelude::*,
    px,
};
use nebula_backup::{
    BackupFile, backup_dir, list_backups, list_safety_copies, restore_backup, set_aside,
};
use nebula_model::now_millis;
use nebula_storage::{AssetLibrary, Store};
use nebula_theme::{color, palette::*};

use crate::{
    backup::ago,
    workspace::{Workspace, WorkspaceEvent},
};

enum State {
    Ready {
        workspace: Entity<Workspace>,
        _subscription: Subscription,
    },
    Failed {
        error: SharedString,
        backups: Vec<BackupFile>,
    },
}

pub struct Launch {
    path: Option<PathBuf>,
    state: State,
}

impl Launch {
    /// Abre o workspace em `path`.
    pub fn new(path: Result<PathBuf>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let failed = |error: String| State::Failed {
            error: error.into(),
            backups: Vec::new(),
        };
        match path {
            Ok(path) => {
                let mut this = Self {
                    path: Some(path),
                    state: failed(String::new()),
                };
                this.open(false, window, cx);
                this
            }
            Err(error) => Self {
                path: None,
                state: failed(format!("{error:#}")),
            },
        }
    }

    /// `restored`: o arquivo acabou de ser trocado por um backup.
    fn open(&mut self, restored: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.path.clone() else {
            return;
        };
        let opened = (|| {
            let mut store = Store::open(&path)?;
            // Confere a árvore antes: um arquivo pela metade não pode virar um
            // workspace vazio, que seria gravado por cima.
            store.load_tree().context("lendo as páginas")?;
            if restored {
                crate::sync::pause_after_restore(&mut store)?;
            }
            anyhow::Ok(store)
        })();
        self.state = match opened {
            Ok(store) => {
                let assets = AssetLibrary::for_workspace(&path);
                let workspace = cx.new(|cx| Workspace::new(store, assets, window, cx));
                let subscription =
                    cx.subscribe_in(&workspace, window, |this, _, event, window, cx| {
                        let WorkspaceEvent::Restore(backup) = event;
                        this.restore(backup, window, cx);
                    });
                State::Ready {
                    workspace,
                    _subscription: subscription,
                }
            }
            Err(error) => {
                let folder = backup_dir(&path);
                let mut backups = list_backups(&folder);
                backups.extend(list_safety_copies(&folder));
                State::Failed {
                    error: format!("{error:#}").into(),
                    backups,
                }
            }
        };
        cx.notify();
    }

    fn restore(&mut self, backup: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.path.clone() else {
            return;
        };
        if let State::Ready { workspace, .. } = &self.state
            && !workspace.update(cx, |workspace, cx| workspace.release_store(cx))
        {
            return;
        }
        let result = restore_backup(&path, backup, &backup_dir(&path), now_millis());
        self.open(result.is_ok(), window, cx);
        if let State::Ready { workspace, .. } = &self.state {
            workspace.update(cx, |workspace, cx| match result {
                Ok(()) => workspace.notify_user("Backup restaurado", cx),
                Err(error) => {
                    workspace.save_error =
                        Some(format!("Não foi possível restaurar: {error:#}").into());
                    cx.notify();
                }
            });
        } else if let (State::Failed { error, .. }, Err(problem)) = (&mut self.state, result) {
            *error = format!("Não foi possível restaurar: {problem:#}").into();
        }
    }

    /// Guarda o arquivo que não abre na pasta de backups e começa outro.
    fn start_over(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.path.clone() else {
            return;
        };
        match set_aside(&path, &backup_dir(&path), now_millis()) {
            Ok(_) => self.open(false, window, cx),
            Err(problem) => {
                if let State::Failed { error, .. } = &mut self.state {
                    *error = format!("Não foi possível guardar o arquivo: {problem:#}").into();
                }
                cx.notify();
            }
        }
    }

    fn render_failure(
        &self,
        error: &SharedString,
        backups: &[BackupFile],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let now = now_millis();
        let rows: Vec<AnyElement> = backups
            .iter()
            .take(6)
            .enumerate()
            .map(|(index, backup)| {
                let path = backup.path.clone();
                h_flex()
                    .justify_between()
                    .text_sm()
                    .child(format!("Backup {}", ago(backup.created_at, now)))
                    .child(
                        Button::new(("launch-restore", index))
                            .small()
                            .label("Restaurar")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.restore(&path, window, cx)
                            })),
                    )
                    .into_any_element()
            })
            .collect();
        let folder = self
            .path
            .as_deref()
            .and_then(Path::parent)
            .map(Path::to_path_buf);
        v_flex()
            .size_full()
            .bg(color(BG_BASE))
            .text_color(color(TEXT_PRIMARY))
            .font_family(nebula_theme::UI_FONT)
            .child(TitleBar::new())
            .child(
                v_flex()
                    .id("launch-failed")
                    .test_support()
                    .flex_1()
                    .mx_auto()
                    .w_full()
                    .max_w(px(560.))
                    .justify_center()
                    .gap_5()
                    .px_6()
                    .child(div().text_xl().child("Não foi possível abrir suas páginas"))
                    .child(div().text_sm().text_color(color(TEXT_SECONDARY)).child(
                        "Nada foi apagado. Se o disco estava cheio ou o arquivo em uso, resolva \
                         isso e tente de novo. Senão, restaure um backup: o arquivo atual é \
                         guardado antes.",
                    ))
                    .child(
                        div()
                            .p_3()
                            .rounded_md()
                            .bg(color(BG_ELEVATED))
                            .text_xs()
                            .text_color(color(TEXT_MUTED))
                            .child(error.clone()),
                    )
                    .children(rows)
                    .child(
                        h_flex()
                            .flex_wrap()
                            .gap_2()
                            .child(
                                Button::new("launch-retry")
                                    .primary()
                                    .small()
                                    .label("Tentar de novo")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.open(false, window, cx)
                                    })),
                            )
                            .when_some(folder, |this, folder| {
                                this.child(
                                    Button::new("launch-folder")
                                        .small()
                                        .label("Abrir a pasta")
                                        .on_click(move |_, _, cx| cx.open_with_system(&folder)),
                                )
                                .child(
                                    Button::new("launch-new")
                                        .ghost()
                                        .small()
                                        .label("Guardar este arquivo e começar do zero")
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.start_over(window, cx)
                                        })),
                                )
                            }),
                    ),
            )
            .into_any_element()
    }
}

impl Render for Launch {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        match &self.state {
            State::Ready { workspace, .. } => workspace.clone().into_any_element(),
            State::Failed { error, backups } => self.render_failure(error, backups, cx),
        }
    }
}

impl Workspace {
    /// Grava o que falta e solta o arquivo, para ele poder ser trocado. `false`
    /// se não deu para gravar.
    fn release_store(&mut self, cx: &mut Context<Self>) -> bool {
        self.flush(cx);
        if !self.dirty_content.is_empty() {
            return false;
        }
        let Ok(memory) = Store::open_in_memory() else {
            return false;
        };
        self.store = memory;
        true
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::{TestAppContext, WindowHandle, base::Root, size, test::TestWindowExt as _};

    use super::*;

    fn launch(cx: &mut TestAppContext, path: &Path) -> (WindowHandle<Root>, Entity<Launch>) {
        cx.update(gpui_kit::init);
        cx.update(nebula_editor::init);
        let mut launch = None;
        let path = path.to_path_buf();
        let window = cx.open_window(size(px(1100.), px(760.)), |window, cx| {
            let view = cx.new(|cx| Launch::new(Ok(path), window, cx));
            launch = Some(view.clone());
            Root::new(view, window, cx)
        });
        (window, launch.unwrap())
    }

    fn titles(cx: &mut TestAppContext, launch: &Entity<Launch>) -> Vec<String> {
        launch.read_with(cx, |launch, cx| match &launch.state {
            State::Ready { workspace, .. } => {
                let tree = &workspace.read(cx).tree;
                tree.all().iter().map(|page| page.title.clone()).collect()
            }
            State::Failed { error, .. } => panic!("não abriu: {error}"),
        })
    }

    #[gpui_kit::test]
    async fn a_corrupt_file_shows_the_way_out_and_is_never_overwritten(cx: &mut TestAppContext) {
        let dir = std::env::temp_dir().join(format!("nebula-launch-{}", now_millis()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("workspace.nebula");
        {
            let mut store = Store::open(&path).unwrap();
            let mut tree = nebula_model::PageTree::default();
            let id = tree.create(None).unwrap();
            tree.rename(id, "Importante").unwrap();
            store.save_tree(&tree).unwrap();
        }
        nebula_backup::create_backup(&path, &backup_dir(&path), 1_797_863_405_000, 7).unwrap();
        std::fs::write(&path, b"estragado").unwrap();

        let (window, launch) = launch(cx, &path);
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            assert!(window.find("launch-failed").visible());
        })
        .unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"estragado");
        cx.update_window(window.into(), |_, window, cx| {
            window.click(("launch-restore", 0usize), cx);
            window.render_frame(cx);
        })
        .unwrap();
        cx.run_until_parked();
        assert_eq!(titles(cx, &launch), ["Importante"]);

        // Restaurar pelas configurações também passa por aqui.
        let backup = list_backups(&backup_dir(&path)).remove(0).path;
        cx.update_window(window.into(), |_, window, cx| {
            launch.update(cx, |launch, cx| {
                let State::Ready { workspace, .. } = &launch.state else {
                    panic!()
                };
                workspace.update(cx, |workspace, cx| {
                    let id = workspace.tree.all()[0].id;
                    workspace.tree.rename(id, "Mudou").unwrap();
                    workspace.changed(cx);
                });
                launch.restore(&backup, window, cx);
            });
            window.render_frame(cx);
        })
        .unwrap();
        cx.run_until_parked();
        assert_eq!(titles(cx, &launch), ["Importante"]);
        let copies = list_safety_copies(&backup_dir(&path));
        let kept = Store::open(&copies[0].path).unwrap().load_tree().unwrap();
        assert_eq!(kept.all()[0].title, "Mudou");
        std::fs::remove_dir_all(&dir).ok();
    }
}
