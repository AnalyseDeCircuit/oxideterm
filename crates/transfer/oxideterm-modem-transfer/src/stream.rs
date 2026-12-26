// Copyright (C) 2026 OxideTerm contributors.
// SPDX-License-Identifier: GPL-3.0-only

use std::collections::VecDeque;
use std::fmt;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use crate::error::ModemTransferError;
use crate::io::{MemoryModemIo, ModemIo};

/// ZMODEM completion may inspect bytes owned by the next terminal reader.
pub trait ModemReceiveIo: ModemIo {
    fn unread_bytes(&mut self, bytes: &[u8]);

    /// A transport with a persistent parser can release the file worker immediately.
    fn defer_final_ack(&mut self, _frame: &[u8], _ack: &[u8], _lifetime: Duration) -> bool {
        false
    }
}

impl ModemReceiveIo for MemoryModemIo {
    fn unread_bytes(&mut self, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        // The in-memory FIFO exposes append only. Preserve queued writes while
        // moving the unread suffix behind the speculative bytes.
        let mut input = bytes.to_vec();
        while let Ok(byte) = self.read_byte(Duration::ZERO) {
            input.push(byte);
        }
        self.push_input(&input);
    }
}

pub type ModemWakeCallback = Arc<dyn Fn() + Send + Sync + 'static>;

// Keep protocol buffering bounded while allowing several full ZMODEM frames
// to bridge the worker and the terminal transport without blocking the UI.
const MODEM_REMOTE_OUTPUT_BUFFER_BYTES: usize = 4 * 1024 * 1024;
const MODEM_SERVER_WRITE_BUFFER_BYTES: usize = 1024 * 1024;

#[derive(Clone)]
pub struct ModemTransfer {
    inner: Arc<ModemTransferInner>,
}

struct ModemTransferInner {
    state: Mutex<ModemTransferState>,
    available: Condvar,
    wake_host: Option<ModemWakeCallback>,
    drained: std::sync::OnceLock<ModemWakeCallback>,
}

#[derive(Debug, Default)]
struct ModemTransferState {
    final_ack: Option<Box<FinalAck>>,
    remote_output: VecDeque<u8>,
    server_writes: VecDeque<Vec<u8>>,
    server_write_bytes: usize,
    server_write_in_flight_bytes: usize,
    cancellation_bytes: Vec<u8>,
    input_overflow: bool,
    stopped: bool,
}

#[derive(Debug)]
pub(crate) struct FinalAck {
    pub frame: Vec<u8>,
    pub ack: Vec<u8>,
    pub matched: usize,
    pub expires: Instant,
    pub terminator: bool,
}

impl ModemTransferState {
    // Before the consumer detaches, a slow UI or filesystem can leave the
    // transfer queue owning the wire through the peer's first retry.
    fn replay_break(&mut self) -> bool {
        let Some(mut end) = self.final_ack.take() else {
            return false;
        };
        let mut sent = false;
        while !self.remote_output.is_empty() && Instant::now() < end.expires {
            if std::mem::take(&mut end.terminator)
                && self.remote_output.front() == Some(&crate::kermit::CR)
            {
                self.remote_output.pop_front();
                continue;
            }
            if !self
                .remote_output
                .iter()
                .zip(&end.frame)
                .all(|(a, b)| a == b)
            {
                return sent;
            }
            if self.remote_output.len() < end.frame.len() {
                break;
            }
            if self.server_write_bytes + end.ack.len() > MODEM_SERVER_WRITE_BUFFER_BYTES {
                return sent;
            }
            self.remote_output.drain(..end.frame.len());
            self.server_write_bytes += end.ack.len();
            self.server_writes.push_back(end.ack.clone());
            end.terminator = true;
            sent = true;
        }
        self.final_ack = Some(end);
        sent
    }
}

impl ModemTransfer {
    pub(crate) fn take_final_ack(&self) -> Option<Box<FinalAck>> {
        self.inner
            .state
            .lock()
            .expect("modem transfer state")
            .final_ack
            .take()
    }

    pub fn new(initial_remote_output: &[u8]) -> Self {
        Self::new_with_wake_and_cancel(initial_remote_output, None, &[])
    }

    pub fn new_with_wake(
        initial_remote_output: &[u8],
        wake_host: Option<ModemWakeCallback>,
    ) -> Self {
        Self::new_with_wake_and_cancel(initial_remote_output, wake_host, &[])
    }

