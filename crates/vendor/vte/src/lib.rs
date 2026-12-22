//! Parser for implementing virtual terminal emulators
//!
//! [`Parser`] is implemented according to [Paul Williams' ANSI parser state
//! machine]. The state machine doesn't assign meaning to the parsed data and is
//! thus not itself sufficient for writing a terminal emulator. Instead, it is
//! expected that an implementation of [`Perform`] is provided which does
//! something useful with the parsed data. The [`Parser`] handles the book
//! keeping, and the [`Perform`] gets to simply handle actions.
//!
//! # Examples
//!
//! For an example of using the [`Parser`] please see the examples folder. The
//! example included there simply logs all the actions [`Perform`] does. One
//! quick way to see it in action is to pipe `printf` into it
//!
//! ```sh
//! printf '\x1b[31mExample' | cargo run --example parselog
//! ```
//!
//! # Differences from original state machine description
//!
//! * UTF-8 Support for Input
//! * OSC Strings can be terminated by 0x07
//! * Only supports 7-bit codes
//!
//! [`Parser`]: struct.Parser.html
//! [`Perform`]: trait.Perform.html
//! [Paul Williams' ANSI parser state machine]: https://vt100.net/emu/dec_ansi_parser
#![deny(clippy::all, clippy::if_not_else, clippy::enum_glob_use)]
#![cfg_attr(not(feature = "std"), no_std)]

use core::mem::MaybeUninit;
use core::str;

use arrayvec::ArrayVec;

mod params;
mod scan;

pub use params::{Params, ParamsIter};

const MAX_INTERMEDIATES: usize = 2;
const MAX_OSC_PARAMS: usize = 16;
const MAX_OSC_RAW: usize = 1024;
/// Keep normal title and hyperlink capacity, but release exceptional transfers.
#[cfg(feature = "std")]
const OSC_RETAIN_LIMIT: usize = 64 * 1024;
/// Limit borrowed line indexes without retaining a per-session allocation.
pub const LINE_BATCH_LIMIT: usize = 256;
const MIN_BATCH_TEXT_BYTES: usize = 4;
const MIN_BATCH_LINES_BYTES: usize = 128;

// The high bits make the two range tests independent in each byte lane.
// Non-ASCII words are rejected before the additions, so no lane can carry into its neighbor.
#[inline]
fn printable_ascii_prefix(bytes: &[u8]) -> usize {
    const HIGH: u64 = 0x8080_8080_8080_8080;
    const BELOW_SPACE: u64 = 0x6060_6060_6060_6060;
    const DEL: u64 = 0x0101_0101_0101_0101;

    let mut offset = scan::prefix::<{ scan::ASCII }>(bytes);
    if offset == bytes.len() || !matches!(bytes[offset], b' '..=b'~') {
        return offset;
    }
    let mut words = bytes[offset..].chunks_exact(8);
    for chunk in &mut words {
        let word = u64::from_ne_bytes(chunk.try_into().unwrap());
        if (word & HIGH) != 0
            || (word.wrapping_add(BELOW_SPACE) & HIGH) != HIGH
            || (word.wrapping_add(DEL) & HIGH) != 0
        {
            return offset
                + chunk.iter().copied().take_while(|&byte| matches!(byte, b' '..=b'~')).count();
        }
        offset += 8;
    }
    offset
        + words.remainder().iter().copied().take_while(|&byte| matches!(byte, b' '..=b'~')).count()
}

// Keep the last field pending: a split sequence, fourth digit, non-SGR or
// overflow must resume with exactly the normal CSI parameter state.
#[inline]
fn short_fields(bytes: &[u8], params: &mut Params) -> (usize, u16) {
    let mut param = 0;
    let mut digits = 0;
    for (i, &byte) in bytes.iter().enumerate() {
        match byte {
            b'0'..=b'9' if digits < 3 => {
                param = param * 10 + u16::from(byte - b'0');
                digits += 1;
            },
            b';' | b':' => {
                if byte == b';' {
                    params.push(param);
                } else {
                    params.extend(param);
                }
                param = 0;
                digits = 0;
                if params.is_full() {
                    return (i + 1, 0);
                }
            },
            _ => return (i, param),
        }
    }
    (bytes.len(), param)
}

/// Speculative cursor over printable ASCII, SGR parameters and CRLF only.
/// Commit a copy only at a record boundary; the parser retains all other bytes.
#[derive(Clone, Copy)]
pub struct SgrLines<'a> {
    bytes: &'a [u8],
    prefix: usize,
}

impl<'a> SgrLines<'a> {
    #[inline]
    fn dispatch<P: Perform>(performer: &mut P, bytes: &'a [u8], prefix: usize) -> usize {
        let mut lines = Self { bytes, prefix };
        performer.print_sgr_lines(&mut lines);
        bytes.len() - lines.bytes.len()
    }

    /// Borrow a printable span, reusing a previously scanned prefix.
    #[inline]
    pub fn take_ascii(&mut self) -> &'a str {
        let n = if self.prefix == 0 {
            printable_ascii_prefix(self.bytes)
        } else {
            core::mem::take(&mut self.prefix)
        };
        let (text, rest) = self.bytes.split_at(n);
        self.bytes = rest;
        // SAFETY: Both lengths come from printable_ascii_prefix.
        unsafe { str::from_utf8_unchecked(text) }
    }

    /// Reject partial controls and leave extended parameter handling to the parser.
    #[inline]
    pub fn take_sgr(&mut self, params: &mut Params) -> bool {
        let Some(bytes) = self.bytes.strip_prefix(b"\x1b[") else { return false };
        params.clear();
        let (used, last) = short_fields(bytes, params);
        if params.is_full() || bytes.get(used) != Some(&b'm') {
            return false;
        }
        params.push(last);
        self.bytes = &bytes[used + 1..];
        true
    }

    #[inline]
    pub fn take_crlf(&mut self) -> bool {
        let Some(rest) = self.bytes.strip_prefix(b"\r\n") else { return false };
        self.bytes = rest;
        true
    }
}

enum GroundProbe {
    Consumed(usize),
    PrintablePrefix(usize),
}

// Both offsets describe a proven ASCII prefix: complete records through
// 'end', then printable bytes of the next record through 'scanned'.
#[derive(Default)]
struct AsciiRun {
    ends: ArrayVec<usize, LINE_BATCH_LIMIT>,
    max_len: usize,
    end: usize,
    scanned: usize,
}

impl AsciiRun {
    #[inline]
    fn scan(bytes: &[u8]) -> Self {
        Self::after_prefix(bytes, printable_ascii_prefix(bytes))
    }

    #[inline]
    fn after_prefix(bytes: &[u8], first: usize) -> Self {
        let mut run = Self { scanned: first, ..Self::default() };
        while bytes[run.scanned..].starts_with(b"\r\n") {
            run.max_len = run.max_len.max(run.scanned - run.end);
            run.scanned += 2;
            run.end = run.scanned;
            run.ends.push(run.end);
            if run.ends.is_full() {
                break;
            }
            run.scanned += printable_ascii_prefix(&bytes[run.end..]);
        }
        run
    }
}

/// Counts leading bytes of a valid UTF-8 slice that contain no C0 (`0x00..=0x1f`),
/// DEL (`0x7f`), or C1 (`[0xC2, 0x80..=0x9F]`) control sequences.
#[inline]
fn printable_utf8_prefix(bytes: &[u8]) -> usize {
    const HIGH: u64 = 0x8080_8080_8080_8080;
    const LOW_MASK: u64 = 0x7f7f_7f7f_7f7f_7f7f;
    const BELOW_SPACE: u64 = 0x6060_6060_6060_6060;
    const ONES: u64 = 0x0101_0101_0101_0101;
    const DEL_MASK: u64 = 0x7f7f_7f7f_7f7f_7f7f;
    const C2_MASK: u64 = 0xc2c2_c2c2_c2c2_c2c2;

    let mut offset = scan::prefix::<{ scan::UTF8 }>(bytes);
    while offset + 8 <= bytes.len() {
        let word = u64::from_ne_bytes(bytes[offset..offset + 8].try_into().unwrap());
        let has_c0 = (((word & LOW_MASK).wrapping_add(BELOW_SPACE) | word) & HIGH) != HIGH;
        let x_del = word ^ DEL_MASK;
        let has_del = (x_del.wrapping_sub(ONES) & !x_del & HIGH) != 0;
        let x_c2 = word ^ C2_MASK;
        let has_c2 = (x_c2.wrapping_sub(ONES) & !x_c2 & HIGH) != 0;
        if has_c0 || has_del || has_c2 {
            break;
        }
        offset += 8;
    }

    while offset < bytes.len() {
        let byte = bytes[offset];
        if byte < 0x20 || byte == 0x7f {
            break;
        }
        if byte == 0xc2 && matches!(bytes.get(offset + 1), Some(0x80..=0x9f)) {
            break;
        }
        offset += 1;
    }
    offset
}

// OSC accepts high bytes and DEL as data. Only C0 and parameter separators
// require the scalar transition, including at the end of a partial packet.
#[inline]
fn osc_prefix(bytes: &[u8]) -> usize {
    let i = scan::prefix::<{ scan::OSC }>(bytes);
    i + bytes[i..].iter().take_while(|&&b| b >= 0x20 && b != b';').count()
}

/// Parser for raw _VTE_ protocol which delegates actions to a [`Perform`]
///
/// [`Perform`]: trait.Perform.html
///
/// Generic over the value for the size of the raw Operating System Command
/// buffer. Only used when the `std` feature is not enabled.
#[derive(Default)]
pub struct Parser<const OSC_RAW_BUF_SIZE: usize = MAX_OSC_RAW> {
    state: State,
    intermediates: [u8; MAX_INTERMEDIATES],
    intermediate_idx: usize,
    params: Params,
    param: u16,
    #[cfg(not(feature = "std"))]
    osc_raw: ArrayVec<u8, OSC_RAW_BUF_SIZE>,
    #[cfg(feature = "std")]
    osc_raw: Vec<u8>,
    osc_params: [(usize, usize); MAX_OSC_PARAMS],
    osc_num_params: usize,
    ignoring: bool,
    partial_utf8: [u8; 4],
    partial_utf8_len: usize,
}

impl Parser {
    /// A transport can splice streams only between complete controls and UTF-8 scalars.
    pub fn at_boundary(&self) -> bool {
        matches!(self.state, State::Ground) && self.partial_utf8_len == 0
    }

    /// Dispatch a complete, already framed OSC without rebuilding its raw buffer.
    /// Stateful controls and interrupted UTF-8 must instead consume the original wire bytes.
    #[cfg(feature = "std")]
    #[inline]
    pub fn try_dispatch_osc<P: Perform>(
        &mut self,
        performer: &mut P,
        payload: &[u8],
        bell: bool,
    ) -> bool {
        if !self.at_boundary() {
            return false;
        }
        let mut fields = ArrayVec::<&[u8], MAX_OSC_PARAMS>::new();
        let mut start = 0;
        loop {
            let end = start + osc_prefix(&payload[start..]);
            match payload.get(end) {
                None => break,
                Some(b';') => {
                    if !fields.is_full() {
                        fields.push(&payload[start..end]);
                    }
                    start = end + 1;
                },
                Some(_) => return false,
            }
        }
        if !fields.is_full() {
            fields.push(&payload[start..]);
        }
        performer.osc_dispatch(&fields, bell);
        true
    }

    /// Create a new Parser
    pub fn new() -> Parser {
        Default::default()
    }
}

impl<const OSC_RAW_BUF_SIZE: usize> Parser<OSC_RAW_BUF_SIZE> {
    /// Create a new Parser with a custom size for the Operating System Command
    /// buffer.
    ///
    /// Call with a const-generic param on `Parser`, like:
    ///
    /// ```rust
    /// let mut p = vte::Parser::<64>::new_with_size();
    /// ```
    #[cfg(not(feature = "std"))]
    pub fn new_with_size() -> Parser<OSC_RAW_BUF_SIZE> {
        Default::default()
    }

