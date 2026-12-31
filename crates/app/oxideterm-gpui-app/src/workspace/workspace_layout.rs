// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! The tab strip owns positions. Connection and pane lifetimes stay with their
//! normal launchers, including while an asynchronous open is filling a slot.

use super::*;
use oxideterm_connections::SavedAuth;
use oxideterm_gpui_shell::tabs::TabColor;
use oxideterm_gpui_ui::button::{
    ButtonOptions, ButtonRadius, ButtonSize, ButtonVariant, ToolbarButtonOptions, toolbar_button,
};
use oxideterm_gpui_ui::surface::{
    color_with_alpha, control_border_color, control_soft_fill_color, hairline_divider_color,
    theme_card_shadow, theme_card_surface, theme_glass_card_background_alpha,
};
use oxideterm_settings::StartupWorkspaceRestoreMode as Mode;
use oxideterm_workspace::layout_persistence::{
    PersistedLeafKind as Leaf, PersistedPaneNode as Tree, PersistedSplitChild,
    PersistedSplitDirection, PersistedStaticPage as Page, PersistedTab, PersistedTabKind as Kind,
    WORKSPACE_LAYOUT_SCHEMA_VERSION, WorkspaceLayoutSnapshot, default_workspace_layout_path,
    load_workspace_layout, save_workspace_layout,
};
use standalone_connections::{
    StandaloneConnectionKind as Protocol, StandaloneConnectionLaunch as Launch,
    StandaloneConnectionRecord as Record, StandaloneConnectionSurface as Surface,
};
use std::sync::{
    Mutex,
    atomic::{AtomicU64, Ordering},
};

#[derive(Default)]
pub(super) struct WorkspaceLayoutState {
    pending_restores: HashMap<TabId, PendingRestoredTab>,
    deferred_startup: Option<WorkspaceLayoutSnapshot>,
    restoring: bool,
    focus: Option<TabId>,
    revision: Option<(u64, Option<TabId>, Option<PaneId>, Option<TabColor>)>,
    active_split: Option<PaneNode>,
    queued_routes: HashSet<NodeId>,
    debounce: Option<Task<()>>,
    writer: Arc<LayoutWriter>,
    reconnect: Option<Task<()>>,
}

struct PendingRestoredTab {
    persisted: PersistedTab,
    needs_auth: bool,
    manual: bool,
    // Live leaves are staged in depth-first order until all their owners exist.
    mounted: Vec<TabId>,
    waiting: Option<Waiting>,
}

enum Waiting {
    Local(TabId),
    Node(NodeId),
    Surface { after: TabId, since: Instant },
}

#[derive(Default)]
struct LayoutWriter {
    generation: AtomicU64,
    serial: Mutex<()>,
}

impl LayoutWriter {
    fn write(&self, generation: u64, path: &Path, layout: &WorkspaceLayoutSnapshot) -> bool {
        // Cancelling a GPUI task cannot interrupt a durable write already in progress.
        // A final flush must follow that write, and outrank any queued older one.
        let Ok(_guard) = self.serial.lock() else {
            return false;
        };
        if generation != self.generation.load(Ordering::Acquire) {
            return true;
        }
        if let Err(error) = save_workspace_layout(path, layout) {
            tracing::warn!(kind = ?error.kind(), "Failed to save workspace layout");
            return false;
        }
        true
    }
}

pub(super) fn load(store: &SettingsStore) -> Option<WorkspaceLayoutSnapshot> {
    if store.settings().general.startup_workspace_restore == Mode::Off {
        return None;
    }
    let mut snapshot = load_workspace_layout(&default_workspace_layout_path(store.path()))?;
    // Filesystem checks belong to startup preparation, not the window thread.
    for tab in &mut snapshot.tabs {
        sanitize_loaded_kind(&mut tab.kind);
    }
    Some(snapshot)
}

fn sanitize_loaded_kind(kind: &mut Kind) {
    match kind {
        Kind::Single(leaf) => sanitize_loaded_leaf(leaf),
        Kind::Split { root, .. } => sanitize_loaded_tree(root),
    }
}

fn sanitize_loaded_tree(tree: &mut Tree) {
    match tree {
        Tree::Leaf(leaf) => sanitize_loaded_leaf(leaf),
        Tree::Group { children, .. } => {
            for child in children {
                sanitize_loaded_tree(&mut child.node);
            }
        }
    }
}

fn sanitize_loaded_leaf(leaf: &mut Leaf) {
    match leaf {
        Leaf::FileManager { initial_path } => {
            if initial_path
                .as_deref()
                .is_some_and(|p| !Path::new(p).is_dir())
            {
                *initial_path = None;
            }
        }
        Leaf::Sqlite { path, .. } => {
            if path
                .as_deref()
                .is_some_and(|p| !local_database(Path::new(p)) || !Path::new(p).is_file())
            {
                *path = None;
            }
        }
        _ => {}
    }
}

fn local_database(path: &Path) -> bool {
    path.is_absolute()
        && !path.starts_with(std::env::temp_dir())
        && !path.starts_with("/tmp")
        && !path.starts_with("/private/tmp")
}

fn profile(launch: &Launch) -> Option<&str> {
    match launch {
        Launch::SavedSerial { profile_id, .. }
        | Launch::SavedTelnet { profile_id, .. }
        | Launch::SavedBle { profile_id, .. }
        | Launch::SavedContainer { profile_id, .. }
        | Launch::SavedMosh { profile_id }
        | Launch::SavedEt { profile_id }
        | Launch::SavedRemoteDesktop { profile_id }
        | Launch::SavedSqlite { profile_id, .. } => Some(profile_id),
        _ => None,
    }
}

fn leaves(kind: &Kind) -> Vec<&Leaf> {
    fn visit<'a>(tree: &'a Tree, out: &mut Vec<&'a Leaf>) {
        match tree {
            Tree::Leaf(leaf) => out.push(leaf),
            Tree::Group { children, .. } => {
                for child in children {
                    visit(&child.node, out);
                }
            }
        }
    }
    match kind {
        Kind::Single(leaf) => vec![leaf],
        Kind::Split { root, .. } => {
            let mut out = Vec::new();
            visit(root, &mut out);
            out
        }
    }
}

impl WorkspaceApp {
    fn capture_workspace_layout(&self, cx: &App) -> WorkspaceLayoutSnapshot {
        let host = self.tab_host.read(cx);
        let mut layout = WorkspaceLayoutSnapshot {
            version: WORKSPACE_LAYOUT_SCHEMA_VERSION,
            updated_at: SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as u64,
            active_tab_index: None,
            tabs: Vec::new(),
        };
        let records = self
            .standalone_connections
            .records()
            .iter()
            .filter_map(|r| Some((r.surface?, r)))
            .collect::<HashMap<_, _>>();
        let staged = self
            .workspace_layout
            .pending_restores
            .values()
            .flat_map(|slot| slot.mounted.iter().copied())
            .collect::<HashSet<_>>();
        for (_, tab) in host.unfiltered_main_tabs() {
            if staged.contains(&tab.id)
                || matches!(
                    tab.kind,
                    TabKind::Settings
                        | TabKind::Onboarding
                        | TabKind::Graphics
                        | TabKind::Plugin { .. }
                )
            {
                continue;
            }
            let persisted = if let Some(slot) = self.workspace_layout.pending_restores.get(&tab.id)
            {
                slot.persisted.clone()
            } else {
                let kind = if let Some(root) = &tab.root_pane {
                    let Some(tree) = self.capture_tree(root, &records, cx) else {
                        continue;
                    };
                    match tree {
                        Tree::Leaf(leaf) => Kind::Single(leaf),
                        tree => {
                            let mut ids = Vec::new();
                            root.collect_pane_ids(&mut ids);
                            Kind::Split {
                                root: tree,
                                active_leaf: ids
                                    .iter()
                                    .position(|id| Some(*id) == tab.active_pane_id)
                                    .unwrap_or(0),
                            }
                        }
                    }
                } else {
                    let Some(leaf) = self.capture_page(tab, &records, cx) else {
                        continue;
                    };
                    Kind::Single(leaf)
                };
                PersistedTab {
                    title: tab.title.clone(),
                    // Store the semantic palette slot, not a theme-dependent RGB value.
                    env_color: host
                        .tab_color(tab.id)
                        .and_then(|c| TabColor::ALL.iter().position(|v| *v == c))
                        .map(|i| i as u32),
                    kind,
                }
            };
            if Some(tab.id) == host.active_tab_id() {
                layout.active_tab_index = Some(layout.tabs.len());
            }
            layout.tabs.push(persisted);
        }
        layout
    }

