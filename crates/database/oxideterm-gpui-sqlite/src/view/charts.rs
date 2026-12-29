// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::SqliteWorkbenchView;
use crate::session::{DashboardTabState, QueryTabState};
use gpui::{prelude::*, *};
use oxideterm_gpui_ui::{
    ScrollableElement, StatusPillOptions, StatusTone,
    button::{ButtonTone, button},
    icons::LucideIcon,
    status_pill, surface,
    typography::tabular_nums_features,
};
use oxideterm_i18n::I18n;
use oxideterm_sqlite::{ChartConfig, ChartSeriesData, ChartType};
use oxideterm_theme::ThemeTokens;
use std::f32::consts::{FRAC_PI_2, TAU};
use std::rc::Rc;

const CHART_PALETTE: [u32; 8] = [
    0x3b82f6, 0x10b981, 0xf59e0b, 0x8b5cf6, 0xec4899, 0x06b6d4, 0x84cc16, 0xf97316,
];

fn series_color(index: usize, tokens: &ThemeTokens) -> u32 {
    if index == 0 {
        tokens.ui.accent
    } else {
        CHART_PALETTE[index % CHART_PALETTE.len()]
    }
}

fn compact_num(v: f64) -> String {
    let abs = v.abs();
    if abs >= 1_000_000_000.0 {
        format!("{:.1}B", v / 1_000_000_000.0)
    } else if abs >= 1_000_000.0 {
        format!("{:.1}M", v / 1_000_000.0)
    } else if abs >= 10_000.0 {
        format!("{:.1}k", v / 1_000.0)
    } else if (v - v.round()).abs() < 1e-6 {
        format!("{:.0}", v)
    } else {
        format!("{v:.2}")
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_owned()
    }
}

fn short_label(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_owned()
    } else {
        let mut out: String = s.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

fn chart_type_short_label(ct: ChartType) -> &'static str {
    match ct {
        ChartType::Bar => "Bar",
        ChartType::HorizontalBar => "H-Bar",
        ChartType::Line => "Line",
        ChartType::Area => "Area",
        ChartType::Pie => "Pie",
        ChartType::Donut => "Donut",
        ChartType::Scatter => "Scatter",
        ChartType::Funnel => "Funnel",
    }
}

