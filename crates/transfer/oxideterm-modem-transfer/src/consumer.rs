// Copyright (C) 2026 OxideTerm contributors.
// SPDX-License-Identifier: GPL-3.0-only

use crate::detector::{DetectedModemProtocol, detect_modem_start};
use crate::kermit::{KERMIT_CANCEL_BYTES, KERMIT_UBOOT_CANCEL_BYTES};
use crate::stream::{ModemTransfer, ModemWakeCallback};
use crate::zmodem::ZFrameType;
use crate::zmodem_transfer::parse_zmodem_header_prefix_with_len;
use std::{
    borrow::Cow,
    fmt,
    time::{Duration, Instant},
};

const PLAIN_HISTORY_LIMIT: usize = 512;
const MODEM_PREFIX_IDLE_TIMEOUT: Duration = Duration::from_millis(50);
const ZDLE_PREFIX_IDLE_TIMEOUT: Duration = Duration::from_millis(250);
const PENDING_HEADER_IDLE_TIMEOUT: Duration = Duration::from_millis(500);
const PENDING_HEADER_LIMIT: usize = 128;
const XYMODEM_CANCEL_BYTES: &[u8] = &[crate::xymodem::CAN; 8];
const LOADB_BANNER: &[u8] = b"## Ready for binary (kermit) download";
const ZMODEM_CANCEL_BYTES: &[u8] = &[
    crate::zmodem::ZDLE,
    crate::zmodem::ZDLE,
    crate::zmodem::ZDLE,
    crate::zmodem::ZDLE,
    crate::zmodem::ZDLE,
    crate::zmodem::ZDLE,
    crate::zmodem::ZDLE,
    crate::zmodem::ZDLE,
    0x08,
    0x08,
    0x08,
    0x08,
    0x08,
    0x08,
    0x08,
    0x08,
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ModemTransferDirection {
    Upload,
    Download,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ModemTransferProfile {
    #[default]
    Standard,
    UbootLoadb,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ModemTransferRequest {
    pub protocol: DetectedModemProtocol,
    pub direction: ModemTransferDirection,
    pub profile: ModemTransferProfile,
}

impl ModemTransferRequest {
    pub fn new(protocol: DetectedModemProtocol, direction: ModemTransferDirection) -> Self {
        Self {
            protocol,
            direction,
            profile: ModemTransferProfile::Standard,
        }
    }

    pub fn uboot_loadb() -> Self {
        Self {
            protocol: DetectedModemProtocol::Kermit,
            direction: ModemTransferDirection::Upload,
            profile: ModemTransferProfile::UbootLoadb,
        }
    }

    pub fn allows_multiple_upload_files(&self) -> bool {
        match self.protocol {
            DetectedModemProtocol::Xmodem => false,
            DetectedModemProtocol::Kermit => self.profile != ModemTransferProfile::UbootLoadb,
            _ => true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModemConsumerEvent {
    WriteTerminal(Vec<u8>),
    SendServer(Vec<u8>),
    TransferStarted(ModemTransferRequest),
    TransferDataQueued,
    TransferCancelRequested,
}

pub struct ModemConsumer {
    final_ack: Option<Box<crate::stream::FinalAck>>,
    plain_tail: Vec<u8>,
    detection_tail: Vec<u8>,
    recent_detection_tail: Vec<u8>,
    plain_tail_deadline: Option<Instant>,
    plain_history: Vec<u8>,
    plain_history_starts_mid_line: bool,
    detection_scope: ModemDetectionScope,
    pending: Option<PendingTransfer>,
    transfer: Option<ModemTransfer>,
    transfer_input: Option<ModemTransfer>,
    wake_host: Option<ModemWakeCallback>,
}

impl fmt::Debug for ModemConsumer {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ModemConsumer")
            .field("plain_tail_len", &self.plain_tail.len())
            .field("detection_tail_len", &self.detection_tail.len())
            .field("plain_history_len", &self.plain_history.len())
            .field("pending", &self.pending.is_some())
            .field("has_transfer", &self.transfer.is_some())
            .field("has_transfer_input", &self.transfer_input.is_some())
            .finish_non_exhaustive()
    }
}

#[derive(Debug)]
struct PendingTransfer {
    bytes: Vec<u8>,
    detection: Vec<u8>,
    deadline: Instant,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum TerminalControlStringKind {
    Osc,
    Dcs,
    Apc,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct ModemDetectionScope {
    state: ControlState,
    utf8_remaining: u8,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum ControlState {
    #[default]
    Ground,
    Escape,
    ControlString {
        kind: TerminalControlStringKind,
        escape_pending: bool,
    },
}

impl ModemDetectionScope {
    fn mask_control_strings<'a>(&mut self, bytes: &'a [u8]) -> Cow<'a, [u8]> {
        // Spaces preserve text-token boundaries without allowing binary image
        // payload bytes to participate in modem marker or command detection.
        let mut masked = Cow::Borrowed(bytes);
        for (index, &byte) in bytes.iter().enumerate() {
            let next = self.mask_byte(byte);
            if next != byte {
                masked.to_mut()[index] = next;
            }
        }
        masked
    }

    #[inline]
    fn mask_byte(&mut self, byte: u8) -> u8 {
        const MASKED_BYTE: u8 = b' ';
        // UTF-8 continuation bytes can alias both C1 openers and ST.
        if self.utf8_remaining > 0 && (0x80..=0xbf).contains(&byte) {
            self.utf8_remaining -= 1;
            return if matches!(self.state, ControlState::ControlString { .. }) {
                MASKED_BYTE
            } else {
                byte
            };
        }
        self.utf8_remaining = match byte {
            0xc2..=0xdf => 1,
            0xe0..=0xef => 2,
            0xf0..=0xf4 => 3,
            _ => 0,
        };
        if matches!(byte, 0x18 | 0x1a) {
            self.state = ControlState::Ground;
            return byte;
        }
        match self.state {
            ControlState::Ground => match byte {
                0x1b => {
                    self.state = ControlState::Escape;
                    MASKED_BYTE
                }
                0x90 => {
                    self.state = ControlState::control_string(TerminalControlStringKind::Dcs);
                    MASKED_BYTE
                }
                0x9d => {
                    self.state = ControlState::control_string(TerminalControlStringKind::Osc);
                    MASKED_BYTE
                }
                0x9f => {
                    self.state = ControlState::control_string(TerminalControlStringKind::Apc);
                    MASKED_BYTE
                }
                _ => byte,
            },
            ControlState::Escape => match byte {
                b']' => {
                    self.state = ControlState::control_string(TerminalControlStringKind::Osc);
                    MASKED_BYTE
                }
                b'P' => {
                    self.state = ControlState::control_string(TerminalControlStringKind::Dcs);
                    MASKED_BYTE
                }
                b'_' => {
                    self.state = ControlState::control_string(TerminalControlStringKind::Apc);
                    MASKED_BYTE
                }
                0x1b => MASKED_BYTE,
                _ => {
                    self.state = ControlState::Ground;
                    byte
                }
            },
            ControlState::ControlString {
                kind,
                escape_pending,
            } => {
                let terminated_by_bel = kind == TerminalControlStringKind::Osc && byte == 0x07;
                if terminated_by_bel || byte == 0x9c || (escape_pending && byte == b'\\') {
                    self.state = ControlState::Ground;
                } else {
                    self.state = ControlState::ControlString {
                        kind,
                        escape_pending: byte == 0x1b,
                    };
                }
                MASKED_BYTE
            }
        }
    }
}

#[derive(Default)]
struct PlainBlock<'a> {
    ascii: bool,
    valid: Option<&'a str>,
    csi: bool,
    private_or_partial: bool,
    first_crc: Option<usize>,
}

/// Valid UTF-8 from an unchanged block; any ESC in it introduces CSI.
#[derive(Clone, Copy)]
pub struct ScannedText<'a> {
    text: &'a str,
    ascii: bool,
    csi: bool,
    private_or_partial: bool,
}

impl<'a> ScannedText<'a> {
    pub fn text(self) -> &'a str {
        self.text
    }
    pub fn ascii(self) -> bool {
        self.ascii
    }
    pub fn has_csi(self) -> bool {
        self.csi
    }
    pub fn private_or_partial(self) -> bool {
        self.private_or_partial
    }
}

// Keep the common loop to a single byte classification. UTF-8 tails and
// ambiguous markers still go through the stateful checks below.
const PROBE_BYTES: [bool; 256] = {
    let mut table = [false; 256];
    let mut i = 0;
    while i < table.len() {
        table[i] = matches!(
            i as u8,
            0xc2..=0xf4
                | 0x1b
                | 0x90
                | 0x9d
                | 0x9f
                | crate::zmodem::ZPAD
                | crate::xymodem::NAK
                | crate::xymodem::SOH
                | crate::xymodem::STX
        );
        i += 1;
    }
    table
};

// Before validation every high byte must reach the UTF-8 state machine.
// After validation the raw C1 marker values can only be continuations.
#[inline]
fn skip_vectors<const VALID: bool>(bytes: &[u8], marker: u8) -> usize {
    #[cfg(all(target_arch = "x86_64", target_feature = "sse2"))]
    let used = if bytes.len() >= 32 && std::is_x86_feature_detected!("avx2") {
        // SAFETY: the feature check covers the whole loop.
        let n = unsafe { avx2_prefix::<VALID>(bytes, marker) };
        if bytes.len() - n >= 32 {
            return n;
        }
        n
    } else {
        0
    };
    #[cfg(not(all(target_arch = "x86_64", target_feature = "sse2")))]
    let used = 0;

    #[cfg(any(
        all(target_arch = "aarch64", target_feature = "neon"),
        all(target_arch = "x86_64", target_feature = "sse2")
    ))]
    let used = {
        let mut offset = used;
        for block in bytes[used..].chunks_exact(16) {
            #[cfg(all(target_arch = "aarch64", target_feature = "neon"))]
            // SAFETY: NEON is enabled and the complete unaligned vector is readable.
            let stop = unsafe {
                use std::arch::aarch64::*;
                let v = vld1q_u8(block.as_ptr());
                let eq = |x| vceqq_u8(v, vdupq_n_u8(x));
                let controls = vorrq_u8(vorrq_u8(eq(1), eq(2)), vorrq_u8(eq(0x15), eq(0x1b)));
                let hits = vorrq_u8(controls, vorrq_u8(eq(b'*'), eq(marker)));
                vmaxvq_u8(if VALID { hits } else { vorrq_u8(hits, v) }) >= 128
            };
            #[cfg(all(target_arch = "x86_64", target_feature = "sse2"))]
            // SAFETY: SSE2 is enabled and the load stays inside the chunk.
            let stop = unsafe {
                use std::arch::x86_64::*;
                let v = _mm_loadu_si128(block.as_ptr().cast());
                let eq = |x: u8| _mm_cmpeq_epi8(v, _mm_set1_epi8(x as i8));
                let or = _mm_or_si128;
                let controls = or(or(eq(1), eq(2)), or(eq(0x15), eq(0x1b)));
                let hits = or(controls, or(eq(b'*'), eq(marker)));
                _mm_movemask_epi8(if VALID { hits } else { or(hits, v) }) != 0
            };
            if stop {
                return offset;
            }
            offset += 16;
        }
        offset
    };
    used + swar_prefix::<VALID>(&bytes[used..], marker)
}

