use super::*;
use std::sync::{
    Mutex,
    atomic::{AtomicBool, Ordering},
};
use zeroize::Zeroizing;

const CONTROL_BYTES: usize = 1024 * 1024;
const CONTROL_COUNT: usize = 256;
const EVENT_BYTES: usize = 1024 * 1024;
const BACKGROUND_REDRAW_INTERVAL: Duration = Duration::from_millis(64);
// Worker-pool fairness is independent of the much shorter core lock budget.
// Avoid a round trip through an overloaded I/O executor on every display frame.
const ACTIVE_BURST_LIMIT: Duration = Duration::from_millis(64);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Order {
    // Changes to parser state must follow previously published output.
    Output,
    // Paste and protocol encoding can depend on modes set by preceding bytes.
    ModeDependent,
    // Keep wire order and backpressure without treating a reply as manual input.
    DeviceReply,
    // Direct keystrokes act on the displayed screen, without draining the backlog.
    Key,
}

struct Control {
    boundary: u64,
    order: Order,
    bytes: usize,
    apply: Box<dyn FnOnce(&mut SshPtyCore) -> Result<()> + Send>,
}

#[derive(Default)]
struct Controls {
    queue: VecDeque<Control>,
    bytes: usize,
    graphics_limits: Option<crate::GraphicsLimits>,
}

struct Status {
    shell_owned: Option<tokio::sync::watch::Receiver<bool>>,
    interaction_changes: u64,
    audit: Option<oxideterm_audit::AuditContext>,
    title: Option<String>,
    lifecycle: TerminalLifecycle,
    interactive: bool,
    shell_started: bool,
    mode: TermMode,
    connection: Option<SshConnectionHandle>,
}

impl Status {
    fn shell_readiness(&self) -> SshShellReadiness {
        if !self.lifecycle.is_running() {
            SshShellReadiness::Closed
        } else if self.shell_started {
            SshShellReadiness::Ready
        } else {
            SshShellReadiness::Opening
        }
    }
}

struct Shared {
    core: FairMutex<SshPtyCore>,
    controls: Mutex<Controls>,
    cancelled: AtomicBool,
    finished: AtomicBool,
    failed: AtomicBool,
    background: AtomicBool,
    output_cancel: Mutex<Option<oxideterm_ssh::SshOutputCancellation>>,
    output_boundary: Mutex<Option<oxideterm_ssh::SshOutputBoundary>>,
    report: Mutex<TerminalDrainReport>,
    events: Mutex<VecDeque<TerminalEvent>>,
    event_bytes: std::sync::atomic::AtomicUsize,
    status: Mutex<Status>,
    shell_readiness: tokio::sync::watch::Sender<SshShellReadiness>,
    tmux_display: Arc<crate::tmux::TmuxDisplay>,
    ready_trzsz: Mutex<VecDeque<TrzszTransfer>>,
    /// Coalescing latest Unicode width policy update (0=none, 1=Auto, 2=Codepoint, 3=Grapheme)
    /// so live setting changes never overflow the bounded input/control queue or fail the worker.
    pending_unicode_width_policy: std::sync::atomic::AtomicU8,
    wake: crate::activity::TerminalActivitySender,
    ui: crate::activity::TerminalActivitySender,
}

static STANDALONE_RUNTIME: Mutex<Option<Arc<Runtime>>> = Mutex::new(None);

pub(super) fn standalone_runtime() -> Option<Arc<Runtime>> {
    // Standalone users can share registry consumers without supplying a runtime.
    // That runtime therefore belongs to the process, not to one terminal pane.
    let mut owner = STANDALONE_RUNTIME.lock().expect("standalone SSH runtime");
    if owner.is_none() {
        *owner = Runtime::new().ok().map(Arc::new);
    }
    owner.clone()
}

fn release_parser_runtime(runtime: Arc<Runtime>) {
    // The last completion may run on the runtime it owns. Never wait for itself.
    if let Some(runtime) = Arc::into_inner(runtime) {
        runtime.shutdown_background();
    }
}

pub struct SshPtySession {
    shared: Arc<Shared>,
    activity: TerminalActivityReceiver,
    focused: bool,
    snapshot_deferred: AtomicBool,
}

impl SshPtySession {
    pub fn new(
        config: SshSessionConfig,
        cols: usize,
        rows: usize,
        graphics: GraphicsOptions,
        encoding: TerminalEncoding,
        scrollback: usize,
    ) -> Self {
        Self::from_core(SshPtyCore::new(
            config, cols, rows, graphics, encoding, scrollback,
        ))
    }

    pub(crate) fn new_with_audit(
        config: SshSessionConfig,
        audit: Option<oxideterm_audit::AuditContext>,
        cols: usize,
        rows: usize,
        graphics: GraphicsOptions,
        encoding: TerminalEncoding,
        scrollback: usize,
        initial_palette: TerminalPalette,
        initial_unicode_width_policy: crate::UnicodeWidthPolicy,
    ) -> Self {
        let mut core =
            SshPtyCore::new_with_audit(config, audit, cols, rows, graphics, encoding, scrollback);
        // Initialize before the parser worker can publish a default-colored frame or
        // answer an early DECRQM Mode 2027 query with the wrong policy.
        core.set_palette(initial_palette);
        core.set_unicode_width_policy(initial_unicode_width_policy);
        Self::from_core(core)
    }

    fn from_core(core: SshPtyCore) -> Self {
        let runtime = core.runtime.clone();
        let (ui, activity) = crate::activity::terminal_activity_channel();
        let wake_rx = core.activity_receiver();
        let status = Status {
            shell_owned: None,
            interaction_changes: 0,
            audit: core.audit_context(),
            title: core.title(),
            lifecycle: core.lifecycle(),
            interactive: core.is_interactive(),
            shell_started: core.ssh_shell_started(),
            mode: core.mode(),
            connection: core.ssh_connection_handle(),
        };
        let shared = Arc::new(Shared {
            wake: core.activity.clone(),
            tmux_display: core.parser_state.tmux_display.clone(),
            core: FairMutex::new(core),
            controls: Default::default(),
            cancelled: AtomicBool::new(false),
            finished: AtomicBool::new(false),
            failed: AtomicBool::new(false),
            background: AtomicBool::new(false),
            output_cancel: Default::default(),
            output_boundary: Default::default(),
            report: Default::default(),
            events: Default::default(),
            event_bytes: Default::default(),
            shell_readiness: tokio::sync::watch::channel(status.shell_readiness()).0,
            status: Mutex::new(status),
            ready_trzsz: Default::default(),
            pending_unicode_width_policy: std::sync::atomic::AtomicU8::new(0),
            ui,
        });
        if let Some(runtime) = runtime {
            let ticket = oxideterm_workspace::shutdown::register();
            let executor = runtime.handle().clone();
            let worker = drive_worker(shared.clone(), wake_rx, runtime);
            executor.spawn(async move {
                let _ticket = ticket;
                worker.await;
            });
        } else {
            shared.failed.store(true, Ordering::Release);
            finish_worker(&shared);
            shared.finished.store(true, Ordering::Release);
        }
        Self {
            shared,
            activity,
            focused: false,
            snapshot_deferred: AtomicBool::new(false),
        }
    }

    fn enqueue(
        &self,
        bytes: usize,
        apply: impl FnOnce(&mut SshPtyCore) -> Result<()> + Send + 'static,
    ) -> Result<()> {
        self.enqueue_request(bytes, Order::Output, false, apply)
    }

