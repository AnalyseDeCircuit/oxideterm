const BLE_CONNECT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15);
/// Settle time before the worker's one bounded reconnect after a failed
/// subscribe: gives the previous session's in-flight `Device1.Disconnect` a
/// moment to land at bluetoothd before [`heal_dying_link`] checks whether
/// the link can safely be reopened.
const BLE_SUBSCRIBE_RETRY_DELAY: std::time::Duration = std::time::Duration::from_secs(1);
/// Budget for a `disconnect()` call. bluetoothd completes the teardown well
/// inside this window; a longer wait means the link is stuck and neither
/// session cleanup nor the self-heal may block on it.
const BLE_DISCONNECT_BUDGET: std::time::Duration = std::time::Duration::from_secs(2);
/// Discovery window for saved-profile opens, which start from a cold adapter.
const BLE_SAVED_PROFILE_SCAN_WINDOW: std::time::Duration = std::time::Duration::from_secs(5);
// Keep the original cadence when adapter events are unavailable. With events,
// probe once for late MTU negotiation, then only as a missed-event safeguard.
const BLE_LINK_CHECK_INTERVAL: Duration = Duration::from_secs(1);
const BLE_LINK_WATCHDOG: Duration = Duration::from_secs(10);
const BLE_WRITE_TIMEOUT: Duration = Duration::from_secs(15);
const BLE_ATT_HEADER_BYTES: usize = 3;

/// Configuration for a BLE GATT terminal session backed by btleplug.
///
/// The peripheral identity comes from the discovery flow; the service UUID
/// identifies which GATT service carries the notify/write channel used as
/// the terminal byte stream.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BleSessionConfig {
    /// Adapter to reopen when the session runs without a handed-over
    /// adapter guard. When a guard is supplied the worker uses the guard's
    /// adapter and never reads this value, so resolvers that keep a
    /// supplied guard record a placeholder 0 here.
    pub adapter_index: usize,
    pub device_id: oxideterm_ble::BlePeripheralId,
    pub service_uuid: uuid::Uuid,
    pub device_label: String,
    /// Advertised name from the discovery flow, kept separate from
    /// `device_label` (which falls back to the address) so the plugin sessions
    /// projection can report identity without re-deriving it.
    pub device_name: Option<String>,
    /// MAC address of the matched peripheral; identity-level metadata only.
    pub device_address: String,
    /// BLE carries the same raw byte stream as a serial console, so both
    /// transports share their send/display options.
    pub runtime_options: SerialRuntimeOptions,
    /// Preferred ATT MTU requested right after the link comes up; `None`
    /// keeps the platform-negotiated default.
    pub mtu: Option<u16>,
    /// When true (default) a `write-without-response` characteristic is
    /// preferred for lower latency. When false the acknowledged WRITE
    /// characteristic wins; devices without one still fall back to
    /// write-without-response because the OS rejects acknowledged writes on
    /// characteristics lacking the WRITE property.
    pub write_without_response: bool,
}

impl BleSessionConfig {
    pub fn endpoint_label(&self) -> String {
        self.device_label.clone()
    }
}

/// Property bits mirrored from the GATT specification so plugin host APIs can
/// inspect characteristics without importing btleplug.
pub const BLE_GATT_PROPERTY_READ: u8 = 0x02;
pub const BLE_GATT_PROPERTY_WRITE_WITHOUT_RESPONSE: u8 = 0x04;
pub const BLE_GATT_PROPERTY_WRITE: u8 = 0x08;
pub const BLE_GATT_PROPERTY_NOTIFY: u8 = 0x10;
pub const BLE_GATT_PROPERTY_INDICATE: u8 = 0x20;

/// One GATT characteristic as published by the session worker after service
/// discovery. Payload bytes never appear here: the table is metadata only.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BleGattCharacteristicInfo {
    pub uuid: uuid::Uuid,
    /// Bitmask of the `BLE_GATT_PROPERTY_*` flags.
    pub properties: u8,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BleGattServiceInfo {
    pub uuid: uuid::Uuid,
    pub characteristics: Vec<BleGattCharacteristicInfo>,
}

/// Error codes for plugin GATT host calls. Transport-level failures report
/// `NotConnected`; messages stay free of GATT payload content. `SessionNotFound`
/// and `InvalidEncoding` are produced by the host API resolution, not the worker.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BleGattError {
    SessionNotFound,
    NotConnected,
    UnsupportedCharacteristic,
    WriteTooLarge,
    InvalidEncoding,
    Timeout,
}

impl BleGattError {
    /// Stable snake_case codes matching the plugin host API conventions.
    pub fn code(&self) -> &'static str {
        match self {
            Self::SessionNotFound => "ble_session_not_found",
            Self::NotConnected => "ble_not_connected",
            Self::UnsupportedCharacteristic => "ble_unsupported_characteristic",
            Self::WriteTooLarge => "ble_write_too_large",
            Self::InvalidEncoding => "ble_invalid_encoding",
            Self::Timeout => "ble_timeout",
        }
    }
}

/// Worker-serialized GATT operations. Commands share the worker's select loop
/// with keyboard input so ATT transactions never overlap on the link.
pub enum BleGattCommand {
    Read {
        service_uuid: Option<uuid::Uuid>,
        characteristic_uuid: uuid::Uuid,
        response_tx: tokio::sync::oneshot::Sender<Result<Vec<u8>, BleGattError>>,
    },
    Write {
        service_uuid: Option<uuid::Uuid>,
        characteristic_uuid: uuid::Uuid,
        data: Vec<u8>,
        /// `None` follows the profile snapshot captured in the shared state.
        write_without_response: Option<bool>,
        response_tx: tokio::sync::oneshot::Sender<Result<(), BleGattError>>,
    },
    NotifySubscribe {
        service_uuid: Option<uuid::Uuid>,
        characteristic_uuid: uuid::Uuid,
        /// Bounded per-route queue; a full queue drops notifications instead
        /// of stalling the radio path.
        sender: tokio::sync::mpsc::Sender<Vec<u8>>,
        response_tx: tokio::sync::oneshot::Sender<Result<u64, BleGattError>>,
    },
    NotifyUnsubscribe {
        characteristic_uuid: uuid::Uuid,
        route_id: u64,
        response_tx: tokio::sync::oneshot::Sender<Result<(), BleGattError>>,
    },
}

/// One plugin notification route. The resolved service uuid is kept so the
/// CCCD toggle can find the live btleplug object without re-scanning services.
struct BleGattNotifyRoute {
    id: u64,
    sender: tokio::sync::mpsc::Sender<Vec<u8>>,
    service_uuid: uuid::Uuid,
}

type BleGattNotifyRoutes = std::collections::HashMap<uuid::Uuid, Vec<BleGattNotifyRoute>>;

enum BleGattCccdAction {
    Enable,
    Disable,
    None,
}

/// GATT metadata published by the worker after service discovery. The worker
/// is the only writer (once per link lifecycle); host callers read to validate
/// requests and to answer describe calls without touching the radio.
pub struct BleGattSharedState {
    default_service_uuid: uuid::Uuid,
    /// Profile snapshot so an omitted writeType follows the terminal's choice.
    write_without_response: bool,
    /// Identity of the matched peripheral; fixed at construction from the
    /// discovery flow and never refreshed afterwards.
    device_name: Option<String>,
    device_address: String,
    services: std::sync::OnceLock<Vec<BleGattServiceInfo>>,
    /// Zero means the MTU has not been negotiated yet.
    negotiated_mtu: std::sync::atomic::AtomicU16,
    connected: std::sync::atomic::AtomicBool,
    released: tokio_util::sync::CancellationToken,
}

impl BleGattSharedState {
    fn new(
        default_service_uuid: uuid::Uuid,
        write_without_response: bool,
        device_name: Option<String>,
        device_address: String,
    ) -> Self {
        Self {
            default_service_uuid,
            write_without_response,
            device_name,
            device_address,
            services: std::sync::OnceLock::new(),
            negotiated_mtu: std::sync::atomic::AtomicU16::new(0),
            connected: std::sync::atomic::AtomicBool::new(false),
            released: tokio_util::sync::CancellationToken::new(),
        }
    }

    // Publish only after the final subscription, including any link recovery.
    fn publish_services(&self, services: &std::collections::BTreeSet<btleplug::api::Service>) {
        let table = services
            .iter()
            .map(|service| BleGattServiceInfo {
                uuid: service.uuid,
                characteristics: service
                    .characteristics
                    .iter()
                    .map(|characteristic| BleGattCharacteristicInfo {
                        uuid: characteristic.uuid,
                        properties: char_prop_flags_to_properties(characteristic.properties),
                    })
                    .collect(),
            })
            .collect();
        let _ = self.services.set(table);
    }

    fn set_negotiated_mtu(&self, mtu: u16) {
        self.negotiated_mtu
            .store(mtu, std::sync::atomic::Ordering::Release);
    }

    pub fn default_service_uuid(&self) -> uuid::Uuid {
        self.default_service_uuid
    }

    /// Profile snapshot used when a plugin write omits `writeType`.
    pub fn write_without_response(&self) -> bool {
        self.write_without_response
    }

    pub fn device_name(&self) -> Option<String> {
        self.device_name.clone()
    }

    pub fn device_address(&self) -> String {
        self.device_address.clone()
    }

    fn service_table(&self) -> &[BleGattServiceInfo] {
        self.services.get().map(Vec::as_slice).unwrap_or_default()
    }

    pub fn services(&self) -> Vec<BleGattServiceInfo> {
        self.service_table().to_vec()
    }

    pub fn negotiated_mtu(&self) -> Option<u16> {
        match self
            .negotiated_mtu
            .load(std::sync::atomic::Ordering::Acquire)
        {
            0 => None,
            mtu => Some(mtu),
        }
    }

    pub fn connected(&self) -> bool {
        self.connected.load(std::sync::atomic::Ordering::Acquire)
    }
}

/// Command surface shared with the workspace so plugin host calls drive the
/// GATT data plane without touching the terminal byte stream. The session
/// worker owns the radio; a failed command send means the worker is gone and
/// the link is down.
#[derive(Clone)]
pub struct BleGattHandle {
    command_tx: tokio::sync::mpsc::Sender<BleGattCommand>,
    state: Arc<BleGattSharedState>,
}

impl BleGattHandle {
    fn new(
        command_tx: tokio::sync::mpsc::Sender<BleGattCommand>,
        state: Arc<BleGattSharedState>,
    ) -> Self {
        Self { command_tx, state }
    }

    pub async fn wait_for_release(&self) {
        self.state.released.cancelled().await;
    }

    pub fn shared_state(&self) -> &BleGattSharedState {
        &self.state
    }

    pub async fn read(
        &self,
        service_uuid: Option<uuid::Uuid>,
        characteristic_uuid: uuid::Uuid,
    ) -> Result<Vec<u8>, BleGattError> {
        let (response_tx, response_rx) = tokio::sync::oneshot::channel();
        self.command_tx
            .send(BleGattCommand::Read {
                service_uuid,
                characteristic_uuid,
                response_tx,
            })
            .await
            .map_err(|_| BleGattError::NotConnected)?;
        response_rx.await.map_err(|_| BleGattError::NotConnected)?
    }

    pub async fn write(
        &self,
        service_uuid: Option<uuid::Uuid>,
        characteristic_uuid: uuid::Uuid,
        data: Vec<u8>,
        write_without_response: Option<bool>,
    ) -> Result<(), BleGattError> {
        let (response_tx, response_rx) = tokio::sync::oneshot::channel();
        self.command_tx
            .send(BleGattCommand::Write {
                service_uuid,
                characteristic_uuid,
                data,
                write_without_response,
                response_tx,
            })
            .await
            .map_err(|_| BleGattError::NotConnected)?;
        response_rx.await.map_err(|_| BleGattError::NotConnected)?
    }

    /// Registers a notification route and returns its id for later removal.
    /// Device-side CCCD enablement is reference counted inside the worker.
    pub async fn notify_subscribe(
        &self,
        service_uuid: Option<uuid::Uuid>,
        characteristic_uuid: uuid::Uuid,
        sender: tokio::sync::mpsc::Sender<Vec<u8>>,
    ) -> Result<u64, BleGattError> {
        let (response_tx, response_rx) = tokio::sync::oneshot::channel();
        self.command_tx
            .send(BleGattCommand::NotifySubscribe {
                service_uuid,
                characteristic_uuid,
                sender,
                response_tx,
            })
            .await
            .map_err(|_| BleGattError::NotConnected)?;
        response_rx.await.map_err(|_| BleGattError::NotConnected)?
    }

    pub async fn notify_unsubscribe(
        &self,
        characteristic_uuid: uuid::Uuid,
        route_id: u64,
    ) -> Result<(), BleGattError> {
        let (response_tx, response_rx) = tokio::sync::oneshot::channel();
        self.command_tx
            .send(BleGattCommand::NotifyUnsubscribe {
                characteristic_uuid,
                route_id,
                response_tx,
            })
            .await
            .map_err(|_| BleGattError::NotConnected)?;
        response_rx.await.map_err(|_| BleGattError::NotConnected)?
    }
}

