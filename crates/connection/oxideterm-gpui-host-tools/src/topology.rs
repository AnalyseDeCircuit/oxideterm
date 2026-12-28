mod canvas_state;
mod cards;
mod graph;
mod wires;
use super::*;
pub use canvas_state::{
    CanvasNodeDragState, RuntimeCanvasFilter, RuntimeCanvasState, compute_fit_transform,
};
pub use cards::{
    CanvasActions, CanvasLabels, LocalGatewayTelemetry, render_host_matrix_card,
    render_local_hub_card,
};
use gpui::{MouseMoveEvent, PinchEvent, Point, ScrollDelta, ScrollEvent};
pub use graph::{topology_canvas, topology_node};
use oxideterm_topology::{
    CanvasHostNode, ConnectionCanvasLayout, TOPOLOGY_NODE_HEIGHT, TOPOLOGY_NODE_WIDTH,
    TopologyLayoutNode,
};
pub use wires::{
    canvas_view_status_color, forward_wire_color, render_canvas_minimap,
    runtime_canvas_backdrop_and_wires,
};

impl HostToolsEntity {
    pub fn topology_transform(&self) -> TopologyTransform {
        self.topology_transform
    }

    pub fn topology_dragging(&self) -> bool {
        self.topology_drag.is_some()
    }

    pub fn topology_menu(&self) -> Option<TopologyNodeMenuState> {
        self.topology_menu.clone()
    }

    pub fn dismiss_topology_menu(&mut self, cx: &mut Context<Self>) -> bool {
        // The menu contains only node display metadata and remains local to the
        // Host Tools Entity across main-tab and detached-window renderers.
        let changed = self.topology_menu.take().is_some();
        if changed {
            cx.notify();
        }
        changed
    }

    pub fn zoom_topology_graph(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) -> bool {
        let delta = event.delta.pixel_delta(px(16.0));
        let vertical = f32::from(delta.y);
        if vertical == 0.0 {
            return false;
        }

        let old = self.topology_transform;
        let wheel_factor = (1.0 - vertical * 0.001).clamp(0.85, 1.15);
        let next_k = (old.k * wheel_factor).clamp(TOPOLOGY_ZOOM_MIN, TOPOLOGY_ZOOM_MAX);
        if (next_k - old.k).abs() < f32::EPSILON {
            return false;
        }

        let cursor_x = f32::from(event.position.x);
        let cursor_y = f32::from(event.position.y);
        let graph_x = (cursor_x - old.x) / old.k;
        let graph_y = (cursor_y - old.y) / old.k;
        self.topology_transform = TopologyTransform {
            x: cursor_x - graph_x * next_k,
            y: cursor_y - graph_y * next_k,
            k: next_k,
        };
        cx.notify();
        true
    }

    pub fn begin_topology_drag(&mut self, event: &MouseDownEvent, cx: &mut Context<Self>) {
        self.runtime_canvas.fit_pending = false;
        self.topology_drag = Some(TopologyDragState {
            last_x: f32::from(event.position.x),
            last_y: f32::from(event.position.y),
        });
        cx.notify();
    }

    pub fn pan_topology_graph(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) -> bool {
        let Some(drag) = self.topology_drag else {
            return false;
        };
        if !event.dragging() {
            return false;
        }

        let x = f32::from(event.position.x);
        let y = f32::from(event.position.y);
        let dx = x - drag.last_x;
        let dy = y - drag.last_y;
        if dx == 0.0 && dy == 0.0 {
            return false;
        }
        self.topology_transform.x += dx;
        self.topology_transform.y += dy;
        self.topology_transform = canvas_state::clamp_transform_to_bounds(
            self.topology_transform,
            self.runtime_canvas.viewport_size,
            self.runtime_canvas.last_bounds,
        );
        self.topology_drag = Some(TopologyDragState {
            last_x: x,
            last_y: y,
        });
        cx.notify();
        true
    }

