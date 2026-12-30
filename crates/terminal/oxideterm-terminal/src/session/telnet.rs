const TELNET_DEFAULT_CONNECT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);
const TELNET_DEFAULT_TERMINAL_TYPE: &str = "xterm-256color";
const TELNET_COMMAND_IAC: u8 = 255;
const TELNET_COMMAND_DONT: u8 = 254;
const TELNET_COMMAND_DO: u8 = 253;
const TELNET_COMMAND_WONT: u8 = 252;
const TELNET_COMMAND_WILL: u8 = 251;
const TELNET_COMMAND_SB: u8 = 250;
const TELNET_COMMAND_GA: u8 = 249;
const TELNET_COMMAND_EL: u8 = 248;
const TELNET_COMMAND_EC: u8 = 247;
const TELNET_COMMAND_AYT: u8 = 246;
const TELNET_COMMAND_AO: u8 = 245;
const TELNET_COMMAND_IP: u8 = 244;
const TELNET_COMMAND_BRK: u8 = 243;
const TELNET_COMMAND_NOP: u8 = 241;
const TELNET_COMMAND_SE: u8 = 240;
const TELNET_OPTION_BINARY: u8 = 0;
const TELNET_OPTION_ECHO: u8 = 1;
const TELNET_OPTION_SUPPRESS_GO_AHEAD: u8 = 3;
const TELNET_OPTION_TERMINAL_TYPE: u8 = 24;
const TELNET_OPTION_NAWS: u8 = 31;
const TELNET_TERMINAL_TYPE_IS: u8 = 0;
const TELNET_TERMINAL_TYPE_SEND: u8 = 1;
const TELNET_URI_LOGIN_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);
const TELNET_URI_PROMPT_TAIL_LIMIT: usize = 256;

pub struct TelnetSession {
    resume: Arc<tokio::sync::Notify>,
    shutdown_token: tokio_util::sync::CancellationToken,
    audit: Option<oxideterm_audit::AuditContext>,
    recording_sink: Option<oxideterm_audit::RecordingSink>,
    recording_pending: Option<crate::recording_output::RecordingOutput>,
    connect_audit: Option<oxideterm_audit::AuditOperation>,
    connected: bool,
    parsed_output: Arc<std::sync::atomic::AtomicU64>,
    login_input_count: Option<Arc<std::sync::atomic::AtomicU64>>,
    config: TelnetSessionConfig,
    term: Arc<FairMutex<Term<LocalEventListener>>>,
    event_rx: LocalEventReceiver,
    worker_rx: crate::backpressure::ByteBoundedReceiver<TelnetWorkerEvent>,
    pending_events: Vec<TerminalEvent>,
    resize: TerminalResize,
    lifecycle: TerminalLifecycle,
    worker: Option<tokio::task::JoinHandle<()>>,
    input_budget: Arc<InputBudget>,
    window_size: tokio::sync::watch::Sender<(u16, u16)>,
    command_tx: tokio::sync::mpsc::Sender<TelnetCommand>,
    title: Option<String>,
    engine: TerminalEngine,
    graphics: TerminalGraphicsState,
    palette: TerminalPalette,
    output_queue: VecDeque<crate::backpressure::ByteBoundedItem<TelnetWorkerEvent>>,
    magic_scan: MagicScanWindow,
    encoding: TerminalEncoding,
    output_decoder: TerminalOutputDecoder,
    output_processor: Option<TerminalOutputProcessor>,
    manual: crate::output::ManualCapture,
    output_capture: crate::OutputCapture,
    trigger_stream: Option<oxideterm_terminal_triggers::TerminalTriggerStream>,
    input_encoder: TerminalInputEncoder,
    line_ending_ingress: LineEndingIngress,
    encoding_detector: EncodingMismatchDetector,
    modem_consumer: ModemConsumer,
    shell_integration: TerminalShellIntegration,
}

enum TelnetCommand {
    Data(TransportInput),
    Observed {
        bytes: TransportInput,
        claim: Box<dyn FnOnce(u64, &mut dyn FnMut() -> bool) -> bool + Send>,
        cancelled: tokio_util::sync::CancellationToken,
        reply: tokio::sync::oneshot::Sender<ObservedInputOutcome>,
    },
    Control(TelnetControlCommand),
}

#[derive(Debug)]
enum TelnetWorkerEvent {
    Connected,
    Output(Vec<u8>),
    Failed(String),
    Eof,
    Closed,
}

#[derive(Clone, Debug)]
struct TelnetCodec {
    cols: u16,
    rows: u16,
    term_type: String,
    state: TelnetParse,
    local: [bool; 256],
    remote: [bool; 256],
    sub: Vec<u8>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum TelnetParse {
    #[default]
    Data,
    Iac,
    Option(u8),
    Sub,
    SubIac,
    Discard,
    DiscardIac,
}

impl TelnetCodec {
    #[cfg(test)]
    fn new(cols: u16, rows: u16) -> Self {
        Self::with_terminal_type(cols, rows, None)
    }

    fn with_terminal_type(cols: u16, rows: u16, term_type: Option<&str>) -> Self {
        let term = term_type
            .map(str::trim)
            .filter(|s| {
                !s.is_empty()
                    && s.len() <= 128
                    && s.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"+._-".contains(&b))
            })
            .unwrap_or(TELNET_DEFAULT_TERMINAL_TYPE)
            .to_owned();
        Self {
            cols,
            rows,
            term_type: term,
            state: TelnetParse::Data,
            local: [false; 256],
            remote: [false; 256],
            sub: Vec::new(),
        }
    }

    fn set_window_size(&mut self, cols: u16, rows: u16) -> Option<Vec<u8>> {
        let size = (cols.max(2), rows.max(2));
        if (self.cols, self.rows) == size {
            return None;
        }
        (self.cols, self.rows) = size;
        self.local[TELNET_OPTION_NAWS as usize].then(|| self.naws_message())
    }

    // Compact the read buffer in place. A TCP read never defines a protocol boundary.
    fn filter_server_bytes(&mut self, bytes: &mut [u8]) -> (usize, Vec<Vec<u8>>) {
        use TelnetParse::*;
        let mut responses = Vec::new();
        let (mut src, mut dst) = (0, 0);
        while src < bytes.len() {
            if self.state == Data {
                let n =
                    memchr::memchr(TELNET_COMMAND_IAC, &bytes[src..]).unwrap_or(bytes.len() - src);
                if dst != src {
                    bytes.copy_within(src..src + n, dst);
                }
                src += n;
                dst += n;
                if src == bytes.len() {
                    break;
                }
            }
            let b = bytes[src];
            src += 1;
            self.state = match (self.state, b) {
                (Data, _) => Iac,
                (Iac, TELNET_COMMAND_IAC) => {
                    bytes[dst] = b;
                    dst += 1;
                    Data
                }
                (
                    Iac,
                    TELNET_COMMAND_DO | TELNET_COMMAND_DONT | TELNET_COMMAND_WILL
                    | TELNET_COMMAND_WONT,
                ) => Option(b),
                (Iac, TELNET_COMMAND_SB) => {
                    self.sub.clear();
                    Sub
                }
                (Iac, _) => Data,
                (Option(command), option) => {
                    responses.extend(self.negotiation_responses(command, option));
                    Data
                }
                (Sub, TELNET_COMMAND_IAC) => SubIac,
                (SubIac, TELNET_COMMAND_SE) => {
                    responses.extend(self.subnegotiation_responses(&self.sub));
                    self.sub.clear();
                    Data
                }
                (Sub, _) | (SubIac, TELNET_COMMAND_IAC) => {
                    if self.sub.len() < 1024 {
                        self.sub.push(b);
                        Sub
                    } else {
                        self.sub.clear();
                        Discard
                    }
                }
                (Discard, TELNET_COMMAND_IAC) => DiscardIac,
                (DiscardIac, TELNET_COMMAND_SE) => Data,
                (Discard, _) | (DiscardIac, _) | (SubIac, _) => Discard,
            };
        }
        (dst, responses)
    }

    fn encode_client_data(bytes: &mut Vec<u8>) {
        let Some(first) = memchr::memchr(TELNET_COMMAND_IAC, bytes) else {
            return;
        };
        let old_len = bytes.len();
        let extra = memchr::memchr_iter(TELNET_COMMAND_IAC, &bytes[first..]).count();
        bytes.resize(old_len + extra, 0);
        let mut dst = bytes.len();
        for src in (first..old_len).rev() {
            let b = bytes[src];
            dst -= 1;
            bytes[dst] = b;
            if b == TELNET_COMMAND_IAC {
                dst -= 1;
                bytes[dst] = b;
            }
        }
    }