#[cfg(all(target_arch = "x86_64", target_feature = "sse2"))]
#[target_feature(enable = "avx2")]
unsafe fn avx2_prefix<const VALID: bool>(bytes: &[u8], marker: u8) -> usize {
    use std::arch::x86_64::*;
    let mut used = 0;
    for block in bytes.chunks_exact(32) {
        // SAFETY: the caller checked AVX2 and each chunk contains 32 readable bytes.
        let v = unsafe { _mm256_loadu_si256(block.as_ptr().cast()) };
        let eq = |x: u8| _mm256_cmpeq_epi8(v, _mm256_set1_epi8(x as i8));
        let or = _mm256_or_si256;
        let controls = or(or(eq(1), eq(2)), or(eq(0x15), eq(0x1b)));
        let hits = or(controls, or(eq(b'*'), eq(marker)));
        let mask = _mm256_movemask_epi8(if VALID { hits } else { or(hits, v) }) as u32;
        if mask != 0 {
            return used + mask.trailing_zeros() as usize;
        }
        used += 32;
    }
    used
}

// Portable eight-lane probe, also used for the last short vector on native hosts.
#[inline]
fn swar_prefix<const VALID: bool>(bytes: &[u8], marker: u8) -> usize {
    const ONES: u64 = u64::from_ne_bytes([1; 8]);
    const HIGH: u64 = ONES << 7;
    let mut used = 0;
    for &chunk in bytes.as_chunks::<8>().0 {
        let word = u64::from_ne_bytes(chunk);
        let hits = |byte: u8| {
            let x = word ^ (u64::from(byte) * ONES);
            x.wrapping_sub(ONES) & !x
        };
        let flags = hits(1) | hits(2) | hits(0x15) | hits(0x1b) | hits(b'*') | hits(marker);
        if (flags | if VALID { 0 } else { word }) & HIGH != 0 {
            break;
        }
        used += 8;
    }
    used
}

impl ModemConsumer {
    // The fast probe is transactional. An ambiguous byte restarts in the
    // stateful detector with the original UTF-8 and control-string state.
    fn plain_block<'a>(&mut self, bytes: &'a [u8]) -> Option<PlainBlock<'a>> {
        if !matches!(self.detection_scope.state, ControlState::Ground) {
            return None;
        }
        let mut tail = self.detection_scope.utf8_remaining;
        let mut block = PlainBlock {
            ascii: tail == 0,
            ..Default::default()
        };
        let mut rest = bytes;
        while !rest.is_empty() {
            while tail != 0 {
                let Some((&next, remaining)) = rest.split_first() else {
                    self.detection_scope.utf8_remaining = tail;
                    return Some(block);
                };
                if !(0x80..=0xbf).contains(&next) {
                    tail = 0;
                    break;
                }
                tail -= 1;
                rest = remaining;
            }
            let valid = block.valid.is_some();
            // Only the first CRC request is meaningful in a single read. After
            // it, duplicate the pad sentinel instead of stopping on every C.
            let marker = if block.first_crc.is_none() {
                crate::xymodem::WANT_CRC
            } else {
                crate::zmodem::ZPAD
            };
            let skip = if valid {
                skip_vectors::<true>(rest, marker)
            } else {
                skip_vectors::<false>(rest, marker)
            };
            rest = &rest[skip..];
            let Some(pos) = rest.iter().position(|&b| {
                if b.is_ascii() {
                    b == marker || PROBE_BYTES[b as usize]
                } else {
                    !valid
                }
            }) else {
                break;
            };
            let byte = rest[pos];
            if block.ascii && !byte.is_ascii() {
                block.ascii = false;
                // Validate once at the first high byte. On success neither
                // the modem nor the downstream detector needs a scalar walk.
                block.valid = simdutf8::basic::from_utf8(bytes).ok();
                if block.valid.is_some() {
                    rest = &rest[pos..];
                    continue;
                }
            }
            rest = &rest[pos + 1..];
            match byte {
                0xc2..=0xdf => tail = 1,
                0xe0..=0xef => tail = 2,
                0xf0..=0xf4 => tail = 3,
                0x1b if rest.first() == Some(&b'[') => {
                    block.csi = true;
                    // Private CSI can begin a synchronized update. A trailing
                    // introducer must let ingress decide using the next read.
                    block.private_or_partial |= matches!(rest.get(1), None | Some(b'?'));
                    rest = &rest[1..];
                }
                crate::xymodem::WANT_CRC => {
                    block.first_crc.get_or_insert(bytes.len() - rest.len() - 1);
                }
                // A bare star in shell output is not a packet. Keep partial
                // markers (including a second pad) on the ordered path.
                crate::zmodem::ZPAD
                    if !matches!(
                        rest.first(),
                        None | Some(&crate::zmodem::ZPAD) | Some(&crate::zmodem::ZDLE)
                    ) => {}
                _ if !byte.is_ascii() && !PROBE_BYTES[byte as usize] => {}
                _ => return None,
            }
        }
        self.detection_scope.utf8_remaining = tail;
        Some(block)
    }

    fn remember_block(&mut self, bytes: &[u8], csi: bool) {
        self.remember_plain_output(bytes);
        if csi {
            // Only the retained suffix needs the detector's ESC boundaries.
            let start = self.plain_history.len().saturating_sub(bytes.len());
            for byte in &mut self.plain_history[start..] {
                if *byte == 0x1b {
                    *byte = b' ';
                }
            }
        }
    }
}

impl ControlState {
    const fn control_string(kind: TerminalControlStringKind) -> Self {
        Self::ControlString {
            kind,
            escape_pending: false,
        }
    }
}

impl Default for ModemConsumer {
    fn default() -> Self {
        Self::new()
    }
}

impl ModemConsumer {
    pub fn new() -> Self {
        Self {
            final_ack: None,
            plain_tail: Vec::new(),
            detection_tail: Vec::new(),
            recent_detection_tail: Vec::new(),
            plain_tail_deadline: None,
            plain_history: Vec::new(),
            plain_history_starts_mid_line: false,
            detection_scope: ModemDetectionScope::default(),
            pending: None,
            transfer: None,
            transfer_input: None,
            wake_host: None,
        }
    }

