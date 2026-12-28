use super::*;
use oxideterm_terminal::{
    LogicalRowKind, LogicalViewport, LogicalViewportAnchor, LogicalViewportRequest,
};

struct ClippedMatches {
    source: std::sync::Weak<[TerminalSearchMatch]>,
    hits: Arc<[TerminalSearchMatch]>,
    indices: Vec<usize>,
}

#[derive(Default)]
pub(super) struct LongLineViewState {
    clipped: Option<Box<ClippedMatches>>,
    enabled: bool,
    pub(super) anchor: LogicalViewportAnchor,
    preferred_output_col: usize,
    sub_col_px: f32,
    viewport: Option<LogicalViewport>,
    pub(super) snapshot: Option<TerminalSnapshot>,
    drag_start_scrollbar: Option<LongLineScrollbarDrag>,
}

#[derive(Clone, Copy)]
struct LongLineScrollbarDrag {
    total: usize,
    covered: usize,
    top: usize,
}

impl LongLineScrollbarDrag {
    fn from_view(view: &LogicalViewport) -> Self {
        Self {
            total: view.history_size + view.screen_lines,
            covered: (view.physical_bottom_line - view.physical_top_line + 1) as usize,
            top: view
                .history_size
                .saturating_add_signed(view.physical_top_line as isize),
        }
    }

    fn scrollbar(self, track: f32) -> Option<TerminalScrollbar> {
        let travel = self.total.saturating_sub(self.covered);
        if travel == 0 || track <= 0.0 {
            return None;
        }
        let height = (track * self.covered as f32 / self.total.max(1) as f32)
            .clamp(SCROLLBAR_MIN_THUMB.min(track), track);
        Some(TerminalScrollbar {
            height,
            top: (track - height) * self.top.min(travel) as f32 / travel as f32,
        })
    }
}

impl LongLineViewState {
    pub(super) fn release_search(&mut self) {
        self.clipped = None;
    }

    pub(super) fn display_hits(
        &mut self,
        matches: &Arc<[TerminalSearchMatch]>,
        selected: Option<usize>,
    ) -> Option<(Arc<[TerminalSearchMatch]>, Option<usize>)> {
        let viewport = self.viewport.as_ref()?;
        if matches.is_empty() {
            self.clipped = None;
            return Some((matches.clone(), None));
        }
        if self
            .clipped
            .as_ref()
            .is_some_and(|cache| !std::ptr::eq(cache.source.as_ptr(), Arc::as_ptr(matches)))
        {
            self.clipped = None;
        }
        let cache = self.clipped.get_or_insert_with(|| {
            let mut indices = Vec::new();
            let hits = matches
                .iter()
                .enumerate()
                .filter_map(|(index, hit)| {
                    let clipped = viewport.clipped_search_match(hit)?;
                    indices.push(index);
                    Some(clipped)
                })
                .collect();
            Box::new(ClippedMatches {
                source: Arc::downgrade(matches),
                hits,
                indices,
            })
        });
        Some((
            cache.hits.clone(),
            selected.and_then(|index| cache.indices.binary_search(&index).ok()),
        ))
    }
}

impl TerminalPane {
    pub fn long_line_view_enabled(&self) -> bool {
        self.long_line_view.enabled
    }

    pub fn long_line_view_active(&self) -> bool {
        self.long_line_view.enabled
            && !self
                .render_mode
                .intersects(TermMode::ALT_SCREEN | TermMode::MOUSE_MODE)
    }

    pub fn toggle_long_line_view(&mut self, cx: &mut Context<Self>) {
        self.set_long_line_view(!self.long_line_view_enabled(), cx);
    }

    pub fn set_long_line_view(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if enabled == self.long_line_view_enabled() {
            return;
        }
        self.clear_smooth_scroll_remainder();
        self.smooth_scroll_snapshot_cache = None;
        self.scrollbar_drag = None;
        self.horizontal_scrollbar_drag = None;
        self.clear_terminal_hover(cx);
        self.long_line_view = LongLineViewState::default();
        self.long_line_view.enabled = enabled;
        self.command_marks_render_cache_dirty = true;
        if enabled && self.long_line_view_active() && self.snapshot.display_offset != 0 {
            self.long_line_view.anchor = LogicalViewportAnchor::Physical {
                grid_line: -(self.snapshot.display_offset as i32),
                source_id: self.snapshot.lines.first().map(|row| row.source_id),
            };
        }
        self.horizontal_scroll_offset_px = self.pinned_horizontal_offset();
        self.refresh_command_folding();
        self.refresh_long_line_view();
        cx.notify();
    }

