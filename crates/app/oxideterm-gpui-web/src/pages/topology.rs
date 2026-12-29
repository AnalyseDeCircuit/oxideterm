use super::*;
use crate::demo::Drive;
use oxideterm_gpui_host_tools::{
    CanvasFrameInput, CanvasNodeTools, CanvasTopologyFrame, CanvasViewBindings,
    CanvasWindowRequest as Request, ConnectionCanvasView, HostToolsText, LocalGatewayTelemetry,
};
use oxideterm_topology::{
    CanvasHostMeta, ConnectionTopologyNode, ConnectionTopologySnapshot,
    ConnectionTopologyStatus as Status,
};
use oxideterm_workspace::{SplitDirection, TabId};
use std::{
    collections::{BTreeMap, HashMap},
    rc::Rc,
};

enum GraphTarget {
    Node(String),
    Files(TabId),
    Bluetooth(String),
}

impl Workspace {
    pub(crate) fn mount_canvas(&mut self, id: TabId, runtime: bool, cx: &mut Context<Self>) {
        let Some(monitor) = self.tools.monitor.as_ref() else {
            return;
        };
        let controls = monitor.read(cx).graph_controls();
        let owner = cx.weak_entity();
        let frame_owner = owner.clone();
        let bindings = CanvasViewBindings {
            frame: Rc::new(move |cx, _| {
                let workspace = frame_owner.upgrade()?;
                Some(workspace.read(cx).canvas_frame(cx))
            }),
            dispatch: Rc::new(move |request, w, cx| {
                let _ = owner.update(cx, |host, cx| host.canvas_request(request, w, cx));
            }),
        };
        let key = if runtime { "runtime" } else { "topology" };
        let view =
            cx.new(|cx| ConnectionCanvasView::new(controls, key, bindings, cx).workspace_preview());
        self.pages.canvases.insert(id, view);
    }

    pub(crate) fn dismiss_canvas_menu(&self, cx: &mut Context<Self>) -> bool {
        self.tools.monitor.as_ref().is_some_and(|monitor| {
            let controls = monitor.read(cx).graph_controls();
            controls.read(cx).topology_menu().is_some()
                && controls.update(cx, |c, cx| c.dismiss_topology_menu(cx))
        })
    }

    fn canvas_request(&mut self, request: Request, w: &mut Window, cx: &mut Context<Self>) {
        match request {
            Request::OpenTerminal { node_id, split } if self.ready => self.new_terminal(
                node_id.0,
                split.then_some(SplitDirection::Horizontal),
                w,
                cx,
            ),
            Request::NavigateSession(id) => self.reveal_session_node(&id.0, w, cx),
            Request::OpenSftp(id) if self.node_allows_sftp(&id.0) => self.open_node_sftp(&id.0, cx),
            Request::OpenIde(id) if self.node_allows_ide(&id.0) => self.open_node_ide(&id.0, w, cx),
            Request::OpenForwards(id) if self.node_allows_port_forwarding(&id.0) => {
                self.open_node_forwards(&id.0, cx)
            }
            Request::FocusNonSsh(key) => {
                // Resolve against open consumers again: a file tab can close while the menu is up.
                match self.workspace_topology(cx).1.get(&key) {
                    Some(GraphTarget::Files(tab)) if self.sftp_tab_allowed(*tab, cx) => {
                        self.activate_page(*tab, cx)
                    }
                    Some(GraphTarget::Bluetooth(node)) => self.reveal_session_node(node, w, cx),
                    _ => return,
                }
            }
            Request::Refresh => cx.notify(),
            Request::NewConnection => self.action(crate::host::Action::NewConnection, w, cx),
            Request::DismissOutsideMenu => {
                self.dismiss_canvas_menu(cx);
            }
            Request::ShowTooltip { label, x, y } => self.hint(
                format!("canvas-{label}"),
                Some((label, point(px(x), px(y)))),
                cx,
            ),
            Request::ClearTooltip(label) => self.hint(format!("canvas-{label}"), None, cx),
            _ => {}
        }
    }

