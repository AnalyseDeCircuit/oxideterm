// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::{icons::SessionIcon, standalone as standalone_connections};
use gpui::{prelude::*, *};
use oxideterm_connections::ConnectionStore;
use oxideterm_gpui_settings_view::components::settings_mono_font_family;
use oxideterm_gpui_shell::sessions::{
    group::{
        self,
        rows::{GroupHeader, MemberLabel},
    },
    tree::{
        self, SESSION_TREE_CHILD_ICON_SIZE, SESSION_TREE_ICON_SIZE, SessionActionVariant,
        TerminalRowBadge,
    },
};
use oxideterm_gpui_ui::{
    disclosure_motion::DisclosureMotions,
    icons::LucideIcon,
    tree::{TreeGuideMetrics, tree_guide_child},
};
use oxideterm_i18n::I18n;
use oxideterm_settings::PersistedSettings;
use oxideterm_ssh::{NodeOrigin, NodeRouter};
use oxideterm_theme::ThemeTokens;
use oxideterm_workspace::{ActiveSessionNode, TabId, TerminalSessionId};
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    rc::Rc,
};
mod groups;
mod nodes;
mod options;
mod plugin;
mod standalone;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum OpenNodePageKind {
    Sftp,
    Ide,
    Forwards,
}

impl OpenNodePageKind {
    pub fn icon(self) -> LucideIcon {
        match self {
            Self::Sftp => LucideIcon::FolderOpen,
            Self::Ide => LucideIcon::Code2,
            Self::Forwards => LucideIcon::ArrowLeftRight,
        }
    }
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct OpenNodePage {
    pub tab_id: TabId,
    pub kind: OpenNodePageKind,
    pub title: String,
    pub active: bool,
}

pub trait SessionMetadata {
    fn reconnecting(&self, id: &NodeId, cx: &App) -> bool;
    fn icon(&self, id: &NodeId) -> SessionIcon;
    fn terminal_label(
        &self,
        id: TerminalSessionId,
        index: usize,
        cx: &App,
    ) -> (String, SessionIcon);
    fn terminal_activity(&self, _id: TerminalSessionId, _cx: &App) -> Option<TerminalRowBadge> {
        None
    }
    fn open_node_pages(&self, _id: &NodeId, _cx: &App) -> Vec<OpenNodePage> {
        Vec::new()
    }
}

pub struct SessionTree<'a> {
    pub metadata: &'a dyn SessionMetadata,
    pub focus: &'a SessionFocus,
    pub tokens: &'a ThemeTokens,
    pub i18n: &'a I18n,
    pub settings: &'a PersistedSettings,
    pub active_sessions: &'a ActiveSessions,
    pub node_router: &'a NodeRouter,
    pub connection_store: &'a ConnectionStore,
    pub standalone_connections: &'a standalone_connections::StandaloneConnectionRegistry,
    pub expanded_ssh_nodes: &'a HashSet<NodeId>,
    pub expanded_standalone_connections: &'a HashSet<String>,
    pub disclosure_motions: &'a DisclosureMotions,
    pub privacy_mode: bool,
    pub auth_prompt: bool,
}

