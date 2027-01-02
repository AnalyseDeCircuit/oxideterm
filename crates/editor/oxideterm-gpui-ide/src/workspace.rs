// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    IdeAiContextSnapshot, IdeLabels, IdeModalLayer, IdePluginSnapshot, IdePreviewBridge,
    IdeRuntimeSettings, IdeSurface, IdeSurfaceEvent, IdeSurfaceMount, NodeAgentMode,
};
use gpui::{App, AppContext, Context, Entity, EventEmitter, Subscription};
use oxideterm_ide_fs::NodeAgentIdeFileSystem;
use oxideterm_settings::{IdeAgentMode, PersistedSettings};
use oxideterm_ssh::{NodeId, PhaseResult, ReconnectIdeSnapshot};
use oxideterm_workspace::{PaneId, TabId};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    sync::Arc,
    time::SystemTime,
};
mod access;
mod shell;
pub use shell::{ShellOpenError, ShellOpener};
#[cfg(test)]
mod tests;

/// Cross-workspace IDE effects that require settings, tabs, or reconnect coordination.
pub enum IdeWorkspaceEvent {
    ShellReturnReady {
        tab_id: TabId,
        failed: bool,
    },
    SurfaceOpened {
        tab_id: TabId,
        node_id: NodeId,
    },
    SurfaceClosed {
        tab_id: TabId,
    },
    TransientSurfaceClosed {
        tab_id: TabId,
    },
    OpenSqliteSnapshot {
        node_id: NodeId,
        snapshot_dir: oxideterm_ide_fs::IdeSqliteSnapshotDir,
        local_path: std::path::PathBuf,
        file_name: String,
        is_shell_ide: bool,
    },
    ReconnectRestoreCompleted {
        reconnect_node_id: NodeId,
        result: PhaseResult,
        message: String,
    },
}

impl EventEmitter<IdeWorkspaceEvent> for IdeWorkspaceEntity {}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IdeSurfaceCloseReason {
    UserProjectClose,
    TransientFolderPickerCancel,
}

struct IdeSurfaceEntry {
    modal: Entity<IdeModalLayer>,
    node_id: NodeId,
    surface: Entity<IdeSurface>,
    _subscription: Subscription,
}

pub struct IdeWorkspaceTargetSnapshot {
    pub tab_id: TabId,
    pub node_id: NodeId,
    pub project_root_path: Option<String>,
    pub project_name: Option<String>,
    pub active_editor_tab_id: Option<String>,
}

pub enum ExistingReconnectRestore {
    Suppressed,
    Missing(ReconnectIdeSnapshot),
    Restored {
        tab_id: TabId,
        same_project_was_open: bool,
    },
    Failed,
}

/// Owns the IDE surface registry, node index, subscriptions, and reconnect-close history.
///
/// The registry deliberately does not own tabs, settings persistence, windows, or SSH transport.
/// Each `IdeSurface` retains its own node consumer and mount lifecycle, so removing one entry only
/// releases that surface owner and cannot disconnect a shared node or another IDE consumer.
pub struct IdeWorkspaceEntity {
    shell_sources: HashMap<TabId, oxideterm_workspace::PaneId>,
    shell_open_tasks: HashMap<oxideterm_workspace::PaneId, gpui::Task<()>>,
    fs: NodeAgentIdeFileSystem,
    automation_fs: NodeAgentIdeFileSystem,
    backend_runtime: Arc<tokio::runtime::Runtime>,
    preview_bridge: Option<IdePreviewBridge>,
    surfaces_by_tab: BTreeMap<u64, IdeSurfaceEntry>,
    tabs_by_node: HashMap<NodeId, BTreeSet<u64>>,
    last_closed_at_by_node: HashMap<NodeId, SystemTime>,
    reconnect_access_by_node: HashMap<NodeId, oxideterm_ide_fs::RemoteAccess>,
}

impl IdeWorkspaceEntity {
    pub fn modal_for_surface(&self, surface: &Entity<IdeSurface>) -> Option<Entity<IdeModalLayer>> {
        self.surfaces_by_tab
            .values()
            .find(|entry| entry.surface == *surface)
            .map(|entry| entry.modal.clone())
    }

    #[cfg(not(target_family = "wasm"))]
    pub fn has_unsaved_changes(&self, cx: &mut App) -> bool {
        self.surfaces_by_tab.values().any(|entry| {
            entry
                .surface
                .update(cx, |surface, cx| surface.has_unsaved_changes(cx))
        })
    }