/// Mirrors btleplug property flags onto the plugin-facing bitmask. Only the
/// properties the host API reasons about are projected.
fn char_prop_flags_to_properties(flags: btleplug::api::CharPropFlags) -> u8 {
    let mut properties = 0u8;
    let mut project = |flag: btleplug::api::CharPropFlags, property: u8| {
        if flags.contains(flag) {
            properties |= property;
        }
    };
    project(btleplug::api::CharPropFlags::READ, BLE_GATT_PROPERTY_READ);
    project(
        btleplug::api::CharPropFlags::WRITE_WITHOUT_RESPONSE,
        BLE_GATT_PROPERTY_WRITE_WITHOUT_RESPONSE,
    );
    project(btleplug::api::CharPropFlags::WRITE, BLE_GATT_PROPERTY_WRITE);
    project(
        btleplug::api::CharPropFlags::NOTIFY,
        BLE_GATT_PROPERTY_NOTIFY,
    );
    project(
        btleplug::api::CharPropFlags::INDICATE,
        BLE_GATT_PROPERTY_INDICATE,
    );
    properties
}

/// Resolves a characteristic against the published table. An omitted
/// `service_uuid` restricts the search to the session's configured service,
/// matching how every other session path resolves roles.
fn find_gatt_characteristic(
    services: &[BleGattServiceInfo],
    service_uuid: Option<uuid::Uuid>,
    default_service_uuid: uuid::Uuid,
    characteristic_uuid: uuid::Uuid,
) -> Option<(uuid::Uuid, u8)> {
    let service_uuid = service_uuid.unwrap_or(default_service_uuid);
    services
        .iter()
        .find(|service| service.uuid == service_uuid)
        .and_then(|service| {
            service
                .characteristics
                .iter()
                .find(|characteristic| characteristic.uuid == characteristic_uuid)
                .map(|characteristic| (service_uuid, characteristic.properties))
        })
}

/// Largest single-ATT-write payload the current link accepts. Plugin writes
/// are never auto-chunked so frame boundaries stay in plugin hands.
fn gatt_write_budget(negotiated_mtu: u16) -> usize {
    (negotiated_mtu as usize).saturating_sub(BLE_ATT_HEADER_BYTES)
}

/// Decides the device-side CCCD transition for a route-count change. The
/// terminal's own notify characteristic keeps its subscription for the whole
/// session lifetime, so its CCCD is never toggled here.
fn gatt_cccd_action(
    characteristic_uuid: uuid::Uuid,
    terminal_notify_uuid: uuid::Uuid,
    routes_before: usize,
    routes_after: usize,
) -> BleGattCccdAction {
    if characteristic_uuid == terminal_notify_uuid {
        return BleGattCccdAction::None;
    }
    match (routes_before, routes_after) {
        (0, n) if n > 0 => BleGattCccdAction::Enable,
        (n, 0) if n > 0 => BleGattCccdAction::Disable,
        _ => BleGattCccdAction::None,
    }
}

/// Fans a notification payload out to every subscribed route. Bounded route
/// queues drop on overflow: stalling the radio path or the terminal stream
/// for a slow plugin is never acceptable.
fn dispatch_gatt_notification(
    routes: &BleGattNotifyRoutes,
    service: uuid::Uuid,
    uuid: uuid::Uuid,
    data: &[u8],
) {
    if let Some(entries) = routes.get(&uuid) {
        for route in entries.iter().filter(|entry| entry.service_uuid == service) {
            if let Ok(slot) = route.sender.try_reserve() {
                slot.send(data.to_vec());
            }
        }
    }
}

pub struct BleSession {
    audit: Option<oxideterm_audit::AuditContext>,
    recording_sink: Option<oxideterm_audit::RecordingSink>,
    recording_pending: Option<crate::recording_output::RecordingOutput>,
    connect_audit: Option<oxideterm_audit::AuditOperation>,
    connected: bool,
    config: BleSessionConfig,
    term: Arc<FairMutex<Term<LocalEventListener>>>,
    event_rx: LocalEventReceiver,
    worker_rx: crate::backpressure::ByteBoundedReceiver<BleWorkerEvent>,
    pending_events: Vec<TerminalEvent>,
    resize: TerminalResize,
    lifecycle: TerminalLifecycle,
    input_budget: Arc<InputBudget>,
    command_tx: tokio::sync::mpsc::Sender<TransportInput>,
    /// Absent only if the shared transport runtime failed to start.
    gatt: Option<BleGattHandle>,
    /// Closes the worker outside the bounded data channel: a stalled device
    /// write can fill that channel, and a close silently dropped there would
    /// leak the notify registration and the physical link.
    close_token: tokio_util::sync::CancellationToken,
    title: Option<String>,
    engine: TerminalEngine,
    graphics: TerminalGraphicsState,
    palette: TerminalPalette,
    output_queue: VecDeque<crate::backpressure::ByteBoundedItem<BleWorkerEvent>>,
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
    runtime_options: SerialRuntimeOptions,
    hexdump_offset: u64,
    /// ATT MTU currently negotiated with the peripheral; updated from worker events.
    negotiated_mtu: Option<u16>,
    /// Frozen at session creation; worker-failure sentences rendered inside
    /// this terminal keep the locale of the moment it was opened.
    i18n: oxideterm_i18n::I18n,
}

#[derive(Debug)]
enum BleWorkerEvent {
    Connected,
    /// ATT MTU negotiated by the OS/device; may arrive late on platforms that
    /// update the value after `subscribe` returns (macOS CoreBluetooth).
    NegotiatedMtu(u16),
    Output(Vec<u8>),
    Failed(String),
    Closed,
}

impl BleSession {
    pub fn new(
        config: BleSessionConfig,
        adapter_guard: Option<oxideterm_ble::BleAdapterGuard>,
        resolved_link: Option<BleResolvedLink>,
        audit: Option<oxideterm_audit::AuditContext>,
        cols: usize,
        rows: usize,
        graphics_options: GraphicsOptions,
        encoding: TerminalEncoding,
        scrollback_lines: usize,
        i18n: oxideterm_i18n::I18n,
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
        let input_activity = listener.activity_sender();
        let (worker_tx, worker_rx) = crate::backpressure::byte_bounded_channel_with_activity(
            crate::backpressure::TRANSPORT_OUTPUT_BACKLOG_BYTES,
            listener.activity_sender(),
        );
        let input_budget = InputBudget::new(input_activity);
        let (command_tx, command_rx) = tokio::sync::mpsc::channel(256);
        // Bounded like the keyboard channel: host calls serialize through the
        // worker select loop, and backpressure belongs to the caller's timeout.
        let (gatt_tx, gatt_rx) = tokio::sync::mpsc::channel(16);
        let gatt_state = Arc::new(BleGattSharedState::new(
            config.service_uuid,
            config.write_without_response,
            config.device_name.clone(),
            config.device_address.clone(),
        ));
        let close_token = tokio_util::sync::CancellationToken::new();
        let term_config = interactive_terminal_config(scrollback_lines);
        let term = Arc::new(FairMutex::new(Term::new(term_config, &size, listener)));
        let connect_audit = Some(oxideterm_audit::AuditOperation::in_context(
            audit.as_ref(),
            oxideterm_audit::AuditCategory::Connection,
            "ble_connect",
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

        let runtime = ssh_worker::standalone_runtime();
        if let Some(runtime) = runtime.as_ref() {
            let worker_config = config.clone();
            let released = gatt_state.released.clone().drop_guard();
            let job = run_ble_worker(
                worker_config,
                adapter_guard,
                resolved_link,
                command_rx,
                gatt_rx,
                gatt_state.clone(),
                worker_tx,
                input_budget.clone(),
                close_token.clone(),
                i18n.clone(),
            );
            spawn_ble_worker(runtime, released, job);
        } else {
            let _ = worker_tx.send_control(BleWorkerEvent::Failed(
                i18n.t("terminal.ble.runtime_init_failed"),
            ));
        }

        let gatt = runtime
            .as_ref()
            .map(|_| BleGattHandle::new(gatt_tx.clone(), gatt_state.clone()));
        let runtime_options = config.runtime_options;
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
            input_budget,
            command_tx,
            gatt,
            close_token,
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
            encoding_detector: EncodingMismatchDetector::new(encoding),
            modem_consumer: ModemConsumer::with_wake(Arc::new(move || modem_activity.notify())),
            shell_integration: TerminalShellIntegration::default(),
            serial_console_ingress: SerialConsoleIngress::default(),
            line_ending_ingress: LineEndingIngress::default(),
            runtime_options,
            hexdump_offset: 0,
            negotiated_mtu: None,
            i18n,
        }
    }

    fn title_text(&self) -> String {
        format!("BLE {}", self.config.endpoint_label())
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
                    "ble_disconnect",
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
            if let BleWorkerEvent::Output(bytes) = event.value()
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
                    BleWorkerEvent::Failed(_) | BleWorkerEvent::Closed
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
                BleWorkerEvent::Connected => {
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
                BleWorkerEvent::NegotiatedMtu(mtu) => {
                    if self.negotiated_mtu != Some(mtu) {
                        self.negotiated_mtu = Some(mtu);
                        report.events_drained += 1;
                        report.mark_changed();
                    }
                }
                BleWorkerEvent::Output(bytes) => {
                    report.events_drained += 1;
                    let processing_started = budget.collect_performance_metrics.then(Instant::now);
                    self.feed_transport_output(&bytes);
                    report.record_data_chunk(
                        bytes.len(),
                        processing_started.map_or(Duration::ZERO, |started| started.elapsed()),
                    );
                    report.mark_changed();
                }
                BleWorkerEvent::Failed(error) => {
                    if let Some(sink) = &self.recording_sink {
                        sink.interrupt();
                    }
                    self.audit_exit(oxideterm_audit::AuditOutcome::Failed);
                    self.lifecycle = TerminalLifecycle::Exited(None);
                    self.feed_utf8_terminal_output(
                        format!(
                            "\r\n{}\r\n",
                            self.i18n
                                .t_with("terminal.ble.connection_failed", &[("error", &error)])
                        )
                        .as_bytes(),
                    );
                    self.pending_events.push(TerminalEvent::ChildExited(None));
                    report.events_drained += 1;
                    report.mark_changed();
                    break;
                }
                BleWorkerEvent::Closed => {
                    if self.lifecycle.is_running() {
                        if let Some(sink) = &self.recording_sink {
                            sink.interrupt();
                        }
                        self.audit_exit(oxideterm_audit::AuditOutcome::Interrupted);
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

    fn process_terminal_output<'a>(&self, bytes: &'a [u8]) -> std::borrow::Cow<'a, [u8]> {
        apply_terminal_output_processor(&self.output_processor, bytes)
    }

    fn queue_modem_write(&mut self, transfer: &ModemTransfer, bytes: &[u8]) -> Result<()> {
        self.send_data(bytes, Some(transfer))
    }

    fn send_data(&self, bytes: &[u8], transfer: Option<&ModemTransfer>) -> Result<()> {
        use tokio::sync::mpsc::error::TrySendError;
        let slot = self
            .command_tx
            .try_reserve()
            .or_else(|_| {
                self.input_budget.wait_for_slot();
                self.command_tx.try_reserve()
            })
            .map_err(|error| {
                std::io::Error::from(match error {
                    TrySendError::Full(_) => std::io::ErrorKind::WouldBlock,
                    TrySendError::Closed(_) => std::io::ErrorKind::BrokenPipe,
                })
            })?;
        let mut input = self.input_budget.copy(bytes)?;
        if let Some(transfer) = transfer {
            input.track(transfer);
        }
        slot.send(input);
        Ok(())
    }
}

impl Drop for BleSession {
    fn drop(&mut self) {
        // Cancellation is per link; other transports share the executor.
        self.shutdown();
    }
}

impl TerminalSessionBackend for BleSession {
    raw_stream_backend_methods!();
    fn kind(&self) -> TerminalSessionKind {
        TerminalSessionKind::Ble
    }

    fn ble_connection_status(&self) -> Option<BleConnectionStatus> {
        // The worker's lifecycle owns link loss: a failed or closed worker
        // releases the subscription and the physical link, so the session can
        // never return to a live state. `connected` only separates the
        // pre-connect phase from a subscribed stream.
        Some(if !self.lifecycle.is_running() {
            BleConnectionStatus::Disconnected
        } else if self.connected {
            BleConnectionStatus::Connected
        } else {
            BleConnectionStatus::Connecting
        })
    }

    fn ble_negotiated_mtu(&self) -> Option<u16> {
        self.negotiated_mtu
    }

    fn ble_gatt_handle(&self) -> Option<BleGattHandle> {
        self.gatt.clone()
    }

    fn write_protocol_bytes(&mut self, bytes: &[u8]) -> Result<()> {
        if self.lifecycle.is_running() && !bytes.is_empty() {
            self.send_data(bytes, None)?;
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
            self.serial_console_ingress = SerialConsoleIngress::default();
        }
        self.runtime_options = options;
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
        Ok(())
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
                    "ble_disconnect",
                    None,
                    oxideterm_audit::AuditOutcome::CancelRequested,
                    oxideterm_audit::AuditEvidence::Dispatch,
                    oxideterm_audit::AuditAuthorization::NotRequired,
                );
            }
            self.connected = false;
        }
        // Shutdown bypasses the input queue; the worker owns its cleanup ticket.
        self.close_token.cancel();
        self.lifecycle = TerminalLifecycle::Closed;
    }
}

