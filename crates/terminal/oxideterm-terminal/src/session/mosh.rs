// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::fmt;

use fernomade_predict::{
    PredictionAction, PredictionContext, PredictionDisplay, PredictionOverlay,
};
use oxideterm_terminal_engine::{
    grid::Row as PreviewRow,
    index::Column as PreviewColumn,
    screen::cell::{Cell as AlacrittyCell, Flags},
};

const MOSH_COMMAND_CHANNEL_CAPACITY: usize = 256;

pub struct MoshTerminalSession {
    audit: Option<oxideterm_audit::AuditContext>,
    recording_sink: Option<oxideterm_audit::RecordingSink>,
    recording_pending: Option<crate::recording_output::RecordingOutput>,
    connect_audit: Option<oxideterm_audit::AuditOperation>,
    connected: bool,
    title: String,
    term: Arc<FairMutex<Term<LocalEventListener>>>,
    event_rx: LocalEventReceiver,
    worker_rx: crate::backpressure::ByteBoundedReceiver<MoshTerminalWorkerEvent>,
    pending_events: Vec<TerminalEvent>,
    resize: TerminalResize,
    lifecycle: TerminalLifecycle,
    resume: Arc<tokio::sync::Notify>,
    command_tx: tokio::sync::mpsc::Sender<MoshTerminalCommand>,
    shutdown_tx: Option<tokio::sync::oneshot::Sender<()>>,
    startup_cancellation: Option<oxideterm_mosh::MoshSessionCancellation>,
    connection_status: MoshConnectionStatus,
    engine: TerminalEngine,
    graphics: TerminalGraphicsState,
    palette: TerminalPalette,
    output_queue: VecDeque<crate::backpressure::ByteBoundedItem<MoshTerminalWorkerEvent>>,
    output_processor: Option<TerminalOutputProcessor>,
    manual: crate::output::ManualCapture,
    output_capture: crate::OutputCapture,
    trigger_stream: Option<oxideterm_terminal_triggers::TerminalTriggerStream>,
    shell_integration: TerminalShellIntegration,
    predictor: PredictionOverlay,
    preview: Option<MoshPreview>,
    next_prediction_id: u64,
    prediction_started_at: Instant,
}

enum MoshTerminalCommand {
    Data {
        prediction_id: u64,
        bytes: zeroize::Zeroizing<Vec<u8>>,
    },
    Resize {
        columns: u16,
        rows: u16,
    },
}

impl fmt::Debug for MoshTerminalCommand {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Data {
                prediction_id,
                bytes,
            } => formatter
                .debug_struct("Data")
                .field("prediction_id", prediction_id)
                .field("bytes", &bytes.len())
                .finish(),
            Self::Resize { columns, rows } => formatter
                .debug_struct("Resize")
                .field("columns", columns)
                .field("rows", rows)
                .finish(),
        }
    }
}

#[derive(Debug)]
enum MoshTerminalWorkerEvent {
    Connected,
    ConnectionState(MoshConnectionStatus),
    Output(zeroize::Zeroizing<Vec<u8>>),
    RemoteResize { columns: u16, rows: u16 },
    RoundTripEstimate(u16),
    PredictionAcknowledged(u64),
    Failed(String),
    Closed(bool),
}