    #[cfg(not(target_family = "wasm"))]
    pub fn release_sessions(&self, cx: &mut App) {
        for entry in self.surfaces_by_tab.values() {
            entry
                .surface
                .update(cx, |surface, cx| surface.release_remote_session(cx));
        }
    }

    pub fn open_project_count(&self, cx: &App) -> usize {
        // Count actual project owners, including inline and detached surfaces, rather than AI consumers.
        self.surfaces_by_tab
            .values()
            .filter(|entry| entry.surface.read(cx).has_open_project())
            .count()
    }

    pub fn open_project_count_for_node(&self, node_id: &NodeId, cx: &App) -> usize {
        self.tabs_by_node
            .get(node_id)
            .map(|tabs| {
                tabs.iter()
                    .filter_map(|tab_id| self.surfaces_by_tab.get(tab_id))
                    .filter(|entry| entry.surface.read(cx).has_open_project())
                    .count()
            })
            .unwrap_or(0)
    }

    pub fn shell_surface_for_pane(
        &self,
        pane: oxideterm_workspace::PaneId,
    ) -> Option<(TabId, Entity<IdeSurface>)> {
        self.shell_sources.iter().find_map(|(id, source)| {
            (*source == pane)
                .then(|| self.surface(*id).map(|surface| (*id, surface)))
                .flatten()
        })
    }

    pub fn new(fs: NodeAgentIdeFileSystem, backend_runtime: Arc<tokio::runtime::Runtime>) -> Self {
        Self {
            shell_sources: HashMap::new(),
            shell_open_tasks: HashMap::new(),
            automation_fs: fs.clone(),
            fs,
            backend_runtime,
            preview_bridge: None,
            surfaces_by_tab: BTreeMap::new(),
            tabs_by_node: HashMap::new(),
            last_closed_at_by_node: HashMap::new(),
            reconnect_access_by_node: HashMap::new(),
        }
    }

    pub fn with_preview_bridge(mut self, bridge: IdePreviewBridge) -> Self {
        self.preview_bridge = Some(bridge);
        self
    }

    pub fn create_folder_picker_surface(
        &mut self,
        tab_id: TabId,
        node_id: NodeId,
        initial_path: String,
        access: Option<oxideterm_ide_fs::RemoteAccess>,
        tokens: oxideterm_theme::ThemeTokens,
        labels: IdeLabels,
        runtime_settings: IdeRuntimeSettings,
        cx: &mut Context<Self>,
    ) {
        let fs = self.fs.clone();
        let backend_runtime = self.backend_runtime.clone();
        let preview_bridge = self.preview_bridge.clone();
        let surface = cx.new(|cx| {
            let mut surface =
                IdeSurface::new(fs, tokens, labels, runtime_settings, backend_runtime, cx);
            surface.set_preview_bridge(preview_bridge);
            surface
        });
        surface.update(cx, |surface, cx| {
            surface.request_backend_selection(node_id.0.clone(), initial_path, cx);
            if let Some(access) = access {
                surface.select_access(access, cx);
            }
        });
        self.register_surface(tab_id, node_id, surface, cx);
    }

    pub fn create_reconnect_surface(
        &mut self,
        tab_id: TabId,
        reconnect_node_id: &NodeId,
        target_node_id: NodeId,
        ide_snapshot: ReconnectIdeSnapshot,
        tokens: oxideterm_theme::ThemeTokens,
        labels: IdeLabels,
        runtime_settings: IdeRuntimeSettings,
        cx: &mut Context<Self>,
    ) -> bool {
        let access = self
            .reconnect_access_by_node
            .get(&target_node_id)
            .copied()
            .unwrap_or_default();
        let fs = self.fs.clone();
        let backend_runtime = self.backend_runtime.clone();
        let preview_bridge = self.preview_bridge.clone();
        let surface = cx.new(|cx| {
            let mut surface =
                IdeSurface::new(fs, tokens, labels, runtime_settings, backend_runtime, cx);
            surface.set_preview_bridge(preview_bridge);
            surface
        });
        let restored = surface.update(cx, |surface, cx| {
            surface.restore_reconnect_with_access(
                ide_snapshot,
                reconnect_node_id.0.clone(),
                access,
                cx,
            )
        });
        if !restored {
            return false;
        }
        self.register_surface(tab_id, target_node_id, surface, cx);
        true
    }