    pub fn new_with_wake_and_cancel(
        initial_remote_output: &[u8],
        wake_host: Option<ModemWakeCallback>,
        cancellation_bytes: &[u8],
    ) -> Self {
        let mut state = ModemTransferState::default();
        state.remote_output.extend(initial_remote_output);
        state
            .cancellation_bytes
            .extend_from_slice(cancellation_bytes);
        Self {
            inner: Arc::new(ModemTransferInner {
                state: Mutex::new(state),
                available: Condvar::new(),
                wake_host,
                drained: Default::default(),
            }),
        }
    }

    pub fn push_remote_output(&self, bytes: &[u8]) {
        self.queue_remote_output(bytes, false);
    }

    fn queue_remote_output(&self, bytes: &[u8], prepend: bool) {
        if bytes.is_empty() {
            return;
        }
        let mut state = self.inner.state.lock().expect("modem transfer state");
        if state.stopped {
            return;
        }
        if state.remote_output.len().saturating_add(bytes.len()) > MODEM_REMOTE_OUTPUT_BUFFER_BYTES
        {
            state.remote_output.clear();
            state.input_overflow = true;
            Self::cancel_locked(&mut state);
            self.inner.available.notify_all();
            drop(state);
            self.wake_host();
            return;
        }
        if prepend {
            for &byte in bytes.iter().rev() {
                state.remote_output.push_front(byte);
            }
        } else {
            state.remote_output.extend(bytes);
        }
        let replayed = state.replay_break();
        self.inner.available.notify_all();
        drop(state);
        if replayed {
            self.wake_host();
        }
    }

    pub fn take_server_write(&self) -> Option<Vec<u8>> {
        let mut state = self.inner.state.lock().expect("modem transfer state");
        let bytes = state.server_writes.pop_front()?;
        state.server_write_in_flight_bytes = state
            .server_write_in_flight_bytes
            .saturating_add(bytes.len());
        Some(bytes)
    }

    pub fn complete_server_write(&self, byte_len: usize) {
        let mut state = self.inner.state.lock().expect("modem transfer state");
        state.server_write_in_flight_bytes =
            state.server_write_in_flight_bytes.saturating_sub(byte_len);
        state.server_write_bytes = state.server_write_bytes.saturating_sub(byte_len);
        self.inner.available.notify_all();
        let empty = state.server_write_bytes == 0 && state.server_write_in_flight_bytes == 0;
        drop(state);
        if empty && let Some(wake) = self.inner.drained.get() {
            wake();
        }
    }

    pub fn restore_server_write(&self, bytes: Vec<u8>) {
        let mut state = self.inner.state.lock().expect("modem transfer state");
        state.server_write_in_flight_bytes = state
            .server_write_in_flight_bytes
            .saturating_sub(bytes.len());
        // The transport retries one write at a time. A stop between dequeue
        // and retry supersedes that payload, but the abort itself is retryable.
        if state.stopped && (!state.server_writes.is_empty() || bytes != state.cancellation_bytes) {
            state.server_write_bytes = state.server_write_bytes.saturating_sub(bytes.len());
        } else {
            state.server_writes.push_front(bytes);
        }
        self.inner.available.notify_all();
    }

    /// The owning pane subscribes once, then checks the current state to avoid lost wakes.
    pub fn observe_drain(&self, wake: ModemWakeCallback) {
        let _ = self.inner.drained.set(wake);
    }

    pub fn server_writes_drained(&self) -> bool {
        let state = self.inner.state.lock().expect("modem transfer state");
        state.server_write_bytes == 0 && state.server_write_in_flight_bytes == 0
    }

    pub fn drain_remote_output(&self) -> Vec<u8> {
        let mut state = self.inner.state.lock().expect("modem transfer state");
        state.remote_output.drain(..).collect()
    }

    pub fn is_stopped(&self) -> bool {
        self.inner
            .state
            .lock()
            .expect("modem transfer state")
            .stopped
    }

    pub fn stop(&self) {
        let mut state = self.inner.state.lock().expect("modem transfer state");
        Self::cancel_locked(&mut state);
        self.inner.available.notify_all();
        drop(state);
        self.wake_host();
    }

    fn wake_host(&self) {
        if let Some(wake_host) = &self.inner.wake_host {
            wake_host();
        }
    }

