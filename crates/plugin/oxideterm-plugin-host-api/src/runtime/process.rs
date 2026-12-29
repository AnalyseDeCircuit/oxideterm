//! Stdio process runtime bridge for native plugins.
//!
//! The host-api crate owns process startup, protocol frame IO, returnable host
//! calls, and lifecycle timeout handling so the GPUI workspace only reacts to
//! validated runtime effects.

use super::*;
use crate::ssh_stream::{MAX_STREAMS_PER_PLUGIN, SshStreamRegistry, stream_wait_budget};
use tokio::sync::{Notify, mpsc};

use std::sync::atomic::{AtomicBool, Ordering};

const PROCESS_OUTPUT_QUEUE_CAPACITY: usize = 32;
/// Matches the Wasm runtime response cap so a runaway process plugin cannot
/// cause unbounded heap allocation before frame validation runs.
pub(super) const PROCESS_MAX_OUTPUT_FRAME_BYTES: usize = 16 * 1024 * 1024;
// Keep one maximum frame of headroom while the previous one is decoded.
// The decoded batch has its own limit so it cannot starve its own response.
const PROCESS_OUTPUT_BYTES: usize = 2 * PROCESS_MAX_OUTPUT_FRAME_BYTES;
const PROCESS_BATCH_FRAMES: usize = 4096;
const PROCESS_STALE_REQUEST_ID_CAPACITY: usize = 64;

enum QueuedFrame {
    Output {
        line: Zeroizing<String>,
        _permit: tokio::sync::OwnedSemaphorePermit,
    },
    StreamReply(Option<PluginHostResponseOwner>),
}

struct Exchange<'a> {
    process: &'a mut NativeProcessPluginRuntime,
    completed: bool,
}

impl Drop for Exchange<'_> {
    fn drop(&mut self) {
        let process = &mut self.process;
        if !self.completed {
            // Cancellation can leave a partial line in stdin. Never resume that
            // stream or apply accumulated effects to a later command.
            process.interrupted = true;
            process.shutdown_streams();
            process.stdin.take();
            process.output.take();
            if let Some(child) = process.child.as_mut() {
                let _ = child.start_kill();
            }
            process.outbound_messages.clear();
            process.outbound_effects.clear();
            process.batch_bytes = 0;
            process.stale_request_ids.clear();
        }
        process.exchanging.store(false, Ordering::Release);
        if process.has_pending_output() {
            process.output_wake.notify_one();
        }
    }
}

const EXECUTABLE_BUSY_RETRY_DELAYS_MS: [u64; 5] = [5, 10, 20, 40, 80];

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x08000000;

fn build_process_command(executable: &Path) -> Result<tokio::process::Command, PluginError> {
    #[cfg(windows)]
    let executable = oxideterm_local_command::windows_batch_launch_path(executable)
        .map_err(|error| PluginError::runtime("process_spawn_failed", error.to_string()))?;
    Ok(tokio::process::Command::new(executable.as_os_str()))
}

pub(super) async fn read_bounded_process_output_line<R: tokio::io::AsyncBufRead + Unpin>(
    reader: &mut R,
    max_bytes: usize,
) -> Result<Option<Zeroizing<String>>, PluginError> {
    let mut bytes = Zeroizing::new(Vec::new());
    let mut limited = tokio::io::AsyncReadExt::take(reader, (max_bytes as u64).saturating_add(1));
    let read = limited.read_until(b'\n', &mut bytes).await.map_err(|_| {
        PluginError::runtime(
            "process_response_read_failed",
            "Cannot read native plugin output",
        )
    })?;
    if read == 0 {
        return Ok(None);
    }
    if bytes.len() > max_bytes {
        return Err(PluginError::protocol(
            "process_output_frame_too_large",
            format!("Native plugin output frame exceeds {max_bytes} bytes"),
        ));
    }
    let raw = std::mem::take(&mut *bytes);
    match String::from_utf8(raw) {
        Ok(line) => Ok(Some(Zeroizing::new(line))),
        Err(error) => {
            let mut invalid = error.into_bytes();
            zeroize::Zeroize::zeroize(&mut invalid);
            Err(PluginError::runtime(
                "process_response_read_failed",
                "Cannot read native plugin output",
            ))
        }
    }
}

pub(super) async fn retry_on_executable_file_busy<T>(
    mut spawn: impl FnMut() -> std::io::Result<T>,
) -> std::io::Result<T> {
    let mut retries = EXECUTABLE_BUSY_RETRY_DELAYS_MS.into_iter();
    loop {
        match spawn() {
            Ok(value) => return Ok(value),
            // On Linux, a concurrent fork() in another thread can temporarily inherit
            // a just-closed write fd for a newly unpacked or written executable,
            // causing execve() to fail transiently with ETXTBSY until the child execs.
            Err(error) if error.kind() == std::io::ErrorKind::ExecutableFileBusy => {
                let Some(delay_ms) = retries.next() else {
                    return Err(error);
                };
                tokio::time::sleep(Duration::from_millis(delay_ms)).await;
            }
            Err(error) => return Err(error),
        }
    }
}

