// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    AnyElement, App, CursorStyle, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent,
    PathBuilder, Styled, Window, canvas, div, fill, point, prelude::*, px, rgba,
};
use oxideterm_theme::{AppUiColors, ThemeTokens};
use oxideterm_topology::{
    CanvasForwardKind, CanvasForwardState, CanvasSide, CanvasWire, CanvasWireKind,
    ConnectionCanvasLayout, TopologyViewStatus,
};

use crate::TopologyTransform;

pub fn canvas_view_status_color(status: TopologyViewStatus, theme: &AppUiColors) -> u32 {
    match status {
        TopologyViewStatus::Connected => theme.success,
        TopologyViewStatus::Connecting | TopologyViewStatus::Pending => theme.warning,
        TopologyViewStatus::Failed => theme.error,
        TopologyViewStatus::Disconnected => theme.text_muted,
    }
}

/// Semantic wire color derived from tunnel type and state rather than decorative cycling.
pub fn forward_wire_color(
    kind: CanvasForwardKind,
    state: CanvasForwardState,
    theme: &AppUiColors,
) -> u32 {
    match state {
        CanvasForwardState::Error => theme.error,
        CanvasForwardState::Suspended => theme.warning,
        CanvasForwardState::Stopped => theme.text_muted,
        CanvasForwardState::Active | CanvasForwardState::Starting => match kind {
            CanvasForwardKind::Local => theme.accent,
            CanvasForwardKind::Remote => theme.success,
            CanvasForwardKind::Dynamic => theme.warning,
        },
    }
}

fn side_normal(side: CanvasSide) -> (f32, f32) {
    match side {
        CanvasSide::Left => (-1.0, 0.0),
        CanvasSide::Right => (1.0, 0.0),
        CanvasSide::Top => (0.0, -1.0),
        CanvasSide::Bottom => (0.0, 1.0),
    }
}

fn wire_control_points(
    wire: &CanvasWire,
    scale: f32,
    offset_x: f32,
    offset_y: f32,
) -> (
    gpui::Point<gpui::Pixels>,
    gpui::Point<gpui::Pixels>,
    gpui::Point<gpui::Pixels>,
    gpui::Point<gpui::Pixels>,
) {
    let from_x = wire.from_x * scale + offset_x;
    let from_y = wire.from_y * scale + offset_y;
    let to_x = wire.to_x * scale + offset_x;
    let to_y = wire.to_y * scale + offset_y;

    let horiz = (to_x - from_x).abs();
    let vert = (to_y - from_y).abs();
    let (primary, secondary) = if wire.from_side.is_vertical() {
        (vert, horiz)
    } else {
        (horiz, vert)
    };
    let pull = (primary * 0.45 + secondary * 0.08).clamp(18.0 * scale, 140.0 * scale);

    let (from_nx, from_ny) = side_normal(wire.from_side);
    let (to_nx, to_ny) = side_normal(wire.to_side);

    let p0 = point(px(from_x), px(from_y));
    let c1 = point(px(from_x + from_nx * pull), px(from_y + from_ny * pull));
    let c2 = point(px(to_x + to_nx * pull), px(to_y + to_ny * pull));
    let p3 = point(px(to_x), px(to_y));
    (p0, c1, c2, p3)
}

fn eval_cubic_bezier(
    p0: gpui::Point<gpui::Pixels>,
    c1: gpui::Point<gpui::Pixels>,
    c2: gpui::Point<gpui::Pixels>,
    p3: gpui::Point<gpui::Pixels>,
    t: f32,
) -> gpui::Point<gpui::Pixels> {
    let u = 1.0 - t;
    let uu = u * u;
    let tt = t * t;
    let uuu = uu * u;
    let ttt = tt * t;
    let x = uuu * f32::from(p0.x)
        + 3.0 * uu * t * f32::from(c1.x)
        + 3.0 * u * tt * f32::from(c2.x)
        + ttt * f32::from(p3.x);
    let y = uuu * f32::from(p0.y)
        + 3.0 * uu * t * f32::from(c1.y)
        + 3.0 * u * tt * f32::from(c2.y)
        + ttt * f32::from(p3.y);
    point(px(x), px(y))
}

fn wire_phase_offset(wire_id: &str) -> f32 {
    let mut hash: u32 = 2166136261;
    for byte in wire_id.as_bytes() {
        hash ^= u32::from(*byte);
        hash = hash.wrapping_mul(16777619);
    }
    (hash % 1000) as f32 / 1000.0
}