fn spawn_ble_worker(
    runtime: &Runtime,
    released: tokio_util::sync::DropGuard,
    job: impl std::future::Future<Output = ()> + Send + 'static,
) {
    let ticket = oxideterm_workspace::shutdown::register();
    runtime.spawn(async move {
        let _ticket = ticket;
        job.await;
        drop(released);
    });
}

/// Selects the notify and write characteristics for the BLE terminal channel.
///
/// Prefers NOTIFY over INDICATE. The write side follows
/// `prefer_write_without_response`: checked (default) picks the
/// `write-without-response` characteristic to minimize round-trip latency,
/// unchecked picks the acknowledged WRITE characteristic. The respective
/// fallback keeps the channel usable on devices that expose only one of the
/// two properties.
fn select_channel_characteristics(
    characteristics: &std::collections::BTreeSet<btleplug::api::Characteristic>,
    prefer_write_without_response: bool,
) -> Option<(
    &btleplug::api::Characteristic,
    &btleplug::api::Characteristic,
    btleplug::api::WriteType,
)> {
    let mut notify_char = None;
    let mut wwr_char = None;
    let mut write_char = None;
    for characteristic in characteristics {
        let props = characteristic.properties;
        if props.contains(btleplug::api::CharPropFlags::NOTIFY) && notify_char.is_none() {
            notify_char = Some(characteristic);
        }
        if props.contains(btleplug::api::CharPropFlags::WRITE_WITHOUT_RESPONSE) {
            wwr_char = Some(characteristic);
        }
        if props.contains(btleplug::api::CharPropFlags::WRITE) && write_char.is_none() {
            write_char = Some(characteristic);
        }
    }
    // The write type follows the characteristic that actually won: the OS
    // rejects acknowledged writes on characteristics lacking the WRITE
    // property and vice versa.
    let (write_char, write_type) = if prefer_write_without_response {
        match wwr_char {
            Some(characteristic) => (
                Some(characteristic),
                btleplug::api::WriteType::WithoutResponse,
            ),
            None => (write_char, btleplug::api::WriteType::WithResponse),
        }
    } else {
        match write_char {
            Some(characteristic) => (Some(characteristic), btleplug::api::WriteType::WithResponse),
            None => (wwr_char, btleplug::api::WriteType::WithoutResponse),
        }
    };
    match (notify_char, write_char) {
        (Some(notify), Some(write)) => Some((notify, write, write_type)),
        _ => None,
    }
}

/// Splits a payload into ATT-sized chunks so a long terminal write does not
/// exceed the negotiated link-layer payload.
async fn write_with_mtu(
    peripheral: &btleplug::platform::Peripheral,
    characteristic: &btleplug::api::Characteristic,
    bytes: &[u8],
    write_type: btleplug::api::WriteType,
    config_mtu: Option<u16>,
) -> Result<(), btleplug::Error> {
    use btleplug::api::Peripheral as _;
    // The OS negotiates the ATT MTU; a configured value only caps it so
    // transfers can be throttled for devices that misbehave at larger sizes.
    let negotiated = peripheral.mtu();
    let mtu = config_mtu
        .map(|configured| configured.min(negotiated))
        .unwrap_or(negotiated) as usize;
    let max_chunk = mtu.saturating_sub(BLE_ATT_HEADER_BYTES).max(1);
    for (index, chunk) in bytes.chunks(max_chunk).enumerate() {
        // A platform write may never complete. Never replay an ambiguous write.
        tokio::time::timeout(
            BLE_WRITE_TIMEOUT,
            peripheral.write(characteristic, chunk, write_type),
        )
        .await
        .map_err(|_| btleplug::Error::TimedOut(BLE_WRITE_TIMEOUT))??;
        if index % 8 == 7 {
            tokio::task::yield_now().await;
        }
    }
    Ok(())
}

/// Looks up the live btleplug characteristic object for a radio operation.
fn find_btleplug_characteristic(
    services: &std::collections::BTreeSet<btleplug::api::Service>,
    service_uuid: uuid::Uuid,
    characteristic_uuid: uuid::Uuid,
) -> Option<btleplug::api::Characteristic> {
    services
        .iter()
        .find(|service| service.uuid == service_uuid)
        .and_then(|service| {
            service
                .characteristics
                .iter()
                .find(|characteristic| characteristic.uuid == characteristic_uuid)
                .cloned()
        })
}

async fn wait_gatt_operation<T>(
    response: &mut tokio::sync::oneshot::Sender<Result<T, BleGattError>>,
    operation: impl std::future::Future<Output = Result<T, BleGattError>>,
) -> Option<Result<T, BleGattError>> {
    // A host timeout drops the receiver. Retire its queued/in-flight work so
    // the session can resume notifications, input, and link checks.
    tokio::select! {
        biased;
        _ = response.closed() => None,
        result = operation => Some(result),
    }
}

fn gatt_notification_is_unambiguous(
    services: &[BleGattServiceInfo],
    characteristic: uuid::Uuid,
) -> bool {
    services
        .iter()
        .flat_map(|service| &service.characteristics)
        .filter(|entry| entry.uuid == characteristic)
        .count()
        == 1
}

/// Validates the discovered GATT surface before issuing platform operations.
async fn execute_gatt_command(
    peripheral: &btleplug::platform::Peripheral,
    services: &std::collections::BTreeSet<btleplug::api::Service>,
    state: &BleGattSharedState,
    routes: &std::sync::Mutex<BleGattNotifyRoutes>,
    terminal_notify_uuid: uuid::Uuid,
    next_route_id: &mut u64,
    command: BleGattCommand,
) {
    use btleplug::api::Peripheral as _;
    match command {
        BleGattCommand::Read {
            service_uuid,
            characteristic_uuid,
            mut response_tx,
        } => {
            let operation = async {
                let table = state.service_table();
                let (service_uuid, properties) = find_gatt_characteristic(
                    table,
                    service_uuid,
                    state.default_service_uuid(),
                    characteristic_uuid,
                )
                .ok_or(BleGattError::UnsupportedCharacteristic)?;
                if properties & BLE_GATT_PROPERTY_READ == 0 {
                    return Err(BleGattError::UnsupportedCharacteristic);
                }
                let characteristic =
                    find_btleplug_characteristic(services, service_uuid, characteristic_uuid)
                        .ok_or(BleGattError::UnsupportedCharacteristic)?;
                peripheral
                    .read(&characteristic)
                    .await
                    .map_err(|_| BleGattError::NotConnected)
            };
            if let Some(outcome) = wait_gatt_operation(&mut response_tx, operation).await {
                let _ = response_tx.send(outcome);
            }
        }
        BleGattCommand::Write {
            service_uuid,
            characteristic_uuid,
            data,
            write_without_response,
            mut response_tx,
        } => {
            let write_without_response =
                write_without_response.unwrap_or_else(|| state.write_without_response());
            let operation = async {
                let table = state.service_table();
                let (service_uuid, properties) = find_gatt_characteristic(
                    table,
                    service_uuid,
                    state.default_service_uuid(),
                    characteristic_uuid,
                )
                .ok_or(BleGattError::UnsupportedCharacteristic)?;
                let required = if write_without_response {
                    BLE_GATT_PROPERTY_WRITE_WITHOUT_RESPONSE
                } else {
                    BLE_GATT_PROPERTY_WRITE
                };
                if properties & required == 0 {
                    return Err(BleGattError::UnsupportedCharacteristic);
                }
                let characteristic =
                    find_btleplug_characteristic(services, service_uuid, characteristic_uuid)
                        .ok_or(BleGattError::UnsupportedCharacteristic)?;
                // No auto-chunking: frame boundaries belong to the plugin, and
                // a silent split would corrupt register-style writes.
                if data.len() > gatt_write_budget(peripheral.mtu()) {
                    return Err(BleGattError::WriteTooLarge);
                }
                let write_type = if write_without_response {
                    btleplug::api::WriteType::WithoutResponse
                } else {
                    btleplug::api::WriteType::WithResponse
                };
                peripheral
                    .write(&characteristic, &data, write_type)
                    .await
                    .map_err(|_| BleGattError::NotConnected)
            };
            if let Some(outcome) = wait_gatt_operation(&mut response_tx, operation).await {
                let _ = response_tx.send(outcome);
            }
        }
        BleGattCommand::NotifySubscribe {
            service_uuid,
            characteristic_uuid,
            sender,
            response_tx,
        } => {
            let outcome = async {
                let table = state.service_table();
                // Plugin subscriptions are keyed by characteristic UUID.
                // Reject collisions rather than attribute data to the wrong service.
                if !gatt_notification_is_unambiguous(table, characteristic_uuid) {
                    return Err(BleGattError::UnsupportedCharacteristic);
                }
                let (service_uuid, properties) = find_gatt_characteristic(
                    table,
                    service_uuid,
                    state.default_service_uuid(),
                    characteristic_uuid,
                )
                .ok_or(BleGattError::UnsupportedCharacteristic)?;
                if properties & (BLE_GATT_PROPERTY_NOTIFY | BLE_GATT_PROPERTY_INDICATE) == 0 {
                    return Err(BleGattError::UnsupportedCharacteristic);
                }
                // Install the route before enabling notifications: the peripheral
                // may send its first value while subscribe is still pending.
                let characteristic =
                    find_btleplug_characteristic(services, service_uuid, characteristic_uuid)
                        .ok_or(BleGattError::UnsupportedCharacteristic)?;
                let route_id = *next_route_id;
                *next_route_id += 1;
                let enable = {
                    let mut routes = routes.lock().expect("BLE notification routes");
                    let entries = routes.entry(characteristic_uuid).or_default();
                    let enable = entries.is_empty() && characteristic_uuid != terminal_notify_uuid;
                    entries.push(BleGattNotifyRoute {
                        id: route_id,
                        sender,
                        service_uuid,
                    });
                    enable
                };
                if enable {
                    let result = tokio::time::timeout(
                        Duration::from_secs(5),
                        peripheral.subscribe(&characteristic),
                    )
                    .await
                    .map_err(|_| BleGattError::Timeout)
                    .and_then(|r| r.map_err(|_| BleGattError::NotConnected));
                    if let Err(error) = result {
                        // Only the serialized command loop mutates the routes.
                        routes
                            .lock()
                            .expect("BLE notification routes")
                            .remove(&characteristic_uuid);
                        return Err(error);
                    }
                }
                Ok(route_id)
            }
            .await;
            let _ = response_tx.send(outcome);
        }
        BleGattCommand::NotifyUnsubscribe {
            characteristic_uuid,
            route_id,
            response_tx,
        } => {
            let outcome = async {
                let (removed, action) = {
                    let mut routes = routes.lock().expect("BLE notification routes");
                    let Some(entries) = routes.get_mut(&characteristic_uuid) else {
                        return Ok(());
                    };
                    let Some(index) = entries.iter().position(|route| route.id == route_id) else {
                        return Ok(());
                    };
                    let removed = entries.remove(index);
                    let count = entries.len();
                    if count == 0 {
                        routes.remove(&characteristic_uuid);
                    }
                    (
                        removed,
                        gatt_cccd_action(
                            characteristic_uuid,
                            terminal_notify_uuid,
                            count + 1,
                            count,
                        ),
                    )
                };
                if let BleGattCccdAction::Disable = action {
                    if let Some(characteristic) = find_btleplug_characteristic(
                        services,
                        removed.service_uuid,
                        characteristic_uuid,
                    ) {
                        // Bounded like the shutdown cleanup: a stalled
                        // unsubscribe must not freeze the select loop, and
                        // losing the CCCD toggle is acceptable because the
                        // route is already gone from the fan-out table.
                        let _ = tokio::time::timeout(
                            Duration::from_millis(500),
                            peripheral.unsubscribe(&characteristic),
                        )
                        .await;
                    }
                }
                Ok(())
            }
            .await;
            let _ = response_tx.send(outcome);
        }
    }
}

/// Progress milestones reported while resolving a saved BLE profile.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BleResolveStage {
    OpeningAdapter,
    /// Connecting from platform caches without a discovery window; the scan
    /// stages below only run when this fast path misses.
    DirectConnect,
    Scanning,
    Matching,
    VerifyingService,
    Ready,
}

