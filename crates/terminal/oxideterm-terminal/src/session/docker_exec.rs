// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

#[derive(Clone)]
pub struct DockerExecSessionConfig {
    /// Launch target resolved in the connection form; persisted with the
    /// standalone record for reconnects.
    pub connection: oxideterm_docker::ContainerConnectionConfig,
}

impl DockerExecSessionConfig {
    pub fn endpoint_label(&self) -> String {
        match &self.connection.engine {
            oxideterm_docker::EngineTarget::DockerSocket { socket_path } => {
                format!("{} @ {}", self.connection.label, socket_path)
            }
            oxideterm_docker::EngineTarget::Kube { context, namespace } => {
                // Context and namespace together disambiguate pods across
                // clusters; context is omitted when the current one applies.
                match context {
                    Some(context) => format!(
                        "{} @ {} {}/{}",
                        self.connection.label, context, namespace, self.connection.container_id
                    ),
                    None => format!("{} @ {}", self.connection.label, namespace),
                }
            }
        }
    }
}

pub struct DockerExecSession {
    audit: Option<oxideterm_audit::AuditContext>,
    recording_sink: Option<oxideterm_audit::RecordingSink>,
    recording_pending: Option<crate::recording_output::RecordingOutput>,
    connect_audit: Option<oxideterm_audit::AuditOperation>,
    connected: bool,
    config: DockerExecSessionConfig,
    term: Arc<FairMutex<Term<LocalEventListener>>>,
    event_rx: LocalEventReceiver,
    worker_rx: crate::backpressure::ByteBoundedReceiver<DockerExecWorkerEvent>,
    pending_events: Vec<TerminalEvent>,
    resize: TerminalResize,
    lifecycle: TerminalLifecycle,
    shutdown: tokio_util::sync::CancellationToken,
    command_tx: tokio::sync::mpsc::Sender<DockerExecCommand>,
    title: Option<String>,
    engine: TerminalEngine,
    graphics: TerminalGraphicsState,
    palette: TerminalPalette,
    output_queue: VecDeque<crate::backpressure::ByteBoundedItem<DockerExecWorkerEvent>>,
    magic_scan: MagicScanWindow,
    encoding: TerminalEncoding,
    output_decoder: TerminalOutputDecoder,
    output_processor: Option<TerminalOutputProcessor>,
    manual: crate::output::ManualCapture,
    output_capture: crate::OutputCapture,
    trigger_stream: Option<oxideterm_terminal_triggers::TerminalTriggerStream>,
    input_encoder: TerminalInputEncoder,
    encoding_detector: EncodingMismatchDetector,
    shell_integration: TerminalShellIntegration,
}

#[derive(Debug)]
enum DockerExecCommand {
    Data(Vec<u8>),
    Resize { cols: u16, rows: u16 },
}

#[derive(Debug)]
enum DockerExecWorkerEvent {
    Connected,
    Output(Vec<u8>),
    Failed(String),
    Eof,
    Closed,
}