    fn enqueue_input(
        &self,
        bytes: usize,
        order: Order,
        apply: impl FnOnce(&mut SshPtyCore) -> Result<()> + Send + 'static,
    ) -> Result<()> {
        if self
            .shared
            .status
            .lock()
            .expect("SSH parser status")
            .shell_owned
            .as_ref()
            .is_some_and(|released| !*released.borrow())
        {
            anyhow::bail!("Terminal channel is owned by an IDE");
        }
        let epoch = self.shared.tmux_display.epoch();
        self.enqueue_request(bytes, order, false, move |core| {
            if core.parser_state.tmux_display.epoch() != epoch {
                return Ok(());
            }
            apply(core)
        })
    }

    fn enqueue_request(
        &self,
        bytes: usize,
        order: Order,
        release_recording: bool,
        apply: impl FnOnce(&mut SshPtyCore) -> Result<()> + Send + 'static,
    ) -> Result<()> {
        if self.shared.cancelled.load(Ordering::Acquire) {
            return Ok(());
        }
        if self.shared.finished.load(Ordering::Acquire) {
            bail!("SSH terminal channel closed");
        }
        let mut controls = self.shared.controls.lock().expect("SSH parser controls");
        // A single user paste may already exceed the ordinary queue budget.
        // Retain that one owned request, preserving the existing input contract;
        // additional payloads still see backpressure until it is accepted.
        let oversized_request = bytes > CONTROL_BYTES && controls.bytes == 0;
        // A single release barrier must still fit after a full input burst.
        if controls.queue.len() >= CONTROL_COUNT + usize::from(release_recording)
            || (!oversized_request && bytes > CONTROL_BYTES.saturating_sub(controls.bytes))
        {
            drop(controls);
            self.shared.wake.notify();
            bail!("SSH terminal input queue is full");
        }
        controls.bytes += bytes;
        let boundary = self
            .shared
            .output_boundary
            .lock()
            .expect("SSH output boundary")
            .as_ref()
            .map_or(0, |boundary| boundary.capture());
        controls.queue.push_back(Control {
            boundary,
            order,
            bytes,
            apply: Box::new(apply),
        });
        drop(controls);
        self.shared.wake.notify();
        Ok(())
    }

    fn enqueue_control(
        &self,
        bytes: usize,
        apply: impl FnOnce(&mut SshPtyCore) -> Result<()> + Send + 'static,
    ) -> bool {
        if self.enqueue(bytes, apply).is_err() {
            self.shared.failed.store(true, Ordering::Release);
            self.shared.wake.notify();
            return false;
        }
        true
    }

    fn cancel(&self) {
        if !self.shared.cancelled.swap(true, Ordering::AcqRel) {
            if let Some(cancel) = self
                .shared
                .output_cancel
                .lock()
                .expect("SSH output cancellation")
                .as_ref()
            {
                cancel.cancel();
            }
            self.shared.wake.notify();
            self.shared.ui.notify();
        }
    }
}

impl Drop for SshPtySession {
    fn drop(&mut self) {
        self.cancel();
    }
}

#[derive(Default)]
struct WorkerState {
    control: Option<(Control, u64)>,
    slice_bytes: usize,
    last_background_redraw: Option<Instant>,
    redraw_pending: bool,
    scratch_deadline: Option<Instant>,
}

struct Park {
    state: WorkerState,
    deadline: Option<Instant>,
    writer: Option<oxideterm_ssh::SshCommandSender>,
}

// One owner serializes bursts. Idle panes retain parser state but no dedicated
// thread, and parsing never occupies an asynchronous transport executor.
async fn drive_worker(shared: Arc<Shared>, wake: TerminalActivityReceiver, runtime: Arc<Runtime>) {
    let mut state = WorkerState::default();
    loop {
        let active = shared.clone();
        let parked = tokio::task::spawn_blocking(move || run_worker(&active, state)).await;
        let Park {
            state: next,
            deadline,
            writer,
        } = match parked {
            Ok(Some(park)) => park,
            Ok(None) => break,
            Err(_) => {
                shared.failed.store(true, Ordering::Release);
                break;
            }
        };
        state = next;
        if shared.cancelled.load(Ordering::Acquire) || shared.failed.load(Ordering::Acquire) {
            break;
        }
        // The bounded activity channel retains an edge even during handoff.
        // A writer wait is cancelled with this turn, never detached on close.
        let wait = async {
            if let Some(writer) = writer {
                tokio::select! {
                    _ = wake.notified() => {},
                    _ = writer.wait_writable() => {},
                }
            } else {
                wake.notified().await;
            }
        };
        if let Some(deadline) = deadline {
            if deadline > Instant::now() {
                let _ = tokio::time::timeout_at(deadline.into(), wait).await;
            }
        } else {
            wait.await;
        }
    }
    let cleanup = shared.clone();
    if tokio::task::spawn_blocking(move || finish_worker(&cleanup))
        .await
        .is_err()
    {
        tracing::error!("SSH parser cleanup failed");
        shared.failed.store(true, Ordering::Release);
    }
    shared.finished.store(true, Ordering::Release);
    shared.ui.notify();
    release_parser_runtime(runtime);
}