    #[inline]
    fn params(&self) -> &Params {
        &self.params
    }

    #[inline]
    fn intermediates(&self) -> &[u8] {
        &self.intermediates[..self.intermediate_idx]
    }

    /// Advance the parser state.
    ///
    /// Requires a [`Perform`] implementation to handle the triggered actions.
    ///
    /// [`Perform`]: trait.Perform.html
    #[inline]
    pub fn advance<P: Perform>(&mut self, performer: &mut P, bytes: &[u8]) {
        let mut i = 0;

        // Handle partial codepoints from previous calls to `advance`.
        if self.partial_utf8_len != 0 {
            i += self.advance_partial_utf8(performer, bytes);
        }

        while i != bytes.len() {
            match self.state {
                State::Ground => i += self.advance_ground::<P, false>(performer, &bytes[i..]),
                State::CsiParam => i += self.advance_csi_params::<P, false>(performer, &bytes[i..]),
                State::OscString => i += self.advance_osc_bytes::<P, false>(performer, &bytes[i..]),
                _ => {
                    // Inlining it results in worse codegen.
                    let byte = bytes[i];
                    self.change_state(performer, byte);
                    i += 1;
                },
            }
        }
    }

    /// Partially advance the parser state.
    ///
    /// This is equivalent to [`Self::advance`], but stops when
    /// [`Perform::terminated`] is true after reading a byte.
    ///
    /// Returns the number of bytes read before termination. Consumers which
    /// stop only on escape sequences may opt into batched Ground callbacks.
    #[inline]
    #[must_use = "Returned value should be used to processs the remaining bytes"]
    pub fn advance_until_terminated<P: Perform>(
        &mut self,
        performer: &mut P,
        bytes: &[u8],
    ) -> usize {
        if performer.can_terminate_in_ground() {
            self.advance_until_stop::<P, true>(performer, bytes, None)
        } else {
            self.advance_until_stop::<P, false>(performer, bytes, None)
        }
    }

    /// Advance a validated span, returning the exact number of bytes consumed.
    /// Only consumers that cannot stop inside Ground may batch printable text.
    /// Derive bytes and scalar boundaries from the same slice.
    #[inline]
    #[must_use = "Process the remaining input after the terminating control"]
    pub fn advance_utf8_until_terminated<P: Perform>(
        &mut self,
        performer: &mut P,
        text: &str,
    ) -> usize {
        if performer.can_terminate_in_ground() {
            self.advance_until_stop::<P, true>(performer, text.as_bytes(), None)
        } else {
            self.advance_until_stop::<P, false>(performer, text.as_bytes(), Some(text))
        }
    }

    #[inline]
    fn advance_until_stop<P: Perform, const STOP_IN_GROUND: bool>(
        &mut self,
        performer: &mut P,
        bytes: &[u8],
        validated: Option<&str>,
    ) -> usize {
        let mut i = 0;

        // Handle partial codepoints from previous calls to `advance`.
        if self.partial_utf8_len != 0 && !performer.terminated() {
            i += self.advance_partial_utf8(performer, bytes);
        }

        while i != bytes.len() && !performer.terminated() {
            match self.state {
                State::Ground => {
                    // Byte-oriented controls can end inside a scalar. Only
                    // resume the validated path on a real character boundary.
                    if let Some(text) = validated.and_then(|s| s.get(i..)) {
                        i += self.advance_valid_ground(performer, text);
                    } else {
                        i += self.advance_ground::<P, STOP_IN_GROUND>(performer, &bytes[i..]);
                    }
                },
                State::CsiParam => i += self.advance_csi_params::<P, true>(performer, &bytes[i..]),
                State::OscString => i += self.advance_osc_bytes::<P, true>(performer, &bytes[i..]),
                _ => {
                    // Inlining it results in worse codegen.
                    let byte = bytes[i];
                    self.change_state(performer, byte);
                    i += 1;
                },
            }
        }

        i
    }

    #[inline(always)]
    fn change_state<P: Perform>(&mut self, performer: &mut P, byte: u8) {
        match self.state {
            State::CsiEntry => self.advance_csi_entry(performer, byte),
            State::CsiIgnore => self.advance_csi_ignore(performer, byte),
            State::CsiIntermediate => self.advance_csi_intermediate(performer, byte),
            State::CsiParam => self.advance_csi_param(performer, byte),
            State::DcsEntry => self.advance_dcs_entry(performer, byte),
            State::DcsIgnore => self.anywhere(performer, byte),
            State::DcsIntermediate => self.advance_dcs_intermediate(performer, byte),
            State::DcsParam => self.advance_dcs_param(performer, byte),
            State::DcsPassthrough => self.advance_dcs_passthrough(performer, byte),
            State::Escape => self.advance_esc(performer, byte),
            State::EscapeIntermediate => self.advance_esc_intermediate(performer, byte),
            State::OscString => self.advance_osc_string(performer, byte),
            State::SosPmApcString => self.anywhere(performer, byte),
            State::Ground => unreachable!(),
        }
    }

    #[inline(always)]
    fn advance_csi_entry<P: Perform>(&mut self, performer: &mut P, byte: u8) {
        match byte {
            0x00..=0x17 | 0x19 | 0x1C..=0x1F => performer.execute(byte),
            0x20..=0x2F => {
                self.action_collect(byte);
                self.state = State::CsiIntermediate
            },
            0x30..=0x39 => {
                self.action_paramnext(byte);
                self.state = State::CsiParam
            },
            0x3A => {
                self.action_subparam();
                self.state = State::CsiParam
            },
            0x3B => {
                self.action_param();
                self.state = State::CsiParam
            },
            0x3C..=0x3F => {
                self.action_collect(byte);
                self.state = State::CsiParam
            },
            0x40..=0x7E => self.action_csi_dispatch(performer, byte),
            _ => self.anywhere(performer, byte),
        }
    }

    #[inline(always)]
    fn advance_csi_ignore<P: Perform>(&mut self, performer: &mut P, byte: u8) {
        match byte {
            0x00..=0x17 | 0x19 | 0x1C..=0x1F => performer.execute(byte),
            0x20..=0x3F => (),
            0x40..=0x7E => self.state = State::Ground,
            0x7F => (),
            _ => self.anywhere(performer, byte),
        }
    }

    #[inline(always)]
    fn advance_csi_intermediate<P: Perform>(&mut self, performer: &mut P, byte: u8) {
        match byte {
            0x00..=0x17 | 0x19 | 0x1C..=0x1F => performer.execute(byte),
            0x20..=0x2F => self.action_collect(byte),
            0x30..=0x3F => self.state = State::CsiIgnore,
            0x40..=0x7E => self.action_csi_dispatch(performer, byte),
            _ => self.anywhere(performer, byte),
        }
    }

    /// Consume parameters without redispatching the parser state for every digit.
    fn advance_csi_params<P: Perform, const CHECK_TERMINATION: bool>(
        &mut self,
        performer: &mut P,
        bytes: &[u8],
    ) -> usize {
        let mut param = self.param;
        for (index, &byte) in bytes.iter().enumerate() {
            if CHECK_TERMINATION && index > 0 && performer.terminated() {
                self.param = param;
                return index;
            }
            match byte {
                b'0'..=b'9' => {
                    if self.params.is_full() {
                        self.ignoring = true;
                    } else {
                        param = param
                            .saturating_mul(10)
                            .saturating_add((byte - b'0') as u16);
                    }
                }
                b';' | b':' => {
                    if self.params.is_full() {
                        self.ignoring = true;
                    } else {
                        if byte == b':' {
                            self.params.extend(param);
                        } else {
                            self.params.push(param);
                        }
                        param = 0;
                    }
                }
                _ => {
                    // Dispatch at most one callback before returning so synchronized-output
                    // termination and in-band controls keep their original byte boundary.
                    self.param = param;
                    self.advance_csi_param(performer, byte);
                    return index + 1;
                }
            }
        }
        self.param = param;
        bytes.len()
    }

    #[inline(always)]
    fn advance_csi_param<P: Perform>(&mut self, performer: &mut P, byte: u8) {
        match byte {
            0x00..=0x17 | 0x19 | 0x1C..=0x1F => performer.execute(byte),
            0x20..=0x2F => {
                self.action_collect(byte);
                self.state = State::CsiIntermediate
            },
            0x30..=0x39 => self.action_paramnext(byte),
            0x3A => self.action_subparam(),
            0x3B => self.action_param(),
            0x3C..=0x3F => self.state = State::CsiIgnore,
            0x40..=0x7E => self.action_csi_dispatch(performer, byte),
            0x7F => (),
            _ => self.anywhere(performer, byte),
        }
    }

    #[inline(always)]
    fn advance_dcs_entry<P: Perform>(&mut self, performer: &mut P, byte: u8) {
        match byte {
            0x00..=0x17 | 0x19 | 0x1C..=0x1F => (),
            0x20..=0x2F => {
                self.action_collect(byte);
                self.state = State::DcsIntermediate
            },
            0x30..=0x39 => {
                self.action_paramnext(byte);
                self.state = State::DcsParam
            },
            0x3A => {
                self.action_subparam();
                self.state = State::DcsParam
            },
            0x3B => {
                self.action_param();
                self.state = State::DcsParam
            },
            0x3C..=0x3F => {
                self.action_collect(byte);
                self.state = State::DcsParam
            },
            0x40..=0x7E => self.action_hook(performer, byte),
            0x7F => (),
            _ => self.anywhere(performer, byte),
        }
    }

    #[inline(always)]
    fn advance_dcs_intermediate<P: Perform>(&mut self, performer: &mut P, byte: u8) {
        match byte {
            0x00..=0x17 | 0x19 | 0x1C..=0x1F => (),
            0x20..=0x2F => self.action_collect(byte),
            0x30..=0x3F => self.state = State::DcsIgnore,
            0x40..=0x7E => self.action_hook(performer, byte),
            0x7F => (),
            _ => self.anywhere(performer, byte),
        }
    }

    #[inline(always)]
    fn advance_dcs_param<P: Perform>(&mut self, performer: &mut P, byte: u8) {
        match byte {
            0x00..=0x17 | 0x19 | 0x1C..=0x1F => (),
            0x20..=0x2F => {
                self.action_collect(byte);
                self.state = State::DcsIntermediate
            },
            0x30..=0x39 => self.action_paramnext(byte),
            0x3A => self.action_subparam(),
            0x3B => self.action_param(),
            0x3C..=0x3F => self.state = State::DcsIgnore,
            0x40..=0x7E => self.action_hook(performer, byte),
            0x7F => (),
            _ => self.anywhere(performer, byte),
        }
    }

    #[inline(always)]
    fn advance_dcs_passthrough<P: Perform>(&mut self, performer: &mut P, byte: u8) {
        match byte {
            0x00..=0x17 | 0x19 | 0x1C..=0x7E => performer.put(byte),
            0x18 | 0x1A => {
                performer.unhook();
                performer.execute(byte);
                self.state = State::Ground
            },
            0x1B => {
                performer.unhook();
                self.reset_params();
                self.state = State::Escape
            },
            0x7F => (),
            0x9C => {
                performer.unhook();
                self.state = State::Ground
            },
            _ => (),
        }
    }