    fn capture_tree(
        &self,
        root: &PaneNode,
        records: &HashMap<Surface, &Record>,
        cx: &App,
    ) -> Option<Tree> {
        Some(match root {
            PaneNode::Group {
                direction,
                children,
                ..
            } => Tree::Group {
                direction: (*direction).into(),
                children: children
                    .iter()
                    .map(|child| {
                        Some(PersistedSplitChild {
                            node: self.capture_tree(&child.node, records, cx)?,
                            size: child.size,
                        })
                    })
                    .collect::<Option<_>>()?,
            },
            PaneNode::Page { tab_id, .. } => {
                Tree::Leaf(self.capture_page(self.tab_by_id(*tab_id, cx)?, records, cx)?)
            }
            PaneNode::Leaf {
                pane_id,
                session_id,
            } => {
                let host = self.tab_host.read(cx);
                let pane = host.panes().get(pane_id)?.read(cx);
                if let Some(record) = records.get(&Surface::Terminal(*session_id)) {
                    Tree::Leaf(Leaf::StandaloneTerminal {
                        standalone_id: record.id.clone(),
                        saved_connection_id: profile(&record.launch).map(str::to_owned),
                    })
                } else if let Some(id) = self
                    .workspace_runtime
                    .read(cx)
                    .ssh_terminal_node_id(*session_id)
                {
                    let node = self.ssh_nodes.get(&id)?;
                    if self
                        .node_router
                        .runtime_store()
                        .discovery_origin(&id)
                        .is_some()
                    {
                        return None;
                    }
                    Tree::Leaf(Leaf::SshTerminal {
                        node_id: id.0,
                        saved_connection_id: node.saved_connection_id.clone(),
                        host: node.endpoint.host.clone(),
                        port: node.endpoint.port,
                        username: node.endpoint.username.clone(),
                    })
                } else {
                    let local = host.local_sessions.get(session_id);
                    if pane.session_kind() != oxideterm_terminal::TerminalSessionKind::LocalPty
                        || local.is_some_and(|l| l.discovery.is_some())
                        || self
                            .plugin_entity
                            .read(cx)
                            .discovery_terminal(&pane.shared_session())
                    {
                        return None;
                    }
                    Tree::Leaf(Leaf::LocalTerminal {
                        profile_id: local.and_then(|l| l.profile_id.clone()),
                        shell_id: local.and_then(|l| l.shell.as_ref()).map(|s| s.id.clone()),
                        cwd: pane
                            .current_working_directory()
                            .filter(|p| !p.trim().is_empty())
                            .or_else(|| {
                                local?
                                    .cwd
                                    .as_ref()?
                                    .to_str()
                                    .filter(|s| !s.is_empty())
                                    .map(str::to_owned)
                            }),
                    })
                }
            }
        })
    }

    fn capture_page(
        &self,
        tab: &Tab,
        records: &HashMap<Surface, &Record>,
        cx: &App,
    ) -> Option<Leaf> {
        let id = tab.id;
        let page = match tab.kind {
            TabKind::FileManager => {
                let files = self.file_manager.read(cx);
                let input = file_manager::FileManagerInput::Path;
                let path = files.input_value(input);
                return Some(Leaf::FileManager {
                    initial_path: (files.focused_input() != Some(input) && !path.trim().is_empty())
                        .then(|| path.to_owned()),
                });
            }
            TabKind::Sftp => {
                let node = self.sftp_tab_nodes.get(&id);
                let endpoint = self
                    .standalone_sftp_tabs
                    .get(&id)
                    .map(|b| b.primary_endpoint_id.clone());
                if node.is_none() && endpoint.is_none() {
                    return None;
                }
                let saved = node
                    .and_then(|n| self.ssh_nodes.get(n)?.saved_connection_id.clone())
                    .or_else(|| {
                        endpoint.clone().filter(|e| {
                            self.connection_store
                                .get_standalone_sftp_profile(e)
                                .is_some()
                                || self.connection_store.get_ftp_profile(e).is_some()
                        })
                    });
                let initial_path = self
                    .sftp_pages
                    .contains_key(&id)
                    .then(|| {
                        let _scope = self.enter_sftp_surface(sftp::SftpSurfaceId::Tab(id));
                        self.sftp_view().read(cx).remote_path.clone()
                    })
                    .filter(|path| !path.trim().is_empty());
                return Some(Leaf::Sftp {
                    node_id: node.map(|n| n.0.clone()),
                    standalone_id: endpoint,
                    saved_connection_id: saved,
                    initial_path,
                });
            }
            TabKind::Forwards => {
                return Some(Leaf::Forwards {
                    node_id: self.forwarding.read(cx).node_for_tab(id)?.0.clone(),
                });
            }
            TabKind::RemoteDesktop => {
                let record = records.get(&Surface::RemoteDesktop(id))?;
                return Some(Leaf::RemoteDesktop {
                    standalone_id: record.id.clone(),
                    saved_connection_id: profile(&record.launch).map(str::to_owned),
                });
            }
            TabKind::Sqlite => {
                return match &records.get(&Surface::Sqlite(id))?.launch {
                    Launch::SavedSqlite { profile_id, .. } => Some(Leaf::Sqlite {
                        path: None,
                        saved_connection_id: Some(profile_id.clone()),
                    }),
                    Launch::Sqlite {
                        path,
                        remote_source_label: None,
                        ..
                    } if local_database(path) => Some(Leaf::Sqlite {
                        path: Some(path.to_str()?.to_owned()),
                        saved_connection_id: None,
                    }),
                    _ => None,
                };
            }
            TabKind::SessionManager => Page::SessionManager,
            TabKind::Topology => Page::Topology,
            TabKind::Runtime => Page::Runtime,
            TabKind::ConnectionPool => Page::ConnectionPool,
            TabKind::Knowledge => Page::Knowledge,
            TabKind::NotificationCenter => Page::NotificationCenter,
            TabKind::PluginManager => Page::PluginManager,
            TabKind::CloudSync => Page::CloudSync,
            _ => return None,
        };
        Some(Leaf::StaticPage { page })
    }

    fn layout_suspended(&self) -> bool {
        self.workspace_layout.restoring
            || self.workspace_layout.deferred_startup.is_some()
            || self.onboarding.open
            || self.session_retention.shutting_down
    }

