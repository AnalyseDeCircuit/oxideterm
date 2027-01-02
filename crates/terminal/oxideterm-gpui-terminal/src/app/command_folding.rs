use super::*;
use gpui::{AnyElement, MouseButton, div, prelude::*, rgb, rgba};
use oxideterm_gpui_ui::motion::{
    MotionDuration, duration, ease_out_cubic, exit_settle_duration, fade, fade_in,
};
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::time::{Duration, Instant};

#[derive(Default)]
struct FoldedOutput {
    command_id: SharedString,
    lines: Range<usize>,
    header: usize,
    visible_start: usize,
    exit_code: Option<i32>,
    label: std::cell::OnceCell<(SharedString, SharedString)>,
}

struct FoldScroll {
    anchor: usize,
    row: usize,
    clear_selection: bool,
    search: bool,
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
    markers: Arc<[i32]>,
    viewport: Range<usize>,
    indices: Vec<usize>,
    hits: Arc<[TerminalSearchMatch]>,
}

#[derive(Default)]
pub(super) struct CommandFolding {
    search: Option<Box<FoldedMatches>>,
    // Pane-local presentation state; the emulator, recording and copied output stay intact.
    collapsed: HashSet<String>,
    ranges: Vec<FoldedOutput>,
    pub(super) active: oxideterm_gpui_terminal_view::element::CollapsedCommands,
    pending: Option<FoldScroll>,
    pub(super) select_all: bool,
    valid_line_counts: Range<usize>,
    snapshot: Option<TerminalSnapshot>,
    // A deferred frame can outlive its source grid during resize or reflow.
    source_history: usize,
    pub(super) deferred: bool,
    fold_epochs: HashMap<String, u64>,
    next_epoch: u64,
    expand_highlight: Option<ExpandFoldHighlight>,
    marker_rotations: HashMap<String, FoldMarkerRotation>,
}

impl CommandFolding {
    pub(super) fn release_snapshot(&mut self) {
        self.snapshot = None;
        self.deferred = false;
        self.search = None;
    }

    pub(super) fn snapshot(&self) -> Option<&TerminalSnapshot> {
        self.snapshot.as_ref()
    }

    pub(super) fn line_number_origin(&self) -> Option<usize> {
        self.snapshot.as_ref().map(|_| self.source_history)
    }

    pub(super) fn invalidate_labels(&mut self) {
        for fold in &mut self.ranges {
            fold.label.take();
        }
    }

    pub(super) fn hides_line(&self, physical: usize) -> bool {
        let i = self
            .ranges
            .partition_point(|fold| fold.lines.end <= physical);
        self.ranges
            .get(i)
            .is_some_and(|fold| fold.lines.contains(&physical))
    }

    pub(super) fn visible_line(&self, physical: usize) -> usize {
        let count = self
            .ranges
            .partition_point(|fold| fold.lines.start <= physical);
        if count == 0 {
            return physical;
        }
        let fold = &self.ranges[count - 1];
        fold.visible_start + physical.saturating_sub(fold.lines.end - 1)
    }

    pub(super) fn physical_line(&self, visible: usize) -> usize {
        let count = self
            .ranges
            .partition_point(|fold| fold.visible_start < visible);
        if count == 0 {
            return visible;
        }
        let fold = &self.ranges[count - 1];
        fold.lines.end - 1 + (visible - fold.visible_start)
    }