    fn cancel_locked(state: &mut ModemTransferState) {
        state.final_ack = None;
        if state.stopped {
            return;
        }
        state.stopped = true;
        state.remote_output.clear();

        // Unsent data is no longer useful after cancellation. Replace it with
        // the protocol abort sequence so the peer exits instead of retrying.
        let queued_bytes = state.server_writes.iter().map(Vec::len).sum::<usize>();
        state.server_writes.clear();
        state.server_write_bytes = state.server_write_bytes.saturating_sub(queued_bytes);
        if !state.cancellation_bytes.is_empty() {
            let cancellation = state.cancellation_bytes.clone();
            state.server_write_bytes = state.server_write_bytes.saturating_add(cancellation.len());
            state.server_writes.push_back(cancellation);
        }
    }
}

impl fmt::Debug for ModemTransfer {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ModemTransfer")
            .finish_non_exhaustive()
    }
}

impl ModemReceiveIo for ModemTransfer {
    fn defer_final_ack(&mut self, frame: &[u8], ack: &[u8], lifetime: Duration) -> bool {
        let mut state = self.inner.state.lock().expect("modem transfer state");
        state.final_ack = Some(Box::new(FinalAck {
            frame: frame.to_vec(),
            ack: ack.to_vec(),
            matched: 0,
            expires: Instant::now() + lifetime,
            terminator: true,
        }));
        let replayed = state.replay_break();
        drop(state);
        if replayed {
            self.wake_host();
        }
        true
    }

    fn unread_bytes(&mut self, bytes: &[u8]) {
        self.queue_remote_output(bytes, true);
    }
}

impl ModemIo for ModemTransfer {
    fn peer_packet_waiting(&self) -> bool {
        self.inner
            .state
            .lock()
            .expect("modem transfer state")
            .remote_output
            .contains(&crate::kermit::SOH)
    }

