use std::ops::Range;

use gpui::{Bounds, Pixels, point, px, rgba, size};
use oxideterm_terminal_emulator::{TerminalSearchMatch, TerminalSnapshot};
use oxideterm_terminal_unicode::visual_line_for_row_if_bidi;
use unicode_segmentation::UnicodeSegmentation;

use crate::element::{TerminalHorizontalScrollbar, TerminalRect, TerminalScrollbar};
use crate::metrics::*;

pub fn terminal_scrollbar_for_viewport_display_offset(
    snapshot: &TerminalSnapshot,
    metrics: &TerminalMetrics,
    viewport_rows: usize,
    display_offset_rows: f32,
) -> Option<TerminalScrollbar> {
    let history = snapshot.scrollback_lines;
    if history == 0 {
        return None;
    }

    let viewport_height = viewport_rows as f32 * metrics.line_height_f32();
    let total_lines = viewport_rows + history;
    let thumb_height = (viewport_height * viewport_rows as f32 / total_lines as f32)
        .max(SCROLLBAR_MIN_THUMB)
        .min(viewport_height);
    let display_offset = display_offset_rows.clamp(0.0, history as f32);
    let scroll_fraction = (history as f32 - display_offset) / history as f32;
    let top = (viewport_height - thumb_height) * scroll_fraction;

    Some(TerminalScrollbar {
        top,
        height: thumb_height,
    })
}

pub fn search_scrollbar_markers(
    matches: &[TerminalSearchMatch],
    history: usize,
    viewport_rows: usize,
    track_height: f32,
    selected_match: Option<usize>,
) -> Vec<(f32, bool)> {
    let total_lines = history.saturating_add(viewport_rows);
    if total_lines == 0 || track_height <= 0.0 || matches.is_empty() {
        return Vec::new();
    }
    let marker_height = SEARCH_SCROLLBAR_MARKER_HEIGHT.min(track_height);
    let travel = track_height - marker_height;
    let mut positions = std::collections::BTreeMap::new();
    for (index, found) in matches.iter().enumerate() {
        // Search lines are relative to the live screen, not the scrolled viewport.
        // Folded matches retain their mapped start line even when ranges are hidden.
        let line =
            (history as i64 + i64::from(found.line)).clamp(0, total_lines.saturating_sub(1) as i64);
        let top = line as f32 / total_lines.saturating_sub(1).max(1) as f32 * travel;
        let bucket = (top / marker_height).round() as usize;
        let selected = positions.entry(bucket).or_insert(false);
        *selected |= selected_match == Some(index);
    }
    positions
        .into_iter()
        .map(|(bucket, selected)| ((bucket as f32 * marker_height).min(travel), selected))
        .collect()
}

pub fn terminal_horizontal_scrollbar_for_viewport(
    viewport_width: f32,
    max_scroll: f32,
    scroll_offset: f32,
) -> Option<TerminalHorizontalScrollbar> {
    // Only the timestamp overlay width is scrollable; the PTY grid remains
    // fixed while this geometry exposes the otherwise clipped columns.
    if viewport_width <= 0.0 || max_scroll <= 0.0 {
        return None;
    }
    let content_width = viewport_width + max_scroll;
    let width = (viewport_width / content_width * viewport_width)
        .clamp(SCROLLBAR_MIN_THUMB.min(viewport_width), viewport_width);
    let thumb_travel = (viewport_width - width).max(0.0);
    let left = scroll_offset.clamp(0.0, max_scroll) / max_scroll * thumb_travel;
    Some(TerminalHorizontalScrollbar {
        left,
        width,
        max_scroll,
    })
}

#[cfg(test)]
mod scrollbar_tests {
    use super::*;

