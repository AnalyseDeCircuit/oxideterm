// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

#[cfg(target_os = "macos")]
use std::sync::mpsc::RecvTimeoutError;
use std::{
    fmt,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, SyncSender},
    },
    thread::{self, JoinHandle},
};
#[cfg(any(target_os = "macos", test))]
use std::{
    sync::{Mutex, atomic::AtomicU64},
    time::{Duration, Instant},
};

use cpal::{
    FromSample, Sample, SampleFormat, SizedSample, Stream, StreamConfig,
    traits::{DeviceTrait as _, HostTrait as _, StreamTrait as _},
};

#[cfg(target_os = "macos")]
use crate::macos;
use crate::queue::{BoundedPcmQueue, PcmCursor, PcmResampler, pcm_has_audible_signal};

const DEFAULT_BUFFER_DURATION_MILLISECONDS: usize = 500;
const AUDIO_PLAYBACK_THREAD_NAME: &str = "oxideterm-pcm-audio";
const WORKER_EVENT_CHANNEL_CAPACITY: usize = 16;

#[cfg(any(target_os = "macos", test))]
const ARBITRATION_TIMEOUT: Duration = Duration::from_millis(2_500);
#[cfg(any(target_os = "macos", test))]
const DEVICE_SWITCH_DEBOUNCE: Duration = Duration::from_millis(50);
#[cfg(any(target_os = "macos", test))]
const STREAM_ERROR_REOPEN_DELAY: Duration = Duration::from_millis(150);
#[cfg(any(target_os = "macos", test))]
const STREAM_RETRY_DELAY: Duration = Duration::from_millis(500);
#[cfg(any(target_os = "macos", test))]
// Must remain well above `DEFAULT_BUFFER_DURATION_MILLISECONDS` so audible
// samples drain before idle release while yielding AirPods promptly after stop.
const IDLE_RELEASE_TIMEOUT: Duration = Duration::from_secs(3);

/// Coordinates macOS audio routing arbitration with a parent GUI host process.
///
/// Headless helper subprocesses cannot drive `AVAudioRoutingArbiter` directly on
/// macOS, so they report playback activity to the GUI host and wait for the host's
/// ready acknowledgement before opening the local CPAL output stream.
#[derive(Clone)]
pub struct HostAudioRoutingBridge {
    inner: Arc<HostAudioRoutingBridgeInner>,
}

struct HostAudioRoutingBridgeInner {
    #[cfg(any(target_os = "macos", test))]
    on_state_change: Box<dyn Fn(bool, u64) + Send + Sync>,
    #[cfg(any(target_os = "macos", test))]
    next_generation: Arc<AtomicU64>,
    #[cfg(any(target_os = "macos", test))]
    workers: Mutex<Vec<SyncSender<WorkerEvent>>>,
}

impl fmt::Debug for HostAudioRoutingBridge {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("HostAudioRoutingBridge")
            .finish_non_exhaustive()
    }
}

impl HostAudioRoutingBridge {
    /// Creates a bridge whose callback reports `(active, generation)` changes to the host.
    pub fn new(on_state_change: impl Fn(bool, u64) + Send + Sync + 'static) -> Self {
        #[cfg(not(any(target_os = "macos", test)))]
        let _ = on_state_change;
        Self {
            inner: Arc::new(HostAudioRoutingBridgeInner {
                #[cfg(any(target_os = "macos", test))]
                on_state_change: Box::new(on_state_change),
                #[cfg(any(target_os = "macos", test))]
                next_generation: Arc::new(AtomicU64::new(1)),
                #[cfg(any(target_os = "macos", test))]
                workers: Mutex::new(Vec::new()),
            }),
        }
    }

    /// Delivers the host's routing-ready acknowledgement for `generation` to active workers.
    pub fn notify_ready(&self, generation: u64) {
        #[cfg(any(target_os = "macos", test))]
        {
            let mut workers = self
                .inner
                .workers
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            workers.retain(|sender| {
                !matches!(
                    sender.try_send(WorkerEvent::ArbitrationComplete {
                        generation,
                        default_device_changed: true,
                    }),
                    Err(mpsc::TrySendError::Disconnected(_))
                )
            });
        }
        #[cfg(not(any(target_os = "macos", test)))]
        let _ = generation;
    }

    #[cfg(any(target_os = "macos", test))]
    fn notify_state(&self, active: bool, generation: u64) {
        (self.inner.on_state_change)(active, generation);
    }

    #[cfg(any(target_os = "macos", test))]
    fn generation_counter(&self) -> Arc<AtomicU64> {
        Arc::clone(&self.inner.next_generation)
    }

