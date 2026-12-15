// Copyright (C) 2026 OxideTerm contributors.
// SPDX-License-Identifier: GPL-3.0-only

use crate::xymodem::{NAK, WANT_CRC};
use crate::zmodem::{ZBIN, ZBIN32, ZDLE, ZHEX, ZPAD};

const DETECTOR_TAIL_BYTES: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DetectedModemProtocol {
    Xmodem,
    XymodemNegotiation,
    Ymodem,
    Zmodem,
    Kermit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DetectedModemStart {
    pub protocol: DetectedModemProtocol,
    pub offset: usize,
}

#[derive(Debug, Default)]
pub struct ModemDetector {
    tail: Vec<u8>,
}

impl ModemDetector {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn scan(&mut self, chunk: &[u8]) -> Vec<DetectedModemProtocol> {
        self.scan_first(chunk)
            .map(|start| vec![start.protocol])
            .unwrap_or_default()
    }

    pub fn scan_first(&mut self, chunk: &[u8]) -> Option<DetectedModemStart> {
        if chunk.is_empty() {
            return None;
        }

        let mut window = Vec::with_capacity(self.tail.len() + chunk.len());
        window.extend_from_slice(&self.tail);
        let current_start = window.len();
        window.extend_from_slice(chunk);

        let found = find_packet_start(&window, current_start)
            .or_else(|| detect_xymodem_start(&window, current_start));

        let keep = DETECTOR_TAIL_BYTES.min(window.len());
        self.tail.clear();
        self.tail.extend_from_slice(&window[window.len() - keep..]);

        found.map(|mut start| {
            start.offset = start.offset.saturating_sub(current_start);
            start
        })
    }
}

pub(crate) fn detect_modem_start(bytes: &[u8]) -> Option<DetectedModemStart> {
    find_packet_start(bytes, 0).or_else(|| detect_xymodem_start(bytes, 0))
}

fn find_packet_start(window: &[u8], current_start: usize) -> Option<DetectedModemStart> {
    // Stop at the first marker so resuming after a rejected candidate does
    // not repeatedly scan the entire packet for each encoding.
    for offset in current_start.saturating_sub(3)..window.len() {
        let (protocol, len) = match &window[offset..] {
            [ZPAD, ZPAD, ZDLE, ZHEX, ..] => (DetectedModemProtocol::Zmodem, 4),
            [ZPAD, ZDLE, ZHEX | ZBIN | ZBIN32, ..] => (DetectedModemProtocol::Zmodem, 3),
            [crate::kermit::SOH, b'#'..=b'~', b' ', b'S', ..] => (DetectedModemProtocol::Kermit, 4),
            _ => continue,
        };
        if offset + len > current_start {
            return Some(DetectedModemStart { protocol, offset });
        }
    }
    None
}

fn detect_xymodem_start(window: &[u8], current_start: usize) -> Option<DetectedModemStart> {
    // A printable Kermit LEN can itself be the X/YMODEM 'C' handshake.
    let window = match window {
        [prefix @ .., crate::kermit::SOH, WANT_CRC]
        | [prefix @ .., crate::kermit::SOH, WANT_CRC, b' '] => prefix,
        _ => window,
    };
    // X/YMODEM data blocks are too small to identify safely without a prior
    // negotiation or explicit user action; serial boot noise can contain the
    // same SOH/STX + complement shape by chance.
    [WANT_CRC, NAK].iter().find_map(|byte| {
        find_pattern_crossing_current_chunk(window, current_start, &[*byte]).map(|offset| {
            DetectedModemStart {
                protocol: DetectedModemProtocol::XymodemNegotiation,
                offset,
            }
        })
    })
}

fn find_pattern_crossing_current_chunk(
    window: &[u8],
    current_start: usize,
    pattern: &[u8],
) -> Option<usize> {
    if pattern.is_empty() || pattern.len() > window.len() {
        return None;
    }

    for index in 0..=window.len() - pattern.len() {
        if &window[index..index + pattern.len()] == pattern && index + pattern.len() > current_start
        {
            return Some(index);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xymodem::{SOH, STX};

    #[test]
    fn kermit_marker_crosses_chunks_without_replaying_old_candidates() {
        let mut detector = ModemDetector::new();
        assert_eq!(detector.scan_first(b"noise\x01) "), None);
        assert_eq!(
            detector.scan_first(b"S~% @-#R\rC"),
            Some(DetectedModemStart {
                protocol: DetectedModemProtocol::Kermit,
                offset: 0,
            })
        );
        assert_eq!(detector.scan_first(b"\x01  S"), None);
        assert_eq!(detector.scan_first(b"\x01C"), None);
        assert_eq!(detector.scan(b" S"), vec![DetectedModemProtocol::Kermit]);
    }

    #[test]
    fn detects_zmodem_header_across_chunks() {
        let mut detector = ModemDetector::new();
        assert!(detector.scan(&[b'n', ZPAD, ZPAD]).is_empty());
        assert_eq!(
            detector.scan(&[ZDLE, ZHEX, b'0']),
            vec![DetectedModemProtocol::Zmodem]
        );
    }

    #[test]
    fn reports_the_earliest_zmodem_header_across_encodings() {
        let mut detector = ModemDetector::new();
        let bytes = [ZPAD, ZDLE, ZBIN32, b'x', ZPAD, ZPAD, ZDLE, ZHEX];

        let start = detector.scan_first(&bytes).expect("zmodem header");

        assert_eq!(
            start,
            DetectedModemStart {
                protocol: DetectedModemProtocol::Zmodem,
                offset: 0,
            }
        );
    }

    #[test]
    fn detects_xymodem_start_signal() {
        let mut detector = ModemDetector::new();
        assert_eq!(
            detector.scan(&[WANT_CRC]),
            vec![DetectedModemProtocol::XymodemNegotiation]
        );
    }

    #[test]
    fn ignores_xy_data_blocks_without_negotiation() {
        let mut detector = ModemDetector::new();
        for block in [
            [SOH, 0, 0xff, b'f'],
            [SOH, 1, 0xfe, b'f'],
            [STX, 1, 0xfe, b'f'],
        ] {
            assert!(detector.scan(&block).is_empty());
        }
    }

    #[test]
    fn does_not_reemit_old_match_on_unrelated_chunk() {
        let mut detector = ModemDetector::new();
        assert_eq!(
            detector.scan(&[ZPAD, ZDLE, ZBIN]),
            vec![DetectedModemProtocol::Zmodem]
        );
        assert!(detector.scan(b"ordinary output").is_empty());
    }
}
