use super::*;
use zeroize::Zeroizing;

// This state sequences in-band protocols and display parsing. It holds only
// the terminal channel writer; the session retains the SSH consumer lease.
pub(super) struct SshParser {
    default_title: String,
    activity: crate::activity::TerminalActivitySender,
    pub(super) pending_writes: VecDeque<PendingWrite>,
    endpoint: String,
    // The session updates this on EOF/close; parsing cannot revive a retired transport.
    pub(super) transport_running: bool,
    pub(super) command_tx: Option<oxideterm_ssh::SshCommandSender>,
    pub(super) term: Arc<FairMutex<Term<LocalEventListener>>>,
    pub(super) event_rx: LocalEventReceiver,
    pub(super) pending_events: Vec<TerminalEvent>,
    pub(super) resize: TerminalResize,
    pub(super) title: Option<String>,
    pub(super) engine: TerminalEngine,
    pub(super) graphics: TerminalGraphicsState,
    pub(super) palette: TerminalPalette,
    magic_scan: MagicScanWindow,
    encoding: TerminalEncoding,
    utf8_guard: crate::backpressure::Utf8ResidualGuard,
    output_decoder: TerminalOutputDecoder,
    output_processor: Option<TerminalOutputProcessor>,
    shell_channel: Option<crate::shell_channel::ShellChannelSink>,
    manual: crate::output::ManualCapture,
    output_capture: crate::OutputCapture,
    recording_sink: Option<oxideterm_audit::RecordingSink>,
    recording_pending: Option<Arc<std::sync::Mutex<crate::recording_output::RecordingOutput>>>,
    pub(super) trigger_stream: Option<oxideterm_terminal_triggers::TerminalTriggerStream>,
    pub(super) deferred_scans: Option<crate::output::PendingScans>,
    pub(super) login: Option<Box<crate::login::Run>>,
    privilege_prompt: TerminalPrivilegePromptStream,
    pub(super) input_encoder: TerminalInputEncoder,
    encoding_detector: EncodingMismatchDetector,
    trzsz_consumer: Option<TrzszConsumer>,
    pub(super) modem_consumer: ModemConsumer,
    shell_integration: TerminalShellIntegration,
    pub(super) tmux_display: Arc<crate::tmux::TmuxDisplay>,
    tmux_controller: Option<crate::tmux::TmuxController>,
    tmux_cancel: tokio_util::sync::CancellationToken,
    tmux_command_queue: VecDeque<(Vec<u8>, Option<crate::tmux::ReplyTag>)>,
}

pub(super) struct PendingWrite(SshTransportCommand);

impl PendingWrite {
    fn take(&mut self) -> SshTransportCommand {
        std::mem::replace(&mut self.0, SshTransportCommand::Close)
    }
}

impl Drop for PendingWrite {
    fn drop(&mut self) {
        if let SshTransportCommand::Data(bytes) = &mut self.0 {
            zeroize::Zeroize::zeroize(bytes);
        }
    }
}

impl SshParser {
    pub(super) fn new(
        config: &SshSessionConfig,
        resize: TerminalResize,
        graphics_options: GraphicsOptions,
        encoding: TerminalEncoding,
        scrollback_lines: usize,
    ) -> (Self, crate::activity::TerminalActivitySender) {
        Self::new_stream(
            format!("{}@{}", config.username(), config.host()),
            format!("{}@{}:{}", config.username(), config.host(), config.port()),
            resize,
            graphics_options,
            encoding,
            scrollback_lines,
            config.trzsz_policy(),
        )
    }

    pub(super) fn new_stream(
        default_title: String,
        endpoint: String,
        resize: TerminalResize,
        graphics_options: GraphicsOptions,
        encoding: TerminalEncoding,
        scrollback_lines: usize,
        trzsz_policy: Option<TrzszTransferPolicy>,
    ) -> (Self, crate::activity::TerminalActivitySender) {
        let size = TerminalSize {
            cols: resize.cols,
            rows: resize.rows,
            cell_width: resize.cell_width,
            cell_height: resize.cell_height,
        };
        let (listener, event_rx) = local_event_channel();
        let activity = listener.activity_sender();
        let tmux_display = Arc::new(crate::tmux::TmuxDisplay::default());

        let term_config = interactive_terminal_config(scrollback_lines);
        let term = Arc::new(FairMutex::new(Term::new(
            term_config,
            &size,
            listener.clone(),
        )));

        let wake_activity = activity.clone();
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(move || wake_activity.notify());
        let trzsz_consumer = trzsz_policy.map(|policy| {
            let mut consumer = TrzszConsumer::new(policy);
            consumer.set_wake_callback(wake.clone());
            consumer
        });
        let tmux_graphics_options = graphics_options.clone();
        (
            Self {
                activity: activity.clone(),
                pending_writes: VecDeque::new(),
                default_title,
                endpoint,
                command_tx: None,
                transport_running: true,
                term,
                event_rx,
                pending_events: Vec::new(),
                resize,
                title: None,
                engine: TerminalEngine::new(graphics_options),
                graphics: crate::desktop_graphics_state(),
                palette: TerminalPalette::default(),
                magic_scan: MagicScanWindow::default(),
                encoding,
                utf8_guard: Default::default(),
                output_decoder: TerminalOutputDecoder::new(encoding),
                output_processor: None,
                shell_channel: None,
                manual: Default::default(),
                output_capture: crate::OutputCapture::default(),
                recording_sink: None,
                recording_pending: None,
                trigger_stream: None,
                deferred_scans: None,
                login: None,
                privilege_prompt: TerminalPrivilegePromptStream::default(),
                input_encoder: TerminalInputEncoder::new(encoding),
                encoding_detector: EncodingMismatchDetector::new(encoding),
                trzsz_consumer,
                modem_consumer: ModemConsumer::with_wake(wake),
                shell_integration: TerminalShellIntegration::default(),
                tmux_display: tmux_display.clone(),
                tmux_controller: Some(crate::tmux::TmuxController::new(
                    tmux_display,
                    listener,
                    size,
                    encoding,
                    scrollback_lines,
                    tmux_graphics_options,
                )),
                tmux_cancel: Default::default(),
                tmux_command_queue: VecDeque::new(),
            },
            activity,
        )
    }