fn run_worker(shared: &Shared, state: WorkerState) -> Option<Park> {
    let WorkerState {
        mut control,
        mut slice_bytes,
        mut last_background_redraw,
        mut redraw_pending,
        mut scratch_deadline,
    } = state;
    let started = Instant::now();
    let mut batch_started = None;
    loop {
        if shared.cancelled.load(Ordering::Acquire) || shared.failed.load(Ordering::Acquire) {
            break;
        }
        let mut progress = false;
        let mut delay = None;
        let mut wait_writer = None;
        let mut notify = false;
        let mut drained = None;
        let continue_burst;
        {
            let mut core = shared.core.lock();
            if shared.cancelled.load(Ordering::Acquire) {
                break;
            }
            match shared
                .pending_unicode_width_policy
                .swap(0, Ordering::AcqRel)
            {
                1 => {
                    core.set_unicode_width_policy(crate::UnicodeWidthPolicy::Auto);
                    progress = true;
                }
                2 => {
                    core.set_unicode_width_policy(crate::UnicodeWidthPolicy::Codepoint);
                    progress = true;
                }
                3 => {
                    core.set_unicode_width_policy(crate::UnicodeWidthPolicy::Grapheme);
                    progress = true;
                }
                _ => {}
            }
            if core.handle.is_none() && control.is_none() {
                // Apply the finite set of controls already accepted before
                // startup, so recording/encoding precede authentication banners.
                let startup = {
                    let mut queue = shared.controls.lock().expect("SSH parser controls");
                    queue.bytes = 0;
                    std::mem::take(&mut queue.queue)
                };
                for command in startup {
                    if shared.cancelled.load(Ordering::Acquire) {
                        break;
                    }
                    if (command.apply)(&mut core).is_err() {
                        shared.failed.store(true, Ordering::Release);
                    }
                    progress = true;
                }
            }
            if core.process_connect_result() {
                progress = true;
                if let Some(handle) = &core.handle {
                    *shared
                        .output_cancel
                        .lock()
                        .expect("SSH output cancellation") =
                        Some(handle.output_rx.cancellation_handle());
                    *shared.output_boundary.lock().expect("SSH output boundary") =
                        Some(handle.output_rx.boundary_handle());
                }
            }
            if control.is_none() {
                let (next, limits) = {
                    let mut queue = shared.controls.lock().expect("SSH parser controls");
                    let next = queue.queue.pop_front();
                    if let Some(next) = &next {
                        queue.bytes -= next.bytes;
                    }
                    (next, queue.graphics_limits.take())
                };
                if let Some(limits) = limits {
                    core.set_graphics_limits(limits);
                    progress = true;
                }
                if let Some(next) = next {
                    // A paste can be ordered behind unread output. Disarm the
                    // login sequence before that output can satisfy a step.
                    if matches!(next.order, Order::ModeDependent | Order::Key) {
                        core.cancel_login();
                    }
                    let boundary = next.boundary;
                    control = Some((next, boundary));
                }
            }
            core.parser_state.flush_trzsz_server_writes();
            core.parser_state.flush_modem_server_writes();
            core.parser_state.flush_tmux_commands();
            if core.parser_state.flush_pending_writes().is_err() && core.lifecycle.is_running() {
                shared.failed.store(true, Ordering::Release);
            }
            let events_full = shared.event_bytes.load(Ordering::Acquire) >= EVENT_BYTES;
            let recording_ready = core.parser_state.flush_recording();
            if (events_full || !recording_ready) && core.parser_state.pending_writes.is_empty() {
                // Input acts on the currently displayed terminal state. It must
                // still allow Ctrl-C while persistence or UI consumption pauses.
                let input = if control
                    .as_ref()
                    .is_some_and(|(next, _)| next.order != Order::Output)
                {
                    control.take().map(|(next, _)| next)
                } else {
                    let mut queue = shared.controls.lock().expect("SSH parser controls");
                    let index = queue
                        .queue
                        .iter()
                        .position(|next| next.order != Order::Output);
                    index
                        .and_then(|index| queue.queue.remove(index))
                        .inspect(|next| {
                            queue.bytes -= next.bytes;
                        })
                };
                if let Some(input) = input {
                    if (input.apply)(&mut core).is_err() {
                        shared.failed.store(true, Ordering::Release);
                    }
                    progress = true;
                }
            }
            if !core.parser_state.pending_writes.is_empty() {
                wait_writer = core.parser_state.command_tx.clone();
            } else if !events_full && recording_ready && !core.parser_state.transfer_input_full() {
                if control.as_ref().is_some_and(|(next, boundary)| {
                    core.consumed_sequence >= *boundary
                        || !core.lifecycle.is_running()
                        || (next.order == Order::Key && core.parser_state.can_parse_bulk_output())
                }) {
                    let (command, _) = control.take().unwrap();
                    if (command.apply)(&mut core).is_err() {
                        shared.failed.store(true, Ordering::Release);
                    }
                    progress = true;
                } else {
                    // A turn consumes at most one transport sequence. Keep bulk
                    // parsing the backlog ahead of an ordered control (e.g. focus),
                    // then use short slices for the sequence at its boundary.
                    let at_boundary = control.as_ref().is_some_and(|(_, boundary)| {
                        boundary.saturating_sub(core.consumed_sequence) <= 1
                    });
                    let max_bytes = if at_boundary {
                        SSH_OUTPUT_PARSE_SLICE_BYTES
                    } else {
                        if slice_bytes == 0 {
                            4 * SSH_OUTPUT_PARSE_SLICE_BYTES
                        } else {
                            slice_bytes
                        }
                    };
                    if core.parser_state.trigger_stream.is_some()
                        && core.parser_state.login.is_none()
                    {
                        core.parser_state.deferred_scans = Some(Default::default());
                    }
                    let before = core.parser_state.engine.display_revision();
                    let plain = !core.parser_state.tmux_display.is_active()
                        && !core.parser_state.shell_channel_active();
                    let mut report = core.read_pending_with_budget(
                        TerminalDrainBudget::new(max_bytes, 1).with_performance_metrics(true),
                    );
                    if !progress
                        && report.drained_bytes > 0
                        && plain
                        && core.parser_state.engine.display_revision() == before
                        && !core.parser_state.tmux_display.is_active()
                        && core.lifecycle.is_running()
                        && core.parser_state.pending_events.iter().all(|e| {
                            matches!(
                                e,
                                TerminalEvent::Output(_)
                                    | TerminalEvent::PrintableOutput(_)
                                    | TerminalEvent::MagicDetected(_)
                                    | TerminalEvent::TitleChanged(_)
                                    | TerminalEvent::TitleReset
                            )
                        })
                    {
                        // Bytes still count toward backpressure, activity and ordered
                        // controls; only the display invalidation is redundant.
                        report.changed = false;
                    }
                    // This worker alone applies rule edits and consumes output. A
                    // renderer may borrow the committed grid while regexes run.
                    if let Some(scans) = core
                        .parser_state
                        .deferred_scans
                        .take()
                        .filter(|q| !q.is_empty())
                    {
                        let mut stream = core
                            .parser_state
                            .trigger_stream
                            .take()
                            .expect("queued trigger stream");
                        let events = std::mem::take(&mut core.parser_state.pending_events);
                        // The protected writer must not validate against a new
                        // screen and the previous prompt's interaction version.
                        // Publication below restores the real control state.
                        core.worker_control_pending = true;
                        drop(core);
                        let mut resolved = scans.resolve(&mut stream, events);
                        core = shared.core.lock();
                        core.parser_state.trigger_stream = Some(stream);
                        resolved.append(&mut core.parser_state.pending_events);
                        core.parser_state.pending_events = resolved;
                    }
                    if !at_boundary {
                        slice_bytes = crate::backpressure::next_parse_slice(
                            max_bytes,
                            report.drained_bytes,
                            report.output_processing_duration + report.terminal_lock_wait_duration,
                            SSH_OUTPUT_PARSE_SLICE_BYTES,
                            SSH_OUTPUT_BULK_SLICE_BYTES,
                        );
                    }
                    progress |= report.changed || report.drained_bytes > 0;
                    drained = Some(report);
                }
                // Terminal-generated replies must reach the ordered writer before
                // another transport slice can generate dependent side effects.
                while let Ok(event) = core.parser_state.event_rx.try_recv() {
                    progress |= core.parser_state.handle_alacritty_event(event);
                }
                if core
                    .parser_state
                    .pending_events
                    .iter()
                    .any(|event| matches!(event, TerminalEvent::TrzszTransferPrompt { .. }))
                {
                    if let Some(transfer) = core.parser_state.take_trzsz_transfer() {
                        shared
                            .ready_trzsz
                            .lock()
                            .expect("SSH transfer handoff")
                            .push_back(transfer);
                    }
                }
                delay = core.pending_output_flush_delay();
            }
            if progress || drained.is_some() {
                let mut report = shared.report.lock().expect("SSH parser report");
                if let Some(drained) = drained {
                    report.combine(drained);
                }
                if progress && drained.is_none_or(|r| r.changed || r.drained_bytes == 0) {
                    report.mark_changed();
                }
            }
            // Arm a single idle wake only after a burst has left substantial scratch.
            // A partial synchronized frame already owns a flush deadline.
            if progress || control.is_some() || wait_writer.is_some() || delay.is_some() {
                scratch_deadline = None;
            } else if core.parser_state.scratch_capacity() >= 16 * 1024 {
                let now = Instant::now();
                let deadline =
                    *scratch_deadline.get_or_insert_with(|| now + Duration::from_secs(2));
                if now >= deadline {
                    core.parser_state.release_idle_scratch();
                    scratch_deadline = None;
                } else {
                    delay = Some(deadline - now);
                }
            }
            core.worker_control_pending = control.is_some();
            redraw_pending |= progress || !core.parser_state.pending_events.is_empty();
            let (urgent, mode) = publish(shared, &mut core);
            let pending_bulk = !urgent
                && redraw_pending
                && control.is_none()
                && drained
                    .as_ref()
                    .is_some_and(|r| r.drained_bytes != 0 && r.budget_exhausted)
                && core.handle.as_ref().is_some_and(|handle| {
                    handle.output_rx.published_sequence() > core.consumed_sequence
                })
                && core.parser_state.can_parse_bulk_output();
            drop(core);
            let now = Instant::now();
            continue_burst = wait_writer.is_none()
                && progress
                && now.duration_since(started) < ACTIVE_BURST_LIMIT;
            if urgent || redraw_pending {
                let background = shared.background.load(Ordering::Acquire);
                if !background {
                    last_background_redraw = None;
                }
                // Only idle waiting uses the deadline. Parsing never waits for a
                // frame, and the last redraw survives even if the stream goes quiet.
                let remaining = if !urgent && background {
                    last_background_redraw.map_or(Duration::ZERO, |last: Instant| {
                        BACKGROUND_REDRAW_INTERVAL.saturating_sub(now.duration_since(last))
                    })
                } else {
                    Duration::ZERO
                };
                // Merge only ordinary redraws with work already queued for the
                // next turn. Never hold the core across turns or wait for bytes.
                let merge = continue_burst
                    && !urgent
                    && !background
                    && pending_bulk
                    && !mode.intersects(TermMode::ALT_SCREEN | TermMode::MOUSE_MODE)
                    && now.duration_since(*batch_started.get_or_insert(now))
                        < crate::backpressure::PARSER_TURN_BUDGET;
                if !remaining.is_zero() {
                    delay = Some(delay.map_or(remaining, |flush| flush.min(remaining)));
                } else if !merge {
                    notify = true;
                    redraw_pending = false;
                    if background {
                        last_background_redraw = Some(now);
                    }
                }
            }
        }
        if notify {
            batch_started = None;
            shared.ui.notify();
        }
        if continue_burst {
            continue;
        }
        if wait_writer.is_none() && progress {
            // Requeue continuous producers behind other runnable panes. Each
            // individual turn still releases the core lock at its own budget.
            delay = Some(Duration::ZERO);
        }
        return Some(Park {
            state: WorkerState {
                control,
                slice_bytes,
                last_background_redraw,
                redraw_pending,
                scratch_deadline,
            },
            deadline: delay.map(|delay| Instant::now() + delay),
            writer: wait_writer,
        });
    }
    None
}

