// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::{
    collections::{BTreeMap, VecDeque},
    ops::Range,
    sync::Arc,
};

use oxideterm_terminal_engine::{
    event::EventListener,
    grid::{Dimensions, Row},
    index::{Column, Line},
    screen::{
        Term,
        cell::{Cell, Flags},
    },
    selection::SelectionType,
};

use crate::{
    TermMode, TerminalCell, TerminalCursorShape, TerminalPalette, TerminalRow, TerminalSearchMatch,
    TerminalSearchRange, TerminalSelectionRange, TerminalSnapshot, convert::append_styled_cells,
};

pub const MAX_LOGICAL_CHAIN_SEGMENTS: usize = 128;
pub const MAX_LOGICAL_VIEWPORT_SEGMENTS: usize = 512;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum LogicalViewportAnchor {
    #[default]
    FollowBottom,
    /// Signed grid line, optionally tracked across scrolls by row identity.
    Physical {
        grid_line: i32,
        source_id: Option<usize>,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LogicalRowKind {
    Unwrapped,
    ActivePhysical,
    PhysicalFallback,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LogicalPhysicalSegment {
    pub grid_line: i32,
    pub source_id: usize,
    pub revision: u64,
    pub logical_start_col: usize,
    pub width: usize,
}

#[derive(Clone, Debug)]
pub struct LogicalDisplayRow {
    pub output_millis: Option<u32>,
    pub segments: Range<usize>,
    pub total_width: usize,
    pub kind: LogicalRowKind,
    /// Logical column of the first painted cell, always zero on active input.
    pub visible_col_start: usize,
    pub cells: Arc<Vec<TerminalCell>>,
    pub first_grid_line: i32,
    pub last_grid_line: i32,
    pub source_id: usize,
    /// Zero-based position from the oldest retained grid row.
    pub absolute_line: usize,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LogicalViewportRequest {
    pub anchor: LogicalViewportAnchor,
    /// Negative steps move toward older output.
    pub logical_row_delta: i32,
    pub viewport_rows: usize,
    pub first_col: usize,
    pub visible_cols: usize,
}

#[derive(Clone, Debug)]
pub struct LogicalViewport {
    pub rows: Vec<LogicalDisplayRow>,
    pub segments: Vec<LogicalPhysicalSegment>,
    pub anchor: LogicalViewportAnchor,
    pub physical_top_line: i32,
    pub physical_bottom_line: i32,
    pub history_size: usize,
    pub screen_lines: usize,
    pub physical_cols: usize,
    pub first_col: usize,
    pub max_logical_cols: usize,
    pub cursor_display_row: Option<usize>,
    pub cursor_display_col: usize,
    pub mouse_cursor: Option<&'static str>,
    pub cursor_shape: TerminalCursorShape,
    pub mode: TermMode,
    /// Inclusive physical coordinates, before horizontal clipping.
    pub selection: Option<TerminalSelectionRange>,
    pub inspected_segments: usize,
    pub images: Vec<crate::TerminalImageSnapshot>,
    visible_cols: usize,
}

struct Span {
    lines: Range<i32>,
    kind: LogicalRowKind,
}

// Keep borrowed rows, not their text. Identity probes, cursor discovery, stepping
// and painting share one budget, even when the same row serves several purposes.
struct Planner<'a, T> {
    term: &'a Term<T>,
    bounds: Range<i32>,
    active: Range<i32>,
    limit: usize,
    seen: BTreeMap<i32, &'a Row<Cell>>,
}

fn wraps(row: &Row<Cell>) -> bool {
    row.last()
        .is_some_and(|c| c.flags.contains(Flags::WRAPLINE))
}

impl<'a, T: EventListener> Planner<'a, T> {
    fn visit(&mut self, line: i32) -> Option<&'a Row<Cell>> {
        if let Some(row) = self.seen.get(&line) {
            return Some(*row);
        }
        if self.seen.len() >= self.limit || !self.bounds.contains(&line) {
            return None;
        }
        let row = &self.term.grid()[Line(line)];
        self.seen.insert(line, row);
        Some(row)
    }

    fn find_active(&mut self) {
        self.visit(self.active.start);
        while self.active.len() < MAX_LOGICAL_CHAIN_SEGMENTS
            && self.visit(self.active.start - 1).is_some_and(wraps)
        {
            self.active.start -= 1;
        }
        while self.active.len() < MAX_LOGICAL_CHAIN_SEGMENTS
            && wraps(self.seen[&(self.active.end - 1)])
            && self.visit(self.active.end).is_some()
        {
            self.active.end += 1;
        }
    }

    fn resolve(&mut self, line: i32, id: Option<usize>) -> i32 {
        let line = line.clamp(self.bounds.start, self.bounds.end - 1);
        let Some(id) = id else { return line };
        // Reserve room for reconstruction even if the original row was evicted.
        let limit = MAX_LOGICAL_VIEWPORT_SEGMENTS - MAX_LOGICAL_CHAIN_SEGMENTS;
        for distance in 0..=256i32 {
            for candidate in [line.saturating_sub(distance), line.saturating_add(distance)] {
                if self.seen.len() >= limit {
                    return line;
                }
                if self
                    .visit(candidate)
                    .is_some_and(|row| row.identity() == id)
                {
                    return candidate;
                }
            }
        }
        line
    }

    fn span(&mut self, line: i32, bounds: Range<i32>) -> Option<Span> {
        self.visit(line)?;
        if self.active.contains(&line) {
            return Some(Span {
                lines: line..line + 1,
                kind: LogicalRowKind::ActivePhysical,
            });
        }

        // First cover the aligned bucket containing the seed. Then extend
        // across its edges only if the whole chain fits. This makes cuts in
        // long runs independent of whether we approached from above or below.
        let size = MAX_LOGICAL_CHAIN_SEGMENTS as i32;
        let base = line - (line - self.bounds.start).rem_euclid(size);
        let bucket = base..base.saturating_add(size);
        let mut lines = line..line + 1;
        let fallback = || Span {
            lines: line..line + 1,
            kind: LogicalRowKind::PhysicalFallback,
        };
        'expand: for region in [bucket.clone(), bounds.clone()] {
            while lines.start > region.start.max(bounds.start) {
                let prev = lines.start - 1;
                if self.active.contains(&prev) {
                    break;
                }
                let Some(row) = self.visit(prev) else {
                    return Some(fallback());
                };
                if !wraps(row) {
                    break;
                }
                if lines.len() == MAX_LOGICAL_CHAIN_SEGMENTS {
                    lines.start = lines.start.max(bucket.start);
                    lines.end = lines.end.min(bucket.end);
                    break 'expand;
                }
                lines.start -= 1;
            }
            while lines.end < region.end.min(bounds.end)
                && !self.active.contains(&lines.end)
                && wraps(self.seen[&(lines.end - 1)])
            {
                if lines.len() == MAX_LOGICAL_CHAIN_SEGMENTS {
                    lines.start = lines.start.max(bucket.start);
                    lines.end = lines.end.min(bucket.end);
                    break 'expand;
                }
                if self.visit(lines.end).is_none() {
                    return Some(fallback());
                }
                lines.end += 1;
            }
        }
        Some(Span {
            lines,
            kind: LogicalRowKind::Unwrapped,
        })
    }

    fn plan(&mut self, request: LogicalViewportRequest) -> VecDeque<Span> {
        let count = request.viewport_rows.min(MAX_LOGICAL_VIEWPORT_SEGMENTS);
        let mut rows = VecDeque::new();
        if count == 0 {
            return rows;
        }
        let mut delta = request.logical_row_delta;
        match request.anchor {
            LogicalViewportAnchor::FollowBottom => {
                // Leave space to step off even a viewport of huge continuations.
                self.limit -= usize::from(count < MAX_LOGICAL_VIEWPORT_SEGMENTS);
                self.prepend(&mut rows, count);
                self.limit = MAX_LOGICAL_VIEWPORT_SEGMENTS;
                delta = delta.min(0);
            }
            LogicalViewportAnchor::Physical {
                grid_line,
                source_id,
            } => {
                let line = self.resolve(grid_line, source_id);
                rows.extend(self.fill_span(line, self.bounds.clone(), count - 1));
            }
        }
        while delta < 0 {
            let Some(top) = rows.front().map(|r| r.lines.start) else {
                break;
            };
            let Some(prev) = self.span(top - 1, self.bounds.start..top) else {
                break;
            };
            rows.push_front(prev);
            rows.truncate(count);
            delta += 1;
        }
        while let Some(last) = rows.back() {
            if delta <= 0 && rows.len() == count {
                break;
            }
            let next = last.lines.end;
            let remaining = count.saturating_sub(rows.len() + 1);
            let Some(span) = self.fill_span(next, next..self.bounds.end, remaining) else {
                break;
            };
            rows.push_back(span);
            if rows.len() > count {
                rows.pop_front();
                delta -= 1;
            }
        }
        if rows.back().is_some_and(|r| r.lines.end == self.bounds.end) {
            self.prepend(&mut rows, count);
        }
        rows
    }

    // Reserve one physical row per outstanding slot. Exhaustion falls
    // back to single rows rather than dropping the rest of the viewport.
    fn fill_span(&mut self, line: i32, bounds: Range<i32>, remaining: usize) -> Option<Span> {
        let limit = self.limit;
        self.limit = limit
            .saturating_sub(remaining)
            .max(self.seen.len() + 1)
            .min(limit);
        let span = self.span(line, bounds);
        self.limit = limit;
        span
    }

    fn prepend(&mut self, rows: &mut VecDeque<Span>, count: usize) {
        while rows.len() < count {
            let end = rows.front().map_or(self.bounds.end, |r| r.lines.start);
            let remaining = count - rows.len() - 1;
            let Some(span) = self.fill_span(end - 1, self.bounds.start..end, remaining) else {
                break;
            };
            rows.push_front(span);
        }
    }
}

pub fn capture_logical_viewport_from_term<T: EventListener>(
    term: &Term<T>,
    palette: &TerminalPalette,
    request: LogicalViewportRequest,
) -> LogicalViewport {
    let history_size = term.grid().history_size();
    let screen_lines = term.screen_lines();
    let physical_cols = term.columns();
    let mode = *term.mode();
    let cursor = term.grid().cursor.point;
    let mut planner = Planner {
        term,
        bounds: -(history_size as i32)..screen_lines as i32,
        active: cursor.line.0..cursor.line.0 + 1,
        limit: MAX_LOGICAL_VIEWPORT_SEGMENTS,
        seen: BTreeMap::new(),
    };
    planner.find_active();
    let spans = planner.plan(request);
    let physical_top_line = spans.front().map_or(0, |s| s.lines.start);
    let physical_bottom_line = spans.back().map_or(-1, |s| s.lines.end - 1);
    // The session supplies already-expanded simple/block selections. Asking
    // Alacritty to expand semantic or line selections can walk all of history.
    let selection = term
        .selection
        .as_ref()
        .filter(|s| matches!(s.ty, SelectionType::Simple | SelectionType::Block))
        .and_then(|_| crate::selection::term_selection(term));
    let mut view = LogicalViewport {
        rows: Vec::with_capacity(spans.len()),
        segments: Vec::new(),
        anchor: LogicalViewportAnchor::FollowBottom,
        physical_top_line,
        physical_bottom_line,
        history_size,
        screen_lines,
        physical_cols,
        first_col: request.first_col,
        max_logical_cols: 0,
        cursor_display_row: None,
        cursor_display_col: cursor.column.0,
        mouse_cursor: term.mouse_cursor(),
        cursor_shape: if mode.intersects(TermMode::SHOW_CURSOR | TermMode::VI) {
            term.cursor_style().shape.into()
        } else {
            TerminalCursorShape::Hidden
        },
        mode,
        selection,
        inspected_segments: planner.seen.len(),
        images: Vec::new(),
        visible_cols: request.visible_cols,
    };
    let blank = Cell::default();
    for span in spans {
        let active = span.kind == LogicalRowKind::ActivePhysical;
        let start = if active { 0 } else { request.first_col };
        let end = if active {
            physical_cols
        } else {
            start.saturating_add(request.visible_cols)
        };
        let first = span.lines.start;
        let last = span.lines.end - 1;
        let mut cells = Vec::new();
        let mut width = 0;
        let segment_start = view.segments.len();
        for line in span.lines {
            let row = planner.seen[&line];
            let len = if wraps(row) {
                let spacer = row
                    .cell(Column(physical_cols - 1))
                    .flags
                    .contains(Flags::LEADING_WIDE_CHAR_SPACER);
                physical_cols - usize::from(!active && spacer)
            } else {
                let populated = row
                    .iter()
                    .take(physical_cols)
                    .rposition(|cell| cell != &blank)
                    .map_or(0, |col| col + 1);
                if line == cursor.line.0 {
                    populated.max(cursor.column.0 + 1)
                } else {
                    populated
                }
            };
            // Active input retains its whole hit target even beyond the
            // last occupied column. Padding does not extend the scroll range.
            let painted = if active { physical_cols } else { len };
            view.segments.push(LogicalPhysicalSegment {
                grid_line: line,
                source_id: row.identity(),
                revision: row.revision(),
                logical_start_col: width,
                width: len,
            });
            let from = start.saturating_sub(width);
            let to = end.saturating_sub(width).min(painted);
            if from < to {
                append_styled_cells(
                    &mut cells,
                    row.iter().skip(from).take(to - from),
                    palette,
                    term.colors(),
                );
            }
            width += len;
        }
        // The converter already emits a blank for a clipped left-hand spacer.
        // A clipped lead on the right must not paint into the adjacent pane.
        if let Some(cell) = cells.last_mut().filter(|cell| cell.wide) {
            *cell = TerminalCell::new(' ', cell.fg, cell.bg, cell.attrs, cell.style_origin);
        }
        if first == cursor.line.0 {
            view.cursor_display_row = Some(view.rows.len());
        }
        view.max_logical_cols = view.max_logical_cols.max(width);
        view.rows.push(LogicalDisplayRow {
            output_millis: planner.seen[&first].output_millis(),
            segments: segment_start..view.segments.len(),
            total_width: width,
            kind: span.kind,
            visible_col_start: start,
            cells: Arc::new(cells),
            first_grid_line: first,
            last_grid_line: last,
            source_id: planner.seen[&first].identity(),
            absolute_line: (first - planner.bounds.start) as usize,
        });
    }
    if physical_bottom_line < planner.bounds.end - 1
        && let Some(top) = view.rows.first()
    {
        view.anchor = LogicalViewportAnchor::Physical {
            grid_line: physical_top_line,
            source_id: Some(top.source_id),
        };
    }
    view
}

pub fn capture_logical_viewport_with_graphics<T: EventListener>(
    term: &Term<T>,
    palette: &TerminalPalette,
    request: LogicalViewportRequest,
    graphics: &crate::TerminalGraphicsState,
) -> LogicalViewport {
    let mut view = capture_logical_viewport_from_term(term, palette, request);
    view.images = graphics.view().images_from(
        i64::from(view.physical_top_line),
        view.segments.len(),
        view.physical_cols,
        term.visible_graphics_page(),
    );
    crate::graphics::resolve_sixel_backgrounds(&mut view.images, palette, term.colors());
    view
}

impl LogicalViewport {
    // Only the snapshot needs the projected strips. Keep pixel owners shared,
    // and do the coordinate work after the session guard has been released.
    fn display_images(&self) -> Vec<crate::TerminalImageSnapshot> {
        let mut images = Vec::with_capacity(self.images.len());
        for image in &self.images {
            let end = image
                .row
                .saturating_add(image.rows.saturating_sub(image.clipped_rows))
                .min(self.segments.len());
            let mut start = image.row;
            while start < end {
                let segment = &self.segments[start];
                let Some((row_index, _)) = self.locate(segment.grid_line) else {
                    break;
                };
                let row = &self.rows[row_index];
                let pinned = row.kind == LogicalRowKind::ActivePhysical;
                let mut next = start + 1;
                // Adjacent unwrapped rows with the same translation need just one draw.
                if row.segments.len() == 1 {
                    while next < end
                        && self.rows.get(row_index + next - start).is_some_and(|r| {
                            r.segments.len() == 1
                                && r.visible_col_start == row.visible_col_start
                                && (r.kind == LogicalRowKind::ActivePhysical) == pinned
                        })
                    {
                        next += 1;
                    }
                }
                let mut strip = image.clone();
                let width = if row.segments.end > start + 1 {
                    segment.width
                } else {
                    self.physical_cols
                };
                if strip.clip_to_cells(start, next, width) {
                    let shift = segment.logical_start_col as i64 - row.visible_col_start as i64;
                    if let Some(k) = &mut strip.kitty {
                        k.column_offset += shift;
                    }
                    if let Some(s) = &mut strip.sixel {
                        s.column_offset += shift;
                    }
                    let origin = row_index + image.row;
                    let hidden = start + image.clipped_rows;
                    strip.row = origin.saturating_sub(hidden);
                    strip.clipped_rows = hidden.saturating_sub(origin);
                    let cols = if pinned {
                        self.physical_cols
                    } else {
                        self.visible_cols
                    };
                    if strip.clip_to_cells(row_index, row_index + next - start, cols) {
                        images.push(strip);
                    }
                }
                start = next;
            }
        }
        images
    }

    pub fn visual_to_physical(
        &self,
        display_row: usize,
        logical_col: usize,
    ) -> Option<(i32, usize)> {
        let row = self.rows.get(display_row)?;
        if row.kind == LogicalRowKind::ActivePhysical {
            return Some((row.first_grid_line, logical_col.min(self.physical_cols - 1)));
        }
        let segments = &self.segments[row.segments.clone()];
        let col = logical_col.min(row.total_width.saturating_sub(1));
        let index = segments.partition_point(|s| s.logical_start_col + s.width <= col);
        let segment = segments.get(index).or_else(|| segments.last())?;
        Some((
            segment.grid_line,
            col.saturating_sub(segment.logical_start_col),
        ))
    }

    fn locate(&self, line: i32) -> Option<(usize, &LogicalPhysicalSegment)> {
        let index = self.rows.partition_point(|row| row.last_grid_line < line);
        let row = self.rows.get(index)?;
        let offset = usize::try_from(line.checked_sub(row.first_grid_line)?).ok()?;
        Some((index, self.segments.get(row.segments.start + offset)?))
    }

    pub fn physical_to_visual(
        &self,
        grid_line: i32,
        physical_col: usize,
    ) -> Option<(usize, usize)> {
        let (index, s) = self.locate(grid_line)?;
        if self.rows[index].kind == LogicalRowKind::ActivePhysical {
            return Some((index, physical_col.min(self.physical_cols - 1)));
        }
        Some((
            index,
            s.logical_start_col + physical_col.min(s.width.saturating_sub(1)),
        ))
    }

    pub fn to_terminal_snapshot(&self, generation: u64) -> TerminalSnapshot {
        let mut lines = Vec::with_capacity(self.rows.len());
        for (index, row) in self.rows.iter().enumerate() {
            let active = row.kind == LogicalRowKind::ActivePhysical;
            let mut line = TerminalRow {
                line_id: 0,
                source_id: row.source_id,
                absolute_line: row.absolute_line as i64,
                wrapped: active
                    && self
                        .rows
                        .get(index + 1)
                        .is_some_and(|next| next.kind == LogicalRowKind::ActivePhysical),
                active_input: active,
                signature: 0,
                timestamp_signature: None,
                hints: Default::default(),
                cells: row.cells.clone(),
            };
            line.refresh_signature();
            line.set_output_millis(row.output_millis);
            lines.push(line);
        }
        TerminalSnapshot {
            generation,
            cols: self.physical_cols,
            rows: self.rows.len(),
            cursor_row: self.cursor_display_row.unwrap_or(usize::MAX),
            cursor_col: self.cursor_display_col,
            mouse_cursor: self.mouse_cursor,
            cursor_shape: self.cursor_shape,
            display_offset: (self.physical_top_line.saturating_neg().max(0) as usize)
                .min(self.history_size),
            scrollback_lines: self.history_size,
            lines: lines.into(),
            row_reuse: None,
            logical_context: Vec::new(),
            images: self.display_images(),
        }
    }

    fn clip(&self, line: i32, cols: Range<usize>) -> Option<TerminalSearchRange> {
        let (index, s) = self.locate(line)?;
        let row = &self.rows[index];
        let width = if row.kind == LogicalRowKind::ActivePhysical {
            self.physical_cols
        } else {
            s.width
        };
        let relative = |col: usize| {
            (s.logical_start_col + col.min(width))
                .saturating_sub(row.visible_col_start)
                .min(row.cells.len())
        };
        let start_col = relative(cols.start);
        let end_col = relative(cols.end);
        (start_col < end_col).then_some(TerminalSearchRange {
            line: index as i32,
            start_col,
            end_col,
        })
    }

    pub fn clipped_search_matches(
        &self,
        matches: &[TerminalSearchMatch],
    ) -> Vec<TerminalSearchMatch> {
        matches
            .iter()
            .filter_map(|hit| self.clipped_search_match(hit))
            .collect()
    }

    /// Keep the source index outside the clipped hit: distinct physical matches
    /// can have identical visible spans after clipping.
    pub fn clipped_search_match(&self, hit: &TerminalSearchMatch) -> Option<TerminalSearchMatch> {
        let mut ranges = smallvec::SmallVec::<[TerminalSearchRange; 1]>::new();
        for range in &hit.ranges {
            let Some(span) = self.clip(range.line, range.start_col..range.end_col) else {
                continue;
            };
            if let Some(prev) = ranges.last_mut()
                && prev.line == span.line
                && prev.end_col >= span.start_col
            {
                prev.end_col = prev.end_col.max(span.end_col);
            } else {
                ranges.push(span);
            }
        }
        let first = ranges.first()?;
        Some(TerminalSearchMatch {
            line: first.line,
            start_col: first.start_col,
            end_col: first.end_col,
            ranges,
        })
    }

    /// Inclusive, slice-relative spans. A physical block can become several
    /// disjoint highlights on the same unwrapped display row.
    pub fn selection_spans_for_display(
        &self,
        selection: Option<TerminalSelectionRange>,
    ) -> Vec<TerminalSelectionRange> {
        let mut result = Vec::<TerminalSelectionRange>::new();
        let Some(sel) = selection else { return result };
        let first = sel.start_line.max(self.physical_top_line);
        let last = sel.end_line.min(self.physical_bottom_line);
        for line in first..=last {
            let start = if sel.is_block || line == sel.start_line {
                sel.start_col
            } else {
                0
            };
            let end = if sel.is_block || line == sel.end_line {
                sel.end_col.saturating_add(1)
            } else {
                self.physical_cols
            };
            let Some(span) = self.clip(line, start..end) else {
                continue;
            };
            if let Some(prev) = result.last_mut()
                && prev.end_line == span.line
                && prev.end_col + 1 == span.start_col
            {
                prev.end_col = span.end_col - 1;
            } else {
                result.push(TerminalSelectionRange {
                    start_line: span.line,
                    end_line: span.line,
                    start_col: span.start_col,
                    end_col: span.end_col - 1,
                    is_block: sel.is_block,
                });
            }
        }
        result
    }

    /// Use selection_spans_for_display for blocks that no longer form a rectangle.
    pub fn map_selection_for_display(
        &self,
        selection: Option<TerminalSelectionRange>,
    ) -> Option<TerminalSelectionRange> {
        let spans = self.selection_spans_for_display(selection);
        let mut range = *spans.first()?;
        for span in &spans[1..] {
            if range.is_block
                && (range.end_line + 1 != span.start_line
                    || range.start_col != span.start_col
                    || range.end_col != span.end_col)
            {
                return None;
            }
            range.end_line = span.end_line;
            range.end_col = span.end_col;
        }
        Some(range)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{TerminalSize, search::search_matches_from_term, selection::set_term_selection};
    use oxideterm_terminal_engine::{TerminalParser, event::VoidListener, screen::Config};

    fn terminal(cols: usize, rows: usize, text: &str) -> Term<VoidListener> {
        let size = TerminalSize {
            cols,
            rows,
            cell_width: 8,
            cell_height: 16,
        };
        let mut term = Term::new(Config::default(), &size, VoidListener);
        TerminalParser::new().advance(&mut term, text.as_bytes());
        term
    }

    fn request(rows: usize, first_col: usize, visible_cols: usize) -> LogicalViewportRequest {
        LogicalViewportRequest {
            anchor: LogicalViewportAnchor::FollowBottom,
            logical_row_delta: 0,
            viewport_rows: rows,
            first_col,
            visible_cols,
        }
    }

    fn capture(term: &Term<VoidListener>, request: LogicalViewportRequest) -> LogicalViewport {
        capture_logical_viewport_from_term(term, &TerminalPalette::default(), request)
    }

    fn text(row: &LogicalDisplayRow) -> String {
        row.cells.iter().map(|cell| cell.ch).collect()
    }

    #[test]
    fn completed_output_slices_across_wraps_without_default_padding() {
        let term = terminal(73, 5, &format!("{}\r\n", "0123456789".repeat(24)));
        let view = capture(&term, request(5, 142, 9));
        assert_eq!(view.rows.len(), 2);
        assert_eq!(view.rows[0].kind, LogicalRowKind::Unwrapped);
        assert_eq!(view.max_logical_cols, 240);
        assert_eq!(text(&view.rows[0]), "234567890");
        let stamp = term.grid()[Line(0)]
            .output_millis()
            .expect("first segment time");
        assert_eq!(
            view.to_terminal_snapshot(1).lines[0].output_millis(),
            Some(stamp)
        );
        assert_eq!(view.rows[0].segments, 0..4);
    }

    #[test]
    fn wide_wrap_padding_is_not_a_column_and_clipped_halves_are_blank() {
        let term = terminal(4, 3, "abc界d\r\n");
        let view = capture(&term, request(2, 2, 4));
        assert_eq!(text(&view.rows[0]), "c界 d");
        assert!(view.rows[0].cells[1].wide);
        assert_eq!(view.visual_to_physical(0, 3), Some((1, 0)));
        for (start, expected) in [(4, " d"), (2, "c ")] {
            let slice = capture(&term, request(2, start, 2));
            assert_eq!(text(&slice.rows[0]), expected);
            assert!(slice.rows[0].cells.iter().all(|cell| !cell.wide));
        }
    }

    #[test]
    fn horizontal_scroll_leaves_active_input_and_cursor_in_physical_columns() {
        let term = terminal(4, 4, "ABCDEFG\r\n$ hello");
        let view = capture(&term, request(3, 3, 4));
        assert_eq!(text(&view.rows[0]), "DEFG");
        assert_eq!(view.rows[0].kind, LogicalRowKind::Unwrapped);
        for (row, expected) in view.rows[1..].iter().zip(["$ he", "llo "]) {
            assert_eq!(row.kind, LogicalRowKind::ActivePhysical);
            assert_eq!(row.visible_col_start, 0);
            assert_eq!(text(row), expected);
        }
        let snapshot = view.to_terminal_snapshot(42);
        assert_eq!((snapshot.cursor_row, snapshot.cursor_col), (2, 3));
        assert!(snapshot.cursor_at(2, 3));
        assert!(snapshot.lines[1].wrapped);
        assert!(!snapshot.lines[0].wrapped);
    }

    #[test]
    fn long_output_uses_bounded_contiguous_continuations() {
        let term = terminal(4, 601, &format!("{}\r\n", "abcd".repeat(600)));
        let mut req = request(8, 510, 2);
        req.anchor = LogicalViewportAnchor::Physical {
            grid_line: 0,
            source_id: None,
        };
        let view = capture(&term, req);
        assert!(view.inspected_segments <= MAX_LOGICAL_VIEWPORT_SEGMENTS);
        assert_eq!(view.rows[0].segments, 0..128);
        assert_eq!(text(&view.rows[0]), "cd");
        assert_eq!(view.rows[1].segments, 128..256);
        assert_eq!(view.rows[2].segments, 256..384);
        assert_eq!(view.rows[3].kind, LogicalRowKind::PhysicalFallback);
        assert_eq!(view.physical_bottom_line, 388);
        for (index, segment) in view.segments.iter().enumerate() {
            assert_eq!(segment.grid_line, index as i32);
        }
        req.viewport_rows = 4;
        req.anchor = LogicalViewportAnchor::Physical {
            grid_line: 193,
            source_id: None,
        };
        assert_eq!(capture(&term, req).physical_top_line, 128);
    }

    #[test]
    fn stepping_skips_five_physical_rows_and_returns_to_bottom() {
        let mut term = terminal(4, 4, "old\r\nabcdefghijklmnopqrs\r\nnew\r\n$");
        let mut req = request(2, 0, 20);
        req.logical_row_delta = -1;
        let older = capture(&term, req);
        assert_eq!(text(&older.rows[0]), "abcdefghijklmnopqrs");
        assert_eq!(older.physical_top_line, -3);
        assert_eq!(older.physical_bottom_line, 2);
        req.anchor = older.anchor;
        req.logical_row_delta = 1;
        let bottom = capture(&term, req);
        assert_eq!(bottom.anchor, LogicalViewportAnchor::FollowBottom);
        assert_eq!(text(&bottom.rows[0]), "new");
        req.anchor = LogicalViewportAnchor::Physical {
            grid_line: 3,
            source_id: None,
        };
        req.logical_row_delta = 0;
        let backfilled = capture(&term, req);
        assert_eq!(backfilled.anchor, LogicalViewportAnchor::FollowBottom);
        assert_eq!(backfilled.physical_top_line, 2);

        TerminalParser::new().advance(&mut term, b"\r\nnext");
        req.anchor = LogicalViewportAnchor::Physical {
            grid_line: 2,
            source_id: Some(bottom.rows[0].source_id),
        };
        let shifted = capture(&term, req);
        assert_eq!(shifted.physical_top_line, 1);
        assert_eq!(shifted.rows[0].source_id, bottom.rows[0].source_id);
    }

    #[test]
    fn physical_selection_and_search_share_slice_coordinates_across_wraps() {
        let mut term = terminal(5, 3, "abcdefghij\r\n");
        set_term_selection(
            &mut term,
            Some(TerminalSelectionRange {
                start_line: 0,
                start_col: 1,
                end_line: 1,
                end_col: 1,
                is_block: false,
            }),
        );
        let view = capture(&term, request(2, 3, 5));
        for (logical, physical) in [(1, (0, 1)), (4, (0, 4)), (5, (1, 0)), (9, (1, 4))] {
            assert_eq!(view.visual_to_physical(0, logical), Some(physical));
            assert_eq!(
                view.physical_to_visual(physical.0, physical.1),
                Some((0, logical))
            );
        }
        assert_eq!(
            view.map_selection_for_display(view.selection),
            Some(TerminalSelectionRange {
                start_line: 0,
                start_col: 0,
                end_line: 0,
                end_col: 3,
                is_block: false,
            })
        );
        let matches = search_matches_from_term(&term, 5, "cdefghi");
        let clipped = view.clipped_search_matches(&matches);
        assert_eq!(
            clipped[0].ranges.as_slice(),
            &[TerminalSearchRange {
                line: 0,
                start_col: 0,
                end_col: 5,
            }]
        );
    }
}
