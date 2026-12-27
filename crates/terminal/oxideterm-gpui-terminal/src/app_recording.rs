#[cfg(feature = "bench")]
#[doc(hidden)]
#[derive(Clone, Copy, Debug, Default)]
pub struct TerminalPlaybackUpdateTimings {
    pub terminal_lock: Duration,
    pub parse_and_grid: Duration,
    pub event_extraction: Duration,
    pub gpui_state_update: Duration,
}

impl TerminalPane {
    pub fn recording_status(&self) -> TerminalRecordingStatus {
        self.recorder
            .as_ref()
            .map(TerminalRecorder::status)
            .unwrap_or_default()
    }

    pub fn start_recording(&mut self, title: Option<String>, cx: &mut Context<Self>) -> bool {
        if self.recorder.is_some() || self.recording_playback || self.terminal_exited {
            return false;
        }
        let context = self.terminal.lock().audit_context();
        let audit = oxideterm_audit::AuditOperation::in_request(
            context.as_ref(),
            oxideterm_audit::AuditCategory::Automation,
            "terminal_recording_start",
            None,
        );
        let options = TerminalRecordingOptions {
            title,
            capture_input: false,
            theme: Some(TerminalRecordingTheme {
                fg: hex_color(self.preferences.theme.foreground),
                bg: hex_color(self.preferences.theme.background),
                palette: asciicast_palette(self.preferences.theme.tokens.terminal),
            }),
        };
        let recorder = TerminalRecorder::try_live(self.snapshot.cols, self.snapshot.rows, options)
            .ok()
            .filter(|r| {
                self.terminal
                    .lock()
                    .set_manual_recording(Some(r.feed()))
                    .is_ok()
            });
        self.recorder = recorder;
        if self.recorder.is_none() {
            audit.finish(
                oxideterm_audit::AuditOutcome::Failed,
                oxideterm_audit::AuditEvidence::Lifecycle,
                None,
                None,
            );
            return false;
        }
        audit.finish(
            oxideterm_audit::AuditOutcome::Succeeded,
            oxideterm_audit::AuditEvidence::Lifecycle,
            None,
            None,
        );
        cx.emit(TerminalPaneEvent::RecordingStatusChanged);
        cx.notify();
        true
    }

    pub fn recording_interrupted(&self) -> bool {
        self.recorder
            .as_ref()
            .is_some_and(TerminalRecorder::interrupted)
    }

    pub fn pause_recording(&mut self, cx: &mut Context<Self>) -> bool {
        self.set_recording_paused(true, cx)
    }
    pub fn resume_recording(&mut self, cx: &mut Context<Self>) -> bool {
        self.set_recording_paused(false, cx)
    }
    fn set_recording_paused(&mut self, paused: bool, cx: &mut Context<Self>) -> bool {
        let Some(recorder) = self.recorder.as_mut() else {
            return false;
        };
        if (recorder.status().state == TerminalRecordingState::Paused) == paused {
            return true;
        }
        let mut terminal = self.terminal.lock();
        let context = terminal.audit_context();
        let audit = oxideterm_audit::AuditOperation::in_request(
            context.as_ref(),
            oxideterm_audit::AuditCategory::Automation,
            if paused {
                "terminal_recording_pause"
            } else {
                "terminal_recording_resume"
            },
            None,
        );
        let success = terminal
            .set_manual_recording((!paused).then(|| recorder.feed()))
            .is_ok();
        drop(terminal);
        audit.finish(
            if success {
                oxideterm_audit::AuditOutcome::Succeeded
            } else {
                oxideterm_audit::AuditOutcome::Failed
            },
            oxideterm_audit::AuditEvidence::Lifecycle,
            None,
            None,
        );
        if success {
            recorder.set_live_paused(paused);
            cx.emit(TerminalPaneEvent::RecordingStatusChanged);
            cx.notify();
        }
        success
    }

    fn take_recorder(&mut self, cx: &mut Context<Self>) -> Option<TerminalRecorder> {
        let recording = self.recorder.as_ref()?;
        if recording.status().state == TerminalRecordingState::Recording
            && self.terminal.lock().set_manual_recording(None).is_err()
            && !self.terminal_exited
        {
            return None;
        }
        cx.emit(TerminalPaneEvent::RecordingStatusChanged);
        cx.notify();
        self.recorder.take()
    }
    pub fn discard_recording(&mut self, cx: &mut Context<Self>) -> bool {
        if self.take_recorder(cx).is_none() {
            return false;
        }
        let context = self.terminal.lock().audit_context();
        oxideterm_audit::AuditOperation::in_request(
            context.as_ref(),
            oxideterm_audit::AuditCategory::Automation,
            "terminal_recording_discard",
            None,
        )
        .finish(
            oxideterm_audit::AuditOutcome::Succeeded,
            oxideterm_audit::AuditEvidence::Lifecycle,
            None,
            None,
        );
        true
    }

