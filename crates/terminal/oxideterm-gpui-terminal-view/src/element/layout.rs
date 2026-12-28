use std::ops::Range;

use gpui::{Bounds, Pixels, point, px, rgba, size};
use oxideterm_terminal_emulator::{TerminalSearchMatch, TerminalSnapshot};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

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

pub(super) fn marker_top(
    line: i32,
    history: usize,
    viewport_rows: usize,
    track_height: f32,
) -> f32 {
    let last = history.saturating_add(viewport_rows).saturating_sub(1);
    let line = (history as i64 + i64::from(line)).clamp(0, last as i64);
    let height = SEARCH_SCROLLBAR_MARKER_HEIGHT.min(track_height);
    let travel = track_height - height;
    let top = line as f32 / last.max(1) as f32 * travel;
    ((top / height).round() * height).min(travel)
}

pub fn search_scrollbar_markers(
    matches: &[TerminalSearchMatch],
    history: usize,
    viewport_rows: usize,
    track_height: f32,
    selected_match: Option<usize>,
) -> Vec<(f32, bool)> {
    line_markers(
        matches.iter().map(|hit| hit.line),
        history,
        viewport_rows,
        track_height,
        selected_match,
    )
}

pub(super) fn line_markers(
    lines: impl Iterator<Item = i32>,
    history: usize,
    viewport_rows: usize,
    track_height: f32,
    selected_match: Option<usize>,
) -> Vec<(f32, bool)> {
    let total_lines = history.saturating_add(viewport_rows);
    if total_lines == 0 || track_height <= 0.0 {
        return Vec::new();
    }
    let mut positions = std::collections::BTreeMap::new();
    for (index, line) in lines.enumerate() {
        // Positions are non-negative, so bit order is also numeric order.
        let key = marker_top(line, history, viewport_rows, track_height).to_bits();
        *positions.entry(key).or_insert(false) |= selected_match == Some(index);
    }
    positions
        .into_iter()
        .map(|(top, selected)| (f32::from_bits(top), selected))
        .collect()
}

pub fn terminal_horizontal_scrollbar_for_viewport(
    viewport_width: f32,
    max_scroll: f32,
    scroll_offset: f32,
) -> Option<TerminalHorizontalScrollbar> {
    // The caller includes any pre-sliced output overflow in the visual extent.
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
                ranges: Default::default(),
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
                ranges: Default::default(),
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
    let mut rects = Vec::new();
    for row_index in rows {
        if row_index >= snapshot.lines.len() {
            break;
        }
        let line =
            crate::highlight::build_line_with_context(snapshot, row_index..row_index + 1, None);
        for (start, matched) in line.text.match_indices(query) {
            let anchors = line.bytes(start..start + matched.len());
            let (Some(first), Some(last)) = (anchors.first(), anchors.last()) else {
                continue;
            };
            let start_col = first.col;
            let cells = last.col + last.cells - start_col;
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

pub(super) fn search_color(selected: bool) -> gpui::Hsla {
    rgba(if selected { 0xffdd8899 } else { 0xffcc6644 }).into()
}

pub fn visible_search_match_rects(
    matches: &[TerminalSearchMatch],
    display_offset: usize,
    rows: Range<usize>,
    selected_match: Option<usize>,
) -> Vec<TerminalRect> {
    indexed_matches(matches, display_offset, rows, selected_match)
        .map(|(_, rect)| rect)
        .collect()
}

pub(super) fn indexed_matches(
    matches: &[TerminalSearchMatch],
    display_offset: usize,
    rows: Range<usize>,
    selected_match: Option<usize>,
) -> impl Iterator<Item = (usize, TerminalRect)> + '_ {
    matches
        .iter()
        .enumerate()
        .flat_map(move |(index, search_match)| {
            let rows = rows.clone();
            search_match.ranges.iter().filter_map(move |range| {
                let row = (range.line + display_offset as i32).try_into().ok()?;
                if !rows.contains(&row) {
                    return None;
                }

                Some((
                    index,
                    TerminalRect {
                        row,
                        col: range.start_col,
                        cells: range.end_col.saturating_sub(range.start_col),
                        powerline_cutout: None,
                        color: search_color(selected_match == Some(index)),
                    },
                ))
            })
        })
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
pub fn marked_text_cells_before_utf16(text: &str, utf16_offset: usize) -> usize {
    let mut utf16_position = 0;
    let mut cells = 0;
    for grapheme in text.graphemes(true) {
        if utf16_position >= utf16_offset {
            break;
        }
        utf16_position += grapheme.encode_utf16().count();
        cells += grapheme.width();
    }
    cells
}

pub fn ime_cursor_bounds_for_snapshot(
    snapshot: &TerminalSnapshot,
    metrics: &TerminalMetrics,
) -> Option<Bounds<Pixels>> {
    ime_cursor_bounds_with_bidi(snapshot, metrics, true)
}

pub fn ime_cursor_bounds_with_bidi(
    snapshot: &TerminalSnapshot,
    metrics: &TerminalMetrics,
    bidi: bool,
) -> Option<Bounds<Pixels>> {
    if snapshot.cursor_row >= snapshot.rows || snapshot.cursor_col >= snapshot.cols {
        return None;
    }
    let row = snapshot.lines.get(snapshot.cursor_row)?;
    let (col, cells) = super::terminal_visual_cursor_cell(row, snapshot.cursor_col, bidi);
    Some(cursor_bounds(snapshot.cursor_row, col, cells, metrics))
}

pub(super) fn cursor_bounds(
    row: usize,
    col: usize,
    cells: usize,
    metrics: &TerminalMetrics,
) -> Bounds<Pixels> {
    Bounds::new(
        point(
            px(col as f32 * metrics.cell_width_f32()),
            px(row as f32 * metrics.line_height_f32()),
        ),
        size(
            px(cells as f32 * metrics.cell_width_f32()),
            metrics.line_height,
        ),
    )
}