    pub(super) fn schedule_workspace_layout_save(&mut self, cx: &mut Context<Self>) {
        if self.layout_suspended() || closing(cx) {
            return;
        }
        let writer = self.workspace_layout.writer.clone();
        let generation = writer.generation.fetch_add(1, Ordering::AcqRel) + 1;
        self.workspace_layout.debounce = Some(cx.spawn(async move |weak, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(1500))
                .await;
            let Ok(Some((path, snapshot))) = weak.update(cx, |this, cx| {
                if this.layout_suspended() || closing(cx) {
                    return None;
                }
                Some((
                    default_workspace_layout_path(this.settings_store.path()),
                    this.capture_workspace_layout(cx),
                ))
            }) else {
                return;
            };
            cx.background_executor()
                .spawn(async move {
                    writer.write(generation, &path, &snapshot);
                })
                .await;
        }));
    }

    pub(super) fn flush_workspace_layout(&mut self, cx: &App) -> bool {
        self.workspace_layout.debounce = None;
        if self.layout_suspended() {
            return true;
        }
        let writer = &self.workspace_layout.writer;
        let generation = writer.generation.fetch_add(1, Ordering::AcqRel) + 1;
        writer.write(
            generation,
            &default_workspace_layout_path(self.settings_store.path()),
            &self.capture_workspace_layout(cx),
        )
    }

    pub(super) fn initialize_workspace_layout(
        &mut self,
        snapshot: Option<WorkspaceLayoutSnapshot>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Many tab edits are made through TabLayout with only a workspace notify.
        // Observe descriptor changes without subscribing to terminal output or repainting.
        cx.observe_in(&cx.entity(), window, |this, _, window, cx| {
            if this.app_lock.locked || closing(cx) || this.session_retention.shutting_down {
                return;
            }
            if let Some(snapshot) = this.workspace_layout.deferred_startup.take() {
                this.restore_startup_workspace_layout(
                    snapshot,
                    this.settings_store
                        .settings()
                        .general
                        .startup_workspace_restore,
                    window,
                    cx,
                );
            }
            if this.layout_suspended() {
                return;
            }
            let host = this.tab_host.read(cx);
            let active = host.active_tab_id();
            let revision = (
                host.palette_revision(),
                active,
                this.active_pane_id(cx),
                active.and_then(|id| host.tab_color(id)),
            );
            let split = host
                .active_tab()
                .and_then(|tab| tab.root_pane.as_ref())
                .filter(|root| matches!(root, PaneNode::Group { .. }));
            let tabs_changed = this
                .workspace_layout
                .revision
                .is_none_or(|r| r.0 != revision.0);
            let resized = this.workspace_layout.active_split.as_ref() != split;
            if resized {
                this.workspace_layout.active_split = split.cloned();
            }
            if resized || this.workspace_layout.revision != Some(revision) {
                this.workspace_layout.revision = Some(revision);
                this.schedule_workspace_layout_save(cx);
            }
            this.resume_restored_tabs(tabs_changed, window, cx);
        })
        .detach();
        let mode = self
            .settings_store
            .settings()
            .general
            .startup_workspace_restore;
        if mode == Mode::Off || self.onboarding.open {
            return;
        }
        if let Some(snapshot) = snapshot {
            if self.app_lock.locked {
                // Successful unlock publishes a workspace notification after the lock
                // marker is removed. Only the main-window observer may consume it.
                self.workspace_layout.deferred_startup = Some(snapshot);
            } else {
                self.restore_startup_workspace_layout(snapshot, mode, window, cx);
            }
        }
    }

    fn restore_startup_workspace_layout(
        &mut self,
        snapshot: WorkspaceLayoutSnapshot,
        mode: Mode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if mode == Mode::Off || self.onboarding.open {
            return;
        }
        self.workspace_layout.restoring = true;
        let mut selected = None;
        let mut local = Vec::new();
        for (index, persisted) in snapshot.tabs.into_iter().enumerate() {
            let color = persisted
                .env_color
                .and_then(|i| TabColor::ALL.get(i as usize).copied());
            let id = match &persisted.kind {
                Kind::Single(leaf @ (Leaf::StaticPage { .. } | Leaf::FileManager { .. })) => {
                    self.open_layout_page(leaf, window, cx);
                    let Some(id) = self.active_tab_id(cx) else {
                        continue;
                    };
                    id
                }
                kind => {
                    if leaves(kind).iter().any(|leaf| {
                        matches!(
                            leaf,
                            Leaf::Sqlite {
                                path: None,
                                saved_connection_id,
                            } if !saved_connection_id.as_deref().is_some_and(|id| {
                                self.connection_store.get_sqlite_profile(id).is_some()
                            })
                        )
                    }) {
                        continue;
                    }
                    let id = self.alloc_tab_id(cx);
                    if leaves(kind).iter().all(|leaf| {
                        matches!(
                            leaf,
                            Leaf::LocalTerminal { .. }
                                | Leaf::Sqlite { .. }
                                | Leaf::FileManager { .. }
                                | Leaf::StaticPage { .. }
                        )
                    }) {
                        local.push(id);
                    }
                    self.insert_tab(
                        Tab {
                            id,
                            kind: self.restored_kind(kind),
                            title: persisted.title.clone(),
                            title_source: TabTitleSource::Static,
                            root_pane: None,
                            active_pane_id: None,
                        },
                        cx,
                    );
                    self.workspace_layout.pending_restores.insert(
                        id,
                        PendingRestoredTab {
                            persisted,
                            needs_auth: false,
                            manual: false,
                            mounted: Vec::new(),
                            waiting: None,
                        },
                    );
                    id
                }
            };
            self.tab_host
                .update(cx, |host, _| host.set_tab_color(id, color));
            if Some(index) == snapshot.active_tab_index {
                selected = Some(id);
            }
        }
        if let Some(id) = selected {
            self.set_active_tab(id, window, cx);
        }
        self.sync_active_tab_surface(cx);
        self.workspace_layout.focus = self.active_tab_id(cx);
        self.workspace_layout.restoring = false;
        for id in local {
            self.materialize_restored_tab(id, false, window, cx);
        }
        if mode == Mode::RestoreAndReconnect && !self.workspace_layout.pending_restores.is_empty() {
            self.start_layout_reconnect(false, window, cx);
        }
        cx.notify();
    }

    fn restored_kind(&self, kind: &Kind) -> TabKind {
        match kind {
            Kind::Split { .. } => TabKind::Workspace,
            Kind::Single(leaf) => match leaf {
                Leaf::StandaloneTerminal {
                    standalone_id,
                    saved_connection_id,
                } => {
                    match self
                        .layout_record(standalone_id, saved_connection_id.as_deref())
                        .map(|r| r.kind)
                    {
                        Some(Protocol::Mosh) => TabKind::MoshTerminal,
                        Some(Protocol::Et) => TabKind::EtTerminal,
                        _ => TabKind::LocalTerminal,
                    }
                }
                Leaf::SshTerminal { .. } => TabKind::SshTerminal,
                Leaf::RemoteDesktop { .. } => TabKind::RemoteDesktop,
                Leaf::Sftp { .. } => TabKind::Sftp,
                Leaf::Forwards { .. } => TabKind::Forwards,
                Leaf::Sqlite { .. } => TabKind::Sqlite,
                Leaf::LocalTerminal { .. } => TabKind::LocalTerminal,
                Leaf::FileManager { .. } | Leaf::StaticPage { .. } => unreachable!(),
            },
        }
    }

    fn open_layout_page(&mut self, leaf: &Leaf, window: &mut Window, cx: &mut Context<Self>) {
        match leaf {
            Leaf::FileManager {
                initial_path: Some(path),
            } => self.open_file_manager_tab_at_path(path.clone(), window, cx),
            Leaf::FileManager { initial_path: None } => self.open_file_manager_tab(window, cx),
            Leaf::StaticPage { page } => match page {
                Page::SessionManager => self.open_session_manager_tab(window, cx),
                Page::Topology => self.open_topology_tab(window, cx),
                Page::Runtime | Page::ConnectionPool => self.open_connection_pool_tab(window, cx),
                Page::Knowledge => self.open_knowledge_workspace_tab(window, cx),
                Page::NotificationCenter => self.open_notification_center_tab(window, cx),
                Page::PluginManager => self.open_plugin_manager_tab(window, cx),
                Page::CloudSync => self.open_cloud_sync_tab(window, cx),
            },
            _ => unreachable!(),
        }
    }

    pub(super) fn forget_restored_tab(&mut self, id: TabId) {
        self.workspace_layout.pending_restores.remove(&id);
        if self.workspace_layout.focus == Some(id) {
            self.workspace_layout.focus = None;
        }
        for slot in self.workspace_layout.pending_restores.values_mut() {
            if slot.mounted.contains(&id) {
                slot.mounted.clear();
                slot.waiting = None;
            }
        }
    }

    pub(super) fn is_restored_placeholder(&self, id: TabId) -> bool {
        self.workspace_layout.pending_restores.contains_key(&id)
    }

    fn layout_record(&self, id: &str, saved: Option<&str>) -> Option<&Record> {
        self.standalone_connections.record(id).or_else(|| {
            let saved = saved?;
            self.standalone_connections
                .records()
                .iter()
                .find(|r| profile(&r.launch) == Some(saved))
        })
    }

    fn layout_node(&self, leaf: &Leaf) -> Option<NodeId> {
        let (id, saved) = match leaf {
            Leaf::SshTerminal {
                node_id,
                saved_connection_id,
                ..
            }
            | Leaf::Sftp {
                node_id: Some(node_id),
                saved_connection_id,
                ..
            } => (node_id, saved_connection_id.as_deref()),
            Leaf::Forwards { node_id } => (node_id, None),
            _ => return None,
        };
        let id = NodeId(id.clone());
        // Node IDs may be reused after a route was removed. A saved target
        // must never fall through to an unrelated new owner of its old ID.
        if let Some(node) = self.ssh_nodes.get(&id)
            && saved.is_none_or(|owner| node.saved_connection_id.as_deref() == Some(owner))
            && !matches!(leaf, Leaf::SshTerminal { saved_connection_id: None, host, port, username, .. }
                if host != &node.endpoint.host || *port != node.endpoint.port || username != &node.endpoint.username)
        {
            return Some(id);
        }
        self.saved_ssh_nodes.get(saved?).cloned()
    }

    fn materialize_restored_tab(
        &mut self,
        id: TabId,
        manual: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.app_lock.locked || self.layout_suspended() || closing(cx) {
            return;
        }
        let Some(slot) = self.workspace_layout.pending_restores.get_mut(&id) else {
            return;
        };
        if slot.waiting.is_some() && !manual {
            return;
        }
        slot.manual = manual;
        slot.needs_auth = false;
        slot.waiting = None;
        let previous = self.active_tab_id(cx);
        let mut result = id;
        loop {
            let slot = &self.workspace_layout.pending_restores[&id];
            let Some(leaf) = leaves(&slot.persisted.kind)
                .get(slot.mounted.len())
                .copied()
                .cloned()
            else {
                if let Some(live) = self.finish_layout_slot(id, cx) {
                    result = live;
                }
                break;
            };
            // IDs are monotonic. An older tab for the same endpoint must never be
            // consumed as the result of a new asynchronous open.
            let after = self.alloc_tab_id(cx);
            let waiting = Waiting::Surface {
                after,
                since: Instant::now(),
            };
            let next = match &leaf {
                Leaf::LocalTerminal {
                    profile_id,
                    shell_id,
                    cwd,
                } => {
                    if let Some(profile) = profile_id.as_deref().filter(|id| {
                        self.connection_store
                            .local_terminal_profiles()
                            .iter()
                            .any(|p| p.id == *id)
                    }) {
                        self.open_saved_local_terminal_profile(profile, window, cx);
                        Some(waiting)
                    } else {
                        let mut config = self.local_terminal_config();
                        if let Some(shell) = shell_id.as_ref().and_then(|id| {
                            self.effective_local_shells_for_settings(self.settings_store.settings())
                                .into_iter()
                                .find(|s| &s.id == id)
                        }) {
                            config.shell = Some(shell);
                        }
                        // The duplicate launch path checks directory existence on the PTY worker.
                        let cwd = cwd.as_ref().map(|p| {
                            (
                                PathBuf::from(p),
                                oxideterm_environment::CurrentDirectorySource::ShellIntegration,
                            )
                        });
                        let instance = local_sessions::LocalTerminalInstance::new(
                            &config,
                            self.local_terminal_tab_title(),
                        );
                        self.start_local_build(
                            config,
                            instance,
                            None,
                            Some(cwd),
                            None,
                            window,
                            cx,
                            move |app, instance, session, prefs, overrides, window, cx| {
                                let slot = app.workspace_layout.pending_restores.get(&id);
                                if !matches!(slot.and_then(|p| p.waiting.as_ref()),
                                    Some(Waiting::Local(token)) if *token == after)
                                {
                                    session.lock().shutdown();
                                    return;
                                }
                                let (session_id, _) = app.mount_local_session(
                                    instance, None, session, prefs, overrides, window, cx,
                                );
                                app.mark_manual_terminal_created(session_id, cx);
                                if let Some(live) = app.active_tab_id(cx) {
                                    app.accept_layout_mount(id, live, window, cx);
                                }
                            },
                        );
                        Some(Waiting::Local(after))
                    }
                }
                Leaf::Sqlite {
                    path,
                    saved_connection_id,
                } => {
                    // Reuse the standalone record so the original access mode and
                    // sidebar identity survive, even without a saved profile.
                    let closed = self
                        .standalone_connections
                        .records()
                        .iter()
                        .find(|r| {
                            r.surface.is_none()
                                && disconnected(r)
                                && sqlite_matches(
                                    &r.launch,
                                    path.as_deref(),
                                    saved_connection_id.as_deref(),
                                )
                        })
                        .map(|r| r.id.clone());
                    if let Some(record) = closed {
                        self.reconnect_standalone_connection(&record, window, cx);
                    } else if let Some(profile) = saved_connection_id
                        .as_deref()
                        .filter(|id| self.connection_store.get_sqlite_profile(id).is_some())
                    {
                        self.open_saved_sqlite_profile(profile, window, cx);
                    } else if let Some(path) = path {
                        // Unprofiled layouts carry no permission to upgrade a read-only open.
                        self.open_sqlite_tab(
                            PathBuf::from(path),
                            None,
                            oxideterm_sqlite::SqliteOpenMode::ReadOnly,
                            window,
                            cx,
                        );
                    } else {
                        break;
                    }
                    Some(waiting)
                }
                Leaf::FileManager { .. } | Leaf::StaticPage { .. } => {
                    self.open_layout_page(&leaf, window, cx);
                    None
                }
                Leaf::StandaloneTerminal {
                    standalone_id,
                    saved_connection_id,
                }
                | Leaf::RemoteDesktop {
                    standalone_id,
                    saved_connection_id,
                } => {
                    let Some(record) =
                        self.layout_record(standalone_id, saved_connection_id.as_deref())
                    else {
                        if manual {
                            self.open_new_connection_form(window, cx);
                        }
                        break;
                    };
                    let target = record.id.clone();
                    if record.surface.is_some() && !disconnected(record) {
                        break;
                    }
                    if record.readiness != ActiveSessionReadiness::Connecting {
                        self.reconnect_standalone_connection(&target, window, cx);
                    }
                    Some(waiting)
                }
                Leaf::Sftp {
                    node_id: None,
                    standalone_id,
                    saved_connection_id,
                    initial_path,
                } => {
                    let Some(endpoint) = saved_connection_id.as_ref().or(standalone_id.as_ref())
                    else {
                        break;
                    };
                    if let Some(runtime) = self.standalone_sftp_sessions.get(endpoint) {
                        self.open_standalone_sftp_tab_surface(
                            endpoint.clone(),
                            runtime.title.clone(),
                            initial_path.clone(),
                            cx,
                        );
                    } else if self.connection_store.get_ftp_profile(endpoint).is_some() {
                        self.open_saved_ftp_profile(endpoint, window, cx);
                    } else {
                        self.open_saved_standalone_sftp_profile(endpoint, window, cx);
                    }
                    Some(waiting)
                }
                _ => {
                    let Some(node) = self.layout_node(&leaf) else {
                        if let Leaf::SshTerminal {
                            saved_connection_id: Some(saved),
                            ..
                        } = &leaf
                            && self.connection_store.get(saved).is_some()
                        {
                            self.open_saved_connection(saved, window, cx);
                            self.workspace_layout
                                .pending_restores
                                .get_mut(&id)
                                .unwrap()
                                .waiting = Some(waiting);
                        } else if manual {
                            // A missing route may have required a jump host or proxy.
                            // Never synthesize a direct connection from display metadata.
                            self.open_new_connection_form(window, cx);
                            if let Leaf::SshTerminal {
                                host,
                                port,
                                username,
                                ..
                            } = &leaf
                            {
                                self.update_connection_form_state(cx, |state| {
                                    if let Some(form) = state.form.as_mut() {
                                        form.host.clone_from(host);
                                        form.port = port.to_string();
                                        form.username.clone_from(username);
                                    }
                                });
                                self.workspace_layout
                                    .pending_restores
                                    .get_mut(&id)
                                    .unwrap()
                                    .waiting = Some(waiting);
                            }
                        }
                        break;
                    };
                    if !self.node_is_ready_for_terminal(&node) {
                        if self
                            .workspace_runtime
                            .read(cx)
                            .node_has_in_flight_connection(&node)
                        {
                            Some(Waiting::Node(node))
                        } else if manual && matches!(leaf, Leaf::SshTerminal { .. }) {
                            if self
                                .queue_ssh_terminal_tab_for_sidebar_node(node, window, cx)
                                .is_err()
                            {
                                break;
                            }
                            Some(waiting)
                        } else if self.start_layout_node(&node, cx) {
                            Some(Waiting::Node(node))
                        } else {
                            break;
                        }
                    } else {
                        match leaf {
                            Leaf::SshTerminal { .. } => {
                                let command = self.ssh_node_post_connect_command(&node);
                                let title = self.ssh_nodes[&node].title.clone();
                                let Ok(session) = self.create_ssh_terminal_tab_for_existing_node(
                                    &node, command, title, window, cx,
                                ) else {
                                    break;
                                };
                                self.mark_manual_terminal_created(session, cx);
                            }
                            Leaf::Sftp { initial_path, .. } => {
                                self.open_sftp_tab_surface(node, initial_path, cx)
                            }
                            Leaf::Forwards { .. } => self.open_forwards_tab(node, window, cx),
                            _ => unreachable!(),
                        }
                        None
                    }
                }
            };
            let mounted = self.active_tab_id(cx).filter(|live| live.0 > after.0);
            let slot = self.workspace_layout.pending_restores.get_mut(&id).unwrap();
            if let Some(live) = mounted {
                slot.mounted.push(live);
            } else {
                slot.waiting = next;
                break;
            }
        }
        if let Some(focus) = previous
            && (result != id || self.active_tab_id(cx) != Some(focus))
        {
            self.set_active_tab(if focus == id { result } else { focus }, window, cx);
        }
        cx.notify();
    }

    fn start_layout_node(&mut self, node: &NodeId, cx: &mut Context<Self>) -> bool {
        // The runtime accepts concurrent single hops but owns only one multi-hop chain.
        if self
            .workspace_runtime
            .read(cx)
            .has_active_connection_chain()
            && self
                .node_router
                .node_metadata(node)
                .and_then(|n| n.parent_id)
                .is_some_and(|parent| !self.node_is_ready_for_terminal(&parent))
        {
            self.workspace_layout.queued_routes.insert(node.clone());
            return true;
        }
        self.ensure_node_connection_started(node, cx)
    }

    fn resume_restored_tabs(
        &mut self,
        tabs_changed: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.workspace_layout.queued_routes.is_empty()
            && !self
                .workspace_runtime
                .read(cx)
                .has_active_connection_chain()
        {
            for node in std::mem::take(&mut self.workspace_layout.queued_routes) {
                if self.ssh_nodes.contains_key(&node)
                    && !self.node_connection_is_active_or_connecting(&node)
                {
                    self.start_layout_node(&node, cx);
                }
            }
        }
        if self.workspace_layout.pending_restores.is_empty() {
            return;
        }
        let mut claimed = HashSet::new();
        let mut ids = self
            .workspace_layout
            .pending_restores
            .iter()
            .filter_map(|(id, slot)| match &slot.waiting {
                Some(Waiting::Node(_)) => Some(*id),
                Some(Waiting::Surface { since, .. })
                    if tabs_changed || since.elapsed() > Duration::from_secs(120) =>
                {
                    Some(*id)
                }
                _ => None,
            })
            .collect::<Vec<_>>();
        ids.sort_by_key(|id| id.0);
        for id in ids {
            let Some(slot) = self.workspace_layout.pending_restores.get(&id) else {
                continue;
            };
            let mounted = match &slot.waiting {
                Some(Waiting::Node(node)) => {
                    if !self.node_is_ready_for_terminal(node) {
                        if !self
                            .workspace_runtime
                            .read(cx)
                            .node_has_in_flight_connection(node)
                            && !self
                                .workspace_runtime
                                .read(cx)
                                .has_active_connection_chain()
                            && !self.node_connection_is_active_or_connecting(node)
                        {
                            let slot = self.workspace_layout.pending_restores.get_mut(&id).unwrap();
                            slot.waiting = None;
                            slot.needs_auth = true;
                        }
                        continue;
                    }
                    None
                }
                Some(Waiting::Surface { after, since }) => {
                    let leaf = leaves(&slot.persisted.kind)[slot.mounted.len()];
                    let found = self
                        .tab_host
                        .read(cx)
                        .unfiltered_main_tabs()
                        .map(|(_, t)| t)
                        .find(|t| {
                            t.id.0 > after.0
                                && !claimed.contains(&t.id)
                                && !self.is_restored_placeholder(t.id)
                                && !self
                                    .workspace_layout
                                    .pending_restores
                                    .values()
                                    .any(|p| p.mounted.contains(&t.id))
                                && self.layout_surface_matches(t, leaf, cx)
                        })
                        .map(|t| t.id);
                    let Some(live) = found else {
                        if since.elapsed() > Duration::from_secs(120) {
                            self.workspace_layout
                                .pending_restores
                                .get_mut(&id)
                                .unwrap()
                                .waiting = None;
                        }
                        continue;
                    };
                    if let Leaf::Sftp {
                        initial_path: Some(path),
                        ..
                    } = leaf
                    {
                        let _surface = self.enter_sftp_surface(sftp::SftpSurfaceId::Tab(live));
                        self.sftp_view().update(cx, |state, cx| {
                            state.set_path(sftp::SftpPane::Remote, path.clone(), cx);
                            state.request_remote_load();
                        });
                        self.maybe_start_sftp_remote_load(cx);
                    }
                    Some(live)
                }
                Some(Waiting::Local(_)) | None => continue,
            };
            if let Some(live) = mounted {
                claimed.insert(live);
                self.accept_layout_mount(id, live, window, cx);
            } else {
                let slot = self.workspace_layout.pending_restores.get_mut(&id).unwrap();
                slot.waiting = None;
                let manual = slot.manual;
                self.materialize_restored_tab(id, manual, window, cx);
            }
        }
        // Late opens for identical profiles must not reuse a leaf claimed by another slot.
        if !claimed.is_empty() {
            let last = self.alloc_tab_id(cx);
            for slot in self.workspace_layout.pending_restores.values_mut() {
                if let Some(Waiting::Surface { after, .. }) = &mut slot.waiting {
                    *after = last;
                }
            }
        }
        self.workspace_layout.focus = self.active_tab_id(cx);
    }

    fn accept_layout_mount(
        &mut self,
        id: TabId,
        live: TabId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(slot) = self.workspace_layout.pending_restores.get_mut(&id) else {
            return;
        };
        let manual = slot.manual;
        slot.waiting = None;
        slot.mounted.push(live);
        if self.active_tab_id(cx) == Some(live) {
            self.set_active_tab(self.workspace_layout.focus.unwrap_or(id), window, cx);
        }
        self.materialize_restored_tab(id, manual, window, cx);
    }

    fn layout_surface_matches(&self, tab: &Tab, leaf: &Leaf, cx: &App) -> bool {
        let session = match tab.root_pane.as_ref() {
            Some(PaneNode::Leaf { session_id, .. }) => Some(*session_id),
            None => None,
            _ => return false,
        };
        match leaf {
            Leaf::LocalTerminal {
                profile_id: Some(profile),
                ..
            } => session
                .and_then(|s| self.tab_host.read(cx).local_sessions.get(&s))
                .is_some_and(|l| l.profile_id.as_ref() == Some(profile)),
            Leaf::SshTerminal {
                host,
                port,
                username,
                ..
            } => session
                .and_then(|s| self.workspace_runtime.read(cx).ssh_terminal_node_id(s))
                .is_some_and(|id| match self.layout_node(leaf) {
                    Some(expected) => id == expected,
                    None => self.ssh_nodes.get(&id).is_some_and(|n| {
                        &n.endpoint.host == host
                            && n.endpoint.port == *port
                            && &n.endpoint.username == username
                    }),
                }),
            Leaf::StandaloneTerminal {
                standalone_id,
                saved_connection_id,
            }
            | Leaf::RemoteDesktop {
                standalone_id,
                saved_connection_id,
            } => self
                .layout_record(standalone_id, saved_connection_id.as_deref())
                .is_some_and(|r| {
                    r.surface
                        == Some(
                            session
                                .map(Surface::Terminal)
                                .unwrap_or(Surface::RemoteDesktop(tab.id)),
                        )
                }),
            Leaf::Sftp {
                standalone_id,
                saved_connection_id,
                ..
            } => self.standalone_sftp_tabs.get(&tab.id).is_some_and(|b| {
                Some(&b.primary_endpoint_id)
                    == saved_connection_id.as_ref().or(standalone_id.as_ref())
            }),
            Leaf::Sqlite {
                path,
                saved_connection_id,
            } => self.standalone_connections.records().iter().any(|r| {
                r.surface == Some(Surface::Sqlite(tab.id))
                    && sqlite_matches(&r.launch, path.as_deref(), saved_connection_id.as_deref())
            }),
            _ => false,
        }
    }

    fn finish_layout_slot(&mut self, id: TabId, cx: &mut Context<Self>) -> Option<TabId> {
        let slot = self.workspace_layout.pending_restores.get(&id)?;
        let host = self.tab_host.read(cx);
        let index = host.main_tabs().position(|(_, t)| t.id == id)?;
        let color = host.tab_color(id);
        let mut live = *slot.mounted.first()?;
        let mut unique = HashSet::new();
        if slot.mounted.iter().any(|&t| {
            !unique.insert(t)
                || host.is_outside_main_window(t)
                || host
                    .tab_by_id(t)
                    .is_none_or(|tab| matches!(tab.root_pane, Some(PaneNode::Group { .. })))
        }) {
            return None;
        }
        let slot = self.workspace_layout.pending_restores.remove(&id)?;
        let previous = self.active_tab_id(cx);
        if let Kind::Split { root, active_leaf } = &slot.persisted.kind {
            // Combining through the host transfers both page ownership and terminal
            // location indexes. Its default binary geometry is not the persisted tree.
            let mut revoked = Vec::new();
            let tab = self.tab_host.update(cx, |host, _| {
                for &source in &slot.mounted[1..] {
                    let (container, removed) =
                        host.combine_pages(source, live, SplitDirection::Horizontal)?;
                    revoked.extend(removed);
                    live = container.id;
                }
                let mut tab = host.remove_tab_at(host.tab_index_by_id(live)?)?.tab;
                let mut nodes = Vec::new();
                collect_leaf_nodes(tab.root_pane.as_ref()?, &mut nodes);
                if nodes.len() != slot.mounted.len() {
                    return None;
                }
                tab.active_pane_id = Some(nodes.get(*active_leaf)?.first_pane_id());
                tab.root_pane = Some(rebuild_tree(root, &mut nodes.into_iter(), host));
                tab.title = slot.persisted.title.clone();
                host.insert_tab(tab.clone());
                Some(tab)
            })?;
            self.ai.authority.update(cx, |runtime, _| {
                for old in revoked {
                    runtime.revoke_app_surface(old);
                }
            });
            self.register_tab_surface(&tab, cx);
        }
        self.close_sftp_page(id);
        self.ai
            .authority
            .update(cx, |runtime, _| runtime.revoke_app_surface(id));
        self.tab_host.update(cx, |host, _| {
            if let Some(i) = host.tab_index_by_id(id) {
                host.remove_tab_at(i);
            }
            host.rename_tab(live, &slot.persisted.title);
            host.set_tab_color(live, color);
            host.move_main_tab_to_visible_index(live, index);
            if previous == Some(id) || previous.is_some_and(|p| slot.mounted.contains(&p)) {
                host.select_main_tab(Some(live));
            }
        });
        if self.workspace_layout.focus == Some(id) {
            self.workspace_layout.focus = Some(live);
        }
        self.apply_main_window_active_tab_change(previous, self.active_tab_id(cx), cx);
        self.sync_active_tab_surface(cx);
        self.schedule_workspace_layout_save(cx);
        Some(live)
    }

    pub(super) fn has_disconnected_active_sessions(&self, cx: &App) -> bool {
        self.workspace_layout
            .pending_restores
            .values()
            .any(|slot| slot.waiting.is_none())
            || self.ssh_nodes.iter().any(|(id, n)| {
                matches!(
                    n.readiness,
                    NodeReadiness::Error | NodeReadiness::Disconnected
                ) && !self.has_active_reconnect_job(id, cx)
            })
            || self
                .standalone_connections
                .records()
                .iter()
                .any(disconnected)
    }

    pub(super) fn reconnect_all_disconnected_sessions(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.start_layout_reconnect(true, window, cx);
    }

    fn start_layout_reconnect(&mut self, all: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.app_lock.locked || self.layout_suspended() || closing(cx) {
            return;
        }
        let epoch = self.app_lock.lock_enter_gen;
        // The session tree can be older than the tab snapshot. Resolve missing
        // saved routes through their profile, including its actual credential
        // availability and jump hosts, never through the displayed endpoint.
        let missing = self
            .workspace_layout
            .pending_restores
            .values()
            .flat_map(|slot| leaves(&slot.persisted.kind))
            .filter(|leaf| self.layout_node(leaf).is_none())
            .filter_map(|leaf| match leaf {
                Leaf::SshTerminal {
                    saved_connection_id,
                    ..
                }
                | Leaf::Sftp {
                    node_id: Some(_),
                    saved_connection_id,
                    ..
                } => saved_connection_id.clone(),
                _ => None,
            })
            .collect::<HashSet<_>>();
        let settings = (!missing.is_empty()).then(|| self.settings_store.settings().clone());
        let readers = missing
            .into_iter()
            .map(|id| {
                let reader = self
                    .connection_store
                    .launch_reader(oxideterm_connections::LaunchProfile::Ssh(&id));
                (id, reader)
            })
            .collect::<Vec<_>>();
        // This is only an admission filter. Actual connections still verify the
        // presented host key through the regular transport, never trust on first use.
        let known = cx.background_executor().spawn(async move {
            let mut hosts = HashSet::new();
            if let Ok(snapshot) = oxideterm_ssh::list_known_hosts() {
                for entry in snapshot.entries {
                    if entry.can_remove
                        && let Some(port) = entry.port
                    {
                        hosts.insert((entry.host, port));
                    }
                }
            }
            let routes = readers
                .into_iter()
                .filter_map(|(id, reader)| {
                    let saved = reader.get(&id)?;
                    let config = oxideterm_gpui_connections::profiles::saved_ssh_config_for_open(
                        &reader,
                        settings.as_ref()?,
                        saved,
                    )
                    .ok()?;
                    Some((id, saved.updated_at, config))
                })
                .collect::<Vec<_>>();
            (hosts, routes)
        });
        self.workspace_layout.reconnect = Some(cx.spawn_in(window, async move |weak, cx| {
            let (known, routes) = known.await;
            let _ = weak.update_in(cx, |this, window, cx| {
                if !this.accepts_launch(epoch, cx) || closing(cx) {
                    return;
                }
                for (id, updated, config) in routes {
                    let Some(saved) = this.connection_store.get(&id) else {
                        continue;
                    };
                    if saved.updated_at != updated
                        || this.saved_ssh_nodes.contains_key(&id)
                        || !this.config_allowed(&config, &known)
                    {
                        continue;
                    }
                    let title = saved.name.clone();
                    if config
                        .proxy_chain
                        .as_ref()
                        .is_some_and(|chain| !chain.is_empty())
                    {
                        if this
                            .expand_ssh_connection_tree(Some(&id), config, title)
                            .is_err()
                        {
                            tracing::warn!("Failed to restore saved workspace route");
                        }
                    } else {
                        this.materialize_ssh_root_node(config, title, Some(id));
                    }
                }
                this.reconnect_layout_targets(all, &known, window, cx);
            });
        }));
    }

    fn reconnect_layout_targets(
        &mut self,
        all: bool,
        known: &KnownHosts,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut targeted_nodes = HashSet::new();
        let mut targeted_records = HashSet::new();
        let mut slots = Vec::new();
        for (&id, slot) in &self.workspace_layout.pending_restores {
            let mut allowed = true;
            for leaf in leaves(&slot.persisted.kind) {
                if let Some(node) = self.layout_node(leaf) {
                    allowed &= self.node_can_reconnect(&node, known);
                    targeted_nodes.insert(node);
                } else {
                    allowed &= match leaf {
                        Leaf::StandaloneTerminal {
                            standalone_id,
                            saved_connection_id,
                        }
                        | Leaf::RemoteDesktop {
                            standalone_id,
                            saved_connection_id,
                        } => self
                            .layout_record(standalone_id, saved_connection_id.as_deref())
                            .is_some_and(|r| {
                                targeted_records.insert(r.id.clone());
                                self.record_can_reconnect(r, known)
                            }),
                        Leaf::Sftp {
                            node_id: None,
                            saved_connection_id: Some(saved),
                            ..
                        } => self
                            .connection_store
                            .get_standalone_sftp_profile(saved)
                            .is_some_and(|p| {
                                p.secondary_endpoint.is_none()
                                    && self.saved_route_allowed(
                                        &p.host,
                                        p.port,
                                        &p.auth,
                                        &p.proxy_chain,
                                        known,
                                    )
                            }),
                        Leaf::Sqlite { .. }
                        | Leaf::FileManager { .. }
                        | Leaf::LocalTerminal { .. }
                        | Leaf::StaticPage { .. } => true,
                        _ => false,
                    };
                }
            }
            if slot.waiting.is_none() {
                slots.push((id, allowed));
            }
        }
        slots.sort_by_key(|(id, _)| id.0);
        for (id, allowed) in slots {
            if allowed {
                self.materialize_restored_tab(id, false, window, cx);
            } else if let Some(slot) = self.workspace_layout.pending_restores.get_mut(&id) {
                slot.needs_auth = true;
            }
        }
        if all {
            let nodes = self
                .ssh_nodes
                .iter()
                .filter(|(id, n)| {
                    !targeted_nodes.contains(*id)
                        && matches!(
                            n.readiness,
                            NodeReadiness::Disconnected | NodeReadiness::Error
                        )
                        && !self.has_active_reconnect_job(id, cx)
                        && !self.node_connection_is_active_or_connecting(id)
                })
                .map(|(id, _)| id.clone())
                .collect::<Vec<_>>();
            let single = nodes.len() == 1
                && self.workspace_layout.pending_restores.is_empty()
                && !self
                    .standalone_connections
                    .records()
                    .iter()
                    .any(disconnected);
            for node in nodes {
                if self.node_can_reconnect(&node, known) {
                    self.start_layout_node(&node, cx);
                } else if single
                    && self
                        .node_router
                        .runtime_store()
                        .discovery_origin(&node)
                        .is_none()
                {
                    if self
                        .queue_ssh_terminal_tab_for_sidebar_node(node, window, cx)
                        .is_err()
                    {
                        tracing::warn!("Could not start manual workspace reconnect");
                    }
                }
            }
            let records = self
                .standalone_connections
                .records()
                .iter()
                .filter(|r| {
                    !targeted_records.contains(&r.id)
                        && disconnected(r)
                        && self.record_can_reconnect(r, known)
                })
                .map(|r| r.id.clone())
                .collect::<Vec<_>>();
            for record in records {
                self.reconnect_standalone_connection(&record, window, cx);
            }
        }
        cx.notify();
    }

    fn node_can_reconnect(&self, node: &NodeId, known: &KnownHosts) -> bool {
        self.node_router.path_to_node(node).is_ok_and(|route| {
            route.iter().all(|id| {
                self.node_is_ready_for_terminal(id)
                    || self
                        .node_router
                        .node_runtime_snapshot(id)
                        .is_some_and(|runtime| self.config_allowed(&runtime.config, known))
            })
        })
    }

    fn config_allowed(&self, config: &SshConfig, known: &KnownHosts) -> bool {
        config.discovery_origin.is_none()
            && known.contains(&(config.host.to_lowercase(), config.port))
            && self.auth_allowed(&config.auth)
            && config.proxy_chain.iter().flatten().all(|hop| {
                known.contains(&(hop.host.to_lowercase(), hop.port)) && self.auth_allowed(&hop.auth)
            })
    }

    fn auth_allowed(&self, auth: &AuthMethod) -> bool {
        match auth {
            AuthMethod::Password { prompt, password } => !prompt && !password.is_empty(),
            AuthMethod::KeyboardInteractive => false,
            AuthMethod::OpenSsh { primary, .. }
            | AuthMethod::KerberosPreferred {
                fallback: primary, ..
            } => self.auth_allowed(primary),
            AuthMethod::Shared(login) => self
                .connection_store
                .ssh_login_credential(login.credential_id())
                .is_some_and(|c| self.saved_auth_allowed(&c.auth)),
            AuthMethod::Key { .. }
            | AuthMethod::Agent
            | AuthMethod::ManagedKey { .. }
            | AuthMethod::Certificate { .. } => true,
        }
    }

    fn saved_auth_allowed(&self, auth: &SavedAuth) -> bool {
        match auth {
            SavedAuth::KeyboardInteractive => false,
            SavedAuth::Password {
                keychain_id,
                plaintext_password,
                ..
            } => keychain_id.is_some() || plaintext_password.is_some(),
            SavedAuth::KerberosPreferred { fallback, .. } => self.saved_auth_allowed(fallback),
            SavedAuth::Shared { credential_id } => self
                .connection_store
                .ssh_login_credential(credential_id)
                .is_some_and(|c| {
                    !matches!(
                        c.auth,
                        SavedAuth::Shared { .. } | SavedAuth::KerberosPreferred { .. }
                    ) && self.saved_auth_allowed(&c.auth)
                }),
            SavedAuth::Key {
                has_passphrase,
                passphrase_keychain_id,
                plaintext_passphrase,
                ..
            }
            | SavedAuth::Certificate {
                has_passphrase,
                passphrase_keychain_id,
                plaintext_passphrase,
                ..
            } => {
                !has_passphrase
                    || passphrase_keychain_id.is_some()
                    || plaintext_passphrase.is_some()
            }
            SavedAuth::Agent | SavedAuth::ManagedKey { .. } => true,
        }
    }

    fn saved_route_allowed(
        &self,
        host: &str,
        port: u16,
        auth: &SavedAuth,
        hops: &[oxideterm_connections::SavedProxyHop],
        known: &KnownHosts,
    ) -> bool {
        known.contains(&(host.to_lowercase(), port))
            && self.saved_auth_allowed(auth)
            && hops.iter().all(|hop| {
                known.contains(&(hop.host.to_lowercase(), hop.port))
                    && self.saved_auth_allowed(&hop.auth)
            })
    }

    fn record_can_reconnect(&self, r: &Record, known: &KnownHosts) -> bool {
        match &r.launch {
            Launch::RestoredEt { .. }
            | Launch::RestoredMosh { .. }
            | Launch::RestoredRemoteDesktop { .. } => false,
            Launch::MoshPreflight { config, .. } | Launch::EtPreflight { config, .. } => {
                self.config_allowed(config, known)
            }
            Launch::SavedMosh { profile_id } => self
                .connection_store
                .get_mosh_profile(profile_id)
                .is_some_and(|p| {
                    self.saved_route_allowed(&p.host, p.ssh_port, &p.auth, &p.proxy_chain, known)
                }),
            Launch::SavedEt { profile_id } => self
                .connection_store
                .get_et_profile(profile_id)
                .is_some_and(|p| {
                    self.saved_route_allowed(&p.host, p.ssh_port, &p.auth, &p.proxy_chain, known)
                        && p.jumphost.as_ref().is_none_or(|hop| {
                            self.saved_route_allowed(&hop.host, hop.ssh_port, &hop.auth, &[], known)
                        })
                }),
            Launch::SavedRemoteDesktop { profile_id } => self
                .connection_store
                .get_remote_desktop_profile(profile_id)
                .is_some_and(|p| {
                    p.ssh_gateway_connection_id.is_none()
                        && (p.credential_ref.is_some() || p.empty_password)
                }),
            Launch::RemoteDesktop {
                password,
                ssh_gateway_connection_id,
                ..
            } => password.is_some() && ssh_gateway_connection_id.is_none(),
            Launch::Sqlite {
                remote_source_label,
                ..
            } => remote_source_label.is_none(),
            _ => true,
        }
    }

    fn restored_leaf_target(&self, leaf: &Leaf) -> Option<String> {
        let (text, is_path) = match leaf {
            Leaf::SshTerminal {
                username,
                host,
                port,
                ..
            } => (format!("{username}@{host}:{port}"), false),
            Leaf::StandaloneTerminal {
                standalone_id,
                saved_connection_id,
            }
            | Leaf::RemoteDesktop {
                standalone_id,
                saved_connection_id,
            } => (
                self.layout_record(standalone_id, saved_connection_id.as_deref())?
                    .title
                    .clone(),
                false,
            ),
            Leaf::Sftp {
                node_id: None,
                saved_connection_id: Some(saved),
                ..
            } => (
                self.connection_store
                    .get_standalone_sftp_profile(saved)
                    .map(|p| format!("{}@{}:{}", p.username, p.host, p.port))
                    .or_else(|| {
                        self.connection_store
                            .get_ftp_profile(saved)
                            .map(|p| format!("{}:{}", p.host, p.port))
                    })?,
                false,
            ),
            Leaf::LocalTerminal { cwd: Some(cwd), .. } => (cwd.clone(), true),
            Leaf::FileManager {
                initial_path: Some(path),
            } => (path.clone(), true),
            Leaf::Sqlite {
                path: Some(path), ..
            } => (path.clone(), true),
            _ => {
                let node = self.ssh_nodes.get(&self.layout_node(leaf)?)?;
                (
                    format!(
                        "{}@{}:{}",
                        node.endpoint.username, node.endpoint.host, node.endpoint.port
                    ),
                    false,
                )
            }
        };
        Some(if self.privacy_mode {
            if is_path {
                oxideterm_gpui_ui::privacy::mask_path(&text)
            } else {
                oxideterm_gpui_ui::privacy::mask_endpoint(&text)
            }
        } else {
            text
        })
    }

    pub(super) fn render_restored_tab(
        &self,
        id: TabId,
        kind: &TabKind,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let slot = &self.workspace_layout.pending_restores[&id];
        let t = &self.tokens;
        let modern = t.is_modern_shell();
        let has_background = self.window_background_preferences().is_some();
        let mono_font = settings_mono_font_family(self.settings_store.settings());
        let env_color = self.tab_host.read(cx).tab_color(id);
        let is_connecting = slot.waiting.is_some();
        let accent_hex = if slot.needs_auth {
            t.ui.warning
        } else if let Some(color) = env_color {
            color.rgb_hex(t)
        } else {
            t.ui.accent
        };
        let title = if self.privacy_mode {
            oxideterm_gpui_ui::mask_text_endpoints(&slot.persisted.title)
        } else {
            slot.persisted.title.clone()
        };
        let card_border = if modern {
            control_border_color(t)
        } else {
            rgb(t.ui.border)
        };
        let card_radius = if modern {
            t.radii.modern_scaled(14.0, 18.0)
        } else {
            t.radii.lg
        };

        let medallion = div()
            .relative()
            .size(px(48.0))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(t.radii.lg))
            .bg(color_with_alpha(
                accent_hex,
                if t.ui.is_light() { 0x16 } else { 0x20 },
            ))
            .border_1()
            .border_color(color_with_alpha(accent_hex, 0x38))
            .child(Self::render_lucide_icon(
                oxideterm_gpui_shell::chrome::tab_icon(kind),
                22.0,
                rgb(accent_hex),
            ))
            .when(slot.needs_auth, |badge| {
                badge.child(
                    div()
                        .absolute()
                        .bottom(px(-4.0))
                        .right(px(-4.0))
                        .size(px(18.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(999.0))
                        .bg(rgb(t.ui.bg_card))
                        .border_1()
                        .border_color(color_with_alpha(t.ui.warning, 0x66))
                        .child(Self::render_lucide_icon(
                            LucideIcon::KeyRound,
                            10.0,
                            rgb(t.ui.warning),
                        )),
                )
            });

        let target_block: Option<AnyElement> = match &slot.persisted.kind {
            Kind::Single(leaf) => self
                .restored_leaf_target(leaf)
                .filter(|target| !target.is_empty() && target != &title)
                .map(|target| {
                    div()
                        .max_w_full()
                        .min_w_0()
                        .px(px(10.0))
                        .py(px(5.0))
                        .rounded(px(t.radii.md))
                        .bg(control_soft_fill_color(t))
                        .border_1()
                        .border_color(hairline_divider_color(t))
                        .text_size(px(t.metrics.ui_text_xs))
                        .font_family(mono_font.clone())
                        .text_color(rgb(t.ui.text_secondary))
                        .truncate()
                        .child(target)
                        .into_any_element()
                }),
            Kind::Split { root, active_leaf } => {
                let mut leaf_cursor = 0usize;
                let schematic = div()
                    .w_full()
                    .h(px(64.0))
                    .p(px(5.0))
                    .rounded(px(t.radii.md))
                    .bg(control_soft_fill_color(t))
                    .border_1()
                    .border_color(hairline_divider_color(t))
                    .overflow_hidden()
                    .clip_rounded()
                    .child(render_split_preview(
                        root,
                        *active_leaf,
                        &mut leaf_cursor,
                        accent_hex,
                        t,
                    ));

                let mut rows = Vec::new();
                let all_leaves = leaves(&slot.persisted.kind);
                for leaf in all_leaves.iter().take(4) {
                    if let Some(target) = self.restored_leaf_target(leaf) {
                        rows.push((restored_leaf_icon(leaf), target));
                    }
                }
                let hidden_count = all_leaves.len().saturating_sub(4);

                let mut block = div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(schematic);
                if !rows.is_empty() {
                    let mut list = div()
                        .w_full()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .rounded(px(t.radii.md))
                        .bg(control_soft_fill_color(t))
                        .border_1()
                        .border_color(hairline_divider_color(t))
                        .overflow_hidden()
                        .clip_rounded();
                    for (idx, (icon, target)) in rows.into_iter().enumerate() {
                        list = list.child(
                            div()
                                .w_full()
                                .min_w_0()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .px(px(10.0))
                                .py(px(6.0))
                                .when(idx > 0, |row| {
                                    row.border_t_1().border_color(hairline_divider_color(t))
                                })
                                .child(div().flex_none().child(Self::render_lucide_icon(
                                    icon,
                                    12.0,
                                    rgb(t.ui.text_muted),
                                )))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_left()
                                        .text_size(px(t.metrics.ui_text_xs))
                                        .font_family(mono_font.clone())
                                        .text_color(rgb(t.ui.text_secondary))
                                        .truncate()
                                        .child(target),
                                ),
                        );
                    }
                    if hidden_count > 0 {
                        list = list.child(
                            div()
                                .w_full()
                                .px(px(10.0))
                                .py(px(4.0))
                                .border_t_1()
                                .border_color(hairline_divider_color(t))
                                .text_left()
                                .text_size(px(t.metrics.ui_text_2xs))
                                .text_color(rgb(t.ui.text_muted))
                                .child(format!("+{hidden_count}")),
                        );
                    }
                    block = block.child(list);
                }
                Some(block.into_any_element())
            }
        };

        let status_element: AnyElement = if slot.needs_auth {
            div()
                .w_full()
                .flex()
                .items_center()
                .justify_center()
                .gap(px(6.0))
                .px(px(10.0))
                .py(px(7.0))
                .rounded(px(t.radii.md))
                .bg(color_with_alpha(
                    t.ui.warning,
                    if t.ui.is_light() { 0x14 } else { 0x1c },
                ))
                .border_1()
                .border_color(color_with_alpha(t.ui.warning, 0x3c))
                .text_size(px(t.metrics.ui_text_xs))
                .text_color(rgb(t.ui.warning))
                .child(div().flex_none().child(Self::render_lucide_icon(
                    LucideIcon::KeyRound,
                    12.0,
                    rgb(t.ui.warning),
                )))
                .child(
                    div().min_w_0().child(
                        self.i18n
                            .t("sessions.tree.actions.restored_tab_auth_required"),
                    ),
                )
                .into_any_element()
        } else if is_connecting {
            div()
                .flex()
                .items_center()
                .justify_center()
                .gap(px(6.0))
                .text_size(px(t.metrics.ui_text_xs))
                .text_color(rgb(t.ui.text_muted))
                .child(Self::render_lucide_icon(
                    LucideIcon::LoaderCircle,
                    12.0,
                    rgb(t.ui.text_muted),
                ))
                .child(self.i18n.t("sidebar.background_tasks.reconnecting"))
                .into_any_element()
        } else {
            div()
                .max_w_full()
                .text_size(px(t.metrics.ui_text_xs))
                .line_height(px(t.metrics.ui_text_xs * 1.45))
                .text_color(rgb(t.ui.text_muted))
                .child(self.i18n.t("sessions.tree.actions.restored_tab_hint"))
                .into_any_element()
        };

        let action_label = if is_connecting {
            self.i18n.t("sidebar.background_tasks.reconnecting")
        } else {
            self.i18n.t("sessions.tree.actions.reconnect")
        };
        let action_icon = Self::render_lucide_icon(
            if is_connecting {
                LucideIcon::LoaderCircle
            } else {
                LucideIcon::RefreshCw
            },
            13.0,
            rgb(t.ui.bg),
        );
        let action_button = toolbar_button(
            t,
            action_label,
            Some(action_icon),
            ToolbarButtonOptions {
                button: ButtonOptions {
                    variant: ButtonVariant::Default,
                    size: ButtonSize::Default,
                    radius: ButtonRadius::Md,
                    disabled: is_connecting,
                },
                has_background,
                loading: is_connecting,
                min_width: Some(136.0),
                padding_x: Some(18.0),
                icon_gap: Some(6.0),
                ..ToolbarButtonOptions::default()
            },
        )
        .id(("restore-workspace-tab", id.0))
        .when(!is_connecting, |btn| {
            btn.on_click(cx.listener(move |this, _, window, cx| {
                this.materialize_restored_tab(id, true, window, cx);
                cx.stop_propagation();
            }))
        });

        let card_body = div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(14.0))
            .px(px(24.0))
            .py(px(24.0))
            .text_center()
            .child(medallion)
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .max_w_full()
                            .truncate()
                            .text_size(px(t.metrics.ui_text_base + 1.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(t.ui.text_heading))
                            .child(title),
                    )
                    .children(target_block),
            )
            .child(status_element)
            .child(div().pt(px(2.0)).child(action_button));

        let card = theme_card_surface(
            div(),
            t,
            has_background,
            theme_glass_card_background_alpha(t),
        )
        .w(px(408.0))
        .max_w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .rounded(px(card_radius))
        .border_1()
        .border_color(card_border)
        .overflow_hidden()
        .clip_rounded()
        .when(modern, |el| el.shadow(theme_card_shadow(t)))
        .when_some(env_color, |el, color| {
            el.child(
                div()
                    .w_full()
                    .h(px(2.0))
                    .flex_none()
                    .bg(color_with_alpha(color.rgb_hex(t), 0xd8)),
            )
        })
        .child(card_body);

        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .p(px(20.0))
            .child(card)
            .into_any_element()
    }
}

