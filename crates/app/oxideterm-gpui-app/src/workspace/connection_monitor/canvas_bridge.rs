// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

mod non_ssh;

use std::collections::HashMap;
use std::rc::Rc;

use oxideterm_connection_monitor::ConnectionPoolEntryState;
use oxideterm_forwarding::{ForwardStatus, ForwardType};
use oxideterm_gpui_host_tools::{
    CanvasFrameInput, CanvasPoolEntry, CanvasTopologyFrame, CanvasViewBindings,
    CanvasWindowRequest, ConnectionCanvasView, LocalGatewayTelemetry,
};
use oxideterm_topology::{
    CanvasForwardInput, CanvasForwardKind, CanvasForwardState, CanvasHostMeta,
    ConnectionTopologySnapshot,
};

use super::*;
use crate::workspace::forwards::{ForwardingRuntimeOperation, ForwardingRuntimeService};

impl WorkspaceApp {
    pub(in crate::workspace) fn render_connection_canvas(
        &mut self,
        tab_id: TabId,
        kind: &TabKind,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let surface_key = if *kind == TabKind::Topology {
            "topology"
        } else {
            "runtime"
        };
        if *kind == TabKind::ConnectionPool {
            // Restored connection-pool tabs still open the runtime overview.
            self.host_tools
                .update(cx, |host_tools, _| host_tools.reset_runtime_section());
        }
        if let Some(view) = self
            .tab_host
            .read(cx)
            .connection_canvases
            .get(&tab_id)
            .cloned()
        {
            view.update(cx, |view, _| view.invalidate_projection());
            return view.clone().into_any_element();
        }
        let owner = cx.weak_entity();
        let frame_owner = owner.clone();
        let bindings = CanvasViewBindings {
            frame: Rc::new(move |cx, cached| {
                let owner = frame_owner.upgrade()?;
                Some(
                    owner
                        .read(cx)
                        .connection_canvas_frame(surface_key, owner.clone(), cached, cx),
                )
            }),
            dispatch: Rc::new(move |request, window, cx| {
                let _ = owner.update(cx, |this, cx| {
                    this.dispatch_canvas_request(request, window, cx)
                });
            }),
        };
        let view = cx.new(|cx| {
            ConnectionCanvasView::new(self.host_tools.clone(), surface_key, bindings, cx)
        });
        self.tab_host.update(cx, |tabs, _| {
            tabs.connection_canvases.insert(tab_id, view.clone());
        });
        view.into_any_element()
    }

    fn connection_canvas_frame(
        &self,
        surface_key: &'static str,
        owner: Entity<Self>,
        cached: Option<CanvasTopologyFrame>,
        cx: &App,
    ) -> CanvasFrameInput {
        CanvasFrameInput {
            tokens: self.tokens,
            i18n: self.i18n.clone(),
            mono_font: settings_mono_font_family(self.settings_store.settings()),
            has_background: self.background_surface_active(surface_key),
            selectable_text: self.host_tools_text_for_entity(owner, cx),
            topology: cached
                .or_else(|| self.project_canvas_topology(cx))
                .map(|mut topology| {
                    topology.ssh_tools = self.canvas_ssh_tools();
                    topology
                }),
        }
    }