impl DockerExecSession {
    pub fn new_with_encoding(
        config: DockerExecSessionConfig,
        audit: Option<oxideterm_audit::AuditContext>,
        cols: usize,
        rows: usize,
        graphics_options: GraphicsOptions,
        encoding: TerminalEncoding,
        scrollback_lines: usize,
    ) -> Self {
        let resize = TerminalResize::new(cols, rows, 0, 0);
        let size = TerminalSize {
            cols: resize.cols,
            rows: resize.rows,
            cell_width: resize.cell_width,
            cell_height: resize.cell_height,
        };
        let (listener, event_rx) = local_event_channel();
        let recording_activity = listener.activity_sender();
        let (worker_tx, worker_rx) = crate::backpressure::byte_bounded_channel_with_activity(
            crate::backpressure::TRANSPORT_OUTPUT_BACKLOG_BYTES,
            listener.activity_sender(),
        );
        let (command_tx, command_rx) = tokio::sync::mpsc::channel(256);
        let term_config = interactive_terminal_config(scrollback_lines);
        let term = Arc::new(FairMutex::new(Term::new(term_config, &size, listener)));
        let connect_audit = Some(oxideterm_audit::AuditOperation::in_context(
            audit.as_ref(),
            oxideterm_audit::AuditCategory::Connection,
            "container_exec_connect",
            None,
        ));
        let recording_sink = audit
            .as_ref()
            .map(oxideterm_audit::AuditContext::recording_sink);
        if let Some(sink) = &recording_sink {
            sink.set_wake_callback(Arc::new(move || recording_activity.notify()));
        }
        let recording_pending = recording_sink.as_ref().map(|sink| {
            let mut pending = crate::recording_output::RecordingOutput::new(sink.clone());
            pending.resize(resize.cols as u16, resize.rows as u16);
            pending
        });

        let shutdown = tokio_util::sync::CancellationToken::new();
        let runtime = ssh_worker::standalone_runtime();
        if let Some(runtime) = runtime.as_ref() {
            let worker_config = config.clone();
            let ticket = oxideterm_workspace::shutdown::register();
            let worker = run_docker_exec_worker(
                worker_config,
                resize,
                command_rx,
                worker_tx,
                shutdown.clone(),
            );
            runtime.spawn(async move {
                let _ticket = ticket;
                worker.await;
            });
        } else {
            let _ = worker_tx.send_control(DockerExecWorkerEvent::Failed(
                "failed to initialize container exec runtime".to_string(),
            ));
        }

        Self {
            audit,
            recording_sink,
            recording_pending,
            connect_audit,
            connected: false,
            config,
            term,
            event_rx,
            worker_rx,
            pending_events: Vec::new(),
            resize,
            lifecycle: TerminalLifecycle::Running,
            shutdown,
            command_tx,
            title: None,
            engine: TerminalEngine::new(graphics_options),
            graphics: TerminalGraphicsState::default(),
            palette: TerminalPalette::default(),
            output_queue: VecDeque::new(),
            magic_scan: MagicScanWindow::default(),
            encoding,
            output_decoder: TerminalOutputDecoder::new(encoding),
            output_processor: None,
            manual: Default::default(),
            output_capture: crate::OutputCapture::default(),
            trigger_stream: None,
            input_encoder: TerminalInputEncoder::new(encoding),
            encoding_detector: EncodingMismatchDetector::new(encoding),
            shell_integration: TerminalShellIntegration::default(),
        }
    }

    fn title_text(&self) -> String {
        format!("Container {}", self.config.endpoint_label())
    }

    fn audit_exit(&mut self, outcome: oxideterm_audit::AuditOutcome) {
        if let Some(operation) = self.connect_audit.take() {
            operation.finish(
                outcome,
                oxideterm_audit::AuditEvidence::Lifecycle,
                None,
                None,
            );
        } else if self.connected {
            if let Some(context) = &self.audit {
                context.observe(
                    oxideterm_audit::AuditCategory::Connection,
                    "container_exec_disconnect",
                    None,
                    outcome,
                    oxideterm_audit::AuditEvidence::Lifecycle,
                    oxideterm_audit::AuditAuthorization::NotRequired,
                );
            }
            self.connected = false;
        }
    }

