// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::{
    io::{BufRead as _, BufReader},
    sync::mpsc,
    thread,
    time::Duration,
};

use crate::{
    RemoteDesktopConnectionProfile, RemoteDesktopFakeBackend, RemoteDesktopFrameCompression,
    RemoteDesktopFrameDeliverySlot, RemoteDesktopFrameFormat, RemoteDesktopHelperEvent,
    RemoteDesktopHelperRequest, RemoteDesktopMonitorLayout, RemoteDesktopProtocol,
    RemoteDesktopProviderManifest, RemoteDesktopSecret, RemoteDesktopSessionId,
    RemoteDesktopSessionOptions, RemoteDesktopSize, is_remote_desktop_frame_event,
};
use crate::{helper_process, request_writer};

const HELPER_CLOSE_GRACE_PERIOD: Duration = Duration::from_secs(2);
const HELPER_LIVENESS_CHECK_INTERVAL: Duration = Duration::from_millis(250);
const HELPER_STDOUT_READ_BUFFER_BYTES: usize = 256 * 1024;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct RemoteDesktopReaderOutcome {
    terminal_delivery_sent: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RemoteDesktopWorkerId {
    pub session_id: RemoteDesktopSessionId,
    pub request_id: u64,
}

impl RemoteDesktopWorkerId {
    pub fn new(session_id: RemoteDesktopSessionId, request_id: u64) -> Self {
        Self {
            session_id,
            request_id,
        }
    }
}

#[derive(Debug)]
pub enum RemoteDesktopWorkerDelivery {
    FrameReady {
        worker_id: RemoteDesktopWorkerId,
    },
    FrameRecoveryRequired {
        worker_id: RemoteDesktopWorkerId,
    },
    Event {
        worker_id: RemoteDesktopWorkerId,
        event: RemoteDesktopHelperEvent,
    },
    TransportFailed {
        worker_id: RemoteDesktopWorkerId,
        message: String,
    },
}

pub struct RemoteDesktopWorkerConfig {
    pub worker_id: RemoteDesktopWorkerId,
    pub profile: RemoteDesktopConnectionProfile,
    pub provider: RemoteDesktopProviderManifest,
    pub password_available: bool,
    pub initial_size: RemoteDesktopSize,
    pub scale_factor: Option<u32>,
    pub monitor_layout: RemoteDesktopMonitorLayout,
}

pub fn run_remote_desktop_worker(
    config: RemoteDesktopWorkerConfig,
    frame_slot: RemoteDesktopFrameDeliverySlot,
    request_rx: mpsc::Receiver<RemoteDesktopHelperRequest>,
    delivery_tx: mpsc::Sender<RemoteDesktopWorkerDelivery>,
) {
    run_remote_desktop_worker_with_close_grace(
        config,
        frame_slot,
        request_rx,
        delivery_tx,
        HELPER_CLOSE_GRACE_PERIOD,
        None,
    );
}

type ReaderWake = std::sync::Weak<mpsc::Sender<RemoteDesktopHelperRequest>>;

/// A weak wake endpoint lets a blocked writer observe reader EOF without keeping the session alive.
pub fn run_remote_desktop_worker_with_wake(
    config: RemoteDesktopWorkerConfig,
    frame_slot: RemoteDesktopFrameDeliverySlot,
    request_rx: mpsc::Receiver<RemoteDesktopHelperRequest>,
    delivery_tx: mpsc::Sender<RemoteDesktopWorkerDelivery>,
    wake: ReaderWake,
) {
    run_remote_desktop_worker_with_close_grace(
        config,
        frame_slot,
        request_rx,
        delivery_tx,
        HELPER_CLOSE_GRACE_PERIOD,
        Some(wake),
    );
}

struct WakeOnExit {
    sender: Option<ReaderWake>,
    exited: std::sync::Arc<std::sync::atomic::AtomicBool>,
}
impl Drop for WakeOnExit {
    fn drop(&mut self) {
        self.exited
            .store(true, std::sync::atomic::Ordering::Release);
        if let Some(sender) = self.sender.as_ref().and_then(std::sync::Weak::upgrade) {
            let _ = sender.send(RemoteDesktopHelperRequest::Close);
        }
    }
}

fn run_remote_desktop_worker_with_close_grace(
    config: RemoteDesktopWorkerConfig,
    frame_slot: RemoteDesktopFrameDeliverySlot,
    request_rx: mpsc::Receiver<RemoteDesktopHelperRequest>,
    delivery_tx: mpsc::Sender<RemoteDesktopWorkerDelivery>,
    close_grace_period: Duration,
    reader_wake: Option<ReaderWake>,
) {
    let _worker_span = tracing::info_span!(
        "remote_desktop_worker",
        provider_id = %config.provider.id,
        protocol = ?config.profile.protocol,
        request_id = config.worker_id.request_id,
    )
    .entered();
    let options = &config.profile.session_options;
    let missing = match config.profile.protocol {
        crate::RemoteDesktopProtocol::Rdp => {
            (!config.provider.capabilities.rdp_launch_options
                && (options.rdp.negotiate_kerberos
                    || !options.rdp.alternate_shell.is_empty()
                    || !options.rdp.work_dir.is_empty()))
                || (options.rdp.redirect_printer && !config.provider.capabilities.rdp_printer)
                || (config.profile.shared_folder.is_some()
                    && !config.provider.capabilities.rdp_shared_folder)
        }
        crate::RemoteDesktopProtocol::Vnc => {
            !config.provider.capabilities.vnc_route_options
                && (options.vnc.route != crate::VncRoute::Direct
                    || options.vnc.depth != crate::VncDepth::Full)
        }
        crate::RemoteDesktopProtocol::Spice => {
            (config.profile.shared_folder.is_some() && !config.provider.capabilities.spice_webdav)
                || (options.spice.usb_redirection
                    && !config.provider.capabilities.spice_usb_redirection)
                || ((options.spice.tls_port.is_some()
                    || !options.spice.ca_cert_pem.is_empty()
                    || !options.spice.host_subject.is_empty()
                    || !options.spice.tls_ciphers.is_empty())
                    && !config.provider.capabilities.spice_tls)
        }
    };
    if missing {
        tracing::warn!(
            provider_id = %config.provider.id,
            protocol = ?config.profile.protocol,
            request_id = config.worker_id.request_id,
            "remote desktop provider missing required capabilities for requested connection options"
        );
        send_delivery(&delivery_tx,RemoteDesktopWorkerDelivery::TransportFailed{worker_id:config.worker_id,message:"The installed remote desktop plugin does not support the requested connection options.".into()});
        return;
    }
    match helper_process::spawn_remote_desktop_helper(&config.provider) {
        Ok(mut helper) => {
            tracing::info!(
                provider_id = %config.provider.id,
                protocol = ?config.profile.protocol,
                request_id = config.worker_id.request_id,
                pid = helper.child.id(),
                "Spawned remote desktop helper process"
            );
            let stdout = helper.child.stdout.take();
            let stderr = helper.child.stderr.take();
            let stderr_thread = stderr.and_then(|stderr| {
                let provider_id = config.provider.id.clone();
                let protocol = config.profile.protocol;
                let request_id = config.worker_id.request_id;
                thread::Builder::new()
                    .name(format!("remote-desktop-stderr-{request_id}"))
                    .spawn(move || {
                        forward_remote_desktop_helper_stderr(
                            &provider_id,
                            protocol,
                            request_id,
                            stderr,
                        );
                    })
                    .ok()
            });
            #[allow(unused_mut)]
            let mut connect = initial_connect_request(
                &config.profile,
                &config.provider,
                config.password_available,
                config.initial_size,
                config.scale_factor,
                config.monitor_layout,
            );
            #[cfg(any(target_os = "macos", target_os = "linux", windows))]
            helper.frames.attach(&mut connect);
            if let Err(error) = helper_process::write_initial_remote_desktop_connect(
                &mut helper.child,
                &mut helper.stdin,
                &connect,
            ) {
                tracing::error!(
                    provider_id = %config.provider.id,
                    protocol = ?config.profile.protocol,
                    request_id = config.worker_id.request_id,
                    error = %error,
                    "Failed to write initial remote desktop connect request"
                );
                if let Some(stderr_thread) = stderr_thread {
                    let _ = stderr_thread.join();
                }
                send_delivery(
                    &delivery_tx,
                    RemoteDesktopWorkerDelivery::TransportFailed {
                        worker_id: config.worker_id,
                        message: error.to_string(),
                    },
                );
                return;
            }

            let event_driven = reader_wake.is_some();
            let exited = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let reader_thread = stdout.and_then(|stdout| {
                let exited = exited.clone();
                let reader_worker_id = config.worker_id.clone();
                let reader_tx = delivery_tx.clone();
                let reader_frame_slot = frame_slot.clone();
                thread::Builder::new()
                    .name(format!(
                        "remote-desktop-reader-{}",
                        reader_worker_id.request_id
                    ))
                    .spawn(move || {
                        let _wake = WakeOnExit {
                            sender: reader_wake,
                            exited,
                        };
                        read_remote_desktop_events(
                            reader_worker_id,
                            stdout,
                            reader_tx,
                            reader_frame_slot,
                            #[cfg(any(target_os = "macos", target_os = "linux", windows))]
                            helper.frames,
                        )
                    })
                    .ok()
            });

            let mut exit_status = None;
            let mut pending_transport_failure = None;
            let mut request_pacing = request_writer::RemoteDesktopRequestPacing::default();
            loop {
                match helper.child.try_wait() {
                    Ok(Some(status)) => {
                        exit_status = Some(status);
                        break;
                    }
                    Ok(None) => {}
                    Err(error) => {
                        pending_transport_failure = Some(error.to_string());
                        break;
                    }
                }

                let result = if event_driven && reader_thread.is_some() {
                    let Ok(first) = request_rx.recv() else {
                        break;
                    };
                    if exited.load(std::sync::atomic::Ordering::Acquire) {
                        break;
                    }
                    request_writer::write_remote_desktop_request_batch_from_first(
                        &mut helper.stdin,
                        &request_rx,
                        first,
                        &mut request_pacing,
                    )
                } else {
                    request_writer::write_remote_desktop_request_batch(
                        &mut helper.stdin,
                        &request_rx,
                        HELPER_LIVENESS_CHECK_INTERVAL,
                        &mut request_pacing,
                    )
                };
                match result {
                    Ok(request_writer::RemoteDesktopRequestBatchOutcome::Continue) => {}
                    Ok(request_writer::RemoteDesktopRequestBatchOutcome::ShutdownRequested) => {
                        break;
                    }
                    Err(error) => {
                        pending_transport_failure = Some(error.to_string());
                        break;
                    }
                }
            }
            drop(helper.stdin);
            // Close is cooperative first. A helper that ignores the protocol is
            // killed and reaped only after the session-scoped grace period.
            let exit_code = exit_status
                .or_else(|| {
                    helper_process::wait_for_remote_desktop_helper_exit(
                        &mut helper.child,
                        close_grace_period,
                        HELPER_LIVENESS_CHECK_INTERVAL,
                    )
                })
                .and_then(|status| status.code());
            // The reader owns helper-reported termination semantics. Join it before deciding
            // whether a writer-side pipe error is the only available failure reason.
            let reader_outcome = reader_thread
                .and_then(|reader_thread| reader_thread.join().ok())
                .unwrap_or_default();
            if let Some(stderr_thread) = stderr_thread {
                let _ = stderr_thread.join();
            }
            if exit_code.is_some_and(|code| code != 0) || pending_transport_failure.is_some() {
                tracing::warn!(
                    provider_id = %config.provider.id,
                    protocol = ?config.profile.protocol,
                    request_id = config.worker_id.request_id,
                    exit_code = ?exit_code,
                    transport_failure = pending_transport_failure.as_deref().unwrap_or(""),
                    "Remote desktop helper terminated abnormally"
                );
            } else {
                tracing::info!(
                    provider_id = %config.provider.id,
                    protocol = ?config.profile.protocol,
                    request_id = config.worker_id.request_id,
                    exit_code = ?exit_code,
                    "Remote desktop helper exited"
                );
            }
            deliver_pending_transport_failure(
                &delivery_tx,
                &config.worker_id,
                pending_transport_failure,
                reader_outcome,
            );
            send_delivery(
                &delivery_tx,
                RemoteDesktopWorkerDelivery::Event {
                    worker_id: config.worker_id,
                    event: RemoteDesktopHelperEvent::Terminated { exit_code },
                },
            );
            return;
        }
        Err(error) if !remote_desktop_provider_uses_fake_backend(&config.provider) => {
            tracing::error!(
                provider_id = %config.provider.id,
                protocol = ?config.profile.protocol,
                request_id = config.worker_id.request_id,
                error = %error,
                "Remote desktop helper failed to start"
            );
            send_delivery(
                &delivery_tx,
                RemoteDesktopWorkerDelivery::TransportFailed {
                    worker_id: config.worker_id,
                    message: format!("Remote desktop helper failed to start: {error}"),
                },
            );
            return;
        }
        Err(_) => {}
    }

    // Preview providers alone may fall back to the in-process fake backend.
    run_fake_worker(config, frame_slot, request_rx, delivery_tx);
}

pub fn connect_request(
    profile: &RemoteDesktopConnectionProfile,
    password: Option<RemoteDesktopSecret>,
    initial_size: RemoteDesktopSize,
    scale_factor: Option<u32>,
) -> RemoteDesktopHelperRequest {
    RemoteDesktopHelperRequest::Connect {
        protocol: profile.protocol,
        endpoint: profile.endpoint.clone(),
        username: profile.username.clone(),
        // Credentials cross the process boundary without entering the profile model.
        password,
        domain: profile.domain.clone(),
        size: RemoteDesktopSize::clamped(initial_size.width, initial_size.height),
        scale_factor,
        read_only: profile.read_only,
    }
}

pub fn initial_connect_request(
    profile: &RemoteDesktopConnectionProfile,
    provider: &RemoteDesktopProviderManifest,
    password_available: bool,
    initial_size: RemoteDesktopSize,
    scale_factor: Option<u32>,
    monitor_layout: RemoteDesktopMonitorLayout,
) -> RemoteDesktopHelperRequest {
    let session_options = effective_session_options(profile.session_options.clone(), provider);
    let monitor_layout = if session_options.display.use_all_monitors {
        monitor_layout
    } else {
        RemoteDesktopMonitorLayout::default()
    };

    RemoteDesktopHelperRequest::StartConnect {
        protocol: profile.protocol,
        endpoint: profile.endpoint.clone(),
        transport_endpoint: profile.transport_endpoint.clone(),
        socks_proxy: profile
            .socks_proxy
            .as_ref()
            .map(|proxy| proxy.duplicate_for_connect()),
        shared_folder: profile.shared_folder.clone(),
        shared_folder_writable: profile.shared_folder.is_some() && profile.shared_folder_writable,
        password_available,
        username_available: profile
            .username
            .as_deref()
            .is_some_and(|username| !username.trim().is_empty()),
        size: RemoteDesktopSize::clamped(initial_size.width, initial_size.height),
        scale_factor,
        read_only: profile.read_only,
        session_options,
        monitor_layout,
        // Only macOS requires parent GUI-process `AVAudioRoutingArbiter` coordination.
        host_audio_routing: cfg!(target_os = "macos"),
        frame_channel: None,
    }
}

pub fn effective_session_options(
    requested: RemoteDesktopSessionOptions,
    provider: &RemoteDesktopProviderManifest,
) -> RemoteDesktopSessionOptions {
    let capabilities = &provider.capabilities;
    RemoteDesktopSessionOptions {
        video_decode: capabilities
            .hardware_video_decode
            .then_some(requested.video_decode.unwrap_or_default()),
        clipboard: crate::RemoteDesktopClipboardOptions {
            text: requested.clipboard.text && capabilities.clipboard_text,
            images: requested.clipboard.images && capabilities.clipboard_data,
            files: requested.clipboard.files && capabilities.clipboard_files,
        },
        audio: crate::RemoteDesktopAudioOptions {
            playback: requested.audio.playback && capabilities.audio_playback,
            capture: requested.audio.capture && capabilities.audio_capture,
        },
        display: crate::RemoteDesktopDisplayOptions {
            use_all_monitors: requested.display.use_all_monitors && capabilities.multi_monitor,
            default_resolution: requested
                .display
                .default_resolution
                .map(|s| RemoteDesktopSize::clamped(s.width, s.height)),
        },
        // Keyboard mapping is a local client policy, not a negotiated provider capability.
        keyboard: requested.keyboard,
        // RDP compatibility is a connection policy, not a negotiated provider capability.
        rdp: requested.rdp,
        // VNC connection preferences are policy inputs, not negotiated provider capabilities.
        vnc: requested.vnc,
        // SPICE connection preferences are policy inputs; capability-gated features are checked before spawn.
        spice: requested.spice,
    }
}

pub fn remote_desktop_provider_uses_fake_backend(provider: &RemoteDesktopProviderManifest) -> bool {
    provider.entry.args.iter().any(|arg| arg == "--fake")
}

fn redact_diagnostic_line(line: &str) -> zeroize::Zeroizing<String> {
    #[cfg(not(target_family = "wasm"))]
    {
        oxideterm_audit::redact(line)
    }
    #[cfg(target_family = "wasm")]
    {
        zeroize::Zeroizing::new(line.to_owned())
    }
}

fn forward_remote_desktop_helper_stderr(
    provider_id: &str,
    protocol: RemoteDesktopProtocol,
    request_id: u64,
    stderr: impl std::io::Read,
) {
    const MAX_LOGGED_LINES: usize = 200;
    const MAX_LINE_BYTES: usize = 1024;
    let mut reader = BufReader::new(stderr);
    let mut logged = 0usize;
    let mut buf = Vec::new();
    loop {
        buf.clear();
        match reader.read_until(b'\n', &mut buf) {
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
                        let redacted = redact_diagnostic_line(trimmed);
                        tracing::warn!(
                            provider_id,
                            protocol = ?protocol,
                            request_id,
                            stderr = %redacted.as_str(),
                            "Remote desktop helper stderr"
                        );
                        logged += 1;
                        if logged == MAX_LOGGED_LINES {
                            tracing::warn!(
                                provider_id,
                                protocol = ?protocol,
                                request_id,
                                max_lines = MAX_LOGGED_LINES,
                                "Remote desktop helper stderr logging capped; draining remaining output"
                            );
                        }
                    }
                }
            }
        }
    }
}