    pub fn end_topology_drag(&mut self, cx: &mut Context<Self>) -> bool {
        let changed = self.topology_drag.take().is_some();
        if changed {
            cx.notify();
        }
        changed
    }

    pub fn open_topology_node_menu(
        &mut self,
        node_id: Option<NodeId>,
        node: &TopologyLayoutNode,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let transform = self.topology_transform;
        let window_bounds = window.inner_window_bounds().get_bounds();
        let max_x = (f32::from(window_bounds.size.width) - TOPOLOGY_MENU_WIDTH).max(0.0);
        let max_y = (f32::from(window_bounds.size.height) - TOPOLOGY_MENU_MAX_HEIGHT).max(0.0);
        let x = (topology_transform_x(node.x, transform)
            + TOPOLOGY_NODE_WIDTH * transform.k / 2.0
            + 8.0)
            .min(max_x)
            .max(0.0);
        let y = (topology_transform_y(node.y, transform)
            - TOPOLOGY_NODE_HEIGHT * transform.k / 2.0)
            .min(max_y)
            .max(0.0);

        self.topology_menu = Some(TopologyNodeMenuState {
            canvas_mount: None,
            node_id,
            non_ssh_id: None,
            name: node.name.clone(),
            host: node.host.clone(),
            view_status: node.view_status,
            x,
            y,
        });
        cx.notify();
    }

    pub fn handle_canvas_scroll(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) -> bool {
        let should_zoom = event.modifiers.platform
            || event.modifiers.control
            || event.modifiers.alt
            || matches!(event.delta, ScrollDelta::Lines(_) | ScrollDelta::Pages(_));

        if should_zoom {
            let delta = event.delta.pixel_delta(px(24.0));
            let vertical = f32::from(delta.y);
            if vertical == 0.0 {
                return false;
            }
            let factor = (1.0 + vertical * 0.004).clamp(0.82, 1.22);
            return self.zoom_canvas_at(event.position, factor, cx);
        }

        // Trackpad two-finger scroll sends precise pixel deltas in X and Y;
        // translate smoothly in 2D instead of treating vertical swipes as zoom.
        let delta = event.delta.pixel_delta(px(16.0));
        let dx = f32::from(delta.x);
        let dy = f32::from(delta.y);
        if dx == 0.0 && dy == 0.0 {
            return false;
        }
        self.topology_transform.x += dx;
        self.topology_transform.y += dy;
        self.topology_transform = canvas_state::clamp_transform_to_bounds(
            self.topology_transform,
            self.runtime_canvas.viewport_size,
            self.runtime_canvas.last_bounds,
        );
        self.runtime_canvas.fit_pending = false;
        cx.notify();
        true
    }

    pub fn handle_canvas_pinch(&mut self, event: &PinchEvent, cx: &mut Context<Self>) -> bool {
        if event.delta == 0.0 {
            return false;
        }
        let factor = (1.0 + event.delta).clamp(0.75, 1.35);
        self.zoom_canvas_at(event.position, factor, cx)
    }

