use std::sync::Arc;

use gpui::{
    App, Bounds, Corners, DecorationRun, Hsla, PathBuilder, Pixels, Point, Rgba, SharedString,
    TextAlign, TextRun, Window, fill, point, px, rgb, rgba, size,
};
use oxideterm_terminal_emulator::{TerminalCursorShape, TerminalUnderlineStyle};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use super::cell_drawing::{
    CachedCell, CellDrawing, braille_dot_side, draw_grid_cell, is_braille, is_cell_drawing,
    is_horizontally_coalesceable,
};
use crate::element::{
    BatchedTextRun, CustomUnderline, GridFit, TerminalCommandMarkOverlay, TerminalCursor,
    TerminalHorizontalScrollbar, TerminalImageLayout, TerminalRect, TerminalRowRect,
    TerminalRowTextRun, TerminalScrollbar, TerminalTextRunCache,
};
use crate::metrics::*;
use crate::theme::*;
mod powerline;
use powerline::{paint_powerline_separators, powerline_background_path};

pub(crate) fn paint_terminal_rect(
    rect: &TerminalRect,
    origin: gpui::Point<Pixels>,
    metrics: &TerminalMetrics,
    window: &mut Window,
) {
    paint_terminal_rect_at(
        rect.row,
        rect.col,
        rect.cells,
        rect.color,
        rect.powerline_cutout,
        origin,
        metrics,
        window,
    );
}

pub(crate) fn paint_terminal_row_rect(
    row: usize,
    rect: &TerminalRowRect,
    transition_colors: Option<&TerminalTransitionColors>,
    live_terminal_background: Hsla,
    origin: gpui::Point<Pixels>,
    metrics: &TerminalMetrics,
    window: &mut Window,
) {
    let color = transition_colors.map_or(rect.color, |transition| {
        transition.resolve_row_color(rect.transition_key, rect.color, live_terminal_background)
    });
    paint_terminal_rect_at(
        row,
        rect.col,
        rect.cells,
        color,
        rect.powerline_cutout,
        origin,
        metrics,
        window,
    );
}

fn grid_span_bounds(
    origin: Point<Pixels>,
    metrics: &TerminalMetrics,
    row: usize,
    col: usize,
    cells: usize,
    window: &Window,
) -> Bounds<Pixels> {
    // Adding a span to a rounded float can shift the shared edge across a half pixel.
    let corner = |x: usize, y: usize| {
        let offset = point(
            metrics.cell_width * x as f32,
            metrics.line_height * y as f32,
        );
        window.pixel_snap_point(origin + offset)
    };
    Bounds::from_corners(corner(col, row), corner(col + cells, row + 1))
}

fn device_aligned_stroke(logical_px: f32, scale_factor: f32) -> Pixels {
    let scale = scale_factor.max(1.0);
    px((logical_px * scale).round().max(1.0) / scale)
}

fn paint_cell_outline(
    bounds: Bounds<Pixels>,
    stroke: Pixels,
    color: gpui::Hsla,
    window: &mut Window,
) {
    let width = bounds.size.width;
    let height = bounds.size.height;
    let stroke_x = stroke.min(width);
    let stroke_y = stroke.min(height);
    for edge in [
        Bounds::new(bounds.origin, size(width, stroke_y)),
        Bounds::new(
            point(
                bounds.left(),
                (bounds.bottom() - stroke_y).max(bounds.top()),
            ),
            size(width, stroke_y),
        ),
        Bounds::new(bounds.origin, size(stroke_x, height)),
        Bounds::new(
            point((bounds.right() - stroke_x).max(bounds.left()), bounds.top()),
            size(stroke_x, height),
        ),
    ] {
        window.paint_quad(fill(edge, color));
    }
}

fn paint_terminal_rect_at(
    row: usize,
    col: usize,
    cells: usize,
    color: Hsla,
    powerline_cutout: Option<char>,
    origin: gpui::Point<Pixels>,
    metrics: &TerminalMetrics,
    window: &mut Window,
) {
    let bounds = grid_span_bounds(origin, metrics, row, col, cells, window);
    if let Some(ch) = powerline_cutout {
        if let Some(path) = powerline_background_path(ch, bounds) {
            window.paint_path(path, color);
        }
    } else {
        window.paint_quad(fill(bounds, color));
    }
}

fn underline_top_offset(metrics: &TerminalMetrics, thickness: Pixels) -> Pixels {
    let max_top = (metrics.line_height - thickness).max(px(0.0));
    if metrics.primary_ascent + metrics.primary_descent <= px(0.0) {
        return max_top;
    }
    gpui::underline_y_offset(
        metrics.line_height,
        metrics.primary_ascent,
        metrics.primary_descent,
    )
    .clamp(px(0.0), max_top)
}

pub(crate) fn paint_terminal_underline(
    rect: &TerminalRect,
    origin: gpui::Point<Pixels>,
    metrics: &TerminalMetrics,
    window: &mut Window,
) {
    let thickness = device_aligned_stroke(
        (f32::from(metrics.font_size) / 14.0).clamp(1.0, 2.0),
        window.scale_factor(),
    );
    let mut bounds = grid_span_bounds(origin, metrics, rect.row, rect.col, rect.cells, window);
    bounds.origin.y = window.pixel_snap(
        origin.y + metrics.line_height * rect.row as f32 + underline_top_offset(metrics, thickness),
    );
    bounds.size.height = thickness;
    window.paint_quad(fill(bounds, rect.color));
}

pub(crate) fn paint_terminal_outline(
    rect: &TerminalRect,
    origin: gpui::Point<Pixels>,
    metrics: &TerminalMetrics,
    window: &mut Window,
) {
    let bounds = grid_span_bounds(origin, metrics, rect.row, rect.col, rect.cells, window);
    let stroke = device_aligned_stroke(1.0, window.scale_factor());
    paint_cell_outline(bounds, stroke, rect.color, window);
}