    fn drain_worker_events_with_budget(
        &mut self,
        budget: TerminalDrainBudget,
    ) -> TerminalDrainReport {
        let started = Instant::now();
        let mut report = TerminalDrainReport::default();
        loop {
            if self
                .recording_pending
                .as_mut()
                .is_some_and(|pending| !pending.flush())
            {
                break;
            }

            if budget.time_exhausted(started)
                || report.drained_bytes >= budget.max_bytes
                || report.events_drained >= budget.max_events
            {
                report.budget_exhausted =
                    !self.output_queue.is_empty() || !self.worker_rx.is_empty();
                break;
            }

            let event = match self
                .output_queue
                .pop_front()
                .map(Ok)
                .unwrap_or_else(|| self.worker_rx.try_recv())
            {
                Ok(event) => event,
                Err(crossbeam_channel::TryRecvError::Empty) => break,
                Err(crossbeam_channel::TryRecvError::Disconnected) => {
                    if self.lifecycle.is_running() {
                        self.finish_display();
                        if let Some(sink) = &self.recording_sink {
                            sink.interrupt();
                        }
                        self.audit_exit(oxideterm_audit::AuditOutcome::Interrupted);

                        self.lifecycle = TerminalLifecycle::Exited(None);
                        self.pending_events.push(TerminalEvent::ChildExited(None));
                        report.mark_changed();
                    }
                    break;
                }
            };
            if let DockerExecWorkerEvent::Output(bytes) = event.value()
                && report.drained_bytes > 0
                && report.drained_bytes.saturating_add(bytes.len()) > budget.max_bytes
            {
                self.output_queue.push_back(event);
                report.budget_exhausted = true;
                break;
            }

            if self.lifecycle.is_running()
                && matches!(
                    event.value(),
                    DockerExecWorkerEvent::Failed(_) | DockerExecWorkerEvent::Closed | DockerExecWorkerEvent::Eof
                )
            {
                self.finish_display();
                report.mark_changed();
                if self
                    .recording_pending
                    .as_mut()
                    .is_some_and(|pending| !pending.flush())
                {
                    self.output_queue.push_front(event);
                    break;
                }
            }
            match event.into_inner() {
                DockerExecWorkerEvent::Connected => {
                    self.connected = true;
                    if let Some(operation) = self.connect_audit.take() {
                        operation.finish(
                            oxideterm_audit::AuditOutcome::Succeeded,
                            oxideterm_audit::AuditEvidence::Protocol,
                            None,
                            None,
                        );
                    }
                    self.title = Some(self.title_text());
                    self.pending_events
                        .push(TerminalEvent::TitleChanged(self.title_text()));
                    report.events_drained += 1;
                    report.mark_changed();
                }
                DockerExecWorkerEvent::Output(bytes) => {
                    report.events_drained += 1;
                    let processing_started = budget.collect_performance_metrics.then(Instant::now);
                    self.feed_transport_output(&bytes);
                    report.record_data_chunk(
                        bytes.len(),
                        processing_started.map_or(Duration::ZERO, |started| started.elapsed()),
                    );
                    report.mark_changed();
                }
                DockerExecWorkerEvent::Failed(error) => {
                    if let Some(sink) = &self.recording_sink {
                        sink.interrupt();
                    }
                    self.audit_exit(oxideterm_audit::AuditOutcome::Failed);

                    self.lifecycle = TerminalLifecycle::Exited(None);
                    // Daemon-side shell resolution already tried every
                    // candidate; this message is the user-facing verdict.
                    self.feed_utf8_terminal_output(
                        format!("\r\nContainer exec failed: {error}\r\n").as_bytes(),
                    );
                    self.pending_events.push(TerminalEvent::ChildExited(None));
                    report.events_drained += 1;
                    report.mark_changed();
                    break;
                }
                closed @ (DockerExecWorkerEvent::Eof | DockerExecWorkerEvent::Closed) => {
                    if self.lifecycle.is_running() {
                        let confirmed_eof = matches!(closed, DockerExecWorkerEvent::Eof);
                        if let Some(sink) = &self.recording_sink {
                            if confirmed_eof {
                                sink.close();
                            } else {
                                sink.interrupt();
                            }
                        }
                        self.audit_exit(if confirmed_eof {
                            oxideterm_audit::AuditOutcome::Succeeded
                        } else {
                            oxideterm_audit::AuditOutcome::Interrupted
                        });

                        self.lifecycle = TerminalLifecycle::Exited(None);
                        self.pending_events.push(TerminalEvent::ChildExited(None));
                        report.mark_changed();
                    }
                    report.events_drained += 1;
                    break;
                }
            }
        }
        report.pending_bytes = self.worker_rx.pending_bytes();
        report.drain_duration = started.elapsed();
        report
    }

    fn feed_display_output(&mut self, bytes: &[u8], remote_output: bool) {
        // Preserve protocol bytes before optional plugin display transforms.
        let processed_output = self.process_terminal_output(bytes);
        let bytes = processed_output.as_ref();
        let terminal_bytes = if remote_output {
            self.prepare_display_output(bytes)
        } else {
            self.prepare_local_display_output(bytes)
        };
        if terminal_bytes.is_empty() {
            return;
        }
        for kind in self.magic_scan.subscribed(self.output_capture.magic, &terminal_bytes) {
            self.pending_events.push(TerminalEvent::MagicDetected(kind));
        }
        self.advance_display(if remote_output {
            Input::Bytes(&terminal_bytes)
        } else {
            Input::Local(&terminal_bytes)
        });
    }

    fn finish_display(&mut self) {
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
                }
            },
        );
        for response in protocol_responses {
            let _ = self.write_protocol_bytes(&response);
        }
    }

    fn feed_transport_output(&mut self, bytes: &[u8]) {
        self.feed_display_output(bytes, true);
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

    fn process_terminal_output<'a>(&self, bytes: &'a [u8]) -> std::borrow::Cow<'a, [u8]> {
        apply_terminal_output_processor(&self.output_processor, bytes)
    }

    fn send_command(&mut self, command: DockerExecCommand) -> Result<()> {
        self.command_tx
            .try_send(command)
            .map_err(|error| anyhow::anyhow!(error.to_string()))
    }

    /// A remote TTY carries ready-to-render bytes; the shared display
    /// transforms (line endings, hexdump) are serial-device concerns only.
    fn prepare_display_output(&mut self, bytes: &[u8]) -> Vec<u8> {
        bytes.to_vec()
    }

    fn prepare_local_display_output(&self, bytes: &[u8]) -> Vec<u8> {
        bytes.to_vec()
    }
}

