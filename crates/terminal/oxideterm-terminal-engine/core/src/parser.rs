pub(crate) use vte::LINE_BATCH_LIMIT;

use crate::stream::Verbatim;
use crate::{ansi::Processor, event::EventListener, screen::Term};
use web_time::Instant;
use zeroize::Zeroizing;

pub const OXIDETERM_REMOTE_METADATA_OSC: &str = "7719";
pub const EDITOR_CLIPBOARD_TEXT_LIMIT: usize = 64 * 1024;
// Clipboard text is encoded as three ASCII bytes per UTF-8 byte. Keep room
// for the typed envelope while preserving a fixed scanner allocation bound.
pub const EDITOR_PROTOCOL_PAYLOAD_LIMIT: usize = EDITOR_CLIPBOARD_TEXT_LIMIT * 3 + 1024;

/// Shell metadata must be observed at its original grid position. A consumed
/// OSC does not reach ANSI; private frames are never forwarded or recorded.
pub enum ShellEvent<'a> {
    Osc {
        payload: &'a [u8],
        handled: &'a mut bool,
    },
    HistoryTrimmed(usize),
    HistoryCleared,
}

#[derive(Default)]
struct OscCapture {
    // Keep one zeroized wire buffer. A private frame is never recorded, so
    // its tail beyond the shell payload limit can be discarded immediately.
    raw: Zeroizing<Vec<u8>>,
    pending_escape: bool,
    private: bool,
    terminator_len: usize,
}

impl OscCapture {
    fn new(introducer: &[u8]) -> Self {
        Self { raw: Zeroizing::new(introducer.to_vec()), ..Self::default() }
    }

    fn push_payload(&mut self, mut bytes: &[u8]) {
        let prefix_len = 2 + OXIDETERM_REMOTE_METADATA_OSC.len() + 1;
        if self.raw.len() < prefix_len {
            let n = (prefix_len - self.raw.len()).min(bytes.len());
            self.raw.extend_from_slice(&bytes[..n]);
            self.private = is_private_oxideterm_osc(&self.raw[2..]);
            bytes = &bytes[n..];
        }
        if self.private {
            let remaining = (2 + EDITOR_PROTOCOL_PAYLOAD_LIMIT).saturating_sub(self.raw.len());
            bytes = &bytes[..bytes.len().min(remaining)];
        }
        self.raw.extend_from_slice(bytes);
    }

    fn finish(&mut self, terminator: &[u8]) {
        self.raw.extend_from_slice(terminator);
        self.terminator_len = terminator.len();
    }
}

fn is_private_oxideterm_osc(payload: &[u8]) -> bool {
    payload
        .strip_prefix(OXIDETERM_REMOTE_METADATA_OSC.as_bytes())
        .is_some_and(|remaining| remaining.first() == Some(&b';'))
}

/// Only a validation of this exact slice can be used by the ANSI parser.
#[derive(Clone, Copy)]
pub struct ShellInput<'a> {
    bytes: &'a [u8],
    valid: Option<&'a str>,
    verbatim: Option<Verbatim<'a>>,
}

impl<'a> ShellInput<'a> {
    pub fn new(bytes: &'a [u8], valid: Option<&'a str>, proof: Option<Verbatim<'a>>) -> Self {
        Self {
            bytes,
            valid: valid.filter(|s| std::ptr::eq(s.as_bytes(), bytes)),
            verbatim: proof.filter(|scan| std::ptr::eq(scan.bytes(), bytes)),
        }
    }

    pub fn bytes(self) -> &'a [u8] {
        self.bytes
    }
}

#[derive(Default)]
pub struct TerminalParser {
    ansi: Processor,
    pending_osc: Option<OscCapture>,
    pending_escape: bool,
}

impl TerminalParser {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn deadline(&self) -> Option<Instant> {
        self.ansi.sync_timeout().sync_timeout()
    }

    pub fn sync_bytes_count(&self) -> usize {
        self.ansi.sync_bytes_count()
    }

    pub fn stop_sync<T: EventListener>(&mut self, term: &mut Term<T>) -> bool {
        let before = term.saved_history_clears;
        self.ansi.stop_sync(term);
        term.saved_history_clears != before
    }