    fn naws_message(&self) -> Vec<u8> {
        let mut bytes = vec![
            TELNET_COMMAND_IAC,
            TELNET_COMMAND_SB,
            TELNET_OPTION_NAWS,
            (self.cols >> 8) as u8,
            self.cols as u8,
            (self.rows >> 8) as u8,
            self.rows as u8,
            TELNET_COMMAND_IAC,
            TELNET_COMMAND_SE,
        ];
        // Telnet command bytes inside NAWS payload must be escaped even when
        // the current terminal size happens to contain 255 in a high/low byte.
        let payload_range = 3..7;
        let payload = bytes[payload_range.clone()].to_vec();
        bytes.splice(payload_range, telnet_escape_iac_payload(&payload));
        bytes
    }

    fn negotiation_responses(&mut self, command: u8, option: u8) -> Vec<Vec<u8>> {
        let local = matches!(command, TELNET_COMMAND_DO | TELNET_COMMAND_DONT);
        let enabled = matches!(command, TELNET_COMMAND_DO | TELNET_COMMAND_WILL);
        let supported = matches!(
            option,
            TELNET_OPTION_BINARY | TELNET_OPTION_SUPPRESS_GO_AHEAD
        ) || if local {
            matches!(option, TELNET_OPTION_TERMINAL_TYPE | TELNET_OPTION_NAWS)
        } else {
            option == TELNET_OPTION_ECHO
        };
        let state = if local {
            &mut self.local
        } else {
            &mut self.remote
        };
        let old = std::mem::replace(&mut state[option as usize], enabled && supported);
        if old == enabled {
            return Vec::new();
        }
        let reply = match (local, enabled && supported) {
            (true, true) => TELNET_COMMAND_WILL,
            (true, false) => TELNET_COMMAND_WONT,
            (false, true) => TELNET_COMMAND_DO,
            (false, false) => TELNET_COMMAND_DONT,
        };
        let mut replies = vec![vec![TELNET_COMMAND_IAC, reply, option]];
        if local && enabled && option == TELNET_OPTION_NAWS {
            replies.push(self.naws_message());
        }
        replies
    }

    fn subnegotiation_responses(&self, bytes: &[u8]) -> Vec<Vec<u8>> {
        if bytes.first().copied() == Some(TELNET_OPTION_TERMINAL_TYPE)
            && bytes.get(1).copied() == Some(TELNET_TERMINAL_TYPE_SEND)
        {
            let mut response = vec![
                TELNET_COMMAND_IAC,
                TELNET_COMMAND_SB,
                TELNET_OPTION_TERMINAL_TYPE,
                TELNET_TERMINAL_TYPE_IS,
            ];
            response.extend_from_slice(self.term_type.as_bytes());
            response.extend_from_slice(&[TELNET_COMMAND_IAC, TELNET_COMMAND_SE]);
            return vec![response];
        }
        Vec::new()
    }
}