pub struct NativeProcessPluginRuntime {
    plugin_id: String,
    pub(super) ssh_streams: SshStreamRegistry,
    stream_calls: tokio::task::JoinSet<()>,
    pending_stream_calls: usize,
    stream_replies: Option<mpsc::WeakSender<Result<QueuedFrame, PluginError>>>,
    pub(super) discovery_resources: super::discovery_resources::DiscoveryResources,
    pub(super) discovery_invalidation_sink: Option<Arc<dyn Fn(PluginEvent) + Send + Sync>>,
    pub(super) discovery_providers:
        Vec<oxideterm_plugin_manifest::discovery::NativePluginDiscoveryProviderDef>,
    pub(super) next_discovery_request: u64,
    plugin_dir: PathBuf,
    entry: String,
    pub(super) supervisor: PluginRuntimeSupervisorState,
    pub(super) generation: u64,
    pub(super) last_completed_discovery_request: u64,
    pub(super) child: Option<Child>,
    stdin: Option<ChildStdin>,
    output: Option<mpsc::Receiver<Result<QueuedFrame, PluginError>>>,
    exchanging: Arc<AtomicBool>,
    interrupted: bool,
    batch_bytes: usize,
    sequence: u64,
    stale_request_ids: VecDeque<String>,
    output_reader: Option<tokio::task::JoinHandle<()>>,
    stderr_reader: Option<tokio::task::JoinHandle<()>>,
    output_wake: Arc<Notify>,
    outbound_messages: VecDeque<PluginOutboundMessage>,
    outbound_effects: VecDeque<PluginOutboundEffect>,
    host_call_handler: Option<PluginHostCallHandler>,
}

struct ProcessPluginRequestOwner(PluginRequest);

impl std::ops::Deref for ProcessPluginRequestOwner {
    type Target = PluginRequest;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl Drop for ProcessPluginRequestOwner {
    fn drop(&mut self) {
        self.0.zeroize_sensitive_host_call_args();
        if let PluginRequestKind::SendEvent { event } = &mut self.0.kind {
            oxideterm_plugin_protocol::zeroize_json_value(&mut event.payload);
        }
    }
}

impl NativeProcessPluginRuntime {
    pub fn new(
        plugin_id: impl Into<String>,
        plugin_dir: impl Into<PathBuf>,
        entry: impl Into<String>,
        lifecycle_timeout: Duration,
    ) -> Self {
        let plugin_id = plugin_id.into();
        Self {
            plugin_id: plugin_id.clone(),
            ssh_streams: SshStreamRegistry::default(),
            stream_calls: tokio::task::JoinSet::new(),
            pending_stream_calls: 0,
            stream_replies: None,
            plugin_dir: plugin_dir.into(),
            discovery_resources: Default::default(),
            discovery_invalidation_sink: None,
            discovery_providers: Vec::new(),
            next_discovery_request: 0,
            entry: entry.into(),
            supervisor: PluginRuntimeSupervisorState::new(plugin_id, lifecycle_timeout),
            generation: 0,
            last_completed_discovery_request: 0,
            child: None,
            stdin: None,
            output: None,
            exchanging: Arc::new(AtomicBool::new(false)),
            interrupted: false,
            batch_bytes: 0,
            sequence: 0,
            stale_request_ids: VecDeque::new(),
            output_reader: None,
            stderr_reader: None,
            output_wake: Arc::new(Notify::new()),
            outbound_messages: VecDeque::new(),
            outbound_effects: VecDeque::new(),
            host_call_handler: None,
        }
    }

    pub fn set_host_call_handler(&mut self, handler: PluginHostCallHandler) {
        // Returnable host calls are optional at the transport layer. Existing
        // Phase 3 plugins that only emit one-way effects keep the same behavior,
        // while Phase 4 APIs such as storage.get can opt into request/response.
        self.host_call_handler = Some(handler);
    }

    pub fn set_output_wake(&mut self, wake: Arc<Notify>) {
        self.output_wake = wake;
    }

    pub fn drain_outbound_messages(&mut self) -> Vec<PluginOutboundMessage> {
        // Tauri ctx registration calls mutate the plugin store during
        // activate(). Native process plugins emit the equivalent mutations as
        // host-owned outbound frames; the Workspace registry applies them after
        // the transport validates ownership and protocol shape.
        self.batch_bytes = 0;
        self.outbound_messages.drain(..).collect()
    }

    pub fn drain_outbound_effects(&mut self) -> Vec<PluginOutboundEffect> {
        // Effects are the transport-neutral handoff for WorkspaceApp. They let
        // Phase 4 host APIs such as ui.showToast attach without re-reading or
        // re-validating raw process stdout.
        self.outbound_effects.drain(..).collect()
    }

