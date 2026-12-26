// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::collections::{HashMap, HashSet};

use crate::{
    ConnectionTopologyConsumerSummary, ConnectionTopologyNode, ConnectionTopologySnapshot,
    ConnectionTopologyStatus, TopologyViewStatus, matrix_view_status,
};

pub const CANVAS_LOCAL_NODE_ID: &str = "__local__";
pub const CANVAS_LOCAL_WIDTH: f32 = 248.0;
pub const CANVAS_LOCAL_HEADER_HEIGHT: f32 = 40.0;
pub const CANVAS_LOCAL_MIN_HEIGHT: f32 = 152.0;
pub const CANVAS_LOCAL_PORT_SLOT_HEIGHT: f32 = 26.0;
pub const CANVAS_LOCAL_PORT_TOP_PAD: f32 = 50.0;

pub const CANVAS_HOST_WIDTH: f32 = 348.0;
pub const CANVAS_HOST_HEADER_HEIGHT: f32 = 50.0;
pub const CANVAS_HOST_NO_FORWARDS_FOOTER_HEIGHT: f32 = 32.0;
pub const CANVAS_HOST_SECTION_LABEL_HEIGHT: f32 = 22.0;
pub const CANVAS_HOST_FORWARD_ROW_HEIGHT: f32 = 54.0;
pub const CANVAS_HOST_FORWARD_ANCHOR_IN_ROW: f32 = 27.0;
pub const CANVAS_HOST_BOTTOM_PAD: f32 = 6.0;

pub const CANVAS_COLUMN_GAP_X: f32 = 112.0;
pub const CANVAS_ROW_GAP_Y: f32 = 20.0;
pub const CANVAS_HOP_GAP_X: f32 = 84.0;
pub const CANVAS_MARGIN: f32 = 48.0;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum CanvasSide {
    Left,
    Right,
    Top,
    Bottom,
}