    fn register_surface(
        &mut self,
        tab_id: TabId,
        node_id: NodeId,
        surface: Entity<IdeSurface>,
        cx: &mut Context<Self>,
    ) {
        if self.surfaces_by_tab.contains_key(&tab_id.0) {
            self.close_surface_at(
                tab_id,
                IdeSurfaceCloseReason::TransientFolderPickerCancel,
                SystemTime::now(),
                cx,
            );
        }

        let subscription = cx.subscribe(
            &surface,
            move |workspace, _surface, event: &IdeSurfaceEvent, cx| match event {
                IdeSurfaceEvent::ShellReturnReady | IdeSurfaceEvent::ShellOpenFailed => {
                    let failed = matches!(event, IdeSurfaceEvent::ShellOpenFailed);
                    // Defer teardown until this surface subscription has returned.
                    cx.spawn(async move |weak_registry, cx| {
                        let _ = weak_registry.update(cx, |_workspace, cx| {
                            cx.emit(IdeWorkspaceEvent::ShellReturnReady { tab_id, failed });
                        });
                    })
                    .detach();
                }
                IdeSurfaceEvent::ProjectOpened => {
                    if let Some(node_id) = workspace.node_for_tab(tab_id).cloned() {
                        // A successful project open supersedes an earlier explicit-close marker.
                        workspace.last_closed_at_by_node.remove(&node_id);
                        workspace
                            .reconnect_access_by_node
                            .insert(node_id, _surface.read(cx).remote_access());
                    }
                }
                IdeSurfaceEvent::TransientFolderPickerCancelled => {
                    // Removing the subscription during its own callback is unsafe. A one-turn
                    // registry-owned task performs the close without capturing WorkspaceApp.
                    cx.spawn(async move |weak_registry, cx| {
                        let _ = weak_registry.update(cx, |workspace, cx| {
                            if workspace.close_surface(
                                tab_id,
                                IdeSurfaceCloseReason::TransientFolderPickerCancel,
                                cx,
                            ) {
                                cx.emit(IdeWorkspaceEvent::TransientSurfaceClosed { tab_id });
                            }
                        });
                    })
                    .detach();
                }
                IdeSurfaceEvent::OpenSqliteSnapshot {
                    snapshot_dir,
                    local_path,
                    file_name,
                    is_shell_ide,
                } => {
                    if let Some(node_id) = workspace.node_for_tab(tab_id).cloned() {
                        cx.emit(IdeWorkspaceEvent::OpenSqliteSnapshot {
                            node_id,
                            snapshot_dir: snapshot_dir.clone(),
                            local_path: local_path.clone(),
                            file_name: file_name.clone(),
                            is_shell_ide: *is_shell_ide,
                        });
                    }
                }
                IdeSurfaceEvent::ReconnectRestoreProjectOpened { reconnect_node_id } => {
                    cx.emit(IdeWorkspaceEvent::ReconnectRestoreCompleted {
                        reconnect_node_id: NodeId::new(reconnect_node_id.clone()),
                        result: PhaseResult::Ok,
                        message: "restored IDE project and open files".to_string(),
                    });
                }
                IdeSurfaceEvent::ReconnectRestoreProjectFailed {
                    reconnect_node_id,
                    message,
                } => {
                    cx.emit(IdeWorkspaceEvent::ReconnectRestoreCompleted {
                        reconnect_node_id: NodeId::new(reconnect_node_id.clone()),
                        // The IDE keeps the error locally. Other consumers share a healthy node.
                        result: PhaseResult::Skipped,
                        message: message.clone(),
                    });
                }
            },
        );

        let event_node_id = node_id.clone();
        self.tabs_by_node
            .entry(node_id.clone())
            .or_default()
            .insert(tab_id.0);
        let modal = cx.new(|cx| IdeModalLayer::new(surface.clone(), cx));
        self.surfaces_by_tab.insert(
            tab_id.0,
            IdeSurfaceEntry {
                modal,
                node_id,
                surface,
                _subscription: subscription,
            },
        );
        // The app-level subscriber registers capability authority only after
        // this surface has become the IDE workspace's real owner.
        cx.emit(IdeWorkspaceEvent::SurfaceOpened {
            tab_id,
            node_id: event_node_id,
        });
    }

    pub fn close_surface(
        &mut self,
        tab_id: TabId,
        reason: IdeSurfaceCloseReason,
        cx: &mut Context<Self>,
    ) -> bool {
        self.close_surface_at(tab_id, reason, SystemTime::now(), cx)
    }

