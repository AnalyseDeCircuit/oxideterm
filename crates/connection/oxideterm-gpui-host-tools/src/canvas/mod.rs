// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

mod actions;
mod menu;
mod overlays;
mod toolbar;
mod view;

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use gpui::{App, Context, Entity, SharedString, Subscription, Window, WindowId};
use oxideterm_connection_monitor::ConnectionPoolEntrySummary;
use oxideterm_i18n::I18n;
use oxideterm_theme::ThemeTokens;
use oxideterm_topology::{
    CanvasHostMeta, ConnectionCanvasLayout, ConnectionTopologySnapshot, ConnectionTopologyStatus,
    NodeId,
};

use crate::{
    CanvasLabels, HostToolsEntity, HostToolsText, LocalGatewayTelemetry, RuntimeCanvasFilter,
};

type CanvasFrame = dyn Fn(&App) -> Option<CanvasFrameInput>;
type CanvasDispatch = dyn Fn(CanvasWindowRequest, &mut Window, &mut App);

pub struct CanvasViewBindings {
    pub frame: Rc<CanvasFrame>,
    pub dispatch: Rc<CanvasDispatch>,
}

/// Window presentation and the latest runtime data, without ownership of any session.
pub struct CanvasFrameInput {
    pub tokens: ThemeTokens,
    pub i18n: I18n,
    pub mono_font: SharedString,
    pub has_background: bool,
    pub selectable_text: HostToolsText,
    pub topology: Option<CanvasTopologyFrame>,
}

pub struct CanvasTopologyFrame {
    pub snapshot: std::sync::Arc<ConnectionTopologySnapshot>,
    pub host_meta: HashMap<String, CanvasHostMeta>,
    pub ssh_tools: HashMap<String, CanvasNodeTools>,
    pub pool_entries: Vec<CanvasPoolEntry>,
    pub telemetry: LocalGatewayTelemetry,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct CanvasNodeTools {
    pub sftp: bool,
    pub ide: bool,
    pub port_forwarding: bool,
    pub drill_down: bool,
}

pub struct CanvasPoolEntry {
    pub summary: ConnectionPoolEntrySummary,
    pub node_id: Option<NodeId>,
}

#[derive(Clone)]
pub enum CanvasWindowRequest {
    NavigateSession(NodeId),
    OpenTerminal {
        node_id: NodeId,
        split: bool,
    },
    OpenSftp(NodeId),
    OpenForwards(NodeId),
    OpenIde(NodeId),
    DeployPublicKey(NodeId),
    FocusNonSsh(String),
    DisconnectSsh(NodeId),
    DisconnectNonSsh(String),
    ToggleForward {
        node_id: NodeId,
        connection_id: String,
        forward_id: String,
        live: bool,
    },
    Refresh,
    NewConnection,
    DismissOutsideMenu,
    ShowTooltip {
        label: String,
        x: f32,
        y: f32,
    },
    ClearTooltip(String),
}

pub struct ConnectionCanvasView {
    host_tools: Entity<HostToolsEntity>,
    bindings: CanvasViewBindings,
    surface_key: &'static str,
    workspace_preview: bool,
    window_id: Option<WindowId>,
    viewport: Option<CanvasViewport>,
    layout: Option<Rc<ConnectionCanvasLayout>>,
    _host_tools_observation: Subscription,
}

#[derive(Clone, Copy, PartialEq)]
struct CanvasViewport {
    origin: (f32, f32),
    size: (f32, f32),
}

impl ConnectionCanvasView {
    pub fn new(
        host_tools: Entity<HostToolsEntity>,
        surface_key: &'static str,
        bindings: CanvasViewBindings,
        cx: &mut Context<Self>,
    ) -> Self {
        let observation = cx.observe(&host_tools, |_, _, cx| cx.notify());
        Self {
            host_tools,
            bindings,
            surface_key,
            window_id: None,
            workspace_preview: false,
            viewport: None,
            layout: None,
            _host_tools_observation: observation,
        }
    }

    /// A workspace snapshot has no server-side connection pool or SSH administration.
    pub fn workspace_preview(mut self) -> Self {
        self.workspace_preview = true;
        self
    }