    #[inline(always)]
    fn advance_esc<P: Perform>(&mut self, performer: &mut P, byte: u8) {
        match byte {
            0x00..=0x17 | 0x19 | 0x1C..=0x1F => performer.execute(byte),
            0x20..=0x2F => {
                self.action_collect(byte);
                self.state = State::EscapeIntermediate
            },
            0x30..=0x4F => {
                performer.esc_dispatch(self.intermediates(), self.ignoring, byte);
                self.state = State::Ground
            },
            0x50 => {
                self.reset_params();
                self.state = State::DcsEntry
            },
            0x51..=0x57 => {
                performer.esc_dispatch(self.intermediates(), self.ignoring, byte);
                self.state = State::Ground
            },
            0x58 => self.state = State::SosPmApcString,
            0x59..=0x5A => {
                performer.esc_dispatch(self.intermediates(), self.ignoring, byte);
                self.state = State::Ground
            },
            0x5B => {
                self.reset_params();
                self.state = State::CsiEntry
            },
            0x5C => {
                performer.esc_dispatch(self.intermediates(), self.ignoring, byte);
                self.state = State::Ground
            },
            0x5D => {
                self.osc_raw.clear();
                self.osc_num_params = 0;
                self.state = State::OscString
            },
            0x5E..=0x5F => self.state = State::SosPmApcString,
            0x60..=0x7E => {
                performer.esc_dispatch(self.intermediates(), self.ignoring, byte);
                self.state = State::Ground
            },
            // Anywhere.
            0x18 | 0x1A => {
                performer.execute(byte);
                self.state = State::Ground
            },
            0x1B => (),
            _ => (),
        }
    }

    #[inline(always)]
    fn advance_esc_intermediate<P: Perform>(&mut self, performer: &mut P, byte: u8) {
        match byte {
            0x00..=0x17 | 0x19 | 0x1C..=0x1F => performer.execute(byte),
            0x20..=0x2F => self.action_collect(byte),
            0x30..=0x7E => {
                performer.esc_dispatch(self.intermediates(), self.ignoring, byte);
                self.state = State::Ground
            },
            0x7F => (),
            _ => self.anywhere(performer, byte),
        }
    }

    fn advance_osc_bytes<P: Perform, const CHECK_TERMINATED: bool>(
        &mut self,
        performer: &mut P,
        bytes: &[u8],
    ) -> usize {
        let len = osc_prefix(bytes);
        if CHECK_TERMINATED && performer.can_terminate_in_osc() {
            // Preserve the per-byte termination contract of external consumers.
            for i in 1..=len.min(bytes.len() - 1) {
                if performer.terminated() {
                    self.osc_extend(&bytes[..i]);
                    return i;
                }
            }
        }
        self.osc_extend(&bytes[..len]);
        if let Some(&byte) = bytes.get(len) {
            self.advance_osc_string(performer, byte);
            len + 1
        } else {
            len
        }
    }

    #[inline]
    fn osc_extend(&mut self, bytes: &[u8]) {
        #[cfg(feature = "std")]
        self.osc_raw.extend_from_slice(bytes);
        #[cfg(not(feature = "std"))]
        {
            let retained = bytes.len().min(OSC_RAW_BUF_SIZE - self.osc_raw.len());
            self.osc_raw
                .try_extend_from_slice(&bytes[..retained])
                .unwrap();
        }
    }

    #[inline(always)]
    fn advance_osc_string<P: Perform>(&mut self, performer: &mut P, byte: u8) {
        match byte {
            0x00..=0x06 | 0x08..=0x17 | 0x19 | 0x1C..=0x1F => (),
            0x07 => {
                self.osc_end(performer, byte);
                self.state = State::Ground
            },
            0x18 | 0x1A => {
                self.osc_end(performer, byte);
                performer.execute(byte);
                self.state = State::Ground
            },
            0x1B => {
                self.osc_end(performer, byte);
                self.reset_params();
                self.state = State::Escape
            },
            0x3B => {
                #[cfg(not(feature = "std"))]
                {
                    if self.osc_raw.is_full() {
                        return;
                    }
                }
                self.action_osc_put_param()
            },
            _ => self.action_osc_put(byte),
        }
    }

    #[inline(always)]
    fn anywhere<P: Perform>(&mut self, performer: &mut P, byte: u8) {
        match byte {
            0x18 | 0x1A => {
                performer.execute(byte);
                self.state = State::Ground
            },
            0x1B => {
                self.reset_params();
                self.state = State::Escape
            },
            _ => (),
        }
    }

    #[inline]
    fn action_csi_dispatch<P: Perform>(&mut self, performer: &mut P, byte: u8) {
        if self.params.is_full() {
            self.ignoring = true;
        } else {
            self.params.push(self.param);
        }
        performer.csi_dispatch(self.params(), self.intermediates(), self.ignoring, byte as char);

        self.state = State::Ground
    }

    #[inline]
    fn action_hook<P: Perform>(&mut self, performer: &mut P, byte: u8) {
        if self.params.is_full() {
            self.ignoring = true;
        } else {
            self.params.push(self.param);
        }
        performer.hook(self.params(), self.intermediates(), self.ignoring, byte as char);
        self.state = State::DcsPassthrough;
    }

    #[inline]
    fn action_collect(&mut self, byte: u8) {
        if self.intermediate_idx == MAX_INTERMEDIATES {
            self.ignoring = true;
        } else {
            self.intermediates[self.intermediate_idx] = byte;
            self.intermediate_idx += 1;
        }
    }

    /// Advance to the next subparameter.
    #[inline]
    fn action_subparam(&mut self) {
        if self.params.is_full() {
            self.ignoring = true;
        } else {
            self.params.extend(self.param);
            self.param = 0;
        }
    }

    /// Advance to the next parameter.
    #[inline]
    fn action_param(&mut self) {
        if self.params.is_full() {
            self.ignoring = true;
        } else {
            self.params.push(self.param);
            self.param = 0;
        }
    }

    /// Advance inside the parameter without terminating it.
    #[inline]
    fn action_paramnext(&mut self, byte: u8) {
        if self.params.is_full() {
            self.ignoring = true;
        } else {
            // Continue collecting bytes into param.
            self.param = self.param.saturating_mul(10);
            self.param = self.param.saturating_add((byte - b'0') as u16);
        }
    }

    /// Add OSC param separator.
    #[inline]
    fn action_osc_put_param(&mut self) {
        let idx = self.osc_raw.len();

        let param_idx = self.osc_num_params;
        match param_idx {
            // First param is special - 0 to current byte index.
            0 => self.osc_params[param_idx] = (0, idx),

            // Only process up to MAX_OSC_PARAMS.
            MAX_OSC_PARAMS => return,

            // All other params depend on previous indexing.
            _ => {
                let prev = self.osc_params[param_idx - 1];
                let begin = prev.1;
                self.osc_params[param_idx] = (begin, idx);
            },
        }

        self.osc_num_params += 1;
    }

    #[inline(always)]
    fn action_osc_put(&mut self, byte: u8) {
        #[cfg(not(feature = "std"))]
        {
            if self.osc_raw.is_full() {
                return;
            }
        }
        self.osc_raw.push(byte);
    }

    fn osc_end<P: Perform>(&mut self, performer: &mut P, byte: u8) {
        self.action_osc_put_param();
        self.osc_dispatch(performer, byte);
        self.osc_raw.clear();
        #[cfg(feature = "std")]
        if self.osc_raw.capacity() > OSC_RETAIN_LIMIT {
            self.osc_raw = Vec::new();
        }
        self.osc_num_params = 0;
    }

    /// Reset escape sequence parameters and intermediates.
    #[inline]
    fn reset_params(&mut self) {
        self.intermediate_idx = 0;
        self.ignoring = false;
        self.param = 0;

        self.params.clear();
    }

    /// Separate method for osc_dispatch that borrows self as read-only
    ///
    /// The aliasing is needed here for multiple slices into self.osc_raw
    #[inline]
    fn osc_dispatch<P: Perform>(&self, performer: &mut P, byte: u8) {
        let mut slices: [MaybeUninit<&[u8]>; MAX_OSC_PARAMS] =
            unsafe { MaybeUninit::uninit().assume_init() };

        for (i, slice) in slices.iter_mut().enumerate().take(self.osc_num_params) {
            let indices = self.osc_params[i];
            *slice = MaybeUninit::new(&self.osc_raw[indices.0..indices.1]);
        }

        unsafe {
            let num_params = self.osc_num_params;
            let params = &slices[..num_params] as *const [MaybeUninit<&[u8]>] as *const [&[u8]];
            performer.osc_dispatch(&*params, byte == 0x07);
        }
    }

    #[inline]
    fn enter_escape_from_ground<P: Perform>(
        &mut self,
        performer: &mut P,
        bytes: &[u8],
        esc_pos: usize,
    ) -> usize {
        self.reset_params();
        if bytes.get(esc_pos + 1) == Some(&b'[') {
            let (used, param) = short_fields(&bytes[esc_pos + 2..], &mut self.params);
            let pos = esc_pos + 2 + used;
            self.param = param;
            if bytes.get(pos) == Some(&b'm') && !self.params.is_full() {
                self.action_csi_dispatch(performer, b'm');
                let rest = &bytes[pos + 1..];
                if rest.len() >= MIN_BATCH_LINES_BYTES && !performer.terminated() {
                    return pos + 1 + SgrLines::dispatch(performer, rest, 0);
                }
                return pos + 1;
            }
            self.state = if used == 0 { State::CsiEntry } else { State::CsiParam };
            pos
        } else {
            self.state = State::Escape;
            esc_pos + 1
        }
    }

    // An escape or the end of the packet after a single printable span
    // (with an optional CRLF) needs no multi-line index. On a miss, hand
    // the proven prefix to the line scanner rather than starting over.
    #[inline]
    fn probe_record<P: Perform>(&mut self, performer: &mut P, bytes: &[u8]) -> GroundProbe {
        let n = printable_ascii_prefix(bytes);
        let used = if bytes[n..].starts_with(b"\r\n") { n + 2 } else { n };
        if !matches!(bytes.get(used), None | Some(0x1b)) {
            return GroundProbe::PrintablePrefix(n);
        }
        if n != 0 && n == used && bytes[n..].starts_with(b"\x1b[") {
            let consumed = SgrLines::dispatch(performer, bytes, n);
            if consumed != 0 {
                return GroundProbe::Consumed(consumed);
            }
        }
        if n != 0 {
            // SAFETY: the printable scanner accepts only bytes in 0x20..=0x7e.
            let text = unsafe { str::from_utf8_unchecked(&bytes[..n]) };
            Self::dispatch_printable_text(performer, text, true);
        }
        if used > n {
            performer.execute(b'\r');
            performer.execute(b'\n');
        }
        GroundProbe::Consumed(if used == bytes.len() {
            used
        } else {
            self.enter_escape_from_ground(performer, bytes, used)
        })
    }

    // For validated text the printable scan itself finds ESC. Do not search
    // for a boundary first and then scan the same bytes to classify them.
    #[inline]
    fn advance_valid_ground<P: Perform>(&mut self, performer: &mut P, text: &str) -> usize {
        let bytes = text.as_bytes();
        let used = if bytes[0] == 0x1b {
            0
        } else if bytes.len() >= MIN_BATCH_LINES_BYTES {
            match self.probe_record(performer, bytes) {
                GroundProbe::Consumed(used) => return used,
                GroundProbe::PrintablePrefix(n) => {
                    Self::dispatch_line_run(performer, text, AsciiRun::after_prefix(bytes, n))
                },
            }
        } else {
            Self::ground_dispatch::<P, true>(performer, text)
        };
        if bytes.get(used) == Some(&0x1b) {
            self.enter_escape_from_ground(performer, bytes, used)
        } else {
            used
        }
    }