pub(crate) fn read_inline_event(
    reader: &mut impl std::io::BufRead,
    slot: &RemoteDesktopFrameDeliverySlot,
) -> Result<Option<RemoteDesktopHelperEvent>, crate::RemoteDesktopJsonLineError> {
    let mut event = crate::codec::read_event_line_with_frame_buffer(reader, &mut |len| {
        slot.take_reusable_frame_buffer(len)
    })?;
    if let Some(event) = &mut event
        && slot.needs_inline_pixels(event)
    {
        normalize_frame_event_to_opaque_bgra(event);
    }
    Ok(event)
}

fn read_remote_desktop_events(
    worker_id: RemoteDesktopWorkerId,
    stdout: impl std::io::Read,
    delivery_tx: mpsc::Sender<RemoteDesktopWorkerDelivery>,
    frame_slot: RemoteDesktopFrameDeliverySlot,
    #[cfg(any(target_os = "macos", target_os = "linux", windows))]
    mut frames: crate::graphics::HostFrames,
) -> RemoteDesktopReaderOutcome {
    let mut reader = BufReader::with_capacity(HELPER_STDOUT_READ_BUFFER_BYTES, stdout);
    let mut outcome = RemoteDesktopReaderOutcome::default();
    loop {
        #[cfg(any(target_os = "macos", target_os = "linux", windows))]
        let next = frames.read(&mut reader, &frame_slot, || {
            send_delivery(
                &delivery_tx,
                RemoteDesktopWorkerDelivery::FrameRecoveryRequired {
                    worker_id: worker_id.clone(),
                },
            );
        });
        #[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
        let next = read_inline_event(&mut reader, &frame_slot);
        match next {
            Ok(Some(event)) => {
                match &event {
                    RemoteDesktopHelperEvent::Connected { size } => {
                        tracing::info!(
                            request_id = worker_id.request_id,
                            width = size.width,
                            height = size.height,
                            "Remote desktop helper connected"
                        );
                    }
                    RemoteDesktopHelperEvent::Disconnected { reason } => {
                        let redacted_reason = reason
                            .as_deref()
                            .map(redact_diagnostic_line)
                            .unwrap_or_else(|| zeroize::Zeroizing::new(String::new()));
                        tracing::info!(
                            request_id = worker_id.request_id,
                            reason = %redacted_reason.as_str(),
                            "Remote desktop helper disconnected"
                        );
                    }
                    RemoteDesktopHelperEvent::ConnectionFailure { category, message } => {
                        let redacted = redact_diagnostic_line(message);
                        tracing::warn!(
                            request_id = worker_id.request_id,
                            category = ?category,
                            message = %redacted.as_str(),
                            "Remote desktop helper reported connection failure"
                        );
                    }
                    _ => {}
                }
                if is_terminal_helper_event(&event) {
                    outcome.terminal_delivery_sent = true;
                }
                deliver_worker_event(&worker_id, event, &delivery_tx, &frame_slot);
            }
            Ok(None) => break,
            Err(error) => {
                tracing::error!(
                    request_id = worker_id.request_id,
                    error = %error,
                    "Failed to read remote desktop helper event stream"
                );
                if !outcome.terminal_delivery_sent {
                    send_delivery(
                        &delivery_tx,
                        RemoteDesktopWorkerDelivery::TransportFailed {
                            worker_id,
                            message: error.to_string(),
                        },
                    );
                    outcome.terminal_delivery_sent = true;
                }
                break;
            }
        }
    }
    outcome
}

