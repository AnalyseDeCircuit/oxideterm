// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use gpui::{
    AnyElement, App, Context, CursorStyle, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, PinchEvent, Render, ScrollEvent, SharedString, Window, div, prelude::*, px, rgb,
};
use oxideterm_connection_monitor::ConnectionPoolEntryState;
use oxideterm_gpui_ui::{
    icons::LucideIcon,
    motion::{MotionDuration, fade_in},
};

use super::{
    CanvasFrameInput, CanvasLayouts, CanvasTopologyFrame, CanvasViewport, ConnectionCanvasView,
};
use crate::{
    CanvasLabels, HostToolsEntity, connection_monitor_surface_bg, host_tools_center_state,
    render_canvas_minimap, render_host_matrix_card, render_local_hub_card,
    runtime_canvas_backdrop_and_wires,
};

impl Render for ConnectionCanvasView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let stamp = self.host_tools.read(cx).last_pool_refresh;
        let cached = self
            .projection
            .take()
            .filter(|_| !self.workspace_preview && self.projection_time == stamp);
        let reuse = cached.is_some();
        self.projection_time = stamp;
        let Some(mut frame) = (self.bindings.frame)(cx, cached) else {
            return div().into_any_element();
        };
        let window_id = window.window_handle().window_id();
        if self.window_id != Some(window_id) {
            self.window_id = Some(window_id);
            self.viewport = None;
        }
        let content = if let Some(topology) = frame.topology.take() {
            self.render_canvas(&frame, topology, reuse, cx)
        } else {
            self.layout = None;
            self.layouts = None;
            self.render_loading(&frame, cx)
        };

        if self.surface_key != "runtime" {
            return content;
        }

        let theme = frame.tokens.ui;
        let active_section = self.host_tools.read(cx).active_runtime_section;
        let content = fade_in(
            &frame.tokens,
            SharedString::from(format!("runtime-page-{active_section:?}")),
            div()
                .w_full()
                .min_w_0()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .overflow_hidden()
                .child(content),
            MotionDuration::Micro,
        );
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(connection_monitor_surface_bg(
                theme.bg,
                frame.has_background,
            ))
            .text_size(px(frame.tokens.metrics.ui_text_sm))
            .text_color(rgb(theme.text))
            .child(content)
            .into_any_element()
    }
}

impl ConnectionCanvasView {
    fn render_loading(&self, frame: &CanvasFrameInput, cx: &mut Context<Self>) -> AnyElement {
        let theme = frame.tokens.ui;
        div()
            .id((
                gpui::ElementId::from("runtime-unified-loading"),
                SharedString::from(self.surface_key),
            ))
            .size_full()
            .bg(connection_monitor_surface_bg(
                theme.bg,
                frame.has_background,
            ))
            .child(host_tools_center_state(
                LucideIcon::RefreshCw.path(),
                theme.text_muted,
                frame.i18n.t("connections.monitor.loading"),
                &frame.selectable_text,
                cx,
            ))
            .into_any_element()
    }

