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

type CanvasFrame = dyn Fn(&App, Option<CanvasTopologyFrame>) -> Option<CanvasFrameInput>;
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
    layouts: Option<CanvasLayouts>,
    projection: Option<CanvasTopologyFrame>,
    projection_time: Option<crate::Instant>,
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
            layouts: None,
            projection: None,
            projection_time: None,
            _host_tools_observation: observation,
        }
    }

    pub fn invalidate_projection(&mut self) {
        self.projection = None;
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

/// Shared by the main viewport, minimap and fit controls of this mount only.
struct CanvasLayouts {
    snapshot: std::sync::Arc<ConnectionTopologySnapshot>,
    meta: HashMap<String, CanvasHostMeta>,
    offsets: HashMap<String, (f32, f32)>,
    full: Rc<ConnectionCanvasLayout>,
    filtered: Option<(RuntimeCanvasFilter, Rc<ConnectionCanvasLayout>)>,
}

impl CanvasLayouts {
    fn resolve(
        slot: &mut Option<Self>,
        topology: &mut CanvasTopologyFrame,
        offsets: &HashMap<String, (f32, f32)>,
        filter: RuntimeCanvasFilter,
    ) -> (Rc<ConnectionCanvasLayout>, Rc<ConnectionCanvasLayout>) {
        let snapshot = &topology.snapshot;
        let meta = &topology.host_meta;
        let mut traffic = false;
        let reusable = slot.as_mut().is_some_and(|cached| {
            if cached.snapshot.nodes != snapshot.nodes || cached.meta.len() != meta.len() {
                return false;
            }
            for (id, old) in &mut cached.meta {
                let Some(new) = meta.get(id) else {
                    return false;
                };
                if old == new {
                    continue;
                }
                // Normalize only live counters before comparing every structural field.
                for (row, next) in old.forwards.iter_mut().zip(&new.forwards) {
                    row.bytes_sent = next.bytes_sent;
                    row.bytes_received = next.bytes_received;
                    row.active_connections = next.active_connections;
                }
                if old != new {
                    return false;
                }
                traffic = true;
            }
            true
        });
        if !reusable {
            traffic = false;
            let full = Rc::new(ConnectionCanvasLayout::build(snapshot, meta, offsets));
            *slot = Some(Self {
                snapshot: snapshot.clone(),
                meta: std::mem::take(&mut topology.host_meta),
                offsets: offsets.clone(),
                full,
                filtered: None,
            });
        }
        let cache = slot.as_mut().expect("layout initialized above");
        cache.snapshot = snapshot.clone();
        cache.viewport(offsets, filter, traffic)
    }

    fn viewport(
        &mut self,
        offsets: &HashMap<String, (f32, f32)>,
        filter: RuntimeCanvasFilter,
        traffic: bool,
    ) -> (Rc<ConnectionCanvasLayout>, Rc<ConnectionCanvasLayout>) {
        let cache = self;
        let snapshot = &cache.snapshot;
        let moved = &cache.offsets != offsets;
        if moved || traffic {
            let refresh = |layout: &mut Rc<ConnectionCanvasLayout>| {
                let layout = Rc::make_mut(layout);
                if traffic {
                    layout.update_traffic(&cache.meta);
                }
                if moved {
                    layout.reposition(offsets);
                }
            };
            refresh(&mut cache.full);
            if let Some((_, layout)) = &mut cache.filtered {
                refresh(layout);
            }
            if moved {
                cache.offsets.clone_from(offsets);
            }
        }
        let visible = if filter == RuntimeCanvasFilter::All {
            cache.full.clone()
        } else if let Some((_, layout)) =
            cache.filtered.as_ref().filter(|(kind, _)| *kind == filter)
        {
            layout.clone()
        } else {
            let ids = filtered_ids(snapshot, &cache.meta, filter);
            let view = Rc::new(ConnectionCanvasLayout::build_matching(
                snapshot,
                &cache.meta,
                offsets,
                |id| ids.contains(id),
            ));
            cache.filtered = Some((filter, view.clone()));
            view
        };
        (cache.full.clone(), visible)
    }
}

fn filtered_ids<'a>(
    snapshot: &'a ConnectionTopologySnapshot,
    host_meta: &HashMap<String, CanvasHostMeta>,
    filter: RuntimeCanvasFilter,
) -> HashSet<&'a str> {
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

    matched
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxideterm_topology::ConnectionTopologyNode;

    #[test]
    fn canvas_reuses_filtered_jump_routes_until_membership_changes() {
        let node = |name: &str, parent: Option<&str>, status| ConnectionTopologyNode {
            connection_id: name.into(),
            parent_connection_id: parent.map(str::to_owned),
            host: name.into(),
            port: 22,
            username: String::new(),
            status,
            depth: usize::from(parent.is_some()),
            ref_count: 1,
            consumers: Default::default(),
        };
        let mut frame = CanvasTopologyFrame {
            snapshot: std::sync::Arc::new(ConnectionTopologySnapshot::new(
                vec![
                    node("jump", None, ConnectionTopologyStatus::Active),
                    node("child", Some("jump"), ConnectionTopologyStatus::Error),
                    node("other", None, ConnectionTopologyStatus::Active),
                ],
                vec![],
            )),
            host_meta: HashMap::new(),
            ssh_tools: HashMap::new(),
            pool_entries: vec![],
            telemetry: Default::default(),
        };
        let mut cache = None;
        let offsets = HashMap::new();
        let (all, filtered) = CanvasLayouts::resolve(
            &mut cache,
            &mut frame,
            &offsets,
            RuntimeCanvasFilter::Attention,
        );
        assert_eq!(
            filtered
                .hosts
                .iter()
                .map(|host| host.connection_id.as_str())
                .collect::<Vec<_>>(),
            ["jump", "child"]
        );
        assert_eq!(filtered.wires.last().unwrap().from_node_id, "jump");
        let (again, same) = CanvasLayouts::resolve(
            &mut cache,
            &mut frame,
            &offsets,
            RuntimeCanvasFilter::Attention,
        );
        assert!(Rc::ptr_eq(&all, &again) && Rc::ptr_eq(&filtered, &same));
        std::sync::Arc::make_mut(&mut frame.snapshot).nodes[1].status =
            ConnectionTopologyStatus::Active;
        let (all, cleared) = CanvasLayouts::resolve(
            &mut cache,
            &mut frame,
            &offsets,
            RuntimeCanvasFilter::Attention,
        );
        assert_eq!(all.hosts.len(), 3);
        assert!(cleared.hosts.is_empty() && cleared.wires.is_empty());
    }
}
