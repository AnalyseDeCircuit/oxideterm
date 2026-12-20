// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::rc::Rc;

use gpui::Context;
use oxideterm_topology::NodeId;

use super::{CanvasWindowRequest, ConnectionCanvasView};
use crate::CanvasActions;

impl ConnectionCanvasView {
    pub(super) fn build_canvas_actions(&self, cx: &mut Context<Self>) -> CanvasActions {
        let dispatch = &self.bindings.dispatch;
        let view = cx.weak_entity();
        let host_tools = self.host_tools.clone();

        CanvasActions {
            on_begin_node_drag: Rc::new({
                let host_tools = host_tools.clone();
                let view = view.clone();
                let workspace_preview = self.workspace_preview;
                move |target_id, event, window, cx| {
                    // The browser also exposes node actions by double-click.
                    if workspace_preview
                        && event.click_count == 2
                        && let Some(view) = view.upgrade()
                        && let Some(host) = view
                            .read(cx)
                            .layout
                            .as_ref()
                            .and_then(|layout| {
                                layout.hosts.iter().find(|h| h.connection_id == target_id)
                            })
                            .cloned()
                    {
                        let mount = (view.entity_id(), window.window_handle().window_id());
                        host_tools.update(cx, |tools, cx| {
                            tools.dismiss_canvas_overlays(cx);
                            tools.open_canvas_node_menu(&host, mount, event, window, cx);
                        });
                        return;
                    }
                    host_tools.update(cx, |host_tools, cx| {
                        host_tools.dismiss_topology_menu(cx);
                        host_tools.dismiss_canvas_overlays(cx);
                        host_tools.begin_canvas_node_drag(target_id, event, cx);
                    });
                }
            }),
            on_select_node: Rc::new({
                let host_tools = host_tools.clone();
                move |id, cx| {
                    host_tools.update(cx, |host_tools, cx| {
                        host_tools.select_canvas_node(Some(id), cx);
                    });
                }
            }),
            on_hover_node: Rc::new({
                let host_tools = host_tools.clone();
                move |id, cx| {
                    host_tools.update(cx, |host_tools, cx| {
                        host_tools.hover_canvas_node(id, cx);
                    });
                }
            }),
            on_hover_forward: Rc::new({
                let host_tools = host_tools.clone();
                move |id, cx| {
                    host_tools.update(cx, |host_tools, cx| {
                        host_tools.hover_canvas_forward(id, cx);
                    });
                }
            }),
            on_open_terminal: Rc::new({
                let dispatch = dispatch.clone();
                move |node_id, event, window, cx| {
                    dispatch(
                        CanvasWindowRequest::OpenTerminal {
                            node_id,
                            split: event.modifiers.control,
                        },
                        window,
                        cx,
                    );
                }
            }),
            on_open_sftp: Rc::new({
                let dispatch = dispatch.clone();
                move |node_id, window, cx| {
                    dispatch(CanvasWindowRequest::OpenSftp(node_id), window, cx);
                }
            }),
            on_open_forwards: Rc::new({
                let dispatch = dispatch.clone();
                move |node_id, window, cx| {
                    dispatch(CanvasWindowRequest::OpenForwards(node_id), window, cx);
                }
            }),
            on_open_ide: Rc::new({
                let dispatch = dispatch.clone();
                move |node_id, window, cx| {
                    dispatch(CanvasWindowRequest::OpenIde(node_id), window, cx);
                }
            }),
            on_focus_non_ssh_node: Rc::new({
                let dispatch = dispatch.clone();
                move |id, window, cx| {
                    dispatch(CanvasWindowRequest::FocusNonSsh(id), window, cx);
                }
            }),
            on_open_node_menu: Rc::new(move |host, event, window, cx| {
                let Some(view) = view.upgrade() else {
                    return;
                };
                let mount = (view.entity_id(), window.window_handle().window_id());
                view.update(cx, |view, cx| {
                    view.update_camera(cx, |host_tools, cx| {
                        host_tools.dismiss_canvas_overlays(cx);
                        host_tools.open_canvas_node_menu(&host, mount, event, window, cx);
                    });
                });
            }),
            on_toggle_forward: Rc::new({
                let dispatch = dispatch.clone();
                move |host, fwd, window, cx| {
                    let Some(node_id) = host.node_id.map(NodeId::new).or_else(|| {
                        (!fwd.session_id.is_empty()).then(|| NodeId::new(fwd.session_id))
                    }) else {
                        return;
                    };
                    dispatch(
                        CanvasWindowRequest::ToggleForward {
                            node_id,
                            connection_id: host.connection_id,
                            forward_id: fwd.id,
                            live: fwd.state.is_live(),
                        },
                        window,
                        cx,
                    );
                }
            }),
        }
    }
}