/// Offloads RGBA->BGRA channel swapping and opaque alpha normalization onto the
/// background helper reader thread so the UI thread never rewrites full frames.
fn normalize_frame_event_to_opaque_bgra(event: &mut RemoteDesktopHelperEvent) {
    match event {
        RemoteDesktopHelperEvent::Frame { frame } if frame.is_complete() => {
            normalize_pixels_to_opaque_bgra(&mut frame.bytes, frame.format);
            frame.format = RemoteDesktopFrameFormat::Bgra8;
        }
        RemoteDesktopHelperEvent::FrameUpdate { update }
            if update.compression == RemoteDesktopFrameCompression::None
                && update.is_complete() =>
        {
            normalize_pixels_to_opaque_bgra(&mut update.bytes, update.format);
            update.format = RemoteDesktopFrameFormat::Bgra8;
        }
        RemoteDesktopHelperEvent::FrameUpdateBatch { batch } => {
            for update in &mut batch.updates {
                if update.compression == RemoteDesktopFrameCompression::None && update.is_complete()
                {
                    normalize_pixels_to_opaque_bgra(&mut update.bytes, update.format);
                    update.format = RemoteDesktopFrameFormat::Bgra8;
                }
            }
        }
        _ => {}
    }
}

fn normalize_pixels_to_opaque_bgra(bytes: &mut [u8], format: RemoteDesktopFrameFormat) {
    match format {
        RemoteDesktopFrameFormat::Rgba8 => oxideterm_pixels::Transform::RgbaToOpaqueBgra,
        RemoteDesktopFrameFormat::Bgra8 => oxideterm_pixels::Transform::ForceOpaque,
    }
    .apply(bytes);
}