/// Shared native GPUI vector chart renderer for both Query Chart subtab and BI Dashboard cards.
#[allow(clippy::too_many_arguments)]
fn render_chart_plot(
    id_prefix: String,
    data: &ChartSeriesData,
    config: &ChartConfig,
    active_filter_value: Option<&str>,
    tokens: &ThemeTokens,
    mono_font: &SharedString,
    compact: bool,
    on_select: Rc<dyn Fn(String, &mut App)>,
) -> AnyElement {
    let theme = tokens.ui;
    let hover_bg = surface::control_soft_hover_color(tokens);
    let grid_line = surface::hairline_divider_color(tokens, false);
    let tokens_copy = *tokens;

    if data.points.is_empty() {
        return div()
            .flex_1()
            .min_h_0()
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(tokens.metrics.ui_text_xs))
            .text_color(rgb(theme.text_muted))
            .child("—")
            .into_any_element();
    }

    match config.chart_type {
        ChartType::Bar => {
            let lo = data.min_value.min(0.0);
            let mut hi = data.max_value.max(0.0);
            if (hi - lo).abs() < f64::EPSILON {
                hi = lo + 1.0;
            }
            let span = hi - lo;
            let count = data.points.len();
            let stride = if count > 14 {
                (count / 8).max(1)
            } else if count > 8 && compact {
                2
            } else {
                1
            };

            let y_ticks = div()
                .w(px(if compact { 44.0 } else { 54.0 }))
                .h_full()
                .flex_none()
                .pb(px(20.0))
                .flex()
                .flex_col()
                .justify_between()
                .items_end()
                .pr(px(6.0))
                .font_family(mono_font.clone())
                .font_features(tabular_nums_features())
                .text_size(px(9.5))
                .text_color(rgb(theme.text_muted))
                .children((0..=4).rev().map(|t| {
                    let v = lo + span * t as f64 / 4.0;
                    div().child(compact_num(v))
                }));

            let mut bars_row = div()
                .relative()
                .flex_1()
                .min_w_0()
                .h_full()
                .flex()
                .items_end()
                .gap(px(if count > 24 { 2.0 } else { 5.0 }))
                .px(px(6.0))
                .child(
                    // Subtle horizontal gridlines behind bars
                    div()
                        .absolute()
                        .inset_0()
                        .pb(px(20.0))
                        .flex()
                        .flex_col()
                        .justify_between()
                        .children((0..=4).map(move |_| div().w_full().h(px(1.0)).bg(grid_line))),
                );

            for (idx, pt) in data.points.iter().enumerate() {
                let frac = ((pt.value - lo) / span).clamp(0.02, 1.0) as f32;
                let selected = active_filter_value == Some(pt.label.as_str());
                let base_hex = series_color(0, tokens);
                let bar_color = if active_filter_value.is_some() && !selected {
                    surface::color_with_alpha(base_hex, 0x55)
                } else {
                    rgb(base_hex).into()
                };
                let tip = format!("{} · {} ({})", pt.label, compact_num(pt.value), pt.count);
                let click_val = pt.label.clone();
                let cb = on_select.clone();
                let show_label = idx % stride == 0;

                bars_row = bars_row.child(
                    div()
                        .id(SharedString::from(format!("{id_prefix}-bar-{idx}")))
                        .flex_1()
                        .min_w(px(4.0))
                        .h_full()
                        .flex()
                        .flex_col()
                        .justify_end()
                        .items_center()
                        .cursor_pointer()
                        .tooltip(move |_, cx| {
                            oxideterm_gpui_ui::tooltip::tooltip_view(
                                tokens_copy,
                                tip.clone(),
                                None,
                                cx,
                            )
                        })
                        .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                            cb(click_val.clone(), cx);
                            cx.stop_propagation();
                        })
                        .child(
                            div()
                                .flex_1()
                                .w_full()
                                .flex()
                                .items_end()
                                .justify_center()
                                .child(
                                    div()
                                        .w_full()
                                        .max_w(px(42.0))
                                        .h(relative(frac))
                                        .min_h(px(3.0))
                                        .rounded_t(px(3.5))
                                        .bg(bar_color)
                                        .when(selected, |el| {
                                            el.border_1().border_color(rgb(theme.text_heading))
                                        }),
                                ),
                        )
                        .child(
                            div()
                                .h(px(20.0))
                                .w_full()
                                .pt(px(4.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .overflow_hidden()
                                .text_size(px(9.5))
                                .text_color(if selected {
                                    rgb(theme.accent)
                                } else {
                                    rgb(theme.text_muted)
                                })
                                .child(if show_label {
                                    short_label(&pt.label, if compact { 8 } else { 12 })
                                } else {
                                    String::new()
                                }),
                        ),
                );
            }

            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .flex()
                .items_stretch()
                .child(y_ticks)
                .child(bars_row)
                .into_any_element()
        }
        ChartType::HorizontalBar => {
            let max_abs = data
                .points
                .iter()
                .map(|p| p.value.abs())
                .fold(0.0_f64, f64::max)
                .max(1e-9);
            let mut list = div()
                .id(SharedString::from(format!("{id_prefix}-hbar-scroll")))
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_y_scrollbar()
                .flex()
                .flex_col()
                .gap(px(if compact { 5.0 } else { 7.0 }))
                .pr(px(6.0));

            for (idx, pt) in data.points.iter().enumerate() {
                let frac = (pt.value.abs() / max_abs).clamp(0.02, 1.0) as f32;
                let selected = active_filter_value == Some(pt.label.as_str());
                let hex = series_color(0, tokens);
                let fill_color = if active_filter_value.is_some() && !selected {
                    surface::color_with_alpha(hex, 0x55)
                } else {
                    rgb(hex).into()
                };
                let tip = format!("{} · {} ({})", pt.label, compact_num(pt.value), pt.count);
                let click_val = pt.label.clone();
                let cb = on_select.clone();

                list = list.child(
                    div()
                        .id(SharedString::from(format!("{id_prefix}-hbar-{idx}")))
                        .h(px(if compact { 22.0 } else { 26.0 }))
                        .w_full()
                        .px(px(4.0))
                        .rounded(px(tokens.radii.xs))
                        .hover(move |s| s.bg(hover_bg))
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .tooltip(move |_, cx| {
                            oxideterm_gpui_ui::tooltip::tooltip_view(
                                tokens_copy,
                                tip.clone(),
                                None,
                                cx,
                            )
                        })
                        .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                            cb(click_val.clone(), cx);
                            cx.stop_propagation();
                        })
                        .child(
                            div()
                                .w(px(if compact { 82.0 } else { 116.0 }))
                                .flex_none()
                                .truncate()
                                .text_size(px(tokens.metrics.ui_text_2xs))
                                .font_weight(if selected {
                                    FontWeight::SEMIBOLD
                                } else {
                                    FontWeight::NORMAL
                                })
                                .text_color(if selected {
                                    rgb(theme.accent)
                                } else {
                                    rgb(theme.text)
                                })
                                .child(pt.label.clone()),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .h(px(if compact { 12.0 } else { 15.0 }))
                                .rounded(px(3.0))
                                .bg(surface::control_soft_fill_color(tokens))
                                .overflow_hidden()
                                .child(
                                    div()
                                        .h_full()
                                        .w(relative(frac))
                                        .min_w(px(3.0))
                                        .rounded_r(px(3.0))
                                        .bg(fill_color),
                                ),
                        )
                        .child(
                            div()
                                .w(px(52.0))
                                .flex_none()
                                .flex()
                                .justify_end()
                                .font_family(mono_font.clone())
                                .font_features(tabular_nums_features())
                                .text_size(px(tokens.metrics.ui_text_2xs))
                                .text_color(rgb(theme.text_muted))
                                .child(compact_num(pt.value)),
                        ),
                );
            }

            list.into_any_element()
        }
        ChartType::Line | ChartType::Area | ChartType::Scatter => {
            let is_area = config.chart_type == ChartType::Area;
            let is_scatter = config.chart_type == ChartType::Scatter;
            let lo = data.min_value.min(0.0);
            let mut hi = data.max_value.max(0.0);
            if (hi - lo).abs() < f64::EPSILON {
                hi = lo + 1.0;
            }
            let span = hi - lo;
            let numeric_x = is_scatter && data.points.iter().all(|p| p.x_numeric.is_some());
            let (xmin, xmax) = data
                .points
                .iter()
                .filter_map(|p| p.x_numeric)
                .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), x| {
                    (a.min(x), b.max(x))
                });
            let points_for_canvas = data.points.clone();
            let accent_hex = series_color(0, tokens);
            let active_val = active_filter_value.map(str::to_owned);
            let bg_dot_ring = rgb(theme.bg);

            let vector_layer = canvas(
                |_, _, _| (),
                move |bounds, _, window, _| {
                    let w = f32::from(bounds.size.width);
                    let h = f32::from(bounds.size.height);
                    if w <= 8.0 || h <= 8.0 || points_for_canvas.is_empty() {
                        return;
                    }
                    let pad_x = 12.0_f32;
                    let pad_y = 10.0_f32;
                    let usable_w = (w - pad_x * 2.0).max(1.0);
                    let usable_h = (h - pad_y * 2.0).max(1.0);
                    let n = points_for_canvas.len();

                    // Horizontal gridlines
                    for tick in 0..=4 {
                        let y = bounds.origin.y + px(pad_y + usable_h * tick as f32 / 4.0);
                        let mut line = PathBuilder::stroke(px(1.0));
                        line.move_to(point(bounds.origin.x, y));
                        line.line_to(point(bounds.origin.x + px(w), y));
                        if let Ok(path) = line.build() {
                            window.paint_path(path, grid_line);
                        }
                    }

                    let coords: Vec<(Point<Pixels>, bool)> = points_for_canvas
                        .iter()
                        .enumerate()
                        .map(|(i, p)| {
                            let fx = if numeric_x && xmax > xmin {
                                ((p.x_numeric.unwrap_or(0.0) - xmin) / (xmax - xmin)) as f32
                            } else if n == 1 {
                                0.5
                            } else {
                                (i as f32 + 0.5) / n as f32
                            };
                            let fy = ((hi - p.value) / span).clamp(0.0, 1.0) as f32;
                            let pt = point(
                                bounds.origin.x + px(pad_x + fx * usable_w),
                                bounds.origin.y + px(pad_y + fy * usable_h),
                            );
                            let selected = active_val.as_deref() == Some(p.label.as_str());
                            (pt, selected)
                        })
                        .collect();

                    let baseline_y = bounds.origin.y
                        + px(pad_y + ((hi - 0.0_f64.clamp(lo, hi)) / span) as f32 * usable_h);

                    if is_area && coords.len() >= 2 {
                        let mut area = PathBuilder::fill();
                        area.move_to(point(coords[0].0.x, baseline_y));
                        for (pt, _) in &coords {
                            area.line_to(*pt);
                        }
                        area.line_to(point(coords[coords.len() - 1].0.x, baseline_y));
                        area.close();
                        if let Ok(path) = area.build() {
                            window.paint_path(path, surface::color_with_alpha(accent_hex, 0x2c));
                        }
                    }

                    if !is_scatter && coords.len() >= 2 {
                        let mut stroke = PathBuilder::stroke(px(2.25));
                        for (i, (pt, _)) in coords.iter().enumerate() {
                            if i == 0 {
                                stroke.move_to(*pt);
                            } else {
                                stroke.line_to(*pt);
                            }
                        }
                        if let Ok(path) = stroke.build() {
                            window.paint_path(path, rgb(accent_hex));
                        }
                    }

                    for (pt, selected) in coords {
                        let r = if selected {
                            5.5
                        } else if is_scatter {
                            4.5
                        } else {
                            3.5
                        };
                        window.paint_quad(gpui::quad(
                            Bounds::new(
                                point(pt.x - px(r + 1.5), pt.y - px(r + 1.5)),
                                size(px((r + 1.5) * 2.0), px((r + 1.5) * 2.0)),
                            ),
                            Corners::all(px(r + 1.5)),
                            bg_dot_ring,
                            Edges::default(),
                            rgba(0x00000000),
                            BorderStyle::Solid,
                        ));
                        window.paint_quad(gpui::quad(
                            Bounds::new(
                                point(pt.x - px(r), pt.y - px(r)),
                                size(px(r * 2.0), px(r * 2.0)),
                            ),
                            Corners::all(px(r)),
                            rgb(if selected { theme.warning } else { accent_hex }),
                            Edges::default(),
                            rgba(0x00000000),
                            BorderStyle::Solid,
                        ));
                    }
                },
            )
            .absolute()
            .inset_0();

            let count = data.points.len();
            let stride = if count > 12 { (count / 6).max(1) } else { 1 };
            let mut hit_strip = div()
                .absolute()
                .inset_0()
                .px(px(12.0))
                .flex()
                .items_stretch();
            for (idx, pt) in data.points.iter().enumerate() {
                let tip = format!("{} · {} ({})", pt.label, compact_num(pt.value), pt.count);
                let click_val = pt.label.clone();
                let cb = on_select.clone();
                hit_strip = hit_strip.child(
                    div()
                        .id(SharedString::from(format!("{id_prefix}-pt-{idx}")))
                        .flex_1()
                        .h_full()
                        .cursor_pointer()
                        .hover(|s| s.bg(surface::color_with_alpha(accent_hex, 0x10)))
                        .tooltip(move |_, cx| {
                            oxideterm_gpui_ui::tooltip::tooltip_view(
                                tokens_copy,
                                tip.clone(),
                                None,
                                cx,
                            )
                        })
                        .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                            cb(click_val.clone(), cx);
                            cx.stop_propagation();
                        }),
                );
            }

            let x_labels = div()
                .h(px(20.0))
                .w_full()
                .px(px(12.0))
                .flex()
                .items_center()
                .justify_between()
                .font_family(mono_font.clone())
                .font_features(tabular_nums_features())
                .text_size(px(9.5))
                .text_color(rgb(theme.text_muted))
                .children(if numeric_x && xmax > xmin {
                    (0..=4)
                        .map(|t| div().child(compact_num(xmin + (xmax - xmin) * t as f64 / 4.0)))
                        .collect::<Vec<_>>()
                } else {
                    data.points
                        .iter()
                        .enumerate()
                        .filter(|(i, _)| i % stride == 0)
                        .map(|(_, p)| {
                            div().child(short_label(&p.label, if compact { 8 } else { 12 }))
                        })
                        .collect::<Vec<_>>()
                });

            let y_ticks = div()
                .w(px(if compact { 44.0 } else { 54.0 }))
                .h_full()
                .flex_none()
                .pb(px(20.0))
                .flex()
                .flex_col()
                .justify_between()
                .items_end()
                .pr(px(6.0))
                .font_family(mono_font.clone())
                .font_features(tabular_nums_features())
                .text_size(px(9.5))
                .text_color(rgb(theme.text_muted))
                .children((0..=4).rev().map(|t| {
                    let v = lo + span * t as f64 / 4.0;
                    div().child(compact_num(v))
                }));

            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .flex()
                .items_stretch()
                .child(y_ticks)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .relative()
                                .flex_1()
                                .min_h_0()
                                .w_full()
                                .child(vector_layer)
                                .child(hit_strip),
                        )
                        .child(x_labels),
                )
                .into_any_element()
        }
        ChartType::Pie | ChartType::Donut => {
            let is_donut = config.chart_type == ChartType::Donut;
            let positive: Vec<(usize, &oxideterm_sqlite::ChartPoint)> = data
                .points
                .iter()
                .enumerate()
                .filter(|(_, p)| p.value > 0.0)
                .collect();
            let sum: f64 = positive.iter().map(|(_, p)| p.value).sum();
            if sum <= 0.0 {
                return div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(tokens.metrics.ui_text_xs))
                    .text_color(rgb(theme.text_muted))
                    .child("—")
                    .into_any_element();
            }

            let slices: Vec<(f32, f32, u32, bool)> = {
                let mut angle = -FRAC_PI_2;
                positive
                    .iter()
                    .map(|(i, p)| {
                        let sweep = (p.value / sum) as f32 * TAU;
                        let start = angle;
                        let end = angle + sweep;
                        angle = end;
                        let selected = active_filter_value == Some(p.label.as_str());
                        (start, end, series_color(*i, tokens), selected)
                    })
                    .collect()
            };
            let has_filter = active_filter_value.is_some();
            let ring_bg = rgb(theme.bg);

            let pie_canvas = canvas(
                |_, _, _| (),
                move |bounds, _, window, _| {
                    let w = f32::from(bounds.size.width);
                    let h = f32::from(bounds.size.height);
                    let r = (w.min(h) * 0.44).max(16.0);
                    let inner = if is_donut { r * 0.56 } else { 0.0 };
                    let cx = f32::from(bounds.origin.x) + w * 0.5;
                    let cy = f32::from(bounds.origin.y) + h * 0.5;

                    for &(start, end, hex, selected) in &slices {
                        let outer_r = if selected { r * 1.05 } else { r };
                        let steps = (((end - start) * outer_r * 0.25).ceil() as usize).clamp(8, 72);
                        let mut sector = PathBuilder::fill();
                        let p0 = point(
                            px(cx + outer_r * start.cos()),
                            px(cy + outer_r * start.sin()),
                        );
                        sector.move_to(p0);
                        for s in 1..=steps {
                            let a = start + (end - start) * s as f32 / steps as f32;
                            sector.line_to(point(
                                px(cx + outer_r * a.cos()),
                                px(cy + outer_r * a.sin()),
                            ));
                        }
                        if inner > 0.0 {
                            for s in (0..=steps).rev() {
                                let a = start + (end - start) * s as f32 / steps as f32;
                                sector.line_to(point(
                                    px(cx + inner * a.cos()),
                                    px(cy + inner * a.sin()),
                                ));
                            }
                        } else {
                            sector.line_to(point(px(cx), px(cy)));
                        }
                        sector.close();
                        if let Ok(path) = sector.build() {
                            let fill_color = if has_filter && !selected {
                                surface::color_with_alpha(hex, 0x55)
                            } else {
                                rgb(hex).into()
                            };
                            window.paint_path(path, fill_color);
                        }
                    }

                    // Crisp inner cutout ring for Donut so anti-aliasing is razor clean
                    if inner > 0.0 {
                        window.paint_quad(gpui::quad(
                            Bounds::new(
                                point(px(cx - inner), px(cy - inner)),
                                size(px(inner * 2.0), px(inner * 2.0)),
                            ),
                            Corners::all(px(inner)),
                            ring_bg,
                            Edges::default(),
                            rgba(0x00000000),
                            BorderStyle::Solid,
                        ));
                    }
                },
            )
            .size_full();

            let mut legend = div()
                .id(SharedString::from(format!("{id_prefix}-pie-legend")))
                .w(px(if compact { 154.0 } else { 220.0 }))
                .flex_none()
                .h_full()
                .overflow_y_scrollbar()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .pl(px(8.0));

            for (idx, pt) in positive {
                let pct = pt.value / sum * 100.0;
                let selected = active_filter_value == Some(pt.label.as_str());
                let hex = series_color(idx, tokens);
                let click_val = pt.label.clone();
                let cb = on_select.clone();

                legend = legend.child(
                    div()
                        .id(SharedString::from(format!("{id_prefix}-leg-{idx}")))
                        .h(px(24.0))
                        .px(px(6.0))
                        .rounded(px(tokens.radii.xs))
                        .bg(if selected {
                            surface::color_with_alpha(theme.accent, 0x1e)
                        } else {
                            rgba(0x00000000).into()
                        })
                        .hover(move |s| s.bg(hover_bg))
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                            cb(click_val.clone(), cx);
                            cx.stop_propagation();
                        })
                        .child(div().size(px(8.0)).rounded_full().flex_none().bg(rgb(hex)))
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .truncate()
                                .text_size(px(tokens.metrics.ui_text_2xs))
                                .font_weight(if selected {
                                    FontWeight::SEMIBOLD
                                } else {
                                    FontWeight::NORMAL
                                })
                                .text_color(if selected {
                                    rgb(theme.accent)
                                } else {
                                    rgb(theme.text)
                                })
                                .child(pt.label.clone()),
                        )
                        .child(
                            div()
                                .flex_none()
                                .font_family(mono_font.clone())
                                .font_features(tabular_nums_features())
                                .text_size(px(tokens.metrics.ui_text_2xs))
                                .text_color(rgb(theme.text_muted))
                                .child(format!("{} ({pct:.0}%)", compact_num(pt.value))),
                        ),
                );
            }

            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(
                    div()
                        .relative()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .child(pie_canvas)
                        .when(is_donut, |el| {
                            el.child(
                                div()
                                    .absolute()
                                    .inset_0()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .font_family(mono_font.clone())
                                    .font_features(tabular_nums_features())
                                    .text_size(px(if compact { 12.0 } else { 15.0 }))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(theme.text_heading))
                                    .child(compact_num(sum)),
                            )
                        }),
                )
                .child(legend)
                .into_any_element()
        }
        ChartType::Funnel => {
            let max_val = data
                .points
                .iter()
                .map(|p| p.value.max(0.0))
                .fold(0.0_f64, f64::max)
                .max(1e-9);
            let stages = data.points.iter().take(12).collect::<Vec<_>>();
            let mut stack = div()
                .id(SharedString::from(format!("{id_prefix}-funnel")))
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_y_scrollbar()
                .flex()
                .flex_col()
                .justify_center()
                .gap(px(if compact { 4.0 } else { 6.0 }))
                .px(px(12.0));

            for (idx, pt) in stages.iter().enumerate() {
                let frac = (pt.value.max(0.0) / max_val).clamp(0.14, 1.0) as f32;
                let pct = pt.value.max(0.0) / max_val * 100.0;
                let selected = active_filter_value == Some(pt.label.as_str());
                let hex = series_color(idx, tokens);
                let fill_color = if active_filter_value.is_some() && !selected {
                    surface::color_with_alpha(hex, 0x55)
                } else {
                    rgb(hex).into()
                };
                let click_val = pt.label.clone();
                let cb = on_select.clone();

                stack = stack.child(
                    div()
                        .id(SharedString::from(format!("{id_prefix}-fnl-{idx}")))
                        .w_full()
                        .flex()
                        .justify_center()
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                            cb(click_val.clone(), cx);
                            cx.stop_propagation();
                        })
                        .child(
                            div()
                                .w(relative(frac))
                                .min_w(px(120.0))
                                .h(px(if compact { 24.0 } else { 30.0 }))
                                .px(px(10.0))
                                .rounded(px(tokens.radii.sm))
                                .bg(fill_color)
                                .when(selected, |el| {
                                    el.border_1().border_color(rgb(theme.text_heading))
                                })
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .min_w_0()
                                        .flex_1()
                                        .truncate()
                                        .text_size(px(tokens.metrics.ui_text_2xs))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(0xffffff))
                                        .child(pt.label.clone()),
                                )
                                .child(
                                    div()
                                        .flex_none()
                                        .font_family(mono_font.clone())
                                        .font_features(tabular_nums_features())
                                        .text_size(px(tokens.metrics.ui_text_2xs))
                                        .text_color(rgba(0xffffffdd))
                                        .child(format!("{} · {pct:.0}%", compact_num(pt.value))),
                                ),
                        ),
                );
            }

            stack.into_any_element()
        }
    }
}