fn finish_worker(shared: &Shared) {
    // Release the render lock before waiting for network/startup cleanup. The
    // retained handle keeps the terminal lease alive throughout those waits.
    let (mut handle, connect_task, runtime, route_lease) = {
        let mut core = shared.core.lock();
        if let Some(handle) = &mut core.handle {
            handle.output_rx.close();
        }
        core.parser_state.interrupt_trzsz_transfer();
        core.parser_state.interrupt_modem_transfer();
        let _ = core.set_manual_recording(None);
        core.parser_state.interrupt_recording();
        core.output_queue.clear();
        core.output_queue_bytes = 0;
        core.cancel_login();
        core.login_echo = None;
        core.parser_state.retire_transport();
        core.parser_state.pending_events.clear();
        if shared.failed.load(Ordering::Acquire) {
            core.lifecycle = TerminalLifecycle::Exited(None);
            tracing::error!("SSH terminal processing failed");
            core.parser_state
                .pending_events
                .push(TerminalEvent::ProcessingFailed);
        } else {
            core.lifecycle = TerminalLifecycle::Closed;
        }
        let handle = core.handle.take();
        if shared.cancelled.load(Ordering::Acquire) {
            shared.events.lock().expect("SSH parser events").clear();
            shared.event_bytes.store(0, Ordering::Release);
        }
        // Shutdown always notifies below, even if the final frame was deferred.
        publish(shared, &mut core);
        (
            handle,
            core.connect_task.take(),
            core.runtime.take(),
            core.config.route_lease.take(),
        )
    };
    shared
        .report
        .lock()
        .expect("SSH parser report")
        .mark_changed();
    shared.ui.notify();
    if let Some(task) = connect_task {
        task.abort();
        if let Some(runtime) = &runtime {
            let _ = runtime.block_on(task);
        }
    }
    {
        let core = shared.core.lock();
        while let Ok(result) = core.connect_rx.try_recv() {
            if let Ok(mut late_handle) = result {
                late_handle.output_rx.close();
            }
        }
    }
    if let Some(handle) = &mut handle {
        handle.output_rx.close();
        if let Some(runtime) = &runtime {
            let sender = handle.command_tx.clone();
            let sent = runtime.block_on(async {
                tokio::time::timeout(
                    Duration::from_secs(5),
                    sender.send(SshTransportCommand::Close),
                )
                .await
            });
            if sent.is_err() {
                tracing::error!("SSH terminal close timed out");
            }
        }
    }
    drop(handle);
    // A closed pane may retain its render state after the channel has finished.
    drop(route_lease);
    shared
        .controls
        .lock()
        .expect("SSH parser controls")
        .queue
        .clear();
    shared
        .ready_trzsz
        .lock()
        .expect("SSH transfer handoff")
        .clear();
    // Both injected and standalone runtimes have an owner beyond this parser.
    // Release this worker's reference after its transport cleanup completes.
    drop(runtime);
}

// Return true for state transitions and events that must bypass redraw pacing.
fn publish(shared: &Shared, core: &mut SshPtyCore) -> (bool, TermMode) {
    let mut urgent = false;
    let mode = core.mode();
    {
        let mut status = shared.status.lock().expect("SSH parser status");
        if let Some(title) = &core.parser_state.title {
            if status.title.as_ref() != Some(title) {
                status.title = Some(title.clone());
            }
        }
        let previous = status.shell_readiness();
        status.lifecycle = core.lifecycle();
        status.interactive = core.is_interactive();
        status.shell_started = core.ssh_shell_started();
        if (status.shell_started || !status.lifecycle.is_running())
            && let Some(reply) = core.config.shell_reply.take()
        {
            let _ = reply.send(status.shell_started && status.lifecycle.is_running());
        }
        let current = status.shell_readiness();
        if previous != current {
            urgent = true;
            shared.shell_readiness.send_replace(current);
        }
        if !core.parser_state.shell_channel_active() {
            status.shell_owned = None;
        }
        status.mode = mode;
        if core.handle.is_none() {
            status.connection = None;
        } else if status.connection.is_none() {
            status.audit = core.audit_context();
            status.connection = core.ssh_connection_handle();
        }
    }
    if !core.parser_state.pending_events.is_empty() {
        let mut events = shared.events.lock().expect("SSH parser events");
        let mut prompts = 0u64;
        let mut retained = 0usize;
        for event in core.take_events() {
            if crate::output::merge_trim(events.back_mut(), &event) {
                continue;
            }
            urgent |= !matches!(
                event,
                TerminalEvent::Wakeup
                    | TerminalEvent::CommandMark(
                        crate::TerminalCommandMarkEvent::HistoryTrimmed { .. }
                    )
            );
            if matches!(event, TerminalEvent::PrivilegePrompt(_)) {
                prompts += 1;
            }
            if matches!(event, TerminalEvent::Wakeup)
                && matches!(events.back(), Some(TerminalEvent::Wakeup))
            {
                continue;
            }
            retained += event_bytes(&event);
            events.push_back(event);
        }
        shared.event_bytes.fetch_add(retained, Ordering::Release);
        drop(events);
        if prompts != 0 {
            // A protected writer sees prompt changes even before the UI handles the event.
            let mut status = shared.status.lock().expect("SSH parser status");
            status.interaction_changes = status.interaction_changes.wrapping_add(prompts);
        }
    }
    (
        urgent || shared.event_bytes.load(Ordering::Acquire) >= EVENT_BYTES,
        mode,
    )
}