fn is_terminal_helper_event(event: &RemoteDesktopHelperEvent) -> bool {
    matches!(
        event,
        RemoteDesktopHelperEvent::ConnectionFailure { .. }
            | RemoteDesktopHelperEvent::Disconnected { .. }
            | RemoteDesktopHelperEvent::Terminated { .. }
    )
}

fn deliver_pending_transport_failure(
    delivery_tx: &mpsc::Sender<RemoteDesktopWorkerDelivery>,
    worker_id: &RemoteDesktopWorkerId,
    pending_message: Option<String>,
    reader_outcome: RemoteDesktopReaderOutcome,
) {
    let Some(message) = pending_message else {
        return;
    };
    if reader_outcome.terminal_delivery_sent {
        return;
    }
    send_delivery(
        delivery_tx,
        RemoteDesktopWorkerDelivery::TransportFailed {
            worker_id: worker_id.clone(),
            message,
        },
    );
}

fn deliver_worker_event(
    worker_id: &RemoteDesktopWorkerId,
    event: RemoteDesktopHelperEvent,
    delivery_tx: &mpsc::Sender<RemoteDesktopWorkerDelivery>,
    frame_slot: &RemoteDesktopFrameDeliverySlot,
) {
    if !is_remote_desktop_frame_event(&event) {
        send_delivery(
            delivery_tx,
            RemoteDesktopWorkerDelivery::Event {
                worker_id: worker_id.clone(),
                event,
            },
        );
        return;
    }

    let decision = frame_slot.push(event);
    if decision.recovery_required {
        send_delivery(
            delivery_tx,
            RemoteDesktopWorkerDelivery::FrameRecoveryRequired {
                worker_id: worker_id.clone(),
            },
        );
    }
    if decision.frame_ready {
        send_delivery(
            delivery_tx,
            RemoteDesktopWorkerDelivery::FrameReady {
                worker_id: worker_id.clone(),
            },
        );
    }
}

