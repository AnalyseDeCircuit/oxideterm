// SPDX-License-Identifier: Apache-2.0
// Adapted from alacritty/vte 0.15 and OxideTerm's batched scanner (fe40ce349).
// See ../../../NOTICE for the upstream revision and modification history.

use std::str;

use super::scan::{printable_ascii_prefix, printable_utf8_prefix};
use super::{ArrayVec, ByteParser, EventSink, SgrLines};
use crate::parser::LINE_BATCH_LIMIT;

const MIN_BATCH_TEXT_BYTES: usize = 4;
pub(super) const MIN_BATCH_LINES_BYTES: usize = 128;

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
    const SHORT_STRIDE: usize = 16;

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
            if run.ends.len() == 1 && run.end <= Self::SHORT_STRIDE && bytes.len() >= MIN_BATCH_LINES_BYTES {
                run.extend_short_lines(bytes, run.end);
            }
            run.scanned += printable_ascii_prefix(&bytes[run.end..]);
        }
        run
    }

    // A packet may start mid-line. Probe the next complete record for the stride,
    // then validate sixteen records at once. A miss consumes nothing in that group.
    #[inline]
    fn extend_short_lines(&mut self, bytes: &[u8], first_stride: usize) {
        const LANES: usize = AsciiRun::SHORT_STRIDE;
        static PATTERNS: [[u8; LANES * LANES]; LANES + 1] = {
            let mut patterns = [[b' '; LANES * LANES]; LANES + 1];
            let mut stride = 2;
            while stride <= LANES {
                let mut end = stride;
                while end <= stride * LANES {
                    patterns[stride][end - 2] = b'\r';
                    patterns[stride][end - 1] = b'\n';
                    end += stride;
                }
                stride += 1;
            }
            patterns
        };
        let stride = if bytes[self.end..].get(first_stride - 2..first_stride) == Some(b"\r\n") {
            first_stride
        } else {
            let width = printable_ascii_prefix(&bytes[self.end..self.end + LANES]);
            if width > LANES - 2 {
                return;
            }
            width + 2
        };
        let size = stride * LANES;
        let expected = &PATTERNS[stride][..size];
        let offsets: [usize; LANES] = std::array::from_fn(|i| (i + 1) * stride);
        for batch in bytes[self.end..].chunks_exact(size) {
            if self.ends.len() + LANES >= LINE_BATCH_LIMIT {
                break;
            }
            // Only printable bytes become spaces. NUL, DEL, ESC, high bytes and
            // misplaced CR/LF must all reach the ordinary parser unchanged.
            if !super::scan::matches_lines(batch, expected) {
                break;
            }
            let ends = offsets.map(|n| self.end + n);
            self.ends.try_extend_from_slice(&ends).unwrap();
            self.max_len = self.max_len.max(stride - 2);
            self.end += size;
            self.scanned = self.end;
        }
    }
}

impl ByteParser {
    fn c1(&mut self, sink: &mut impl EventSink, code: u8) {
        match code {
            0x90 | 0x98 | 0x9b | 0x9d..=0x9f => {
                self.start_escape();
                self.escape(sink, &[code - 64]);
            }
            0x84 | 0x85 | 0x88 | 0x8d..=0x8f | 0x96 | 0x97 => {
                sink.esc_dispatch(&[], false, code - 64);
            }
            _ => sink.execute(code),
        }
    }

    pub(super) fn legacy_byte(&mut self, sink: &mut impl EventSink, b: u8) -> usize {
        // DECNRCM applies only inside the explicit ISO 2022 decoder. Never
        // turn the high bit of untrusted data into an escape or another C0.
        if sink.national_encoding() && b >= 0x80 {
            if let c @ 0x20..=0x7e = b & 0x7f {
                sink.print(char::from(c));
            }
            return 1;
        }
        match b {
            27 => self.start_escape(),
            0x80..=0x9f if sink.c1_controls() => self.c1(sink, b),
            0x20..=0x7e | 0xa0..=0xff => sink.print(char::from(b)),
            _ => sink.execute(b),
        }
        1
    }

