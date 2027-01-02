// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Lightweight, GPU-accelerated visual color picker swatch + popover.
//!
//! Uses GPUI's native `linear_gradient` shader quads (~12 quads total for the
//! 2D SV plane, 6-stop rainbow Hue bar, and thumbs) so dragging runs smoothly
//! without per-pixel tessellation or parent-side state boilerplate.

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    AnyElement, App, BorderStyle, Bounds, Corner, Corners, CursorStyle, Edges, ElementId, Entity,
    IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent, Pixels, Point, RenderOnce,
    SharedString, Window, anchored, canvas, deferred, div, fill, linear_color_stop,
    linear_gradient, point, prelude::*, px, quad, rgb, rgba, size,
};
use oxideterm_theme::ThemeTokens;

use crate::surface::{self, MaterialRole, material_surface};

const PICKER_WIDTH: f32 = 228.0;
const SV_WIDTH: f32 = 204.0;
const SV_HEIGHT: f32 = 132.0;
const HUE_HEIGHT: f32 = 14.0;

/// Curated 16 high-contrast preset colors (2 rows × 8).
pub const COLOR_PICKER_PRESETS: [u32; 16] = [
    0xef4444, 0xf97316, 0xf59e0b, 0xeab308, 0x84cc16, 0x10b981, 0x14b8a6, 0x22d3ee, 0x0ea5e9,
    0x3b82f6, 0x6366f1, 0x8b5cf6, 0xa855f7, 0xec4899, 0xf43f5e, 0x94a3b8,
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum DragAxis {
    Sv,
    Hue,
}

struct ColorPickerState {
    open: bool,
    hue: f32,
    sat: f32,
    val: f32,
    last_rgb: u32,
    dragging: Option<DragAxis>,
    sv_bounds: Rc<Cell<Bounds<Pixels>>>,
    hue_bounds: Rc<Cell<Bounds<Pixels>>>,
}

impl ColorPickerState {
    fn new(rgb24: u32) -> Self {
        let (h, s, v) = rgb24_to_hsv(rgb24);
        Self {
            open: false,
            hue: h,
            sat: s,
            val: v,
            last_rgb: rgb24 & 0x00ff_ffff,
            dragging: None,
            sv_bounds: Rc::new(Cell::new(Bounds::default())),
            hue_bounds: Rc::new(Cell::new(Bounds::default())),
        }
    }

    /// Syncs external hex edits into HSV without clobbering hue while dragging
    /// through achromatic black/white points.
    fn sync_external(&mut self, rgb24: u32) {
        let rgb24 = rgb24 & 0x00ff_ffff;
        if rgb24 != self.last_rgb && self.dragging.is_none() {
            let (h, s, v) = rgb24_to_hsv(rgb24);
            if s > 0.001 && v > 0.001 {
                self.hue = h;
            }
            self.sat = s;
            self.val = v;
            self.last_rgb = rgb24;
        }
    }

    fn current_rgb(&self) -> u32 {
        hsv_to_rgb24(self.hue, self.sat, self.val)
    }

    fn apply_sv_point(&mut self, pos: Point<Pixels>) -> Option<u32> {
        let b = self.sv_bounds.get();
        let w = f32::from(b.size.width).max(1.0);
        let h = f32::from(b.size.height).max(1.0);
        let s = ((f32::from(pos.x) - f32::from(b.origin.x)) / w).clamp(0.0, 1.0);
        let v = (1.0 - (f32::from(pos.y) - f32::from(b.origin.y)) / h).clamp(0.0, 1.0);
        self.sat = s;
        self.val = v;
        let next = self.current_rgb();
        if next != self.last_rgb {
            self.last_rgb = next;
            Some(next)
        } else {
            None
        }
    }

    fn apply_hue_point(&mut self, pos: Point<Pixels>) -> Option<u32> {
        let b = self.hue_bounds.get();
        let w = f32::from(b.size.width).max(1.0);
        let frac = ((f32::from(pos.x) - f32::from(b.origin.x)) / w).clamp(0.0, 1.0);
        self.hue = (frac * 360.0).clamp(0.0, 359.99);
        let next = self.current_rgb();
        if next != self.last_rgb {
            self.last_rgb = next;
            Some(next)
        } else {
            None
        }
    }

    fn apply_preset(&mut self, rgb24: u32) -> Option<u32> {
        let rgb24 = rgb24 & 0x00ff_ffff;
        let (h, s, v) = rgb24_to_hsv(rgb24);
        if s > 0.001 && v > 0.001 {
            self.hue = h;
        }
        self.sat = s;
        self.val = v;
        if rgb24 != self.last_rgb {
            self.last_rgb = rgb24;
            Some(rgb24)
        } else {
            None
        }
    }
}

pub fn format_rgb24_hex(rgb24: u32) -> String {
    format!("#{:06x}", rgb24 & 0x00ff_ffff)
}

fn rgb24_to_hsv(rgb24: u32) -> (f32, f32, f32) {
    let r = ((rgb24 >> 16) & 0xff) as f32 / 255.0;
    let g = ((rgb24 >> 8) & 0xff) as f32 / 255.0;
    let b = (rgb24 & 0xff) as f32 / 255.0;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let delta = max - min;

    let h = if delta <= 1e-6 {
        0.0
    } else if (max - r).abs() <= 1e-6 {
        60.0 * (((g - b) / delta).rem_euclid(6.0))
    } else if (max - g).abs() <= 1e-6 {
        60.0 * (((b - r) / delta) + 2.0)
    } else {
        60.0 * (((r - g) / delta) + 4.0)
    };
    let s = if max <= 1e-6 { 0.0 } else { delta / max };
    (h.clamp(0.0, 359.99), s.clamp(0.0, 1.0), max.clamp(0.0, 1.0))
}

fn hsv_to_rgb24(h: f32, s: f32, v: f32) -> u32 {
    let h = h.rem_euclid(360.0);
    let s = s.clamp(0.0, 1.0);
    let v = v.clamp(0.0, 1.0);
    let c = v * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = v - c;
    let (r, g, b) = if h < 60.0 {
        (c, x, 0.0)
    } else if h < 120.0 {
        (x, c, 0.0)
    } else if h < 180.0 {
        (0.0, c, x)
    } else if h < 240.0 {
        (0.0, x, c)
    } else if h < 300.0 {
        (x, 0.0, c)
    } else {
        (c, 0.0, x)
    };
    let to_byte = |f: f32| ((f + m) * 255.0).round().clamp(0.0, 255.0) as u32;
    (to_byte(r) << 16) | (to_byte(g) << 8) | to_byte(b)
}

#[derive(IntoElement)]
pub struct ColorPickerSwatch {
    id: ElementId,
    tokens: ThemeTokens,
    color: u32,
    size: f32,
    radius: f32,
    on_change: Rc<dyn Fn(String, &mut Window, &mut App)>,
}

/// Interactive color swatch button that opens a GPU-accelerated HSV + preset
/// color picker popover on click.
pub fn color_picker_swatch(
    id: impl Into<ElementId>,
    tokens: &ThemeTokens,
    color: u32,
    size: f32,
    radius: f32,
    on_change: impl Fn(String, &mut Window, &mut App) + 'static,
) -> ColorPickerSwatch {
    ColorPickerSwatch {
        id: id.into(),
        tokens: *tokens,
        color: color & 0x00ff_ffff,
        size,
        radius,
        on_change: Rc::new(on_change),
    }
}

impl RenderOnce for ColorPickerSwatch {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state: Entity<ColorPickerState> =
            window.use_keyed_state(self.id.clone(), cx, |_, _| {
                ColorPickerState::new(self.color)
            });

        state.update(cx, |s, _| s.sync_external(self.color));

        let (open, hue, sat, val, current_rgb, sv_bounds, hue_bounds) = {
            let s = state.read(cx);
            (
                s.open,
                s.hue,
                s.sat,
                s.val,
                s.last_rgb,
                s.sv_bounds.clone(),
                s.hue_bounds.clone(),
            )
        };

        let tokens = self.tokens;
        let theme = tokens.ui;
        let border = if open {
            rgb(theme.accent)
        } else {
            surface::control_border_color(&tokens)
        };

        let toggle_state = state.clone();
        let mut root = div().id(self.id.clone()).relative().flex_none().child(
            div()
                .size(px(self.size))
                .rounded(px(self.radius))
                .border_1()
                .border_color(border)
                .bg(rgb(self.color))
                .cursor(CursorStyle::PointingHand)
                .hover(|style| style.border_color(rgb(theme.accent)))
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    toggle_state.update(cx, |s, cx| {
                        s.open = !s.open;
                        s.dragging = None;
                        cx.notify();
                    });
                    window.refresh();
                    cx.stop_propagation();
                }),
        );

        if open {
            let popover = render_color_picker_popover(
                &self.id,
                &tokens,
                state,
                hue,
                sat,
                val,
                current_rgb,
                sv_bounds,
                hue_bounds,
                self.on_change,
            );
            root = root.child(
                deferred(
                    anchored()
                        .anchor(Corner::TopLeft)
                        .offset(point(px(0.0), px(self.size + 6.0)))
                        .snap_to_window_with_margin(px(8.0))
                        .child(popover),
                )
                .with_priority(crate::modal::TAURI_SELECT_LAYER_PRIORITY + 1),
            );
        }

        root
    }
}