    fn project_canvas_topology(&self, cx: &App) -> Option<CanvasTopologyFrame> {
        let host_tools = self.host_tools.read(cx);
        let base_snapshot = host_tools.topology_snapshot()?;
        let pool_stats = host_tools.pool_stats_snapshot();
        let pool_entries = host_tools
            .pool_summaries_snapshot()
            .iter()
            .filter(|row| {
                matches!(
                    row.state,
                    ConnectionPoolEntryState::LinkDown
                        | ConnectionPoolEntryState::Reconnecting
                        | ConnectionPoolEntryState::Error(_)
                )
            })
            .map(|summary| CanvasPoolEntry {
                node_id: self.node_router.node_id_for_connection(&summary.id),
                summary: summary.clone(),
            })
            .collect();
        let mut forward_snapshots = self
            .forwarding_service
            .registry()
            .list_forward_snapshots_by_connection();

        let mut standalone_by_connection = HashMap::new();
        for (endpoint_id, runtime) in &self.standalone_sftp_sessions {
            standalone_by_connection
                .entry(runtime.connection_id.as_str())
                .or_insert((endpoint_id, runtime));
        }
        let mut host_meta = HashMap::new();
        let mut total_bytes_sent = 0_u64;
        let mut total_bytes_received = 0_u64;

        for node in &base_snapshot.nodes {
            let node_id = self.node_router.node_id_for_connection(&node.connection_id);
            let display_name = node_id
                .as_ref()
                .and_then(|id| self.ssh_nodes.get(id))
                .map(|n| n.title.clone())
                .filter(|t| !t.trim().is_empty());
            let ide_count = node_id
                .as_ref()
                .map(|id| {
                    self.ide_workspace
                        .read(cx)
                        .open_project_count_for_node(id, cx)
                })
                .unwrap_or(0);

            let forwards = forward_snapshots
                .remove(&node.connection_id)
                .map(|snaps| {
                    snaps
                        .into_iter()
                        .map(|snap| {
                            total_bytes_sent =
                                total_bytes_sent.saturating_add(snap.stats.bytes_sent);
                            total_bytes_received =
                                total_bytes_received.saturating_add(snap.stats.bytes_received);
                            let session_node_id =
                                ForwardingRuntimeService::node_id_for_session(&snap.session_id)
                                    .map(|id| id.0)
                                    .or_else(|| node_id.as_ref().map(|id| id.0.clone()))
                                    .unwrap_or(snap.session_id);
                            CanvasForwardInput {
                                id: snap.rule.id,
                                session_id: session_node_id,
                                description: snap.rule.description,
                                kind: map_forward_kind(snap.rule.forward_type),
                                bind_address: snap.rule.bind_address,
                                bind_port: snap.rule.bind_port,
                                target_host: snap.rule.target_host,
                                target_port: snap.rule.target_port,
                                state: map_forward_state(&snap.rule.status),
                                bytes_sent: snap.stats.bytes_sent,
                                bytes_received: snap.stats.bytes_received,
                                active_connections: snap.stats.active_connections,
                            }
                        })
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();

            let standalone_sftp = if node_id.is_none() {
                standalone_by_connection
                    .get(node.connection_id.as_str())
                    .map(|(endpoint_id, runtime)| {
                        (
                            format!("standalone-sftp:{endpoint_id}"),
                            runtime.title.clone(),
                        )
                    })
            } else {
                None
            };
            let (non_ssh_id, display_name, protocol_badge) =
                if let Some((non_ssh_id, sftp_title)) = standalone_sftp {
                    (
                        Some(non_ssh_id),
                        display_name.or(Some(sftp_title)),
                        Some("SFTP".to_string()),
                    )
                } else if node_id.is_none()
                    && node.consumers.sftp > 0
                    && node.consumers.terminals == 0
                    && forwards.is_empty()
                {
                    (None, display_name, Some("SFTP".to_string()))
                } else {
                    (None, display_name, Some("SSH".to_string()))
                };

            host_meta.insert(
                node.connection_id.clone(),
                CanvasHostMeta {
                    display_name,
                    node_id: node_id.map(|id| id.0),
                    non_ssh_id,
                    protocol_badge,
                    detail_subtitle: None,
                    ide_count,
                    forwards,
                },
            );
        }

        let known_ssh_ids = base_snapshot
            .nodes
            .iter()
            .map(|n| n.connection_id.as_str())
            .collect();
        let mut nodes = Vec::new();
        let mut edges = Vec::new();

        // Include active non-SSH connection modes (Mosh, ET, Telnet, Serial, Docker,
        // BLE, RDP/VNC/SPICE, FTP/FTPS, Container file sessions) alongside SSH nodes.
        self.append_non_ssh_canvas_nodes(
            &known_ssh_ids,
            &mut nodes,
            &mut edges,
            &mut host_meta,
            cx,
        );

        let local_terminals = self.tab_host.read(cx).local_sessions.len();
        let telemetry = LocalGatewayTelemetry {
            active_connections: pool_stats
                .as_ref()
                .map(|s| s.active_connections)
                .unwrap_or(0),
            idle_connections: pool_stats.as_ref().map(|s| s.idle_connections).unwrap_or(0),
            terminals: pool_stats.as_ref().map(|s| s.total_terminals).unwrap_or(0),
            local_terminals,
            sftp_sessions: pool_stats
                .as_ref()
                .map(|s| s.total_sftp_sessions)
                .unwrap_or(0),
            ide_projects: self.ide_workspace.read(cx).open_project_count(cx),
            total_bytes_sent,
            total_bytes_received,
        };

        let snapshot = if nodes.is_empty() && edges.is_empty() {
            base_snapshot
        } else {
            let nodes = base_snapshot.nodes.iter().cloned().chain(nodes).collect();
            let edges = base_snapshot.edges.iter().cloned().chain(edges).collect();
            ConnectionTopologySnapshot::new(nodes, edges).into()
        };
        Some(CanvasTopologyFrame {
            snapshot,
            host_meta,
            ssh_tools: HashMap::new(),
            pool_entries,
            telemetry,
        })
    }

    fn canvas_ssh_tools(&self) -> HashMap<String, oxideterm_gpui_host_tools::CanvasNodeTools> {
        self.node_router
            .available_ssh_tools_by_node()
            .into_iter()
            .map(|(node, tools)| {
                (
                    node.0,
                    oxideterm_gpui_host_tools::CanvasNodeTools {
                        sftp: tools.sftp,
                        ide: tools.ide,
                        port_forwarding: tools.port_forwarding,
                        drill_down: tools.drill_down,
                    },
                )
            })
            .collect()
    }

    fn dispatch_canvas_request(
        &mut self,
        request: CanvasWindowRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match request {
            CanvasWindowRequest::NavigateSession(node_id) => {
                self.active_ssh_node_id = Some(node_id);
                self.close_session_manager_sidebar_search(cx);
                self.set_sidebar_section(SidebarSection::Sessions, cx);
                cx.notify();
            }
            CanvasWindowRequest::OpenTerminal { node_id, split } => {
                if let Some(title) = self.ssh_nodes.get(&node_id).map(|node| node.title.clone()) {
                    let _ = self.queue_ssh_terminal_tab_for_existing_node(
                        node_id, None, title, split, window, cx,
                    );
                }
            }
            CanvasWindowRequest::OpenSftp(node_id) => self.open_sftp_tab(node_id, window, cx),
            CanvasWindowRequest::OpenForwards(node_id) => {
                self.open_forwards_tab(node_id, window, cx)
            }
            CanvasWindowRequest::OpenIde(node_id) => {
                self.open_ide_folder_picker_tab(node_id, window, cx)
            }
            CanvasWindowRequest::DeployPublicKey(node_id) => {
                self.open_deploy_public_key_dialog(node_id, cx);
            }
            CanvasWindowRequest::FocusNonSsh(id) => self.focus_non_ssh_canvas_node(&id, window, cx),
            CanvasWindowRequest::DisconnectSsh(node_id) => {
                self.request_disconnect_ssh_node(&node_id, window, cx)
            }
            CanvasWindowRequest::DisconnectNonSsh(id) => {
                self.disconnect_non_ssh_canvas_node(&id, window, cx)
            }
            CanvasWindowRequest::ToggleForward {
                node_id,
                connection_id,
                forward_id,
                live,
            } => {
                let (op, message_key) = if live {
                    (
                        ForwardingRuntimeOperation::Stop { forward_id },
                        "forwards.messages.stopped",
                    )
                } else {
                    (
                        ForwardingRuntimeOperation::Restart { forward_id },
                        "forwards.messages.restarted",
                    )
                };
                self.forwarding.update(cx, |forwarding, _| {
                    forwarding.request_node_operation(
                        node_id,
                        Some(connection_id),
                        message_key,
                        op,
                    );
                });
            }
            CanvasWindowRequest::Refresh => self.sync_host_tools_lifecycle(true, cx),
            CanvasWindowRequest::NewConnection => self.open_new_connection_form(window, cx),
            CanvasWindowRequest::DismissOutsideMenu => {
                self.dismiss_transient_workspace_overlays_from_outside_pointer(window, cx);
            }
            CanvasWindowRequest::ShowTooltip { label, x, y } => {
                self.queue_workspace_tooltip(label.clone(), label, x, y, cx);
            }
            CanvasWindowRequest::ClearTooltip(label) => self.clear_workspace_tooltip(&label, cx),
        }
    }
}

fn map_forward_kind(kind: ForwardType) -> CanvasForwardKind {
    match kind {
        ForwardType::Local => CanvasForwardKind::Local,
        ForwardType::Remote => CanvasForwardKind::Remote,
        ForwardType::Dynamic => CanvasForwardKind::Dynamic,
    }
}

fn map_forward_state(status: &ForwardStatus) -> CanvasForwardState {
    match status {
        ForwardStatus::Starting => CanvasForwardState::Starting,
        ForwardStatus::Active => CanvasForwardState::Active,
        ForwardStatus::Stopped => CanvasForwardState::Stopped,
        ForwardStatus::Error => CanvasForwardState::Error,
        ForwardStatus::Suspended => CanvasForwardState::Suspended,
    }
}
