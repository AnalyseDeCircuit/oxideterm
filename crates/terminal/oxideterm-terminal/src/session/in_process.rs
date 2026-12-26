// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

pub enum InProcessInput {
    Bytes(Vec<u8>),
    Resize { cols: u16, rows: u16 },
}

enum InProcessEvent {
    Output(Vec<u8>),
    Title(String),
    Exit(Option<i32>),
}

pub struct InProcessTerminalHandle {
    commands: tokio::sync::mpsc::Receiver<SshTransportCommand>,
    size: tokio::sync::watch::Receiver<(u16, u16)>,
    events: std::sync::Arc<crate::backpressure::ByteBoundedSender<InProcessEvent>>,
    shutdown: tokio_util::sync::CancellationToken,
    exited: bool,
}

/// The foreground command can wait on output capacity while its owner polls input.
#[derive(Clone)]
pub struct InProcessOutput(std::sync::Arc<crate::backpressure::ByteBoundedSender<InProcessEvent>>);

impl InProcessOutput {
    pub async fn send(&self, bytes: Vec<u8>) -> std::io::Result<()> {
        let len = bytes.len();
        self.0.send_async(InProcessEvent::Output(bytes), len).await
            .map_err(|_| std::io::Error::from(std::io::ErrorKind::BrokenPipe))
    }
}

impl InProcessTerminalHandle {
    pub fn output(&self) -> InProcessOutput {
        InProcessOutput(self.events.clone())
    }

    pub fn latest_size(&self) -> (u16, u16) {
        *self.size.borrow()
    }
    pub fn shutdown_token(&self) -> tokio_util::sync::CancellationToken {
        self.shutdown.clone()
    }

    pub async fn recv(&mut self) -> Option<InProcessInput> {
        loop {
            tokio::select! {
                _ = self.shutdown.cancelled() => return None,
                Ok(()) = self.size.changed() => {
                    let (cols,rows) = *self.size.borrow_and_update();
                    return Some(InProcessInput::Resize{cols,rows});
                }
                cmd = self.commands.recv() => match cmd? {
                    SshTransportCommand::Data(bytes) => return Some(InProcessInput::Bytes(bytes)),
                    SshTransportCommand::Close => return None,
                    // The watch channel coalesces resizes independently of queued input.
                    SshTransportCommand::Resize{..} => continue,
                    SshTransportCommand::TrackedData{..} => unreachable!("observed input is unsupported"),
                }
            }
        }
    }

    pub async fn write_output(&self, bytes: &[u8]) -> std::io::Result<()> {
        for chunk in bytes.chunks(16384) {
            tokio::select! {
                _ = self.shutdown.cancelled() => return Err(std::io::ErrorKind::BrokenPipe.into()),
                result = self.events.send_async(InProcessEvent::Output(chunk.to_vec()),chunk.len()) => {
                    result.map_err(|_| std::io::Error::from(std::io::ErrorKind::BrokenPipe))?;
                }
            }
        }
        Ok(())
    }

    pub fn set_title(&self, title: String) {
        let _ = self.events.send_control(InProcessEvent::Title(title));
    }

    pub fn mark_exited(&mut self, status: Option<i32>) {
        if !self.exited {
            self.exited = true;
            let _ = self.events.send_control(InProcessEvent::Exit(status));
            self.shutdown.cancel();
        }
    }
}

impl Drop for InProcessTerminalHandle {
    fn drop(&mut self) {
        self.mark_exited(None);
    }
}

pub struct InProcessTerminalSession {
    kind: TerminalSessionKind,
    parser_state: SshParser,
    lifecycle: TerminalLifecycle,
    size: tokio::sync::watch::Sender<(u16, u16)>,
    shutdown: tokio_util::sync::CancellationToken,
    events: crate::backpressure::ByteBoundedReceiver<InProcessEvent>,
    deferred: Option<crate::backpressure::ByteBoundedItem<InProcessEvent>>,
}