    /// Preserve entire contiguous spans for the batch parser, including ANSI
    /// boundaries and partial UTF-8 sequences split across transport reads.
    #[inline]
    pub fn advance<T: EventListener>(&mut self, term: &mut Term<T>, bytes: &[u8]) {
        self.ansi.advance(term, bytes);
    }

    /// Display-only hosts consume the same frame boundaries without running
    /// shell hooks or creating a recording buffer.
    pub fn advance_framed<T: EventListener>(&mut self, term: &mut Term<T>, input: ShellInput<'_>) {
        if let Some(payload) = input.verbatim.and_then(Verbatim::osc_payload) {
            self.ansi.advance_osc(term, input.bytes, payload);
        } else if let Some(text) = input.valid {
            self.ansi.advance_utf8(term, text);
        } else {
            self.advance(term, input.bytes);
        }
    }

    /// Return whether the stream contained a complete or partial OSC boundary.
    /// Only the optional recording sink receives the non-private wire bytes.
    pub fn advance_shell<T: EventListener>(
        &mut self,
        term: &mut Term<T>,
        input: ShellInput<'_>,
        mut recordable: Option<&mut Vec<u8>>,
        emit: &mut impl FnMut(&Term<T>, ShellEvent<'_>),
    ) -> bool {
        let bytes = input.bytes;
        if bytes.is_empty() {
            for _ in 0..std::mem::take(&mut term.saved_history_clears) {
                emit(term, ShellEvent::HistoryCleared);
            }
            return false;
        }
        // A host-side clear outside this stream is not a peer command.
        term.saved_history_clears = 0;
        if !self.pending_escape && self.pending_osc.is_none()
            && let Some(scan) = input.verbatim
        {
            if let Some(payload) = scan.osc_payload() {
                self.dispatch_osc(term, bytes, payload, recordable, emit);
                return true;
            }
            self.advance_terminal_bytes(term, input, recordable, emit);
            return false;
        }
        let mut changed = false;
        let mut index = 0usize;
        let mut normal_start = 0usize;

        if self.pending_escape && !bytes.is_empty() {
            self.pending_escape = false;
            if bytes[0] == b']' {
                // Keep an OSC introducer split across transport packets out of
                // the terminal parser until its protocol ownership is known.
                self.pending_osc = Some(OscCapture::new(&[0x1b, b']']));
                index = 1;
                normal_start = 1;
                changed = true;
            } else {
                self.advance_terminal_bytes(term, ShellInput::new(&[0x1b], None, None), recordable.as_deref_mut(), emit);
            }
        }

        while index < bytes.len() {
            if self.pending_osc.is_some() {
                if normal_start < index {
                    self.advance_terminal_bytes(
                        term,
                        ShellInput::new(&bytes[normal_start..index], input.valid.and_then(|s| s.get(normal_start..index)), None),
                        recordable.as_deref_mut(),
                        emit,
                    );
                }
                let consumed = self.continue_osc_capture(
                    term,
                    &bytes[index..],
                    recordable.as_deref_mut(),
                    emit,
                );
                changed = true;
                index += consumed;
                normal_start = index;
                continue;
            }

            let Some(offset) = memchr::memchr(0x1b, &bytes[index..]) else {
                break;
            };
            index += offset;
            if bytes[index] == 0x1b {
                if bytes.get(index + 1) == Some(&b']') {
                    if normal_start < index {
                        self.advance_terminal_bytes(
                            term,
                            ShellInput::new(&bytes[normal_start..index], input.valid.and_then(|s| s.get(normal_start..index)), None),
                            recordable.as_deref_mut(),
                            emit,
                        );
                    }
                    // OSC payload bytes are opaque metadata, not terminal CSI.
                    if let Some(frame) = Verbatim::scan_osc(&bytes[index..])
                        && let Some(payload) = frame.osc_payload()
                    {
                        self.dispatch_osc(term, frame.bytes(), payload, recordable.as_deref_mut(), emit);
                        index += frame.bytes().len();
                    } else {
                        self.pending_osc = Some(OscCapture::new(&[0x1b, b']']));
                        index += 2;
                    }
                    normal_start = index;
                    changed = true;
                    continue;
                }
                if index + 1 == bytes.len() {
                    if normal_start < index {
                        self.advance_terminal_bytes(
                            term,
                            ShellInput::new(&bytes[normal_start..index], input.valid.and_then(|s| s.get(normal_start..index)), None),
                            recordable.as_deref_mut(),
                            emit,
                        );
                    }
                    self.pending_escape = true;
                    index += 1;
                    normal_start = index;
                    changed = true;
                    continue;
                }
            }

            index += 1;
        }

        if normal_start < bytes.len() {
            self.advance_terminal_bytes(term, ShellInput::new(&bytes[normal_start..], input.valid.and_then(|s| s.get(normal_start..)), None), recordable, emit);
        }

        changed
    }

    fn advance_terminal_bytes<T: EventListener>(
        &mut self,
        term: &mut Term<T>,
        input: ShellInput<'_>,
        recordable: Option<&mut Vec<u8>>,
        emit: &mut impl FnMut(&Term<T>, ShellEvent<'_>),
    ) {
        if let Some(recordable) = recordable {
            recordable.extend_from_slice(input.bytes);
        }
        let scrolled_out_before = term.primary_scrolled_out_lines();
        self.advance_framed(term, input);
        let trimmed = term
            .primary_scrolled_out_lines()
            .wrapping_sub(scrolled_out_before);
        if trimmed != 0 {
            emit(term, ShellEvent::HistoryTrimmed(trimmed));
        }
        for _ in 0..std::mem::take(&mut term.saved_history_clears) {
            emit(term, ShellEvent::HistoryCleared);
        }
    }

    fn dispatch_osc<T: EventListener>(
        &mut self,
        term: &mut Term<T>,
        raw: &[u8],
        payload: &[u8],
        recordable: Option<&mut Vec<u8>>,
        emit: &mut impl FnMut(&Term<T>, ShellEvent<'_>),
    ) {
        let private = is_private_oxideterm_osc(payload);
        if !private && let Some(recordable) = recordable {
            recordable.extend_from_slice(raw);
        }
        let mut handled = false;
        emit(term, ShellEvent::Osc {
            payload: &payload[..payload.len().min(EDITOR_PROTOCOL_PAYLOAD_LIMIT)],
            handled: &mut handled,
        });
        if !private && !handled {
            self.ansi.advance_osc(term, raw, payload);
        }
    }

    fn continue_osc_capture<T: EventListener>(
        &mut self,
        term: &mut Term<T>,
        bytes: &[u8],
        recordable: Option<&mut Vec<u8>>,
        emit: &mut impl FnMut(&Term<T>, ShellEvent<'_>),
    ) -> usize {
        let Some(capture) = self.pending_osc.as_mut() else {
            return 0;
        };

        let mut index = 0usize;
        let mut terminated = false;
        if capture.pending_escape && !bytes.is_empty() {
            capture.pending_escape = false;
            if bytes[0] == b'\\' {
                capture.finish(&[0x1b, b'\\']);
                index = 1;
                terminated = true;
            } else {
                capture.push_payload(&[0x1b]);
            }
        }
        while index < bytes.len() && !terminated {
            let run_len =
                memchr::memchr2(0x07, 0x1b, &bytes[index..]).unwrap_or(bytes.len() - index);
            capture.push_payload(&bytes[index..index + run_len]);
            index += run_len;
            if index == bytes.len() {
                break;
            }
            let byte = bytes[index];
            if byte == 0x07 {
                capture.finish(&[byte]);
                index += 1;
                break;
            }
            if byte == 0x1b && bytes.get(index + 1) == Some(&b'\\') {
                capture.finish(&[0x1b, b'\\']);
                index += 2;
                break;
            }
            if byte == 0x1b && index + 1 == bytes.len() {
                capture.pending_escape = true;
                index += 1;
                break;
            }

            capture.push_payload(&[byte]);
            index += 1;
        }

        if capture.terminator_len != 0 {
            if let Some(capture) = self.pending_osc.take() {
                let payload = &capture.raw[2..capture.raw.len() - capture.terminator_len];
                self.dispatch_osc(term, &capture.raw, payload, recordable, emit);
            }
        } else if self.pending_osc.as_ref().is_some_and(|capture| {
            !capture.private && capture.raw.len() > EDITOR_PROTOCOL_PAYLOAD_LIMIT + 8
        }) && let Some(capture) = self.pending_osc.take()
        {
            if let Some(recordable) = recordable {
                recordable.extend_from_slice(&capture.raw);
            }
            self.advance(term, &capture.raw);
        }

        index
    }
}