    pub(super) fn logical_viewport(&self) -> Option<&LogicalViewport> {
        if self.long_line_view_active() {
            self.long_line_view.viewport.as_ref()
        } else {
            None
        }
    }

    pub(super) fn long_line_limit(&self, view: &LogicalViewport) -> Pixels {
        let overflow = view.max_logical_cols.saturating_sub(view.physical_cols);
        px(self.timestamp_gutter_width() + overflow as f32 * self.metrics.cell_width_f32())
    }

    pub(super) fn pinned_horizontal_offset(&self) -> Pixels {
        self.horizontal_scroll_offset_px
            .min(px(self.timestamp_gutter_width()))
    }

    pub(super) fn output_slice_offset(&self) -> Pixels {
        let Some(view) = self.logical_viewport() else {
            return self.horizontal_scroll_offset_px;
        };
        let pinned = self.pinned_horizontal_offset();
        let output = f32::from(self.horizontal_scroll_offset_px - pinned);
        pinned + px((output - view.first_col as f32 * self.metrics.cell_width_f32()).max(0.0))
    }

    pub(super) fn set_horizontal_offset(&mut self, offset: Pixels) {
        self.horizontal_scroll_offset_px = offset;
        if self.long_line_view_active() {
            let output = f32::from(offset - self.pinned_horizontal_offset()).max(0.0);
            let width = self.metrics.cell_width_f32();
            let col = if offset == self.terminal_horizontal_scroll_limit() {
                self.logical_viewport().map_or(0, |view| {
                    view.max_logical_cols.saturating_sub(view.physical_cols)
                })
            } else {
                (output / width).floor() as usize
            };
            self.long_line_view.preferred_output_col = col;
            self.long_line_view.sub_col_px = (output - col as f32 * width).max(0.0);
            self.move_logical_rows(0);
        }
    }

    pub(super) fn refresh_long_line_view(&mut self) {
        if !self.long_line_view_enabled() {
            return;
        }
        if !self.long_line_view_active() {
            if self.long_line_view.viewport.take().is_some() {
                self.long_line_view.release_search();
                self.long_line_view.snapshot = None;
                self.horizontal_scroll_offset_px = self.pinned_horizontal_offset();
                self.horizontal_scrollbar_drag = None;
                self.scrollbar_drag = None;
                self.end_long_line_drag();
            }
            return;
        }
        self.capture_long_lines(self.long_line_view.anchor, 0, true);
    }

    pub(super) fn move_logical_rows(&mut self, delta: i32) {
        self.capture_long_lines(self.long_line_view.anchor, delta, false);
    }

    pub(super) fn seek_long_lines(&mut self, line: Option<i32>, delta: i32) {
        self.clear_smooth_scroll_remainder();
        let anchor = match line {
            Some(grid_line) => LogicalViewportAnchor::Physical {
                grid_line,
                source_id: None,
            },
            None => LogicalViewportAnchor::FollowBottom,
        };
        self.capture_long_lines(anchor, delta, false);
    }

