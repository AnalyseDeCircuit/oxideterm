// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

mod shell_ide;
use super::{TabId, WorkspaceApp, tabs::TabRemovalTransition};
use gpui::{AnyElement, App, Context, IntoElement, div};
pub(super) use oxideterm_gpui_ide::workspace::{
    IdeSurfaceCloseReason, IdeWorkspaceEntity, IdeWorkspaceEvent, node_agent_mode_from_settings,
};
use oxideterm_gpui_ide::{
    IdeLabels, IdeRuntimeSettings, IdeSurface, workspace::ExistingReconnectRestore,
};
use oxideterm_gpui_ui::choice_dialog::{ChoiceDialog, choice_dialog};
use oxideterm_ssh::{NodeId, ReconnectIdeSnapshot};
use oxideterm_workspace::{Tab, TabKind, TabTitleSource};
use std::time::SystemTime;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum IdeReconnectRestoreStatus {
    Skipped,
    Pending,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum IdeOpenIntent {
    ActivateOrCreate,
    ChooseFolder,
}

impl IdeOpenIntent {
    fn reopens_folder_picker(self) -> bool {
        self == Self::ChooseFolder
    }
}

impl WorkspaceApp {
    pub(in crate::workspace) fn editor_search_labels(
        &self,
    ) -> oxideterm_gpui_editor::EditorSearchLabels {
        IdeLabels::editor_search_labels(&self.i18n)
    }
    pub(in crate::workspace) fn sync_ide_surface_mount(&mut self, tab_id: TabId, cx: &mut App) {
        let mut pages = Vec::new();
        let mut panes = Vec::new();
        if let Some(root) = self
            .tab_by_id(tab_id, cx)
            .and_then(|tab| tab.root_pane.as_ref())
        {
            root.collect_page_ids(&mut pages);
            root.collect_pane_ids(&mut panes);
        }
        for page in pages {
            self.sync_ide_surface_mount(page, cx);
        }

        let (outside_main_window, detached_window_open) = {
            let tab_host = self.tab_host.read(cx);
            (
                tab_host.is_outside_main_window(tab_host.container_tab_id(tab_id)),
                tab_host.is_detached(tab_id),
            )
        };
        let visible = self.tab_host.read(cx).surface_is_visible(tab_id);
        self.ide_workspace.update(cx, |workspace, cx| {
            workspace.mount_tab(
                tab_id,
                panes,
                visible,
                outside_main_window,
                detached_window_open,
                cx,
            )
        });
    }
    pub(super) fn open_ide_folder_picker_tab(
        &mut self,
        node_id: NodeId,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        let initial_path = self
            .ssh_node_default_project_directory(&node_id)
            .or_else(|| self.active_ssh_terminal_cwd_path_for_node(&node_id, cx));
        self.choose_ide_access(
            node_id,
            initial_path,
            IdeOpenIntent::ActivateOrCreate,
            window,
            cx,
        );
    }

    pub(in crate::workspace) fn open_ide_folder_picker_tab_at_path(
        &mut self,
        node_id: NodeId,
        path: String,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        let initial_path = (!path.trim().is_empty()).then_some(path);
        self.choose_ide_access(
            node_id,
            initial_path,
            IdeOpenIntent::ChooseFolder,
            window,
            cx,
        );
    }

    fn choose_ide_access(
        &mut self,
        node_id: NodeId,
        initial_path: Option<String>,
        intent: IdeOpenIntent,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        if !self.node_allows_ide(&node_id) {
            return;
        }
        if self.ide_workspace.read(cx).tab_for_node(&node_id).is_some() {
            self.open_ide_folder_picker_tab_with_initial_path(
                node_id,
                initial_path,
                intent,
                None,
                cx,
            );
            return;
        }
        let labels = self.ide_labels();
        let prompt = self.ide_workspace.update(cx, |workspace, cx| {
            workspace.choose_access(node_id.clone(), self.tokens, labels, window, cx)
        });
        cx.spawn(async move |weak, cx| {
            let Some(access) = prompt.await else {
                return;
            };
            let _ = weak.update(cx, |this, cx| {
                if this.ssh_nodes.contains_key(&node_id) {
                    this.open_ide_folder_picker_tab_with_initial_path(
                        node_id,
                        initial_path,
                        intent,
                        Some(access),
                        cx,
                    );
                }
            });
        })
        .detach();
    }

    fn open_ide_folder_picker_tab_with_initial_path(
        &mut self,
        node_id: NodeId,
        initial_path_override: Option<String>,
        intent: IdeOpenIntent,
        access: Option<oxideterm_ide_fs::RemoteAccess>,
        cx: &mut Context<Self>,
    ) {
        if !self.node_allows_ide(&node_id) {
            return;
        }
        let title = self
            .ssh_nodes
            .get(&node_id)
            .map(|node| node.title.clone())
            .unwrap_or_else(|| node_id.0.clone());
        let existing_tab_id = self.ide_workspace.read(cx).tab_for_node(&node_id);
        let tab_id = if let Some(tab_id) = existing_tab_id {
            if intent.reopens_folder_picker()
                && let Some(surface) = self.ide_workspace.read(cx).surface(tab_id)
            {
                // Explicit folder-selection actions may replace the workspace,
                // while the node sidebar entry only activates its existing tab.
                surface.update(cx, |surface: &mut IdeSurface, cx| {
                    let initial_path = initial_path_override.clone().unwrap_or_else(|| {
                        surface
                            .project_root_path()
                            .unwrap_or_else(|| "/".to_string())
                    });
                    surface.open_remote_folder_picker_for_node(node_id.0.clone(), initial_path, cx);
                });
            }
            tab_id
        } else {
            let tab_id = self.alloc_tab_id(cx);
            let tokens = self.tokens;
            let labels = self.ide_labels();
            let runtime_settings = self.ide_runtime_settings();
            let initial_path = initial_path_override.unwrap_or_else(|| "/".to_string());

            // Tab insertion selects it immediately and delivers its first mount to the surface.
            self.ide_workspace.update(cx, |workspace, cx| {
                workspace.create_folder_picker_surface(
                    tab_id,
                    node_id.clone(),
                    initial_path,
                    access,
                    tokens,
                    labels,
                    runtime_settings,
                    cx,
                );
            });
            self.insert_tab(
                Tab {
                    id: tab_id,
                    kind: TabKind::Ide,
                    title,
                    title_source: TabTitleSource::Static,
                    root_pane: None,
                    active_pane_id: None,
                },
                cx,
            );
            tab_id
        };

        if self.focus_detached_tab_window(tab_id, cx) {
            return;
        }
        if !self
            .tab_host
            .read(cx)
            .is_outside_main_window(self.tab_host.read(cx).container_tab_id(tab_id))
        {
            self.set_main_window_active_tab(Some(tab_id), cx);
            self.active_surface = oxideterm_gpui_settings_view::ActiveSurface::Terminal;
        }
        self.active_ssh_node_id = Some(node_id.clone());
        self.expanded_ssh_nodes.insert(node_id.clone());
        // The chosen backend consumes the existing node without creating a terminal.
        cx.notify();
    }

    pub(super) fn ide_snapshot_for_nodes(
        &mut self,
        node_ids: &[NodeId],
        cx: &mut Context<Self>,
    ) -> Vec<(u64, ReconnectIdeSnapshot)> {
        self.ide_workspace.update(cx, |workspace, cx| {
            workspace.reconnect_snapshot_for_nodes(node_ids, cx)
        })
    }

    pub(super) fn restore_ide_for_reconnect(
        &mut self,
        node_id: &NodeId,
        cx: &mut Context<Self>,
    ) -> IdeReconnectRestoreStatus {
        if let Some(job) = self.workspace_runtime.read(cx).recovery_job(node_id)
            && !job.snapshot.ide_projects.is_empty()
        {
            if !self.node_allows_ide(node_id) {
                return IdeReconnectRestoreStatus::Skipped;
            }
            let mut pending = false;
            for (tab, snapshot) in &job.snapshot.ide_projects {
                if snapshot.connection_id != node_id.0 {
                    continue;
                }
                let token = format!("{}:{tab}", job.job_id);
                if self.ide_workspace.update(cx, |workspace, cx| {
                    workspace.restore_captured_project(*tab, token.clone(), snapshot.clone(), cx)
                }) {
                    self.workspace_runtime
                        .update(cx, |runtime, _| runtime.await_project(node_id, *tab, token));
                    pending = true;
                }
            }
            return if pending {
                IdeReconnectRestoreStatus::Pending
            } else {
                IdeReconnectRestoreStatus::Skipped
            };
        }
        let Some((ide_snapshot, snapshot_at)) = self
            .workspace_runtime
            .read(cx)
            .reconnect_ide_snapshot(node_id)
        else {
            return IdeReconnectRestoreStatus::Skipped;
        };
        let target_node_id = NodeId::new(ide_snapshot.connection_id.clone());
        if !self.ssh_nodes.contains_key(&target_node_id) || !self.node_allows_ide(&target_node_id) {
            return IdeReconnectRestoreStatus::Skipped;
        }
        // Tauri's reconnect phase restores the IDE after SFTP has been brought
        // back. Re-open through the same node-first IDE owner so the restored
        // surface consumes NodeRouter/SFTP directly rather than a terminal pane.
        self.open_ide_tab_with_reconnect_snapshot(
            node_id.clone(),
            target_node_id,
            ide_snapshot,
            snapshot_at,
            cx,
        )
    }

    fn open_ide_tab_with_reconnect_snapshot(
        &mut self,
        reconnect_node_id: NodeId,
        target_node_id: NodeId,
        ide_snapshot: ReconnectIdeSnapshot,
        snapshot_at: Option<SystemTime>,
        cx: &mut Context<Self>,
    ) -> IdeReconnectRestoreStatus {
        if !self.node_allows_ide(&target_node_id) {
            return IdeReconnectRestoreStatus::Skipped;
        }
        let title = self
            .ssh_nodes
            .get(&target_node_id)
            .map(|node| node.title.clone())
            .unwrap_or_else(|| target_node_id.0.clone());
        let restore = self.ide_workspace.update(cx, |workspace, cx| {
            workspace.restore_existing_for_reconnect(
                &reconnect_node_id,
                &target_node_id,
                ide_snapshot,
                snapshot_at,
                cx,
            )
        });
        self.invalidate_tab_affinities(cx);
        let tab_id = match restore {
            ExistingReconnectRestore::Suppressed | ExistingReconnectRestore::Failed => {
                return IdeReconnectRestoreStatus::Skipped;
            }
            ExistingReconnectRestore::Restored { tab_id, .. } => tab_id,
            ExistingReconnectRestore::Missing(ide_snapshot) => {
                let tab_id = self.alloc_tab_id(cx);
                let tokens = self.tokens;
                let labels = self.ide_labels();
                let runtime_settings = self.ide_runtime_settings();
                let restored = self.ide_workspace.update(cx, |workspace, cx| {
                    workspace.create_reconnect_surface(
                        tab_id,
                        &reconnect_node_id,
                        target_node_id.clone(),
                        ide_snapshot,
                        tokens,
                        labels,
                        runtime_settings,
                        cx,
                    )
                });
                if !restored {
                    return IdeReconnectRestoreStatus::Skipped;
                }

                self.insert_tab(
                    Tab {
                        id: tab_id,
                        kind: TabKind::Ide,
                        title,
                        title_source: TabTitleSource::Static,
                        root_pane: None,
                        active_pane_id: None,
                    },
                    cx,
                );
                tab_id
            }
        };

        if !self
            .tab_host
            .read(cx)
            .is_outside_main_window(self.tab_host.read(cx).container_tab_id(tab_id))
        {
            self.set_main_window_active_tab(Some(tab_id), cx);
            self.active_surface = oxideterm_gpui_settings_view::ActiveSurface::Terminal;
        }
        self.active_ssh_node_id = Some(target_node_id.clone());
        self.expanded_ssh_nodes.insert(target_node_id.clone());
        // Existing IDE surfaces do not emit SurfaceOpened during reconnect.
        // Re-register only after the real surface has restored its new node owner.
        self.register_ai_runtime_ide_surface_owner(tab_id, &target_node_id, cx);
        cx.notify();
        IdeReconnectRestoreStatus::Pending
    }

    pub(super) fn mark_ide_interrupted_for_node(
        &mut self,
        node_id: &NodeId,
        cx: &mut Context<Self>,
    ) {
        self.ide_workspace.update(cx, |workspace, cx| {
            workspace.mark_connection_interrupted(node_id, cx);
        });
    }

    pub(super) fn release_ide_runtime_for_saved_connection(
        &mut self,
        saved_connection_id: &str,
        cx: &mut Context<Self>,
    ) {
        let affected_nodes = self
            .ssh_nodes
            .iter()
            .filter_map(|(node_id, node)| {
                (node.saved_connection_id.as_deref() == Some(saved_connection_id))
                    .then_some(node_id.clone())
            })
            .collect::<Vec<_>>();

        // Tauri removeNode closes node-scoped IDE tabs, while delete_connection
        // removes persisted owner data. Native can still have open GPUI IDE
        // surfaces for the saved node, so at minimum invalidate their remote
        // runtime and release NodeRouter consumers before the owner disappears.
        for node_id in &affected_nodes {
            self.mark_ide_interrupted_for_node(node_id, cx);
        }
        self.saved_ssh_nodes.remove(saved_connection_id);
    }

    pub(super) fn render_ide_surface(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(tab_id) = self.active_content_tab_id(cx) else {
            return div().into_any_element();
        };
        self.render_ide_surface_for_tab(tab_id, cx)
    }

    pub(super) fn render_ide_surface_for_tab(
        &self,
        tab_id: TabId,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.ide_workspace
            .read(cx)
            .surface(tab_id)
            .map(IntoElement::into_any_element)
            .unwrap_or_else(|| div().into_any_element())
    }

    pub(super) fn copy_active_ide_selection(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(surface) = self.active_ide_surface(cx) else {
            return false;
        };
        surface.update(cx, |surface, cx| surface.copy_active_editor_selection(cx))
    }

    pub(super) fn cut_active_ide_selection(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(surface) = self.active_ide_surface(cx) else {
            return false;
        };
        surface.update(cx, |surface, cx| surface.cut_active_editor_selection(cx))
    }

    pub(super) fn paste_into_active_ide_editor(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(surface) = self.active_ide_surface(cx) else {
            return false;
        };
        surface.update(cx, |surface, cx| surface.paste_into_active_editor(cx))
    }

    pub(super) fn open_active_ide_search(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(surface) = self.active_ide_surface(cx) else {
            return false;
        };
        surface.update(cx, |surface, cx| surface.open_active_editor_search(cx))
    }

    pub(super) fn select_next_active_ide_search_match(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(surface) = self.active_ide_surface(cx) else {
            return false;
        };
        surface.update(cx, |surface, cx| {
            surface.select_next_active_editor_search_match(cx)
        })
    }

    pub(super) fn select_previous_active_ide_search_match(
        &mut self,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(surface) = self.active_ide_surface(cx) else {
            return false;
        };
        surface.update(cx, |surface, cx| {
            surface.select_previous_active_editor_search_match(cx)
        })
    }

    pub(in crate::workspace) fn handle_ide_modal_edit_action(
        &mut self,
        key: &str,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.ide_modal_owns_input(cx) {
            return false;
        }
        if let Some(surface) = self.active_ide_surface(cx) {
            let event = gpui::KeyDownEvent {
                keystroke: gpui::Keystroke {
                    modifiers: gpui::Modifiers {
                        control: true,
                        ..Default::default()
                    },
                    key: key.into(),
                    key_char: None,
                },
                is_held: false,
                prefer_character_input: false,
            };
            surface.update(cx, |surface, cx| {
                surface.handle_modal_key(&event, window, cx);
            });
        }
        true
    }

    pub(in crate::workspace) fn active_ide_surface(
        &self,
        cx: &App,
    ) -> Option<gpui::Entity<IdeSurface>> {
        if let Some(pane) = self.active_pane_id(cx)
            && let Some((_, surface)) = self.ide_workspace.read(cx).shell_surface_for_pane(pane)
        {
            return Some(surface);
        }
        let tab_id = self.active_content_tab_id(cx)?;
        let tab = self.tabs(cx).iter().find(|tab| tab.id == tab_id)?;
        (tab.kind == TabKind::Ide)
            .then(|| self.ide_workspace.read(cx).surface(tab_id))
            .flatten()
    }

    fn ide_labels(&self) -> IdeLabels {
        IdeLabels::localized(&self.i18n)
    }

    pub(super) fn ide_runtime_settings(&self) -> IdeRuntimeSettings {
        IdeRuntimeSettings::from_settings(
            self.settings_store.settings(),
            self.background_surface_active("ide"),
        )
    }
    pub(super) fn apply_ide_runtime_settings_to_surfaces(&mut self, cx: &mut Context<Self>) {
        let tokens = self.tokens;
        let runtime_settings = self.ide_runtime_settings();
        self.ide_workspace.update(cx, |workspace, cx| {
            workspace.apply_runtime_settings(tokens, runtime_settings, cx);
        });
    }

    pub(super) fn handle_ide_workspace_event(
        &mut self,
        event: &IdeWorkspaceEvent,
        cx: &mut Context<Self>,
    ) {
        match event {
            IdeWorkspaceEvent::ShellReturnReady { tab_id, failed } => {
                self.finish_shell_ide_return(*tab_id, cx);
                if *failed {
                    self.push_command_palette_toast(
                        self.i18n.t("terminal.shell_ide.convert"),
                        Some(self.i18n.t("terminal.shell_ide.failed")),
                        super::TerminalNoticeVariant::Error,
                        cx,
                    );
                }
            }
            IdeWorkspaceEvent::SurfaceOpened { tab_id, node_id } => {
                self.register_ai_runtime_ide_surface_owner(*tab_id, node_id, cx);
            }
            IdeWorkspaceEvent::SurfaceClosed { tab_id } => {
                if let Some(token) = self
                    .workspace_runtime
                    .read(cx)
                    .closed_project_token(tab_id.0)
                    && let Some((node, _, true)) = self
                        .workspace_runtime
                        .update(cx, |runtime, _| runtime.finish_project(&token, None))
                {
                    self.complete_pending_ide_reconnect_restore(
                        &node,
                        oxideterm_ssh::PhaseResult::Skipped,
                        "IDE surface closed".into(),
                        cx,
                    );
                }
                self.ai
                    .authority
                    .update(cx, |runtime, _cx| runtime.revoke_ide_surface(*tab_id));
            }
            IdeWorkspaceEvent::TransientSurfaceClosed { tab_id } => {
                self.close_transient_ide_tab_after_folder_cancel(*tab_id, cx);
            }
            IdeWorkspaceEvent::OpenSqliteSnapshot {
                node_id,
                snapshot_dir,
                local_path,
                file_name,
                is_shell_ide,
            } => {
                self.open_ide_sqlite_snapshot_active_window(
                    node_id,
                    snapshot_dir.clone(),
                    local_path.clone(),
                    file_name.clone(),
                    *is_shell_ide,
                    cx,
                );
            }
            IdeWorkspaceEvent::ReconnectRestoreCompleted {
                reconnect_node_id,
                result,
                message,
            } => {
                let ok = *result == oxideterm_ssh::PhaseResult::Ok;
                let completed = self.workspace_runtime.update(cx, |runtime, _| {
                    runtime.finish_project(&reconnect_node_id.0, Some(ok))
                });
                if let Some((node, tab, last)) = completed {
                    if ok
                        && self.ide_workspace.read(cx).node_for_tab(TabId(tab)) == Some(&node)
                        && self.node_allows_ide(&node)
                    {
                        self.register_ai_runtime_ide_surface_owner(TabId(tab), &node, cx);
                    }
                    if !last {
                        return;
                    }
                    self.complete_pending_ide_reconnect_restore(
                        &node,
                        *result,
                        "IDE restore finished".into(),
                        cx,
                    );
                } else if self
                    .workspace_runtime
                    .read(cx)
                    .recovery_job(reconnect_node_id)
                    .is_some_and(|job| {
                        job.status == oxideterm_ssh::ReconnectPhase::RestoreIde
                            && job.snapshot.ide_projects.is_empty()
                    })
                {
                    self.complete_pending_ide_reconnect_restore(
                        reconnect_node_id,
                        *result,
                        message.clone(),
                        cx,
                    );
                }
            }
        }
    }

    fn register_ai_runtime_ide_surface_owner(
        &mut self,
        tab_id: TabId,
        node_id: &NodeId,
        cx: &mut Context<Self>,
    ) {
        let label = self
            .tabs(cx)
            .iter()
            .find(|tab| tab.id == tab_id)
            .map(|tab| tab.title.clone())
            .unwrap_or_else(|| "IDE workspace".to_string());
        let resource_ref = self.ssh_nodes.get(node_id).and_then(|node| {
            node.saved_connection_id.as_ref().and_then(|connection_id| {
                oxideterm_ai::StableResourceRef::new(
                    oxideterm_ai::StableResourceKind::SavedConnection,
                    connection_id.clone(),
                    Some(label.clone()),
                )
                .ok()
            })
        });
        self.ai.authority.update(cx, |runtime, _cx| {
            runtime.register_ide_surface(tab_id, node_id.clone(), label, resource_ref);
        });
    }

    fn close_transient_ide_tab_after_folder_cancel(
        &mut self,
        tab_id: oxideterm_workspace::TabId,
        cx: &mut Context<Self>,
    ) {
        let Some(index) = self.tabs(cx).iter().position(|tab| tab.id == tab_id) else {
            return;
        };
        let Some(TabRemovalTransition {
            mount_cleanup,
            previous_active_tab_id,
            next_active_tab_id,
            ..
        }) = self
            .tab_host
            .update(cx, |tab_host, _cx| tab_host.remove_tab_at(index))
        else {
            return;
        };
        self.apply_tab_mount_cleanup(mount_cleanup, None, cx);

        if previous_active_tab_id != next_active_tab_id {
            // Picker cancellation is not a user project-close action. Pick the
            // nearest visible tab without recording an IDE last-closed marker,
            // so reconnect restore remains governed only by real project tabs.
            self.apply_main_window_active_tab_change(
                previous_active_tab_id,
                next_active_tab_id,
                cx,
            );
        }

        self.sync_collapsed_workspace_tabs(cx);
        self.sync_active_tab_surface(cx);
        cx.notify();
    }
}