    fn read_byte(&mut self, timeout: Duration) -> Result<u8, ModemTransferError> {
        let deadline = Instant::now() + timeout;
        let mut state = self.inner.state.lock().expect("modem transfer state");
        loop {
            if state.input_overflow {
                return Err(ModemTransferError::InputBufferOverflow(
                    MODEM_REMOTE_OUTPUT_BUFFER_BYTES,
                ));
            }
            if state.stopped {
                return Err(ModemTransferError::Cancelled);
            }
            if let Some(byte) = state.remote_output.pop_front() {
                return Ok(byte);
            }
            let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
                return Err(ModemTransferError::Timeout);
            };
            let (new_state, timeout) = self
                .inner
                .available
                .wait_timeout(state, remaining)
                .expect("modem transfer state");
            state = new_state;
            if let Some(byte) = state.remote_output.pop_front() {
                return Ok(byte);
            }
            if timeout.timed_out() {
                return Err(ModemTransferError::Timeout);
            }
        }
    }

    fn read_buffered(&mut self, out: &mut Vec<u8>, limit: usize, stop: impl Fn(u8) -> bool) {
        let mut state = self.inner.state.lock().expect("modem transfer state");
        let queue = &mut state.remote_output;
        let mut remaining = limit.min(queue.len());
        while remaining > 0 {
            let front = queue.as_slices().0;
            let part = &front[..remaining.min(front.len())];
            let count = part
                .iter()
                .position(|&byte| stop(byte))
                .unwrap_or(part.len());
            let stopped = count < part.len();
            out.extend_from_slice(&part[..count]);
            queue.drain(..count);
            if stopped {
                break;
            }
            remaining -= count;
        }
    }

    fn write_all(&mut self, bytes: &[u8]) -> Result<(), ModemTransferError> {
        if bytes.is_empty() {
            return Ok(());
        }
        let mut state = self.inner.state.lock().expect("modem transfer state");
        loop {
            if state.stopped {
                return Err(ModemTransferError::Cancelled);
            }
            let buffered_after_write = state.server_write_bytes.saturating_add(bytes.len());
            let oversized_first_write =
                state.server_write_bytes == 0 && state.server_write_in_flight_bytes == 0;
            if buffered_after_write <= MODEM_SERVER_WRITE_BUFFER_BYTES || oversized_first_write {
                break;
            }
            state = self
                .inner
                .available
                .wait(state)
                .expect("modem transfer state");
        }
        state.server_write_bytes = state.server_write_bytes.saturating_add(bytes.len());
        state.server_writes.push_back(bytes.to_vec());
        drop(state);
        self.wake_host();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn transfer_reads_initial_bytes_and_records_writes() {
        let mut transfer = ModemTransfer::new(b"abc");
        assert_eq!(transfer.read_byte(Duration::from_millis(1)).unwrap(), b'a');
        transfer.write_all(b"reply").unwrap();
        let reply = transfer.take_server_write().expect("queued reply");
        assert_eq!(reply, b"reply");
        let (tx, rx) = mpsc::channel();
        transfer.observe_drain(Arc::new(move || tx.send(()).unwrap()));
        assert!(!transfer.server_writes_drained());
        assert!(matches!(rx.try_recv(), Err(mpsc::TryRecvError::Empty)));
        transfer.complete_server_write(reply.len());
        rx.try_recv()
            .expect("the final write wakes the drain waiter");
        assert!(transfer.server_writes_drained());
    }

    #[test]
    fn stop_replaces_unsent_payload_with_protocol_cancellation() {
        let mut transfer = ModemTransfer::new_with_wake_and_cancel(b"", None, b"cancel");
        transfer.write_all(b"payload").unwrap();
        let in_flight = transfer.take_server_write().unwrap();
        transfer.write_all(b"queued").unwrap();

        transfer.stop();
        transfer.restore_server_write(in_flight);
        let retry = transfer.take_server_write().unwrap();
        assert_eq!(retry, b"cancel");
        transfer.restore_server_write(retry);
        let cancellation = transfer.take_server_write().expect("cancellation bytes");
        assert_eq!(cancellation, b"cancel");
        transfer.complete_server_write(cancellation.len());
        assert!(transfer.server_writes_drained());
        assert!(matches!(
            transfer.read_byte(Duration::from_millis(1)),
            Err(ModemTransferError::Cancelled)
        ));
    }

    #[test]
    fn restored_server_writes_keep_fifo_order() {
        let mut transfer = ModemTransfer::new(b"");
        transfer.write_all(b"first").unwrap();
        transfer.write_all(b"second").unwrap();

        let first = transfer.take_server_write().expect("first write");
        transfer.restore_server_write(first);

        let first = transfer.take_server_write().expect("restored write");
        assert_eq!(first, b"first");
        transfer.complete_server_write(first.len());
        let second = transfer.take_server_write().expect("second write");
        assert_eq!(second, b"second");
        transfer.complete_server_write(second.len());
        assert!(transfer.server_writes_drained());
    }

    #[test]
    fn outbound_queue_backpressures_until_transport_completes_a_write() {
        let mut transfer = ModemTransfer::new(b"");
        transfer
            .write_all(&vec![0; MODEM_SERVER_WRITE_BUFFER_BYTES])
            .unwrap();
        let (started_tx, started_rx) = mpsc::channel();
        let (completed_tx, completed_rx) = mpsc::channel();
        let mut blocked_transfer = transfer.clone();
        let worker = std::thread::spawn(move || {
            started_tx.send(()).unwrap();
            blocked_transfer.write_all(b"next").unwrap();
            completed_tx.send(()).unwrap();
        });
        started_rx.recv().unwrap();
        assert!(
            completed_rx
                .recv_timeout(Duration::from_millis(20))
                .is_err()
        );

        let first = transfer.take_server_write().expect("buffer-sized write");
        transfer.complete_server_write(first.len());

        completed_rx
            .recv_timeout(Duration::from_secs(1))
            .expect("producer unblocked");
        worker.join().unwrap();
    }

    #[test]
    fn remote_input_overflow_cancels_with_a_specific_error() {
        let mut transfer = ModemTransfer::new_with_wake_and_cancel(b"", None, b"protocol-cancel");
        transfer.push_remote_output(&vec![0; MODEM_REMOTE_OUTPUT_BUFFER_BYTES + 1]);

        assert!(matches!(
            transfer.read_byte(Duration::from_millis(1)),
            Err(ModemTransferError::InputBufferOverflow(
                MODEM_REMOTE_OUTPUT_BUFFER_BYTES
            ))
        ));
        assert_eq!(
            transfer.take_server_write().as_deref(),
            Some(b"protocol-cancel".as_slice())
        );
    }
}