/// Failure reasons reported by the BLE resolver. Variants keep the btleplug
/// error text for logs and diagnostics while letting the UI layer localize
/// the human-facing sentence per variant instead of parsing an English blob.
#[derive(Clone, Debug)]
pub enum BleResolveError {
    Cancelled,
    NoAdapters,
    AdapterOpen(String),
    /// The adapter's discovery window could not be read (guard reuse path).
    DeviceEnumeration(String),
    Scan(String),
    /// No in-range device matched the profile clues; the payload is the
    /// identity clue (MAC or advertised name) used for matching.
    NoDeviceMatched {
        identity: String,
    },
    AmbiguousDevice {
        identity: String,
    },
    /// Another session (or in-flight open) in this process already owns the
    /// matched device; the payload is the device label to show the user.
    DeviceBusy {
        device: String,
    },
    Connect(String),
    ServiceDiscovery(String),
    /// The matched device does not advertise the profile's target service.
    ServiceMismatch {
        service_uuid: String,
    },
    /// The cache-based direct connect could not be completed: the cached
    /// lookup, its recovery window, or the link retry after recovery failed
    /// at the radio level. A device that never appears in the recovery
    /// window is reported as `NoDeviceMatched` instead.
    DirectConnectUnavailable {
        identity: String,
        reason: String,
    },
    /// The profile's service UUID does not parse, so the resolve never starts.
    InvalidServiceUuid {
        service_uuid: String,
    },
    /// The local pre-connect gate failed before any adapter work started.
    PreConnectCommand(crate::local_command::LocalCommandFailure),
}

impl std::fmt::Display for BleResolveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Cancelled => write!(f, "BLE connection cancelled"),
            Self::NoAdapters => write!(f, "no Bluetooth adapters available"),
            Self::AdapterOpen(error) => write!(f, "BLE adapter open failed: {error}"),
            Self::DeviceEnumeration(error) => {
                write!(f, "BLE device enumeration failed: {error}")
            }
            Self::Scan(error) => write!(f, "BLE scan failed: {error}"),
            Self::NoDeviceMatched { identity } => {
                write!(f, "no BLE device in range matched the profile ({identity})")
            }
            Self::AmbiguousDevice { identity } => write!(
                f,
                "multiple BLE devices matched ({identity}); select the device explicitly"
            ),
            Self::DeviceBusy { device } => {
                write!(f, "BLE device is already open ({device})")
            }
            Self::Connect(error) => write!(f, "BLE connect failed: {error}"),
            Self::ServiceDiscovery(error) => write!(f, "service discovery failed: {error}"),
            Self::ServiceMismatch { service_uuid } => write!(
                f,
                "device matched but does not advertise the target service {service_uuid}"
            ),
            Self::DirectConnectUnavailable { identity, reason } => {
                write!(f, "direct connect to {identity} failed: {reason}")
            }
            Self::InvalidServiceUuid { service_uuid } => {
                write!(f, "invalid service UUID: {service_uuid}")
            }
            Self::PreConnectCommand(failure) => write!(
                f,
                "{}",
                crate::local_command::pre_connect_failure_message(None, *failure)
            ),
        }
    }
}

/// Process-wide lease on one BLE peripheral, mirroring the serial port
/// reservation in [`crate::session::serial`]: the session manager must not
/// stack a second terminal (or issue a second connect) for a device this
/// process already owns. The key is the device identity normalized by
/// [`ble_reservation_key`]; the registry stores the human-facing label.
#[derive(Debug)]
struct BleDeviceReservation {
    key: String,
}

impl Drop for BleDeviceReservation {
    fn drop(&mut self) {
        ble_device_owners()
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .remove(&self.key);
    }
}

fn ble_device_owners() -> &'static std::sync::Mutex<std::collections::HashMap<String, String>> {
    static OWNERS: std::sync::OnceLock<
        std::sync::Mutex<std::collections::HashMap<String, String>>,
    > = std::sync::OnceLock::new();
    OWNERS.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

/// Normalizes an identity clue (stored profile MAC, discovered address, or
/// platform identifier) into the reservation key. Profiles and platforms
/// report addresses in different cases, so the direct and scan paths must
/// derive the same key for the same device.
fn ble_reservation_key(clue: &str) -> String {
    clue.trim().to_ascii_uppercase()
}

/// Claims the lease for `key`, or reports [`BleResolveError::DeviceBusy`]
/// when another session (or in-flight open) already holds it. The resolver
/// hands the lease to the verified link so it survives handoff and cleanup.
fn reserve_ble_device(key: String, label: &str) -> Result<BleDeviceReservation, BleResolveError> {
    let mut owners = ble_device_owners()
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if owners.contains_key(&key) {
        return Err(BleResolveError::DeviceBusy {
            device: label.to_owned(),
        });
    }
    owners.insert(key.clone(), label.to_owned());
    Ok(BleDeviceReservation { key })
}

fn reserve_discovered_device(
    device: &oxideterm_ble::BleDeviceInfo,
) -> Result<BleDeviceReservation, BleResolveError> {
    // CoreBluetooth's placeholder address cannot distinguish peripherals.
    let identity = if device.address.is_empty() || device.address == "00:00:00:00:00:00" {
        device.id.to_string()
    } else {
        device.address.clone()
    };
    reserve_ble_device(
        ble_reservation_key(&identity),
        device.name.as_deref().unwrap_or(&device.address),
    )
}

/// Hold the same reservation as a session until temporary link cleanup completes.
pub async fn ble_inspect_discovered_device(
    adapter: &btleplug::platform::Adapter,
    device: &oxideterm_ble::BleDeviceInfo,
    cancel: &tokio_util::sync::CancellationToken,
) -> Result<oxideterm_ble::BleDeviceDetails, BleResolveError> {
    let _reservation = reserve_discovered_device(device)?;
    oxideterm_ble::ble_inspect_device(adapter, device.id.clone(), cancel)
        .await
        .map_err(|error| BleResolveError::ServiceDiscovery(error.to_string()))
}

/// Reports the reserved device label when a session (or in-flight open)
/// already holds the lease for this profile identity, and `None` otherwise.
/// The session manager uses this to reject a duplicate open in its status
/// line before starting the worker, matching the serial port's busy handling.
/// The identity is resolved through [`oxideterm_ble::BleKnownIdentity`]
/// so the lookup derives exactly the key the direct path would claim.
pub fn ble_device_reservation_label(
    device_mac: Option<&str>,
    platform_identifier: Option<&str>,
) -> Option<String> {
    let identity = oxideterm_ble::BleKnownIdentity::from_clues(device_mac, platform_identifier)?;
    let key = ble_reservation_key(identity.clue_label());
    ble_device_owners()
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .get(&key)
        .cloned()
}

/// Closes a link this flow created or opened for service inspection or a
/// terminal start that failed. A link that predated the flow belongs to
/// another consumer and must survive, otherwise a later session would tear
/// it down.
async fn disconnect_temporary_link(peripheral: &btleplug::platform::Peripheral, owned: bool) {
    use btleplug::api::Peripheral as _;
    if owned {
        let _ = tokio::time::timeout(BLE_DISCONNECT_BUDGET, peripheral.disconnect()).await;
    }
}