    fn capture_long_lines(&mut self, anchor: LogicalViewportAnchor, delta: i32, refresh: bool) {
        let request = LogicalViewportRequest {
            anchor,
            logical_row_delta: delta,
            viewport_rows: self.snapshot.rows,
            first_col: self.long_line_view.preferred_output_col,
            visible_cols: self.snapshot.cols + 2,
        };
        let mut terminal = if refresh {
            let Some(terminal) = self.terminal.try_lock() else {
                self.render_retry.set(true);
                return;
            };
            terminal
        } else {
            self.terminal.lock()
        };
        let Some(mut view) = terminal.capture_logical_viewport(request) else {
            self.long_line_view.release_search();
            self.long_line_view.viewport = None;
            self.long_line_view.snapshot = None;
            self.horizontal_scroll_offset_px = self.pinned_horizontal_offset();
            return;
        };
        // Clamp the slice, not the preference. Repeating the same navigation request
        // keeps the delta relative to its original anchor, even on short pages.
        let max_col = view.max_logical_cols.saturating_sub(view.physical_cols);
        if request.first_col > max_col {
            let Some(clamped) = terminal.capture_logical_viewport(LogicalViewportRequest {
                first_col: max_col,
                ..request
            }) else {
                return;
            };
            view = clamped;
        }
        let width = self.metrics.cell_width_f32();
        let output = request.first_col as f32 * width + self.long_line_view.sub_col_px.min(width);
        let pinned = if output > 0.0 {
            px(self.timestamp_gutter_width())
        } else {
            self.pinned_horizontal_offset()
        };
        self.horizontal_scroll_offset_px = (pinned + px(output)).min(self.long_line_limit(&view));

        // A bottom-aligned logical page can start in history. Keep the emulator
        // following live output rather than pinning it to that negative top line.
        let offset = match view.anchor {
            LogicalViewportAnchor::FollowBottom => 0,
            LogicalViewportAnchor::Physical { grid_line, .. } => {
                grid_line.saturating_neg().max(0) as usize
            }
        };
        let physical = if offset != self.snapshot.display_offset {
            if self.snapshot_dirty {
                let _ = terminal.snapshot_incremental(&self.snapshot);
            }
            terminal.scroll_to_display_offset(offset);
            Some(terminal.snapshot_consuming_damage())
        } else {
            None
        };
        drop(terminal);
        if let Some(snapshot) = physical {
            self.snapshot = self.stamp_snapshot(snapshot);
            self.snapshot_dirty = false;
        }
        self.long_line_view.anchor = view.anchor;
        self.long_line_view.snapshot = Some(view.to_terminal_snapshot(self.snapshot.generation));
        view.images = Vec::new();
        // Selection-only captures keep the same physical-to-logical mapping.
        if self.long_line_view.clipped.is_some()
            && self.long_line_view.viewport.as_ref().is_none_or(|old| {
                old.physical_cols != view.physical_cols
                    || old.segments != view.segments
                    || old.rows.len() != view.rows.len()
                    || old.rows.iter().zip(&view.rows).any(|(a, b)| {
                        a.segments != b.segments
                            || a.kind != b.kind
                            || a.visible_col_start != b.visible_col_start
                            || a.cells.len() != b.cells.len()
                    })
            })
        {
            self.long_line_view.release_search();
        }
        self.long_line_view.viewport = Some(view);
        self.command_marks_render_cache_dirty = true;
    }

    pub(super) fn long_line_scrollbar(&self) -> Option<TerminalScrollbar> {
        let view = self.logical_viewport()?;
        let interval = self
            .long_line_view
            .drag_start_scrollbar
            .unwrap_or_else(|| LongLineScrollbarDrag::from_view(view));
        interval.scrollbar(self.snapshot.rows as f32 * self.metrics.line_height_f32())
    }

    pub(super) fn begin_long_line_drag(&mut self) {
        self.long_line_view.drag_start_scrollbar = self
            .logical_viewport()
            .map(LongLineScrollbarDrag::from_view);
    }

    pub(super) fn end_long_line_drag(&mut self) {
        self.long_line_view.drag_start_scrollbar = None;
    }

    pub(super) fn drag_long_lines(&mut self, fraction: f32) -> bool {
        let Some(drag) = &mut self.long_line_view.drag_start_scrollbar else {
            return false;
        };
        let travel = drag.total.saturating_sub(drag.covered);
        drag.top = (fraction * travel as f32).round() as usize;
        let line = drag.top as i32 - self.snapshot.scrollback_lines as i32;
        self.seek_long_lines((fraction < 1.0).then_some(line), 0);
        true
    }