    pub fn with_wake(wake_host: ModemWakeCallback) -> Self {
        Self {
            wake_host: Some(wake_host),
            ..Self::new()
        }
    }

    pub fn active_transfer(&self) -> Option<&ModemTransfer> {
        self.transfer.as_ref()
    }

    pub fn take_active_transfer(&mut self) -> Option<ModemTransfer> {
        self.transfer.take()
    }

    pub fn start_manual_transfer(
        &mut self,
        request: ModemTransferRequest,
    ) -> Option<ModemTransfer> {
        if self.transfer.is_some() {
            return None;
        }
        Some(self.start_transfer(&[], request))
    }

    pub fn finish_transfer(&mut self) -> Vec<u8> {
        // A successful protocol may share its final transport packet with the
        // next shell prompt. Return those unconsumed bytes to the terminal.
        let mut replay = self
            .transfer_input
            .as_ref()
            .and_then(ModemTransfer::take_final_ack);
        let mut trailing_output = self
            .transfer_input
            .as_ref()
            .map(ModemTransfer::drain_remote_output)
            .unwrap_or_default();
        self.detach();
        if let Some(state) = &mut replay
            && trailing_output.len() < state.frame.len()
            && state.frame.starts_with(&trailing_output)
        {
            // The parser can inherit a split retransmission at the detach boundary.
            state.matched = trailing_output.len();
            trailing_output.clear();
        }
        if trailing_output.is_empty() {
            self.final_ack = replay;
        }
        trailing_output
    }

    pub fn reset(&mut self) {
        self.interrupt_transfer();
        self.detach();
    }

    fn detach(&mut self) {
        *self = Self {
            wake_host: self.wake_host.take(),
            ..Self::new()
        };
    }

    pub fn interrupt_transfer(&mut self) {
        // Both handles share the same queue, even after the worker takes its handle.
        if let Some(input) = self.transfer_input.as_ref().or(self.transfer.as_ref()) {
            input.stop();
        }
        // Keep the stopped transfer attached until the transport drains its
        // protocol cancellation bytes. The completion path calls finish.
    }

    pub fn active_transfer_input(&self) -> Option<ModemTransfer> {
        self.transfer_input.clone()
    }

    pub fn process_server_output(&mut self, bytes: &[u8]) -> Vec<ModemConsumerEvent> {
        self.process_server_output_at(bytes, Instant::now())
    }

    fn process_server_output_at(&mut self, bytes: &[u8], now: Instant) -> Vec<ModemConsumerEvent> {
        self.filter_output_at(bytes, now, &mut None)
            .unwrap_or_else(|| vec![ModemConsumerEvent::WriteTerminal(bytes.to_vec())])
    }

    /// None passes the original slice through without allocating an event or payload.
    /// Buffered bytes, protocol transitions and acknowledgments always use ordered events.
    pub fn filter_output(&mut self, bytes: &[u8]) -> Option<Vec<ModemConsumerEvent>> {
        self.filter_output_at(bytes, Instant::now(), &mut None)
    }

    /// The hint only covers unchanged input: every ESC is followed by '['.
    /// A consumer with pending escape state must still finish its own probe.
    pub fn filter_with_csi_hint(
        &mut self,
        bytes: &[u8],
    ) -> (Option<Vec<ModemConsumerEvent>>, bool) {
        let (events, passthrough, _) = self.filter_with_text_hint(bytes);
        (events, passthrough)
    }

