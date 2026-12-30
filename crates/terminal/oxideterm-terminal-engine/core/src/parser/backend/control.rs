//! Shared ESC, CSI and DCS entry handling. The screen, not the scanner,
//! interprets parameter groups and owns the effects of committed SGR rows.

use super::ground::MIN_BATCH_LINES_BYTES;
use super::scan::printable_ascii_prefix;
use super::{Apc, ByteParser, EventSink, ParamBuffer, Phase, State};
use crate::parser::Params;

/// Leave the final value pending until the caller knows whether the next
/// byte is a final, a fourth digit, an intermediate or an embedded C0.
/// Most SGR runs spend their time here: consume a field and its separator
/// together, without a state dispatch or saturating arithmetic per digit.
#[inline]
fn short_fields(params: &mut ParamBuffer, bytes: &[u8]) -> (usize, u16) {
    let mut i = 0;
    loop {
        let tail = &bytes[i..];
        let mut value = 0;
        if let Some(&first) = tail.first() && first.is_ascii_digit() {
            value = (first - b'0') as u16;
            i += 1;
            if let Some(&second) = tail.get(1) && second.is_ascii_digit() {
                value = value * 10 + (second - b'0') as u16;
                i += 1;
                if let Some(&third) = tail.get(2) && third.is_ascii_digit() {
                    value = value * 10 + (third - b'0') as u16;
                    i += 1;
                }
            }
        }
        let Some(&sep @ (b';' | b':')) = bytes.get(i) else { return (i, value) };
        params.push(value, sep == b':');
        i += 1;
        if params.is_full() {
            return (i, 0);
        }
    }
}

/// A copy is a checkpoint. The consumer commits only whole records.
#[derive(Clone, Copy)]
pub struct SgrLines<'a> {
    bytes: &'a [u8],
    prefix: usize,
}

impl<'a> SgrLines<'a> {
    #[inline]
    pub(super) fn dispatch(sink: &mut impl EventSink, bytes: &'a [u8], prefix: usize) -> usize {
        // Both the printable-prefix probe and the CSI suffix probe enter here.
        if sink.vt52() {return 0;}
        let mut cursor = Self { bytes, prefix };
        sink.print_sgr_lines(&mut cursor);
        bytes.len() - cursor.bytes.len()
    }

    #[inline]
    pub fn take_ascii(&mut self) -> &'a str {
        let n = match std::mem::take(&mut self.prefix) {
            0 => printable_ascii_prefix(self.bytes),
            n => n,
        };
        let (text, tail) = self.bytes.split_at(n);
        self.bytes = tail;
        // SAFETY: the cursor and its initial prefix both use printable_ascii_prefix.
        unsafe { std::str::from_utf8_unchecked(text) }
    }

    #[inline]
    pub fn take_sgr<'p>(&mut self, params: &'p mut ParamBuffer) -> Option<Params<'p>> {
        let body = self.bytes.strip_prefix(b"\x1b[")?;
        params.clear();
        let (n, value) = short_fields(params, body);
        if body.get(n) != Some(&b'm') || params.is_full() {
            return None;
        }
        params.push(value, false);
        self.bytes = &body[n + 1..];
        Some(params.completed())
    }

    #[inline]
    pub fn take_crlf(&mut self) -> bool {
        let Some(rest) = self.bytes.strip_prefix(b"\r\n") else { return false };
        self.bytes = rest;
        true
    }
}

impl ByteParser {
    #[inline]
    pub(super) fn start_escape(&mut self) {
        self.intermediates.clear();
        self.ignored = false;
        self.del_padding = false;
        self.state = State::Escape;
    }

    #[inline]
    pub(super) fn enter_escape_from_ground(
        &mut self, sink: &mut impl EventSink, bytes: &[u8], pos: usize,
    ) -> usize {
        self.start_escape();
        if sink.vt52() {
            return pos + 1;
        }
        if bytes.get(pos + 1) == Some(&b'[') {
            let private = bytes.get(pos + 2) == Some(&b'?');
            let begin = pos + 2 + usize::from(private);
            let body = &bytes[begin..];
            self.params.clear();
            let (used, mut value) = short_fields(&mut self.params, body);
            let mut end = begin + used;
            // Four-digit DEC modes (including 2026) fit without saturation.
            // Keep longer numbers and incomplete headers in the ordinary parser.
            if private && !self.params.is_full()
                && let Some(&digit @ b'0'..=b'9') = bytes.get(end)
            {
                value = value * 10 + (digit - b'0') as u16;
                end += 1;
            }
            if let Some(&action @ 0x40..=0x7e) = bytes.get(end) && !self.params.is_full() {
                self.state = State::Ground;
                let inter = if private { &b"?"[..] } else { &[] };
                sink.csi_dispatch(&self.params.finish(&value), inter, false, action as char);
                let rest = &bytes[end + 1..];
                if action == b'm' && !private && rest.len() >= MIN_BATCH_LINES_BYTES && !sink.terminated() {
                    return end + 1 + SgrLines::dispatch(sink, rest, 0);
                }
                return end + 1;
            }
            if private {
                self.collect(b'?');
            }
            self.value = value;
            self.state = State::Csi(if used == 0 && !private { Phase::Entry } else { Phase::Parameters });
            end
        } else {
            pos + 1
        }
    }