    /// Advance the parser state from ground.
    ///
    /// The ground state is handled separately since it can only be left using
    /// the escape character (`\x1b`). This allows more efficient parsing by
    /// using SIMD search with [`memchr`].
    #[inline]
    fn advance_ground<P: Perform, const STOP_IN_GROUND: bool>(
        &mut self,
        performer: &mut P,
        bytes: &[u8],
    ) -> usize {
        let num_bytes = bytes.len();
        if bytes[0] == 0x1b {
            return self.enter_escape_from_ground(performer, bytes, 0);
        }

        let prefix = if STOP_IN_GROUND {
            0
        } else {
            match self.probe_record(performer, bytes) {
                GroundProbe::Consumed(used) => return used,
                GroundProbe::PrintablePrefix(n) => n,
            }
        };

        let mut plain_chars = num_bytes;
        let mut offset = 0;
        // Keep the ESC boundary even across malformed input. Restarting the
        // escape search after each rejected byte is quadratic on binary data.
        while offset < plain_chars {
            let span = &bytes[offset..plain_chars];
            let ascii = if STOP_IN_GROUND {
                AsciiRun::default()
            } else if offset == 0 {
                AsciiRun::after_prefix(span, prefix)
            } else {
                AsciiRun::scan(span)
            };
            // The printable scan already found ESC or proved the prefix free of
            // it. Only search an unclassified suffix, once per malformed span.
            if offset == 0 && ascii.scanned < num_bytes {
                let i = ascii.scanned;
                if bytes[i] == 0x1b {
                    plain_chars = i;
                } else if ascii.ends.is_full() {
                    // SAFETY: the entire indexed prefix consists of ASCII and CRLF.
                    let text = unsafe { str::from_utf8_unchecked(&bytes[..i]) };
                    performer.print_indexed_lines(text, &ascii.ends, Some(ascii.max_len));
                    return i;
                } else {
                    plain_chars = memchr::memchr(0x1b, &bytes[i..]).map_or(num_bytes, |n| i + n);
                }
            }
            let span = &bytes[offset..plain_chars];
            let error = if ascii.scanned == span.len() {
                None
            } else {
                simdutf8::compat::from_utf8(&span[ascii.scanned..]).err()
            };
            let valid = error.map_or(span.len(), |e| ascii.scanned + e.valid_up_to());
            // SAFETY: scan accepts only printable ASCII and CRLF; the rest
            // through 'valid' was checked by from_utf8 above.
            let text = unsafe { str::from_utf8_unchecked(&span[..valid]) };
            if STOP_IN_GROUND {
                if let Some(stop) = Self::dispatch_scalars::<P, true>(performer, text) {
                    return offset + stop;
                }
            } else {
                Self::dispatch_ground_str(performer, text, ascii);
            }
            offset += valid;
            let Some(error) = error else { break };
            if let Some(len) = error.error_len() {
                if len == 1 && bytes[offset] <= 0x9f {
                    performer.execute(bytes[offset]);
                } else {
                    performer.print('�');
                }
                offset += len;
                if STOP_IN_GROUND && performer.terminated() {
                    return offset;
                }
            } else if plain_chars < num_bytes {
                // An escape interrupts the incomplete codepoint.
                performer.print('�');
                if STOP_IN_GROUND && performer.terminated() {
                    return plain_chars;
                }
                self.state = State::Escape;
                self.reset_params();
                return plain_chars + 1;
            } else {
                let tail = &bytes[offset..];
                self.partial_utf8[..tail.len()].copy_from_slice(tail);
                self.partial_utf8_len = tail.len();
                return num_bytes;
            }
        }

        if plain_chars < num_bytes {
            self.enter_escape_from_ground(performer, bytes, plain_chars)
        } else {
            plain_chars
        }
    }

    /// Advance the parser while processing a partial utf8 codepoint.
    #[inline]
    fn advance_partial_utf8<P: Perform>(&mut self, performer: &mut P, bytes: &[u8]) -> usize {
        // Try to copy up to 3 more characters, to ensure the codepoint is complete.
        let old_bytes = self.partial_utf8_len;
        let to_copy = bytes.len().min(self.partial_utf8.len() - old_bytes);
        self.partial_utf8[old_bytes..old_bytes + to_copy].copy_from_slice(&bytes[..to_copy]);
        self.partial_utf8_len += to_copy;

        // Parse the unicode character.
        match str::from_utf8(&self.partial_utf8[..self.partial_utf8_len]) {
            // If the entire buffer is valid, use the first character and continue parsing.
            Ok(parsed) => {
                let c = unsafe { parsed.chars().next().unwrap_unchecked() };
                // Completed UTF-8 controls must behave identically across read boundaries.
                match c {
                    '\u{80}'..='\u{9f}' => performer.execute(c as u8),
                    _ => performer.print(c),
                }

                self.partial_utf8_len = 0;
                c.len_utf8() - old_bytes
            },
            Err(err) => {
                let valid_bytes = err.valid_up_to();
                // If we have any valid bytes, that means we partially copied another
                // utf8 character into `partial_utf8`. Since we only care about the
                // first character, we just ignore the rest.
                if valid_bytes > 0 {
                    let c = unsafe {
                        let parsed = str::from_utf8_unchecked(&self.partial_utf8[..valid_bytes]);
                        parsed.chars().next().unwrap_unchecked()
                    };

                    match c {
                        '\u{80}'..='\u{9f}' => performer.execute(c as u8),
                        _ => performer.print(c),
                    }

                    self.partial_utf8_len = 0;
                    return valid_bytes - old_bytes;
                }

                match err.error_len() {
                    // If the partial character was also invalid, emit the replacement
                    // character.
                    Some(invalid_len) => {
                        performer.print('�');

                        self.partial_utf8_len = 0;
                        invalid_len - old_bytes
                    },
                    // If the character still isn't complete, wait for more data.
                    None => to_copy,
                }
            },
        }
    }

    #[inline]
    fn dispatch_ground_str<P: Perform>(performer: &mut P, mut text: &str, mut ascii: AsciiRun) {
        while !text.is_empty() {
            if text.len() < MIN_BATCH_LINES_BYTES && ascii.scanned == 0 {
                break;
            }
            let consumed = Self::dispatch_line_run(performer, text, ascii);
            text = &text[consumed..];
            if text.len() < MIN_BATCH_LINES_BYTES {
                break;
            }
            ascii = AsciiRun::scan(text.as_bytes());
        }
        if !text.is_empty() {
            Self::ground_dispatch::<P, false>(performer, text);
        }
    }

    #[inline]
    fn dispatch_scalars<P: Perform, const CHECK_TERMINATED: bool>(
        performer: &mut P,
        text: &str,
    ) -> Option<usize> {
        for (index, c) in text.char_indices() {
            match c {
                '\x00'..='\x1f' | '\u{80}'..='\u{9f}' => performer.execute(c as u8),
                _ => performer.print(c),
            }
            if CHECK_TERMINATED && performer.terminated() {
                return Some(index + c.len_utf8());
            }
        }
        None
    }

    // After an exceptional record, resume line classification at the next
    // line boundary without first searching for LF over the same bytes.
    #[inline]
    fn ground_dispatch<P: Perform, const UNTIL_LF: bool>(performer: &mut P, text: &str) -> usize {
        if !UNTIL_LF && text.len() < MIN_BATCH_TEXT_BYTES {
            let _ = Self::dispatch_scalars::<P, false>(performer, text);
            return text.len();
        }

        let mut remaining = text;
        while let Some(&first) = remaining.as_bytes().first() {
            match first {
                0x1b => break,
                0..=0x1f => {
                    performer.execute(first);
                    remaining = &remaining[1..];
                    if UNTIL_LF && first == b'\n' {
                        break;
                    }
                },
                0x7f => {
                    performer.print(first as char);
                    remaining = &remaining[1..];
                },
                0xc2 if remaining.as_bytes()[1] <= 0x9f => {
                    performer.execute(remaining.as_bytes()[1]);
                    remaining = &remaining[2..];
                },
                _ => {
                    let len = if first.is_ascii() {
                        printable_ascii_prefix(remaining.as_bytes())
                    } else {
                        printable_utf8_prefix(remaining.as_bytes())
                    };
                    Self::dispatch_printable_text(performer, &remaining[..len], first.is_ascii());
                    remaining = &remaining[len..];
                },
            }
        }
        text.len() - remaining.len()
    }

    #[inline]
    fn dispatch_printable_text<P: Perform>(performer: &mut P, text: &str, known_ascii: bool) {
        // Tiny spans are cheaper through the existing scalar callback.
        if text.len() < MIN_BATCH_TEXT_BYTES {
            for character in text.chars() {
                performer.print(character);
            }
        } else if known_ascii {
            performer.print_ascii(text);
        } else {
            performer.print_text(text);
        }
    }

    // Continue exactly where the ASCII probe stopped. A non-ASCII byte
    // switches the scanner, not the start of the current record.
    fn dispatch_line_run<P: Perform>(performer: &mut P, text: &str, ascii: AsciiRun) -> usize {
        let bytes = text.as_bytes();
        let AsciiRun { mut ends, max_len, mut end, scanned } = ascii;
        let mut start = 0;
        if ends.len() >= 2 {
            performer.print_indexed_lines(&text[..end], &ends, Some(max_len));
            if end == bytes.len() || ends.is_full() {
                return end;
            }
            start = end;
            ends.clear();
        }

        let mut index = scanned;
        if index < bytes.len() && !bytes[index].is_ascii() && bytes.len() - start >= MIN_BATCH_LINES_BYTES {
            while index < bytes.len() {
                index += printable_utf8_prefix(&bytes[index..]);
                if !bytes[index..].starts_with(b"\r\n") {
                    break;
                }
                index += 2;
                end = index;
                ends.push(end - start);
                if ends.is_full() {
                    break;
                }
            }
        }

        match ends.len() {
            0 => (),
            1 => {
                Self::dispatch_printable_text(performer, &text[start..end - 2], end <= scanned);
                performer.execute(b'\r');
                performer.execute(b'\n');
            },
            _ => performer.print_indexed_lines(&text[start..end], &ends, None),
        }

        // Reuse the printable prefix even when the record is interrupted
        // or ends in a prompt without a newline.
        if end < index {
            Self::dispatch_printable_text(performer, &text[end..index], index <= scanned);
        }
        if index == bytes.len() || ends.is_full() {
            return index;
        }
        index + Self::ground_dispatch::<P, true>(performer, &text[index..])
    }
}

#[derive(PartialEq, Eq, Debug, Default, Copy, Clone)]
enum State {
    CsiEntry,
    CsiIgnore,
    CsiIntermediate,
    CsiParam,
    DcsEntry,
    DcsIgnore,
    DcsIntermediate,
    DcsParam,
    DcsPassthrough,
    Escape,
    EscapeIntermediate,
    OscString,
    SosPmApcString,
    #[default]
    Ground,
}