    fn zoom_canvas_at(
        &mut self,
        window_position: Point<Pixels>,
        factor: f32,
        cx: &mut Context<Self>,
    ) -> bool {
        let old = self.topology_transform;
        let next_k = canvas_state::clamp_zoom(old.k * factor);
        if (next_k - old.k).abs() < f32::EPSILON {
            return false;
        }
        let (origin_x, origin_y) = self.runtime_canvas.viewport_origin;
        let cursor_x = f32::from(window_position.x) - origin_x;
        let cursor_y = f32::from(window_position.y) - origin_y;
        let graph_x = (cursor_x - old.x) / old.k;
        let graph_y = (cursor_y - old.y) / old.k;
        let mut next = TopologyTransform {
            x: cursor_x - graph_x * next_k,
            y: cursor_y - graph_y * next_k,
            k: next_k,
        };

        // When zooming out and the whole topology fits inside the viewport, gently pull
        // the camera back toward center so zooming out never strands nodes in a corner.
        if factor < 1.0
            && let (Some((vp_w, vp_h)), Some((min_x, min_y, max_x, max_y))) = (
                self.runtime_canvas.viewport_size,
                self.runtime_canvas.last_bounds,
            )
            && (max_x - min_x) * next_k <= vp_w * 0.92
            && (max_y - min_y) * next_k <= vp_h * 0.92
        {
            let target_x = vp_w * 0.5 - ((min_x + max_x) * 0.5) * next_k;
            let target_y = vp_h * 0.5 - ((min_y + max_y) * 0.5) * next_k;
            next.x += (target_x - next.x) * 0.28;
            next.y += (target_y - next.y) * 0.28;
        }

        self.topology_transform = canvas_state::clamp_transform_to_bounds(
            next,
            self.runtime_canvas.viewport_size,
            self.runtime_canvas.last_bounds,
        );
        self.runtime_canvas.fit_pending = false;
        cx.notify();
        true
    }

    pub fn runtime_canvas_state(&self) -> &RuntimeCanvasState {
        &self.runtime_canvas
    }

    pub fn runtime_canvas_pulse_phase(&self, motion_enabled: bool) -> Option<f32> {
        if !motion_enabled {
            return None;
        }
        let secs = self.runtime_canvas.pulse_epoch.elapsed().as_secs_f32();
        Some((secs / 2.8).fract())
    }

    pub fn begin_canvas_node_drag(
        &mut self,
        target_id: String,
        event: &MouseDownEvent,
        cx: &mut Context<Self>,
    ) {
        self.topology_drag = None;
        self.runtime_canvas.node_drag = Some(CanvasNodeDragState {
            target_id,
            last_x: f32::from(event.position.x),
            last_y: f32::from(event.position.y),
            moved: false,
        });
        cx.notify();
    }

    pub fn move_canvas_pointer(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) -> bool {
        if event.pressed_button != Some(MouseButton::Left) {
            return self.end_canvas_pointer(cx);
        }
        if let Some(drag) = self.runtime_canvas.node_drag.as_mut() {
            let x = f32::from(event.position.x);
            let y = f32::from(event.position.y);
            let dx = x - drag.last_x;
            let dy = y - drag.last_y;
            if dx == 0.0 && dy == 0.0 {
                return false;
            }
            drag.last_x = x;
            drag.last_y = y;
            drag.moved = true;
            let scale = self.topology_transform.k.max(0.1);
            let entry = self
                .runtime_canvas
                .node_offsets
                .entry(drag.target_id.clone())
                .or_insert((0.0, 0.0));
            entry.0 += dx / scale;
            entry.1 += dy / scale;
            cx.notify();
            return true;
        }
        self.pan_topology_graph(event, cx)
    }

    pub fn end_canvas_pointer(&mut self, cx: &mut Context<Self>) -> bool {
        let node_ended = self.runtime_canvas.node_drag.take().is_some();
        let pan_ended = self.end_topology_drag(cx);
        if node_ended && !pan_ended {
            cx.notify();
        }
        node_ended || pan_ended
    }

    pub fn set_canvas_viewport_and_fit(
        &mut self,
        origin_x: f32,
        origin_y: f32,
        width: f32,
        height: f32,
        layout: &ConnectionCanvasLayout,
        cx: &mut Context<Self>,
    ) {
        self.runtime_canvas.viewport_origin = (origin_x, origin_y);
        self.runtime_canvas.last_bounds = Some((
            layout.min_x + 32.0,
            layout.min_y + 32.0,
            layout.max_x - 32.0,
            layout.max_y - 32.0,
        ));
        let size_changed = self
            .runtime_canvas
            .viewport_size
            .is_none_or(|(w, h)| (w - width).abs() > 2.0 || (h - height).abs() > 2.0);
        if size_changed {
            self.runtime_canvas.viewport_size = Some((width, height));
        }
        if self.runtime_canvas.fit_pending && width > 40.0 && height > 40.0 {
            self.topology_transform = compute_fit_transform(layout, width, height);
            self.runtime_canvas.fit_pending = false;
            cx.notify();
        }
    }

