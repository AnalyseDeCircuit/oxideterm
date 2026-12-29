// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::{
    io::Write,
    sync::mpsc,
    time::{Duration, Instant},
};

use crate::{RemoteDesktopHelperRequest, RemoteDesktopJsonLineError, write_request_line};

const REQUEST_DRAIN_LIMIT: usize = 128;

// Only uninterrupted motion is paced. A button, key, or mode change
// immediately commits the preceding position before the ordered edge.
const MOTION_MIN_INTERVAL: Duration = Duration::from_millis(8);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum RemoteDesktopRequestBatchOutcome {
    Continue,
    ShutdownRequested,
}

#[derive(Default)]
pub struct RemoteDesktopRequestWriteCoalescer {
    pending_mouse_move: Option<RemoteDesktopHelperRequest>,
    pending_relative_move: Option<(f32, f32)>,
}

impl RemoteDesktopRequestWriteCoalescer {
    pub fn push(
        &mut self,
        request: RemoteDesktopHelperRequest,
        output: &mut Vec<RemoteDesktopHelperRequest>,
    ) {
        match request {
            RemoteDesktopHelperRequest::MouseMove { .. } => {
                if self.pending_relative_move.is_some() {
                    self.flush(output);
                }
                // Mouse movement is lossy state, while key and button edges are ordered.
                self.pending_mouse_move = Some(request);
            }
            RemoteDesktopHelperRequest::RelativeMouseMove { dx, dy } => {
                if self.pending_mouse_move.is_some() {
                    self.flush(output);
                }
                // Deltas are additive, so a batch can carry their sum instead of
                // replaying every device report to the server.
                let (pending_dx, pending_dy) = self.pending_relative_move.unwrap_or((0.0, 0.0));
                self.pending_relative_move = Some((pending_dx + dx, pending_dy + dy));
            }
            request => {
                self.flush(output);
                output.push(request);
            }
        }
    }

    pub fn flush(&mut self, output: &mut Vec<RemoteDesktopHelperRequest>) {
        if let Some(request) = self.pending_mouse_move.take() {
            output.push(request);
        }
        if let Some((dx, dy)) = self.pending_relative_move.take()
            && (dx != 0.0 || dy != 0.0)
        {
            output.push(RemoteDesktopHelperRequest::RelativeMouseMove { dx, dy });
        }
    }
}

/// Scratch storage belongs to one helper and never holds encoded secrets.
#[derive(Default)]
pub(crate) struct RemoteDesktopRequestPacing {
    last_motion_write: Option<Instant>,
    requests: Vec<RemoteDesktopHelperRequest>,
    encoded: Vec<u8>,
}

fn flush_encoded(
    writer: &mut impl Write,
    encoded: &mut Vec<u8>,
) -> Result<(), RemoteDesktopJsonLineError> {
    if !encoded.is_empty() {
        writer.write_all(encoded)?;
        encoded.clear();
        writer.flush()?;
    }
    Ok(())
}

#[cfg(test)]
pub fn write_remote_desktop_requests(
    writer: &mut impl Write,
    request_rx: mpsc::Receiver<RemoteDesktopHelperRequest>,
) -> Result<(), RemoteDesktopJsonLineError> {
    let mut pacing = RemoteDesktopRequestPacing::default();
    loop {
        let Ok(first_request) = request_rx.recv() else {
            return Ok(());
        };
        if write_remote_desktop_request_batch_from_first(
            writer,
            &request_rx,
            first_request,
            &mut pacing,
        )? == RemoteDesktopRequestBatchOutcome::ShutdownRequested
        {
            return Ok(());
        }
    }
}

pub(crate) fn write_remote_desktop_request_batch(
    writer: &mut impl Write,
    request_rx: &mpsc::Receiver<RemoteDesktopHelperRequest>,
    wait_timeout: Duration,
    pacing: &mut RemoteDesktopRequestPacing,
) -> Result<RemoteDesktopRequestBatchOutcome, RemoteDesktopJsonLineError> {
    let first_request = match request_rx.recv_timeout(wait_timeout) {
        Ok(request) => request,
        Err(mpsc::RecvTimeoutError::Timeout) => {
            return Ok(RemoteDesktopRequestBatchOutcome::Continue);
        }
        Err(mpsc::RecvTimeoutError::Disconnected) => {
            return Ok(RemoteDesktopRequestBatchOutcome::ShutdownRequested);
        }
    };
    write_remote_desktop_request_batch_from_first(writer, request_rx, first_request, pacing)
}