    pub(super) fn retire_transport(&mut self) {
        self.finish_transport();
        self.command_tx = None;
        std::mem::take(&mut self.tmux_cancel).cancel();
        self.pending_writes.clear();
        for (mut command, _) in self.tmux_command_queue.drain(..) {
            zeroize::Zeroize::zeroize(&mut command);
        }
        if let Some(consumer) = &mut self.trzsz_consumer {
            consumer.close();
        }
    }

    pub(super) fn restart_transport(&mut self, policy: Option<TrzszTransferPolicy>) {
        self.interrupt_trzsz_transfer();
        self.modem_consumer.reset();
        self.retire_transport();
        self.engine.restart();
        self.trzsz_consumer = None;
        self.set_trzsz_policy(policy);
        self.utf8_guard = Default::default();
        self.output_decoder = TerminalOutputDecoder::new(self.encoding);
        self.input_encoder = TerminalInputEncoder::new(self.encoding);
        self.magic_scan = MagicScanWindow::default();
        self.encoding_detector = EncodingMismatchDetector::new(self.encoding);
        if let Some(controller) = &mut self.tmux_controller {
            controller.restart_transport();
        }
        if let Some(triggers) = &mut self.trigger_stream {
            triggers.reset_stream();
        }
        self.privilege_prompt = TerminalPrivilegePromptStream::default();
        let mut term = self.term.lock();
        term.reset_session_preserving_history();
        self.shell_integration = TerminalShellIntegration::after_transport_restart(&term);
        self.transport_running = true;
    }

    pub(super) fn set_recording_context(
        &mut self,
        context: Option<&oxideterm_audit::AuditContext>,
    ) {
        if let Some(sink) = self.recording_sink.take() {
            sink.interrupt();
        }
        self.recording_sink = context.map(oxideterm_audit::AuditContext::recording_sink);
        self.recording_pending = self.recording_sink.as_ref().map(|sink| {
            let activity = self.activity.clone();
            sink.set_wake_callback(Arc::new(move || activity.notify()));
            let mut pending = crate::recording_output::RecordingOutput::new(sink.clone());
            pending.resize(self.resize.cols as u16, self.resize.rows as u16);
            Arc::new(std::sync::Mutex::new(pending))
        });
    }

    pub(super) fn flush_recording(&self) -> bool {
        self.recording_pending
            .as_ref()
            .is_none_or(|pending| pending.lock().expect("SSH recording output").flush())
    }

    pub(super) fn close_recording(&self) {
        if let Some(sink) = &self.recording_sink {
            sink.close();
        }
    }

    pub(super) fn interrupt_recording(&self) {
        if let Some(sink) = &self.recording_sink {
            sink.interrupt();
        }
    }

    pub(super) fn send_command(&mut self, command: SshTransportCommand) -> Result<()> {
        if self.shell_channel_active() && matches!(command, SshTransportCommand::Data(_)) {
            return Ok(());
        }
        if self.command_tx.is_none() {
            bail!("SSH PTY backend for {} is still connecting", self.endpoint);
        }
        self.pending_writes.push_back(PendingWrite(command));
        self.flush_pending_writes()
    }

    fn send_tmux_command(
        &mut self,
        command: Vec<u8>,
        reply: Option<crate::tmux::ReplyTag>,
    ) -> Result<()> {
        if self.command_tx.is_none() {
            bail!("SSH PTY backend for {} is still connecting", self.endpoint);
        }
        let display = self.tmux_display.clone();
        let epoch = display.epoch();
        let destination = display.clone();
        let command = if let Some(reply) = reply {
            let nested = reply.destinations();
            SshTransportCommand::TrackedData {
                bytes: zeroize::Zeroizing::new(command),
                require_idle_output: false,
                guard: Some((
                    self.tmux_cancel.clone(),
                    Box::new(move |send| {
                        if destination.epoch() != epoch
                            || nested
                                .iter()
                                .any(|(child, id)| child.upgrade().is_none_or(|d| d.epoch() != *id))
                        {
                            return false;
                        }
                        send();
                        true
                    }),
                )),
                completed: Box::new(move |written| {
                    if display.epoch() == epoch
                        && written == oxideterm_ssh::SshTrackedWriteOutcome::Completed
                    {
                        match reply {
                            crate::tmux::ReplyTag::PendingExternal => {
                                display.register_external_write()
                            }
                            reply => display.register_written_reply(reply),
                        }
                    }
                }),
            }
        } else {
            SshTransportCommand::Data(command)
        };
        self.pending_writes.push_back(PendingWrite(command));
        self.flush_pending_writes()
    }

    pub(super) fn flush_pending_writes(&mut self) -> Result<()> {
        let Some(sender) = &self.command_tx else {
            return Ok(());
        };
        while let Some(mut pending) = self.pending_writes.pop_front() {
            match sender.try_send(pending.take()) {
                Ok(()) => {}
                Err(tokio::sync::mpsc::error::TrySendError::Full(command)) => {
                    pending.0 = command;
                    self.pending_writes.push_front(pending);
                    break;
                }
                Err(tokio::sync::mpsc::error::TrySendError::Closed(command)) => {
                    pending.0 = command;
                    drop(pending);
                    self.pending_writes.clear();
                    bail!("SSH terminal channel closed");
                }
            }
        }
        Ok(())
    }

    pub(super) fn shell_channel_active(&self) -> bool {
        self.shell_channel
            .as_ref()
            .is_some_and(|sink| sink.is_active())
    }

    pub(super) fn finish_transport(&mut self) {
        self.engine.end_stream();
        self.term.lock().finish_peer();
        self.transport_running = false;
        self.shell_channel.take();
        self.tmux_display.reset();
    }

    pub(super) fn flush_stream_tail(&mut self) {
        self.flush_text_tail();
        self.flush_synchronized(true);
    }