/// Performs actions requested by the Parser
///
/// Actions in this case mean, for example, handling a CSI escape sequence
/// describing cursor movement, or simply printing characters to the screen.
///
/// The methods on this type correspond to actions described in
/// <http://vt100.net/emu/dec_ansi_parser>. I've done my best to describe them in
/// a useful way in my own words for completeness, but the site should be
/// referenced if something isn't clear. If the site disappears at some point in
/// the future, consider checking archive.org.
pub trait Perform {
    /// Optional record batching. Default consumers retain one callback per token.
    #[inline]
    fn print_sgr_lines(&mut self, _lines: &mut SgrLines<'_>) {}

    /// Ends include CRLF and are relative to this borrowed batch.
    fn print_indexed_lines(&mut self, text: &str, ends: &[usize], ascii_max: Option<usize>) {
        match ascii_max {
            Some(max) => self.print_text_lines(text, ends.len(), max),
            None => self.print_utf8_lines(text, ends.len()),
        }
    }

    /// Draw a character to the screen and update states.
    fn print(&mut self, _c: char) {}

    /// Draw a printable text span while preserving scalar behavior by default.
    fn print_text(&mut self, text: &str) {
        for character in text.chars() {
            self.print(character);
        }
    }

    /// A printable ASCII span already classified by the parser.
    fn print_ascii(&mut self, text: &str) {
        self.print_text(text);
    }

    /// Draw complete printable ASCII lines terminated by carriage return and line feed.
    ///
    /// `line_count` and `max_line_length` describe the parser-validated `text`.
    fn print_text_lines(&mut self, text: &str, _line_count: usize, _max_line_length: usize) {
        for line in text.split_inclusive("\r\n") {
            if let Some(printable) = line.strip_suffix("\r\n") {
                self.print_text(printable);
                self.execute(b'\r');
                self.execute(b'\n');
            } else {
                self.print_text(line);
            }
        }
    }

    /// Draw complete printable UTF-8 lines terminated by carriage return and line feed.
    fn print_utf8_lines(&mut self, text: &str, _line_count: usize) {
        for line in text.split_inclusive("\r\n") {
            if let Some(printable) = line.strip_suffix("\r\n") {
                self.print_text(printable);
                self.execute(b'\r');
                self.execute(b'\n');
            } else {
                self.print_text(line);
            }
        }
    }

    /// Execute a C0 or C1 control function.
    fn execute(&mut self, _byte: u8) {}

    /// Invoked when a final character arrives in first part of device control
    /// string.
    ///
    /// The control function should be determined from the private marker, final
    /// character, and execute with a parameter list. A handler should be
    /// selected for remaining characters in the string; the handler
    /// function should subsequently be called by `put` for every character in
    /// the control string.
    ///
    /// The `ignore` flag indicates that more than two intermediates arrived and
    /// subsequent characters were ignored.
    fn hook(&mut self, _params: &Params, _intermediates: &[u8], _ignore: bool, _action: char) {}

    /// Pass bytes as part of a device control string to the handle chosen in
    /// `hook`. C0 controls will also be passed to the handler.
    fn put(&mut self, _byte: u8) {}

    /// Called when a device control string is terminated.
    ///
    /// The previously selected handler should be notified that the DCS has
    /// terminated.
    fn unhook(&mut self) {}

    /// Dispatch an operating system command.
    fn osc_dispatch(&mut self, _params: &[&[u8]], _bell_terminated: bool) {}

    /// A final character has arrived for a CSI sequence
    ///
    /// The `ignore` flag indicates that either more than two intermediates
    /// arrived or the number of parameters exceeded the maximum supported
    /// length, and subsequent characters were ignored.
    fn csi_dispatch(
        &mut self,
        _params: &Params,
        _intermediates: &[u8],
        _ignore: bool,
        _action: char,
    ) {
    }

    /// The final character of an escape sequence has arrived.
    ///
    /// The `ignore` flag indicates that more than two intermediates arrived and
    /// subsequent characters were ignored.
    fn esc_dispatch(&mut self, _intermediates: &[u8], _ignore: bool, _byte: u8) {}

    /// Return false only when no print or execute callback in Ground can
    /// request a stop during this call to `advance_until_terminated`. The
    /// default preserves exact stop points, including between CR and LF.
    #[inline]
    fn can_terminate_in_ground(&self) -> bool {
        true
    }

    /// Return false only when a stop requires a callback. Parameter separators
    /// and control bytes remain individual transitions in either mode.
    #[inline]
    fn can_terminate_in_osc(&self) -> bool {
        true
    }

    /// Whether the parser should terminate prematurely.
    ///
    /// This can be used in conjunction with
    /// [`Parser::advance_until_terminated`] to terminate the parser after
    /// receiving certain escape sequences like synchronized updates.
    ///
    /// This is checked after every parsed byte, so no expensive computation
    /// should take place in this function.
    #[inline(always)]
    fn terminated(&self) -> bool {
        false
    }
}

#[cfg(all(test, not(feature = "std")))]
#[macro_use]
extern crate std;

#[cfg(test)]
mod tests {
    use std::{borrow::ToOwned, string::String, vec::Vec};

    use super::*;

    const OSC_BYTES: &[u8] = &[
        0x1B, 0x5D, // Begin OSC
        b'2', b';', b'j', b'w', b'i', b'l', b'm', b'@', b'j', b'w', b'i', b'l', b'm', b'-', b'd',
        b'e', b's', b'k', b':', b' ', b'~', b'/', b'c', b'o', b'd', b'e', b'/', b'a', b'l', b'a',
        b'c', b'r', b'i', b't', b't', b'y', 0x07, // End OSC
    ];

    #[derive(Default)]
    struct Dispatcher {
        dispatched: Vec<Sequence>,
    }

    #[derive(Debug, PartialEq, Eq)]
    enum Sequence {
        Osc(Vec<Vec<u8>>, bool),
        Csi(Vec<Vec<u16>>, Vec<u8>, bool, char),
        Esc(Vec<u8>, bool, u8),
        DcsHook(Vec<Vec<u16>>, Vec<u8>, bool, char),
        DcsPut(u8),
        Print(char),
        Execute(u8),
        DcsUnhook,
    }

    impl Perform for Dispatcher {
        fn osc_dispatch(&mut self, params: &[&[u8]], bell_terminated: bool) {
            let params = params.iter().map(|p| p.to_vec()).collect();
            self.dispatched.push(Sequence::Osc(params, bell_terminated));
        }

        fn csi_dispatch(&mut self, params: &Params, intermediates: &[u8], ignore: bool, c: char) {
            let params = params.iter().map(|subparam| subparam.to_vec()).collect();
            let intermediates = intermediates.to_vec();
            self.dispatched.push(Sequence::Csi(params, intermediates, ignore, c));
        }

        fn esc_dispatch(&mut self, intermediates: &[u8], ignore: bool, byte: u8) {
            let intermediates = intermediates.to_vec();
            self.dispatched.push(Sequence::Esc(intermediates, ignore, byte));
        }

        fn hook(&mut self, params: &Params, intermediates: &[u8], ignore: bool, c: char) {
            let params = params.iter().map(|subparam| subparam.to_vec()).collect();
            let intermediates = intermediates.to_vec();
            self.dispatched.push(Sequence::DcsHook(params, intermediates, ignore, c));
        }

        fn put(&mut self, byte: u8) {
            self.dispatched.push(Sequence::DcsPut(byte));
        }

        fn unhook(&mut self) {
            self.dispatched.push(Sequence::DcsUnhook);
        }

        fn print(&mut self, c: char) {
            self.dispatched.push(Sequence::Print(c));
        }

        fn execute(&mut self, byte: u8) {
            self.dispatched.push(Sequence::Execute(byte));
        }
    }

    #[derive(Debug, PartialEq, Eq)]
    enum TextDispatch {
        Print(String),
        PrintLines(String, usize, usize),
        PrintUtf8Lines(String, usize),
        PrintCharacter(char),
        Execute(u8),
    }

    #[derive(Default)]
    struct TextDispatcher {
        dispatched: Vec<TextDispatch>,
    }

    impl Perform for TextDispatcher {
        fn print(&mut self, character: char) {
            self.dispatched.push(TextDispatch::PrintCharacter(character));
        }

        fn print_text(&mut self, text: &str) {
            self.dispatched.push(TextDispatch::Print(text.to_owned()));
        }

        fn print_text_lines(&mut self, text: &str, line_count: usize, max_line_length: usize) {
            self.dispatched.push(TextDispatch::PrintLines(
                text.to_owned(),
                line_count,
                max_line_length,
            ));
        }

        fn print_utf8_lines(&mut self, text: &str, line_count: usize) {
            self.dispatched.push(TextDispatch::PrintUtf8Lines(text.to_owned(), line_count));
        }

        fn execute(&mut self, byte: u8) {
            self.dispatched.push(TextDispatch::Execute(byte));
        }
    }

    #[test]
    fn ground_dispatch_batches_printable_text_around_controls() {
        let mut dispatcher = TextDispatcher::default();
        let mut parser = Parser::new();

        parser.advance(&mut dispatcher, "alpha\r\nbeta中文\u{85}gamma".as_bytes());

        assert_eq!(
            dispatcher.dispatched,
            vec![
                TextDispatch::Print("alpha".to_owned()),
                TextDispatch::Execute(b'\r'),
                TextDispatch::Execute(b'\n'),
                TextDispatch::Print("beta".to_owned()),
                TextDispatch::Print("中文".to_owned()),
                TextDispatch::Execute(0x85),
                TextDispatch::Print("gamma".to_owned()),
            ]
        );
    }

    #[test]
    fn ground_dispatch_batches_complete_ascii_lines() {
        let mut dispatcher = TextDispatcher::default();
        let mut parser = Parser::new();
        let text = format!("{}\r\n{}\r\n", "a".repeat(63), "b".repeat(68));

        parser.advance(&mut dispatcher, text.as_bytes());

        assert_eq!(dispatcher.dispatched, vec![TextDispatch::PrintLines(text, 2, 68)]);
    }

    #[test]
    fn complete_lines_stay_batched_before_a_partial_line_or_escape() {
        let lines = format!("{}\r\n{}\r\n", "a".repeat(64), "b".repeat(64));
        for suffix in ["tail", "tail\x1b[31m", "tail中"] {
            let mut dispatcher = TextDispatcher::default();
            let mut parser = Parser::new();
            parser.advance(&mut dispatcher, format!("{lines}{suffix}").as_bytes());
            let mut expected = vec![
                TextDispatch::PrintLines(lines.clone(), 2, 64),
                TextDispatch::Print("tail".into()),
            ];
            if suffix.ends_with('中') {
                expected.push(TextDispatch::PrintCharacter('中'));
            }
            assert_eq!(dispatcher.dispatched, expected, "suffix={suffix:?}");
        }

        let utf8 = "输出А\r\n".repeat(20);
        let input = format!("{lines}{utf8}key!\tvalue\r\n{lines}prompt> ");
        let mut dispatcher = TextDispatcher::default();
        Parser::new().advance(&mut dispatcher, input.as_bytes());
        assert_eq!(
            dispatcher.dispatched,
            vec![
                TextDispatch::PrintLines(lines.clone(), 2, 64),
                TextDispatch::PrintUtf8Lines(utf8, 20),
                TextDispatch::Print("key!".into()),
                TextDispatch::Execute(b'\t'),
                TextDispatch::Print("value".into()),
                TextDispatch::Execute(b'\r'),
                TextDispatch::Execute(b'\n'),
                TextDispatch::PrintLines(lines, 2, 64),
                TextDispatch::Print("prompt> ".into()),
            ],
        );
    }

    #[test]
    fn ground_batch_termination_leaves_the_exact_suffix() {
        #[derive(Default)]
        struct StopAtCr(Vec<u8>);
        impl Perform for StopAtCr {
            fn execute(&mut self, byte: u8) {
                self.0.push(byte);
            }

            fn terminated(&self) -> bool {
                self.0.last() == Some(&b'\r')
            }
        }

        let mut parser = Parser::new();
        let mut stop = StopAtCr::default();
        let prefix = "中文".repeat(24);
        let input = format!("{prefix}\r\nsecond\r\nprompt");
        let mut validated = StopAtCr::default();
        let used = Parser::new().advance_utf8_until_terminated(&mut validated, &input);
        assert_eq!(used, prefix.len() + 1);
        assert_eq!(validated.0, b"\r");

        let consumed = parser.advance_until_terminated(&mut stop, input.as_bytes());
        assert_eq!(consumed, prefix.len() + 1);
        assert_eq!(stop.0, b"\r");
        let mut rest = TextDispatcher::default();
        parser.advance(&mut rest, &input.as_bytes()[consumed..]);
        assert_eq!(rest.dispatched, vec![
            TextDispatch::Execute(b'\n'),
            TextDispatch::Print("second".into()),
            TextDispatch::Execute(b'\r'),
            TextDispatch::Execute(b'\n'),
            TextDispatch::Print("prompt".into()),
        ]);
    }

