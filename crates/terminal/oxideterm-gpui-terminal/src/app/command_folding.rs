use super::*;
use gpui::{AnyElement, MouseButton, div, prelude::*, rgb, rgba};
use oxideterm_gpui_ui::motion::{
    MotionDuration, duration, ease_out_cubic, exit_settle_duration, fade, fade_in,
};
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::time::{Duration, Instant};

#[derive(Clone, PartialEq, Eq)]
struct FoldedOutput {
    command_id: String,
    lines: Range<usize>,
}

struct ExpandFoldHighlight {
    command_id: String,
    generation: u64,
}

#[derive(Clone, Copy)]
struct FoldMarkerRotation {
    started_at: Instant,
    from: f32,
    to: f32,
    duration: Duration,
}

impl FoldMarkerRotation {
    fn progress_at(self, now: Instant) -> f32 {
        let total = self.duration.as_secs_f32();
        if total <= 0.0 {
            return self.to;
        }
        let elapsed = now.saturating_duration_since(self.started_at).as_secs_f32();
        let t = ease_out_cubic((elapsed / total).clamp(0.0, 1.0));
        self.from + (self.to - self.from) * t
    }

    fn is_finished(self, now: Instant) -> bool {
        self.duration.is_zero() || now.saturating_duration_since(self.started_at) >= self.duration
    }
}

struct FoldedMatches {
    source: std::sync::Weak<[TerminalSearchMatch]>,
    history: usize,
    hits: Arc<[TerminalSearchMatch]>,
}

#[derive(Default)]
pub(super) struct CommandFolding {
    search: Option<Box<FoldedMatches>>,
    // Pane-local presentation state; the emulator, recording and copied output stay intact.
    collapsed: HashSet<String>,
    ranges: Vec<FoldedOutput>,
    valid_line_counts: Range<usize>,
    snapshot: Option<TerminalSnapshot>,
    fold_epochs: HashMap<String, u64>,
    next_epoch: u64,
    expand_highlight: Option<ExpandFoldHighlight>,
    marker_rotations: HashMap<String, FoldMarkerRotation>,
}

impl CommandFolding {
    pub(super) fn release_snapshot(&mut self) {
        self.snapshot = None;
        self.search = None;
    }

    pub(super) fn snapshot(&self) -> Option<&TerminalSnapshot> {
        self.snapshot.as_ref()
    }

    pub(super) fn visible_line(&self, physical: usize) -> usize {
        let mut removed = 0;
        for fold in &self.ranges {
            if physical <= fold.lines.start {
                break;
            }
            removed += physical.min(fold.lines.end - 1) - fold.lines.start;
        }
        physical.saturating_sub(removed)
    }

    fn physical_line(&self, visible: usize) -> usize {
        let mut physical = visible;
        for fold in &self.ranges {
            if physical <= fold.lines.start {
                break;
            }
            physical += fold.lines.len() - 1;
        }
        physical
    }

    fn history(&self, snapshot: &TerminalSnapshot) -> usize {
        self.visible_line(snapshot.scrollback_lines + snapshot.rows)
            .saturating_sub(snapshot.rows)
    }

    pub(super) fn offset(&self, snapshot: &TerminalSnapshot) -> usize {
        self.history(snapshot).saturating_sub(
            self.visible_line(
                snapshot
                    .scrollback_lines
                    .saturating_sub(snapshot.display_offset),
            ),
        )
    }
}

impl TerminalPane {
    pub(super) fn collapsed_command_ids(&self) -> HashSet<String> {
        self.command_folding.collapsed.clone()
    }

    pub(super) fn advance_command_fold_animations(&mut self, now: Instant) -> bool {
        self.command_folding
            .marker_rotations
            .retain(|_, rotation| !rotation.is_finished(now));
        !self.command_folding.marker_rotations.is_empty()
    }

    pub(super) fn command_fold_marker_rotations(&self, now: Instant) -> HashMap<String, f32> {
        self.command_folding
            .marker_rotations
            .iter()
            .map(|(id, rotation)| (id.clone(), rotation.progress_at(now)))
            .collect()
    }

    pub(super) fn command_gutter_contains(&self, position: Point<Pixels>) -> bool {
        let Some(bounds) = self.bounds.filter(|bounds| bounds.contains(&position)) else {
            return false;
        };
        let left = self.timestamp_gutter_width() - f32::from(self.pinned_horizontal_offset());
        let x = f32::from(position.x - bounds.origin.x) - TERMINAL_CONTENT_PADDING;
        let y = f32::from(position.y - bounds.origin.y) - TERMINAL_CONTENT_PADDING;
        x >= left
            && x < left + self.command_mark_gutter_width()
            && y >= 0.0
            && y < self.snapshot.rows as f32 * self.metrics.line_height_f32()
    }

    fn command_gutter_visible_rows(
        &self,
        mark: &TerminalCommandMark,
        top: usize,
    ) -> Option<(usize, usize)> {
        self.foldable_output(mark)?;
        let visible_start = self.command_folding.visible_line(mark.start_line);
        let end_line = self.selectable_command_mark_end_line(mark);
        let visible_end = self
            .command_folding
            .visible_line(end_line)
            .max(visible_start);
        let viewport_end = top.saturating_add(self.snapshot.rows);
        if visible_end < top || visible_start > viewport_end {
            return None;
        }
        let start_row = visible_start.saturating_sub(top);
        let end_row = visible_end.min(viewport_end).saturating_sub(top);
        Some((start_row, end_row))
    }