impl CanvasSide {
    pub fn is_vertical(self) -> bool {
        matches!(self, Self::Top | Self::Bottom)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CanvasForwardKind {
    Local,
    Remote,
    Dynamic,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CanvasForwardState {
    Active,
    Starting,
    Stopped,
    Error,
    Suspended,
}

impl CanvasForwardState {
    pub fn is_live(self) -> bool {
        matches!(self, Self::Active | Self::Starting)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CanvasForwardInput {
    pub id: String,
    pub session_id: String,
    pub description: String,
    pub kind: CanvasForwardKind,
    pub bind_address: String,
    pub bind_port: u16,
    pub target_host: String,
    pub target_port: u16,
    pub state: CanvasForwardState,
    pub bytes_sent: u64,
    pub bytes_received: u64,
    pub active_connections: u64,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct CanvasHostMeta {
    pub display_name: Option<String>,
    pub node_id: Option<String>,
    /// Canonical non-SSH session key (`standalone:<id>`, `ftp:<key>`, `container:<key>`).
    pub non_ssh_id: Option<String>,
    pub protocol_badge: Option<String>,
    pub detail_subtitle: Option<String>,
    pub ide_count: usize,
    pub forwards: Vec<CanvasForwardInput>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CanvasForwardRule {
    pub id: String,
    pub session_id: String,
    pub description: String,
    pub kind: CanvasForwardKind,
    pub bind_address: String,
    pub bind_port: u16,
    pub target_host: String,
    pub target_port: u16,
    pub state: CanvasForwardState,
    pub bytes_sent: u64,
    pub bytes_received: u64,
    pub active_connections: u64,
    pub row_y_offset: f32,
    pub port_anchor_y: f32,
    pub host_side: CanvasSide,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CanvasLocalPortHandle {
    pub forward_id: String,
    pub connection_id: String,
    pub port: u16,
    pub kind: CanvasForwardKind,
    pub state: CanvasForwardState,
    pub side: CanvasSide,
    pub anchor_y: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CanvasLocalHub {
    pub id: String,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub active_forward_count: usize,
    pub total_forward_count: usize,
    pub left_handles: Vec<CanvasLocalPortHandle>,
    pub right_handles: Vec<CanvasLocalPortHandle>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CanvasHostNode {
    pub connection_id: String,
    pub parent_connection_id: Option<String>,
    pub node_id: Option<String>,
    pub non_ssh_id: Option<String>,
    pub protocol_badge: Option<String>,
    pub detail_subtitle: Option<String>,
    pub display_name: String,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub status: ConnectionTopologyStatus,
    pub view_status: TopologyViewStatus,
    pub depth: usize,
    pub ref_count: u64,
    pub consumers: ConnectionTopologyConsumerSummary,
    pub ide_count: usize,
    base_x: f32,
    base_y: f32,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub facing_local_side: CanvasSide,
    pub forwards: Vec<CanvasForwardRule>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CanvasWireKind {
    Forward {
        forward_id: String,
        session_id: String,
        kind: CanvasForwardKind,
        bind_port: u16,
        target_port: u16,
        state: CanvasForwardState,
        active_connections: u64,
        bytes_total: u64,
    },
    SshTunnel {
        is_jump: bool,
        status: TopologyViewStatus,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct CanvasWire {
    pub id: String,
    pub from_node_id: String,
    pub to_node_id: String,
    pub from_x: f32,
    pub from_y: f32,
    pub to_x: f32,
    pub to_y: f32,
    pub from_side: CanvasSide,
    pub to_side: CanvasSide,
    pub kind: CanvasWireKind,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ConnectionCanvasLayout {
    pub local: CanvasLocalHub,
    pub hosts: Vec<CanvasHostNode>,
    pub wires: Vec<CanvasWire>,
    pub min_x: f32,
    pub min_y: f32,
    pub max_x: f32,
    pub max_y: f32,
    pub active_forward_count: usize,
    pub total_forward_count: usize,
    pub attention_count: usize,
}

impl ConnectionCanvasLayout {
    pub fn bounds_width(&self) -> f32 {
        (self.max_x - self.min_x).max(1.0)
    }

    pub fn bounds_height(&self) -> f32 {
        (self.max_y - self.min_y).max(1.0)
    }

    pub fn build(
        snapshot: &ConnectionTopologySnapshot,
        host_meta: &HashMap<String, CanvasHostMeta>,
        drag_offsets: &HashMap<String, (f32, f32)>,
    ) -> Self {
        Self::build_matching(snapshot, host_meta, drag_offsets, |_| true)
    }

    pub fn build_matching(
        snapshot: &ConnectionTopologySnapshot,
        host_meta: &HashMap<String, CanvasHostMeta>,
        drag_offsets: &HashMap<String, (f32, f32)>,
        include: impl Fn(&str) -> bool,
    ) -> Self {
        let mut visible_nodes: Vec<&ConnectionTopologyNode> = snapshot
            .nodes
            .iter()
            .filter(|node| runtime_canvas_visible(node.status) && include(&node.connection_id))
            .collect();

        visible_nodes.sort_by(|left, right| {
            left.depth
                .cmp(&right.depth)
                .then_with(|| left.host.cmp(&right.host))
                .then_with(|| left.port.cmp(&right.port))
                .then_with(|| left.connection_id.cmp(&right.connection_id))
        });

        let visible_ids: HashSet<&str> = visible_nodes
            .iter()
            .map(|node| node.connection_id.as_str())
            .collect();

        let mut children_by_parent: HashMap<&str, Vec<&ConnectionTopologyNode>> = HashMap::new();
        let mut roots: Vec<&ConnectionTopologyNode> = Vec::new();

        for node in &visible_nodes {
            match node
                .parent_connection_id
                .as_deref()
                .filter(|parent| visible_ids.contains(parent))
            {
                Some(parent_id) => {
                    children_by_parent.entry(parent_id).or_default().push(*node);
                }
                None => roots.push(*node),
            }
        }

        // Left-to-right hop-layered flow: Local gateway sits at the left spine,
        // direct SSH roots occupy Column 1, and jump-host downstreams step rightward.
        let mut base_positions: HashMap<String, (f32, f32, f32)> = HashMap::new();
        let mut cursor_y = 0.0_f32;
        for (idx, root) in roots.iter().enumerate() {
            if idx > 0 {
                cursor_y += CANVAS_ROW_GAP_Y;
            }
            cursor_y += place_subtree_ltr(
                root,
                0,
                cursor_y,
                host_meta,
                &children_by_parent,
                &mut base_positions,
            );
        }
        let total_span_h = cursor_y.max(0.0);
        for (_, y, _) in base_positions.values_mut() {
            *y -= total_span_h * 0.5;
        }

        let mut active_forward_count = 0usize;
        let mut total_forward_count = 0usize;
        let mut attention_count = 0usize;

        let mut hosts = Vec::with_capacity(visible_nodes.len());

        for node in &visible_nodes {
            let meta = host_meta.get(&node.connection_id);
            let fwd_count = meta.map(|m| m.forwards.len()).unwrap_or(0);
            let height = host_card_height(fwd_count);
            let (base_x, base_y, _) = base_positions.get(&node.connection_id).copied().unwrap_or((
                column_x_ltr(0),
                0.0,
                height,
            ));
            let view_status = matrix_view_status(node.status);
            if matches!(
                node.status,
                ConnectionTopologyStatus::Reconnecting
                    | ConnectionTopologyStatus::LinkDown
                    | ConnectionTopologyStatus::Error
            ) {
                attention_count += 1;
            }

            let mut forwards = Vec::with_capacity(fwd_count);
            if let Some(meta) = meta {
                for (row_idx, fwd) in meta.forwards.iter().enumerate() {
                    total_forward_count += 1;
                    if fwd.state.is_live() {
                        active_forward_count += 1;
                    }
                    let row_y_offset = CANVAS_HOST_HEADER_HEIGHT
                        + CANVAS_HOST_SECTION_LABEL_HEIGHT
                        + (row_idx as f32 * CANVAS_HOST_FORWARD_ROW_HEIGHT);
                    let port_anchor_y = row_y_offset + CANVAS_HOST_FORWARD_ANCHOR_IN_ROW;
                    forwards.push(CanvasForwardRule {
                        id: fwd.id.clone(),
                        session_id: fwd.session_id.clone(),
                        description: fwd.description.clone(),
                        kind: fwd.kind,
                        bind_address: fwd.bind_address.clone(),
                        bind_port: fwd.bind_port,
                        target_host: fwd.target_host.clone(),
                        target_port: fwd.target_port,
                        state: fwd.state,
                        bytes_sent: fwd.bytes_sent,
                        bytes_received: fwd.bytes_received,
                        active_connections: fwd.active_connections,
                        row_y_offset,
                        port_anchor_y,
                        host_side: CanvasSide::Left,
                    });
                }
            }

            let display_name = meta
                .and_then(|m| m.display_name.as_deref())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToOwned::to_owned)
                .unwrap_or_else(|| node.host.clone());

            hosts.push(CanvasHostNode {
                connection_id: node.connection_id.clone(),
                parent_connection_id: node.parent_connection_id.clone(),
                node_id: meta.and_then(|m| m.node_id.clone()),
                non_ssh_id: meta.and_then(|m| m.non_ssh_id.clone()),
                protocol_badge: meta.and_then(|m| m.protocol_badge.clone()),
                detail_subtitle: meta.and_then(|m| m.detail_subtitle.clone()),
                display_name,
                host: node.host.clone(),
                port: node.port,
                username: node.username.clone(),
                status: node.status,
                view_status,
                depth: node.depth,
                ref_count: node.ref_count,
                consumers: node.consumers.clone(),
                ide_count: meta.map(|m| m.ide_count).unwrap_or(0),
                base_x,
                base_y,
                x: base_x,
                y: base_y,
                width: CANVAS_HOST_WIDTH,
                height,
                facing_local_side: CanvasSide::Left,
                forwards,
            });
        }

        Self::route(
            hosts,
            drag_offsets,
            active_forward_count,
            total_forward_count,
            attention_count,
        )
    }

    /// Drag offsets never affect the underlying jump tree or its row heights.
    pub fn reposition(&mut self, offsets: &HashMap<String, (f32, f32)>) {
        *self = Self::route(
            std::mem::take(&mut self.hosts),
            offsets,
            self.active_forward_count,
            self.total_forward_count,
            self.attention_count,
        );
    }

    /// Forward wires follow the same host/row order as their cards.
    pub fn update_traffic(&mut self, meta: &HashMap<String, CanvasHostMeta>) {
        let mut forwards = self
            .wires
            .iter_mut()
            .filter_map(|wire| match &mut wire.kind {
                CanvasWireKind::Forward {
                    active_connections,
                    bytes_total,
                    ..
                } => Some((active_connections, bytes_total)),
                _ => None,
            });
        for host in &mut self.hosts {
            let Some(current) = meta.get(&host.connection_id) else {
                continue;
            };
            for (row, source) in host.forwards.iter_mut().zip(&current.forwards) {
                row.active_connections = source.active_connections;
                row.bytes_sent = source.bytes_sent;
                row.bytes_received = source.bytes_received;
                if let Some((active, total)) = forwards.next() {
                    *active = source.active_connections;
                    *total = source.bytes_sent.saturating_add(source.bytes_received);
                }
            }
        }
    }

    fn route(
        mut hosts: Vec<CanvasHostNode>,
        drag_offsets: &HashMap<String, (f32, f32)>,
        active_forward_count: usize,
        total_forward_count: usize,
        attention_count: usize,
    ) -> Self {
        let local_offset = drag_offsets
            .get(CANVAS_LOCAL_NODE_ID)
            .copied()
            .unwrap_or_default();
        let local_x = local_offset.0;
        let local_center_x = local_x + CANVAS_LOCAL_WIDTH * 0.5;
        let mut host_index_by_id = HashMap::with_capacity(hosts.len());
        for host in &mut hosts {
            let (dx, dy) = drag_offsets
                .get(&host.connection_id)
                .copied()
                .unwrap_or_default();
            host.x = host.base_x + dx;
            host.y = host.base_y + dy;
            host.facing_local_side = if host.x + host.width * 0.5 < local_center_x {
                CanvasSide::Right
            } else {
                CanvasSide::Left
            };
            for row in &mut host.forwards {
                row.host_side = host.facing_local_side;
            }
        }

        // Order port anchors on Local Gateway edges by target row Y so wires stay untangled.
        let mut left_entries: Vec<(
            f32,
            String,
            String,
            u16,
            CanvasForwardKind,
            CanvasForwardState,
        )> = Vec::new();
        let mut right_entries: Vec<(
            f32,
            String,
            String,
            u16,
            CanvasForwardKind,
            CanvasForwardState,
        )> = Vec::new();

        for (index, host) in hosts.iter().enumerate() {
            host_index_by_id.insert(host.connection_id.as_str(), index);
            let local_side = opposite_side(host.facing_local_side);
            for fwd in &host.forwards {
                let target_y = host.y + fwd.port_anchor_y;
                let entry = (
                    target_y,
                    fwd.id.clone(),
                    host.connection_id.clone(),
                    fwd.bind_port,
                    fwd.kind,
                    fwd.state,
                );
                match local_side {
                    CanvasSide::Left => left_entries.push(entry),
                    CanvasSide::Right | CanvasSide::Top | CanvasSide::Bottom => {
                        right_entries.push(entry)
                    }
                }
            }
        }

        left_entries.sort_by(|a, b| {
            a.0.total_cmp(&b.0)
                .then_with(|| a.3.cmp(&b.3))
                .then_with(|| a.1.cmp(&b.1))
        });
        right_entries.sort_by(|a, b| {
            a.0.total_cmp(&b.0)
                .then_with(|| a.3.cmp(&b.3))
                .then_with(|| a.1.cmp(&b.1))
        });

        let max_side_ports = left_entries.len().max(right_entries.len());
        let local_height = if max_side_ports == 0 {
            CANVAS_LOCAL_MIN_HEIGHT
        } else {
            (CANVAS_LOCAL_PORT_TOP_PAD
                + (max_side_ports as f32 * CANVAS_LOCAL_PORT_SLOT_HEIGHT)
                + 16.0)
                .max(CANVAS_LOCAL_MIN_HEIGHT)
        };
        let local_y = -local_height * 0.5 + local_offset.1;

        let build_handles = |entries: Vec<(
            f32,
            String,
            String,
            u16,
            CanvasForwardKind,
            CanvasForwardState,
        )>,
                             side: CanvasSide| {
            entries
                .into_iter()
                .enumerate()
                .map(|(idx, (_, forward_id, connection_id, port, kind, state))| {
                    CanvasLocalPortHandle {
                        forward_id,
                        connection_id,
                        port,
                        kind,
                        state,
                        side,
                        anchor_y: CANVAS_LOCAL_PORT_TOP_PAD
                            + (idx as f32 + 0.5) * CANVAS_LOCAL_PORT_SLOT_HEIGHT,
                    }
                })
                .collect::<Vec<_>>()
        };

        let left_handles = build_handles(left_entries, CanvasSide::Left);
        let right_handles = build_handles(right_entries, CanvasSide::Right);

        let mut local_anchor_by_fwd: HashMap<&str, (CanvasSide, f32)> = HashMap::new();
        for handle in &left_handles {
            local_anchor_by_fwd.insert(
                handle.forward_id.as_str(),
                (CanvasSide::Left, handle.anchor_y),
            );
        }
        for handle in &right_handles {
            local_anchor_by_fwd.insert(
                handle.forward_id.as_str(),
                (CanvasSide::Right, handle.anchor_y),
            );
        }

        let local_rect = CanvasRect {
            x: local_x,
            y: local_y,
            width: CANVAS_LOCAL_WIDTH,
            height: local_height,
        };
        let host_rect = |host: &CanvasHostNode| CanvasRect {
            x: host.x,
            y: host.y,
            width: host.width,
            height: host.height,
        };

        // Collect all tunnel (non-forward) wires first with 4-way smart sides, then
        // distribute anchors cleanly along each occupied card edge so parallel wires
        // never stack on one pixel or cross unnecessarily.
        struct PendingTunnelWire {
            id: String,
            from_node_id: String,
            to_node_id: String,
            from_rect: CanvasRect,
            to_rect: CanvasRect,
            from_side: CanvasSide,
            to_side: CanvasSide,
            is_jump: bool,
            status: TopologyViewStatus,
        }

        let mut pending_tunnels = Vec::new();
        for host in &hosts {
            if let Some(parent_id) = &host.parent_connection_id
                && let Some(&parent_idx) = host_index_by_id.get(parent_id.as_str())
            {
                let parent = &hosts[parent_idx];
                let from_rect = host_rect(parent);
                let to_rect = host_rect(host);
                let (from_side, to_side) = choose_connection_sides(from_rect, to_rect);
                pending_tunnels.push(PendingTunnelWire {
                    id: format!("jump:{parent_id}->{}", host.connection_id),
                    from_node_id: parent_id.clone(),
                    to_node_id: host.connection_id.clone(),
                    from_rect,
                    to_rect,
                    from_side,
                    to_side,
                    is_jump: true,
                    status: host.view_status,
                });
            } else if host.forwards.is_empty() {
                let to_rect = host_rect(host);
                let (from_side, to_side) = choose_connection_sides(local_rect, to_rect);
                pending_tunnels.push(PendingTunnelWire {
                    id: format!("ssh:local->{}", host.connection_id),
                    from_node_id: CANVAS_LOCAL_NODE_ID.to_string(),
                    to_node_id: host.connection_id.clone(),
                    from_rect: local_rect,
                    to_rect,
                    from_side,
                    to_side,
                    is_jump: false,
                    status: host.view_status,
                });
            }
        }

        // Group tunnel endpoints by (node_id, side) and sort each edge's slots by the
        // opposite endpoint's center coordinate so wires fan out in natural visual order.
        let mut edge_slots: HashMap<(String, CanvasSide), Vec<(f32, usize, bool)>> = HashMap::new();
        for (idx, tunnel) in pending_tunnels.iter().enumerate() {
            let from_sort_key = if tunnel.from_side.is_vertical() {
                tunnel.to_rect.center_x()
            } else {
                tunnel.to_rect.center_y()
            };
            edge_slots
                .entry((tunnel.from_node_id.clone(), tunnel.from_side))
                .or_default()
                .push((from_sort_key, idx, true));

            let to_sort_key = if tunnel.to_side.is_vertical() {
                tunnel.from_rect.center_x()
            } else {
                tunnel.from_rect.center_y()
            };
            edge_slots
                .entry((tunnel.to_node_id.clone(), tunnel.to_side))
                .or_default()
                .push((to_sort_key, idx, false));
        }

        let mut from_anchors = vec![(0.0_f32, 0.0_f32); pending_tunnels.len()];
        let mut to_anchors = vec![(0.0_f32, 0.0_f32); pending_tunnels.len()];

        for ((node_id, side), mut entries) in edge_slots {
            entries.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
            let rect = if node_id == CANVAS_LOCAL_NODE_ID {
                local_rect
            } else if let Some(&host_idx) = host_index_by_id.get(node_id.as_str()) {
                host_rect(&hosts[host_idx])
            } else {
                continue;
            };
            // On Local Hub sides that already hold port-forward pills, keep plain SSH
            // anchors clear of the port pills by anchoring in the remaining lower span
            // when possible.
            let reserved_top = if node_id == CANVAS_LOCAL_NODE_ID {
                match side {
                    CanvasSide::Left if !left_handles.is_empty() => {
                        CANVAS_LOCAL_PORT_TOP_PAD
                            + (left_handles.len() as f32 * CANVAS_LOCAL_PORT_SLOT_HEIGHT)
                            + 6.0
                    }
                    CanvasSide::Right if !right_handles.is_empty() => {
                        CANVAS_LOCAL_PORT_TOP_PAD
                            + (right_handles.len() as f32 * CANVAS_LOCAL_PORT_SLOT_HEIGHT)
                            + 6.0
                    }
                    _ => 0.0,
                }
            } else {
                0.0
            };

            let coords = distribute_side_anchors(rect, side, entries.len(), reserved_top);
            for ((_, wire_idx, is_from), pos) in entries.into_iter().zip(coords) {
                if is_from {
                    from_anchors[wire_idx] = pos;
                } else {
                    to_anchors[wire_idx] = pos;
                }
            }
        }

        let mut wires = Vec::with_capacity(pending_tunnels.len() + total_forward_count);
        for (idx, tunnel) in pending_tunnels.into_iter().enumerate() {
            let (from_x, from_y) = from_anchors[idx];
            let (to_x, to_y) = to_anchors[idx];
            wires.push(CanvasWire {
                id: tunnel.id,
                from_node_id: tunnel.from_node_id,
                to_node_id: tunnel.to_node_id,
                from_x,
                from_y,
                to_x,
                to_y,
                from_side: tunnel.from_side,
                to_side: tunnel.to_side,
                kind: CanvasWireKind::SshTunnel {
                    is_jump: tunnel.is_jump,
                    status: tunnel.status,
                },
            });
        }

        for host in &hosts {
            for fwd in &host.forwards {
                let (local_side, local_anchor_y) = local_anchor_by_fwd
                    .get(fwd.id.as_str())
                    .copied()
                    .unwrap_or((
                        opposite_side(host.facing_local_side),
                        CANVAS_LOCAL_HEADER_HEIGHT * 0.5,
                    ));
                let from_x = match local_side {
                    CanvasSide::Left => local_x,
                    CanvasSide::Right => local_x + CANVAS_LOCAL_WIDTH,
                    CanvasSide::Top | CanvasSide::Bottom => local_x + CANVAS_LOCAL_WIDTH * 0.5,
                };
                let to_x = match fwd.host_side {
                    CanvasSide::Left => host.x,
                    CanvasSide::Right => host.x + host.width,
                    CanvasSide::Top | CanvasSide::Bottom => host.x + host.width * 0.5,
                };
                wires.push(CanvasWire {
                    id: format!("fwd:{}:{}", host.connection_id, fwd.id),
                    from_node_id: CANVAS_LOCAL_NODE_ID.to_string(),
                    to_node_id: host.connection_id.clone(),
                    from_x,
                    from_y: local_y + local_anchor_y,
                    to_x,
                    to_y: host.y + fwd.port_anchor_y,
                    from_side: local_side,
                    to_side: fwd.host_side,
                    kind: CanvasWireKind::Forward {
                        forward_id: fwd.id.clone(),
                        session_id: fwd.session_id.clone(),
                        kind: fwd.kind,
                        bind_port: fwd.bind_port,
                        target_port: fwd.target_port,
                        state: fwd.state,
                        active_connections: fwd.active_connections,
                        bytes_total: fwd.bytes_sent.saturating_add(fwd.bytes_received),
                    },
                });
            }
        }

        let mut min_x = local_x;
        let mut min_y = local_y;
        let mut max_x = local_x + CANVAS_LOCAL_WIDTH;
        let mut max_y = local_y + local_height;
        for host in &hosts {
            min_x = min_x.min(host.x);
            min_y = min_y.min(host.y);
            max_x = max_x.max(host.x + host.width);
            max_y = max_y.max(host.y + host.height);
        }

        Self {
            local: CanvasLocalHub {
                id: CANVAS_LOCAL_NODE_ID.to_string(),
                x: local_x,
                y: local_y,
                width: CANVAS_LOCAL_WIDTH,
                height: local_height,
                active_forward_count,
                total_forward_count,
                left_handles,
                right_handles,
            },
            hosts,
            wires,
            min_x: min_x - CANVAS_MARGIN,
            min_y: min_y - CANVAS_MARGIN,
            max_x: max_x + CANVAS_MARGIN,
            max_y: max_y + CANVAS_MARGIN,
            active_forward_count,
            total_forward_count,
            attention_count,
        }
    }
}

pub fn runtime_canvas_visible(status: ConnectionTopologyStatus) -> bool {
    !matches!(
        status,
        ConnectionTopologyStatus::Disconnected | ConnectionTopologyStatus::Unknown
    )
}

pub fn host_card_height(forward_count: usize) -> f32 {
    if forward_count == 0 {
        CANVAS_HOST_HEADER_HEIGHT + CANVAS_HOST_NO_FORWARDS_FOOTER_HEIGHT
    } else {
        CANVAS_HOST_HEADER_HEIGHT
            + CANVAS_HOST_SECTION_LABEL_HEIGHT
            + (forward_count as f32 * CANVAS_HOST_FORWARD_ROW_HEIGHT)
            + CANVAS_HOST_BOTTOM_PAD
    }
}

#[derive(Clone, Copy, Debug)]
struct CanvasRect {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
}

impl CanvasRect {
    fn center_x(self) -> f32 {
        self.x + self.width * 0.5
    }

    fn center_y(self) -> f32 {
        self.y + self.height * 0.5
    }
}

/// Picks the cleanest facing sides between two cards using signed edge-to-edge gaps
/// rather than center X alone, switching to Top/Bottom when cards stack vertically or
/// overlap horizontally.
fn choose_connection_sides(from: CanvasRect, to: CanvasRect) -> (CanvasSide, CanvasSide) {
    let gap_right = to.x - (from.x + from.width);
    let gap_left = from.x - (to.x + to.width);
    let gap_bottom = to.y - (from.y + from.height);
    let gap_top = from.y - (to.y + to.height);

    let h_gap = gap_right.max(gap_left);
    let v_gap = gap_bottom.max(gap_top);

    let horizontal = if to.center_x() >= from.center_x() {
        (CanvasSide::Right, CanvasSide::Left)
    } else {
        (CanvasSide::Left, CanvasSide::Right)
    };
    let vertical = if to.center_y() >= from.center_y() {
        (CanvasSide::Bottom, CanvasSide::Top)
    } else {
        (CanvasSide::Top, CanvasSide::Bottom)
    };

    if h_gap > 0.0 && v_gap <= 0.0 {
        horizontal
    } else if v_gap > 0.0 && h_gap <= 0.0 {
        vertical
    } else if h_gap > 0.0 && v_gap > 0.0 {
        // Favor horizontal flow slightly so the default left-to-right tree stays crisp,
        // switching to vertical edges once vertical separation dominates.
        if v_gap > h_gap * 1.25 {
            vertical
        } else {
            horizontal
        }
    } else {
        // Overlapping cards: route along whichever center axis separates them more.
        let dx = (to.center_x() - from.center_x()).abs();
        let dy = (to.center_y() - from.center_y()).abs();
        if dy > dx { vertical } else { horizontal }
    }
}

fn distribute_side_anchors(
    rect: CanvasRect,
    side: CanvasSide,
    count: usize,
    reserved_top: f32,
) -> Vec<(f32, f32)> {
    if count == 0 {
        return Vec::new();
    }
    let (edge_start, edge_end, pad, max_step) = match side {
        CanvasSide::Left | CanvasSide::Right => {
            let top = if reserved_top > 0.0 && reserved_top < rect.height - 20.0 {
                rect.y + reserved_top
            } else {
                rect.y
            };
            (top, rect.y + rect.height, 20.0_f32, 26.0_f32)
        }
        CanvasSide::Top | CanvasSide::Bottom => (rect.x, rect.x + rect.width, 32.0_f32, 34.0_f32),
    };

    let usable_start = edge_start + pad.min((edge_end - edge_start) * 0.4);
    let usable_end = (edge_end - pad.min((edge_end - edge_start) * 0.4)).max(usable_start);
    let usable_span = usable_end - usable_start;
    let center = (usable_start + usable_end) * 0.5;

    let coords: Vec<f32> = if count == 1 {
        vec![center]
    } else {
        let desired_step = (usable_span / count as f32).clamp(14.0, max_step);
        let spread = desired_step * (count - 1) as f32;
        let step = if spread > usable_span {
            usable_span / (count - 1) as f32
        } else {
            desired_step
        };
        let actual_spread = step * (count - 1) as f32;
        let first = center - actual_spread * 0.5;
        (0..count).map(|i| first + i as f32 * step).collect()
    };

    coords
        .into_iter()
        .map(|pos| match side {
            CanvasSide::Left => (rect.x, pos),
            CanvasSide::Right => (rect.x + rect.width, pos),
            CanvasSide::Top => (pos, rect.y),
            CanvasSide::Bottom => (pos, rect.y + rect.height),
        })
        .collect()
}

fn opposite_side(side: CanvasSide) -> CanvasSide {
    match side {
        CanvasSide::Left => CanvasSide::Right,
        CanvasSide::Right => CanvasSide::Left,
        CanvasSide::Top => CanvasSide::Bottom,
        CanvasSide::Bottom => CanvasSide::Top,
    }
}

fn column_x_ltr(depth_from_root: usize) -> f32 {
    CANVAS_LOCAL_WIDTH
        + CANVAS_COLUMN_GAP_X
        + (depth_from_root as f32 * (CANVAS_HOST_WIDTH + CANVAS_HOP_GAP_X))
}

fn place_subtree_ltr(
    node: &ConnectionTopologyNode,
    depth_from_root: usize,
    top_y: f32,
    host_meta: &HashMap<String, CanvasHostMeta>,
    children_by_parent: &HashMap<&str, Vec<&ConnectionTopologyNode>>,
    positions: &mut HashMap<String, (f32, f32, f32)>,
) -> f32 {
    let fwd_count = host_meta
        .get(&node.connection_id)
        .map(|m| m.forwards.len())
        .unwrap_or(0);
    let self_h = host_card_height(fwd_count);
    let x = column_x_ltr(depth_from_root);

    let Some(children) = children_by_parent.get(node.connection_id.as_str()) else {
        positions.insert(node.connection_id.clone(), (x, top_y, self_h));
        return self_h;
    };

    let mut cursor_y = top_y;
    for (idx, child) in children.iter().enumerate() {
        if idx > 0 {
            cursor_y += CANVAS_ROW_GAP_Y;
        }
        cursor_y += place_subtree_ltr(
            child,
            depth_from_root + 1,
            cursor_y,
            host_meta,
            children_by_parent,
            positions,
        );
    }
    let children_span = (cursor_y - top_y).max(self_h);
    let centered_y = top_y + (children_span - self_h) * 0.5;
    positions.insert(node.connection_id.clone(), (x, centered_y, self_h));
    children_span
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ConnectionTopologyEdge;

    fn sample_node(
        id: &str,
        parent: Option<&str>,
        host: &str,
        status: ConnectionTopologyStatus,
        depth: usize,
    ) -> ConnectionTopologyNode {
        ConnectionTopologyNode {
            connection_id: id.to_string(),
            parent_connection_id: parent.map(ToOwned::to_owned),
            host: host.to_string(),
            port: 22,
            username: "tester".to_string(),
            status,
            depth,
            ref_count: 1,
            consumers: ConnectionTopologyConsumerSummary {
                terminals: 1,
                sftp: 0,
                port_forwards: 0,
                ide: 0,
                node_router: 0,
                public_mcp: 0,
                other: 0,
            },
        }
    }

    #[test]
    fn canvas_layout_balances_hosts_and_projects_forward_and_jump_wires() {
        let snapshot = ConnectionTopologySnapshot::new(
            vec![
                sample_node(
                    "conn-a",
                    None,
                    "edge.example",
                    ConnectionTopologyStatus::Active,
                    0,
                ),
                sample_node(
                    "conn-b",
                    None,
                    "lab.example",
                    ConnectionTopologyStatus::Active,
                    0,
                ),
                sample_node(
                    "conn-c",
                    Some("conn-b"),
                    "inner.example",
                    ConnectionTopologyStatus::Reconnecting,
                    1,
                ),
                sample_node(
                    "conn-dead",
                    None,
                    "closed.example",
                    ConnectionTopologyStatus::Disconnected,
                    0,
                ),
            ],
            vec![ConnectionTopologyEdge {
                parent_connection_id: "conn-b".to_string(),
                child_connection_id: "conn-c".to_string(),
            }],
        );

        let mut meta = HashMap::new();
        meta.insert(
            "conn-a".to_string(),
            CanvasHostMeta {
                display_name: Some("edge-node".to_string()),
                node_id: Some("node-a".to_string()),
                ide_count: 1,
                forwards: vec![
                    CanvasForwardInput {
                        id: "fwd-1".to_string(),
                        session_id: "node-a".to_string(),
                        description: "SOCKS5".to_string(),
                        kind: CanvasForwardKind::Dynamic,
                        bind_address: "127.0.0.1".to_string(),
                        bind_port: 1080,
                        target_host: String::new(),
                        target_port: 0,
                        state: CanvasForwardState::Active,
                        bytes_sent: 128,
                        bytes_received: 512,
                        active_connections: 1,
                    },
                    CanvasForwardInput {
                        id: "fwd-2".to_string(),
                        session_id: "node-a".to_string(),
                        description: "Webhook".to_string(),
                        kind: CanvasForwardKind::Remote,
                        bind_address: "127.0.0.1".to_string(),
                        bind_port: 8080,
                        target_host: "127.0.0.1".to_string(),
                        target_port: 18080,
                        state: CanvasForwardState::Stopped,
                        bytes_sent: 0,
                        bytes_received: 0,
                        active_connections: 0,
                    },
                ],
                ..Default::default()
            },
        );

        let layout = ConnectionCanvasLayout::build(&snapshot, &meta, &HashMap::new());
        assert_eq!(layout.hosts.len(), 3);
        assert_eq!(layout.active_forward_count, 1);
        assert_eq!(layout.total_forward_count, 2);
        assert_eq!(layout.attention_count, 1);

        let host_a = layout
            .hosts
            .iter()
            .find(|h| h.connection_id == "conn-a")
            .unwrap();
        let host_b = layout
            .hosts
            .iter()
            .find(|h| h.connection_id == "conn-b")
            .unwrap();
        let host_c = layout
            .hosts
            .iter()
            .find(|h| h.connection_id == "conn-c")
            .unwrap();
        // Left-to-right flow: Local gateway -> depth 0 hosts -> depth 1 jump downstream
        assert!(layout.local.x + layout.local.width < host_a.x);
        assert_eq!(host_a.x, host_b.x);
        assert!(host_b.x + host_b.width < host_c.x);

        assert!(layout.local.left_handles.is_empty());
        assert_eq!(layout.local.right_handles.len(), 2);
        // 2 forwards for conn-a + 1 backbone SSH link for conn-b + 1 jump link conn-b->conn-c
        assert_eq!(layout.wires.len(), 4);
    }

    #[test]
    fn canvas_layout_updates_anchor_sides_when_host_dragged_across_local_hub() {
        let snapshot = ConnectionTopologySnapshot::new(
            vec![sample_node(
                "conn-a",
                None,
                "single.example",
                ConnectionTopologyStatus::Active,
                0,
            )],
            vec![],
        );
        let mut meta = HashMap::new();
        meta.insert(
            "conn-a".to_string(),
            CanvasHostMeta {
                display_name: None,
                node_id: Some("node-a".to_string()),
                ide_count: 0,
                forwards: vec![CanvasForwardInput {
                    id: "fwd-1".to_string(),
                    session_id: "node-a".to_string(),
                    description: "VNC".to_string(),
                    kind: CanvasForwardKind::Local,
                    bind_address: "127.0.0.1".to_string(),
                    bind_port: 15900,
                    target_host: "127.0.0.1".to_string(),
                    target_port: 5900,
                    state: CanvasForwardState::Active,
                    bytes_sent: 10,
                    bytes_received: 20,
                    active_connections: 1,
                }],
                ..Default::default()
            },
        );

        let default_layout = ConnectionCanvasLayout::build(&snapshot, &meta, &HashMap::new());
        assert_eq!(default_layout.hosts[0].facing_local_side, CanvasSide::Left);
        assert_eq!(default_layout.local.right_handles.len(), 1);

        let mut offsets = HashMap::new();
        offsets.insert("conn-a".to_string(), (-900.0, 0.0));
        let dragged_layout = ConnectionCanvasLayout::build(&snapshot, &meta, &offsets);
        assert_eq!(dragged_layout.hosts[0].facing_local_side, CanvasSide::Right);
        assert_eq!(dragged_layout.local.left_handles.len(), 1);
        assert!(dragged_layout.local.right_handles.is_empty());
        let mut reused = default_layout;
        reused.reposition(&offsets);
        assert_eq!(reused, dragged_layout);
        let row = &mut meta.get_mut("conn-a").unwrap().forwards[0];
        row.bytes_received = 94;
        row.active_connections = 3;
        reused.update_traffic(&meta);
        assert_eq!(reused.hosts[0].forwards[0].bytes_received, 94);
        assert!(matches!(
            reused.wires[0].kind,
            CanvasWireKind::Forward {
                bytes_total: 104,
                active_connections: 3,
                ..
            }
        ));
    }

    #[test]
    fn single_host_tunnel_wire_aligns_horizontally_on_card_midpoints() {
        let snapshot = ConnectionTopologySnapshot::new(
            vec![sample_node(
                "conn-a",
                None,
                "alpha.example",
                ConnectionTopologyStatus::Active,
                0,
            )],
            vec![],
        );
        let layout = ConnectionCanvasLayout::build(&snapshot, &HashMap::new(), &HashMap::new());
        assert_eq!(layout.wires.len(), 1);
        let wire = &layout.wires[0];
        assert_eq!(wire.from_side, CanvasSide::Right);
        assert_eq!(wire.to_side, CanvasSide::Left);
        assert!((wire.from_y - wire.to_y).abs() < 0.01);
        assert!((wire.from_y - (layout.local.y + layout.local.height * 0.5)).abs() < 0.01);
        assert!((wire.to_y - (layout.hosts[0].y + layout.hosts[0].height * 0.5)).abs() < 0.01);
    }

    #[test]
    fn multiple_hosts_spread_distinct_ordered_anchors_and_switch_to_vertical_edges() {
        let snapshot = ConnectionTopologySnapshot::new(
            vec![
                sample_node(
                    "conn-a",
                    None,
                    "a.example",
                    ConnectionTopologyStatus::Active,
                    0,
                ),
                sample_node(
                    "conn-b",
                    None,
                    "b.example",
                    ConnectionTopologyStatus::Active,
                    0,
                ),
                sample_node(
                    "conn-c",
                    None,
                    "c.example",
                    ConnectionTopologyStatus::Active,
                    0,
                ),
            ],
            vec![],
        );
        let layout = ConnectionCanvasLayout::build(&snapshot, &HashMap::new(), &HashMap::new());
        let mut from_ys: Vec<f32> = layout.wires.iter().map(|w| w.from_y).collect();
        from_ys.sort_by(f32::total_cmp);
        assert_eq!(from_ys.len(), 3);
        assert!(from_ys[0] < from_ys[1] && from_ys[1] < from_ys[2]);

        // Dragging conn-a directly above Local Hub switches the link to Top -> Bottom.
        let mut offsets = HashMap::new();
        let base_host_a = layout
            .hosts
            .iter()
            .find(|h| h.connection_id == "conn-a")
            .unwrap();
        offsets.insert(
            "conn-a".to_string(),
            (
                layout.local.x - base_host_a.x,
                layout.local.y - base_host_a.y - 220.0,
            ),
        );
        let vertical_layout = ConnectionCanvasLayout::build(&snapshot, &HashMap::new(), &offsets);
        let wire_a = vertical_layout
            .wires
            .iter()
            .find(|w| w.to_node_id == "conn-a")
            .unwrap();
        assert_eq!(wire_a.from_side, CanvasSide::Top);
        assert_eq!(wire_a.to_side, CanvasSide::Bottom);
    }
}