/// One bounded self-heal after a GATT call fails on a link bluetoothd still
/// reports connected. The previous session's `Device1.Disconnect` stays in
/// flight for seconds ("Device is disconnecting"), during which every GATT
/// call is rejected — adopting the reported link again would fail
/// identically. Settle, tear down our own link or wait for a borrowed link's
/// existing teardown to finish, then connect afresh. Returns true
/// when a fresh link is up; a persistent failure (device offline, radio off)
/// or a cancelled session returns false and the caller reports the original
/// error.
async fn heal_dying_link(
    peripheral: &btleplug::platform::Peripheral,
    owned: bool,
    close_token: &tokio_util::sync::CancellationToken,
) -> bool {
    use btleplug::api::Peripheral as _;
    tokio::time::sleep(BLE_SUBSCRIBE_RETRY_DELAY).await;
    let stale = tokio::select! {
        biased;
        _ = close_token.cancelled() => return false,
        check = peripheral.is_connected() => check.unwrap_or(false),
    };
    if stale {
        let teardown = async {
            if owned {
                peripheral.disconnect().await
            } else {
                // A borrowed link may still serve another consumer. Only
                // reconnect once its owner has actually finished closing it.
                while peripheral.is_connected().await? {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
                Ok(())
            }
        };
        let released = tokio::select! {
            biased;
            _ = close_token.cancelled() => return false,
            result = tokio::time::timeout(BLE_DISCONNECT_BUDGET, teardown) => result,
        };
        if !matches!(released, Ok(Ok(()))) {
            return false;
        }
    }
    tokio::select! {
        biased;
        _ = close_token.cancelled() => false,
        result = tokio::time::timeout(BLE_CONNECT_TIMEOUT, peripheral.connect()) => {
            matches!(result, Ok(Ok(())))
        }
    }
}

/// A verified, still-open link produced by the resolver's service check. The
/// session worker adopts it instead of reconnecting, so the terminal never
/// crosses the disconnect-reconnect window where peripherals and stacks
/// reject an immediate second connect. `owned` marks links this flow opened
/// itself, which must be closed through [`Self::close`] when never adopted,
/// and torn down when the session ends; a link that predated the resolve
/// stays with its original owner.
pub struct BleResolvedLink {
    link: Option<(VerifiedBleLink, BleDeviceReservation)>,
    runtime: tokio::runtime::Handle,
}

struct VerifiedBleLink {
    peripheral: btleplug::platform::Peripheral,
    owned: bool,
    services: std::collections::BTreeSet<btleplug::api::Service>,
}

impl BleResolvedLink {
    fn new(link: VerifiedBleLink, reservation: BleDeviceReservation) -> Self {
        Self {
            link: Some((link, reservation)),
            runtime: tokio::runtime::Handle::current(),
        }
    }

    pub async fn close(mut self) {
        if let Some((link, _reservation)) = self.link.take() {
            disconnect_temporary_link(&link.peripheral, link.owned).await;
        }
    }
}

impl Drop for BleResolvedLink {
    fn drop(&mut self) {
        // The UI delivery queue can disappear before the worker adopts this link.
        if let Some((link, reservation)) = self.link.take()
            && link.owned
        {
            let ticket = oxideterm_workspace::shutdown::register();
            self.runtime.spawn(async move {
                let _ticket = ticket;
                disconnect_temporary_link(&link.peripheral, true).await;
                drop(reservation);
            });
        }
    }
}

/// Links to `device_id` and reports whether its GATT table contains
/// `target_service`. The check always opens a link and reads the real GATT
/// table: cached advertisement properties would otherwise let an offline
/// device match, because BlueZ keeps the last-seen service list after
/// disconnect. On a verified device the link is NOT closed: the caller hands
/// it to the session worker as a [`BleResolvedLink`] instead of tearing it
/// down and reconnecting across the window where an immediate second connect
/// is rejected. A mismatch or a failed discovery closes the link here.
async fn verify_target_service(
    guard: &oxideterm_ble::BleAdapterGuard,
    device_id: &oxideterm_ble::BlePeripheralId,
    cancelled: &tokio_util::sync::CancellationToken,
    target_service: uuid::Uuid,
) -> Result<Option<VerifiedBleLink>, BleResolveError> {
    use btleplug::api::Peripheral as _;
    let (peripheral, was_connected) = match oxideterm_ble::ble_connect_discovered_device(
        guard.adapter(),
        device_id,
        BLE_CONNECT_TIMEOUT,
        cancelled,
    )
    .await
    {
        Ok(pair) => pair,
        Err(oxideterm_ble::BleError::Cancelled) => return Err(BleResolveError::Cancelled),
        Err(error) => return Err(BleResolveError::Connect(error.to_string())),
    };
    // A link this flow opened is torn down on failure; one that predated the
    // call belongs to another consumer and must survive.
    let owned = !was_connected;
    let discovered = tokio::select! {
        biased;
        _ = cancelled.cancelled() => Err(BleResolveError::Cancelled),
        result = tokio::time::timeout(BLE_CONNECT_TIMEOUT, peripheral.discover_services()) => result
            .unwrap_or(Err(btleplug::Error::TimedOut(BLE_CONNECT_TIMEOUT)))
            .map_err(|error| BleResolveError::ServiceDiscovery(error.to_string())),
    };
    let services = match discovered {
        Ok(()) => peripheral.services(),
        Err(error) => {
            disconnect_temporary_link(&peripheral, owned).await;
            return Err(error);
        }
    };
    if !services
        .iter()
        .any(|service| service.uuid == target_service)
    {
        disconnect_temporary_link(&peripheral, owned).await;
        return Ok(None);
    }
    Ok(Some(VerifiedBleLink {
        peripheral,
        owned,
        services,
    }))
}

/// Builds the session config for a connect that skipped the discovery flow.
/// Properties may be missing on a platform that never saw the device
/// advertise; the profile clues then fill the session label.
async fn ble_direct_session_config(
    peripheral: &btleplug::platform::Peripheral,
    adapter_index: usize,
    identity_label: &str,
    device_name: Option<&str>,
    target_service: uuid::Uuid,
    runtime_options: SerialRuntimeOptions,
    mtu: Option<u16>,
    write_without_response: bool,
) -> BleSessionConfig {
    use btleplug::api::Peripheral as _;
    let info = oxideterm_ble::ble_peripheral_info(peripheral).await;
    let name = info
        .as_ref()
        .and_then(|device| device.name.clone())
        .or_else(|| device_name.map(str::to_owned));
    let address = info
        .as_ref()
        .map(|device| device.address.clone())
        .unwrap_or_else(|| identity_label.to_owned());
    let device_name = name;
    let device_label = device_name.clone().unwrap_or_else(|| address.clone());
    BleSessionConfig {
        adapter_index,
        device_id: peripheral.id(),
        service_uuid: target_service,
        device_label,
        device_name,
        device_address: address,
        runtime_options,
        mtu,
        write_without_response,
    }
}

/// Resolves a persisted BLE profile (adapter preference + device identity +
/// service UUID) into a runtime [`BleSessionConfig`]. Reuses a pre-existing
/// [`oxideterm_ble::BleAdapterGuard`] when supplied so the scan results it
/// produced stay addressable on all three platforms.
///
/// A live scan selection takes precedence. Saved profiles with a
/// platform-usable identity (public MAC, or the macOS CoreBluetooth
/// identifier) take the direct path: the device is resolved from the
/// platform's own state and connected without a discovery window. A cache
/// miss or a failed link gets exactly one recovery window in which the
/// platform re-learns the device: on Linux a directed discovery filtered to
/// the exact target MAC (re)creates the bluetoothd device object, and on
/// Windows/macOS a targeted scan (exact match, stops on first hit) makes the
/// advertising device reappear in the adapter's list. A final miss (device
/// offline) is reported instead of falling back to the full scan flow: the
/// recovery window already scanned the same radio. Profiles without such an
/// identity (typically cross-platform synced, matched by name) go through the
/// scan window, whose service check always reads the real GATT table instead
/// of cached advertisement data. An unmatched MAC or ambiguous name must not
/// silently connect to a different peripheral.
///
/// Returns the runtime config, the guard, and the verified link when the
/// service check opened one; the caller hands all three to the session
/// worker so it adopts the live link instead of reconnecting.
pub async fn ble_resolve_profile_to_session(
    guard: Option<oxideterm_ble::BleAdapterGuard>,
    selected_device: Option<&oxideterm_ble::BlePeripheralId>,
    cancelled: &tokio_util::sync::CancellationToken,
    adapter_mac: Option<&str>,
    device_mac: Option<&str>,
    device_name: Option<&str>,
    platform_identifier: Option<&str>,
    service_uuid: &str,
    runtime_options: SerialRuntimeOptions,
    mtu: Option<u16>,
    write_without_response: bool,
    pre_connect_command: Option<String>,
    mut on_stage: impl FnMut(BleResolveStage),
) -> Result<
    (
        BleSessionConfig,
        oxideterm_ble::BleAdapterGuard,
        Option<BleResolvedLink>,
    ),
    BleResolveError,
> {
    use btleplug::api::Peripheral as _;
    use uuid::Uuid;

    if let Some(command) = pre_connect_command {
        tokio::select! {
            biased;
            _ = cancelled.cancelled() => return Err(BleResolveError::Cancelled),
            result = crate::local_command::run_pre_connect_command_async(
                command,
                crate::local_command::PRE_CONNECT_COMMAND_TIMEOUT,
            ) => result.map_err(BleResolveError::PreConnectCommand)?,
        }
    }
    on_stage(BleResolveStage::OpeningAdapter);
    let target_service =
        Uuid::parse_str(service_uuid).map_err(|_| BleResolveError::InvalidServiceUuid {
            service_uuid: service_uuid.to_string(),
        })?;

    // Step 0 — adapter selection. Reuse a supplied guard; otherwise open the
    // adapter whose controller address matches the stored MAC preference.
    let guard_supplied = guard.is_some();
    let (guard, adapter_index) = tokio::select! {
        biased;
        _ = cancelled.cancelled() => return Err(BleResolveError::Cancelled),
        result = async { Ok::<_, BleResolveError>(match guard {
            // A supplied guard wins even when the profile's adapter MAC
            // preference points elsewhere: the scan is already running on
            // the shared adapter, and the worker uses the guard's adapter
            // instead of reopening by preference. The 0 is a placeholder that
            // is never read while a guard is handed over.
            Some(existing) => (existing, 0usize),
            None => (open_adapter_for_profile(adapter_mac).await?, 0usize),
        }) } => result?,
    };

    // Fast path — connect from platform caches without a discovery window
    // when the clues carry an identity this platform can address. Only a
    // freshly opened adapter takes this path: a supplied guard means the
    // caller selected the device from a live scan, whose cached peripheral
    // stays addressable through the scan flow below. A cache miss or a
    // failed link gets exactly one recovery window in which the platform
    // re-learns the device — the D-Bus directed discovery on Linux, a
    // targeted scan (exact match, stops on first hit) on Windows/macOS.
    // A final miss is reported instead of falling back to the full scan
    // flow: the recovery window already scanned the same radio, so the
    // device is simply out of range or off.
    if !guard_supplied {
        if let Some(identity) =
            oxideterm_ble::BleKnownIdentity::from_clues(device_mac, platform_identifier)
        {
            // Lease the device before touching the radio: a second open of a
            // peripheral this process already owns must fail fast, mirroring
            // the serial port reservation. The verified link takes ownership
            // of the lease before it leaves the resolver.
            let reservation = reserve_ble_device(
                ble_reservation_key(identity.clue_label()),
                device_name.unwrap_or_else(|| identity.clue_label()),
            )?;
            on_stage(BleResolveStage::DirectConnect);
            #[cfg(target_os = "linux")]
            let mut directed_discovery: Option<oxideterm_ble::BluezDirectedDiscovery> = None;
            let peripheral =
                match oxideterm_ble::ble_resolve_known_device(guard.adapter(), &identity).await {
                    Some(peripheral) => peripheral,
                    None => {
                        // The OS does not currently know the device — the
                        // usual state after the peripheral powered off and
                        // back on (bluetoothd reaped its device object on
                        // Linux, the WinRT/CoreBluetooth caches are cold on
                        // the other platforms). Each platform gets one
                        // recovery window that re-learns the device; the
                        // branch comments explain the mechanism.
                        #[cfg(target_os = "linux")]
                        {
                            let adapter_mac = guard.adapter_mac().ok_or_else(|| {
                                BleResolveError::DirectConnectUnavailable {
                                    identity: identity.clue_label().to_owned(),
                                    reason: "the selected adapter does not report its address"
                                        .to_owned(),
                                }
                            })?;
                            let discovery = oxideterm_ble::ble_start_directed_discovery(
                                adapter_mac,
                                identity.clue_label(),
                                BLE_CONNECT_TIMEOUT,
                                cancelled,
                            )
                            .await
                            .map_err(|error| {
                                if matches!(error, oxideterm_ble::BleError::Cancelled) {
                                    return BleResolveError::Cancelled;
                                }
                                BleResolveError::DirectConnectUnavailable {
                                    identity: identity.clue_label().to_owned(),
                                    reason: error.to_string(),
                                }
                            })?;
                            // Keep the window open across the re-resolve and
                            // the verify below: bluetoothd reaps unpaired
                            // temporary devices around discovery stop, and
                            // the object must survive until the link is up.
                            // An early return drops the handle, which still
                            // ends the session via the bus disconnect.
                            directed_discovery = Some(discovery);
                            // The device object exists again; re-resolve it
                            // so the connect runs through the same btleplug
                            // handle as every other path.
                            oxideterm_ble::ble_resolve_known_device(guard.adapter(), &identity)
                                .await
                                .ok_or_else(|| BleResolveError::DirectConnectUnavailable {
                                    identity: identity.clue_label().to_owned(),
                                    reason:
                                        "the device did not appear after the directed discovery"
                                            .to_owned(),
                                })?
                        }
                        #[cfg(not(target_os = "linux"))]
                        {
                            // The OS stack does not currently know the
                            // device — cold after a reboot, an adapter
                            // restart, or a power cycle. One targeted
                            // discovery window makes the advertising device
                            // reappear in the adapter's peripheral list;
                            // the match stays exact, so other peers are
                            // ignored.
                            on_stage(BleResolveStage::Scanning);
                            let found = tokio::select! {
                                biased;
                                _ = cancelled.cancelled() => {
                                    return Err(BleResolveError::Cancelled);
                                }
                                result = guard.scan_for_known_device(
                                    &identity,
                                    BLE_SAVED_PROFILE_SCAN_WINDOW,
                                ) => result,
                            }
                            .map_err(|error| {
                                BleResolveError::DirectConnectUnavailable {
                                    identity: identity.clue_label().to_owned(),
                                    reason: error.to_string(),
                                }
                            })?;
                            found.ok_or_else(|| BleResolveError::NoDeviceMatched {
                                identity: identity.clue_label().to_owned(),
                            })?
                        }
                    }
                };
            on_stage(BleResolveStage::VerifyingService);
            let verified =
                verify_target_service(&guard, &peripheral.id(), cancelled, target_service).await;
            // The link is established (or the attempt failed): close the
            // directed discovery window now that the object no longer needs
            // it — a connected device is not temporary.
            #[cfg(target_os = "linux")]
            if let Some(discovery) = directed_discovery.take() {
                discovery.stop().await;
            }
            // A targeted recovery window that ran above (and survived) is no
            // longer needed once the link attempt has settled; calling this
            // when no scan is active is a no-op.
            #[cfg(not(target_os = "linux"))]
            guard.stop_scan().await;
            match verified {
                Ok(Some(link)) => {
                    let config = ble_direct_session_config(
                        &peripheral,
                        adapter_index,
                        identity.clue_label(),
                        device_name,
                        target_service,
                        runtime_options,
                        mtu,
                        write_without_response,
                    )
                    .await;
                    on_stage(BleResolveStage::Ready);
                    return Ok((config, guard, Some(BleResolvedLink::new(link, reservation))));
                }
                // The device answered with a GATT table lacking the target
                // service: a real profile mismatch, not a reachability issue.
                Ok(None) => {
                    return Err(BleResolveError::ServiceMismatch {
                        service_uuid: service_uuid.to_string(),
                    });
                }
                Err(BleResolveError::Cancelled) => return Err(BleResolveError::Cancelled),
                Err(error) => {
                    #[cfg(target_os = "linux")]
                    return Err(BleResolveError::DirectConnectUnavailable {
                        identity: identity.clue_label().to_owned(),
                        reason: error.to_string(),
                    });
                    #[cfg(not(target_os = "linux"))]
                    {
                        // The cached handle resolved but the link failed:
                        // the platform's entry is stale (the device
                        // power-cycled since the stack cached it). One
                        // targeted discovery window re-learns the device,
                        // then the link is retried through the fresh
                        // handle.
                        on_stage(BleResolveStage::Scanning);
                        let recovered = tokio::select! {
                            biased;
                            _ = cancelled.cancelled() => {
                                return Err(BleResolveError::Cancelled);
                            }
                            result = guard.scan_for_known_device(
                                &identity,
                                BLE_SAVED_PROFILE_SCAN_WINDOW,
                            ) => result,
                        }
                        .map_err(|scan_error| {
                            BleResolveError::DirectConnectUnavailable {
                                identity: identity.clue_label().to_owned(),
                                reason: format!("{error}; targeted scan failed: {scan_error}"),
                            }
                        })?;
                        let Some(peripheral) = recovered else {
                            return Err(BleResolveError::NoDeviceMatched {
                                identity: identity.clue_label().to_owned(),
                            });
                        };
                        on_stage(BleResolveStage::VerifyingService);
                        match verify_target_service(
                            &guard,
                            &peripheral.id(),
                            cancelled,
                            target_service,
                        )
                        .await
                        {
                            Ok(Some(link)) => {
                                guard.stop_scan().await;
                                let config = ble_direct_session_config(
                                    &peripheral,
                                    adapter_index,
                                    identity.clue_label(),
                                    device_name,
                                    target_service,
                                    runtime_options,
                                    mtu,
                                    write_without_response,
                                )
                                .await;
                                on_stage(BleResolveStage::Ready);
                                return Ok((
                                    config,
                                    guard,
                                    Some(BleResolvedLink::new(link, reservation)),
                                ));
                            }
                            Ok(None) => {
                                return Err(BleResolveError::ServiceMismatch {
                                    service_uuid: service_uuid.to_string(),
                                });
                            }
                            Err(BleResolveError::Cancelled) => {
                                return Err(BleResolveError::Cancelled);
                            }
                            Err(retry_error) => {
                                return Err(BleResolveError::DirectConnectUnavailable {
                                    identity: identity.clue_label().to_owned(),
                                    reason: retry_error.to_string(),
                                });
                            }
                        }
                    }
                }
            }
        }
    }

    // Step 1 — collect discovered peripherals. A supplied guard already has
    // its discovery window open (the form's scan kept it alive so the selected
    // peripheral stays addressable); re-running `start_scan` there fails on
    // BlueZ with "Operation already in progress", so only a freshly opened
    // adapter performs a real scan window.
    on_stage(BleResolveStage::Scanning);
    let devices = if guard_supplied {
        match tokio::select! {
            biased;
            _ = cancelled.cancelled() => { guard.stop_scan().await; return Err(BleResolveError::Cancelled); }
            result = async {
                if let Some(id) = selected_device {
                    // A live selection is authoritative; do not walk unrelated peers.
                    use btleplug::api::Central as _;
                    let info = match guard.adapter().peripheral(id).await {
                        Ok(peer) => oxideterm_ble::ble_peripheral_info(&peer).await,
                        Err(btleplug::Error::DeviceNotFound) => None,
                        Err(error) => return Err(oxideterm_ble::BleError::from(error)),
                    };
                    Ok(info.into_iter().collect())
                } else {
                    guard.discovered_devices().await
                }
            } => result,
        } {
            Ok(devices) => devices,
            Err(error) => {
                // This attempt owns the discovery window; a failed resolve must
                // not leave the radio scanning behind.
                guard.stop_scan().await;
                return Err(BleResolveError::DeviceEnumeration(error.to_string()));
            }
        }
    } else {
        match tokio::select! {
            biased;
            _ = cancelled.cancelled() => { guard.stop_scan().await; return Err(BleResolveError::Cancelled); }
            result = guard.scan(BLE_SAVED_PROFILE_SCAN_WINDOW) => result,
        } {
            Ok(devices) => devices,
            Err(error) => {
                guard.stop_scan().await;
                return Err(BleResolveError::Scan(error.to_string()));
            }
        }
    };

    // A live scan selection is authoritative; saved profiles must resolve uniquely.
    on_stage(BleResolveStage::Matching);
    let device = match match_ble_device(&devices, selected_device, device_mac, device_name) {
        Ok(device) => device,
        Err(error) => {
            guard.stop_scan().await;
            return Err(error);
        }
    };

    // Lease the matched device before the service check connects: a second
    // open of a peripheral this process already owns must fail without radio
    // work, and a failed check below releases the reservation on drop. The
    // identity prefers the reported address (stable MAC on Linux/Windows,
    // empty on Apple) over the platform peripheral id: the BlueZ object path
    // embeds the adapter index, so a path-based key would let the same
    // peripheral through when two adapters can both see it.
    let reservation = match reserve_discovered_device(device) {
        Ok(reservation) => reservation,
        Err(error) => {
            guard.stop_scan().await;
            return Err(error);
        }
    };

    // Step 3 — service UUID verification. The check always opens a link and
    // reads the real GATT table: a cached device that is no longer reachable
    // must fail here instead of matching through stale advertisement data.
    on_stage(BleResolveStage::VerifyingService);
    let link = match verify_target_service(&guard, &device.id, cancelled, target_service).await {
        Ok(Some(link)) => link,
        Ok(None) => {
            guard.stop_scan().await;
            return Err(BleResolveError::ServiceMismatch {
                service_uuid: service_uuid.to_string(),
            });
        }
        Err(error) => {
            guard.stop_scan().await;
            return Err(error);
        }
    };

    let config = BleSessionConfig {
        adapter_index,
        device_id: device.id.clone(),
        service_uuid: target_service,
        device_label: device
            .name
            .clone()
            .unwrap_or_else(|| device.address.clone()),
        device_name: device.name.clone(),
        device_address: device.address.clone(),
        runtime_options,
        mtu,
        write_without_response,
    };
    on_stage(BleResolveStage::Ready);
    Ok((config, guard, Some(BleResolvedLink::new(link, reservation))))
}

fn match_ble_device<'a>(
    devices: &'a [oxideterm_ble::BleDeviceInfo],
    selected: Option<&oxideterm_ble::BlePeripheralId>,
    mac: Option<&str>,
    name: Option<&str>,
) -> Result<&'a oxideterm_ble::BleDeviceInfo, BleResolveError> {
    let mac = mac.filter(|value| {
        value
            .parse::<btleplug::api::BDAddr>()
            .is_ok_and(|address| address != btleplug::api::BDAddr::default())
    });
    let identity = selected
        .map(ToString::to_string)
        .unwrap_or_else(|| mac.or(name).unwrap_or("no identity clue").to_owned());
    let mut matches = devices.iter().filter(|device| {
        if let Some(id) = selected {
            &device.id == id
        } else if let Some(mac) = mac {
            device
                .persistent_address()
                .is_some_and(|address| address.eq_ignore_ascii_case(mac))
        } else {
            name.is_some_and(|name| device.name.as_deref() == Some(name))
        }
    });
    let first = matches
        .next()
        .ok_or_else(|| BleResolveError::NoDeviceMatched {
            identity: identity.clone(),
        })?;
    if matches.next().is_some() {
        return Err(BleResolveError::AmbiguousDevice { identity });
    }
    Ok(first)
}