    pub(super) fn render_command_gutter_controls(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        if !self.preferences.command_folding_enabled
            || !self.command_actions_available(self.render_mode)
        {
            return Vec::new();
        }
        let offset = self.smooth_scroll_display_offset();
        let base = offset.ceil() as usize;
        let top = self.visible_scroll_history().saturating_sub(base);
        let line_height = self.metrics.line_height_f32();
        let y_offset = (offset - base as f32) * line_height;
        let gutter_width = self.command_mark_gutter_width();
        self.command_marks
            .iter()
            .filter_map(|mark| {
                let (start_row, end_row) = self.command_gutter_visible_rows(mark, top)?;
                let row_count = end_row - start_row + 1;
                let id = mark.command_id.clone();
                Some(
                    div()
                        .absolute()
                        .left(px(TERMINAL_CONTENT_PADDING + self.timestamp_gutter_width()
                            - f32::from(self.pinned_horizontal_offset())))
                        .top(px(y_offset + start_row as f32 * line_height))
                        .w(px(gutter_width))
                        .h(px(row_count as f32 * line_height))
                        .cursor_pointer()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, window, cx| {
                                window.prevent_default();
                                cx.stop_propagation();
                                window.focus(&this.focus_handle, cx);
                                this.toggle_command_fold(&id, cx);
                            }),
                        )
                        .on_mouse_up(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .into_any_element(),
                )
            })
            .collect()
    }

    pub(super) fn command_actions_available(&self, mode: TermMode) -> bool {
        !self.command_reflow_pending
            && self.last_pty_resize.is_none_or(|(cols, rows, _, _)| {
                (self.snapshot.cols, self.snapshot.rows) == (cols, rows)
            })
            && command_mark_ui_available(true, mode)
    }

    fn foldable_output(&self, mark: &TerminalCommandMark) -> Option<Range<usize>> {
        if self.long_line_view_enabled()
            || !self.preferences.command_folding_enabled
            || !self.command_actions_available(self.render_mode)
        {
            return None;
        }
        crate::terminal_view::command_mark_foldable_range(
            mark,
            self.snapshot.scrollback_lines + self.snapshot.rows,
        )
    }

    pub(super) fn command_fold_action(&self, id: &str) -> Option<String> {
        let mark = self
            .command_marks
            .iter()
            .find(|mark| mark.command_id == id)?;
        self.foldable_output(mark)?;
        let labels = &self.preferences.command_selection_labels;
        Some(if self.command_folding.collapsed.contains(id) {
            labels.expand_output.clone()
        } else {
            labels.collapse_output.clone()
        })
    }

    pub(super) fn command_marks_changed(&mut self) {
        self.command_marks_render_cache_dirty = true;
        self.command_folding.valid_line_counts = 0..0;
    }

    fn rebuild_fold_ranges(&mut self, total: usize) -> bool {
        let folding = &mut self.command_folding;
        let mut retained = HashSet::with_capacity(folding.collapsed.len());
        let mut ranges = Vec::with_capacity(folding.collapsed.len());
        // Scrolling and appending lines cannot change eligibility until an output
        // boundary crosses the end of the buffer. Zero denotes unavailable actions.
        let mut valid = 0..usize::MAX;
        for mark in &self.command_marks {
            if mark.stale
                || mark.command_line_clipped
                || !folding.collapsed.contains(&mark.command_id)
            {
                continue;
            }
            retained.insert(mark.command_id.as_str());
            let Some(lines) = crate::terminal_view::command_mark_foldable_range(mark, usize::MAX)
            else {
                continue;
            };
            if lines.end > total {
                valid.end = valid.end.min(lines.end);
                continue;
            }
            valid.start = valid.start.max(lines.end);
            ranges.push(FoldedOutput {
                command_id: mark.command_id.clone(),
                lines,
            });
        }
        folding.valid_line_counts = valid;
        folding
            .collapsed
            .retain(|id| retained.contains(id.as_str()));
        folding
            .fold_epochs
            .retain(|id, _| folding.collapsed.contains(id));

        ranges.sort_by_key(|fold| (fold.lines.start, std::cmp::Reverse(fold.lines.end)));
        let mut end = 0;
        ranges.retain(|fold| {
            if fold.lines.start < end {
                return false;
            }
            end = fold.lines.end;
            true
        });
        if folding.ranges == ranges {
            return false;
        }
        folding.ranges = ranges;
        folding.search = None;
        self.smooth_scroll_snapshot_cache = None;
        self.command_marks_render_cache_dirty = true;
        true
    }

    pub(super) fn refresh_command_folding(&mut self) {
        if !self.preferences.command_folding_enabled {
            return;
        }
        if self.command_reflow_pending
            || self.long_line_view_enabled()
            || self.command_folding.collapsed.is_empty()
        {
            if !self.command_folding.ranges.is_empty() {
                self.smooth_scroll_snapshot_cache = None;
                self.command_marks_render_cache_dirty = true;
            }
            self.command_folding.valid_line_counts = 0..0;
            self.command_folding.ranges.clear();
            self.command_folding.release_snapshot();
            return;
        }
        let total = if self.command_actions_available(self.render_mode) {
            self.snapshot.scrollback_lines + self.snapshot.rows
        } else {
            0
        };
        let changed = !self.command_folding.valid_line_counts.contains(&total)
            && self.rebuild_fold_ranges(total);
        if !changed
            && self
                .command_folding
                .snapshot
                .as_ref()
                .is_some_and(|snapshot| snapshot.generation == self.snapshot.generation)
        {
            return;
        }
        self.command_folding.snapshot = if self.command_folding.ranges.is_empty() {
            None
        } else {
            self.folded_snapshot(
                self.command_folding.offset(&self.snapshot),
                self.snapshot.rows,
            )
        };
        if !self.command_folding.ranges.is_empty() && self.command_folding.snapshot.is_none() {
            // A background parser moved the buffer during segment reads. Render the
            // coherent original frame and refresh, rather than hiding unrelated rows.
            self.command_folding.search = None;
            self.command_folding.ranges.clear();
            self.command_folding.valid_line_counts = 0..0;
            self.command_marks_render_cache_dirty = true;
            self.snapshot_dirty = true;
        }
    }

    pub(super) fn displayed_snapshot(&self) -> &TerminalSnapshot {
        if self.long_line_view_active() {
            return self
                .long_line_view
                .snapshot
                .as_ref()
                .unwrap_or(&self.snapshot);
        }
        self.command_folding
            .snapshot
            .as_ref()
            .unwrap_or(&self.snapshot)
    }

    pub(super) fn folding_active(&self) -> bool {
        !self.command_folding.ranges.is_empty()
    }

    pub(super) fn visible_scroll_history(&self) -> usize {
        self.command_folding.history(&self.snapshot)
    }

    pub(super) fn visible_scroll_offset(&self) -> usize {
        self.command_folding.offset(&self.snapshot)
    }

    pub(super) fn physical_scroll_offset(&self, visible_offset: usize) -> usize {
        if visible_offset == 0 {
            return 0;
        }
        let top = self.visible_scroll_history().saturating_sub(visible_offset);
        self.snapshot
            .scrollback_lines
            .saturating_sub(self.command_folding.physical_line(top))
    }

    pub(super) fn folded_snapshot(
        &mut self,
        offset: usize,
        rows: usize,
    ) -> Option<TerminalSnapshot> {
        let map = &self.command_folding;
        let history = map.history(&self.snapshot);
        let offset = offset.min(history);
        let top = history - offset;
        let total = self.snapshot.scrollback_lines + self.snapshot.rows;
        let mut result = self.snapshot.clone();
        result.lines.clear();
        result.row_reuse = None;
        result.logical_context.clear();
        result.images.clear();
        result.scrollback_lines = history;
        result.display_offset = offset;
        let cursor = self.absolute_cursor_line();
        result.cursor_row = map
            .visible_line(cursor)
            .checked_sub(top)
            .unwrap_or(usize::MAX);
        let mut visible = top;
        while result.lines.len() < rows {
            let physical = map.physical_line(visible);
            if physical >= total {
                break;
            }
            if map.ranges.iter().any(|fold| fold.lines.start == physical) {
                let mut row = self
                    .snapshot
                    .lines
                    .first()
                    .cloned()
                    .expect("terminal has rows");
                row.cells = Arc::new(Vec::new());
                row.line_id = 0;
                row.source_id = 0;
                row.wrapped = false;
                row.active_input = false;
                row.absolute_line = visible as i64 - history as i64;
                row.refresh_signature();
                result.lines.push(row);
                visible += 1;
                continue;
            }
            let next_fold = map
                .ranges
                .iter()
                .find(|fold| fold.lines.start > physical)
                .map_or(total, |fold| fold.lines.start);
            let count = (next_fold - physical).min(rows - result.lines.len());
            // Read contiguous visible segments only, never materialize hidden scrollback.
            let raw_top = self
                .snapshot
                .scrollback_lines
                .saturating_sub(self.snapshot.display_offset);
            let segment =
                if physical >= raw_top && physical + count <= raw_top + self.snapshot.lines.len() {
                    self.snapshot.clone()
                } else {
                    let display_offset = self.snapshot.scrollback_lines.saturating_sub(physical);
                    let skip = physical.saturating_sub(self.snapshot.scrollback_lines);
                    self.try_render_session()?.snapshot_with_display_offset(
                        display_offset,
                        skip + count,
                        Some(&self.snapshot),
                    )
                };
            let segment_top = segment
                .scrollback_lines
                .saturating_sub(segment.display_offset);
            if segment.scrollback_lines != self.snapshot.scrollback_lines
                || segment.cols != self.snapshot.cols
            {
                return None;
            }
            let skip = physical.saturating_sub(segment_top);
            for image in segment.images {
                let first = segment_top + image.row;
                let last = first + image.rows;
                if first >= physical
                    && first < physical + count
                    && !map
                        .ranges
                        .iter()
                        .any(|fold| first < fold.lines.end && last > fold.lines.start)
                {
                    let mut image = image;
                    image.row = map.visible_line(first).saturating_sub(top);
                    result.images.push(image);
                }
            }
            for context in &segment.logical_context {
                let rows = context
                    .rows
                    .iter()
                    .filter(|mapped| {
                        segment
                            .lines
                            .iter()
                            .skip(skip)
                            .take(count)
                            .any(|row| row.source_id == mapped.source_id)
                    })
                    .cloned()
                    .collect::<Vec<_>>();
                if !rows.is_empty() {
                    result.logical_context.push(Arc::new(
                        oxideterm_terminal::TerminalLogicalContext {
                            text: context.text.clone(),
                            signature: context.signature,
                            mapping_signature:
                                oxideterm_terminal::TerminalLogicalContextRow::mapping_signature(
                                    &rows,
                                ),
                            cols: context.cols,
                            start_line: map.visible_line(context.start_line),
                            end_line: map.visible_line(context.end_line),
                            active_input: context.active_input,
                            start_at_history_boundary: context.start_at_history_boundary,
                            rows,
                        },
                    ));
                }
            }
            let before = result.lines.len();
            result
                .lines
                .extend(segment.lines.iter().skip(skip).take(count).cloned());
            let added = result.lines.len() - before;
            if added == 0 {
                break;
            }
            visible += added;
        }
        if let Some(previous) = &self.command_folding.snapshot {
            reconcile_snapshot_line_ids_from_sources(
                &mut result,
                &[previous, &self.snapshot],
                &mut self.next_snapshot_line_id,
            );
        } else {
            reconcile_snapshot_line_ids_from_sources(
                &mut result,
                &[&self.snapshot],
                &mut self.next_snapshot_line_id,
            );
        }
        Some(result)
    }

    pub(super) fn displayed_absolute_line(&self, row: usize) -> usize {
        if let Some(line) = self.logical_viewport().and_then(|view| view.rows.get(row)) {
            return line.absolute_line;
        }
        let snapshot = self.displayed_snapshot();
        self.command_folding.physical_line(
            snapshot
                .scrollback_lines
                .saturating_sub(snapshot.display_offset)
                + row,
        )
    }

    pub(super) fn physical_grid_point(&self, point: TerminalPoint) -> Option<TerminalGridPoint> {
        if let Some(view) = self.logical_viewport() {
            let row = view.rows.get(point.row)?;
            let (line, col) =
                view.visual_to_physical(point.row, row.visible_col_start + point.col)?;
            return Some(TerminalGridPoint { line, col });
        }
        (point.row
            < self
                .displayed_snapshot()
                .lines
                .len()
                .min(self.snapshot.rows))
        .then(|| TerminalGridPoint {
            line: self.displayed_absolute_line(point.row) as i32
                - self.snapshot.scrollback_lines as i32,
            col: point.col,
        })
    }

    pub(super) fn physical_terminal_point(&self, point: TerminalPoint) -> Option<TerminalPoint> {
        let grid = self.physical_grid_point(point)?;
        let row = grid.line as i64 + self.snapshot.display_offset as i64;
        Some(TerminalPoint {
            row: usize::try_from(row).ok()?,
            col: grid.col,
        })
    }

    pub(super) fn physical_selection(&self, mut selection: TerminalSelection) -> TerminalSelection {
        let history = self.visible_scroll_history() as i64;
        if let Some(view) = self.logical_viewport() {
            let offset = self.displayed_snapshot().display_offset as i32;
            let lines = selection.mode == TerminalSelectionMode::Lines;
            for (point, is_end) in [(&mut selection.anchor, false), (&mut selection.head, true)] {
                let row = (point.line + offset) as usize;
                let Some(display) = view.rows.get(row) else {
                    continue;
                };
                let col = match (lines, is_end) {
                    (true, false) => 0,
                    (true, true) => display.total_width.saturating_sub(1),
                    _ => display.visible_col_start + point.col,
                };
                if let Some((line, col)) = view.visual_to_physical(row, col) {
                    *point = TerminalGridPoint { line, col };
                }
            }
            return selection;
        }
        for point in [&mut selection.anchor, &mut selection.head] {
            let visible = (history + i64::from(point.line)).max(0) as usize;
            point.line = self.command_folding.physical_line(visible) as i32
                - self.snapshot.scrollback_lines as i32;
        }
        selection
    }

    pub(super) fn displayed_selection(&self) -> Option<TerminalSelection> {
        let mut selection = self.selection?;
        for point in [&mut selection.anchor, &mut selection.head] {
            point.line = self.displayed_grid_line(point.line);
        }
        Some(selection)
    }

    fn displayed_grid_line(&self, line: i32) -> i32 {
        let physical = (self.snapshot.scrollback_lines as i64 + i64::from(line)).max(0) as usize;
        self.command_folding.visible_line(physical) as i32 - self.visible_scroll_history() as i32
    }

    pub(super) fn displayed_search_matches(
        &mut self,
        matches: Arc<[TerminalSearchMatch]>,
    ) -> Arc<[TerminalSearchMatch]> {
        if !self.folding_active() || matches.is_empty() {
            self.command_folding.search = None;
            return matches;
        }
        let history = self.snapshot.scrollback_lines;
        if let Some(cache) = &self.command_folding.search
            && cache.history == history
            && std::ptr::eq(cache.source.as_ptr(), Arc::as_ptr(&matches))
        {
            return cache.hits.clone();
        }
        let hits: Arc<[TerminalSearchMatch]> = matches
            .iter()
            .cloned()
            .map(|mut found| {
                found.ranges.retain(|range| {
                    let physical = (self.snapshot.scrollback_lines as i64 + i64::from(range.line))
                        .max(0) as usize;
                    !self
                        .command_folding
                        .ranges
                        .iter()
                        .any(|fold| fold.lines.contains(&physical))
                });
                for range in &mut found.ranges {
                    range.line = self.displayed_grid_line(range.line);
                }
                found.line = self.displayed_grid_line(found.line);
                found
            })
            .collect();
        self.command_folding.search = Some(Box::new(FoldedMatches {
            source: Arc::downgrade(&matches),
            history,
            hits: hits.clone(),
        }));
        hits
    }

    pub(super) fn displayed_command_mark(
        &self,
        mut mark: TerminalCommandMark,
    ) -> TerminalCommandMark {
        let map = &self.command_folding;
        mark.start_line = map.visible_line(mark.start_line);
        mark.command_line = map.visible_line(mark.command_line);
        mark.end_line = mark.end_line.map(|line| map.visible_line(line));
        for position in [&mut mark.output_start, &mut mark.output_end]
            .into_iter()
            .flatten()
        {
            position.line = map.visible_line(position.line);
        }
        mark
    }

    pub(super) fn toggle_command_fold(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.command_fold_action(id).is_none() {
            return;
        }
        self.memory_stats_dirty = true;
        let mut anchor = self.displayed_absolute_line(0);
        let now = Instant::now();
        let was_collapsed = self.command_folding.collapsed.contains(id);
        self.command_folding.valid_line_counts = 0..0;
        let current_rotation = self
            .command_folding
            .marker_rotations
            .get(id)
            .map(|rotation| rotation.progress_at(now))
            .unwrap_or(if was_collapsed { 1.0 } else { 0.0 });
        self.command_folding.next_epoch = self.command_folding.next_epoch.wrapping_add(1);
        let epoch = self.command_folding.next_epoch;
        let collapsed_now = !was_collapsed;
        if collapsed_now
            && let Some(mark) = self.command_marks.iter().find(|mark| mark.command_id == id)
            && anchor > mark.start_line
            && anchor <= self.selectable_command_mark_end_line(mark)
        {
            // When collapsing from the middle or bottom of a long output whose header
            // scrolled off-screen, anchor to the command header so it stays visible.
            anchor = mark.start_line;
        }
        if collapsed_now {
            self.command_folding.collapsed.insert(id.to_owned());
            self.command_folding
                .fold_epochs
                .insert(id.to_owned(), epoch);
            if self
                .command_folding
                .expand_highlight
                .as_ref()
                .is_some_and(|highlight| highlight.command_id == id)
            {
                self.command_folding.expand_highlight = None;
            }
        } else {
            self.command_folding.collapsed.remove(id);
            self.command_folding.fold_epochs.remove(id);
            if self.theme.tokens.motion.enabled {
                self.command_folding.expand_highlight = Some(ExpandFoldHighlight {
                    command_id: id.to_owned(),
                    generation: epoch,
                });
                let delay = exit_settle_duration(&self.theme.tokens, MotionDuration::Control);
                cx.spawn(async move |weak, cx| {
                    cx.background_executor().timer(delay).await;
                    let _ = weak.update(cx, |this, cx| {
                        if this
                            .command_folding
                            .expand_highlight
                            .as_ref()
                            .is_some_and(|highlight| highlight.generation == epoch)
                        {
                            this.command_folding.expand_highlight = None;
                            cx.notify();
                        }
                    });
                })
                .detach();
            } else {
                self.command_folding.expand_highlight = None;
            }
        }
        if self.theme.tokens.motion.enabled && self.theme.tokens.motion.spatial_enabled {
            let marker_duration = duration(&self.theme.tokens, MotionDuration::Micro);
            if !marker_duration.is_zero() {
                self.command_folding.marker_rotations.insert(
                    id.to_owned(),
                    FoldMarkerRotation {
                        started_at: now,
                        from: current_rotation,
                        to: if collapsed_now { 1.0 } else { 0.0 },
                        duration: marker_duration,
                    },
                );
            } else {
                self.command_folding.marker_rotations.remove(id);
            }
        } else {
            self.command_folding.marker_rotations.remove(id);
        }
        self.clear_smooth_scroll_remainder();
        self.clear_terminal_interactions(cx);
        self.set_selection(None);
        self.refresh_command_folding();
        let top = self
            .command_folding
            .visible_line(anchor)
            .min(self.visible_scroll_history());
        let offset = self.physical_scroll_offset(self.visible_scroll_history() - top);
        let snapshot = {
            let mut terminal = self.terminal.lock();
            terminal.scroll_to_display_offset(offset);
            terminal.snapshot_consuming_damage()
        };
        self.snapshot = self.stamp_snapshot(snapshot);
        self.refresh_command_folding();
        cx.notify();
    }

    pub(super) fn expand_folds_for_search(&mut self, found: &TerminalSearchMatch) {
        let history = self.snapshot.scrollback_lines as i64;
        let line = (history + i64::from(found.line)).max(0) as usize;
        let folding = &mut self.command_folding;
        for fold in &folding.ranges {
            if fold.lines.contains(&line)
                || found.ranges.iter().any(|range| {
                    fold.lines
                        .contains(&((history + i64::from(range.line)).max(0) as usize))
                })
            {
                folding.collapsed.remove(&fold.command_id);
                folding.fold_epochs.remove(&fold.command_id);
                folding.valid_line_counts = 0..0;
            }
        }
        self.refresh_command_folding();
    }

    pub(super) fn render_fold_summaries(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let snapshot = self.displayed_snapshot();
        let offset = self.smooth_scroll_display_offset();
        let base_offset = offset.ceil() as usize;
        let top = snapshot.scrollback_lines.saturating_sub(base_offset);
        let y_offset = (offset - base_offset as f32) * self.metrics.line_height_f32();
        let line_height = self.metrics.line_height_f32();
        let tokens = &self.theme.tokens;
        let left_px =
            self.terminal_content_padding_x() - f32::from(self.horizontal_scroll_offset_px);
        let mut elements: Vec<AnyElement> = self
            .command_folding
            .ranges
            .iter()
            .filter_map(|fold| {
                let row = self
                    .command_folding
                    .visible_line(fold.lines.start)
                    .checked_sub(top)?;
                if row > snapshot.rows {
                    return None;
                }
                let id = fold.command_id.clone();
                let epoch = self
                    .command_folding
                    .fold_epochs
                    .get(&id)
                    .copied()
                    .unwrap_or(0);
                let labels = &self.preferences.command_selection_labels;
                let mut label = self.preferences.i18n.t_count(
                    "terminal.command_selection.folded_output",
                    fold.lines.len() as u64,
                );
                let failure = self
                    .command_marks
                    .iter()
                    .find(|mark| mark.command_id == id)
                    .and_then(|mark| mark.exit_code)
                    .filter(|code| *code != 0);
                if let Some(code) = failure {
                    label.push_str(" · ");
                    label.push_str(
                        &labels
                            .folded_exit_code
                            .replace("{{code}}", &code.to_string()),
                    );
                }
                let text_color = rgb(if failure.is_some() {
                    tokens.ui.error
                } else {
                    tokens.ui.text_muted
                });
                let hover_color = rgb(if failure.is_some() {
                    tokens.ui.error
                } else {
                    tokens.ui.text_secondary
                });
                let summary_id = SharedString::from(format!("terminal-fold-summary-{epoch}-{id}"));
                let summary = div()
                    .h(self.metrics.line_height)
                    .line_height(self.metrics.line_height)
                    .text_size(self.metrics.font_size)
                    .text_color(text_color)
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .cursor_pointer()
                    .hover(move |style| style.text_color(hover_color))
                    .child(label)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, window, cx| {
                            window.prevent_default();
                            cx.stop_propagation();
                            this.toggle_command_fold(&id, cx);
                        }),
                    );
                let y = y_offset + row as f32 * line_height;
                Some(
                    div()
                        .absolute()
                        .left(px(left_px))
                        .right_0()
                        .top(px(y))
                        .h(self.metrics.line_height)
                        .child(fade_in(tokens, summary_id, summary, MotionDuration::Micro))
                        .into_any_element(),
                )
            })
            .collect();

        if let Some(highlight) = &self.command_folding.expand_highlight
            && let Some(mark) = self
                .command_marks
                .iter()
                .find(|mark| mark.command_id == highlight.command_id)
            && let Some(range) = self.foldable_output(mark)
        {
            let visible_start = self.command_folding.visible_line(range.start);
            let visible_end = self.command_folding.visible_line(range.end - 1);
            let viewport_end = top.saturating_add(snapshot.rows.saturating_sub(1));
            if visible_end >= top && visible_start <= viewport_end {
                let start_row = visible_start.max(top) - top;
                let end_row = visible_end.min(viewport_end) - top;
                let band_top = y_offset + start_row as f32 * line_height;
                let band_height = (end_row - start_row + 1) as f32 * line_height;
                let band = div()
                    .size_full()
                    .rounded(px(tokens.radii.sm.max(2.0)))
                    .bg(rgba((tokens.ui.accent << 8) | 0x16));
                elements.push(
                    div()
                        .absolute()
                        .left(px(left_px))
                        .right_0()
                        .top(px(band_top))
                        .h(px(band_height))
                        .child(fade(
                            tokens,
                            SharedString::from(format!(
                                "terminal-fold-expand-{}",
                                highlight.generation
                            )),
                            band,
                            MotionDuration::Control,
                            false,
                        ))
                        .into_any_element(),
                );
            }
        }

        elements
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use gpui::TestAppContext;
    use oxideterm_terminal::{
        TerminalCommandMarkClosedBy, TerminalCommandMarkConfidence,
        TerminalCommandMarkDetectionSource, TerminalCommandPosition,
    };

    pub(in crate::app) fn foldable_mark(id: &str) -> TerminalCommandMark {
        TerminalCommandMark {
            command_id: id.to_string(),
            command: Some("ls -la".to_string()),
            start_line: 0,
            command_line: 0,
            command_line_clipped: false,
            output_start: Some(TerminalCommandPosition { line: 1, column: 0 }),
            output_end: Some(TerminalCommandPosition { line: 4, column: 0 }),
            end_line: Some(4),
            is_closed: true,
            closed_by: Some(TerminalCommandMarkClosedBy::ShellIntegration),
            exit_code: Some(0),
            duration_ms: Some(12),
            detection_source: TerminalCommandMarkDetectionSource::ShellIntegration,
            submitted_by: None,
            confidence: TerminalCommandMarkConfidence::High,
            output_confidence: TerminalCommandMarkConfidence::High,
            stale: false,
            started_at: 1,
            finished_at: Some(2),
        }
    }

    #[gpui::test]
    fn toggle_command_fold_tracks_epochs_and_motion_gated_expand_highlight(
        cx: &mut TestAppContext,
    ) {
        let (pane, cx) = cx.add_window_view(|window, cx| {
            TerminalPane::new_recording_playback(
                80,
                10,
                TerminalUiPreferences {
                    command_folding_enabled: true,
                    ..Default::default()
                },
                window,
                cx,
            )
            .expect("test terminal pane")
        });

        pane.update(cx, |pane, cx| {
            pane.command_marks.push(foldable_mark("cmd-1"));
            pane.theme.tokens.motion.enabled = true;

            pane.toggle_command_fold("cmd-1", cx);
            assert!(pane.command_folding.collapsed.contains("cmd-1"));
            assert_eq!(pane.command_folding.fold_epochs.get("cmd-1"), Some(&1));
            assert!(pane.command_folding.expand_highlight.is_none());
            assert!(pane.command_folding.marker_rotations.contains_key("cmd-1"));
            assert_eq!(
                pane.command_folding.marker_rotations["cmd-1"].to, 1.0,
                "collapsing rotates square 0 -> 45deg"
            );

            // A corrected boundary can arrive without a new screen generation.
            let mut corrected = foldable_mark("cmd-1");
            corrected.output_end = Some(TerminalCommandPosition { line: 6, column: 0 });
            corrected.end_line = Some(6);
            pane.handle_terminal_event(
                TerminalEvent::CommandMark(TerminalCommandMarkEvent::Closed(corrected)),
                cx,
            );
            pane.refresh_command_folding();
            assert_eq!(pane.command_folding.visible_line(6), 2);

            pane.toggle_command_fold("cmd-1", cx);
            assert!(!pane.command_folding.collapsed.contains("cmd-1"));
            assert!(!pane.command_folding.fold_epochs.contains_key("cmd-1"));
            assert_eq!(
                pane.command_folding
                    .expand_highlight
                    .as_ref()
                    .map(|highlight| highlight.command_id.as_str()),
                Some("cmd-1")
            );
            assert_eq!(
                pane.command_folding.marker_rotations["cmd-1"].to, 0.0,
                "expanding rotates square back 45deg -> 0"
            );
        });

        cx.executor()
            .advance_clock(std::time::Duration::from_secs(1));
        cx.run_until_parked();
        pane.update(cx, |pane, _cx| {
            assert!(
                pane.command_folding.expand_highlight.is_none(),
                "expand highlight should clear after its settle timer"
            );
            assert!(
                !pane.advance_command_fold_animations(
                    Instant::now() + std::time::Duration::from_secs(1)
                ),
                "completed marker rotation animation must prune cleanly"
            );
        });

        pane.update(cx, |pane, cx| {
            pane.theme.tokens.motion.enabled = false;
            pane.toggle_command_fold("cmd-1", cx);
            pane.toggle_command_fold("cmd-1", cx);
            assert!(
                pane.command_folding.expand_highlight.is_none(),
                "disabled motion must not schedule an expand reveal wash"
            );
            assert!(
                pane.command_folding.marker_rotations.is_empty(),
                "disabled motion must snap marker rotation directly"
            );
        });
    }

    #[gpui::test]
    fn command_gutter_visible_rows_covers_mid_and_bottom_viewport_slices(cx: &mut TestAppContext) {
        let (pane, cx) = cx.add_window_view(|window, cx| {
            TerminalPane::new_recording_playback(
                40,
                10,
                TerminalUiPreferences {
                    command_folding_enabled: true,
                    ..Default::default()
                },
                window,
                cx,
            )
            .expect("test terminal pane")
        });

        pane.update(cx, |pane, cx| {
            let mut output = String::new();
            for line in 0..120 {
                output.push_str(&format!("line-{line}\r\n"));
            }
            let snap = {
                let mut terminal = pane.terminal.lock();
                terminal.feed_recording_output(output.as_bytes());
                terminal.snapshot()
            };
            pane.snapshot = pane.stamp_snapshot(snap);

            let mut long_mark = foldable_mark("cmd-long");
            long_mark.start_line = 5;
            long_mark.command_line = 5;
            long_mark.output_start = Some(TerminalCommandPosition { line: 6, column: 0 });
            // Real OSC 133 D arrives on the next prompt line (105, col 0) while end_line is 104.
            long_mark.output_end = Some(TerminalCommandPosition {
                line: 105,
                column: 0,
            });
            long_mark.end_line = Some(104);

            let mut running_mark = foldable_mark("cmd-running");
            running_mark.start_line = 106;
            running_mark.command_line = 106;
            running_mark.is_closed = false;
            running_mark.end_line = None;

            pane.command_marks.push(long_mark.clone());
            pane.command_marks.push(running_mark.clone());

            // Mid-output viewport (header off-screen above): full visible rail is clickable.
            assert_eq!(
                pane.command_gutter_visible_rows(&long_mark, 40),
                Some((0, 10))
            );
            // Bottom-of-output viewport: hitbox stops cleanly at end_line (104 - 100 = 4).
            assert_eq!(
                pane.command_gutter_visible_rows(&long_mark, 100),
                Some((0, 4))
            );
            // Non-foldable running command gets no fold rail hitbox.
            assert_eq!(pane.command_gutter_visible_rows(&running_mark, 105), None);

            // Collapsed block exposes both its command header (row 5) and summary row (row 6).
            pane.toggle_command_fold("cmd-long", cx);
            assert_eq!(
                pane.command_gutter_visible_rows(&long_mark, 0),
                Some((5, 6))
            );
        });
    }

    #[gpui::test]
    fn collapsing_from_mid_output_brings_command_header_into_view(cx: &mut TestAppContext) {
        let (pane, cx) = cx.add_window_view(|window, cx| {
            TerminalPane::new_recording_playback(
                40,
                10,
                TerminalUiPreferences {
                    command_folding_enabled: true,
                    ..Default::default()
                },
                window,
                cx,
            )
            .expect("test terminal pane")
        });

        pane.update(cx, |pane, cx| {
            let mut output = String::new();
            for line in 0..60 {
                output.push_str(&format!("row-{line}\r\n"));
            }
            let snap = {
                let mut terminal = pane.terminal.lock();
                terminal.feed_recording_output(output.as_bytes());
                // Scroll so line 20 sits at row 0 (middle of cmd-long, header line 5 off-screen).
                let total_history = terminal.snapshot().scrollback_lines;
                terminal.scroll_to_display_offset(total_history.saturating_sub(20));
                terminal.snapshot()
            };
            pane.snapshot = pane.stamp_snapshot(snap);

            let mut long_mark = foldable_mark("cmd-long");
            long_mark.start_line = 5;
            long_mark.command_line = 5;
            long_mark.output_start = Some(TerminalCommandPosition { line: 6, column: 0 });
            long_mark.output_end = Some(TerminalCommandPosition {
                line: 40,
                column: 0,
            });
            long_mark.end_line = Some(40);
            pane.command_marks.push(long_mark);

            assert_eq!(pane.displayed_absolute_line(0), 20);
            pane.toggle_command_fold("cmd-long", cx);
            assert!(pane.command_folding.collapsed.contains("cmd-long"));
            assert_eq!(pane.displayed_absolute_line(0), 5);
        });
    }
}

