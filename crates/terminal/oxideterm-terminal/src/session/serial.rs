use serialport::SerialPort as _;
const SERIAL_HEXDUMP_WIDTH: usize = 16;

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum SerialParity {
    None,
    Odd,
    Even,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum SerialFlowControl {
    None,
    Software,
    Hardware,
}

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SerialSessionConfig {
    pub port_path: String,
    /// Local gate that must succeed before the port opens.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pre_connect_command: Option<String>,
    pub baud_rate: u32,
    pub data_bits: u8,
    pub stop_bits: u8,
    pub parity: SerialParity,
    pub flow_control: SerialFlowControl,
    pub runtime_options: SerialRuntimeOptions,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SerialPortInfo {
    pub port_path: String,
    pub display_name: String,
    pub port_type: String,
    pub manufacturer: Option<String>,
    pub product: Option<String>,
    pub serial_number: Option<String>,
    pub vid: Option<u16>,
    pub pid: Option<u16>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SerialErrorCode {
    PortNotFound,
    PermissionDenied,
    PortBusy,
    InvalidParameters,
    OpenFailed,
    WriteFailed,
    ReadFailed,
    DeviceDisconnected,
    SessionNotFound,
    UnsupportedPlatform,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SerialError {
    pub code: SerialErrorCode,
    pub message: String,
    pub port_path: Option<String>,
    pub recoverable: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct SerialBreakDuration(std::time::Duration);

impl Default for SerialBreakDuration {
    fn default() -> Self {
        Self(std::time::Duration::from_millis(250))
    }
}

impl std::fmt::Display for SerialError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for SerialError {}

/// A completed device enumeration bound to the exact launch configuration.
pub struct CheckedSerialConfig(SerialSessionConfig);
impl CheckedSerialConfig {
    pub fn config(&self) -> &SerialSessionConfig {
        &self.0
    }
}
impl SerialSessionConfig {
    pub fn check_port(self) -> Result<CheckedSerialConfig, SerialError> {
        if let Err(error) = self
            .validate()
            .and_then(|_| ensure_serial_port_exists(&self.port_path))
        {
            record_serial_open_failure(terminal_audit_context("serial", &self.port_path).as_ref());
            return Err(error);
        }
        Ok(CheckedSerialConfig(self))
    }
    pub fn validate(&self) -> Result<(), SerialError> {
        if self.port_path.trim().is_empty() {
            return Err(SerialError::new(
                SerialErrorCode::InvalidParameters,
                "Serial port path is required",
                None,
                false,
            ));
        }
        if self.baud_rate == 0 {
            return Err(SerialError::new(
                SerialErrorCode::InvalidParameters,
                "Serial baud rate must be greater than zero",
                Some(self.port_path.clone()),
                false,
            ));
        }
        if !(5..=8).contains(&self.data_bits) {
            return Err(SerialError::new(
                SerialErrorCode::InvalidParameters,
                "Serial data bits must be between 5 and 8",
                Some(self.port_path.clone()),
                false,
            ));
        }
        if !matches!(self.stop_bits, 1 | 2) {
            return Err(SerialError::new(
                SerialErrorCode::InvalidParameters,
                "Serial stop bits must be 1 or 2",
                Some(self.port_path.clone()),
                false,
            ));
        }
        Ok(())
    }

    fn title_text(&self) -> String {
        format!("Serial {}", self.port_path)
    }
}

impl SerialError {
    fn new(
        code: SerialErrorCode,
        message: impl Into<String>,
        port_path: Option<String>,
        recoverable: bool,
    ) -> Self {
        Self {
            code,
            message: message.into(),
            port_path,
            recoverable,
        }
    }
}

pub fn serial_list_ports() -> Result<Vec<SerialPortInfo>, SerialError> {
    let mut ports: Vec<SerialPortInfo> = serialport::available_ports()
        .map_err(|error| {
            SerialError::new(
                SerialErrorCode::OpenFailed,
                format!("Failed to list serial ports: {error}"),
                None,
                true,
            )
        })?
        .into_iter()
        .map(map_serial_port_info)
        .collect();
    ports.sort_by(|left, right| left.port_path.cmp(&right.port_path));
    Ok(ports)
}

pub struct SerialSession {
    audit: Option<oxideterm_audit::AuditContext>,
    recording_sink: Option<oxideterm_audit::RecordingSink>,
    recording_pending: Option<crate::recording_output::RecordingOutput>,
    connect_audit: Option<oxideterm_audit::AuditOperation>,
    connected: bool,
    config: SerialSessionConfig,
    term: Arc<FairMutex<Term<LocalEventListener>>>,
    event_rx: LocalEventReceiver,
    worker_rx: crate::backpressure::ByteBoundedReceiver<SerialWorkerEvent>,
    pending_events: Vec<TerminalEvent>,
    resize: TerminalResize,
    lifecycle: TerminalLifecycle,
    command_tx: async_channel::Sender<SerialCommand>,
    input_budget: Arc<InputBudget>,
    worker_handle: Option<std::thread::JoinHandle<()>>,
    connecting: tokio_util::sync::CancellationToken,
    port_reservation: Option<Arc<SerialPortReservation>>,
    title: Option<String>,
    engine: TerminalEngine,
    graphics: TerminalGraphicsState,
    palette: TerminalPalette,
    output_queue: VecDeque<crate::backpressure::ByteBoundedItem<SerialWorkerEvent>>,
    magic_scan: MagicScanWindow,
    encoding: TerminalEncoding,
    output_decoder: TerminalOutputDecoder,
    output_processor: Option<TerminalOutputProcessor>,
    manual: crate::output::ManualCapture,
    output_capture: crate::OutputCapture,
    trigger_stream: Option<oxideterm_terminal_triggers::TerminalTriggerStream>,
    input_encoder: TerminalInputEncoder,
    encoding_detector: EncodingMismatchDetector,
    modem_consumer: ModemConsumer,
    shell_integration: TerminalShellIntegration,
    serial_console_ingress: SerialConsoleIngress,
    line_ending_ingress: LineEndingIngress,
    control_state: SerialControlState,
    runtime_options: SerialRuntimeOptions,
    hexdump_offset: u64,
}

enum SerialCommand {
    Data(TransportInput, bool),
    SetControlLine {
        line: SerialControlLine,
        asserted: bool,
    },
    SendBreak(SerialBreakDuration),
}

#[derive(Debug)]
enum SerialWorkerEvent {
    Connected,
    Output(Vec<u8>),
    Failed(SerialError),
    Closed,
}

#[derive(Debug)]
struct SerialPortReservation {
    normalized_port_path: String,
    owner: Arc<SerialOwner>,
    previous: Option<tokio_util::sync::CancellationToken>,
}

#[derive(Debug, Default)]
struct SerialOwner {
    retiring: std::sync::atomic::AtomicBool,
    released: tokio_util::sync::CancellationToken,
}

impl Drop for SerialPortReservation {
    fn drop(&mut self) {
        if let Ok(mut owners) = serial_port_owners().lock() {
            if owners
                .get(&self.normalized_port_path)
                .is_some_and(|owner| Arc::ptr_eq(owner, &self.owner))
            {
                owners.remove(&self.normalized_port_path);
            }
        }
        self.owner.released.cancel();
    }
}

const ESC_BYTE: u8 = 0x1b;
const SERIAL_STRING_CONTROL_MARKER: &[u8] = b"?";

#[derive(Debug, Default)]
enum SerialEscapePrefix {
    #[default]
    None,
    Escape,
    Osc,
}

#[derive(Debug, Default)]
pub(crate) struct SerialConsoleIngress {
    pending_prefix: SerialEscapePrefix,
}

impl SerialConsoleIngress {
    pub(crate) fn filter(&mut self, bytes: &[u8]) -> Vec<u8> {
        let mut filtered = Vec::with_capacity(bytes.len());
        for &byte in bytes {
            match std::mem::take(&mut self.pending_prefix) {
                SerialEscapePrefix::Escape => {
                    match byte {
                        // Wait for the OSC selector even when serial reads split the prefix.
                        b']' => self.pending_prefix = SerialEscapePrefix::Osc,
                        b'P' | b'_' | b'^' | b'X' => {
                            filtered.extend_from_slice(SERIAL_STRING_CONTROL_MARKER);
                        }
                        _ => filtered.extend_from_slice(&[ESC_BYTE, byte]),
                    }
                    continue;
                }
                SerialEscapePrefix::Osc => {
                    // Numeric (or omitted) selectors belong to the terminal parser.
                    // Escaping them exposes shell markers and working-directory URIs as text.
                    if byte.is_ascii_digit() || byte == b';' {
                        filtered.extend_from_slice(&[ESC_BYTE, b']', byte]);
                        continue;
                    }
                    // Non-OSC boot noise must not start an unterminated string that
                    // hides subsequent console output. Process a new ESC normally.
                    filtered.extend_from_slice(SERIAL_STRING_CONTROL_MARKER);
                }
                SerialEscapePrefix::None => {}
            }
            if byte == ESC_BYTE {
                self.pending_prefix = SerialEscapePrefix::Escape;
            } else {
                filtered.push(byte);
            }
        }

        filtered
    }
}

impl SerialSession {
    pub fn new(
        checked: CheckedSerialConfig,
        audit: Option<oxideterm_audit::AuditContext>,
        cols: usize,
        rows: usize,
        graphics_options: GraphicsOptions,
        encoding: TerminalEncoding,
        scrollback_lines: usize,
    ) -> Result<Self, SerialError> {
        let config = checked.0;
        let port_reservation = Arc::new(reserve_serial_port(&config.port_path)?);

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
        let (command_tx, command_rx) = async_channel::bounded(256);
        let input_budget = InputBudget::new(listener.activity_sender());
        let modem_activity = listener.activity_sender();
        let worker_budget = input_budget.clone();
        let term_config = interactive_terminal_config(scrollback_lines);
        let term = Arc::new(FairMutex::new(Term::new(term_config, &size, listener)));

        // Keep the reservation until the worker actually releases the OS handle.
        let worker_config = config.clone();
        let connecting = tokio_util::sync::CancellationToken::new();
        let cancelled = connecting.clone();
        let reservation = port_reservation.clone();
        let runtime = ssh_worker::standalone_runtime().ok_or_else(|| {
            SerialError::new(
                SerialErrorCode::OpenFailed,
                "Serial runtime unavailable",
                Some(config.port_path.clone()),
                true,
            )
        })?;
        let worker_handle = std::thread::Builder::new()
            .name("serial-io".into())
            .spawn(move || {
                // A successor may be cancelled while the old device is still draining.
                // Preserve the release chain even when no new handle will be opened.
                if let Some(previous) = &reservation.previous {
                    runtime.block_on(previous.cancelled());
                }
                let _entered = runtime.enter();
                if !cancelled.is_cancelled() {
                    run_serial_worker(
                        worker_config,
                        command_rx,
                        worker_tx,
                        cancelled,
                        worker_budget,
                    );
                }
                drop(reservation);
            })
            .map_err(|error| {
                SerialError::new(
                    SerialErrorCode::OpenFailed,
                    error.to_string(),
                    Some(config.port_path.clone()),
                    true,
                )
            })?;

        let mut serial_graphics_options = graphics_options;
        // A serial console is a raw byte stream; image protocols are opt-in
        // terminal features and should not parse arbitrary device boot noise.
        serial_graphics_options.enabled = false;

        let runtime_options = config.runtime_options;
        let connect_audit = Some(oxideterm_audit::AuditOperation::in_context(
            audit.as_ref(),
            oxideterm_audit::AuditCategory::Connection,
            "serial_connect",
            Some(&format!(
                "baud={} data_bits={} stop_bits={} parity={:?} flow={:?}",
                config.baud_rate,
                config.data_bits,
                config.stop_bits,
                config.parity,
                config.flow_control
            )),
        ));
        let recording_sink = audit
            .as_ref()
            .map(oxideterm_audit::AuditContext::recording_sink);
        // Only configured device flow control can propagate a recording pause.
        // With no flow control, preserve live reads and report recording gaps.
        if let Some(sink) = &recording_sink {
            sink.set_wake_callback(Arc::new(move || recording_activity.notify()));
        }
        let recording_pending = recording_sink
            .as_ref()
            .filter(|_| config.flow_control != SerialFlowControl::None)
            .map(|sink| {
                let mut pending = crate::recording_output::RecordingOutput::new(sink.clone());
                pending.resize(resize.cols as u16, resize.rows as u16);
                pending
            });
        if recording_pending.is_none() {
            if let Some(sink) = &recording_sink {
                sink.resize(resize.cols as u16, resize.rows as u16);
            }
        }
        Ok(Self {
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
            command_tx,
            input_budget,
            worker_handle: Some(worker_handle),
            connecting,
            port_reservation: Some(port_reservation),
            title: None,
            engine: TerminalEngine::new(serial_graphics_options),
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
            encoding_detector: EncodingMismatchDetector::new(encoding),
            modem_consumer: ModemConsumer::with_wake(Arc::new(move || modem_activity.notify())),
            shell_integration: TerminalShellIntegration::default(),
            serial_console_ingress: SerialConsoleIngress::default(),
            line_ending_ingress: LineEndingIngress::default(),
            control_state: SerialControlState::default(),
            runtime_options,
            hexdump_offset: 0,
        })
    }

    fn title_text(&self) -> String {
        self.config.title_text()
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
                    "serial_disconnect",
                    None,
                    outcome,
                    oxideterm_audit::AuditEvidence::Lifecycle,
                    oxideterm_audit::AuditAuthorization::NotRequired,
                );
            }
            self.connected = false;
        }
    }

    fn release_port_reservation(&mut self) {
        // Dropping the reservation removes the in-process owner entry while
        // the worker thread owns the OS-level serial handle lifecycle.
        self.port_reservation.take();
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
                    self.release_port_reservation();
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
            if let SerialWorkerEvent::Output(bytes) = event.value()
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
                    SerialWorkerEvent::Failed(_) | SerialWorkerEvent::Closed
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
                SerialWorkerEvent::Connected => {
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
                SerialWorkerEvent::Output(bytes) => {
                    report.events_drained += 1;
                    let processing_started = budget.collect_performance_metrics.then(Instant::now);
                    self.feed_transport_output(&bytes);
                    report.record_data_chunk(
                        bytes.len(),
                        processing_started.map_or(Duration::ZERO, |started| started.elapsed()),
                    );
                    report.mark_changed();
                }
                SerialWorkerEvent::Failed(error) => {
                    if let Some(sink) = &self.recording_sink {
                        sink.interrupt();
                    }
                    self.audit_exit(oxideterm_audit::AuditOutcome::Failed);
                    self.lifecycle = TerminalLifecycle::Exited(None);
                    self.release_port_reservation();
                    self.feed_utf8_terminal_output(
                        format!("\r\nSerial session failed: {}\r\n", error.message).as_bytes(),
                    );
                    self.pending_events.push(TerminalEvent::ChildExited(None));
                    report.events_drained += 1;
                    report.mark_changed();
                    break;
                }
                SerialWorkerEvent::Closed => {
                    self.release_port_reservation();
                    if self.lifecycle.is_running() {
                        if let Some(sink) = &self.recording_sink {
                            sink.close();
                        }
                        self.audit_exit(oxideterm_audit::AuditOutcome::Succeeded);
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

    raw_stream_inherent_methods!();

    fn queue_modem_write(&mut self, transfer: &ModemTransfer, bytes: &[u8]) -> Result<()> {
        // The session is the only producer. Check message capacity before
        // claiming an in-flight transfer credit or allocating a second copy.
        if self.command_tx.is_full() {
            self.input_budget.wait_for_slot();
            anyhow::ensure!(
                !self.command_tx.is_full(),
                std::io::Error::from(std::io::ErrorKind::WouldBlock)
            );
        }
        let mut data = self.input_budget.copy(bytes)?;
        data.track(transfer);
        self.command_tx
            .try_send(SerialCommand::Data(data, true))
            .map_err(|_| std::io::Error::from(std::io::ErrorKind::BrokenPipe).into())
    }
    fn feed_display_output(&mut self, bytes: &[u8], remote_output: bool) {
        // Modem framing is defined on raw serial bytes, before display plugins.
        let processed_output = apply_terminal_output_processor(&self.output_processor, bytes);
        let bytes = processed_output.as_ref();
        let terminal_bytes = if remote_output {
            self.prepare_display_output(bytes)
        } else {
            self.prepare_local_display_output(bytes)
        };
        if terminal_bytes.is_empty() {
            return;
        }

        for kind in self
            .magic_scan
            .subscribed(self.output_capture.magic, &terminal_bytes)
        {
            self.pending_events.push(TerminalEvent::MagicDetected(kind));
        }
        self.advance_display(if remote_output {
            Input::Bytes(&terminal_bytes)
        } else {
            Input::Local(&terminal_bytes)
        });
    }
}

impl Drop for SerialSession {
    fn drop(&mut self) {
        // The device worker retains the reservation until the OS handle is dropped.
        self.shutdown();
    }
}

impl TerminalSessionBackend for SerialSession {
    fn console_connected(&self) -> bool {
        self.connected
    }
    raw_stream_backend_methods!();
    fn kind(&self) -> TerminalSessionKind {
        TerminalSessionKind::Serial
    }

    fn write_protocol_bytes(&mut self, bytes: &[u8]) -> Result<()> {
        if self.lifecycle.is_running() && !bytes.is_empty() {
            let data = self.input_budget.copy(bytes)?;
            let command =
                SerialCommand::Data(data, self.modem_consumer.active_transfer().is_some());
            match self.command_tx.try_send(command) {
                Ok(()) => {}
                Err(async_channel::TrySendError::Full(cmd)) => {
                    self.input_budget.wait_for_slot();
                    self.command_tx
                        .try_send(cmd)
                        .map_err(|_| std::io::Error::from(std::io::ErrorKind::WouldBlock))?;
                }
                Err(_) => return Err(std::io::Error::from(std::io::ErrorKind::BrokenPipe).into()),
            }
        }
        Ok(())
    }

    fn set_serial_runtime_options(&mut self, options: SerialRuntimeOptions) -> Result<()> {
        if self.runtime_options.display_mode != options.display_mode
            || self.runtime_options.output_line_ending != options.output_line_ending
        {
            // Presentation changes apply only to future bytes, so no partial stream state may leak.
            self.hexdump_offset = 0;
            self.line_ending_ingress.reset();
        }
        self.runtime_options = options;
        Ok(())
    }

    fn serial_control_state(&self) -> Option<SerialControlState> {
        Some(self.control_state)
    }

    fn set_serial_control_line(&mut self, line: SerialControlLine, asserted: bool) -> Result<()> {
        if !self.lifecycle.is_running() {
            anyhow::bail!("Serial session is not running");
        }
        self.command_tx
            .try_send(SerialCommand::SetControlLine { line, asserted })
            .map_err(|error| anyhow::anyhow!(error.to_string()))?;
        match line {
            SerialControlLine::DataTerminalReady => {
                self.control_state.data_terminal_ready = asserted;
            }
            SerialControlLine::RequestToSend => {
                self.control_state.request_to_send = asserted;
            }
        }
        Ok(())
    }

    fn send_serial_break(&mut self) -> Result<()> {
        if !self.lifecycle.is_running() {
            anyhow::bail!("Serial session is not running");
        }
        self.command_tx
            .try_send(SerialCommand::SendBreak(SerialBreakDuration::default()))
            .map_err(|error| anyhow::anyhow!(error.to_string()))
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
            } else if let Some(sink) = &self.recording_sink {
                sink.resize(resize.cols as u16, resize.rows as u16);
            }
        }
        Ok(())
    }

    fn shutdown(&mut self) {
        if matches!(self.lifecycle, TerminalLifecycle::Closed) {
            return;
        }
        if let Some(operation) = self.connect_audit.take() {
            operation.finish(
                oxideterm_audit::AuditOutcome::Cancelled,
                oxideterm_audit::AuditEvidence::Lifecycle,
                None,
                None,
            );
        }
        let was_connected = std::mem::replace(&mut self.connected, false);
        if self.lifecycle.is_running() {
            self.finish_display();
        }
        // Stop independently of command capacity; never wait for a driver on the UI thread.
        let unrecorded = self.worker_rx.pending_bytes() > 0
            || !self.output_queue.is_empty()
            || self
                .recording_pending
                .as_mut()
                .is_some_and(|pending| !pending.flush());
        if let Some(lease) = &self.port_reservation {
            lease
                .owner
                .retiring
                .store(true, std::sync::atomic::Ordering::Release);
        }
        self.connecting.cancel();
        self.command_tx.close();
        self.worker_rx.close();
        self.release_port_reservation();
        self.lifecycle = TerminalLifecycle::Closed;
        let worker = self.worker_handle.take();
        let sink = self.recording_sink.take();
        let audit = self.audit.take();
        let ticket = oxideterm_workspace::shutdown::register();
        let finish = move || {
            let _ticket = ticket;
            let joined = worker.is_some_and(|handle| handle.join().is_ok());
            if let Some(sink) = sink {
                if joined && !unrecorded {
                    sink.close();
                } else {
                    sink.interrupt();
                }
            }
            if was_connected && let Some(context) = audit {
                context.observe(
                    oxideterm_audit::AuditCategory::Connection,
                    "serial_disconnect",
                    None,
                    if joined {
                        oxideterm_audit::AuditOutcome::Succeeded
                    } else {
                        oxideterm_audit::AuditOutcome::Failed
                    },
                    oxideterm_audit::AuditEvidence::Lifecycle,
                    oxideterm_audit::AuditAuthorization::NotRequired,
                );
            }
        };
        if let Some(runtime) = ssh_worker::standalone_runtime() {
            runtime.spawn_blocking(finish);
        } else {
            finish();
        }
    }
}

fn run_serial_worker(
    config: SerialSessionConfig,
    command_rx: async_channel::Receiver<SerialCommand>,
    worker_tx: crate::backpressure::ByteBoundedSender<SerialWorkerEvent>,
    cancelled: tokio_util::sync::CancellationToken,
    budget: Arc<InputBudget>,
) {
    if let Some(command) = config.pre_connect_command.as_deref()
        && let Err(failure) = crate::local_command::run_pre_connect_command_cancellable(
            command,
            crate::local_command::PRE_CONNECT_COMMAND_TIMEOUT,
            || cancelled.is_cancelled(),
        )
    {
        if cancelled.is_cancelled() {
            return;
        }
        // The gate owns no port, so failing here leaves the device untouched.
        let _ = worker_tx.send_control(SerialWorkerEvent::Failed(SerialError::new(
            SerialErrorCode::OpenFailed,
            crate::local_command::pre_connect_failure_message(None, failure),
            Some(config.port_path.clone()),
            true,
        )));
        return;
    }
    if cancelled.is_cancelled() {
        return;
    }
    let mut port = match open_serial_port(&config) {
        Ok(port) => port,
        Err(error) => {
            let _ = worker_tx.send_control(SerialWorkerEvent::Failed(error));
            return;
        }
    };

    let _ = worker_tx.send_control(SerialWorkerEvent::Connected);
    run_serial_worker_with_port(&mut port, &config, command_rx, worker_tx, cancelled, budget);
}

trait SerialWorkerPort {
    async fn read_port(&mut self, buf: &mut [u8]) -> std::io::Result<usize>;
    async fn write_port(&mut self, bytes: &[u8]) -> std::io::Result<()>;
    async fn drain_port(&mut self, baud: u32) -> std::io::Result<()>;
    fn set_control_line(
        &mut self,
        line: SerialControlLine,
        asserted: bool,
        port_path: &str,
    ) -> Result<(), SerialError> {
        let _ = (line, asserted);
        Err(SerialError::new(
            SerialErrorCode::UnsupportedPlatform,
            "Serial control lines are not supported by this test port",
            Some(port_path.to_string()),
            true,
        ))
    }

    fn send_break(
        &mut self,
        duration: SerialBreakDuration,
        port_path: &str,
    ) -> Result<(), SerialError> {
        let _ = duration;
        Err(SerialError::new(
            SerialErrorCode::UnsupportedPlatform,
            "Serial break is not supported by this test port",
            Some(port_path.to_string()),
            true,
        ))
    }
}

impl SerialWorkerPort for tokio_serial::SerialStream {
    async fn read_port(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        AsyncReadExt::read(self, buf).await
    }
    async fn write_port(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        AsyncWriteExt::write_all(self, bytes).await
    }
    async fn drain_port(&mut self, baud: u32) -> std::io::Result<()> {
        // A synchronous tcdrain can block indefinitely behind hardware flow
        // control. Wait cancellably for queued bytes only at protocol barriers.
        while let Ok(queued) = self.bytes_to_write() {
            if queued == 0 {
                break;
            }
            let wire_ms = u64::from(queued) * 10_000 / u64::from(baud.max(1));
            tokio::time::sleep(Duration::from_millis(wire_ms.clamp(1, 100))).await;
        }
        AsyncWriteExt::flush(self).await
    }
    fn set_control_line(
        &mut self,
        line: SerialControlLine,
        asserted: bool,
        port_path: &str,
    ) -> Result<(), SerialError> {
        let result = match line {
            SerialControlLine::DataTerminalReady => self.write_data_terminal_ready(asserted),
            SerialControlLine::RequestToSend => self.write_request_to_send(asserted),
        };
        result.map_err(|error| {
            map_serial_control_error(error, SerialErrorCode::WriteFailed, port_path)
        })
    }

    fn send_break(
        &mut self,
        duration: SerialBreakDuration,
        port_path: &str,
    ) -> Result<(), SerialError> {
        self.set_break().map_err(|error| {
            map_serial_control_error(error, SerialErrorCode::WriteFailed, port_path)
        })?;
        std::thread::sleep(duration.0);
        self.clear_break().map_err(|error| {
            map_serial_control_error(error, SerialErrorCode::WriteFailed, port_path)
        })
    }
}

// One owner serializes controls and data. Read readiness, queue capacity and
// cancellation are independent wake sources, including under recording pressure.
fn run_serial_worker_with_port<P: SerialWorkerPort>(
    port: &mut P,
    config: &SerialSessionConfig,
    commands: async_channel::Receiver<SerialCommand>,
    worker_tx: crate::backpressure::ByteBoundedSender<SerialWorkerEvent>,
    stop: tokio_util::sync::CancellationToken,
    budget: Arc<InputBudget>,
) {
    let Some(runtime) = ssh_worker::standalone_runtime() else {
        return;
    };
    let result = runtime.block_on(async {
        tokio::select! {
            biased;
            _ = stop.cancelled() => Ok(()),
            result = drive_serial(port, config, commands, &worker_tx, &budget, &stop) => result,
        }
    });
    let _ = worker_tx.send_control(match result {
        Ok(()) => SerialWorkerEvent::Closed,
        Err(e) => SerialWorkerEvent::Failed(e),
    });
}

async fn drive_serial<P: SerialWorkerPort>(
    port: &mut P,
    config: &SerialSessionConfig,
    commands: async_channel::Receiver<SerialCommand>,
    output: &crate::backpressure::ByteBoundedSender<SerialWorkerEvent>,
    budget: &InputBudget,
    stop: &tokio_util::sync::CancellationToken,
) -> Result<(), SerialError> {
    let mut buffer = zeroize::Zeroizing::new([0u8; 8192]);
    let mut paused: Option<futures_util::future::BoxFuture<'_, Result<(), SerialWorkerEvent>>> =
        None;
    let mut active: Option<(TransportInput, usize, bool)> = None;
    let mut written = 0;
    let mut deferred = None;
    let write_error = |e| map_serial_io_error(e, SerialErrorCode::WriteFailed, &config.port_path);
    while !stop.is_cancelled() {
        // Give a ready device a turn even when a producer keeps the command queue full.
        let service_read = written >= transport_input::WRITE_SLICE;
        if service_read {
            written = 0;
        }
        let read_ready = paused.is_none()
            && (service_read
                || (active.is_none()
                    && deferred.is_none()
                    && commands.is_empty()
                    && !commands.is_closed()));
        let read = tokio::select! {
            biased;
            sent = async { paused.as_mut().unwrap().await }, if paused.is_some() => {
                paused = None;
                if sent.is_err() { return Ok(()); }
                continue;
            }
            result = port.read_port(&mut *buffer), if read_ready => result,
            _ = std::future::ready(()), if active.is_some() => {
                let (data, offset, drain) = active.as_mut().unwrap();
                let end = (*offset + transport_input::WRITE_SLICE).min(data.bytes.len());
                port.write_port(&data.bytes[*offset..end]).await.map_err(write_error)?;
                written += end - *offset;
                *offset = end;
                if end == data.bytes.len() {
                    if *drain {
                        port.drain_port(config.baud_rate).await.map_err(write_error)?;
                    }
                    data.delivered();
                    active = None;
                }
                continue;
            }
            command = async {
                match deferred.take() {
                    Some(cmd) => Ok(cmd),
                    None => commands.recv().await,
                }
            } => {
                budget.resume();
                match command {
                    Err(_) => return Ok(()),
                    Ok(SerialCommand::Data(mut data, drain)) => {
                        while !drain && data.bytes.len() < transport_input::WRITE_SLICE {
                            match commands.try_recv() {
                                Ok(SerialCommand::Data(next, false))
                                    if next.bytes.len() + data.bytes.len() <= transport_input::WRITE_SLICE => data.append(next),
                                Ok(cmd) => {
                                    deferred = Some(cmd);
                                    break;
                                }
                                Err(_) => break,
                            }
                        }
                        active = Some((data, 0, drain));
                    }
                    Ok(SerialCommand::SetControlLine { line, asserted }) => {
                        port.drain_port(config.baud_rate).await.map_err(write_error)?;
                        port.set_control_line(line, asserted, &config.port_path)?;
                    }
                    Ok(SerialCommand::SendBreak(duration)) => {
                        port.drain_port(config.baud_rate).await.map_err(write_error)?;
                        port.send_break(duration, &config.port_path)?;
                    }
                }
                continue;
            }
        };
        let len = read
            .map_err(|e| map_serial_io_error(e, SerialErrorCode::ReadFailed, &config.port_path))?;
        if len == 0 {
            return Err(map_serial_io_error(
                std::io::ErrorKind::UnexpectedEof.into(),
                SerialErrorCode::ReadFailed,
                &config.port_path,
            ));
        }
        let event = SerialWorkerEvent::Output(buffer[..len].to_vec());
        match output.send_timeout(event, len, Duration::ZERO) {
            Ok(()) => {}
            Err(crossbeam_channel::SendTimeoutError::Timeout(event)) => {
                paused = Some(Box::pin(output.send_async(event, len)))
            }
            Err(_) => return Ok(()),
        }
    }
    Ok(())
}

fn open_serial_port(
    config: &SerialSessionConfig,
) -> Result<tokio_serial::SerialStream, SerialError> {
    use tokio_serial::SerialPortBuilderExt;
    serialport::new(&config.port_path, config.baud_rate)
        .data_bits(map_serial_data_bits(config.data_bits)?)
        .stop_bits(map_serial_stop_bits(config.stop_bits)?)
        .parity(map_serial_parity(config.parity))
        .flow_control(map_serial_flow_control(config.flow_control))
        .open_native_async()
        .map_err(|error| map_serial_open_error(error, &config.port_path))
}

fn map_serial_port_info(port: serialport::SerialPortInfo) -> SerialPortInfo {
    match port.port_type {
        serialport::SerialPortType::UsbPort(info) => SerialPortInfo {
            display_name: info
                .product
                .clone()
                .unwrap_or_else(|| port.port_name.clone()),
            port_path: port.port_name,
            port_type: "usb".to_string(),
            manufacturer: info.manufacturer,
            product: info.product,
            serial_number: info.serial_number,
            vid: Some(info.vid),
            pid: Some(info.pid),
        },
        serialport::SerialPortType::BluetoothPort => {
            serial_port_info_without_usb(port, "bluetooth")
        }
        serialport::SerialPortType::PciPort => serial_port_info_without_usb(port, "pci"),
        serialport::SerialPortType::Unknown => serial_port_info_without_usb(port, "unknown"),
    }
}

fn serial_port_info_without_usb(
    port: serialport::SerialPortInfo,
    port_type: &str,
) -> SerialPortInfo {
    SerialPortInfo {
        display_name: port.port_name.clone(),
        port_path: port.port_name,
        port_type: port_type.to_string(),
        manufacturer: None,
        product: None,
        serial_number: None,
        vid: None,
        pid: None,
    }
}

fn ensure_serial_port_exists(port_path: &str) -> Result<(), SerialError> {
    let normalized = normalize_serial_port_path(port_path);
    let ports = serialport::available_ports().map_err(|error| {
        SerialError::new(
            SerialErrorCode::OpenFailed,
            format!("Failed to list serial ports before opening: {error}"),
            Some(port_path.to_string()),
            true,
        )
    })?;
    if ports
        .iter()
        .any(|port| normalize_serial_port_path(&port.port_name) == normalized)
    {
        return Ok(());
    }
    Err(SerialError::new(
        SerialErrorCode::PortNotFound,
        format!("Serial port not found: {port_path}"),
        Some(port_path.to_string()),
        true,
    ))
}

fn reserve_serial_port(port_path: &str) -> Result<SerialPortReservation, SerialError> {
    let normalized = normalize_serial_port_path(port_path);
    let mut owners = serial_port_owners().lock().map_err(|_| {
        SerialError::new(
            SerialErrorCode::OpenFailed,
            "Serial port registry lock is poisoned",
            Some(port_path.to_string()),
            true,
        )
    })?;
    let previous = owners.get(&normalized);
    if previous.is_some_and(|owner| !owner.retiring.load(std::sync::atomic::Ordering::Acquire)) {
        return Err(SerialError::new(
            SerialErrorCode::PortBusy,
            format!("Serial port is already open: {port_path}"),
            Some(port_path.to_string()),
            true,
        ));
    }
    let previous = previous.map(|owner| owner.released.clone());
    let owner = Arc::new(SerialOwner::default());
    owners.insert(normalized.clone(), owner.clone());
    Ok(SerialPortReservation {
        normalized_port_path: normalized,
        owner,
        previous,
    })
}

fn serial_port_owners()
-> &'static std::sync::Mutex<std::collections::HashMap<String, Arc<SerialOwner>>> {
    static OWNERS: std::sync::OnceLock<
        std::sync::Mutex<std::collections::HashMap<String, Arc<SerialOwner>>>,
    > = std::sync::OnceLock::new();
    OWNERS.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

fn normalize_serial_port_path(port_path: &str) -> String {
    let trimmed = port_path.trim();
    #[cfg(target_os = "windows")]
    {
        normalize_windows_serial_port_path(trimmed)
    }
    #[cfg(not(target_os = "windows"))]
    {
        trimmed.to_string()
    }
}

#[cfg(any(target_os = "windows", test))]
fn normalize_windows_serial_port_path(port_path: &str) -> String {
    let uppercase = port_path.trim().to_ascii_uppercase();
    // Windows accepts both COM10 and the Win32 device namespace form; use one
    // owner key so existence checks and duplicate reservations agree.
    uppercase
        .strip_prefix("\\\\.\\")
        .or_else(|| uppercase.strip_prefix("\\\\?\\"))
        .unwrap_or(&uppercase)
        .to_string()
}

fn map_serial_data_bits(data_bits: u8) -> Result<serialport::DataBits, SerialError> {
    match data_bits {
        5 => Ok(serialport::DataBits::Five),
        6 => Ok(serialport::DataBits::Six),
        7 => Ok(serialport::DataBits::Seven),
        8 => Ok(serialport::DataBits::Eight),
        _ => Err(SerialError::new(
            SerialErrorCode::InvalidParameters,
            "Serial data bits must be between 5 and 8",
            None,
            false,
        )),
    }
}

fn map_serial_stop_bits(stop_bits: u8) -> Result<serialport::StopBits, SerialError> {
    match stop_bits {
        1 => Ok(serialport::StopBits::One),
        2 => Ok(serialport::StopBits::Two),
        _ => Err(SerialError::new(
            SerialErrorCode::InvalidParameters,
            "Serial stop bits must be 1 or 2",
            None,
            false,
        )),
    }
}

fn map_serial_parity(parity: SerialParity) -> serialport::Parity {
    match parity {
        SerialParity::None => serialport::Parity::None,
        SerialParity::Odd => serialport::Parity::Odd,
        SerialParity::Even => serialport::Parity::Even,
    }
}

fn map_serial_flow_control(flow_control: SerialFlowControl) -> serialport::FlowControl {
    match flow_control {
        SerialFlowControl::None => serialport::FlowControl::None,
        SerialFlowControl::Software => serialport::FlowControl::Software,
        SerialFlowControl::Hardware => serialport::FlowControl::Hardware,
    }
}

fn map_serial_open_error(error: serialport::Error, port_path: &str) -> SerialError {
    let description = error.to_string();
    let lower = description.to_ascii_lowercase();
    let code = match error.kind() {
        serialport::ErrorKind::NoDevice => SerialErrorCode::PortNotFound,
        serialport::ErrorKind::InvalidInput => SerialErrorCode::InvalidParameters,
        serialport::ErrorKind::Io(std::io::ErrorKind::PermissionDenied) => {
            SerialErrorCode::PermissionDenied
        }
        _ if lower.contains("busy")
            || lower.contains("in use")
            || lower.contains("resource busy")
            || lower.contains("access denied") =>
        {
            SerialErrorCode::PortBusy
        }
        _ => SerialErrorCode::OpenFailed,
    };
    let recoverable = !matches!(code, SerialErrorCode::InvalidParameters);
    SerialError::new(
        code,
        format!("Failed to open serial port {port_path}: {description}"),
        Some(port_path.to_string()),
        recoverable,
    )
}

fn map_serial_control_error(
    error: serialport::Error,
    fallback: SerialErrorCode,
    port_path: &str,
) -> SerialError {
    let code = match error.kind() {
        serialport::ErrorKind::NoDevice => SerialErrorCode::DeviceDisconnected,
        serialport::ErrorKind::InvalidInput => SerialErrorCode::InvalidParameters,
        serialport::ErrorKind::Io(std::io::ErrorKind::PermissionDenied) => {
            SerialErrorCode::PermissionDenied
        }
        serialport::ErrorKind::Io(
            std::io::ErrorKind::BrokenPipe
            | std::io::ErrorKind::ConnectionAborted
            | std::io::ErrorKind::ConnectionReset
            | std::io::ErrorKind::NotFound
            | std::io::ErrorKind::UnexpectedEof,
        ) => SerialErrorCode::DeviceDisconnected,
        serialport::ErrorKind::Unknown | serialport::ErrorKind::Io(_) => fallback,
    };
    SerialError::new(code, error.to_string(), Some(port_path.to_string()), true)
}

fn map_serial_io_error(
    error: std::io::Error,
    fallback: SerialErrorCode,
    port_path: &str,
) -> SerialError {
    let code = match error.kind() {
        std::io::ErrorKind::NotFound
        | std::io::ErrorKind::BrokenPipe
        | std::io::ErrorKind::ConnectionAborted
        | std::io::ErrorKind::ConnectionReset
        | std::io::ErrorKind::UnexpectedEof => SerialErrorCode::DeviceDisconnected,
        std::io::ErrorKind::PermissionDenied => SerialErrorCode::PermissionDenied,
        _ => fallback,
    };
    SerialError::new(code, error.to_string(), Some(port_path.to_string()), true)
}

pub(crate) fn parse_serial_hex_input(bytes: &[u8]) -> Result<Vec<u8>> {
    let text = std::str::from_utf8(bytes).context("Serial hex input must be UTF-8 text")?;
    let mut nibbles = Vec::new();
    for ch in text.chars() {
        if ch.is_whitespace() {
            continue;
        }
        let Some(value) = ch.to_digit(16) else {
            bail!("Serial hex input contains non-hex character '{ch}'");
        };
        nibbles.push(value as u8);
    }
    if nibbles.len() % 2 != 0 {
        bail!("Serial hex input must contain an even number of hex digits");
    }

    let mut parsed = Vec::with_capacity(nibbles.len() / 2);
    for pair in nibbles.chunks_exact(2) {
        parsed.push((pair[0] << 4) | pair[1]);
    }
    Ok(parsed)
}

pub(crate) fn format_serial_hexdump(
    bytes: &[u8],
    offset: &mut u64,
    include_ascii: bool,
) -> Vec<u8> {
    use std::fmt::Write as _;

    if bytes.is_empty() {
        return Vec::new();
    }

    let mut output = String::new();
    for chunk in bytes.chunks(SERIAL_HEXDUMP_WIDTH) {
        let _ = write!(&mut output, "{:08x}  ", *offset);
        for index in 0..SERIAL_HEXDUMP_WIDTH {
            if let Some(byte) = chunk.get(index) {
                let _ = write!(&mut output, "{byte:02x} ");
            } else {
                output.push_str("   ");
            }
            if index == 7 {
                output.push(' ');
            }
        }
        if include_ascii {
            output.push_str(" |");
            for byte in chunk {
                output.push(printable_serial_ascii(*byte));
            }
            output.push('|');
        }
        output.push_str("\r\n");
        *offset = offset.saturating_add(chunk.len() as u64);
    }
    output.into_bytes()
}

fn printable_serial_ascii(byte: u8) -> char {
    if byte.is_ascii_graphic() || byte == b' ' {
        byte as char
    } else {
        '.'
    }
}

#[cfg(test)]
mod serial_tests {
    use super::*;
    use std::collections::VecDeque;
    use std::io;
    use std::sync::{Arc, Mutex};

    fn valid_config() -> SerialSessionConfig {
        SerialSessionConfig {
            pre_connect_command: None,
            port_path: "/dev/cu.usbserial-1".to_string(),
            baud_rate: 115_200,
            data_bits: 8,
            stop_bits: 1,
            parity: SerialParity::None,
            flow_control: SerialFlowControl::None,
            runtime_options: SerialRuntimeOptions::default(),
        }
    }

    enum FakeRead {
        Bytes(Vec<u8>),
        Error(io::ErrorKind),
    }

    #[derive(Clone, Debug, Eq, PartialEq)]
    enum FakeControlEvent {
        Line(SerialControlLine, bool),
        Break,
    }

    struct FakeSerialPort {
        reads: Arc<Mutex<VecDeque<FakeRead>>>,
        writes: Arc<Mutex<Vec<Vec<u8>>>>,
        controls: Arc<Mutex<Vec<FakeControlEvent>>>,
    }

    impl FakeSerialPort {
        fn new(reads: impl Into<VecDeque<FakeRead>>) -> Self {
            Self {
                reads: Arc::new(Mutex::new(reads.into())),
                writes: Arc::new(Mutex::new(Vec::new())),
                controls: Arc::new(Mutex::new(Vec::new())),
            }
        }
    }

    impl SerialWorkerPort for FakeSerialPort {
        async fn read_port(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let read = self.reads.lock().unwrap().pop_front();
            match read {
                Some(FakeRead::Bytes(bytes)) => {
                    let len = bytes.len().min(buf.len());
                    buf[..len].copy_from_slice(&bytes[..len]);
                    Ok(len)
                }
                Some(FakeRead::Error(kind)) => Err(io::Error::new(kind, "fake serial error")),
                None => std::future::pending().await,
            }
        }
        async fn write_port(&mut self, buf: &[u8]) -> io::Result<()> {
            self.writes.lock().unwrap().push(buf.to_vec());
            Ok(())
        }

        async fn drain_port(&mut self, _: u32) -> io::Result<()> {
            Ok(())
        }
        fn set_control_line(
            &mut self,
            line: SerialControlLine,
            asserted: bool,
            _port_path: &str,
        ) -> Result<(), SerialError> {
            self.controls
                .lock()
                .unwrap()
                .push(FakeControlEvent::Line(line, asserted));
            Ok(())
        }

        fn send_break(
            &mut self,
            _duration: SerialBreakDuration,
            _port_path: &str,
        ) -> Result<(), SerialError> {
            self.controls.lock().unwrap().push(FakeControlEvent::Break);
            Ok(())
        }
    }

    fn test_serial_session() -> SerialSession {
        let resize = TerminalResize::new(80, 24, 0, 0);
        let size = TerminalSize {
            cols: resize.cols,
            rows: resize.rows,
            cell_width: resize.cell_width,
            cell_height: resize.cell_height,
        };
        let (listener, event_rx) = local_event_channel();
        let (_worker_tx, worker_rx) = crate::backpressure::byte_bounded_channel(
            crate::backpressure::TRANSPORT_OUTPUT_BACKLOG_BYTES,
        );
        let (command_tx, _command_rx) = async_channel::unbounded();
        let input_budget = InputBudget::new(listener.activity_sender());
        let mut term_config = Config::default();
        term_config.scrolling_history = 100;

        SerialSession {
            audit: None,
            recording_sink: None,
            recording_pending: None,
            connect_audit: None,
            connected: false,
            config: valid_config(),
            term: Arc::new(FairMutex::new(Term::new(term_config, &size, listener))),
            event_rx,
            worker_rx,
            pending_events: Vec::new(),
            resize,
            lifecycle: TerminalLifecycle::Running,
            command_tx,
            input_budget,
            worker_handle: None,
            connecting: tokio_util::sync::CancellationToken::new(),
            port_reservation: None,
            title: None,
            engine: TerminalEngine::new(GraphicsOptions::default()),
            graphics: crate::desktop_graphics_state(),
            palette: TerminalPalette::default(),
            output_queue: VecDeque::new(),
            magic_scan: MagicScanWindow::default(),
            encoding: TerminalEncoding::Utf8,
            output_decoder: TerminalOutputDecoder::new(TerminalEncoding::Utf8),
            output_processor: None,
            manual: Default::default(),
            output_capture: crate::OutputCapture::default(),
            trigger_stream: None,
            input_encoder: TerminalInputEncoder::new(TerminalEncoding::Utf8),
            encoding_detector: EncodingMismatchDetector::new(TerminalEncoding::Utf8),
            modem_consumer: ModemConsumer::new(),
            shell_integration: TerminalShellIntegration::default(),
            serial_console_ingress: SerialConsoleIngress::default(),
            line_ending_ingress: LineEndingIngress::default(),
            control_state: SerialControlState::default(),
            runtime_options: SerialRuntimeOptions::default(),
            hexdump_offset: 0,
        }
    }

    #[test]
    fn serial_local_echo_does_not_enter_encrypted_output_recording() {
        use oxideterm_audit::{
            AuditContext, AuditKeyProvider, AuditPolicy, AuditService, AuditSource, RecordingState,
            StoredRecordingFrameKind,
        };
        use zeroize::Zeroizing;

        struct Keys;
        impl AuditKeyProvider for Keys {
            fn load(
                &self,
                _: &str,
            ) -> std::result::Result<Zeroizing<Vec<u8>>, oxideterm_audit::AuditError> {
                Ok(Zeroizing::new(vec![11; 32]))
            }
            fn create(
                &self,
                id: &str,
            ) -> std::result::Result<Zeroizing<Vec<u8>>, oxideterm_audit::AuditError> {
                self.load(id)
            }
        }

        let directory = tempfile::tempdir().unwrap();
        let service =
            AuditService::with_key_provider(directory.path().join("audit.db"), Keys).unwrap();
        let client = service.client();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime
            .block_on(client.set_policy(AuditPolicy {
                enabled: true,
                record_output: true,
                ..Default::default()
            }))
            .unwrap();
        let context =
            AuditContext::new(client.clone(), AuditSource::User).session("serial", "test-port");
        let sink = context.recording_sink();
        sink.resize(80, 24);
        let mut session = test_serial_session();
        session.recording_sink = Some(sink.clone());
        session.runtime_options.local_echo = true;
        let (command_tx, command_rx) = async_channel::unbounded();
        session.command_tx = command_tx;
        // A delayed device frame must not absorb locally echoed input.
        session.feed_plain_transport_output(b"\x1b[?2026h");
        assert!(session.pending_output_flush_delay().is_some());
        session.write_input(b"private-input\r").unwrap();
        assert!(
            matches!(command_rx.try_recv(), Ok(SerialCommand::Data(bytes, _))
            if bytes.bytes.as_slice() == b"private-input\r")
        );
        let (worker_tx, worker_rx) = crate::backpressure::byte_bounded_channel(
            crate::backpressure::TRANSPORT_OUTPUT_BACKLOG_BYTES,
        );
        session.worker_rx = worker_rx;
        worker_tx
            .send_timeout(
                SerialWorkerEvent::Output(b"device-output".to_vec()),
                13,
                Duration::from_secs(5),
            )
            .unwrap();
        assert!(worker_tx.send_control(SerialWorkerEvent::Closed).is_ok());
        session.read_pending();
        assert!(session.buffer_text().contains("device-output"));
        assert_eq!(session.lifecycle(), TerminalLifecycle::Exited(None));
        session.lifecycle = TerminalLifecycle::Closed;
        drop(session);

        let deadline = Instant::now() + Duration::from_secs(5);
        let recording_id = loop {
            let list = runtime.block_on(client.list_recordings(None, 10)).unwrap();
            if let Some(recording) = list.recordings.first()
                && recording.state == RecordingState::Finished
            {
                break recording.id.clone();
            }
            assert!(Instant::now() < deadline, "serial recording should close");
            std::thread::sleep(Duration::from_millis(20));
        };
        let page = runtime
            .block_on(client.read_recording_page(recording_id, None, None, 10))
            .unwrap();
        let output: Vec<u8> = page
            .chunks
            .iter()
            .flat_map(|chunk| &chunk.frames)
            .filter_map(|frame| match &frame.kind {
                StoredRecordingFrameKind::Output(bytes) => Some(bytes.as_slice()),
                _ => None,
            })
            .flatten()
            .copied()
            .collect();
        assert_eq!(output, b"device-output");
    }

    #[test]
    fn serial_config_validation_rejects_invalid_parameters() {
        let mut config = valid_config();
        assert!(config.validate().is_ok());

        config.baud_rate = 0;
        assert_eq!(
            config.validate().unwrap_err().code,
            SerialErrorCode::InvalidParameters
        );

        config.baud_rate = 115_200;
        config.stop_bits = 3;
        assert_eq!(
            config.validate().unwrap_err().code,
            SerialErrorCode::InvalidParameters
        );
    }

    #[test]
    fn serial_recording_resumes_with_flow_control_and_reports_gaps_without_it() {
        let _pressure_guard = crate::recording_test_support::RECORDING_PRESSURE_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        use crate::recording_test_support::{AuditTestKeys, PausedFiles, read_finished};
        use oxideterm_audit::{
            AuditContext, AuditPolicy, AuditService, AuditSource, RecordingState,
            StoredRecordingFrameKind,
        };
        use std::sync::{atomic::AtomicBool, mpsc};
        let corpus = (0..600_000)
            .map(|i| format!("{i:08}:0123456789abcdef0123456789abcdef\r\n"))
            .collect::<String>();
        for flow in [SerialFlowControl::Hardware, SerialFlowControl::None] {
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
                .session("serial", "pressure-fixture");
            let mut session = test_serial_session();
            session.config.flow_control = flow;
            let sink = context.recording_sink();
            sink.resize(80, 24);
            if flow != SerialFlowControl::None {
                session.recording_pending =
                    Some(crate::recording_output::RecordingOutput::new(sink.clone()));
            }
            session.recording_sink = Some(sink);
            let mut port = FakeSerialPort::new(
                corpus
                    .as_bytes()
                    .chunks(8192)
                    .map(|bytes| FakeRead::Bytes(bytes.to_vec()))
                    .collect::<VecDeque<_>>(),
            );
            let (commands, command_rx) = async_channel::unbounded();
            let (worker_tx, worker_rx) = crate::backpressure::byte_bounded_channel(
                crate::backpressure::TRANSPORT_OUTPUT_BACKLOG_BYTES,
            );
            let config = session.config.clone();
            session.command_tx = commands;
            session.worker_rx = worker_rx;
            let stop = session.connecting.clone();
            let budget = session.input_budget.clone();
            session.worker_handle = Some(std::thread::spawn(move || {
                run_serial_worker_with_port(&mut port, &config, command_rx, worker_tx, stop, budget)
            }));
            let mut drained = 0;
            let mut paused = false;
            let deadline = Instant::now() + Duration::from_secs(30);
            loop {
                drained += session
                    .read_pending_with_budget(TerminalDrainBudget::normal())
                    .drained_bytes;
                paused |= waiting.try_recv().is_ok();
                if paused
                    && (drained == corpus.len()
                        || session
                            .recording_pending
                            .as_mut()
                            .is_some_and(|pending| !pending.flush()))
                {
                    break;
                }
                assert!(
                    Instant::now() < deadline,
                    "serial did not reach recording pressure"
                );
                std::thread::sleep(Duration::from_millis(1));
            }
            if flow == SerialFlowControl::Hardware {
                assert!(drained < corpus.len());
                assert_eq!(
                    session
                        .read_pending_with_budget(TerminalDrainBudget::normal())
                        .drained_bytes,
                    0
                );
            } else {
                assert_eq!(drained, corpus.len());
            }
            resume.send(()).unwrap();
            let deadline = Instant::now() + Duration::from_secs(30);
            while drained < corpus.len()
                || session
                    .recording_pending
                    .as_mut()
                    .is_some_and(|pending| !pending.flush())
            {
                drained += session
                    .read_pending_with_budget(TerminalDrainBudget::normal())
                    .drained_bytes;
                assert!(Instant::now() < deadline, "serial recording did not resume");
                std::thread::sleep(Duration::from_millis(1));
            }
            session.shutdown();
            let (state, frames) = read_finished(&runtime, &client);
            let mut output = Vec::new();
            let mut lost = 0;
            for frame in frames {
                match frame {
                    StoredRecordingFrameKind::Output(bytes) => output.extend_from_slice(&bytes),
                    StoredRecordingFrameKind::Gap {
                        lost_bytes: Some(bytes),
                    } => lost += bytes as usize,
                    StoredRecordingFrameKind::Gap { lost_bytes: None } => {
                        panic!("serial loss must remain accounted for")
                    }
                    _ => {}
                }
            }
            if flow == SerialFlowControl::Hardware {
                assert_eq!(state, RecordingState::Finished);
                assert_eq!(lost, 0);
                assert_eq!(output, corpus.as_bytes());
            } else {
                assert_eq!(state, RecordingState::Gaps);
                assert!(lost > 0);
                assert_eq!(output.len() + lost, corpus.len());
            }
        }
    }

    #[test]
    fn serial_duplicate_reservation_returns_port_busy() {
        let first = reserve_serial_port("/tmp/oxideterm-test-serial").unwrap();
        let error = reserve_serial_port("/tmp/oxideterm-test-serial").unwrap_err();

        assert_eq!(error.code, SerialErrorCode::PortBusy);
        first
            .owner
            .retiring
            .store(true, std::sync::atomic::Ordering::Release);
        let next = reserve_serial_port("/tmp/oxideterm-test-serial").unwrap();
        let release = next.previous.as_ref().unwrap();
        assert!(!release.is_cancelled());
        drop(first);
        assert!(release.is_cancelled());
        assert_eq!(
            reserve_serial_port("/tmp/oxideterm-test-serial")
                .unwrap_err()
                .code,
            SerialErrorCode::PortBusy
        );
    }

    #[test]
    fn failed_worker_releases_port_reservation() {
        let port_path = "/tmp/oxideterm-test-serial-failed-worker";
        let reservation = reserve_serial_port(port_path).unwrap();
        let normalized_port_path = reservation.normalized_port_path.clone();
        let mut session = test_serial_session();
        session.port_reservation = Some(Arc::new(reservation));

        let error = SerialError::new(
            SerialErrorCode::PortBusy,
            "fake serial busy",
            Some(port_path.to_string()),
            true,
        );
        let (worker_tx, worker_rx) = crate::backpressure::byte_bounded_channel(
            crate::backpressure::TRANSPORT_OUTPUT_BACKLOG_BYTES,
        );
        session.worker_rx = worker_rx;
        worker_tx
            .send_control(SerialWorkerEvent::Failed(error))
            .unwrap();
        session.read_pending();

        let second = reserve_serial_port(port_path).unwrap();
        assert_eq!(second.normalized_port_path, normalized_port_path);
    }

    #[test]
    fn windows_serial_normalization_collapses_device_namespace() {
        assert_eq!(normalize_windows_serial_port_path("COM10"), "COM10");
        assert_eq!(normalize_windows_serial_port_path("com10"), "COM10");
        assert_eq!(normalize_windows_serial_port_path("\\\\.\\COM10"), "COM10");
        assert_eq!(normalize_windows_serial_port_path("\\\\?\\com10"), "COM10");
        assert_eq!(normalize_windows_serial_port_path(" COM3 "), "COM3");
    }

    #[test]
    fn fake_serial_worker_lifecycle_writes_reads_and_reports_disconnect() {
        let config = valid_config();
        let mut port = FakeSerialPort::new(VecDeque::from([
            FakeRead::Bytes(vec![0x00, b'o', b'k']),
            FakeRead::Error(io::ErrorKind::UnexpectedEof),
        ]));
        let writes = port.writes.clone();
        let (command_tx, command_rx) = async_channel::unbounded();
        let (worker_tx, worker_rx) = crate::backpressure::byte_bounded_channel(
            crate::backpressure::TRANSPORT_OUTPUT_BACKLOG_BYTES,
        );

        command_tx
            .send_blocking(SerialCommand::Data(
                test_serial_session().input_budget.copy(b"at\r").unwrap(),
                false,
            ))
            .unwrap();
        run_serial_worker_with_port(
            &mut port,
            &config,
            command_rx,
            worker_tx,
            Default::default(),
            InputBudget::new(crate::activity::terminal_activity_channel().0),
        );

        assert_eq!(writes.lock().unwrap().as_slice(), &[b"at\r".to_vec()]);
        assert!(matches!(
            worker_rx.try_recv().unwrap().into_inner(),
            SerialWorkerEvent::Output(bytes) if bytes == [0x00, b'o', b'k']
        ));
        assert!(matches!(
            worker_rx.try_recv().unwrap().into_inner(),
            SerialWorkerEvent::Failed(error)
                if error.code == SerialErrorCode::DeviceDisconnected
        ));
    }

    #[test]
    fn fake_serial_worker_lifecycle_closes_without_reading_after_close_command() {
        let config = valid_config();
        let mut port =
            FakeSerialPort::new(VecDeque::from([FakeRead::Bytes(b"unexpected".to_vec())]));
        let (worker_tx, worker_rx) = crate::backpressure::byte_bounded_channel(
            crate::backpressure::TRANSPORT_OUTPUT_BACKLOG_BYTES,
        );

        let input = test_serial_session();
        let (command_tx, command_rx) = async_channel::bounded(1);
        command_tx
            .try_send(SerialCommand::Data(
                input.input_budget.copy(b"unsent").unwrap(),
                false,
            ))
            .unwrap();
        assert!(command_tx.is_full());
        let stop = tokio_util::sync::CancellationToken::new();
        stop.cancel();
        run_serial_worker_with_port(
            &mut port,
            &config,
            command_rx,
            worker_tx,
            stop,
            InputBudget::new(crate::activity::terminal_activity_channel().0),
        );
        assert!(port.writes.lock().unwrap().is_empty());

        assert!(matches!(
            worker_rx.try_recv().unwrap().into_inner(),
            SerialWorkerEvent::Closed
        ));
        assert!(worker_rx.try_recv().is_err());
    }

    #[cfg(unix)]
    #[test]
    fn serial_idle_device_accepts_input_and_cancels_a_pending_read() {
        let runtime = ssh_worker::standalone_runtime().unwrap();
        let (mut peer, mut device) = {
            let _enter = runtime.enter();
            tokio_serial::SerialStream::pair().unwrap()
        };
        let (commands, rx) = async_channel::bounded(2);
        let (output, events) = crate::backpressure::byte_bounded_channel(32);
        let stop = tokio_util::sync::CancellationToken::new();
        let cancelled = stop.clone();
        let budget = InputBudget::new(crate::activity::terminal_activity_channel().0);
        let worker_budget = budget.clone();
        let worker = std::thread::spawn(move || {
            run_serial_worker_with_port(
                &mut device,
                &valid_config(),
                rx,
                output,
                cancelled,
                worker_budget,
            )
        });
        runtime.block_on(async {
            tokio::time::timeout(Duration::from_secs(3), async {
                AsyncWriteExt::write_all(&mut peer, b"device")
                    .await
                    .unwrap();
                let mut incoming = Vec::new();
                while incoming.len() < 6 {
                    if let Ok(event) = events.try_recv() {
                        match event.into_inner() {
                            SerialWorkerEvent::Output(bytes) => incoming.extend(bytes),
                            other => panic!("unexpected serial event: {other:?}"),
                        }
                    } else {
                        tokio::time::sleep(Duration::from_millis(1)).await;
                    }
                }
                assert_eq!(incoming, b"device");
                commands
                    .try_send(SerialCommand::Data(budget.copy(b"host").unwrap(), false))
                    .unwrap();
                let mut response = [0; 4];
                AsyncReadExt::read_exact(&mut peer, &mut response)
                    .await
                    .unwrap();
                assert_eq!(&response, b"host");
                stop.cancel();
                while !worker.is_finished() {
                    tokio::time::sleep(Duration::from_millis(1)).await;
                }
            })
            .await
            .expect("serial read, write or close stalled");
        });
        worker.join().unwrap();
        assert!(matches!(
            events.try_recv().unwrap().into_inner(),
            SerialWorkerEvent::Closed
        ));
    }

    #[test]
    fn fake_serial_worker_applies_control_lines_and_break() {
        let config = valid_config();
        let mut port = FakeSerialPort::new(VecDeque::from([FakeRead::Bytes(vec![7; 8192])]));
        let controls = port.controls.clone();
        let reads = port.reads.clone();
        let (command_tx, command_rx) = async_channel::unbounded();
        let (worker_tx, worker_rx) = crate::backpressure::byte_bounded_channel(
            crate::backpressure::TRANSPORT_OUTPUT_BACKLOG_BYTES,
        );

        worker_tx
            .send_timeout(
                SerialWorkerEvent::Output(vec![
                    1;
                    crate::backpressure::TRANSPORT_OUTPUT_BACKLOG_BYTES
                ]),
                crate::backpressure::TRANSPORT_OUTPUT_BACKLOG_BYTES,
                Duration::from_secs(1),
            )
            .unwrap();
        let worker = std::thread::spawn(move || {
            run_serial_worker_with_port(
                &mut port,
                &config,
                command_rx,
                worker_tx,
                Default::default(),
                InputBudget::new(crate::activity::terminal_activity_channel().0),
            )
        });
        let deadline = Instant::now() + Duration::from_secs(3);
        while !reads.lock().unwrap().is_empty() {
            assert!(
                Instant::now() < deadline,
                "serial worker did not read its pending output"
            );
            std::thread::sleep(Duration::from_millis(1));
        }
        command_tx
            .send_blocking(SerialCommand::SetControlLine {
                line: SerialControlLine::DataTerminalReady,
                asserted: true,
            })
            .unwrap();
        command_tx
            .send_blocking(SerialCommand::SetControlLine {
                line: SerialControlLine::RequestToSend,
                asserted: false,
            })
            .unwrap();
        command_tx
            .send_blocking(SerialCommand::SendBreak(SerialBreakDuration::default()))
            .unwrap();
        command_tx.close();
        let deadline = Instant::now() + Duration::from_secs(3);
        while !worker.is_finished() {
            assert!(
                Instant::now() < deadline,
                "full serial output queue blocked controls/close"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
        worker.join().unwrap();

        assert_eq!(
            controls.lock().unwrap().as_slice(),
            &[
                FakeControlEvent::Line(SerialControlLine::DataTerminalReady, true),
                FakeControlEvent::Line(SerialControlLine::RequestToSend, false),
                FakeControlEvent::Break,
            ]
        );
        assert!(
            matches!(worker_rx.try_recv().unwrap().into_inner(), SerialWorkerEvent::Output(bytes) if bytes == vec![1; crate::backpressure::TRANSPORT_OUTPUT_BACKLOG_BYTES])
        );
        assert!(matches!(
            worker_rx.try_recv().unwrap().into_inner(),
            SerialWorkerEvent::Closed
        ));
    }

    #[test]
    fn serial_text_input_maps_line_endings() {
        assert_eq!(
            encode_text_line_endings(b"show\n", SerialLineEnding::CrLf),
            b"show\r\n"
        );
        assert_eq!(
            encode_text_line_endings(b"a\r\nb\r", SerialLineEnding::Lf),
            b"a\nb\n"
        );
        assert_eq!(
            encode_text_line_endings(b"a\n", SerialLineEnding::None),
            b"a\n"
        );
    }

    #[test]
    fn serial_output_line_endings_normalize_split_crlf_once() {
        let mut ingress = LineEndingIngress::default();

        assert_eq!(
            ingress.normalize(b"first\r", SerialLineEnding::CrLf),
            b"first\r\n"
        );
        assert_eq!(
            ingress.normalize(b"\nsecond\n", SerialLineEnding::CrLf),
            b"second\r\n"
        );
    }

    #[test]
    fn serial_hex_parser_accepts_whitespace_and_rejects_invalid_input() {
        assert_eq!(parse_serial_hex_input(b"48 65 6c 6c 6f").unwrap(), b"Hello");
        assert_eq!(parse_serial_hex_input(b"48656c6c6f").unwrap(), b"Hello");
        assert!(parse_serial_hex_input(b"4").is_err());
        assert!(parse_serial_hex_input(b"zz").is_err());
    }

    #[test]
    fn serial_hexdump_can_include_ascii_column() {
        let mut offset = 0;
        let dump = format_serial_hexdump(b"Hello", &mut offset, true);

        assert_eq!(offset, 5);
        let rendered = String::from_utf8(dump).unwrap();
        assert_eq!(
            rendered.split_whitespace().collect::<Vec<_>>(),
            ["00000000", "48", "65", "6c", "6c", "6f", "|Hello|"]
        );
    }

    #[test]
    fn serial_runtime_options_control_encoding_and_local_echo() {
        let mut session = test_serial_session();
        let (command_tx, command_rx) = async_channel::unbounded();
        session.command_tx = command_tx;
        session
            .set_serial_runtime_options(SerialRuntimeOptions {
                line_ending: SerialLineEnding::CrLf,
                output_line_ending: SerialLineEnding::None,
                display_mode: SerialDisplayMode::Mixed,
                send_mode: SerialSendMode::Hex,
                local_echo: true,
            })
            .unwrap();

        session.write_input(b"48 69").unwrap();

        assert!(matches!(
            command_rx.recv_blocking().unwrap(),
            SerialCommand::Data(bytes, _) if bytes.bytes.as_slice() == b"Hi"
        ));
        assert_eq!(
            session.serial_runtime_options().unwrap().send_mode,
            SerialSendMode::Hex
        );
        assert!(session.buffer_text().contains("48 69"));
        assert!(session.buffer_text().contains("|Hi|"));

        session.set_encoding(TerminalEncoding::Gbk);
        session
            .set_serial_runtime_options(SerialRuntimeOptions {
                send_mode: SerialSendMode::Text,
                display_mode: SerialDisplayMode::Text,
                local_echo: true,
                ..Default::default()
            })
            .unwrap();
        session.write_text("中文").unwrap();
        assert!(matches!(
            command_rx.recv_blocking().unwrap(),
            SerialCommand::Data(bytes, _) if bytes.bytes.as_slice() == [0xd6, 0xd0, 0xce, 0xc4]
        ));
        assert!(session.buffer_text().contains("中文"));

        // Even an unbounded fixture queue must retain the byte credit until delivery.
        session
            .write_protocol_bytes(&vec![
                0;
                crate::backpressure::TRANSPORT_OUTPUT_BACKLOG_BYTES
            ])
            .unwrap();
        let pending = command_rx.recv_blocking().unwrap();
        let error = session.write_text("unsent").unwrap_err();
        assert_eq!(
            error.downcast_ref::<io::Error>().unwrap().kind(),
            io::ErrorKind::WouldBlock
        );
        assert!(!session.buffer_text().contains("unsent"));
        drop(pending);
        session.write_protocol_bytes(b"ok").unwrap();
        assert!(matches!(
            command_rx.recv_blocking().unwrap(),
            SerialCommand::Data(bytes, _) if bytes.bytes.as_slice() == b"ok"
        ));
    }

    #[test]
    fn serial_local_echo_renders_through_receive_line_ending_transforms() {
        let mut session = test_serial_session();
        let (command_tx, command_rx) = async_channel::unbounded();
        session.command_tx = command_tx;
        session
            .set_serial_runtime_options(SerialRuntimeOptions {
                line_ending: SerialLineEnding::Cr,
                output_line_ending: SerialLineEnding::CrLf,
                local_echo: true,
                ..Default::default()
            })
            .unwrap();

        // Text send mode converts the typed LF to the send line ending (CR)
        // on the wire. The local echo must render through the receive
        // transforms, so the echoed CR becomes CRLF and each entry lands on
        // its own row instead of overwriting the previous one in place.
        session.write_input(b"first\n").unwrap();
        session.write_input(b"second\n").unwrap();

        assert!(matches!(
            command_rx.recv_blocking().unwrap(),
            SerialCommand::Data(bytes, _) if bytes.bytes.as_slice() == b"first\r"
        ));
        assert!(matches!(
            command_rx.recv_blocking().unwrap(),
            SerialCommand::Data(bytes, _) if bytes.bytes.as_slice() == b"second\r"
        ));
        let buffer = session.buffer_text();
        let lines: Vec<&str> = buffer.lines().filter(|line| !line.is_empty()).collect();
        assert_eq!(lines, ["first", "second"]);
    }

    #[test]
    fn plugin_local_display_ignores_receive_line_ending_setting() {
        let mut session = test_serial_session();
        session
            .set_serial_runtime_options(SerialRuntimeOptions {
                output_line_ending: SerialLineEnding::Lf,
                ..Default::default()
            })
            .unwrap();

        // Plugin writeLocal text is already CRLF-formatted; the receive
        // line-ending setting shapes device traffic and must not rewrite it
        // (LF collapse would staircase the panel rows).
        session.feed_local_display(b"first\r\nsecond\r\n");

        let snapshot = session.snapshot();
        assert_eq!(snapshot.lines[0].text().trim_end(), "first");
        assert_eq!(snapshot.lines[1].text().trim_end(), "second");
    }

    #[test]
    fn serial_shell_control_sequences_do_not_leak_into_prompt_text() {
        for terminator in ["\x07", "\x1b\\"] {
            let prompt = format!(
                "\x1b]133;D;0;aid=oxideterm{terminator}\x1b]7;file://Lechi/%72%6f%6f%74{terminator}\x1b]133;A;aid=oxideterm{terminator}root@Lechi:~# \x1b]133;B;aid=oxideterm{terminator}\r\n"
            );
            let output = prompt.repeat(2);
            for chunk_size in [1, 7, output.len()] {
                let mut session = test_serial_session();
                for chunk in output.as_bytes().chunks(chunk_size) {
                    session.feed_transport_output(chunk);
                }

                let snapshot = session.snapshot();
                for line in &snapshot.lines[..2] {
                    assert_eq!(line.text().trim_end(), "root@Lechi:~#");
                }
                let directories: Vec<_> = session
                    .pending_events
                    .iter()
                    .filter_map(|event| match event {
                        TerminalEvent::CwdChanged { cwd, host } => {
                            Some((cwd.as_str(), host.as_deref()))
                        }
                        _ => None,
                    })
                    .collect();
                assert_eq!(directories, [("/root", Some("Lechi")); 2]);
            }
        }
    }

    #[test]
    fn serial_boot_text_survives_unfinished_osc_noise() {
        for chunk_size in [1, 64] {
            let mut session = test_serial_session();

            for chunk in b"\x1b]boot-noise-without-terminator".chunks(chunk_size) {
                session.feed_transport_output(chunk);
            }
            session.feed_transport_output(b"I (30) boot: ESP-IDF v3.0.7 2nd stage bootloader\r\n");

            assert!(
                session
                    .buffer_text()
                    .contains("I (30) boot: ESP-IDF v3.0.7")
            );
        }
    }

    #[test]
    fn serial_preserves_split_csi_sequences() {
        use oxideterm_terminal_engine::{
            attributes::{Color, NamedColor},
            index::{Column, Line},
        };

        let mut session = test_serial_session();

        session.feed_transport_output(b"\x1b");
        session.feed_transport_output(b"[31mred\x1b[0m\r\nplain");

        let snapshot = session.snapshot();
        assert_eq!(snapshot.lines[0].text().trim_end(), "red");
        assert_eq!(snapshot.lines[1].text().trim_end(), "plain");
        let term = session.term.lock();
        for col in 0..3 {
            assert_eq!(
                term.grid()[Line(0)].cell(Column(col)).fg,
                Color::Named(NamedColor::Red)
            );
        }
        assert_eq!(
            term.grid()[Line(1)].cell(Column(0)).fg,
            Color::Named(NamedColor::Foreground)
        );
    }
}