#[allow(clippy::too_many_arguments)]
fn paint_soft_wire_pulse(
    window: &mut Window,
    p0: gpui::Point<gpui::Pixels>,
    c1: gpui::Point<gpui::Pixels>,
    c2: gpui::Point<gpui::Pixels>,
    p3: gpui::Point<gpui::Pixels>,
    base_phase: f32,
    wire_id: &str,
    color: u32,
    k: f32,
) {
    let head_t = (base_phase + wire_phase_offset(wire_id)).fract();
    // Soft fading trail + glowing head; sin(pi * t) eases visibility at both endpoints.
    for (lag, radius, halo_max, core_max) in [
        (0.068_f32, 2.2_f32, 0x18_u32, 0x42_u32),
        (0.034_f32, 2.8_f32, 0x26_u32, 0x80_u32),
        (0.0_f32, 3.8_f32, 0x44_u32, 0xe8_u32),
    ] {
        let t = head_t - lag;
        if !(0.01..=0.99).contains(&t) {
            continue;
        }
        let fade = (t * std::f32::consts::PI).sin().powf(0.85);
        let halo_alpha = ((halo_max as f32) * fade).round() as u32;
        let core_alpha = ((core_max as f32) * fade).round() as u32;
        if core_alpha == 0 {
            continue;
        }
        let pos = eval_cubic_bezier(p0, c1, c2, p3, t);
        paint_anchor_dot(
            window,
            pos,
            radius * k,
            rgba((color << 8) | halo_alpha),
            rgba((color << 8) | core_alpha),
        );
    }
}

fn paint_anchor_dot(
    window: &mut Window,
    center: gpui::Point<gpui::Pixels>,
    radius: f32,
    ring_color: gpui::Rgba,
    core_color: gpui::Rgba,
) {
    let outer = px(radius);
    window.paint_quad(gpui::quad(
        gpui::Bounds {
            origin: point(center.x - outer, center.y - outer),
            size: gpui::size(outer * 2.0, outer * 2.0),
        },
        outer,
        ring_color,
        gpui::Edges::default(),
        gpui::transparent_black(),
        gpui::BorderStyle::default(),
    ));
    let inner = px((radius * 0.62).max(1.2));
    window.paint_quad(gpui::quad(
        gpui::Bounds {
            origin: point(center.x - inner, center.y - inner),
            size: gpui::size(inner * 2.0, inner * 2.0),
        },
        inner,
        core_color,
        gpui::Edges::default(),
        gpui::transparent_black(),
        gpui::BorderStyle::default(),
    ));
}