#[allow(clippy::too_many_arguments)]
fn render_color_picker_popover(
    id: &ElementId,
    tokens: &ThemeTokens,
    state: Entity<ColorPickerState>,
    hue: f32,
    sat: f32,
    val: f32,
    current_rgb: u32,
    sv_bounds: Rc<Cell<Bounds<Pixels>>>,
    hue_bounds: Rc<Cell<Bounds<Pixels>>>,
    on_change: Rc<dyn Fn(String, &mut Window, &mut App)>,
) -> AnyElement {
    let theme = tokens.ui;
    let modern = tokens.is_modern_shell();
    let popover_radius = if modern {
        tokens.radii.modern_menu()
    } else {
        tokens.radii.md
    };
    let popover_border = if modern {
        surface::modern_popover_border_color(tokens)
    } else {
        rgb(theme.border)
    };

    let pure_hue = hsv_to_rgb24(hue, 1.0, 1.0);
    let sv_canvas = canvas(
        move |bounds, _, _| {
            sv_bounds.set(bounds);
            bounds
        },
        move |bounds, _, window, _| {
            let radius = px(6.0);
            // 1. Solid pure hue base
            window.paint_quad(quad(
                bounds,
                Corners::all(radius),
                rgb(pure_hue),
                Edges::default(),
                rgba(0x00000000),
                BorderStyle::Solid,
            ));
            // 2. White -> transparent horizontal gradient (Saturation)
            window.paint_quad(quad(
                bounds,
                Corners::all(radius),
                linear_gradient(
                    90.0,
                    linear_color_stop(rgb(0xffffff), 0.0),
                    linear_color_stop(rgba(0xffffff00), 1.0),
                ),
                Edges::default(),
                rgba(0x00000000),
                BorderStyle::Solid,
            ));
            // 3. Transparent -> black vertical gradient (Value)
            window.paint_quad(quad(
                bounds,
                Corners::all(radius),
                linear_gradient(
                    180.0,
                    linear_color_stop(rgba(0x00000000), 0.0),
                    linear_color_stop(rgb(0x000000), 1.0),
                ),
                Edges::default(),
                rgba(0x00000000),
                BorderStyle::Solid,
            ));

            // Crisp crosshair indicator at (sat, 1 - val)
            let w = f32::from(bounds.size.width);
            let h = f32::from(bounds.size.height);
            let cx_pt = f32::from(bounds.origin.x) + sat * w;
            let cy_pt = f32::from(bounds.origin.y) + (1.0 - val) * h;
            let outer_r = 6.5_f32;
            let inner_r = 5.0_f32;
            window.paint_quad(quad(
                Bounds::new(
                    point(px(cx_pt - outer_r), px(cy_pt - outer_r)),
                    size(px(outer_r * 2.0), px(outer_r * 2.0)),
                ),
                Corners::all(px(outer_r)),
                rgba(0x00000000),
                Edges::all(px(1.5)),
                rgba(0x000000aa),
                BorderStyle::Solid,
            ));
            window.paint_quad(quad(
                Bounds::new(
                    point(px(cx_pt - inner_r), px(cy_pt - inner_r)),
                    size(px(inner_r * 2.0), px(inner_r * 2.0)),
                ),
                Corners::all(px(inner_r)),
                rgb(current_rgb),
                Edges::all(px(1.5)),
                rgb(0xffffff),
                BorderStyle::Solid,
            ));
        },
    )
    .size_full();

    let sv_down_state = state.clone();
    let sv_down_cb = on_change.clone();
    let sv_move_state = state.clone();
    let sv_move_cb = on_change.clone();
    let sv_up_state = state.clone();

    let sv_box = div()
        .id(SharedString::from(format!("{id:?}-sv")))
        .w(px(SV_WIDTH))
        .h(px(SV_HEIGHT))
        .rounded(px(6.0))
        .overflow_hidden()
        .border_1()
        .border_color(surface::control_border_color(tokens))
        .cursor(CursorStyle::Crosshair)
        .on_mouse_down(
            MouseButton::Left,
            move |event: &MouseDownEvent, window, cx| {
                let next = sv_down_state.update(cx, |s, cx| {
                    s.dragging = Some(DragAxis::Sv);
                    let changed = s.apply_sv_point(event.position);
                    cx.notify();
                    changed
                });
                if let Some(rgb24) = next {
                    sv_down_cb(format_rgb24_hex(rgb24), window, cx);
                }
                window.refresh();
                cx.stop_propagation();
            },
        )
        .on_mouse_move(move |event: &MouseMoveEvent, window, cx| {
            if event.pressed_button == Some(MouseButton::Left)
                && sv_move_state.read(cx).dragging == Some(DragAxis::Sv)
            {
                let next = sv_move_state.update(cx, |s, cx| {
                    let changed = s.apply_sv_point(event.position);
                    cx.notify();
                    changed
                });
                if let Some(rgb24) = next {
                    sv_move_cb(format_rgb24_hex(rgb24), window, cx);
                }
                window.refresh();
                cx.stop_propagation();
            }
        })
        .on_mouse_up(MouseButton::Left, move |_, _, cx| {
            sv_up_state.update(cx, |s, _| s.dragging = None);
        })
        .child(sv_canvas);

    let hue_canvas = canvas(
        move |bounds, _, _| {
            hue_bounds.set(bounds);
            bounds
        },
        move |bounds, _, window, _| {
            const STOPS: [u32; 7] = [
                0xff0000, 0xffff00, 0x00ff00, 0x00ffff, 0x0000ff, 0xff00ff, 0xff0000,
            ];
            let x0 = f32::from(bounds.origin.x);
            let y0 = f32::from(bounds.origin.y);
            let w = f32::from(bounds.size.width);
            let h = f32::from(bounds.size.height);
            let seg_w = w / 6.0;
            for i in 0..6 {
                let seg_bounds = Bounds::new(
                    point(px(x0 + seg_w * i as f32), px(y0)),
                    size(px(seg_w + 0.5), px(h)),
                );
                window.paint_quad(fill(
                    seg_bounds,
                    linear_gradient(
                        90.0,
                        linear_color_stop(rgb(STOPS[i]), 0.0),
                        linear_color_stop(rgb(STOPS[i + 1]), 1.0),
                    ),
                ));
            }

            let thumb_x = (x0 + (hue / 360.0) * w).clamp(x0 + 6.0, x0 + w - 6.0);
            let thumb_y = y0 + h * 0.5;
            let r = 6.0_f32;
            window.paint_quad(quad(
                Bounds::new(
                    point(px(thumb_x - r), px(thumb_y - r)),
                    size(px(r * 2.0), px(r * 2.0)),
                ),
                Corners::all(px(r)),
                rgb(pure_hue),
                Edges::all(px(2.0)),
                rgb(0xffffff),
                BorderStyle::Solid,
            ));
        },
    )
    .size_full();

    let hue_down_state = state.clone();
    let hue_down_cb = on_change.clone();
    let hue_move_state = state.clone();
    let hue_move_cb = on_change.clone();
    let hue_up_state = state.clone();

    let hue_bar = div()
        .id(SharedString::from(format!("{id:?}-hue")))
        .w(px(SV_WIDTH))
        .h(px(HUE_HEIGHT))
        .rounded_full()
        .overflow_hidden()
        .border_1()
        .border_color(surface::control_border_color(tokens))
        .cursor(CursorStyle::PointingHand)
        .on_mouse_down(
            MouseButton::Left,
            move |event: &MouseDownEvent, window, cx| {
                let next = hue_down_state.update(cx, |s, cx| {
                    s.dragging = Some(DragAxis::Hue);
                    let changed = s.apply_hue_point(event.position);
                    cx.notify();
                    changed
                });
                if let Some(rgb24) = next {
                    hue_down_cb(format_rgb24_hex(rgb24), window, cx);
                }
                window.refresh();
                cx.stop_propagation();
            },
        )
        .on_mouse_move(move |event: &MouseMoveEvent, window, cx| {
            if event.pressed_button == Some(MouseButton::Left)
                && hue_move_state.read(cx).dragging == Some(DragAxis::Hue)
            {
                let next = hue_move_state.update(cx, |s, cx| {
                    let changed = s.apply_hue_point(event.position);
                    cx.notify();
                    changed
                });
                if let Some(rgb24) = next {
                    hue_move_cb(format_rgb24_hex(rgb24), window, cx);
                }
                window.refresh();
                cx.stop_propagation();
            }
        })
        .on_mouse_up(MouseButton::Left, move |_, _, cx| {
            hue_up_state.update(cx, |s, _| s.dragging = None);
        })
        .child(hue_canvas);

    let mut presets_grid = div()
        .w(px(SV_WIDTH))
        .flex()
        .flex_row()
        .flex_wrap()
        .gap(px(6.0));

    for (idx, preset) in COLOR_PICKER_PRESETS.into_iter().enumerate() {
        let active = preset == current_rgb;
        let preset_state = state.clone();
        let preset_cb = on_change.clone();
        presets_grid = presets_grid.child(
            div()
                .id(SharedString::from(format!("{id:?}-p-{idx}")))
                .size(px(20.0))
                .rounded_full()
                .bg(rgb(preset))
                .border_1()
                .border_color(if active {
                    rgb(theme.text_heading)
                } else {
                    rgba(0x00000028)
                })
                .cursor(CursorStyle::PointingHand)
                .hover(|s| s.border_color(rgb(theme.accent)))
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    let next = preset_state.update(cx, |s, cx| {
                        s.dragging = None;
                        let changed = s.apply_preset(preset);
                        cx.notify();
                        changed
                    });
                    if let Some(rgb24) = next {
                        preset_cb(format_rgb24_hex(rgb24), window, cx);
                    }
                    window.refresh();
                    cx.stop_propagation();
                }),
        );
    }

    let footer = div()
        .w(px(SV_WIDTH))
        .flex()
        .items_center()
        .justify_between()
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(
                    div()
                        .size(px(14.0))
                        .rounded_full()
                        .border_1()
                        .border_color(surface::control_border_color(tokens))
                        .bg(rgb(current_rgb)),
                )
                .child(
                    div()
                        .text_size(px(tokens.metrics.ui_text_xs))
                        .text_color(rgb(theme.text_secondary))
                        .child(format_rgb24_hex(current_rgb)),
                ),
        );

    let close_state = state.clone();
    let up_state = state;
    material_surface(tokens, div(), MaterialRole::Popover)
        .id(SharedString::from(format!("{id:?}-popover")))
        .w(px(PICKER_WIDTH))
        .p(px(12.0))
        .rounded(px(popover_radius))
        .when(modern, |el| el.clip_rounded())
        .border_1()
        .border_color(popover_border)
        .shadow(surface::theme_overlay_shadow(tokens))
        .flex()
        .flex_col()
        .gap(px(10.0))
        .occlude()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_mouse_up(MouseButton::Left, move |_, _, cx| {
            up_state.update(cx, |s, _| s.dragging = None);
        })
        .on_mouse_down_out(move |_, window, cx| {
            close_state.update(cx, |s, cx| {
                if s.open {
                    s.open = false;
                    s.dragging = None;
                    cx.notify();
                }
            });
            window.refresh();
        })
        .child(sv_box)
        .child(hue_bar)
        .child(presets_grid)
        .child(footer)
        .into_any_element()
}