    fn close_surface_at(
        &mut self,
        tab_id: TabId,
        reason: IdeSurfaceCloseReason,
        closed_at: SystemTime,
        cx: &mut Context<Self>,
    ) -> bool {
        self.shell_sources.remove(&tab_id);
        let Some(entry) = self.surfaces_by_tab.remove(&tab_id.0) else {
            return false;
        };
        if let Some(tab_ids) = self.tabs_by_node.get_mut(&entry.node_id) {
            tab_ids.remove(&tab_id.0);
            if tab_ids.is_empty() {
                self.tabs_by_node.remove(&entry.node_id);
            }
        }
        if reason == IdeSurfaceCloseReason::UserProjectClose
            && !self.tabs_by_node.contains_key(&entry.node_id)
        {
            // A close marker represents the node's final IDE project surface.
            // Closing one same-node surface must not suppress the surviving owner.
            self.last_closed_at_by_node
                .insert(entry.node_id.clone(), closed_at);
        }
        entry.surface.update(cx, |surface, cx| {
            // This releases only the surface-scoped IDE consumer and watch owner.
            surface.release_remote_session(cx);
        });
        cx.emit(IdeWorkspaceEvent::SurfaceClosed { tab_id });
        true
    }

    pub fn surface(&self, tab_id: TabId) -> Option<Entity<IdeSurface>> {
        self.surfaces_by_tab
            .get(&tab_id.0)
            .map(|entry| entry.surface.clone())
    }

    pub fn surfaces(&self) -> impl Iterator<Item = &Entity<IdeSurface>> {
        self.surfaces_by_tab.values().map(|entry| &entry.surface)
    }

    pub fn automation_file_system(&self) -> &NodeAgentIdeFileSystem {
        &self.automation_fs
    }

    pub fn set_automation_mode(&mut self, mode: NodeAgentMode) {
        self.automation_fs.set_mode(mode);
    }

    /// Returns the existing IDE surface's filesystem owner for a capability
    /// already validated by the workspace runtime broker.
    pub fn ai_owner_file_system(&self, tab_id: TabId, cx: &App) -> Option<NodeAgentIdeFileSystem> {
        self.surfaces_by_tab
            .get(&tab_id.0)
            .map(|entry| entry.surface.read(cx).ai_owner_file_system())
    }

    pub fn node_for_tab(&self, tab_id: TabId) -> Option<&NodeId> {
        self.surfaces_by_tab
            .get(&tab_id.0)
            .map(|entry| &entry.node_id)
    }

    pub fn tab_for_node(&self, node_id: &NodeId) -> Option<TabId> {
        self.tabs_by_node
            .get(node_id)
            .and_then(|tab_ids| tab_ids.first().copied())
            .map(TabId)
    }

    pub fn surface_for_node(&self, node_id: &NodeId) -> Option<Entity<IdeSurface>> {
        self.tab_for_node(node_id)
            .and_then(|tab_id| self.surface(tab_id))
    }

    fn set_mount(&mut self, tab_id: TabId, mount: IdeSurfaceMount, cx: &mut Context<Self>) {
        if let Some(entry) = self.surfaces_by_tab.get(&tab_id.0) {
            entry
                .surface
                .update(cx, |surface, cx| surface.set_mount(mount, cx));
        }
    }

    pub fn apply_runtime_settings(
        &mut self,
        tokens: oxideterm_theme::ThemeTokens,
        runtime_settings: IdeRuntimeSettings,
        cx: &mut Context<Self>,
    ) {
        for entry in self.surfaces_by_tab.values() {
            entry.surface.update(cx, |surface, cx| {
                surface.set_visual_and_runtime_settings(tokens, runtime_settings.clone(), cx);
            });
        }
    }

    pub fn reconnect_snapshot_for_nodes(
        &mut self,
        node_ids: &[NodeId],
        cx: &mut Context<Self>,
    ) -> Vec<(u64, ReconnectIdeSnapshot)> {
        self.surfaces_by_tab
            .iter()
            .filter(|(_, entry)| node_ids.contains(&entry.node_id))
            .filter_map(|(id, entry)| {
                entry
                    .surface
                    .update(cx, |surface, cx| surface.reconnect_snapshot(cx))
                    .map(|snapshot| (*id, snapshot))
            })
            .collect()
    }