    #[test]
    fn printable_runs_preserve_events_across_utf8_and_control_boundaries() {
        for width in [15, 16, 17, 31, 32, 33, 64, 129] {
            let prefix = "x".repeat(width);
            let mut bytes = prefix.as_bytes().to_vec();
            bytes.extend_from_slice("\t\u{7f}中e\u{301}🦀\u{85}\r\n\u{85}中\x1b[31mZ\x1b[0m".as_bytes());
            bytes.extend_from_slice(b"\xff\x90\xef\xbctail");
            let suffix = "a\r\nb\r\n中\r\nА\r\n\rprogress\n\t\u{85}\r\n".repeat(6);
            bytes.extend_from_slice(suffix.as_bytes());
            let mut expected: Vec<_> = (0..width).map(|_| Sequence::Print('x')).collect();
            expected.extend([
                Sequence::Execute(9), Sequence::Print('\u{7f}'), Sequence::Print('中'),
                Sequence::Print('e'), Sequence::Print('\u{301}'), Sequence::Print('🦀'),
                Sequence::Execute(0x85), Sequence::Execute(13), Sequence::Execute(10),
                Sequence::Execute(0x85), Sequence::Print('中'),
                Sequence::Csi(vec![vec![31]], vec![], false, 'm'), Sequence::Print('Z'),
                Sequence::Csi(vec![vec![0]], vec![], false, 'm'), Sequence::Print('�'),
                Sequence::Execute(0x90), Sequence::Print('�'),
                Sequence::Print('t'), Sequence::Print('a'), Sequence::Print('i'), Sequence::Print('l'),
            ]);
            expected.extend(suffix.chars().map(|c| {
                match c {
                    '\r' | '\n' | '\t' | '\u{85}' => Sequence::Execute(c as u8),
                    _ => Sequence::Print(c),
                }
            }));
            for size in 1..=3 {
                let mut parser = Parser::new();
                let mut dispatcher = Dispatcher::default();
                for chunk in bytes.chunks(size) {
                    parser.advance(&mut dispatcher, chunk);
                }
                assert_eq!(dispatcher.dispatched, expected, "width={width}, chunk={size}");
            }
            for split in 0..=bytes.len() {
                for until_terminated in [false, true] {
                    let mut parser = Parser::new();
                    let mut dispatcher = Dispatcher::default();
                    for chunk in [&bytes[..split], &bytes[split..]] {
                        if until_terminated {
                            assert_eq!(
                                parser.advance_until_terminated(&mut dispatcher, chunk), chunk.len(),
                            );
                        } else {
                            parser.advance(&mut dispatcher, chunk);
                        }
                    }
                    assert_eq!(
                        dispatcher.dispatched, expected,
                        "width={width}, split={split}, termination={until_terminated}",
                    );
                }
            }
        }
    }

    #[test]
    fn ascii_line_batch_default_preserves_scalar_dispatch() {
        let mut dispatcher = Dispatcher::default();
        dispatcher.print_text_lines("a\r\nb\r\n", 2, 1);

        assert_eq!(
            dispatcher.dispatched,
            vec![
                Sequence::Print('a'),
                Sequence::Execute(b'\r'),
                Sequence::Execute(b'\n'),
                Sequence::Print('b'),
                Sequence::Execute(b'\r'),
                Sequence::Execute(b'\n'),
            ]
        );
    }

    #[test]
    fn csi_batches_preserve_controls_subparameters_and_chunk_boundaries() {
        let bytes = b"\x1b[?38:2::255:128:0;999999m\x1b[1\x07;2 q\x1b[12\x18Z\
                      \x1b[mA\x1b[0m\x1b[7mB\x1b[31m\x1b[105m\x1b[999999m\
                      \x1b[1;34m\x1b[4:3m\x1b[38;5;196;48;2;255;128;0m\
                      \x1b[38:2::72:183:255;1m\x1b[32\x07m\x1b[3\x1aM";
        let expected = vec![
            Sequence::Csi(
                vec![vec![38, 2, 0, 255, 128, 0], vec![65535]],
                vec![b'?'],
                false,
                'm',
            ),
            Sequence::Execute(7),
            Sequence::Csi(vec![vec![1], vec![2]], vec![b' '], false, 'q'),
            Sequence::Execute(0x18),
            Sequence::Print('Z'),
            Sequence::Csi(vec![vec![0]], vec![], false, 'm'),
            Sequence::Print('A'),
            Sequence::Csi(vec![vec![0]], vec![], false, 'm'),
            Sequence::Csi(vec![vec![7]], vec![], false, 'm'),
            Sequence::Print('B'),
            Sequence::Csi(vec![vec![31]], vec![], false, 'm'),
            Sequence::Csi(vec![vec![105]], vec![], false, 'm'),
            Sequence::Csi(vec![vec![65535]], vec![], false, 'm'),
            Sequence::Csi(vec![vec![1], vec![34]], vec![], false, 'm'),
            Sequence::Csi(vec![vec![4, 3]], vec![], false, 'm'),
            Sequence::Csi(
                vec![vec![38], vec![5], vec![196], vec![48], vec![2], vec![255], vec![128], vec![0]],
                vec![], false, 'm',
            ),
            Sequence::Csi(vec![vec![38, 2, 0, 72, 183, 255], vec![1]], vec![], false, 'm'),
            Sequence::Execute(7),
            Sequence::Csi(vec![vec![32]], vec![], false, 'm'),
            Sequence::Execute(0x1a),
            Sequence::Print('M'),
        ];
        for split in 0..=bytes.len() {
            for stopping in [false, true] {
                let mut parser = Parser::new();
                let mut dispatcher = Dispatcher::default();
                for chunk in [&bytes[..split], &bytes[split..]] {
                    if stopping {
                        assert_eq!(parser.advance_until_terminated(&mut dispatcher, chunk), chunk.len());
                    } else {
                        parser.advance(&mut dispatcher, chunk);
                    }
                }
                assert_eq!(dispatcher.dispatched, expected, "split at {split}, stopping={stopping}");
            }
        }
    }

    #[test]
    fn csi_batch_termination_leaves_the_following_bytes_unconsumed() {
        #[derive(Default)]
        struct StopAtCsi(Dispatcher);
        impl Perform for StopAtCsi {
            fn can_terminate_in_ground(&self) -> bool {
                false
            }

            fn csi_dispatch(
                &mut self,
                params: &Params,
                intermediates: &[u8],
                ignore: bool,
                c: char,
            ) {
                self.0.csi_dispatch(params, intermediates, ignore, c);
            }
            fn terminated(&self) -> bool {
                !self.0.dispatched.is_empty()
            }
        }
        let mut parser = Parser::new();
        let mut stop = StopAtCsi::default();
        let input = b"\x1b[?2026hrest";
        let consumed = parser.advance_until_terminated(&mut stop, input);
        assert_eq!(&input[consumed..], b"rest");
        assert_eq!(
            stop.0.dispatched,
            vec![Sequence::Csi(vec![vec![2026]], vec![b'?'], false, 'h')]
        );

        let input = b"text\r\n\x1b[93m\x1b[0mrest";
        let mut stop = StopAtCsi::default();
        let consumed = parser.advance_until_terminated(&mut stop, input);
        assert_eq!(&input[consumed..], b"\x1b[0mrest");
        assert_eq!(stop.0.dispatched, vec![Sequence::Csi(vec![vec![93]], vec![], false, 'm')]);
    }

    #[test]
    fn osc_batches_preserve_controls_parameters_and_chunk_boundaries() {
        let opaque = [b'x', 0xff, 0x9c, 0x7f].repeat(20);
        let mut bytes = b"\x1b]8;id=x;url\0-path;tail\x1b\\\x1b]2;ab\x18Z\x1b]2;cd\x1aY\x1b]0;done\x07".to_vec();
        bytes.extend_from_slice(b"\x1b]2;");
        bytes.extend_from_slice(&opaque);
        bytes.extend_from_slice(b";end\x07");
        let expected = vec![
            Sequence::Osc(
                vec![
                    b"8".to_vec(),
                    b"id=x".to_vec(),
                    b"url-path".to_vec(),
                    b"tail".to_vec(),
                ],
                false,
            ),
            Sequence::Esc(vec![], false, b'\\'),
            Sequence::Osc(vec![b"2".to_vec(), b"ab".to_vec()], false),
            Sequence::Execute(0x18),
            Sequence::Print('Z'),
            Sequence::Osc(vec![b"2".to_vec(), b"cd".to_vec()], false),
            Sequence::Execute(0x1a),
            Sequence::Print('Y'),
            Sequence::Osc(vec![b"0".to_vec(), b"done".to_vec()], true),
            Sequence::Osc(vec![b"2".to_vec(), opaque, b"end".to_vec()], true),
        ];
        for split in 0..=bytes.len() {
            for until_terminated in [false, true] {
                let mut parser = Parser::new();
                let mut dispatcher = Dispatcher::default();
                for chunk in [&bytes[..split], &bytes[split..]] {
                    if until_terminated {
                        assert_eq!(
                            parser.advance_until_terminated(&mut dispatcher, chunk),
                            chunk.len()
                        );
                    } else {
                        parser.advance(&mut dispatcher, chunk);
                    }
                }
                assert_eq!(
                    dispatcher.dispatched, expected,
                    "split at {split}, termination {until_terminated}"
                );
            }
        }
    }

    #[test]
    fn osc_batch_termination_preserves_the_dispatch_boundary() {
        #[derive(Default)]
        struct StopAtOsc(Dispatcher);
        impl Perform for StopAtOsc {
            fn osc_dispatch(&mut self, params: &[&[u8]], bell: bool) {
                self.0.osc_dispatch(params, bell);
            }
            fn terminated(&self) -> bool {
                !self.0.dispatched.is_empty()
            }
        }
        for (input, remaining, bell) in [
            (b"\x1b]2;title\x07rest".as_slice(), b"rest".as_slice(), true),
            (
                b"\x1b]2;title\x1b\\rest".as_slice(),
                b"\\rest".as_slice(),
                false,
            ),
        ] {
            let mut parser = Parser::new();
            let mut stop = StopAtOsc::default();
            let consumed = parser.advance_until_terminated(&mut stop, input);
            assert_eq!(&input[consumed..], remaining);
            assert_eq!(
                stop.0.dispatched,
                vec![Sequence::Osc(vec![b"2".to_vec(), b"title".to_vec()], bell)]
            );
        }
    }

    #[test]
    fn parse_osc() {
        let mut dispatcher = Dispatcher::default();
        let mut parser = Parser::new();

        parser.advance(&mut dispatcher, OSC_BYTES);

        assert_eq!(dispatcher.dispatched.len(), 1);
        match &dispatcher.dispatched[0] {
            Sequence::Osc(params, _) => {
                assert_eq!(params.len(), 2);
                assert_eq!(params[0], &OSC_BYTES[2..3]);
                assert_eq!(params[1], &OSC_BYTES[4..(OSC_BYTES.len() - 1)]);
            },
            _ => panic!("expected osc sequence"),
        }
    }

    #[test]
    fn parse_empty_osc() {
        let mut dispatcher = Dispatcher::default();
        let mut parser = Parser::new();

        parser.advance(&mut dispatcher, &[0x1B, 0x5D, 0x07]);

        assert_eq!(dispatcher.dispatched.len(), 1);
        match &dispatcher.dispatched[0] {
            Sequence::Osc(..) => (),
            _ => panic!("expected osc sequence"),
        }
    }

    #[test]
    fn parse_osc_max_params() {
        let params = ";".repeat(params::MAX_PARAMS + 1);
        let input = format!("\x1b]{}\x1b", &params[..]).into_bytes();
        let mut dispatcher = Dispatcher::default();
        let mut parser = Parser::new();

        parser.advance(&mut dispatcher, &input);

        assert_eq!(dispatcher.dispatched.len(), 1);
        match &dispatcher.dispatched[0] {
            Sequence::Osc(params, _) => {
                assert_eq!(params.len(), MAX_OSC_PARAMS);
                assert!(params.iter().all(Vec::is_empty));
            },
            _ => panic!("expected osc sequence"),
        }
    }

