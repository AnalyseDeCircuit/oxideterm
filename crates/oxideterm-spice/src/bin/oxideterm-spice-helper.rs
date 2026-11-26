// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Translates the protocol-neutral helper contract into the versioned
//! OxideSpice helper protocol.
//!
//! The application-side worker speaks one JSON-lines dialect for every remote
//! desktop protocol. OxideSpice ships its own signed helper with a richer
//! request/event vocabulary, so this bridge owns that translation instead of
//! leaking a second dialect into the GPUI layer.

use std::{
    io::{self, BufReader, BufWriter, Write},
    path::{Path, PathBuf},
    process::ExitCode,
    sync::mpsc,
    thread,
};

use oxideterm_remote_desktop::{
    RemoteDesktopFrameDeliverySlot, RemoteDesktopHelperEvent, RemoteDesktopHelperRequest,
    RemoteDesktopMonitorLayout, RemoteDesktopProtocol, RemoteDesktopSessionId, RemoteDesktopSize,
    RemoteDesktopWorkerId, read_request_line, write_event_line,
};
use oxideterm_spice::{
    SpiceConnectOptions, SpiceHelperCommand, SpiceRemoteDesktopAdapter, SpiceSecret,
    SpiceWorkerConfig, SpiceWorkerDelivery,
};

const HELPER_EXECUTABLE: &str = "oxide-spice-helper";

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("oxideterm-spice-helper: {message}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), String> {
    let stdin = io::stdin();
    let mut reader = BufReader::new(stdin.lock());
    let first = read_request_line(&mut reader)
        .map_err(|error| format!("failed to read the initial request: {error}"))?
        .ok_or_else(|| "the application closed the bridge before connecting".to_string())?;
    let target = ConnectTarget::from_request(&first)?;

    let helper_executable = resolve_helper_executable()?;
    let working_directory = helper_executable
        .parent()
        .and_then(Path::parent)
        .map(Path::to_path_buf)
        .unwrap_or_else(|| {
            helper_executable
                .parent()
                .unwrap_or(Path::new("."))
                .to_path_buf()
        });
    let connect = SpiceConnectOptions::plain_tcp(
        target.endpoint.host.clone(),
        target.endpoint.port,
        target
            .ticket
            .unwrap_or_else(|| SpiceSecret::new(String::new())),
    );

    let frame_slot = RemoteDesktopFrameDeliverySlot::new();
    let worker_frame_slot = frame_slot.clone();
    let (request_tx, request_rx) = crossbeam_channel::bounded(256);
    let (delivery_tx, delivery_rx) = mpsc::channel();
    let worker = thread::Builder::new()
        .name("oxideterm-spice-worker".to_string())
        .spawn(move || {
            oxideterm_spice::run_spice_worker(
                SpiceWorkerConfig {
                    worker_id: RemoteDesktopWorkerId::new(RemoteDesktopSessionId::new(), 0),
                    helper: SpiceHelperCommand {
                        executable: helper_executable,
                        working_directory,
                    },
                    connect,
                    frame_slot: worker_frame_slot,
                    audio_playback: target.audio_playback,
                    audio_capture: false,
                },
                request_rx,
                delivery_tx,
            );
        })
        .map_err(|error| format!("failed to start the SPICE worker: {error}"))?;

    let adapter = std::sync::Arc::new(std::sync::Mutex::new(SpiceRemoteDesktopAdapter::new(
        target.size,
        target.monitor_layout,
        target.read_only,
    )));
    let events_adapter = adapter.clone();
    let events_frame_slot = frame_slot;
    let request_writer = request_tx.clone();
    let writer_thread = thread::Builder::new()
        .name("oxideterm-spice-events".to_string())
        .spawn(move || {
            let mut writer = BufWriter::new(io::stdout());
            let result = write_deliveries(
                delivery_rx,
                &events_adapter,
                &events_frame_slot,
                &request_writer,
                &mut writer,
            );
            let _ = writer.flush();
            result
        })
        .map_err(|error| format!("failed to start the event bridge: {error}"))?;

    while let Ok(Some(request)) = read_request_line(&mut reader) {
        let close = matches!(request, RemoteDesktopHelperRequest::Close);
        let debug = std::env::var_os("OXIDETERM_SPICE_DEBUG").is_some();
        let label = format!("{request:?}");
        let translated = map_request(&adapter, request);
        if debug {
            let summary: Vec<String> = translated
                .iter()
                .map(|request| {
                    let debug = format!("{request:?}");
                    debug[..debug.len().min(48)].to_string()
                })
                .collect();
            eprintln!(
                "[spice-bridge] request {} -> [{}]",
                &label[..label.len().min(80)],
                summary.join(", ")
            );
        }
        for translated in translated {
            if request_tx.send(translated).is_err() {
                break;
            }
        }
        if close {
            break;
        }
    }
    drop(request_tx);
    let _ = worker.join();
    match writer_thread.join() {
        Ok(Ok(())) => Ok(()),
        Ok(Err(message)) => Err(message),
        Err(_) => Err("the event bridge panicked".to_string()),
    }
}