    fn start_process<'a>(&'a mut self) -> PluginRuntimeFuture<'a, ()> {
        Box::pin(async move {
            let executable = resolve_process_runtime_entry(&self.plugin_dir, &self.entry)?;
            self.supervisor.start_activation();
            // Process plugins communicate over host-owned stdio. Do not inherit
            // workspace stdio, because plugin logs/results must be captured and
            // classified by the runtime bridge instead of leaking to the app.
            let mut command = build_process_command(&executable)?;
            command
                .current_dir(&self.plugin_dir)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .kill_on_drop(true);
            #[cfg(windows)]
            {
                // Windows GUI launches must not flash a console window for
                // process-backed plugins; stdio remains captured via pipes.
                command.creation_flags(CREATE_NO_WINDOW);
            }
            let plugin_label = self
                .plugin_dir
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("<plugin>")
                .to_owned();
            let mut child = retry_on_executable_file_busy(|| command.spawn())
                .await
                .map_err(|error| {
                    tracing::error!(
                        plugin = %plugin_label,
                        entry = %self.entry,
                        error = %error,
                        "Failed to start native plugin process"
                    );
                    PluginError::runtime(
                        "process_spawn_failed",
                        format!("Cannot start native plugin process: {error}"),
                    )
                })?;
            tracing::info!(
                plugin = %plugin_label,
                entry = %self.entry,
                pid = child.id(),
                "Started native plugin process"
            );
            let stdin = child.stdin.take().ok_or_else(|| {
                PluginError::runtime(
                    "process_stdin_unavailable",
                    "Native plugin process did not expose stdin",
                )
            })?;
            let stdout = child.stdout.take().ok_or_else(|| {
                PluginError::runtime(
                    "process_stdout_unavailable",
                    "Native plugin process did not expose stdout",
                )
            })?;
            // Raw frames retain zeroizing ownership until consumed. The bounded
            // queue applies pipe backpressure without blocking the UI thread.
            let (output_tx, output_rx) = mpsc::channel(PROCESS_OUTPUT_QUEUE_CAPACITY);
            self.stream_replies = Some(output_tx.downgrade());
            let streams = self.ssh_streams.clone();
            let plugin_id = self.plugin_id.clone();
            let wake = self.output_wake.clone();
            let exchanging = self.exchanging.clone();
            let bytes = Arc::new(tokio::sync::Semaphore::new(PROCESS_OUTPUT_BYTES));
            self.output_reader = Some(tokio::spawn(async move {
                let mut stdout = BufReader::new(stdout);
                loop {
                    let frame = match read_bounded_process_output_line(
                        &mut stdout,
                        PROCESS_MAX_OUTPUT_FRAME_BYTES,
                    )
                    .await
                    {
                        Ok(Some(line)) => {
                            let Ok(permit) =
                                bytes.clone().acquire_many_owned(line.len() as u32).await
                            else {
                                break;
                            };
                            Ok(QueuedFrame::Output {
                                line,
                                _permit: permit,
                            })
                        }
                        Ok(None) => Err(PluginError::runtime(
                            "process_exited",
                            "Native plugin process closed stdout",
                        )),
                        Err(error) => Err(error),
                    };
                    let ended = frame.is_err();
                    if ended {
                        // An idle crash must release leases even before the host
                        // drains its output queue or finishes a pending call.
                        streams.shutdown(&plugin_id);
                    }
                    if output_tx.send(frame).await.is_err() {
                        break;
                    }
                    if !exchanging.load(Ordering::Acquire) {
                        wake.notify_one();
                    }
                    if ended {
                        break;
                    }
                }
            }));
            if let Some(stderr) = child.stderr.take() {
                let stderr_plugin = plugin_label.clone();
                // Forward bounded, redacted plugin stderr lines into tracing so crashes
                // and protocol errors appear in oxideterm-native.log without retaining secrets
                // or letting verbose plugins block on a full pipe.
                self.stderr_reader = Some(tokio::spawn(async move {
                    const MAX_LOGGED_LINES: usize = 200;
                    const MAX_LINE_BYTES: usize = 1024;
                    let mut reader = BufReader::new(stderr);
                    let mut logged = 0usize;
                    let mut buf = Vec::new();
                    loop {
                        buf.clear();
                        match tokio::io::AsyncBufReadExt::read_until(&mut reader, b'\n', &mut buf)
                            .await
                        {
                            Ok(0) | Err(_) => break,
                            Ok(_) => {
                                if logged < MAX_LOGGED_LINES {
                                    let truncated = if buf.len() > MAX_LINE_BYTES {
                                        &buf[..MAX_LINE_BYTES]
                                    } else {
                                        &buf[..]
                                    };
                                    let raw = String::from_utf8_lossy(truncated);
                                    let trimmed = raw.trim();
                                    if !trimmed.is_empty() {
                                        let redacted = oxideterm_audit::redact(trimmed);
                                        tracing::warn!(
                                            plugin = %stderr_plugin,
                                            stderr = %redacted.as_str(),
                                            "Native plugin stderr"
                                        );
                                        logged += 1;
                                        if logged == MAX_LOGGED_LINES {
                                            tracing::warn!(
                                                plugin = %stderr_plugin,
                                                max_lines = MAX_LOGGED_LINES,
                                                "Native plugin stderr logging capped; draining remaining output"
                                            );
                                        }
                                    }
                                }
                            }
                        }
                    }
                }));
            }
            self.child = Some(child);
            self.stdin = Some(stdin);
            self.output = Some(output_rx);
            Ok(())
        })
    }

    fn shutdown_streams(&mut self) {
        self.ssh_streams.shutdown(&self.plugin_id);
        self.stream_calls.abort_all();
        self.pending_stream_calls = 0;
        self.stream_replies.take();
    }

    fn stop_process<'a>(&'a mut self) -> PluginRuntimeFuture<'a, PluginResponse> {
        Box::pin(async move {
            self.supervisor.start_deactivation();
            self.shutdown_streams();
            self.stdin.take();
            self.output.take();
            if let Some(task) = self.output_reader.take() {
                task.abort();
            }
            if let Some(task) = self.stderr_reader.take() {
                task.abort();
            }
            if let Some(mut child) = self.child.take() {
                let _ = child.kill().await;
            }
            self.supervisor.kill();
            Ok(PluginResponse::ok(
                "process.kill",
                serde_json::json!({ "state": "killed" }),
            ))
        })
    }

    fn record_stale_request_id(&mut self, request_id: String) {
        if self.stale_request_ids.len() >= PROCESS_STALE_REQUEST_ID_CAPACITY {
            self.stale_request_ids.pop_front();
        }
        self.stale_request_ids.push_back(request_id);
    }

    fn consume_stale_response(&mut self, envelope_id: Option<&str>, response_id: &str) -> bool {
        if envelope_id != Some(response_id) {
            return false;
        }
        let Some(position) = self
            .stale_request_ids
            .iter()
            .position(|stale| stale == response_id)
        else {
            return false;
        };
        self.stale_request_ids.remove(position);
        true
    }

    pub(super) fn has_pending_output(&self) -> bool {
        self.interrupted || self.output.as_ref().is_some_and(|queue| !queue.is_empty())
    }

    /// Consume unsolicited frames without sending a request or waiting for more data.
    pub async fn receive_pending_output(&mut self) -> Result<(), PluginError> {
        if std::mem::take(&mut self.interrupted) {
            return Err(PluginError::runtime(
                "process_interrupted",
                "Plugin request interrupted",
            ));
        }
        for _ in 0..PROCESS_OUTPUT_QUEUE_CAPACITY {
            let frame = match self.output.as_mut().map(|output| output.try_recv()) {
                Some(Ok(frame)) => frame?,
                _ => return Ok(()),
            };
            let QueuedFrame::Output { line, .. } = frame else {
                self.deliver_stream_reply(frame).await?;
                continue;
            };
            match decode_process_output_frame(&line)? {
                PluginProcessFrame::Outbound(message) => {
                    self.accept_outbound(message, line.len()).await?
                }
                PluginProcessFrame::Response {
                    envelope_request_id,
                    response,
                } => {
                    let duplicate = self
                        .is_completed_discovery_ready(envelope_request_id.as_deref(), &response)
                        || self.consume_stale_response(
                            envelope_request_id.as_deref(),
                            &response.request_id,
                        );
                    let _owner = PluginHostResponseOwner(response);
                    if duplicate {
                        continue;
                    }
                    return Err(PluginError::protocol(
                        "process_response_request_mismatch",
                        "Unexpected native plugin response while idle",
                    ));
                }
            }
        }
        if self.has_pending_output() {
            self.output_wake.notify_one();
        }
        Ok(())
    }

    fn call_process_request<'a>(
        &'a mut self,
        request: PluginRequest,
    ) -> PluginRuntimeFuture<'a, PluginResponse> {
        Box::pin(async move {
            let mut request = request;
            // Activation and discovery have their own correlation contracts.
            // Keep the original first ID and never reuse it on this pipe.
            let is_sequenced_rpc = matches!(
                &request.kind,
                PluginRequestKind::DispatchCommand { .. } | PluginRequestKind::SendEvent { .. }
            ) && !request.request_id.starts_with("discovery:");
            if is_sequenced_rpc {
                self.sequence = self.sequence.checked_add(1).ok_or_else(|| {
                    PluginError::runtime(
                        "process_sequence_exhausted",
                        "Plugin request ID exhausted",
                    )
                })?;
                if self.sequence > 1 {
                    request.request_id = format!("rpc:{}:{}", self.sequence, request.request_id);
                }
            }
            let request_id = request.request_id.clone();
            let timeout = request
                .timeout_ms
                .map(Duration::from_millis)
                .unwrap_or_else(|| self.supervisor.lifecycle_timeout());
            self.exchanging.store(true, Ordering::Release);
            let mut exchange = Exchange {
                process: self,
                completed: false,
            };
            let started = Instant::now();
            time::timeout(timeout, exchange.process.write_process_request(request))
                .await
                .map_err(|_| Self::response_timeout(timeout))??;
            let result = exchange
                .process
                .read_process_response(&request_id, timeout, started)
                .await;
            match &result {
                Ok(_) => {
                    exchange.completed = true;
                }
                // A single timed-out or oversized RPC must not kill the whole plugin
                // process (and all other open connections sharing it) once the request
                // line was cleanly written; track its unique ID so a late reply is ignored.
                Err(error)
                    if is_sequenced_rpc
                        && matches!(
                            error.code.as_str(),
                            "process_response_timeout" | "process_output_batch_too_large"
                        ) =>
                {
                    exchange.process.record_stale_request_id(request_id);
                    exchange.process.outbound_messages.clear();
                    exchange.process.outbound_effects.clear();
                    exchange.process.batch_bytes = 0;
                    exchange.completed = true;
                }
                Err(_) => {}
            }
            result
        })
    }

    async fn write_process_request(&mut self, request: PluginRequest) -> Result<(), PluginError> {
        let request = ProcessPluginRequestOwner(request);
        let stdin = self.stdin.as_mut().ok_or_else(|| {
            PluginError::runtime(
                "process_stdin_closed",
                "Native plugin process stdin is not available",
            )
        })?;
        let envelope = PluginProtocolEnvelope::new(Some(request.request_id.clone()), &*request);
        let mut line = Zeroizing::new(serde_json::to_vec(&envelope).map_err(|error| {
            PluginError::protocol(
                "process_request_encode_failed",
                format!("Cannot encode native plugin request: {error}"),
            )
        })?);
        line.push(b'\n');
        stdin.write_all(&line).await.map_err(|error| {
            PluginError::runtime(
                "process_request_write_failed",
                format!("Cannot write native plugin request: {error}"),
            )
        })?;
        stdin.flush().await.map_err(|error| {
            PluginError::runtime(
                "process_request_flush_failed",
                format!("Cannot flush native plugin request: {error}"),
            )
        })
    }

    async fn write_process_host_frame(
        &mut self,
        request_id: &str,
        payload: &(impl serde::Serialize + Sync),
    ) -> Result<(), PluginError> {
        let stdin = self.stdin.as_mut().ok_or_else(|| {
            PluginError::runtime(
                "process_stdin_closed",
                "Native plugin process stdin is not available",
            )
        })?;
        let envelope = PluginProtocolEnvelope::new(Some(request_id.to_owned()), payload);
        let mut line = Zeroizing::new(serde_json::to_vec(&envelope).map_err(|error| {
            PluginError::protocol(
                "process_host_response_encode_failed",
                format!("Cannot encode native plugin host-call response: {error}"),
            )
        })?);
        line.push(b'\n');
        // User approval may pause the RPC clock, but writing the progress or
        // result frame to an unresponsive child must still be bounded.
        let timeout = self.supervisor.lifecycle_timeout();
        time::timeout(timeout, async {
            stdin.write_all(&line).await.map_err(|error| {
                PluginError::runtime(
                    "process_host_response_write_failed",
                    format!("Cannot write native plugin host-call response: {error}"),
                )
            })?;
            stdin.flush().await.map_err(|error| {
                PluginError::runtime(
                    "process_host_response_flush_failed",
                    format!("Cannot flush native plugin host-call response: {error}"),
                )
            })
        })
        .await
        .map_err(|_| Self::response_timeout(timeout))?
    }

    fn response_timeout(timeout: Duration) -> PluginError {
        PluginError::runtime(
            "process_response_timeout",
            format!(
                "Native plugin process did not respond within {}ms",
                timeout.as_millis()
            ),
        )
    }

    async fn read_process_response(
        &mut self,
        request_id: &str,
        timeout: Duration,
        mut started_at: Instant,
    ) -> Result<PluginResponse, PluginError> {
        // The ordinary RPC budget can be shorter than a single stream read.
        // Charge only time waiting for outstanding I/O, with one cap per RPC.
        let mut stream_budget = stream_wait_budget();
        loop {
            let remaining = timeout
                .checked_sub(started_at.elapsed())
                .ok_or_else(|| Self::response_timeout(timeout))?;
            let waiting = (self.pending_stream_calls > 0).then(Instant::now);
            let line = {
                let output = self.output.as_mut().ok_or_else(|| {
                    PluginError::runtime(
                        "process_stdout_closed",
                        "Native plugin process stdout is not available",
                    )
                })?;
                let allowance = if waiting.is_some() {
                    stream_budget
                } else {
                    Duration::ZERO
                };
                time::timeout(remaining.saturating_add(allowance), output.recv())
                    .await
                    .map_err(|_| {
                        PluginError::runtime(
                            "process_response_timeout",
                            format!(
                                "Native plugin process did not respond within {}ms",
                                timeout.as_millis()
                            ),
                        )
                    })?
                    .ok_or_else(|| {
                        PluginError::runtime(
                            "process_exited",
                            "Native plugin process closed stdout before responding",
                        )
                    })??
            };
            if let Some(waiting) = waiting {
                let spent = waiting.elapsed().min(stream_budget);
                started_at += spent;
                stream_budget -= spent;
            }
            let QueuedFrame::Output { line, .. } = line else {
                self.deliver_stream_reply(line).await?;
                continue;
            };
            let frame = decode_process_output_frame(&line);
            let size = line.len();
            drop(line);
            match frame? {
                PluginProcessFrame::Response {
                    envelope_request_id,
                    response,
                } => {
                    if envelope_request_id.as_deref() != Some(request_id)
                        || response.request_id != request_id
                    {
                        let duplicate = self.is_completed_discovery_ready(
                            envelope_request_id.as_deref(),
                            &response,
                        ) || self.consume_stale_response(
                            envelope_request_id.as_deref(),
                            &response.request_id,
                        );
                        let _owner = PluginHostResponseOwner(response);
                        if duplicate {
                            continue;
                        }
                        return Err(PluginError::protocol(
                            "process_response_request_mismatch",
                            format!(
                                "Native plugin response request id mismatch; expected \"{request_id}\""
                            ),
                        ));
                    }
                    return Ok(response);
                }
                PluginProcessFrame::Outbound(message) => {
                    let remaining = timeout
                        .checked_sub(started_at.elapsed())
                        .ok_or_else(|| Self::response_timeout(timeout))?;
                    // Waiting for a human to approve a prompt is not plugin execution.
                    if matches!(&message, PluginOutboundMessage::CallHostApi { namespace, method, .. }
                        if (namespace == "ui" && method == "showConfirm") || (namespace == "secrets" && matches!(method.as_str(), "get" | "getMany")))
                    {
                        let approval = Instant::now();
                        self.accept_outbound(message, size).await?;
                        started_at += approval.elapsed();
                    } else {
                        time::timeout(remaining, self.accept_outbound(message, size))
                            .await
                            .map_err(|_| Self::response_timeout(timeout))??;
                    }
                }
            }
        }
    }

    fn is_completed_discovery_ready(
        &self,
        envelope_id: Option<&str>,
        response: &PluginResponse,
    ) -> bool {
        if envelope_id != Some(response.request_id.as_str())
            || !matches!(&response.result, PluginResponseResult::Ok { value } if value.get("kind").and_then(Value::as_str) == Some("ready"))
        {
            return false;
        }
        // The process has one in-flight RPC. Its generation and completed sequence
        // distinguish obsolete deliveries without retaining one ID per opened session.
        let Some((generation, sequence)) = response
            .request_id
            .strip_prefix("discovery:")
            .and_then(|id| id.split_once(':'))
        else {
            return false;
        };
        generation == self.generation.to_string()
            && sequence.parse::<u64>().is_ok_and(|n| {
                n > 0 && n <= self.last_completed_discovery_request && sequence == n.to_string()
            })
    }

    async fn accept_outbound(
        &mut self,
        message: PluginOutboundMessage,
        size: usize,
    ) -> Result<(), PluginError> {
        // Sessions must see revocation even while another source is waiting on an RPC.
        // Keeping it in ordered output also prevents a ready response overtaking it.
        if let PluginOutboundMessage::EmitEvent { event } = &message
            && event.name == permissions::DISCOVERY_INSTANCE_INVALIDATED
            && let Some(sink) = &self.discovery_invalidation_sink
        {
            permissions::validate_discovery_invalidation(event, &self.discovery_providers)?;
            sink(event.clone());
        }
        if message.host_call_sensitivity().is_sensitive()
            || matches!(&message, PluginOutboundMessage::CallHostApi { namespace, .. } if namespace == "sshStream")
        {
            // Neither credentials nor arbitrary tunneled bytes belong in UI effect queues.
            return self.handle_sensitive_host_call(message).await;
        }
        if self.outbound_messages.len() >= PROCESS_BATCH_FRAMES
            || size > PROCESS_OUTPUT_BYTES - self.batch_bytes
        {
            return Err(PluginError::protocol(
                "process_output_batch_too_large",
                "Plugin output batch exceeds the permitted size",
            ));
        }
        self.batch_bytes += size;
        let supervisor_message = message.clone_public().ok_or_else(|| {
            PluginError::protocol(
                "sensitive_host_call_clone_rejected",
                "Sensitive host calls cannot enter the outbound audit path",
            )
        })?;
        let effect = self
            .supervisor
            .handle_outbound_message(supervisor_message)
            .map_err(|error| {
                PluginError::protocol(
                    "process_outbound_rejected",
                    format!("Native plugin outbound frame rejected: {}", error.message),
                )
            })?;
        let response = self.returnable_host_call_response(&message).await?;
        self.outbound_messages.push_back(message);
        self.outbound_effects.push_back(effect);
        if let Some(response) = response {
            self.write_process_host_frame(&response.0.request_id, &response.0)
                .await?;
        }
        Ok(())
    }

    async fn returnable_host_call_response(
        &self,
        message: &PluginOutboundMessage,
    ) -> Result<Option<PluginHostResponseOwner>, PluginError> {
        let PluginOutboundMessage::CallHostApi {
            request_id,
            namespace,
            method,
            args,
        } = message
        else {
            return Ok(None);
        };
        let Some(handler) = &self.host_call_handler else {
            return Ok(None);
        };
        Self::run_host_call(
            handler.clone(),
            PluginHostCall {
                request_id: request_id.clone(),
                namespace: namespace.clone(),
                method: method.clone(),
                args: args.as_ref().clone(),
            },
        )
        .await
    }

    async fn run_host_call(
        handler: PluginHostCallHandler,
        call: PluginHostCall,
    ) -> Result<Option<PluginHostResponseOwner>, PluginError> {
        let context = oxideterm_audit::AuditContext::current_request();
        let mut pending = PendingSecretRead(Some(call));
        let (sender, receiver) = tokio::sync::oneshot::channel();
        tokio::task::spawn_blocking(move || {
            if sender.is_closed() {
                return;
            }
            let response =
                oxideterm_audit::AuditContext::with_sync_request(context.as_ref(), || {
                    handler(pending.take(), &|_| {}).map(PluginHostResponseOwner)
                });
            let _ = sender.send(response);
        });
        receiver
            .await
            .map_err(|_| PluginError::runtime("host_call_failed", "Plugin host call interrupted"))
    }

    async fn deliver_stream_reply(&mut self, frame: QueuedFrame) -> Result<(), PluginError> {
        self.pending_stream_calls = self.pending_stream_calls.saturating_sub(1);
        if let QueuedFrame::StreamReply(Some(response)) = frame {
            self.write_process_host_frame(&response.0.request_id, &response.0)
                .await?;
        }
        Ok(())
    }

    // Reading stdout must continue while a read waits for a peer that may
    // need a subsequent write. Only this process loop writes replies to stdin.
    async fn queue_stream_call(
        &mut self,
        handler: PluginHostCallHandler,
        mut call: PluginHostCall,
    ) -> Result<(), PluginError> {
        while let Some(done) = self.stream_calls.try_join_next() {
            done.map_err(|_| PluginError::runtime("host_call_failed", "SSH stream worker failed"))?;
        }
        if self.pending_stream_calls >= MAX_STREAMS_PER_PLUGIN {
            call.zeroize_args();
            let response = PluginResponse::error(
                call.request_id,
                PluginError::runtime("ssh_stream_busy", "Too many pending SSH stream calls"),
            );
            return self
                .write_process_host_frame(&response.request_id, &response)
                .await;
        }
        let Some(sender) = self
            .stream_replies
            .as_ref()
            .and_then(mpsc::WeakSender::upgrade)
        else {
            call.zeroize_args();
            return Err(PluginError::runtime(
                "process_exited",
                "Plugin process exited",
            ));
        };
        let wake = self.output_wake.clone();
        let context = oxideterm_audit::AuditContext::current_request();
        self.pending_stream_calls += 1;
        self.stream_calls
            .spawn(oxideterm_audit::AuditContext::scope_optional(
                context,
                async move {
                    let reply = Self::run_host_call(handler, call)
                        .await
                        .map(QueuedFrame::StreamReply);
                    if sender.send(reply).await.is_ok() {
                        wake.notify_one();
                    }
                },
            ));
        Ok(())
    }

    async fn handle_sensitive_host_call(
        &mut self,
        message: PluginOutboundMessage,
    ) -> Result<(), PluginError> {
        let PluginOutboundMessage::CallHostApi {
            request_id,
            namespace,
            method,
            args,
        } = message
        else {
            return Ok(());
        };
        let mut call = PluginHostCall {
            request_id,
            namespace,
            method,
            args: Arc::unwrap_or_clone(args),
        };
        let Some(handler) = self.host_call_handler.as_ref() else {
            call.zeroize_args();
            return Ok(());
        };
        if call.namespace == "sshStream" && matches!(call.method.as_str(), "read" | "open") {
            return self.queue_stream_call(handler.clone(), call).await;
        }
        let response = if call.namespace == "secrets"
            && matches!(call.method.as_str(), "get" | "getMany")
            && call.args.get("notifyAuthorization") == Some(&Value::Bool(true))
        {
            let handler = handler.clone();
            let request_id = call.request_id.clone();
            let context = oxideterm_audit::AuditContext::current_request();
            // The callback has no routing parameters. Only this runtime's stdin can
            // consume the two transitions, even if another process reuses the ID.
            let (tx, mut rx) = mpsc::channel(2);
            let mut pending = PendingSecretRead(Some(call));
            let task = tokio::task::spawn_blocking(move || {
                if tx.is_closed() {
                    return None;
                }
                oxideterm_audit::AuditContext::with_sync_request(context.as_ref(), || {
                    let call = pending.take();
                    handler(call, &|waiting| {
                        let _ = tx.try_send(waiting);
                    })
                    .map(PluginHostResponseOwner)
                })
            });
            while let Some(waiting) = rx.recv().await {
                let progress = serde_json::json!({
                    "type": "hostCallProgress",
                    "requestId": request_id,
                    "phase": if waiting { "waitingForAuthorization" } else { "authorizationFinished" },
                });
                self.write_process_host_frame(&request_id, &progress)
                    .await?;
            }
            task.await.map_err(|_| {
                PluginError::runtime(
                    "process_secret_read_failed",
                    "The plugin credential request could not complete",
                )
            })?
        } else {
            Self::run_host_call(handler.clone(), call).await?
        };
        if let Some(response) = response {
            self.write_process_host_frame(&response.0.request_id, &response.0)
                .await?;
        }
        Ok(())
    }

    fn record_runtime_error(&mut self, error: PluginError) -> PluginError {
        self.supervisor.record_error(error.clone());
        error
    }
}