#[derive(Default)]
pub struct SessionFocus {
    terminal: Option<TerminalSessionId>,
    tab: Option<TabId>,
    terminal_owner: Option<NodeId>,
    tool: (&'static str, Option<NodeId>),
    groups: Vec<NodeId>,
}
impl SessionFocus {
    pub fn new(
        terminal: Option<TerminalSessionId>,
        tab: Option<TabId>,
        terminal_owner: Option<NodeId>,
        tool: (&'static str, Option<NodeId>),
        rows: &[ActiveSessionSidebarRow],
    ) -> Self {
        let mut focus = Self {
            terminal,
            tab,
            terminal_owner,
            tool,
            groups: Vec::new(),
        };
        // Only visible user rows contribute to the parent accent, including when
        // a user is folded. A collapsed host has no visible user rows.
        if focus.terminal_owner.is_some() || focus.tool.1.is_some() {
            for row in rows {
                if let Some(group) = &row.group
                    && group.user_level
                    && group.members.iter().any(|r| focus.owns(&r.node_id))
                {
                    focus.groups.push(row.node_id.clone());
                    if let Some(parent) = &row.parent_id {
                        focus.groups.push(parent.clone());
                    }
                }
            }
        }
        focus
    }
    fn owns(&self, id: &NodeId) -> bool {
        self.terminal_owner.as_ref() == Some(id) || self.tool.1.as_ref() == Some(id)
    }
}

#[derive(Clone)]
pub enum Disclosure {
    Node(NodeId, bool),
    Standalone(String, String),
    Group {
        id: NodeId,
        expanded: bool,
        default_expanded: bool,
    },
}

#[derive(Clone)]
pub enum SessionRequest {
    DeployKey(NodeId),
    RemoveSelected,
    Select(
        Option<ActiveSessionSelectionTarget>,
        ActiveSessionSelectionMode,
        Option<Disclosure>,
    ),
    Expand(Disclosure),
    Reorder(NodeId, NodeId),
    Menu(Point<Pixels>, SessionContextMenuTarget),
    Tooltip(String, String, Point<Pixels>),
    Leave(String),
    OpenLocal(Option<String>),
    RemoveLocal(String),
    Focus(TerminalSessionId),
    Close(TerminalSessionId),
    FocusTab(TabId),
    CloseTab(TabId),
    OpenDesktop(TabId),
    Standalone(String, SessionNodeRowAction),
    Plugin(String, SessionNodeRowAction),
    OpenPluginTab(String),
    Lifecycle(NodeId, SessionNodeRowAction),
    Terminal(NodeId),
    Sftp(NodeId),
    Console(NodeId),
    Ide(NodeId),
    Forwards(NodeId),
    Save(NodeId),
    DrillDown(NodeId),
    Edit(NodeId, Option<String>),
}
pub(super) type Dispatch = Rc<dyn Fn(SessionRequest, &mut Window, &mut App)>;

pub(in crate::active_sessions) struct SessionActionSpec {
    pub debug_key: &'static str,
    pub icon: LucideIcon,
    pub label: String,
    pub variant: SessionActionVariant,
    pub request: SessionRequest,
}
#[derive(Clone, Copy)]
struct SessionStatusStyle {
    icon: LucideIcon,
    dot_color: u32,
}
impl SessionTree<'_> {
    fn click(
        &self,
        target: Option<ActiveSessionSelectionTarget>,
        expand: Option<Disclosure>,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + use<> {
        let dispatch = self.active_sessions.dispatch.clone();
        move |event, window, cx| {
            let ClickEvent::Mouse(click) = event else {
                return;
            };
            let mode = ActiveSessionSelectionMode::from_modifiers(click.down.modifiers);
            let expand = if target.is_none() || mode == ActiveSessionSelectionMode::Single {
                expand.clone()
            } else {
                None
            };
            dispatch(
                SessionRequest::Select(target.clone(), mode, expand),
                window,
                cx,
            );
            cx.stop_propagation();
        }
    }
    fn menu(
        &self,
        target: SessionContextMenuTarget,
    ) -> impl Fn(&MouseDownEvent, &mut Window, &mut App) + use<> {
        let dispatch = self.active_sessions.dispatch.clone();
        move |event, window, cx| {
            dispatch(
                SessionRequest::Menu(event.position, target.clone()),
                window,
                cx,
            );
            cx.stop_propagation();
        }
    }
    fn reorderable_session_row(
        &self,
        row: Div,
        id: NodeId,
        parent: Option<NodeId>,
        title: String,
    ) -> Stateful<Div> {
        super::drag::reorderable_session_row(
            row,
            id,
            parent,
            title,
            *self.tokens,
            self.active_sessions.mode,
            self.active_sessions.dispatch.clone(),
        )
    }
    pub(super) fn item(
        &self,
        row: &ActiveSessionSidebarRow,
        rails: &[bool],
        cx: &App,
    ) -> AnyElement {
        if row.group.is_some() {
            return self.render_session_group_row(row, cx);
        }
        if row.terminal_group.is_some() {
            return self.render_local_session_sidebar_row(row, cx);
        }
        if row.standalone_session.is_some() {
            return self.render_standalone_session_sidebar_row(row, cx);
        }
        if row.plugin_session.is_some() {
            return self.render_plugin_session_sidebar_row(row, rails, cx);
        }
        self.render_ssh(row, rails, cx)
    }

    pub(super) fn signature(&self, row: &ActiveSessionSidebarRow, cx: &App) -> u64 {
        let mut hasher = DefaultHasher::new();
        // This virtual row owns the node header plus expanded action/terminal
        // children. Hash all state that can change its visible height or labels.
        self.active_sessions.mode.hash(&mut hasher);
        self.tokens.is_modern_shell().hash(&mut hasher);
        self.tokens.metrics.ui_text_xs.to_bits().hash(&mut hasher);
        row.node_id.hash(&mut hasher);
        if self.tokens.is_modern_shell()
            && row.group.is_none()
            && row.terminal_group.is_none()
            && row.standalone_session.is_none()
            && row.plugin_session.is_none()
        {
            self.metadata
                .open_node_pages(&row.node_id, cx)
                .hash(&mut hasher);
        }
        row.parent_id.hash(&mut hasher);
        row.title.hash(&mut hasher);
        row.port.hash(&mut hasher);
        row.node_view.title.hash(&mut hasher);
        row.host.hash(&mut hasher);
        row.node_view.terminal_ids.hash(&mut hasher);
        std::mem::discriminant(&row.node_view.status()).hash(&mut hasher);
        row.depth.hash(&mut hasher);
        row.is_last.hash(&mut hasher);
        row.has_children.hash(&mut hasher);
        row.standalone_session.hash(&mut hasher);
        row.plugin_session.hash(&mut hasher);
        row.terminal_group.hash(&mut hasher);
        // Owning a saved connection swaps "save as connection" for the
        // port-forwarding row, so it changes the option stack height.
        row.saved_connection_id.hash(&mut hasher);
        let tools = self.node_router.available_node_ssh_tools(&row.node_id);
        tools
            .as_ref()
            .map(|t| (t.sftp, t.ide, t.port_forwarding, t.drill_down))
            .unwrap_or_default()
            .hash(&mut hasher);
        self.can_save_runtime_node_as_connection(&row.node_id, row.saved_connection_id.as_deref())
            .hash(&mut hasher);
        if row.terminal_group.is_some() {
            row.active_local_session_count.hash(&mut hasher);
            if matches!(row.terminal_group, Some(TerminalGroup::Local)) {
                self.active_sessions.local_expanded.hash(&mut hasher);
            }
            self.focus.terminal.hash(&mut hasher);
        }
        row.standalone_session
            .as_ref()
            .is_some_and(|session| {
                // Tab ownership drives the record's icon and accent bar.
                self.standalone_session_owns_active_tab(session)
                    .hash(&mut hasher);
                self.expanded_standalone_connections
                    .contains(&session.connection_id)
            })
            .hash(&mut hasher);
        row.plugin_session
            .as_ref()
            .is_some_and(|session| {
                self.plugin_session_owns_active_tab(session)
                    .hash(&mut hasher);
                self.expanded_standalone_connections
                    .contains(&plugin::plugin_expand_key(&session.instance_id))
            })
            .hash(&mut hasher);
        self.disclosure_motions
            .signature(&format!("session:{}:", row.node_id.0))
            .hash(&mut hasher);
        self.expanded_ssh_nodes
            .contains(&row.node_id)
            .hash(&mut hasher);
        self.metadata
            .reconnecting(&row.node_id, cx)
            .hash(&mut hasher);
        self.focus.owns(&row.node_id).hash(&mut hasher);
        // Tool rows (sftp/ide/port-forwarding) light per content-tab kind, so
        // both the owner match and the matched key belong in the signature.
        let (active_action_key, active_action_node) = &self.focus.tool;
        (active_action_node.as_ref() == Some(&row.node_id)).hash(&mut hasher);
        active_action_key.hash(&mut hasher);
        if let Some(target) = active_session_row_selection_target(row) {
            self.active_sessions
                .selection
                .selected
                .contains(&target)
                .hash(&mut hasher);
            (self.active_sessions.selection.selected.len() > 1).hash(&mut hasher);
        }
        if let Some(group) = &row.group {
            group.user_level.hash(&mut hasher);
            group.label.hash(&mut hasher);
            group.connection_name.hash(&mut hasher);
            // Expansion decides whether the user row renders its option stack,
            // and the group disclosure keys live outside the tree namespace, so
            // they need their own signature or the collapse animation would
            // leave the measured expanded height cached.
            self.active_sessions.group_expanded(row).hash(&mut hasher);
            self.disclosure_motions
                .signature(&format!("session-group:{}:", row.node_id.0))
                .hash(&mut hasher);
            for member in &group.members {
                // Reuse the full member signature so option visibility, lifecycle
                // actions, and reconnect state all invalidate the cached height.
                self.signature(member, cx).hash(&mut hasher);
                self.session_group_member_route(member).hash(&mut hasher);
            }
            // Host rows derive their accent from sibling user rows, so that
            // resolved focus state must invalidate the cached row as well.
            self.focus.groups.contains(&row.node_id).hash(&mut hasher);
        }
        hasher.finish()
    }
    fn session_tree_node_height(&self) -> f32 {
        tree::node_height(self.tokens)
    }

    fn local_profile_session_icon(
        &self,
        local_profile_id: Option<&str>,
    ) -> crate::icons::SessionIcon {
        local_profile_id
            .and_then(|id| {
                self.connection_store
                    .local_terminal_profiles()
                    .iter()
                    .find(|profile| profile.id == id)
            })
            .and_then(|profile| crate::icons::session_icon_from_id(profile.icon.as_deref()))
            .unwrap_or(LucideIcon::Terminal.into())
    }

    /// Single-clicking a host/group row expands or focuses it without painting a
    /// competing blue batch bar over the active child row; only multi-row
    /// selections (`len > 1`) show the batch accent wash and bar.
    pub(super) fn show_batch_selection_bar(&self, in_selection: bool) -> bool {
        in_selection && self.active_sessions.selection.selected.len() > 1
    }

    fn session_sidebar_row(&self, selected: bool, accent_bar: bool, height: f32) -> gpui::Div {
        tree::node_row(self.tokens, selected, accent_bar, height)
    }

    /// Whether the active tab belongs to this standalone connection record.
    /// Shared by the row renderer and the row-signature cache so both agree
    /// on when the record's icon and accent bar change.
    fn standalone_session_owns_active_tab(&self, session: &StandaloneActiveSession) -> bool {
        match session.target {
            Some(standalone_connections::StandaloneConnectionSurface::Terminal(session_id)) => {
                self.focus.terminal == Some(session_id)
            }
            Some(standalone_connections::StandaloneConnectionSurface::RemoteDesktop(tab_id))
            | Some(standalone_connections::StandaloneConnectionSurface::Sqlite(tab_id)) => {
                self.focus.tab == Some(tab_id)
            }
            None => false,
        }
    }

    pub(super) fn plugin_session_owns_active_tab(&self, session: &PluginActiveSession) -> bool {
        if let Some(terminal) = session.terminal {
            return self.focus.terminal == Some(terminal);
        }
        session.tab.is_some_and(|tab| self.focus.tab == Some(tab))
    }

    fn render_session_status_dot(&self, status: SessionStatusStyle) -> AnyElement {
        tree::status_dot(status.dot_color)
    }

    fn render_session_tree_child_with_rails(
        &self,
        depth: usize,
        ancestor_continues: &[bool],
        line_stops_here: bool,
        child: AnyElement,
    ) -> AnyElement {
        tree_guide_child(
            self.tokens,
            TreeGuideMetrics::session_tree(),
            depth,
            ancestor_continues,
            line_stops_here,
            child,
        )
    }

    fn session_node_status(&self, status: ActiveSessionStatus) -> SessionStatusStyle {
        match status {
            ActiveSessionStatus::Connecting => SessionStatusStyle {
                icon: LucideIcon::LoaderCircle,
                dot_color: self.tokens.ui.info,
            },
            ActiveSessionStatus::Active | ActiveSessionStatus::Connected => SessionStatusStyle {
                icon: LucideIcon::Server,
                dot_color: self.tokens.ui.success,
            },
            ActiveSessionStatus::Error => SessionStatusStyle {
                icon: LucideIcon::WifiOff,
                dot_color: self.tokens.ui.error,
            },
            ActiveSessionStatus::Idle => SessionStatusStyle {
                icon: LucideIcon::Server,
                dot_color: self.tokens.ui.text_muted,
            },
        }
    }
}