    #[inline]
    pub(super) fn cancel_or_escape(&mut self, sink: &mut impl EventSink, byte: u8) {
        if byte == 0x1b {
            self.start_escape();
        } else {
            debug_assert!(matches!(byte, 0x18 | 0x1a));
            let string = matches!(self.state, State::Dcs(_) | State::DcsData | State::IgnoreDcs | State::Apc);
            self.state = State::Ground;
            if string {
                sink.cancel_string(byte);
            } else {
                sink.execute(byte);
            }
        }
    }

    fn collect(&mut self, byte: u8) {
        self.ignored |= self.intermediates.len() >= 2 || self.intermediates.try_push(byte).is_err();
    }

    pub(super) fn vt52_coordinate(&mut self, sink: &mut impl EventSink, b: u8) -> usize {
        match b {
            0x18 | 0x1a | 0x1b => self.cancel_or_escape(sink, b),
            0..=31 => sink.execute(b),
            _ => {
                if let State::Vt52Column(y) = self.state {
                    self.state = State::Ground;
                    sink.vt52_address(y, b - 32);
                } else {
                    self.state = State::Vt52Column(b - 32)
                }
            }
        }
        1
    }

    pub(super) fn escape<S: EventSink>(&mut self, sink: &mut S, bytes: &[u8]) -> usize {
        let byte = bytes[0];
        if self.state == State::Escape && byte >= 32 && sink.vt52() {
            self.state = if byte == b'Y' {
                State::Vt52Row
            } else {
                sink.esc_dispatch(&[], false, byte);
                State::Ground
            };
            return 1;
        }
        if self.state == State::DcsEscape {
            sink.finish_dcs(byte == b'\\');
            self.state = State::Escape;
        }
        if self.state == State::ApcEscape {
            // A split ST must commit exactly once. A different final starts
            // another escape sequence; keep the ordinary ESC dispatch below.
            sink.apc(if byte == b'\\' { Apc::End } else { Apc::Cancel });
            self.state = State::Escape;
        }
        match byte {
            0x18 | 0x1a | 0x1b => self.cancel_or_escape(sink, byte),
            0..=0x1f => sink.execute(byte),
            0x7f if S::DISPLAY_STRINGS => self.del_padding = true,
            0x7f..=0xff if S::DISPLAY_STRINGS => self.ignored = true,
            // A soft set has a two-byte intermediate name in addition to
            // its G-set selector. Do not expand CSI/DCS header grammar.
            0x20..=0x2f if self.intermediates.len() == 2
                && matches!(self.intermediates[0], b'('..=b'+' | b'-'..=b'/')
                && sink.c1_controls() => self.intermediates.push(byte),
            0x20..=0x2f => self.collect(byte),
            b'[' | b'P' if self.intermediates.is_empty() => {
                self.ignored |= byte == b'P' && self.del_padding;
                self.params.clear();
                self.value = 0;
                self.state = if byte == b'[' { State::Csi(Phase::Entry) } else { State::Dcs(Phase::Entry) };
            },
            b']' if self.intermediates.is_empty() => {
                self.state = if S::CAPTURE_OSC { State::Osc } else { State::DiscardOsc };
            },
            b'_' if self.intermediates.is_empty() => {
                sink.apc(Apc::Begin);
                self.state = State::Apc;
            },
            b'X' | b'^' if self.intermediates.is_empty() => self.state = State::IgnoreString,
            0x30..=0x7e => {
                // Only display charset designation and invocation tolerate padding.
                // In particular, a damaged ESC Z must never generate a device reply.
                let rejected = self.del_padding && !matches!((self.intermediates.as_slice(), byte),
                    ([b'('..=b'+' | b'-'..=b'/', ..], _)
                        | ([b'%'], b'@' | b'G' | b'8')
                        | ([], b'N' | b'O' | b'n' | b'o' | b'~' | b'}' | b'|'));
                sink.esc_dispatch(&self.intermediates, self.ignored || rejected, byte);
                self.state = State::Ground;
            },
            _ => (),
        }
        1
    }