impl MoshTerminalSession {
    pub fn new(
        config: MoshTerminalConfig,
        audit: Option<oxideterm_audit::AuditContext>,
        cols: usize,
        rows: usize,
        graphics_options: GraphicsOptions,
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
        let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel();
        let (command_tx, command_rx) = tokio::sync::mpsc::channel(MOSH_COMMAND_CHANNEL_CAPACITY);
        let term = Arc::new(FairMutex::new(Term::new(
            interactive_terminal_config(scrollback_lines),
            &size,
            listener,
        )));
        let title = config.title.clone();
        let connect_audit = Some(oxideterm_audit::AuditOperation::in_context(
            audit.as_ref(),
            oxideterm_audit::AuditCategory::Connection,
            "mosh_connect",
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
        let prediction_display = match config.prediction {
            MoshPredictionDisplay::Adaptive => PredictionDisplay::Adaptive,
            MoshPredictionDisplay::Always => PredictionDisplay::Always,
            MoshPredictionDisplay::Never => PredictionDisplay::Never,
        };
        let lease = config.plugin_sessions.acquire();
        let startup_cancellation = lease.as_ref().ok().map(|lease| lease.cancellation());
        let resume = Arc::new(tokio::sync::Notify::new());
        config.task_runtime.spawn(run_mosh_terminal_worker(
            resume.clone(),
            config.executable,
            lease,
            config.bootstrap,
            config.bootstrap_context,
            resize,
            command_rx,
            shutdown_rx,
            worker_tx,
        ));

        Self {
            audit,
            recording_sink,
            recording_pending,
            connect_audit,
            connected: false,
            title,
            term,
            event_rx,
            worker_rx,
            pending_events: Vec::new(),
            resize,
            lifecycle: TerminalLifecycle::Running,
            resume,
            command_tx,
            shutdown_tx: Some(shutdown_tx),
            startup_cancellation,
            connection_status: MoshConnectionStatus::Connecting,
            engine: TerminalEngine::new(graphics_options),
            graphics: crate::desktop_graphics_state(),
            palette: TerminalPalette::default(),
            output_queue: VecDeque::new(),
            output_processor: None,
            manual: Default::default(),
            output_capture: crate::OutputCapture::default(),
            trigger_stream: None,
            shell_integration: TerminalShellIntegration::default(),
            predictor: PredictionOverlay::new(prediction_display, false),
            preview: None,
            next_prediction_id: 0,
            prediction_started_at: Instant::now(),
        }
    }

    fn send_command(&self, command: MoshTerminalCommand) -> Result<()> {
        self.command_tx
            .try_send(command)
            .map_err(|error| anyhow::anyhow!(error.to_string()))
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
                    "mosh_disconnect",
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
        if self
            .predictor
            .expire_stale(self.prediction_elapsed_milliseconds())
        {
            self.reconcile_prediction();
            report.mark_changed();
        }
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
            if let MoshTerminalWorkerEvent::Output(bytes) = event.value()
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
                    MoshTerminalWorkerEvent::Failed(_) | MoshTerminalWorkerEvent::Closed(_)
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
                MoshTerminalWorkerEvent::Connected => {
                    // Connected sessions close through the protocol; only pending
                    // bootstrap needs immediate cancellation when its pane disappears.
                    self.startup_cancellation = None;
                    self.connected = true;
                    if let Some(operation) = self.connect_audit.take() {
                        operation.finish(
                            oxideterm_audit::AuditOutcome::Succeeded,
                            oxideterm_audit::AuditEvidence::Protocol,
                            None,
                            None,
                        );
                    }
                    self.pending_events
                        .push(TerminalEvent::TitleChanged(self.title.clone()));
                    report.mark_changed();
                }
                MoshTerminalWorkerEvent::ConnectionState(status) => {
                    if matches!(status, MoshConnectionStatus::Interrupted) {
                        self.predictor.set_round_trip_milliseconds(None);
                        self.reconcile_prediction();
                    }
                    self.connection_status = status;
                    self.pending_events.push(TerminalEvent::Wakeup);
                    report.mark_changed();
                }
                MoshTerminalWorkerEvent::Output(bytes) => {
                    let processing_started = budget.collect_performance_metrics.then(Instant::now);
                    self.reconcile_prediction();
                    self.feed_transport_output(&bytes);
                    report.record_data_chunk(
                        bytes.len(),
                        processing_started.map_or(Duration::ZERO, |started| started.elapsed()),
                    );
                    report.mark_changed();
                }
                MoshTerminalWorkerEvent::RemoteResize { columns, rows } => {
                    self.reconcile_prediction();
                    self.apply_remote_resize(columns, rows);
                    report.mark_changed();
                }
                MoshTerminalWorkerEvent::RoundTripEstimate(milliseconds) => {
                    self.predictor
                        .set_round_trip_milliseconds(Some(milliseconds));
                }
                MoshTerminalWorkerEvent::PredictionAcknowledged(frame_id) => {
                    self.predictor.acknowledge(frame_id);
                }
                MoshTerminalWorkerEvent::Failed(error) => {
                    if let Some(sink) = &self.recording_sink {
                        sink.interrupt();
                    }
                    self.audit_exit(oxideterm_audit::AuditOutcome::Failed);
                    self.reconcile_prediction();

                    self.lifecycle = TerminalLifecycle::Exited(None);
                    display::display_notice(
                        &mut self.shell_integration,
                        &self.term,
                        &mut self.pending_events,
                        format!("\r\nMosh connection failed: {error}\r\n").as_bytes(),
                        crate::OutputCapture::default(),
                        &Default::default(),
                    );
                    self.pending_events.push(TerminalEvent::ChildExited(None));
                    report.mark_changed();
                    break;
                }
                MoshTerminalWorkerEvent::Closed(confirmed) => {
                    self.reconcile_prediction();
                    if self.lifecycle.is_running() {
                        if let Some(sink) = &self.recording_sink {
                            if confirmed {
                                sink.close();
                            } else {
                                sink.interrupt();
                            }
                        }
                        self.audit_exit(if confirmed {
                            oxideterm_audit::AuditOutcome::Succeeded
                        } else {
                            oxideterm_audit::AuditOutcome::Interrupted
                        });

                        self.lifecycle = TerminalLifecycle::Exited(None);
                        self.pending_events.push(TerminalEvent::ChildExited(None));
                        report.mark_changed();
                    }
                    break;
                }
            }
            report.events_drained += 1;
        }
        report.pending_bytes = self.worker_rx.pending_bytes();
        report.drain_duration = started.elapsed();
        report
    }

