//! String framing after graphics ingress. Supported Kitty and Sixel packets
//! never need a second decoder, nor should their payloads reach observers.

use zeroize::{Zeroize, Zeroizing};

use super::scan::osc_prefix;
use crate::stream::{St, raw_st, utf8_tail_pending};
use super::{Apc, ArrayVec, ByteParser, EventSink, State};

const FIELD_LIMIT: usize = 16;
const RETAIN_LIMIT: usize = 64 * 1024;
// Metadata is not a file transport. OSC 52 may carry large Base64 payloads;
// preserve the existing 128 MiB encoded envelope of graphics ingress.
const METADATA_LIMIT: usize = 1024 * 1024;
pub(in crate::parser) const CLIPBOARD_LIMIT: usize = 128 * 1024 * 1024;

#[derive(Clone, Default)]
pub(super) struct Osc {
    raw: Zeroizing<Vec<u8>>,
    ends: ArrayVec<usize, FIELD_LIMIT>,
}

impl Osc {
    /// The command number itself can straddle reads or ignored C0 bytes.
    /// Count the same logical payload for borrowed and assembled frames.
    #[inline]
    fn accepts(&self, tail: &[u8]) -> bool {
        let len = self.raw.len() + tail.len();
        len <= METADATA_LIMIT || len <= self.limit(tail)
    }

    #[inline]
    fn limit(&self, tail: &[u8]) -> usize {
        if self.raw.iter().chain(tail).take(3).eq(b"52;") {
            CLIPBOARD_LIMIT
        } else {
            METADATA_LIMIT
        }
    }

    // These extensions always used atomic delivery, including for raw sinks.
    fn requires_commit(&self, tail: &[u8]) -> bool {
        let mut prefix = [0; 5];
        for (out, byte) in prefix.iter_mut().zip(self.raw.iter().chain(tail)) {
            *out = *byte;
        }
        matches!(&prefix, b"5522;" | b"7577;" | b"7501;" | b"3008;")
            || prefix.starts_with(b"66;")
            || prefix.starts_with(b"9;4;")
    }

    fn append(&mut self, bytes: &[u8]) {
        // Vec growth from an unaligned first chunk could otherwise overshoot
        // the budget by almost a factor of two.
        let capacity = self.raw.capacity();
        if bytes.len() > capacity - self.raw.len() {
            let limit = self.limit(bytes);
            if capacity > limit / 2 {
                let remaining = limit - self.raw.len();
                self.raw.reserve_exact(remaining);
            }
        }
        self.raw.extend_from_slice(bytes);
    }

    fn reset(&mut self) {
        self.ends.clear();
        if self.raw.capacity() > RETAIN_LIMIT {
            self.raw = Zeroizing::default();
        } else {
            self.raw.as_mut_slice().zeroize();
            self.raw.clear();
        }
    }

    /// Retain separators in the wire span. This lets complete strings use
    /// the same offsets as fragments without reconstructing the payload.
    fn dispatch(&mut self, sink: &mut impl EventSink, last: &[u8], bell: bool) {
        let payload = if self.raw.is_empty() {
            last
        } else {
            self.append(last);
            &self.raw
        };
        // Free-form tails are not lists. Never truncate a URL or a title
        // just because the text itself contains separators.
        let code = &payload[..self.ends.first().copied().unwrap_or(payload.len())];
        let ends = if code == b"66" || (self.ends.is_full() && code == b"8") {
            &self.ends[..self.ends.len().min(2)]
        } else if self.ends.is_full() && matches!(code, b"0" | b"2") {
            &self.ends[..1]
        } else if self.ends.is_full() && matches!(code, b"4" | b"5" | b"21" | b"104" | b"105" | b"3008") {
            // Common frames stay on the stack. Bound the exceptional index
            // separately from the wire limit; reject overflow as a unit.
            const MAX_FIELDS: usize = 4096;
            let many: Vec<_> = payload.split(|b| *b == b';').take(MAX_FIELDS + 1).collect();
            if many.len() <= MAX_FIELDS {
                sink.osc_dispatch(&many, bell);
            }
            self.reset();
            return;
        } else {
            &self.ends[..]
        };
        let mut start = 0;
        let mut fields = ArrayVec::<&[u8], FIELD_LIMIT>::new();
        for &end in ends {
            fields.push(&payload[start..end]);
            start = end + 1;
        }
        if !fields.is_full() {
            fields.push(&payload[start..]);
        }
        sink.osc_dispatch(&fields, bell);
        drop(fields);
        self.reset();
    }
}