    pub(super) fn acquire_shell_channel(&mut self) -> Result<crate::ShellChannel> {
        if self
            .shell_channel
            .as_ref()
            .is_some_and(|sink| sink.is_active())
            || self.tmux_display.is_active()
            || self.term.lock().mode().contains(TermMode::ALT_SCREEN)
            || self.modem_consumer.active_transfer().is_some()
            || !self.pending_writes.is_empty()
        {
            bail!("Terminal is busy or already owned by an IDE");
        }
        let writer = self
            .command_tx
            .clone()
            .context("SSH terminal is not connected")?;
        let (channel, sink) = crate::shell_channel::channel(writer);
        // The parser diverts bytes before recording, transforms and in-band protocols.
        self.shell_channel = Some(sink);
        Ok(channel)
    }

    pub(super) fn feed_transport_output(&mut self, bytes: &[u8]) {
        let released;
        let bytes = if let Some(sink) = self.shell_channel.as_mut() {
            let was_active = sink.is_active();
            released = sink.feed(bytes);
            if !sink.is_active() {
                if was_active {
                    // Hidden bootstrap output never advanced the frozen prompt's cursor.
                    // Redraw locally so private control bytes do not enter output events or recording.
                    TerminalEngine::apply_local_ansi(&mut *self.term.lock(), b"\r\x1b[2K");
                }
                self.shell_channel.take();
            }
            released.as_slice()
        } else {
            bytes
        };
        if bytes.is_empty() {
            return;
        }
        if self.modem_consumer.active_transfer_input().is_some() {
            self.feed_transport_output_to_terminal(bytes);
            return;
        }
        if self.trzsz_consumer.is_some() {
            self.feed_trzsz_transport_output(bytes);
            return;
        }
        self.feed_transport_output_to_terminal(bytes);
    }