    pub fn center_canvas_on_world(&mut self, world_x: f32, world_y: f32, cx: &mut Context<Self>) {
        let Some((vp_w, vp_h)) = self.runtime_canvas.viewport_size else {
            return;
        };
        let next = TopologyTransform {
            x: vp_w * 0.5 - world_x * self.topology_transform.k,
            y: vp_h * 0.5 - world_y * self.topology_transform.k,
            k: self.topology_transform.k,
        };
        self.topology_transform = canvas_state::clamp_transform_to_bounds(
            next,
            Some((vp_w, vp_h)),
            self.runtime_canvas.last_bounds,
        );
        self.runtime_canvas.fit_pending = false;
        cx.notify();
    }

    pub fn fit_canvas_to_view(&mut self, layout: &ConnectionCanvasLayout, cx: &mut Context<Self>) {
        if let Some((w, h)) = self.runtime_canvas.viewport_size {
            self.topology_transform = compute_fit_transform(layout, w, h);
            self.runtime_canvas.fit_pending = false;
        } else {
            self.runtime_canvas.fit_pending = true;
        }
        cx.notify();
    }

    pub fn reset_canvas_layout(&mut self, cx: &mut Context<Self>) {
        self.runtime_canvas.node_offsets.clear();
        self.runtime_canvas.fit_pending = true;
        cx.notify();
    }

    pub fn step_canvas_zoom(&mut self, factor: f32, cx: &mut Context<Self>) {
        let old_k = self.topology_transform.k;
        let new_k = canvas_state::clamp_zoom(old_k * factor);
        if (new_k - old_k).abs() < 0.001 {
            return;
        }
        if let Some((w, h)) = self.runtime_canvas.viewport_size {
            let cx_vp = w * 0.5;
            let cy_vp = h * 0.5;
            let ratio = new_k / old_k;
            self.topology_transform.x = cx_vp - (cx_vp - self.topology_transform.x) * ratio;
            self.topology_transform.y = cy_vp - (cy_vp - self.topology_transform.y) * ratio;
            if factor < 1.0
                && let Some((min_x, min_y, max_x, max_y)) = self.runtime_canvas.last_bounds
                && (max_x - min_x) * new_k <= w * 0.92
                && (max_y - min_y) * new_k <= h * 0.92
            {
                let target_x = w * 0.5 - ((min_x + max_x) * 0.5) * new_k;
                let target_y = h * 0.5 - ((min_y + max_y) * 0.5) * new_k;
                self.topology_transform.x += (target_x - self.topology_transform.x) * 0.28;
                self.topology_transform.y += (target_y - self.topology_transform.y) * 0.28;
            }
        }
        self.topology_transform.k = new_k;
        self.topology_transform = canvas_state::clamp_transform_to_bounds(
            self.topology_transform,
            self.runtime_canvas.viewport_size,
            self.runtime_canvas.last_bounds,
        );
        self.runtime_canvas.fit_pending = false;
        cx.notify();
    }

    pub fn select_canvas_node(&mut self, id: Option<String>, cx: &mut Context<Self>) {
        if self.runtime_canvas.selected_node_id != id {
            self.runtime_canvas.selected_node_id = id;
            cx.notify();
        }
    }

    pub fn hover_canvas_node(&mut self, id: Option<String>, cx: &mut Context<Self>) {
        if self.runtime_canvas.hovered_node_id != id {
            self.runtime_canvas.hovered_node_id = id;
            cx.notify();
        }
    }

    pub fn hover_canvas_forward(&mut self, id: Option<String>, cx: &mut Context<Self>) {
        if self.runtime_canvas.hovered_forward_id != id {
            self.runtime_canvas.hovered_forward_id = id;
            cx.notify();
        }
    }

