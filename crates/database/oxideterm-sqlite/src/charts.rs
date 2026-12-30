// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use crate::{SqliteResultSet, SqliteValue, xml};
use anyhow::{Context, Result, ensure};
use image::{Rgba, RgbaImage};
use serde::{Deserialize, Serialize};
use std::{
    borrow::Cow,
    collections::HashMap,
    f64::consts::{FRAC_PI_2, TAU},
    fmt::Write,
    path::Path,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ChartType {
    Bar,
    HorizontalBar,
    Line,
    Area,
    Pie,
    Donut,
    Scatter,
    Funnel,
}

impl ChartType {
    pub const ALL: &'static [Self] = &[
        Self::Bar,
        Self::HorizontalBar,
        Self::Line,
        Self::Area,
        Self::Pie,
        Self::Donut,
        Self::Scatter,
        Self::Funnel,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Bar => "Bar",
            Self::HorizontalBar => "Horizontal Bar",
            Self::Line => "Line",
            Self::Area => "Area",
            Self::Pie => "Pie",
            Self::Donut => "Donut",
            Self::Scatter => "Scatter",
            Self::Funnel => "Funnel",
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ChartAggregation {
    Sum,
    Avg,
    Count,
    Min,
    Max,
}
impl ChartAggregation {
    pub const ALL: &'static [Self] = &[Self::Sum, Self::Avg, Self::Count, Self::Min, Self::Max];
    pub fn label(self) -> &'static str {
        match self {
            Self::Sum => "Sum",
            Self::Avg => "Avg",
            Self::Count => "Count",
            Self::Min => "Min",
            Self::Max => "Max",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChartConfig {
    pub chart_type: ChartType,
    pub dimension_col: String,
    pub measure_col: String,
    pub aggregation: ChartAggregation,
    pub title: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ChartPoint {
    pub label: String,
    pub x_numeric: Option<f64>,
    pub value: f64,
    pub count: usize,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChartSeriesData {
    pub points: Vec<ChartPoint>,
    pub min_value: f64,
    pub max_value: f64,
    pub total: f64,
}

fn chart_label(value: &SqliteValue) -> Cow<'_, str> {
    match value {
        SqliteValue::Text(s) => Cow::Borrowed(s),
        SqliteValue::Null => Cow::Borrowed("NULL"),
        other => Cow::Owned(other.display_raw()),
    }
}

fn number(value: &SqliteValue) -> Option<f64> {
    let n = match value {
        SqliteValue::Integer(i) => *i as f64,
        SqliteValue::Real(f) => *f,
        SqliteValue::Text(s) => s.trim().parse().ok()?,
        _ => return None,
    };
    n.is_finite().then_some(n)
}

pub fn infer_default_chart_config(result: &SqliteResultSet) -> Option<ChartConfig> {
    infer_chart_config_until(result, || false)
}

pub fn infer_chart_config_until(
    result: &SqliteResultSet,
    cancelled: impl Fn() -> bool,
) -> Option<ChartConfig> {
    let mut text = None;
    let mut integer = None;
    let mut numeric = Vec::new();
    for i in 0..result.columns.len() {
        if cancelled() {
            return None;
        }
        let value = result
            .rows
            .iter()
            .filter_map(|row| row.get(i))
            .find(|v| !matches!(v, SqliteValue::Null));
        let ty = result
            .column_types
            .get(i)
            .and_then(Option::as_deref)
            .unwrap_or_default()
            .to_ascii_uppercase();
        if matches!(value, Some(SqliteValue::Text(_)))
            || ["TEXT", "CHAR", "DATE", "TIME", "CLOB"]
                .iter()
                .any(|s| ty.contains(s))
        {
            text.get_or_insert(i);
        } else if matches!(value, Some(SqliteValue::Integer(_))) || ty.contains("INT") {
            integer.get_or_insert(i);
            numeric.push(i);
        } else if matches!(value, Some(SqliteValue::Real(_)))
            || ["FLOAT", "DOUBLE", "REAL", "NUM", "DEC"]
                .iter()
                .any(|s| ty.contains(s))
        {
            numeric.push(i);
        }
    }
    let dimension = text.or(integer).or_else(|| numeric.first().copied())?;
    let measure = numeric.into_iter().find(|&i| i != dimension);
    let dimension_col = result.columns[dimension].clone();
    let measure_col = measure.map_or_else(String::new, |i| result.columns[i].clone());
    let aggregation = if measure.is_some() {
        ChartAggregation::Sum
    } else {
        ChartAggregation::Count
    };
    let title = if measure.is_some() {
        format!("{measure_col} / {dimension_col}")
    } else {
        format!("COUNT(*) / {dimension_col}")
    };
    Some(ChartConfig {
        chart_type: ChartType::Bar,
        dimension_col,
        measure_col,
        aggregation,
        title,
    })
}

pub fn compute_chart_data(
    result: &SqliteResultSet,
    config: &ChartConfig,
    filter_dimension: Option<(&str, &str)>,
) -> Result<ChartSeriesData> {
    compute_chart_data_until(result, config, filter_dimension, || false)
}

pub fn compute_chart_data_until(
    result: &SqliteResultSet,
    config: &ChartConfig,
    filter_dimension: Option<(&str, &str)>,
    cancelled: impl Fn() -> bool,
) -> Result<ChartSeriesData> {
    use ChartAggregation::*;
    let index = |s: &str| {
        result
            .columns
            .iter()
            .position(|c| c == s)
            .context("sqlite.work.conflict")
    };
    let dimension = index(&config.dimension_col)?;
    let measure = (config.aggregation != Count)
        .then(|| index(&config.measure_col))
        .transpose()?;
    let filter = filter_dimension
        .map(|(name, v)| index(name).map(|i| (i, v)))
        .transpose()?;
    let mut points: Vec<ChartPoint> = Vec::new();
    let mut groups = HashMap::new();
    for row in &result.rows {
        ensure!(!cancelled(), "sqlite.work.stopped");
        let filtered_label = if let Some((i, value)) = filter {
            let label = chart_label(row.get(i).context("sqlite.work.conflict")?);
            if label != value {
                continue;
            }
            (i == dimension).then_some(label)
        } else {
            None
        };
        let key = row.get(dimension).context("sqlite.work.conflict")?;
        ensure!(
            !matches!(key, SqliteValue::Deferred { .. }),
            "sqlite.work.limit"
        );
        let v = if let Some(i) = measure {
            let Some(n) = number(row.get(i).context("sqlite.work.conflict")?) else {
                continue;
            };
            n
        } else {
            1.
        };
        let label = filtered_label.unwrap_or_else(|| chart_label(key));
        let i = *groups.entry(label).or_insert_with_key(|label| {
            points.push(ChartPoint {
                label: label.to_string(),
                x_numeric: if measure == Some(dimension) {
                    Some(v)
                } else {
                    number(key)
                },
                value: v,
                count: 0,
            });
            points.len() - 1
        });
        let point = &mut points[i];
        point.count += 1;
        if point.count > 1 {
            point.value = match config.aggregation {
                Sum | Count => point.value + v,
                Avg => point.value + (v - point.value) / point.count as f64,
                Min => point.value.min(v),
                Max => point.value.max(v),
            };
        }
        ensure!(point.value.is_finite(), "sqlite.work.limit");
    }
    if points.len() > 40 || config.chart_type == ChartType::Funnel {
        points.sort_by(|a, b| b.value.total_cmp(&a.value));
        points.truncate(40);
    }
    let mut min_value = points.first().map_or(0., |p| p.value);
    let mut max_value = min_value;
    let mut total = 0.;
    for p in &points {
        min_value = min_value.min(p.value);
        max_value = max_value.max(p.value);
        total += p.value;
    }
    ensure!(total.is_finite(), "sqlite.work.limit");
    Ok(ChartSeriesData {
        points,
        min_value,
        max_value,
        total,
    })
}

type XY = (f64, f64);
type Color = u32;
const INK: Color = 0x192f49;
const MUTED: Color = 0x52667b;
const GRID: Color = 0xe1e8ef;
const WHITE: Color = 0xffffff;
const PALETTE: [Color; 8] = [
    0x3267cf, 0x119488, 0xe68b30, 0x8555bf, 0xd94964, 0x358bab, 0x6d993e, 0xb55b32,
];

enum Shape {
    Rect(XY, XY),
    Line(XY, XY, f64),
    Circle(XY, f64),
    Polygon(Vec<XY>),
    Sector {
        center: XY,
        r: f64,
        inner: f64,
        start: f64,
        end: f64,
    },
    Text(XY, String, f64, bool),
}

type Scene = Vec<(Shape, Color)>;

fn short(s: &str, limit: usize) -> String {
    if s.chars().count() <= limit {
        return s.to_owned();
    }
    let mut label: String = s.chars().take(limit.saturating_sub(1)).collect();
    label.push('…');
    label
}

fn compact(n: f64) -> String {
    if n.abs() >= 1e6 || (n != 0. && n.abs() < 0.01) {
        format!("{n:.1e}")
    } else {
        format!("{n:.2}")
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_owned()
    }
}

fn polar((x, y): XY, r: f64, a: f64) -> XY {
    (x + r * a.cos(), y + r * a.sin())
}

fn layout(data: &ChartSeriesData, config: &ChartConfig, width: u32, height: u32) -> Scene {
    use ChartType::{Area, Bar, Donut, Funnel, HorizontalBar, Pie, Scatter};
    use Shape::*;
    let (w, h) = (width as f64, height as f64);
    let mut scene = vec![(Rect((0., 0.), (w, h)), WHITE)];
    let size = (w / 28.).min(h / 14.).clamp(6., 12.);
    let top = if config.title.is_empty() {
        size
    } else {
        scene.push((
            Text(
                (size, 2. * size),
                short(&config.title, (w / size) as usize),
                size * 1.35,
                false,
            ),
            INK,
        ));
        size * 3.3
    };
    let points = &data.points;
    if points.is_empty() || h <= top + size || w < 4. * size {
        return scene;
    }
    let n = points.len() as f64;
    let bottom = h - 2. * size;
    let right = w - size;
    let left = (size * 5.).min(w * 0.25);
    let lo = data.min_value.min(0.);
    let mut hi = data.max_value.max(0.);
    if hi == lo {
        hi = 1.
    }
    let y = |v: f64| top + (hi - v) / (hi - lo) * (bottom - top);
    let color = |i: usize| PALETTE[i % PALETTE.len()];
    match config.chart_type {
        Pie | Donut => {
            let sum: f64 = points.iter().map(|p| p.value.max(0.)).sum();
            if sum <= 0. {
                return scene;
            }
            let legend = w > h * 1.1;
            let cx = if legend { w * 0.30 } else { w * 0.5 };
            let center = (cx, (top + h) / 2.);
            let r = (cx - size).min((h - top) * 0.46);
            let inner = if config.chart_type == Donut {
                r * 0.57
            } else {
                0.
            };
            let mut angle = -FRAC_PI_2;
            for (i, p) in points.iter().enumerate() {
                if p.value <= 0. {
                    continue;
                }
                let end = angle + TAU * (p.value / sum);
                scene.push((
                    Sector {
                        center,
                        r,
                        inner,
                        start: angle,
                        end,
                    },
                    color(i),
                ));
                angle = end;
                let ly = top + size * (1.5 + i as f64 * 1.7);
                if legend && ly < bottom + size {
                    let x = w * 0.61;
                    scene.push((Circle((x, ly - size * 0.3), size * 0.36), color(i)));
                    let label = short(&p.label, ((w - x) / size * 1.3).max(1.) as usize - 1);
                    scene.push((
                        Text(
                            (x + size, ly),
                            short(
                                &format!("{}  {label}", compact(p.value)),
                                ((w - x - size * 1.5) / (size * 0.8)) as usize,
                            ),
                            size,
                            false,
                        ),
                        INK,
                    ));
                }
            }
            if inner > 0. {
                scene.push((Text(center, compact(sum), size.min(inner / 3.), true), INK));
            }
        }
        HorizontalBar | Funnel => {
            let funnel = config.chart_type == Funnel;
            let start = (w * 0.28).min(12. * size);
            let step = (h - top - size) / n;
            let x = |v: f64| start + (right - start) * (v - lo) / (hi - lo);
            let stride = (size * 1.4 / step).ceil().max(1.) as usize;
            if !funnel {
                scene.push((Line((x(0.), top), (x(0.), h - size), 1.), GRID))
            }
            for (i, p) in points.iter().enumerate() {
                let y = top + i as f64 * step;
                let h = step * 0.78;
                if funnel {
                    let mid = (start + right) / 2.;
                    let radius = |v: f64| (right - start) * 0.5 * (v.max(0.) / hi);
                    let a = radius(p.value);
                    let b = radius(points.get(i + 1).map_or(p.value * 0.8, |q| q.value));
                    scene.push((
                        Polygon(vec![
                            (mid - a, y),
                            (mid + a, y),
                            (mid + b, y + h),
                            (mid - b, y + h),
                        ]),
                        color(i),
                    ));
                } else {
                    scene.push((
                        Rect((x(0.).min(x(p.value)), y), ((x(p.value) - x(0.)).abs(), h)),
                        color(0),
                    ));
                }
                if i % stride == 0 {
                    let label = short(&p.label, ((start - size) / (0.8 * size)) as usize);
                    scene.push((
                        Text((size * 0.5, y + h * 0.5 + size * 0.3), label, size, false),
                        MUTED,
                    ));
                    if h > size && (x(p.value) - x(0.)).abs() > size * 6. {
                        let mid = if funnel {
                            (start + right) / 2.
                        } else {
                            (x(0.) + x(p.value)) / 2.
                        };
                        scene.push((
                            Text(
                                (mid, y + h * 0.5 + size * 0.3),
                                compact(p.value),
                                size,
                                true,
                            ),
                            WHITE,
                        ));
                    }
                }
            }
        }
        Bar | ChartType::Line | Area | Scatter => {
            for tick in 0..=4 {
                let v = lo + (hi - lo) * tick as f64 / 4.;
                let y = y(v);
                scene.push((Line((left, y), (right, y), 1.), GRID));
                scene.push((
                    Text(
                        (size * 0.35, y + size * 0.3),
                        compact(v),
                        size * 0.82,
                        false,
                    ),
                    MUTED,
                ));
            }
            scene.push((Line((left, y(0.)), (right, y(0.)), 1.), 0xa3b4c5));
            let step = (right - left) / n;
            let numeric =
                config.chart_type == Scatter && points.iter().all(|p| p.x_numeric.is_some());
            let (xmin, xmax) = points
                .iter()
                .filter_map(|p| p.x_numeric)
                .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), x| {
                    (a.min(x), b.max(x))
                });
            let mut coordinates = Vec::new();
            let stride = (5. * size / step).ceil().max(1.) as usize;
            for (i, p) in points.iter().enumerate() {
                let x = if numeric && xmax > xmin {
                    left + size * 0.5
                        + (right - left - size) * (p.x_numeric.unwrap() - xmin) / (xmax - xmin)
                } else {
                    left + step * (i as f64 + 0.5)
                };
                let yv = y(p.value);
                if config.chart_type == Bar {
                    scene.push((
                        Rect(
                            (x - step * 0.33, yv.min(y(0.))),
                            (step * 0.66, (yv - y(0.)).abs()),
                        ),
                        color(0),
                    ));
                }
                coordinates.push((x, yv));
                if !numeric && i % stride == 0 {
                    let max_len = ((step * stride as f64).min((right - x) * 2.) / (size * 0.75))
                        .max(1.) as usize;
                    scene.push((
                        Text(
                            (x, bottom + size * 1.4),
                            short(&p.label, max_len),
                            size * 0.9,
                            true,
                        ),
                        MUTED,
                    ));
                }
            }
            if numeric {
                for i in 0..=4 {
                    let t = i as f64 / 4.;
                    scene.push((
                        Text(
                            (
                                left + size * 0.5 + (right - left - size) * t,
                                bottom + size * 1.4,
                            ),
                            compact(xmin + (xmax - xmin) * t),
                            size * 0.85,
                            true,
                        ),
                        MUTED,
                    ));
                }
            }
            if config.chart_type == Area {
                let mut polygon = coordinates.clone();
                polygon.push((coordinates[coordinates.len() - 1].0, y(0.)));
                polygon.push((coordinates[0].0, y(0.)));
                scene.push((Polygon(polygon), 0xd4e5ff));
            }
            if matches!(config.chart_type, Area | ChartType::Line) {
                for segment in coordinates.windows(2) {
                    scene.push((Line(segment[0], segment[1], 2.5), color(0)));
                }
            }
            if config.chart_type != Bar {
                for p in coordinates {
                    let radius = if numeric { size * 0.42 } else { size * 0.32 };
                    scene.push((Circle(p, radius + 1.), WHITE));
                    scene.push((Circle(p, radius), color(0)));
                }
            }
        }
    }
    scene
}

pub fn export_chart_svg(
    data: &ChartSeriesData,
    config: &ChartConfig,
    width: u32,
    height: u32,
) -> String {
    use Shape::*;
    let mut out = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" viewBox="0 0 {width} {height}" font-family="system-ui,sans-serif"><title>{}</title>"#,
        xml(&config.title)
    );
    for (shape, color) in layout(data, config, width, height) {
        let fill = format!("#{color:06x}");
        match shape {
            Rect((x, y), (w, h)) => {
                let _ = writeln!(
                    out,
                    r#"<rect x="{x:.2}" y="{y:.2}" width="{w:.2}" height="{h:.2}" fill="{fill}"/>"#
                );
            }
            Circle((x, y), r) => {
                let _ = writeln!(
                    out,
                    r#"<circle cx="{x:.2}" cy="{y:.2}" r="{r:.2}" fill="{fill}"/>"#
                );
            }
            Line((x, y), (u, v), w) => {
                let _ = writeln!(
                    out,
                    r#"<line x1="{x:.2}" y1="{y:.2}" x2="{u:.2}" y2="{v:.2}" stroke="{fill}" stroke-width="{w}" stroke-linecap="round"/>"#
                );
            }
            Text((x, y), s, size, center) => {
                let _ = writeln!(
                    out,
                    r#"<text x="{x:.2}" y="{y:.2}" text-anchor="{}" font-size="{size:.2}" fill="{fill}">{}</text>"#,
                    if center { "middle" } else { "start" },
                    xml(&s)
                );
            }
            Polygon(points) => {
                out.push_str("<polygon points=\"");
                for (x, y) in points {
                    let _ = write!(out, "{x:.2},{y:.2} ");
                }
                let _ = writeln!(out, "\" fill=\"{fill}\"/>");
            }
            Sector {
                center,
                r,
                inner,
                start,
                end,
            } => {
                let (x, y) = polar(center, r, start);
                let _ = write!(out, "<path d=\"M{x:.3} {y:.3}");
                // Two arcs also cover the one-bucket (full circle) case.
                let mid = (start + end) * 0.5;
                for a in [mid, end] {
                    let (x, y) = polar(center, r, a);
                    let _ = write!(out, " A{r:.3} {r:.3} 0 0 1 {x:.3} {y:.3}");
                }
                let (x, y) = polar(center, inner, end);
                let _ = write!(out, " L{x:.3} {y:.3}");
                if inner > 0. {
                    for a in [mid, start] {
                        let (x, y) = polar(center, inner, a);
                        let _ = write!(out, " A{inner:.3} {inner:.3} 0 0 0 {x:.3} {y:.3}");
                    }
                }
                let _ = writeln!(out, " Z\" fill=\"{fill}\"/>");
            }
        }
    }
    out + "</svg>"
}

// Scan four subrows per output pixel and accumulate exact horizontal coverage.
// The even-odd fill rule handles both annuli and areas crossing zero.
fn fill(canvas: &mut RgbaImage, points: &[XY], color: Color) {
    if points.len() < 3 {
        return;
    }
    let (mut left, mut top, mut right, mut bottom) = (canvas.width(), canvas.height(), 0, 0);
    for &(x, y) in points {
        left = left.min((2. * x) as u32);
        top = top.min((2. * y) as u32);
        right = right.max((2. * x).ceil() as u32);
        bottom = bottom.max((2. * y).ceil() as u32);
    }
    right = right.min(canvas.width());
    bottom = bottom.min(canvas.height());
    if left >= right || top >= bottom {
        return;
    }
    let rgb = [(color >> 16) as u8, (color >> 8) as u8, color as u8];
    let mut coverage = vec![0_f64; (right - left) as usize];
    let mut crossings = Vec::new();
    for py in top..bottom {
        coverage.fill(0.);
        for sub in 0..4 {
            crossings.clear();
            let y = py as f64 * 0.5 + (sub as f64 + 0.5) / 8.;
            let mut prev = points[points.len() - 1];
            for &(x1, y1) in points {
                let (x0, y0) = prev;
                if (y0 > y) != (y1 > y) {
                    crossings.push(2. * (x0 + (y - y0) * (x1 - x0) / (y1 - y0)));
                }
                prev = (x1, y1);
            }
            crossings.sort_unstable_by(f64::total_cmp);
            for pair in crossings.chunks_exact(2) {
                let (a, b) = (pair[0], pair[1]);
                for x in (a as u32).max(left)..(b.ceil() as u32).min(right) {
                    let span = b.min(x as f64 + 1.) - a.max(x as f64);
                    coverage[(x - left) as usize] += span * 0.25;
                }
            }
        }
        for (i, &alpha) in coverage.iter().enumerate() {
            if alpha <= 0. {
                continue;
            }
            let pixel = canvas.get_pixel_mut(left + i as u32, py);
            for (channel, new) in pixel.0.iter_mut().zip(rgb) {
                *channel =
                    (f64::from(*channel) * (1. - alpha) + f64::from(new) * alpha).round() as u8;
            }
        }
    }
}

fn arc(center: XY, r: f64, start: f64, end: f64) -> impl DoubleEndedIterator<Item = XY> {
    let segments = ((end - start) * r.sqrt() * 2.).ceil().max(3.) as usize;
    (0..=segments).map(move |i| {
        polar(
            center,
            r,
            start + (end - start) * i as f64 / segments as f64,
        )
    })
}

fn rectangle(canvas: &mut RgbaImage, (x, y): XY, (w, h): XY, color: Color) {
    fill(
        canvas,
        &[(x, y), (x + w, y), (x + w, y + h), (x, y + h)],
        color,
    );
}

// Compact five-column lettering keeps raster export independent of host fonts.
fn glyph(c: char) -> [u8; 7] {
    match c.to_ascii_uppercase() {
        'A' => [14, 17, 17, 31, 17, 17, 17],
        'B' => [30, 17, 17, 30, 17, 17, 30],
        'C' => [15, 16, 16, 16, 16, 16, 15],
        'D' => [30, 17, 17, 17, 17, 17, 30],
        'E' => [31, 16, 16, 30, 16, 16, 31],
        'F' => [31, 16, 16, 30, 16, 16, 16],
        'G' => [15, 16, 16, 23, 17, 17, 15],
        'H' => [17, 17, 17, 31, 17, 17, 17],
        'I' => [14, 4, 4, 4, 4, 4, 14],
        'J' => [7, 2, 2, 2, 2, 18, 12],
        'K' => [17, 18, 20, 24, 20, 18, 17],
        'L' => [16, 16, 16, 16, 16, 16, 31],
        'M' => [17, 27, 21, 21, 17, 17, 17],
        'N' => [17, 25, 25, 21, 19, 19, 17],
        'O' => [14, 17, 17, 17, 17, 17, 14],
        'P' => [30, 17, 17, 30, 16, 16, 16],
        'Q' => [14, 17, 17, 17, 21, 18, 13],
        'R' => [30, 17, 17, 30, 20, 18, 17],
        'S' => [15, 16, 16, 14, 1, 1, 30],
        'T' => [31, 4, 4, 4, 4, 4, 4],
        'U' => [17, 17, 17, 17, 17, 17, 14],
        'V' => [17, 17, 17, 17, 17, 10, 4],
        'W' => [17, 17, 17, 21, 21, 21, 10],
        'X' => [17, 17, 10, 4, 10, 17, 17],
        'Y' => [17, 17, 10, 4, 4, 4, 4],
        'Z' => [31, 1, 2, 4, 8, 16, 31],
        '0' => [14, 17, 19, 21, 25, 17, 14],
        '1' => [4, 12, 4, 4, 4, 4, 14],
        '2' => [14, 17, 1, 2, 4, 8, 31],
        '3' => [30, 1, 1, 14, 1, 1, 30],
        '4' => [2, 6, 10, 18, 31, 2, 2],
        '5' => [31, 16, 16, 30, 1, 1, 30],
        '6' => [14, 16, 16, 30, 17, 17, 14],
        '7' => [31, 1, 2, 4, 8, 8, 8],
        '8' => [14, 17, 17, 14, 17, 17, 14],
        '9' => [14, 17, 17, 15, 1, 1, 14],
        ' ' => [0; 7],
        '.' => [0, 0, 0, 0, 0, 0, 4],
        '…' => [0, 0, 0, 0, 0, 0, 21],
        '-' => [0, 0, 0, 14, 0, 0, 0],
        '+' => [0, 4, 4, 31, 4, 4, 0],
        '/' => [1, 2, 2, 4, 8, 8, 16],
        ':' => [0, 4, 4, 0, 4, 4, 0],
        '%' => [25, 25, 2, 4, 8, 19, 19],
        '_' => [0, 0, 0, 0, 0, 0, 31],
        '(' => [2, 4, 8, 8, 8, 4, 2],
        ')' => [8, 4, 2, 2, 2, 4, 8],
        '*' => [0, 21, 14, 31, 14, 21, 0],
        '&' => [12, 18, 20, 8, 21, 18, 13],
        _ => [31, 17, 17, 17, 17, 17, 31],
    }
}

fn raster(canvas: &mut RgbaImage, shape: Shape, color: Color) {
    match shape {
        Shape::Rect(origin, size) => rectangle(canvas, origin, size, color),
        Shape::Polygon(points) => fill(canvas, &points, color),
        Shape::Circle(center, r) => {
            fill(canvas, &arc(center, r, 0., TAU).collect::<Vec<_>>(), color)
        }
        Shape::Sector {
            center,
            r,
            inner,
            start,
            end,
        } => {
            let mut points: Vec<_> = arc(center, r, start, end).collect();
            if inner > 0. {
                points.extend(arc(center, inner, start, end).rev());
            } else {
                points.push(center);
            }
            fill(canvas, &points, color);
        }
        Shape::Line(a, b, width) => {
            let theta = (b.1 - a.1).atan2(b.0 - a.0);
            let r = width / 2.;
            let points = arc(a, r, theta + FRAC_PI_2, theta + 3. * FRAC_PI_2)
                .chain(arc(b, r, theta - FRAC_PI_2, theta + FRAC_PI_2))
                .collect::<Vec<_>>();
            fill(canvas, &points, color);
        }
        Shape::Text((mut x, y), text, size, center) => {
            let unit = (size / 4.).round().max(1.) * 0.5;
            if center {
                x -= text.chars().count() as f64 * 3. * unit;
            }
            x = (2. * x).round() * 0.5;
            let y = (2. * y).round() * 0.5 - 7. * unit;
            for c in text.chars() {
                for (row, bits) in glyph(c).into_iter().enumerate() {
                    for col in 0..5 {
                        if bits & (16 >> col) != 0 {
                            rectangle(
                                canvas,
                                (x + unit * col as f64, y + unit * row as f64),
                                (unit, unit),
                                color,
                            );
                        }
                    }
                }
                x += unit * 6.;
            }
        }
    }
}

pub fn export_chart_png(
    data: &ChartSeriesData,
    config: &ChartConfig,
    width: u32,
    height: u32,
    path: &Path,
) -> Result<()> {
    ensure!(
        width > 0
            && height > 0
            && width <= 8192
            && height <= 8192
            && u64::from(width) * u64::from(height) <= 16_777_216,
        "sqlite.work.limit"
    );
    let mut canvas = RgbaImage::from_pixel(width * 2, height * 2, Rgba([255, 255, 255, 255]));
    for (shape, color) in layout(data, config, width, height).into_iter().skip(1) {
        raster(&mut canvas, shape, color);
    }
    oxideterm_atomic_file::durable_write_stream(path, |out| {
        image::DynamicImage::ImageRgba8(canvas)
            .write_to(out, image::ImageFormat::Png)
            .map_err(std::io::Error::other)
    })?;
    Ok(())
}