fn write_deliveries(
    delivery_rx: mpsc::Receiver<SpiceWorkerDelivery>,
    adapter: &std::sync::Arc<std::sync::Mutex<SpiceRemoteDesktopAdapter>>,
    frame_slot: &RemoteDesktopFrameDeliverySlot,
    request_writer: &crossbeam_channel::Sender<oxideterm_spice::SpiceWorkerRequest>,
    writer: &mut impl Write,
) -> Result<(), String> {
    while let Ok(delivery) = delivery_rx.recv() {
        match delivery {
            SpiceWorkerDelivery::FrameReady { .. } => drain_ready_frames(frame_slot, writer)?,
            SpiceWorkerDelivery::RemoteDesktopEvent { event, .. } => {
                write_event(writer, &event)?;
            }
            SpiceWorkerDelivery::Event { event, .. } => {
                let mut adapter = adapter
                    .lock()
                    .map_err(|_| "the SPICE adapter lock was poisoned".to_string())?;
                let actions = adapter.map_event(event);
                drop(adapter);
                if let Some(shared) = actions.shared_event {
                    write_event(writer, &shared)?;
                }
                if let Some(response) = actions.response
                    && request_writer.send(response).is_err()
                {
                    return Ok(());
                }
            }
            SpiceWorkerDelivery::TransportFailed { message, .. } => {
                write_event(
                    writer,
                    &RemoteDesktopHelperEvent::ConnectionFailure {
                        message,
                        category: None,
                    },
                )?;
            }
            SpiceWorkerDelivery::DisplayLayout { layout, .. } => {
                // Absolute pointer requests are mapped through the current
                // monitor layout, so the adapter must see every layout change
                // before the next position request arrives.
                adapter
                    .lock()
                    .map_err(|_| "the SPICE adapter lock was poisoned".to_string())?
                    .set_display_layout(layout);
            }
            SpiceWorkerDelivery::Terminated { .. }
            | SpiceWorkerDelivery::FrameRecoveryRequired { .. } => {}
        }
    }
    Ok(())
}
fn map_request(
    adapter: &std::sync::Arc<std::sync::Mutex<SpiceRemoteDesktopAdapter>>,
    request: RemoteDesktopHelperRequest,
) -> Vec<oxideterm_spice::SpiceWorkerRequest> {
    adapter
        .lock()
        .map(|mut adapter| adapter.map_request(request))
        .unwrap_or_default()
}

/// Writes every frame the slot holds. The ready notice is latched by the first
/// push, so frames queued after one drain must be flushed here instead of
/// waiting for an unrelated delivery to announce them.
fn drain_ready_frames(
    frame_slot: &RemoteDesktopFrameDeliverySlot,
    writer: &mut impl Write,
) -> Result<(), String> {
    loop {
        while let Some(frame_event) = frame_slot.take() {
            write_event(writer, &frame_event)?;
        }
        if !frame_slot.complete_delivery() {
            return Ok(());
        }
    }
}

fn write_event(writer: &mut impl Write, event: &RemoteDesktopHelperEvent) -> Result<(), String> {
    write_event_line(writer, event)
        .map_err(|error| format!("failed to write an event: {error}"))?;
    writer
        .flush()
        .map_err(|error| format!("failed to flush an event: {error}"))
}

struct ConnectTarget {
    endpoint: oxideterm_remote_desktop::RemoteDesktopEndpoint,
    size: RemoteDesktopSize,
    monitor_layout: RemoteDesktopMonitorLayout,
    read_only: bool,
    audio_playback: bool,
    ticket: Option<SpiceSecret>,
}

impl ConnectTarget {
    fn from_request(request: &RemoteDesktopHelperRequest) -> Result<Self, String> {
        let (protocol, endpoint, size, read_only, monitor_layout, audio_playback, password) =
            match request {
                RemoteDesktopHelperRequest::StartConnect {
                    protocol,
                    endpoint,
                    size,
                    read_only,
                    monitor_layout,
                    session_options,
                    password,
                    ..
                } => (
                    *protocol,
                    endpoint.clone(),
                    *size,
                    *read_only,
                    monitor_layout.clone(),
                    session_options.audio.playback,
                    password
                        .as_ref()
                        .map(|value| value.duplicate_for_reauthentication()),
                ),
                RemoteDesktopHelperRequest::Connect {
                    protocol,
                    endpoint,
                    size,
                    read_only,
                    password,
                    ..
                } => (
                    *protocol,
                    endpoint.clone(),
                    *size,
                    *read_only,
                    RemoteDesktopMonitorLayout::default(),
                    false,
                    password
                        .as_ref()
                        .map(|value| value.duplicate_for_reauthentication()),
                ),
                other => {
                    return Err(format!(
                        "expected a SPICE connect request, received {other:?}"
                    ));
                }
            };
        if protocol != RemoteDesktopProtocol::Spice {
            return Err(format!(
                "this bridge only serves SPICE, not {}",
                protocol.provider_id()
            ));
        }
        // SPICE tickets are optional: a server that requires one rejects the
        // connect and the failure surfaces through the worker.
        let ticket = password.map(|password| SpiceSecret::new(password.expose_secret()));
        Ok(Self {
            endpoint,
            size,
            monitor_layout,
            read_only,
            audio_playback,
            ticket,
        })
    }
}