fn restored_leaf_icon(leaf: &Leaf) -> LucideIcon {
    match leaf {
        Leaf::SshTerminal { .. } | Leaf::LocalTerminal { .. } | Leaf::StandaloneTerminal { .. } => {
            LucideIcon::Terminal
        }
        Leaf::Sftp { .. } | Leaf::FileManager { .. } => LucideIcon::Folder,
        Leaf::Forwards { .. } => LucideIcon::ArrowLeftRight,
        Leaf::RemoteDesktop { .. } => LucideIcon::Monitor,
        Leaf::Sqlite { .. } => LucideIcon::Database,
        Leaf::StaticPage { .. } => LucideIcon::Server,
    }
}

fn render_split_preview(
    node: &Tree,
    active_leaf: usize,
    leaf_index: &mut usize,
    accent_hex: u32,
    tokens: &ThemeTokens,
) -> AnyElement {
    match node {
        Tree::Leaf(_) => {
            let is_active = *leaf_index == active_leaf;
            *leaf_index += 1;
            div()
                .size_full()
                .rounded(px(tokens.radii.sm))
                .border_1()
                .border_color(if is_active {
                    color_with_alpha(accent_hex, 0x70)
                } else {
                    hairline_divider_color(tokens)
                })
                .bg(if is_active {
                    color_with_alpha(accent_hex, if tokens.ui.is_light() { 0x18 } else { 0x24 })
                } else {
                    color_with_alpha(tokens.ui.bg_card, 0xb0)
                })
                .into_any_element()
        }
        Tree::Group {
            direction,
            children,
        } => {
            let total: f32 = children
                .iter()
                .map(|c| c.size.max(0.01))
                .sum::<f32>()
                .max(0.01);
            let mut group = div().size_full().flex().gap(px(3.0));
            group = match direction {
                PersistedSplitDirection::Horizontal => group.flex_row(),
                PersistedSplitDirection::Vertical => group.flex_col(),
            };
            for child in children {
                let fraction = (child.size.max(0.01) / total).clamp(0.05, 1.0);
                let cell = div()
                    .flex_none()
                    .flex_basis(relative(fraction))
                    .flex_shrink_1()
                    .min_w_0()
                    .min_h_0();
                let cell = match direction {
                    PersistedSplitDirection::Horizontal => cell.h_full(),
                    PersistedSplitDirection::Vertical => cell.w_full(),
                };
                group = group.child(cell.child(render_split_preview(
                    &child.node,
                    active_leaf,
                    leaf_index,
                    accent_hex,
                    tokens,
                )));
            }
            group.into_any_element()
        }
    }
}

