// Keep one previous parser and grid, not a visible-text approximation.
struct PlaybackCheckpoint {
    term: Arc<FairMutex<Term<LocalEventListener>>>,
    size: TerminalSize,
    engine: TerminalEngine,
    graphics: TerminalGraphicsState,
    shell_integration: TerminalShellIntegration,
}

struct PlaybackTerminalSession {
    checkpoint: Option<PlaybackCheckpoint>,
    term: Arc<FairMutex<Term<LocalEventListener>>>,
    listener: LocalEventListener,
    event_rx: LocalEventReceiver,
    pending_events: Vec<TerminalEvent>,
    size: TerminalSize,
    graphics_options: GraphicsOptions,
    engine: TerminalEngine,
    graphics: TerminalGraphicsState,
    palette: TerminalPalette,
    unicode_width_policy: crate::UnicodeWidthPolicy,
    shell_integration: TerminalShellIntegration,
    scrollback_lines: usize,
}

impl PlaybackTerminalSession {
    fn new(
        cols: usize,
        rows: usize,
        mut graphics_options: GraphicsOptions,
        scrollback_lines: usize,
    ) -> Self {
        // A recording must not inherit a live session's local file grant.
        graphics_options.kitty_file_transmission = KittyFileTransmissionControl::new();
        let (listener, event_rx) = local_event_channel();
        let (cols, rows) = if oxideterm_terminal_recording::valid_size(cols, rows) {
            (cols, rows)
        } else {
            (80, 24)
        };
        let size = TerminalSize {
            cols: cols.max(2),
            rows: rows.max(2),
            cell_width: 0,
            cell_height: 0,
        };
        let term = Arc::new(FairMutex::new(Term::new(
            playback_config(scrollback_lines),
            &size,
            listener.clone(),
        )));
        Self {
            checkpoint: None,
            term,
            listener,
            event_rx,
            pending_events: Vec::new(),
            size,
            graphics_options: graphics_options.clone(),
            engine: TerminalEngine::new(graphics_options),
            graphics: crate::desktop_graphics_state(),
            palette: TerminalPalette::default(),
            unicode_width_policy: crate::UnicodeWidthPolicy::default(),
            shell_integration: TerminalShellIntegration::default(),
            scrollback_lines,
        }
    }

    fn reset(&mut self, cols: usize, rows: usize) {
        if !oxideterm_terminal_recording::valid_size(cols, rows) {
            return;
        }
        self.size.cols = cols.max(2);
        self.size.rows = rows.max(2);
        let mut config = playback_config(self.scrollback_lines);
        config.unicode_width_policy = self.unicode_width_policy;
        self.term = Arc::new(FairMutex::new(Term::new(
            config,
            &self.size,
            self.listener.clone(),
        )));
        self.engine = TerminalEngine::new(self.graphics_options.clone());
        self.graphics = crate::desktop_graphics_state();
        self.shell_integration = TerminalShellIntegration::default();
        self.pending_events.clear();
        while self.event_rx.try_recv().is_ok() {}
    }

    fn feed_output(&mut self, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        self.dispatch_output(Input::Bytes(bytes));
        if self.engine.sync_deadline().is_some() {
            self.listener.send_event(AlacEvent::Wakeup);
        }
    }

    fn flush_frame(&mut self, eof: bool) -> bool {
        if !self.engine.sync_due(eof) {
            return false;
        }
        self.dispatch_output(Input::flush(eof));
        true
    }

    fn dispatch_output(&mut self, input: Input<'_>) {
        let mut term = self.term.lock();
        self.engine.dispatch(
            &mut term,
            self.size,
            input,
            GraphicsTarget::Direct(&mut self.graphics),
            |segment| match segment {
                Dispatch::Text {
                    parser,
                    term,
                    bytes: terminal_bytes,
                    proof,
                } => {
                    self.shell_integration
                        .advance_observed(parser, term, oxideterm_terminal_engine::ShellInput::new(
                            terminal_bytes, None, proof,
                        ), false, |event| {
                            self.pending_events.push(event)
                        });
                }
                Dispatch::Flush { parser, term } => {
                    self.shell_integration.advance_observed(
                        parser, term, oxideterm_terminal_engine::ShellInput::sync_flush(), false,
                        |event| self.pending_events.push(event),
                    );
                }
                // Replay has no peer and must never send live protocol replies.
                Dispatch::Reply(_) => {}
            },
        );
    }

