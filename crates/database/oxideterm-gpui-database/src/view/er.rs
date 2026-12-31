// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::{SqliteWorkbenchView, WorkbenchDrag, toolbar_action, toolbar_sep, toolbar_strip};
use crate::session::{ErScene, ErTabState, SqliteContextMenuTarget};
use gpui::{prelude::*, *};
use oxideterm_gpui_ui::{
    StatusPillOptions, StatusTone, icons::LucideIcon, status_pill, surface,
    typography::tabular_nums_features,
};
use oxideterm_i18n::I18n;
use oxideterm_theme::ThemeTokens;
use std::cell::Cell;
use std::rc::Rc;

const ER_CARD_HEADER_H: f32 = 36.0;
const ER_CARD_ROW_H: f32 = 22.0;

fn column_anchor_y(y: f32, column: Option<usize>) -> f32 {
    y + column.map_or(ER_CARD_HEADER_H * 0.5, |idx| {
        ER_CARD_HEADER_H + (idx as f32 + 0.5) * ER_CARD_ROW_H
    })
}

fn render_er_canvas_backdrop_and_edges(
    view: EntityId,
    scene: &ErScene,
    viewport: Rc<Cell<(f32, f32)>>,
    viewport_origin: Rc<Cell<(f32, f32)>>,
    pan: (f32, f32),
    zoom: f32,
    selected_table: Option<String>,
    tokens: ThemeTokens,
) -> AnyElement {
    let graph = scene.graph.clone();
    let positions = scene.positions.clone();
    let endpoints = scene.endpoints.clone();
    let theme = tokens.ui;
    let dot_color =
        surface::color_with_alpha(theme.border, if theme.is_light() { 0x66 } else { 0x44 });
    let edge_color =
        surface::color_with_alpha(theme.text_muted, if theme.is_light() { 0x99 } else { 0x88 });
    let edge_active_color = rgb(theme.accent);
    let edge_glow_color = surface::color_with_alpha(theme.accent, 0x33);

    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            viewport_origin.set((f32::from(bounds.origin.x), f32::from(bounds.origin.y)));
            let width = f32::from(bounds.size.width);
            let height = f32::from(bounds.size.height);
            let previous = viewport.replace((width, height));
            if previous != (width, height) {
                window.on_next_frame(move |_, cx| cx.notify(view));
                // Cards are culled until the first measurement. Don't flash
                // their edges at the unmeasured origin for one frame.
                if previous.0 <= 0. || previous.1 <= 0. {
                    return;
                }
            }
            if width <= 1.0 || height <= 1.0 {
                return;
            }

            // Subtle scaled dot grid to convey spatial pan/zoom state.
            let mut step = 24.0 * zoom;
            while step < 14.0 {
                step *= 2.0;
            }
            let offset_x = pan.0.rem_euclid(step);
            let offset_y = pan.1.rem_euclid(step);
            let dot_size = px(if zoom < 0.7 { 1.5 } else { 2.0 });
            let mut y = offset_y;
            while y < height {
                let mut x = offset_x;
                while x < width {
                    window.paint_quad(fill(
                        Bounds::new(
                            point(bounds.origin.x + px(x), bounds.origin.y + px(y)),
                            size(dot_size, dot_size),
                        ),
                        dot_color,
                    ));
                    x += step;
                }
                y += step;
            }

            let to_screen = |wx: f32, wy: f32| {
                point(
                    bounds.origin.x + px(wx * zoom + pan.0),
                    bounds.origin.y + px(wy * zoom + pan.1),
                )
            };

            // Paint unselected edges first so highlighted edges stay crisp on top.
            for pass in [false, true] {
                if pass && selected_table.is_none() {
                    break;
                }
                for (edge_idx, &(from, from_col, to, to_col)) in endpoints.iter().enumerate() {
                    let (a, b) = (&graph.nodes[from], &graph.nodes[to]);
                    let ((ax, ay), (bx, by)) = (positions[from], positions[to]);
                    let is_active = selected_table
                        .as_deref()
                        .is_some_and(|sel| sel == a.name || sel == b.name);
                    if is_active != pass {
                        continue;
                    }
                    let y0 = column_anchor_y(ay, from_col);
                    let y1 = column_anchor_y(by, to_col);
                    // Stagger control handles across parallel edges so curves in the
                    // same inter-layer channel stay visually distinct.
                    let stagger = ((edge_idx % 5) as f32 - 2.0) * 8.0;
                    let (x0, x1, dx0, dx1) = if from == to {
                        let loop_dx = 52.0 + (edge_idx % 3) as f32 * 10.0;
                        (ax + a.width, bx + b.width, loop_dx, loop_dx)
                    } else if ax + a.width <= bx {
                        let span = ((bx - (ax + a.width)) * 0.44).clamp(36.0, 96.0);
                        (ax + a.width, bx, span + stagger, -(span - stagger))
                    } else if bx + b.width <= ax {
                        let span = ((ax - (bx + b.width)) * 0.44).clamp(36.0, 96.0);
                        (ax, bx + b.width, -(span + stagger), span - stagger)
                    } else {
                        let bow = 56.0 + (edge_idx % 4) as f32 * 10.0;
                        (ax + a.width, bx + b.width, bow, bow)
                    };
                    let bend = if from == to && (y0 - y1).abs() < 4.0 {
                        28.0
                    } else if (y0 - y1).abs() < 1.0 && (x0 - x1).abs() < 1.0 {
                        38.0
                    } else {
                        0.0
                    };

                    // The curve is inside the hull of its four control points.
                    let margin = (dx0.abs().max(dx1.abs()) + 24.0) * zoom + 16.;
                    if x0.max(x1) * zoom + pan.0 < -margin
                        || x0.min(x1) * zoom + pan.0 > width + margin
                        || y0.max(y1) * zoom + pan.1 < -margin
                        || y0.min(y1) * zoom + pan.1 > height + margin
                    {
                        continue;
                    }
                    let p0 = to_screen(x0, y0);
                    let c1 = to_screen(x0 + dx0, y0 - bend);
                    let c2 = to_screen(x1 + dx1, y1 + bend);
                    let p3 = to_screen(x1, y1);

                    if is_active {
                        let mut glow = PathBuilder::stroke(px((5.0 * zoom).clamp(3.0, 7.0)));
                        glow.move_to(p0);
                        glow.cubic_bezier_to(p3, c1, c2);
                        if let Ok(path) = glow.build() {
                            window.paint_path(path, edge_glow_color);
                        }
                    }

                    let stroke_w = (if is_active { 2.1 } else { 1.5 } * zoom).clamp(1.0, 3.0);
                    let mut curve = PathBuilder::stroke(px(stroke_w));
                    curve.move_to(p0);
                    curve.cubic_bezier_to(p3, c1, c2);
                    if let Ok(path) = curve.build() {
                        window.paint_path(
                            path,
                            if is_active {
                                edge_active_color.into()
                            } else {
                                edge_color
                            },
                        );
                    }

                    // Directional arrowhead pointing into the referenced parent column.
                    let dir_x = if dx1 < 0.0 { 1.0 } else { -1.0 };
                    let arrow_len = (7.5 * zoom).clamp(4.5, 11.0);
                    let arrow_half = (3.8 * zoom).clamp(2.5, 6.0);
                    let tip = p3;
                    let base_x = f32::from(tip.x) - dir_x * arrow_len;
                    let tip_y = f32::from(tip.y);
                    let mut head = PathBuilder::fill();
                    head.move_to(tip);
                    head.line_to(point(px(base_x), px(tip_y - arrow_half)));
                    head.line_to(point(px(base_x), px(tip_y + arrow_half)));
                    head.close();
                    if let Ok(path) = head.build() {
                        window.paint_path(
                            path,
                            if is_active {
                                edge_active_color.into()
                            } else {
                                edge_color
                            },
                        );
                    }
                }
            }
        },
    )
    .absolute()
    .inset_0()
    .into_any_element()
}