pub(crate) fn write_remote_desktop_request_batch_from_first(
    writer: &mut impl Write,
    request_rx: &mpsc::Receiver<RemoteDesktopHelperRequest>,
    first_request: RemoteDesktopHelperRequest,
    pacing: &mut RemoteDesktopRequestPacing,
) -> Result<RemoteDesktopRequestBatchOutcome, RemoteDesktopJsonLineError> {
    let mut disconnected = false;
    let mut coalescer = RemoteDesktopRequestWriteCoalescer::default();
    let requests = &mut pacing.requests;
    coalescer.push(first_request, requests);
    for _ in 0..REQUEST_DRAIN_LIMIT {
        let wait = pacing
            .last_motion_write
            .filter(|_| requests.is_empty())
            .map(|last| MOTION_MIN_INTERVAL.saturating_sub(last.elapsed()))
            .unwrap_or_default();
        match request_rx.recv_timeout(wait) {
            Ok(request) => coalescer.push(request, requests),
            Err(mpsc::RecvTimeoutError::Timeout) => break,
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                disconnected = true;
                break;
            }
        }
    }
    // A saturated device can fill the bounded drain before the slot opens.
    if requests.is_empty()
        && let Some(last) = pacing.last_motion_write
    {
        let remaining = MOTION_MIN_INTERVAL.saturating_sub(last.elapsed());
        if !remaining.is_zero() && !disconnected {
            std::thread::sleep(remaining);
        }
    }
    coalescer.flush(requests);
    let mut motion = false;
    for request in requests.drain(..) {
        if matches!(
            request,
            RemoteDesktopHelperRequest::MouseMove { .. }
                | RemoteDesktopHelperRequest::RelativeMouseMove { .. }
                | RemoteDesktopHelperRequest::MouseButton { .. }
        ) {
            motion |= !matches!(request, RemoteDesktopHelperRequest::MouseButton { .. });
            serde_json::to_writer(&mut pacing.encoded, &request)?;
            pacing.encoded.push(b'\n');
        } else {
            // Keep clipboard payloads and sensitive input on the codec's
            // dedicated binary and zeroizing paths.
            flush_encoded(writer, &mut pacing.encoded)?;
            write_request_line(writer, &request)?;
            if matches!(request, RemoteDesktopHelperRequest::Close) {
                return Ok(RemoteDesktopRequestBatchOutcome::ShutdownRequested);
            }
        }
    }
    flush_encoded(writer, &mut pacing.encoded)?;
    if motion {
        pacing.last_motion_write = Some(Instant::now());
    }
    Ok(if disconnected {
        RemoteDesktopRequestBatchOutcome::ShutdownRequested
    } else {
        RemoteDesktopRequestBatchOutcome::Continue
    })
}

#[cfg(test)]
mod tests {
    use std::{io::Cursor, time::Instant};

    use super::*;
    use crate::{RemoteDesktopMouseButton, RemoteDesktopMouseButtonState, read_request_line};

    #[test]
    fn writer_coalesces_mouse_moves_without_reordering_button_edges() {
        let (request_tx, request_rx) = mpsc::channel();
        request_tx
            .send(RemoteDesktopHelperRequest::MouseMove { x: 10, y: 20 })
            .unwrap();
        request_tx
            .send(RemoteDesktopHelperRequest::MouseMove { x: 30, y: 40 })
            .unwrap();
        request_tx
            .send(RemoteDesktopHelperRequest::MouseButton {
                button: RemoteDesktopMouseButton::Left,
                state: RemoteDesktopMouseButtonState::Pressed,
            })
            .unwrap();
        request_tx
            .send(RemoteDesktopHelperRequest::MouseMove { x: 50, y: 60 })
            .unwrap();
        request_tx
            .send(RemoteDesktopHelperRequest::RelativeMouseMove { dx: 4.0, dy: 2.0 })
            .unwrap();
        request_tx
            .send(RemoteDesktopHelperRequest::MouseMove { x: 55, y: 66 })
            .unwrap();
        drop(request_tx);

        let mut output = Vec::new();
        write_remote_desktop_requests(&mut output, request_rx).unwrap();

        let mut reader = Cursor::new(output);
        let mut decoded = Vec::new();
        while let Some(request) = read_request_line(&mut reader).unwrap() {
            decoded.push(request);
        }
        assert_eq!(
            decoded,
            vec![
                RemoteDesktopHelperRequest::MouseMove { x: 30, y: 40 },
                RemoteDesktopHelperRequest::MouseButton {
                    button: RemoteDesktopMouseButton::Left,
                    state: RemoteDesktopMouseButtonState::Pressed,
                },
                RemoteDesktopHelperRequest::MouseMove { x: 50, y: 60 },
                RemoteDesktopHelperRequest::RelativeMouseMove { dx: 4.0, dy: 2.0 },
                RemoteDesktopHelperRequest::MouseMove { x: 55, y: 66 },
            ]
        );
    }