#[allow(clippy::too_many_arguments)]
pub fn runtime_canvas_backdrop_and_wires(
    tokens: &ThemeTokens,
    has_background: bool,
    transform: TopologyTransform,
    layout: &Rc<ConnectionCanvasLayout>,
    selected_node_id: Option<&str>,
    hovered_node_id: Option<&str>,
    hovered_forward_id: Option<&str>,
    pulse_phase: Option<f32>,
    on_viewport: impl Fn(f32, f32, f32, f32, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let theme = tokens.ui;
    let motion_enabled = tokens.motion.enabled;
    let layout = Rc::clone(layout);
    let selected = selected_node_id.map(ToOwned::to_owned);
    let hovered_node = hovered_node_id.map(ToOwned::to_owned);
    let hovered_fwd = hovered_forward_id.map(ToOwned::to_owned);

    canvas(
        move |bounds, window, cx| {
            on_viewport(
                f32::from(bounds.origin.x),
                f32::from(bounds.origin.y),
                f32::from(bounds.size.width),
                f32::from(bounds.size.height),
                window,
                cx,
            );
            bounds
        },
        move |bounds, _, window, _cx| {
            if !has_background {
                window.paint_quad(fill(bounds, gpui::rgb(theme.bg)));
            }

            let origin_x = f32::from(bounds.origin.x);
            let origin_y = f32::from(bounds.origin.y);
            let width = f32::from(bounds.size.width);
            let height = f32::from(bounds.size.height);

            // Architectural hairline grid rather than dot-matrix background.
            let step = (48.0 * transform.k).max(20.0);
            let line_alpha = if transform.k < 0.55 { 0x10 } else { 0x1c };
            let grid_color = rgba((theme.border << 8) | line_alpha);
            let start_x = ((transform.x % step) + step) % step;
            let start_y = ((transform.y % step) + step) % step;

            let mut gx = start_x;
            while gx < width {
                window.paint_quad(fill(
                    gpui::Bounds {
                        origin: point(px(origin_x + gx), px(origin_y)),
                        size: gpui::size(px(1.0), px(height)),
                    },
                    grid_color,
                ));
                gx += step;
            }
            let mut gy = start_y;
            while gy < height {
                window.paint_quad(fill(
                    gpui::Bounds {
                        origin: point(px(origin_x), px(origin_y + gy)),
                        size: gpui::size(px(width), px(1.0)),
                    },
                    grid_color,
                ));
                gy += step;
            }

            let mut needs_pulse_frame = false;

            let offset_x = origin_x + transform.x;
            let offset_y = origin_y + transform.y;
            let k = transform.k;

            for wire in &layout.wires {
                let (p0, c1, c2, p3) = wire_control_points(wire, k, offset_x, offset_y);

                // A cubic lies inside its control hull, even if both endpoints are offscreen.
                let hull = [p0, c1, c2, p3];
                let margin = 16.0 * k.max(1.0);
                if hull.iter().all(|p| f32::from(p.x) < origin_x - margin)
                    || hull
                        .iter()
                        .all(|p| f32::from(p.x) > origin_x + width + margin)
                    || hull.iter().all(|p| f32::from(p.y) < origin_y - margin)
                    || hull
                        .iter()
                        .all(|p| f32::from(p.y) > origin_y + height + margin)
                {
                    continue;
                }
                let is_wire_focused = match &wire.kind {
                    CanvasWireKind::Forward { forward_id, .. } => {
                        hovered_fwd.as_deref() == Some(forward_id.as_str())
                            || selected.as_deref() == Some(wire.to_node_id.as_str())
                            || hovered_node.as_deref() == Some(wire.to_node_id.as_str())
                            || hovered_node.as_deref() == Some(wire.from_node_id.as_str())
                    }
                    CanvasWireKind::SshTunnel { .. } => {
                        selected.as_deref() == Some(wire.to_node_id.as_str())
                            || hovered_node.as_deref() == Some(wire.to_node_id.as_str())
                            || selected.as_deref() == Some(wire.from_node_id.as_str())
                            || hovered_node.as_deref() == Some(wire.from_node_id.as_str())
                    }
                };

                match &wire.kind {
                    CanvasWireKind::Forward {
                        kind,
                        state,
                        active_connections,
                        ..
                    } => {
                        let base_color = forward_wire_color(*kind, *state, &theme);
                        if state.is_live() {
                            let halo_alpha = if is_wire_focused || *active_connections > 0 {
                                0x34
                            } else {
                                0x1a
                            };
                            let mut halo = PathBuilder::stroke(px(5.2 * k));
                            halo.move_to(p0);
                            halo.cubic_bezier_to(p3, c1, c2);
                            if let Ok(path) = halo.build() {
                                window.paint_path(path, rgba((base_color << 8) | halo_alpha));
                            }

                            let core_width = if is_wire_focused { 2.2 } else { 1.8 };
                            let mut core = PathBuilder::stroke(px(core_width * k));
                            core.move_to(p0);
                            core.cubic_bezier_to(p3, c1, c2);
                            if let Ok(path) = core.build() {
                                window.paint_path(path, rgba((base_color << 8) | 0xeb));
                            }

                            let ring_color = rgba((theme.bg_elevated << 8) | 0xff);
                            paint_anchor_dot(
                                window,
                                p0,
                                4.0 * k,
                                ring_color,
                                rgba((base_color << 8) | 0xff),
                            );
                            paint_anchor_dot(
                                window,
                                p3,
                                4.0 * k,
                                ring_color,
                                rgba((base_color << 8) | 0xff),
                            );

                            if let Some(phase) = pulse_phase
                                && motion_enabled
                                && (*active_connections > 0 || is_wire_focused)
                            {
                                paint_soft_wire_pulse(
                                    window, p0, c1, c2, p3, phase, &wire.id, base_color, k,
                                );
                                needs_pulse_frame = true;
                            }
                        } else {
                            let (stroke_color, alpha) = match state {
                                CanvasForwardState::Error => (theme.error, 0xb0),
                                CanvasForwardState::Suspended => (theme.warning, 0x99),
                                _ => (theme.text_muted, if is_wire_focused { 0xaa } else { 0x60 }),
                            };
                            let mut dashed = PathBuilder::stroke(px(1.5 * k))
                                .dash_array(&[px(5.0 * k), px(4.0 * k)]);
                            dashed.move_to(p0);
                            dashed.cubic_bezier_to(p3, c1, c2);
                            if let Ok(path) = dashed.build() {
                                window.paint_path(path, rgba((stroke_color << 8) | alpha));
                            }
                            let ring_color = rgba((theme.bg_elevated << 8) | 0xff);
                            paint_anchor_dot(
                                window,
                                p0,
                                3.4 * k,
                                ring_color,
                                rgba((stroke_color << 8) | 0xc8),
                            );
                            paint_anchor_dot(
                                window,
                                p3,
                                3.4 * k,
                                ring_color,
                                rgba((stroke_color << 8) | 0xc8),
                            );
                        }
                    }
                    CanvasWireKind::SshTunnel { is_jump, status } => {
                        let color = if *is_jump && status.is_connected() {
                            theme.success
                        } else {
                            canvas_view_status_color(*status, &theme)
                        };
                        if status.is_connecting() || status.is_down() {
                            let mut dashed = PathBuilder::stroke(px(1.75 * k))
                                .dash_array(&[px(5.0 * k), px(4.0 * k)]);
                            dashed.move_to(p0);
                            dashed.cubic_bezier_to(p3, c1, c2);
                            if let Ok(path) = dashed.build() {
                                window.paint_path(path, rgba((color << 8) | 0xd0));
                            }
                        } else {
                            let halo_alpha = if is_wire_focused { 0x2a } else { 0x14 };
                            let mut halo = PathBuilder::stroke(px(5.5 * k));
                            halo.move_to(p0);
                            halo.cubic_bezier_to(p3, c1, c2);
                            if let Ok(path) = halo.build() {
                                window.paint_path(path, rgba((color << 8) | halo_alpha));
                            }
                            let mut line = PathBuilder::stroke(px(1.8 * k));
                            line.move_to(p0);
                            line.cubic_bezier_to(p3, c1, c2);
                            if let Ok(path) = line.build() {
                                window.paint_path(path, rgba((color << 8) | 0xdc));
                            }
                        }
                        let ring_color = rgba((theme.bg_elevated << 8) | 0xff);
                        paint_anchor_dot(
                            window,
                            p0,
                            3.8 * k,
                            ring_color,
                            rgba((color << 8) | 0xf0),
                        );
                        paint_anchor_dot(
                            window,
                            p3,
                            3.8 * k,
                            ring_color,
                            rgba((color << 8) | 0xf0),
                        );
                        if let Some(phase) = pulse_phase
                            && motion_enabled
                            && status.is_connected()
                            && is_wire_focused
                        {
                            paint_soft_wire_pulse(
                                window, p0, c1, c2, p3, phase, &wire.id, color, k,
                            );
                            needs_pulse_frame = true;
                        }
                    }
                }
            }

            if needs_pulse_frame {
                window.request_animation_frame();
            }
        },
    )
    .size_full()
    .into_any_element()
}

pub fn render_canvas_minimap(
    tokens: &ThemeTokens,
    has_background: bool,
    transform: TopologyTransform,
    viewport_size: Option<(f32, f32)>,
    layout: &Rc<ConnectionCanvasLayout>,
    on_jump: impl Fn(f32, f32, &mut Window, &mut App) + 'static,
) -> AnyElement {
    const MAP_W: f32 = 156.0;
    const MAP_H: f32 = 92.0;
    const MAP_PAD: f32 = 8.0;

    let theme = tokens.ui;
    let bw = layout.bounds_width().max(120.0);
    let bh = layout.bounds_height().max(80.0);
    let scale = ((MAP_W - MAP_PAD * 2.0) / bw).min((MAP_H - MAP_PAD * 2.0) / bh);
    let map_ox = (MAP_W - bw * scale) * 0.5 - layout.min_x * scale;
    let map_oy = (MAP_H - bh * scale) * 0.5 - layout.min_y * scale;

    let origin_cell = Rc::new(Cell::new((0.0_f32, 0.0_f32)));
    let on_jump = Rc::new(on_jump);

    let local_rect = (
        layout.local.x,
        layout.local.y,
        layout.local.width,
        layout.local.height,
    );
    let layout = Rc::clone(layout);

    let origin_paint = origin_cell.clone();
    let paint_canvas = canvas(
        move |bounds, _window, _cx| {
            origin_paint.set((f32::from(bounds.origin.x), f32::from(bounds.origin.y)));
            bounds
        },
        move |bounds, _, window, _cx| {
            let ox = f32::from(bounds.origin.x);
            let oy = f32::from(bounds.origin.y);

            // Local Gateway marker
            window.paint_quad(gpui::quad(
                gpui::Bounds {
                    origin: point(
                        px(ox + map_ox + local_rect.0 * scale),
                        px(oy + map_oy + local_rect.1 * scale),
                    ),
                    size: gpui::size(
                        px((local_rect.2 * scale).max(6.0)),
                        px((local_rect.3 * scale).max(5.0)),
                    ),
                },
                px(2.0),
                rgba((theme.accent << 8) | 0x99),
                gpui::Edges::default(),
                gpui::transparent_black(),
                gpui::BorderStyle::default(),
            ));

            // Host markers
            for host in &layout.hosts {
                let (hx, hy, hw, hh) = (host.x, host.y, host.width, host.height);
                let color = canvas_view_status_color(host.view_status, &theme);
                window.paint_quad(gpui::quad(
                    gpui::Bounds {
                        origin: point(px(ox + map_ox + hx * scale), px(oy + map_oy + hy * scale)),
                        size: gpui::size(px((hw * scale).max(6.0)), px((hh * scale).max(4.0))),
                    },
                    px(2.0),
                    rgba((color << 8) | 0xaa),
                    gpui::Edges::default(),
                    gpui::transparent_black(),
                    gpui::BorderStyle::default(),
                ));
            }

            // Camera viewport frame clamped safely inside minimap bounds
            if let Some((vp_w, vp_h)) = viewport_size
                && transform.k > 0.0
            {
                let vw_left = -transform.x / transform.k;
                let vw_top = -transform.y / transform.k;
                let vw_right = (vp_w - transform.x) / transform.k;
                let vw_bottom = (vp_h - transform.y) / transform.k;

                let rx1 = (map_ox + vw_left * scale).clamp(2.0, MAP_W - 6.0);
                let ry1 = (map_oy + vw_top * scale).clamp(2.0, MAP_H - 6.0);
                let rx2 = (map_ox + vw_right * scale).clamp(rx1 + 4.0, MAP_W - 2.0);
                let ry2 = (map_oy + vw_bottom * scale).clamp(ry1 + 4.0, MAP_H - 2.0);

                window.paint_quad(gpui::quad(
                    gpui::Bounds {
                        origin: point(px(ox + rx1), px(oy + ry1)),
                        size: gpui::size(px(rx2 - rx1), px(ry2 - ry1)),
                    },
                    px(2.0),
                    rgba((theme.accent << 8) | 0x1a),
                    gpui::Edges::all(px(1.0)),
                    rgba((theme.accent << 8) | 0xcc),
                    gpui::BorderStyle::default(),
                ));
            }
        },
    )
    .size_full();

    let jump_to = move |pos: gpui::Point<gpui::Pixels>, window: &mut Window, cx: &mut App| {
        let (ox, oy) = origin_cell.get();
        let lx = f32::from(pos.x) - ox;
        let ly = f32::from(pos.y) - oy;
        let world_x = (lx - map_ox) / scale;
        let world_y = (ly - map_oy) / scale;
        on_jump(world_x, world_y, window, cx);
    };
    let jump_drag = jump_to.clone();

    div()
        .id("canvas-minimap")
        .w(px(MAP_W))
        .h(px(MAP_H))
        .rounded(px(tokens.radii.md))
        .border_1()
        .border_color(rgba((theme.border << 8) | 0xb0))
        .bg(rgba(
            (theme.bg_panel << 8) | if has_background { 0xd0 } else { 0xea },
        ))
        .shadow_sm()
        .overflow_hidden()
        .cursor(CursorStyle::PointingHand)
        .on_mouse_down(
            MouseButton::Left,
            move |event: &MouseDownEvent, window, cx| {
                jump_to(event.position, window, cx);
                cx.stop_propagation();
            },
        )
        .on_mouse_move(move |event: &MouseMoveEvent, window, cx| {
            if event.pressed_button == Some(MouseButton::Left) {
                jump_drag(event.position, window, cx);
                cx.stop_propagation();
            }
        })
        .on_scroll(|_event, _window, cx| {
            cx.stop_propagation();
        })
        .child(paint_canvas)
        .into_any_element()
}