    #[test]
    fn osc_bell_terminated() {
        const INPUT: &[u8] = b"\x1b]11;ff/00/ff\x07";
        let mut dispatcher = Dispatcher::default();
        let mut parser = Parser::new();

        parser.advance(&mut dispatcher, INPUT);

        assert_eq!(dispatcher.dispatched.len(), 1);
        match &dispatcher.dispatched[0] {
            Sequence::Osc(_, true) => (),
            _ => panic!("expected osc with bell terminator"),
        }
    }

    #[test]
    fn osc_c0_st_terminated() {
        const INPUT: &[u8] = b"\x1b]11;ff/00/ff\x1b\\";
        let mut dispatcher = Dispatcher::default();
        let mut parser = Parser::new();

        parser.advance(&mut dispatcher, INPUT);

        assert_eq!(dispatcher.dispatched.len(), 2);
        match &dispatcher.dispatched[0] {
            Sequence::Osc(_, false) => (),
            _ => panic!("expected osc with ST terminator"),
        }
    }

    #[test]
    fn parse_osc_with_utf8_arguments() {
        const INPUT: &[u8] = &[
            0x0D, 0x1B, 0x5D, 0x32, 0x3B, 0x65, 0x63, 0x68, 0x6F, 0x20, 0x27, 0xC2, 0xAF, 0x5C,
            0x5F, 0x28, 0xE3, 0x83, 0x84, 0x29, 0x5F, 0x2F, 0xC2, 0xAF, 0x27, 0x20, 0x26, 0x26,
            0x20, 0x73, 0x6C, 0x65, 0x65, 0x70, 0x20, 0x31, 0x07,
        ];
        let mut dispatcher = Dispatcher::default();
        let mut parser = Parser::new();

        parser.advance(&mut dispatcher, INPUT);

        assert_eq!(dispatcher.dispatched[0], Sequence::Execute(b'\r'));
        let osc_data = INPUT[5..(INPUT.len() - 1)].into();
        assert_eq!(dispatcher.dispatched[1], Sequence::Osc(vec![vec![b'2'], osc_data], true));
        assert_eq!(dispatcher.dispatched.len(), 2);
    }

    #[test]
    fn osc_containing_string_terminator() {
        const INPUT: &[u8] = b"\x1b]2;\xe6\x9c\xab\x1b\\";
        let mut dispatcher = Dispatcher::default();
        let mut parser = Parser::new();

        parser.advance(&mut dispatcher, INPUT);

        assert_eq!(dispatcher.dispatched.len(), 2);
        match &dispatcher.dispatched[0] {
            Sequence::Osc(params, _) => {
                assert_eq!(params[1], &INPUT[4..(INPUT.len() - 2)]);
            },
            _ => panic!("expected osc sequence"),
        }
    }

    #[test]
    fn exceed_max_buffer_size() {
        #[cfg(feature = "std")]
        const NUM_BYTES: usize = 128 * 1024;
        #[cfg(not(feature = "std"))]
        const NUM_BYTES: usize = MAX_OSC_RAW + 100;
        const INPUT_START: &[u8] = b"\x1b]52;s";
        const INPUT_END: &[u8] = b"\x07";

        let mut dispatcher = Dispatcher::default();
        let mut parser = Parser::new();

        // Create valid OSC escape
        parser.advance(&mut dispatcher, INPUT_START);

        // Exceed max buffer size
        parser.advance(&mut dispatcher, &[b'a'; NUM_BYTES]);

        // Terminate escape for dispatch
        parser.advance(&mut dispatcher, INPUT_END);
        #[cfg(feature = "std")]
        assert!(parser.osc_raw.capacity() <= 64 * 1024);

        assert_eq!(dispatcher.dispatched.len(), 1);
        match &dispatcher.dispatched[0] {
            Sequence::Osc(params, _) => {
                assert_eq!(params.len(), 2);
                assert_eq!(params[0], b"52");

                #[cfg(feature = "std")]
                assert_eq!(params[1].len(), NUM_BYTES + INPUT_END.len());

                #[cfg(not(feature = "std"))]
                assert_eq!(params[1].len(), MAX_OSC_RAW - params[0].len());
            },
            _ => panic!("expected osc sequence"),
        }
    }

    #[test]
    fn parse_csi_max_params() {
        // This will build a list of repeating '1;'s
        // The length is MAX_PARAMS - 1 because the last semicolon is interpreted
        // as an implicit zero, making the total number of parameters MAX_PARAMS
        let params = "1;".repeat(params::MAX_PARAMS - 1);
        let input = format!("\x1b[{}p", &params[..]).into_bytes();

        let mut dispatcher = Dispatcher::default();
        let mut parser = Parser::new();

        parser.advance(&mut dispatcher, &input);

        assert_eq!(dispatcher.dispatched.len(), 1);
        match &dispatcher.dispatched[0] {
            Sequence::Csi(params, _, ignore, _) => {
                assert_eq!(params.len(), params::MAX_PARAMS);
                assert!(!ignore);
            },
            _ => panic!("expected csi sequence"),
        }
    }

    #[test]
    fn parse_csi_params_ignore_long_params() {
        // This will build a list of repeating '1;'s
        // The length is MAX_PARAMS because the last semicolon is interpreted
        // as an implicit zero, making the total number of parameters MAX_PARAMS + 1
        let params = "1;".repeat(params::MAX_PARAMS);
        let input = format!("\x1b[{}p", &params[..]).into_bytes();

        let mut dispatcher = Dispatcher::default();
        let mut parser = Parser::new();

        parser.advance(&mut dispatcher, &input);

        assert_eq!(dispatcher.dispatched.len(), 1);
        match &dispatcher.dispatched[0] {
            Sequence::Csi(params, _, ignore, _) => {
                assert_eq!(params.len(), params::MAX_PARAMS);
                assert!(ignore);
            },
            _ => panic!("expected csi sequence"),
        }
    }

    #[test]
    fn parse_csi_params_trailing_semicolon() {
        let mut dispatcher = Dispatcher::default();
        let mut parser = Parser::new();

        parser.advance(&mut dispatcher, b"\x1b[4;m");

        assert_eq!(dispatcher.dispatched.len(), 1);
        match &dispatcher.dispatched[0] {
            Sequence::Csi(params, ..) => assert_eq!(params, &[[4], [0]]),
            _ => panic!("expected csi sequence"),
        }
    }

    #[test]
    fn parse_csi_params_leading_semicolon() {
        // Create dispatcher and check state
        let mut dispatcher = Dispatcher::default();
        let mut parser = Parser::new();

        parser.advance(&mut dispatcher, b"\x1b[;4m");

        assert_eq!(dispatcher.dispatched.len(), 1);
        match &dispatcher.dispatched[0] {
            Sequence::Csi(params, ..) => assert_eq!(params, &[[0], [4]]),
            _ => panic!("expected csi sequence"),
        }
    }

    #[test]
    fn parse_long_csi_param() {
        // The important part is the parameter, which is (i64::MAX + 1)
        const INPUT: &[u8] = b"\x1b[9223372036854775808m";
        let mut dispatcher = Dispatcher::default();
        let mut parser = Parser::new();

        parser.advance(&mut dispatcher, INPUT);

        assert_eq!(dispatcher.dispatched.len(), 1);
        match &dispatcher.dispatched[0] {
            Sequence::Csi(params, ..) => assert_eq!(params, &[[u16::MAX]]),
            _ => panic!("expected csi sequence"),
        }
    }

    #[test]
    fn csi_reset() {
        const INPUT: &[u8] = b"\x1b[3;1\x1b[?1049h";
        let mut dispatcher = Dispatcher::default();
        let mut parser = Parser::new();

        parser.advance(&mut dispatcher, INPUT);

        assert_eq!(dispatcher.dispatched.len(), 1);
        match &dispatcher.dispatched[0] {
            Sequence::Csi(params, intermediates, ignore, _) => {
                assert_eq!(intermediates, b"?");
                assert_eq!(params, &[[1049]]);
                assert!(!ignore);
            },
            _ => panic!("expected csi sequence"),
        }
    }

    #[test]
    fn csi_subparameters() {
        const INPUT: &[u8] = b"\x1b[38:2:255:0:255;1m";
        let mut dispatcher = Dispatcher::default();
        let mut parser = Parser::new();

        parser.advance(&mut dispatcher, INPUT);

        assert_eq!(dispatcher.dispatched.len(), 1);
        match &dispatcher.dispatched[0] {
            Sequence::Csi(params, intermediates, ignore, _) => {
                assert_eq!(params, &[vec![38, 2, 255, 0, 255], vec![1]]);
                assert_eq!(intermediates, &[]);
                assert!(!ignore);
            },
            _ => panic!("expected csi sequence"),
        }
    }

    #[test]
    fn parse_dcs_max_params() {
        let params = "1;".repeat(params::MAX_PARAMS + 1);
        let input = format!("\x1bP{}p", &params[..]).into_bytes();
        let mut dispatcher = Dispatcher::default();
        let mut parser = Parser::new();

        parser.advance(&mut dispatcher, &input);

        assert_eq!(dispatcher.dispatched.len(), 1);
        match &dispatcher.dispatched[0] {
            Sequence::DcsHook(params, _, ignore, _) => {
                assert_eq!(params.len(), params::MAX_PARAMS);
                assert!(params.iter().all(|param| param == &[1]));
                assert!(ignore);
            },
            _ => panic!("expected dcs sequence"),
        }
    }

    #[test]
    fn dcs_reset() {
        const INPUT: &[u8] = b"\x1b[3;1\x1bP1$tx\x9c";
        let mut dispatcher = Dispatcher::default();
        let mut parser = Parser::new();

        parser.advance(&mut dispatcher, INPUT);

        assert_eq!(dispatcher.dispatched.len(), 3);
        match &dispatcher.dispatched[0] {
            Sequence::DcsHook(params, intermediates, ignore, _) => {
                assert_eq!(intermediates, b"$");
                assert_eq!(params, &[[1]]);
                assert!(!ignore);
            },
            _ => panic!("expected dcs sequence"),
        }
        assert_eq!(dispatcher.dispatched[1], Sequence::DcsPut(b'x'));
        assert_eq!(dispatcher.dispatched[2], Sequence::DcsUnhook);
    }

    #[test]
    fn parse_dcs() {
        const INPUT: &[u8] = b"\x1bP0;1|17/ab\x9c";
        let mut dispatcher = Dispatcher::default();
        let mut parser = Parser::new();

        parser.advance(&mut dispatcher, INPUT);

        assert_eq!(dispatcher.dispatched.len(), 7);
        match &dispatcher.dispatched[0] {
            Sequence::DcsHook(params, _, _, c) => {
                assert_eq!(params, &[[0], [1]]);
                assert_eq!(c, &'|');
            },
            _ => panic!("expected dcs sequence"),
        }
        for (i, byte) in b"17/ab".iter().enumerate() {
            assert_eq!(dispatcher.dispatched[1 + i], Sequence::DcsPut(*byte));
        }
        assert_eq!(dispatcher.dispatched[6], Sequence::DcsUnhook);
    }

    #[test]
    fn intermediate_reset_on_dcs_exit() {
        const INPUT: &[u8] = b"\x1bP=1sZZZ\x1b+\x5c";
        let mut dispatcher = Dispatcher::default();
        let mut parser = Parser::new();

        parser.advance(&mut dispatcher, INPUT);

        assert_eq!(dispatcher.dispatched.len(), 6);
        match &dispatcher.dispatched[5] {
            Sequence::Esc(intermediates, ..) => assert_eq!(intermediates, b"+"),
            _ => panic!("expected esc sequence"),
        }
    }