pub(crate) fn event_bytes(event: &TerminalEvent) -> usize {
    let bytes = match event {
        TerminalEvent::TmuxShell(_, _, event) => event_bytes(event),
        TerminalEvent::TmuxFrame(bytes) => bytes.capacity(),
        TerminalEvent::Output(bytes) | TerminalEvent::PrintableOutput(bytes) => bytes.capacity(),
        TerminalEvent::ShellProperty(key, value) => key.capacity() + value.capacity(),
        TerminalEvent::TitleChanged(text) | TerminalEvent::ClipboardStore(_, text) => {
            text.capacity()
        }
        TerminalEvent::CwdChanged { cwd, host } => {
            cwd.capacity() + host.as_ref().map_or(0, String::capacity)
        }
        TerminalEvent::EditorClipboard(event) => event.text.capacity(),
        TerminalEvent::ShellIntegration(event) => {
            event.sequence.capacity()
                + event.raw.capacity()
                + event.command.as_ref().map_or(0, String::capacity)
        }
        TerminalEvent::CommandMark(
            crate::TerminalCommandMarkEvent::Bookmark(mark)
            | crate::TerminalCommandMarkEvent::Created(mark)
            | crate::TerminalCommandMarkEvent::Closed(mark),
        ) => {
            mark.command_id.capacity()
                + mark.command.as_deref().map_or(0, str::len)
                + mark.grid.as_ref().map_or(0, crate::CommandGrid::echo_bytes)
        }
        TerminalEvent::CommandMark(crate::TerminalCommandMarkEvent::Reflowed { marks, .. }) => {
            marks.capacity() * std::mem::size_of::<crate::TerminalCommandMark>()
                + marks
                    .iter()
                    .map(|mark| {
                        mark.command_id.capacity() + mark.command.as_deref().map_or(0, str::len)
                    })
                    .sum::<usize>()
        }
        TerminalEvent::TriggerMatched(event) => event.retained_bytes(),
        // Prompt text is bounded by its scanner, and the remaining variants
        // carry fixed metadata or shared protocol handles.
        TerminalEvent::PrivilegePrompt(crate::TerminalPrivilegePromptEvent::Visible {
            prompt,
            ..
        }) => match prompt {
            crate::TerminalPrivilegePrompt::Sudo {
                username,
                prompt_text,
            } => prompt_text.capacity() + username.as_ref().map_or(0, String::capacity),
            crate::TerminalPrivilegePrompt::Su {
                target_user,
                prompt_text,
            } => prompt_text.capacity() + target_user.as_ref().map_or(0, String::capacity),
            crate::TerminalPrivilegePrompt::GenericPassword { prompt_text } => {
                prompt_text.capacity()
            }
        },
        _ => 0,
    };
    std::mem::size_of::<TerminalEvent>() + bytes
}

impl TerminalSessionBackend for SshPtySession {
    fn reconnect_ssh(&mut self, config: SshSessionConfig) -> Result<()> {
        self.snapshot_deferred.store(false, Ordering::Release);
        let shared = Arc::downgrade(&self.shared);
        self.enqueue(0, move |core| {
            core.reconnect(config)?;
            if let Some(shared) = shared.upgrade() {
                // Output sequence numbers start over for the new channel. Queued UI controls
                // must not wait for an output boundary belonging to the preceding shell.
                shared
                    .output_boundary
                    .lock()
                    .expect("SSH output boundary")
                    .take();
                shared
                    .output_cancel
                    .lock()
                    .expect("SSH output cancellation")
                    .take();
                for control in &mut shared.controls.lock().expect("SSH parser controls").queue {
                    control.boundary = 0;
                }
            }
            Ok(())
        })
    }

    fn kind(&self) -> TerminalSessionKind {
        TerminalSessionKind::SshPty
    }

    fn title(&self) -> Option<String> {
        self.shared
            .status
            .lock()
            .expect("SSH parser status")
            .title
            .clone()
    }

    fn is_interactive(&self) -> bool {
        !self.shared.cancelled.load(Ordering::Acquire)
            && self
                .shared
                .status
                .lock()
                .expect("SSH parser status")
                .interactive
    }
    fn ssh_shell_readiness(&self) -> Option<tokio::sync::watch::Receiver<SshShellReadiness>> {
        Some(self.shared.shell_readiness.subscribe())
    }
    fn ssh_shell_started(&self) -> bool {
        !self.shared.cancelled.load(Ordering::Acquire)
            && self
                .shared
                .status
                .lock()
                .expect("SSH parser status")
                .shell_started
    }

    fn process_info(&self) -> TerminalProcessInfo {
        self.shared.core.lock().process_info()
    }

    fn refresh_process_info(&mut self) {}

    fn pending_output_flush_delay(&self) -> Option<Duration> {
        None
    }

    fn shell_channel_owned(&self) -> bool {
        self.shared
            .status
            .lock()
            .expect("SSH parser status")
            .shell_owned
            .as_ref()
            .is_some_and(|released| !*released.borrow())
    }

    fn automatic_input_count(&self) -> u64 {
        self.shared
            .status
            .lock()
            .expect("SSH parser status")
            .interaction_changes
    }

    fn acquire_shell_channel(&mut self) -> Result<crate::ShellChannelAcquisition> {
        let (tx, rx) = tokio::sync::oneshot::channel();
        let owner = Arc::downgrade(&self.shared);
        self.enqueue(0, move |core| {
            let mut result = core.acquire_ide_shell_channel();
            if let Ok(channel) = &mut result {
                if let Some(shared) = owner.upgrade() {
                    // Input gating and startup completion observe the same exact lease release.
                    let mut status = shared.status.lock().expect("SSH parser status");
                    status.interaction_changes = status.interaction_changes.wrapping_add(1);
                    status.shell_owned = Some(channel.release_receiver());
                }
                channel.set_audit_context(core.audit_context());
                let released_owner = owner.clone();
                channel.set_release_handler(Arc::new(move || {
                    if let Some(shared) = released_owner.upgrade() {
                        // An unused lease can be released without any transport output.
                        // Wake the parser to publish its new input ownership immediately.
                        shared.wake.notify();
                        shared.ui.notify();
                    }
                }));
                channel.set_failure_handler(Arc::new(move || {
                    if let Some(shared) = owner.upgrade() {
                        // Cancellation bypasses the bounded input queue, so a failed
                        // upload cannot leave an unrecovered PTY alive behind queued data.
                        shared.cancelled.store(true, Ordering::Release);
                        if let Some(cancel) = shared
                            .output_cancel
                            .lock()
                            .expect("SSH output cancellation")
                            .as_ref()
                        {
                            cancel.cancel();
                        }
                        shared.wake.notify();
                        shared.ui.notify();
                    }
                }));
            }
            let _ = tx.send(result);
            Ok(())
        })?;
        Ok(rx)
    }

    fn write_input(&mut self, bytes: &[u8]) -> Result<()> {
        let bytes = Zeroizing::new(bytes.to_vec());
        let cost = bytes.len();
        self.enqueue_input(cost, Order::Key, move |core| {
            core.cancel_login();
            core.parser_state.write_queued_bytes(bytes, false)
        })
    }