impl Drop for DockerExecSession {
    fn drop(&mut self) {
        self.shutdown();
    }
}

impl TerminalSessionBackend for DockerExecSession {
    fn kind(&self) -> TerminalSessionKind {
        TerminalSessionKind::ContainerExec
    }

    fn container_connection(&self) -> Option<&oxideterm_docker::ContainerConnectionConfig> {
        Some(&self.config.connection)
    }

    fn title(&self) -> Option<String> {
        Some(self.title.clone().unwrap_or_else(|| self.title_text()))
    }

    fn lifecycle(&self) -> TerminalLifecycle {
        self.lifecycle.clone()
    }

    fn process_info(&self) -> TerminalProcessInfo {
        TerminalProcessInfo::default()
    }

    fn refresh_process_info(&mut self) {}

    fn pending_output_flush_delay(&self) -> Option<Duration> {
        self.engine.sync_delay()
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

    fn activity_receiver(&self) -> TerminalActivityReceiver {
        self.event_rx.activity_receiver()
    }

    fn take_events(&mut self) -> Vec<TerminalEvent> {
        std::mem::take(&mut self.pending_events)
    }

    fn write_input(&mut self, bytes: &[u8]) -> Result<()> {
        self.write_protocol_bytes(bytes)
    }

    fn write_protocol_bytes(&mut self, bytes: &[u8]) -> Result<()> {
        if self.lifecycle.is_running() && !bytes.is_empty() {
            self.send_command(DockerExecCommand::Data(bytes.to_vec()))?;
        }
        Ok(())
    }

    fn write_text(&mut self, text: &str) -> Result<()> {
        let encoded = self.input_encoder.encode_text(text);
        self.write_input(encoded.as_ref())
    }

    fn paste_text(&mut self, text: &str) -> Result<()> {
        let bytes = self
            .input_encoder
            .encode_paste(text, self.mode().contains(TermMode::BRACKETED_PASTE));
        self.write_input(&bytes)
    }

    fn feed_local_display(&mut self, bytes: &[u8]) {
        self.feed_display_output(bytes, false);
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

    fn set_output_processor(&mut self, processor: Option<TerminalOutputProcessor>) {
        self.output_processor = processor;
        self.output_decoder.reset();
        self.encoding_detector.set_encoding(self.encoding);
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

    fn set_trigger_rules(
        &mut self,
        rules: Option<Arc<oxideterm_terminal_triggers::CompiledTriggerSet>>,
    ) {
        self.trigger_stream = rules.map(oxideterm_terminal_triggers::TerminalTriggerStream::new);
    }

    fn mode(&self) -> TermMode {
        *self.term.lock().mode()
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

    fn resize_with_cell_size(&mut self, resize: TerminalResize) -> Result<()> {
        let grid_changed = self.resize.cols != resize.cols || self.resize.rows != resize.rows;
        self.manual.resize(resize.cols, resize.rows);
        self.resize = resize;
        let size = TerminalSize {
            cols: resize.cols,
            rows: resize.rows,
            cell_width: resize.cell_width,
            cell_height: resize.cell_height,
        };
        let replies = {
            let mut term = self.term.lock();
            term.resize_with_area(size,resize.area());
            self.shell_integration
                .reflow_command_marks(&term, |event| self.pending_events.push(event));
            self.engine.sync_graphics(&mut self.graphics)
        };
        for reply in replies {
            self.write_protocol_bytes(&reply)?;
        }
        if grid_changed {
            if let Some(pending) = &mut self.recording_pending {
                pending.resize(resize.cols as u16, resize.rows as u16);
            }
        }
        let _ = self.send_command(DockerExecCommand::Resize {
            cols: resize.cols as u16,
            rows: resize.rows as u16,
        });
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
        let term = self.term.lock();
        search_matches_from_term(&term, self.resize.cols, query)
    }

    fn search_source(&self) -> Option<crate::TerminalSearchSource> {
        Some(crate::TerminalSearchSource::new(
            self.term.clone(),
            self.resize.cols,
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

    fn command_output_text(&self, mark: &TerminalCommandMark) -> String {
        let term = self.term.lock();
        command_output_text_from_term(&term, mark)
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
        terminal_buffer_text_from_term(&term, self.resize.cols)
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

    fn terminate_active_task(&mut self) -> Result<()> {
        self.write_protocol_bytes(b"\x03")
    }

    fn kill_active_task(&mut self) -> Result<()> {
        self.write_protocol_bytes(b"\x03")
    }

    fn shutdown(&mut self) {
        if matches!(self.lifecycle, TerminalLifecycle::Closed) {
            return;
        }
        if let Some(sink) = &self.recording_sink {
            sink.interrupt();
        }
        if let Some(operation) = self.connect_audit.take() {
            operation.finish(
                oxideterm_audit::AuditOutcome::Cancelled,
                oxideterm_audit::AuditEvidence::Lifecycle,
                None,
                None,
            );
        }
        if self.connected {
            if let Some(context) = &self.audit {
                context.observe(
                    oxideterm_audit::AuditCategory::Connection,
                    "container_exec_disconnect",
                    None,
                    oxideterm_audit::AuditOutcome::CancelRequested,
                    oxideterm_audit::AuditEvidence::Dispatch,
                    oxideterm_audit::AuditAuthorization::NotRequired,
                );
            }
            self.connected = false;
        }
        self.shutdown.cancel();
        self.lifecycle = TerminalLifecycle::Closed;
    }
}

/// Terminal bytes are sensitive content: the read buffer zeroes on drop like
/// the Telnet worker, and neither socket paths nor kubeconfig details are
/// ever placed into the event stream.
async fn run_docker_exec_worker(
    config: DockerExecSessionConfig,
    initial_resize: TerminalResize,
    mut command_rx: tokio::sync::mpsc::Receiver<DockerExecCommand>,
    worker_tx: crate::backpressure::ByteBoundedSender<DockerExecWorkerEvent>,
    shutdown: tokio_util::sync::CancellationToken,
) {
    let opened = tokio::select! {
        biased;
        _ = shutdown.cancelled() => return,
        result = oxideterm_docker::open_container_exec(
            &config.connection, initial_resize.cols as u16, initial_resize.rows as u16,
        ) => result,
    };
    let mut transport = match opened {
        Ok(transport) => transport,
        Err(error) => {
            let _ = worker_tx.send_control(DockerExecWorkerEvent::Failed(error.to_string()));
            return;
        }
    };
    let _ = worker_tx.send_control(DockerExecWorkerEvent::Connected);
    let mut buffer = zeroize::Zeroizing::new(vec![0_u8; 8192]);
    let pump = async {
        let mut pending_output: Option<std::pin::Pin<Box<_>>> = None;
        loop {
            tokio::select! {
                sent = async {
                    match &mut pending_output {
                        Some(send) => send.await,
                        None => std::future::pending::<std::result::Result<(), DockerExecWorkerEvent>>().await,
                    }
                } => {
                    pending_output = None;
                    if sent.is_err() { break; }
                }
                read_result = transport.read_output(&mut buffer), if pending_output.is_none() => {
                    match read_result {
                        Ok(0) => {
                            let _ = worker_tx.send_control(DockerExecWorkerEvent::Eof);
                            break;
                        }
                        Ok(read_count) => {
                            let data = buffer[..read_count].to_vec();
                            let data_len = data.len();
                            pending_output = Some(Box::pin(worker_tx.send_async(
                                DockerExecWorkerEvent::Output(data), data_len,
                            )));
                        }
                        Err(_) => {
                            let _ = worker_tx.send_control(DockerExecWorkerEvent::Closed);
                            break;
                        }
                    }
                }
                command = command_rx.recv() => {
                    match command {
                        Some(DockerExecCommand::Data(bytes)) => {
                            if !matches!(
                                tokio::time::timeout(std::time::Duration::from_secs(60), transport.write_input(&bytes)).await,
                                Ok(Ok(_))
                            ) {
                                let _ = worker_tx.send_control(DockerExecWorkerEvent::Closed);
                                break;
                            }
                        }
                        Some(DockerExecCommand::Resize { cols, rows }) => {
                            // Dropping a partial transport request makes the stream unsafe to reuse.
                            if tokio::time::timeout(std::time::Duration::from_secs(15), transport.resize(cols, rows)).await.is_err() {
                                let _ = worker_tx.send_control(DockerExecWorkerEvent::Closed);
                                break;
                            }
                        }
                        None => break,
                    }
                }
            }
        }
    };
    tokio::select! {
        biased;
        _ = shutdown.cancelled() => {},
        _ = pump => {},
    }
    let _ = tokio::time::timeout(std::time::Duration::from_secs(2), transport.close()).await;
}