    // Empty intervals stand for summary rows. All other intervals are contiguous grid rows.
    fn spans(
        &self,
        viewport: Range<usize>,
        total: usize,
    ) -> impl Iterator<Item = Range<usize>> + '_ {
        let mut index = self
            .ranges
            .partition_point(|fold| fold.visible_start < viewport.start);
        let mut physical = self.physical_line(viewport.start);
        let mut left = viewport.len();
        std::iter::from_fn(move || {
            if left == 0 || physical >= total {
                return None;
            }
            let start = physical;
            let next = self.ranges.get(index);
            if let Some(fold) = next
                && start == fold.lines.start
            {
                physical = fold.lines.end;
                index += 1;
                left -= 1;
                return Some(start..start);
            }
            physical = next.map_or(total, |f| f.lines.start).min(start + left);
            left -= physical - start;
            Some(start..physical)
        })
    }

    pub(super) fn hidden_selection_lines(
        &self,
        history: usize,
        start: i32,
        end: i32,
    ) -> Vec<Range<i32>> {
        let first = (history as i64 + i64::from(start)).max(0) as usize;
        let last = (history as i64 + i64::from(end)).max(0) as usize;
        let index = self.ranges.partition_point(|f| f.lines.end <= first);
        self.ranges[index..]
            .iter()
            .take_while(|f| f.lines.start <= last)
            .map(|f| f.lines.start as i32 - history as i32..f.lines.end as i32 - history as i32)
            .collect()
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
        self.command_folding
            .ranges
            .iter()
            .map(|fold| fold.command_id.to_string())
            .collect()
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
        let visible_start = self.command_folding.visible_line(self.mark_start(mark));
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
}