    fn drain_alacritty_events(&mut self) -> bool {
        let mut changed = false;
        while let Ok(event) = self.event_rx.try_recv() {
            match event {
                AlacEvent::Title(title) => {
                    self.pending_events.push(TerminalEvent::TitleChanged(title));
                }
                AlacEvent::ResetTitle => {
                    self.pending_events.push(TerminalEvent::TitleReset);
                }
                AlacEvent::Bell => {
                    self.pending_events.push(TerminalEvent::Bell);
                }
                AlacEvent::MimeClipboard(_) | AlacEvent::ProgramResume(_) => {},
                AlacEvent::Notification(_) | AlacEvent::Activity(_) => {},
                AlacEvent::Wakeup => {
                    self.pending_events.push(TerminalEvent::Wakeup);
                    changed = true;
                }
                AlacEvent::MouseCursorDirty => {
                    // Scrolling and mouse-mode changes need repainting, not content invalidation.
                    self.pending_events.push(TerminalEvent::Wakeup);
                }
                AlacEvent::CursorBlinkingChange => {
                    let blinking = self.term.lock().cursor_style().blinking;
                    self.pending_events
                        .push(TerminalEvent::BlinkChanged(blinking));
                    changed = true;
                }
                // Replays cannot read or write the host clipboard or reply to a peer.
                _ => {}
            }
        }
        changed
    }

    fn search_matches(&self, query: &str) -> Vec<TerminalSearchMatch> {
        let term = self.term.lock();
        search_matches_from_term(&term, self.size.cols, query)
    }
}

#[cfg(test)]
mod recording_capture_tests {
    use super::*;

    #[test]
    fn playback_renders_without_creating_a_live_audit_session() {
        let mut playback =
            TerminalSession::recording_playback(20, 4, GraphicsOptions::default(), 100);
        assert!(playback.audit_context().is_none());
        playback.feed_recording_output(b"replayed output");
        assert!(playback.buffer_text().contains("replayed output"));
        playback.feed_recording_output(b"\x1b[?2026h\r\nlast");
        assert!(!playback.buffer_text().contains("last"));
        assert!(playback.finish_recording_output());
        assert!(playback.buffer_text().contains("last"));
        playback.feed_recording_output(b"\x1b[?2026hstale");
        playback.reset_recording_playback(20, 4);
        playback.feed_recording_output(b"fresh");
        assert!(!playback.finish_recording_output());
        assert_eq!(playback.buffer_text().trim(), "fresh");
        assert!(playback.audit_context().is_none());
    }
}

impl TerminalSessionBackend for PlaybackTerminalSession {
    fn kind(&self) -> TerminalSessionKind {
        TerminalSessionKind::LocalPty
    }

    fn title(&self) -> Option<String> {
        Some("Recording".to_string())
    }

    fn lifecycle(&self) -> TerminalLifecycle {
        TerminalLifecycle::Exited(Some(0))
    }

    fn is_interactive(&self) -> bool {
        false
    }

    fn process_info(&self) -> TerminalProcessInfo {
        TerminalProcessInfo::default()
    }

    fn refresh_process_info(&mut self) {}

    fn pending_output_flush_delay(&self) -> Option<Duration> {
        self.engine.sync_delay()
    }

    fn read_pending(&mut self) -> bool {
        let flushed = self.flush_frame(false);
        self.drain_alacritty_events() || flushed
    }

    fn read_pending_with_budget(&mut self, _budget: TerminalDrainBudget) -> TerminalDrainReport {
        let changed = self.read_pending();
        let mut report = TerminalDrainReport::default();
        if changed {
            report.mark_changed();
        }
        report
    }

    fn activity_receiver(&self) -> TerminalActivityReceiver {
        self.event_rx.activity_receiver()
    }

    fn take_events(&mut self) -> Vec<TerminalEvent> {
        self.drain_alacritty_events();
        std::mem::take(&mut self.pending_events)
    }

    fn write_input(&mut self, _bytes: &[u8]) -> Result<()> {
        Ok(())
    }

    fn write_protocol_bytes(&mut self, _bytes: &[u8]) -> Result<()> {
        Ok(())
    }

    fn write_text(&mut self, _text: &str) -> Result<()> {
        Ok(())
    }

    fn paste_text(&mut self, _text: &str) -> Result<()> {
        Ok(())
    }