    fn process_terminal_output<'a>(&self, bytes: &'a [u8]) -> std::borrow::Cow<'a, [u8]> {
        apply_terminal_output_processor(&self.output_processor, bytes)
    }

    fn feed_transport_output_to_terminal(&mut self, bytes: &[u8]) {
        let (events, csi_only, checked) = self.modem_consumer.filter_with_scan(bytes);
        if let Some(events) = events {
            self.handle_modem_consumer_events(events);
        } else if csi_only
            && self
                .tmux_controller
                .as_ref()
                .is_some_and(|tmux| tmux.at_terminal_boundary())
        {
            // A residual UTF-8 scalar cannot introduce ESC P. Never carry the
            // hint past plugin transforms or into the graphics parser.
            if self.encoding.is_utf8() {
                for chunk in self.utf8_guard.push(bytes).chunks() {
                    self.feed_normal_transport_output_to_terminal(chunk, checked);
                }
            } else {
                self.feed_normal_transport_output_to_terminal(bytes, checked);
            }
        } else {
            self.feed_plain_transport_output_to_terminal(bytes);
        }
    }

    pub(super) fn feed_plain_transport_output_to_terminal(&mut self, bytes: &[u8]) {
        if self.encoding.is_utf8() {
            for bytes in self.utf8_guard.push(bytes).chunks() {
                self.advance_plain_transport_output(bytes);
            }
        } else {
            self.advance_plain_transport_output(bytes);
        }
    }

    fn flush_text_tail(&mut self) -> bool {
        if let Some(bytes) = self.utf8_guard.flush() {
            self.advance_plain_transport_output(&bytes);
            true
        } else {
            false
        }
    }

    fn advance_plain_transport_output(&mut self, bytes: &[u8]) {
        let mut controller = self
            .tmux_controller
            .take()
            .expect("SSH tmux controller must remain owned by its terminal session");
        let manual = self.manual.clone();
        let record_output = manual.enabled()
            || self
                .recording_sink
                .as_ref()
                .is_some_and(oxideterm_audit::RecordingSink::is_enabled);
        let recording_pending = self.recording_pending.clone();
        controller.set_recording(record_output);
        let capture = self.output_capture;
        let epoch = controller.epoch();
        // The callbacks run serially. A focus change must precede any outer
        // shell reports following the tmux terminator in the same SSH read.
        let parser = std::cell::RefCell::new(&mut *self);
        let result = controller.advance(
            bytes,
            |terminal_bytes| {
                parser
                    .borrow_mut()
                    .feed_normal_transport_output_to_terminal(terminal_bytes, None);
            },
            capture,
            |event| {
                if let TerminalEvent::TmuxFrame(bytes) = &event {
                    if let Some(pending) = &recording_pending {
                        pending.lock().expect("SSH recording output").output(bytes);
                    }
                    manual.output(bytes);
                    return;
                }
                parser.borrow_mut().pending_events.push(event);
            },
        );
        if epoch != controller.epoch() {
            std::mem::take(&mut self.tmux_cancel).cancel();
            for (mut command, _) in self.tmux_command_queue.drain(..) {
                zeroize::Zeroize::zeroize(&mut command);
            }
        }
        self.tmux_controller = Some(controller);
        match result {
            Ok(outcome) => {
                if outcome.entered {
                    self.graphics.clear();
                }
                self.queue_internal_tmux_commands(outcome.commands, outcome.replies);
                if outcome.changed {
                    self.pending_events.push(TerminalEvent::Wakeup);
                }
            }
            Err(error) => {
                tracing::warn!(%error, "tmux control stream was rejected");
                self.queue_tmux_commands(vec![b"\n".to_vec()]);
            }
        }
    }

    fn feed_normal_transport_output_to_terminal(
        &mut self,
        bytes: &[u8],
        checked: Option<crate::output::ScannedText<'_>>,
    ) {
        // In-band protocols own raw transport bytes. Plugin output transforms
        // are applied only after modem/trzsz consumers release display data.
        let processed_output = self.process_terminal_output(bytes);
        let bytes = processed_output.as_ref();
        for kind in self.magic_scan.subscribed(self.output_capture.magic, bytes) {
            self.pending_events.push(TerminalEvent::MagicDetected(kind));
        }
        self.advance_display(Input::Bytes(bytes), checked);
    }

    pub(super) fn sync_deadline(&self) -> Option<Instant> {
        self.engine
            .sync_deadline()
            .into_iter()
            .chain(
                self.tmux_controller
                    .as_ref()
                    .and_then(crate::tmux::TmuxController::sync_deadline),
            )
            .min()
    }

    pub(super) fn flush_synchronized(&mut self, eof: bool) -> bool {
        let mut changed = false;
        if eof && let Some(mut controller) = self.tmux_controller.take() {
            changed = controller.finish_terminal(|bytes| {
                self.feed_normal_transport_output_to_terminal(bytes, None)
            });
            self.tmux_controller = Some(controller);
        }
        if self.engine.sync_due(eof) {
            changed = true;
            self.advance_display(Input::flush(eof), None);
        }
        if let Some(controller) = &mut self.tmux_controller
            && controller
                .sync_deadline()
                .is_some_and(|at| eof || at <= Instant::now())
        {
            let record = self.manual.enabled()
                || self
                    .recording_sink
                    .as_ref()
                    .is_some_and(oxideterm_audit::RecordingSink::is_enabled);
            controller.set_recording(record);
            let outcome = controller.flush_synchronized(eof, self.output_capture, |event| {
                if let TerminalEvent::TmuxFrame(bytes) = &event {
                    if let Some(pending) = &self.recording_pending {
                        pending.lock().expect("SSH recording output").output(bytes);
                    }
                    self.manual.output(bytes);
                    return;
                }
                self.pending_events.push(event);
            });
            changed |= outcome.changed;
            self.queue_internal_tmux_commands(outcome.commands, outcome.replies);
        }
        changed
    }

    fn advance_display(
        &mut self,
        input: Input<'_>,
        checked: Option<crate::output::ScannedText<'_>>,
    ) {
        let protocol_responses = SessionDisplay {
            shell: &mut self.shell_integration,
            graphics: &mut self.graphics,
            events: &mut self.pending_events,
            triggers: if self.login.is_some() {
                None
            } else {
                self.trigger_stream.as_mut()
            },
            decoder: Some((&mut self.encoding_detector, &mut self.output_decoder)),
            line_endings: None,
            prompts: Some(&mut self.privilege_prompt),
            recording: self.recording_sink.as_ref(),
            manual: &self.manual,
            capture: self.output_capture,
        }
        .dispatch_with_login(
            &mut self.engine,
            &self.term,
            self.resize,
            input,
            checked,
            self.login.as_deref_mut(),
            self.deferred_scans.as_mut(),
            |output| {
                if let Some(pending) = &self.recording_pending {
                    pending.lock().expect("SSH recording output").output(output);
                }
            },
        );
        for response in protocol_responses {
            let _ = self.write_protocol_bytes(&response);
        }
    }

    fn feed_trzsz_transport_output(&mut self, bytes: &[u8]) {
        let Some(consumer) = self.trzsz_consumer.as_mut() else {
            return;
        };
        let events = consumer.filter_output(bytes);
        let handshakes = consumer.drain_detected_handshakes();
        if let Some(events) = events {
            self.handle_trzsz_consumer_events(events);
        } else {
            self.feed_transport_output_to_terminal(bytes);
        }
        self.handle_trzsz_consumer_events(handshakes);
    }

    fn handle_trzsz_consumer_events(&mut self, events: Vec<TrzszConsumerEvent>) {
        for event in events {
            match event {
                TrzszConsumerEvent::WriteTerminal(bytes) => {
                    self.feed_transport_output_to_terminal(&bytes);
                }
                TrzszConsumerEvent::SendServer(bytes) => {
                    let _ = self.send_command(SshTransportCommand::Data(bytes));
                }
                TrzszConsumerEvent::TransferStarted(handshake) => {
                    // Tauri creates the transfer owner at magic-key detection time
                    // before showing file dialogs. Keep the same lock boundary:
                    // all later PTY output is routed into the pending transfer
                    // buffer until GPUI confirms/cancels the prompt.
                    self.pending_events
                        .push(TerminalEvent::TrzszTransferPrompt {
                            direction: handshake.direction,
                            selection: handshake.selection,
                            remote_is_windows: handshake.remote_is_windows,
                        });
                }
                TrzszConsumerEvent::TransferDataQueued => {}
                TrzszConsumerEvent::TransferCancelRequested => {}
                TrzszConsumerEvent::UploadTimedOut { .. } => {}
            }
        }
    }

    fn route_trzsz_text_input(&mut self, text: &str) -> bool {
        let Some(consumer) = self.trzsz_consumer.as_mut() else {
            return false;
        };
        // An idle transfer filter forwards UTF-8 verbatim. Let the terminal
        // encoder handle ordinary text; only a live transfer owns cancellation.
        if !consumer.is_transferring() {
            return false;
        }
        let events = consumer.process_terminal_input(text);
        self.handle_trzsz_consumer_events(events);
        true
    }

    pub(super) fn can_parse_bulk_output(&self) -> bool {
        self.pending_writes.is_empty()
            && !self.shell_channel_active()
            && !self.tmux_display.is_active()
            && self.modem_consumer.active_transfer().is_none()
            && !self
                .trzsz_consumer
                .as_ref()
                .is_some_and(TrzszConsumer::is_transferring)
    }

    pub(super) fn transfer_input_full(&self) -> bool {
        self.trzsz_consumer.as_ref().is_some_and(|consumer| {
            consumer.buffered_input_bytes() >= oxideterm_trzsz::MAX_TRANSFER_CHUNK_SIZE * 2
        })
    }

    pub(super) fn flush_trzsz_server_writes(&mut self) -> bool {
        let Some(consumer) = self.trzsz_consumer.as_mut() else {
            return false;
        };
        let mut changed = false;
        for bytes in consumer.take_server_writes() {
            let _ = self.send_command(SshTransportCommand::Data(bytes));
            changed = true;
        }
        changed
    }

    pub(super) fn flush_modem_server_writes(&mut self) -> bool {
        let Some(transfer) = self.modem_consumer.active_transfer_input() else {
            return false;
        };
        let mut changed = false;
        while self.pending_writes.is_empty() {
            if self.command_tx.is_none() {
                if !self.transport_running {
                    transfer.stop();
                    while let Some(discarded) = transfer.take_server_write() {
                        transfer.complete_server_write(discarded.len());
                    }
                }
                break;
            }
            let Some(bytes) = transfer.take_server_write() else {
                break;
            };
            let byte_len = bytes.len();
            // Backpressure already belongs to pending_writes. A closed channel
            // cannot deliver this frame or any remaining frames on this transfer.
            let result = self.send_command(SshTransportCommand::Data(bytes));
            transfer.complete_server_write(byte_len);
            changed = true;
            if result.is_err() {
                transfer.stop();
                while let Some(discarded) = transfer.take_server_write() {
                    transfer.complete_server_write(discarded.len());
                }
                break;
            }
        }
        changed
    }

    fn handle_modem_consumer_events(&mut self, events: Vec<ModemConsumerEvent>) {
        for event in events {
            match event {
                ModemConsumerEvent::WriteTerminal(bytes) => {
                    self.feed_plain_transport_output_to_terminal(&bytes);
                }
                ModemConsumerEvent::SendServer(bytes) => {
                    let _ = self.send_command(SshTransportCommand::Data(bytes));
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

    pub(super) fn flush_buffered_modem_output(&mut self, running: bool) -> bool {
        // The session releases an incomplete prefix on its maintenance tick,
        // or immediately when the transport has ended and no continuation can arrive.
        let events = if running {
            self.modem_consumer.flush_expired_plain_output()
        } else {
            self.modem_consumer.flush_pending_plain_output()
        };
        let mut changed = !events.is_empty();
        self.handle_modem_consumer_events(events);
        if !running {
            changed |= self.flush_text_tail();
        }
        changed |= self.flush_synchronized(!running);
        changed
    }

    pub(super) fn feed_utf8_terminal_output(&mut self, bytes: &[u8]) {
        display::display_notice(
            &mut self.shell_integration,
            &self.term,
            &mut self.pending_events,
            bytes,
            self.output_capture,
            &self.manual,
        );
    }

    pub(super) fn handle_alacritty_event(&mut self, event: AlacEvent) -> bool {
        match event {
            AlacEvent::Title(title) => {
                self.title = Some(title.clone());
                self.pending_events.push(TerminalEvent::TitleChanged(title));
                false
            }
            AlacEvent::ResetTitle => {
                self.title = Some(self.default_title.clone());
                self.pending_events
                    .push(TerminalEvent::TitleChanged(self.default_title.clone()));
                false
            }
            AlacEvent::MimeClipboard(request) => {
                self.pending_events
                    .push(TerminalEvent::MimeClipboard(request));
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
                let blinking = self.display_term().lock().cursor_style().blinking;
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
            AlacEvent::TextAreaSizeRequest(formatter) => {
                let size = crate::window_size(TerminalSize {
                    cols: self.resize.cols,
                    rows: self.resize.rows,
                    cell_width: self.resize.cell_width,
                    cell_height: self.resize.cell_height,
                });
                let _ = self.write_protocol_bytes(formatter(size).as_bytes());
                false
            }
            AlacEvent::ChildExit(_) | AlacEvent::Exit => false,
        }
    }

    pub(super) fn queue_tmux_commands(&mut self, commands: impl IntoIterator<Item = Vec<u8>>) {
        self.tmux_command_queue
            .extend(commands.into_iter().map(|command| {
                let reply = self
                    .tmux_display
                    .take_external_reply()
                    .map(crate::tmux::ReplyTag::External)
                    .unwrap_or(crate::tmux::ReplyTag::PendingExternal);
                (command, Some(reply))
            }));
        self.flush_tmux_commands();
    }

    fn queue_internal_tmux_commands(
        &mut self,
        commands: Vec<Vec<u8>>,
        replies: Vec<crate::tmux::ReplyTag>,
    ) {
        self.tmux_command_queue.extend(
            commands
                .into_iter()
                .zip(replies)
                .map(|(command, reply)| (command, Some(reply))),
        );
        self.flush_tmux_commands();
    }

    pub(super) fn flush_tmux_commands(&mut self) -> bool {
        if self.command_tx.is_none() {
            return false;
        }
        let mut changed = false;
        while self.pending_writes.is_empty() {
            let Some((command, reply)) = self.tmux_command_queue.pop_front() else {
                break;
            };
            let _ = self.send_tmux_command(command, reply);
            changed = true;
        }
        changed
    }

    pub(super) fn display_term(&self) -> Arc<FairMutex<Term<LocalEventListener>>> {
        self.tmux_display
            .term()
            .unwrap_or_else(|| self.term.clone())
    }

    fn write_transport_bytes(&mut self, bytes: &[u8]) -> Result<()> {
        if self.transport_running && !bytes.is_empty() {
            self.send_command(SshTransportCommand::Data(bytes.to_vec()))?;
        }
        Ok(())
    }

    pub(super) fn observed_writer_available(&self) -> bool {
        self.transport_running
            && self.pending_writes.is_empty()
            && self.tmux_command_queue.is_empty()
            && !self
                .trzsz_consumer
                .as_ref()
                .is_some_and(TrzszConsumer::is_transferring)
            && self.modem_consumer.active_transfer_input().is_none()
    }

    pub(super) fn device_reply(
        &mut self,
        bytes: zeroize::Zeroizing<Vec<u8>>,
        cancel: tokio_util::sync::CancellationToken,
        done: tokio::sync::oneshot::Sender<bool>,
    ) {
        if cancel.is_cancelled()
            || !self.transport_running
            || self.shell_channel_active()
            || self.tmux_display.is_active()
            || self.modem_consumer.active_transfer_input().is_some()
            || self
                .trzsz_consumer
                .as_ref()
                .is_some_and(TrzszConsumer::is_transferring)
        {
            let _ = done.send(false);
            return;
        }
        // Reuse the ordered transport backlog. Only one MIME packet is outstanding.
        let _ = self.send_command(SshTransportCommand::TrackedData {
            bytes,
            require_idle_output: true,
            // The guard reports permission, not write progress. A pending
            // first poll must remain cancellable and retry when writable.
            guard: Some((
                cancel,
                Box::new(|send| {
                    send();
                    true
                }),
            )),
            completed: Box::new(move |outcome| {
                let _ = done.send(matches!(
                    outcome,
                    oxideterm_ssh::SshTrackedWriteOutcome::Completed
                ));
            }),
        });
    }

    pub(super) fn write_observed_input(
        &mut self,
        bytes: &[u8],
        text: bool,
        cancelled: tokio_util::sync::CancellationToken,
        guard: oxideterm_ssh::SshWriteGuard,
    ) -> Result<tokio::sync::oneshot::Receiver<crate::ObservedInputOutcome>> {
        anyhow::ensure!(self.observed_writer_available(), "The SSH writer is busy");
        let tx = self
            .command_tx
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("SSH terminal is unavailable"))?;
        let permit = tx
            .try_reserve()
            .map_err(|_| anyhow::anyhow!("The SSH writer is busy"))?;
        let mut encoded = if text {
            self.input_encoder.encode_text(std::str::from_utf8(bytes)?)
        } else {
            std::borrow::Cow::Borrowed(bytes)
        };
        let (bytes, replies) =
            if let Some((commands, replies)) = self.tmux_display.pinned_commands(&encoded) {
                if let std::borrow::Cow::Owned(encoded) = &mut encoded {
                    zeroize::Zeroize::zeroize(encoded);
                }
                anyhow::ensure!(!commands.is_empty(), "The tmux pane is unavailable");
                let commands = zeroize::Zeroizing::new(commands);
                let mut end = 0;
                let replies = commands
                    .iter()
                    .zip(replies)
                    .map(|(command, tag)| {
                        end += command.len();
                        (end, tag)
                    })
                    .collect();
                (commands.concat(), replies)
            } else {
                (encoded.into_owned(), Vec::new())
            };
        let display = self.tmux_display.clone();
        let epoch = display.epoch();
        let destination = display.clone();
        let mut guard = guard;
        let (reply, receipt) = tokio::sync::oneshot::channel();
        permit.send(SshTransportCommand::TrackedData {
            bytes: zeroize::Zeroizing::new(bytes),
            require_idle_output: true,
            guard: Some((
                cancelled,
                Box::new(move |send| destination.epoch() == epoch && guard(send)),
            )),
            completed: Box::new(move |written| {
                use oxideterm_ssh::SshTrackedWriteOutcome::*;
                let (end, outcome) = match written {
                    Rejected => (0, crate::ObservedInputOutcome::Rejected),
                    PartiallyDelivered(n) => (n, crate::ObservedInputOutcome::PartiallyDelivered),
                    Completed => (usize::MAX, crate::ObservedInputOutcome::Accepted),
                };
                for (_, tag) in replies
                    .into_iter()
                    .take_while(|(offset, _)| *offset <= end && display.epoch() == epoch)
                {
                    display.register_written_reply(crate::tmux::ReplyTag::External(tag));
                }
                let _ = reply.send(outcome);
            }),
        });
        Ok(receipt)
    }

    // Transfer the queued allocation into the transport on the ordinary path.
    // In-band protocols still own their transformations and cancellation checks.
    pub(super) fn write_queued_bytes(
        &mut self,
        mut bytes: Zeroizing<Vec<u8>>,
        protocol: bool,
    ) -> Result<()> {
        if self.shell_channel_active() {
            return Ok(());
        }
        if self.tmux_display.is_active() {
            return if protocol {
                self.write_protocol_bytes(&bytes)
            } else {
                self.write_input(&bytes)
            };
        }
        if self.transport_running && !bytes.is_empty() {
            self.send_command(SshTransportCommand::Data(std::mem::take(&mut *bytes)))?;
        }
        Ok(())
    }

    pub(super) fn write_queued_text(&mut self, mut text: Zeroizing<String>) -> Result<()> {
        if self.shell_channel_active() {
            return Ok(());
        }
        if !self.tmux_display.is_active() && self.route_trzsz_text_input(&text) {
            return Ok(());
        }
        let bytes = match self.input_encoder.encode_text(&text) {
            std::borrow::Cow::Owned(encoded) => encoded,
            std::borrow::Cow::Borrowed(_) => std::mem::take(&mut *text).into_bytes(),
        };
        self.write_queued_bytes(Zeroizing::new(bytes), false)
    }

    pub(super) fn write_input(&mut self, bytes: &[u8]) -> Result<()> {
        if self
            .shell_channel
            .as_ref()
            .is_some_and(|sink| sink.is_active())
        {
            // Inputs queued before lease publication must not reach the agent.
            return Ok(());
        }
        if let Some(commands) = self.tmux_display.input_commands(bytes) {
            self.queue_tmux_commands(commands);
            return Ok(());
        }
        self.write_transport_bytes(bytes)
    }

    pub(super) fn reply_to_tmux(
        &mut self,
        origin: crate::TmuxReplyTarget,
        bytes: zeroize::Zeroizing<Vec<u8>>,
    ) -> Result<()> {
        if self.shell_channel_active() {
            return Ok(());
        }
        if let Some((commands, tags)) = self.tmux_display.reply_to(&origin, &bytes) {
            let replies = tags
                .into_iter()
                .map(crate::tmux::ReplyTag::External)
                .collect();
            self.queue_internal_tmux_commands(commands, replies);
        }
        Ok(())
    }

    pub(super) fn write_protocol_bytes(&mut self, bytes: &[u8]) -> Result<()> {
        if self
            .shell_channel
            .as_ref()
            .is_some_and(|sink| sink.is_active())
        {
            // Inputs queued before lease publication must not reach the agent.
            return Ok(());
        }
        if let Some(commands) = self.tmux_display.protocol_commands(bytes) {
            self.queue_tmux_commands(commands);
            return Ok(());
        }
        self.write_transport_bytes(bytes)
    }

    pub(super) fn write_text(&mut self, text: &str) -> Result<()> {
        if self
            .shell_channel
            .as_ref()
            .is_some_and(|sink| sink.is_active())
        {
            // Inputs queued before lease publication must not reach the agent.
            return Ok(());
        }
        if !self.tmux_display.is_active() && self.route_trzsz_text_input(text) {
            return Ok(());
        }
        let encoded = self.input_encoder.encode_text(text);
        self.write_input(encoded.as_ref())
    }

    pub(super) fn paste_text(&mut self, text: &str) -> Result<()> {
        if self
            .shell_channel
            .as_ref()
            .is_some_and(|sink| sink.is_active())
        {
            // Inputs queued before lease publication must not reach the agent.
            return Ok(());
        }
        let bytes = self
            .input_encoder
            .encode_paste(text, self.mode().contains(TermMode::BRACKETED_PASTE));
        if let Some(commands) = self.tmux_display.paste_commands(&bytes) {
            self.queue_tmux_commands(commands);
            return Ok(());
        }
        self.write_input(&bytes)
    }

    pub(super) fn set_graphics_limits(&mut self, limits: crate::GraphicsLimits) {
        let mut changed = self
            .engine
            .set_graphics_limits(limits, GraphicsTarget::Direct(&mut self.graphics));
        if let Some(controller) = &mut self.tmux_controller {
            changed |= controller.set_graphics_limits(limits);
        }
        if changed {
            self.pending_events.push(TerminalEvent::Wakeup);
        }
    }

    pub(super) fn set_palette(&mut self, palette: TerminalPalette) {
        if self.palette == palette {
            return;
        }
        self.palette = palette;
        // Unchanged rows still hold colors resolved from the old palette.
        self.term.lock().mark_fully_damaged();
        self.term.lock().notify_palette_changed();
        self.tmux_display.set_palette(palette);
        let commands = self.tmux_display.palette_report_commands();
        if !commands.is_empty() {
            self.queue_tmux_commands(commands);
        }
    }

    pub(super) fn set_legacy_keys(
        &mut self,
        keys: oxideterm_terminal_engine::attributes::LegacyKeys,
    ) {
        self.term.lock().set_legacy_keys(keys);
        self.tmux_display.set_legacy_keys(keys);
    }

    pub(super) fn set_emulation_mode(&mut self, mode: crate::TerminalEmulationMode) {
        self.term.lock().set_emulation_mode(mode);
    }

    pub(super) fn set_unicode_width_policy(&mut self, policy: crate::UnicodeWidthPolicy) {
        self.term.lock().set_unicode_width_policy(policy);
        self.tmux_display.set_unicode_width_policy(policy);
    }

    pub(super) fn set_encoding(&mut self, encoding: TerminalEncoding) {
        if self.encoding == encoding {
            return;
        }
        self.flush_text_tail();
        self.encoding = encoding;
        self.output_decoder.set_encoding(encoding);
        self.privilege_prompt = TerminalPrivilegePromptStream::default();
        self.input_encoder.set_encoding(encoding);
        self.encoding_detector.set_encoding(encoding);
        if let Some(controller) = self.tmux_controller.as_mut() {
            controller.set_encoding(encoding);
        }
    }

    pub(super) fn set_output_processor(&mut self, processor: Option<TerminalOutputProcessor>) {
        self.output_processor = processor;
        self.output_decoder.reset();
        self.privilege_prompt = TerminalPrivilegePromptStream::default();
        self.encoding_detector.set_encoding(self.encoding);
    }

    pub(super) fn set_manual_recording(
        &mut self,
        feed: Option<oxideterm_terminal_recording::RecordingFeed>,
    ) -> Result<()> {
        self.manual.set(feed, self.resize.cols, self.resize.rows);
        if self.manual.enabled()
            && let Some(bytes) = self
                .tmux_controller
                .as_mut()
                .and_then(|c| c.initial_frame())
        {
            self.manual.output(&bytes);
        }
        Ok(())
    }

    pub(super) fn set_output_capture(&mut self, capture: crate::OutputCapture) {
        self.output_capture = capture;
    }

    pub(super) fn set_trigger_rules(
        &mut self,
        rules: Option<Arc<oxideterm_terminal_triggers::CompiledTriggerSet>>,
    ) {
        self.trigger_stream = rules.map(oxideterm_terminal_triggers::TerminalTriggerStream::new);
    }

    pub(super) fn set_trzsz_policy(&mut self, policy: Option<TrzszTransferPolicy>) {
        // Tauri's terminal controller applies in-band transfer settings to an
        // existing terminal controller, not only to future panes. Native keeps
        // the same user-visible contract by replacing the idle consumer when
        // settings change; active transfers are left owned by the current
        // consumer so a settings toggle cannot orphan an in-flight protocol.
        match (&mut self.trzsz_consumer, policy) {
            (Some(consumer), Some(policy)) => consumer.update_transfer_policy(policy),
            (Some(consumer), None) if consumer.is_transferring() => {}
            (_, policy) => {
                let activity = self.activity.clone();
                self.trzsz_consumer = policy.map(|policy| {
                    let mut consumer = TrzszConsumer::new(policy);
                    consumer.set_wake_callback(Arc::new(move || activity.notify()));
                    consumer
                });
            }
        }
    }

    pub(super) fn take_trzsz_transfer(&mut self) -> Option<TrzszTransfer> {
        self.trzsz_consumer
            .as_mut()
            .and_then(TrzszConsumer::take_active_transfer)
    }

    pub(super) fn feed_trzsz_terminal_output(&mut self, bytes: &[u8]) {
        self.feed_transport_output_to_terminal(bytes);
    }

    pub(super) fn interrupt_trzsz_transfer(&mut self) {
        if let Some(consumer) = self.trzsz_consumer.as_mut() {
            consumer.interrupt_transfer();
        }
    }

    pub(super) fn finish_trzsz_transfer(&mut self) {
        if let Some(consumer) = self.trzsz_consumer.as_mut() {
            consumer.finish_transfer();
        }
    }

    pub(super) fn start_modem_transfer(
        &mut self,
        request: TerminalModemTransferRequest,
    ) -> Option<ModemTransfer> {
        self.modem_consumer.start_manual_transfer(request)
    }

    pub(super) fn interrupt_modem_transfer(&mut self) {
        self.modem_consumer.interrupt_transfer();
    }

    pub(super) fn finish_modem_transfer(&mut self) {
        // Interrupt and finish can arrive in the same parser control batch.
        self.flush_modem_server_writes();
        let trailing_output = self.modem_consumer.finish_transfer();
        if !trailing_output.is_empty() {
            self.feed_transport_output(&trailing_output);
        }
    }

    pub(super) fn mode(&self) -> TermMode {
        let term = self.display_term();
        *term.lock().mode()
    }

    pub(super) fn select_tmux_pane_at(&mut self, col: usize, row: usize) -> Result<bool> {
        let Some(command) = self.tmux_display.select_pane_command(col, row) else {
            return Ok(false);
        };
        self.queue_tmux_commands([command]);
        Ok(true)
    }

    pub(super) fn tmux_local_point(&self, col: usize, row: usize) -> (usize, usize) {
        self.tmux_display.local_point(col, row)
    }

    pub(super) fn tmux_state(&self) -> Option<std::sync::Arc<crate::TmuxUiState>> {
        self.tmux_display.ui_state()
    }

    pub(super) fn tmux_action(
        &mut self,
        action: crate::TmuxAction,
        audit: oxideterm_audit::AuditOperation,
    ) -> Result<bool> {
        self.tmux_action_ref(&zeroize::Zeroizing::new(action), audit)
    }

    pub(super) fn tmux_action_ref(
        &mut self,
        action: &crate::TmuxAction,
        audit: oxideterm_audit::AuditOperation,
    ) -> Result<bool> {
        let Some((command, reply)) = self.tmux_display.action_command_with_audit(action, audit)
        else {
            return Ok(false);
        };
        self.tmux_command_queue
            .push_back((command, Some(crate::tmux::ReplyTag::External(reply))));
        self.flush_tmux_commands();
        Ok(true)
    }

    pub(super) fn tmux_separator_at(&self, col: usize, row: usize) -> Option<crate::TmuxSeparator> {
        self.tmux_display.separator_at(col, row)
    }

    pub(super) fn resize_tmux_separator(
        &mut self,
        separator: crate::TmuxSeparator,
        delta: i32,
    ) -> Result<bool> {
        let Some(command) = self.tmux_display.resize_separator_command(separator, delta) else {
            return Ok(false);
        };
        self.queue_tmux_commands([command]);
        Ok(true)
    }

    pub(super) fn set_focused(&mut self, focused: bool) -> Result<()> {
        let should_report = {
            let term = self.display_term();
            let mut term = term.lock();
            term.is_focused = focused;
            term.mode().contains(TermMode::FOCUS_IN_OUT)
        };

        if let Some(report) = focus_report_sequence(should_report, focused) {
            self.write_protocol_bytes(report)?;
        }

        Ok(())
    }

    pub(super) fn clear_buffer(&mut self) -> Option<u64> {
        if let Some(target) = self.tmux_display.clear_target() {
            target.clear_buffer();
            return target.shell_id;
        }
        self.clear_primary_buffer();
        Some(0)
    }

    pub(super) fn clear_primary_buffer(&mut self) {
        let term = self.term.clone();
        let mut term = term.lock();
        clear_terminal_buffer(&mut term);
        self.graphics.clear();
    }

    pub(super) fn scratch_capacity(&self) -> usize {
        self.output_decoder.scratch_capacity()
            + self.shell_integration.capture_capacity()
            + self.engine.sync_buffer_capacity()
    }

    pub(super) fn release_idle_scratch(&mut self) {
        self.output_decoder.release_idle_scratch();
        self.shell_integration.release_idle_capture();
        self.engine.release_idle_sync_buffer();
    }

    /// Best-effort non-blocking estimate of outer grid, graphics, and tmux pane memory.
    pub(super) fn try_memory_bytes_into(
        &self,
        seen_image_buffers: &mut std::collections::HashSet<usize>,
    ) -> Option<usize> {
        let grid_bytes = self.term.try_lock_unfair()?.memory_bytes();
        let tmux_bytes = self
            .tmux_display
            .try_memory_bytes_into(seen_image_buffers)?;
        Some(
            grid_bytes
                .saturating_add(self.scratch_capacity())
                .saturating_add(self.graphics.memory_bytes_into(seen_image_buffers))
                .saturating_add(tmux_bytes),
        )
    }

    pub(super) fn resize_with_cell_size(&mut self, resize: TerminalResize) -> Result<()> {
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
            term.resize_with_area(size, resize.area());
            self.shell_integration
                .reflow_command_marks(&term, |event| self.pending_events.push(event));
            self.engine.sync_graphics(&mut self.graphics)
        };
        for reply in replies {
            self.write_protocol_bytes(&reply)?;
        }
        if grid_changed {
            if let Some(pending) = &self.recording_pending {
                pending
                    .lock()
                    .expect("SSH recording output")
                    .resize(resize.cols as u16, resize.rows as u16);
            }
        }
        if let Some(controller) = self.tmux_controller.as_mut() {
            let outcome = controller.resize(size, Some(resize));
            self.queue_internal_tmux_commands(outcome.commands, outcome.replies);
        }
        let _ = self.send_command(SshTransportCommand::Resize {
            cols: resize.cols as u16,
            rows: resize.rows as u16,
        });
        if let Some(command) = self.tmux_display.resize_command(resize.cols, resize.rows) {
            self.queue_tmux_commands([command]);
        }
        Ok(())
    }
}
