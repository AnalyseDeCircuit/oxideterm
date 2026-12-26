// Copyright (C) 2026 OxideTerm contributors.
// SPDX-License-Identifier: GPL-3.0-only

use std::time::{Duration, Instant};

use crate::{ModemError, ModemIo, ModemTransferError};

use super::{
    CR, KermitCheckType, KermitPacketType, MAX_PACKET_LEN, SHORT_MAX, SHORT_OVERHEAD, SOH,
    checksum, tochar, unchar,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KermitPacket {
    pub seq: u8,
    pub packet_type: KermitPacketType,
    pub data: Vec<u8>,
}

// Only the session knows whether Y acknowledges S: sequence zero recurs after wrap.
fn packet_check(kind: KermitPacketType, expected: KermitCheckType) -> KermitCheckType {
    if kind == KermitPacketType::SendInit {
        KermitCheckType::Type1
    } else {
        expected
    }
}

/// Pass Type1 for the ACK to SendInit, before switching to the negotiated check.
pub fn encode_packet(
    packet: &KermitPacket,
    check_type: KermitCheckType,
    eol: u8,
    npad: u8,
    padc: u8,
    allow_long: bool,
) -> Result<Vec<u8>, ModemError> {
    let check = packet_check(packet.packet_type, check_type);
    let body = packet.data.len() + check.byte_len();
    let long = body + SHORT_OVERHEAD > SHORT_MAX;
    if packet.seq >= 64 || body > MAX_PACKET_LEN || (long && !allow_long) {
        return Err(ModemError::InvalidLength);
    }
    let mut out = vec![padc; npad as usize];
    out.push(SOH);
    let start = out.len();
    let len = if long { 0 } else { body + SHORT_OVERHEAD };
    out.extend([
        tochar(len as u8)?,
        tochar(packet.seq)?,
        packet.packet_type.into(),
    ]);
    if long {
        out.extend([tochar((body / 95) as u8)?, tochar((body % 95) as u8)?]);
        out.push(checksum::type1(&out[start..]));
    }
    out.extend_from_slice(&packet.data);
    out.extend(checksum::block_check(&out[start..], check));
    out.push(eol);
    Ok(out)
}

struct Header {
    seq: u8,
    kind: KermitPacketType,
    check: KermitCheckType,
    data_start: usize,
    end: usize,
}

impl Header {
    fn parse(raw: &[u8], expected: KermitCheckType, max: usize) -> Result<Self, ModemError> {
        let byte = |i: usize| raw.get(i).copied().ok_or(ModemError::Incomplete);
        if byte(0)? != SOH {
            return Err(ModemError::InvalidMarker);
        }
        let len = unchar(byte(1)?)? as usize;
        if len != 0 && (len <= SHORT_OVERHEAD || len > max) {
            return Err(ModemError::InvalidLength);
        }
        let seq = unchar(byte(2)?)?;
        if seq >= 64 {
            return Err(ModemError::InvalidLength);
        }
        let kind = KermitPacketType::try_from(byte(3)?)?;
        let check = packet_check(kind, expected);
        let (data_start, body) = if len == 0 {
            if byte(6)? != checksum::type1(&raw[1..6]) {
                return Err(ModemError::InvalidChecksum);
            }
            let extended = unchar(raw[4])? as usize * 95 + unchar(raw[5])? as usize;
            (7, extended)
        } else {
            (4, len - SHORT_OVERHEAD)
        };
        if body < check.byte_len() || body > max.min(MAX_PACKET_LEN) {
            return Err(ModemError::InvalidLength);
        }
        Ok(Self {
            seq,
            kind,
            check,
            data_start,
            end: data_start + body,
        })
    }

    fn verify(&self, raw: &[u8]) -> Result<KermitPacket, ModemError> {
        let frame = raw.get(..self.end).ok_or(ModemError::Incomplete)?;
        let split = self.end - self.check.byte_len();
        if checksum::block_check(&frame[1..split], self.check) != frame[split..] {
            return Err(if self.check == KermitCheckType::Type3 {
                ModemError::InvalidCrc
            } else {
                ModemError::InvalidChecksum
            });
        }
        Ok(KermitPacket {
            seq: self.seq,
            packet_type: self.kind,
            data: frame[self.data_start..split].to_vec(),
        })
    }
}

/// Accepts an optional negotiated terminator and leading padding.
pub fn decode_packet(raw: &[u8], expected: KermitCheckType) -> Result<KermitPacket, ModemError> {
    let start = raw
        .iter()
        .position(|&b| b == SOH)
        .ok_or(ModemError::InvalidMarker)?;
    let raw = &raw[start..];
    let header = Header::parse(raw, expected, MAX_PACKET_LEN)?;
    if raw.len() > header.end + 1 {
        return Err(ModemError::InvalidLength);
    }
    header.verify(raw)
}

pub(super) fn frame_budget(end: usize, idle: Duration, baud_rate: Option<u32>) -> Duration {
    // A serial octet normally costs ten bits including start and stop.
    let extra_ms = match baud_rate.filter(|&rate| rate > 0) {
        Some(rate) => {
            let wire_ms = (end as u64 * 10_000).div_ceil(u64::from(rate));
            (wire_ms * 2).max(1000)
        }
        None => (end as u64).saturating_mul(12),
    };
    idle.saturating_add(Duration::from_millis(extra_ms))
}

/// Stops at CHECK; the next marker scan skips any intervening terminator.
pub fn read_packet<I: ModemIo>(
    io: &mut I,
    idle_timeout: Duration,
    baud_rate: Option<u32>,
    expected_check_type: KermitCheckType,
    max_packet_len: usize,
    mark: u8,
) -> Result<KermitPacket, ModemTransferError> {
    let scan_start = Instant::now();
    let read_next = |io: &mut I, since: Instant, budget: Duration| {
        if idle_timeout.is_zero() {
            return io.read_byte(Duration::ZERO);
        }
        let remaining = budget
            .checked_sub(since.elapsed())
            .ok_or(ModemTransferError::Timeout)?;
        io.read_byte(remaining.min(idle_timeout))
    };
    while read_next(io, scan_start, idle_timeout)? != mark {}
    let frame_start = Instant::now();
    let mut raw = vec![SOH];
    'frame: loop {
        let header = loop {
            let byte = read_next(io, frame_start, idle_timeout)?;
            // Per Kermit framing rules, a fresh MARK inside an incomplete frame
            // starts a new packet rather than consuming the next packet's SOH.
            if byte == mark {
                raw.clear();
                raw.push(SOH);
                continue;
            }
            raw.push(byte);
            match Header::parse(&raw, expected_check_type, max_packet_len) {
                Err(ModemError::Incomplete) => continue,
                result => break result?,
            }
        };
        raw.reserve(header.end - raw.len());
        let budget = frame_budget(header.end, idle_timeout, baud_rate);
        while raw.len() < header.end {
            let byte = read_next(io, frame_start, budget)?;
            if byte == mark {
                raw.clear();
                raw.push(SOH);
                continue 'frame;
            }
            raw.push(byte);
            let remaining = header.end - raw.len();
            if remaining > 0 {
                io.read_buffered(&mut raw, remaining, |byte| byte == mark);
            }
        }
        return Ok(header.verify(&raw)?);
    }
}