    #[test]
    fn search_markers_cover_history_and_merge_overlapping_hits() {
        let matches: Vec<_> = [-90, -40, -40, 9]
            .into_iter()
            .map(|line| TerminalSearchMatch {
                line,
                start_col: 0,
                end_col: 1,
                ranges: Vec::new(),
            })
            .collect();
        assert_eq!(
            search_scrollbar_markers(&matches, 90, 10, 200.0, Some(2)),
            vec![(0.0, false), (100.0, true), (198.0, false)]
        );
        assert_eq!(
            search_scrollbar_markers(&matches, 90, 10, 100.0, Some(3)),
            vec![(0.0, false), (50.0, false), (98.0, true)]
        );
        assert_eq!(search_scrollbar_markers(&[], 90, 10, 200.0, None), vec![]);
        let screen_matches: Vec<_> = [0, 9]
            .into_iter()
            .map(|line| TerminalSearchMatch {
                line,
                start_col: 0,
                end_col: 1,
                ranges: Vec::new(),
            })
            .collect();
        assert_eq!(
            search_scrollbar_markers(&screen_matches, 0, 10, 100.0, None),
            vec![(0.0, false), (98.0, false)]
        );
    }

    #[test]
    fn horizontal_thumb_reaches_both_ends_of_the_overflow_range() {
        let start = terminal_horizontal_scrollbar_for_viewport(800.0, 120.0, 0.0)
            .expect("timestamp gutter overflow");
        let end = terminal_horizontal_scrollbar_for_viewport(800.0, 120.0, 120.0)
            .expect("timestamp gutter overflow");

        assert_eq!(start.left, 0.0);
        assert!((end.left - (800.0 - end.width)).abs() <= f32::EPSILON);
    }
}

pub fn terminal_visible_rows_for_limit(
    bounds: Bounds<Pixels>,
    metrics: &TerminalMetrics,
    row_limit: usize,
) -> Range<usize> {
    let visible_height = (f32::from(bounds.size.height) - TERMINAL_CONTENT_PADDING * 2.0).max(0.0);
    if visible_height <= 0.0 {
        return 0..0;
    }

    let visible_rows = (visible_height / metrics.line_height_f32()).ceil() as usize;
    0..visible_rows.min(row_limit)
}

#[allow(dead_code)]
pub fn search_match_rects(snapshot: &TerminalSnapshot, query: Option<&str>) -> Vec<TerminalRect> {
    search_match_rects_for_rows(snapshot, query, 0..snapshot.lines.len())
}

pub fn search_match_rects_for_rows(
    snapshot: &TerminalSnapshot,
    query: Option<&str>,
    rows: Range<usize>,
) -> Vec<TerminalRect> {
    let Some(query) = query.filter(|query| !query.is_empty()) else {
        return Vec::new();
    };
    let query_len = query.chars().count();
    if query_len == 0 {
        return Vec::new();
    }

    let mut rects = Vec::new();
    for row_index in rows {
        let Some(row) = snapshot.lines.get(row_index) else {
            continue;
        };
        let text = row.text();
        for start_byte in text.match_indices(query).map(|(index, _)| index) {
            let start_col = text[..start_byte].chars().count();
            if start_col >= snapshot.cols {
                continue;
            }
            let cells = query_len.min(snapshot.cols.saturating_sub(start_col));
            rects.push(TerminalRect {
                row: row_index,
                col: start_col,
                cells,
                color: rgba(0xffcc6644).into(),
                powerline_cutout: None,
            });
        }
    }
    rects
}

pub fn visible_search_match_rects(
    matches: &[TerminalSearchMatch],
    display_offset: usize,
    rows: Range<usize>,
    selected_match: Option<usize>,
) -> Vec<TerminalRect> {
    matches
        .iter()
        .enumerate()
        .flat_map(|(index, search_match)| {
            let rows = rows.clone();
            search_match.ranges.iter().filter_map(move |range| {
                let row = (range.line + display_offset as i32).try_into().ok()?;
                if !rows.contains(&row) {
                    return None;
                }

                Some(TerminalRect {
                    row,
                    col: range.start_col,
                    cells: range.end_col.saturating_sub(range.start_col),
                    powerline_cutout: None,
                    color: if selected_match == Some(index) {
                        rgba(0xffdd8899).into()
                    } else {
                        rgba(0xffcc6644).into()
                    },
                })
            })
        })
        .collect()
}

pub fn terminal_content_bounds_for_rows(
    origin: gpui::Point<Pixels>,
    rows: usize,
    cols: usize,
    metrics: &TerminalMetrics,
) -> Bounds<Pixels> {
    Bounds::new(
        origin,
        size(
            px(cols as f32 * metrics.cell_width_f32()),
            px(rows as f32 * metrics.line_height_f32()),
        ),
    )
}