    // An escape or the end of the packet after a single printable span
    // (with an optional CRLF) needs no multi-line index. On a miss, hand
    // the proven prefix to the line scanner rather than starting over.
    #[inline]
    fn probe_record<P: EventSink>(&mut self, performer: &mut P, bytes: &[u8]) -> GroundProbe {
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
    pub(super) fn advance_valid_ground<P: EventSink>(&mut self, performer: &mut P, text: &str) -> usize {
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

    // Ground can stop only at ESC. Reuse validated bytes up to that point,
    // including across errors, instead of repeatedly searching the suffix.
    #[inline]
    pub(super) fn advance_ground<P: EventSink>(&mut self, performer: &mut P, bytes: &[u8]) -> usize {
        let num_bytes = bytes.len();
        if bytes[0] == 0x1b {
            return self.enter_escape_from_ground(performer, bytes, 0);
        }

        let prefix = match self.probe_record(performer, bytes) {
            GroundProbe::Consumed(used) => return used,
            GroundProbe::PrintablePrefix(n) => n,
        };

        let mut plain_chars = num_bytes;
        let mut offset = 0;
        // Keep the ESC boundary even across malformed input. Restarting the
        // escape search after each rejected byte is quadratic on binary data.
        while offset < plain_chars {
            let span = &bytes[offset..plain_chars];
            let ascii = if offset == 0 {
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
            Self::dispatch_ground_str(performer, text, ascii);
            offset += valid;
            let Some(error) = error else { break };
            if let Some(len) = error.error_len() {
                if len == 1 && bytes[offset] <= 0x9f {
                    // Never reinterpret a continuation byte of a valid UTF-8 scalar.
                    if performer.c1_controls() {
                        let code = bytes[offset];
                        self.c1(performer, code);
                        if matches!(code, 0x90 | 0x98 | 0x9b | 0x9d..=0x9f) {
                            return offset + 1;
                        }
                        offset += 1;
                        continue;
                    }
                    performer.execute(bytes[offset]);
                } else {
                    performer.print('�');
                }
                offset += len;
            } else if plain_chars < num_bytes {
                // An escape interrupts the incomplete codepoint.
                performer.print('�');
                self.start_escape();
                return plain_chars + 1;
            } else {
                self.partial.try_extend_from_slice(&bytes[offset..]).unwrap();
                return num_bytes;
            }
        }

        if plain_chars < num_bytes {
            self.enter_escape_from_ground(performer, bytes, plain_chars)
        } else {
            plain_chars
        }
    }

    /// Consume only the bytes completing the original scalar. A noncontinuation
    /// (especially ESC) belongs to the next transition, even on invalid input.
    pub(super) fn resume_utf8(&mut self, sink: &mut impl EventSink, bytes: &[u8]) -> usize {
        let pending = self.partial.len();
        let width = match self.partial[0] {
            0xc2..=0xdf => 2,
            0xe0..=0xef => 3,
            _ => 4,
        };
        let n = bytes.len().min(width - pending);
        self.partial.try_extend_from_slice(&bytes[..n]).unwrap();
        let used = match str::from_utf8(&self.partial) {
            Ok(text) => {
                let c = text.chars().next().unwrap();
                if matches!(c, '\u{80}'..='\u{9f}') {
                    sink.execute(c as u8);
                } else {
                    sink.print(c);
                }
                n
            },
            Err(err) => {
                let Some(len) = err.error_len() else { return n };
                sink.print('�');
                len - pending
            },
        };
        self.partial.clear();
        used
    }

    #[inline]
    fn dispatch_ground_str<P: EventSink>(performer: &mut P, mut text: &str, mut ascii: AsciiRun) {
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

    // After an exceptional record, resume line classification at the next
    // line boundary without first searching for LF over the same bytes.
    #[inline]
    fn ground_dispatch<P: EventSink, const UNTIL_LF: bool>(performer: &mut P, text: &str) -> usize {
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
    fn dispatch_printable_text<P: EventSink>(performer: &mut P, text: &str, known_ascii: bool) {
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
    fn dispatch_line_run<P: EventSink>(performer: &mut P, text: &str, ascii: AsciiRun) -> usize {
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

#[test]
fn short_line_batches_stop_before_nonprinting_bytes_and_partial_delimiters() {
    let mut packet = b"x\r\n".to_vec();
    packet.extend(b"12345678\r\n".repeat(LINE_BATCH_LIMIT));
    let run = AsciiRun::scan(&packet);
    let expected: Vec<_> = (0..LINE_BATCH_LIMIT).map(|i| 3 + i * 10).collect();
    assert_eq!(run.ends.as_slice(), expected);
    assert_eq!(run.scanned, expected[LINE_BATCH_LIMIT - 1]);
    assert_eq!(run.max_len, 8);

    // Break the second group after a full one. No unverified byte may be
    // included in the prefix later passed to from_utf8_unchecked.
    for byte in [0, 9, 10, 13, 27, 127, 128, 255] {
        let mut mixed = packet.clone();
        let index = 3 + 25 * 10 + 4;
        mixed[index] = byte;
        let run = AsciiRun::scan(&mixed);
        assert_eq!(run.scanned, index, "byte {byte}");
        assert_eq!(run.ends.as_slice(), &expected[..26]);
    }
    let split = AsciiRun::scan(&packet[..3 + 32 * 10 + 9]);
    assert_eq!(split.scanned, 3 + 32 * 10 + 8);
    assert_eq!(split.ends.as_slice(), &expected[..33]);
}