    pub fn restore_captured_project(
        &mut self,
        tab: u64,
        token: String,
        snapshot: ReconnectIdeSnapshot,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(entry) = self.surfaces_by_tab.get(&tab) else {
            return false;
        };
        if entry.node_id.0 != snapshot.connection_id {
            return false;
        }
        entry.surface.update(cx, |surface, cx| {
            surface.project_root_path().as_deref() == Some(snapshot.project_path.as_str())
                && surface.restore_reconnect_snapshot(snapshot, token, cx)
        })
    }

    pub fn restore_existing_for_reconnect(
        &mut self,
        reconnect_node_id: &NodeId,
        target_node_id: &NodeId,
        ide_snapshot: ReconnectIdeSnapshot,
        snapshot_at: Option<SystemTime>,
        cx: &mut Context<Self>,
    ) -> ExistingReconnectRestore {
        if ide_restore_was_closed_after_snapshot(
            self.last_closed_at_by_node.get(target_node_id).copied(),
            snapshot_at,
        ) {
            return ExistingReconnectRestore::Suppressed;
        }
        let Some(surface) = self.surface_for_node(target_node_id) else {
            return ExistingReconnectRestore::Missing(ide_snapshot);
        };
        let tab_id = self
            .tab_for_node(target_node_id)
            .expect("surface lookup and node index must stay in sync");
        let same_project_was_open = surface.update(cx, |surface, _cx| {
            surface.project_root_path().as_deref() == Some(ide_snapshot.project_path.as_str())
        });
        let restored = surface.update(cx, |surface, cx| {
            surface.restore_reconnect_snapshot(ide_snapshot, reconnect_node_id.0.clone(), cx)
        });
        if restored {
            ExistingReconnectRestore::Restored {
                tab_id,
                same_project_was_open,
            }
        } else {
            ExistingReconnectRestore::Failed
        }
    }

    pub fn mark_connection_interrupted(&mut self, node_id: &NodeId, cx: &mut Context<Self>) {
        let tab_ids = self
            .tabs_by_node
            .get(node_id)
            .into_iter()
            .flatten()
            .copied()
            .collect::<Vec<_>>();
        for tab_id in tab_ids {
            if let Some(entry) = self.surfaces_by_tab.get(&tab_id) {
                entry.surface.update(cx, |surface, cx| {
                    surface.mark_connection_interrupted(cx);
                });
            }
        }
    }

    pub fn ai_context_snapshot(
        &self,
        active_tab_id: Option<TabId>,
        allows_ide: impl Fn(&NodeId) -> bool,
        cx: &App,
    ) -> Option<IdeAiContextSnapshot> {
        if let Some(active_tab_id) = active_tab_id
            && let Some(snapshot) = self
                .surfaces_by_tab
                .get(&active_tab_id.0)
                .filter(|entry| allows_ide(&entry.node_id))
                .and_then(|entry| entry.surface.read(cx).ai_context_snapshot())
        {
            return Some(snapshot);
        }
        self.surfaces_by_tab
            .iter()
            .filter(|(tab_id, entry)| {
                Some(TabId(**tab_id)) != active_tab_id && allows_ide(&entry.node_id)
            })
            .find_map(|(_, entry)| entry.surface.read(cx).ai_context_snapshot())
    }

    pub fn plugin_snapshot(
        &self,
        active_tab_id: Option<TabId>,
        cx: &App,
    ) -> Option<IdePluginSnapshot> {
        if let Some(active_tab_id) = active_tab_id
            && let Some(snapshot) = self
                .surfaces_by_tab
                .get(&active_tab_id.0)
                .and_then(|entry| entry.surface.read(cx).plugin_snapshot())
        {
            return Some(snapshot);
        }
        self.surfaces_by_tab
            .iter()
            .filter(|(tab_id, _)| Some(TabId(**tab_id)) != active_tab_id)
            .find_map(|(_, entry)| entry.surface.read(cx).plugin_snapshot())
    }

    pub fn surface_for_effect(
        &self,
        active_tab_id: Option<TabId>,
        requested_node_id: Option<&str>,
    ) -> Option<Entity<IdeSurface>> {
        if let Some(requested_node_id) = requested_node_id {
            let requested_node_id = NodeId::new(requested_node_id);
            if let Some(surface) = self.surface_for_node(&requested_node_id) {
                return Some(surface);
            }
        }
        active_tab_id
            .and_then(|tab_id| self.surface(tab_id))
            .or_else(|| {
                self.surfaces_by_tab
                    .first_key_value()
                    .map(|(_, entry)| entry.surface.clone())
            })
    }

