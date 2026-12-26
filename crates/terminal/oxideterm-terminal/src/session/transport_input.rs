use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use zeroize::Zeroizing;

use crate::activity::TerminalActivitySender;

// Count the in-flight payload as well as queued commands. Control commands
// carry no data and shutdown never depends on these permits.
pub(super) const WRITE_SLICE: usize = 16 * 1024;
const LIMIT: usize = crate::backpressure::TRANSPORT_OUTPUT_BACKLOG_BYTES;

pub(super) struct InputBudget {
    bytes: Arc<Semaphore>,
    blocked: AtomicBool,
    activity: TerminalActivitySender,
}

impl InputBudget {
    pub(super) fn new(activity: TerminalActivitySender) -> Arc<Self> {
        Arc::new(Self {
            bytes: Arc::new(Semaphore::new(LIMIT)),
            blocked: AtomicBool::new(false),
            activity,
        })
    }

    pub(super) fn copy(self: &Arc<Self>, bytes: &[u8]) -> anyhow::Result<TransportInput> {
        let permit = self.reserve(bytes.len())?;
        Ok(TransportInput {
            bytes: Zeroizing::new(bytes.to_vec()),
            permit: Some(permit),
            budget: self.clone(),
            modem: None,
        })
    }

    pub(super) fn take(
        self: &Arc<Self>,
        bytes: Zeroizing<Vec<u8>>,
    ) -> anyhow::Result<TransportInput> {
        let permit = self.reserve(bytes.len())?;
        Ok(TransportInput {
            bytes,
            permit: Some(permit),
            budget: self.clone(),
            modem: None,
        })
    }

    fn reserve(&self, count: usize) -> anyhow::Result<OwnedSemaphorePermit> {
        anyhow::ensure!(
            count <= LIMIT,
            std::io::Error::from(std::io::ErrorKind::InvalidInput)
        );
        // Arm before checking capacity so a racing completion cannot be missed.
        if let Ok(p) = self.bytes.clone().try_acquire_many_owned(count as u32) {
            return Ok(p);
        }
        self.blocked.store(true, Ordering::Release);
        self.bytes
            .clone()
            .try_acquire_many_owned(count as u32)
            .map_err(|_| std::io::Error::from(std::io::ErrorKind::WouldBlock).into())
    }

    pub(super) fn wait_for_slot(&self) {
        self.blocked.store(true, Ordering::Release);
    }

    pub(super) fn resume(&self) {
        if self.blocked.swap(false, Ordering::AcqRel) {
            self.activity.notify();
        }
    }
}

pub(super) struct TransportInput {
    pub(super) bytes: Zeroizing<Vec<u8>>,
    permit: Option<OwnedSemaphorePermit>,
    budget: Arc<InputBudget>,
    modem: Option<(oxideterm_modem_transfer::ModemTransfer, usize)>,
}

impl TransportInput {
    pub(super) fn append(&mut self, mut next: Self) {
        // Only consecutive ordinary writes from this one session may be merged.
        self.bytes.extend_from_slice(&next.bytes);
        if let (Some(current), Some(other)) = (&mut self.permit, next.permit.take()) {
            current.merge(other);
        }
    }
    pub(super) fn track(&mut self, transfer: &oxideterm_modem_transfer::ModemTransfer) {
        self.modem = Some((transfer.clone(), self.bytes.len()));
    }
    pub(super) fn delivered(&mut self) {
        if let Some((transfer, count)) = self.modem.take() {
            transfer.complete_server_write(count);
        }
    }
}

impl Drop for TransportInput {
    fn drop(&mut self) {
        if let Some((transfer, count)) = self.modem.take() {
            transfer.stop();
            transfer.complete_server_write(count);
        }
        if let Some(permit) = self.permit.take() {
            drop(permit);
            self.budget.resume();
        }
    }
}