    #[test]
    fn writer_sums_relative_mouse_moves_split_by_ordered_edges() {
        let (request_tx, request_rx) = mpsc::channel();
        for (dx, dy) in [(1.0, 2.0), (3.0, -1.0)] {
            request_tx
                .send(RemoteDesktopHelperRequest::RelativeMouseMove { dx, dy })
                .unwrap();
        }
        request_tx
            .send(RemoteDesktopHelperRequest::MouseButton {
                button: RemoteDesktopMouseButton::Left,
                state: RemoteDesktopMouseButtonState::Released,
            })
            .unwrap();
        request_tx
            .send(RemoteDesktopHelperRequest::RelativeMouseMove { dx: -4.0, dy: 0.0 })
            .unwrap();
        drop(request_tx);

        let mut output = Vec::new();
        write_remote_desktop_requests(&mut output, request_rx).unwrap();

        let mut reader = Cursor::new(output);
        let mut decoded = Vec::new();
        while let Some(request) = read_request_line(&mut reader).unwrap() {
            decoded.push(request);
        }
        assert_eq!(
            decoded,
            vec![
                RemoteDesktopHelperRequest::RelativeMouseMove { dx: 4.0, dy: 1.0 },
                RemoteDesktopHelperRequest::MouseButton {
                    button: RemoteDesktopMouseButton::Left,
                    state: RemoteDesktopMouseButtonState::Released,
                },
                RemoteDesktopHelperRequest::RelativeMouseMove { dx: -4.0, dy: 0.0 },
            ]
        );
    }

    #[test]
    fn writer_drops_relative_motion_that_cancels_out() {
        let (request_tx, request_rx) = mpsc::channel();
        for (dx, dy) in [(2.0, 0.0), (-2.0, 0.0)] {
            request_tx
                .send(RemoteDesktopHelperRequest::RelativeMouseMove { dx, dy })
                .unwrap();
        }
        drop(request_tx);

        let mut output = Vec::new();
        write_remote_desktop_requests(&mut output, request_rx).unwrap();
        assert!(output.is_empty());
    }

    #[test]
    fn pacing_spaces_back_to_back_relative_motion_writes() {
        let mut pacing = RemoteDesktopRequestPacing::default();
        let (request_tx, request_rx) = mpsc::channel();
        let mut output = Vec::new();

        request_tx
            .send(RemoteDesktopHelperRequest::RelativeMouseMove { dx: 1.0, dy: 1.0 })
            .unwrap();
        let started = Instant::now();
        write_remote_desktop_request_batch(
            &mut output,
            &request_rx,
            Duration::from_millis(1),
            &mut pacing,
        )
        .unwrap();
        let first_write = started.elapsed();

        request_tx
            .send(RemoteDesktopHelperRequest::RelativeMouseMove { dx: 1.0, dy: 1.0 })
            .unwrap();
        write_remote_desktop_request_batch(
            &mut output,
            &request_rx,
            Duration::from_millis(1),
            &mut pacing,
        )
        .unwrap();
        let second_write = started.elapsed();

        assert!(second_write - first_write >= Duration::from_millis(6));
    }

    #[test]
    fn pacing_leaves_ordered_requests_immediate() {
        let mut pacing = RemoteDesktopRequestPacing::default();
        let (request_tx, request_rx) = mpsc::channel();
        let mut output = Vec::new();

        for _ in 0..2 {
            request_tx
                .send(RemoteDesktopHelperRequest::MouseButton {
                    button: RemoteDesktopMouseButton::Left,
                    state: RemoteDesktopMouseButtonState::Pressed,
                })
                .unwrap();
        }
        let started = Instant::now();
        for _ in 0..2 {
            write_remote_desktop_request_batch(
                &mut output,
                &request_rx,
                Duration::from_millis(1),
                &mut pacing,
            )
            .unwrap();
        }
        assert!(started.elapsed() < Duration::from_millis(100));
        // Ordered edges never open a relative-motion window, so a following
        // motion batch is not delayed on their account.
        assert!(pacing.last_motion_write.is_none());
    }
}