impl TerminalSession {
    pub fn new_in_process(
        kind: TerminalSessionKind,
        title: impl Into<String>,
        cols: usize,
        rows: usize,
        scrollback: usize,
    ) -> (Self, InProcessTerminalHandle) {
        let title = title.into();
        let resize = TerminalResize::new(cols, rows, 0, 0);
        let (mut parser_state, activity) = SshParser::new_stream(
            title.clone(),
            title.clone(),
            resize,
            GraphicsOptions::default(),
            TerminalEncoding::Utf8,
            scrollback,
            None,
        );
        parser_state.title = Some(title);
        let (tx, commands) = tokio::sync::mpsc::channel(32);
        parser_state.command_tx = Some(tx.into());
        let (event_tx, events) = crate::backpressure::byte_bounded_channel_with_activity(
            crate::backpressure::TRANSPORT_OUTPUT_BACKLOG_BYTES,
            activity,
        );
        let (size, size_rx) = tokio::sync::watch::channel((resize.cols as u16, resize.rows as u16));
        let shutdown = tokio_util::sync::CancellationToken::new();
        let backend = InProcessTerminalSession {
            kind,
            parser_state,
            lifecycle: TerminalLifecycle::Running,
            size,
            shutdown: shutdown.clone(),
            events,
            deferred: None,
        };
        (
            Self {
                audit: None,
                input_version: Default::default(),
                backend_generation: 0,
                backend_lifetime: Default::default(),
                backend: Box::new(backend),
                kitty_file_transmission: None,
            },
            InProcessTerminalHandle {
                commands,
                size: size_rx,
                events: std::sync::Arc::new(event_tx),
                shutdown,
                exited: false,
            },
        )
    }
}

impl InProcessTerminalSession {
    fn finish(&mut self, code: Option<i32>) {
        self.parser_state.close_recording();
        self.parser_state.retire_transport();
        self.lifecycle = TerminalLifecycle::Exited(code);
        self.parser_state
            .pending_events
            .push(TerminalEvent::ChildExited(code));
    }
    fn handle_event(&mut self, event: InProcessEvent) {
        match event {
            InProcessEvent::Output(bytes) => self
                .parser_state
                .feed_plain_transport_output_to_terminal(&bytes),
            InProcessEvent::Title(title) => {
                self.parser_state.title = Some(title.clone());
                self.parser_state
                    .pending_events
                    .push(TerminalEvent::TitleChanged(title));
            }
            InProcessEvent::Exit(status) => self.finish(status),
        }
    }
}

impl Drop for InProcessTerminalSession {
    fn drop(&mut self) {
        self.shutdown();
    }
}

impl TerminalSessionBackend for InProcessTerminalSession {
    fn kind(&self) -> TerminalSessionKind {
        self.kind
    }
    fn title(&self) -> Option<String> {
        self.parser_state.title.clone()
    }
    fn lifecycle(&self) -> TerminalLifecycle {
        self.lifecycle.clone()
    }
    fn process_info(&self) -> TerminalProcessInfo {
        TerminalProcessInfo::default()
    }
    fn refresh_process_info(&mut self) {}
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
                    self.finish(None);
                    report.mark_changed();
                    break;
                }
            };
            let count = match event.value() {
                InProcessEvent::Output(bytes) => bytes.len(),
                _ => 0,
            };
            if report.drained_bytes > 0
                && report.drained_bytes.saturating_add(count) > budget.max_bytes
            {
                self.deferred = Some(event);
                report.budget_exhausted = true;
                break;
            }
            if matches!(event.value(), InProcessEvent::Exit(_)) {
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

    fn set_focused(&mut self, focused: bool) -> Result<()> {
        self.parser_state.set_focused(focused)
    }

    fn resize_with_cell_size(&mut self, resize: TerminalResize) -> Result<()> {
        if self.parser_state.resize == resize {
            return Ok(());
        }
        self.parser_state.resize_with_cell_size(resize)?;
        let next = (resize.cols as u16, resize.rows as u16);
        self.size.send_if_modified(|size| {
            if *size == next {
                return false;
            }
            *size = next;
            true
        });
        Ok(())
    }
    stream_grid_methods!();
    fn shutdown(&mut self) {
        self.shutdown.cancel();
        self.events.close();
        if self.lifecycle.is_running() {
            self.parser_state.interrupt_recording();
            self.parser_state.retire_transport();
            self.lifecycle = TerminalLifecycle::Closed;
        }
    }
}