impl TerminalPane {
    pub(super) fn render_command_gutter_controls(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        if !self.preferences.command_folding_enabled
            || self.long_line_view_enabled()
            || self.render_transport.tmux.is_some()
            || !self.command_actions_available(self.render_mode)
        {
            return Vec::new();
        }
        let (snapshot, y_offset) = self.painted_viewport();
        let top = snapshot
            .scrollback_lines
            .saturating_sub(snapshot.display_offset);
        let line_height = self.metrics.line_height_f32();
        let gutter_width = self.command_mark_gutter_width();
        self.marks_overlapping(self.physical_mark_window(snapshot))
            .filter(|mark| self.command_header_visible(mark))
            .filter_map(|mark| {
                let (start_row, end_row) = self.command_gutter_visible_rows(mark, top)?;
                let row_count = end_row - start_row + 1;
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
                            cx.listener(|this, event: &gpui::MouseDownEvent, window, cx| {
                                window.prevent_default();
                                cx.stop_propagation();
                                window.focus(&this.focus_handle, cx);
                                // A nested command without output has no rail of its own.
                                let line = this.absolute_line_for_position(event.position);
                                if let Some(id) = this.fold_target_at_line(line) {
                                    this.toggle_command_fold(&id, cx);
                                }
                            }),
                        )
                        .on_mouse_up(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .into_any_element(),
                )
            })
            .collect()
    }

    fn fold_target_at_line(&self, line: usize) -> Option<String> {
        self.marks_overlapping(line..line.saturating_add(1))
            .rev()
            .find(|mark| {
                self.command_header_visible(mark)
                    && line <= self.selectable_command_mark_end_line(mark)
                    && self.foldable_output(mark).is_some()
            })
            .map(|mark| mark.command_id.clone())
    }

    pub(super) fn command_grid_pending(&self) -> bool {
        self.command_reflow_pending
            || self.mark_window.inference.reflow
            || self.last_pty_resize.is_some_and(|(cols, rows, _, _)| {
                (self.snapshot.cols, self.snapshot.rows) != (cols, rows)
            })
    }

    pub(super) fn command_actions_available(&self, mode: TermMode) -> bool {
        !self.command_grid_pending()
            && !self.command_folding.deferred
            && self.render_transport.tmux.is_none()
            && command_mark_ui_available(true, mode)
    }

    fn foldable_output(&self, mark: &TerminalCommandMark) -> Option<Range<usize>> {
        if self.long_line_view_enabled()
            || self.render_transport.tmux.is_some()
            || !self.command_actions_available(self.render_mode)
        {
            return None;
        }
        let origin = self.mark_window.origin;
        if mark.command_line < origin {
            return None;
        }
        crate::terminal_view::command_mark_foldable_range(
            mark,
            origin + self.snapshot.scrollback_lines + self.snapshot.rows,
        )
        .map(|lines| lines.start - origin..lines.end - origin)
    }

    pub(super) fn command_fold_state(&self, id: &str) -> Option<bool> {
        let mark = self
            .command_marks
            .iter()
            .find(|mark| mark.command_id == id)?;
        self.foldable_output(mark)?;
        Some(self.command_folding.collapsed.contains(id))
    }

    pub(super) fn trim_fold_origin(&mut self, lines: usize) {
        // A trim delivered with a resize belongs to the next grid.
        if self.command_grid_pending() && self.command_folding.snapshot.is_some() {
            self.command_folding.valid_line_counts = 0..0;
            return;
        }
        let folding = &mut self.command_folding;
        if let Some(pending) = &mut folding.pending {
            pending.anchor = pending.anchor.saturating_sub(lines);
        }
        if folding.collapsed.is_empty() {
            return;
        }
        if folding.valid_line_counts.end == usize::MAX
            && folding.ranges.len() == folding.collapsed.len()
            && folding.ranges.iter().all(|fold| fold.header >= lines)
        {
            for fold in &mut folding.ranges {
                fold.header -= lines;
                fold.lines.start -= lines;
                fold.lines.end -= lines;
                fold.visible_start -= lines;
            }
            folding.valid_line_counts.start = folding.valid_line_counts.start.saturating_sub(lines);
        } else {
            folding.valid_line_counts = 0..0;
        }
        folding.release_snapshot();
        self.smooth_scroll_snapshot_cache = None;
    }

    pub(super) fn command_marks_changed(&mut self) {
        if let Some((id, _)) = &self.mark_window.provisional_prompt {
            let latest = self.command_marks.iter().rfind(|mark| !mark.is_bookmark());
            if latest.is_none_or(|mark| {
                mark.command_id != *id
                    || mark.is_closed
                    || mark.stale
                    || mark.output_start.is_some()
            }) {
                self.mark_window.provisional_prompt = None;
            }
        }
        self.mark_window.index.take();
        self.command_marks_render_cache_dirty = true;
        self.command_folding.valid_line_counts = 0..0;
    }

    fn rebuild_fold_ranges(&mut self, total: usize) -> Option<Vec<FoldedOutput>> {
        let folding = &mut self.command_folding;
        let mut retained = HashSet::with_capacity(folding.collapsed.len());
        let mut ranges = Vec::with_capacity(folding.collapsed.len());
        // Scrolling and appending lines cannot change eligibility until an output
        // boundary crosses the end of the buffer. Zero denotes unavailable actions.
        let mut valid = 0..usize::MAX;
        for mark in &self.command_marks {
            if mark.stale
                || mark.command_line_clipped
                || mark.command_line < self.mark_window.origin
                || !folding.collapsed.contains(&mark.command_id)
            {
                continue;
            }
            let Some(lines) = crate::terminal_view::command_mark_foldable_range(mark, usize::MAX)
            else {
                continue;
            };
            retained.insert(mark.command_id.as_str());
            let lines = lines.start - self.mark_window.origin..lines.end - self.mark_window.origin;
            if lines.end > total {
                valid.end = valid.end.min(lines.end);
                continue;
            }
            valid.start = valid.start.max(lines.end);
            ranges.push((
                mark.command_id.as_str(),
                lines,
                mark.exit_code,
                mark.command_line - self.mark_window.origin,
            ));
        }
        folding.valid_line_counts = valid;
        folding
            .collapsed
            .retain(|id| retained.contains(id.as_str()));
        folding
            .fold_epochs
            .retain(|id, _| folding.collapsed.contains(id));

        ranges.sort_by_key(|(_, lines, _, _)| (lines.start, std::cmp::Reverse(lines.end)));
        let mut end = 0;
        ranges.retain(|(_, lines, _, _)| {
            if lines.start < end {
                return false;
            }
            end = lines.end;
            true
        });
        if folding.ranges.len() == ranges.len()
            && folding
                .ranges
                .iter()
                .zip(&ranges)
                .all(|(old, (id, lines, exit, header))| {
                    old.command_id.as_str() == *id
                        && old.lines == *lines
                        && old.exit_code == *exit
                        && old.header == *header
                })
        {
            return None;
        }
        let mut removed = 0;
        let previous = std::mem::take(&mut folding.ranges);
        folding
            .ranges
            .extend(ranges.into_iter().map(|(id, lines, exit_code, header)| {
                let visible_start = lines.start - removed;
                removed += lines.len() - 1;
                FoldedOutput {
                    command_id: id.to_owned().into(),
                    header,
                    lines,
                    visible_start,
                    exit_code,
                    label: Default::default(),
                }
            }));
        Some(previous)
    }

    fn mapping_changed(&mut self) {
        self.command_folding.active = self.collapsed_command_ids().into();
        self.command_folding.release_snapshot();
        self.smooth_scroll_snapshot_cache = None;
        self.command_marks_render_cache_dirty = true;
    }

    fn refresh_fold_index(&mut self) -> Option<Vec<FoldedOutput>> {
        if !self.command_actions_available(self.render_mode)
            || self.long_line_view_enabled()
            || self.command_folding.collapsed.is_empty()
        {
            if self.folding_active() {
                self.command_folding.ranges.clear();
                self.mapping_changed();
            }
            self.command_folding.valid_line_counts = 0..0;
            return None;
        }
        let total = self.snapshot.scrollback_lines + self.snapshot.rows;
        if self.command_folding.valid_line_counts.contains(&total) {
            return None;
        }
        let previous = self.rebuild_fold_ranges(total)?;
        if !self.folding_active() {
            self.mapping_changed();
            return None;
        }
        Some(previous)
    }

    pub(super) fn pending_fold_offset(&self) -> Option<usize> {
        let request = self.command_folding.pending.as_ref()?;
        let top = self
            .command_folding
            .visible_line(request.anchor)
            .saturating_sub(request.row);
        Some(self.visible_scroll_history().saturating_sub(top))
    }

    pub(super) fn scroll_fold_to_offset(&mut self, offset: usize) {
        let top = self.visible_scroll_history().saturating_sub(offset);
        self.request_fold_scroll(self.command_folding.physical_line(top), 0, false);
    }

    pub(super) fn request_fold_scroll(&mut self, anchor: usize, row: usize, clear_selection: bool) {
        self.queue_fold_scroll(anchor, row, clear_selection, false);
    }

    fn queue_fold_scroll(
        &mut self,
        anchor: usize,
        row: usize,
        clear_selection: bool,
        search: bool,
    ) {
        let clear_selection = clear_selection
            || self
                .command_folding
                .pending
                .as_ref()
                .is_some_and(|p| p.clear_selection);
        self.command_folding.pending = Some(FoldScroll {
            anchor,
            row,
            clear_selection,
            search,
        });
        self.refresh_command_folding();
    }

    pub(super) fn request_fold_search(&mut self, found: &TerminalSearchMatch) {
        let line = (self.snapshot.scrollback_lines as i64 + i64::from(found.line)).max(0) as usize;
        self.expand_folds_for_search(found);
        self.queue_fold_scroll(line, (self.snapshot.rows / 3).max(1), false, true);
    }

    pub(super) fn cancel_search_reveal(&mut self) {
        self.pending_search_reveal = None;
        if self
            .command_folding
            .pending
            .as_ref()
            .is_some_and(|request| request.search)
        {
            self.command_folding.pending = None;
        }
    }

    pub(super) fn refresh_command_folding(&mut self) {
        // The PTY grid and its command boundaries arrive independently. Keep
        // the last complete view until both describe the same geometry.
        self.command_folding.deferred = self.command_folding.snapshot.is_some()
            && self.command_grid_pending()
            && self.render_transport.tmux.is_none()
            && !self.long_line_view_enabled()
            && command_mark_ui_available(true, self.render_mode);
        if self.command_folding.deferred {
            if self
                .command_folding
                .pending
                .take()
                .is_some_and(|request| request.search)
                && self.pending_search_reveal.is_none()
            {
                self.pending_search_reveal = Some(SearchReveal::Selected);
            }
            self.cancel_deferred_selection();
            return;
        }
        let mut previous = self.refresh_fold_index();
        if let Some(request) = &self.command_folding.pending {
            if self.long_line_view_enabled()
                || self.render_transport.tmux.is_some()
                || !self.command_actions_available(self.render_mode)
            {
                self.command_folding.pending = None;
                return;
            }
            let offset =
                self.physical_scroll_offset(self.pending_fold_offset().unwrap_or_default());
            let read = self.try_render_session().and_then(|session| {
                session.try_fold_scroll(&self.snapshot, offset, request.clear_selection)
            });
            if let Some((snapshot, selection, mode)) = read {
                self.command_folding.pending = None;
                self.render_mode = mode;
                self.snapshot_dirty = false;
                self.snapshot = self.stamp_snapshot_with_selection(snapshot, selection);
                previous = previous.or(self.refresh_fold_index());
            } else {
                self.snapshot_dirty = true;
            }
        }
        if !self.folding_active()
            || (previous.is_none()
                && self
                    .command_folding
                    .snapshot
                    .as_ref()
                    .is_some_and(|snapshot| snapshot.generation == self.snapshot.generation))
        {
            return;
        }
        if let Some(frame) = self.folded_snapshot(self.visible_scroll_offset(), self.snapshot.rows)
        {
            if previous.is_some() {
                self.mapping_changed();
            }
            self.command_folding.source_history = self.snapshot.scrollback_lines;
            self.command_folding.snapshot = Some(frame);
        } else {
            // History reads can miss the parser lock even after reflow.
            // Restore the summary positions belonging to the retained frame.
            if self.command_folding.snapshot.is_some() {
                if let Some(previous) = previous {
                    self.command_folding.ranges = previous;
                    self.command_folding.valid_line_counts = 0..0;
                }
                self.command_folding.deferred = true;
                self.cancel_deferred_selection();
            } else {
                self.command_folding.ranges.clear();
                self.command_folding.valid_line_counts = 0..0;
                self.mapping_changed();
            }
            self.snapshot_dirty = true;
        }
    }

    pub(super) fn cancel_deferred_selection(&mut self) {
        if matches!(
            self.left_mouse_gesture,
            Some(LeftMouseGesture::LocalSelection)
        ) {
            self.left_mouse_gesture = None;
            self.selecting = false;
            self.selection_autoscroll_position = None;
        }
    }

    pub(super) fn painted_viewport(&self) -> (&TerminalSnapshot, f32) {
        let snapshot = self.displayed_snapshot();
        if self.settings.smooth_scroll
            && !self.long_line_view_active()
            && !self.command_folding.deferred
        {
            let offset = self.smooth_scroll_display_offset();
            let base = offset.ceil() as usize;
            let y = (offset - base as f32) * self.metrics.line_height_f32();
            if let Some(cache) = &self.smooth_scroll_snapshot_cache
                && cache.source_generation == self.snapshot.generation
                && cache.display_offset == base
                && cache.rows == snapshot.rows + usize::from(y.abs() > f32::EPSILON)
            {
                return (&cache.snapshot, y);
            }
        }
        (snapshot, 0.0)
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
        let mut result = TerminalSnapshot {
            lines: Default::default(),
            row_reuse: None,
            logical_context: Vec::new(),
            images: Vec::new(),
            scrollback_lines: history,
            display_offset: offset,
            ..self.snapshot
        };
        let cursor = self.absolute_cursor_line();
        result.cursor_row = map
            .visible_line(cursor)
            .checked_sub(top)
            .unwrap_or(usize::MAX);
        let raw_top = self
            .snapshot
            .scrollback_lines
            .saturating_sub(self.snapshot.display_offset);
        let raw = raw_top..raw_top + self.snapshot.lines.len();
        let spans = || {
            map.spans(top..top + rows, total).flat_map(|span| {
                let mut from = span.start;
                let mut summary = span.is_empty();
                std::iter::from_fn(move || {
                    if std::mem::take(&mut summary) {
                        return Some(from..from);
                    }
                    if from >= span.end {
                        return None;
                    }
                    let start = from;
                    from = if from < raw.start {
                        raw.start.min(span.end)
                    } else if from < raw.end {
                        raw.end.min(span.end)
                    } else {
                        span.end
                    };
                    Some(start..from)
                })
            })
        };
        let gaps: Vec<_> = spans()
            .filter(|s| !s.is_empty() && !raw.contains(&s.start))
            .collect();
        let mut fetched = if gaps.is_empty() {
            None
        } else {
            Some(
                self.try_render_session()?
                    .try_fold_gaps(&self.snapshot, &gaps)?,
            )
        };
        let mut fetched_rows = fetched
            .as_mut()
            .map(|s| std::mem::take(&mut s.lines).into_iter());
        result.lines.reserve(rows.min(total));
        for span in spans() {
            let physical = span.start;
            if span.is_empty() {
                let mut row = oxideterm_terminal::TerminalRow {
                    cells: Default::default(),
                    line_id: 0,
                    source_id: 0,
                    wrapped: false,
                    active_input: false,
                    // Like the surviving rows, use the original grid coordinate.
                    // The summary occupies the first hidden output line.
                    absolute_line: physical as i64 - self.snapshot.scrollback_lines as i64,
                    hints: Default::default(),
                    signature: 0,
                    timestamp_signature: None,
                };
                row.refresh_signature();
                result.lines.push(row);
                continue;
            }
            let count = span.len();
            let before = result.lines.len();
            let segment = if raw.contains(&physical) {
                let start = physical - raw_top;
                result
                    .lines
                    .extend(self.snapshot.lines[start..start + count].iter().cloned());
                &self.snapshot
            } else {
                result.lines.extend(fetched_rows.as_mut()?.take(count));
                fetched.as_ref()?
            };
            let lines = result.lines.get(before..before + count)?;
            let skip = physical - (segment.scrollback_lines - segment.display_offset);
            for source in &segment.images {
                if source.row >= skip + count || source.row.saturating_add(source.rows) <= skip {
                    continue;
                }
                let mut image = source.clone();
                if image.clip_to_cells(skip, skip + count, result.cols) {
                    // Each surviving physical interval paints only its own strip.
                    let origin = image.row + before;
                    let hidden = image.clipped_rows + skip;
                    image.row = origin.saturating_sub(hidden);
                    image.clipped_rows = hidden.saturating_sub(origin);
                    result.images.push(image);
                }
            }
            let at = segment
                .logical_context
                .partition_point(|ctx| ctx.end_line < physical);
            for context in segment.logical_context[at..]
                .iter()
                .take_while(|ctx| ctx.start_line < span.end)
            {
                let first = context.start_line.max(physical);
                let last = (context.end_line + 1).min(span.end);
                let Some(at) = context
                    .rows
                    .iter()
                    .position(|mapped| mapped.source_id == lines[first - physical].source_id)
                else {
                    continue;
                };
                let rows = context.rows.get(at..at + last - first)?.to_vec();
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
        let snapshot = self.painted_viewport().0;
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
        (point.row < self.painted_viewport().0.lines.len()).then(|| TerminalGridPoint {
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
        // Selection points refer to the painted frame, which can be retained during reflow.
        let history = self.painted_viewport().0.scrollback_lines as i64;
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
        self.command_folding.visible_line(physical) as i32
            - self.displayed_snapshot().scrollback_lines as i32
    }

    pub(super) fn folded_search_hits(
        &mut self,
        matches: &Arc<[TerminalSearchMatch]>,
        snapshot: &TerminalSnapshot,
    ) -> Option<(Arc<[TerminalSearchMatch]>, Option<usize>)> {
        if !self.folding_active() || matches.is_empty() {
            self.command_folding.search = None;
            return None;
        }
        let history = self.snapshot.scrollback_lines;
        let top = snapshot
            .scrollback_lines
            .saturating_sub(snapshot.display_offset);
        let viewport = top..top + snapshot.lines.len();
        let map = &mut self.command_folding;
        if map.search.as_ref().is_none_or(|cache| {
            cache.history != history || !std::ptr::eq(cache.source.as_ptr(), Arc::as_ptr(matches))
        }) {
            // The overview needs one position per result, not its column ranges.
            let mut index = 0;
            let markers = matches
                .iter()
                .map(|hit| {
                    let line = (history as i64 + i64::from(hit.line)).max(0) as usize;
                    while index < map.ranges.len() && map.ranges[index].lines.start <= line {
                        index += 1;
                    }
                    let visible = if index == 0 {
                        line
                    } else {
                        let f = &map.ranges[index - 1];
                        f.visible_start + line.saturating_sub(f.lines.end - 1)
                    };
                    visible as i32 - snapshot.scrollback_lines as i32
                })
                .collect();
            map.search = Some(Box::new(FoldedMatches {
                source: Arc::downgrade(matches),
                history,
                markers,
                viewport: 0..0,
                indices: Vec::new(),
                hits: Arc::default(),
            }));
        }
        if map.search.as_ref()?.viewport != viewport {
            let mut indices = Vec::new();
            let mut hits = Vec::<TerminalSearchMatch>::new();
            let mut row = 0i32;
            for span in map.spans(viewport.clone(), history + self.snapshot.rows) {
                if span.is_empty() {
                    row += 1;
                    continue;
                }
                let first = span.start as i32 - history as i32;
                let last = span.end as i32 - history as i32;
                let from = matches
                    .partition_point(|hit| hit.ranges.last().map_or(hit.line, |r| r.line) < first);
                for (i, hit) in matches[from..]
                    .iter()
                    .take_while(|hit| hit.line < last)
                    .enumerate()
                {
                    let begin = hit.ranges.partition_point(|r| r.line < first);
                    for r in hit.ranges[begin..].iter().take_while(|r| r.line < last) {
                        let line = row + (r.line - first);
                        if indices.last() != Some(&(from + i)) {
                            indices.push(from + i);
                            hits.push(TerminalSearchMatch {
                                line,
                                start_col: r.start_col,
                                end_col: r.end_col,
                                ranges: Default::default(),
                            });
                        }
                        let current = hits.last_mut()?;
                        current.end_col = r.end_col;
                        current
                            .ranges
                            .push(oxideterm_terminal::TerminalSearchRange { line, ..*r });
                    }
                }
                row += span.len() as i32;
            }
            let cache = map.search.as_mut()?;
            cache.viewport = viewport;
            cache.indices = indices;
            cache.hits = hits.into();
        }
        let cache = map.search.as_ref()?;
        let selected = self
            .selected_search_match
            .and_then(|i| cache.indices.binary_search(&i).ok());
        Some((cache.hits.clone(), selected))
    }

    pub(super) fn folded_search_markers(&self) -> Option<Arc<[i32]>> {
        self.command_folding
            .search
            .as_ref()
            .map(|cache| cache.markers.clone())
    }

    pub(super) fn toggle_command_fold(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(was_collapsed) = self.command_fold_state(id) else {
            return;
        };
        self.memory_stats_dirty = true;
        let mut anchor = self.displayed_absolute_line(0);
        let now = Instant::now();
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
            && anchor > self.mark_start(mark)
            && anchor <= self.selectable_command_mark_end_line(mark)
        {
            // When collapsing from the middle or bottom of a long output whose header
            // scrolled off-screen, anchor to the command header so it stays visible.
            anchor = self.mark_start(mark);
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
        self.selection = None;
        self.selection_highlight_cache = None;
        self.command_folding.select_all = false;
        self.request_fold_scroll(anchor, 0, true);
        cx.notify();
    }

    pub(super) fn expand_folds_for_search(&mut self, found: &TerminalSearchMatch) {
        let history = self.snapshot.scrollback_lines as i64;
        let line = (history + i64::from(found.line)).max(0) as usize;
        let folding = &mut self.command_folding;
        let last = found
            .ranges
            .last()
            .map_or(line, |r| (history + i64::from(r.line)).max(0) as usize);
        let first = folding.ranges.partition_point(|f| f.lines.end <= line);
        if folding
            .ranges
            .get(first)
            .is_none_or(|f| f.lines.start > last)
        {
            return;
        }
        folding.valid_line_counts = 0..0;
        if folding.ranges.len() == folding.collapsed.len() {
            for fold in folding.ranges[first..]
                .iter()
                .take_while(|f| f.lines.start <= last)
            {
                folding.collapsed.remove(fold.command_id.as_str());
                folding.fold_epochs.remove(fold.command_id.as_str());
            }
            return;
        }
        // The visible index omits inner folds covered by a collapsed parent.
        let origin = self.mark_window.origin;
        for mark in &self.command_marks {
            if folding.collapsed.contains(&mark.command_id)
                && crate::terminal_view::command_mark_foldable_range(mark, usize::MAX)
                    .is_some_and(|r| r.start <= last + origin && r.end > line + origin)
            {
                folding.collapsed.remove(&mark.command_id);
                folding.fold_epochs.remove(&mark.command_id);
            }
        }
    }

    pub(super) fn render_fold_summaries(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let (snapshot, y_offset) = self.painted_viewport();
        let top = snapshot
            .scrollback_lines
            .saturating_sub(snapshot.display_offset);
        let line_height = self.metrics.line_height_f32();
        let tokens = &self.theme.tokens;
        let left_px =
            self.terminal_content_padding_x() - f32::from(self.horizontal_scroll_offset_px);
        let ranges = &self.command_folding.ranges;
        let first = ranges.partition_point(|fold| fold.visible_start < top);
        let mut elements: Vec<AnyElement> = ranges[first..]
            .iter()
            .take_while(|fold| fold.visible_start < top + snapshot.lines.len())
            .map(|fold| {
                let row = fold.visible_start - top;
                let id = fold.command_id.clone();
                let failure = fold.exit_code.filter(|code| *code != 0);
                let (label, summary_id) = fold.label.get_or_init(|| {
                    let epoch = self
                        .command_folding
                        .fold_epochs
                        .get(id.as_str())
                        .copied()
                        .unwrap_or(0);
                    let labels = &self.preferences.command_selection_labels;
                    let mut label = self.preferences.i18n.t_count(
                        "terminal.command_selection.folded_output",
                        fold.lines.len() as u64,
                    );
                    if let Some(code) = failure {
                        label.push_str(" · ");
                        label.push_str(
                            &labels
                                .folded_exit_code
                                .replace("{{code}}", &code.to_string()),
                        );
                    }
                    (
                        label.into(),
                        SharedString::from(format!("terminal-fold-summary-{epoch}-{id}")),
                    )
                });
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
                let summary = div()
                    .h(self.metrics.line_height)
                    .font_family(self.metrics.font.family.clone())
                    .line_height(self.metrics.line_height)
                    .text_size(self.metrics.font_size)
                    .text_color(text_color)
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .cursor_pointer()
                    .hover(move |style| style.text_color(hover_color))
                    .child(label.clone())
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, window, cx| {
                            window.prevent_default();
                            cx.stop_propagation();
                            this.toggle_command_fold(&id, cx);
                        }),
                    );
                let y = y_offset + row as f32 * line_height;
                div()
                    .absolute()
                    .left(px(left_px))
                    .right_0()
                    .top(px(y))
                    .h(self.metrics.line_height)
                    .child(fade_in(
                        tokens,
                        summary_id.clone(),
                        summary,
                        MotionDuration::Micro,
                    ))
                    .into_any_element()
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
            let viewport_end = top.saturating_add(snapshot.lines.len().saturating_sub(1));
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
            command: Some("ls -la".into()),
            grid: None,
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
            let mut nested = foldable_mark("no-output");
            nested.start_line = 40;
            nested.command_line = 40;
            nested.end_line = Some(40);
            nested.output_start = Some(TerminalCommandPosition {
                line: 41,
                column: 0,
            });
            nested.output_end = nested.output_start;
            pane.command_marks.push(nested);
            pane.command_marks.push(running_mark.clone());
            assert_eq!(pane.command_at_line(40), Some("no-output"));
            assert_eq!(pane.fold_target_at_line(40).as_deref(), Some("cmd-long"));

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
            // The header, first hidden row and next visible row keep their physical positions.
            let origin = pane.command_folding.line_number_origin().unwrap() as i64;
            let rows = &pane.displayed_snapshot().lines;
            assert_eq!(
                [0_usize, 1, 2].map(|i| origin + rows[i].absolute_line),
                [5, 6, 40]
            );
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
                ..Default::default()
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