/// Opens the profile's preferred adapter; falls back to the first adapter
/// when the stored MAC is absent or no controller matches. All selection
/// happens inside [`BleAdapterGuard::open`]'s single enumeration: matching a
/// list position in one enumeration and opening by index in another would let
/// BlueZ's unstable adapter order pair the stored MAC with a different
/// controller.
async fn open_adapter_for_profile(
    adapter_mac: Option<&str>,
) -> Result<oxideterm_ble::BleAdapterGuard, BleResolveError> {
    oxideterm_ble::BleAdapterGuard::open(adapter_mac)
        .await
        .map_err(|error| match error {
            oxideterm_ble::BleError::NoAdapters => BleResolveError::NoAdapters,
            error => BleResolveError::AdapterOpen(error.to_string()),
        })
}

// Each future stays live across every other branch's awaits. Only the
// transmit branch issues ATT operations, preserving device write order.
async fn drive_ble_link(
    mut notifications: impl futures_util::Stream<Item = btleplug::api::ValueNotification> + Unpin,
    terminal_channel: (uuid::Uuid, uuid::Uuid),
    routes: &std::sync::Mutex<BleGattNotifyRoutes>,
    worker_tx: &crate::backpressure::ByteBoundedSender<BleWorkerEvent>,
    monitor: impl std::future::Future<Output = ()>,
    transmit: impl std::future::Future<Output = Option<BleWorkerEvent>>,
) {
    use futures_util::StreamExt as _;
    tokio::pin!(monitor, transmit);
    let end = loop {
        let notification = tokio::select! {
            _ = &mut monitor => break Some(BleWorkerEvent::Closed),
            event = &mut transmit => break event,
            item = notifications.next() => match item {
                Some(item) => item,
                None => break Some(BleWorkerEvent::Closed),
            },
        };
        let data = notification.value;
        dispatch_gatt_notification(
            &routes.lock().expect("BLE notification routes"),
            notification.service_uuid,
            notification.uuid,
            &data,
        );
        if (notification.service_uuid, notification.uuid) != terminal_channel {
            continue;
        }
        let len = data.len();
        let delivery = worker_tx.send_async(BleWorkerEvent::Output(data), len);
        tokio::pin!(delivery);
        // A terminal event cannot overtake a notification we already own.
        // The outer close token still cancels a blocked drain on explicit shutdown.
        let end = tokio::select! {
            sent = &mut delivery => {
                if sent.is_err() { return; }
                continue;
            }
            _ = &mut monitor => Some(BleWorkerEvent::Closed),
            event = &mut transmit => event,
        };
        if delivery.await.is_err() {
            return;
        }
        break end;
    };
    if let Some(event) = end {
        let _ = worker_tx.send_control(event);
    }
}

async fn run_ble_worker(
    config: BleSessionConfig,
    mut adapter_guard: Option<oxideterm_ble::BleAdapterGuard>,
    resolved_link: Option<BleResolvedLink>,
    mut command_rx: tokio::sync::mpsc::Receiver<TransportInput>,
    mut gatt_rx: tokio::sync::mpsc::Receiver<BleGattCommand>,
    gatt_state: Arc<BleGattSharedState>,
    worker_tx: crate::backpressure::ByteBoundedSender<BleWorkerEvent>,
    input_budget: Arc<InputBudget>,
    close_token: tokio_util::sync::CancellationToken,
    i18n: oxideterm_i18n::I18n,
) {
    use btleplug::api::{Central as _, CentralEvent, Manager as _, Peripheral as _};

    use futures_util::StreamExt;

    // Reuse the adapter that produced the scan results when the form handed it
    // over; the device object (Linux) or peripheral cache (macOS/Windows) is
    // still valid against it. Fall back to opening a fresh adapter only when
    // the guard was not provided (e.g. tests or future reconnect paths).
    let adapter = if let Some(guard) = adapter_guard.as_ref() {
        guard.adapter().clone()
    } else {
        let manager = match btleplug::platform::Manager::new().await {
            Ok(manager) => manager,
            Err(error) => {
                let _ = worker_tx.send_control(BleWorkerEvent::Failed(error.to_string()));
                return;
            }
        };
        match manager.adapters().await {
            Ok(adapters) => match adapters.into_iter().nth(config.adapter_index) {
                Some(adapter) => adapter,
                None => {
                    let _ = worker_tx.send_control(BleWorkerEvent::Failed(i18n.t_with(
                        "terminal.ble.adapter_index_out_of_range",
                        &[("n", &config.adapter_index.to_string())],
                    )));
                    return;
                }
            },
            Err(error) => {
                let _ = worker_tx.send_control(BleWorkerEvent::Failed(error.to_string()));
                return;
            }
        }
    };
    // Adopt the link the resolver's service check opened whenever it is
    // available: tearing that link down and reconnecting immediately is a
    // window in which the peripheral or the stack rejects the second connect.
    // Otherwise connect afresh. The scan's discovery window stays open
    // through connect: on Linux it keeps the BlueZ object alive, and on
    // macOS/Windows the cache was populated by the scan. Once the link is up
    // the device is no longer temporary, so the guard can be dropped to
    // release the radio.
    let (peripheral, mut owned, reservation, mut verified_services) = match resolved_link {
        Some(mut resolved) => {
            let (link, reservation) = resolved.link.take().expect("unadopted BLE link");
            (
                link.peripheral,
                link.owned,
                Some(reservation),
                Some(link.services),
            )
        }
        None => match oxideterm_ble::ble_connect_discovered_device(
            &adapter,
            &config.device_id,
            BLE_CONNECT_TIMEOUT,
            &close_token,
        )
        .await
        {
            Ok((peripheral, was_connected)) => (peripheral, !was_connected, None, None),
            Err(error) => {
                // Connect failed before the link was up; release the discovery
                // window so the radio does not stay active for a dead session.
                if let Some(guard) = adapter_guard.take() {
                    guard.stop_scan().await;
                }
                let _ = worker_tx.send_control(BleWorkerEvent::Failed(error.to_string()));
                return;
            }
        },
    };
    let mut subscribed = None;
    let connected_worker = async {
        if let Some(guard) = adapter_guard.as_ref() {
            guard.stop_scan().await;
        }
        adapter_guard = None;
        let mut retry = true;
        let (services, notify_uuid, write_char, write_type, notifications) = loop {
            let services = if let Some(table) = verified_services.take() {
                table
            } else {
                if let Err(error) =
                    tokio::time::timeout(BLE_CONNECT_TIMEOUT, peripheral.discover_services())
                        .await
                        .unwrap_or(Err(btleplug::Error::TimedOut(BLE_CONNECT_TIMEOUT)))
                {
                    let _ = worker_tx.send_control(BleWorkerEvent::Failed(error.to_string()));
                    return;
                }
                peripheral.services()
            };
            let Some(service) = services
                .iter()
                .find(|service| service.uuid == config.service_uuid)
            else {
                let _ = worker_tx.send_control(BleWorkerEvent::Failed(i18n.t_with(
                    "terminal.ble.service_not_found",
                    &[("uuid", &config.service_uuid.to_string())],
                )));
                return;
            };
            let Some((notify_char, write_char, write_type)) = select_channel_characteristics(
                &service.characteristics,
                config.write_without_response,
            ) else {
                let _ = worker_tx.send_control(BleWorkerEvent::Failed(
                    i18n.t("terminal.ble.no_notify_write_pair"),
                ));
                return;
            };
            // Register the receiver before enabling the CCCD; a peer can send
            // its first packet before the subscribe call even returns.
            let notifications = match peripheral.notifications().await {
                Ok(stream) => stream,
                Err(error) => {
                    let _ = worker_tx.send_control(BleWorkerEvent::Failed(error.to_string()));
                    return;
                }
            };
            subscribed = Some(notify_char.clone());
            if let Err(error) =
                tokio::time::timeout(BLE_CONNECT_TIMEOUT, peripheral.subscribe(notify_char))
                    .await
                    .unwrap_or(Err(btleplug::Error::TimedOut(BLE_CONNECT_TIMEOUT)))
            {
                if !retry || !heal_dying_link(&peripheral, owned, &close_token).await {
                    let _ = worker_tx.send_control(BleWorkerEvent::Failed(error.to_string()));
                    return;
                }
                // A new physical link invalidates both characteristic handles and the receiver.
                retry = false;
                owned = true;
                subscribed = None;
                continue;
            }
            let channel = (notify_char.uuid, write_char.clone(), write_type);
            break (services, channel.0, channel.1, channel.2, notifications);
        };
        gatt_state.publish_services(&services);
        let mut last_mtu = peripheral.mtu();
        gatt_state.set_negotiated_mtu(last_mtu);
        gatt_state
            .connected
            .store(true, std::sync::atomic::Ordering::Release);
        let _ = worker_tx.send_control(BleWorkerEvent::Connected);
        let _ = worker_tx.send_control(BleWorkerEvent::NegotiatedMtu(last_mtu));

        let routes = std::sync::Mutex::new(BleGattNotifyRoutes::new());
        let monitor = async {
            let mut events = tokio::time::timeout(BLE_LINK_CHECK_INTERVAL, adapter.events())
                .await
                .ok()
                .and_then(Result::ok);
            let mut delay = BLE_LINK_CHECK_INTERVAL;
            loop {
                // Do not restart the deadline on unrelated adapter traffic.
                let deadline = tokio::time::sleep(delay);
                tokio::pin!(deadline);
                if let Some(stream) = events.as_mut() {
                    loop {
                        tokio::select! {
                            _ = &mut deadline => break,
                            event = stream.next() => match event {
                                Some(CentralEvent::DeviceDisconnected(id)) if id == config.device_id => {
                                    return;
                                }
                                Some(_) => {}
                                None => {
                                    events = None;
                                    break;
                                }
                            }
                        }
                    }
                } else {
                    deadline.await;
                }
                let connected =
                    tokio::time::timeout(BLE_LINK_CHECK_INTERVAL, peripheral.is_connected()).await;
                if matches!(connected, Ok(Ok(false))) {
                    return;
                }
                delay = if events.is_some() && matches!(connected, Ok(Ok(true))) {
                    BLE_LINK_WATCHDOG
                } else {
                    BLE_LINK_CHECK_INTERVAL
                };
                let mtu = peripheral.mtu();
                if mtu != last_mtu {
                    last_mtu = mtu;
                    gatt_state.set_negotiated_mtu(mtu);
                    let _ = worker_tx.send_control(BleWorkerEvent::NegotiatedMtu(mtu));
                }
            }
        };
        let transmit = async {
            let mut route_id = 0;
            loop {
                tokio::select! {
                    Some(command) = gatt_rx.recv() => {
                        execute_gatt_command(&peripheral, &services, &gatt_state, &routes,
                            notify_uuid, &mut route_id, command).await;
                    }
                    data = command_rx.recv() => {
                        let Some(mut input) = data else { return None };
                        input_budget.resume();
                        if let Err(error) = write_with_mtu(&peripheral, &write_char, &input.bytes, write_type, config.mtu).await {
                            return Some(BleWorkerEvent::Failed(error.to_string()));
                        }
                        input.delivered();
                    }
                }
            }
        };
        drive_ble_link(
            notifications,
            (config.service_uuid, notify_uuid),
            &routes,
            &worker_tx,
            monitor,
            transmit,
        )
        .await;
    };
    tokio::select! {
        biased;
        _ = close_token.cancelled() => {},
        _ = connected_worker => {},
    }
    // Every exit path releases the notify registration and the physical link,
    // otherwise the next open reuses a live connection and receives one extra
    // copy of every peer notification per leaked attempt.
    gatt_state
        .connected
        .store(false, std::sync::atomic::Ordering::Release);
    if let Some(characteristic) = subscribed {
        // A stalled unsubscribe must still leave time to disconnect the link.
        let _ = tokio::time::timeout(
            Duration::from_millis(500),
            peripheral.unsubscribe(&characteristic),
        )
        .await;
    }
    disconnect_temporary_link(&peripheral, owned).await;
    if let Some(guard) = adapter_guard.take() {
        guard.stop_scan().await;
    }
    // A reopen must not adopt a link this worker can still disconnect.
    drop(reservation);
}

