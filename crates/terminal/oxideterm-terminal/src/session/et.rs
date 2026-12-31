// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use oxideterm_et::{
    EtConnectionState, EtSessionEvent, EtShutdownOutcome, EtTunnelSpec, EtTunnelState,
};

pub type EtConnectionStatus = EtConnectionState;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EtTunnelStatus {
    pub active_connections: usize,
    pub state: EtTunnelState,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EtTerminalStatus {
    pub connection: EtConnectionStatus,
    pub round_trip_ms: Option<u16>,
    /// Helper rule indices enumerate local rules first, then reverse rules.
    pub tunnels: std::collections::BTreeMap<usize, EtTunnelStatus>,
    pub exit_status: Option<i32>,
    pub shutdown_outcome: Option<EtShutdownOutcome>,
}

pub struct EtTerminalConfig {
    pub executable: std::path::PathBuf,
    pub plugin_sessions: Arc<oxideterm_et::EtPluginSessions>,
    pub title: String,
    pub bootstrap: oxideterm_et::EtBootstrapConfig,
    pub bootstrap_context: oxideterm_et::EtBootstrapContext,
    pub disconnect_timeout_secs: Option<u32>,
    pub tunnels: Vec<EtTunnelSpec>,
    pub reverse_tunnels: Vec<EtTunnelSpec>,
    pub env: std::collections::HashMap<String, String>,
    pub post_connect_command: Option<String>,
    pub default_project_directory: Option<String>,
    /// The workspace runtime stays alive long enough to detach and reap the helper.
    pub task_runtime: Arc<Runtime>,
}

pub struct EtTerminalSession {
    audit: Option<oxideterm_audit::AuditContext>,
    connect_audit: Option<oxideterm_audit::AuditOperation>,
    parser_state: SshParser,
    default_title: String,
    status: EtTerminalStatus,
    lifecycle: TerminalLifecycle,
    startup_cancellation: Option<oxideterm_et::EtSessionCancellation>,
    shutdown: Option<tokio::sync::oneshot::Sender<()>>,
    events: crate::backpressure::ByteBoundedReceiver<EtSessionEvent>,
    deferred: Option<crate::backpressure::ByteBoundedItem<EtSessionEvent>>,
    post_connect_command: Option<zeroize::Zeroizing<String>>,
    default_project_directory: Option<String>,
}

impl EtTerminalSession {
    pub fn new(
        mut config: EtTerminalConfig,
        audit: Option<oxideterm_audit::AuditContext>,
        cols: usize,
        rows: usize,
        graphics_options: GraphicsOptions,
        scrollback_lines: usize,
    ) -> Self {
        let resize = TerminalResize::new(cols, rows, 0, 0);
        // ET owns only its helper. The bootstrap owns and releases its separate SSH connection.
        let lease = config.plugin_sessions.acquire();
        let cancellation = lease.as_ref().ok().map(|lease| lease.cancellation());
        let (mut session, commands, events, shutdown, activity) = Self::stream(
            config.title.clone(),
            audit,
            resize,
            graphics_options,
            scrollback_lines,
            config.post_connect_command.take(),
            config.default_project_directory.take(),
        );
        session.startup_cancellation = cancellation;
        let runtime = config.task_runtime.clone();
        runtime.spawn(run_et_terminal_worker(
            config, resize, lease, commands, events, shutdown, activity,
        ));
        session
    }

    fn stream(
        title: String,
        audit: Option<oxideterm_audit::AuditContext>,
        resize: TerminalResize,
        graphics_options: GraphicsOptions,
        scrollback_lines: usize,
        post_connect_command: Option<String>,
        default_project_directory: Option<String>,
    ) -> (
        Self,
        tokio::sync::mpsc::Receiver<SshTransportCommand>,
        crate::backpressure::ByteBoundedSender<EtSessionEvent>,
        tokio::sync::oneshot::Receiver<()>,
        crate::activity::TerminalActivitySender,
    ) {
        // The same byte-stream parser handles OSC markers, graphics, recording and tmux -CC.
        let (mut parser_state, activity) = SshParser::new_stream(
            title.clone(),
            title.clone(),
            resize,
            graphics_options,
            TerminalEncoding::Utf8,
            scrollback_lines,
            None,
        );
        let (tx, commands) = tokio::sync::mpsc::channel(32);
        parser_state.command_tx = Some(tx.into());
        parser_state.set_recording_context(audit.as_ref());
        let (event_tx, events) = crate::backpressure::byte_bounded_channel_with_activity(
            crate::backpressure::TRANSPORT_OUTPUT_BACKLOG_BYTES,
            activity.clone(),
        );
        let (shutdown_tx, shutdown) = tokio::sync::oneshot::channel();
        let connect_audit = Some(oxideterm_audit::AuditOperation::in_context(
            audit.as_ref(),
            oxideterm_audit::AuditCategory::Connection,
            "et_connect",
            None,
        ));
        (
            Self {
                audit,
                connect_audit,
                parser_state,
                default_title: title,
                status: EtTerminalStatus {
                    connection: EtConnectionStatus::Connecting,
                    round_trip_ms: None,
                    tunnels: Default::default(),
                    exit_status: None,
                    shutdown_outcome: None,
                },
                lifecycle: TerminalLifecycle::Running,
                startup_cancellation: None,
                shutdown: Some(shutdown_tx),
                events,
                deferred: None,
                post_connect_command: post_connect_command.map(zeroize::Zeroizing::new),
                default_project_directory,
            },
            commands,
            event_tx,
            shutdown,
            activity,
        )
    }

    fn send_post_connect_command(&mut self) {
        let directory = self.default_project_directory.take();
        let command = self.post_connect_command.take();
        match terminal_startup_input(directory.as_deref(), command.as_ref().map(|s| s.as_str())) {
            Ok(Some(bytes)) => {
                let _ = self
                    .parser_state
                    .send_command(SshTransportCommand::Data(bytes));
            }
            Ok(None) => {}
            Err(error) => self
                .parser_state
                .feed_utf8_terminal_output(format!("\r\n{error}\r\n").as_bytes()),
        }
    }

    fn observe_exit(&mut self, outcome: oxideterm_audit::AuditOutcome) {
        if let Some(operation) = self.connect_audit.take() {
            operation.finish(
                outcome,
                oxideterm_audit::AuditEvidence::Lifecycle,
                None,
                None,
            );
        } else if let Some(context) = &self.audit {
            context.observe(
                oxideterm_audit::AuditCategory::Connection,
                "et_disconnect",
                None,
                outcome,
                oxideterm_audit::AuditEvidence::Lifecycle,
                oxideterm_audit::AuditAuthorization::NotRequired,
            );
        }
    }

    fn finish(&mut self, confirmed: bool, failure: Option<String>) {
        if !self.lifecycle.is_running() {
            return;
        }
        if confirmed {
            self.parser_state.close_recording();
        } else {
            self.parser_state.interrupt_recording();
        }
        if let Some(error) = failure.as_ref() {
            self.parser_state.feed_utf8_terminal_output(
                format!("\r\nET connection failed: {error}\r\n").as_bytes(),
            );
            if self.connect_audit.is_some() {
                self.parser_state
                    .pending_events
                    .push(TerminalEvent::StartupFailed);
            }
        }
        self.observe_exit(if failure.is_some() {
            oxideterm_audit::AuditOutcome::Failed
        } else if confirmed {
            oxideterm_audit::AuditOutcome::Succeeded
        } else {
            oxideterm_audit::AuditOutcome::Interrupted
        });
        self.parser_state.retire_transport();
        self.post_connect_command.take();
        self.default_project_directory.take();
        self.status.connection = EtConnectionStatus::Interrupted;
        self.status.round_trip_ms = None;
        for tunnel in self.status.tunnels.values_mut() {
            if tunnel.state != EtTunnelState::Failed {
                tunnel.state = EtTunnelState::Closed;
            }
            tunnel.active_connections = 0;
        }
        self.lifecycle = TerminalLifecycle::Exited(self.status.exit_status);
        self.parser_state
            .pending_events
            .push(TerminalEvent::ChildExited(self.status.exit_status));
    }

    fn handle_event(&mut self, event: EtSessionEvent) {
        match event {
            EtSessionEvent::Output(bytes) => {
                if !bytes.is_empty() && self.status.connection == EtConnectionStatus::Connected {
                    self.send_post_connect_command();
                }
                self.parser_state
                    .feed_plain_transport_output_to_terminal(&bytes);
            }
            EtSessionEvent::ConnectionStateChanged(state) => {
                self.status.connection = state;
                if state != EtConnectionStatus::Connected {
                    self.status.round_trip_ms = None;
                } else {
                    self.startup_cancellation = None;
                    if let Some(operation) = self.connect_audit.take() {
                        operation.finish(
                            oxideterm_audit::AuditOutcome::Succeeded,
                            oxideterm_audit::AuditEvidence::Protocol,
                            None,
                            None,
                        );
                        self.parser_state
                            .pending_events
                            .push(TerminalEvent::TitleChanged(self.default_title.clone()));
                    }
                }
            }
            EtSessionEvent::RoundTripEstimate(ms) => self.status.round_trip_ms = Some(ms),
            EtSessionEvent::TunnelStateChanged {
                tunnel_id,
                active_connections,
                state,
                error,
            } => {
                self.status.tunnels.insert(
                    tunnel_id,
                    EtTunnelStatus {
                        active_connections,
                        state,
                        error,
                    },
                );
            }
            EtSessionEvent::ExitStatus(code) => self.status.exit_status = Some(code),
            EtSessionEvent::Closed(outcome) => {
                self.status.shutdown_outcome = Some(outcome);
                self.finish(outcome != EtShutdownOutcome::TimedOut, None);
            }
            EtSessionEvent::Failed(error) => self.finish(false, Some(error)),
        }
    }
}

impl Drop for EtTerminalSession {
    fn drop(&mut self) {
        self.shutdown();
    }
}

// Both stream backends expose the same parser-owned grid, selection and history.
macro_rules! stream_grid_methods {
    () => {
        fn scroll_lines(&mut self, delta: i32) {
            if delta != 0 {
                self.parser_state
                    .display_term()
                    .lock()
                    .scroll_display(Scroll::Delta(delta));
            }
        }

        fn scroll_lines_snapshot_incremental(
            &mut self,
            delta: i32,
            previous: &TerminalSnapshot,
        ) -> TerminalSnapshot {
            if self.parser_state.tmux_display.is_active() {
                self.scroll_lines(delta);
                let size = TerminalSize {
                    cols: self.parser_state.resize.cols,
                    rows: self.parser_state.resize.rows,
                    cell_width: self.parser_state.resize.cell_width,
                    cell_height: self.parser_state.resize.cell_height,
                };
                if let Some(snapshot) = self
                    .parser_state
                    .tmux_display
                    .snapshot(size, Some(previous))
                {
                    return snapshot;
                }
            }
            let term = self.parser_state.display_term();
            let mut term = term.lock();
            scroll_snapshot_from_term(
                &mut term,
                TerminalSize {
                    cols: self.parser_state.resize.cols,
                    rows: self.parser_state.resize.rows,
                    cell_width: self.parser_state.resize.cell_width,
                    cell_height: self.parser_state.resize.cell_height,
                },
                &self.parser_state.graphics,
                &self.parser_state.palette,
                delta,
                previous,
            )
        }

        fn page_up(&mut self) {
            self.parser_state
                .display_term()
                .lock()
                .scroll_display(Scroll::PageUp);
        }

        fn page_down(&mut self) {
            self.parser_state
                .display_term()
                .lock()
                .scroll_display(Scroll::PageDown);
        }

        fn scroll_to_top(&mut self) {
            self.parser_state
                .display_term()
                .lock()
                .scroll_display(Scroll::Top);
        }

        fn scroll_to_bottom(&mut self) {
            self.parser_state
                .display_term()
                .lock()
                .scroll_display(Scroll::Bottom);
        }

        fn scroll_to_display_offset(&mut self, offset: usize) {
            let term = self.parser_state.display_term();
            let mut term = term.lock();
            let max_offset = term.total_lines().saturating_sub(term.screen_lines());
            let target = offset.min(max_offset);
            let current = term.grid().display_offset();
            let delta = target as i32 - current as i32;
            if delta != 0 {
                term.scroll_display(Scroll::Delta(delta));
            }
        }

        fn retained_grid_bounds(&self) -> TerminalRetainedBounds {
            retained_grid_bounds_from_term(&self.parser_state.display_term().lock())
        }

        fn extract_grid_text(&self, request: GridTextExtractRequest) -> GridTextExtractResult {
            extract_grid_text_from_term(&self.parser_state.display_term().lock(), request)
        }

        fn search_matches(&self, query: &str) -> Vec<TerminalSearchMatch> {
            let term = self.parser_state.display_term();
            let term = term.lock();
            search_matches_from_term(&term, self.parser_state.resize.cols, query)
        }

        fn search_source(&self) -> Option<crate::TerminalSearchSource> {
            Some(crate::TerminalSearchSource::new(
                self.parser_state.display_term(),
                self.parser_state.resize.cols,
            ))
        }

        fn try_memory_bytes_into(
            &self,
            seen_image_buffers: &mut std::collections::HashSet<usize>,
        ) -> Option<usize> {
            self.parser_state.try_memory_bytes_into(seen_image_buffers)
        }

        fn set_selection(&self, selection: Option<crate::TerminalSelectionRange>) {
            crate::selection::set_term_selection(
                &mut self.parser_state.display_term().lock(),
                selection,
            );
        }

        fn selection(&self) -> Option<crate::TerminalSelectionRange> {
            crate::selection::term_selection(&self.parser_state.display_term().lock())
        }

        fn clear_buffer(&mut self) {
            let _ = self.clear_buffer_for_shell();
        }

        fn clear_buffer_for_shell(&mut self) -> Option<u64> {
            self.parser_state.clear_buffer()
        }

        fn command_output_text(&self, mark: &TerminalCommandMark) -> String {
            let term = self.parser_state.display_term();
            let term = term.lock();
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
            let term = self.parser_state.display_term();
            let term = term.lock();
            crate::history::freeze_history(
                &term, alternate, screen, previous, byte_limit, cancelled,
            )
        }

        fn buffer_text(&self) -> String {
            let term = self.parser_state.display_term();
            let term = term.lock();
            terminal_buffer_text_from_term(&term, self.parser_state.resize.cols)
        }

        fn snapshot(&self) -> TerminalSnapshot {
            let size = TerminalSize {
                cols: self.parser_state.resize.cols,
                rows: self.parser_state.resize.rows,
                cell_width: self.parser_state.resize.cell_width,
                cell_height: self.parser_state.resize.cell_height,
            };
            if let Some(snapshot) = self.parser_state.tmux_display.snapshot(size, None) {
                return snapshot;
            }
            let term = self.parser_state.display_term();
            let term = term.lock();
            snapshot_from_term(
                &term,
                size,
                &self.parser_state.graphics,
                &self.parser_state.palette,
            )
        }

        fn snapshot_consuming_damage(&self) -> TerminalSnapshot {
            let size = TerminalSize {
                cols: self.parser_state.resize.cols,
                rows: self.parser_state.resize.rows,
                cell_width: self.parser_state.resize.cell_width,
                cell_height: self.parser_state.resize.cell_height,
            };
            if let Some(snapshot) = self.parser_state.tmux_display.snapshot(size, None) {
                return snapshot;
            }
            let term = self.parser_state.display_term();
            let mut term = term.lock();
            oxideterm_terminal_emulator::convert::snapshot_consuming_damage(
                &mut term,
                size,
                &self.parser_state.graphics,
                &self.parser_state.palette,
            )
        }

        fn snapshot_incremental(&self, previous: &TerminalSnapshot) -> TerminalSnapshot {
            let size = TerminalSize {
                cols: self.parser_state.resize.cols,
                rows: self.parser_state.resize.rows,
                cell_width: self.parser_state.resize.cell_width,
                cell_height: self.parser_state.resize.cell_height,
            };
            if let Some(snapshot) = self
                .parser_state
                .tmux_display
                .snapshot(size, Some(previous))
            {
                return snapshot;
            }
            let term = self.parser_state.display_term();
            let mut term = term.lock();
            incremental_snapshot_from_term(
                &mut term,
                size,
                &self.parser_state.graphics,
                &self.parser_state.palette,
                previous,
            )
        }

        fn capture_logical_viewport(
            &self,
            request: crate::LogicalViewportRequest,
        ) -> Option<crate::LogicalViewport> {
            if let Some(view) = self.parser_state.tmux_display.logical_viewport(request) {
                return Some(view);
            }
            Some(oxideterm_terminal_emulator::logical_viewport::capture_logical_viewport_with_graphics(
                &self.parser_state.term.lock(),
                &self.parser_state.palette,
                request,
                &self.parser_state.graphics,
            ))
        }

        fn try_fold_access(&self, access: FoldAccess<'_>) -> Option<()> {
            if self.parser_state.tmux_display.is_active() {
                return None;
            }
            access.stream(
                &self.parser_state.term,
                &self.parser_state.resize,
                &self.parser_state.graphics,
                &self.parser_state.palette,
            )
        }

        fn snapshot_with_display_offset(
            &self,
            display_offset: usize,
            rows: usize,
            previous: Option<&TerminalSnapshot>,
        ) -> TerminalSnapshot {
            let size = TerminalSize {
                cols: self.parser_state.resize.cols,
                rows,
                cell_width: self.parser_state.resize.cell_width,
                cell_height: self.parser_state.resize.cell_height,
            };
            if let Some(snapshot) = self.parser_state.tmux_display.snapshot(size, None) {
                return snapshot;
            }
            let term = self.parser_state.display_term();
            let term = term.lock();
            snapshot_from_term_with_display_offset(
                &term,
                TerminalSize {
                    rows: self.parser_state.resize.rows,
                    ..size
                },
                &self.parser_state.graphics,
                &self.parser_state.palette,
                display_offset,
                rows,
                previous,
            )
        }

        fn terminate_active_task(&mut self) -> Result<()> {
            self.parser_state.write_protocol_bytes(b"\x03")
        }

        fn kill_active_task(&mut self) -> Result<()> {
            self.parser_state.write_protocol_bytes(b"\x03")
        }
    };
}

impl TerminalSessionBackend for EtTerminalSession {
    fn kind(&self) -> TerminalSessionKind {
        TerminalSessionKind::Et
    }
    fn title(&self) -> Option<String> {
        Some(
            self.parser_state
                .title
                .clone()
                .unwrap_or_else(|| self.default_title.clone()),
        )
    }
    fn lifecycle(&self) -> TerminalLifecycle {
        self.lifecycle.clone()
    }
    fn is_interactive(&self) -> bool {
        self.lifecycle.is_running()
            && matches!(
                self.status.connection,
                EtConnectionStatus::Connected | EtConnectionStatus::Reconnecting
            )
    }
    fn process_info(&self) -> TerminalProcessInfo {
        TerminalProcessInfo::default()
    }
    fn refresh_process_info(&mut self) {}
    fn et_status(&self) -> Option<EtTerminalStatus> {
        Some(self.status.clone())
    }
    fn activity_receiver(&self) -> TerminalActivityReceiver {
        self.parser_state.event_rx.activity_receiver()
    }
    fn take_events(&mut self) -> Vec<TerminalEvent> {
        std::mem::take(&mut self.parser_state.pending_events)
    }
    fn pending_output_flush_delay(&self) -> Option<Duration> {
        self.parser_state.sync_deadline().map(|at| at.saturating_duration_since(Instant::now()))
    }

    fn read_pending(&mut self) -> bool {
        self.read_pending_with_budget(TerminalDrainBudget::unlimited())
            .changed
    }

    fn read_pending_with_budget(&mut self, budget: TerminalDrainBudget) -> TerminalDrainReport {
        let started = Instant::now();
        let mut report = TerminalDrainReport::default();
        if self.lifecycle.is_running() && self.parser_state.flush_synchronized(false) {
            report.mark_changed();
        }
        while self.lifecycle.is_running() && self.parser_state.flush_recording() {
            if budget.time_exhausted(started)
                || report.events_drained >= budget.max_events
                || report.drained_bytes >= budget.max_bytes
            {
                report.budget_exhausted = self.deferred.is_some() || !self.events.is_empty();
                break;
            }
            let event = match self
                .deferred
                .take()
                .map(Ok)
                .unwrap_or_else(|| self.events.try_recv())
            {
                Ok(event) => event,
                Err(crossbeam_channel::TryRecvError::Empty) => break,
                Err(crossbeam_channel::TryRecvError::Disconnected) => {
                    self.parser_state.flush_stream_tail();
                    report.mark_changed();
                    if !self.parser_state.flush_recording() {
                        break;
                    }
                    self.finish(false, None);
                    report.mark_changed();
                    break;
                }
            };
            let count = match event.value() {
                EtSessionEvent::Output(bytes) => bytes.len(),
                _ => 0,
            };
            if report.drained_bytes > 0
                && report.drained_bytes.saturating_add(count) > budget.max_bytes
            {
                self.deferred = Some(event);
                report.budget_exhausted = true;
                break;
            }
            if matches!(event.value(), EtSessionEvent::Closed(_) | EtSessionEvent::Failed(_)) {
                self.parser_state.flush_stream_tail();
                report.mark_changed();
                if !self.parser_state.flush_recording() {
                    self.deferred = Some(event);
                    break;
                }
            }
            let processing_started = budget.collect_performance_metrics.then(Instant::now);
            self.handle_event(event.into_inner());
            if count > 0 {
                report.record_data_chunk(
                    count,
                    processing_started.map_or(Duration::ZERO, |started| started.elapsed()),
                );
            }
            report.events_drained += 1;
            report.mark_changed();
        }
        let _ = self.parser_state.flush_pending_writes();
        while report.events_drained < budget.max_events && !budget.time_exhausted(started) {
            let Ok(event) = self.parser_state.event_rx.try_recv() else {
                break;
            };
            report.events_drained += 1;
            if self.parser_state.handle_alacritty_event(event) {
                report.mark_changed();
            }
        }
        report.budget_exhausted |= !self.parser_state.event_rx.is_empty();
        report.pending_bytes = self.events.pending_bytes();
        report.drain_duration = started.elapsed();
        report
    }

    fn write_input(&mut self, bytes: &[u8]) -> Result<()> {
        self.parser_state.write_input(bytes)
    }

    fn reply_to_tmux(
        &mut self,
        origin: crate::TmuxReplyTarget,
        bytes: zeroize::Zeroizing<Vec<u8>>,
    ) -> Result<()> {
        self.parser_state.reply_to_tmux(origin, bytes)
    }

    fn write_protocol_bytes(&mut self, bytes: &[u8]) -> Result<()> {
        self.parser_state.write_protocol_bytes(bytes)
    }

    fn write_text(&mut self, text: &str) -> Result<()> {
        self.parser_state.write_text(text)
    }

    fn paste_text(&mut self, text: &str) -> Result<()> {
        self.parser_state.paste_text(text)
    }

    fn set_encoding(&mut self, encoding: TerminalEncoding) {
        self.parser_state.set_encoding(encoding)
    }

    fn set_graphics_limits(&mut self, limits: crate::GraphicsLimits) {
        self.parser_state.set_graphics_limits(limits);
    }

    fn set_palette(&mut self, palette: TerminalPalette) {
        self.parser_state.set_palette(palette)
    }

    fn function_key(&self,n:u8,shift:bool,alt:bool)->Option<std::sync::Arc<zeroize::Zeroizing<Vec<u8>>>> {
        self.parser_state.display_term().lock().function_key(n,shift,alt)
    }

    fn set_legacy_keys(&mut self,keys:oxideterm_terminal_engine::attributes::LegacyKeys) {
        self.parser_state.set_legacy_keys(keys);
    }

    fn set_emulation_mode(&mut self, mode: crate::TerminalEmulationMode) {
        self.parser_state.set_emulation_mode(mode);
    }

    fn set_unicode_width_policy(&mut self, policy: crate::UnicodeWidthPolicy) {
        self.parser_state.set_unicode_width_policy(policy)
    }

    fn set_output_processor(&mut self, processor: Option<TerminalOutputProcessor>) {
        self.parser_state.set_output_processor(processor)
    }

    fn set_manual_recording(
        &mut self,
        feed: Option<oxideterm_terminal_recording::RecordingFeed>,
    ) -> Result<()> {
        self.parser_state.set_manual_recording(feed)
    }

    fn set_output_capture(&mut self, capture: crate::OutputCapture) {
        self.parser_state.set_output_capture(capture)
    }

    fn set_trigger_rules(
        &mut self,
        rules: Option<Arc<oxideterm_terminal_triggers::CompiledTriggerSet>>,
    ) {
        self.parser_state.set_trigger_rules(rules)
    }

    fn mode(&self) -> TermMode {
        self.parser_state.mode()
    }

    fn select_tmux_pane_at(&mut self, col: usize, row: usize) -> Result<bool> {
        self.parser_state.select_tmux_pane_at(col, row)
    }

    fn tmux_local_point(&self, col: usize, row: usize) -> (usize, usize) {
        self.parser_state.tmux_local_point(col, row)
    }

    fn tmux_state(&self) -> Option<std::sync::Arc<crate::TmuxUiState>> {
        self.parser_state.tmux_state()
    }

    fn tmux_action(
        &mut self,
        action: crate::TmuxAction,
        audit: oxideterm_audit::AuditOperation,
    ) -> Result<bool> {
        self.parser_state.tmux_action(action, audit)
    }

    fn tmux_separator_at(&self, col: usize, row: usize) -> Option<crate::TmuxSeparator> {
        self.parser_state.tmux_separator_at(col, row)
    }

    fn resize_tmux_separator(
        &mut self,
        separator: crate::TmuxSeparator,
        delta: i32,
    ) -> Result<bool> {
        self.parser_state.resize_tmux_separator(separator, delta)
    }

    fn set_focused(&mut self, focused: bool) -> Result<()> {
        self.parser_state.set_focused(focused)
    }

    fn resize_with_cell_size(&mut self, resize: TerminalResize) -> Result<()> {
        self.parser_state.resize_with_cell_size(resize)
    }

    stream_grid_methods!();

    fn shutdown(&mut self) {
        if !self.lifecycle.is_running() {
            return;
        }
        if let Some(cancel) = self.startup_cancellation.take() {
            cancel.cancel();
        }
        if let Some(shutdown) = self.shutdown.take() {
            let _ = shutdown.send(());
        }
        self.parser_state.interrupt_recording();
        self.parser_state.retire_transport();
        self.post_connect_command.take();
        self.default_project_directory.take();
        self.observe_exit(oxideterm_audit::AuditOutcome::Cancelled);
        self.lifecycle = TerminalLifecycle::Closed;
    }
}

async fn run_et_terminal_worker(
    config: EtTerminalConfig,
    resize: TerminalResize,
    lease: Result<oxideterm_et::EtSessionLease, oxideterm_et::EtSessionStartError>,
    mut commands: tokio::sync::mpsc::Receiver<SshTransportCommand>,
    events: crate::backpressure::ByteBoundedSender<EtSessionEvent>,
    mut shutdown: tokio::sync::oneshot::Receiver<()>,
    activity: crate::activity::TerminalActivitySender,
) {
    let EtTerminalConfig {
        executable,
        bootstrap,
        bootstrap_context,
        disconnect_timeout_secs,
        tunnels,
        reverse_tunnels,
        env,
        task_runtime,
        ..
    } = config;
    // The workspace owns the runtime; the worker must not keep that runtime alive itself.
    drop(task_runtime);
    let lease = match lease {
        Ok(lease) => lease,
        Err(error) => {
            let _ = events.send_control(EtSessionEvent::Failed(error.to_string()));
            return;
        }
    };
    let result = tokio::select! {
        biased;
        _ = &mut shutdown => return,
        _ = lease.cancelled() => return,
        result = oxideterm_et::bootstrap_et(bootstrap, bootstrap_context) => result,
    };
    let bootstrap = match result {
        Ok(bootstrap) => bootstrap,
        Err(error) => {
            tracing::warn!(%error, "ET bootstrap failed");
            let _ = events.send_control(EtSessionEvent::Failed(error.to_string()));
            return;
        }
    };
    let (mut client, owner) = match oxideterm_et::start_et_session(oxideterm_et::EtSessionConfig {
        executable,
        lease,
        remote_host: bootstrap.remote_host,
        remote_port: bootstrap.remote_port,
        ip_family: bootstrap.ip_family,
        columns: u16::try_from(resize.cols).unwrap_or(u16::MAX),
        rows: u16::try_from(resize.rows).unwrap_or(u16::MAX),
        credentials: bootstrap.credentials,
        jumphost: bootstrap.jumphost,
        disconnect_timeout_secs,
        local_tunnels: tunnels,
        reverse_tunnels,
        env,
    })
    .await
    {
        Ok(pair) => pair,
        Err(error) => {
            tracing::warn!(%error, "ET helper startup failed");
            let _ = events.send_control(EtSessionEvent::Failed(error.to_string()));
            return;
        }
    };
    let detach = tokio::select! {
        biased;
        _ = &mut shutdown => true,
        detach = async {
            let mut pending_output: Option<std::pin::Pin<Box<_>>> = None;
            let mut accepting_commands = true;
            loop {
                tokio::select! {
                    command = commands.recv(), if accepting_commands => {
                        activity.notify();
                        let result = match command {
                            Some(SshTransportCommand::Data(bytes)) => client.send_input(bytes).await,
                            Some(SshTransportCommand::TrackedData { mut bytes, guard, completed, .. }) => {
                                if let Some((cancel, mut check)) = guard
                                    && (cancel.is_cancelled() || !check(&mut || true)) {
                                    completed(oxideterm_ssh::SshTrackedWriteOutcome::Rejected);
                                    continue;
                                }
                                let result = client.send_input(std::mem::take(&mut *bytes)).await;
                                completed(if result.is_ok() { oxideterm_ssh::SshTrackedWriteOutcome::Completed } else { oxideterm_ssh::SshTrackedWriteOutcome::Rejected });
                                result
                            }
                            Some(SshTransportCommand::Resize { cols, rows }) => client.resize(cols, rows).await,
                            Some(SshTransportCommand::Close) | None => return true,
                        };
                        if result.is_err() {
                            // The reader may still have an authoritative exit status and close event.
                            accepting_commands = false;
                            commands.close();
                        }
                    }
                    sent = async {
                        match &mut pending_output {
                            Some(send) => send.await,
                            None => std::future::pending::<std::result::Result<(), EtSessionEvent>>().await,
                        }
                    } => {
                        pending_output = None;
                        if sent.is_err() { return true; }
                    }
                    event = client.next_event(), if pending_output.is_none() => {
                        match event {
                            Some(EtSessionEvent::Output(bytes)) => {
                                let count = bytes.len();
                                pending_output = Some(Box::pin(
                                    events.send_async(EtSessionEvent::Output(bytes), count)
                                ));
                            }
                            Some(event) => {
                                let terminal = matches!(event, EtSessionEvent::Closed(_) | EtSessionEvent::Failed(_));
                                if events.send_control(event).is_err() { return true; }
                                if terminal { return false; }
                            }
                            None => return false,
                        }
                    }
                }
            }
        } => detach,
    };
    commands.close();
    while let Ok(command) = commands.try_recv() {
        if let SshTransportCommand::Data(mut bytes) = command {
            zeroize::Zeroize::zeroize(&mut bytes);
        }
    }
    if detach {
        // Keep draining the pipe while the helper detaches so display backpressure cannot block shutdown.
        let drain = async { while client.next_event().await.is_some() {} };
        let _ = tokio::join!(owner.shutdown(false), drain);
    } else {
        owner.shutdown(false).await;
    }
}

#[cfg(test)]
mod et_terminal_tests {
    use super::*;
    use oxideterm_et::EtSessionEvent::*;
    use zeroize::Zeroizing;

    #[tokio::test]
    async fn et_stream_preserves_output_sends_startup_input_once_and_reports_remote_exit() {
        let (mut session, mut commands, events, _shutdown, _activity) = EtTerminalSession::stream(
            "ET".into(),
            None,
            TerminalResize::new(80, 24, 0, 0),
            GraphicsOptions::default(),
            100,
            Some("cd /srv\r\npwd".into()),
            Some("/project".into()),
        );
        let output = |bytes: &[u8]| Output(Zeroizing::new(bytes.to_vec()));
        assert!(
            events
                .send_control(ConnectionStateChanged(EtConnectionStatus::Connecting))
                .is_ok()
        );
        session.read_pending();
        assert!(matches!(commands.try_recv(), Err(TryRecvError::Empty)));

        assert!(
            events
                .send_control(ConnectionStateChanged(EtConnectionStatus::Connected))
                .is_ok()
        );
        assert!(events.send_async(output(b"first "), 6).await.is_ok());
        assert!(events.send_control(RoundTripEstimate(48)).is_ok());
        assert!(
            events
                .send_control(TunnelStateChanged {
                    tunnel_id: 1,
                    active_connections: 2,
                    state: EtTunnelState::Active,
                    error: None,
                })
                .is_ok()
        );
        session.read_pending();
        let SshTransportCommand::Data(input) = commands.try_recv().unwrap() else {
            panic!("expected normalized shell input");
        };
        assert_eq!(input, b"cd '/project'\rcd /srv\rpwd\r");
        let status = session.et_status().unwrap();
        assert_eq!(status.round_trip_ms, Some(48));
        assert_eq!(status.tunnels[&1].active_connections, 2);

        assert!(
            events
                .send_control(ConnectionStateChanged(EtConnectionStatus::Reconnecting))
                .is_ok()
        );
        assert!(
            events
                .send_control(ConnectionStateChanged(EtConnectionStatus::Connected))
                .is_ok()
        );
        let last = b"\x1b[?2026hsecond";
        assert!(events.send_async(output(last), last.len()).await.is_ok());
        assert!(events.send_control(ExitStatus(17)).is_ok());
        assert!(
            events
                .send_control(Closed(EtShutdownOutcome::PeerRequested))
                .is_ok()
        );
        session.read_pending();
        assert!(session.buffer_text().contains("first second"));
        assert!(!matches!(
            commands.try_recv(),
            Ok(SshTransportCommand::Data(_))
        ));
        assert_eq!(session.lifecycle(), TerminalLifecycle::Exited(Some(17)));
        assert!(
            session
                .take_events()
                .iter()
                .any(|event| matches!(event, TerminalEvent::ChildExited(Some(17))))
        );
        let status = session.et_status().unwrap();
        assert_eq!(status.tunnels[&1].state, EtTunnelState::Closed);
        assert_eq!(status.tunnels[&1].active_connections, 0);
    }
}
