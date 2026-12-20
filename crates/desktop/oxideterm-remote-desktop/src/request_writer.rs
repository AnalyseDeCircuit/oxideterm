// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::{
    io::Write,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use crate::{RemoteDesktopHelperRequest, RemoteDesktopJsonLineError, write_request_line};

const REQUEST_DRAIN_LIMIT: usize = 128;

/// A locked pointer reports motion as deltas, and raw input devices can deliver
/// them at several thousand hertz. Summing them per batch is lossless for the
/// server, but writing every batch immediately still floods the helper (and the
/// server's input queue) with edges it cannot apply at that rate, which shows up
/// as stuttering pointer motion. Relative motion is therefore paced to at most
/// one write per interval; the deltas that arrive meanwhile are summed into the
/// next batch, so no movement is lost.
const RELATIVE_MOTION_MIN_INTERVAL: Duration = Duration::from_millis(8);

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
                // Mouse movement is lossy state, while key and button edges are ordered.
                self.pending_mouse_move = Some(request);
            }
            RemoteDesktopHelperRequest::RelativeMouseMove { dx, dy } => {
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

/// Enforces [`RELATIVE_MOTION_MIN_INTERVAL`] between writes that carry relative
/// pointer motion. Keyboard and button requests still write immediately.
#[derive(Default)]
pub(crate) struct RemoteDesktopRequestPacing {
    last_relative_write: Option<Instant>,
}

impl RemoteDesktopRequestPacing {
    /// Sleeps until the next relative-motion slot is free. Called before the
    /// batch is written so the reports arriving during the pause are summed by
    /// the following batch instead of becoming separate server edges.
    fn wait_for_relative_slot(&self, carries_relative_motion: bool) {
        if !carries_relative_motion {
            return;
        }
        let Some(last_write) = self.last_relative_write else {
            return;
        };
        let elapsed = last_write.elapsed();
        if let Some(remaining) = RELATIVE_MOTION_MIN_INTERVAL.checked_sub(elapsed) {
            thread::sleep(remaining);
        }
    }

    fn observe(&mut self, wrote_relative_motion: bool) {
        if wrote_relative_motion {
            self.last_relative_write = Some(Instant::now());
        }
    }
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

fn write_remote_desktop_request_batch_from_first(
    writer: &mut impl Write,
    request_rx: &mpsc::Receiver<RemoteDesktopHelperRequest>,
    first_request: RemoteDesktopHelperRequest,
    pacing: &mut RemoteDesktopRequestPacing,
) -> Result<RemoteDesktopRequestBatchOutcome, RemoteDesktopJsonLineError> {
    let mut disconnected = false;
    let mut coalescer = RemoteDesktopRequestWriteCoalescer::default();
    let mut requests = Vec::new();
    coalescer.push(first_request, &mut requests);

    for _ in 0..REQUEST_DRAIN_LIMIT {
        match request_rx.try_recv() {
            Ok(request) => coalescer.push(request, &mut requests),
            Err(mpsc::TryRecvError::Empty) => break,
            Err(mpsc::TryRecvError::Disconnected) => {
                disconnected = true;
                break;
            }
        }
    }
    coalescer.flush(&mut requests);

    let carries_relative_motion = requests.iter().any(|request| {
        matches!(
            request,
            RemoteDesktopHelperRequest::RelativeMouseMove { .. }
        )
    });
    pacing.wait_for_relative_slot(carries_relative_motion);
    // Sleep first so deltas queued while waiting fold into this same batch.
    if carries_relative_motion {
        loop {
            match request_rx.try_recv() {
                Ok(request) => coalescer.push(request, &mut requests),
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    disconnected = true;
                    break;
                }
            }
        }
        coalescer.flush(&mut requests);
    }

    for request in &requests {
        let should_close = matches!(request, RemoteDesktopHelperRequest::Close);
        write_request_line(writer, request)?;
        if should_close {
            pacing.observe(carries_relative_motion);
            return Ok(RemoteDesktopRequestBatchOutcome::ShutdownRequested);
        }
    }
    pacing.observe(carries_relative_motion);

    if disconnected {
        Ok(RemoteDesktopRequestBatchOutcome::ShutdownRequested)
    } else {
        Ok(RemoteDesktopRequestBatchOutcome::Continue)
    }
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
        assert!(pacing.last_relative_write.is_none());
    }
}