    fn queue_device_reply(
        &mut self,
        bytes: &[u8],
        cancel: tokio_util::sync::CancellationToken,
    ) -> Result<tokio::sync::oneshot::Receiver<bool>> {
        let bytes = Zeroizing::new(bytes.to_vec());
        let (done, rx) = tokio::sync::oneshot::channel();
        self.enqueue_input(bytes.len(), Order::DeviceReply, move |core| {
            core.device_reply(bytes, cancel, done);
            Ok(())
        })?;
        Ok(rx)
    }

    fn write_function_key(
        &mut self,
        number: u8,
        shift: bool,
        alt: bool,
        approved: Arc<Zeroizing<Vec<u8>>>,
    ) -> Result<()> {
        // A reconnect or a mode change can be ahead of this key in the queue.
        self.enqueue_input(approved.len(), Order::ModeDependent, move |core| {
            core.write_function_key(number, shift, alt, approved)
        })
    }

    fn reply_to_tmux(
        &mut self,
        origin: crate::TmuxReplyTarget,
        bytes: zeroize::Zeroizing<Vec<u8>>,
    ) -> Result<()> {
        self.enqueue_input(bytes.len(), Order::DeviceReply, move |core| {
            core.parser_state.reply_to_tmux(origin, bytes)
        })
    }

    fn write_protocol_bytes(&mut self, bytes: &[u8]) -> Result<()> {
        let bytes = Zeroizing::new(bytes.to_vec());
        let cost = bytes.len();
        let order = if bytes.as_slice() == b"\x03" {
            Order::Key
        } else {
            Order::ModeDependent
        };
        self.enqueue_input(cost, order, move |core| {
            core.cancel_login();
            core.parser_state.write_queued_bytes(bytes, true)
        })
    }

    fn write_observed_input(
        &mut self,
        input: &[u8],
        text: bool,
        (version, backend, screen): (u64, u64, u64),
        input_version: Arc<std::sync::atomic::AtomicU64>,
        cancelled: tokio_util::sync::CancellationToken,
    ) -> Result<tokio::sync::oneshot::Receiver<crate::ObservedInputOutcome>> {
        let owner = Arc::downgrade(&self.shared);
        let cancellation = cancelled.clone();
        let guard = Box::new(move |write: &mut dyn FnMut() -> bool| {
            let Some(shared) = owner.upgrade() else {
                return false;
            };
            let core = shared.core.lock();
            let queue = shared.controls.lock().expect("SSH parser controls");
            let automatic = shared
                .status
                .lock()
                .expect("SSH parser status")
                .interaction_changes;
            let expected = version.wrapping_sub(automatic);
            if cancellation.is_cancelled()
                || shared.cancelled.load(Ordering::Acquire)
                || shared.finished.load(Ordering::Acquire)
                || shared.failed.load(Ordering::Acquire)
                || core.worker_control_pending
                || !queue.queue.is_empty()
                || !core.is_interactive()
                || core.shell_channel_owned()
                || !core.parser_state.observed_writer_available()
                || !shared
                    .output_boundary
                    .lock()
                    .expect("SSH output boundary")
                    .as_ref()
                    .is_some_and(|boundary| core.consumed_sequence >= boundary.capture())
                || !core
                    .search_source()
                    .is_some_and(|s| s.history_identity_and_switches() == (backend, screen))
                || input_version
                    .compare_exchange(
                        expected,
                        expected.wrapping_add(1),
                        Ordering::AcqRel,
                        Ordering::Acquire,
                    )
                    .is_err()
            {
                return false;
            }
            if !write() {
                let _ = input_version.compare_exchange(
                    expected.wrapping_add(1),
                    expected,
                    Ordering::AcqRel,
                    Ordering::Acquire,
                );
            }
            true
        });
        let mut core = self.shared.core.lock();
        core.cancel_login();
        core.parser_state
            .write_observed_input(input, text, cancelled, guard)
    }

    fn write_text(&mut self, text: &str) -> Result<()> {
        let text = Zeroizing::new(text.to_string());
        let cost = text.len();
        self.enqueue_input(cost, Order::Key, move |core| {
            core.cancel_login();
            core.parser_state.write_queued_text(text)
        })
    }

    fn paste_text(&mut self, text: &str) -> Result<()> {
        let text = Zeroizing::new(text.to_string());
        let cost = text.len();
        self.enqueue_input(cost, Order::ModeDependent, move |core| {
            core.paste_text(&text)
        })
    }

    fn paste_line(&mut self, text: &str) -> Result<()> {
        // Admit the body and Enter together so queue pressure cannot reject just the Enter.
        let text = Zeroizing::new(text.to_owned());
        self.enqueue_input(text.len(), Order::ModeDependent, move |core| {
            core.paste_line(&text)
        })
    }

    fn set_encoding(&mut self, encoding: TerminalEncoding) {
        self.enqueue_control(0, move |core| {
            core.set_encoding(encoding);
            Ok(())
        });
    }

    fn set_graphics_limits(&mut self, limits: crate::GraphicsLimits) {
        // Profile changes must not displace terminal input or fail a full queue.
        self.shared
            .controls
            .lock()
            .expect("SSH parser controls")
            .graphics_limits = Some(limits);
        self.shared.wake.notify();
    }

    fn set_palette(&mut self, palette: TerminalPalette) {
        // The worker publishes damage and wakes the UI after applying the palette;
        // the UI must remain free to draw its previous snapshot while parsing is busy.
        self.enqueue_control(0, move |core| {
            core.set_palette(palette);
            Ok(())
        });
    }

    fn function_key(
        &self,
        n: u8,
        shift: bool,
        alt: bool,
    ) -> Option<std::sync::Arc<zeroize::Zeroizing<Vec<u8>>>> {
        self.shared.core.lock().function_key(n, shift, alt)
    }

    fn set_legacy_keys(&mut self, keys: oxideterm_terminal_engine::attributes::LegacyKeys) {
        self.enqueue_control(0, move |core| {
            core.set_legacy_keys(keys);
            Ok(())
        });
    }

    fn set_emulation_mode(&mut self, mode: crate::TerminalEmulationMode) {
        self.enqueue_control(0, move |core| {
            core.set_emulation_mode(mode);
            Ok(())
        });
    }

    fn set_unicode_width_policy(&mut self, policy: crate::UnicodeWidthPolicy) {
        let encoded = match policy {
            crate::UnicodeWidthPolicy::Auto => 1,
            crate::UnicodeWidthPolicy::Codepoint => 2,
            crate::UnicodeWidthPolicy::Grapheme => 3,
        };
        self.shared
            .pending_unicode_width_policy
            .store(encoded, Ordering::Release);
        self.shared.wake.notify();
    }

    fn set_output_processor(&mut self, processor: Option<TerminalOutputProcessor>) {
        self.enqueue_control(0, move |core| {
            core.set_output_processor(processor);
            Ok(())
        });
    }

    fn set_manual_recording(
        &mut self,
        feed: Option<oxideterm_terminal_recording::RecordingFeed>,
    ) -> Result<()> {
        if self.shared.finished.load(Ordering::Acquire)
            || self.shared.cancelled.load(Ordering::Acquire)
        {
            if feed.is_none() {
                return Ok(());
            }
            anyhow::bail!("SSH terminal is closed");
        }
        self.enqueue_request(0, Order::Output, feed.is_none(), move |core| {
            core.set_manual_recording(feed)
        })
    }

    fn set_output_capture(&mut self, capture: crate::OutputCapture) {
        self.enqueue_control(0, move |core| {
            core.set_output_capture(capture);
            Ok(())
        });
    }