impl ByteParser {
    /// Frames from shell integration may bypass assembly only between
    /// controls. On rejection the caller still owns every original byte.
    #[must_use]
    pub(crate) fn try_dispatch_osc(&mut self, sink: &mut impl EventSink, payload: &[u8], bell: bool) -> bool {
        if !self.at_boundary() || !self.osc.accepts(payload) {
            return false;
        }
        let mut i = 0;
        loop {
            i += osc_prefix(&payload[i..]);
            match payload.get(i) {
                None => {
                    self.osc.dispatch(sink, payload, bell);
                    return true;
                },
                Some(b';') => {
                    let _ = self.osc.ends.try_push(i);
                    i += 1;
                },
                _ => {
                    self.osc.ends.clear();
                    return false;
                },
            }
        }
    }

    pub(super) fn finish_osc_escape(&mut self, sink: &mut impl EventSink, bytes: &[u8]) -> usize {
        if bytes[0] == b'\\' {
            self.osc.dispatch(sink, &[], false);
            self.state = State::Ground;
            1
        } else {
            self.osc.reset();
            self.start_escape();
            self.escape(sink, bytes)
        }
    }

    pub(super) fn osc_bytes<S: EventSink>(&mut self, sink: &mut S, bytes: &[u8]) -> usize {
        let mut start = 0;
        let mut i = 0;
        loop {
            let end = i + osc_prefix(&bytes[i..]);
            i = if sink.c1_controls() && sink.legacy_encoding() {
                memchr::memchr(0x9c, &bytes[i..end]).map_or(end, |n| n + i)
            } else if sink.c1_controls() {
                raw_st(&bytes[i..end], utf8_tail_pending(&self.osc.raw, 0)).map_or(end, |n| n + i)
            } else { end };
            if !self.osc.accepts(&bytes[start..i]) {
                // Never deliver a truncated title, hyperlink or clipboard
                // operation. Keep the terminator for the recovery transition.
                self.osc.reset();
                self.state = State::DiscardOsc;
                return i;
            }
            match bytes.get(i) {
                None => {
                    self.osc.append(&bytes[start..]);
                    return i;
                },
                Some(b';') => {
                    let _ = self.osc.ends.try_push(self.osc.raw.len() + (i - start));
                },
                Some(0x9c) => {
                    self.osc.dispatch(sink, &bytes[start..i], false);
                    self.state = State::Ground;
                    return i + 1;
                },
                Some(0x07) => {
                    self.osc.dispatch(sink, &bytes[start..i], true);
                    self.state = State::Ground;
                    return i + 1;
                },
                Some(&byte @ (0x18 | 0x1a | 0x1b)) if !S::DISPLAY_STRINGS
                    && !self.osc.requires_commit(&bytes[start..i]) =>
                {
                    self.osc.dispatch(sink, &bytes[start..i], false);
                    self.cancel_or_escape(sink, byte);
                    return i + 1;
                },
                Some(0x1b) => {
                    self.osc.append(&bytes[start..i]);
                    self.state = State::OscEscape;
                    return i + 1;
                },
                Some(&byte @ (0x18 | 0x1a)) => {
                    self.osc.reset();
                    self.cancel_or_escape(sink, byte);
                    return i + 1;
                },
                _ => {
                    // Other C0 controls are discarded inside an OSC.
                    self.osc.append(&bytes[start..i]);
                    start = i + 1;
                },
            }
            i += 1;
        }
    }

    pub(super) fn discard_osc(&mut self, sink: &mut impl EventSink, bytes: &[u8]) -> usize {
        let end = memchr::memchr3(0x07, 0x18, 0x1b, bytes).unwrap_or(bytes.len());
        let i = memchr::memchr(0x1a, &bytes[..end]).unwrap_or(end);
        let i = if sink.c1_controls() && sink.legacy_encoding() {
            memchr::memchr(0x9c, &bytes[..i]).unwrap_or(i)
        } else if sink.c1_controls() {
            raw_st(&bytes[..i], self.string_pending).unwrap_or(i)
        } else { i };
        self.string_pending=if i == bytes.len(){utf8_tail_pending(bytes,self.string_pending)} else {0};
        match bytes.get(i) {
            None => return i,
            Some(0x07 | 0x9c) => self.state = State::Ground,
            Some(&byte) => self.cancel_or_escape(sink, byte),
        }
        i + 1
    }