    pub fn finish_recording(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Option<oxideterm_terminal_recording::PendingCast> {
        let recorder = self.take_recorder(cx)?;
        let context = self.terminal.lock().audit_context();
        let audit = oxideterm_audit::AuditOperation::in_request(
            context.as_ref(),
            oxideterm_audit::AuditCategory::Automation,
            "terminal_recording_stop",
            None,
        );
        let pending = recorder.finish();
        audit.finish(
            oxideterm_audit::AuditOutcome::Succeeded,
            oxideterm_audit::AuditEvidence::Lifecycle,
            None,
            None,
        );
        Some(pending)
    }

    // The MCP adapter still consumes a contiguous artifact. Interactive saves
    // transfer PendingCast to the background exporter instead.
    pub fn stop_recording(&mut self, cx: &mut Context<Self>) -> Option<String> {
        self.finish_recording(cx)?
            .wait()
            .and_then(|mut cast| cast.content(usize::MAX))
            .ok()
    }

    pub fn use_recorded_grid(&mut self) {
        self.cast_grid = true;
        self.pending_pty_resize = None;
        self.pty_resize_task = None;
    }

    pub(crate) fn swap_cast_checkpoint(
        &mut self,
        cols: usize,
        rows: usize,
        restore: bool,
        cx: &mut Context<Self>,
    ) {
        let snapshot = {
            let mut terminal = self.terminal.lock();
            terminal.swap_playback_checkpoint(cols, rows, restore);
            terminal.snapshot_consuming_damage()
        };
        self.snapshot = self.stamp_snapshot(snapshot);
        self.set_selection(None);
        self.mark_terminal_content_changed(cx);
        cx.notify();
    }

    pub(crate) fn apply_cast_batch(
        &mut self,
        events: &[oxideterm_terminal_recording::AsciicastEvent],
        cx: &mut Context<Self>,
    ) -> usize {
        use oxideterm_terminal_recording::{AsciicastEventKind, parse_cast_resize};
        let start = Instant::now();
        let mut bytes = 0;
        let mut applied = 0;
        let mut resized = false;
        let mut terminal = self.terminal.lock();
        for event in events.iter().take(256) {
            if applied > 0
                && (start.elapsed() >= Duration::from_millis(4) || bytes + event.data.len() > 65536)
            {
                break;
            }
            match event.kind {
                AsciicastEventKind::Output => terminal.feed_recording_output(event.data.as_bytes()),
                AsciicastEventKind::Resize => {
                    if let Some((cols, rows)) = parse_cast_resize(&event.data) {
                        if terminal.resize_with_cell_size(cols, rows, 0, 0).is_ok() {
                            resized = true;
                        }
                    }
                }
                AsciicastEventKind::Input => {}
            }
            bytes += event.data.len();
            applied += 1;
        }
        let _ = terminal.take_events();
        let snapshot = resized.then(|| terminal.snapshot_consuming_damage());
        drop(terminal);
        if let Some(snapshot) = snapshot {
            self.snapshot = self.stamp_snapshot(snapshot);
        }
        self.snapshot_dirty = true;
        self.mark_terminal_content_changed(cx);
        cx.notify();
        applied
    }

    pub fn reset_recording_playback(&mut self, cols: usize, rows: usize, cx: &mut Context<Self>) {
        let snapshot = {
            let mut terminal = self.terminal.lock();
            terminal.reset_recording_playback(cols, rows);
            terminal.snapshot_consuming_damage()
        };
        self.snapshot = self.stamp_snapshot(snapshot);
        self.mark_terminal_content_changed(cx);
        self.set_selection(None);
        self.set_search_query(None, None, cx);
        cx.notify();
    }

    pub fn finish_recording_output(&mut self, cx: &mut Context<Self>) {
        {
            let mut terminal = self.terminal.lock();
            if !terminal.finish_recording_output() {
                return;
            }
            let _ = terminal.take_events();
        }
        self.snapshot_dirty = true;
        self.mark_terminal_content_changed(cx);
        cx.notify();
    }

    pub fn feed_recording_output(&mut self, bytes: &[u8], cx: &mut Context<Self>) {
        {
            let mut terminal = self.terminal.lock();
            terminal.feed_recording_output(bytes);
            let _ = terminal.take_events();
        }
        // Match live PTY output: multiple updates may coalesce before the visible pane builds one
        // latest incremental snapshot during render.
        self.snapshot_dirty = true;
        self.mark_terminal_content_changed(cx);
        cx.notify();
    }

    #[cfg(feature = "bench")]
    #[doc(hidden)]
    pub fn feed_benchmark_output(&mut self, bytes: &[u8], cx: &mut Context<Self>) {
        // Recording playback intentionally discards events; command-aware benchmarks need the
        // same shell integration event handling as live output before building the next frame.
        let events = {
            let mut terminal = self.terminal.lock();
            terminal.feed_recording_output(bytes);
            terminal.take_events()
        };
        for event in events {
            self.handle_terminal_event(event, cx);
        }
        self.snapshot_dirty = true;
        self.mark_terminal_content_changed(cx);
        cx.notify();
    }

    #[cfg(feature = "bench")]
    #[doc(hidden)]
    pub fn enable_benchmark_performance_metrics(&mut self) {
        // Benchmark collection is separate from the visible overlay so diagnostic chrome does
        // not change the scene whose layout and paint cost is being measured.
        self.benchmark_performance_metrics_enabled = true;
    }

    #[cfg(feature = "bench")]
    #[doc(hidden)]
    pub fn benchmark_select_cells(&mut self, row: usize, col: usize, cx: &mut Context<Self>) {
        use crate::terminal_view::{TerminalGridPoint, TerminalSelectionMode};
        // Synthetic fixtures stay at the live viewport; use the same selection
        // update as pointer dragging without clipboard or autoscroll side effects.
        assert_eq!(self.snapshot.display_offset, 0);
        self.set_selection(Some(TerminalSelection {
            anchor: TerminalGridPoint { line: 0, col: 0 },
            head: TerminalGridPoint {
                line: row as i32,
                col,
            },
            mode: TerminalSelectionMode::Simple,
        }));
        cx.notify();
    }

    #[cfg(feature = "bench")]
    #[doc(hidden)]
    pub fn benchmark_scroll_pixels(&mut self, delta: f32, cx: &mut Context<Self>) -> usize {
        self.handle_scroll(
            &gpui::ScrollEvent {
                position: gpui::point(gpui::px(32.), gpui::px(32.)),
                delta: gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(delta))),
                touch_phase: gpui::TouchPhase::Moved,
                ..Default::default()
            },
            cx,
        );
        self.visible_scroll_offset()
    }

    #[cfg(feature = "bench")]
    #[doc(hidden)]
    pub fn benchmark_render_stage_micros(&self) -> (u64, u64, u64, u64, u64) {
        let performance = self.layout_cache.borrow().performance();
        (
            self.render_stats.snapshot_micros,
            self.benchmark_backend_snapshot_micros,
            self.benchmark_snapshot_state_micros,
            performance.layout_micros,
            performance.paint_micros,
        )
    }

    #[cfg(feature = "bench")]
    #[doc(hidden)]
    pub fn benchmark_link_stage_micros(&self) -> u64 {
        self.layout_cache.borrow().performance().links_micros
    }

    #[cfg(feature = "bench")]
    #[doc(hidden)]
    pub fn benchmark_layer_counts(&self) -> (u64,u64,u64,u64) {
        let metrics = self.layout_cache.borrow().performance();
        (metrics.text_frames_reused,metrics.text_frames_built,metrics.text_rows_replayed,metrics.text_rows_painted)
    }

    #[cfg(feature = "bench")]
    #[doc(hidden)]
    pub fn benchmark_layout_cache_hit_percent(&self) -> u8 {
        self.layout_cache.borrow().performance().cache_hit_percent
    }

    #[cfg(feature = "bench")]
    #[doc(hidden)]
    pub fn benchmark_semantic_stage_micros(&self) -> (u64, u64, usize) {
        let performance = self.layout_cache.borrow().performance();
        (
            performance.semantic_roles_micros,
            performance.highlights_micros,
            performance.semantic_command_lines,
        )
    }

    #[cfg(feature = "bench")]
    #[doc(hidden)]
    pub fn feed_recording_output_profiled(
        &mut self,
        bytes: &[u8],
        cx: &mut Context<Self>,
    ) -> TerminalPlaybackUpdateTimings {
        // Stage clocks are opt-in benchmark work; the production feed path above remains free of
        // timing calls and uses the same operation order.
        let lock_started = Instant::now();
        let mut terminal = self.terminal.lock();
        let terminal_lock = lock_started.elapsed();

        let parse_started = Instant::now();
        terminal.feed_recording_output(bytes);
        let parse_and_grid = parse_started.elapsed();

        let events_started = Instant::now();
        let _ = terminal.take_events();
        let event_extraction = events_started.elapsed();

        drop(terminal);

        let state_started = Instant::now();
        self.snapshot_dirty = true;
        self.mark_terminal_content_changed(cx);
        cx.notify();
        let gpui_state_update = state_started.elapsed();

        TerminalPlaybackUpdateTimings {
            terminal_lock,
            parse_and_grid,
            event_extraction,
            gpui_state_update,
        }
    }

    pub fn resize_recording_playback(&mut self, cols: usize, rows: usize, cx: &mut Context<Self>) {
        let snapshot = {
            let mut terminal = self.terminal.lock();
            let _ = terminal.resize_with_cell_size(cols, rows, 0, 0);
            terminal.snapshot_consuming_damage()
        };
        self.snapshot = self.stamp_snapshot(snapshot);
        self.mark_terminal_content_changed(cx);
        cx.notify();
    }
}

fn asciicast_palette(theme: oxideterm_theme::TerminalTheme) -> String {
    // Asciicast v2 themes require all 16 ANSI colors when a theme object is present.
    [
        theme.black,
        theme.red,
        theme.green,
        theme.yellow,
        theme.blue,
        theme.magenta,
        theme.cyan,
        theme.white,
        theme.bright_black,
        theme.bright_red,
        theme.bright_green,
        theme.bright_yellow,
        theme.bright_blue,
        theme.bright_magenta,
        theme.bright_cyan,
        theme.bright_white,
    ]
    .map(hex_color)
    .join(":")
}