#[cfg(test)]
mod ble_tests {
    use super::*;

    #[tokio::test]
    async fn release_waits_for_worker_cleanup_without_stopping_shared_runtime() {
        let runtime = ssh_worker::standalone_runtime().unwrap();
        let released = tokio_util::sync::CancellationToken::new();
        let (finish, cleanup) = tokio::sync::oneshot::channel();
        let (complete_tx, complete_rx) = tokio::sync::oneshot::channel();
        spawn_ble_worker(&runtime, released.clone().drop_guard(), async move {
            cleanup.await.unwrap();
            complete_tx.send("cleanup completed").unwrap();
        });
        assert!(!released.is_cancelled());
        finish.send(()).unwrap();
        tokio::time::timeout(Duration::from_secs(2), released.cancelled())
            .await
            .unwrap();
        let mut complete_rx = complete_rx;
        assert_eq!(complete_rx.try_recv().unwrap(), "cleanup completed");
        assert_eq!(
            runtime.spawn(async { "next session" }).await.unwrap(),
            "next session"
        );
    }

    #[tokio::test]
    async fn stalled_writer_does_not_block_notifications_or_disconnect() {
        use futures_util::{StreamExt as _, stream};
        let service = uuid::Uuid::from_u128(1);
        let uuid = uuid::Uuid::from_u128(2);
        let (tx, rx) = crate::backpressure::byte_bounded_channel(64);
        let (started, writing) = tokio::sync::oneshot::channel();
        let (sender, mut plugin) = tokio::sync::mpsc::channel(2);
        let routes = std::sync::Mutex::new(BleGattNotifyRoutes::from([(
            uuid,
            vec![BleGattNotifyRoute {
                id: 1,
                sender,
                service_uuid: service,
            }],
        )]));
        let notifications = stream::once(async move {
            writing.await.unwrap();
            btleplug::api::ValueNotification {
                uuid,
                service_uuid: uuid::Uuid::from_u128(3),
                value: b"unrelated".to_vec(),
            }
        })
        .chain(stream::iter([btleplug::api::ValueNotification {
            uuid,
            service_uuid: service,
            value: b"ready".to_vec(),
        }]))
        .chain(stream::pending());
        let transmit = async move {
            started.send(()).unwrap();
            std::future::pending().await
        };
        let (disconnected, observed) = tokio::sync::oneshot::channel();
        let monitor = async {
            assert_eq!(plugin.recv().await.as_deref(), Some(b"ready".as_slice()));
            disconnected.send(()).unwrap();
        };
        let link = drive_ble_link(
            Box::pin(notifications),
            (service, uuid),
            &routes,
            &tx,
            monitor,
            transmit,
        );
        assert!(
            tx.send_async(BleWorkerEvent::Output(vec![1; 64]), 64)
                .await
                .is_ok()
        );
        tokio::pin!(link);
        tokio::time::timeout(Duration::from_secs(2), async {
            tokio::select! {
                _ = &mut link => panic!("disconnect overtook a backpressured notification"),
                result = observed => result.unwrap(),
            }
            let queued = rx.try_recv().unwrap().into_inner();
            assert!(matches!(queued, BleWorkerEvent::Output(bytes) if bytes.len() == 64));
            link.await;
        })
        .await
        .unwrap();
        assert!(
            matches!(rx.try_recv().unwrap().into_inner(), BleWorkerEvent::Output(bytes) if bytes == b"ready")
        );
        assert!(matches!(
            rx.try_recv().unwrap().into_inner(),
            BleWorkerEvent::Closed
        ));
    }

    #[test]
    fn reservation_blocks_duplicate_key_until_the_holder_drops() {
        let key = format!("RESV-{}", uuid::Uuid::new_v4());
        let reservation = reserve_ble_device(key.clone(), "UART dongle").unwrap();
        // A second open while the lease is held must report the busy error
        // with the label of the rejected attempt, not a generic failure.
        match reserve_ble_device(key.clone(), "second open") {
            Err(BleResolveError::DeviceBusy { device }) => assert_eq!(device, "second open"),
            other => panic!("expected DeviceBusy, got {other:?}"),
        }
        drop(reservation);
        assert!(reserve_ble_device(key, "reopened").is_ok());
    }

    #[test]
    fn reservations_for_distinct_devices_are_independent() {
        let key_a = format!("RESV-A-{}", uuid::Uuid::new_v4());
        let key_b = format!("RESV-B-{}", uuid::Uuid::new_v4());
        let a = reserve_ble_device(key_a.clone(), "A").unwrap();
        let b = reserve_ble_device(key_b.clone(), "B").unwrap();
        assert!(matches!(
            reserve_ble_device(key_a.clone(), "A"),
            Err(BleResolveError::DeviceBusy { .. })
        ));
        assert!(matches!(
            reserve_ble_device(key_b.clone(), "B"),
            Err(BleResolveError::DeviceBusy { .. })
        ));
        // Releasing one device's lease must not free the other's.
        drop(a);
        assert!(reserve_ble_device(key_a.clone(), "A").is_ok());
        assert!(matches!(
            reserve_ble_device(key_b.clone(), "B"),
            Err(BleResolveError::DeviceBusy { .. })
        ));
        drop(b);
    }

    #[test]
    fn reservation_label_lookup_matches_the_leased_identity_clue() {
        // The session manager rejects duplicate opens through this lookup; a
        // key that drifted from the direct path's claim would silently allow
        // the second row again. Each platform only accepts its own clue
        // (CoreBluetooth a UUID identifier, everything else a MAC), so the
        // fixture must carry the clue from_clues would resolve.
        #[cfg(target_vendor = "apple")]
        let (device_mac, platform_identifier) =
            (None::<String>, Some(uuid::Uuid::new_v4().to_string()));
        #[cfg(not(target_vendor = "apple"))]
        let (device_mac, platform_identifier) = {
            let raw = uuid::Uuid::new_v4().as_u128() as u64;
            let mac = format!(
                "{:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}",
                (raw >> 40) & 0xff,
                (raw >> 32) & 0xff,
                (raw >> 24) & 0xff,
                (raw >> 16) & 0xff,
                (raw >> 8) & 0xff,
                raw & 0xff
            );
            (Some(mac), None::<String>)
        };
        let clue = device_mac
            .as_deref()
            .or(platform_identifier.as_deref())
            .expect("fixture carries one clue");
        let held = reserve_ble_device(ble_reservation_key(clue), "probe").unwrap();
        assert_eq!(
            ble_device_reservation_label(device_mac.as_deref(), platform_identifier.as_deref())
                .as_deref(),
            Some("probe")
        );
        drop(held);
        assert_eq!(
            ble_device_reservation_label(device_mac.as_deref(), platform_identifier.as_deref()),
            None
        );
    }