    fn set_trigger_rules(
        &mut self,
        rules: Option<Arc<oxideterm_terminal_triggers::CompiledTriggerSet>>,
    ) {
        self.enqueue_control(0, move |core| {
            core.set_trigger_rules(rules);
            Ok(())
        });
    }

    fn set_trzsz_policy(&mut self, policy: Option<TrzszTransferPolicy>) {
        self.enqueue_control(0, move |core| {
            core.set_trzsz_policy(policy);
            Ok(())
        });
    }

    fn feed_trzsz_terminal_output(&mut self, bytes: &[u8]) {
        let bytes = Zeroizing::new(bytes.to_vec());
        let cost = bytes.len();
        self.enqueue_control(cost, move |core| {
            core.feed_trzsz_terminal_output(&bytes);
            Ok(())
        });
    }

    fn interrupt_trzsz_transfer(&mut self) {
        self.enqueue_control(0, move |core| {
            core.interrupt_trzsz_transfer();
            Ok(())
        });
    }

    fn finish_trzsz_transfer(&mut self) {
        self.enqueue_control(0, move |core| {
            core.finish_trzsz_transfer();
            Ok(())
        });
    }

    fn interrupt_modem_transfer(&mut self) {
        self.enqueue_control(0, move |core| {
            core.interrupt_modem_transfer();
            Ok(())
        });
    }

    fn finish_modem_transfer(&mut self) {
        self.enqueue_control(0, move |core| {
            core.finish_modem_transfer();
            Ok(())
        });
    }

    fn mode(&self) -> TermMode {
        self.shared.status.lock().expect("SSH parser status").mode
    }

    fn begin_tmux_pane_selection(&mut self, col: usize, row: usize) -> Result<Option<bool>> {
        if self.shared.finished.load(Ordering::Acquire)
            || !self
                .shared
                .core
                .lock()
                .parser_state
                .tmux_display
                .can_select_pane(col, row)
        {
            return Ok(Some(false));
        }
        self.enqueue(0, move |core| {
            let selected = core.select_tmux_pane_at(col, row)?;
            core.parser_state
                .pending_events
                .push(TerminalEvent::TmuxPaneSelected { selected });
            Ok(())
        })?;
        Ok(None)
    }

    fn tmux_local_point(&self, col: usize, row: usize) -> (usize, usize) {
        self.shared.core.lock().tmux_local_point(col, row)
    }

    fn tmux_state(&self) -> Option<std::sync::Arc<crate::TmuxUiState>> {
        // Drawing a deferred snapshot must not wait for the parser's core lock.
        self.shared.tmux_display.ui_state()
    }

    fn tmux_action(
        &mut self,
        action: crate::TmuxAction,
        audit: oxideterm_audit::AuditOperation,
    ) -> Result<bool> {
        let cost = match &action {
            crate::TmuxAction::RunCommand(text)
            | crate::TmuxAction::RenameSession { name: text, .. }
            | crate::TmuxAction::RenameWindow { name: text, .. } => text.len(),
            _ => 0,
        };
        if !self.shared.tmux_display.is_active() {
            audit.finish(
                oxideterm_audit::AuditOutcome::Unchanged,
                oxideterm_audit::AuditEvidence::Dispatch,
                None,
                None,
            );
            return Ok(false);
        }
        let action = Zeroizing::new(action);
        let epoch = self.shared.tmux_display.epoch();
        self.enqueue(cost, move |core| {
            if core.parser_state.tmux_display.epoch() != epoch {
                audit.finish(
                    oxideterm_audit::AuditOutcome::Unchanged,
                    oxideterm_audit::AuditEvidence::Dispatch,
                    None,
                    None,
                );
                return Ok(());
            }
            core.parser_state
                .tmux_action_ref(&action, audit)
                .map(|_| ())
        })?;
        Ok(true)
    }

    fn tmux_separator_at(&self, col: usize, row: usize) -> Option<crate::TmuxSeparator> {
        self.shared.core.lock().tmux_separator_at(col, row)
    }

    fn resize_tmux_separator(
        &mut self,
        separator: crate::TmuxSeparator,
        delta: i32,
    ) -> Result<bool> {
        if !self.shared.tmux_display.is_active() {
            return Ok(false);
        }
        self.enqueue(0, move |core| {
            core.resize_tmux_separator(separator, delta).map(|_| ())
        })?;
        Ok(true)
    }

    fn set_focused(&mut self, focused: bool) -> Result<()> {
        self.enqueue(0, move |core| core.set_focused(focused))?;
        self.focused = focused;
        self.snapshot_deferred.store(false, Ordering::Release);
        Ok(())
    }

    fn resize_with_cell_size(&mut self, resize: TerminalResize) -> Result<()> {
        self.enqueue(0, move |core| core.resize_with_cell_size(resize))
    }

    fn scroll_lines(&mut self, delta: i32) {
        self.shared.core.lock().scroll_lines(delta)
    }

    fn scroll_lines_snapshot_incremental(
        &mut self,
        delta: i32,
        previous: &TerminalSnapshot,
    ) -> TerminalSnapshot {
        self.shared
            .core
            .lock()
            .scroll_lines_snapshot_incremental(delta, previous)
    }

    fn page_up(&mut self) {
        self.shared.core.lock().page_up()
    }

    fn page_down(&mut self) {
        self.shared.core.lock().page_down()
    }

    fn scroll_to_top(&mut self) {
        self.shared.core.lock().scroll_to_top()
    }

    fn scroll_to_bottom(&mut self) {
        self.shared.core.lock().scroll_to_bottom()
    }

    fn scroll_to_display_offset(&mut self, offset: usize) {
        self.shared.core.lock().scroll_to_display_offset(offset)
    }

    fn retained_grid_bounds(&self) -> TerminalRetainedBounds {
        self.shared.core.lock().retained_grid_bounds()
    }

    fn extract_grid_text(&self, request: GridTextExtractRequest) -> GridTextExtractResult {
        self.shared.core.lock().extract_grid_text(request)
    }

    fn search_matches(&self, query: &str) -> Vec<TerminalSearchMatch> {
        self.shared.core.lock().search_matches(query)
    }

    fn search_source(&self) -> Option<crate::TerminalSearchSource> {
        self.shared.core.lock().search_source()
    }

    fn try_memory_bytes_into(
        &self,
        seen_image_buffers: &mut std::collections::HashSet<usize>,
    ) -> Option<usize> {
        self.shared
            .core
            .try_lock_unfair()?
            .try_memory_bytes_into(seen_image_buffers)
    }

    fn set_selection(&self, selection: Option<crate::TerminalSelectionRange>) {
        self.enqueue_control(0, move |core| {
            core.set_selection(selection);
            Ok(())
        });
    }

    fn selection(&self) -> Option<crate::TerminalSelectionRange> {
        self.shared.core.lock().selection()
    }

    fn clear_buffer(&mut self) {
        let _ = self.clear_buffer_for_shell();
    }

    fn clear_buffer_for_shell(&mut self) -> Option<u64> {
        if self.shared.cancelled.load(Ordering::Acquire) {
            return None;
        }
        let target = self.shared.tmux_display.clear_target();
        let shell_id = target.as_ref().map_or(Some(0), |pane| pane.shell_id);
        if !self.enqueue_control(0, move |core| {
            if let Some(pane) = target {
                pane.clear_buffer();
            } else {
                core.parser_state.clear_primary_buffer();
            }
            Ok(())
        }) {
            return None;
        }
        shell_id
    }

    fn command_output_text(&self, mark: &TerminalCommandMark) -> String {
        self.shared.core.lock().command_output_text(mark)
    }