impl Drop for NativeProcessPluginRuntime {
    fn drop(&mut self) {
        self.shutdown_streams();
        if let Some(task) = self.output_reader.take() {
            task.abort();
        }
        if let Some(task) = self.stderr_reader.take() {
            task.abort();
        }
    }
}

impl PluginRuntimeBridge for NativeProcessPluginRuntime {
    fn activate<'a>(
        &'a mut self,
        request: PluginActivateRequest,
    ) -> PluginRuntimeFuture<'a, PluginResponse> {
        Box::pin(async move {
            if let Err(error) = self.start_process().await {
                return Err(self.record_runtime_error(error));
            }
            let request_id = request.request_id.clone();
            let timeout_ms = request.timeout_ms;
            let response = self
                .call_process_request(PluginRequest {
                    request_id: request.request_id,
                    kind: PluginRequestKind::Activate {
                        manifest: request.manifest,
                        permissions: request.permissions,
                    },
                    timeout_ms: Some(timeout_ms),
                })
                .await;
            match response {
                Ok(response) => {
                    if matches!(response.result, PluginResponseResult::Ok { .. }) {
                        self.supervisor.mark_active();
                    } else if let PluginResponseResult::Error { error } = &response.result {
                        let error = error.clone();
                        self.stop_process().await.ok();
                        self.supervisor.record_error(error);
                    }
                    Ok(response)
                }
                Err(error) => {
                    self.stop_process().await.ok();
                    Err(self.record_runtime_error(PluginError::runtime(
                        error.code,
                        format!(
                            "Plugin activate request \"{request_id}\" failed: {}",
                            error.message
                        ),
                    )))
                }
            }
        })
    }

    fn deactivate<'a>(&'a mut self) -> PluginRuntimeFuture<'a, PluginResponse> {
        self.stop_process()
    }

    fn call<'a>(&'a mut self, request: PluginRequest) -> PluginRuntimeFuture<'a, PluginResponse> {
        Box::pin(async move {
            match self.call_process_request(request).await {
                Ok(response) => Ok(response),
                Err(error) => Err(self.record_runtime_error(error)),
            }
        })
    }

    fn send_event<'a>(&'a mut self, event: PluginEvent) -> PluginRuntimeFuture<'a, PluginResponse> {
        Box::pin(async move {
            let request_id = format!("event:{}", event.name);
            match self
                .call_process_request(PluginRequest {
                    request_id,
                    kind: PluginRequestKind::SendEvent { event },
                    timeout_ms: None,
                })
                .await
            {
                Ok(response) => Ok(response),
                Err(error) => Err(self.record_runtime_error(error)),
            }
        })
    }

    fn kill<'a>(&'a mut self) -> PluginRuntimeFuture<'a, PluginResponse> {
        self.stop_process()
    }

    fn health<'a>(&'a mut self) -> PluginRuntimeFuture<'a, PluginRuntimeHealth> {
        Box::pin(async move { Ok(self.supervisor.health()) })
    }
}

