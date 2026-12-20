// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use gpui::Window;
use oxideterm_gpui_terminal::TerminalPane;
use oxideterm_workspace::PaneId;

use gpui::Entity;
use oxideterm_gpui_ide::workspace::ShellOpenError;
use oxideterm_ide_fs::NodeAgentIdeFileSystem;
use std::sync::Arc;
impl WorkspaceApp {
    pub(in crate::workspace) fn request_shell_ide(
        &mut self,
        pane_id: PaneId,
        pane: Entity<TerminalPane>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !pane.read(cx).can_open_shell_ide() {
            return;
        }
        let existing = self
            .ide_workspace
            .read(cx)
            .shell_surface_for_pane(pane_id)
            .map(|(tab, _)| tab);
        if let Some(tab) = existing {
            self.activate_shell_ide(tab, cx);
            return;
        }
        if self.ide_workspace.read(cx).shell_open_pending(pane_id) {
            return;
        }
        let Some(_) = self
            .tabs(cx)
            .iter()
            .find(|tab| {
                let mut ids = Vec::new();
                if let Some(root) = &tab.root_pane {
                    root.collect_pane_ids(&mut ids);
                }
                ids.contains(&pane_id)
            })
            .map(|tab| tab.id)
        else {
            return;
        };
        let fallback_cwd = self.pane_default_project_directory(pane_id, cx);
        let source_session = pane.read(cx).shared_session();
        let prompt = choice_dialog(
            self.tokens,
            ChoiceDialog {
                title: self.i18n.t("terminal.shell_ide.convert"),
                description: Some(self.i18n.t("terminal.shell_ide.confirm")),
                choices: vec![
                    self.i18n.t("terminal.shell_ide.commands"),
                    self.i18n.t("terminal.shell_ide.agent"),
                ],
                cancel: self.i18n.t("common.actions.cancel"),
                confirm: self.i18n.t("common.actions.confirm"),
            },
            window,
            cx,
        );
        let weak_pane = pane.downgrade();
        let opener = self.ide_workspace.read(cx).shell_opener();
        let (progress_tx, mut progress_rx) =
            tokio::sync::watch::channel(oxideterm_ide_fs::AgentInstallProgress::Checking);
        let labels = self.ide_labels();
        let progress_pane = weak_pane.clone();
        let progress_task = cx.spawn(async move |_weak, cx| {
            while progress_rx.changed().await.is_ok() {
                let status = labels.agent_install_status(*progress_rx.borrow_and_update());
                let Some(pane) = progress_pane.upgrade() else {
                    break;
                };
                pane.update(cx, |pane, cx| pane.set_shell_ide_progress(status, cx));
            }
        });
        let task = cx.spawn(async move |weak, cx| {
            // The startup task owns the progress observer, including prompt cancellation.
            let _progress_task = progress_task;
            let result = async {
                let access = match prompt.await {
                    Some(0) => oxideterm_ide_fs::RemoteAccess::Commands,
                    Some(1) => oxideterm_ide_fs::RemoteAccess::Agent,
                    _ => return Ok(None),
                };
                let acquisition = weak
                    .update(cx, |this, cx| {
                        let pane = weak_pane.upgrade().ok_or(ShellOpenError::Failed)?;
                        let current = this
                            .tab_host
                            .read(cx)
                            .panes()
                            .get(&pane_id)
                            .ok_or(ShellOpenError::Failed)?;
                        if current != &pane
                            || !pane.read(cx).can_open_shell_ide()
                            || !Arc::ptr_eq(&source_session, &pane.read(cx).shared_session())
                        {
                            return Err(ShellOpenError::Failed);
                        }
                        this.activate_shell_terminal(pane_id, cx);
                        pane.update(cx, |pane, cx| pane.set_shell_ide_preparing(true, cx));
                        let result = source_session
                            .lock()
                            .acquire_shell_channel()
                            .map_err(|_| ShellOpenError::Failed)?;
                        Ok(result)
                    })
                    .map_err(|_| ShellOpenError::Failed)??;
                let opened = opener
                    .open(
                        source_session,
                        acquisition,
                        access,
                        fallback_cwd,
                        progress_tx,
                    )
                    .await?;
                Ok::<_, ShellOpenError>(Some(opened))
            }
            .await;
            let _ = weak.update(cx, |this, cx| {
                if let Some(pane) = weak_pane.upgrade() {
                    pane.update(cx, |pane, cx| pane.set_shell_ide_preparing(false, cx));
                }
                this.ide_workspace.update(cx, |registry, _| {
                    registry.finish_shell_open(pane_id);
                });
                match result {
                    Ok(Some((fs, cwd))) => this.open_shell_ide_surface(fs, cwd, pane_id, cx),
                    Ok(None) => {}
                    Err(error) => this.push_command_palette_toast(
                        this.i18n.t("terminal.shell_ide.convert"),
                        Some(this.i18n.t(match error {
                            ShellOpenError::Unsupported => "terminal.shell_ide.requirements",
                            ShellOpenError::Failed => "terminal.shell_ide.failed",
                        })),
                        super::super::TerminalNoticeVariant::Error,
                        cx,
                    ),
                }
            });
        });
        self.ide_workspace.update(cx, |registry, _| {
            registry.track_shell_open(pane_id, task);
        });
    }