    fn set_graphics_limits(&mut self, limits: crate::GraphicsLimits) {
        self.graphics_options.set_limits(limits);
        self.engine.set_graphics_limits(limits, GraphicsTarget::Direct(&mut self.graphics));
        if let Some(checkpoint) = &mut self.checkpoint {
            checkpoint.engine.set_graphics_limits(limits, GraphicsTarget::Direct(&mut checkpoint.graphics));
        }
    }

    fn set_palette(&mut self, palette: TerminalPalette) {
        if self.palette == palette {
            return;
        }
        self.palette = palette;
        // Unchanged rows still hold colors resolved from the old palette.
        self.term.lock().mark_fully_damaged();
    }

    fn set_unicode_width_policy(&mut self, policy: crate::UnicodeWidthPolicy) {
        self.unicode_width_policy = policy;
        self.term.lock().set_unicode_width_policy(policy);
    }

    fn set_encoding(&mut self, _encoding: TerminalEncoding) {}

    fn feed_recording_output(&mut self, bytes: &[u8]) {
        self.feed_output(bytes);
    }

    fn finish_recording_output(&mut self) -> bool {
        self.flush_frame(true)
    }

    fn swap_playback_checkpoint(&mut self, cols: usize, rows: usize, restore: bool) {
        if !oxideterm_terminal_recording::valid_size(cols, rows) {
            return;
        }
        let mut other = if restore {
            self.checkpoint
                .take()
                .expect("cursor owns a playback checkpoint")
        } else {
            let size = TerminalSize {
                cols: cols.max(2),
                rows: rows.max(2),
                cell_width: 0,
                cell_height: 0,
            };
            let mut config = playback_config(self.scrollback_lines);
            config.unicode_width_policy = self.unicode_width_policy;
            PlaybackCheckpoint {
                term: Arc::new(FairMutex::new(Term::new(
                    config,
                    &size,
                    self.listener.clone(),
                ))),
                size,
                engine: TerminalEngine::new(self.graphics_options.clone()),
                graphics: crate::desktop_graphics_state(),
                shell_integration: TerminalShellIntegration::default(),
            }
        };
        std::mem::swap(&mut self.term, &mut other.term);
        std::mem::swap(&mut self.size, &mut other.size);
        std::mem::swap(&mut self.engine, &mut other.engine);
        std::mem::swap(&mut self.graphics, &mut other.graphics);
        std::mem::swap(&mut self.shell_integration, &mut other.shell_integration);
        self.checkpoint = Some(other);
        self.term
            .lock()
            .set_unicode_width_policy(self.unicode_width_policy);
        self.pending_events.clear();
        while self.event_rx.try_recv().is_ok() {}
    }

    fn reset_recording_playback(&mut self, cols: usize, rows: usize) {
        self.checkpoint = None;
        self.reset(cols, rows);
    }

    fn mode(&self) -> TermMode {
        *self.term.lock().mode()
    }

    fn set_focused(&mut self, _focused: bool) -> Result<()> {
        Ok(())
    }

    fn resize_with_cell_size(&mut self, resize: TerminalResize) -> Result<()> {
        anyhow::ensure!(
            oxideterm_terminal_recording::valid_size(resize.cols, resize.rows),
            "Invalid playback dimensions"
        );
        let next = TerminalSize {
            cols: resize.cols,
            rows: resize.rows,
            cell_width: resize.cell_width,
            cell_height: resize.cell_height,
        };
        let grid_changed = next.cols != self.size.cols || next.rows != self.size.rows;
        if grid_changed {
            let mut term = self.term.lock();
            term.resize(next);
            self.shell_integration
                .reflow_command_marks(&term, |event| self.pending_events.push(event));
            // Playback applies placements but has no live peer for replies.
            let _ = self.engine.sync_graphics(&mut self.graphics);
        }
        self.size = next;
        Ok(())
    }

    fn scroll_lines(&mut self, delta: i32) {
        if delta != 0 {
            self.term.lock().scroll_display(Scroll::Delta(delta));
        }
    }

    fn scroll_lines_snapshot_incremental(
        &mut self,
        delta: i32,
        previous: &TerminalSnapshot,
    ) -> TerminalSnapshot {
        scroll_snapshot_from_term(
            &mut self.term.lock(),
            self.size,
            &self.graphics,
            &self.palette,
            delta,
            previous,
        )
    }

    fn page_up(&mut self) {
        self.term.lock().scroll_display(Scroll::PageUp);
    }

    fn page_down(&mut self) {
        self.term.lock().scroll_display(Scroll::PageDown);
    }