    fn history_capture(
        &self,
        alternate: bool,
        screen: bool,
        previous: Option<&crate::TerminalHistoryStamp>,
        byte_limit: usize,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<crate::TerminalHistoryCapture, crate::TerminalHistoryError> {
        self.shared
            .core
            .lock()
            .history_capture(alternate, screen, previous, byte_limit, cancelled)
    }
    fn buffer_text(&self) -> String {
        self.shared.core.lock().buffer_text()
    }

    fn try_initial_snapshot(&self) -> Option<TerminalSnapshot> {
        self.shared
            .core
            .try_lock_until(Instant::now() + crate::backpressure::PARSER_TURN_BUDGET)
            .map(|core| core.snapshot_consuming_damage())
    }

    fn snapshot(&self) -> TerminalSnapshot {
        self.shared.core.lock().snapshot()
    }

    fn snapshot_consuming_damage(&self) -> TerminalSnapshot {
        self.shared.core.lock().snapshot_consuming_damage()
    }

    fn snapshot_incremental(&self, previous: &TerminalSnapshot) -> TerminalSnapshot {
        self.shared.core.lock().snapshot_incremental(previous)
    }

    fn capture_logical_viewport(
        &self,
        request: crate::LogicalViewportRequest,
    ) -> Option<crate::LogicalViewport> {
        self.shared.core.lock().capture_logical_viewport(request)
    }

    fn try_fold_access(&self, access: FoldAccess<'_>) -> Option<()> {
        self.shared.core.try_lock_unfair()?.try_fold_access(access)
    }

    fn snapshot_with_display_offset(
        &self,
        display_offset: usize,
        rows: usize,
        previous: Option<&TerminalSnapshot>,
    ) -> TerminalSnapshot {
        self.shared
            .core
            .lock()
            .snapshot_with_display_offset(display_offset, rows, previous)
    }

    fn terminate_active_task(&mut self) -> Result<()> {
        self.enqueue_input(0, Order::Key, move |core| core.terminate_active_task())
    }

    fn kill_active_task(&mut self) -> Result<()> {
        self.enqueue_input(0, Order::Key, move |core| core.kill_active_task())
    }

    fn audit_context(&self) -> Option<oxideterm_audit::AuditContext> {
        self.shared
            .status
            .lock()
            .expect("SSH parser status")
            .audit
            .clone()
    }

    fn ssh_connection_handle(&self) -> Option<SshConnectionHandle> {
        self.shared
            .status
            .lock()
            .expect("SSH parser status")
            .connection
            .clone()
    }
    fn lifecycle(&self) -> TerminalLifecycle {
        if self.shared.cancelled.load(Ordering::Acquire) {
            TerminalLifecycle::Closed
        } else {
            self.shared
                .status
                .lock()
                .expect("SSH parser status")
                .lifecycle
                .clone()
        }
    }

    fn read_pending(&mut self) -> bool {
        self.read_pending_with_budget(TerminalDrainBudget::unlimited())
            .changed
    }

    fn read_pending_with_budget(&mut self, _budget: TerminalDrainBudget) -> TerminalDrainReport {
        let mut report =
            std::mem::take(&mut *self.shared.report.lock().expect("SSH parser report"));
        report.budget_exhausted = false;
        report
    }

    fn activity_receiver(&self) -> TerminalActivityReceiver {
        self.activity.clone()
    }

    fn has_pending_display_change(&self) -> bool {
        self.shared
            .report
            .lock()
            .expect("SSH parser report")
            .changed
    }
    fn set_background_output(&self, background: bool) {
        if self.shared.background.swap(background, Ordering::AcqRel) != background {
            self.snapshot_deferred.store(false, Ordering::Release);
            if !background {
                self.shared.wake.notify();
            }
        }
    }

    fn take_events(&mut self) -> Vec<TerminalEvent> {
        self.take_frame_events(TerminalDrainBudget::unlimited()).0
    }

    fn take_frame_events(&mut self, budget: TerminalDrainBudget) -> (Vec<TerminalEvent>, bool) {
        if self.shared.cancelled.load(Ordering::Acquire) {
            return (Vec::new(), false);
        }
        let mut queue = self.shared.events.lock().expect("SSH parser events");
        let before = self.shared.event_bytes.load(Ordering::Acquire);
        let mut count = budget.max_events.max(1).min(queue.len());
        let (events, remaining) = if count == queue.len() && before <= budget.max_bytes {
            (Vec::from(std::mem::take(&mut *queue)), 0)
        } else {
            let mut bytes = 0;
            for (i, event) in queue.iter().take(count).enumerate() {
                let cost = event_bytes(event);
                if i > 0 && bytes + cost > budget.max_bytes {
                    count = i;
                    break;
                }
                bytes += cost;
            }
            let batch = queue.drain(..count).collect();
            (batch, before.saturating_sub(bytes))
        };
        let more = !queue.is_empty();
        self.shared.event_bytes.store(remaining, Ordering::Release);
        drop(queue);
        if before >= EVENT_BYTES && remaining < EVENT_BYTES {
            self.shared.wake.notify();
        }
        (events, more)
    }

    fn take_trzsz_transfer(&mut self) -> Option<TrzszTransfer> {
        self.shared
            .ready_trzsz
            .lock()
            .expect("SSH transfer handoff")
            .pop_front()
    }

    fn begin_modem_transfer(
        &mut self,
        request: TerminalModemTransferRequest,
    ) -> Result<Option<ModemTransfer>> {
        self.enqueue(0, move |core| {
            let event = match core.start_modem_transfer(request.clone()) {
                Some(transfer) => TerminalEvent::ModemTransferPrompt { request, transfer },
                None => TerminalEvent::ModemTransferStartFailed,
            };
            core.parser_state.pending_events.push(event);
            Ok(())
        })?;
        Ok(None)
    }

    fn try_render_from(
        &self,
        source: oxideterm_terminal_emulator::convert::SnapshotSource<'_>,
        allow_defer: bool,
    ) -> Option<(
        TerminalSnapshot,
        Option<crate::TerminalSelectionRange>,
        TermMode,
    )> {
        let retry = self.snapshot_deferred.swap(false, Ordering::AcqRel);
        let core = if !allow_defer {
            // Reserve the next fair turn, but never make a GPUI frame wait indefinitely.
            self.shared
                .core
                .try_lock_until(Instant::now() + crate::backpressure::PARSER_TURN_BUDGET)?
        } else if let Some(core) = self.shared.core.try_lock_unfair() {
            core
        } else {
            if !self.focused
                || self.shared.background.load(Ordering::Acquire)
                || self.shared.cancelled.load(Ordering::Acquire)
            {
                return None;
            }
            // The first miss costs no wait. Only the focused pane's retry
            // reserves a turn and the lease expires even if parsing stalls.
            if retry {
                let deadline = Instant::now() + crate::backpressure::PARSER_TURN_BUDGET / 2;
                self.shared.core.try_lock_until(deadline)?
            } else {
                self.snapshot_deferred.store(true, Ordering::Release);
                return None;
            }
        };
        // The parser and its graphics placements cannot advance while these
        // three parts of the render snapshot are captured together.
        let snapshot = (core.render_from(source), core.selection(), core.mode());
        // The visible frame acknowledges these bytes before a delayed activity delivery
        // can classify them against a different active tab. The core lock excludes new output.
        self.shared
            .report
            .lock()
            .expect("SSH parser report")
            .output_presented = true;
        Some(snapshot)
    }

    fn shutdown(&mut self) {
        self.cancel();
    }
}

#[cfg(test)]
#[path = "ssh_worker_tests.rs"]
mod tests;