    #[test]
    fn esc_reset() {
        const INPUT: &[u8] = b"\x1b[3;1\x1b(A";
        let mut dispatcher = Dispatcher::default();
        let mut parser = Parser::new();

        parser.advance(&mut dispatcher, INPUT);

        assert_eq!(dispatcher.dispatched.len(), 1);
        match &dispatcher.dispatched[0] {
            Sequence::Esc(intermediates, ignore, byte) => {
                assert_eq!(intermediates, b"(");
                assert_eq!(*byte, b'A');
                assert!(!ignore);
            },
            _ => panic!("expected esc sequence"),
        }
    }

    #[test]
    fn esc_reset_intermediates() {
        const INPUT: &[u8] = b"\x1b[?2004l\x1b#8";
        let mut dispatcher = Dispatcher::default();
        let mut parser = Parser::new();

        parser.advance(&mut dispatcher, INPUT);

        assert_eq!(dispatcher.dispatched.len(), 2);
        assert_eq!(dispatcher.dispatched[0], Sequence::Csi(vec![vec![2004]], vec![63], false, 'l'));
        assert_eq!(dispatcher.dispatched[1], Sequence::Esc(vec![35], false, 56));
    }

    #[test]
    fn params_buffer_filled_with_subparam() {
        const INPUT: &[u8] = b"\x1b[::::::::::::::::::::::::::::::::x\x1b";
        let mut dispatcher = Dispatcher::default();
        let mut parser = Parser::new();

        parser.advance(&mut dispatcher, INPUT);

        assert_eq!(dispatcher.dispatched.len(), 1);
        match &dispatcher.dispatched[0] {
            Sequence::Csi(params, intermediates, ignore, c) => {
                assert_eq!(intermediates, &[]);
                assert_eq!(params, &[[0; 32]]);
                assert_eq!(c, &'x');
                assert!(ignore);
            },
            _ => panic!("expected csi sequence"),
        }
    }

    #[cfg(not(feature = "std"))]
    #[test]
    fn build_with_fixed_size() {
        const INPUT: &[u8] = b"\x1b[3;1\x1b[?1049h";
        let mut dispatcher = Dispatcher::default();
        let mut parser: Parser<30> = Parser::new_with_size();

        parser.advance(&mut dispatcher, INPUT);

        assert_eq!(dispatcher.dispatched.len(), 1);
        match &dispatcher.dispatched[0] {
            Sequence::Csi(params, intermediates, ignore, _) => {
                assert_eq!(intermediates, b"?");
                assert_eq!(params, &[[1049]]);
                assert!(!ignore);
            },
            _ => panic!("expected csi sequence"),
        }
    }

    #[cfg(not(feature = "std"))]
    #[test]
    fn exceed_fixed_osc_buffer_size() {
        const OSC_BUFFER_SIZE: usize = 32;
        const NUM_BYTES: usize = OSC_BUFFER_SIZE + 100;
        const INPUT_START: &[u8] = b"\x1b]52;";
        const INPUT_END: &[u8] = b"\x07";

        let mut dispatcher = Dispatcher::default();
        let mut parser: Parser<OSC_BUFFER_SIZE> = Parser::new_with_size();

        // Create valid OSC escape
        parser.advance(&mut dispatcher, INPUT_START);

        // Exceed max buffer size
        parser.advance(&mut dispatcher, &[b'a'; NUM_BYTES]);

        // Terminate escape for dispatch
        parser.advance(&mut dispatcher, INPUT_END);

        assert_eq!(dispatcher.dispatched.len(), 1);
        match &dispatcher.dispatched[0] {
            Sequence::Osc(params, _) => {
                assert_eq!(params.len(), 2);
                assert_eq!(params[0], b"52");
                assert_eq!(params[1].len(), OSC_BUFFER_SIZE - params[0].len());
                for item in params[1].iter() {
                    assert_eq!(*item, b'a');
                }
            },
            _ => panic!("expected osc sequence"),
        }
    }

    #[cfg(not(feature = "std"))]
    #[test]
    fn fixed_size_osc_containing_string_terminator() {
        const INPUT_START: &[u8] = b"\x1b]2;";
        const INPUT_MIDDLE: &[u8] = b"s\xe6\x9c\xab";
        const INPUT_END: &[u8] = b"\x1b\\";

        let mut dispatcher = Dispatcher::default();
        let mut parser: Parser<5> = Parser::new_with_size();

        parser.advance(&mut dispatcher, INPUT_START);
        parser.advance(&mut dispatcher, INPUT_MIDDLE);
        parser.advance(&mut dispatcher, INPUT_END);

        assert_eq!(dispatcher.dispatched.len(), 2);
        match &dispatcher.dispatched[0] {
            Sequence::Osc(params, false) => {
                assert_eq!(params[0], b"2");
                assert_eq!(params[1], INPUT_MIDDLE);
            },
            _ => panic!("expected osc sequence"),
        }
    }

    #[test]
    fn unicode() {
        const INPUT: &[u8] = b"\xF0\x9F\x8E\x89_\xF0\x9F\xA6\x80\xF0\x9F\xA6\x80_\xF0\x9F\x8E\x89";

        let mut dispatcher = Dispatcher::default();
        let mut parser = Parser::new();

        parser.advance(&mut dispatcher, INPUT);

        assert_eq!(dispatcher.dispatched.len(), 6);
        assert_eq!(dispatcher.dispatched[0], Sequence::Print('🎉'));
        assert_eq!(dispatcher.dispatched[1], Sequence::Print('_'));
        assert_eq!(dispatcher.dispatched[2], Sequence::Print('🦀'));
        assert_eq!(dispatcher.dispatched[3], Sequence::Print('🦀'));
        assert_eq!(dispatcher.dispatched[4], Sequence::Print('_'));
        assert_eq!(dispatcher.dispatched[5], Sequence::Print('🎉'));
    }

    #[test]
    fn invalid_utf8() {
        const INPUT: &[u8] = b"a\xEF\xBCb";

        let mut dispatcher = Dispatcher::default();
        let mut parser = Parser::new();

        parser.advance(&mut dispatcher, INPUT);

        assert_eq!(dispatcher.dispatched.len(), 3);
        assert_eq!(dispatcher.dispatched[0], Sequence::Print('a'));
        assert_eq!(dispatcher.dispatched[1], Sequence::Print('�'));
        assert_eq!(dispatcher.dispatched[2], Sequence::Print('b'));
    }

    #[test]
    fn partial_utf8() {
        const INPUT: &[u8] = b"\xF0\x9F\x9A\x80";

        let mut dispatcher = Dispatcher::default();
        let mut parser = Parser::new();

        parser.advance(&mut dispatcher, &INPUT[..1]);
        parser.advance(&mut dispatcher, &INPUT[1..2]);
        parser.advance(&mut dispatcher, &INPUT[2..3]);
        parser.advance(&mut dispatcher, &INPUT[3..]);

        assert_eq!(dispatcher.dispatched.len(), 1);
        assert_eq!(dispatcher.dispatched[0], Sequence::Print('🚀'));
    }

    #[test]
    fn partial_utf8_separating_utf8() {
        // This is different from the `partial_utf8` test since it has a multi-byte UTF8
        // character after the partial UTF8 state, causing a partial byte to be present
        // in the `partial_utf8` buffer after the 2-byte codepoint.

        // "ĸ🎉"
        const INPUT: &[u8] = b"\xC4\xB8\xF0\x9F\x8E\x89";

        let mut dispatcher = Dispatcher::default();
        let mut parser = Parser::new();

        parser.advance(&mut dispatcher, &INPUT[..1]);
        parser.advance(&mut dispatcher, &INPUT[1..]);

        assert_eq!(dispatcher.dispatched.len(), 2);
        assert_eq!(dispatcher.dispatched[0], Sequence::Print('ĸ'));
        assert_eq!(dispatcher.dispatched[1], Sequence::Print('🎉'));
    }

    #[test]
    fn partial_invalid_utf8() {
        const INPUT: &[u8] = b"a\xEF\xBCb";

        let mut dispatcher = Dispatcher::default();
        let mut parser = Parser::new();

        parser.advance(&mut dispatcher, &INPUT[..1]);
        parser.advance(&mut dispatcher, &INPUT[1..2]);
        parser.advance(&mut dispatcher, &INPUT[2..3]);
        parser.advance(&mut dispatcher, &INPUT[3..]);

        assert_eq!(dispatcher.dispatched.len(), 3);
        assert_eq!(dispatcher.dispatched[0], Sequence::Print('a'));
        assert_eq!(dispatcher.dispatched[1], Sequence::Print('�'));
        assert_eq!(dispatcher.dispatched[2], Sequence::Print('b'));
    }

    #[test]
    fn partial_invalid_utf8_split() {
        const INPUT: &[u8] = b"\xE4\xBF\x99\xB5";

        let mut dispatcher = Dispatcher::default();
        let mut parser = Parser::new();

        parser.advance(&mut dispatcher, &INPUT[..2]);
        parser.advance(&mut dispatcher, &INPUT[2..]);

        assert_eq!(dispatcher.dispatched[0], Sequence::Print('俙'));
        assert_eq!(dispatcher.dispatched[1], Sequence::Print('�'));
    }

    #[test]
    fn partial_utf8_into_esc() {
        const INPUT: &[u8] = b"\xD8\x1b012";

        let mut dispatcher = Dispatcher::default();
        let mut parser = Parser::new();

        parser.advance(&mut dispatcher, INPUT);

        assert_eq!(dispatcher.dispatched.len(), 4);
        assert_eq!(dispatcher.dispatched[0], Sequence::Print('�'));
        assert_eq!(dispatcher.dispatched[1], Sequence::Esc(Vec::new(), false, b'0'));
        assert_eq!(dispatcher.dispatched[2], Sequence::Print('1'));
        assert_eq!(dispatcher.dispatched[3], Sequence::Print('2'));
    }

    #[test]
    fn c1s() {
        const INPUT: &[u8] = b"\x00\x1f\x80\x90\x98\x9b\x9c\x9d\x9e\x9fa";

        let mut dispatcher = Dispatcher::default();
        let mut parser = Parser::new();

        parser.advance(&mut dispatcher, INPUT);

        assert_eq!(dispatcher.dispatched.len(), 11);
        assert_eq!(dispatcher.dispatched[0], Sequence::Execute(0));
        assert_eq!(dispatcher.dispatched[1], Sequence::Execute(31));
        assert_eq!(dispatcher.dispatched[2], Sequence::Execute(128));
        assert_eq!(dispatcher.dispatched[3], Sequence::Execute(144));
        assert_eq!(dispatcher.dispatched[4], Sequence::Execute(152));
        assert_eq!(dispatcher.dispatched[5], Sequence::Execute(155));
        assert_eq!(dispatcher.dispatched[6], Sequence::Execute(156));
        assert_eq!(dispatcher.dispatched[7], Sequence::Execute(157));
        assert_eq!(dispatcher.dispatched[8], Sequence::Execute(158));
        assert_eq!(dispatcher.dispatched[9], Sequence::Execute(159));
        assert_eq!(dispatcher.dispatched[10], Sequence::Print('a'));
    }

    #[test]
    fn execute_anywhere() {
        const INPUT: &[u8] = b"\x18\x1a";

        let mut dispatcher = Dispatcher::default();
        let mut parser = Parser::new();

        parser.advance(&mut dispatcher, INPUT);

        assert_eq!(dispatcher.dispatched.len(), 2);
        assert_eq!(dispatcher.dispatched[0], Sequence::Execute(0x18));
        assert_eq!(dispatcher.dispatched[1], Sequence::Execute(0x1A));
    }
}