    fn scroll_to_top(&mut self) {
        self.term.lock().scroll_display(Scroll::Top);
    }

    fn scroll_to_bottom(&mut self) {
        self.term.lock().scroll_display(Scroll::Bottom);
    }

    fn scroll_to_display_offset(&mut self, offset: usize) {
        let mut term = self.term.lock();
        let max_offset = term.total_lines().saturating_sub(term.screen_lines());
        let target = offset.min(max_offset);
        let current = term.grid().display_offset();
        let delta = target as i32 - current as i32;
        if delta != 0 {
            term.scroll_display(Scroll::Delta(delta));
        }
    }

    fn retained_grid_bounds(&self) -> TerminalRetainedBounds {
        retained_grid_bounds_from_term(&self.term.lock())
    }

    fn extract_grid_text(&self, request: GridTextExtractRequest) -> GridTextExtractResult {
        extract_grid_text_from_term(&self.term.lock(), request)
    }

    fn search_matches(&self, query: &str) -> Vec<TerminalSearchMatch> {
        PlaybackTerminalSession::search_matches(self, query)
    }

    fn search_source(&self) -> Option<crate::TerminalSearchSource> {
        Some(crate::TerminalSearchSource::new(
            self.term.clone(),
            self.size.cols,
        ))
    }

    fn set_selection(&self, selection: Option<crate::TerminalSelectionRange>) {
        crate::selection::set_term_selection(&mut self.term.lock(), selection);
    }

    fn selection(&self) -> Option<crate::TerminalSelectionRange> {
        crate::selection::term_selection(&self.term.lock())
    }

    fn clear_buffer(&mut self) {
        let mut term = self.term.lock();
        clear_terminal_buffer(&mut term);
        self.graphics.clear();
    }

    fn history_capture(
        &self,
        alternate: bool,
        screen: bool,
        previous: Option<&crate::TerminalHistoryStamp>,
        byte_limit: usize,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<crate::TerminalHistoryCapture, crate::TerminalHistoryError> {
        let term = self.term.clone();
        let term = term.lock();
        crate::history::freeze_history(&term, alternate, screen, previous, byte_limit, cancelled)
    }

    fn buffer_text(&self) -> String {
        let term = self.term.lock();
        terminal_buffer_text_from_term(&term, self.size.cols)
    }

    fn snapshot(&self) -> TerminalSnapshot {
        let term = self.term.lock();
        snapshot_from_term(&term, self.size, &self.graphics, &self.palette)
    }

    fn snapshot_consuming_damage(&self) -> TerminalSnapshot {
        let mut term = self.term.lock();
        oxideterm_terminal_emulator::convert::snapshot_consuming_damage(&mut term, self.size, &self.graphics, &self.palette)
    }

    fn snapshot_incremental(&self, previous: &TerminalSnapshot) -> TerminalSnapshot {
        let mut term = self.term.lock();
        incremental_snapshot_from_term(
            &mut term,
            self.size,
            &self.graphics,
            &self.palette,
            previous,
        )
    }

    fn capture_logical_viewport(
        &self,
        request: crate::LogicalViewportRequest,
    ) -> Option<crate::LogicalViewport> {
        Some(oxideterm_terminal_emulator::logical_viewport::capture_logical_viewport_with_graphics(
            &self.term.lock(),
            &self.palette,
            request,
            &self.graphics,
        ))
    }

    fn try_fold_access(&self, access: FoldAccess<'_>) -> Option<()> {
        let mut term = self.term.try_lock_unfair()?;
        access.visit(&mut term, self.size, &self.graphics, &self.palette);
        Some(())
    }

    fn snapshot_with_display_offset(
        &self,
        display_offset: usize,
        rows: usize,
        previous: Option<&TerminalSnapshot>,
    ) -> TerminalSnapshot {
        let term = self.term.lock();
        snapshot_from_term_with_display_offset(
            &term,
            self.size,
            &self.graphics,
            &self.palette,
            display_offset,
            rows,
            previous,
        )
    }

    fn terminate_active_task(&mut self) -> Result<()> {
        Ok(())
    }

    fn kill_active_task(&mut self) -> Result<()> {
        Ok(())
    }

    fn shutdown(&mut self) {}
}

fn playback_config(scrollback_lines: usize) -> Config {
    let mut config = Config::default();
    config.scrolling_history = scrollback_lines;
    config.kitty_keyboard = true;
    config.osc52 = oxideterm_terminal_engine::screen::Osc52::Disabled;
    config
}
