// Copyright (C) 2026 OxideTerm contributors.
// SPDX-License-Identifier: GPL-3.0-only

use std::collections::VecDeque;

use super::packet::KermitPacket;
use crate::{ModemError, ModemTransferError};

pub fn seq_diff(a: u8, b: u8) -> u8 {
    a.wrapping_sub(b) & 63
}

pub fn in_window(seq: u8, base: u8, size: u8) -> bool {
    seq_diff(seq, base) < size
}

pub(super) fn next(seq: u8) -> u8 {
    (seq + 1) & 63
}

struct Slot {
    seq: u8,
    wire_bytes: Vec<u8>,
    acked: bool,
    retries: usize,
}

pub struct SendWindow {
    base_seq: u8,
    next_seq: u8,
    size: u8,
    max_retries: usize,
    slots: VecDeque<Slot>,
    pending_bytes: usize,
}

impl SendWindow {
    pub fn new(base_seq: u8, size: u8, max_retries: usize) -> Self {
        Self {
            base_seq: base_seq & 63,
            next_seq: base_seq & 63,
            size: size.clamp(1, 31),
            max_retries,
            slots: VecDeque::new(),
            pending_bytes: 0,
        }
    }

    pub fn base_seq(&self) -> u8 {
        self.base_seq
    }

    pub fn next_seq(&self) -> u8 {
        self.next_seq
    }

    pub fn len(&self) -> usize {
        self.slots.len()
    }

    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    pub fn is_full(&self) -> bool {
        self.len() == self.size as usize
    }

    pub fn push(&mut self, packet: KermitPacket, wire_bytes: Vec<u8>) -> Result<(), ModemError> {
        if self.is_full() || packet.seq != self.next_seq {
            return Err(ModemError::InvalidBlockNumber);
        }
        self.pending_bytes += wire_bytes.len();
        self.slots.push_back(Slot {
            seq: packet.seq,
            wire_bytes,
            acked: false,
            retries: 0,
        });
        self.next_seq = next(self.next_seq);
        Ok(())
    }

    pub(super) fn pending_wire_len(&self) -> usize {
        self.pending_bytes
    }

    pub fn on_ack(&mut self, seq: u8) -> bool {
        let Some(slot) = self.slots.get_mut(seq_diff(seq, self.base_seq) as usize) else {
            return false;
        };
        if slot.seq != seq || slot.acked {
            return false;
        }
        self.pending_bytes -= slot.wire_bytes.len();
        slot.acked = true;
        // A later ACK cannot release sequence space across an earlier hole.
        while self.slots.front().is_some_and(|s| s.acked) {
            self.slots.pop_front();
            self.base_seq = next(self.base_seq);
        }
        true
    }

    pub fn on_nak(&mut self, seq: u8) -> Result<Option<&[u8]>, ModemTransferError> {
        let Some(slot) = self.slots.get_mut(seq_diff(seq, self.base_seq) as usize) else {
            return Ok(None);
        };
        if slot.seq != seq || slot.acked {
            return Ok(None);
        }
        if slot.retries >= self.max_retries {
            return Err(ModemTransferError::Timeout);
        }
        slot.retries += 1;
        Ok(Some(&slot.wire_bytes))
    }

    pub fn unacked_oldest(&mut self) -> Result<Option<&[u8]>, ModemTransferError> {
        self.on_nak(self.base_seq)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum RecvResult {
    Ordered(Vec<KermitPacket>),
    Duplicate,
    OutOfWindow,
}

pub struct RecvWindow {
    expected_seq: u8,
    size: u8,
    buffered: Vec<KermitPacket>,
}

impl RecvWindow {
    pub fn new(expected_seq: u8, size: u8) -> Self {
        Self {
            expected_seq: expected_seq & 63,
            size: size.clamp(1, 31),
            buffered: Vec::new(),
        }
    }

    pub fn expected_seq(&self) -> u8 {
        self.expected_seq
    }

    pub fn has_gaps(&self) -> bool {
        !self.buffered.is_empty()
    }

    pub fn accept(&mut self, packet: KermitPacket) -> RecvResult {
        let seq = packet.seq;
        if !in_window(seq, self.expected_seq, self.size) {
            return if seq_diff(self.expected_seq, seq) <= self.size {
                RecvResult::Duplicate
            } else {
                RecvResult::OutOfWindow
            };
        }
        if seq != self.expected_seq {
            if !self.buffered.iter().any(|p| p.seq == seq) {
                self.buffered.push(packet);
            }
            return RecvResult::Ordered(Vec::new());
        }
        let mut ordered = vec![packet];
        self.expected_seq = next(seq);
        while let Some(i) = self
            .buffered
            .iter()
            .position(|p| p.seq == self.expected_seq)
        {
            ordered.push(self.buffered.swap_remove(i));
            self.expected_seq = next(self.expected_seq);
        }
        RecvResult::Ordered(ordered)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kermit::KermitPacketType;

    fn data(seq: u8) -> KermitPacket {
        KermitPacket {
            seq,
            packet_type: KermitPacketType::Data,
            data: vec![seq],
        }
    }

    #[test]
    fn wrapped_acks_release_only_contiguous_slots_and_retries_are_selective() {
        let mut w = SendWindow::new(62, 4, 1);
        for seq in [62, 63, 0, 1] {
            w.push(data(seq), vec![seq, 9]).unwrap();
        }
        assert!(w.on_ack(0));
        assert!(!w.on_ack(0) && !w.on_ack(61));
        assert!(w.is_full());
        assert_eq!(w.pending_wire_len(), 6);
        assert_eq!(w.on_nak(0).unwrap(), None);
        assert_eq!(w.on_nak(63).unwrap().unwrap(), &[63, 9]);
        assert_eq!(w.unacked_oldest().unwrap().unwrap(), &[62, 9]);
        assert!(matches!(w.on_nak(63), Err(ModemTransferError::Timeout)));
        w.on_ack(62);
        w.push(data(2), vec![2, 9]).unwrap();
        w.on_ack(63);
        assert_eq!((w.base_seq(), w.next_seq(), w.len()), (1, 3, 2));
        assert_eq!(w.pending_wire_len(), 4);
    }

    #[test]
    fn receive_wrap_delivers_buffered_packets_once_and_distinguishes_stale_data() {
        use RecvResult::*;
        let mut w = RecvWindow::new(62, 4);
        for seq in [0, 63, 0, 1] {
            assert_eq!(w.accept(data(seq)), Ordered(vec![]));
        }
        assert_eq!(w.accept(data(2)), OutOfWindow);
        assert_eq!(
            w.accept(data(62)),
            Ordered(vec![data(62), data(63), data(0), data(1)])
        );
        assert_eq!(w.accept(data(62)), Duplicate);
        assert_eq!(w.accept(data(61)), OutOfWindow);
        assert_eq!(w.accept(data(2)), Ordered(vec![data(2)]));
    }
}