    pub fn target_snapshots(&self, cx: &App) -> Vec<IdeWorkspaceTargetSnapshot> {
        self.surfaces_by_tab
            .iter()
            .map(|(tab_id, entry)| {
                let surface = entry.surface.read(cx);
                let context = surface.ai_context_snapshot();
                IdeWorkspaceTargetSnapshot {
                    tab_id: TabId(*tab_id),
                    node_id: entry.node_id.clone(),
                    project_root_path: surface.project_root_path(),
                    project_name: context.map(|snapshot| snapshot.project_name),
                    active_editor_tab_id: surface.active_editor_tab_id(),
                }
            })
            .collect()
    }
}
impl IdeWorkspaceEntity {
    pub fn mount_tab(
        &mut self,
        tab_id: TabId,
        panes: Vec<PaneId>,
        visible: bool,
        outside_main_window: bool,
        detached_window_open: bool,
        cx: &mut Context<Self>,
    ) {
        let mount =
            ide_surface_mount_for_location(visible, outside_main_window, detached_window_open);
        self.set_mount(tab_id, mount, cx);
        for pane in panes {
            if let Some((id, _)) = self.shell_surface_for_pane(pane) {
                self.set_mount(id, mount, cx);
            }
        }
    }
}

impl IdeRuntimeSettings {
    pub fn from_settings(settings: &PersistedSettings, background_active: bool) -> Self {
        IdeRuntimeSettings {
            auto_save: settings.ide.auto_save,
            editor_font_family: ide_editor_font_family(settings),
            editor_font_weight: settings
                .ide
                .font_weight
                .unwrap_or(settings.terminal.font_weight)
                .clamp(100, 900) as f32,
            editor_font_fallback: ide_editor_font_fallback(settings),
            editor_font_size: settings
                .ide
                .font_size
                .unwrap_or(settings.terminal.font_size)
                .clamp(8, 32) as f32,
            editor_line_height: settings
                .ide
                .line_height
                .unwrap_or_else(|| settings.terminal.resolved_ide_line_height())
                .clamp(0.8, 3.0) as f32,
            word_wrap: settings.ide.word_wrap,
            background_active,
            preview_max_size_bytes: settings.sftp.sftp_preview_max_bytes(),
            agent_mode: node_agent_mode_from_settings(settings),
        }
    }
}
pub fn node_agent_mode_from_settings(settings: &PersistedSettings) -> NodeAgentMode {
    match settings.ide.agent_mode {
        IdeAgentMode::Ask => NodeAgentMode::Ask,
        IdeAgentMode::Enabled => NodeAgentMode::Enabled,
        IdeAgentMode::Disabled => NodeAgentMode::Disabled,
    }
}

fn ide_editor_font_family(settings: &PersistedSettings) -> String {
    let family = settings
        .ide
        .font_family
        .unwrap_or(settings.terminal.font_family);
    let custom = if settings.ide.font_family.is_some() {
        &settings.ide.custom_font_family
    } else {
        &settings.terminal.custom_font_family
    };
    family.terminal_family_name(custom)
}

fn ide_editor_font_fallback(settings: &PersistedSettings) -> Option<String> {
    let primary_family = ide_editor_font_family(settings);
    let configured_cjk_family = settings
        .ide
        .cjk_font_family
        .as_deref()
        .unwrap_or(&settings.terminal.cjk_font_family)
        .trim();
    // An empty CJK override uses the primary font and the editor's platform fallback chain.
    let preferred_family = if configured_cjk_family.is_empty() {
        primary_family.as_str()
    } else {
        configured_cjk_family
    };
    oxideterm_gpui_ui::css_font_family_head(preferred_family).map(|family| family.to_string())
}

fn ide_restore_was_closed_after_snapshot(
    closed_at: Option<SystemTime>,
    snapshot_at: Option<SystemTime>,
) -> bool {
    matches!((closed_at, snapshot_at), (Some(closed_at), Some(snapshot_at)) if closed_at > snapshot_at)
}

fn ide_surface_mount_for_location(
    is_main_window_active: bool,
    is_detached: bool,
    has_detached_window: bool,
) -> IdeSurfaceMount {
    if has_detached_window {
        IdeSurfaceMount::DetachedWindow
    } else if is_main_window_active && !is_detached {
        IdeSurfaceMount::MainWindow
    } else {
        IdeSurfaceMount::Hidden
    }
}