    /// CSI and DCS share a header grammar. CSI executes embedded controls;
    /// DCS ignores them and waits for a string boundary after invalid headers.
    pub(super) fn header<const DCS: bool, S: EventSink>(
        &mut self, sink: &mut S, mut phase: Phase, bytes: &[u8],
    ) -> usize {
        let mut value = self.value;
        for (i, &byte) in bytes.iter().enumerate() {
            match byte {
                0x9c if DCS && sink.c1_controls() => {
                    self.state = State::Ground;
                    return i + 1;
                },
                0x80..=0xff if DCS && sink.c1_controls() => {
                    // A non-ASCII header cannot introduce a device query. Keep
                    // a split UTF-8 continuation out of the ST recovery path.
                    self.string_pending = crate::stream::utf8_tail_pending(&bytes[..=i], 0);
                    self.state = State::IgnoreDcs;
                    return i + 1;
                },
                0x18 | 0x1a | 0x1b => {
                    self.cancel_or_escape(sink, byte);
                    return i + 1;
                },
                0..=0x1f => {
                    if DCS {
                        self.ignored |= S::DISPLAY_STRINGS;
                    } else {
                        sink.execute(byte);
                    }
                },
                // Keep consuming the header through its final byte, but do not
                // dispatch a query assembled by skipping corrupt wire bytes.
                0x7f if !DCS && S::DISPLAY_STRINGS => self.del_padding = true,
                0x7f..=0xff if S::DISPLAY_STRINGS => self.ignored = true,
                0x40..=0x7e => {
                    if phase == Phase::Ignore {
                        self.state = State::Ground;
                    } else {
                        if self.params.is_full() {
                            self.ignored = true;
                        } else {
                            self.params.push(value, false);
                        }
                        let params = self.params.completed();
                        if DCS {
                            sink.hook(&params, &self.intermediates, self.ignored, byte as char);
                            self.state = State::DcsData;
                        } else {
                            // DEL padding is harmless in display edits, never in
                            // requests that could send a response back to the peer.
                            let rejected = self.del_padding && !match (byte, self.intermediates.as_slice()) {
                                (b'@'..=b'M' | b'P' | b'S' | b'T' | b'X' | b'Z'
                                    | b'\x60'..=b'b' | b'd'..=b'h' | b'l' | b'm' | b'r', [])
                                | (b'J' | b'K', [b'?']) | (b'q', [b' ']) => true,
                                (b'h' | b'l', [b'?']) => params.plain().is_some_and(|modes| {
                                    modes.iter().all(|&mode| matches!(mode, 6 | 7 | 12 | 25 | 47 | 1047 | 1049))
                                }),
                                _ => false,
                            };
                            sink.csi_dispatch(&params, &self.intermediates, self.ignored || rejected, byte as char);
                            self.state = State::Ground;
                        }
                    }
                    return i + 1;
                },
                0x20..=0x2f if phase != Phase::Ignore => {
                    self.collect(byte);
                    phase = Phase::Intermediate;
                },
                0x30..=0x3f if matches!(phase, Phase::Intermediate | Phase::Ignore) => {
                    if DCS {
                        self.state = State::IgnoreDcs;
                        return i + 1;
                    }
                    phase = Phase::Ignore;
                },
                0x3c..=0x3f if phase == Phase::Entry => {
                    self.collect(byte);
                    phase = Phase::Parameters;
                },
                0x3c..=0x3f => {
                    if DCS {
                        self.state = State::IgnoreDcs;
                        return i + 1;
                    }
                    phase = Phase::Ignore;
                },
                b'0'..=b';' => {
                    phase = Phase::Parameters;
                    if self.params.is_full() {
                        self.ignored = true;
                    } else if byte.is_ascii_digit() {
                        value = value.saturating_mul(10).saturating_add((byte - b'0') as u16);
                    } else {
                        self.params.push(value, byte == b':');
                        value = 0;
                    }
                },
                _ => (),
            }
        }
        self.value = value;
        self.state = if DCS { State::Dcs(phase) } else { State::Csi(phase) };
        bytes.len()
    }
}