// A queued blocking task may be discarded before the resolver owns the arguments.
struct PendingSecretRead(Option<PluginHostCall>);

impl PendingSecretRead {
    fn take(&mut self) -> PluginHostCall {
        self.0.take().expect("one resolver per secret read")
    }
}

impl Drop for PendingSecretRead {
    fn drop(&mut self) {
        if let Some(call) = &mut self.0 {
            call.zeroize_args();
        }
    }
}

struct PluginHostResponseOwner(PluginResponse);

impl Drop for PluginHostResponseOwner {
    fn drop(&mut self) {
        // Sensitive responses remain wire-compatible `PluginResponse` values,
        // but this transport owner clears their JSON payload on every exit.
        self.0.zeroize_sensitive_payload();
    }
}

struct PluginProcessEnvelopeOwner {
    envelope: PluginProtocolEnvelope<Value>,
}

impl PluginProcessEnvelopeOwner {
    fn new(envelope: PluginProtocolEnvelope<Value>) -> Self {
        Self { envelope }
    }

    fn take_payload(&mut self) -> Value {
        std::mem::replace(&mut self.envelope.payload, Value::Null)
    }
}

impl Drop for PluginProcessEnvelopeOwner {
    fn drop(&mut self) {
        // Parsed JSON owns allocations distinct from the already-zeroizing line.
        // Clear them on version, shape, and typed decoding failures.
        oxideterm_plugin_protocol::zeroize_json_value(&mut self.envelope.payload);
    }
}

