//! Telemetry charts, capacity bars, and per-core grids for the Host Monitor panel.

use super::*;
use gpui::{PathBuilder, point};
use oxideterm_connection_monitor::{MonitorCpuCoreCell, format_rate};

pub(crate) fn usage_value_color(level: MonitorValueLevel, ui: &AppUiColors) -> Rgba {
    rgb(match level {
        MonitorValueLevel::Muted => ui.text_muted,
        MonitorValueLevel::Normal => ui.text,
        MonitorValueLevel::Warning => ui.warning,
        MonitorValueLevel::Critical => ui.error,
    })
}

pub(crate) fn hero_value_color(level: MonitorValueLevel, ui: &AppUiColors) -> Rgba {
    rgb(match level {
        MonitorValueLevel::Muted => ui.text_muted,
        MonitorValueLevel::Normal => ui.text_heading,
        MonitorValueLevel::Warning => ui.warning,
        MonitorValueLevel::Critical => ui.error,
    })
}

fn usage_bar_fill_color(level: MonitorValueLevel, ui: &AppUiColors) -> Rgba {
    match level {
        MonitorValueLevel::Muted => rgba(0),
        MonitorValueLevel::Normal => rgba((ui.accent << 8) | 0xe6),
        MonitorValueLevel::Warning => rgb(ui.warning),
        MonitorValueLevel::Critical => rgb(ui.error),
    }
}

pub(crate) fn monitor_bar_track_color(tokens: &ThemeTokens) -> Rgba {
    let ui = tokens.ui;
    if tokens.is_modern_shell() {
        rgba((ui.text_muted << 8) | if ui.is_light() { 0x24 } else { 0x2e })
    } else {
        rgba((ui.text_muted << 8) | 0x34)
    }
}

pub(crate) fn render_usage_bar(
    percent: Option<f64>,
    level: MonitorValueLevel,
    tokens: &ThemeTokens,
    height: f32,
) -> Div {
    let fraction = (percent.unwrap_or_default() as f32 / 100.0).clamp(0.0, 1.0);
    div()
        .w_full()
        .h(px(height))
        .rounded_full()
        .overflow_hidden()
        .bg(monitor_bar_track_color(tokens))
        .child(
            div()
                .h_full()
                .rounded_full()
                .bg(usage_bar_fill_color(level, &tokens.ui))
                .w(relative(fraction)),
        )
}

/// Two-segment capacity bar distinguishing active RAM from reclaimable
/// buffers/page cache while keeping both segments inside one rounded track.
pub(crate) fn render_stacked_memory_bar(
    used_percent: Option<f64>,
    cached_percent: Option<f64>,
    level: MonitorValueLevel,
    tokens: &ThemeTokens,
    height: f32,
) -> Div {
    let used_frac = (used_percent.unwrap_or_default() as f32 / 100.0).clamp(0.0, 1.0);
    let cached_frac =
        (cached_percent.unwrap_or_default() as f32 / 100.0).clamp(0.0, (1.0 - used_frac).max(0.0));
    let ui = tokens.ui;
    div()
        .w_full()
        .h(px(height))
        .rounded_full()
        .overflow_hidden()
        .bg(monitor_bar_track_color(tokens))
        .flex()
        .flex_row()
        .child(
            div()
                .h_full()
                .bg(usage_bar_fill_color(level, &ui))
                .w(relative(used_frac)),
        )
        .when(cached_frac > 0.005, |track| {
            track.child(
                div()
                    .h_full()
                    .bg(rgba(
                        (ui.info << 8) | if ui.is_light() { 0x66 } else { 0x70 },
                    ))
                    .w(relative(cached_frac)),
            )
        })
}