    pub fn set_canvas_filter(&mut self, filter: RuntimeCanvasFilter, cx: &mut Context<Self>) {
        if self.runtime_canvas.filter != filter {
            self.runtime_canvas.filter = filter;
            cx.notify();
        }
    }

    pub fn toggle_canvas_attention(&mut self, cx: &mut Context<Self>) {
        self.runtime_canvas.attention_open = !self.runtime_canvas.attention_open;
        if self.runtime_canvas.attention_open {
            self.runtime_canvas.overview_open = false;
        }
        cx.notify();
    }

    pub fn dismiss_canvas_overlays(&mut self, cx: &mut Context<Self>) {
        let mut changed = false;
        if self.runtime_canvas.attention_open {
            self.runtime_canvas.attention_open = false;
            changed = true;
        }
        if self.runtime_canvas.overview_open {
            self.runtime_canvas.overview_open = false;
            changed = true;
        }
        if changed {
            cx.notify();
        }
    }

    pub fn toggle_canvas_search(&mut self, cx: &mut Context<Self>) {
        self.runtime_canvas.search_open = !self.runtime_canvas.search_open;
        if !self.runtime_canvas.search_open && !self.runtime_canvas.search_query.is_empty() {
            self.runtime_canvas.search_query.clear();
        }
        cx.notify();
    }

    pub fn set_canvas_search_query(&mut self, query: String, cx: &mut Context<Self>) {
        if self.runtime_canvas.search_query != query {
            self.runtime_canvas.search_query = query;
            cx.notify();
        }
    }

    pub(crate) fn open_canvas_node_menu(
        &mut self,
        host: &CanvasHostNode,
        mount: (gpui::EntityId, gpui::WindowId),
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (origin_x, origin_y) = self.runtime_canvas.viewport_origin;
        let (vp_w, vp_h) = self.runtime_canvas.viewport_size.unwrap_or_else(|| {
            let viewport = window.viewport_size();
            (f32::from(viewport.width), f32::from(viewport.height))
        });
        let menu_w = 228.0_f32;
        let menu_h = if host.node_id.is_some() {
            280.0_f32
        } else {
            148.0_f32
        };
        let local_x = f32::from(event.position.x) - origin_x;
        let local_y = f32::from(event.position.y) - origin_y;
        let menu_max_x = (vp_w - menu_w - 12.0).max(8.0);
        let menu_max_y = (vp_h - menu_h - 12.0).max(8.0);
        let x = (local_x + 6.0).min(menu_max_x).max(8.0);
        let y = (local_y + 6.0).min(menu_max_y).max(8.0);

        let host_label = host.detail_subtitle.clone().unwrap_or_else(|| {
            if host.host.is_empty() {
                host.protocol_badge.clone().unwrap_or_default()
            } else if host.username.is_empty() && host.port == 0 {
                host.host.clone()
            } else if host.username.is_empty() {
                format!("{}:{}", host.host, host.port)
            } else {
                format!("{}@{}:{}", host.username, host.host, host.port)
            }
        });

        let masked_name = if oxideterm_gpui_ui::privacy_mask_dashboard_names() {
            oxideterm_gpui_ui::MASKED_PLACEHOLDER.to_string()
        } else if oxideterm_gpui_ui::privacy_mode_enabled() {
            oxideterm_gpui_ui::mask_display_name(
                &host.display_name,
                (!host.host.is_empty()).then_some(host.host.as_str()),
            )
        } else {
            host.display_name.clone()
        };
        let masked_host = oxideterm_gpui_ui::mask_if_privacy_endpoint(&host_label);

        self.topology_menu = Some(TopologyNodeMenuState {
            canvas_mount: Some(mount),
            node_id: host.node_id.clone().map(NodeId::new),
            non_ssh_id: host.non_ssh_id.clone(),
            name: masked_name,
            host: masked_host,
            view_status: host.view_status,
            x,
            y,
        });
        cx.notify();
    }
}