impl SqliteWorkbenchView {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_er_tab(
        &self,
        inner_id: u64,
        er: &ErTabState,
        tokens: &ThemeTokens,
        i18n: &I18n,
        mono_font: &SharedString,
        has_background: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = tokens.ui;
        let seam = oxideterm_gpui_ui::chrome_seam_color(tokens, false);
        let border = surface::control_border_color(tokens);
        let hover_bg = surface::control_soft_hover_color(tokens);
        let tab_id = self.tab_id;
        let entity = self.entity.clone();
        let refresh_entity = entity.clone();
        let zoom_out_entity = entity.clone();
        let zoom_reset_entity = entity.clone();
        let zoom_in_entity = entity.clone();
        let export_entity = entity.clone();

        let table_count = er.graph.as_ref().map_or(0, |g| g.graph.nodes.len());
        let edge_count = er.graph.as_ref().map_or(0, |g| g.graph.edges.len());
        let camera = er.camera();
        let zoom = camera.zoom;
        let zoom_pct = (zoom * 100.0).round() as i32;

        let toolbar = toolbar_strip(
            ("sqlite-er-toolbar", inner_id),
            tokens,
            self.canvas_bg(tokens, has_background),
            div()
                .justify_between()
                .gap(px(10.0))
                .child(
                    div()
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(status_pill(
                            tokens,
                            i18n.t("sqlite.er.tables_count")
                                .replace("{{count}}", &table_count.to_string()),
                            StatusPillOptions::new(StatusTone::Neutral).compact(),
                        ))
                        .child(status_pill(
                            tokens,
                            i18n.t("sqlite.er.relations_count")
                                .replace("{{count}}", &edge_count.to_string()),
                            StatusPillOptions::new(StatusTone::Info).compact(),
                        ))
                        .when(table_count > 0, |row| {
                            row.child(
                                div()
                                    .ml(px(4.0))
                                    .text_size(px(tokens.metrics.ui_text_2xs))
                                    .text_color(rgb(theme.text_muted))
                                    .child(i18n.t("sqlite.er.double_click_hint")),
                            )
                        }),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            div()
                                .h(px(24.0))
                                .rounded(px(tokens.radii.sm))
                                .border_1()
                                .border_color(border)
                                .bg(surface::control_soft_fill_color(tokens))
                                .flex()
                                .items_center()
                                .overflow_hidden()
                                .child(
                                    div()
                                        .id(("sqlite-er-zoom-out", inner_id))
                                        .h_full()
                                        .w(px(24.0))
                                        .cursor_pointer()
                                        .hover(move |s| s.bg(hover_bg))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |_, _, _, cx| {
                                                zoom_out_entity.update(cx, |s, cx| {
                                                    s.zoom_er_canvas(tab_id, 1.0 / 1.15, cx);
                                                });
                                                cx.stop_propagation();
                                            }),
                                        )
                                        .child(
                                            svg()
                                                .path(LucideIcon::ZoomOut.path())
                                                .size(px(12.0))
                                                .text_color(rgb(theme.text_muted)),
                                        ),
                                )
                                .child(
                                    div()
                                        .id(("sqlite-er-zoom-reset", inner_id))
                                        .h_full()
                                        .px(px(7.0))
                                        .border_l_1()
                                        .border_r_1()
                                        .border_color(border)
                                        .cursor_pointer()
                                        .hover(move |s| s.bg(hover_bg))
                                        .flex()
                                        .items_center()
                                        .font_family(mono_font.clone())
                                        .font_features(tabular_nums_features())
                                        .text_size(px(tokens.metrics.ui_text_2xs))
                                        .text_color(rgb(theme.text))
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |_, _, _, cx| {
                                                zoom_reset_entity.update(cx, |s, cx| {
                                                    s.reset_er_view(tab_id, cx);
                                                });
                                                cx.stop_propagation();
                                            }),
                                        )
                                        .child(format!("{zoom_pct}%")),
                                )
                                .child(
                                    div()
                                        .id(("sqlite-er-zoom-in", inner_id))
                                        .h_full()
                                        .w(px(24.0))
                                        .cursor_pointer()
                                        .hover(move |s| s.bg(hover_bg))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |_, _, _, cx| {
                                                zoom_in_entity.update(cx, |s, cx| {
                                                    s.zoom_er_canvas(tab_id, 1.15, cx);
                                                });
                                                cx.stop_propagation();
                                            }),
                                        )
                                        .child(
                                            svg()
                                                .path(LucideIcon::ZoomIn.path())
                                                .size(px(12.0))
                                                .text_color(rgb(theme.text_muted)),
                                        ),
                                ),
                        )
                        .child(toolbar_sep(tokens))
                        .child({
                            let layout_entity = entity.clone();
                            toolbar_action(
                                tokens,
                                i18n.t("sqlite.er.auto_layout"),
                                Some(LucideIcon::Sparkles),
                                true,
                                false,
                            )
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |_, _, _, cx| {
                                    layout_entity.update(cx, |s, cx| s.auto_layout_er(tab_id, cx));
                                    cx.stop_propagation();
                                }),
                            )
                        })
                        .child(toolbar_sep(tokens))
                        .child(
                            toolbar_action(tokens, i18n.t("sqlite.er.refresh"), None, true, false)
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |_, _, _, cx| {
                                        refresh_entity
                                            .update(cx, |s, cx| s.refresh_er_tab(tab_id, cx));
                                        cx.stop_propagation();
                                    }),
                                ),
                        )
                        .when(
                            table_count > 0
                                && self
                                    .entity
                                    .read(cx)
                                    .session(tab_id)
                                    .is_some_and(|s| s.can_transfer()),
                            |row| {
                                row.child(toolbar_sep(tokens)).child(
                                    toolbar_action(
                                        tokens,
                                        i18n.t("sqlite.er.export_svg"),
                                        Some(LucideIcon::Download),
                                        true,
                                        false,
                                    )
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |_, _, _, cx| {
                                            export_entity
                                                .update(cx, |s, cx| s.export_er_svg(tab_id, cx));
                                            cx.stop_propagation();
                                        }),
                                    ),
                                )
                            },
                        ),
                ),
        );

        let body: AnyElement = if let Some(err) = &er.error {
            div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .p_6()
                .text_size(px(tokens.metrics.ui_text_sm))
                .text_color(rgb(theme.error))
                .child(err.clone())
                .into_any_element()
        } else if er.loading && er.graph.is_none() {
            div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(tokens.metrics.ui_text_sm))
                .text_color(rgb(theme.text_muted))
                .child(i18n.t("plugin.status.loading"))
                .into_any_element()
        } else if let Some(graph) = &er.graph
            && !graph.graph.nodes.is_empty()
        {
            let (width, height) = er.viewport.get();
            let pan = camera.pan;
            let scroll_entity = entity.clone();
            let pinch_entity = entity.clone();
            let clear_select_entity = entity.clone();
            let canvas_ctx_entity = entity.clone();
            let minimap_entity = entity.clone();
            let is_dragging_er = matches!(
                self.active_drag,
                Some(WorkbenchDrag::ErPan { .. } | WorkbenchDrag::ErNode { .. })
            );
            let card_bg = self.card_bg(tokens, has_background);
            let card_radius = if tokens.is_modern_shell() {
                tokens.radii.modern_scaled(8.0, 12.0)
            } else {
                tokens.radii.md
            };

            let mut viewport = div()
                .id(("sqlite-er-viewport", inner_id))
                .relative()
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_hidden()
                .cursor(if is_dragging_er {
                    CursorStyle::ClosedHand
                } else {
                    CursorStyle::OpenHand
                })
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                        if event.click_count >= 2 {
                            clear_select_entity.update(cx, |s, cx| {
                                s.reset_er_view(tab_id, cx);
                            });
                        } else {
                            clear_select_entity.update(cx, |s, cx| {
                                s.select_er_node(tab_id, None, cx);
                            });
                            this.begin_er_pan(
                                (f32::from(event.position.x), f32::from(event.position.y)),
                                pan,
                                cx,
                            );
                        }
                        window.prevent_default();
                        cx.stop_propagation();
                    }),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |_, event: &MouseDownEvent, _, cx| {
                        canvas_ctx_entity.update(cx, |s, cx| {
                            s.open_context_menu(
                                tab_id,
                                event.position,
                                SqliteContextMenuTarget::ErCanvas,
                                cx,
                            );
                        });
                        cx.stop_propagation();
                    }),
                )
                .on_scroll(cx.listener(move |_, event: &ScrollEvent, _, cx| {
                    if scroll_entity.update(cx, |s, cx| s.handle_er_scroll(tab_id, event, cx)) {
                        cx.stop_propagation();
                    }
                }))
                .on_pinch(cx.listener(move |_, event: &PinchEvent, _, cx| {
                    if pinch_entity.update(cx, |s, cx| s.handle_er_pinch(tab_id, event, cx)) {
                        cx.stop_propagation();
                    }
                }))
                .child(render_er_canvas_backdrop_and_edges(
                    cx.entity_id(),
                    graph,
                    er.viewport.clone(),
                    er.viewport_origin.clone(),
                    pan,
                    zoom,
                    er.selected_table.clone(),
                    *tokens,
                ));

            let scaled_header = ER_CARD_HEADER_H * zoom.max(ErTabState::MIN_FIT_ZOOM);
            let scaled_row = ER_CARD_ROW_H * zoom.max(ErTabState::MIN_FIT_ZOOM);
            for index in graph.visible_cards(pan, zoom, width, height) {
                let node = &graph.graph.nodes[index];
                let start_pos = graph.positions[index];
                let x = start_pos.0 * zoom + pan.0;
                let y = start_pos.1 * zoom + pan.1;
                if width <= 0.
                    || height <= 0.
                    || x > width + 32.
                    || y > height + 32.
                    || x + node.width * zoom < -32.
                    || y + scaled_header + scaled_row * (node.columns.len() as f32) < -32.
                {
                    continue;
                }
                let selected = er.selected_table.as_deref() == Some(node.name.as_str());
                let table_name = node.name.clone();
                let open_name = node.name.clone();
                let select_name = node.name.clone();
                let ctx_name = node.name.clone();

                let select_entity = entity.clone();
                let open_entity = entity.clone();
                let card_ctx_entity = entity.clone();

                let title_size = (tokens.metrics.ui_text_xs * zoom).clamp(9.0, 16.0);
                let col_size = (tokens.metrics.ui_text_2xs * zoom).clamp(8.0, 14.0);
                let badge_size = (9.0 * zoom).clamp(7.0, 12.0);
                let card_border = if selected {
                    rgb(theme.accent).into()
                } else {
                    border
                };
                let header_bg = if selected {
                    surface::color_with_alpha(
                        theme.accent,
                        if theme.is_light() { 0x1e } else { 0x32 },
                    )
                } else {
                    surface::control_soft_fill_color(tokens)
                };

                let mut card = div()
                    .id(SharedString::from(format!(
                        "sqlite-er-card-{inner_id}-{}",
                        node.name
                    )))
                    .absolute()
                    .left(px(x))
                    .top(px(y))
                    .w(px(node.width * zoom))
                    .rounded(px(card_radius * zoom.clamp(0.6, 1.3)))
                    .border_1()
                    .border_color(card_border)
                    .bg(card_bg)
                    .shadow_md()
                    .overflow_hidden()
                    .clip_rounded()
                    .cursor(CursorStyle::PointingHand)
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |_, event: &MouseDownEvent, _, cx| {
                            card_ctx_entity.update(cx, |s, cx| {
                                s.select_er_node(tab_id, Some(ctx_name.clone()), cx);
                                s.open_context_menu(
                                    tab_id,
                                    event.position,
                                    SqliteContextMenuTarget::ErNode {
                                        table: ctx_name.clone(),
                                    },
                                    cx,
                                );
                            });
                            cx.stop_propagation();
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                            if event.click_count >= 2 {
                                open_entity.update(cx, |s, cx| {
                                    s.open_table_tab(tab_id, open_name.clone(), false, cx);
                                });
                            } else {
                                select_entity.update(cx, |s, cx| {
                                    s.select_er_node(tab_id, Some(select_name.clone()), cx);
                                });
                                this.begin_er_node_drag(
                                    table_name.clone(),
                                    (f32::from(event.position.x), f32::from(event.position.y)),
                                    start_pos,
                                    zoom,
                                    cx,
                                );
                            }
                            window.prevent_default();
                            cx.stop_propagation();
                        }),
                    )
                    .child(
                        div()
                            .h(px(scaled_header))
                            .w_full()
                            .px(px((10.0 * zoom).max(5.0)))
                            .border_b_1()
                            .border_color(seam)
                            .bg(header_bg)
                            .flex()
                            .items_center()
                            .gap(px((6.0 * zoom).max(3.0)))
                            .child(
                                svg()
                                    .path(LucideIcon::Table.path())
                                    .size(px((12.0 * zoom).clamp(8.0, 16.0)))
                                    .flex_none()
                                    .text_color(rgb(theme.accent)),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .flex_1()
                                    .truncate()
                                    .text_size(px(title_size))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(theme.text_heading))
                                    .child(node.name.clone()),
                            ),
                    );

                let first = (((0. - y - scaled_header) / scaled_row).floor() as usize)
                    .saturating_sub(1)
                    .min(node.columns.len());
                let last = (((height - y - scaled_header) / scaled_row).ceil() as usize + 2)
                    .clamp(first, node.columns.len());
                if first > 0 {
                    card = card.child(div().h(px(first as f32 * scaled_row)));
                }
                for col in &node.columns[first..last] {
                    card = card.child(
                        div()
                            .h(px(scaled_row))
                            .when(scaled_row < 14., |row| row.line_height(px(scaled_row - 1.)))
                            .w_full()
                            .px(px((8.0 * zoom).max(4.0)))
                            .border_b_1()
                            .border_color(surface::hairline_divider_color(tokens, false))
                            .flex()
                            .items_center()
                            .gap(px((4.0 * zoom).max(2.0)))
                            .when(col.primary_key, |row| {
                                row.child(
                                    div()
                                        .flex_none()
                                        .px(px((3.5 * zoom).max(2.0)))
                                        .rounded(px(3.0))
                                        .bg(surface::color_with_alpha(theme.warning, 0x26))
                                        .font_family(mono_font.clone())
                                        .text_size(px(badge_size))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(theme.warning))
                                        .child("PK"),
                                )
                            })
                            .when(col.foreign_key, |row| {
                                row.child(
                                    div()
                                        .flex_none()
                                        .px(px((3.5 * zoom).max(2.0)))
                                        .rounded(px(3.0))
                                        .bg(surface::color_with_alpha(theme.accent, 0x24))
                                        .font_family(mono_font.clone())
                                        .text_size(px(badge_size))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(theme.accent))
                                        .child("FK"),
                                )
                            })
                            .child(
                                div()
                                    .min_w_0()
                                    .flex_1()
                                    .truncate()
                                    .text_size(px(col_size))
                                    .font_weight(if col.not_null {
                                        FontWeight::MEDIUM
                                    } else {
                                        FontWeight::NORMAL
                                    })
                                    .text_color(rgb(theme.text))
                                    .child(col.name.clone()),
                            )
                            .when(!col.data_type.is_empty(), |row| {
                                row.child(
                                    div()
                                        .flex_none()
                                        .max_w(px((72.0 * zoom).max(36.0)))
                                        .truncate()
                                        .font_family(mono_font.clone())
                                        .text_size(px(badge_size))
                                        .text_color(rgb(theme.text_muted))
                                        .child(col.data_type.to_ascii_lowercase()),
                                )
                            }),
                    );
                }

                if last < node.columns.len() {
                    card = card.child(div().h(px((node.columns.len() - last) as f32 * scaled_row)));
                }
                viewport = viewport.child(card);
            }

            if width > 1.0 && height > 1.0 {
                viewport = viewport.child(div().absolute().bottom(px(16.0)).right(px(16.0)).child(
                    render_er_minimap(
                        inner_id,
                        tokens,
                        has_background,
                        graph,
                        pan,
                        zoom,
                        (width, height),
                        er.selected_table.as_deref(),
                        move |wx, wy, _window, cx| {
                            minimap_entity.update(cx, |s, cx| {
                                s.center_er_on_world(tab_id, wx, wy, cx);
                            });
                        },
                    ),
                ));
            }

            viewport.into_any_element()
        } else {
            div()
                .flex_1()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(8.0))
                .text_color(rgb(theme.text_muted))
                .child(
                    svg()
                        .path(LucideIcon::GitFork.path())
                        .size(px(24.0))
                        .text_color(rgb(theme.text_muted)),
                )
                .child(
                    div()
                        .text_size(px(tokens.metrics.ui_text_sm))
                        .child(i18n.t("sqlite.er.empty")),
                )
                .into_any_element()
        };

        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .flex_col()
            .bg(self.canvas_bg(tokens, has_background))
            .child(toolbar)
            .child(body)
            .into_any_element()
    }
}