pub(crate) fn render_cpu_core_cell(
    core: &MonitorCpuCoreCell,
    tokens: &ThemeTokens,
    mono_font_family: &SharedString,
) -> Div {
    let ui = tokens.ui;
    div()
        .flex_1()
        .min_w_0()
        .h(px(20.0))
        .flex()
        .items_center()
        .gap(px(5.0))
        .font_family(mono_font_family.clone())
        .font_features(oxideterm_gpui_ui::tabular_nums_features())
        .text_size(px(tokens.metrics.ui_text_2xs))
        .child(
            div()
                .w(px(22.0))
                .flex_none()
                .truncate()
                .text_color(rgb(ui.text_muted))
                .child(format!("C{}", core.index)),
        )
        .child(div().flex_1().min_w(px(14.0)).child(render_usage_bar(
            core.percent,
            core.level,
            tokens,
            3.5,
        )))
        .child(
            div()
                .w(px(28.0))
                .flex_none()
                .text_align(gpui::TextAlign::Right)
                .text_color(usage_value_color(core.level, &ui))
                .child(
                    core.percent
                        .map_or_else(|| "—".into(), |value| format!("{value:.0}%")),
                ),
        )
}

// Timestamp-based coordinates preserve uneven sampling intervals. Missing samples
// remain gaps instead of inventing zero usage or connecting across unavailable data.
fn trend_points(samples: &[(u64, Option<f64>)], maximum: f64) -> Vec<Option<(f32, f32)>> {
    let start = samples.first().map(|sample| sample.0).unwrap_or(0);
    let end = samples.last().map(|sample| sample.0).unwrap_or(start);
    let duration = end.saturating_sub(start).max(1) as f64;
    samples
        .iter()
        .map(|&(timestamp, value)| {
            value
                .filter(|value| value.is_finite() && *value >= 0.0)
                .map(|value| {
                    (
                        (timestamp.saturating_sub(start) as f64 / duration).clamp(0.0, 1.0) as f32,
                        (value / maximum.max(1.0)).clamp(0.0, 1.0) as f32,
                    )
                })
        })
        .collect()
}

type TrendSeries = Vec<(Vec<Option<(f32, f32)>>, u32, u32, u32)>;

fn paint_sparkline_canvas(
    series: TrendSeries,
    idle_baseline: bool,
    ui: AppUiColors,
    stroke_width: f32,
    show_midline: bool,
) -> AnyElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let width = f32::from(bounds.size.width);
            let pad_y = 2.0_f32;
            let usable_height = (f32::from(bounds.size.height) - pad_y * 2.0).max(1.0);
            let position = |x: f32, y: f32| {
                point(
                    bounds.origin.x + px(x * width),
                    bounds.origin.y + px(pad_y + (1.0 - y) * usable_height),
                )
            };
            if show_midline {
                let mut midline = PathBuilder::stroke(px(1.0));
                midline.move_to(position(0.0, 0.5));
                midline.line_to(position(1.0, 0.5));
                if let Ok(path) = midline.build() {
                    window.paint_path(path, rgba((ui.border << 8) | 0x38));
                }
            }
            if idle_baseline {
                let mut baseline = PathBuilder::stroke(px(1.0));
                baseline.move_to(position(0.0, 0.0));
                baseline.line_to(position(1.0, 0.0));
                if let Ok(path) = baseline.build() {
                    window.paint_path(path, rgba((ui.text_muted << 8) | 0x45));
                }
            }
            for (points, color_hex, stroke_alpha, fill_alpha) in &series {
                let stroke_color = rgba((*color_hex << 8) | *stroke_alpha);
                let fill_color = rgba((*color_hex << 8) | *fill_alpha);
                let mut line = PathBuilder::stroke(px(stroke_width));
                let mut segments: Vec<Vec<(f32, f32)>> = Vec::new();
                for maybe_point in points {
                    if let Some((x, y)) = *maybe_point {
                        if let Some(current) = segments.last_mut() {
                            current.push((x, y));
                        } else {
                            segments.push(vec![(x, y)]);
                        }
                    } else if segments.last().is_some_and(|seg| !seg.is_empty()) {
                        segments.push(Vec::new());
                    }
                }
                for segment in segments {
                    if segment.is_empty() {
                        continue;
                    }
                    if segment.len() >= 2 {
                        let mut area = PathBuilder::fill();
                        let first = segment[0];
                        let last = segment[segment.len() - 1];
                        area.move_to(position(first.0, 0.0));
                        for &(x, y) in &segment {
                            area.line_to(position(x, y));
                        }
                        area.line_to(position(last.0, 0.0));
                        area.close();
                        if let Ok(path) = area.build() {
                            window.paint_path(path, fill_color);
                        }
                    }
                    for (idx, &(x, y)) in segment.iter().enumerate() {
                        let pt = position(x, y);
                        if idx == 0 {
                            line.move_to(pt);
                        } else {
                            line.line_to(pt);
                        }
                    }
                }
                if let Ok(path) = line.build() {
                    window.paint_path(path, stroke_color);
                }
            }
        },
    )
    .size_full()
    .into_any_element()
}