pub(crate) fn paint_command_mark_overlay(
    overlay: &TerminalCommandMarkOverlay,
    origin: gpui::Point<Pixels>,
    viewport_width: Pixels,
    metrics: &TerminalMetrics,
    theme: &TerminalUiTheme,
    decorations: bool,
    window: &mut Window,
) {
    if !decorations {
        return;
    }
    let Some(fill_color) = command_mark_fill(overlay, theme) else {
        return;
    };
    if viewport_width <= px(1.0) {
        return;
    }
    let y = overlay.start_row as f32 * metrics.line_height_f32();
    let height =
        (overlay.end_row.saturating_sub(overlay.start_row) + 1) as f32 * metrics.line_height_f32();
    let bounds = Bounds::new(
        origin + point(px(0.0), px(y)),
        size(viewport_width, px(height)),
    );
    let radius = if theme.tokens.is_modern_shell() {
        7.0
    } else {
        5.0
    };
    let top_r = if overlay.has_top { px(radius) } else { px(0.0) };
    let bottom_r = if overlay.has_bottom {
        px(radius)
    } else {
        px(0.0)
    };
    let corners = Corners {
        top_left: top_r,
        top_right: top_r,
        bottom_right: bottom_r,
        bottom_left: bottom_r,
    };

    if overlay.selected {
        let border_widths = gpui::Edges {
            top: if overlay.has_top { px(1.0) } else { px(0.0) },
            right: px(0.0),
            bottom: if overlay.has_bottom { px(1.0) } else { px(0.0) },
            left: px(0.0),
        };
        window.paint_quad(gpui::quad(
            bounds,
            corners,
            fill_color,
            border_widths,
            command_mark_border(overlay, theme),
            gpui::BorderStyle::Solid,
        ));
    } else {
        window.paint_quad(fill(bounds, fill_color).corner_radii(corners));
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CommandGutterHead {
    Square,
    Dot,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct CommandGutterGeometry {
    stroke: Pixels,
    spine_x: f32,
    elbow_right_x: f32,
    head: Option<(CommandGutterHead, f32)>,
    square_half: f32,
    fold_rotation: f32,
    node_radius: f32,
    rail_top: f32,
    rail_bottom: f32,
    finished: bool,
    bend_radius: f32,
}

fn snap_stroke_center(coord: f32, stroke_px: f32, scale: f32) -> f32 {
    let scale = scale.max(1.0);
    let device_stroke = (stroke_px * scale).round().max(1.0) as i32;
    // Odd device-pixel strokes align to pixel centers (`n + 0.5`); even strokes align to edges (`n`).
    if device_stroke % 2 == 1 {
        ((coord * scale - 0.5).round() + 0.5) / scale
    } else {
        (coord * scale).round() / scale
    }
}

fn command_gutter_colors(
    overlay: &TerminalCommandMarkOverlay,
    theme: &TerminalUiTheme,
) -> (Rgba, Rgba) {
    let failed = overlay.exit_code.is_some_and(|code| code != 0) && !overlay.stale;
    let emphasized = overlay.hovered || overlay.selected || overlay.collapsed;
    let base = if overlay.stale {
        theme.foreground
    } else if failed {
        theme.tokens.ui.error
    } else if emphasized || overlay.running {
        theme.tokens.ui.accent
    } else {
        theme.foreground
    };

    let rail_alpha = if overlay.stale {
        0x30
    } else if emphasized {
        0xe0
    } else if failed {
        0x8c
    } else if overlay.running {
        0x99
    } else {
        0x48
    };
    let head_alpha = if overlay.stale {
        0x42
    } else if emphasized {
        0xf2
    } else if failed {
        0xb8
    } else if overlay.foldable || overlay.running {
        0xa8
    } else {
        0x6c
    };

    (
        rgba((base << 8) | rail_alpha),
        rgba((base << 8) | head_alpha),
    )
}

fn command_gutter_geometry(
    overlay: &TerminalCommandMarkOverlay,
    origin: Point<Pixels>,
    line_height: f32,
    width: f32,
    scale: f32,
) -> CommandGutterGeometry {
    let origin_x = f32::from(origin.x);
    let origin_y = f32::from(origin.y);
    let stroke = device_aligned_stroke(1.2, scale);
    let stroke_f = f32::from(stroke);
    // Offset slightly left of gutter center so chevrons and end bends leave breathing room before cell 0 prompts.
    let spine_x = snap_stroke_center(origin_x - width * 0.56, stroke_f, scale);
    let elbow_right_x = origin_x + (-width * 0.14).min(-1.2).max(-width * 0.35);

    let square_half = (width * 0.24).clamp(1.8, 2.5).min(line_height * 0.20);
    let fold_rotation = overlay.fold_rotation.clamp(0.0, 1.0);
    let node_radius = (width * 0.16).clamp(1.3, 2.0);

    let head = overlay.has_top.then(|| {
        let center_y = origin_y + (overlay.start_row as f32 + 0.5) * line_height;
        let kind = if overlay.foldable || overlay.collapsed {
            CommandGutterHead::Square
        } else {
            CommandGutterHead::Dot
        };
        (kind, center_y)
    });

    let rail_top = match head {
        Some((CommandGutterHead::Square, cy)) => {
            let theta = fold_rotation * std::f32::consts::FRAC_PI_4;
            let (sin_t, cos_t) = theta.sin_cos();
            let vertical_extent = square_half * (cos_t.abs() + sin_t.abs());
            cy + vertical_extent + 2.5
        }
        Some((CommandGutterHead::Dot, cy)) => cy + node_radius + 2.5,
        None => origin_y + overlay.start_row as f32 * line_height,
    };

    let finished = overlay.has_bottom && !overlay.running;
    let rail_bottom = if finished {
        snap_stroke_center(
            origin_y + (overlay.end_row as f32 + 0.5) * line_height,
            stroke_f,
            scale,
        )
    } else {
        origin_y + (overlay.end_row + 1) as f32 * line_height
    };

    let bend_span = (elbow_right_x - spine_x).max(0.0);
    let vertical_span = (rail_bottom - rail_top).max(0.0);
    let bend_radius = if finished && vertical_span > 1.0 {
        (bend_span * 0.72).min(vertical_span * 0.45).clamp(0.0, 4.0)
    } else {
        0.0
    };

    CommandGutterGeometry {
        stroke,
        spine_x,
        elbow_right_x,
        head,
        square_half,
        fold_rotation,
        node_radius,
        rail_top,
        rail_bottom,
        finished,
        bend_radius,
    }
}

pub(super) fn paint_command_gutter(
    overlay: &TerminalCommandMarkOverlay,
    origin: Point<Pixels>,
    metrics: &TerminalMetrics,
    width: f32,
    theme: &TerminalUiTheme,
    window: &mut Window,
) {
    let scale = window.scale_factor().max(1.0);
    let geom = command_gutter_geometry(overlay, origin, metrics.line_height_f32(), width, scale);
    let (rail_color, head_color) = command_gutter_colors(overlay, theme);

    if let Some((head, cy)) = geom.head {
        match head {
            CommandGutterHead::Square => {
                let half = geom.square_half;
                let theta = geom.fold_rotation * std::f32::consts::FRAC_PI_4;
                if theta <= 0.001 {
                    let size_px = half * 2.0;
                    let radius = (half * 0.35).min(0.8);
                    window.paint_quad(
                        fill(
                            Bounds::new(
                                point(px(geom.spine_x - half), px(cy - half)),
                                size(px(size_px), px(size_px)),
                            ),
                            head_color,
                        )
                        .corner_radii(Corners::all(px(radius))),
                    );
                } else {
                    let (sin_t, cos_t) = theta.sin_cos();
                    let rotate = |dx: f32, dy: f32| {
                        point(
                            px(geom.spine_x + dx * cos_t - dy * sin_t),
                            px(cy + dx * sin_t + dy * cos_t),
                        )
                    };
                    let corners = [
                        rotate(-half, -half),
                        rotate(half, -half),
                        rotate(half, half),
                        rotate(-half, half),
                    ];
                    let mut builder = PathBuilder::fill();
                    builder.add_polygon(&corners, true);
                    if let Ok(path) = builder.build() {
                        window.paint_path(path, head_color);
                    }
                }
            }
            CommandGutterHead::Dot => {
                let r = geom.node_radius;
                window.paint_quad(
                    fill(
                        Bounds::new(
                            point(px(geom.spine_x - r), px(cy - r)),
                            size(px(r * 2.0), px(r * 2.0)),
                        ),
                        head_color,
                    )
                    .corner_radii(Corners::all(px(r))),
                );
            }
        }
    }

    if geom.rail_bottom > geom.rail_top + 1.0 {
        let mut rail = PathBuilder::stroke(geom.stroke);
        rail.move_to(point(px(geom.spine_x), px(geom.rail_top)));
        if geom.finished {
            if geom.bend_radius >= 1.1 {
                rail.line_to(point(
                    px(geom.spine_x),
                    px(geom.rail_bottom - geom.bend_radius),
                ));
                rail.curve_to(
                    point(px(geom.spine_x + geom.bend_radius), px(geom.rail_bottom)),
                    point(px(geom.spine_x), px(geom.rail_bottom)),
                );
            } else {
                rail.line_to(point(px(geom.spine_x), px(geom.rail_bottom)));
            }
            if geom.elbow_right_x > geom.spine_x + 0.5 {
                rail.line_to(point(px(geom.elbow_right_x), px(geom.rail_bottom)));
            }
        } else {
            rail.line_to(point(px(geom.spine_x), px(geom.rail_bottom)));
        }
        if let Ok(path) = rail.build() {
            window.paint_path(path, rail_color);
        }
    }
}

fn command_mark_base_color(overlay: &TerminalCommandMarkOverlay, theme: &TerminalUiTheme) -> u32 {
    if overlay.stale {
        return theme.tokens.ui.text_muted;
    }
    if overlay.running {
        return theme.tokens.ui.accent;
    }
    match overlay.exit_code {
        Some(0) => theme.tokens.ui.success,
        Some(_) => theme.tokens.ui.error,
        None => theme.tokens.ui.text_muted,
    }
}

fn command_mark_border(overlay: &TerminalCommandMarkOverlay, theme: &TerminalUiTheme) -> Rgba {
    let base = command_mark_base_color(overlay, theme);
    let light = theme.tokens.ui.is_light();
    let alpha = if overlay.stale {
        if light { 0x30 } else { 0x38 }
    } else if light {
        0x44
    } else {
        0x52
    };
    rgba((base << 8) | alpha)
}

fn command_mark_fill(
    overlay: &TerminalCommandMarkOverlay,
    theme: &TerminalUiTheme,
) -> Option<Rgba> {
    let base = command_mark_base_color(overlay, theme);
    let light = theme.tokens.ui.is_light();
    if overlay.selected {
        let alpha = if overlay.stale {
            if light { 0x0d } else { 0x12 }
        } else if light {
            0x11
        } else {
            0x18
        };
        return Some(rgba((base << 8) | alpha));
    }

    overlay.hovered.then(|| {
        let alpha = if overlay.stale {
            if light { 0x07 } else { 0x0a }
        } else if light {
            0x09
        } else {
            0x0f
        };
        rgba((base << 8) | alpha)
    })
}

pub(crate) fn paint_terminal_image(
    image: &TerminalImageLayout,
    origin: gpui::Point<Pixels>,
    metrics: &TerminalMetrics,
    window: &mut Window,
) {
    let mut bounds = Bounds::new(
        origin
            + point(
                px(image.image.snapshot.col as f32 * metrics.cell_width_f32()),
                px(
                    (image.image.snapshot.row as f32 - image.image.snapshot.clipped_rows as f32)
                        * metrics.line_height_f32(),
                ),
            ),
        size(
            px(image.image.snapshot.cols as f32 * metrics.cell_width_f32()),
            px(image.image.snapshot.rows as f32 * metrics.line_height_f32()),
        ),
    );

    let mut clip = bounds;
    let scale_factor = window.scale_factor();
    if image.image.snapshot.protocol == oxideterm_terminal_emulator::TerminalImageProtocol::Iterm2 {
        // The reserved cells are rounded up; paint only the requested pixel extent.
        bounds.size = native_image_size(
            size(
                image.image.snapshot.pixel_width,
                image.image.snapshot.pixel_height,
            ),
            scale_factor,
        );
    }
    if let Some(sixel) = &image.image.snapshot.sixel {
        bounds.origin.x += px(sixel.column_offset as f32 * metrics.cell_width_f32());
        bounds.size = native_image_size(
            size(
                image.image.snapshot.pixel_width,
                image.image.snapshot.pixel_height,
            ),
            scale_factor,
        );
        clip = sixel_clip_bounds(
            bounds,
            size(image.image.snapshot.cols, image.image.snapshot.rows),
            point(sixel.clip_left, sixel.clip_top),
            point(sixel.clip_right, sixel.clip_bottom),
            size(px(metrics.cell_width_f32()), px(metrics.line_height_f32())),
        );
    }
    if let Some(kitty) = &image.image.snapshot.kitty {
        if let Some(region) = &kitty.unicode {
            bounds.origin.x -= px(region.col as f32 * metrics.cell_width_f32());
            bounds.origin.y -= px(region.row as f32 * metrics.line_height_f32());
        }
        bounds.origin.x += px(kitty.column_offset as f32 * metrics.cell_width_f32());
        bounds = kitty_image_bounds(
            bounds,
            size(
                image.image.snapshot.source_width,
                image.image.snapshot.source_height,
            ),
            point(kitty.offset_x, kitty.offset_y),
            kitty.scaled,
            scale_factor,
        );
        let (cols, rows) = kitty.unicode.as_ref().map_or(
            (image.image.snapshot.cols, image.image.snapshot.rows),
            |r| (r.cols, 1),
        );
        clip.origin.x +=
            px((kitty.column_offset + kitty.clip_left as i64) as f32 * metrics.cell_width_f32());
        clip.origin.y += px(kitty.clip_top as f32 * metrics.line_height_f32());
        clip.size.width = px(
            cols.saturating_sub(kitty.clip_left + kitty.clip_right) as f32
                * metrics.cell_width_f32(),
        );
        clip.size.height = px(
            rows.saturating_sub(kitty.clip_top + kitty.clip_bottom) as f32
                * metrics.line_height_f32(),
        );
    }
    window.with_content_mask(Some(gpui::ContentMask { bounds: clip }), |window| {
        let Some(render_image) = &image.image.render_image else {
            if image.image.snapshot.placeholder {
                window.paint_quad(fill(bounds, rgba(0x528bff29)));
            }
            return;
        };
        let frame_index = image.image.playback.frame;
        if let Some(sixel) = &image.image.snapshot.sixel
            && let Some([r, g, b]) = sixel.background_rgb()
        {
            window.paint_quad(fill(
                bounds,
                rgba((u32::from(r) << 24) | (u32::from(g) << 16) | (u32::from(b) << 8) | 255),
            ));
        }
        let _ = window.paint_image(
            bounds,
            bounds,
            Corners::all(px(0.0)),
            render_image.clone(),
            frame_index,
            false,
        );
    });
}

fn sixel_clip_bounds(
    mut pixels: Bounds<Pixels>,
    cells: gpui::Size<usize>,
    start: Point<usize>,
    end: Point<usize>,
    cell: gpui::Size<Pixels>,
) -> Bounds<Pixels> {
    let left = cell.width * start.x as f32;
    let top = cell.height * start.y as f32;
    let right = pixels
        .size
        .width
        .min(cell.width * cells.width.saturating_sub(end.x) as f32);
    let bottom = pixels
        .size
        .height
        .min(cell.height * cells.height.saturating_sub(end.y) as f32);
    pixels.origin += point(left, top);
    pixels.size = size((right - left).max(px(0.0)), (bottom - top).max(px(0.0)));
    pixels
}

fn native_image_size(source: gpui::Size<u32>, scale_factor: f32) -> gpui::Size<Pixels> {
    size(
        px(source.width as f32 / scale_factor),
        px(source.height as f32 / scale_factor),
    )
}

fn kitty_image_bounds(
    mut cells: Bounds<Pixels>,
    source: gpui::Size<u32>,
    offset: Point<u32>,
    scaled: bool,
    scale_factor: f32,
) -> Bounds<Pixels> {
    // Protocol geometry uses device pixels; GPUI painting uses logical pixels.
    cells.origin.x += px(offset.x as f32 / scale_factor);
    cells.origin.y += px(offset.y as f32 / scale_factor);
    if scaled {
        cells.size.width = (cells.size.width - px(offset.x as f32 / scale_factor)).max(px(0.0));
        cells.size.height = (cells.size.height - px(offset.y as f32 / scale_factor)).max(px(0.0));
        let ratio = (f32::from(cells.size.width) / source.width.max(1) as f32)
            .min(f32::from(cells.size.height) / source.height.max(1) as f32);
        let fitted = size(
            px(source.width as f32 * ratio),
            px(source.height as f32 * ratio),
        );
        cells.origin.x += (cells.size.width - fitted.width) / 2.0;
        cells.origin.y += (cells.size.height - fitted.height) / 2.0;
        cells.size = fitted;
    } else {
        cells.size = native_image_size(source, scale_factor);
    }
    cells
}

#[derive(Clone, Copy)]
struct TerminalPaintRun<'a> {
    row: usize,
    col: usize,
    text: &'a SharedString,
    fit: GridFit,
    cells: usize,
    style: &'a TextRun,
    custom_underline: Option<CustomUnderline>,
    color: Hsla,
    dilation_color_hint: Option<Hsla>,
    cache: Option<&'a TerminalTextRunCache>,
}

fn paint_grid_run(
    run: TerminalPaintRun<'_>,
    origin: gpui::Point<Pixels>,
    metrics: &TerminalMetrics,
    edge_mode: gpui::GlyphEdgeEnhancement,
    exclusions: Option<&super::EdgeMask>,
    window: &mut Window,
    cx: &mut App,
) {
    let coverage = |col, cells| match exclusions {
        Some(mask) => mask.coverage(run.row, col, cells),
        None => (false, true),
    };
    let mode_for = |excluded| {
        if excluded {
            gpui::GlyphEdgeEnhancement::None
        } else {
            edge_mode
        }
    };
    let mode_at = |col, cells| mode_for(coverage(col, cells).0);
    let (excluded, clear) = coverage(run.col, run.cells);
    let mode = mode_for(excluded);
    if mode != edge_mode && clear && run.fit == GridFit::JoinedAscii {
        // A selection over one word must not disable edge enhancement on its neighbors.
        paint_ascii_words(run, origin, metrics, mode_at, window, cx);
    } else if run.fit == GridFit::DoubleCell
        && mode != edge_mode
        && clear
        && (0..run.cells)
            .step_by(2)
            .any(|offset| mode_at(run.col + offset, 2) != mode)
    {
        paint_han_cells(run, origin, metrics, mode_at, window, cx);
    } else {
        window.with_glyph_edge_enhancement(mode, |window| {
            paint_text_run_parts(run, origin, metrics, mode, window, cx);
        });
    }
}

// Keep the original word origins if shaping collapses cells or the backdrop
// changes inside the run. Byte offsets equal grid columns for joined ASCII.
fn paint_ascii_words(
    run: TerminalPaintRun<'_>,
    origin: Point<Pixels>,
    metrics: &TerminalMetrics,
    mode_at: impl Fn(usize, usize) -> gpui::GlyphEdgeEnhancement,
    window: &mut Window,
    cx: &mut App,
) {
    let mut col = run.col;
    let mut style = run.style.clone();
    for word in run.text.split(' ') {
        let cells = word.len();
        if cells != 0 {
            let mode = mode_at(col, cells);
            style.len = cells;
            window.with_glyph_edge_enhancement(mode, |window| {
                paint_transient(
                    Some(word),
                    TerminalPaintRun {
                        col,
                        cells,
                        style: &style,
                        cache: None,
                        fit: GridFit::Native,
                        ..run
                    },
                    origin,
                    metrics,
                    mode,
                    window,
                    cx,
                );
            });
        }
        col += cells + 1;
    }
}

// A partial highlight or a font that substitutes several ideographs with a ligature
// needs the original per-cell paint boundaries.
fn paint_han_cells(
    run: TerminalPaintRun<'_>,
    origin: Point<Pixels>,
    metrics: &TerminalMetrics,
    mode_at: impl Fn(usize, usize) -> gpui::GlyphEdgeEnhancement,
    window: &mut Window,
    cx: &mut App,
) {
    let mut style = run.style.clone();
    for (i, (byte, ch)) in run.text.char_indices().enumerate() {
        let col = run.col + 2 * i;
        let text = &run.text[byte..byte + ch.len_utf8()];
        style.len = text.len();
        let mode = mode_at(col, 2);
        window.with_glyph_edge_enhancement(mode, |window| {
            paint_transient(
                Some(text),
                TerminalPaintRun {
                    col,
                    cells: 2,
                    style: &style,
                    cache: None,
                    fit: GridFit::Native,
                    ..run
                },
                origin,
                metrics,
                mode,
                window,
                cx,
            );
        });
    }
}

fn align_grid_layout(
    layout: &std::sync::Arc<gpui::LineLayout>,
    text: &str,
    advance: Pixels,
) -> Option<std::sync::Arc<gpui::LineLayout>> {
    let mut chars = text.char_indices();
    let mut count = 0;
    let mut aligned = true;
    for glyph in layout.runs.iter().flat_map(|run| &run.glyphs) {
        if glyph.index != chars.next()?.0 {
            return None;
        }
        aligned &= glyph.position.x == advance * count as f32;
        count += 1;
    }
    if chars.next().is_some() {
        return None;
    }
    let width = advance * count as f32;
    if aligned && layout.width == width {
        return Some(layout.clone());
    }
    // GPUI normally tolerates a pixel of horizontal drift. Terminal columns are exact,
    // including at font fallback boundaries and with custom character spacing.
    let mut runs = layout.runs.clone();
    for (i, position) in runs
        .iter_mut()
        .flat_map(|run| run.glyphs.positions_mut())
        .enumerate()
    {
        position.x = advance * i as f32;
    }
    Some(std::sync::Arc::new(gpui::LineLayout {
        width,
        runs,
        font_size: layout.font_size,
        ascent: layout.ascent,
        descent: layout.descent,
        len: layout.len,
    }))
}

fn paint_text_run_parts(
    run: TerminalPaintRun<'_>,
    origin: gpui::Point<Pixels>,
    metrics: &TerminalMetrics,
    mode: gpui::GlyphEdgeEnhancement,
    window: &mut Window,
    cx: &mut App,
) {
    if paint_cell_drawing_run(&run, origin, metrics, window) {
        if let Some(custom) = run.custom_underline {
            paint_custom_underline(custom, &run, origin, metrics, window);
        }
        if run.style.underline.is_some() || run.style.strikethrough.is_some() {
            // Let the font's metrics position decorations, without drawing a
            // second copy of the cell graphic through the font fallback path.
            let spaces = SharedString::from(" ".repeat(run.cells));
            let mut style = run.style.clone();
            style.len = spaces.len();
            paint_text_run_parts(
                TerminalPaintRun {
                    row: run.row,
                    col: run.col,
                    text: &spaces,
                    cells: run.cells,
                    style: &style,
                    custom_underline: None,
                    color: run.color,
                    dilation_color_hint: run.dilation_color_hint,
                    cache: run.cache,
                    fit: GridFit::Native,
                },
                origin,
                metrics,
                mode,
                window,
                cx,
            );
        }
        return;
    }
    if paint_powerline_separators(&run, origin, metrics, window) {
        if let Some(custom) = run.custom_underline {
            paint_custom_underline(custom, &run, origin, metrics, window);
        }
        return;
    }

    let mut position = origin
        + point(
            px(run.col as f32 * metrics.cell_width_f32()),
            px(run.row as f32 * metrics.line_height_f32()),
        );
    if let Some(cache) = run.cache {
        // Stable terminal rows retain only glyph layout; one explicit decoration avoids the
        // large inline decoration capacity carried by `ShapedLine` for every cached run.
        let layout = cache.layout.get_or_init(|| {
            prepare_terminal_cjk(run.text, &run.style.font, cx);
            let advance = if run.fit == GridFit::DoubleCell {
                metrics.cell_width * 2.0
            } else {
                metrics.cell_width
            };
            let layout = window.text_system().layout_line(
                run.text,
                metrics.font_size,
                std::slice::from_ref(run.style),
                Some(advance),
            );
            if run.fit != GridFit::Native {
                align_grid_layout(&layout, run.text, advance)
            } else {
                Some(layout)
            }
        });
        let Some(layout) = layout else {
            if run.fit == GridFit::JoinedAscii {
                paint_ascii_words(run, origin, metrics, |_, _| mode, window, cx);
            } else {
                paint_han_cells(run, origin, metrics, |_, _| mode, window, cx);
            }
            return;
        };
        position.y = aligned_run_position_y(
            position.y,
            metrics.primary_ascent,
            metrics.primary_descent,
            layout.ascent,
            layout.descent,
        );
        let underline = run.style.underline.map(|mut ul| {
            if run.color != run.style.color && ul.color == Some(run.style.color) {
                ul.color = Some(run.color);
            }
            ul
        });
        let decoration = DecorationRun {
            len: run.style.len as u32,
            color: run.color,
            background_color: run.style.background_color,
            underline,
            strikethrough: run.style.strikethrough,
        };
        let decorations = std::slice::from_ref(&decoration);
        let _ = if run.dilation_color_hint.is_some() {
            layout.paint_cached_in_current_layer_recolored(
                position,
                metrics.line_height,
                decorations,
                &cache.paint,
                run.dilation_color_hint,
                window,
                cx,
            )
        } else {
            layout.paint_cached_in_current_layer(
                position,
                metrics.line_height,
                decorations,
                &cache.paint,
                window,
                cx,
            )
        };
        if let Some(custom) = run.custom_underline {
            paint_custom_underline(custom, &run, origin, metrics, window);
        }
        return;
    }

    paint_transient(None, run, origin, metrics, mode, window, cx);
}

// Split words borrow the original string until a shaping cache miss.
// A cursor replay may also arrive here without a retained row cache.
fn paint_transient(
    fragment: Option<&str>,
    run: TerminalPaintRun<'_>,
    origin: Point<Pixels>,
    metrics: &TerminalMetrics,
    mode: gpui::GlyphEdgeEnhancement,
    window: &mut Window,
    cx: &mut App,
) {
    let text = fragment.unwrap_or(run.text);
    prepare_terminal_cjk(text, &run.style.font, cx);
    let advance = if run.fit == GridFit::DoubleCell {
        metrics.cell_width * 2.
    } else {
        metrics.cell_width
    };
    let styles = std::slice::from_ref(run.style);
    let layout = match fragment {
        Some(part) => {
            window
                .text_system()
                .layout_line(part, metrics.font_size, styles, Some(advance))
        }
        None => {
            window
                .text_system()
                .layout_line(run.text, metrics.font_size, styles, Some(advance))
        }
    };
    let layout = if run.fit == GridFit::Native {
        layout
    } else if let Some(aligned) = align_grid_layout(&layout, text, advance) {
        aligned
    } else {
        if run.fit == GridFit::JoinedAscii {
            paint_ascii_words(run, origin, metrics, |_, _| mode, window, cx);
        } else {
            paint_han_cells(run, origin, metrics, |_, _| mode, window, cx);
        }
        return;
    };
    let position = point(
        origin.x + metrics.cell_width * run.col as f32,
        aligned_run_position_y(
            origin.y + metrics.line_height * run.row as f32,
            metrics.primary_ascent,
            metrics.primary_descent,
            layout.ascent,
            layout.descent,
        ),
    );
    let decoration = DecorationRun {
        len: text.len() as u32,
        color: run.color,
        background_color: run.style.background_color,
        underline: run.style.underline.map(|mut ul| {
            if ul.color == Some(run.style.color) {
                ul.color = Some(run.color);
            }
            ul
        }),
        strikethrough: run.style.strikethrough,
    };
    // Recolored cursor and hover fragments need the original raster dilation.
    if run
        .dilation_color_hint
        .is_some_and(|hint| hint != run.color)
    {
        let _ = layout.paint_cached_in_current_layer_recolored(
            position,
            metrics.line_height,
            &[decoration],
            &gpui::LinePaintCache::default(),
            run.dilation_color_hint,
            window,
            cx,
        );
    } else {
        let _ = layout.paint(
            position,
            metrics.line_height,
            TextAlign::Left,
            None,
            &[decoration],
            window,
            cx,
        );
    }
    if let Some(custom) = run.custom_underline {
        paint_custom_underline(custom, &run, origin, metrics, window);
    }
}

fn paint_custom_underline(
    custom: CustomUnderline,
    run: &TerminalPaintRun<'_>,
    origin: Point<Pixels>,
    metrics: &TerminalMetrics,
    window: &mut Window,
) {
    let scale = window.scale_factor();
    let bounds = grid_span_bounds(origin, metrics, run.row, run.col, run.cells, window);
    let row_top = origin.y + metrics.line_height * run.row as f32;

    let x0 = (bounds.left().as_f32() * scale).round();
    let x1 = (bounds.right().as_f32() * scale).round();
    if x1 <= x0 {
        return;
    }

    let stroke = scale.round().max(1.0);
    let bottom_px = (bounds.bottom().as_f32() * scale).round();
    let top_px = (bounds.top().as_f32() * scale).round();
    // Place the underline slightly below the font baseline while keeping double lines inside the row.
    let baseline_px = ((row_top + metrics.primary_ascent).as_f32() * scale).round();
    let base_y = (baseline_px + stroke * 1.5).round();

    let paint_rect = |window: &mut Window, rx0: f32, ry0: f32, rx1: f32, ry1: f32| {
        if rx1 > rx0 && ry1 > ry0 {
            let bounds = Bounds::from_corners(
                point(px(rx0 / scale), px(ry0 / scale)),
                point(px(rx1 / scale), px(ry1 / scale)),
            );
            window.paint_quad(fill(bounds, custom.color));
        }
    };

    match custom.style {
        TerminalUnderlineStyle::Double => {
            let gap = stroke;
            let total = stroke * 2.0 + gap;
            let y0 = base_y.min(bottom_px - total).max(top_px);
            paint_rect(window, x0, y0, x1, y0 + stroke);
            paint_rect(window, x0, y0 + stroke + gap, x1, y0 + total);
        }
        TerminalUnderlineStyle::Dotted => {
            let y0 = base_y.min(bottom_px - stroke).max(top_px);
            let dot = stroke;
            let pitch = (stroke * 2.0).max(2.0);
            let mut x = x0;
            while x < x1 {
                paint_rect(window, x, y0, (x + dot).min(x1), y0 + stroke);
                x += pitch;
            }
        }
        TerminalUnderlineStyle::Dashed => {
            let y0 = base_y.min(bottom_px - stroke).max(top_px);
            let dash = (stroke * 3.0).max(3.0);
            let pitch = (stroke * 5.0).max(5.0);
            let mut x = x0;
            while x < x1 {
                paint_rect(window, x, y0, (x + dash).min(x1), y0 + stroke);
                x += pitch;
            }
        }
        TerminalUnderlineStyle::None
        | TerminalUnderlineStyle::Single
        | TerminalUnderlineStyle::Curly => {}
    }
}

#[derive(Default)]
pub(super) struct BrailleRunCache(std::sync::Mutex<Option<PreparedBraille>>);

struct PreparedBraille {
    grid_x: Pixels,
    advance: Pixels,
    height: u32,
    scale: f32,
    batch: Arc<[gpui::BrailleStrip]>,
}

impl BrailleRunCache {
    pub(super) fn for_text(text: &str, cells: usize) -> Option<Box<Self>> {
        // The enclosing run cache is reused only for identical text and starting
        // column. Allocate nothing for ordinary text or purely sparse dot runs.
        if !text.starts_with(is_braille) || text.len() != cells * '\u{2800}'.len_utf8() {
            return None;
        }
        let mut dense = false;
        for ch in text.chars() {
            if !is_braille(ch) {
                return None;
            }
            dense |= (ch as u8).count_ones() >= 4;
        }
        dense.then(Box::default)
    }

    fn paint(
        &self,
        run: &TerminalPaintRun<'_>,
        origin: Point<Pixels>,
        metrics: &TerminalMetrics,
        window: &mut Window,
    ) -> bool {
        let scale = window.scale_factor();
        let first = grid_span_bounds(origin, metrics, run.row, run.col, 1, window);
        let height = (first.size.height.as_f32() * scale).round() as u32;
        let mut prepared = self.0.lock().expect("braille run cache poisoned");
        // Horizontal snapping depends on the original grid origin, not just
        // the first snapped edge. Vertical scrolling only changes translation
        // when the new row has the same physical height.
        if let Some(previous) = prepared.as_ref()
            && previous.grid_x == origin.x
            && previous.advance == metrics.cell_width
            && previous.height == height
            && previous.scale == scale
        {
            window.paint_braille_batch(first.origin, previous.batch.clone(), run.color);
            return true;
        }

        // Snap each edge from the grid origin, not from a rounded strip width.
        let side = braille_dot_side(metrics.cell_width.as_f32() * scale, height as f32) as u32;
        const CAPACITY: usize = gpui::BrailleStrip::CAPACITY;
        let mut strips = Vec::with_capacity(run.cells.div_ceil(CAPACITY));
        let mut cells = [(0u8, 0u32); CAPACITY];
        let mut left = 0;
        let mut start = 0;
        for (offset, ch) in run.text.chars().enumerate() {
            let edge = origin.x + metrics.cell_width * (run.col + offset + 1) as f32;
            let right = ((window.pixel_snap(edge) - first.left()).as_f32() * scale).round() as u32;
            let lane = offset % CAPACITY;
            cells[lane] = (ch as u8, right - left);
            left = right;
            if lane + 1 == CAPACITY || offset + 1 == run.cells {
                let group = &cells[..=lane];
                if group.iter().any(|&(bits, _)| bits != 0) {
                    let Some(strip) = gpui::BrailleStrip::new(start, height, side, group) else {
                        return false;
                    };
                    strips.push(strip);
                }
                start = right;
            }
        }
        let batch: Arc<[gpui::BrailleStrip]> = strips.into();
        window.paint_braille_batch(first.origin, batch.clone(), run.color);
        *prepared = Some(PreparedBraille {
            grid_x: origin.x,
            advance: metrics.cell_width,
            height,
            scale,
            batch,
        });
        true
    }
}

fn paint_cell_drawing_run(
    run: &TerminalPaintRun<'_>,
    origin: Point<Pixels>,
    metrics: &TerminalMetrics,
    window: &mut Window,
) -> bool {
    // Decoration-only passes reuse this run's cache but substitute spaces.
    if !run.text.starts_with(is_cell_drawing) {
        return false;
    }
    if let Some(cache) = run.cache.and_then(|cache| cache.braille.as_deref()) {
        if cache.paint(run, origin, metrics, window) {
            return true;
        }
    } else if run.text.chars().count() != run.cells || !run.text.chars().all(is_cell_drawing) {
        return false;
    }
    let scale = window.scale_factor();
    let cell_width = metrics.cell_width;
    let mut chars = run.text.chars().enumerate().peekable();
    while let Some((start_col, ch)) = chars.next() {
        let mut span = 1usize;
        if is_horizontally_coalesceable(ch) {
            while let Some(&(_, next_ch)) = chars.peek() {
                if next_ch != ch {
                    break;
                }
                chars.next();
                span += 1;
            }
        }
        if ch == '\u{2800}' {
            continue;
        }
        let bounds = grid_span_bounds(origin, metrics, run.row, run.col + start_col, span, window);
        if bounds.size.width <= px(0.0) || bounds.size.height <= px(0.0) {
            continue;
        }
        // A mixed box-drawing run cannot use the whole-run cache.
        if is_braille(ch) && (ch as u8).count_ones() >= 4 {
            let height = (bounds.size.height.as_f32() * scale).round();
            let width = (bounds.size.width.as_f32() * scale).round() as u32;
            let side = braille_dot_side(cell_width.as_f32() * scale, height);
            if let Some(strip) =
                gpui::BrailleStrip::new(0, height as u32, side as u32, &[(ch as u8, width)])
            {
                window.paint_braille_batch(bounds.origin, Arc::from([strip]), run.color);
                continue;
            }
        }
        if span > 1 {
            // Coalesced spans already cost one or two fills and have arbitrary widths.
            draw_grid_cell(ch, bounds, scale, cell_width, |drawing| {
                if let CellDrawing::Fill(rect, alpha) = drawing {
                    let mut color = run.color;
                    color.a *= alpha;
                    window.paint_quad(fill(rect, color));
                }
            });
        } else {
            CachedCell::get(ch, bounds, scale, cell_width).paint(bounds, run.color, window);
        }
    }
    true
}

const ACTIVE_LINE_NUMBER_ACCENT_ALPHA: u32 = 0xcc;
const SELECTED_LINE_NUMBER_ACCENT_ALPHA: u32 = 0x18;

#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_highlighted_line_numbers(
    runs: &[BatchedTextRun],
    selections: &[TerminalRect],
    current_cursor_row: Option<usize>,
    origin: gpui::Point<Pixels>,
    metrics: &TerminalMetrics,
    theme: &TerminalUiTheme,
    transparent_background: bool,
    window: &mut Window,
    cx: &mut App,
) {
    if current_cursor_row.is_none() && selections.is_empty() {
        return;
    }
    let accent = theme.tokens.ui.accent;
    let cell_width = metrics.cell_width_f32();
    let line_height = metrics.line_height_f32();
    let pad_x = 3.0_f32;
    let base_bg: Hsla = rgb(theme.background).into();

    for run in runs {
        // Line numbers always occupy column 0; timestamps start after the inter-gutter gap.
        if run.col != 0 {
            continue;
        }
        let is_current = current_cursor_row == Some(run.row);
        let is_selected = !selections.is_empty()
            && selections.binary_search_by_key(&run.row, |r| r.row).is_ok();
        if !is_current && !is_selected {
            continue;
        }

        let (bg_color, text_color): (Hsla, Hsla) = if is_current {
            let tint: Hsla = rgba((accent << 8) | ACTIVE_LINE_NUMBER_ACCENT_ALPHA).into();
            let bg = if transparent_background {
                tint
            } else {
                gpui::ColorExt::blend(&base_bg, &tint)
            };
            (bg, rgb(theme.background).into())
        } else {
            let tint: Hsla = rgba((accent << 8) | SELECTED_LINE_NUMBER_ACCENT_ALPHA).into();
            let bg = if transparent_background {
                tint
            } else {
                gpui::ColorExt::blend(&base_bg, &tint)
            };
            (bg, rgb(theme.foreground).into())
        };

        let y = origin.y + px(run.row as f32 * line_height);
        let bounds = Bounds::new(
            point(origin.x, y),
            size(
                px(run.cells as f32 * cell_width + pad_x),
                px(line_height),
            ),
        );
        window.paint_quad(fill(bounds, bg_color).corner_radii(Corners::all(px(3.0))));

        let mut style = run.style.clone();
        style.color = text_color;
        paint_grid_run(
            TerminalPaintRun {
                row: run.row,
                col: run.col,
                text: &run.text,
                cells: run.cells,
                style: &style,
                custom_underline: None,
                color: text_color,
                dilation_color_hint: None,
                cache: None,
                fit: run.fit,
            },
            origin,
            metrics,
            gpui::GlyphEdgeEnhancement::None,
            None,
            window,
            cx,
        );
    }
}

pub(crate) fn paint_text_runs_in_layer(
    runs: &[BatchedTextRun],
    origin: gpui::Point<Pixels>,
    metrics: &TerminalMetrics,
    glyph_edge_mode: gpui::GlyphEdgeEnhancement,
    glyph_edge_exclusions: Option<&super::EdgeMask>,
    window: &mut Window,
    cx: &mut App,
) {
    for run in runs {
        paint_grid_run(
            TerminalPaintRun {
                row: run.row,
                col: run.col,
                text: &run.text,
                cells: run.cells,
                style: &run.style,
                custom_underline: run.custom_underline,
                color: run.style.color,
                dilation_color_hint: None,
                cache: run.cache.as_deref(),
                fit: run.fit,
            },
            origin,
            metrics,
            glyph_edge_mode,
            glyph_edge_exclusions,
            window,
            cx,
        );
    }
}

/// Bounded by the widest painted row, dropped at the end of this draw.
/// Matching columns share shaping and prepared glyphs without retaining
/// high-churn log output in the pane's scrollback caches.
#[derive(Default)]
pub(super) struct FrameRunCache<'a> {
    slots: Vec<(&'a TerminalRowTextRun, TerminalTextRunCache)>,
}

impl<'a> FrameRunCache<'a> {
    fn at(&mut self, index: usize, run: &'a TerminalRowTextRun) -> &TerminalTextRunCache {
        if index == self.slots.len() {
            self.slots.push((run, TerminalTextRunCache::default()));
        }
        let (prior, cache) = &mut self.slots[index];
        if prior.col != run.col
            || prior.cells != run.cells
            || prior.fit != run.fit
            || prior.text != run.text
            || prior.style.font != run.style.font
            || prior.style.color != run.style.color
            || prior.style.letter_spacing != run.style.letter_spacing
        {
            *prior = run;
            *cache = TerminalTextRunCache::default();
        }
        cache
    }
}

pub(super) fn paint_cached_text_runs_in_layer<'a>(
    blink: &[Option<super::interaction::TextBlink>; 2],
    row: usize,
    runs: &'a [TerminalRowTextRun],
    scratch: &mut FrameRunCache<'a>,
    hover: &[std::ops::Range<usize>],
    selection: Option<(&[TerminalRect], Hsla)>,
    origin: gpui::Point<Pixels>,
    metrics: &TerminalMetrics,
    glyph_edge_mode: gpui::GlyphEdgeEnhancement,
    glyph_edge_exclusions: Option<&super::EdgeMask>,
    transition_colors: Option<&TerminalTransitionColors>,
    dilation_settle_row: Option<usize>,
    live_terminal_background: Hsla,
    window: &mut Window,
    cx: &mut App,
) {
    let mut transient_index = 0;
    for run in runs {
        let cache = match run.cache.as_deref() {
            Some(retained) => retained,
            None => {
                transient_index += 1;
                scratch.at(transient_index - 1, run)
            }
        };
        let live_color = transition_colors.map_or(run.style.color, |transition| {
            transition.resolve_row_color(
                run.transition_key,
                run.style.color,
                live_terminal_background,
            )
        });
        let mut paint_slice = |window: &mut Window, selected: Option<Hsla>| {
            let live_color = selected.unwrap_or(live_color);
            if let Some(block) = &run.sized {
                // Each row clips its own slice. Scrolling the anchor into history
                // cannot orphan or double-paint the bottom of a tall glyph.
                let slice = grid_span_bounds(origin, metrics, row, run.col, run.cells, window);
                let scale = if block.stretch {
                    2.0
                } else {
                    f32::from(block.scale)
                };
                if let Some(glyph) = &block.raster {
                    let height = slice.size.height * f32::from(block.scale);
                    let top = slice.origin.y - slice.size.height * f32::from(block.y);
                    let dx = slice.size.width / f32::from(glyph.width.max(1));
                    let dy = height / f32::from(glyph.height.max(1));
                    window.with_content_mask(Some(gpui::ContentMask { bounds: slice }), |window| {
                        for (y, &bits) in glyph.rows.iter().take(glyph.height as usize).enumerate()
                        {
                            let mut x = 0;
                            while x < glyph.width.min(16) {
                                if bits & (1 << x) == 0 {
                                    x += 1;
                                    continue;
                                }
                                let start = x;
                                while x < glyph.width.min(16) && bits & (1 << x) != 0 {
                                    x += 1;
                                }
                                let mut rect = slice;
                                rect.origin.x += dx * f32::from(start);
                                rect.origin.y = top + dy * y as f32;
                                rect.size.width = dx * f32::from(x - start);
                                rect.size.height = dy;
                                window.paint_quad(fill(rect, live_color));
                            }
                        }
                    });
                    return;
                }
                let fraction = if block.numerator != 0 && block.denominator != 0 {
                    f32::from(block.numerator) / f32::from(block.denominator)
                } else {
                    1.
                };
                let mut style = run.style.clone();
                style.color = live_color;
                let font_size = metrics.font_size * (scale * fraction);
                prepare_terminal_cjk(&run.text, &style.font, cx);
                let shaped =
                    window
                        .text_system()
                        .shape_line(run.text.clone(), font_size, &[style], None);
                let align = |value| match value {
                    1 => 1.,
                    2 => 0.5,
                    _ => 0.,
                };
                let height = metrics.line_height * scale;
                let x = slice.origin.x
                    + (slice.size.width - shaped.width()).max(px(0.)) * align(block.horizontal);
                let y = slice.origin.y - metrics.line_height * f32::from(block.y)
                    + height * ((1. - fraction) * align(block.vertical));
                if block.stretch {
                    // DECDWL has the same horizontal pitch as DECDHL but only
                    // one row of height. Sample the 2x outline in device rows.
                    let dpi = window.scale_factor();
                    let first = (f32::from(slice.origin.y) * dpi).round();
                    let last = (f32::from(slice.origin.y + slice.size.height) * dpi).round();
                    for i in 0..(last - first) as usize {
                        let mut clip = slice;
                        clip.origin.y = px((first + i as f32) / dpi);
                        clip.size.height = px(1.0 / dpi);
                        window.with_content_mask(
                            Some(gpui::ContentMask { bounds: clip }),
                            |window| {
                                let y = slice.origin.y - px(i as f32 / dpi);
                                let _ = shaped.paint(
                                    point(x, y),
                                    height,
                                    TextAlign::Left,
                                    None,
                                    window,
                                    cx,
                                );
                            },
                        );
                    }
                    return;
                }
                window.with_content_mask(Some(gpui::ContentMask { bounds: slice }), |window| {
                    let _ = shaped.paint(
                        point(x, y),
                        height * fraction,
                        TextAlign::Left,
                        None,
                        window,
                        cx,
                    );
                });
                return;
            }
            if run.effects & 12 != 0 {
                let mut bounds = grid_span_bounds(origin, metrics, row, run.col, run.cells, window);
                if run.effects & 8 != 0 {
                    window.paint_quad(gpui::outline(bounds, live_color, gpui::BorderStyle::Solid));
                } else {
                    bounds.size.height = px(1.);
                    window.paint_quad(fill(bounds, live_color));
                }
            }
            let custom_underline = run.custom_underline.map(|mut ul| {
                if !ul.explicit_color {
                    ul.color = live_color;
                }
                ul
            });
            let dilation_color_hint = if transition_colors.is_some()
                || dilation_settle_row.is_some_and(|settled_rows| row >= settled_rows)
            {
                Some(run.style.color)
            } else {
                None
            };
            let base = TerminalPaintRun {
                row,
                col: run.col,
                text: &run.text,
                cells: run.cells,
                style: &run.style,
                custom_underline,
                color: live_color,
                dilation_color_hint,
                cache: Some(cache),
                fit: run.fit,
            };
            let end = run.col + run.cells;
            let mut spans = hover
                .iter()
                .filter(|span| span.start < end && span.end > run.col)
                .peekable();
            if selected.is_some() || spans.peek().is_none() {
                paint_grid_run(
                    base,
                    origin,
                    metrics,
                    glyph_edge_mode,
                    glyph_edge_exclusions,
                    window,
                    cx,
                );
                return;
            }
            // Clip a single shaped run at cell boundaries instead of splitting the
            // string or painting over it twice. Preserve explicit underline styles.
            let color = crate::style::link_color();
            let mut style = run.style.clone();
            let mut custom = custom_underline;
            if let Some(ul) = &mut custom {
                ul.color = color;
                ul.explicit_color = true;
            } else {
                style
                    .underline
                    .get_or_insert(gpui::UnderlineStyle {
                        thickness: px(1.0),
                        color: Some(color),
                        wavy: false,
                    })
                    .color = Some(color);
            }
            let link = TerminalPaintRun {
                style: &style,
                custom_underline: custom,
                color,
                dilation_color_hint: Some(run.style.color),
                ..base
            };
            let mut piece = |start, stop, paint: TerminalPaintRun<'_>| {
                if start >= stop {
                    return;
                }
                let bounds = grid_span_bounds(origin, metrics, row, start, stop - start, window);
                window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
                    paint_grid_run(
                        paint,
                        origin,
                        metrics,
                        glyph_edge_mode,
                        glyph_edge_exclusions,
                        window,
                        cx,
                    );
                });
            };
            let mut at = run.col;
            for span in spans {
                piece(at, span.start, base);
                piece(at.max(span.start), end.min(span.end), link);
                at = span.end;
            }
            piece(at, end, base);
        };
        let mut paint = |window: &mut Window| {
            let Some((rects, color)) = selection else {
                return paint_slice(window, None);
            };
            let end = run.col + run.cells;
            let mut at = run.col;
            let mut slice = |left, right, selected, window: &mut Window| {
                if left >= right {
                    return;
                }
                let bounds = grid_span_bounds(origin, metrics, row, left, right - left, window);
                window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
                    paint_slice(window, selected)
                });
            };
            for rect in rects {
                if rect.col >= end {
                    break;
                }
                let stop = (rect.col + rect.cells).min(end);
                if stop <= at {
                    continue;
                }
                slice(at, rect.col, None, window);
                slice(at.max(rect.col), stop, Some(color), window);
                at = stop;
            }
            if at == run.col {
                paint_slice(window, None);
            } else {
                slice(at, end, None, window);
            }
        };
        if run.effects & 3 != 0
            && let Some(clock) = &blink[usize::from(run.effects & 2 != 0)]
        {
            clock.visibility.paint(window, paint);
        } else {
            paint(window);
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TerminalGhostTextSegment {
    pub col_offset: usize,
    pub text: String,
    pub cells: usize,
    pub cell_stride: usize,
}

/// Paints overlay text such as ghost text or an IME preedit with grapheme grid advances.
pub(crate) fn paint_grid_text_run(
    run: &BatchedTextRun,
    preedit: Option<&TerminalPreedit>,
    origin: gpui::Point<Pixels>,
    metrics: &TerminalMetrics,
    window: &mut Window,
    cx: &mut App,
) {
    if let Some(color) = run.style.background_color {
        // Preedit owns an opaque grid surface so application colors and glyphs cannot bleed through.
        paint_terminal_rect_at(
            run.row, run.col, run.cells, color, None, origin, metrics, window,
        );
    }
    prepare_terminal_cjk(&run.text, &run.style.font, cx);
    let mut paint = |text: SharedString, offset: usize, stride: usize| {
        let mut position = origin
            + point(
                px((run.col + offset) as f32 * metrics.cell_width_f32()),
                px(run.row as f32 * metrics.line_height_f32()),
            );
        let mut style = run.style.clone();
        style.len = text.len();
        let shaped = window.text_system().shape_line(
            text,
            metrics.font_size,
            &[style],
            Some(px(stride as f32 * metrics.cell_width_f32())),
        );
        position.y = aligned_run_position_y(
            position.y,
            metrics.primary_ascent,
            metrics.primary_descent,
            shaped.ascent,
            shaped.descent,
        );
        let _ = shaped.paint(
            position,
            metrics.line_height,
            TextAlign::Left,
            None,
            window,
            cx,
        );
    };
    if let Some(preedit) = preedit {
        for part in &preedit.segments {
            let text = if part.bytes.len() == run.text.len() {
                run.text.clone()
            } else {
                SharedString::from(run.text[part.bytes.clone()].to_owned())
            };
            paint(text, part.col_offset, part.stride.max(1));
        }
    } else {
        for part in ghost_text_grid_segments(&run.text) {
            paint(
                SharedString::from(part.text),
                part.col_offset,
                part.cell_stride,
            );
        }
    }
}

/// Widths are valid for one preedit value, regardless of caret-only updates.
#[derive(Clone, Default)]
pub struct TerminalPreedit {
    text: zeroize::Zeroizing<String>,
    ends: Vec<(usize, usize)>,
    segments: Vec<GridSegment>,
}

#[derive(Clone)]
struct GridSegment {
    bytes: std::ops::Range<usize>,
    col_offset: usize,
    stride: usize,
}

impl std::ops::Deref for TerminalPreedit {
    type Target = str;

    fn deref(&self) -> &str {
        self.text.as_str()
    }
}

impl TerminalPreedit {
    pub fn new(text: String) -> Self {
        let mut value = Self {
            text: zeroize::Zeroizing::new(text),
            ..Self::default()
        };
        value.measure();
        value
    }

    pub(crate) fn replace(&mut self, range: std::ops::Range<usize>, value: &str) {
        self.text.replace_range(range, value);
        self.measure();
    }

    fn measure(&mut self) {
        self.ends.clear();
        self.segments.clear();
        let mut units = 0;
        let mut cells = 0;
        for (byte, grapheme) in self.text.grapheme_indices(true) {
            let stride = grapheme.width();
            units += grapheme.encode_utf16().count();
            if let Some(last) = self.segments.last_mut()
                && (stride == 0 || last.stride == 0 || last.stride == stride)
            {
                last.stride = last.stride.max(stride);
                last.bytes.end = byte + grapheme.len();
            } else {
                self.segments.push(GridSegment {
                    bytes: byte..byte + grapheme.len(),
                    col_offset: cells,
                    stride,
                });
            }
            cells += stride;
            self.ends.push((units, cells));
        }
    }

    pub fn utf16_len(&self) -> usize {
        self.ends.last().map_or(0, |&(units, _)| units)
    }

    pub fn cells_before(&self, offset: usize) -> usize {
        if offset == 0 || self.ends.is_empty() {
            return 0;
        }
        let last = self.ends.len() - 1;
        if offset >= self.ends[last].0 {
            return self.ends[last].1;
        }
        self.ends[self.ends.partition_point(|&(units, _)| units < offset)].1
    }
}

pub fn ghost_text_grid_segments(text: &str) -> Vec<TerminalGhostTextSegment> {
    let mut segments: Vec<TerminalGhostTextSegment> = Vec::new();
    let mut col_offset = 0;
    for grapheme in text.graphemes(true) {
        let stride = grapheme.width();
        if let Some(last) = segments.last_mut()
            && (stride == 0 || last.cell_stride == 0 || last.cell_stride == stride)
        {
            last.text.push_str(grapheme);
            last.cells += stride;
            last.cell_stride = last.cell_stride.max(stride);
        } else {
            segments.push(TerminalGhostTextSegment {
                col_offset,
                text: grapheme.to_owned(),
                cells: stride,
                cell_stride: stride,
            });
        }
        col_offset += stride;
    }
    if let Some(last) = segments.last_mut() {
        last.cell_stride = last.cell_stride.max(1);
    }
    segments
}

fn aligned_run_position_y(
    position_y: Pixels,
    primary_ascent: Pixels,
    primary_descent: Pixels,
    layout_ascent: Pixels,
    layout_descent: Pixels,
) -> Pixels {
    // GPUI centers each shaped run with its own max ascent/descent; cancel the
    // delta so fallback symbols (e.g., prompt icons or CJK) share one row baseline.
    if primary_ascent + primary_descent <= px(0.0) {
        return position_y;
    }
    position_y + ((primary_ascent - primary_descent) - (layout_ascent - layout_descent)) * 0.5
}

#[cfg(test)]
mod tests;

pub(crate) fn paint_cursor_trail(
    trail: super::TerminalCursorTrail,
    origin: gpui::Point<Pixels>,
    window: &mut Window,
    mut update: impl FnMut(&Window, &App) -> Option<super::TerminalCursorTrail> + 'static,
) {
    let opacity = trail.opacity.clamp(0.0, 1.0);
    if opacity <= 0.001 {
        return;
    }
    let alpha = (opacity * 255.0).round().clamp(0.0, 255.0) as u32;
    let color: gpui::Hsla = rgba((trail.color << 8) | alpha).into();
    let build_path = move |trail: super::TerminalCursorTrail| {
        let corners = trail.vertices.map(|(x, y)| origin + point(px(x), px(y)));
        let mut builder = PathBuilder::fill();
        builder.add_polygon(&corners, true);
        builder.build().ok()
    };
    if let Some(path) = build_path(trail) {
        window.paint_animated_path(path, color, move |window, cx| {
            update(window, cx).and_then(build_path)
        });
    }
}

pub(super) fn paint_block_cursor(
    cursor: TerminalCursor,
    cells: usize,
    layout: &super::TerminalElementLayout,
    cell: Option<&super::TerminalCell>,
    origin: Point<Pixels>,
    metrics: &TerminalMetrics,
    background: Hsla,
    foreground: Hsla,
    window: &mut Window,
    cx: &mut App,
) {
    let bounds = grid_span_bounds(origin, metrics, cursor.row, cursor.col, cells, window);
    window.paint_quad(fill(bounds, background));
    let Some(cell) = cell else { return };
    if cell.ch == ' ' && cell.zerowidth().is_empty() {
        return;
    }
    // Clip the full run, not a separately shaped character. This preserves
    // ligature positioning, combining marks, fallback fonts and double cells.
    let covers = |col: usize, width: usize| col <= cursor.col && cursor.col < col + width;
    let cached = layout
        .cached_rows
        .iter()
        .find(|line| line.row == cursor.row)
        .and_then(|line| {
            line.layout
                .text_runs
                .iter()
                .find(|r| covers(r.col, r.cells))
        });
    let fallback_text;
    let fallback_style;
    let (col, width, text, style, underline, cache, fit) = if let Some(run) = cached {
        (
            run.col,
            run.cells,
            &run.text,
            &run.style,
            run.custom_underline,
            run.cache.as_deref(),
            run.fit,
        )
    } else if let Some(run) = layout
        .text_runs
        .iter()
        .find(|r| r.row == cursor.row && covers(r.col, r.cells))
    {
        (
            run.col,
            run.cells,
            &run.text,
            &run.style,
            run.custom_underline,
            run.cache.as_deref(),
            run.fit,
        )
    } else if super::powerline_separator(cell.ch).is_some() {
        // Transparent Powerline cutouts have no base glyph to replay.
        fallback_text = SharedString::from(cell.ch.to_string());
        fallback_style = super::text_run_for_cell(cell, foreground, false, metrics);
        (
            cursor.col,
            cells,
            &fallback_text,
            &fallback_style,
            None,
            None,
            GridFit::Native,
        )
    } else {
        return;
    };
    let run = TerminalPaintRun {
        row: cursor.row,
        col,
        text,
        cells: width,
        style,
        custom_underline: underline.map(|mut ul| {
            if !ul.explicit_color {
                ul.color = foreground;
            }
            ul
        }),
        color: foreground,
        dilation_color_hint: Some(style.color),
        cache,
        fit,
    };
    window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
        window.paint_layer(|window| {
            paint_grid_run(
                run,
                origin,
                metrics,
                gpui::GlyphEdgeEnhancement::None,
                None,
                window,
                cx,
            );
        });
    });
}