    /// The text proof is valid only for the exact unchanged input slice.
    pub fn filter_with_text_hint<'a>(
        &mut self,
        bytes: &'a [u8],
    ) -> (Option<Vec<ModemConsumerEvent>>, bool, Option<&'a str>) {
        let (events, passthrough, scan) = self.filter_with_scan(bytes);
        (events, passthrough, scan.map(ScannedText::text))
    }

    pub fn filter_with_scan<'a>(
        &mut self,
        bytes: &'a [u8],
    ) -> (
        Option<Vec<ModemConsumerEvent>>,
        bool,
        Option<ScannedText<'a>>,
    ) {
        let mut plain = None;
        let events = self.filter_output_at(bytes, Instant::now(), &mut plain);
        let passthrough = events.is_none() && plain.is_some();
        let text = if passthrough { plain.flatten() } else { None };
        (events, passthrough, text)
    }

    fn filter_output_at<'a>(
        &mut self,
        bytes: &'a [u8],
        now: Instant,
        csi_only: &mut Option<Option<ScannedText<'a>>>,
    ) -> Option<Vec<ModemConsumerEvent>> {
        let mut events = self.flush_expired_plain_output_at(now);
        let mut rest = bytes;
        // Hold only an exact prefix of the just-acknowledged B packet. A shell
        // prompt or the next transfer permanently hands ownership back.
        if let Some(mut state) = self.final_ack.take() {
            while let Some((&byte, tail)) = rest.split_first() {
                if std::mem::take(&mut state.terminator) && byte == crate::kermit::CR {
                    rest = tail;
                    continue;
                }
                if state.frame[state.matched] != byte {
                    if state.matched > 0 {
                        events.push(ModemConsumerEvent::WriteTerminal(
                            state.frame[..state.matched].to_vec(),
                        ));
                    }
                    break;
                }
                rest = tail;
                state.matched += 1;
                if state.matched == state.frame.len() {
                    events.push(ModemConsumerEvent::SendServer(state.ack.clone()));
                    state.matched = 0;
                    state.terminator = true;
                }
            }
            if rest.is_empty() {
                self.final_ack = Some(state);
            }
        }
        match self.process_server_output_inner(rest, now, csi_only) {
            None if events.is_empty() && rest.len() == bytes.len() => return None,
            None => events.push(ModemConsumerEvent::WriteTerminal(rest.to_vec())),
            Some(more) => events.extend(more),
        }
        Some(events)
    }

    fn process_server_output_inner<'a>(
        &mut self,
        bytes: &'a [u8],
        now: Instant,
        csi_only: &mut Option<Option<ScannedText<'a>>>,
    ) -> Option<Vec<ModemConsumerEvent>> {
        if bytes.is_empty() {
            return Some(Vec::new());
        }

        if let Some(input) = &self.transfer_input {
            input.push_remote_output(bytes);
            return Some(vec![ModemConsumerEvent::TransferDataQueued]);
        }

        let unbuffered = self.pending.is_none()
            && self.recent_detection_tail.is_empty()
            && self.plain_tail.is_empty();
        let plain = if unbuffered {
            self.plain_block(bytes)
        } else {
            None
        };
        *csi_only = plain.as_ref().map(|block| {
            let text = if block.ascii {
                // SAFETY: every scalar and SIMD lane was checked for the high bit;
                // the only skipped byte is the ASCII '[' of a CSI introducer.
                unsafe { std::str::from_utf8_unchecked(bytes) }
            } else {
                block.valid?
            };
            Some(ScannedText {
                text,
                ascii: block.ascii,
                csi: block.csi,
                private_or_partial: block.private_or_partial,
            })
        });
        let masked_bytes = if plain.is_some() {
            Cow::Borrowed(bytes)
        } else {
            self.detection_scope.mask_control_strings(bytes)
        };
        if unbuffered && (plain.is_some() || !contains_modem_candidate(&masked_bytes)) {
            let block = plain.unwrap_or_default();
            if let Some(offset) = block.first_crc {
                // Like the packet detector, consider only the first C, after
                // committing any command echo in this very same read.
                self.remember_block(&bytes[..offset], block.csi);
                if let Some(protocol) = xymodem_negotiation_protocol_hint(self.command_history()) {
                    let request =
                        ModemTransferRequest::new(protocol, ModemTransferDirection::Upload);
                    self.start_transfer(&bytes[offset..], request.clone());
                    let mut events = Vec::new();
                    if offset != 0 {
                        events.push(ModemConsumerEvent::WriteTerminal(bytes[..offset].to_vec()));
                    }
                    events.push(ModemConsumerEvent::TransferStarted(request));
                    return Some(events);
                }
                self.remember_block(&bytes[offset..], block.csi);
            } else {
                self.remember_block(&masked_bytes, block.csi);
            }
            let request = self.plain_transfer_request()?;
            self.start_transfer(&[], request.clone());
            return Some(vec![
                ModemConsumerEvent::WriteTerminal(bytes.to_vec()),
                ModemConsumerEvent::TransferStarted(request),
            ]);
        }

        // Only unmasked marker fragments can be replayed. Their raw and
        // detection bytes are identical, and they already belong to history.
        let mut recent = std::mem::take(&mut self.recent_detection_tail);
        let (raw, masked) = if let Some(pending) = self.pending.take() {
            (pending.bytes, pending.detection)
        } else {
            self.plain_tail_deadline = None;
            (
                std::mem::take(&mut self.plain_tail),
                std::mem::take(&mut self.detection_tail),
            )
        };
        // If the marker failed at the boundary, there is no need to join a
        // large read just to re-check already displayed bytes. The longest
        // marker needs three new bytes after a retained prefix.
        if !recent.is_empty() && raw.is_empty() && masked_bytes.len() >= 4 {
            let mut boundary = [0u8; 6];
            let n = recent.len();
            if n <= 3 {
                boundary[..n].copy_from_slice(&recent);
                boundary[n..n + 3].copy_from_slice(&masked_bytes[..3]);
                if detect_modem_start(&boundary[..n + 3]).is_none() {
                    recent.clear();
                }
            }
        }
        let displayed = recent.len();
        let scan = join_fragments(&recent, &raw, bytes);
        let detection = if matches!(masked_bytes, Cow::Borrowed(_)) && raw == masked {
            Cow::Borrowed(scan.as_ref())
        } else {
            join_fragments(&recent, &masked, &masked_bytes)
        };
        let mut started = None;
        let mut output = Vec::new();
        let mut visible = displayed..displayed;
        // Do not copy a rejected candidate. Commit its history immediately
        // for negotiation, but only materialize output across a real gap.
        let mut plain = |consumer: &mut Self, start: usize, end: usize| {
            if start >= end {
                return;
            }
            consumer.remember_plain_output(&detection[start..end]);
            if start != visible.end {
                output.extend_from_slice(&scan[visible.clone()]);
                visible.start = start;
            }
            visible.end = end;
        };
        let mut cursor = 0;
        while cursor < scan.len() {
            let Some(start) = detect_modem_start(&detection[cursor..]) else {
                let hold = possible_modem_prefix_suffix_len(&detection[cursor..]);
                let split = scan.len() - hold;
                plain(self, cursor.max(displayed), split);
                if split < displayed {
                    self.recent_detection_tail
                        .extend_from_slice(&scan[split..displayed]);
                }
                let unseen = split.max(displayed);
                if hold != 0 {
                    self.plain_tail.extend_from_slice(&scan[unseen..]);
                    self.detection_tail.extend_from_slice(&detection[unseen..]);
                    let timeout = if scan.ends_with(&[crate::zmodem::ZDLE]) {
                        ZDLE_PREFIX_IDLE_TIMEOUT
                    } else {
                        MODEM_PREFIX_IDLE_TIMEOUT
                    };
                    self.plain_tail_deadline = Some(now + timeout);
                }
                break;
            };
            let offset = cursor + start.offset;
            plain(self, cursor.max(displayed), offset);
            let candidate = &scan[offset..];
            let request = if matches!(
                start.protocol,
                DetectedModemProtocol::Zmodem | DetectedModemProtocol::Kermit
            ) {
                let probe = &candidate[..candidate.len().min(PENDING_HEADER_LIMIT)];
                let parsed = if start.protocol == DetectedModemProtocol::Kermit {
                    crate::kermit::packet::try_parse_send_init_prefix(probe).map(|packet| {
                        packet.map(|(_, n)| (Some(ModemTransferDirection::Download), n))
                    })
                } else {
                    parse_zmodem_header_prefix_with_len(probe).map(|packet| {
                        packet.map(|(header, n)| {
                            let direction = match header.frame_type {
                                ZFrameType::ZrInit => Some(ModemTransferDirection::Upload),
                                ZFrameType::ZrqInit | ZFrameType::ZFile => {
                                    Some(ModemTransferDirection::Download)
                                }
                                _ => None,
                            };
                            (direction, n)
                        })
                    })
                };
                match parsed {
                    Ok(Some((Some(direction), _))) => {
                        ModemTransferRequest::new(start.protocol, direction)
                    }
                    Ok(Some((None, consumed))) => {
                        // Stale frames end at their wire boundary, not at the end of the packet.
                        cursor = offset + consumed;
                        continue;
                    }
                    Ok(None) if candidate.len() < PENDING_HEADER_LIMIT => {
                        let unseen = offset.max(displayed);
                        self.recent_detection_tail
                            .extend_from_slice(&scan[offset..unseen]);
                        self.pending = Some(PendingTransfer {
                            bytes: scan[unseen..].to_vec(),
                            detection: detection[unseen..].to_vec(),
                            deadline: now + PENDING_HEADER_IDLE_TIMEOUT,
                        });
                        break;
                    }
                    _ => {
                        // Keep overlapping retry markers eligible after a bad header.
                        cursor = offset + 1;
                        plain(self, offset.max(displayed), cursor);
                        continue;
                    }
                }
            } else if let Some(protocol) = xymodem_negotiation_protocol_hint(self.command_history())
            {
                ModemTransferRequest::new(protocol, ModemTransferDirection::Upload)
            } else {
                let split = scan.len() - possible_modem_prefix_suffix_len(&detection[offset..]);
                plain(self, offset.max(displayed), split);
                cursor = split;
                continue;
            };
            self.start_transfer(candidate, request.clone());
            started = Some(request);
            break;
        }
        if self.transfer_input.is_none()
            && self.pending.is_none()
            && (!output.is_empty() || !visible.is_empty())
            && let Some(request) = self.plain_transfer_request()
        {
            self.start_transfer(&[], request.clone());
            started = Some(request);
        }
        if started.is_none()
            && output.is_empty()
            && raw.is_empty()
            && visible == (displayed..scan.len())
        {
            return None;
        }
        let mut events = Vec::new();
        if output.is_empty() && visible == (0..scan.len()) {
            output = scan.into_owned();
        } else {
            output.extend_from_slice(&scan[visible]);
        }
        if !output.is_empty() {
            events.push(ModemConsumerEvent::WriteTerminal(output));
        }
        if let Some(request) = started {
            events.push(ModemConsumerEvent::TransferStarted(request));
        }
        Some(events)
    }

    fn output_deadline(&self) -> Option<Instant> {
        self.pending
            .as_ref()
            .map(|p| p.deadline)
            .or(self.plain_tail_deadline)
            .or_else(|| self.final_ack.as_ref().map(|a| a.expires))
    }

    pub fn pending_plain_output_delay(&self) -> Option<Duration> {
        self.output_deadline()
            .map(|deadline| deadline.saturating_duration_since(Instant::now()))
    }

    pub fn flush_expired_plain_output(&mut self) -> Vec<ModemConsumerEvent> {
        self.flush_expired_plain_output_at(Instant::now())
    }

    pub fn flush_pending_plain_output(&mut self) -> Vec<ModemConsumerEvent> {
        if let Some(state) = self.final_ack.take()
            && state.matched > 0
        {
            return vec![ModemConsumerEvent::WriteTerminal(
                state.frame[..state.matched].to_vec(),
            )];
        }
        self.recent_detection_tail.clear();
        self.release_plain_output()
    }

    fn release_plain_output(&mut self) -> Vec<ModemConsumerEvent> {
        self.plain_tail_deadline = None;
        if let Some(pending) = self.pending.take() {
            self.remember_plain_output(&pending.detection);
            return vec![ModemConsumerEvent::WriteTerminal(pending.bytes)];
        }
        if self.plain_tail.is_empty() {
            return Vec::new();
        }
        let detection = std::mem::take(&mut self.detection_tail);
        self.remember_plain_output(&detection);
        vec![ModemConsumerEvent::WriteTerminal(std::mem::take(
            &mut self.plain_tail,
        ))]
    }

    fn flush_expired_plain_output_at(&mut self, now: Instant) -> Vec<ModemConsumerEvent> {
        if self.output_deadline().is_none_or(|deadline| now < deadline) {
            return Vec::new();
        }
        if self.pending.is_some() || self.final_ack.is_some() {
            return self.flush_pending_plain_output();
        }
        // The longest incomplete marker is two pads and one ZDLE.
        self.recent_detection_tail
            .extend_from_slice(&self.detection_tail);
        self.release_plain_output()
    }

    fn start_transfer(
        &mut self,
        initial_bytes: &[u8],
        request: ModemTransferRequest,
    ) -> ModemTransfer {
        self.final_ack = None;
        let cancellation_bytes = match request.protocol {
            DetectedModemProtocol::Kermit => match request.profile {
                ModemTransferProfile::Standard => KERMIT_CANCEL_BYTES,
                ModemTransferProfile::UbootLoadb => KERMIT_UBOOT_CANCEL_BYTES,
            },
            DetectedModemProtocol::Zmodem => ZMODEM_CANCEL_BYTES,
            DetectedModemProtocol::Xmodem
            | DetectedModemProtocol::XymodemNegotiation
            | DetectedModemProtocol::Ymodem => XYMODEM_CANCEL_BYTES,
        };
        let transfer = ModemTransfer::new_with_wake_and_cancel(
            initial_bytes,
            self.wake_host.clone(),
            cancellation_bytes,
        );
        self.pending = None;
        self.recent_detection_tail.clear();
        self.plain_tail.clear();
        self.detection_tail.clear();
        self.transfer_input = Some(transfer.clone());
        self.transfer = Some(transfer.clone());
        self.plain_tail_deadline = None;
        self.plain_history.clear();
        self.plain_history_starts_mid_line = false;
        transfer
    }

    fn remember_plain_output(&mut self, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        if bytes.len() >= PLAIN_HISTORY_LIMIT {
            let discard = bytes.len() - PLAIN_HISTORY_LIMIT;
            let previous_byte = if discard == 0 {
                self.plain_history.last().copied()
            } else {
                Some(bytes[discard - 1])
            };
            if let Some(previous_byte) = previous_byte {
                self.plain_history_starts_mid_line = !matches!(previous_byte, b'\r' | b'\n');
            }
            self.plain_history.clear();
            self.plain_history
                .extend_from_slice(&bytes[bytes.len() - PLAIN_HISTORY_LIMIT..]);
            return;
        }

        let retained_bytes = PLAIN_HISTORY_LIMIT - bytes.len();
        if self.plain_history.len() > retained_bytes {
            let discard = self.plain_history.len() - retained_bytes;
            self.plain_history_starts_mid_line =
                !matches!(self.plain_history[discard - 1], b'\r' | b'\n');
            self.plain_history.drain(..discard);
        }
        self.plain_history.extend_from_slice(bytes);
    }

    fn plain_transfer_request(&self) -> Option<ModemTransferRequest> {
        // PTYs echo characters while the user is still typing, and bootloaders
        // may stream a banner across chunks. Wait for the line terminator so
        // the full line reaches the terminal before starting a transfer.
        if !self.plain_history.ends_with(b"\r") && !self.plain_history.ends_with(b"\n") {
            return None;
        }
        if self.plain_history.contains(&b'#')
            && self
                .plain_history
                .windows(LOADB_BANNER.len())
                .any(|w| w == LOADB_BANNER)
        {
            return Some(ModemTransferRequest::uboot_loadb());
        }
        let text = String::from_utf8_lossy(self.command_history());
        let (protocol, direction) = xymodem_command_hint(text.lines().next_back()?)?;
        (direction == ModemTransferDirection::Download)
            .then_some(ModemTransferRequest::new(protocol, direction))
    }

    fn command_history(&self) -> &[u8] {
        // Trimming can leave a word suffix such as "ry" from "history".
        // Only a real line boundary may make the retained suffix a command.
        if self.plain_history_starts_mid_line {
            self.plain_history
                .iter()
                .position(|byte| matches!(*byte, b'\r' | b'\n'))
                .map_or(&[], |end| &self.plain_history[end + 1..])
        } else {
            &self.plain_history
        }
    }
}