    fn canvas_frame(&self, cx: &App) -> CanvasFrameInput {
        let (snapshot, targets) = self.workspace_topology(cx);
        let mut host_meta = HashMap::new();
        let mut ssh_tools = HashMap::new();
        let mut telemetry = LocalGatewayTelemetry::default();
        for node in &snapshot.nodes {
            let id = &node.connection_id;
            let mut meta = CanvasHostMeta {
                ide_count: node.consumers.ide,
                ..Default::default()
            };
            match targets.get(id) {
                Some(GraphTarget::Node(key)) => {
                    meta.node_id = Some(key.clone());
                    ssh_tools.insert(
                        key.clone(),
                        CanvasNodeTools {
                            sftp: self.node_allows_sftp(key),
                            ide: self.node_allows_ide(key),
                            port_forwarding: self.node_allows_port_forwarding(key),
                            drill_down: false,
                        },
                    );
                }
                Some(GraphTarget::Files(_)) => {
                    meta.non_ssh_id = Some(id.clone());
                    meta.protocol_badge = Some("SFTP".into());
                }
                Some(GraphTarget::Bluetooth(_)) => {
                    meta.non_ssh_id = Some(id.clone());
                    meta.protocol_badge = Some("BLE".into());
                    meta.display_name = Some(node.host.clone());
                }
                None => continue,
            }
            host_meta.insert(id.clone(), meta);
            telemetry.active_connections += usize::from(node.status == Status::Active);
            telemetry.terminals += node.consumers.terminals;
        }
        telemetry.local_terminals = self
            .sessions
            .values()
            .filter(|s| !s.is_ble() && s.node == "local")
            .count();
        telemetry.sftp_sessions = self
            .files
            .as_ref()
            .map_or(0, |files| files.sftp_pages.len());
        telemetry.ide_projects = self.projects.project_count();
        CanvasFrameInput {
            tokens: self.tokens,
            i18n: self.i18n.clone(),
            mono_font: self.tokens.metrics.markdown_code_font_family.into(),
            has_background: false,
            selectable_text: HostToolsText::new(|_, _, _, s, c, _| {
                div().text_color(rgb(c)).child(s).into_any_element()
            }),
            topology: Some(CanvasTopologyFrame {
                snapshot: snapshot.into(),
                host_meta,
                ssh_tools,
                telemetry,
                pool_entries: Vec::new(),
            }),
        }
    }
    fn workspace_topology(
        &self,
        cx: &App,
    ) -> (ConnectionTopologySnapshot, HashMap<String, GraphTarget>) {
        let mut nodes = BTreeMap::new();
        let mut targets = HashMap::new();
        let mut consume =
            |drive: Drive,
             target: GraphTarget,
             consumer: fn(&mut oxideterm_topology::ConnectionTopologyConsumerSummary),
             status: Status| {
                let (id, host, port, username) = match drive {
                    Drive::Node(id) if id == "local" => return,
                    Drive::Node(id) => {
                        let row = self.catalog_data.items.iter().find(|r| r.id() == id);
                        (
                            format!("node:{id}"),
                            row.map_or_else(|| id.clone(), |r| r.host.clone()),
                            row.map_or(0, |r| r.port as u16),
                            row.map_or_else(String::new, |r| r.username.clone()),
                        )
                    }
                    Drive::Endpoint {
                        host,
                        port,
                        username,
                    } => (
                        format!("endpoint:{}:{username}{host}:{port}", username.len()),
                        host,
                        port,
                        username,
                    ),
                };
                let node = nodes
                    .entry(id.clone())
                    .or_insert_with(|| ConnectionTopologyNode {
                        connection_id: id.clone(),
                        parent_connection_id: None,
                        host,
                        port,
                        username,
                        status,
                        depth: 0,
                        ref_count: 0,
                        consumers: Default::default(),
                    });
                consumer(&mut node.consumers);
                node.ref_count = node.consumers.total() as u64;
                if status == Status::Active
                    || (status == Status::Connecting && node.status != Status::Active)
                {
                    node.status = status;
                }
                targets
                    .entry(id)
                    .and_modify(|existing| {
                        if let (GraphTarget::Files(a), GraphTarget::Files(b)) = (existing, &target)
                            && b.0 < a.0
                        {
                            *a = *b;
                        }
                    })
                    .or_insert(target);
            };
        for s in self.sessions.values().filter(|s| !s.is_ble()) {
            let status = if s.connected(self.ready) {
                Status::Active
            } else if s.writable(self.ready) {
                Status::Connecting
            } else {
                Status::LinkDown
            };
            consume(
                Drive::Node(s.node.clone()),
                GraphTarget::Node(s.node.clone()),
                |c| c.terminals += 1,
                status,
            );
        }
        if let Some(files) = &self.files {
            for (tab, p) in &files.sftp_pages {
                let target = &p.read(cx).target;
                let [(left, _), (right, _)] = target.panes();
                for drive in std::iter::once(right.clone()).chain((left != right).then_some(left)) {
                    let action = match &drive {
                        Drive::Node(id) => GraphTarget::Node(id.clone()),
                        Drive::Endpoint { .. } => GraphTarget::Files(*tab),
                    };
                    consume(drive, action, |c| c.sftp += 1, Status::Active);
                }
            }
            for node in self.projects.project_nodes() {
                consume(
                    Drive::Node(node.into()),
                    GraphTarget::Node(node.into()),
                    |c| c.ide += 1,
                    Status::Active,
                );
            }
        }
        for (session_id, session) in self.sessions.iter().filter(|(_, s)| s.is_ble()) {
            let id = format!("ble:{}", session_id.0);
            let status = if session.connected(self.ready) {
                Status::Active
            } else {
                Status::LinkDown
            };
            nodes.insert(
                id.clone(),
                ConnectionTopologyNode {
                    connection_id: id.clone(),
                    parent_connection_id: None,
                    host: session.title.clone(),
                    port: 0,
                    username: String::new(),
                    status,
                    depth: 0,
                    ref_count: 1,
                    consumers: oxideterm_topology::ConnectionTopologyConsumerSummary {
                        other: 1,
                        ..Default::default()
                    },
                },
            );
            targets.insert(id, GraphTarget::Bluetooth(session.node.clone()));
        }
        (
            ConnectionTopologySnapshot::new(nodes.into_values().collect(), vec![]),
            targets,
        )
    }
}