fn collect_leaf_nodes(node: &PaneNode, out: &mut Vec<PaneNode>) {
    match node {
        PaneNode::Leaf { .. } | PaneNode::Page { .. } => out.push(node.clone()),
        PaneNode::Group { children, .. } => {
            for child in children {
                collect_leaf_nodes(&child.node, out);
            }
        }
    }
}

type KnownHosts = HashSet<(String, u16)>;

fn sqlite_matches(launch: &Launch, path: Option<&str>, saved: Option<&str>) -> bool {
    match launch {
        Launch::SavedSqlite { profile_id, .. } => Some(profile_id.as_str()) == saved,
        Launch::Sqlite {
            path: live,
            remote_source_label: None,
            ..
        } => path.is_some_and(|p| Path::new(p) == live.as_path() && local_database(live)),
        _ => false,
    }
}

fn disconnected(record: &Record) -> bool {
    matches!(
        record.readiness,
        ActiveSessionReadiness::Disconnected | ActiveSessionReadiness::Error
    )
}

fn closing(cx: &App) -> bool {
    cx.try_global::<crate::single_instance::Admission>()
        .is_some_and(|a| a.closing())
}

fn rebuild_tree(
    tree: &Tree,
    mounted: &mut impl Iterator<Item = PaneNode>,
    host: &mut tabs::WorkspaceTabHostEntity,
) -> PaneNode {
    match tree {
        Tree::Leaf(_) => mounted.next().expect("one mounted pane per restored leaf"),
        Tree::Group {
            direction,
            children,
        } => PaneNode::Group {
            id: host.alloc_pane_id(),
            direction: (*direction).into(),
            children: children
                .iter()
                .map(|child| {
                    oxideterm_workspace::PaneSplitChild::new(
                        rebuild_tree(&child.node, mounted, host),
                        child.size,
                    )
                })
                .collect(),
        },
    }
}