    fn render_canvas(
        &mut self,
        frame: &CanvasFrameInput,
        mut topology: CanvasTopologyFrame,
        reuse: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = frame.tokens.ui;
        let has_background = frame.has_background;
        let host_tools = self.host_tools.read(cx);
        let canvas_state = host_tools.runtime_canvas_state();
        let transform = host_tools.topology_transform();
        let topology_dragging = host_tools.topology_dragging();
        let node_dragging = canvas_state.node_drag.is_some();
        let mount = self
            .window_id
            .map(|window| (cx.entity().entity_id(), window));
        let topology_menu = host_tools
            .topology_menu()
            .filter(|menu| menu.canvas_mount == mount);
        let selected_node_id = canvas_state.selected_node_id.clone();
        let hovered_node_id = canvas_state.hovered_node_id.clone();
        let hovered_forward_id = canvas_state.hovered_forward_id.clone();
        let filter = canvas_state.filter;
        let attention_open = canvas_state.attention_open;
        let fit_pending = canvas_state.fit_pending;
        let pulse_phase = host_tools.runtime_canvas_pulse_phase(frame.tokens.motion.enabled);

        self.layout = None;
        let (full_layout, layout) = if reuse && let Some(layouts) = &mut self.layouts {
            layouts.viewport(&canvas_state.node_offsets, filter, false)
        } else {
            CanvasLayouts::resolve(
                &mut self.layouts,
                &mut topology,
                &canvas_state.node_offsets,
                filter,
            )
        };
        self.layout = Some(layout.clone());

        let labels = CanvasLabels::from_i18n(&frame.i18n, self.workspace_preview);
        let actions = self.build_canvas_actions(cx);

        let backdrop = runtime_canvas_backdrop_and_wires(
            &frame.tokens,
            has_background,
            transform,
            &layout,
            selected_node_id.as_deref(),
            hovered_node_id.as_deref(),
            hovered_forward_id.as_deref(),
            pulse_phase,
            {
                let view = cx.weak_entity();
                let previous = self.viewport;
                move |ox, oy, w, h, window, cx| {
                    let changed = previous.is_none_or(|old| {
                        (old.origin.0 - ox).abs() > 1.0
                            || (old.origin.1 - oy).abs() > 1.0
                            || (old.size.0 - w).abs() > 2.0
                            || (old.size.1 - h).abs() > 2.0
                    });
                    if fit_pending || changed {
                        let view = view.clone();
                        let window_id = window.window_handle().window_id();
                        window.defer(cx, move |_, cx| {
                            let _ = view.update(cx, |view, cx| {
                                if view.window_id != Some(window_id) {
                                    return;
                                }
                                let viewport = CanvasViewport {
                                    origin: (ox, oy),
                                    size: (w, h),
                                };
                                if view.viewport.replace(viewport) != Some(viewport) {
                                    cx.notify();
                                }
                                if view.host_tools.read(cx).runtime_canvas_state().fit_pending {
                                    view.update_camera(cx, |_, _| ());
                                }
                            });
                        });
                    }
                }
            },
        );

        let mut canvas_viewport = div()
            .id(gpui::ElementId::from((
                gpui::ElementId::from("runtime-unified-canvas"),
                SharedString::from(self.surface_key),
            )))
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_hidden()
            .bg(connection_monitor_surface_bg(theme.bg, has_background))
            .cursor(if topology_dragging || node_dragging {
                CursorStyle::ClosedHand
            } else {
                CursorStyle::OpenHand
            })
            .on_scroll(cx.listener(|this, event: &ScrollEvent, _window, cx| {
                this.update_camera(cx, |host_tools, cx| {
                    host_tools.handle_canvas_scroll(event, cx);
                    host_tools.dismiss_topology_menu(cx);
                    host_tools.dismiss_canvas_overlays(cx);
                });
                cx.stop_propagation();
            }))
            .on_pinch(cx.listener(|this, event: &PinchEvent, _window, cx| {
                this.update_camera(cx, |host_tools, cx| {
                    host_tools.handle_canvas_pinch(event, cx);
                    host_tools.dismiss_topology_menu(cx);
                    host_tools.dismiss_canvas_overlays(cx);
                });
                cx.stop_propagation();
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener({
                    let dbl_layout = layout.clone();
                    move |this, event: &MouseDownEvent, _window, cx| {
                        if event.click_count >= 2 {
                            this.update_camera(cx, |host_tools, cx| {
                                host_tools.dismiss_topology_menu(cx);
                                host_tools.dismiss_canvas_overlays(cx);
                                host_tools.fit_canvas_to_view(&dbl_layout, cx);
                            });
                        } else {
                            this.update_camera(cx, |host_tools, cx| {
                                host_tools.dismiss_topology_menu(cx);
                                host_tools.dismiss_canvas_overlays(cx);
                                host_tools.select_canvas_node(None, cx);
                                host_tools.begin_topology_drag(event, cx);
                            });
                        }
                        cx.stop_propagation();
                    }
                }),
            )
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _window, cx| {
                if this.update_camera(cx, |host_tools, cx| {
                    host_tools.move_canvas_pointer(event, cx)
                }) {
                    cx.stop_propagation();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _event: &MouseUpEvent, _window, cx| {
                    if this
                        .host_tools
                        .update(cx, |host_tools, cx| host_tools.end_canvas_pointer(cx))
                    {
                        cx.stop_propagation();
                    }
                }),
            )
            .child(backdrop)
            .child(render_local_hub_card(
                &frame.tokens,
                has_background,
                transform,
                &layout.local,
                topology.telemetry,
                selected_node_id.as_deref() == Some(layout.local.id.as_str()),
                hovered_node_id.as_deref() == Some(layout.local.id.as_str()),
                frame.mono_font.as_ref(),
                &labels,
                &frame.selectable_text,
                &actions,
                cx,
            ));

        for host in &layout.hosts {
            // Keep interactive targets alive while the pointer crosses the viewport.
            if let Some(viewport) = self.viewport
                && !fit_pending
                && !node_dragging
                && topology_menu.is_none()
                && selected_node_id.as_deref() != Some(host.connection_id.as_str())
                && hovered_node_id.as_deref() != Some(host.connection_id.as_str())
                && !hovered_forward_id
                    .as_ref()
                    .is_some_and(|id| host.forwards.iter().any(|f| &f.id == id))
            {
                let x = host.x * transform.k + transform.x;
                let y = host.y * transform.k + transform.y;
                let margin = oxideterm_topology::CANVAS_MARGIN;
                if x > viewport.size.0 + margin
                    || y > viewport.size.1 + margin
                    || x + host.width * transform.k < -margin
                    || y + host.height * transform.k < -margin
                {
                    continue;
                }
            }
            let node_tools = host
                .node_id
                .as_ref()
                .and_then(|id| topology.ssh_tools.get(id).copied())
                .unwrap_or_default();
            canvas_viewport = canvas_viewport.child(render_host_matrix_card(
                &frame.tokens,
                has_background,
                transform,
                host,
                selected_node_id.as_deref() == Some(host.connection_id.as_str()),
                hovered_node_id.as_deref() == Some(host.connection_id.as_str()),
                hovered_forward_id.as_deref(),
                false,
                node_tools,
                &topology.ssh_tools,
                frame.mono_font.as_ref(),
                &labels,
                &frame.selectable_text,
                &actions,
                cx,
            ));
        }

        if layout.hosts.is_empty() {
            canvas_viewport =
                canvas_viewport.child(self.render_canvas_empty_hint(filter, frame, cx));
        }

        if attention_open {
            let mut attention_connections: Vec<_> = topology.pool_entries.iter().collect();
            attention_connections.sort_by(|left, right| {
                let priority = |state: &ConnectionPoolEntryState| {
                    usize::from(matches!(state, ConnectionPoolEntryState::Reconnecting))
                };
                priority(&left.summary.state)
                    .cmp(&priority(&right.summary.state))
                    .then_with(|| left.summary.host.cmp(&right.summary.host))
                    .then_with(|| left.summary.port.cmp(&right.summary.port))
            });
            canvas_viewport = canvas_viewport.child(self.render_canvas_attention_popover(
                frame,
                &attention_connections,
                cx,
            ));
        }

        canvas_viewport = canvas_viewport
            .child(self.render_canvas_bottom_status(
                &full_layout,
                frame,
                topology.telemetry.total_bytes_sent,
                topology.telemetry.total_bytes_received,
            ))
            .when(!layout.hosts.is_empty(), |vp| {
                let view = cx.weak_entity();
                vp.child(div().absolute().bottom(px(50.0)).right(px(16.0)).child(
                    render_canvas_minimap(
                        &frame.tokens,
                        has_background,
                        transform,
                        self.viewport.map(|viewport| viewport.size),
                        &layout,
                        move |wx, wy, _window, cx| {
                            let _ = view.update(cx, |view, cx| {
                                view.update_camera(cx, |host_tools, cx| {
                                    host_tools.center_canvas_on_world(wx, wy, cx);
                                });
                            });
                        },
                    ),
                ))
            })
            .child(self.render_canvas_zoom_bar(transform.k, &full_layout, frame, cx));

        if let Some(menu) = topology_menu {
            canvas_viewport = canvas_viewport.child(self.render_topology_menu_overlay(
                menu,
                frame,
                &topology.ssh_tools,
                cx,
            ));
        }

        let element = div()
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(connection_monitor_surface_bg(theme.bg, has_background))
            .text_color(rgb(theme.text))
            .child(self.render_canvas_workbench_bar(
                frame,
                topology.telemetry,
                &full_layout,
                &topology.pool_entries,
                attention_open,
                filter,
                cx,
            ))
            .child(canvas_viewport)
            .into_any_element();
        if !self.workspace_preview {
            self.projection = Some(topology);
        }
        element
    }

    // Layout preferences are shared; pointer geometry must come from the mount that received the event.
    pub(super) fn update_camera<R>(
        &self,
        cx: &mut App,
        update: impl FnOnce(&mut HostToolsEntity, &mut Context<HostToolsEntity>) -> R,
    ) -> R {
        self.host_tools.update(cx, |host_tools, cx| {
            if let (Some(viewport), Some(layout)) = (self.viewport, self.layout.as_ref()) {
                host_tools.set_canvas_viewport_and_fit(
                    viewport.origin.0,
                    viewport.origin.1,
                    viewport.size.0,
                    viewport.size.1,
                    layout,
                    cx,
                );
            }
            update(host_tools, cx)
        })
    }
}
