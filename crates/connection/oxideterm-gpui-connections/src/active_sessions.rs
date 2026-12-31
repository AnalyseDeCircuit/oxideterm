// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Desktop session records, selection and the active-session navigator.
//! Live transports and tab activation stay with the workspace.
mod order;
mod panel;
mod rows;
mod selection;
mod tree_view;
pub use tree_view::{
    Disclosure, OpenNodePage, OpenNodePageKind, SessionFocus, SessionMetadata, SessionRequest,
    SessionTree,
};
mod drag;
pub use panel::{SessionFrame, SessionPanelHost};
pub use rows::*;
pub use selection::active_session_row_removal_target;
pub use selection::{ActiveSessionSelectionMode, ActiveSessionSelectionTarget, SessionSelection};

use gpui::{AnyView, App, AppContext, WeakEntity};
use order::*;
use oxideterm_settings::SessionSortOrder;
use oxideterm_ssh::NodeId;
use oxideterm_workspace::ActiveSessionStatus;
use selection::active_session_row_selection_target;
use std::collections::{HashMap, HashSet};
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum ActiveSessionSidebarViewMode {
    Tree,
    Host,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionNodeRowAction {
    Connect,
    Reconnect,
    Disconnect,
    DisconnectAndRemove,
    CancelReconnect,
    Remove,
}

pub fn session_node_row_actions(
    status: ActiveSessionStatus,
    reconnecting: bool,
) -> [Option<SessionNodeRowAction>; 2] {
    use SessionNodeRowAction::*;
    if reconnecting {
        return [Some(CancelReconnect), Some(DisconnectAndRemove)];
    }
    match status {
        ActiveSessionStatus::Active
        | ActiveSessionStatus::Connected
        | ActiveSessionStatus::Connecting => [Some(Disconnect), Some(DisconnectAndRemove)],
        ActiveSessionStatus::Error => [Some(Reconnect), Some(Remove)],
        ActiveSessionStatus::Idle => [Some(Connect), Some(Remove)],
    }
}

pub fn standalone_session_actions(
    status: ActiveSessionStatus,
) -> [Option<SessionNodeRowAction>; 2] {
    use SessionNodeRowAction::*;
    match status {
        ActiveSessionStatus::Active
        | ActiveSessionStatus::Connected
        | ActiveSessionStatus::Connecting => [Some(Disconnect), Some(DisconnectAndRemove)],
        ActiveSessionStatus::Error | ActiveSessionStatus::Idle => [Some(Reconnect), Some(Remove)],
    }
}

pub fn plugin_session_actions(
    is_live: bool,
    supports_reconnect: bool,
) -> [Option<SessionNodeRowAction>; 2] {
    use SessionNodeRowAction::*;
    if is_live {
        [Some(Disconnect), Some(DisconnectAndRemove)]
    } else if supports_reconnect {
        [Some(Reconnect), Some(Remove)]
    } else {
        [Some(Remove), None]
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub enum SessionContextMenuTarget {
    #[default]
    Empty,
    SshNode {
        node_id: NodeId,
        saved_connection_id: Option<String>,
        status: ActiveSessionStatus,
        reconnecting: bool,
        deploy_ready: bool,
    },
    LocalGroup {
        profile_id: Option<String>,
        can_create: bool,
    },
    Standalone {
        connection_id: String,
        status: ActiveSessionStatus,
    },
    Plugin {
        instance_id: String,
        is_live: bool,
        supports_reconnect: bool,
    },
}

impl SessionContextMenuTarget {
    pub fn deploy_ready_node(&self) -> Option<NodeId> {
        match self {
            Self::SshNode {
                node_id,
                deploy_ready: true,
                ..
            } => Some(node_id.clone()),
            _ => None,
        }
    }
}

pub struct ActiveSessions {
    pub panel: AnyView,
    dispatch: tree_view::Dispatch,
    pub mode: ActiveSessionSidebarViewMode,
    pub selection: SessionSelection,
    pub local_expanded: bool,
    pub context_menu: Option<(f32, f32, SessionContextMenuTarget)>,
    groups: HashMap<NodeId, bool>,
}
impl ActiveSessions {
    pub fn new<H: SessionPanelHost>(owner: WeakEntity<H>, cx: &mut App) -> Self {
        let weak = owner.clone();
        let dispatch: tree_view::Dispatch = std::rc::Rc::new(move |request, window, cx| {
            let _ = weak.update(cx, |host, cx| host.session_request(request, window, cx));
        });
        Self {
            dispatch,
            panel: cx.new(|_| panel::SessionPanel::new(owner)).into(),
            mode: ActiveSessionSidebarViewMode::Tree,
            selection: SessionSelection::default(),
            local_expanded: true,
            context_menu: None,
            groups: HashMap::new(),
        }
    }
    pub fn disclose(
        &mut self,
        change: Disclosure,
        nodes: &mut HashSet<NodeId>,
        standalone: &mut HashSet<String>,
    ) -> (String, bool) {
        match change {
            Disclosure::Node(id, local) => {
                let expanded = if local {
                    self.local_expanded = !self.local_expanded;
                    self.local_expanded
                } else if !nodes.insert(id.clone()) {
                    nodes.remove(&id);
                    false
                } else {
                    true
                };
                (format!("session:{}:children", id.0), expanded)
            }
            Disclosure::Group {
                id,
                expanded,
                default_expanded,
            } => {
                self.set_group_expanded(id.clone(), expanded, default_expanded);
                (format!("session-group:{}:children", id.0), expanded)
            }
            Disclosure::Standalone(id, key) => {
                if !standalone.insert(id.clone()) {
                    standalone.remove(&id);
                }
                (key, standalone.contains(&id))
            }
        }
    }
    pub fn toggle_mode(&mut self) {
        self.mode = match self.mode {
            ActiveSessionSidebarViewMode::Tree => ActiveSessionSidebarViewMode::Host,
            ActiveSessionSidebarViewMode::Host => ActiveSessionSidebarViewMode::Tree,
        }
    }
    pub fn reorder(
        &self,
        rows: Vec<ActiveSessionSidebarRow>,
        order: SessionSortOrder,
        manual: &[String],
        from: &NodeId,
        to: &NodeId,
    ) -> Option<Vec<String>> {
        if self.mode != ActiveSessionSidebarViewMode::Tree {
            return None;
        }
        reordered_session_ids(&sort_active_session_rows(rows, order, manual), from, to)
    }
    pub fn filtered(
        rows: Vec<ActiveSessionSidebarRow>,
        order: SessionSortOrder,
        manual: &[String],
        query: &str,
    ) -> Vec<ActiveSessionSidebarRow> {
        filter_active_session_rows(sort_active_session_rows(rows, order, manual), query)
    }
    pub fn display(
        &self,
        rows: Vec<ActiveSessionSidebarRow>,
        order: SessionSortOrder,
        manual: &[String],
    ) -> Vec<ActiveSessionSidebarRow> {
        if self.mode != ActiveSessionSidebarViewMode::Host {
            return rows;
        }
        // Host view folds real SSH nodes into synthetic host/user rows; every
        // other consumer keeps the ungrouped list so counts and drag order stay
        // tied to real nodes.
        let mut rows = arrange_active_session_group_rows(rows, order, manual);
        // User rows are their own virtual rows, so collapsing a host drops them
        // from the list instead of animating height inside the header.
        let collapsed_hosts = rows
            .iter()
            .filter(|row| row.parent_id.is_none() && !self.group_expanded(row))
            .map(|row| row.node_id.clone())
            .collect::<HashSet<_>>();
        if !collapsed_hosts.is_empty() {
            rows.retain(|row| match row.parent_id.as_ref() {
                Some(parent) => !collapsed_hosts.contains(parent),
                None => true,
            });
        }
        rows
    }

    pub fn group_expanded(&self, row: &ActiveSessionSidebarRow) -> bool {
        // Host headers open by default so the host/user outline is visible at a
        // glance; user rows stay closed so option stacks never crowd the list.
        let default_expanded = row.group.as_ref().is_some_and(|group| !group.user_level);
        self.groups
            .get(&row.node_id)
            .copied()
            .unwrap_or(default_expanded)
    }

    pub fn set_group_expanded(&mut self, node_id: NodeId, expanded: bool, default_expanded: bool) {
        // Store only deviations from the level default so a group that comes
        // back after node churn cannot inherit a stale disclosure state.
        if expanded == default_expanded {
            self.groups.remove(&node_id);
        } else {
            self.groups.insert(node_id, expanded);
        }
    }

    /// Drops disclosure entries whose host or user no longer exists. Called from
    /// the sidebar content renderer so node churn cannot grow the map forever.
    pub fn prune_groups<'a>(&mut self, endpoints: impl Iterator<Item = (&'a str, &'a str)>) {
        if self.groups.is_empty() {
            return;
        }
        let mut live = HashSet::new();
        for (host, user) in endpoints {
            let host = host.trim();
            if host.is_empty() {
                continue;
            }
            let host_key = host.to_lowercase();
            live.insert(host_group_row_id(&host_key).0);
            live.insert(user_group_row_id(&host_key, user).0);
        }
        self.groups.retain(|node_id, _| {
            let id = node_id.0.as_str();
            // Suffixed ids come from the collision guard, so compare the base.
            live.contains(id)
                || id
                    .rsplit_once('#')
                    .is_some_and(|(base, _)| live.contains(base))
        });
    }

    pub fn visible_targets(
        &self,
        rows: &[ActiveSessionSidebarRow],
    ) -> Vec<ActiveSessionSelectionTarget> {
        let mut targets = Vec::new();
        for row in rows {
            if let Some(group) = row.group.as_ref().filter(|group| group.user_level) {
                // Member labels render only while the group is expanded, so a
                // collapsed multi-member group must not feed hidden rows into
                // Shift ranges. A folded single-member row is still the
                // member's visible surface (the header mirrors it) and stays
                // in the target order.
                if group.members.len() == 1 || self.group_expanded(row) {
                    for member in &group.members {
                        targets.push(ActiveSessionSelectionTarget::Node(member.node_id.clone()));
                    }
                }
                continue;
            }
            if let Some(target) = active_session_row_selection_target(row) {
                targets.push(target);
            }
        }
        targets
    }
}

#[cfg(test)]
mod tests;