#[allow(clippy::too_many_arguments)]
fn render_er_minimap(
    inner_id: u64,
    tokens: &ThemeTokens,
    has_background: bool,
    scene: &ErScene,
    pan: (f32, f32),
    zoom: f32,
    viewport_size: (f32, f32),
    selected_table: Option<&str>,
    on_jump: impl Fn(f32, f32, &mut Window, &mut App) + 'static,
) -> AnyElement {
    const MAP_W: f32 = 156.0;
    const MAP_H: f32 = 92.0;
    const MAP_PAD: f32 = 8.0;

    let theme = tokens.ui;
    let (min_x, min_y, max_x, max_y) = scene.bounds.unwrap_or_else(|| {
        let mut x0 = f32::INFINITY;
        let mut y0 = f32::INFINITY;
        let mut x1 = f32::NEG_INFINITY;
        let mut y1 = f32::NEG_INFINITY;
        for (node, &(px_x, px_y)) in scene.graph.nodes.iter().zip(scene.positions.iter()) {
            let h = ER_CARD_HEADER_H + node.columns.len() as f32 * ER_CARD_ROW_H;
            x0 = x0.min(px_x);
            y0 = y0.min(px_y);
            x1 = x1.max(px_x + node.width);
            y1 = y1.max(px_y + h);
        }
        if x0.is_finite() {
            (x0, y0, x1, y1)
        } else {
            (0.0, 0.0, 240.0, 140.0)
        }
    });

    let bw = (max_x - min_x).max(120.0);
    let bh = (max_y - min_y).max(80.0);
    let scale = ((MAP_W - MAP_PAD * 2.0) / bw).min((MAP_H - MAP_PAD * 2.0) / bh);
    let map_ox = (MAP_W - bw * scale) * 0.5 - min_x * scale;
    let map_oy = (MAP_H - bh * scale) * 0.5 - min_y * scale;

    let origin_cell = Rc::new(Cell::new((0.0_f32, 0.0_f32)));
    let on_jump = Rc::new(on_jump);

    let markers: Vec<(f32, f32, f32, f32, bool)> = scene
        .graph
        .nodes
        .iter()
        .zip(scene.positions.iter())
        .map(|(node, &(nx, ny))| {
            let h = ER_CARD_HEADER_H + node.columns.len() as f32 * ER_CARD_ROW_H;
            let selected = selected_table.is_some_and(|sel| sel == node.name);
            (nx, ny, node.width, h, selected)
        })
        .collect();

    let origin_paint = origin_cell.clone();
    let paint_canvas = canvas(
        move |bounds, _window, _cx| {
            origin_paint.set((f32::from(bounds.origin.x), f32::from(bounds.origin.y)));
            bounds
        },
        move |bounds, _, window, _cx| {
            let ox = f32::from(bounds.origin.x);
            let oy = f32::from(bounds.origin.y);

            for &(nx, ny, nw, nh, selected) in &markers {
                let fill_color = if selected {
                    rgba((theme.accent << 8) | 0xcc)
                } else {
                    rgba((theme.text_muted << 8) | 0x88)
                };
                window.paint_quad(gpui::quad(
                    gpui::Bounds {
                        origin: point(px(ox + map_ox + nx * scale), px(oy + map_oy + ny * scale)),
                        size: gpui::size(px((nw * scale).max(5.0)), px((nh * scale).max(4.0))),
                    },
                    px(2.0),
                    fill_color,
                    gpui::Edges::default(),
                    gpui::transparent_black(),
                    gpui::BorderStyle::default(),
                ));
            }

            let (vp_w, vp_h) = viewport_size;
            if zoom > 0.0 && vp_w > 1.0 && vp_h > 1.0 {
                let vw_left = -pan.0 / zoom;
                let vw_top = -pan.1 / zoom;
                let vw_right = (vp_w - pan.0) / zoom;
                let vw_bottom = (vp_h - pan.1) / zoom;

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
        .id(("sqlite-er-minimap", inner_id))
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
        .on_mouse_down(MouseButton::Left, move |event, window, cx| {
            jump_to(event.position, window, cx);
            cx.stop_propagation();
        })
        .on_mouse_move(move |event, window, cx| {
            if event.pressed_button == Some(MouseButton::Left) {
                jump_drag(event.position, window, cx);
                cx.stop_propagation();
            }
        })
        .child(paint_canvas)
        .into_any_element()
}