fn resolve_helper_executable() -> Result<PathBuf, String> {
    if let Some(path) = std::env::var_os("OXIDETERM_SPICE_HELPER") {
        let path = PathBuf::from(path);
        if path.is_file() {
            return Ok(path);
        }
        return Err(format!(
            "OXIDETERM_SPICE_HELPER points at {}, which is not a file",
            path.display()
        ));
    }
    for candidate in staged_helper_candidates() {
        if candidate.is_file() {
            return Ok(candidate);
        }
    }
    Err(
        "the OxideSpice helper is not staged for this platform; run scripts/release/fetch_oxide_spice_helper.py or set OXIDETERM_SPICE_HELPER"
            .to_string(),
    )
}

fn staged_helper_candidates() -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    let Ok(executable) = std::env::current_exe() else {
        return candidates;
    };
    let Some(directory) = executable.parent() else {
        return candidates;
    };
    for root in [
        directory.join("helpers"),
        directory.join("../resources/helpers"),
    ] {
        candidates.extend(helper_candidates_under(&root));
    }
    candidates
}

// A staged helper may be flattened beside its target directory or kept inside
// the release package layout, which nests the executable under its own `bin`
// directory, so both depths are probed.
fn helper_candidates_under(root: &Path) -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    let Ok(entries) = std::fs::read_dir(root) else {
        return candidates;
    };
    let name = platform_helper_name();
    for entry in entries.flatten() {
        let path = entry.path();
        candidates.push(path.join(&name));
        let Ok(children) = std::fs::read_dir(&path) else {
            continue;
        };
        for child in children.flatten() {
            let child_path = child.path();
            candidates.push(child_path.join(&name));
            candidates.push(child_path.join("bin").join(&name));
        }
    }
    candidates
}

fn platform_helper_name() -> String {
    if cfg!(windows) {
        format!("{HELPER_EXECUTABLE}.exe")
    } else {
        HELPER_EXECUTABLE.to_string()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use oxideterm_remote_desktop::{RemoteDesktopFrame, RemoteDesktopFrameFormat};

    fn frame(value: u8) -> RemoteDesktopHelperEvent {
        RemoteDesktopHelperEvent::Frame {
            frame: RemoteDesktopFrame::new(
                RemoteDesktopSize {
                    width: 2,
                    height: 1,
                },
                RemoteDesktopFrameFormat::Rgba8,
                vec![value; 8],
            ),
        }
    }

    #[test]
    fn draining_re_arms_the_ready_notice() {
        let slot = RemoteDesktopFrameDeliverySlot::new();
        assert!(slot.push(frame(1)).frame_ready);

        let mut out = Vec::new();
        drain_ready_frames(&slot, &mut out).expect("drain");
        assert!(!out.is_empty());

        // Without clearing the latched notice the next frame stays invisible to
        // the delivery loop that only wakes up on `frame_ready`.
        assert!(slot.push(frame(2)).frame_ready);
        let mut out = Vec::new();
        drain_ready_frames(&slot, &mut out).expect("drain");
        assert!(!out.is_empty());
    }

    #[test]
    fn draining_flushes_frames_queued_while_the_notice_was_latched() {
        let slot = RemoteDesktopFrameDeliverySlot::new();
        assert!(slot.push(frame(1)).frame_ready);
        assert!(!slot.push(frame(2)).frame_ready);

        let mut out = Vec::new();
        drain_ready_frames(&slot, &mut out).expect("drain");
        assert!(slot.take().is_none());
        assert!(!out.is_empty());
    }

    #[test]
    fn staged_helper_candidates_cover_release_package_layout() {
        let root = tempfile::tempdir().expect("temp dir");
        let target_dir = root.path().join("x86_64-pc-windows-msvc");
        let packaged = target_dir.join("oxide-spice-helper").join("bin");
        std::fs::create_dir_all(&packaged).expect("package dir");
        let name = platform_helper_name();
        let packaged_helper = packaged.join(&name);
        std::fs::write(&packaged_helper, b"helper").expect("write packaged helper");
        let flattened_helper = target_dir.join(&name);
        std::fs::write(&flattened_helper, b"helper").expect("write flattened helper");

        let candidates = helper_candidates_under(root.path());
        assert!(candidates.contains(&packaged_helper));
        assert!(candidates.contains(&flattened_helper));
    }
}
