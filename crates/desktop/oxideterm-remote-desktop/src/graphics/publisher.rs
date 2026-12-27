// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::{num::NonZeroU64, ops::Range};

use super::{FrameReady, FrameTicket, GraphicsError, MAX_SLOTS, PoolLayout, RemoteDesktopRect};

/// The helper owns one serialized writer per pool. The host may finish
/// reading different slots out of order.
#[derive(Debug)]
pub struct FramePublisher {
    layout: PoolLayout,
    outstanding: [Option<NonZeroU64>; MAX_SLOTS as usize],
    last_sequence: u64,
}

impl FramePublisher {
    pub(super) fn new(layout: PoolLayout) -> Self {
        Self {
            layout,
            outstanding: [None; MAX_SLOTS as usize],
            last_sequence: 0,
        }
    }

    /// None means backpressure. Retain the pending damage or send a new base;
    /// silently skipping an incremental update would break the next frame.
    pub fn begin(
        &mut self,
        regions: &[RemoteDesktopRect],
    ) -> Result<Option<WriteLease<'_>>, GraphicsError> {
        let Some(slot) = (0..self.layout.offer.slots)
            .find(|&index| self.outstanding[usize::from(index)].is_none())
        else {
            return Ok(None);
        };
        let payload = self.layout.payload_range(slot, regions)?;
        let sequence = self
            .last_sequence
            .checked_add(1)
            .and_then(NonZeroU64::new)
            .ok_or(GraphicsError::SequenceExhausted)?;
        let ticket = FrameTicket {
            pool_id: self.layout.offer.pool_id,
            slot,
            sequence,
        };
        Ok(Some(WriteLease {
            owner: self,
            frame: FrameReady {
                ticket,
                regions: regions.to_vec(),
            },
            payload,
        }))
    }

    /// Late or duplicated acknowledgments cannot unlock a reused slot.
    pub fn release(&mut self, ticket: FrameTicket) -> Result<(), GraphicsError> {
        if ticket.pool_id != self.layout.offer.pool_id || ticket.slot >= self.layout.offer.slots {
            return Err(GraphicsError::InvalidLease);
        }
        let slot = &mut self.outstanding[usize::from(ticket.slot)];
        if *slot != Some(ticket.sequence) {
            return Err(GraphicsError::InvalidLease);
        }
        *slot = None;
        Ok(())
    }
}

/// Dropping an unpublished write cancels it without creating a sequence gap.
#[must_use]
pub struct WriteLease<'a> {
    owner: &'a mut FramePublisher,
    frame: FrameReady,
    payload: Range<usize>,
}

impl WriteLease<'_> {
    pub fn payload_range(&self) -> Range<usize> {
        self.payload.clone()
    }

    /// Publish only after the native transport has made the writes visible.
    pub fn publish(self) -> FrameReady {
        let ticket = self.frame.ticket;
        self.owner.last_sequence = ticket.sequence.get();
        self.owner.outstanding[usize::from(ticket.slot)] = Some(ticket.sequence);
        self.frame
    }
}