pub(crate) fn paint_cursor(
    cursor: TerminalCursor,
    cells: usize,
    origin: gpui::Point<Pixels>,
    metrics: &TerminalMetrics,
    cursor_color: u32,
    window: &mut Window,
) {
    let scale = window.scale_factor();
    let color: gpui::Hsla = rgb(cursor_color).into();
    let cell_bounds = grid_span_bounds(origin, metrics, cursor.row, cursor.col, cells, window);
    match cursor.shape {
        TerminalCursorShape::Block | TerminalCursorShape::Hidden => {}
        TerminalCursorShape::Underline => {
            let stroke = device_aligned_stroke(2.0, scale).min(cell_bounds.size.height);
            let bounds = Bounds::new(
                point(
                    cell_bounds.left(),
                    (cell_bounds.bottom() - stroke).max(cell_bounds.top()),
                ),
                size(cell_bounds.size.width, stroke),
            );
            window.paint_quad(fill(bounds, color));
        }
        TerminalCursorShape::Bar => {
            let stroke = device_aligned_stroke(2.0, scale).min(cell_bounds.size.width);
            let bounds = Bounds::new(cell_bounds.origin, size(stroke, cell_bounds.size.height));
            window.paint_quad(fill(bounds, color));
        }
        TerminalCursorShape::Hollow => {
            let stroke = device_aligned_stroke(1.0, scale);
            paint_cell_outline(cell_bounds, stroke, color, window);
        }
    }
}