fn join_fragments<'a>(recent: &[u8], held: &[u8], chunk: &'a [u8]) -> Cow<'a, [u8]> {
    if recent.is_empty() && held.is_empty() {
        Cow::Borrowed(chunk)
    } else {
        Cow::Owned([recent, held, chunk].concat())
    }
}

fn xymodem_negotiation_protocol_hint(plain_history: &[u8]) -> Option<DetectedModemProtocol> {
    let text = String::from_utf8_lossy(plain_history);
    text.lines()
        .rev()
        .take(4)
        .find_map(|line| match xymodem_command_hint(line) {
            Some((protocol, ModemTransferDirection::Upload)) => Some(protocol),
            _ => None,
        })
}

fn xymodem_command_hint(line: &str) -> Option<(DetectedModemProtocol, ModemTransferDirection)> {
    for token in line.split_whitespace() {
        let command = token
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or(token)
            .trim_matches(|ch: char| !ch.is_ascii_alphanumeric() && ch != '-' && ch != '_');
        let request = match command {
            "rx" | "lrx" => Some((
                DetectedModemProtocol::Xmodem,
                ModemTransferDirection::Upload,
            )),
            "rb" | "ry" | "lrb" | "lry" => Some((
                DetectedModemProtocol::Ymodem,
                ModemTransferDirection::Upload,
            )),
            "sx" | "lsx" => Some((
                DetectedModemProtocol::Xmodem,
                ModemTransferDirection::Download,
            )),
            "sb" | "sy" | "lsb" | "lsy" => Some((
                DetectedModemProtocol::Ymodem,
                ModemTransferDirection::Download,
            )),
            _ => None,
        };
        if request.is_some() {
            return request;
        }
        if !is_shell_prompt_token(token) {
            return None;
        }
    }
    None
}

fn is_shell_prompt_token(token: &str) -> bool {
    token == "PS"
        || token
            .chars()
            .last()
            .is_some_and(|last| matches!(last, '$' | '#' | '>' | '%'))
}

fn possible_modem_prefix_suffix_len(bytes: &[u8]) -> usize {
    match bytes {
        [.., crate::kermit::SOH, b'#'..=b'~', b' '] => return 3,
        [.., crate::kermit::SOH, b'#'..=b'~'] => return 2,
        _ => {}
    }
    const PREFIXES: [&[u8]; 6] = [
        &[crate::zmodem::ZPAD],
        &[crate::zmodem::ZPAD, crate::zmodem::ZPAD],
        &[
            crate::zmodem::ZPAD,
            crate::zmodem::ZPAD,
            crate::zmodem::ZDLE,
        ],
        &[crate::zmodem::ZPAD, crate::zmodem::ZDLE],
        &[crate::xymodem::SOH],
        &[crate::xymodem::STX],
    ];
    PREFIXES
        .iter()
        .filter(|prefix| bytes.ends_with(prefix))
        .map(|prefix| prefix.len())
        .max()
        .unwrap_or(0)
}