    fn request(&self, request: CanvasWindowRequest, window: &mut Window, cx: &mut App) {
        (self.bindings.dispatch)(request, window, cx);
    }
}

impl CanvasLabels {
    pub(super) fn from_i18n(i18n: &I18n, workspace_preview: bool) -> Self {
        CanvasLabels {
            workspace_preview,
            local_machine: i18n.t("topology.canvas.local_machine"),
            pool_label: i18n.t(if workspace_preview {
                "connections.monitor.active"
            } else {
                "connections.monitor.title"
            }),
            forwards_heading: i18n.t("forwards.table.title"),
            terminals_label: i18n.t("connections.monitor.terminals"),
            local_shells_label: i18n.t("modals.new_connection.transport_local_terminal"),
            sftp_label: i18n.t("connections.monitor.sftp"),
            ide_label: i18n.t("connections.monitor.ide"),
            status_active: i18n.t("connections.monitor.active"),
            status_idle: i18n.t("connections.monitor.idle"),
            status_connecting: i18n.t("topology.status_connecting"),
            status_reconnecting: i18n.t("connections.monitor.reconnecting"),
            status_link_down: i18n.t("connections.monitor.link_down"),
            status_error: i18n.t("connections.monitor.overview_error"),
            fwd_active: i18n.t("forwards.status.active"),
            fwd_starting: i18n.t("forwards.status.starting"),
            fwd_stopped: i18n.t("forwards.status.stopped"),
            fwd_error: i18n.t("forwards.status.error"),
            fwd_suspended: i18n.t("forwards.status.suspended"),
            ssh_label: "SSH".to_string(),
            no_forwards_session: i18n.t("topology.canvas.no_forwards_session"),
            jump_hop_prefix: i18n.t("topology.canvas.jump_hop_prefix"),
            tip_new_terminal: i18n.t("topology.menu.new_terminal"),
            tip_open_sftp: i18n.t("topology.menu.open_sftp"),
            tip_open_forwards: i18n.t("topology.menu.open_forwards"),
            tip_open_ide: i18n.t("topology.menu.open_ide"),
            tip_focus_session: i18n.t("topology.menu.navigate_session"),
            tip_more_actions: i18n.t("topology.button_title"),
            tip_start_forward: i18n.t("forwards.actions.restart"),
            tip_stop_forward: i18n.t("forwards.actions.stop"),
        }
    }
}

fn filter_topology_snapshot(
    snapshot: &ConnectionTopologySnapshot,
    host_meta: &HashMap<String, CanvasHostMeta>,
    filter: RuntimeCanvasFilter,
) -> ConnectionTopologySnapshot {
    if filter == RuntimeCanvasFilter::All {
        return snapshot.clone();
    }

    let mut matched = HashSet::new();
    for node in &snapshot.nodes {
        let keep = match filter {
            RuntimeCanvasFilter::All => true,
            RuntimeCanvasFilter::ActiveForwards => host_meta
                .get(&node.connection_id)
                .is_some_and(|meta| !meta.forwards.is_empty()),
            RuntimeCanvasFilter::Attention => matches!(
                node.status,
                ConnectionTopologyStatus::Connecting
                    | ConnectionTopologyStatus::Reconnecting
                    | ConnectionTopologyStatus::LinkDown
                    | ConnectionTopologyStatus::Error
            ),
        };
        if keep {
            matched.insert(node.connection_id.as_str());
        }
    }

    // Preserve parent jump hosts for any matched child node so jump chains stay intact.
    let parent_by_id: HashMap<&str, Option<&str>> = snapshot
        .nodes
        .iter()
        .map(|node| {
            (
                node.connection_id.as_str(),
                node.parent_connection_id.as_deref(),
            )
        })
        .collect();
    let initial: Vec<&str> = matched.iter().copied().collect();
    for id in initial {
        let mut cursor = parent_by_id.get(id).copied().flatten();
        let mut hops = 0;
        while let Some(parent_id) = cursor {
            if !matched.insert(parent_id) || hops > snapshot.nodes.len() {
                break;
            }
            hops += 1;
            cursor = parent_by_id.get(parent_id).copied().flatten();
        }
    }

    let nodes = snapshot
        .nodes
        .iter()
        .filter(|node| matched.contains(node.connection_id.as_str()))
        .cloned()
        .collect();
    let edges = snapshot
        .edges
        .iter()
        .filter(|edge| {
            matched.contains(edge.parent_connection_id.as_str())
                && matched.contains(edge.child_connection_id.as_str())
        })
        .cloned()
        .collect();

    ConnectionTopologySnapshot::new(nodes, edges)
}