    pub(super) fn dcs_bytes<S: EventSink>(&mut self, sink: &mut S, bytes: &[u8]) -> usize {
        for (i, &byte) in bytes.iter().enumerate() {
            if byte == 0x9c && S::DISPLAY_STRINGS {
                if !sink.c1_controls() {
                    sink.put(byte);
                    continue;
                }
                if !sink.legacy_encoding() {
                    let pending = utf8_tail_pending(&bytes[..i], self.string_pending);
                    match self.st_tail.check(pending, &bytes[i..]) {
                        St::Data => {
                            sink.put(byte);
                            continue;
                        },
                        St::Pending => {
                            self.string_pending = pending;
                            return bytes.len();
                        },
                        St::End => (),
                    }
                }
            }
            match byte {
                0x18 | 0x1a | 0x1b | 0x9c => {
                    self.string_pending = 0;
                    sink.unhook();
                    if byte == 0x1b {
                        self.start_escape();
                        self.state = State::DcsEscape;
                        return i + 1;
                    }
                    sink.finish_dcs(byte == 0x9c);
                    if byte == 0x9c {
                        self.state = State::Ground;
                    } else {
                        self.cancel_or_escape(sink, byte);
                    }
                    return i + 1;
                },
                // Never join the two sides of a damaged device query.
                0x7f => sink.finish_dcs(false),
                0x80..=0xff if !S::DISPLAY_STRINGS => sink.finish_dcs(false),
                _ => sink.put(byte),
            }
        }
        self.string_pending = utf8_tail_pending(bytes, self.string_pending);
        bytes.len()
    }

    /// APC borrows each run directly. SOS/PM and malformed DCS only need
    /// boundary tracking, never an application command callback.
    pub(super) fn string_bytes<const APC: bool>(&mut self, sink: &mut impl EventSink, bytes: &[u8]) -> usize {
        let end = memchr::memchr3(0x18, 0x1a, 0x1b, bytes).unwrap_or(bytes.len());
        let i = if sink.c1_controls() {
            crate::stream::string_end(bytes, end, self.string_pending, sink.legacy_encoding(), &mut self.st_tail)
        } else { end };
        self.string_pending = if i == bytes.len() || self.st_tail.pending() {
            utf8_tail_pending(&bytes[..i], self.string_pending)
        } else { 0 };
        if APC && i != 0 {
            sink.apc(Apc::Data(&bytes[..i]));
        }
        if self.st_tail.pending() { return bytes.len(); }
        let Some(&byte) = bytes.get(i) else { return i };
        if byte == 0x9c {
            if APC { sink.apc(Apc::End); }
            self.state = State::Ground;
        } else if APC && byte == 0x1b {
            self.start_escape();
            self.state = State::ApcEscape;
        } else {
            if APC {
                sink.apc(Apc::Cancel);
            }
            self.cancel_or_escape(sink, byte);
        }
        i + 1
    }
}

#[test]
fn oversized_osc_releases_storage_and_resumes_without_partial_dispatch() {
    #[derive(Default)]
    struct Observed {
        fields: Vec<Vec<u8>>,
        text: String,
    }
    impl EventSink for Observed {
        fn print(&mut self, c: char) {
            self.text.push(c);
        }
        fn print_text(&mut self, text: &str) {
            self.text.push_str(text);
        }
        fn print_indexed_lines(&mut self, text: &str, _: &[usize], _: Option<usize>) {
            self.text.push_str(text);
        }
        fn osc_dispatch(&mut self, fields: &[&[u8]], _: bool) {
            self.fields.extend(fields.iter().map(|field| field.to_vec()));
        }
    }

    let mut parser = ByteParser::default();
    let mut sink = Observed::default();
    let mut body = vec![b'x'; METADATA_LIMIT];
    body[..2].copy_from_slice(b"2;");
    parser.advance(&mut sink, b"\x1b]");
    parser.advance(&mut sink, &body);
    parser.advance(&mut sink, b"\x07");
    assert_eq!(sink.fields[0], b"2");
    assert_eq!(sink.fields[1].as_slice(), &body[2..]);
    sink.fields.clear();
    body.push(b'y');
    assert!(!parser.try_dispatch_osc(&mut sink, &body, true));
    for end in [&b"\x07"[..], b"\x1b\\", b"\x18", b"\x1a", b"\x1b[0m"] {
        parser.advance(&mut sink, b"\x1b]");
        parser.advance(&mut sink, &body[..METADATA_LIMIT]);
        parser.advance(&mut sink, b"y");
        assert!(parser.osc.raw.capacity() <= RETAIN_LIMIT);
        assert!(!parser.at_boundary());
        parser.advance(&mut sink, b"discarded");
        for byte in end {
            parser.advance(&mut sink, std::slice::from_ref(byte));
        }
        parser.advance(&mut sink, b"ok\x1b]2;new\x07");
        assert_eq!(sink.text, "ok");
        assert_eq!(sink.fields, [b"2".to_vec(), b"new".to_vec()]);
        sink = Observed::default();
    }
    // A split clipboard command has its own larger encoded allowance.
    body.truncate(METADATA_LIMIT);
    body.fill(b'A');
    parser.advance(&mut sink, b"\x1b]5");
    parser.advance(&mut sink, b"2;c;");
    parser.advance(&mut sink, &body);
    parser.advance(&mut sink, b"\x07");
    assert_eq!(sink.fields, [b"52".to_vec(), b"c".to_vec(), body]);
}