fn run_fake_worker(
    config: RemoteDesktopWorkerConfig,
    frame_slot: RemoteDesktopFrameDeliverySlot,
    request_rx: mpsc::Receiver<RemoteDesktopHelperRequest>,
    delivery_tx: mpsc::Sender<RemoteDesktopWorkerDelivery>,
) {
    let mut backend = RemoteDesktopFakeBackend::new(config.profile.protocol);
    for mut event in backend.handle_request(connect_request(
        &config.profile,
        None,
        config.initial_size,
        config.scale_factor,
    )) {
        normalize_frame_event_to_opaque_bgra(&mut event);
        deliver_worker_event(&config.worker_id, event, &delivery_tx, &frame_slot);
    }

    for request in request_rx {
        let should_close = matches!(request, RemoteDesktopHelperRequest::Close);
        for mut event in backend.handle_request(request) {
            normalize_frame_event_to_opaque_bgra(&mut event);
            deliver_worker_event(&config.worker_id, event, &delivery_tx, &frame_slot);
        }
        if should_close {
            break;
        }
    }
}

fn send_delivery(
    delivery_tx: &mpsc::Sender<RemoteDesktopWorkerDelivery>,
    delivery: RemoteDesktopWorkerDelivery,
) {
    let _ = delivery_tx.send(delivery);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        RemoteDesktopEndpoint, RemoteDesktopProtocol, builtin_preview_provider_registry,
        builtin_provider_manifest,
    };

    fn profile() -> RemoteDesktopConnectionProfile {
        RemoteDesktopConnectionProfile {
            pre_connect_command: None,
            id: "preview-rdp".to_string(),
            label: "RDP Preview".to_string(),
            protocol: RemoteDesktopProtocol::Rdp,
            endpoint: RemoteDesktopEndpoint::for_protocol(
                "preview.local",
                RemoteDesktopProtocol::Rdp,
            ),
            transport_endpoint: None,
            socks_proxy: None,
            shared_folder: None,
            shared_folder_writable: false,
            username: None,
            domain: None,
            credential_ref: None,
            read_only: false,
            session_options: RemoteDesktopSessionOptions::default(),
        }
    }

    #[test]
    fn connect_request_preserves_measured_size_and_scale() {
        let request = connect_request(
            &profile(),
            None,
            RemoteDesktopSize {
                width: 1600,
                height: 900,
            },
            Some(200),
        );

        assert!(matches!(
            request,
            RemoteDesktopHelperRequest::Connect {
                size: RemoteDesktopSize {
                    width: 1600,
                    height: 900
                },
                scale_factor: Some(200),
                ..
            }
        ));
    }

    #[test]
    fn staged_vnc_preflight_sends_only_credential_availability() {
        let mut vnc_profile = profile();
        vnc_profile.protocol = RemoteDesktopProtocol::Vnc;
        vnc_profile.username = Some("operator".to_string());
        vnc_profile.endpoint =
            RemoteDesktopEndpoint::for_protocol("preview.local", RemoteDesktopProtocol::Vnc);
        let request = initial_connect_request(
            &vnc_profile,
            &builtin_provider_manifest(RemoteDesktopProtocol::Vnc).unwrap(),
            true,
            RemoteDesktopSize {
                width: 1280,
                height: 720,
            },
            None,
            RemoteDesktopMonitorLayout::default(),
        );

        let encoded = serde_json::to_string(&request).unwrap();
        assert!(encoded.contains("\"passwordAvailable\":true"));
        assert!(!encoded.contains("\"frameChannel\""));
        assert!(encoded.contains("\"usernameAvailable\":true"));
        assert!(!encoded.contains("\"password\":"));
        assert!(!encoded.contains("\"username\":"));
        assert!(!encoded.contains("\"domain\":"));
    }

    #[test]
    fn effective_options_never_exceed_provider_capabilities() {
        let mut provider = builtin_provider_manifest(RemoteDesktopProtocol::Vnc).unwrap();
        // A custom provider can still cap user options below built-in support.
        provider.capabilities.clipboard_data = false;
        provider.capabilities.clipboard_files = false;
        let requested = RemoteDesktopSessionOptions {
            video_decode: Some(crate::VideoDecodePreference::Software),
            clipboard: crate::RemoteDesktopClipboardOptions {
                text: true,
                images: true,
                files: true,
            },
            audio: crate::RemoteDesktopAudioOptions {
                playback: true,
                capture: true,
            },
            display: crate::RemoteDesktopDisplayOptions {
                use_all_monitors: true,
                default_resolution: Some(RemoteDesktopSize {
                    width: 9000,
                    height: 1080,
                }),
            },
            keyboard: crate::RemoteDesktopKeyboardOptions::default(),
            rdp: crate::RemoteDesktopRdpOptions {
                network_profile: crate::RemoteDesktopRdpNetworkProfile::LowBandwidth,
                disable_graphics_pipeline: true,
                ..Default::default()
            },
            vnc: crate::RemoteDesktopVncOptions::default(),
            spice: crate::RemoteDesktopSpiceOptions::default(),
        };

        let effective = effective_session_options(requested, &provider);
        assert_eq!(effective.video_decode, None);

        assert!(effective.clipboard.text);
        assert!(!effective.clipboard.images);
        assert!(!effective.clipboard.files);
        assert!(effective.audio.playback);
        assert!(!effective.audio.capture);
        assert!(effective.display.use_all_monitors);
        assert_eq!(
            effective.display.default_resolution,
            Some(RemoteDesktopSize {
                width: RemoteDesktopSize::MAX_DIMENSION,
                height: 1080,
            })
        );
        assert_eq!(
            effective
                .display
                .effective_default_resolution(RemoteDesktopProtocol::Rdp),
            None
        );
        assert_eq!(
            effective.rdp.network_profile,
            crate::RemoteDesktopRdpNetworkProfile::LowBandwidth
        );
        assert!(effective.rdp.disable_graphics_pipeline);
    }

    #[test]
    fn helper_protocol_failure_suppresses_later_reader_transport_error() {
        let worker_id = RemoteDesktopWorkerId::new(RemoteDesktopSessionId::new(), 41);
        let event = RemoteDesktopHelperEvent::ConnectionFailure {
            message: "ClearCodec decode failed".to_string(),
            category: Some(crate::RemoteDesktopErrorCategory::Protocol),
        };
        let input = format!(
            "{}\nnot-valid-json\n",
            serde_json::to_string(&event).unwrap()
        );
        let (delivery_tx, delivery_rx) = mpsc::channel();

        let outcome = read_remote_desktop_events(
            worker_id,
            input.as_bytes(),
            delivery_tx,
            RemoteDesktopFrameDeliverySlot::new(),
            #[cfg(any(target_os = "macos", target_os = "linux", windows))]
            Default::default(),
        );

        assert!(outcome.terminal_delivery_sent);
        let deliveries = delivery_rx.try_iter().collect::<Vec<_>>();
        assert_eq!(deliveries.len(), 1);
        assert!(matches!(
            &deliveries[0],
            RemoteDesktopWorkerDelivery::Event {
                event: RemoteDesktopHelperEvent::ConnectionFailure {
                    category: Some(crate::RemoteDesktopErrorCategory::Protocol),
                    ..
                },
                ..
            }
        ));
    }

    #[test]
    fn pending_transport_failure_is_delivered_without_helper_terminal_reason() {
        let worker_id = RemoteDesktopWorkerId::new(RemoteDesktopSessionId::new(), 42);
        let (delivery_tx, delivery_rx) = mpsc::channel();

        deliver_pending_transport_failure(
            &delivery_tx,
            &worker_id,
            Some("helper pipe closed".to_string()),
            RemoteDesktopReaderOutcome::default(),
        );

        assert!(matches!(
            delivery_rx.recv().unwrap(),
            RemoteDesktopWorkerDelivery::TransportFailed { message, .. }
                if message == "helper pipe closed"
        ));
    }

    #[test]
    fn helper_terminal_reason_suppresses_pending_transport_failure() {
        let worker_id = RemoteDesktopWorkerId::new(RemoteDesktopSessionId::new(), 43);
        let (delivery_tx, delivery_rx) = mpsc::channel();

        deliver_pending_transport_failure(
            &delivery_tx,
            &worker_id,
            Some("os error 232".to_string()),
            RemoteDesktopReaderOutcome {
                terminal_delivery_sent: true,
            },
        );

        assert!(delivery_rx.try_recv().is_err());
    }

    #[test]
    #[cfg(unix)]
    fn close_kills_and_reaps_a_helper_that_ignores_the_protocol() {
        for (script, explicit_close) in [
            ("IFS= read -r _line; exec sleep 3", true),
            ("IFS= read -r _line; exec 1>&-; exec sleep 3", false),
        ] {
            let mut provider = builtin_provider_manifest(RemoteDesktopProtocol::Rdp).unwrap();
            provider.entry.command = "sh".to_string();
            provider.entry.args = vec!["-c".to_string(), script.to_string()];
            provider.entry.working_dir = None;
            let config = RemoteDesktopWorkerConfig {
                worker_id: RemoteDesktopWorkerId::new(RemoteDesktopSessionId::new(), 7),
                profile: profile(),
                provider,
                password_available: false,
                initial_size: RemoteDesktopSize {
                    width: 1280,
                    height: 720,
                },
                scale_factor: None,
                monitor_layout: RemoteDesktopMonitorLayout::default(),
            };
            let (request_tx, request_rx) = mpsc::channel();
            let request_tx = std::sync::Arc::new(request_tx);
            if explicit_close {
                request_tx.send(RemoteDesktopHelperRequest::Close).unwrap();
            }
            let (delivery_tx, delivery_rx) = mpsc::channel();
            let started_at = std::time::Instant::now();

            run_remote_desktop_worker_with_close_grace(
                config,
                RemoteDesktopFrameDeliverySlot::new(),
                request_rx,
                delivery_tx,
                Duration::from_millis(20),
                Some(std::sync::Arc::downgrade(&request_tx)),
            );

            assert!(started_at.elapsed() < Duration::from_secs(1));
            assert!(delivery_rx.try_iter().any(|delivery| {
                matches!(
                    delivery,
                    RemoteDesktopWorkerDelivery::Event {
                        event: RemoteDesktopHelperEvent::Terminated { .. },
                        ..
                    }
                )
            }));
        }
    }
}