#[cfg(test)]
mod semantic_context_tests {
    use super::*;
    use gpui::TestAppContext;

    #[gpui::test]
    fn folded_output_preserves_physical_wrapped_context_and_maps_its_coordinates(
        cx: &mut TestAppContext,
    ) {
        let (pane, cx) = cx.add_window_view(|window, cx| {
            TerminalPane::new_recording_playback(10, 8, Default::default(), window, cx).unwrap()
        });
        pane.update(cx, |pane, _| {
            {
                let mut terminal = pane.terminal.lock();
                terminal
                    .feed_recording_output(b"hide1\r\nhide2\r\n'abcdefghijklmnopqrstuvwx'\r\nDONE");
                pane.snapshot = terminal.snapshot();
            }
            pane.command_folding.ranges = vec![FoldedOutput {
                command_id: "hidden-output".into(),
                lines: 0..2,
            }];
            let folded = pane.folded_snapshot(0, 8).unwrap();
            assert!(folded.logical_context_for_row(0).is_none());
            assert_eq!(folded.lines[1].text(), "'abcdefghi");
            let context = folded.logical_context_for_row(1).unwrap();
            assert_eq!(context.text.trim_end(), "'abcdefghijklmnopqrstuvwx'");
            assert_eq!((context.start_line, context.end_line), (1, 3));
            assert_eq!(context.rows[0].columns[0], (0, 0));
            assert_eq!(context.rows[1].columns[0], (10, 0));
            assert_eq!(context.rows[2].columns[0], (20, 0));
        });
    }