/// Embedded live CPU area chart inside the Hero CPU tile.
pub(crate) fn render_cpu_hero_sparkline(
    history: &[ResourceTrendSample],
    cpu_level: MonitorValueLevel,
    tokens: &ThemeTokens,
    height: f32,
) -> Div {
    let ui = tokens.ui;
    let samples: Vec<_> = history
        .iter()
        .map(|sample| (sample.timestamp_ms, sample.cpu_percent))
        .collect();
    let color_hex = match cpu_level {
        MonitorValueLevel::Critical => ui.error,
        MonitorValueLevel::Warning => ui.warning,
        _ => ui.accent,
    };
    let series = vec![(trend_points(&samples, 100.0), color_hex, 0xe0, 0x26)];
    let radius = if tokens.is_modern_shell() {
        oxideterm_theme::UiRadii::modern_concentric(tokens.radii.lg, 6.0)
    } else {
        tokens.radii.sm
    };
    div()
        .w_full()
        .h(px(height))
        .rounded(px(radius))
        .overflow_hidden()
        .bg(rgba(
            (ui.bg_sunken << 8) | if ui.is_light() { 0x45 } else { 0x55 },
        ))
        .child(paint_sparkline_canvas(series, false, ui, 1.5, true))
}

/// Dual-series live network area chart with an inline peak scale watermark.
pub(crate) fn render_network_area_chart(
    history: &[ResourceTrendSample],
    tokens: &ThemeTokens,
    mono_font_family: &SharedString,
) -> Div {
    let ui = tokens.ui;
    let peak_rate = history
        .iter()
        .flat_map(|sample| [sample.rx_bytes_per_sec, sample.tx_bytes_per_sec])
        .flatten()
        .max()
        .unwrap_or_default();
    let idle_network = peak_rate == 0;
    let mut series: TrendSeries = Vec::new();
    if !idle_network {
        for (receive, color_hex, stroke_alpha, fill_alpha) in
            [(true, ui.accent, 0xe0, 0x26), (false, ui.info, 0xc4, 0x1a)]
        {
            let samples: Vec<_> = history
                .iter()
                .map(|sample| {
                    let rate = if receive {
                        sample.rx_bytes_per_sec
                    } else {
                        sample.tx_bytes_per_sec
                    };
                    (sample.timestamp_ms, rate.map(|rate| rate as f64))
                })
                .collect();
            series.push((
                trend_points(&samples, peak_rate as f64),
                color_hex,
                stroke_alpha,
                fill_alpha,
            ));
        }
    }
    let radius = if tokens.is_modern_shell() {
        oxideterm_theme::UiRadii::modern_concentric(tokens.radii.lg, 6.0)
    } else {
        tokens.radii.sm
    };
    div()
        .relative()
        .w_full()
        .h(px(48.0))
        .rounded(px(radius))
        .overflow_hidden()
        .bg(rgba(
            (ui.bg_sunken << 8) | if ui.is_light() { 0x45 } else { 0x55 },
        ))
        .border_1()
        .border_color(crate::helpers::host_tools_divider(tokens))
        .child(paint_sparkline_canvas(series, idle_network, ui, 1.5, true))
        .when(!idle_network, |chart| {
            chart.child(
                div()
                    .absolute()
                    .top(px(3.0))
                    .right(px(6.0))
                    .px(px(4.0))
                    .py(px(1.0))
                    .rounded(px(tokens.radii.xs.min(4.0)))
                    .bg(rgba((ui.bg << 8) | if ui.is_light() { 0xcc } else { 0xa6 }))
                    .font_family(mono_font_family.clone())
                    .font_features(oxideterm_gpui_ui::tabular_nums_features())
                    .text_size(px(9.5))
                    .text_color(rgb(ui.text_muted))
                    .child(format_rate(peak_rate)),
            )
        })
}