    #[cfg(any(target_os = "macos", test))]
    fn register_worker(&self, sender: SyncSender<WorkerEvent>) {
        let mut workers = self
            .inner
            .workers
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        workers.push(sender);
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum WorkerEvent {
    AudioActive,
    #[cfg(any(target_os = "macos", test))]
    ArbitrationComplete {
        generation: u64,
        default_device_changed: bool,
    },
    #[cfg(any(target_os = "macos", test))]
    DefaultDeviceChanged,
    #[cfg(any(target_os = "macos", test))]
    StreamError,
    Shutdown,
}

/// Plays bounded little-endian signed 16-bit PCM without blocking producers.
#[derive(Debug)]
pub struct PcmS16LePlayback {
    sample_rate: u32,
    channels: u16,
    queue: Arc<BoundedPcmQueue>,
    audible_pending: Arc<AtomicBool>,
    accept_silence: Arc<AtomicBool>,
    host_routing: Option<HostAudioRoutingBridge>,
    worker: Option<AudioPlaybackWorker>,
    retry_after: Option<std::time::Instant>,
    retiring: Option<JoinHandle<()>>,
}

impl PcmS16LePlayback {
    /// Creates a lazy playback session with a half-second latency ceiling.
    pub fn new(sample_rate: u32, channels: u16) -> Self {
        let capacity_samples =
            sample_rate as usize * usize::from(channels) * DEFAULT_BUFFER_DURATION_MILLISECONDS
                / 1_000;
        Self {
            sample_rate,
            channels,
            queue: Arc::new(BoundedPcmQueue::new(
                capacity_samples,
                usize::from(channels),
            )),
            audible_pending: Arc::new(AtomicBool::new(false)),
            // On macOS, ignore idle silence packets until audible audio wakes
            // playback so the ring buffer does not accumulate stale latency.
            accept_silence: Arc::new(AtomicBool::new(!cfg!(target_os = "macos"))),
            host_routing: None,
            worker: None,
            retry_after: None,
            retiring: None,
        }
    }

    /// Configures a parent-host routing bridge used on macOS before spawning the worker.
    pub fn with_host_audio_routing(mut self, bridge: Option<HostAudioRoutingBridge>) -> Self {
        self.host_routing = bridge;
        self
    }

    /// Updates the optional parent-host routing bridge for subsequent worker starts.
    pub fn set_host_audio_routing(&mut self, bridge: Option<HostAudioRoutingBridge>) {
        self.host_routing = bridge;
    }

    /// Opens the output worker once for the active protocol stream.
    pub fn start(&mut self) -> Result<(), String> {
        self.start_worker(true)
    }

    /// Starts opening the device without stalling the protocol reader. The queue
    /// absorbs startup latency, and a failed open is retried at most once per second.
    pub fn start_background(&mut self) -> Result<(), String> {
        self.start_worker(false)
    }

    fn start_worker(&mut self, wait: bool) -> Result<(), String> {
        if self
            .worker
            .as_ref()
            .is_some_and(|worker| worker.handle.as_ref().is_some_and(JoinHandle::is_finished))
        {
            self.stop();
            self.retry_after = Some(std::time::Instant::now() + std::time::Duration::from_secs(1));
        }
        if !wait
            && self
                .retry_after
                .is_some_and(|deadline| std::time::Instant::now() < deadline)
        {
            return Ok(());
        }
        if self.worker.is_none() {
            self.retry_after = None;
            if self.retiring.is_some() {
                let mut fresh = Self::new(self.sample_rate, self.channels);
                std::mem::swap(&mut self.queue, &mut fresh.queue);
                std::mem::swap(&mut self.accept_silence, &mut fresh.accept_silence);
                std::mem::swap(&mut self.audible_pending, &mut fresh.audible_pending);
            }
            let worker = AudioPlaybackWorker::spawn(
                self.retiring.take(),
                Arc::clone(&self.queue),
                Arc::clone(&self.audible_pending),
                Arc::clone(&self.accept_silence),
                self.host_routing.clone(),
                self.sample_rate,
                self.channels,
            )?;
            self.worker = Some(worker);
        }
        if wait && let Some(ready) = self.worker.as_mut().and_then(|worker| worker.ready.take()) {
            let result = ready.recv().unwrap_or_else(|_| {
                Err("playback worker exited before opening output stream".into())
            });
            if result.is_err() {
                self.stop();
            }
            return result;
        }
        Ok(())
    }

    /// Queues complete interleaved frames and discards stale frames on overload.
    pub fn push(&self, bytes: &[u8]) {
        let audible = if self.accept_silence.load(Ordering::Acquire) {
            self.queue.push_pcm(bytes, cfg!(target_os = "macos"))
        } else {
            if !cfg!(target_os = "macos") || !pcm_has_audible_signal(bytes) {
                return;
            }
            self.queue.push_pcm(bytes, false);
            true
        };
        if audible && !self.audible_pending.swap(true, Ordering::AcqRel) {
            if let Some(worker) = self.worker.as_ref() {
                worker.notify_audio_active();
            }
        }
    }

    /// Discards queued stale audio and resets resampler state without reopening the device.
    pub fn reset(&self) {
        self.queue.clear();
        self.audible_pending.store(false, Ordering::Release);
    }

    /// Cancel from the protocol loop. A subsequent worker joins its predecessor
    /// before opening the device; if no stream follows, the owner joins on drop.
    pub fn stop_background(&mut self) {
        if let Some(mut worker) = self.worker.take() {
            worker.cancel();
            self.retiring = worker.handle.take();
        }
        self.reset();
        self.accept_silence
            .store(!cfg!(target_os = "macos"), Ordering::Release);
    }

    /// Stops and joins the device thread before clearing queued samples.
    pub fn stop(&mut self) {
        if let Some(previous) = self.retiring.take() {
            let _ = previous.join();
        }
        if let Some(mut worker) = self.worker.take() {
            worker.shutdown();
        }
        self.audible_pending.store(false, Ordering::Release);
        self.accept_silence
            .store(!cfg!(target_os = "macos"), Ordering::Release);
        self.queue.clear();
    }
}

impl Drop for PcmS16LePlayback {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Owns the non-Send CPAL stream on a dedicated, joinable thread.
#[derive(Debug)]
struct AudioPlaybackWorker {
    ready: Option<mpsc::Receiver<Result<(), String>>>,
    event_tx: Option<SyncSender<WorkerEvent>>,
    shutdown_requested: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl AudioPlaybackWorker {
    /// The protocol owner can choose whether to wait for readiness.
    fn spawn(
        retiring: Option<JoinHandle<()>>,
        queue: Arc<BoundedPcmQueue>,
        audible_pending: Arc<AtomicBool>,
        accept_silence: Arc<AtomicBool>,
        host_routing: Option<HostAudioRoutingBridge>,
        sample_rate: u32,
        channels: u16,
    ) -> Result<Self, String> {
        let (event_tx, event_rx) = mpsc::sync_channel(WORKER_EVENT_CHANNEL_CAPACITY);
        let (ready_tx, ready_rx) = mpsc::sync_channel(1);
        let shutdown_requested = Arc::new(AtomicBool::new(false));
        let worker_event_tx = event_tx.clone();
        let worker_shutdown = Arc::clone(&shutdown_requested);
        let handle = thread::Builder::new()
            .name(AUDIO_PLAYBACK_THREAD_NAME.to_string())
            .spawn(move || {
                if let Some(previous) = retiring {
                    let _ = previous.join();
                }
                if worker_shutdown.load(Ordering::Acquire) {
                    return;
                }
                run_pcm_output(
                    queue,
                    audible_pending,
                    accept_silence,
                    host_routing,
                    worker_event_tx,
                    event_rx,
                    worker_shutdown,
                    ready_tx,
                    sample_rate,
                    channels,
                );
            })
            .map_err(|error| format!("spawn playback worker: {error}"))?;
        Ok(Self {
            ready: Some(ready_rx),
            event_tx: Some(event_tx),
            shutdown_requested,
            handle: Some(handle),
        })
    }

    fn notify_audio_active(&self) {
        if let Some(event_tx) = self.event_tx.as_ref() {
            let _ = event_tx.try_send(WorkerEvent::AudioActive);
        }
    }

    fn cancel(&mut self) {
        self.shutdown_requested.store(true, Ordering::Release);
        if let Some(event_tx) = self.event_tx.take() {
            let _ = event_tx.try_send(WorkerEvent::Shutdown);
        }
    }

    fn shutdown(&mut self) {
        self.cancel();
        if let Some(handle) = self.handle.take()
            && let Err(error) = handle.join()
        {
            tracing::error!(error = ?error, "PCM audio playback worker panicked");
        }
    }
}

impl Drop for AudioPlaybackWorker {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Keeps the selected CPAL stream alive until its owning session cancels it.
#[cfg(not(target_os = "macos"))]
#[allow(clippy::too_many_arguments)]
fn run_pcm_output(
    queue: Arc<BoundedPcmQueue>,
    _audible_pending: Arc<AtomicBool>,
    _accept_silence: Arc<AtomicBool>,
    _host_routing: Option<HostAudioRoutingBridge>,
    _event_tx: SyncSender<WorkerEvent>,
    event_rx: mpsc::Receiver<WorkerEvent>,
    shutdown_requested: Arc<AtomicBool>,
    ready_tx: SyncSender<Result<(), String>>,
    sample_rate: u32,
    channels: u16,
) {
    let stream = match open_default_output_stream(queue, sample_rate, channels, None) {
        Ok(stream) => {
            let _ = ready_tx.send(Ok(()));
            stream
        }
        Err(error) => {
            tracing::warn!(error = %error, "PCM audio playback unavailable");
            let _ = ready_tx.send(Err(error));
            return;
        }
    };

    while !shutdown_requested.load(Ordering::Acquire) {
        match event_rx.recv() {
            Ok(WorkerEvent::Shutdown) | Err(_) => break,
            Ok(_) => {}
        }
    }
    drop(stream);
}

/// Manages macOS AirPods routing arbitration, default-output hot switching,
/// and idle arbitration release without blocking protocol producers.
#[cfg(target_os = "macos")]
#[allow(clippy::too_many_arguments)]
fn run_pcm_output(
    queue: Arc<BoundedPcmQueue>,
    audible_pending: Arc<AtomicBool>,
    accept_silence: Arc<AtomicBool>,
    host_routing: Option<HostAudioRoutingBridge>,
    event_tx: SyncSender<WorkerEvent>,
    event_rx: mpsc::Receiver<WorkerEvent>,
    shutdown_requested: Arc<AtomicBool>,
    ready_tx: SyncSender<Result<(), String>>,
    sample_rate: u32,
    channels: u16,
) {
    if cpal::default_host().default_output_device().is_none() {
        let error = "no default output device".to_string();
        eprintln!("[oxideterm:pcm-audio] playback unavailable: {error}");
        let _ = ready_tx.send(Err(error));
        return;
    }

    // Keep the CoreAudio default-output listener owned by this thread so `Drop`
    // unregisters it deterministically before thread exit.
    let _device_listener = macos::DefaultOutputDeviceListener::register(event_tx.clone());
    let mut controller = match host_routing.as_ref() {
        Some(bridge) => {
            bridge.register_worker(event_tx.clone());
            MacOsRoutingController::with_generation_counter(bridge.generation_counter())
        }
        None => MacOsRoutingController::new(),
    };
    let _ = ready_tx.send(Ok(()));

    let mut stream: Option<Stream> = None;

    loop {
        if shutdown_requested.load(Ordering::Acquire) {
            break;
        }
        if audible_pending.swap(false, Ordering::AcqRel) {
            let action = controller.on_event(WorkerEvent::AudioActive, Instant::now());
            apply_macos_routing_action(
                action,
                &mut controller,
                &mut stream,
                &queue,
                &accept_silence,
                host_routing.as_ref(),
                &event_tx,
                sample_rate,
                channels,
            );
        }

        let now = Instant::now();
        let wait = controller.next_deadline(now).map(|deadline| {
            deadline
                .checked_duration_since(now)
                .unwrap_or(Duration::ZERO)
        });
        let received = match wait {
            Some(timeout) => match event_rx.recv_timeout(timeout) {
                Ok(event) => Some(event),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => break,
            },
            None => match event_rx.recv() {
                Ok(event) => Some(event),
                Err(_) => break,
            },
        };

        if shutdown_requested.load(Ordering::Acquire) {
            break;
        }

        let now = Instant::now();
        let action = match received {
            Some(WorkerEvent::Shutdown) => break,
            Some(event) => controller.on_event(event, now),
            None => controller.on_timeout(now),
        };
        apply_macos_routing_action(
            action,
            &mut controller,
            &mut stream,
            &queue,
            &accept_silence,
            host_routing.as_ref(),
            &event_tx,
            sample_rate,
            channels,
        );
    }

    drop(stream);
    accept_silence.store(false, Ordering::Release);
    queue.clear();
    if controller.is_holding_arbitration() {
        release_arbitration(host_routing.as_ref());
    }
}

#[cfg(target_os = "macos")]
#[allow(clippy::too_many_arguments)]
fn apply_macos_routing_action(
    action: RoutingAction,
    controller: &mut MacOsRoutingController,
    stream: &mut Option<Stream>,
    queue: &Arc<BoundedPcmQueue>,
    accept_silence: &AtomicBool,
    host_routing: Option<&HostAudioRoutingBridge>,
    event_tx: &SyncSender<WorkerEvent>,
    sample_rate: u32,
    channels: u16,
) {
    match action {
        RoutingAction::None => {}
        RoutingAction::BeginArbitration { generation } => {
            accept_silence.store(true, Ordering::Release);
            if let Some(bridge) = host_routing {
                bridge.notify_state(true, generation);
            } else {
                macos::begin_playback_arbitration(event_tx.clone(), generation);
            }
        }
        RoutingAction::DropStreamOnly => {
            stream.take();
        }
        RoutingAction::OpenOrReopenStream => {
            stream.take();
            match open_default_output_stream(
                Arc::clone(queue),
                sample_rate,
                channels,
                Some(event_tx.clone()),
            ) {
                Ok(opened) => {
                    *stream = Some(opened);
                    controller.on_stream_opened();
                }
                Err(error) => {
                    tracing::warn!(
                        error = %error,
                        "failed to open default PCM audio output stream"
                    );
                    controller.on_stream_open_failed(Instant::now());
                }
            }
        }
        RoutingAction::StopAndLeaveArbitration => {
            stream.take();
            accept_silence.store(false, Ordering::Release);
            queue.clear();
            release_arbitration(host_routing);
        }
    }
}

#[cfg(target_os = "macos")]
fn release_arbitration(host_routing: Option<&HostAudioRoutingBridge>) {
    if let Some(bridge) = host_routing {
        bridge.notify_state(false, 0);
    } else {
        macos::leave_playback_arbitration();
    }
}

#[cfg(any(target_os = "macos", test))]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum RoutingAction {
    None,
    BeginArbitration { generation: u64 },
    DropStreamOnly,
    OpenOrReopenStream,
    StopAndLeaveArbitration,
}

#[cfg(any(target_os = "macos", test))]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum RoutingPhase {
    Idle,
    Arbitrating {
        generation: u64,
        deadline: Instant,
        last_audio_at: Instant,
    },
    Active {
        last_audio_at: Instant,
        reopen_at: Option<Instant>,
    },
}

/// Pure state machine driving macOS `AVAudioRoutingArbiter` and default-device
/// hot switching so transitions are deterministic and unit-testable without hardware.
#[cfg(any(target_os = "macos", test))]
struct MacOsRoutingController {
    phase: RoutingPhase,
    next_generation: u64,
    generation_counter: Option<Arc<AtomicU64>>,
}

#[cfg(any(target_os = "macos", test))]
impl MacOsRoutingController {
    fn new() -> Self {
        Self {
            phase: RoutingPhase::Idle,
            next_generation: 0,
            generation_counter: None,
        }
    }

    #[cfg(any(target_os = "macos", test))]
    fn with_generation_counter(counter: Arc<AtomicU64>) -> Self {
        Self {
            phase: RoutingPhase::Idle,
            next_generation: 0,
            generation_counter: Some(counter),
        }
    }

    fn alloc_generation(&mut self) -> u64 {
        if let Some(counter) = self.generation_counter.as_ref() {
            loop {
                let candidate = counter.fetch_add(1, Ordering::Relaxed);
                if candidate != 0 {
                    return candidate;
                }
            }
        }
        self.next_generation = self.next_generation.wrapping_add(1).max(1);
        self.next_generation
    }

    fn is_holding_arbitration(&self) -> bool {
        !matches!(self.phase, RoutingPhase::Idle)
    }

    fn next_deadline(&self, _now: Instant) -> Option<Instant> {
        match self.phase {
            RoutingPhase::Idle => None,
            RoutingPhase::Arbitrating { deadline, .. } => Some(deadline),
            RoutingPhase::Active {
                last_audio_at,
                reopen_at,
            } => {
                let idle_deadline = last_audio_at + IDLE_RELEASE_TIMEOUT;
                Some(match reopen_at {
                    Some(reopen) => reopen.min(idle_deadline),
                    None => idle_deadline,
                })
            }
        }
    }

    fn on_event(&mut self, event: WorkerEvent, now: Instant) -> RoutingAction {
        match event {
            WorkerEvent::AudioActive => match &mut self.phase {
                RoutingPhase::Idle => {
                    let generation = self.alloc_generation();
                    self.phase = RoutingPhase::Arbitrating {
                        generation,
                        deadline: now + ARBITRATION_TIMEOUT,
                        last_audio_at: now,
                    };
                    RoutingAction::BeginArbitration { generation }
                }
                RoutingPhase::Arbitrating { last_audio_at, .. } => {
                    *last_audio_at = now;
                    RoutingAction::None
                }
                RoutingPhase::Active { last_audio_at, .. } => {
                    *last_audio_at = now;
                    RoutingAction::None
                }
            },
            WorkerEvent::ArbitrationComplete {
                generation,
                default_device_changed: _,
            } => {
                if let RoutingPhase::Arbitrating {
                    generation: expected,
                    last_audio_at,
                    ..
                } = self.phase
                    && generation == expected
                {
                    self.phase = RoutingPhase::Active {
                        last_audio_at,
                        reopen_at: None,
                    };
                    RoutingAction::OpenOrReopenStream
                } else {
                    RoutingAction::None
                }
            }
            WorkerEvent::DefaultDeviceChanged => {
                if let RoutingPhase::Active { reopen_at, .. } = &mut self.phase {
                    // Coalesce bursty CoreAudio route notifications before rebuilding the stream.
                    *reopen_at = Some(now + DEVICE_SWITCH_DEBOUNCE);
                }
                RoutingAction::None
            }
            WorkerEvent::StreamError => {
                if let RoutingPhase::Active { reopen_at, .. } = &mut self.phase {
                    *reopen_at = Some(now + STREAM_ERROR_REOPEN_DELAY);
                    RoutingAction::DropStreamOnly
                } else {
                    RoutingAction::None
                }
            }
            WorkerEvent::Shutdown => {
                if self.is_holding_arbitration() {
                    self.phase = RoutingPhase::Idle;
                    RoutingAction::StopAndLeaveArbitration
                } else {
                    RoutingAction::None
                }
            }
        }
    }

    fn on_timeout(&mut self, now: Instant) -> RoutingAction {
        match self.phase {
            RoutingPhase::Idle => RoutingAction::None,
            RoutingPhase::Arbitrating {
                deadline,
                last_audio_at,
                ..
            } => {
                if now >= deadline {
                    self.phase = RoutingPhase::Active {
                        last_audio_at,
                        reopen_at: None,
                    };
                    RoutingAction::OpenOrReopenStream
                } else {
                    RoutingAction::None
                }
            }
            RoutingPhase::Active {
                last_audio_at,
                reopen_at,
            } => {
                if now >= last_audio_at + IDLE_RELEASE_TIMEOUT {
                    self.phase = RoutingPhase::Idle;
                    return RoutingAction::StopAndLeaveArbitration;
                }
                if reopen_at.is_some_and(|at| now >= at) {
                    self.phase = RoutingPhase::Active {
                        last_audio_at,
                        reopen_at: None,
                    };
                    return RoutingAction::OpenOrReopenStream;
                }
                RoutingAction::None
            }
        }
    }

    fn on_stream_opened(&mut self) {
        if let RoutingPhase::Active { reopen_at, .. } = &mut self.phase {
            *reopen_at = None;
        }
    }

    fn on_stream_open_failed(&mut self, now: Instant) {
        if let RoutingPhase::Active { reopen_at, .. } = &mut self.phase {
            *reopen_at = Some(now + STREAM_RETRY_DELAY);
        }
    }
}

fn open_default_output_stream(
    queue: Arc<BoundedPcmQueue>,
    sample_rate: u32,
    channels: u16,
    error_notifier: Option<SyncSender<WorkerEvent>>,
) -> Result<Stream, String> {
    let host = cpal::default_host();
    let device = host
        .default_output_device()
        .ok_or_else(|| "no default output device".to_string())?;
    let (config, sample_format) = compatible_output_config(&device, sample_rate, channels)?;
    let stream = build_output_stream(
        &device,
        &config,
        sample_format,
        sample_rate,
        channels,
        queue,
        error_notifier,
    )?;
    stream
        .play()
        .map_err(|error| format!("start output stream: {error}"))?;
    Ok(stream)
}

/// Selects a device format matching the protocol stream directly when supported,
/// or falls back to the device's default output configuration for real-time resampling.
fn compatible_output_config(
    device: &cpal::Device,
    sample_rate: u32,
    channels: u16,
) -> Result<(StreamConfig, SampleFormat), String> {
    let requested_sample_rate = cpal::SampleRate(sample_rate);
    if let Ok(configs) = device.supported_output_configs()
        && let Some(supported) = configs
            .filter(|format| {
                format.channels() == channels
                    && format.min_sample_rate() <= requested_sample_rate
                    && requested_sample_rate <= format.max_sample_rate()
            })
            .min_by_key(|format| sample_format_priority(format.sample_format()))
    {
        let sample_format = supported.sample_format();
        let config = supported.with_sample_rate(requested_sample_rate).config();
        return Ok((config, sample_format));
    }

    let fallback = device
        .default_output_config()
        .map_err(|error| format!("query default output format: {error}"))?;
    Ok((fallback.config(), fallback.sample_format()))
}

/// Prefers common native formats while accepting every CPAL sample type.
fn sample_format_priority(sample_format: SampleFormat) -> u8 {
    match sample_format {
        SampleFormat::I16 => 0,
        SampleFormat::F32 => 1,
        SampleFormat::U16 => 2,
        SampleFormat::I32 | SampleFormat::U32 | SampleFormat::F64 => 3,
        SampleFormat::I8
        | SampleFormat::I24
        | SampleFormat::I64
        | SampleFormat::U8
        | SampleFormat::U64 => 4,
        _ => u8::MAX,
    }
}

/// Builds a typed callback that converts queued i16 samples on demand.
fn build_output_stream(
    device: &cpal::Device,
    config: &StreamConfig,
    sample_format: SampleFormat,
    input_sample_rate: u32,
    input_channels: u16,
    queue: Arc<BoundedPcmQueue>,
    error_notifier: Option<SyncSender<WorkerEvent>>,
) -> Result<Stream, String> {
    match sample_format {
        SampleFormat::I8 => build_typed_output_stream::<i8>(
            device,
            config,
            input_sample_rate,
            input_channels,
            queue,
            error_notifier,
        ),
        SampleFormat::I16 => build_typed_output_stream::<i16>(
            device,
            config,
            input_sample_rate,
            input_channels,
            queue,
            error_notifier,
        ),
        SampleFormat::I24 => build_typed_output_stream::<cpal::I24>(
            device,
            config,
            input_sample_rate,
            input_channels,
            queue,
            error_notifier,
        ),
        SampleFormat::I32 => build_typed_output_stream::<i32>(
            device,
            config,
            input_sample_rate,
            input_channels,
            queue,
            error_notifier,
        ),
        SampleFormat::I64 => build_typed_output_stream::<i64>(
            device,
            config,
            input_sample_rate,
            input_channels,
            queue,
            error_notifier,
        ),
        SampleFormat::U8 => build_typed_output_stream::<u8>(
            device,
            config,
            input_sample_rate,
            input_channels,
            queue,
            error_notifier,
        ),
        SampleFormat::U16 => build_typed_output_stream::<u16>(
            device,
            config,
            input_sample_rate,
            input_channels,
            queue,
            error_notifier,
        ),
        SampleFormat::U32 => build_typed_output_stream::<u32>(
            device,
            config,
            input_sample_rate,
            input_channels,
            queue,
            error_notifier,
        ),
        SampleFormat::U64 => build_typed_output_stream::<u64>(
            device,
            config,
            input_sample_rate,
            input_channels,
            queue,
            error_notifier,
        ),
        SampleFormat::F32 => build_typed_output_stream::<f32>(
            device,
            config,
            input_sample_rate,
            input_channels,
            queue,
            error_notifier,
        ),
        SampleFormat::F64 => build_typed_output_stream::<f64>(
            device,
            config,
            input_sample_rate,
            input_channels,
            queue,
            error_notifier,
        ),
        _ => Err(format!(
            "unsupported output sample format: {sample_format:?}"
        )),
    }
}

/// Connects the real-time callback to the nonblocking bounded queue.
fn build_typed_output_stream<T>(
    device: &cpal::Device,
    config: &StreamConfig,
    input_sample_rate: u32,
    input_channels: u16,
    queue: Arc<BoundedPcmQueue>,
    error_notifier: Option<SyncSender<WorkerEvent>>,
) -> Result<Stream, String>
where
    T: Sample + SizedSample + FromSample<i16>,
{
    let needs_resample =
        config.sample_rate.0 != input_sample_rate || config.channels != input_channels;
    let mut cursor = PcmCursor::default();
    let mut resampler = needs_resample.then(|| {
        PcmResampler::new(
            input_sample_rate,
            config.sample_rate.0,
            usize::from(config.channels),
        )
    });
    device
        .build_output_stream::<T, _, _>(
            config,
            move |output, _| {
                if let Some(resampler) = resampler.as_mut() {
                    queue.fill_resampled(output, resampler);
                } else {
                    queue.fill(output, &mut cursor);
                }
            },
            move |error| {
                tracing::warn!(error = %error, "PCM audio output stream error");
                #[cfg(target_os = "macos")]
                if let Some(notifier) = error_notifier.as_ref() {
                    let _ = notifier.try_send(WorkerEvent::StreamError);
                }
                #[cfg(not(target_os = "macos"))]
                let _ = &error_notifier;
            },
            None,
        )
        .map_err(|error| format!("build output stream: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pcm_bytes(samples: &[i16]) -> Vec<u8> {
        samples
            .iter()
            .flat_map(|sample| sample.to_le_bytes())
            .collect()
    }

    #[test]
    fn audible_signal_detection_ignores_silence_and_dither_and_detects_real_audio() {
        assert!(!pcm_has_audible_signal(&[]));
        assert!(!pcm_has_audible_signal(&pcm_bytes(&[0, 0, 1, -1, 3, -3])));
        assert!(!pcm_has_audible_signal(&[0x00, 0x00, 0xff]));
        assert!(pcm_has_audible_signal(&pcm_bytes(&[0, 0, 4])));
        assert!(pcm_has_audible_signal(&pcm_bytes(&[-4])));
        assert!(pcm_has_audible_signal(&pcm_bytes(&[i16::MIN])));
        assert!(pcm_has_audible_signal(&pcm_bytes(&[i16::MAX])));
        let mut packet = [3; 35];
        packet[16] = -3;
        assert!(!pcm_has_audible_signal(&pcm_bytes(&packet)));
        for (index, sample) in [(15, -4), (16, i16::MIN), (31, 4), (34, -4)] {
            packet[index] = sample;
            assert!(
                pcm_has_audible_signal(&pcm_bytes(&packet)),
                "sample {index}"
            );
            packet[index] = 0;
        }
    }

    #[test]
    fn macos_routing_controller_arbitrates_reopens_on_switch_and_releases_on_idle() {
        let mut controller = MacOsRoutingController::new();
        let t0 = Instant::now();

        assert!(!controller.is_holding_arbitration());
        assert_eq!(controller.next_deadline(t0), None);
        assert_eq!(
            controller.on_event(WorkerEvent::DefaultDeviceChanged, t0),
            RoutingAction::None
        );

        // Audible audio begins routing arbitration and opens the stream on completion.
        assert_eq!(
            controller.on_event(WorkerEvent::AudioActive, t0),
            RoutingAction::BeginArbitration { generation: 1 }
        );
        assert!(controller.is_holding_arbitration());
        assert_eq!(
            controller.on_event(
                WorkerEvent::ArbitrationComplete {
                    generation: 99,
                    default_device_changed: true,
                },
                t0 + Duration::from_millis(50),
            ),
            RoutingAction::None
        );
        assert_eq!(
            controller.on_event(
                WorkerEvent::ArbitrationComplete {
                    generation: 1,
                    default_device_changed: true,
                },
                t0 + Duration::from_millis(120),
            ),
            RoutingAction::OpenOrReopenStream
        );

        // Default output change coalesces and reopens the stream without leaving arbitration.
        let t_switch = t0 + Duration::from_secs(1);
        assert_eq!(
            controller.on_event(WorkerEvent::DefaultDeviceChanged, t_switch),
            RoutingAction::None
        );
        assert_eq!(
            controller.on_timeout(t_switch + DEVICE_SWITCH_DEBOUNCE),
            RoutingAction::OpenOrReopenStream
        );

        // Stream errors drop the broken stream immediately and schedule a recovery reopen.
        let t_err = t_switch + Duration::from_secs(1);
        assert_eq!(
            controller.on_event(WorkerEvent::StreamError, t_err),
            RoutingAction::DropStreamOnly
        );
        assert_eq!(
            controller.on_timeout(t_err + STREAM_ERROR_REOPEN_DELAY),
            RoutingAction::OpenOrReopenStream
        );

        // Sustained silence releases arbitration promptly once the idle window expires.
        let t_before_idle = t0 + IDLE_RELEASE_TIMEOUT - Duration::from_millis(1);
        assert_eq!(controller.on_timeout(t_before_idle), RoutingAction::None);
        let t_idle = t0 + IDLE_RELEASE_TIMEOUT;
        assert_eq!(
            controller.on_timeout(t_idle),
            RoutingAction::StopAndLeaveArbitration
        );
        assert!(!controller.is_holding_arbitration());

        let t_resume = t_idle + Duration::from_secs(1);
        assert_eq!(
            controller.on_event(WorkerEvent::AudioActive, t_resume),
            RoutingAction::BeginArbitration { generation: 2 }
        );
        // Arbitration timeout still opens the stream so playback never stalls indefinitely.
        assert_eq!(
            controller.on_timeout(t_resume + ARBITRATION_TIMEOUT),
            RoutingAction::OpenOrReopenStream
        );
        assert_eq!(
            controller.on_event(WorkerEvent::Shutdown, t_resume + ARBITRATION_TIMEOUT),
            RoutingAction::StopAndLeaveArbitration
        );
        assert!(!controller.is_holding_arbitration());
    }

    #[test]
    fn host_audio_routing_bridge_assigns_unique_generations_and_delivers_ready_events() {
        let reported = Arc::new(Mutex::new(Vec::new()));
        let reported_clone = Arc::clone(&reported);
        let bridge = HostAudioRoutingBridge::new(move |active, generation| {
            reported_clone.lock().unwrap().push((active, generation));
        });

        let mut first =
            MacOsRoutingController::with_generation_counter(bridge.generation_counter());
        let mut second =
            MacOsRoutingController::with_generation_counter(bridge.generation_counter());
        let t0 = Instant::now();

        let RoutingAction::BeginArbitration { generation: gen1 } =
            first.on_event(WorkerEvent::AudioActive, t0)
        else {
            panic!("expected first controller to begin arbitration");
        };
        let RoutingAction::BeginArbitration { generation: gen2 } =
            second.on_event(WorkerEvent::AudioActive, t0)
        else {
            panic!("expected second controller to begin arbitration");
        };
        assert_ne!(gen1, gen2);

        bridge.notify_state(true, gen1);
        bridge.notify_state(false, 0);
        assert_eq!(*reported.lock().unwrap(), vec![(true, gen1), (false, 0)]);

        let (tx, rx) = mpsc::sync_channel(4);
        let (closed_tx, closed_rx) = mpsc::sync_channel(1);
        drop(closed_rx);
        bridge.register_worker(closed_tx);
        bridge.register_worker(tx);

        bridge.notify_ready(gen2);
        assert_eq!(
            rx.try_recv().unwrap(),
            WorkerEvent::ArbitrationComplete {
                generation: gen2,
                default_device_changed: true,
            }
        );
        assert_eq!(bridge.inner.workers.lock().unwrap().len(), 1);
    }
}