#[derive(Debug, PartialEq)]
pub(super) enum PluginProcessFrame {
    Response {
        envelope_request_id: Option<String>,
        response: PluginResponse,
    },
    Outbound(PluginOutboundMessage),
}

pub(super) fn decode_process_output_frame(line: &str) -> Result<PluginProcessFrame, PluginError> {
    let envelope: PluginProtocolEnvelope<Value> = serde_json::from_str(line).map_err(|error| {
        PluginError::protocol(
            "process_output_decode_failed",
            format!("Cannot decode native plugin process output: {error}"),
        )
    })?;
    let mut envelope = PluginProcessEnvelopeOwner::new(envelope);
    envelope.envelope.validate_version()?;

    // The stdio transport is line-oriented and intentionally keeps response
    // frames and spontaneous plugin->host frames in the same versioned envelope.
    // That matches Tauri's activate-time ctx registration semantics without
    // allowing arbitrary JS callbacks to run inside native render paths.
    if envelope.envelope.payload.get("result").is_some()
        && envelope.envelope.payload.get("requestId").is_some()
    {
        let response =
            serde_json::from_value::<PluginResponse>(envelope.take_payload()).map_err(|error| {
                PluginError::protocol(
                    "process_response_decode_failed",
                    format!("Cannot decode native plugin response: {error}"),
                )
            })?;
        return Ok(PluginProcessFrame::Response {
            envelope_request_id: std::mem::take(&mut envelope.envelope.request_id),
            response,
        });
    }

    if envelope.envelope.payload.get("type").is_some() {
        if let Some(message) = take_sensitive_host_call_message(&mut envelope.envelope.payload)? {
            return Ok(PluginProcessFrame::Outbound(message));
        }
        let message = serde_json::from_value::<PluginOutboundMessage>(envelope.take_payload())
            .map_err(|error| {
                PluginError::protocol(
                    "process_outbound_decode_failed",
                    format!("Cannot decode native plugin outbound frame: {error}"),
                )
            })?;
        return Ok(PluginProcessFrame::Outbound(message));
    }

    Err(PluginError::protocol(
        "process_output_unknown_payload",
        "Native plugin process output is neither a response nor an outbound message",
    ))
}