impl SqliteWorkbenchView {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_query_chart_pane(
        &self,
        inner_id: u64,
        query: &QueryTabState,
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

        let Some(config) = &query.chart_config else {
            return div()
                .flex_1()
                .min_h_0()
                .flex()
                .items_center()
                .justify_center()
                .p_6()
                .text_size(px(tokens.metrics.ui_text_xs))
                .text_color(rgb(theme.text_muted))
                .child(
                    query
                        .chart_error
                        .clone()
                        .unwrap_or_else(|| i18n.t("sqlite.chart.empty")),
                )
                .into_any_element();
        };

        let dim_entity = entity.clone();
        let measure_entity = entity.clone();
        let agg_entity = entity.clone();
        let pin_entity = entity.clone();
        let svg_entity = entity.clone();
        let png_entity = entity.clone();
        let clear_filter_entity = entity.clone();

        let mut type_strip = div()
            .h(px(24.0))
            .rounded(px(tokens.radii.sm))
            .border_1()
            .border_color(border)
            .bg(surface::control_soft_fill_color(tokens))
            .flex()
            .items_center()
            .overflow_hidden();

        for ct in ChartType::ALL {
            let active = config.chart_type == *ct;
            let type_entity = entity.clone();
            let chart_type = *ct;
            type_strip = type_strip.child(
                div()
                    .id(("sqlite-chart-type", (inner_id << 4) | (chart_type as u64)))
                    .h_full()
                    .px(px(7.0))
                    .bg(if active {
                        surface::color_with_alpha(
                            theme.accent,
                            if theme.is_light() { 0x20 } else { 0x34 },
                        )
                    } else {
                        rgba(0x00000000).into()
                    })
                    .hover(move |s| if active { s } else { s.bg(hover_bg) })
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .text_size(px(tokens.metrics.ui_text_2xs))
                    .font_weight(if active {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::NORMAL
                    })
                    .text_color(if active {
                        rgb(theme.accent)
                    } else {
                        rgb(theme.text_muted)
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |_, _, _, cx| {
                            type_entity.update(cx, |s, cx| {
                                s.set_query_chart_type(tab_id, inner_id, chart_type, cx);
                            });
                            cx.stop_propagation();
                        }),
                    )
                    .child(chart_type_short_label(chart_type)),
            );
        }

        let chip =
            |id: (&'static str, u64),
             k: String,
             v: String,
             on_click: Box<dyn Fn(&MouseDownEvent, &mut Window, &mut App)>| {
                div()
                    .id(id)
                    .h(px(24.0))
                    .px(px(8.0))
                    .rounded(px(tokens.radii.sm))
                    .border_1()
                    .border_color(border)
                    .bg(surface::control_soft_fill_color(tokens))
                    .hover(move |s| s.bg(hover_bg))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .on_mouse_down(MouseButton::Left, move |e, w, cx| on_click(e, w, cx))
                    .child(
                        div()
                            .text_size(px(tokens.metrics.ui_text_2xs))
                            .text_color(rgb(theme.text_muted))
                            .child(k),
                    )
                    .child(
                        div()
                            .font_family(mono_font.clone())
                            .text_size(px(tokens.metrics.ui_text_2xs))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(theme.text))
                            .child(v),
                    )
            };

        let controls = div()
            .min_h(px(36.0))
            .w_full()
            .flex_none()
            .px(px(10.0))
            .py(px(5.0))
            .border_b_1()
            .border_color(seam)
            .bg(self.canvas_bg(tokens, has_background))
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(6.0))
                    .child(type_strip)
                    .child(chip(
                        ("sqlite-chart-dim", inner_id),
                        i18n.t("sqlite.chart.dimension"),
                        config.dimension_col.clone(),
                        Box::new(cx.listener(move |_, _, _, cx| {
                            dim_entity.update(cx, |s, cx| {
                                s.cycle_query_chart_dimension(tab_id, inner_id, cx);
                            });
                            cx.stop_propagation();
                        })),
                    ))
                    .child(chip(
                        ("sqlite-chart-measure", inner_id),
                        i18n.t("sqlite.chart.measure"),
                        if config.measure_col.is_empty() {
                            "*".to_owned()
                        } else {
                            config.measure_col.clone()
                        },
                        Box::new(cx.listener(move |_, _, _, cx| {
                            measure_entity.update(cx, |s, cx| {
                                s.cycle_query_chart_measure(tab_id, inner_id, cx);
                            });
                            cx.stop_propagation();
                        })),
                    ))
                    .child(chip(
                        ("sqlite-chart-agg", inner_id),
                        i18n.t("sqlite.chart.aggregation"),
                        config.aggregation.label().to_owned(),
                        Box::new(cx.listener(move |_, _, _, cx| {
                            agg_entity.update(cx, |s, cx| {
                                s.cycle_query_chart_aggregation(tab_id, inner_id, cx);
                            });
                            cx.stop_propagation();
                        })),
                    )),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .when_some(query.chart_filter.clone(), |row, (col, val)| {
                        row.child(
                            div()
                                .id(("sqlite-chart-clear-filter", inner_id))
                                .h(px(24.0))
                                .px(px(8.0))
                                .rounded(px(tokens.radii.sm))
                                .border_1()
                                .border_color(surface::color_with_alpha(theme.accent, 0x66))
                                .bg(surface::color_with_alpha(theme.accent, 0x1a))
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .gap(px(5.0))
                                .text_size(px(tokens.metrics.ui_text_2xs))
                                .text_color(rgb(theme.accent))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |_, _, _, cx| {
                                        clear_filter_entity.update(cx, |s, cx| {
                                            s.clear_query_chart_filter(tab_id, inner_id, cx);
                                        });
                                        cx.stop_propagation();
                                    }),
                                )
                                .child(
                                    i18n.t("sqlite.chart.filtered_by")
                                        .replace("{{column}}", &col)
                                        .replace("{{value}}", &short_label(&val, 16)),
                                )
                                .child(
                                    svg()
                                        .path(LucideIcon::X.path())
                                        .size(px(11.0))
                                        .text_color(rgb(theme.accent)),
                                ),
                        )
                    })
                    .when(query.chart_data.is_some(), |row| {
                        row.child(
                            button(tokens, i18n.t("sqlite.chart.pin"), ButtonTone::Secondary)
                                .h(px(24.0))
                                .px(px(8.0))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |_, _, _, cx| {
                                        pin_entity.update(cx, |s, cx| {
                                            s.pin_query_chart_to_dashboard(tab_id, inner_id, cx);
                                        });
                                        cx.stop_propagation();
                                    }),
                                ),
                        )
                        .child(
                            button(tokens, "SVG".to_owned(), ButtonTone::Secondary)
                                .h(px(24.0))
                                .px(px(7.0))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |_, _, _, cx| {
                                        svg_entity.update(cx, |s, cx| {
                                            s.export_query_chart_svg(tab_id, inner_id, cx);
                                        });
                                        cx.stop_propagation();
                                    }),
                                ),
                        )
                        .child(
                            button(tokens, "PNG".to_owned(), ButtonTone::Secondary)
                                .h(px(24.0))
                                .px(px(7.0))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |_, _, _, cx| {
                                        png_entity.update(cx, |s, cx| {
                                            s.export_query_chart_png(tab_id, inner_id, cx);
                                        });
                                        cx.stop_propagation();
                                    }),
                                ),
                        )
                    }),
            );

        let plot_area: AnyElement = if let Some(data) = &query.chart_data {
            let filter_entity = entity.clone();
            let on_select: Rc<dyn Fn(String, &mut App)> = Rc::new(move |val, cx| {
                filter_entity.update(cx, |s, cx| {
                    s.toggle_query_chart_filter(tab_id, inner_id, val, cx);
                });
            });
            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .p(px(14.0))
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(render_chart_plot(
                    format!("qchart-{inner_id}"),
                    data,
                    config,
                    query.chart_filter.as_ref().map(|(_, v)| v.as_str()),
                    tokens,
                    mono_font,
                    false,
                    on_select,
                ))
                .child(
                    div()
                        .h(px(20.0))
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_end()
                        .gap(px(12.0))
                        .font_family(mono_font.clone())
                        .font_features(tabular_nums_features())
                        .text_size(px(tokens.metrics.ui_text_2xs))
                        .text_color(rgb(theme.text_muted))
                        .child(format!("n = {}", data.points.len()))
                        .child(format!("min = {}", compact_num(data.min_value)))
                        .child(format!("max = {}", compact_num(data.max_value)))
                        .child(format!("sum = {}", compact_num(data.total))),
                )
                .into_any_element()
        } else {
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .items_center()
                .justify_center()
                .p_6()
                .text_size(px(tokens.metrics.ui_text_xs))
                .text_color(rgb(theme.text_muted))
                .child(
                    query
                        .chart_error
                        .clone()
                        .unwrap_or_else(|| i18n.t("sqlite.chart.empty")),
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
            .child(controls)
            .child(plot_area)
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_dashboard_tab(
        &self,
        inner_id: u64,
        dash: &DashboardTabState,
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
        let clear_entity = entity.clone();

        let card_bg = rgb(theme.bg_panel);
        let card_radius = if tokens.is_modern_shell() {
            tokens.radii.modern_scaled(10.0, 14.0)
        } else {
            tokens.radii.md
        };

        let header = div()
            .h(px(38.0))
            .w_full()
            .flex_none()
            .px(px(12.0))
            .border_b_1()
            .border_color(seam)
            .bg(self.canvas_bg(tokens, has_background))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(status_pill(
                        tokens,
                        i18n.t("sqlite.dashboard.cards_count")
                            .replace("{{count}}", &dash.cards.len().to_string()),
                        StatusPillOptions::new(StatusTone::Neutral).compact(),
                    ))
                    .when_some(dash.cross_filter.clone(), |row, (col, val)| {
                        row.child(
                            div()
                                .id(("sqlite-dash-clear-filter", inner_id))
                                .h(px(24.0))
                                .px(px(8.0))
                                .rounded(px(tokens.radii.sm))
                                .border_1()
                                .border_color(surface::color_with_alpha(theme.accent, 0x66))
                                .bg(surface::color_with_alpha(theme.accent, 0x1a))
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .gap(px(5.0))
                                .text_size(px(tokens.metrics.ui_text_2xs))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(theme.accent))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |_, _, _, cx| {
                                        clear_entity.update(cx, |s, cx| {
                                            s.clear_dashboard_cross_filter(tab_id, cx);
                                        });
                                        cx.stop_propagation();
                                    }),
                                )
                                .child(
                                    i18n.t("sqlite.dashboard.cross_filter")
                                        .replace("{{column}}", &col)
                                        .replace("{{value}}", &short_label(&val, 18)),
                                )
                                .child(
                                    svg()
                                        .path(LucideIcon::X.path())
                                        .size(px(11.0))
                                        .text_color(rgb(theme.accent)),
                                ),
                        )
                    }),
            )
            .child(
                button(
                    tokens,
                    i18n.t("sqlite.dashboard.refresh_all"),
                    ButtonTone::Secondary,
                )
                .h(px(24.0))
                .px(px(8.0))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |_, _, _, cx| {
                        refresh_entity.update(cx, |s, cx| s.refresh_dashboard_tab(tab_id, cx));
                        cx.stop_propagation();
                    }),
                ),
            );

        let body: AnyElement = if dash.cards.is_empty() {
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
                        .path(LucideIcon::Layers.path())
                        .size(px(24.0))
                        .text_color(rgb(theme.text_muted)),
                )
                .child(
                    div()
                        .text_size(px(tokens.metrics.ui_text_sm))
                        .child(i18n.t("sqlite.dashboard.empty")),
                )
                .into_any_element()
        } else {
            let mut grid = div()
                .id(("sqlite-dash-scroll", inner_id))
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_y_scrollbar()
                .p(px(14.0))
                .flex()
                .flex_col()
                .gap(px(12.0));

            for row_chunk in dash.cards.chunks(2) {
                let mut row_div = div().w_full().flex().items_stretch().gap(px(12.0));
                for runtime in row_chunk {
                    let card_id = runtime.card.id.clone();
                    let svg_id = card_id.clone();
                    let png_id = card_id.clone();
                    let del_id = card_id.clone();
                    let svg_entity = entity.clone();
                    let png_entity = entity.clone();
                    let del_entity = entity.clone();
                    let filter_entity = entity.clone();
                    let dim_col = runtime.card.config.dimension_col.clone();
                    let active_filter = dash
                        .cross_filter
                        .as_ref()
                        .filter(|(c, _)| c == &dim_col)
                        .map(|(_, v)| v.as_str());

                    let card_body: AnyElement = if runtime.loading {
                        div()
                            .flex_1()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(tokens.metrics.ui_text_xs))
                            .text_color(rgb(theme.text_muted))
                            .child(i18n.t("plugin.status.loading"))
                            .into_any_element()
                    } else if let Some(err) = &runtime.error {
                        div()
                            .flex_1()
                            .flex()
                            .items_center()
                            .justify_center()
                            .p(px(12.0))
                            .text_size(px(tokens.metrics.ui_text_xs))
                            .text_color(rgb(theme.error))
                            .child(err.clone())
                            .into_any_element()
                    } else if let Some(data) = &runtime.data {
                        let on_select: Rc<dyn Fn(String, &mut App)> = Rc::new(move |value, cx| {
                            filter_entity.update(cx, |s, cx| {
                                s.toggle_dashboard_cross_filter(tab_id, dim_col.clone(), value, cx);
                            });
                        });
                        render_chart_plot(
                            format!("dash-{card_id}"),
                            data,
                            &runtime.card.config,
                            active_filter,
                            tokens,
                            mono_font,
                            true,
                            on_select,
                        )
                    } else {
                        div()
                            .flex_1()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(tokens.metrics.ui_text_xs))
                            .text_color(rgb(theme.text_muted))
                            .child(i18n.t("sqlite.chart.empty"))
                            .into_any_element()
                    };

                    row_div = row_div.child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h(px(320.0))
                            .rounded(px(card_radius))
                            .border_1()
                            .border_color(border)
                            .bg(card_bg)
                            .overflow_hidden()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .h(px(36.0))
                                    .px(px(12.0))
                                    .border_b_1()
                                    .border_color(seam)
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .min_w_0()
                                            .flex_1()
                                            .flex()
                                            .items_center()
                                            .gap(px(6.0))
                                            .child(
                                                div()
                                                    .min_w_0()
                                                    .truncate()
                                                    .text_size(px(tokens.metrics.ui_text_xs))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(rgb(theme.text_heading))
                                                    .child(runtime.card.title.clone()),
                                            )
                                            .child(
                                                div()
                                                    .flex_none()
                                                    .px(px(5.0))
                                                    .py(px(1.0))
                                                    .rounded(px(tokens.radii.xs))
                                                    .bg(surface::control_soft_fill_color(tokens))
                                                    .font_family(mono_font.clone())
                                                    .text_size(px(9.5))
                                                    .text_color(rgb(theme.text_muted))
                                                    .child(chart_type_short_label(
                                                        runtime.card.config.chart_type,
                                                    )),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex_none()
                                            .flex()
                                            .items_center()
                                            .gap(px(3.0))
                                            .when(runtime.data.is_some(), |actions| {
                                                actions
                                                    .child(
                                                        div()
                                                            .id(SharedString::from(format!(
                                                                "dash-svg-{svg_id}"
                                                            )))
                                                            .h(px(20.0))
                                                            .px(px(5.0))
                                                            .rounded(px(tokens.radii.xs))
                                                            .cursor_pointer()
                                                            .hover(move |s| s.bg(hover_bg))
                                                            .flex()
                                                            .items_center()
                                                            .font_family(mono_font.clone())
                                                            .text_size(px(9.5))
                                                            .text_color(rgb(theme.text_muted))
                                                            .on_mouse_down(
                                                                MouseButton::Left,
                                                                cx.listener(move |_, _, _, cx| {
                                                                    svg_entity.update(cx, |s, cx| {
                                                                        s.export_dashboard_card_svg(
                                                                            tab_id, &svg_id, cx,
                                                                        );
                                                                    });
                                                                    cx.stop_propagation();
                                                                }),
                                                            )
                                                            .child("SVG"),
                                                    )
                                                    .child(
                                                        div()
                                                            .id(SharedString::from(format!(
                                                                "dash-png-{png_id}"
                                                            )))
                                                            .h(px(20.0))
                                                            .px(px(5.0))
                                                            .rounded(px(tokens.radii.xs))
                                                            .cursor_pointer()
                                                            .hover(move |s| s.bg(hover_bg))
                                                            .flex()
                                                            .items_center()
                                                            .font_family(mono_font.clone())
                                                            .text_size(px(9.5))
                                                            .text_color(rgb(theme.text_muted))
                                                            .on_mouse_down(
                                                                MouseButton::Left,
                                                                cx.listener(move |_, _, _, cx| {
                                                                    png_entity.update(cx, |s, cx| {
                                                                        s.export_dashboard_card_png(
                                                                            tab_id, &png_id, cx,
                                                                        );
                                                                    });
                                                                    cx.stop_propagation();
                                                                }),
                                                            )
                                                            .child("PNG"),
                                                    )
                                            })
                                            .child(
                                                div()
                                                    .id(SharedString::from(format!(
                                                        "dash-del-{del_id}"
                                                    )))
                                                    .size(px(20.0))
                                                    .rounded(px(tokens.radii.xs))
                                                    .cursor_pointer()
                                                    .hover(move |s| s.bg(hover_bg))
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(move |_, _, _, cx| {
                                                            del_entity.update(cx, |s, cx| {
                                                                s.delete_dashboard_card(
                                                                    tab_id, &del_id, cx,
                                                                );
                                                            });
                                                            cx.stop_propagation();
                                                        }),
                                                    )
                                                    .child(
                                                        svg()
                                                            .path(LucideIcon::Trash2.path())
                                                            .size(px(11.5))
                                                            .text_color(rgb(theme.text_muted)),
                                                    ),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_h_0()
                                    .w_full()
                                    .p(px(10.0))
                                    .flex()
                                    .flex_col()
                                    .child(card_body),
                            )
                            .child(
                                div()
                                    .h(px(26.0))
                                    .px(px(12.0))
                                    .border_t_1()
                                    .border_color(surface::hairline_divider_color(tokens, false))
                                    .flex()
                                    .items_center()
                                    .child(
                                        div()
                                            .min_w_0()
                                            .flex_1()
                                            .truncate()
                                            .font_family(mono_font.clone())
                                            .text_size(px(9.5))
                                            .text_color(rgb(theme.text_muted))
                                            .child(
                                                runtime
                                                    .card
                                                    .sql
                                                    .split_whitespace()
                                                    .collect::<Vec<_>>()
                                                    .join(" "),
                                            ),
                                    ),
                            ),
                    );
                }
                if row_chunk.len() == 1 {
                    row_div = row_div.child(div().flex_1().min_w_0());
                }
                grid = grid.child(row_div);
            }

            grid.into_any_element()
        };

        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .flex_col()
            .bg(self.canvas_bg(tokens, has_background))
            .child(header)
            .child(body)
            .into_any_element()
    }
}