/// Returns the grid cells covered by composing text before a UTF-16 offset.
///
/// IME ranges are UTF-16 offsets, while the preedit is painted on the terminal
/// grid. An offset inside a grapheme advances to its trailing edge, never splitting
/// surrogate pairs, combining marks, or joined emoji into separate cells.
pub fn marked_text_cells_before_utf16(
    mode: oxideterm_terminal_emulator::CharacterWidthMode,
    text: &str,
    utf16_offset: usize,
) -> usize {
    let mut utf16_position = 0;
    let mut cells = 0;
    for grapheme in text.graphemes(true) {
        if utf16_position >= utf16_offset {
            break;
        }
        utf16_position += grapheme.encode_utf16().count();
        cells += mode.cluster_width(grapheme);
    }
    cells
}

// Project a pending wrap without scrolling the grid during composition.
pub(super) fn input_position(snapshot: &TerminalSnapshot) -> Option<(usize, usize, usize)> {
    let row = snapshot.cursor_row;
    if row >= snapshot.rows
        || snapshot.cursor_col >= snapshot.cols
        || snapshot
            .active_pane
            .as_ref()
            .is_some_and(|p| !p.rows.contains(&row))
    {
        return None;
    }
    let span = snapshot.lines.get(row)?.pane_span(snapshot.cursor_col);
    let columns = span.map_or(0..snapshot.cols, |s| s.columns.clone());
    let bottom = span.map_or(snapshot.rows, |s| s.rows.end);
    let col = snapshot.input_cursor_col;
    if snapshot.auto_wrap && col == columns.end && row + 1 < bottom {
        Some((row + 1, columns.start, columns.end))
    } else {
        Some((row, col, columns.end))
    }
}

pub fn ime_cursor_bounds_for_snapshot(
    snapshot: &TerminalSnapshot,
    metrics: &TerminalMetrics,
) -> Option<Bounds<Pixels>> {
    ime_composition_bounds(snapshot, metrics, "", 0, true)
}

pub(super) fn composition_position(
    snapshot: &TerminalSnapshot,
    text: &str,
    bidi: bool,
) -> Option<(usize, usize, usize)> {
    let (row, col, limit) = input_position(snapshot)?;
    let first = snapshot.active_pane.as_ref().map_or(0, |p| p.columns.start);
    let last = limit.checked_sub(1)?;
    let col = col.min(last);
    let visual = snapshot
        .lines
        .get(row)
        .filter(|_| bidi)
        .and_then(visual_line_for_row_if_bidi)
        .map_or(col, |line| line.visual_col_for_logical_col(col));
    // Keep the preedit visible at the margin while the actual grid stays untouched.
    let cells = marked_text_cells_before_utf16(snapshot.width_mode, text, usize::MAX).max(1);
    Some((
        row,
        visual.min(limit.saturating_sub(cells)).max(first),
        limit,
    ))
}

pub fn ime_composition_bounds(
    snapshot: &TerminalSnapshot,
    metrics: &TerminalMetrics,
    text: &str,
    utf16: usize,
    bidi: bool,
) -> Option<Bounds<Pixels>> {
    let (row, start, limit) = composition_position(snapshot, text, bidi)?;
    let caret = marked_text_cells_before_utf16(snapshot.width_mode, text, utf16);
    let visual_col = (start + caret).min(limit - 1);
    let (_, col, _) = input_position(snapshot)?;
    let cell_width = snapshot
        .lines
        .get(row)
        .filter(|_| col < limit)
        .and_then(|row| row.cells.get(col))
        .map(|cell| {
            if cell.ch.is_whitespace() {
                1
            } else if cell.wide {
                2
            } else {
                1
            }
        })
        .unwrap_or(1);

    Some(Bounds::new(
        point(
            px(visual_col as f32 * metrics.cell_width_f32()),
            px(row as f32 * metrics.line_height_f32()),
        ),
        size(
            px(cell_width.min(limit - visual_col) as f32 * metrics.cell_width_f32()),
            metrics.line_height,
        ),
    ))
}
