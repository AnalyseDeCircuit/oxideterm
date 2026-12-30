// Method bodies shared verbatim by the raw byte-stream sessions.
//
// `SerialSession` and `BleSession` drive the same terminal pipeline over
// different transports, so every method here must stay transport-agnostic:
// it may only touch session fields that both structs own with identical
// types, and helpers that exist on both sessions. Transport-specific
// behavior (worker event pumping, send paths, lifecycle teardown) stays in
// each session file. A change made here applies to both sessions at once,
// which is the point: the copies used to drift independently.
//
// `session.rs` includes this file textually before `serial.rs` and
// `ble.rs`, so the macros are in scope for both sessions.

/// TerminalSessionBackend methods shared verbatim by SerialSession and BleSession.
macro_rules! raw_stream_backend_methods {
() => {
    fn activity_receiver(&self) -> TerminalActivityReceiver {
        self.event_rx.activity_receiver()
    }

    fn history_capture(
        &self,
        alternate: bool,
        screen: bool,
        previous: Option<&crate::TerminalHistoryStamp>,
        byte_limit: usize,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<crate::TerminalHistoryCapture, crate::TerminalHistoryError> {
        let term = self.term.lock();
        crate::history::freeze_history(
            &term, alternate, screen, previous, byte_limit, cancelled,
        )
    }

    fn buffer_text(&self) -> String {
        let term = self.term.lock();
        terminal_buffer_text_from_term(&term, self.resize.cols)
    }

    fn clear_buffer(&mut self) {
        let mut term = self.term.lock();
        clear_terminal_buffer(&mut term);
        self.graphics.clear();
    }

    fn command_output_text(&self, mark: &TerminalCommandMark) -> String {
        let term = self.term.lock();
        command_output_text_from_term(&term, mark)
    }

    fn finish_modem_transfer(&mut self) {
        let trailing_output = self.modem_consumer.finish_transfer();
        self.feed_plain_transport_output(&trailing_output);
    }

    fn feed_local_display(&mut self, bytes: &[u8]) {
        // Local display output renders on the screen but must stay out of
        // recording, session logs, and the device stream (remote_output=false).
        self.feed_display_output(bytes, false);
    }

    fn interrupt_modem_transfer(&mut self) {
        self.modem_consumer.interrupt_transfer();
    }

    fn kill_active_task(&mut self) -> Result<()> {
        self.write_protocol_bytes(b"\x03")
    }

    fn lifecycle(&self) -> TerminalLifecycle {
        self.lifecycle.clone()
    }

    fn mode(&self) -> TermMode {
        *self.term.lock().mode()
    }

    fn page_down(&mut self) {
        self.term.lock().scroll_display(Scroll::PageDown);
    }

    fn page_up(&mut self) {
        self.term.lock().scroll_display(Scroll::PageUp);
    }

    fn paste_text(&mut self, text: &str) -> Result<()> {
        let bytes = self
            .input_encoder
            .encode_paste(text, self.mode().contains(TermMode::BRACKETED_PASTE));
        self.write_input(&bytes)
    }

    fn pending_output_flush_delay(&self) -> Option<Duration> {
        self.modem_consumer.pending_plain_output_delay().into_iter().chain(self.engine.sync_delay()).min()
    }

    fn process_info(&self) -> TerminalProcessInfo {
        TerminalProcessInfo::default()
    }

    fn read_pending(&mut self) -> bool {
        self.read_pending_with_budget(TerminalDrainBudget::unlimited())
            .changed
    }

    fn read_pending_with_budget(&mut self, budget: TerminalDrainBudget) -> TerminalDrainReport {
        let started = Instant::now();
        let mut report = self.drain_worker_events_with_budget(budget);
        if self.engine.sync_due(false) {
            self.advance_display(Input::Flush);
            report.mark_changed();
        }
        if self.flush_buffered_modem_output() {
            report.mark_changed();
        }
        if self.flush_modem_server_writes() {
            report.mark_changed();
        }
        while report.events_drained < budget.max_events && !budget.time_exhausted(started) {
            let Ok(event) = self.event_rx.try_recv() else {
                break;
            };
            report.events_drained += 1;
            if self.handle_alacritty_event(event) {
                report.mark_changed();
            }
        }
        if (report.events_drained >= budget.max_events || budget.time_exhausted(started))
            && !self.event_rx.is_empty()
        {
            report.budget_exhausted = true;
        }
        report.drain_duration = started.elapsed();
        report
    }

    fn refresh_process_info(&mut self) {}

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
        let mut term = self.term.lock();
        scroll_snapshot_from_term(
            &mut term,
            TerminalSize {
                cols: self.resize.cols,
                rows: self.resize.rows,
                cell_width: self.resize.cell_width,
                cell_height: self.resize.cell_height,
            },
            &self.graphics,
            &self.palette,
            delta,
            previous,
        )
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

    fn scroll_to_top(&mut self) {
        self.term.lock().scroll_display(Scroll::Top);
    }

    fn retained_grid_bounds(&self) -> TerminalRetainedBounds {
        retained_grid_bounds_from_term(&self.term.lock())
    }

    fn extract_grid_text(&self, request: GridTextExtractRequest) -> GridTextExtractResult {
        extract_grid_text_from_term(&self.term.lock(), request)
    }

    fn search_matches(&self, query: &str) -> Vec<TerminalSearchMatch> {
        let term = self.term.lock();
        search_matches_from_term(&term, self.resize.cols, query)
    }

    fn search_source(&self) -> Option<crate::TerminalSearchSource> {
        Some(crate::TerminalSearchSource::new(
            self.term.clone(),
            self.resize.cols,
        ))
    }

    fn selection(&self) -> Option<crate::TerminalSelectionRange> {
        crate::selection::term_selection(&self.term.lock())
    }

    fn serial_runtime_options(&self) -> Option<SerialRuntimeOptions> {
        Some(self.runtime_options)
    }

    fn set_encoding(&mut self, encoding: TerminalEncoding) {
        if self.encoding == encoding {
            return;
        }
        self.encoding = encoding;
        self.output_decoder.set_encoding(encoding);
        self.output_decoder.reset();
        self.input_encoder.set_encoding(encoding);
        self.encoding_detector.set_encoding(encoding);
    }

    fn set_focused(&mut self, focused: bool) -> Result<()> {
        let should_report = {
            let mut term = self.term.lock();
            term.is_focused = focused;
            term.mode().contains(TermMode::FOCUS_IN_OUT)
        };

        if let Some(report) = focus_report_sequence(should_report, focused) {
            self.write_protocol_bytes(report)?;
        }
        Ok(())
    }

        fn set_manual_recording(
            &mut self,
            feed: Option<oxideterm_terminal_recording::RecordingFeed>,
        ) -> Result<()> {
            self.manual.set(feed, self.resize.cols, self.resize.rows);
            Ok(())
        }

        fn set_output_capture(&mut self, capture: crate::OutputCapture) {
            self.output_capture = capture;
        }

    fn set_output_processor(&mut self, processor: Option<TerminalOutputProcessor>) {
        self.output_processor = processor;
        self.output_decoder.reset();
        self.encoding_detector.set_encoding(self.encoding);
    }

    fn set_graphics_limits(&mut self, limits: crate::GraphicsLimits) {
        self.engine.set_graphics_limits(limits, GraphicsTarget::Direct(&mut self.graphics));
    }

    fn set_palette(&mut self, palette: TerminalPalette) {
        if self.palette == palette {
            return;
        }
        self.palette = palette;
        // Unchanged rows still hold colors resolved from the old palette.
        self.term.lock().mark_fully_damaged();
        self.term.lock().notify_palette_changed();
    }

    fn function_key(&self,n:u8,shift:bool,alt:bool)->Option<std::sync::Arc<zeroize::Zeroizing<Vec<u8>>>> {
        self.term.lock().function_key(n,shift,alt)
    }

    fn set_legacy_keys(&mut self,keys:oxideterm_terminal_engine::attributes::LegacyKeys) {
        self.term.lock().set_legacy_keys(keys);
    }

    fn set_emulation_mode(&mut self, mode: crate::TerminalEmulationMode) {
        self.term.lock().set_emulation_mode(mode);
    }

    fn set_unicode_width_policy(&mut self, policy: crate::UnicodeWidthPolicy) {
        self.term.lock().set_unicode_width_policy(policy);
    }

    fn set_selection(&self, selection: Option<crate::TerminalSelectionRange>) {
        crate::selection::set_term_selection(&mut self.term.lock(), selection);
    }

    fn set_trigger_rules(
        &mut self,
        rules: Option<Arc<oxideterm_terminal_triggers::CompiledTriggerSet>>,
    ) {
        self.trigger_stream = rules.map(oxideterm_terminal_triggers::TerminalTriggerStream::new);
    }

    fn snapshot(&self) -> TerminalSnapshot {
        let term = self.term.lock();
        snapshot_from_term(
            &term,
            TerminalSize {
                cols: self.resize.cols,
                rows: self.resize.rows,
                cell_width: self.resize.cell_width,
                cell_height: self.resize.cell_height,
            },
            &self.graphics,
            &self.palette,
        )
    }

    fn snapshot_consuming_damage(&self) -> TerminalSnapshot {
        let mut term = self.term.lock();
        oxideterm_terminal_emulator::convert::snapshot_consuming_damage(
            &mut term,
            TerminalSize {
                cols: self.resize.cols,
                rows: self.resize.rows,
                cell_width: self.resize.cell_width,
                cell_height: self.resize.cell_height,
            },
            &self.graphics,
            &self.palette,
        )
    }

    fn snapshot_incremental(&self, previous: &TerminalSnapshot) -> TerminalSnapshot {
        let mut term = self.term.lock();
        incremental_snapshot_from_term(
            &mut term,
            TerminalSize {
                cols: self.resize.cols,
                rows: self.resize.rows,
                cell_width: self.resize.cell_width,
                cell_height: self.resize.cell_height,
            },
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
        access.stream(&self.term, &self.resize, &self.graphics, &self.palette)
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
            TerminalSize {
                cols: self.resize.cols,
                rows: self.resize.rows,
                cell_width: self.resize.cell_width,
                cell_height: self.resize.cell_height,
            },
            &self.graphics,
            &self.palette,
            display_offset,
            rows,
            previous,
        )
    }

    fn start_modem_transfer(
        &mut self,
        request: TerminalModemTransferRequest,
    ) -> Option<ModemTransfer> {
        self.modem_consumer.start_manual_transfer(request)
    }

    fn take_events(&mut self) -> Vec<TerminalEvent> {
        std::mem::take(&mut self.pending_events)
    }

    fn terminate_active_task(&mut self) -> Result<()> {
        self.write_protocol_bytes(b"\x03")
    }

    fn title(&self) -> Option<String> {
        Some(self.title.clone().unwrap_or_else(|| self.title_text()))
    }

    fn write_input(&mut self, bytes: &[u8]) -> Result<()> {
        let encoded = self.encode_user_input(bytes)?;
        self.write_protocol_bytes(&encoded)?;
        if self.runtime_options.local_echo {
            // Local echo is pane feedback, never device output: keep it out of
            // recording and file consumers like the serial backend does.
            // Unlike plugin writeLocal it represents device-style traffic, so
            // it is shaped by the display transforms before local rendering.
            let shaped = self.prepare_display_output(&encoded);
            self.feed_display_output(&shaped, false);
        }
        Ok(())
    }

    fn write_text(&mut self, text: &str) -> Result<()> {
        let encoded = self.input_encoder.encode_text(text);
        self.write_input(encoded.as_ref())
    }

    };
}

/// Inherent byte-stream methods shared verbatim by SerialSession and BleSession.
macro_rules! raw_stream_inherent_methods {
() => {
    fn finish_display(&mut self) {
        let tail = self.modem_consumer.flush_pending_plain_output();
        if !tail.is_empty() {
            self.handle_modem_consumer_events(tail);
        }
        if self.engine.sync_due(true) {
            self.advance_display(Input::Finish);
        }
        self.engine.end_stream();
        self.term.lock().finish_peer();
    }

    fn advance_display(&mut self, input: Input<'_>) {
        let protocol_responses = SessionDisplay {
            shell: &mut self.shell_integration,
            graphics: &mut self.graphics,
            events: &mut self.pending_events,
            triggers: self.trigger_stream.as_mut(),
            decoder: Some((&mut self.encoding_detector, &mut self.output_decoder)),
            line_endings: None,
            prompts: None,
            recording: self.recording_sink.as_ref(),
            manual: &self.manual,
            capture: self.output_capture,
        }
        .dispatch(
            &mut self.engine,
            &self.term,
            self.resize,
            input,
            |output| {
                if let Some(pending) = &mut self.recording_pending {
                    pending.output(output);
                } else if let Some(sink) = &self.recording_sink {
                    sink.record_output(output);
                }
            },
        );
        for response in protocol_responses {
            let _ = self.write_protocol_bytes(&response);
        }
    }

    fn feed_plain_transport_output(&mut self, bytes: &[u8]) {
        self.feed_display_output(bytes, true);
    }

    fn feed_transport_output(&mut self, bytes: &[u8]) {
        if let Some(events) = self.modem_consumer.filter_output(bytes) {
            self.handle_modem_consumer_events(events);
        } else {
            self.feed_plain_transport_output(bytes);
        }
    }

    fn feed_utf8_terminal_output(&mut self, bytes: &[u8]) {
        display::display_notice(
            &mut self.shell_integration,
            &self.term,
            &mut self.pending_events,
            bytes,
            self.output_capture,
            &self.manual,
        );
    }

    fn flush_modem_server_writes(&mut self) -> bool {
        let Some(transfer) = self.modem_consumer.active_transfer_input() else {
            return false;
        };
        let mut changed = false;
        while let Some(bytes) = transfer.take_server_write() {
            if self.queue_modem_write(&transfer, &bytes).is_ok() {
                changed = true;
            } else {
                transfer.restore_server_write(bytes);
                break;
            }
        }
        changed
    }

    fn handle_modem_consumer_events(&mut self, events: Vec<ModemConsumerEvent>) {
        for event in events {
            match event {
                ModemConsumerEvent::WriteTerminal(bytes) => self.feed_plain_transport_output(&bytes),
                ModemConsumerEvent::SendServer(bytes) => {
                    let _ = self.write_protocol_bytes(&bytes);
                }
                ModemConsumerEvent::TransferStarted(request) => {
                    if let Some(transfer) = self.modem_consumer.active_transfer().cloned() {
                        self.pending_events
                            .push(TerminalEvent::ModemTransferPrompt { request, transfer });
                    }
                }
                ModemConsumerEvent::TransferDataQueued => {}
                ModemConsumerEvent::TransferCancelRequested => {}
            }
        }
    }

    fn handle_alacritty_event(&mut self, event: AlacEvent) -> bool {
        match event {
            AlacEvent::Title(title) => {
                self.title = Some(title.clone());
                self.pending_events.push(TerminalEvent::TitleChanged(title));
                false
            }
            AlacEvent::ResetTitle => {
                self.title = Some(self.title_text());
                self.pending_events
                    .push(TerminalEvent::TitleChanged(self.title_text()));
                false
            }
            AlacEvent::MimeClipboard(request) => {
                self.pending_events.push(TerminalEvent::MimeClipboard(request));
                false
            }
            AlacEvent::ProgramResume(_) => false,
            AlacEvent::Activity(signals) => {
                self.pending_events.push(TerminalEvent::Activity(signals));
                false
            }
            AlacEvent::Notification(when) => {
                self.pending_events.push(TerminalEvent::Notification(when));
                false
            }
            AlacEvent::Bell => {
                self.pending_events.push(TerminalEvent::Bell);
                false
            }
            AlacEvent::Wakeup => {
                self.pending_events.push(TerminalEvent::Wakeup);
                true
            }
            AlacEvent::MouseCursorDirty => {
                // Scrolling and mouse-mode changes need repainting, not content invalidation.
                self.pending_events.push(TerminalEvent::Wakeup);
                false
            }
            AlacEvent::CursorBlinkingChange => {
                let blinking = self.term.lock().cursor_style().blinking;
                self.pending_events
                    .push(TerminalEvent::BlinkChanged(blinking));
                true
            }
            AlacEvent::PtyWriteC1(bytes) => {
                let _ = self.write_protocol_bytes(&bytes);
                false
            }
            AlacEvent::PtyWrite(text) => {
                let _ = self.write_protocol_bytes(text.as_bytes());
                false
            }
            AlacEvent::ClipboardStore(target, text) => {
                self.pending_events.push(TerminalEvent::ClipboardStore(target, text));
                false
            }
            AlacEvent::ClipboardLoad(target, formatter) => {
                self.pending_events
                    .push(TerminalEvent::ClipboardLoad(target, formatter));
                false
            }
            AlacEvent::ColorSchemeRequest => {
                let _ = self.write_protocol_bytes(self.palette.color_scheme_report().as_bytes());
                false
            }
            AlacEvent::ColorBatch(batch) => {
                let response = self.palette.color_batch_reply(&batch);
                let _ = self.write_protocol_bytes(response.as_bytes());
                false
            }
            AlacEvent::ColorRequest(index, formatter) => {
                let color = self.palette.base_color(index);
                let _ = self.write_protocol_bytes(formatter(color).as_bytes());
                false
            }
            AlacEvent::TextAreaSizeRequest(_) => false,
            AlacEvent::ChildExit(_) | AlacEvent::Exit => false,
        }
    }

    fn encode_user_input(&self, bytes: &[u8]) -> Result<Vec<u8>> {
        match self.runtime_options.send_mode {
            SerialSendMode::Text => Ok(encode_text_line_endings(
                bytes,
                self.runtime_options.line_ending,
            )),
            SerialSendMode::Hex => parse_serial_hex_input(bytes),
        }
    }
    fn prepare_display_output<'a>(&mut self, bytes: &'a [u8]) -> std::borrow::Cow<'a, [u8]> {
        use std::borrow::Cow;
        match self.runtime_options.display_mode {
            SerialDisplayMode::Text => {
                // Serial ingress pairs: LineEndingIngress normalizes CR/LF,
                // SerialConsoleIngress preserves OSC selectors while escaping
                // invalid OSC prefixes and unsupported string controls in boot
                // noise. BLE-UART bridges produce the same console traffic.
                let ending = self.runtime_options.output_line_ending;
                let normalized = if ending == SerialLineEnding::None
                    || memchr::memchr2(b'\r', b'\n', bytes).is_none()
                {
                    if !bytes.is_empty() || ending == SerialLineEnding::None {
                        self.line_ending_ingress.reset();
                    }
                    Cow::Borrowed(bytes)
                } else {
                    Cow::Owned(self.line_ending_ingress.normalize(bytes, ending))
                };
                if matches!(
                    self.serial_console_ingress.pending_prefix,
                    SerialEscapePrefix::None
                ) && memchr::memchr(ESC_BYTE, &normalized).is_none()
                {
                    normalized
                } else {
                    Cow::Owned(self.serial_console_ingress.filter(&normalized))
                }
            }
            SerialDisplayMode::Hex => Cow::Owned(format_serial_hexdump(
                bytes,
                &mut self.hexdump_offset,
                false,
            )),
            SerialDisplayMode::Mixed => {
                Cow::Owned(format_serial_hexdump(bytes, &mut self.hexdump_offset, true))
            }
        }
    }

    /// Plugin local display (writeLocal) carries display-ready assistant UI
    /// text. The device display transforms above — receive line-ending
    /// normalization, console ingress filtering, hex/mixed dump — shape
    /// device traffic and would corrupt that text, so it bypasses them. The
    /// rest of the shared pipeline (magic scan, graphics ingress, triggers)
    /// still applies.
    fn prepare_local_display_output<'a>(&self, bytes: &'a [u8]) -> std::borrow::Cow<'a, [u8]> {
        std::borrow::Cow::Borrowed(bytes)
    }

    fn flush_buffered_modem_output(&mut self) -> bool {
        // The serial session owns the undecided bytes and releases them at the
        // maintenance deadline or when the device can no longer send a suffix.
        let events = if self.lifecycle.is_running() {
            self.modem_consumer.flush_expired_plain_output()
        } else {
            self.modem_consumer.flush_pending_plain_output()
        };
        let changed = !events.is_empty();
        self.handle_modem_consumer_events(events);
        changed
    }

    };
}