impl TelnetSession {
    pub fn new_with_login(
        config: TelnetSessionConfig,
        login: Option<TelnetLoginCredentials>,
        upstream_proxy: Option<oxideterm_network_proxy::tcp::UpstreamProxyConfig>,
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
        let modem_activity = listener.activity_sender();
        let input_budget = InputBudget::new(listener.activity_sender());
        let (window_size, sizes) =
            tokio::sync::watch::channel((resize.cols as u16, resize.rows as u16));
        let (worker_tx, worker_rx) = crate::backpressure::byte_bounded_channel_with_activity(
            crate::backpressure::TRANSPORT_OUTPUT_BACKLOG_BYTES,
            listener.activity_sender(),
        );
        let (command_tx, command_rx) = tokio::sync::mpsc::channel(256);
        let term_config = interactive_terminal_config(scrollback_lines);
        let term = Arc::new(FairMutex::new(Term::new(term_config, &size, listener)));
        term.lock().set_terminal_name(config.term_type.as_deref());
        let connect_audit = Some(oxideterm_audit::AuditOperation::in_context(
            audit.as_ref(),
            oxideterm_audit::AuditCategory::Connection,
            "telnet_connect",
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

        let login =
            login.map(|credentials| (credentials, Arc::new(std::sync::atomic::AtomicU64::new(0))));
        let login_input_count = login.as_ref().map(|(_, count)| count.clone());
        let resume = Arc::new(tokio::sync::Notify::new());
        let shutdown_token = tokio_util::sync::CancellationToken::new();
        let worker = if let Some(runtime) = ssh_worker::standalone_runtime() {
            let worker_config = config.clone();
            let network = resume.clone();
            let stop = shutdown_token.clone();
            let budget = input_budget.clone();
            let ticket = oxideterm_workspace::shutdown::register();
            Some(runtime.spawn(async move {
                let _ticket = ticket;
                tokio::select! {
                    biased;
                    _ = stop.cancelled() => {},
                    _ = run_telnet_worker(
                        worker_config, login, upstream_proxy, encoding, resize, command_rx,
                        network, sizes, budget, stop.clone(), worker_tx,
                    ) => {},
                }
            }))
        } else {
            let _ = worker_tx.send_control(TelnetWorkerEvent::Failed(
                "failed to initialize Telnet runtime".to_string(),
            ));
            None
        };

        Self {
            resume,
            shutdown_token,
            audit,
            recording_sink,
            recording_pending,
            connect_audit,
            connected: false,
            parsed_output: Default::default(),
            login_input_count,
            config,
            term,
            event_rx,
            worker_rx,
            pending_events: Vec::new(),
            resize,
            lifecycle: TerminalLifecycle::Running,
            worker,
            input_budget,
            window_size,
            command_tx,
            title: None,
            engine: TerminalEngine::new(graphics_options),
            graphics: crate::desktop_graphics_state(),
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
            line_ending_ingress: LineEndingIngress::default(),
            encoding_detector: EncodingMismatchDetector::new(encoding),
            modem_consumer: ModemConsumer::with_wake(Arc::new(move || modem_activity.notify())),
            shell_integration: TerminalShellIntegration::default(),
        }
    }

    fn title_text(&self) -> String {
        format!("Telnet {}", self.config.endpoint_label())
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
                    "telnet_disconnect",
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
            if let TelnetWorkerEvent::Output(bytes) = event.value()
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
                    TelnetWorkerEvent::Failed(_)
                        | TelnetWorkerEvent::Closed
                        | TelnetWorkerEvent::Eof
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
                TelnetWorkerEvent::Connected => {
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
                TelnetWorkerEvent::Output(bytes) => {
                    report.events_drained += 1;
                    let processing_started = budget.collect_performance_metrics.then(Instant::now);
                    self.feed_transport_output(&bytes);
                    self.parsed_output
                        .fetch_add(1, std::sync::atomic::Ordering::Release);
                    report.record_data_chunk(
                        bytes.len(),
                        processing_started.map_or(Duration::ZERO, |started| started.elapsed()),
                    );
                    report.mark_changed();
                }
                TelnetWorkerEvent::Failed(error) => {
                    if let Some(sink) = &self.recording_sink {
                        sink.interrupt();
                    }
                    self.audit_exit(oxideterm_audit::AuditOutcome::Failed);

                    self.lifecycle = TerminalLifecycle::Exited(None);
                    self.feed_utf8_terminal_output(
                        format!("\r\nTelnet connection failed: {error}\r\n").as_bytes(),
                    );
                    self.pending_events.push(TerminalEvent::ChildExited(None));
                    report.events_drained += 1;
                    report.mark_changed();
                    break;
                }
                closed @ (TelnetWorkerEvent::Eof | TelnetWorkerEvent::Closed) => {
                    if self.lifecycle.is_running() {
                        let confirmed_eof = matches!(closed, TelnetWorkerEvent::Eof);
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

    fn feed_transport_output(&mut self, bytes: &[u8]) {
        if let Some(events) = self.modem_consumer.filter_output(bytes) {
            self.handle_modem_consumer_events(events);
        } else {
            self.feed_plain_transport_output(bytes);
        }
    }

    fn feed_plain_transport_output(&mut self, bytes: &[u8]) {
        // Preserve protocol bytes before optional plugin display transforms.
        let processed_output = self.process_terminal_output(bytes);
        let bytes = processed_output.as_ref();
        for kind in self.magic_scan.subscribed(self.output_capture.magic, bytes) {
            self.pending_events.push(TerminalEvent::MagicDetected(kind));
        }
        self.advance_display(Input::Bytes(bytes));
    }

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
            line_endings: Some((
                &mut self.line_ending_ingress,
                self.config.line_endings.output,
            )),
            prompts: None,
            recording: self.recording_sink.as_ref(),
            manual: &self.manual,
            capture: self.output_capture,
        }
        .dispatch(&mut self.engine, &self.term, self.resize, input, |output| {
            if let Some(pending) = &mut self.recording_pending {
                pending.output(output);
            }
        });
        for response in protocol_responses {
            let _ = self.write_protocol_bytes(&response);
        }
    }

    fn flush_modem_server_writes(&mut self) -> bool {
        let Some(transfer) = self.modem_consumer.active_transfer_input() else {
            return false;
        };
        let mut changed = false;
        while let Some(bytes) = transfer.take_server_write() {
            let slot = self.command_tx.try_reserve().or_else(|_| {
                self.input_budget.wait_for_slot();
                self.command_tx.try_reserve()
            });
            if let Ok(slot) = slot
                && let Ok(mut data) = self.input_budget.copy(&bytes)
            {
                data.track(&transfer);
                slot.send(TelnetCommand::Data(data));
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
                ModemConsumerEvent::WriteTerminal(bytes) => {
                    self.feed_plain_transport_output(&bytes)
                }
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

    fn flush_buffered_modem_output(&mut self) -> bool {
        // The session owns the detection tail until it is released or the
        // transport closes, so no detached timer or worker can outlive it.
        let events = if self.lifecycle.is_running() {
            self.modem_consumer.flush_expired_plain_output()
        } else {
            self.modem_consumer.flush_pending_plain_output()
        };
        let changed = !events.is_empty();
        self.handle_modem_consumer_events(events);
        changed
    }

    fn process_terminal_output<'a>(&self, bytes: &'a [u8]) -> std::borrow::Cow<'a, [u8]> {
        apply_terminal_output_processor(&self.output_processor, bytes)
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
            AlacEvent::TextAreaSizeRequest(_) => false,
            AlacEvent::ChildExit(_) | AlacEvent::Exit => false,
        }
    }

    fn send_command(&mut self, command: TelnetCommand) -> Result<()> {
        match self.command_tx.try_send(command) {
            Ok(()) => Ok(()),
            Err(tokio::sync::mpsc::error::TrySendError::Full(command)) => {
                self.input_budget.wait_for_slot();
                self.command_tx
                    .try_send(command)
                    .map_err(|_| std::io::Error::from(std::io::ErrorKind::WouldBlock).into())
            }
            Err(_) => Err(std::io::Error::from(std::io::ErrorKind::BrokenPipe).into()),
        }
    }

    fn control_command_byte(command: TelnetControlCommand) -> u8 {
        match command {
            TelnetControlCommand::NoOperation => TELNET_COMMAND_NOP,
            TelnetControlCommand::Break => TELNET_COMMAND_BRK,
            TelnetControlCommand::InterruptProcess => TELNET_COMMAND_IP,
            TelnetControlCommand::AbortOutput => TELNET_COMMAND_AO,
            TelnetControlCommand::AreYouThere => TELNET_COMMAND_AYT,
            TelnetControlCommand::EraseCharacter => TELNET_COMMAND_EC,
            TelnetControlCommand::EraseLine => TELNET_COMMAND_EL,
            TelnetControlCommand::GoAhead => TELNET_COMMAND_GA,
        }
    }
}

impl Drop for TelnetSession {
    fn drop(&mut self) {
        // Dropping this backend cancels its private runtime and any pending recording.
        self.shutdown();
    }
}

impl TerminalSessionBackend for TelnetSession {
    fn console_connected(&self) -> bool {
        self.connected
    }
    fn automatic_input_count(&self) -> u64 {
        self.login_input_count
            .as_ref()
            .map_or(0, |count| count.load(std::sync::atomic::Ordering::Relaxed))
    }

    fn kind(&self) -> TerminalSessionKind {
        TerminalSessionKind::Telnet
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

    fn pending_output_flush_delay(&self) -> Option<Duration> {
        self.modem_consumer
            .pending_plain_output_delay()
            .into_iter()
            .chain(self.engine.sync_delay())
            .min()
    }

    fn activity_receiver(&self) -> TerminalActivityReceiver {
        self.event_rx.activity_receiver()
    }

    fn take_events(&mut self) -> Vec<TerminalEvent> {
        std::mem::take(&mut self.pending_events)
    }

    fn write_input(&mut self, bytes: &[u8]) -> Result<()> {
        if self.config.line_endings.input == SerialLineEnding::None {
            self.write_protocol_bytes(bytes)
        } else {
            let bytes = zeroize::Zeroizing::new(encode_text_line_endings(
                bytes,
                self.config.line_endings.input,
            ));
            self.write_protocol_bytes(&bytes)
        }
    }

    fn write_observed_input(
        &mut self,
        bytes: &[u8],
        text: bool,
        (version, identity, switches): (u64, u64, u64),
        input_version: Arc<std::sync::atomic::AtomicU64>,
        cancelled: tokio_util::sync::CancellationToken,
    ) -> Result<tokio::sync::oneshot::Receiver<crate::ObservedInputOutcome>> {
        anyhow::ensure!(
            self.connected
                && self.lifecycle.is_running()
                && self.modem_consumer.active_transfer().is_none(),
            "Telnet terminal is unavailable"
        );
        let bytes = if text {
            let encoded = zeroize::Zeroizing::new(
                self.input_encoder
                    .encode_text(std::str::from_utf8(bytes)?)
                    .into_owned(),
            );
            encode_text_line_endings(&encoded, self.config.line_endings.input)
        } else {
            bytes.to_vec()
        };
        let login = self.login_input_count.clone();
        let term = Arc::downgrade(&self.term);
        let parsed_output = self.parsed_output.clone();
        let claim_token = cancelled.clone();
        let claim = Box::new(move |received_output, write: &mut dyn FnMut() -> bool| {
            use std::sync::atomic::Ordering::{AcqRel, Acquire};
            let Some(term) = term.upgrade() else {
                return false;
            };
            let term = term.lock();
            let expected =
                version.wrapping_sub(login.as_ref().map_or(0, |count| count.load(Acquire)));
            if claim_token.is_cancelled()
                || parsed_output.load(Acquire) != received_output
                || (term.history_identity(), term.history_switches()) != (identity, switches)
                || input_version
                    .compare_exchange(expected, expected.wrapping_add(1), AcqRel, Acquire)
                    .is_err()
            {
                return false;
            }
            if !write() {
                let _ = input_version.compare_exchange(
                    expected.wrapping_add(1),
                    expected,
                    AcqRel,
                    Acquire,
                );
            }
            true
        });
        let (reply, receipt) = tokio::sync::oneshot::channel();
        self.send_command(TelnetCommand::Observed {
            bytes: self.input_budget.take(zeroize::Zeroizing::new(bytes))?,
            claim,
            cancelled,
            reply,
        })?;
        Ok(receipt)
    }

    fn write_protocol_bytes(&mut self, bytes: &[u8]) -> Result<()> {
        if self.lifecycle.is_running() && !bytes.is_empty() {
            self.send_command(TelnetCommand::Data(self.input_budget.copy(bytes)?))?;
        }
        Ok(())
    }

    fn send_telnet_control(&mut self, command: TelnetControlCommand) -> Result<()> {
        if !self.lifecycle.is_running() {
            bail!("Telnet session is not running")
        }
        self.send_command(TelnetCommand::Control(command))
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

    fn network_resumed(&mut self) {
        if self.connected {
            self.resume.notify_one();
        }
    }

    fn telnet_line_endings(&self) -> Option<TelnetLineEndings> {
        Some(self.config.line_endings)
    }

    fn set_telnet_line_endings(&mut self, options: TelnetLineEndings) -> Result<()> {
        if self.config.line_endings.output != options.output {
            self.line_ending_ingress.reset();
        }
        self.config.line_endings = options;
        Ok(())
    }

    fn set_graphics_limits(&mut self, limits: crate::GraphicsLimits) {
        self.engine
            .set_graphics_limits(limits, GraphicsTarget::Direct(&mut self.graphics));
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

    fn function_key(
        &self,
        n: u8,
        shift: bool,
        alt: bool,
    ) -> Option<std::sync::Arc<zeroize::Zeroizing<Vec<u8>>>> {
        self.term.lock().function_key(n, shift, alt)
    }

    fn set_legacy_keys(&mut self, keys: oxideterm_terminal_engine::attributes::LegacyKeys) {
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

    fn start_modem_transfer(
        &mut self,
        request: TerminalModemTransferRequest,
    ) -> Option<ModemTransfer> {
        self.modem_consumer.start_manual_transfer(request)
    }

    fn interrupt_modem_transfer(&mut self) {
        self.modem_consumer.interrupt_transfer();
    }

    fn finish_modem_transfer(&mut self) {
        let trailing_output = self.modem_consumer.finish_transfer();
        self.feed_plain_transport_output(&trailing_output);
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
            term.resize_with_area(size, resize.area());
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
        if grid_changed {
            self.window_size
                .send_replace((resize.cols as u16, resize.rows as u16));
        }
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
        self.shutdown_token.cancel();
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
                    "telnet_disconnect",
                    None,
                    oxideterm_audit::AuditOutcome::CancelRequested,
                    oxideterm_audit::AuditEvidence::Dispatch,
                    oxideterm_audit::AuditAuthorization::NotRequired,
                );
            }
            self.connected = false;
        }
        self.worker_rx.close();
        if let Some(worker) = self.worker.take() {
            worker.abort();
        }
        self.lifecycle = TerminalLifecycle::Closed;
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum TelnetLoginStage {
    Username,
    Password,
    Done,
}

struct TelnetLoginAutomation {
    credentials: EncodedTelnetLoginCredentials,
    stage: TelnetLoginStage,
    prompt_tail: Vec<u8>,
}

impl TelnetLoginAutomation {
    fn new(credentials: EncodedTelnetLoginCredentials) -> Self {
        Self {
            credentials,
            stage: TelnetLoginStage::Username,
            prompt_tail: Vec::with_capacity(TELNET_URI_PROMPT_TAIL_LIMIT),
        }
    }

    fn observe(&mut self, bytes: &[u8]) -> Option<zeroize::Zeroizing<Vec<u8>>> {
        for byte in bytes {
            match byte {
                b'\r' | b'\n' => self.prompt_tail.clear(),
                0x08 | 0x7f => {
                    self.prompt_tail.pop();
                }
                byte if byte.is_ascii_graphic() || *byte == b' ' => {
                    if self.prompt_tail.len() == TELNET_URI_PROMPT_TAIL_LIMIT {
                        self.prompt_tail.remove(0);
                    }
                    self.prompt_tail.push(byte.to_ascii_lowercase());
                }
                _ => {}
            }
        }

        let prompt = self
            .prompt_tail
            .strip_suffix(b" ")
            .unwrap_or(&self.prompt_tail);
        match self.stage {
            TelnetLoginStage::Username
                if [b"login:".as_slice(), b"username:", b"user:"]
                    .iter()
                    .any(|suffix| prompt.ends_with(suffix)) =>
            {
                self.stage = if self.credentials.password.is_some() {
                    TelnetLoginStage::Password
                } else {
                    TelnetLoginStage::Done
                };
                self.prompt_tail.clear();
                Some(login_line(&self.credentials.username))
            }
            TelnetLoginStage::Password
                if [b"password:".as_slice(), b"passcode:"]
                    .iter()
                    .any(|suffix| prompt.ends_with(suffix)) =>
            {
                self.stage = TelnetLoginStage::Done;
                self.prompt_tail.clear();
                self.credentials
                    .password
                    .as_ref()
                    .map(|password| login_line(password.as_slice()))
            }
            _ => None,
        }
    }

    fn complete(&self) -> bool {
        self.stage == TelnetLoginStage::Done
    }
}

struct EncodedTelnetLoginCredentials {
    username: zeroize::Zeroizing<Vec<u8>>,
    password: Option<zeroize::Zeroizing<Vec<u8>>>,
}

fn encode_telnet_login(
    credentials: TelnetLoginCredentials,
    encoding: TerminalEncoding,
) -> EncodedTelnetLoginCredentials {
    let encoder = TerminalInputEncoder::new(encoding);
    EncodedTelnetLoginCredentials {
        username: zeroize::Zeroizing::new(
            encoder
                .encode_text(credentials.username.as_str())
                .into_owned(),
        ),
        password: credentials.password.map(|password| {
            zeroize::Zeroizing::new(encoder.encode_text(password.as_str()).into_owned())
        }),
    }
}

fn login_line(value: &[u8]) -> zeroize::Zeroizing<Vec<u8>> {
    let mut line = zeroize::Zeroizing::new(Vec::with_capacity(value.len() + 2));
    line.extend_from_slice(value);
    line.extend_from_slice(b"\r\n");
    line
}

// Closing this session can cancel a short socket write before its final byte.
struct PartialTelnetWrite(Option<tokio::sync::oneshot::Sender<ObservedInputOutcome>>);

impl Drop for PartialTelnetWrite {
    fn drop(&mut self) {
        if let Some(reply) = self.0.take() {
            let _ = reply.send(ObservedInputOutcome::PartiallyDelivered);
        }
    }
}

async fn observed_write_slice(
    writer: &mut (impl tokio::io::AsyncWrite + Unpin),
    bytes: &[u8],
    cancelled: &tokio_util::sync::CancellationToken,
    shutdown: &tokio_util::sync::CancellationToken,
    receipt: &mut PartialTelnetWrite,
) -> std::io::Result<Option<usize>> {
    tokio::select! {
        biased;
        _ = cancelled.cancelled() => Ok(None),
        _ = shutdown.cancelled() => Ok(None),
        _ = receipt.0.as_mut().unwrap().closed() => Ok(None),
        result = writer.write(bytes) => result.map(Some),
    }
}

async fn run_telnet_worker(
    config: TelnetSessionConfig,
    login: Option<(TelnetLoginCredentials, Arc<std::sync::atomic::AtomicU64>)>,
    upstream_proxy: Option<oxideterm_network_proxy::tcp::UpstreamProxyConfig>,
    encoding: TerminalEncoding,
    initial_resize: TerminalResize,
    mut command_rx: tokio::sync::mpsc::Receiver<TelnetCommand>,
    network: Arc<tokio::sync::Notify>,
    mut sizes: tokio::sync::watch::Receiver<(u16, u16)>,
    input_budget: Arc<InputBudget>,
    shutdown_token: tokio_util::sync::CancellationToken,
    worker_tx: crate::backpressure::ByteBoundedSender<TelnetWorkerEvent>,
) {
    if let Some(command) = config.pre_connect_command.clone()
        && let Err(failure) = crate::local_command::run_pre_connect_command_async(
            command,
            crate::local_command::PRE_CONNECT_COMMAND_TIMEOUT,
        )
        .await
    {
        // No dial happens until the local gate succeeds.
        let _ = worker_tx.send_control(TelnetWorkerEvent::Failed(
            crate::local_command::pre_connect_failure_message(None, failure),
        ));
        return;
    }
    let dial = oxideterm_network_proxy::tcp::dial_initial_tcp(
        &config.host,
        config.port,
        TELNET_DEFAULT_CONNECT_TIMEOUT.as_secs(),
        upstream_proxy.as_ref(),
    )
    .await;
    // Only the handshake needs this credential copy; retries belong to the session registry.
    drop(upstream_proxy);
    let stream = match dial {
        Ok(stream) => stream,
        Err(error) => {
            let _ = worker_tx.send_control(TelnetWorkerEvent::Failed(error.to_string()));
            return;
        }
    };

    // Probe only after a network transition. Never inject Telnet input or
    // keep a periodic heartbeat on an otherwise idle connection.
    let probe_allowed = matches!(socket2::SockRef::from(&stream).keepalive(), Ok(false));
    let mut probe_until = None;
    let _ = worker_tx.send_control(TelnetWorkerEvent::Connected);
    let (mut reader, mut writer) = stream.into_split();
    let mut codec = TelnetCodec::with_terminal_type(
        initial_resize.cols as u16,
        initial_resize.rows as u16,
        config.term_type.as_deref(),
    );
    let mut login = login.map(|(credentials, count)| {
        (
            TelnetLoginAutomation::new(encode_telnet_login(credentials, encoding)),
            count,
        )
    });
    let deadline = tokio::time::Instant::now() + TELNET_URI_LOGIN_TIMEOUT;
    let timeout = tokio::time::sleep_until(deadline);
    tokio::pin!(timeout);
    let mut buffer = zeroize::Zeroizing::new(vec![0u8; 8192]);
    let mut pending_output: Option<
        futures_util::future::BoxFuture<'_, Result<(), TelnetWorkerEvent>>,
    > = None;
    let mut received_output = 0u64;
    let mut reply_batch = None;
    let mut login_line = None;
    let mut pending: Option<TelnetWrite> = None;
    let mut offset = 0;
    let mut stalled = None;
    let end = loop {
        if pending.is_none() {
            stalled = None;
            pending = reply_batch
                .take()
                .map(TelnetWrite::Protocol)
                .or_else(|| login_line.take().map(TelnetWrite::Login));
            offset = 0;
        }
        // Keep at most one extra read of replies. A stalled data write must
        // not prevent the peer from making progress in the other direction.
        let can_read = pending_output.is_none()
            && reply_batch.is_none()
            && login_line.is_none()
            && !matches!(pending, Some(TelnetWrite::Login(_)));
        if pending.is_some() && stalled.is_none() {
            stalled = Some(tokio::time::Instant::now() + Duration::from_secs(60));
        }
        tokio::select! {
            _ = async { tokio::time::sleep_until(stalled.unwrap()).await }, if stalled.is_some() => break TelnetWorkerEvent::Closed,
            _ = network.notified(), if probe_allowed && probe_until.is_none() => {
                let socket = socket2::SockRef::from(reader.as_ref());
                let probe = socket2::TcpKeepalive::new()
                    .with_time(Duration::from_secs(5))
                    .with_interval(Duration::from_secs(5));
                if let Err(e) = socket.set_tcp_keepalive(&probe) {
                    tracing::debug!(kind = ?e.kind(), "Telnet TCP probe unavailable");
                    let _ = socket.set_keepalive(false);
                } else {
                    probe_until = Some(tokio::time::Instant::now() + Duration::from_secs(60));
                }
            }
            _ = async { tokio::time::sleep_until(probe_until.unwrap()).await }, if probe_until.is_some() => {
                if let Err(e) = socket2::SockRef::from(reader.as_ref()).set_keepalive(false) {
                    tracing::debug!(kind = ?e.kind(), "Telnet TCP probe cleanup failed");
                }
                probe_until = None;
            }
            _ = shutdown_token.cancelled() => return,
            _ = &mut timeout, if login.is_some() => {
                login = None;
                login_line = None;
                if matches!(pending, Some(TelnetWrite::Login(_))) {
                    pending = None;
                    // Never append ordinary input to a partially delivered secret.
                    if offset > 0 {
                        break TelnetWorkerEvent::Closed;
                    }
                }
            }
            sent = async { pending_output.as_mut().unwrap().await }, if pending_output.is_some() => {
                pending_output = None;
                if sent.is_err() {
                    return;
                }
            }
            result = reader.read(&mut buffer), if can_read => {
                let n = match result {
                    Ok(0) => break TelnetWorkerEvent::Eof,
                    Ok(n) => n,
                    Err(e) => break TelnetWorkerEvent::Failed(e.to_string()),
                };
                let (len, mut responses) = codec.filter_server_bytes(&mut buffer[..n]);
                reply_batch = match responses.len() {
                    0 => None,
                    1 => responses.pop(),
                    _ => Some(responses.concat()),
                };
                if len != 0 {
                    let data = &buffer[..len];
                    if let Some((automation, _)) = &mut login
                        && let Some(mut line) = automation.observe(data)
                    {
                        TelnetCodec::encode_client_data(&mut line);
                        login_line = Some(line);
                    }
                    received_output = received_output.wrapping_add(1);
                    let event = TelnetWorkerEvent::Output(data.to_vec());
                    match worker_tx.send_timeout(event, len, Duration::ZERO) {
                        Ok(()) => {}
                        Err(crossbeam_channel::SendTimeoutError::Timeout(event)) => {
                            pending_output = Some(Box::pin(worker_tx.send_async(event, len)));
                        }
                        Err(_) => return,
                    }
                }
            }
            changed = sizes.changed(), if pending.is_none() => {
                if changed.is_err() {
                    return;
                }
                let (cols, rows) = *sizes.borrow_and_update();
                pending = codec.set_window_size(cols, rows).map(TelnetWrite::Protocol);
            }
            command = command_rx.recv(), if pending.is_none() => {
                input_budget.resume();
                match command {
                    None => return,
                    Some(TelnetCommand::Control(command)) => {
                        pending = Some(TelnetWrite::Protocol(vec![
                            TELNET_COMMAND_IAC,
                            TelnetSession::control_command_byte(command),
                        ]));
                    }
                    Some(TelnetCommand::Data(mut data)) => {
                        TelnetCodec::encode_client_data(&mut data.bytes);
                        pending = Some(TelnetWrite::Data(data));
                    }
                    Some(TelnetCommand::Observed {
                        mut bytes,
                        claim,
                        cancelled,
                        reply,
                    }) => {
                        TelnetCodec::encode_client_data(&mut bytes.bytes);
                        let mut first = Ok(0);
                        if shutdown_token.is_cancelled()
                            || reply.is_closed()
                            || !claim(received_output, &mut || {
                                if shutdown_token.is_cancelled() || reply.is_closed() {
                                    return false;
                                }
                                let len = bytes.bytes.len().min(transport_input::WRITE_SLICE);
                                first = writer.try_write(&bytes.bytes[..len]);
                                matches!(first,Ok(n) if n>0)
                            })
                        {
                            let _ = reply.send(ObservedInputOutcome::Rejected);
                            continue;
                        }
                        match first {
                            Ok(n) if n > 0 => {
                                if n == bytes.bytes.len() {
                                    let _ = reply.send(ObservedInputOutcome::Accepted);
                                } else {
                                    pending = Some(TelnetWrite::Observed(
                                        bytes,
                                        cancelled,
                                        PartialTelnetWrite(Some(reply)),
                                    ));
                                    offset = n;
                                }
                            }
                            other => {
                                let _ = reply.send(ObservedInputOutcome::Rejected);
                                if other.is_err_and(|e| e.kind() != std::io::ErrorKind::WouldBlock)
                                {
                                    break TelnetWorkerEvent::Closed;
                                }
                            }
                        }
                    }
                }
            }
            result = async {
                pending.as_mut().unwrap().advance(&mut writer, offset, &shutdown_token, deadline).await
            }, if pending.is_some() => {
                match result {
                    Ok(Some(0)) | Err(_) => break TelnetWorkerEvent::Closed,
                    Ok(None) => {
                        pending = None;
                        continue;
                    }
                    Ok(Some(n)) => {
                        offset += n;
                        stalled = None;
                    }
                }
                let current = pending.as_mut().unwrap();
                if offset == current.bytes().len() {
                    match current {
                        TelnetWrite::Data(data) => data.delivered(),
                        TelnetWrite::Login(_) => {
                            if let Some((automation, count)) = &login {
                                count.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                                if automation.complete() {
                                    login = None;
                                }
                            }
                        }
                        TelnetWrite::Observed(_, _, receipt) => {
                            let _ = receipt
                                .0
                                .take()
                                .unwrap()
                                .send(ObservedInputOutcome::Accepted);
                        }
                        _ => {}
                    }
                    pending = None;
                }
            }
        }
    };
    let _ = worker_tx.send_control(end);
}

enum TelnetWrite {
    Data(TransportInput),
    Observed(
        TransportInput,
        tokio_util::sync::CancellationToken,
        PartialTelnetWrite,
    ),
    Protocol(Vec<u8>),
    Login(zeroize::Zeroizing<Vec<u8>>),
}

impl TelnetWrite {
    fn bytes(&self) -> &[u8] {
        match self {
            Self::Data(v) | Self::Observed(v, ..) => &v.bytes,
            Self::Protocol(v) => v,
            Self::Login(v) => v,
        }
    }

    async fn advance(
        &mut self,
        writer: &mut (impl tokio::io::AsyncWrite + Unpin),
        offset: usize,
        stop: &tokio_util::sync::CancellationToken,
        deadline: tokio::time::Instant,
    ) -> std::io::Result<Option<usize>> {
        // Only a cancellation-safe single write is polled alongside the read half.
        let end = self
            .bytes()
            .len()
            .min(offset + transport_input::WRITE_SLICE);
        if let Self::Observed(data, cancelled, receipt) = self {
            return observed_write_slice(
                writer,
                &data.bytes[offset..end],
                cancelled,
                stop,
                receipt,
            )
            .await;
        }
        if matches!(self, Self::Login(_)) && tokio::time::Instant::now() >= deadline {
            return Err(std::io::ErrorKind::TimedOut.into());
        }
        writer.write(&self.bytes()[offset..end]).await.map(Some)
    }
}

fn telnet_escape_iac_payload(bytes: &[u8]) -> Vec<u8> {
    let mut escaped = Vec::with_capacity(bytes.len());
    for byte in bytes {
        escaped.push(*byte);
        if *byte == TELNET_COMMAND_IAC {
            escaped.push(TELNET_COMMAND_IAC);
        }
    }
    escaped
}

#[cfg(test)]
mod telnet_tests {
    use super::*;

    struct AuditTestKeys;
    impl oxideterm_audit::AuditKeyProvider for AuditTestKeys {
        fn load(
            &self,
            _: &str,
        ) -> std::result::Result<zeroize::Zeroizing<Vec<u8>>, oxideterm_audit::AuditError> {
            Ok(zeroize::Zeroizing::new(vec![9; 32]))
        }
        fn create(
            &self,
            id: &str,
        ) -> std::result::Result<zeroize::Zeroizing<Vec<u8>>, oxideterm_audit::AuditError> {
            self.load(id)
        }
    }

    #[tokio::test]
    async fn observed_telnet_short_write_drops_the_remainder_on_cancellation() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let (mut writer, mut peer) = tokio::io::duplex(3);
        let input = b"abcdef";
        let n = writer.write(input).await.unwrap();
        assert_eq!(n, 3);
        let token = tokio_util::sync::CancellationToken::new();
        let shutdown = tokio_util::sync::CancellationToken::new();
        let (reply, receipt) = tokio::sync::oneshot::channel();
        let mut pending = PartialTelnetWrite(Some(reply));
        let mut resume = Box::pin(observed_write_slice(
            &mut writer,
            &input[n..],
            &token,
            &shutdown,
            &mut pending,
        ));
        tokio::select! {
            biased;
            _ = &mut resume => panic!("full socket accepted the remainder"),
            _ = std::future::ready(()) => {}
        }
        token.cancel();
        assert_eq!(resume.await.unwrap(), None);
        drop(pending);
        assert_eq!(
            receipt.await.unwrap(),
            ObservedInputOutcome::PartiallyDelivered
        );
        drop(writer);
        let mut received = Vec::new();
        peer.read_to_end(&mut received).await.unwrap();
        assert_eq!(received, b"abc");
    }

    #[test]
    fn public_mcp_telnet_writer_rechecks_revocation_before_sending_escaped_data() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let mut session = TelnetSession::new_with_login(
            TelnetSessionConfig {
                pre_connect_command: None,
                line_endings: Default::default(),
                term_type: None,
                host: "127.0.0.1".into(),
                port,
            },
            None,
            None,
            None,
            80,
            24,
            Default::default(),
            TerminalEncoding::Utf8,
            100,
        );
        let (mut peer, _) = listener.accept().unwrap();
        peer.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        peer.write_all(b"prompt").unwrap();
        let until = Instant::now() + Duration::from_secs(3);
        while !session.buffer_text().contains("prompt") {
            assert!(Instant::now() < until);
            session.read_pending();
        }
        let term = session.term.clone();
        let grid = term.lock();
        let observed = (0, grid.history_identity(), grid.history_switches());
        let version = Arc::new(std::sync::atomic::AtomicU64::new(0));
        let token = tokio_util::sync::CancellationToken::new();
        let stale = session
            .write_observed_input(b"stale", false, observed, version.clone(), token.clone())
            .unwrap();
        token.cancel();
        drop(grid);
        assert_eq!(
            stale.blocking_recv().unwrap(),
            crate::ObservedInputOutcome::Rejected
        );
        // Hold the request between enqueue and delivery so the parser can catch up with a log line.
        let (staged, mut queued) = tokio::sync::mpsc::channel(1);
        let transport = std::mem::replace(&mut session.command_tx, staged);
        let receipt = session
            .write_observed_input(
                &[255, b'!'],
                false,
                observed,
                version.clone(),
                Default::default(),
            )
            .unwrap();
        session.command_tx = transport;
        peer.write_all(b"\r\nordinary log\r\n").unwrap();
        let until = Instant::now() + Duration::from_secs(3);
        loop {
            if let Ok(event) = session.worker_rx.try_recv() {
                let is_output = matches!(event.value(), TelnetWorkerEvent::Output(_));
                session.output_queue.push_back(event);
                if is_output {
                    break;
                }
            }
            assert!(Instant::now() < until);
            std::thread::yield_now();
        }
        let unread = session
            .write_observed_input(
                b"unread",
                false,
                observed,
                version.clone(),
                Default::default(),
            )
            .unwrap();
        assert_eq!(
            unread.blocking_recv().unwrap(),
            crate::ObservedInputOutcome::Rejected
        );
        while !session.buffer_text().contains("ordinary log") {
            assert!(Instant::now() < until);
            session.read_pending();
        }
        session.send_command(queued.try_recv().unwrap()).unwrap();
        assert_eq!(
            receipt.blocking_recv().unwrap(),
            crate::ObservedInputOutcome::Accepted
        );
        let mut received = [0; 3];
        peer.read_exact(&mut received).unwrap();
        assert_eq!(received, [255, 255, b'!']);
        let stale = session
            .write_observed_input(b"duplicate", true, observed, version, Default::default())
            .unwrap();
        assert_eq!(
            stale.blocking_recv().unwrap(),
            crate::ObservedInputOutcome::Rejected
        );
    }

    #[test]
    fn telnet_connect_and_close_record_protocol_lifecycle_without_login_secret() {
        use oxideterm_audit::{
            AuditContext, AuditOutcome, AuditPolicy, AuditQuery, AuditService, AuditSource,
            RecordingState, StoredRecordingFrameKind,
        };
        use zeroize::Zeroizing;

        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let peer = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            use std::io::Write;
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            stream.write_all(b"login: ").unwrap();
            let mut reader = std::io::BufReader::new(stream.try_clone().unwrap());
            use std::io::BufRead;
            let mut reply = Vec::new();
            reader.read_until(b'\n', &mut reply).unwrap();
            assert_eq!(reply, b"audit-user\r\n");
            reply.clear();
            stream.write_all(b"Password: ").unwrap();
            reader.read_until(b'\n', &mut reply).unwrap();
            assert_eq!(reply, b"audit-secret\r\n");
        });
        let directory = tempfile::tempdir().unwrap();
        let service =
            AuditService::with_key_provider(directory.path().join("audit.db"), AuditTestKeys)
                .unwrap();
        let client = service.client();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime
            .block_on(client.set_policy(AuditPolicy {
                enabled: true,
                record_output: true,
                ..Default::default()
            }))
            .unwrap();
        let context = AuditContext::new(client.clone(), AuditSource::User)
            .session("telnet", &format!("127.0.0.1:{port}"));
        let login = TelnetLoginCredentials {
            username: Zeroizing::new("audit-user".to_string()),
            password: Some(Zeroizing::new("audit-secret".to_string())),
        };
        let mut session = TelnetSession::new_with_login(
            TelnetSessionConfig {
                pre_connect_command: None,
                line_endings: Default::default(),
                term_type: None,
                host: "127.0.0.1".to_string(),
                port,
            },
            Some(login),
            None,
            Some(context),
            80,
            24,
            GraphicsOptions::default(),
            TerminalEncoding::Utf8,
            100,
        );
        let deadline = Instant::now() + Duration::from_secs(5);
        while session.lifecycle.is_running() && Instant::now() < deadline {
            session.read_pending();
            std::thread::sleep(Duration::from_millis(5));
        }
        peer.join().unwrap();
        assert!(matches!(session.lifecycle, TerminalLifecycle::Exited(None)));
        assert_eq!(session.automatic_input_count(), 2);
        let page = runtime
            .block_on(client.query(AuditQuery {
                limit: 20,
                ..Default::default()
            }))
            .unwrap();
        let operations: Vec<_> = page
            .records
            .iter()
            .filter_map(|record| record.details.operation.as_ref())
            .collect();
        assert!(
            operations
                .iter()
                .any(|operation| operation.action == "telnet_connect"
                    && operation.outcome == AuditOutcome::Succeeded)
        );
        assert!(
            operations
                .iter()
                .any(|operation| operation.action == "telnet_disconnect"
                    && operation.outcome == AuditOutcome::Succeeded)
        );
        assert!(page.records.iter().all(|record| {
            !record.details.title.contains("audit-secret")
                && record
                    .details
                    .detail
                    .as_ref()
                    .is_none_or(|value| !value.contains("audit-secret"))
                && record
                    .details
                    .target
                    .as_ref()
                    .is_none_or(|value| !value.contains("audit-secret"))
        }));
        let deadline = Instant::now() + Duration::from_secs(5);
        let recording_id = loop {
            let list = runtime.block_on(client.list_recordings(None, 10)).unwrap();
            if let Some(recording) = list.recordings.first()
                && recording.state == RecordingState::Finished
            {
                break recording.id.clone();
            }
            assert!(
                Instant::now() < deadline,
                "Telnet EOF should finish recording"
            );
            std::thread::sleep(Duration::from_millis(20));
        };
        let frames = runtime
            .block_on(client.read_recording_page(recording_id, None, None, 10))
            .unwrap();
        let mut output = Vec::new();
        let mut sizes = Vec::new();
        for frame in frames.chunks.iter().flat_map(|chunk| &chunk.frames) {
            match &frame.kind {
                StoredRecordingFrameKind::Output(bytes) => output.extend_from_slice(bytes),
                StoredRecordingFrameKind::Resize { columns, rows } => sizes.push((*columns, *rows)),
                StoredRecordingFrameKind::Gap { .. } => panic!("unexpected recording gap"),
            }
        }
        assert!(
            output
                .windows(b"Password: ".len())
                .any(|window| window == b"Password: ")
        );
        assert!(
            !output
                .windows(b"audit-secret".len())
                .any(|window| window == b"audit-secret")
        );
        assert!(sizes.contains(&(80, 24)));
    }

    #[test]
    fn telnet_recording_pressure_keeps_controls_live_and_preserves_output() {
        let _pressure_guard = crate::recording_test_support::RECORDING_PRESSURE_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        use crate::recording_test_support::{PausedFiles, read_finished};
        use oxideterm_audit::{
            AuditContext, AuditPolicy, AuditService, AuditSource, RecordingState,
            StoredRecordingFrameKind,
        };
        use std::sync::{Mutex, atomic::AtomicBool, mpsc};
        let corpus = Arc::new(
            (0..600_000)
                .map(|i| format!("{i:08}:0123456789abcdef0123456789abcdef\r\n"))
                .collect::<String>(),
        );
        for cancel in [false, true] {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let port = listener.local_addr().unwrap().port();
            let (ack_tx, ack_rx) = mpsc::channel();
            let source = corpus.clone();
            let peer = std::thread::spawn(move || {
                use std::io::{Read, Write};
                let (mut stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(30)))
                    .unwrap();
                stream
                    .set_write_timeout(Some(Duration::from_secs(30)))
                    .unwrap();
                let mut writer = stream.try_clone().unwrap();
                let producer = std::thread::spawn(move || {
                    let result = writer.write_all(source.as_bytes());
                    let _ = writer.shutdown(std::net::Shutdown::Write);
                    result
                });
                let mut input = [0; 3];
                stream.read_exact(&mut input).unwrap();
                ack_tx.send(input).unwrap();
                let result = producer.join().unwrap();
                if !cancel {
                    result.unwrap();
                }
            });
            let directory = tempfile::tempdir().unwrap();
            let (entered, waiting) = mpsc::channel();
            let (resume, resumed) = mpsc::channel();
            let service = AuditService::with_recording_files(
                directory.path().join("audit.db"),
                AuditTestKeys,
                Arc::new(PausedFiles {
                    first: AtomicBool::new(false),
                    entered,
                    resume: Mutex::new(resumed),
                }),
            )
            .unwrap();
            let client = service.client();
            let runtime = Runtime::new().unwrap();
            runtime
                .block_on(client.set_policy(AuditPolicy {
                    enabled: true,
                    record_output: true,
                    ..Default::default()
                }))
                .unwrap();
            let context = AuditContext::new(client.clone(), AuditSource::User)
                .session("telnet", "pressure-fixture");
            let mut session = TelnetSession::new_with_login(
                TelnetSessionConfig {
                    pre_connect_command: None,
                    line_endings: Default::default(),
                    term_type: None,
                    host: "127.0.0.1".into(),
                    port,
                },
                None,
                None,
                Some(context),
                80,
                24,
                Default::default(),
                TerminalEncoding::Utf8,
                100,
            );
            let deadline = Instant::now() + Duration::from_secs(30);
            let mut paused = false;
            loop {
                session.read_pending();
                paused |= waiting.try_recv().is_ok();
                if paused
                    && session
                        .recording_pending
                        .as_mut()
                        .is_some_and(|pending| !pending.flush())
                {
                    break;
                }
                assert!(
                    Instant::now() < deadline,
                    "Telnet did not encounter recording pressure"
                );
                std::thread::sleep(Duration::from_millis(1));
            }
            assert_eq!(
                session
                    .read_pending_with_budget(TerminalDrainBudget::normal())
                    .drained_bytes,
                0
            );
            session.write_input(b"\x03").unwrap();
            session
                .send_telnet_control(TelnetControlCommand::InterruptProcess)
                .unwrap();
            assert_eq!(
                ack_rx
                    .recv_timeout(Duration::from_secs(3))
                    .expect("recording pause blocked Telnet controls"),
                [3, 255, 244]
            );
            if cancel {
                session.shutdown();
            }
            resume.send(()).unwrap();
            if !cancel {
                let deadline = Instant::now() + Duration::from_secs(30);
                while session.lifecycle.is_running() {
                    session.read_pending();
                    assert!(
                        Instant::now() < deadline,
                        "Telnet EOF remained blocked after resume"
                    );
                    std::thread::sleep(Duration::from_millis(1));
                }
            }
            peer.join().unwrap();
            let (state, frames) = read_finished(&runtime, &client);
            assert_eq!(
                state,
                if cancel {
                    RecordingState::Interrupted
                } else {
                    RecordingState::Finished
                }
            );
            let mut output = Vec::new();
            for frame in frames {
                match frame {
                    StoredRecordingFrameKind::Output(bytes) => output.extend_from_slice(&bytes),
                    StoredRecordingFrameKind::Gap { .. } => {
                        panic!("retryable Telnet recording lost output")
                    }
                    _ => {}
                }
            }
            if cancel {
                assert!(output.len() > 0 && output.len() < corpus.len());
                assert_eq!(output, corpus.as_bytes()[..output.len()]);
            } else {
                assert_eq!(output, corpus.as_bytes());
            }
        }
    }

    #[test]
    fn telnet_refused_connection_records_failure() {
        use oxideterm_audit::{AuditContext, AuditOutcome, AuditQuery, AuditService, AuditSource};

        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let directory = tempfile::tempdir().unwrap();
        oxideterm_audit::AuditStore::open(&directory.path().join("audit.db"), &AuditTestKeys)
            .unwrap()
            .set_policy(oxideterm_audit::AuditPolicy {
                enabled: true,
                ..Default::default()
            })
            .unwrap();
        let service =
            AuditService::with_key_provider(directory.path().join("audit.db"), AuditTestKeys)
                .unwrap();
        let context = AuditContext::new(service.client(), AuditSource::User)
            .session("telnet", &format!("127.0.0.1:{port}"));
        let mut session = TelnetSession::new_with_login(
            TelnetSessionConfig {
                pre_connect_command: None,
                line_endings: Default::default(),
                term_type: None,
                host: "127.0.0.1".to_string(),
                port,
            },
            None,
            None,
            Some(context),
            80,
            24,
            GraphicsOptions::default(),
            TerminalEncoding::Utf8,
            100,
        );
        let deadline = Instant::now() + Duration::from_secs(5);
        while session.lifecycle.is_running() && Instant::now() < deadline {
            session.read_pending();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(matches!(session.lifecycle, TerminalLifecycle::Exited(None)));
        let page = tokio::runtime::Runtime::new()
            .unwrap()
            .block_on(service.client().query(AuditQuery {
                limit: 20,
                ..Default::default()
            }))
            .unwrap();
        assert!(
            page.records
                .iter()
                .filter_map(|record| record.details.operation.as_ref())
                .any(|operation| operation.action == "telnet_connect"
                    && operation.outcome == AuditOutcome::Failed)
        );
    }

    #[test]
    fn telnet_drop_records_close_request_without_claiming_remote_exit() {
        use oxideterm_audit::{AuditContext, AuditOutcome, AuditQuery, AuditService, AuditSource};

        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let peer = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            release_rx.recv().unwrap();
            drop(stream);
        });
        let directory = tempfile::tempdir().unwrap();
        oxideterm_audit::AuditStore::open(&directory.path().join("audit.db"), &AuditTestKeys)
            .unwrap()
            .set_policy(oxideterm_audit::AuditPolicy {
                enabled: true,
                ..Default::default()
            })
            .unwrap();
        let service =
            AuditService::with_key_provider(directory.path().join("audit.db"), AuditTestKeys)
                .unwrap();
        let context = AuditContext::new(service.client(), AuditSource::User)
            .session("telnet", &format!("127.0.0.1:{port}"));
        let mut session = TelnetSession::new_with_login(
            TelnetSessionConfig {
                pre_connect_command: None,
                line_endings: Default::default(),
                term_type: None,
                host: "127.0.0.1".to_string(),
                port,
            },
            None,
            None,
            Some(context),
            80,
            24,
            GraphicsOptions::default(),
            TerminalEncoding::Utf8,
            100,
        );
        let deadline = Instant::now() + Duration::from_secs(5);
        while !session.connected && Instant::now() < deadline {
            session.read_pending();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(session.connected);
        drop(session);
        let page = tokio::runtime::Runtime::new()
            .unwrap()
            .block_on(service.client().query(AuditQuery {
                limit: 20,
                ..Default::default()
            }))
            .unwrap();
        assert!(
            page.records
                .iter()
                .filter_map(|record| record.details.operation.as_ref())
                .any(|operation| operation.action == "telnet_disconnect"
                    && operation.outcome == AuditOutcome::CancelRequested)
        );
        assert!(
            !page
                .records
                .iter()
                .filter_map(|record| record.details.operation.as_ref())
                .any(|operation| operation.action == "telnet_disconnect"
                    && operation.outcome == AuditOutcome::Succeeded)
        );
        release_tx.send(()).unwrap();
        peer.join().unwrap();
    }

    fn uri_login() -> TelnetLoginAutomation {
        TelnetLoginAutomation::new(encode_telnet_login(
            TelnetLoginCredentials {
                username: zeroize::Zeroizing::new("uri-user".to_string()),
                password: Some(zeroize::Zeroizing::new("uri-password".to_string())),
            },
            TerminalEncoding::Utf8,
        ))
    }

    #[test]
    fn uri_login_credentials_follow_split_prompts_once() {
        let mut login = uri_login();
        assert!(login.observe(b"device lo").is_none());
        assert_eq!(login.observe(b"gin:").unwrap().as_slice(), b"uri-user\r\n");
        assert!(login.observe(b"Pass").is_none());
        assert_eq!(
            login.observe(b"word:").unwrap().as_slice(),
            b"uri-password\r\n"
        );
        assert!(login.complete());
        assert!(login.observe(b"Password:").is_none());
    }

    #[test]
    fn telnet_control_commands_map_to_protocol_bytes() {
        assert_eq!(
            TelnetSession::control_command_byte(TelnetControlCommand::InterruptProcess),
            TELNET_COMMAND_IP
        );
        assert_eq!(
            TelnetSession::control_command_byte(TelnetControlCommand::AreYouThere),
            TELNET_COMMAND_AYT
        );
        assert_eq!(
            TelnetSession::control_command_byte(TelnetControlCommand::Break),
            TELNET_COMMAND_BRK
        );
    }

    #[test]
    fn telnet_codec_filters_negotiation_and_answers_supported_options() {
        let mut codec = TelnetCodec::new(80, 24);
        let mut wire = [
            b'h',
            TELNET_COMMAND_IAC,
            TELNET_COMMAND_DO,
            TELNET_OPTION_NAWS,
            TELNET_COMMAND_IAC,
            TELNET_COMMAND_WILL,
            TELNET_OPTION_ECHO,
            b'i',
        ];
        let mut data = Vec::new();
        let mut responses = Vec::new();
        for byte in wire.chunks_mut(1) {
            let (n, replies) = codec.filter_server_bytes(byte);
            data.extend_from_slice(&byte[..n]);
            responses.extend(replies);
        }
        assert_eq!(data, b"hi");
        let mut duplicate = [255, 253, 31];
        assert!(codec.filter_server_bytes(&mut duplicate).1.is_empty());
        assert_eq!(
            codec.set_window_size(255, 30),
            Some(vec![255, 250, 31, 0, 255, 255, 0, 30, 255, 240])
        );
        assert_eq!(codec.set_window_size(255, 30), None);
        assert_eq!(
            codec.filter_server_bytes(&mut [255, 254, 31]).1,
            vec![vec![255, 252, 31]]
        );
        assert_eq!(codec.set_window_size(80, 24), None);
        assert!(responses.contains(&vec![
            TELNET_COMMAND_IAC,
            TELNET_COMMAND_WILL,
            TELNET_OPTION_NAWS
        ]));
        assert!(responses.contains(&vec![
            TELNET_COMMAND_IAC,
            TELNET_COMMAND_DO,
            TELNET_OPTION_ECHO
        ]));
        assert!(responses.iter().any(|response| response.starts_with(&[
            TELNET_COMMAND_IAC,
            TELNET_COMMAND_SB,
            TELNET_OPTION_NAWS
        ])));
    }

    #[test]
    fn telnet_codec_escapes_client_iac_bytes() {
        let mut wire = vec![b'a', TELNET_COMMAND_IAC, b'b'];
        TelnetCodec::encode_client_data(&mut wire);
        assert_eq!(
            wire,
            vec![b'a', TELNET_COMMAND_IAC, TELNET_COMMAND_IAC, b'b']
        );
        let mut codec = TelnetCodec::new(80, 24);
        assert_eq!(codec.filter_server_bytes(&mut wire[..2]).0, 1);
        assert_eq!(codec.filter_server_bytes(&mut wire[2..]).0, 2);
        assert_eq!(&wire[2..], &[0xff, b'b']);
    }

    #[test]
    fn telnet_codec_replies_with_configured_term_type_and_rejects_invalid() {
        let ttype_send = [
            TELNET_COMMAND_IAC,
            TELNET_COMMAND_SB,
            TELNET_OPTION_TERMINAL_TYPE,
            TELNET_TERMINAL_TYPE_SEND,
            TELNET_COMMAND_IAC,
            TELNET_COMMAND_SE,
        ];
        let mut custom = TelnetCodec::with_terminal_type(80, 24, Some(" vt220 "));
        let mut responses = Vec::new();
        for byte in ttype_send {
            let (n, replies) = custom.filter_server_bytes(&mut [byte]);
            assert_eq!(n, 0);
            responses.extend(replies);
        }
        let mut expected_custom = vec![
            TELNET_COMMAND_IAC,
            TELNET_COMMAND_SB,
            TELNET_OPTION_TERMINAL_TYPE,
            TELNET_TERMINAL_TYPE_IS,
        ];
        expected_custom.extend_from_slice(b"vt220");
        expected_custom.extend_from_slice(&[TELNET_COMMAND_IAC, TELNET_COMMAND_SE]);
        assert_eq!(responses, vec![expected_custom]);

        // An oversized SB cannot leak into the display or become a valid TTYPE request.
        assert_eq!(
            custom.filter_server_bytes(&mut ttype_send[..4].to_vec()),
            (0, vec![])
        );
        assert_eq!(custom.filter_server_bytes(&mut [b'x'; 2048]), (0, vec![]));
        let mut tail = [0xff, 0xff, b'y', 0xff, 0xf0, b'o', b'k'];
        assert_eq!(custom.filter_server_bytes(&mut tail), (2, vec![]));
        assert_eq!(&tail[..2], b"ok");

        let mut invalid = TelnetCodec::with_terminal_type(80, 24, Some("vt220 bad\r\n"));
        let (_, fallback_responses) = invalid.filter_server_bytes(&mut ttype_send.clone());
        let mut expected_default = vec![
            TELNET_COMMAND_IAC,
            TELNET_COMMAND_SB,
            TELNET_OPTION_TERMINAL_TYPE,
            TELNET_TERMINAL_TYPE_IS,
        ];
        expected_default.extend_from_slice(TELNET_DEFAULT_TERMINAL_TYPE.as_bytes());
        expected_default.extend_from_slice(&[TELNET_COMMAND_IAC, TELNET_COMMAND_SE]);
        assert_eq!(fallback_responses, vec![expected_default]);
    }

    #[test]
    fn terminal_output_processor_transforms_and_suppresses_parser_input() {
        let transform: Option<TerminalOutputProcessor> = Some(Arc::new(|bytes| {
            bytes.iter().map(u8::to_ascii_uppercase).collect()
        }));
        assert_eq!(
            apply_terminal_output_processor(&transform, b"prompt").as_ref(),
            b"PROMPT"
        );

        let suppress: Option<TerminalOutputProcessor> = Some(Arc::new(|_| Vec::new()));
        assert!(apply_terminal_output_processor(&suppress, b"hidden").is_empty());
        let raw = apply_terminal_output_processor(&None, b"raw");
        assert!(matches!(raw, std::borrow::Cow::Borrowed(_)));
        assert_eq!(raw.as_ref(), b"raw");
    }
}