    fn apply_remote_resize(&mut self, columns: u16, rows: u16) {
        if columns < 2 || rows < 2 {
            return;
        }
        self.manual.resize(columns.into(), rows.into());
        self.resize.cols = usize::from(columns);
        self.resize.rows = usize::from(rows);
        self.term.lock().resize(TerminalSize {
            cols: self.resize.cols,
            rows: self.resize.rows,
            cell_width: self.resize.cell_width,
            cell_height: self.resize.cell_height,
        });
        if let Some(pending) = &mut self.recording_pending {
            pending.resize(columns, rows);
        }
    }

    fn feed_transport_output(&mut self, bytes: &[u8]) {
        let processed = apply_terminal_output_processor(&self.output_processor, bytes);
        let bytes = processed.as_ref();
        self.advance_display(Input::Bytes(bytes));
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
            decoder: None,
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

    fn prediction_elapsed_milliseconds(&self) -> u64 {
        u64::try_from(self.prediction_started_at.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    // Only a display snapshot may see speculative input. Searches, recording,
    // protocol replies and subsequent edits always read the authoritative grid.
    fn capture_preview(
        &self,
        capture: impl FnOnce(&mut Term<LocalEventListener>) -> TerminalSnapshot,
    ) -> TerminalSnapshot {
        let mut term = self.term.lock();
        let Some(preview) = &self.preview else {
            return capture(&mut term);
        };
        preview.capture(&mut term, capture)
    }

    fn reconcile_prediction(&mut self) {
        let _ = self.predictor.reconcile();
        if let Some(preview) = self.preview.take() {
            self.term.lock().damage_preview_row(preview.line);
            self.pending_events.push(TerminalEvent::Wakeup);
        }
    }

    fn queue_user_input(&mut self, bytes: &[u8], action: PredictionAction) -> Result<()> {
        if !self.lifecycle.is_running() || bytes.is_empty() {
            return Ok(());
        }
        let prediction_id = self.next_prediction_id;
        self.send_command(MoshTerminalCommand::Data {
            prediction_id,
            bytes: zeroize::Zeroizing::new(bytes.to_vec()),
        })?;
        self.next_prediction_id = self.next_prediction_id.saturating_add(1);
        let now = self.prediction_elapsed_milliseconds();
        if action == PredictionAction::Barrier || !self.predictor.display_enabled() {
            let _ = self
                .predictor
                .offer_edit(prediction_id, action, None, Some(now));
            return Ok(());
        }
        let mut term = self.term.lock();
        let grid = term.grid();
        let point = grid.cursor.point;
        let context = PredictionContext {
            row: point.line.0 as u16,
            column: point.column.0 as u16,
            columns: grid.columns().min(usize::from(u16::MAX)) as u16,
            attributes: Vec::new(),
            cursor_state: Vec::new(),
        };
        if grid.cursor.input_needs_wrap
            || grid.cursor.template.flags.contains(Flags::HIDDEN)
            || term
                .mode()
                .intersects(TermMode::LR_MARGIN | TermMode::ORIGIN)
            || grid[point.line].rendition() != 0
            || grid.cell(point).flags.contains(Flags::WIDE_CHAR_SPACER)
            || self.preview.is_none()
                && grid[point.line]
                    .iter()
                    .skip(point.column.0)
                    .any(|cell| cell.sized().is_some())
        {
            let _ = self.predictor.offer_edit(
                prediction_id,
                PredictionAction::Barrier,
                None,
                Some(now),
            );
            return Ok(());
        }
        if let Some(width) =
            self.predictor
                .offer_edit(prediction_id, action, Some(&context), Some(now))
        {
            let preview = self.preview.get_or_insert_with(|| MoshPreview {
                line: point.line,
                column: point.column,
                row: std::cell::RefCell::new(grid[point.line].clone()),
            });
            preview.apply(action, width, grid);
            term.damage_preview_row(point.line);
            self.pending_events.push(TerminalEvent::Wakeup);
        }
        Ok(())
    }

    fn handle_alacritty_event(&mut self, event: AlacEvent) -> bool {
        match event {
            AlacEvent::Title(title) => {
                self.title = title.clone();
                self.pending_events.push(TerminalEvent::TitleChanged(title));
                false
            }
            AlacEvent::ResetTitle => {
                self.pending_events
                    .push(TerminalEvent::TitleChanged(self.title.clone()));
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
                self.pending_events
                    .push(TerminalEvent::ClipboardStore(target, text));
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
            AlacEvent::TextAreaSizeRequest(_) | AlacEvent::ChildExit(_) | AlacEvent::Exit => false,
        }
    }
}

impl Drop for MoshTerminalSession {
    fn drop(&mut self) {
        // The workspace runtime may survive this pane, so send an explicit close request.
        self.shutdown();
    }
}

impl TerminalSessionBackend for MoshTerminalSession {
    fn kind(&self) -> TerminalSessionKind {
        TerminalSessionKind::Mosh
    }

    fn title(&self) -> Option<String> {
        Some(self.title.clone())
    }

    fn lifecycle(&self) -> TerminalLifecycle {
        self.lifecycle.clone()
    }

    fn process_info(&self) -> TerminalProcessInfo {
        TerminalProcessInfo::default()
    }

    fn refresh_process_info(&mut self) {}

    fn pending_output_flush_delay(&self) -> Option<Duration> {
        let expiry = self.predictor.expiry_milliseconds().map(|at| {
            Duration::from_millis(at.saturating_sub(self.prediction_elapsed_milliseconds()))
        });
        self.engine.sync_delay().into_iter().chain(expiry).min()
    }

    fn read_pending(&mut self) -> bool {
        self.read_pending_with_budget(TerminalDrainBudget::unlimited())
            .changed
    }

    fn read_pending_with_budget(&mut self, budget: TerminalDrainBudget) -> TerminalDrainReport {
        let started = Instant::now();
        let mut report = self.drain_worker_events_with_budget(budget);
        if self.engine.sync_due(false) {
            self.reconcile_prediction();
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
        self.queue_user_input(bytes, prediction_action_from_input(bytes))
    }

    fn write_protocol_bytes(&mut self, bytes: &[u8]) -> Result<()> {
        self.queue_user_input(bytes, PredictionAction::Barrier)
    }

    fn write_text(&mut self, text: &str) -> Result<()> {
        self.queue_user_input(
            text.as_bytes(),
            prediction_action_from_input(text.as_bytes()),
        )
    }

    fn paste_text(&mut self, text: &str) -> Result<()> {
        let bytes = if self.mode().contains(TermMode::BRACKETED_PASTE) {
            [
                b"\x1b[200~".as_slice(),
                text.as_bytes(),
                b"\x1b[201~".as_slice(),
            ]
            .concat()
        } else {
            text.as_bytes().to_vec()
        };
        self.queue_user_input(&bytes, PredictionAction::Barrier)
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

    fn set_unicode_width_policy(&mut self, policy: crate::UnicodeWidthPolicy) {
        self.reconcile_prediction();
        self.term.lock().set_unicode_width_policy(policy);
    }

    fn set_encoding(&mut self, _encoding: TerminalEncoding) {
        // Mosh terminal state is defined as UTF-8 and cannot switch encodings.
    }

    fn set_output_processor(&mut self, processor: Option<TerminalOutputProcessor>) {
        self.output_processor = processor;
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

    fn network_resumed(&mut self) {
        if self.lifecycle.is_running() && self.connected {
            self.predictor.set_round_trip_milliseconds(None);
            self.reconcile_prediction();
            self.resume.notify_one();
        }
    }

    fn mosh_connection_status(&self) -> Option<MoshConnectionStatus> {
        Some(if self.lifecycle.is_running() {
            self.connection_status
        } else {
            MoshConnectionStatus::Interrupted
        })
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
        self.reconcile_prediction();
        let grid_changed = self.resize.cols != resize.cols || self.resize.rows != resize.rows;
        self.manual.resize(resize.cols, resize.rows);
        self.resize = resize;
        let replies = {
            let mut term = self.term.lock();
            term.resize_with_area(TerminalSize {
                cols: resize.cols,
                rows: resize.rows,
                cell_width: resize.cell_width,
                cell_height: resize.cell_height,
            },resize.area());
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
        let _ = self.send_command(MoshTerminalCommand::Resize {
            columns: u16::try_from(resize.cols).unwrap_or(u16::MAX),
            rows: u16::try_from(resize.rows).unwrap_or(u16::MAX),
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
        self.capture_preview(|term| {
            scroll_snapshot_from_term(
                term,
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
        })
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
        let maximum = term.total_lines().saturating_sub(term.screen_lines());
        let current = term.grid().display_offset();
        let delta = offset.min(maximum) as i32 - current as i32;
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
        search_matches_from_term(&self.term.lock(), self.resize.cols, query)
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
        self.reconcile_prediction();
        clear_terminal_buffer(&mut self.term.lock());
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
        terminal_buffer_text_from_term(&self.term.lock(), self.resize.cols)
    }

    fn command_output_text(&self, mark: &TerminalCommandMark) -> String {
        command_output_text_from_term(&self.term.lock(), mark)
    }

    fn snapshot(&self) -> TerminalSnapshot {
        self.capture_preview(|term| {
            snapshot_from_term(
                term,
                TerminalSize {
                    cols: self.resize.cols,
                    rows: self.resize.rows,
                    cell_width: self.resize.cell_width,
                    cell_height: self.resize.cell_height,
                },
                &self.graphics,
                &self.palette,
            )
        })
    }

    fn snapshot_consuming_damage(&self) -> TerminalSnapshot {
        self.capture_preview(|term| {
            oxideterm_terminal_emulator::convert::snapshot_consuming_damage(
                term,
                TerminalSize {
                    cols: self.resize.cols,
                    rows: self.resize.rows,
                    cell_width: self.resize.cell_width,
                    cell_height: self.resize.cell_height,
                },
                &self.graphics,
                &self.palette,
            )
        })
    }

    fn snapshot_incremental(&self, previous: &TerminalSnapshot) -> TerminalSnapshot {
        self.capture_preview(|term| {
            incremental_snapshot_from_term(
                term,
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
        })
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
        let size = TerminalSize {
            cols: self.resize.cols,
            rows: self.resize.rows,
            cell_width: self.resize.cell_width,
            cell_height: self.resize.cell_height,
        };
        if let Some(preview) = &self.preview {
            preview.capture(&mut term, |term| {
                access.visit(term, size, &self.graphics, &self.palette)
            });
        } else {
            access.visit(&mut term, size, &self.graphics, &self.palette);
        }
        Some(())
    }

    fn snapshot_with_display_offset(
        &self,
        display_offset: usize,
        rows: usize,
        previous: Option<&TerminalSnapshot>,
    ) -> TerminalSnapshot {
        self.capture_preview(|term| {
            snapshot_from_term_with_display_offset(
                term,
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
        })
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
        self.reconcile_prediction();
        if let Some(cancellation) = self.startup_cancellation.take() {
            cancellation.cancel();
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
                    "mosh_disconnect",
                    None,
                    oxideterm_audit::AuditOutcome::CancelRequested,
                    oxideterm_audit::AuditEvidence::Dispatch,
                    oxideterm_audit::AuditAuthorization::NotRequired,
                );
            }
            self.connected = false;
        }
        if let Some(shutdown) = self.shutdown_tx.take() {
            let _ = shutdown.send(());
        }
        self.lifecycle = TerminalLifecycle::Closed;
    }
}

async fn run_mosh_terminal_worker(
    resume: Arc<tokio::sync::Notify>,
    executable: std::path::PathBuf,
    lease: Result<oxideterm_mosh::MoshSessionLease, oxideterm_mosh::MoshSessionStartError>,
    mut bootstrap: oxideterm_mosh::MoshBootstrapConfig,
    bootstrap_context: oxideterm_mosh::MoshBootstrapContext,
    initial_resize: TerminalResize,
    mut command_rx: tokio::sync::mpsc::Receiver<MoshTerminalCommand>,
    shutdown_rx: tokio::sync::oneshot::Receiver<()>,
    worker_tx: crate::backpressure::ByteBoundedSender<MoshTerminalWorkerEvent>,
) {
    bootstrap.terminal_columns = u16::try_from(initial_resize.cols).unwrap_or(u16::MAX);
    bootstrap.terminal_rows = u16::try_from(initial_resize.rows).unwrap_or(u16::MAX);
    let mut lease = match lease {
        Ok(lease) => lease,
        Err(error) => {
            let _ = worker_tx.send_control(MoshTerminalWorkerEvent::Failed(error.to_string()));
            return;
        }
    };
    let bootstrap = tokio::select! {
        biased;
        _ = lease.cancelled() => {
            let _ = worker_tx.send_control(MoshTerminalWorkerEvent::Closed(false));
            return;
        }
        result = oxideterm_mosh::bootstrap_mosh(bootstrap, bootstrap_context) => result,
    };
    let bootstrap = match bootstrap {
        Ok(bootstrap) => bootstrap,
        Err(error) => {
            let _ = worker_tx.send_control(MoshTerminalWorkerEvent::Failed(error.to_string()));
            return;
        }
    };
    let session_config = oxideterm_mosh::MoshSessionConfig {
        executable,
        lease,
        remote_host: bootstrap.remote_host,
        remote_port: bootstrap.remote_port,
        ip_family: bootstrap.ip_family,
        columns: u16::try_from(initial_resize.cols).unwrap_or(u16::MAX),
        rows: u16::try_from(initial_resize.rows).unwrap_or(u16::MAX),
        key: bootstrap.key,
    };
    let (mut client, owner) = match oxideterm_mosh::start_mosh_session(session_config).await {
        Ok(session) => session,
        Err(error) => {
            let _ = worker_tx.send_control(MoshTerminalWorkerEvent::Failed(error.to_string()));
            return;
        }
    };
    let _ = worker_tx.send_control(MoshTerminalWorkerEvent::Connected);
    // Shutdown must also interrupt an in-flight write to a full plugin mailbox.
    let forward = async {
        let mut accepting_commands = true;
        let mut pending_output: Option<std::pin::Pin<Box<_>>> = None;

        loop {
            tokio::select! {
                _ = resume.notified(), if accepting_commands => {
                    if client.network_resumed().await.is_err() {
                        accepting_commands = false;
                        command_rx.close();
                    }
                }
                command = command_rx.recv(), if accepting_commands => {
                    let result = match command {
                        Some(MoshTerminalCommand::Data { prediction_id, mut bytes }) =>
                            client.send_input_for_prediction(prediction_id, std::mem::take(&mut *bytes)).await,
                        Some(MoshTerminalCommand::Resize { columns, rows }) =>
                            client.resize(columns, rows).await,
                        None => return,
                    };
                    if result.is_err() {
                        // The supervisor still owns the ordered output tail and failure reason.
                        accepting_commands = false;
                        command_rx.close();
                    }
                }
                sent = async {
                    match &mut pending_output {
                        Some(send) => send.await,
                        None => std::future::pending::<std::result::Result<(), MoshTerminalWorkerEvent>>().await,
                    }
                } => {
                    pending_output = None;
                    if sent.is_err() { return; }
                }
                event = client.next_event(), if pending_output.is_none() => {
                    let Some(event) = event else {
                        let _ = worker_tx.send_control(MoshTerminalWorkerEvent::Closed(false));
                        return;
                    };
                    match event {
                        oxideterm_mosh::MoshSessionEvent::Output(bytes) => {
                            let byte_len = bytes.len();
                            pending_output = Some(Box::pin(worker_tx.send_async(MoshTerminalWorkerEvent::Output(zeroize::Zeroizing::new(bytes)), byte_len)));
                        }
                        oxideterm_mosh::MoshSessionEvent::RemoteResize { columns, rows } => {
                            let _ = worker_tx.send_control(MoshTerminalWorkerEvent::RemoteResize { columns, rows });
                        }
                        oxideterm_mosh::MoshSessionEvent::ConnectionStateChanged(state) => {
                            let status = match state {
                                oxideterm_mosh::MoshConnectionState::Connecting => MoshConnectionStatus::Connecting,
                                oxideterm_mosh::MoshConnectionState::Connected => MoshConnectionStatus::Connected,
                                oxideterm_mosh::MoshConnectionState::Interrupted => MoshConnectionStatus::Interrupted,
                            };
                            let _ = worker_tx.send_control(MoshTerminalWorkerEvent::ConnectionState(status));
                        }
                        oxideterm_mosh::MoshSessionEvent::Closed(outcome) => {
                            let confirmed = !matches!(outcome, oxideterm_mosh::ShutdownOutcome::TimedOut);
                            let _ = worker_tx.send_control(MoshTerminalWorkerEvent::Closed(confirmed));
                            return;
                        }
                        oxideterm_mosh::MoshSessionEvent::Failed(error) => {
                            let _ = worker_tx.send_control(MoshTerminalWorkerEvent::Failed(error));
                            return;
                        }
                        oxideterm_mosh::MoshSessionEvent::RoundTripEstimate(milliseconds) => {
                            let _ = worker_tx.send_control(MoshTerminalWorkerEvent::RoundTripEstimate(milliseconds));
                        }
                        oxideterm_mosh::MoshSessionEvent::PredictionAcknowledged(frame_id) => {
                            let _ = worker_tx.send_control(MoshTerminalWorkerEvent::PredictionAcknowledged(frame_id));
                        }
                        oxideterm_mosh::MoshSessionEvent::RemoteStateAdvanced(_) => {}
                    }
                }
            }
        }
    };
    tokio::select! {
        biased;
        _ = shutdown_rx => {},
        () = forward => return,
    }
    drop(command_rx);
    // Drain while the owner drives its bounded graceful shutdown.
    let drain = async {
        while let Some(event) = client.next_event().await {
            if let oxideterm_mosh::MoshSessionEvent::Output(mut bytes) = event {
                zeroize::Zeroize::zeroize(&mut bytes);
            }
        }
    };
    tokio::join!(owner.shutdown(), drain);
    let _ = worker_tx.send_control(MoshTerminalWorkerEvent::Closed(false));
}

fn prediction_action_from_input(bytes: &[u8]) -> PredictionAction {
    match bytes {
        [0x08] | [0x7f] => PredictionAction::Backspace,
        b"\x1b[D" | b"\x1bOD" => PredictionAction::Left,
        b"\x1b[C" | b"\x1bOC" => PredictionAction::Right,
        _ => {
            let Ok(text) = std::str::from_utf8(bytes) else {
                return PredictionAction::Barrier;
            };
            let mut characters = text.chars();
            let Some(character) = characters.next() else {
                return PredictionAction::Barrier;
            };
            if characters.next().is_some() || character.is_control() {
                PredictionAction::Barrier
            } else if character.is_ascii() {
                PredictionAction::PrintableAscii(character as u8)
            } else {
                PredictionAction::PrintableUtf8(character)
            }
        }
    }
}

// At most one line is copied per prediction span. The peer keeps ownership
// of the original row, including any cells shifted past the right margin.
struct MoshPreview {
    line: Line,
    column: PreviewColumn,
    row: std::cell::RefCell<PreviewRow<AlacrittyCell>>,
}

impl MoshPreview {
    fn apply(
        &mut self,
        action: PredictionAction,
        width: usize,
        grid: &oxideterm_terminal_engine::grid::Grid<AlacrittyCell>,
    ) {
        match action {
            PredictionAction::Left => self.column.0 -= width,
            PredictionAction::Right => self.column.0 += width,
            PredictionAction::Backspace => {
                self.column.0 -= width;
                let cells = &mut self.row.get_mut().as_mut_slice()[self.column.0..];
                cells.rotate_left(width);
                // Also restore the leading half if the prior insert cut a wide pair.
                let start = (cells.len() - width).saturating_sub(1);
                for (index, slot) in cells.iter_mut().enumerate().skip(start) {
                    let original =
                        grid[self.line].cell(PreviewColumn(grid.cursor.point.column.0 + index));
                    *slot = AlacrittyCell {
                        c: original.c,
                        fg: original.fg,
                        bg: original.bg,
                        flags: original.flags,
                        extra: original.extra.cloned(),
                    };
                }
                if let Some(last) = cells
                    .last_mut()
                    .filter(|cell| cell.flags.contains(Flags::WIDE_CHAR))
                {
                    *last = AlacrittyCell::default();
                }
            }
            PredictionAction::Barrier => {}
            PredictionAction::PrintableAscii(_) | PredictionAction::PrintableUtf8(_) => {
                let c = match action {
                    PredictionAction::PrintableAscii(byte) => char::from(byte),
                    PredictionAction::PrintableUtf8(c) => c,
                    _ => unreachable!(),
                };
                let cells = &mut self.row.get_mut().as_mut_slice()[self.column.0..];
                cells.rotate_right(width);
                let mut cell = grid.cursor.template.clone();
                cell.c = c;
                cell.flags.remove(Flags::ALL_UNDERLINES);
                cell.flags.insert(Flags::UNDERLINE);
                if width == 2 {
                    let mut spacer = cell.clone();
                    spacer.c = ' ';
                    spacer.flags.insert(Flags::WIDE_CHAR_SPACER);
                    cells[1] = spacer;
                    cell.flags.insert(Flags::WIDE_CHAR);
                }
                cells[0] = cell;
                if let Some(last) = cells
                    .last_mut()
                    .filter(|cell| cell.flags.contains(Flags::WIDE_CHAR))
                {
                    *last = AlacrittyCell::default();
                }
                self.column.0 += width;
            }
        }
    }

    fn capture<R>(
        &self,
        term: &mut Term<LocalEventListener>,
        capture: impl FnOnce(&mut Term<LocalEventListener>) -> R,
    ) -> R {
        // Restore even if a snapshot consumer unwinds with the mutex held.
        struct Restore<'a> {
            term: &'a mut Term<LocalEventListener>,
            line: Line,
            column: PreviewColumn,
            row: &'a mut PreviewRow<AlacrittyCell>,
        }
        impl Drop for Restore<'_> {
            fn drop(&mut self) {
                self.term.swap_preview_row(self.line, self.row);
                self.term.grid_mut().cursor.point.column = self.column;
            }
        }

        let mut row = self.row.borrow_mut();
        term.swap_preview_row(self.line, &mut row);
        let column = std::mem::replace(&mut term.grid_mut().cursor.point.column, self.column);
        let restore = Restore {
            term,
            line: self.line,
            column,
            row: &mut row,
        };
        capture(restore.term)
    }
}

#[cfg(test)]
#[test]
fn mosh_prediction_keeps_the_authoritative_cursor_and_right_edge() {
    let size = TerminalSize {
        cols: 8,
        rows: 2,
        cell_width: 8,
        cell_height: 16,
    };
    let (listener, _events) = local_event_channel();
    let mut term = Term::new(Config::default(), &size, listener);
    TerminalEngine::apply_local_ansi(&mut term, b">1234567\r\x1b[C");
    let mut overlay = PredictionOverlay::new(PredictionDisplay::Always, false);
    let mut preview = MoshPreview {
        line: Line(0),
        column: PreviewColumn(1),
        row: std::cell::RefCell::new(term.grid()[Line(0)].clone()),
    };
    for (frame, action, expected_col, last) in [
        (0, PredictionAction::PrintableAscii(b'a'), 2, '6'),
        (1, PredictionAction::PrintableUtf8('界'), 4, '4'),
        (2, PredictionAction::Backspace, 2, '6'),
    ] {
        let anchor = PredictionContext {
            row: 0,
            column: term.grid().cursor.point.column.0 as u16,
            columns: 8,
            attributes: Vec::new(),
            cursor_state: Vec::new(),
        };
        let width = overlay
            .offer_edit(frame, action, Some(&anchor), Some(0))
            .unwrap();
        preview.apply(action, width, term.grid());
        preview.capture(&mut term, |visible| {
            assert_eq!(visible.grid().cursor.point.column.0, expected_col);
            assert_eq!(visible.grid()[Line(0)].cell(PreviewColumn(7)).c, last);
        });
        assert_eq!(term.grid().cursor.point.column.0, 1);
        assert_eq!(term.grid()[Line(0)].cell(PreviewColumn(7)).c, '7');
    }
}