    #[gpui::test]
    fn folded_scroll_reuses_incremental_rows_and_caches_overscan(cx: &mut TestAppContext) {
        let (pane, cx) = cx.add_window_view(|window, cx| {
            TerminalPane::new_recording_playback(
                20,
                6,
                TerminalUiPreferences {
                    command_folding_enabled: true,
                    ..Default::default()
                },
                window,
                cx,
            )
            .expect("test terminal pane")
        });
        pane.update(cx, |pane, cx| {
            let initial = {
                let mut terminal = pane.terminal.lock();
                terminal.feed_recording_output(
                    b"cmd\r\nout1\r\nout2\r\nafter1\r\nafter2\r\nafter3\r\nafter4\r\nafter5\r\nafter6\r\nafter7",
                );
                terminal.snapshot()
            };
            pane.snapshot = pane.stamp_snapshot(initial);
            pane.snapshot_dirty = false;
            let mut mark = super::tests::foldable_mark("cmd-fold");
            mark.output_end = Some(oxideterm_terminal::TerminalCommandPosition {
                line: 3,
                column: 0,
            });
            mark.end_line = Some(3);
            pane.command_marks.push(mark);
            pane.toggle_command_fold("cmd-fold", cx);
            assert!(pane.folding_active());

            let before_cells = pane
                .snapshot
                .lines
                .iter()
                .map(|row| (row.line_id, Arc::clone(&row.cells)))
                .collect::<Vec<_>>();
            pane.handle_scroll(
                &gpui::ScrollEvent {
                    delta: gpui::ScrollDelta::Lines(gpui::point(0.0, 1.0)),
                    touch_phase: gpui::TouchPhase::Moved,
                    ..Default::default()
                },
                cx,
            );
            assert_eq!(pane.snapshot.display_offset, 1);
            for index in 1..pane.snapshot.lines.len() {
                assert_eq!(pane.snapshot.lines[index].line_id, before_cells[index - 1].0);
                assert!(Arc::ptr_eq(
                    &pane.snapshot.lines[index].cells,
                    &before_cells[index - 1].1
                ));
            }

            pane.smooth_scroll_offset_px = gpui::px(4.0);
            let (first_overscan, _, _) = pane.render_snapshot_for_smooth_scroll();
            assert!(pane.smooth_scroll_snapshot_cache.is_some());
            let first_top_cells = Arc::clone(&first_overscan.lines[0].cells);
            let (second_overscan, _, _) = pane.render_snapshot_for_smooth_scroll();
            assert!(Arc::ptr_eq(&second_overscan.lines[0].cells, &first_top_cells));

            let before = pane.displayed_snapshot().lines.iter().map(|line| line.text()).collect::<Vec<_>>();
            pane.set_render_cache_visible(false, cx);
            assert_eq!(pane.smooth_scroll_offset_px, gpui::px(0.0));
            assert!(pane.smooth_scroll_snapshot_cache.is_none());
            assert!(pane.command_folding.snapshot().is_none());
            pane.set_render_cache_visible(true, cx);
            pane.refresh_command_folding();
            assert_eq!(
                pane.command_folding.snapshot().unwrap().lines.iter().map(|line| line.text()).collect::<Vec<_>>(),
                before
            );

            // Hiding ends interpolation. A new fractional gesture needs overscan again.
            pane.handle_scroll(
                &gpui::ScrollEvent {
                    delta: gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.0), gpui::px(4.0))),
                    touch_phase: gpui::TouchPhase::Started,
                    ..Default::default()
                },
                cx,
            );
            let (restored, _, _) = pane.render_snapshot_for_smooth_scroll();
            assert!(pane.smooth_scroll_snapshot_cache.is_some());
            assert_eq!(
                restored.lines.iter().map(|line| line.text()).collect::<Vec<_>>(),
                first_overscan.lines.iter().map(|line| line.text()).collect::<Vec<_>>()
            );
            pane.toggle_command_fold("cmd-fold", cx);
            assert!(pane.smooth_scroll_snapshot_cache.is_none());
        });
    }
}