fn take_sensitive_host_call_message(
    payload: &mut Value,
) -> Result<Option<PluginOutboundMessage>, PluginError> {
    let Some(fields) = payload.as_object_mut() else {
        return Ok(None);
    };
    if fields.get("type").and_then(Value::as_str) != Some("callHostApi") {
        return Ok(None);
    }
    let namespace = fields.get("namespace").and_then(Value::as_str);
    let method = fields.get("method").and_then(Value::as_str);
    let sensitivity = match (namespace, method) {
        (Some(namespace), Some(method)) => PluginHostCallSensitivity::classify(namespace, method),
        _ => {
            return Err(PluginError::protocol(
                "process_outbound_decode_failed",
                "Cannot decode native plugin host call without string namespace and method",
            ));
        }
    };
    if !sensitivity.is_sensitive() {
        return Ok(None);
    }

    let request_id = fields
        .get("requestId")
        .and_then(Value::as_str)
        .ok_or_else(|| {
            PluginError::protocol(
                "process_outbound_decode_failed",
                "Cannot decode sensitive native plugin host call without string requestId",
            )
        })?;
    let request_id = request_id.to_string();
    let namespace = namespace.unwrap_or_default().to_string();
    let method = method.unwrap_or_default().to_string();
    let args = fields.remove("args").unwrap_or(Value::Null);
    Ok(Some(PluginOutboundMessage::CallHostApi {
        request_id,
        namespace,
        method,
        args: Arc::new(args),
    }))
}