pub fn try_parse_send_init_prefix(
    bytes: &[u8],
) -> Result<Option<(KermitPacket, usize)>, ModemError> {
    if bytes.get(1).is_some_and(|&len| len == b' ')
        || bytes.get(2).is_some_and(|&seq| seq != b' ')
        || bytes.get(3).is_some_and(|&kind| kind != b'S')
    {
        return Err(ModemError::InvalidFrameType);
    }
    let header = match Header::parse(bytes, KermitCheckType::Type1, MAX_PACKET_LEN) {
        Err(ModemError::Incomplete) => return Ok(None),
        result => result?,
    };
    if bytes.len() < header.end {
        return Ok(None);
    }
    let packet = header.verify(bytes)?;
    let eol = matches!(bytes.get(header.end), Some(&CR | &b'\n'));
    Ok(Some((packet, header.end + usize::from(eol))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::MemoryModemIo;
    use KermitCheckType::{Type1, Type3};

    #[test]
    fn short_frames_cover_len_through_data_only() {
        let data = KermitPacket {
            seq: 3,
            packet_type: KermitPacketType::Data,
            data: vec![b'a'],
        };
        assert_eq!(
            encode_packet(&data, Type1, CR, 2, 0, false).unwrap(),
            b"\0\0\x01$#DaO\r"
        );
        assert_eq!(decode_packet(b"\x01$#DaO", Type1), Ok(data));
        for (kind, raw) in [
            (KermitPacketType::Ack, b"\x01# Y>\r"),
            (KermitPacketType::Nak, b"\x01# N3\r"),
            (KermitPacketType::Error, b"\x01# E*\r"),
        ] {
            assert_eq!(
                decode_packet(raw, Type1),
                Ok(KermitPacket {
                    seq: 0,
                    packet_type: kind,
                    data: vec![]
                })
            );
        }
    }

    #[test]
    fn long_length_counts_check_and_is_verified_before_body_read() {
        let data = KermitPacket {
            seq: 0,
            packet_type: KermitPacketType::Data,
            data: vec![b'a'; 92],
        };
        let mut raw = encode_packet(&data, Type3, CR, 0, 0, true).unwrap();
        assert_eq!(&raw[..7], b"\x01  D! (");
        assert_eq!(&raw[99..], b"!QQ\r");
        assert_eq!(decode_packet(&raw, Type3), Ok(data));
        raw[7] ^= 1;
        assert_eq!(decode_packet(&raw, Type3), Err(ModemError::InvalidCrc));
        let mut io = MemoryModemIo::with_input(b"noise\x01  D~ (".to_vec());
        assert!(matches!(
            read_packet(&mut io, Duration::ZERO, None, Type3, 9024, SOH),
            Err(ModemTransferError::Protocol(ModemError::InvalidChecksum))
        ));
    }

    #[test]
    fn stream_honors_custom_marker_resyncs_on_mark_and_rejects_oversize_before_body() {
        // A truncated marker followed immediately by a real packet must resync on the new MARK.
        let mut io = crate::ModemTransfer::new(b"noise\x02\x02) Dab\x02$#DaO\r\x02  D! (");
        let packet = read_packet(&mut io, Duration::ZERO, None, Type1, 94, 2).unwrap();
        assert_eq!(
            packet,
            KermitPacket {
                seq: 3,
                packet_type: KermitPacketType::Data,
                data: vec![b'a']
            }
        );
        assert!(matches!(
            read_packet(&mut io, Duration::ZERO, None, Type3, 94, 2),
            Err(ModemTransferError::Protocol(ModemError::InvalidLength))
        ));
    }

    #[test]
    fn steady_body_can_outlast_idle_timeout_but_one_stall_cannot() {
        struct Paced {
            bytes: std::str::Bytes<'static>,
            stall: bool,
        }

        impl ModemIo for Paced {
            fn read_byte(&mut self, timeout: Duration) -> Result<u8, ModemTransferError> {
                let byte = self.bytes.next().unwrap();
                let delay = match byte {
                    b'c' if self.stall => Duration::from_millis(50),
                    b'a'..=b'i' => Duration::from_millis(6),
                    _ => Duration::ZERO,
                };
                std::thread::sleep(delay.min(timeout));
                if delay > timeout {
                    return Err(ModemTransferError::Timeout);
                }
                Ok(byte)
            }

            fn write_all(&mut self, _: &[u8]) -> Result<(), ModemTransferError> {
                unreachable!()
            }
        }

        let idle = Duration::from_millis(30);
        let read = |stall| {
            let mut io = Paced {
                bytes: "\x01,#Dabcdefghi@".bytes(),
                stall,
            };
            read_packet(&mut io, idle, Some(9600), Type1, 94, SOH)
        };
        assert_eq!(read(false).unwrap().data, b"abcdefghi");
        assert!(matches!(read(true), Err(ModemTransferError::Timeout)));
        assert_eq!(
            frame_budget(9024, idle, Some(9600)),
            Duration::from_millis(18_830)
        );
    }

    #[test]
    fn send_init_prefix_waits_for_check_and_leaves_following_bytes() {
        let raw = b"\x01) S~% @-#R\rnext";
        for end in 0..11 {
            assert_eq!(try_parse_send_init_prefix(&raw[..end]), Ok(None));
        }
        let init = KermitPacket {
            seq: 0,
            packet_type: KermitPacketType::SendInit,
            data: b"~% @-#".to_vec(),
        };
        assert_eq!(
            encode_packet(&init, Type3, CR, 0, 0, false).unwrap(),
            &raw[..12]
        );
        assert_eq!(try_parse_send_init_prefix(raw), Ok(Some((init, 12))));
        assert_eq!(
            try_parse_send_init_prefix(b"\x01$ Sx1"),
            Err(ModemError::InvalidChecksum)
        );
        assert_eq!(
            try_parse_send_init_prefix(b"\x01  S! ("),
            Err(ModemError::InvalidFrameType)
        );
    }
}