    pub(super) fn reveal_long_line_match(&mut self, hit: &TerminalSearchMatch) {
        self.seek_long_lines(Some(hit.line), -((self.snapshot.rows / 3) as i32));
        let Some(view) = self.logical_viewport() else {
            return;
        };
        let Some((row, start)) = view.physical_to_visual(hit.line, hit.start_col) else {
            return;
        };
        if view.rows[row].kind == LogicalRowKind::ActivePhysical {
            return;
        }
        let end = hit
            .ranges
            .iter()
            .filter_map(|range| {
                let (index, last) =
                    view.physical_to_visual(range.line, range.end_col.saturating_sub(1))?;
                (index == row).then_some(last + 1)
            })
            .max()
            .unwrap_or(start + 1);
        let width = self.metrics.cell_width_f32();
        let gutter = self.timestamp_gutter_width();
        let left = gutter + start as f32 * width;
        let right = gutter + end as f32 * width - view.physical_cols as f32 * width;
        let offset = f32::from(self.horizontal_scroll_offset_px).clamp(right.min(left), left);
        let target = px(offset).min(self.long_line_limit(view));
        if target != self.horizontal_scroll_offset_px {
            self.set_horizontal_offset(target);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;

    #[gpui::test]
    fn mode_bypass_resumes_output_and_restores_collapsed_commands(cx: &mut TestAppContext) {
        let (pane, cx) = cx.add_window_view(|window, cx| {
            TerminalPane::new_recording_playback(
                20,
                8,
                TerminalUiPreferences {
                    command_folding_enabled: true,
                    ..Default::default()
                },
                window,
                cx,
            )
            .unwrap()
        });
        pane.update(cx, |pane, cx| {
            pane.command_marks
                .push(command_folding::tests::foldable_mark("cmd"));
            pane.toggle_command_fold("cmd", cx);
            assert!(pane.folding_active());
            let gutter = pane.command_mark_gutter_width();
            assert!(!pane.long_line_view_enabled());
            pane.toggle_long_line_view(cx);
            assert!(pane.long_line_view_active());
            assert!(!pane.folding_active());
            assert_eq!(pane.command_mark_gutter_width(), gutter);
            for mode in [TermMode::ALT_SCREEN, TermMode::MOUSE_MODE] {
                pane.render_mode.insert(mode);
                pane.refresh_long_line_view();
                assert!(pane.long_line_view_enabled());
                assert!(!pane.long_line_view_active());
                assert!(std::ptr::eq(pane.displayed_snapshot(), &pane.snapshot));
                pane.render_mode.remove(mode);
                pane.refresh_long_line_view();
                assert!(pane.long_line_view_active());
                assert!(pane.displayed_snapshot().lines[0].active_input);
            }
            pane.toggle_long_line_view(cx);
            assert!(!pane.long_line_view_enabled());
            assert!(pane.folding_active());
            assert_eq!(
                pane.collapsed_command_ids(),
                HashSet::from(["cmd".to_owned()])
            );
        });
    }

    #[gpui::test]
    fn physical_thumb_freezes_across_wraps_and_short_pages_restore_column(cx: &mut TestAppContext) {
        let (pane, cx) = cx.add_window_view(|window, cx| {
            TerminalPane::new_recording_playback(10, 4, Default::default(), window, cx).unwrap()
        });
        pane.update(cx, |pane, cx| {
            let snapshot = {
                let mut terminal = pane.terminal.lock();
                terminal.feed_recording_output(
                    b"0123456789abcdefghijABCDEFGHIJ\r\n1\r\n2\r\n3\r\n4\r\n5\r\n6\r\n7\r\n8\r\n$",
                );
                terminal.snapshot()
            };
            pane.snapshot = pane.stamp_snapshot(snapshot);
            pane.toggle_terminal_timestamps(cx);
            pane.set_long_line_view(true, cx);
            let track = 4.0 * pane.metrics.line_height_f32();
            let check = |pane: &TerminalPane, frac: f32, height_ratio: f32| {
                let bar = pane.long_line_scrollbar().unwrap();
                let expected_h =
                    (track * height_ratio).clamp(SCROLLBAR_MIN_THUMB.min(track), track);
                let expected_top = (track - expected_h) * frac;
                assert!((bar.height - expected_h).abs() < 0.01);
                assert!((bar.top - expected_top).abs() < 0.01);
            };
            check(pane, 1.0, 4.0 / 12.0);
            pane.seek_long_lines(Some(-8), 0);
            check(pane, 0.0, 6.0 / 12.0);
            let gutter = px(pane.timestamp_gutter_width());
            let limit = gutter + px(20.0 * pane.metrics.cell_width_f32());
            assert_eq!(pane.terminal_horizontal_scroll_limit(), limit);
            pane.set_horizontal_offset(limit);
            assert_eq!(pane.displayed_snapshot().lines[0].text(), "ABCDEFGHIJ");
            pane.begin_long_line_drag();
            pane.drag_long_lines(0.5);
            check(pane, 0.5, 0.5);
            assert_eq!(pane.horizontal_scroll_offset_px, gutter);
            pane.drag_long_lines(1.0);
            check(pane, 1.0, 0.5);
            pane.end_long_line_drag();
            check(pane, 1.0, 4.0 / 12.0);
            pane.seek_long_lines(Some(-8), 0);
            assert_eq!(pane.displayed_snapshot().lines[0].text(), "ABCDEFGHIJ");
            pane.toggle_long_line_view(cx);
            assert_eq!(pane.horizontal_scroll_offset_px, gutter);
            assert_eq!(pane.snapshot.display_offset, 8);
        });
    }
}