    fn open_shell_ide_surface(
        &mut self,
        fs: NodeAgentIdeFileSystem,
        cwd: String,
        pane_id: PaneId,
        cx: &mut Context<Self>,
    ) {
        if !self.tab_host.read(cx).panes().contains_key(&pane_id) {
            fs.close_all_ide_sessions();
            return;
        }
        let Some(id) = fs.terminal_session_id().map(str::to_owned) else {
            return;
        };
        let tab_id = self.alloc_tab_id(cx);
        let tokens = self.tokens;
        let labels = self.ide_labels();
        let settings = self.ide_runtime_settings();
        self.ide_workspace.update(cx, |registry, cx| {
            registry
                .create_shell_surface(tab_id, pane_id, fs, id, cwd, tokens, labels, settings, cx)
        });
        self.activate_shell_ide(tab_id, cx);
        cx.notify();
    }

    pub(in crate::workspace) fn guard_shell_ide_close(
        &mut self,
        tab_id: TabId,
        cx: &mut Context<Self>,
    ) -> bool {
        let mut panes = Vec::new();
        if let Some(root) = self
            .tab_by_id(tab_id, cx)
            .and_then(|tab| tab.root_pane.as_ref())
        {
            root.collect_pane_ids(&mut panes);
        }
        let surface_id = panes.into_iter().find_map(|pane| {
            self.ide_workspace
                .read(cx)
                .shell_surface_for_pane(pane)
                .map(|(id, _)| id)
        });
        let Some(surface_id) = surface_id else {
            return false;
        };
        self.activate_shell_ide(surface_id, cx);
        if let Some(surface) = self.ide_workspace.read(cx).surface(surface_id) {
            surface.update(cx, |surface, cx| surface.request_shell_return(cx));
        }
        true
    }

    fn activate_shell_ide(&mut self, surface_id: TabId, cx: &mut Context<Self>) {
        let pane = self.ide_workspace.read(cx).shell_source(surface_id);
        if let Some(pane) = pane {
            self.activate_shell_terminal(pane, cx);
        }
    }

    fn activate_shell_terminal(&mut self, pane: PaneId, cx: &mut Context<Self>) {
        let tab = self
            .tabs(cx)
            .iter()
            .find(|tab| {
                let mut ids = Vec::new();
                if let Some(root) = &tab.root_pane {
                    root.collect_pane_ids(&mut ids);
                }
                ids.contains(&pane)
            })
            .map(|tab| tab.id);
        if let Some(tab) = tab {
            self.tab_host.update(cx, |host, _| {
                host.set_active_pane(Some(tab), pane);
            });
            if !self.tab_host.read(cx).is_outside_main_window(tab) {
                self.set_main_window_active_tab(Some(tab), cx);
                self.needs_active_pane_focus = true;
            } else if let Some(handle) = self.tab_host.read(cx).detached_window_handle(tab) {
                let entity = cx.entity();
                cx.defer(move |cx| {
                    let _ = handle.update(cx, |_, window, cx| {
                        entity.update(cx, |this, cx| this.focus_tab_terminal(tab, window, cx));
                    });
                });
            }
            self.sync_ide_surface_mount(tab, cx);
        }
        cx.notify();
    }

    pub(super) fn finish_shell_ide_return(&mut self, surface_id: TabId, cx: &mut Context<Self>) {
        let source = self.ide_workspace.update(cx, |registry, cx| {
            registry.finish_shell_return(surface_id, cx)
        });
        if let Some(pane) = source {
            self.activate_shell_terminal(pane, cx);
        }
    }

    pub(in crate::workspace) fn release_shell_ide_for_pane(
        &mut self,
        pane: PaneId,
        cx: &mut Context<Self>,
    ) {
        self.ide_workspace
            .update(cx, |registry, cx| registry.release_shell_pane(pane, cx));
    }
}