fn contains_modem_candidate(bytes: &[u8]) -> bool {
    bytes.iter().any(|byte| {
        matches!(
            *byte,
            crate::zmodem::ZPAD
                | crate::xymodem::WANT_CRC
                | crate::xymodem::NAK
                | crate::xymodem::SOH
                | crate::xymodem::STX
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::io::ModemIo;
    use crate::zmodem::{ZFrameType, encode_hex_header, position_header};
    use std::time::Duration;

    const RZ_HEADER: &[u8] = b"**\x18B0100000023be50\r\x8a\x11";
    const SZ_HEADER: &[u8] = b"**\x18B00000000000000\r\n\x11";

    fn started(direction: ModemTransferDirection) -> ModemConsumerEvent {
        ModemConsumerEvent::TransferStarted(ModemTransferRequest::new(
            DetectedModemProtocol::Zmodem,
            direction,
        ))
    }

    #[test]
    fn kermit_replays_lost_final_ack_after_peer_timeout_without_owning_shell_output() {
        let mut consumer = ModemConsumer::new();
        consumer.process_server_output(b"\x01) S~% @-#R\r\x01#!B(\r");
        let mut io = consumer.take_active_transfer().unwrap();
        let config = crate::kermit::KermitConfig::default();
        let files = crate::kermit::receive_kermit(&mut io, &config, |_| {
            Ok(crate::kermit::KermitReceiveTarget::Write(std::io::sink()))
        })
        .unwrap();
        assert!(files.is_empty());
        assert_eq!(consumer.finish_transfer(), b"");
        let retry = Instant::now() + config.timeout;
        assert!(
            consumer
                .process_server_output_at(b"\x01#", retry)
                .is_empty()
        );
        assert_eq!(
            consumer.process_server_output_at(b"!B(\r$ ", retry),
            [
                ModemConsumerEvent::SendServer(b"\x01#!Y?\r".to_vec()),
                ModemConsumerEvent::WriteTerminal(b"$ ".to_vec()),
            ]
        );
    }

    #[test]
    fn split_kermit_init_requires_a_valid_check_and_queues_the_original_frame() {
        let mut consumer = ModemConsumer::new();
        let bad = b"noise\x01) S~% @-#Q\r";
        assert_eq!(
            consumer.process_server_output(bad),
            vec![ModemConsumerEvent::WriteTerminal(bad.to_vec())]
        );
        let init = b"\x01) S~% @-#R\r";
        let now = Instant::now();
        for byte in &init[..10] {
            assert_eq!(consumer.process_server_output_at(&[*byte], now), vec![]);
        }
        assert_eq!(
            consumer.process_server_output_at(&init[10..], now),
            vec![ModemConsumerEvent::TransferStarted(ModemTransferRequest {
                protocol: DetectedModemProtocol::Kermit,
                direction: ModemTransferDirection::Download,
                profile: ModemTransferProfile::Standard,
            })]
        );
        assert_eq!(consumer.finish_transfer(), init);
    }

    #[test]
    fn loadb_banner_starts_single_file_upload_and_interrupt_sends_ctrl_c() {
        let mut consumer = ModemConsumer::new();
        let first = b"kermit manual\r\n## Ready for binary (ker";
        assert_eq!(
            consumer.process_server_output(first),
            vec![ModemConsumerEvent::WriteTerminal(first.to_vec())]
        );
        let rest = b"mit) download to 0x80000000 at 115200 bps...\r\n";
        let events = consumer.process_server_output(rest);
        assert_eq!(
            events,
            vec![
                ModemConsumerEvent::WriteTerminal(rest.to_vec()),
                ModemConsumerEvent::TransferStarted(ModemTransferRequest {
                    protocol: DetectedModemProtocol::Kermit,
                    direction: ModemTransferDirection::Upload,
                    profile: ModemTransferProfile::UbootLoadb,
                }),
            ]
        );
        let ModemConsumerEvent::TransferStarted(request) = &events[1] else {
            unreachable!()
        };
        assert!(!request.allows_multiple_upload_files());
        let transfer = consumer.take_active_transfer().unwrap();
        assert!(transfer.drain_remote_output().is_empty());
        assert_eq!(
            consumer.process_server_output(b"more"),
            vec![ModemConsumerEvent::TransferDataQueued]
        );
        consumer.interrupt_transfer();
        assert_eq!(transfer.take_server_write().unwrap(), b"\x03\x03\x03");
        consumer.finish_transfer();
        assert_eq!(
            consumer.process_server_output(b"done"),
            vec![ModemConsumerEvent::WriteTerminal(b"done".to_vec())]
        );
    }

    #[test]
    fn standard_kermit_allows_batch_upload_and_stops_with_error_packet() {
        use crate::kermit::{KermitCheckType, KermitPacketType, packet};
        let request = ModemTransferRequest::new(
            DetectedModemProtocol::Kermit,
            ModemTransferDirection::Upload,
        );
        assert_eq!(request.profile, ModemTransferProfile::Standard);
        assert!(request.allows_multiple_upload_files());
        let transfer = ModemConsumer::new().start_manual_transfer(request).unwrap();
        transfer.stop();
        let wire = transfer.take_server_write().unwrap();
        assert_eq!(wire, KERMIT_CANCEL_BYTES);
        assert_eq!(
            packet::decode_packet(&wire, KermitCheckType::Type1),
            Ok(packet::KermitPacket {
                seq: 0,
                packet_type: KermitPacketType::Error,
                data: b"Cancelled".to_vec(),
            })
        );
    }

    #[test]
    fn split_utf8_and_cancelled_control_strings_allow_rz() {
        for prefix in [
            "成功 权限 系统".as_bytes(),
            "😀".as_bytes(),
            b"\x1b]title\x18",
            b"\x90image\x1a",
            b"\x9fpayload\x18",
        ] {
            let mut consumer = ModemConsumer::new();
            for byte in prefix {
                assert_eq!(
                    consumer.process_server_output(&[*byte]),
                    [ModemConsumerEvent::WriteTerminal(vec![*byte])]
                );
            }
            assert_eq!(
                consumer.process_server_output(
                    b"rz waiting to receive.\r**\x18B0100000023be50\r\x8a\x11"
                ),
                [
                    ModemConsumerEvent::WriteTerminal(b"rz waiting to receive.\r".to_vec()),
                    started(ModemTransferDirection::Upload),
                ]
            );
            assert_eq!(consumer.finish_transfer(), RZ_HEADER);
        }
    }

    #[test]
    fn displayed_pads_are_replayed_only_to_the_adjacent_header() {
        let now = Instant::now();
        let mut consumer = ModemConsumer::new();
        assert!(consumer.process_server_output_at(b"**", now).is_empty());
        assert_eq!(
            terminal_bytes(
                &consumer.flush_expired_plain_output_at(now + Duration::from_millis(50))
            ),
            b"**"
        );
        assert_eq!(
            consumer.process_server_output_at(&RZ_HEADER[2..], now + Duration::from_millis(60)),
            [started(ModemTransferDirection::Upload)]
        );
        assert_eq!(consumer.finish_transfer(), RZ_HEADER);
        assert!(consumer.process_server_output_at(b"**\x18", now).is_empty());
        assert!(
            consumer
                .flush_expired_plain_output_at(now + Duration::from_millis(60))
                .is_empty()
        );
        assert_eq!(
            terminal_bytes(
                &consumer.flush_expired_plain_output_at(now + Duration::from_millis(250))
            ),
            b"**\x18"
        );
        assert_eq!(terminal_bytes(&consumer.process_server_output(b"x")), b"x");
        assert_eq!(
            terminal_bytes(&consumer.process_server_output(&RZ_HEADER[3..])),
            &RZ_HEADER[3..]
        );
    }

    #[test]
    fn retry_after_truncated_or_stale_header_starts_at_the_retry() {
        let truncated = b"**\x18B010000";
        let packet = [truncated.as_slice(), RZ_HEADER].concat();
        for split in 0..=truncated.len() {
            let mut consumer = ModemConsumer::new();
            let mut events = consumer.process_server_output(&packet[..split]);
            events.extend(consumer.process_server_output(&packet[split..]));
            assert_eq!(terminal_bytes(&events), truncated);
            assert_eq!(
                events.last(),
                Some(&started(ModemTransferDirection::Upload))
            );
            assert_eq!(consumer.finish_transfer(), RZ_HEADER);
        }
        let mut consumer = ModemConsumer::new();
        let stale = b"**\x18B0800000000022D\r\r\n\x11";
        assert_eq!(
            consumer.process_server_output(&[stale.as_slice(), SZ_HEADER].concat()),
            [started(ModemTransferDirection::Download)]
        );
        assert_eq!(consumer.finish_transfer(), SZ_HEADER);
    }

    #[test]
    fn partial_headers_are_released_at_idle_eof_or_byte_limit() {
        let now = Instant::now();
        let mut consumer = ModemConsumer::new();
        let partial = b"**\x18B010000";
        for eof in [false, true] {
            assert!(consumer.process_server_output_at(partial, now).is_empty());
            assert!(consumer.pending_plain_output_delay().is_some());
            let events = if eof {
                consumer.flush_pending_plain_output()
            } else {
                consumer.flush_expired_plain_output_at(now + Duration::from_millis(500))
            };
            assert_eq!(terminal_bytes(&events), partial);
            assert_eq!(consumer.pending_plain_output_delay(), None);
        }
        let noise = [b"*\x18A".as_slice(), &[0x11; 125]].concat();
        assert_eq!(
            terminal_bytes(&consumer.process_server_output(&noise)),
            noise
        );
    }

    #[test]
    fn reconnect_detaches_worker_and_discards_old_detection_state() {
        let mut consumer = ModemConsumer::new();
        assert!(
            consumer
                .process_server_output(b"**\x18B0a0000000046ae\r\n")
                .is_empty()
        );
        assert_eq!(
            consumer.process_server_output(RZ_HEADER),
            [started(ModemTransferDirection::Upload)]
        );
        let worker = consumer.take_active_transfer().unwrap();
        consumer.reset();
        assert!(worker.is_stopped());
        assert!(consumer.active_transfer_input().is_none());
        consumer.process_server_output(b"**");
        consumer.reset();
        assert_eq!(
            terminal_bytes(&consumer.process_server_output(&RZ_HEADER[2..])),
            &RZ_HEADER[2..]
        );
        assert!(consumer.process_server_output(&RZ_HEADER[..8]).is_empty());
        consumer.reset();
        assert_eq!(
            terminal_bytes(&consumer.process_server_output(&RZ_HEADER[8..])),
            &RZ_HEADER[8..]
        );
        consumer.process_server_output(b"\x1b]title");
        consumer.reset();
        assert_eq!(
            consumer.process_server_output(SZ_HEADER),
            [started(ModemTransferDirection::Download)]
        );
    }

    #[test]
    fn zmodem_download_detection_swallows_protocol_bytes() {
        let mut consumer = ModemConsumer::new();
        let mut bytes = b"visible".to_vec();
        bytes.extend(encode_hex_header(
            ZFrameType::ZrqInit,
            position_header(0),
            true,
        ));
        let events = consumer.process_server_output(&bytes);
        assert!(matches!(
            events.as_slice(),
            [
                ModemConsumerEvent::WriteTerminal(_),
                ModemConsumerEvent::TransferStarted(ModemTransferRequest {
                    protocol: DetectedModemProtocol::Zmodem,
                    direction: ModemTransferDirection::Download,
                    profile: ModemTransferProfile::Standard,
                })
            ]
        ));
        assert!(consumer.active_transfer().is_some());
    }

    #[test]
    fn incomplete_modem_prefix_is_released_after_idle_timeout() {
        let mut consumer = ModemConsumer::new();
        let started_at = Instant::now();

        assert!(
            consumer
                .process_server_output_at(b"**", started_at)
                .is_empty()
        );
        assert_eq!(
            terminal_bytes(&consumer.flush_expired_plain_output_at(
                started_at + MODEM_PREFIX_IDLE_TIMEOUT - Duration::from_nanos(1)
            )),
            b""
        );
        assert_eq!(
            terminal_bytes(
                &consumer.flush_expired_plain_output_at(started_at + MODEM_PREFIX_IDLE_TIMEOUT)
            ),
            b"**"
        );
    }

    #[test]
    fn delayed_suffix_does_not_reclassify_released_text_as_a_modem_header() {
        let mut consumer = ModemConsumer::new();
        let started_at = Instant::now();

        assert!(
            consumer
                .process_server_output_at(b"*", started_at)
                .is_empty()
        );
        let events =
            consumer.process_server_output_at(b"X", started_at + MODEM_PREFIX_IDLE_TIMEOUT);

        assert_eq!(terminal_bytes(&events), b"*X");
    }

    #[test]
    fn standalone_zfin_is_not_treated_as_a_new_download() {
        for line_end in [&b"\r\n"[..], &b"\r\x8a"[..], &b"\r\r\n"[..]] {
            let mut consumer = ModemConsumer::new();
            let mut bytes = encode_hex_header(ZFrameType::ZFin, position_header(0), false);
            bytes.truncate(18);
            bytes.extend_from_slice(line_end);
            bytes.extend_from_slice(b"\r\n$ ");

            let events = consumer.process_server_output(&bytes);

            assert_eq!(terminal_bytes(&events), b"\r\n$ ");
            assert!(consumer.active_transfer().is_none());
        }
    }

    #[test]
    fn zmodem_headers_inside_split_graphics_payloads_are_plain_terminal_output() {
        assert_graphics_payload_is_plain_terminal_output(b"\x1bPq\"1;1;1;1", b"\x1b\\");
        assert_graphics_payload_is_plain_terminal_output(b"\x1b_Gf=100;", b"\x1b\\");
        assert_graphics_payload_is_plain_terminal_output(b"\x1b]1337;File=name=test:", b"\x07");
    }

    #[test]
    fn zmodem_detection_resumes_after_graphics_payload_terminator() {
        let mut consumer = ModemConsumer::new();
        let _ = consumer.process_server_output(b"\x1bPqpreview\x1b\\");
        let header = encode_hex_header(ZFrameType::ZrqInit, position_header(0), true);
        let events = consumer.process_server_output(&header);

        assert!(events.iter().any(|event| matches!(
            event,
            ModemConsumerEvent::TransferStarted(ModemTransferRequest {
                protocol: DetectedModemProtocol::Zmodem,
                direction: ModemTransferDirection::Download,
                profile: ModemTransferProfile::Standard,
            })
        )));
    }

    #[test]
    fn zmodem_detection_survives_ordinary_output_fast_path() {
        // Exercise both vector edges and the scalar tail. A missed non-ASCII
        // byte would incorrectly authorize an unchecked string conversion.
        for offset in [0, 7, 8, 15, 16, 31, 32, 63] {
            for byte in 0x80..=0xff {
                let mut bytes = [b'a'; 64];
                bytes[offset] = byte;
                assert!(
                    !ModemConsumer::new()
                        .plain_block(&bytes)
                        .is_some_and(|block| block.ascii || block.valid.is_some())
                );
            }
            let mut consumer = ModemConsumer::new();
            // Exercise the portable tail on native SIMD hosts as well.
            let mut tail = *b"aaaaaaaa";
            tail[offset % 8] = 0x80;
            assert!(consumer.filter_with_text_hint(&tail).2.is_none());
            let mut consumer = ModemConsumer::new();
            let mixed = format!("{}一\u{440}\x1b[31m远程\x1b[0m\r\n", "x".repeat(offset));
            let (events, passthrough, text) = consumer.filter_with_text_hint(mixed.as_bytes());
            assert!(events.is_none() && passthrough);
            assert_eq!(text, Some(mixed.as_str()));
            let mut split = vec![b'x'; offset];
            split.push(0xe4);
            let _ = consumer.filter_with_text_hint(&split);
            // A continuation that looks like DCS must not swallow the later header.
            assert!(consumer.filter_with_text_hint(&[0x90, 0x80]).1);
            let header = encode_hex_header(ZFrameType::ZrqInit, position_header(0), true);
            assert!(consumer.process_server_output(&header).iter().any(|event|
                matches!(event, ModemConsumerEvent::TransferStarted(request) if request.protocol == DetectedModemProtocol::Zmodem)));
        }
        let mut consumer = ModemConsumer::new();
        assert!(
            consumer
                .filter_with_csi_hint(b"*.rs **log**\r\n")
                .0
                .is_none()
        );
        assert!(consumer.filter_with_csi_hint(b"\x1b[0m * text\r\n").1);
        assert!(!consumer.filter_with_csi_hint(b"\x1bP10").1);
        assert!(!consumer.filter_with_csi_hint(b"00p\x1b\\").1);
        let mut consumer = ModemConsumer::new();
        let colored = "\x1b[32m中文 C 📦\x1b[0m\r\n".as_bytes();
        let (events, _, scan) = consumer.filter_with_scan(colored);
        assert!(events.is_none());
        let scan = scan.unwrap();
        assert_eq!(scan.text().as_bytes(), colored);
        assert!(scan.has_csi() && !scan.ascii() && !scan.private_or_partial());
        for bytes in [b"\x1b[".as_slice(), b"\x1b[?20", b"\x1b[?2026h"] {
            let (_, _, scan) = ModemConsumer::new().filter_with_scan(bytes);
            assert!(scan.unwrap().private_or_partial());
        }
        assert_eq!(
            consumer.command_history(),
            " [32m中文 C 📦 [0m\r\n".as_bytes()
        );
        assert_eq!(
            terminal_bytes(&consumer.process_server_output(b"ordinary output\r\n")),
            b"ordinary output\r\n"
        );
        let header = encode_hex_header(ZFrameType::ZrqInit, position_header(0), true);

        assert!(consumer.process_server_output(&header[..2]).is_empty());
        assert!(consumer.process_server_output(&header[2..3]).is_empty());
        assert!(consumer.process_server_output(&header[3..5]).is_empty());
        let events = consumer.process_server_output(&header[5..]);

        assert!(events.iter().any(|event| matches!(
            event,
            ModemConsumerEvent::TransferStarted(ModemTransferRequest {
                protocol: DetectedModemProtocol::Zmodem,
                direction: ModemTransferDirection::Download,
                profile: ModemTransferProfile::Standard,
            })
        )));
    }

    #[test]
    fn xymodem_command_hints_inside_graphics_payloads_are_ignored() {
        let mut consumer = ModemConsumer::new();
        let _ = consumer.process_server_output(b"\x1bPq rx \x1b\\");
        let events = consumer.process_server_output(b"C");

        assert_eq!(
            events,
            vec![ModemConsumerEvent::WriteTerminal(b"C".to_vec())]
        );
        assert!(consumer.active_transfer().is_none());
    }

    fn assert_graphics_payload_is_plain_terminal_output(prefix: &[u8], suffix: &[u8]) {
        let mut consumer = ModemConsumer::new();
        let header = encode_hex_header(ZFrameType::ZrqInit, position_header(0), true);
        let mut first_chunk = prefix.to_vec();
        first_chunk.extend_from_slice(&header[..header.len() / 2]);
        let mut second_chunk = header[header.len() / 2..].to_vec();
        second_chunk.extend_from_slice(suffix);

        let first_events = consumer.process_server_output(&first_chunk);
        let second_events = consumer.process_server_output(&second_chunk);
        let mut terminal_output = terminal_bytes(&first_events);
        terminal_output.extend(terminal_bytes(&second_events));

        let mut expected = first_chunk;
        expected.extend(second_chunk);
        assert_eq!(terminal_output, expected);
        assert!(consumer.active_transfer().is_none());
    }

    #[test]
    fn xymodem_commands_select_protocol_and_direction_before_payload_transfer() {
        let cases: [(&[u8], DetectedModemProtocol, ModemTransferDirection); 6] = [
            (
                b"\r\n$ rx upload.bin\r\nC",
                DetectedModemProtocol::Xmodem,
                ModemTransferDirection::Upload,
            ),
            (
                b"\r\n$ rb\r\nC",
                DetectedModemProtocol::Ymodem,
                ModemTransferDirection::Upload,
            ),
            (
                b"\r\n$ sx download.bin\r\n",
                DetectedModemProtocol::Xmodem,
                ModemTransferDirection::Download,
            ),
            (
                b"\r\n$ sb download.bin\r\n",
                DetectedModemProtocol::Ymodem,
                ModemTransferDirection::Download,
            ),
            (
                b"\r\n$ lrx upload.bin\r\nC",
                DetectedModemProtocol::Xmodem,
                ModemTransferDirection::Upload,
            ),
            (
                b"\r\n$ lsb file.bin\r\n",
                DetectedModemProtocol::Ymodem,
                ModemTransferDirection::Download,
            ),
        ];

        for (output, protocol, direction) in cases {
            let mut consumer = ModemConsumer::new();
            let events = consumer.process_server_output(output);
            assert!(matches!(
                events.last(),
                Some(ModemConsumerEvent::TransferStarted(request))
                    if request.protocol == protocol
                        && request.direction == direction
                        && request.allows_multiple_upload_files() == (protocol != DetectedModemProtocol::Xmodem)
            ));
        }
    }

    #[test]
    fn sx_is_not_detected_before_the_echoed_command_is_submitted() {
        let mut consumer = ModemConsumer::new();

        let typing_events = consumer.process_server_output(b"\r\n$ sx download.bin");
        let submitted_events = consumer.process_server_output(b"\r\n");

        assert!(
            !typing_events
                .iter()
                .any(|event| matches!(event, ModemConsumerEvent::TransferStarted(_)))
        );
        assert!(matches!(
            submitted_events.last(),
            Some(ModemConsumerEvent::TransferStarted(ModemTransferRequest {
                protocol: DetectedModemProtocol::Xmodem,
                direction: ModemTransferDirection::Download,
                profile: ModemTransferProfile::Standard,
            }))
        ));
    }

    #[test]
    fn xymodem_like_serial_noise_is_plain_output_without_negotiation() {
        let mut consumer = ModemConsumer::new();
        let bytes = [
            b'e',
            crate::xymodem::SOH,
            1,
            0xfe,
            b'I',
            b' ',
            b'(',
            b'3',
            b'0',
            b')',
        ];
        let events = consumer.process_server_output(&bytes);
        assert_eq!(terminal_bytes(&events), bytes);
        assert!(
            !events
                .iter()
                .any(|event| matches!(event, ModemConsumerEvent::TransferStarted(_)))
        );
        assert!(consumer.active_transfer().is_none());
    }

    #[test]
    fn uppercase_c_in_plain_output_does_not_start_xymodem() {
        let mut consumer = ModemConsumer::new();
        assert!(consumer.filter_output(b"ordinary log line\r\n").is_none());
        let events = consumer.process_server_output(b"SECURITY.md\r\n");
        assert_eq!(terminal_bytes(&events), b"SECURITY.md\r\n");
        assert!(
            !events
                .iter()
                .any(|event| matches!(event, ModemConsumerEvent::TransferStarted(_)))
        );
        assert!(consumer.active_transfer().is_none());
        let mut output = b"CACHE CONFIG CHECK COMPLETE\r\n".repeat(4);
        let prefix = output.clone();
        output.extend_from_slice(SZ_HEADER);
        let events = consumer.process_server_output(&output);
        assert_eq!(terminal_bytes(&events), prefix);
        assert_eq!(consumer.finish_transfer(), SZ_HEADER);
    }

    #[test]
    fn truncated_grep_lines_never_start_transfers_at_any_chunk_boundary() {
        let outputs = [
            format!(
                "bundle.js: execute history {}C\r\n",
                "a".repeat(PLAIN_HISTORY_LIMIT - 3)
            ),
            format!(
                "bundle.js: execute busy {}\r\n",
                "a".repeat(PLAIN_HISTORY_LIMIT - 5)
            ),
        ];
        for output in outputs {
            for split in 0..=output.len() {
                let mut consumer = ModemConsumer::new();
                let mut events = consumer.process_server_output(&output.as_bytes()[..split]);
                events.extend(consumer.process_server_output(&output.as_bytes()[split..]));
                events.extend(consumer.flush_pending_plain_output());
                assert!(
                    events
                        .iter()
                        .all(|event| matches!(event, ModemConsumerEvent::WriteTerminal(_))),
                    "ordinary grep output started a transfer at split {split}"
                );
                assert_eq!(terminal_bytes(&events), output.as_bytes(), "split {split}");
            }
        }
    }

    #[test]
    fn complete_commands_after_truncated_output_still_start_xymodem() {
        for (command, protocol, direction) in [
            (
                b"$ rx file.bin\r\nC".as_slice(),
                DetectedModemProtocol::Xmodem,
                ModemTransferDirection::Upload,
            ),
            (
                b"$ rb\r\nC".as_slice(),
                DetectedModemProtocol::Ymodem,
                ModemTransferDirection::Upload,
            ),
            (
                b"$ sx file.bin\r\n".as_slice(),
                DetectedModemProtocol::Xmodem,
                ModemTransferDirection::Download,
            ),
            (
                b"$ sb file.bin\r\n".as_slice(),
                DetectedModemProtocol::Ymodem,
                ModemTransferDirection::Download,
            ),
        ] {
            let argument_end = command.iter().position(|byte| *byte == b'\r').unwrap();
            let mut full_history_command = command[..argument_end].to_vec();
            full_history_command.extend(std::iter::repeat_n(
                b' ',
                PLAIN_HISTORY_LIMIT - argument_end - 2,
            ));
            full_history_command.extend_from_slice(&command[argument_end..]);
            for command in [command, full_history_command.as_slice()] {
                for split in 0..=command.len() {
                    let mut consumer = ModemConsumer::new();
                    let mut prefix = vec![b'a'; PLAIN_HISTORY_LIMIT * 2];
                    prefix.extend_from_slice(b"\r\n");
                    let mut events = consumer.process_server_output(&prefix);
                    events.extend(consumer.process_server_output(&command[..split]));
                    events.extend(consumer.process_server_output(&command[split..]));
                    let requests = events
                        .into_iter()
                        .filter_map(|event| match event {
                            ModemConsumerEvent::TransferStarted(request) => Some(request),
                            _ => None,
                        })
                        .collect::<Vec<_>>();
                    assert_eq!(
                        requests,
                        vec![ModemTransferRequest::new(protocol, direction)],
                        "split {split}"
                    );
                }
            }
        }
    }

    #[test]
    fn uppercase_c_false_positive_does_not_swallow_later_output() {
        let mut consumer = ModemConsumer::new();
        assert_eq!(
            consumer.process_server_output(b"C"),
            vec![ModemConsumerEvent::WriteTerminal(b"C".to_vec())]
        );
        assert_eq!(
            consumer.process_server_output(b"ontinued\r\n"),
            vec![ModemConsumerEvent::WriteTerminal(b"ontinued\r\n".to_vec())]
        );
        assert!(consumer.active_transfer().is_none());
    }

    #[test]
    fn finish_returns_prompt_bytes_after_protocol_completion() {
        let mut consumer = ModemConsumer::new();
        let header = encode_hex_header(ZFrameType::ZrqInit, position_header(0), true);
        let events = consumer.process_server_output(&header);
        assert!(matches!(
            events.last(),
            Some(ModemConsumerEvent::TransferStarted(_))
        ));

        consumer.process_server_output(b"OO\r\n$ ");

        let mut transfer = consumer
            .active_transfer()
            .cloned()
            .expect("active transfer");
        for expected in header {
            assert_eq!(
                transfer.read_byte(Duration::from_millis(1)).unwrap(),
                expected
            );
        }
        assert_eq!(transfer.read_byte(Duration::from_millis(1)).unwrap(), b'O');
        assert_eq!(transfer.read_byte(Duration::from_millis(1)).unwrap(), b'O');
        assert_eq!(consumer.finish_transfer(), b"\r\n$ ");
    }

    #[test]
    fn interrupt_keeps_protocol_cancellation_available_to_the_transport() {
        let mut consumer = ModemConsumer::new();
        let transfer = consumer
            .start_manual_transfer(ModemTransferRequest::new(
                DetectedModemProtocol::Zmodem,
                ModemTransferDirection::Upload,
            ))
            .expect("manual transfer");
        let mut producer = transfer;
        producer.write_all(b"stale-frame").unwrap();

        consumer.interrupt_transfer();

        let transport_transfer = consumer
            .active_transfer_input()
            .expect("stopped transfer remains attached");
        let cancellation = transport_transfer
            .take_server_write()
            .expect("protocol cancellation");
        assert_eq!(cancellation, ZMODEM_CANCEL_BYTES);
        transport_transfer.complete_server_write(cancellation.len());
        assert!(transport_transfer.server_writes_drained());
        assert!(consumer.finish_transfer().is_empty());
        assert!(consumer.active_transfer().is_none());
    }

    fn terminal_bytes(events: &[ModemConsumerEvent]) -> Vec<u8> {
        events
            .iter()
            .filter_map(|event| match event {
                ModemConsumerEvent::WriteTerminal(bytes) => Some(bytes.as_slice()),
                _ => None,
            })
            .flatten()
            .copied()
            .collect()
    }
}
