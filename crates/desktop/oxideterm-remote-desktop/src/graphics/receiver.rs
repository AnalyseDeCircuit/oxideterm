// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::{num::NonZeroU64, ops::Range};

use super::{
    FrameReady, FrameTicket, GraphicsError, MAX_SLOTS, PoolAccepted, PoolLayout, RemoteDesktopRect,
};

#[derive(Debug)]
pub enum FrameDecision {
    /// A retired pool or duplicate notification must not release a live slot.
    Stale,
    /// No reads were submitted. Return the ticket immediately and request a
    /// fresh base once per broken chain, not once per discarded delta.
    Discard {
        release: FrameTicket,
        request_base: bool,
    },
    Read(ReadLease),
}

/// Keep this with the mapping until the last CPU read or GPU fence completes.
/// Dropping it never tells the producer that a slot is safe to overwrite.
#[derive(Debug)]
#[must_use]
pub struct ReadLease {
    frame: FrameReady,
    payload: Range<usize>,
}

impl ReadLease {
    pub fn ticket(&self) -> FrameTicket {
        self.frame.ticket
    }

    pub fn regions(&self) -> &[RemoteDesktopRect] {
        &self.frame.regions
    }

    pub fn payload_range(&self) -> Range<usize> {
        self.payload.clone()
    }
}

#[derive(Debug, Default)]
enum Chain {
    #[default]
    AwaitingBase,
    Streaming,
    RecoveryRequested,
}

/// One receiver per worker and mapping. Retire the entire receiver on a
/// protocol error. Old GPU work retains its original mapping until completion.
#[derive(Debug)]
pub struct FrameReceiver {
    layout: PoolLayout,
    in_flight: [Option<NonZeroU64>; MAX_SLOTS as usize],
    last_sequence: u64,
    chain: Chain,
}

impl FrameReceiver {
    /// Only the matching acknowledgment may switch this worker away from L0.
    pub fn activate(layout: PoolLayout, accepted: Option<PoolAccepted>) -> Option<Self> {
        let ack = accepted?;
        if ack.version != layout.offer.version || ack.pool_id != layout.offer.pool_id {
            return None;
        }
        Some(Self {
            layout,
            in_flight: [None; MAX_SLOTS as usize],
            last_sequence: 0,
            chain: Chain::AwaitingBase,
        })
    }

    /// Call when a queued delta is lost, including when hiding the viewer.
    /// This does not cancel outstanding reads.
    pub fn require_base(&mut self) -> bool {
        !matches!(
            std::mem::replace(&mut self.chain, Chain::RecoveryRequested),
            Chain::RecoveryRequested
        )
    }

    pub fn receive(&mut self, frame: FrameReady) -> Result<FrameDecision, GraphicsError> {
        let ticket = frame.ticket;
        if ticket.pool_id != self.layout.offer.pool_id
            || ticket.sequence.get() <= self.last_sequence
        {
            return Ok(FrameDecision::Stale);
        }
        let payload = self.layout.payload_range(ticket.slot, &frame.regions)?;
        let slot = usize::from(ticket.slot);
        if self.in_flight[slot].is_some() {
            return Err(GraphicsError::SlotBusy);
        }

        let size = self.layout.offer.size;
        let base = frame.regions == [RemoteDesktopRect::new(0, 0, size.width, size.height)];
        let contiguous = self.last_sequence.checked_add(1) == Some(ticket.sequence.get());
        self.last_sequence = ticket.sequence.get();
        if !base && (!contiguous || !matches!(self.chain, Chain::Streaming)) {
            return Ok(FrameDecision::Discard {
                release: ticket,
                request_base: self.require_base(),
            });
        }

        self.chain = Chain::Streaming;
        self.in_flight[slot] = Some(ticket.sequence);
        Ok(FrameDecision::Read(ReadLease { frame, payload }))
    }

    /// Return exactly this ticket to the producer, not just the slot index.
    pub fn complete(&mut self, lease: ReadLease) -> Result<FrameTicket, GraphicsError> {
        let ticket = lease.ticket();
        let slot = &mut self.in_flight[usize::from(ticket.slot)];
        if ticket.pool_id != self.layout.offer.pool_id || *slot != Some(ticket.sequence) {
            return Err(GraphicsError::InvalidLease);
        }
        *slot = None;
        Ok(ticket)
    }
}