pub(crate) fn paint_scrollbar(
    scrollbar: TerminalScrollbar,
    origin: gpui::Point<Pixels>,
    viewport_width: Pixels,
    foreground: u32,
    opacity: f32,
    emphasis: f32,
    window: &mut Window,
) {
    let emphasis = emphasis.clamp(0.0, 1.0);
    let opacity = opacity.clamp(0.0, 1.0);
    let width = SCROLLBAR_WIDTH + (SCROLLBAR_ACTIVE_WIDTH - SCROLLBAR_WIDTH) * emphasis;
    // Grow inward so the overlay stays anchored to the same viewport edge.
    let x = terminal_scrollbar_x_for_viewport(viewport_width) - px(width - SCROLLBAR_WIDTH);
    let thumb = Bounds::new(
        origin + point(x, px(scrollbar.top)),
        size(px(width), px(scrollbar.height)),
    );
    let base_alpha = 0x66 as f32 + (0x99 - 0x66) as f32 * emphasis;
    let alpha = (base_alpha * opacity).round().clamp(0.0, 255.0) as u32;
    if alpha == 0 {
        return;
    }
    window.paint_quad(fill(thumb, rgba((foreground << 8) | alpha)).corner_radii(px(width / 2.0)));
}

pub(crate) fn paint_horizontal_scrollbar(
    scrollbar: TerminalHorizontalScrollbar,
    origin: gpui::Point<Pixels>,
    viewport_width: Pixels,
    viewport_height: Pixels,
    window: &mut Window,
) {
    let y = viewport_height - px(SCROLLBAR_WIDTH);
    let track = Bounds::new(
        origin + point(px(0.0), y),
        size(viewport_width.max(px(0.0)), px(SCROLLBAR_WIDTH)),
    );
    window.paint_quad(fill(track, rgba(0xffffff20)));

    let thumb = Bounds::new(
        origin + point(px(scrollbar.left), y),
        size(px(scrollbar.width), px(SCROLLBAR_WIDTH)),
    );
    window.paint_quad(fill(thumb, rgba(0xffffff66)));
}