    #[test]
    fn reservation_key_normalization_unifies_direct_and_scan_identities() {
        // Profiles store the MAC in the case the device advertised and BlueZ
        // reports it uppercase; both paths must derive the same lease key for
        // one device or the mutex silently allows the duplicate open.
        assert_eq!(
            ble_reservation_key(" b8:1f:3f:aa:72:7a "),
            ble_reservation_key("B8:1F:3F:AA:72:7A")
        );
        assert_eq!(
            ble_reservation_key("b8:1f:3f:aa:72:7a"),
            "B8:1F:3F:AA:72:7A"
        );
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn live_identity_wins_over_placeholder_addresses_and_names_must_be_unique() {
        use btleplug::api::AddressType;
        let mut devices = (1..=2)
            .map(|id| oxideterm_ble::BleDeviceInfo {
                id: uuid::Uuid::from_u128(id).into(),
                name: Some("UART".into()),
                address: "00:00:00:00:00:00".into(),
                rssi: Some(-60),
                supports_nus: true,
                advertised_services: vec![oxideterm_ble::NORDIC_UART_SERVICE_UUID],
                address_type: None,
            })
            .collect::<Vec<_>>();
        let selected = devices[1].id.clone();
        assert_eq!(
            match_ble_device(
                &devices,
                Some(&selected),
                Some("00:00:00:00:00:00"),
                Some("UART")
            )
            .unwrap()
            .id,
            selected
        );
        assert!(matches!(
            match_ble_device(&devices, None, Some("00:00:00:00:00:00"), Some("UART")),
            Err(BleResolveError::AmbiguousDevice { .. })
        ));
        assert!(devices[0].persistent_address().is_none());
        devices[0].address = "12:34:56:78:9A:BC".into();
        devices[0].address_type = Some(AddressType::Random);
        assert!(devices[0].persistent_address().is_none());
        devices[0].address_type = Some(AddressType::Public);
        assert_eq!(devices[0].persistent_address(), Some("12:34:56:78:9A:BC"));
        assert_eq!(
            match_ble_device(&devices, None, Some("12:34:56:78:9a:bc"), Some("UART"))
                .unwrap()
                .id,
            devices[0].id
        );
        assert!(matches!(
            match_ble_device(&devices, None, Some("AB:CD:EF:01:23:45"), Some("UART")),
            Err(BleResolveError::NoDeviceMatched { .. })
        ));
    }

    fn characteristic(
        uuid: u128,
        properties: btleplug::api::CharPropFlags,
    ) -> btleplug::api::Characteristic {
        btleplug::api::Characteristic {
            uuid: uuid::Uuid::from_u128(uuid),
            service_uuid: uuid::Uuid::from_u128(0x0002),
            properties,
            descriptors: std::collections::BTreeSet::new(),
        }
    }

    #[test]
    fn select_channel_characteristics_handles_write_preferences_fallback_and_missing_roles() {
        let notify = characteristic(0x0001, btleplug::api::CharPropFlags::NOTIFY);
        let indicate = characteristic(0x0003, btleplug::api::CharPropFlags::INDICATE);
        let write = characteristic(0x0004, btleplug::api::CharPropFlags::WRITE);
        let wwr = characteristic(0x0005, btleplug::api::CharPropFlags::WRITE_WITHOUT_RESPONSE);
        let full = std::collections::BTreeSet::from([
            indicate,
            write.clone(),
            notify.clone(),
            wwr.clone(),
        ]);

        let (n, w, wt) = select_channel_characteristics(&full, true).unwrap();
        assert_eq!(
            (n.uuid, w.uuid, wt),
            (
                notify.uuid,
                wwr.uuid,
                btleplug::api::WriteType::WithoutResponse
            )
        );

        let (n, w, wt) = select_channel_characteristics(&full, false).unwrap();
        assert_eq!(
            (n.uuid, w.uuid, wt),
            (
                notify.uuid,
                write.uuid,
                btleplug::api::WriteType::WithResponse
            )
        );

        // Devices exposing only write-without-response must fall back instead of requesting WithResponse.
        let wwr_only = std::collections::BTreeSet::from([wwr.clone(), notify.clone()]);
        let (n, w, wt) = select_channel_characteristics(&wwr_only, false).unwrap();
        assert_eq!(
            (n.uuid, w.uuid, wt),
            (
                notify.uuid,
                wwr.uuid,
                btleplug::api::WriteType::WithoutResponse
            )
        );

        let read_only = std::collections::BTreeSet::from([characteristic(
            0x0001,
            btleplug::api::CharPropFlags::READ,
        )]);
        assert!(select_channel_characteristics(&read_only, true).is_none());
    }

    #[test]
    fn gatt_write_budget_excludes_att_header() {
        assert_eq!(gatt_write_budget(23), 20);
        assert_eq!(gatt_write_budget(513), 510);
        // A link that never negotiated past the header cannot carry payload.
        assert_eq!(gatt_write_budget(3), 0);
    }

    #[test]
    fn gatt_cccd_action_reference_counts_around_terminal_channel() {
        let terminal = uuid::Uuid::from_u128(0x0001);
        let other = uuid::Uuid::from_u128(0x0002);
        // The terminal stream owns its CCCD for the whole session lifetime.
        assert!(matches!(
            gatt_cccd_action(terminal, terminal, 0, 1),
            BleGattCccdAction::None
        ));
        assert!(matches!(
            gatt_cccd_action(other, terminal, 0, 1),
            BleGattCccdAction::Enable
        ));
        assert!(matches!(
            gatt_cccd_action(other, terminal, 1, 0),
            BleGattCccdAction::Disable
        ));
        assert!(matches!(
            gatt_cccd_action(other, terminal, 1, 2),
            BleGattCccdAction::None
        ));
        assert!(matches!(
            gatt_cccd_action(other, terminal, 2, 1),
            BleGattCccdAction::None
        ));
        assert!(matches!(
            gatt_cccd_action(other, terminal, 0, 0),
            BleGattCccdAction::None
        ));
    }

    fn gatt_service(
        uuid: u128,
        characteristics: &[btleplug::api::Characteristic],
    ) -> BleGattServiceInfo {
        BleGattServiceInfo {
            uuid: uuid::Uuid::from_u128(uuid),
            characteristics: characteristics
                .iter()
                .map(|characteristic| BleGattCharacteristicInfo {
                    uuid: characteristic.uuid,
                    properties: char_prop_flags_to_properties(characteristic.properties),
                })
                .collect(),
        }
    }

    #[test]
    fn find_gatt_characteristic_scopes_by_requested_service() {
        let default_service = uuid::Uuid::from_u128(0x0010);
        let other_service = uuid::Uuid::from_u128(0x0011);
        let default_char = characteristic(0x0020, btleplug::api::CharPropFlags::READ);
        let other_char = characteristic(0x0021, btleplug::api::CharPropFlags::READ);
        let services = vec![
            gatt_service(0x0010, &[default_char.clone()]),
            gatt_service(0x0011, &[other_char.clone()]),
        ];
        // An omitted service restricts the search to the session's service.
        assert_eq!(
            find_gatt_characteristic(&services, None, default_service, default_char.uuid),
            Some((default_service, BLE_GATT_PROPERTY_READ))
        );
        // An explicit service reaches characteristics outside the session's.
        assert_eq!(
            find_gatt_characteristic(
                &services,
                Some(other_service),
                default_service,
                other_char.uuid
            ),
            Some((other_service, BLE_GATT_PROPERTY_READ))
        );
        // A characteristic from another service must not leak through the
        // default scope, and vice versa.
        assert_eq!(
            find_gatt_characteristic(&services, None, default_service, other_char.uuid),
            None
        );
        assert_eq!(
            find_gatt_characteristic(
                &services,
                Some(other_service),
                default_service,
                default_char.uuid
            ),
            None
        );
    }

    #[test]
    fn char_prop_flags_map_onto_plugin_properties() {
        let flags = btleplug::api::CharPropFlags::READ
            | btleplug::api::CharPropFlags::WRITE_WITHOUT_RESPONSE
            | btleplug::api::CharPropFlags::NOTIFY;
        assert_eq!(
            char_prop_flags_to_properties(flags),
            BLE_GATT_PROPERTY_READ
                | BLE_GATT_PROPERTY_WRITE_WITHOUT_RESPONSE
                | BLE_GATT_PROPERTY_NOTIFY
        );
    }

    fn gatt_btleplug_service(
        uuid: u128,
        characteristics: &[btleplug::api::Characteristic],
    ) -> btleplug::api::Service {
        btleplug::api::Service {
            uuid: uuid::Uuid::from_u128(uuid),
            primary: true,
            characteristics: characteristics.iter().cloned().collect(),
        }
    }

    #[test]
    fn shared_state_publishes_discovery_and_roles() {
        let state = BleGattSharedState::new(
            uuid::Uuid::from_u128(0x0010),
            true,
            Some("Sensor Board".to_string()),
            "12:34:56:78:9A:BC".to_string(),
        );
        assert_eq!(state.negotiated_mtu(), None);
        assert!(!state.connected());
        let read_char = characteristic(0x0020, btleplug::api::CharPropFlags::READ);
        let services =
            std::collections::BTreeSet::from([gatt_btleplug_service(0x0010, &[read_char])]);
        state.publish_services(&services);
        state.set_negotiated_mtu(185);
        state
            .connected
            .store(true, std::sync::atomic::Ordering::Release);
        let table = state.services();
        assert_eq!(table.len(), 1);
        assert_eq!(table[0].uuid, uuid::Uuid::from_u128(0x0010));
        assert_eq!(table[0].characteristics.len(), 1);
        assert_eq!(
            table[0].characteristics[0].uuid,
            uuid::Uuid::from_u128(0x0020)
        );
        assert_eq!(
            table[0].characteristics[0].properties,
            BLE_GATT_PROPERTY_READ
        );
        assert_eq!(state.default_service_uuid(), uuid::Uuid::from_u128(0x0010));
        assert!(state.write_without_response());
        assert_eq!(state.device_name().as_deref(), Some("Sensor Board"));
        assert_eq!(state.device_address(), "12:34:56:78:9A:BC");
        assert_eq!(state.negotiated_mtu(), Some(185));
        assert!(state.connected());
    }

    #[tokio::test]
    async fn gatt_handle_reports_not_connected_when_worker_is_gone() {
        let state = Arc::new(BleGattSharedState::new(
            uuid::Uuid::from_u128(0x0010),
            true,
            None,
            "12:34:56:78:9A:BC".to_string(),
        ));
        let (command_tx, command_rx) = tokio::sync::mpsc::channel(16);
        drop(command_rx);
        let handle = BleGattHandle::new(command_tx, state);
        let error = handle
            .read(None, uuid::Uuid::from_u128(0x0020))
            .await
            .unwrap_err();
        assert_eq!(error, BleGattError::NotConnected);
        assert_eq!(error.code(), "ble_not_connected");
    }

    #[tokio::test]
    async fn gatt_abandoned_operations_release_worker_and_skip_queued_io() {
        let (mut response, receiver) = tokio::sync::oneshot::channel::<Result<(), BleGattError>>();
        let (started, started_rx) = tokio::sync::oneshot::channel();
        let worker = tokio::spawn(async move {
            wait_gatt_operation(&mut response, async {
                let _ = started.send(());
                std::future::pending().await
            })
            .await
        });
        started_rx.await.unwrap();
        drop(receiver);
        assert_eq!(
            tokio::time::timeout(Duration::from_secs(1), worker)
                .await
                .unwrap()
                .unwrap(),
            None
        );

        let (mut response, receiver) = tokio::sync::oneshot::channel::<Result<(), BleGattError>>();
        drop(receiver);
        let mut executed = false;
        let result = wait_gatt_operation(&mut response, async {
            executed = true;
            Ok(())
        })
        .await;
        assert_eq!(result, None);
        assert!(!executed, "expired queued writes must not reach the device");

        let (mut response, _receiver) = tokio::sync::oneshot::channel();
        assert_eq!(
            wait_gatt_operation(&mut response, async { Ok(vec![0x12, 0x34]) }).await,
            Some(Ok(vec![0x12, 0x34]))
        );
    }

    #[test]
    fn gatt_notifications_reject_uuid_collisions_across_services() {
        let uuid = uuid::Uuid::from_u128(0x20);
        let mut services = vec![BleGattServiceInfo {
            uuid: uuid::Uuid::from_u128(0x10),
            characteristics: vec![BleGattCharacteristicInfo {
                uuid,
                properties: BLE_GATT_PROPERTY_NOTIFY,
            }],
        }];
        assert!(gatt_notification_is_unambiguous(&services, uuid));
        services.push(BleGattServiceInfo {
            uuid: uuid::Uuid::from_u128(0x11),
            characteristics: services[0].characteristics.clone(),
        });
        assert!(!gatt_notification_is_unambiguous(&services, uuid));
        assert!(!gatt_notification_is_unambiguous(
            &services,
            uuid::Uuid::from_u128(0x21)
        ));
    }

    #[tokio::test]
    async fn gatt_handle_round_trips_commands_through_worker_channel() {
        let state = Arc::new(BleGattSharedState::new(
            uuid::Uuid::from_u128(0x0010),
            true,
            None,
            "12:34:56:78:9A:BC".to_string(),
        ));
        let (command_tx, mut command_rx) = tokio::sync::mpsc::channel(16);
        let handle = BleGattHandle::new(command_tx, state);
        let worker = tokio::spawn(async move {
            match command_rx.recv().await.expect("read command") {
                BleGattCommand::Read {
                    service_uuid,
                    characteristic_uuid,
                    response_tx,
                } => {
                    assert_eq!(service_uuid, None);
                    assert_eq!(characteristic_uuid, uuid::Uuid::from_u128(0x0020));
                    let _ = response_tx.send(Ok(vec![0x01, 0xa0]));
                }
                _ => panic!("expected Read command first"),
            }
            match command_rx.recv().await.expect("subscribe command") {
                BleGattCommand::NotifySubscribe {
                    service_uuid,
                    characteristic_uuid,
                    sender,
                    response_tx,
                } => {
                    assert_eq!(service_uuid, None);
                    assert_eq!(characteristic_uuid, uuid::Uuid::from_u128(0x0021));
                    let _ = sender.send(vec![0xff]).await;
                    let _ = response_tx.send(Ok(7));
                }
                _ => panic!("expected NotifySubscribe command second"),
            }
        });

        let data = handle
            .read(None, uuid::Uuid::from_u128(0x0020))
            .await
            .unwrap();
        assert_eq!(data, vec![0x01, 0xa0]);

        let (notify_tx, mut notify_rx) = tokio::sync::mpsc::channel(4);
        let route_id = handle
            .notify_subscribe(None, uuid::Uuid::from_u128(0x0021), notify_tx)
            .await
            .unwrap();
        assert_eq!(route_id, 7);
        assert_eq!(notify_rx.recv().await.as_deref(), Some(&[0xff][..]));

        worker.await.unwrap();
    }

    #[tokio::test]
    async fn dispatch_gatt_notification_fans_out_and_drops_on_full_queue() {
        let uuid = uuid::Uuid::from_u128(0x0020);
        let service = uuid::Uuid::from_u128(0x0010);
        let (first_tx, mut first_rx) = tokio::sync::mpsc::channel(1);
        let (second_tx, mut second_rx) = tokio::sync::mpsc::channel(1);
        let mut routes = std::collections::HashMap::new();
        routes.insert(
            uuid,
            vec![
                BleGattNotifyRoute {
                    id: 1,
                    sender: first_tx,
                    service_uuid: service,
                },
                BleGattNotifyRoute {
                    id: 2,
                    sender: second_tx,
                    service_uuid: service,
                },
            ],
        );
        dispatch_gatt_notification(&routes, service, uuid, b"first");
        assert_eq!(first_rx.recv().await.as_deref(), Some(b"first".as_slice()));
        assert_eq!(second_rx.recv().await.as_deref(), Some(b"first".as_slice()));
        // A full route queue drops the newest payload instead of stalling the
        // radio path; the queued payload survives for the consumer.
        dispatch_gatt_notification(&routes, service, uuid, b"second");
        dispatch_gatt_notification(&routes, service, uuid, b"third");
        assert_eq!(first_rx.recv().await.as_deref(), Some(b"second".as_slice()));
        assert_eq!(
            second_rx.recv().await.as_deref(),
            Some(b"second".as_slice())
        );
    }
}
