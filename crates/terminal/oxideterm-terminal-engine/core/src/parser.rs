mod backend;
mod events;
mod params;
mod state;
#[cfg(test)]
mod tests;

pub use backend::{ByteParser, SgrLines};
pub use events::{Apc, EventSink};
pub use params::{ParamBuffer, Params, ParamsIter};
use state::{CapturedOsc, OscCapture, ShellState, is_private_oxideterm_osc};

pub(crate) const LINE_BATCH_LIMIT: usize = 256;

use crate::stream::{TextObserver, Verbatim};
use crate::{ansi::Processor, event::EventListener, screen::Term};
use web_time::Instant;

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

/// Only a validation of this exact slice can be used by the ANSI parser.
#[derive(Clone, Copy)]
pub struct ShellInput<'a> {
    bytes: &'a [u8],
    valid: Option<&'a str>,
    verbatim: Option<Verbatim<'a>>,
    flush: bool,
}

impl<'a> ShellInput<'a> {
    pub fn new(bytes: &'a [u8], valid: Option<&'a str>, proof: Option<Verbatim<'a>>) -> Self {
        Self {
            bytes,
            flush: false,
            valid: valid.filter(|s| std::ptr::eq(s.as_bytes(), bytes)),
            verbatim: proof.filter(|scan| std::ptr::eq(scan.bytes(), bytes)),
        }
    }

    pub fn sync_flush() -> Self {
        Self { bytes: &[], valid: None, verbatim: None, flush: true }
    }

    pub fn bytes(self) -> &'a [u8] {
        self.bytes
    }
}

#[derive(Default)]
pub struct TerminalParser {
    ansi: Processor,
    visibility: crate::stream::Visibility,
    shell: ShellState,
    shell_utf8: u8,
    recording: state::Recording,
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

    pub fn sync_buffer_capacity(&self) -> usize {
        self.ansi.sync_buffer_capacity()
    }

    pub fn release_idle_sync_buffer(&mut self) {
        self.ansi.release_idle_sync_buffer();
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
        term.update_indicator();
    }

    /// Display-only hosts consume the same frame boundaries without running
    /// shell hooks or creating a recording buffer.
    pub fn advance_framed<T: EventListener>(&mut self, term: &mut Term<T>, input: ShellInput<'_>) {
        if input.flush {
            self.ansi.stop_sync(term);
        } else if let Some(payload) = input.verbatim.and_then(Verbatim::osc_payload) {
            self.ansi.advance_osc(term, input.bytes, payload, &mut ());
        } else {
            self.ansi.advance_inner(term, input.bytes, input.valid, &mut ());
        }
        term.update_indicator();
    }

    fn advance_observed<T: EventListener>(
        &mut self, term: &mut Term<T>, input: ShellInput<'_>, observer: &mut dyn TextObserver,
    ) {
        let observer = &mut crate::stream::Visible { state: &mut self.visibility, sink: observer };
        if input.flush {
            self.ansi.stop_sync_observed(term, observer);
        } else if let Some(payload) = input.verbatim.and_then(Verbatim::osc_payload) {
            self.ansi.advance_osc(term, input.bytes, payload, observer);
        } else {
            self.ansi.advance_inner(term, input.bytes, input.valid, observer);
        }
        term.update_indicator();
    }

    /// Only plain, committed records can bypass the prompt observer. The
    /// last LF proves that no candidate prefix survives for a later packet.
    pub fn independent_log_lines(&self, input: ShellInput<'_>) -> bool {
        input.bytes.last() == Some(&b'\n')
            && matches!(self.shell, ShellState::Idle)
            && self.visibility == crate::stream::Visibility::Text
            && self.ansi.at_text_boundary()
            && input.valid.is_some_and(|text| match input.verbatim {
                Some(scan) if scan.escape => false,
                Some(scan) if scan.ascii => memchr::memchr(b':', input.bytes).is_none(),
                _ => memchr::memchr3(0x1b, b':', 0xc2, input.bytes).is_none() && !text.contains('：'),
            })
    }

    /// Return whether the stream contained a complete or partial OSC boundary.
    /// Only the optional recording sink receives the non-private wire bytes.
    pub fn advance_shell<T: EventListener>(
        &mut self,
        term: &mut Term<T>,
        input: ShellInput<'_>,
        recordable: Option<&mut Vec<u8>>,
        emit: &mut impl FnMut(&Term<T>, ShellEvent<'_>),
    ) -> bool {
        self.advance_shell_observed(term, input, recordable, &mut (), emit)
    }

    pub fn advance_shell_observed<T: EventListener>(
        &mut self,
        term: &mut Term<T>,
        input: ShellInput<'_>,
        mut recordable: Option<&mut Vec<u8>>,
        observer: &mut dyn TextObserver,
        emit: &mut impl FnMut(&Term<T>, ShellEvent<'_>),
    ) -> bool {
        let _batch = crate::grid::OutputBatch::begin();
        // A UTF-8 proof describes the bytes, not the peer's current DEC mode.
        // Plain validated text between controls still bypasses the C1 scan.
        let bytes = input.bytes;
        let may_switch = !self.ansi.at_text_boundary()
            || matches!(self.shell, ShellState::Escape)
            || input.verbatim.map_or_else(
                || input.valid.is_none() || memchr::memchr(0x1b, bytes).is_some(),
                |scan| scan.escape && scan.osc_payload().is_none(),
            );
        if !input.flush && !bytes.is_empty()
            && (input.valid.is_none() || may_switch || crate::ansi::Handler::legacy_encoding(term))
        {
            use crate::stream::{utf8_continues, utf8_tail_pending};
            let pending = self.shell_utf8;
            self.shell_utf8 = utf8_tail_pending(bytes, pending);
            let mut start = 0;
            let mut changed = false;
            let mut scanned = 0;
            let span = |from, to| {
                ShellInput::new(&bytes[from..to], input.valid.and_then(|s| s.get(from..to)), None)
            };
            for i in memchr::memchr3_iter(0x90, 0x9d, 0x9c, bytes) {
                // Commit preceding escape actions before classifying OSC/ST or
                // letting the recording filter interpret DCS. Never split a scalar.
                if may_switch && i > scanned
                    && (!self.ansi.at_text_boundary()
                        || matches!(self.shell, ShellState::Escape)
                        || memchr::memchr(0x1b, &bytes[scanned..i]).is_some())
                    && let Some(last) = bytes[scanned..i].iter().rposition(u8::is_ascii)
                {
                    let end = scanned + last + 1;
                    changed |= self.shell_chunk(
                        term,
                        span(start, end),
                        recordable.as_deref_mut(),
                        observer,
                        emit,
                    );
                    start = end;
                }
                scanned = i + 1;
                if bytes[i] == 0x90
                    || (!crate::ansi::Handler::legacy_encoding(term)
                        && utf8_continues(utf8_tail_pending(&bytes[..i], pending), bytes[i]))
                {
                    continue;
                }
                if start < i {
                    changed |= self.shell_chunk(
                        term,
                        span(start, i),
                        recordable.as_deref_mut(),
                        observer,
                        emit,
                    );
                }
                let esc = [27, bytes[i] - 64];
                let wire = if crate::ansi::Handler::c1_controls(term) {
                    &esc[..]
                } else {
                    &bytes[i..=i]
                };
                changed |= self.shell_chunk(
                    term,
                    ShellInput::new(wire, None, None),
                    recordable.as_deref_mut(),
                    observer,
                    emit,
                );
                start = i + 1;
            }
            if start != 0 {
                return changed
                    | self.shell_chunk(
                        term,
                        span(start, bytes.len()),
                        recordable,
                        observer,
                        emit,
                    );
            }
        } else if !bytes.is_empty() {
            self.shell_utf8 = 0;
        }
        self.shell_chunk(term, input, recordable, observer, emit)
    }

    fn shell_chunk<T: EventListener>(
        &mut self, term: &mut Term<T>, input: ShellInput<'_>, mut recordable: Option<&mut Vec<u8>>,
        observer: &mut dyn TextObserver, emit: &mut impl FnMut(&Term<T>, ShellEvent<'_>),
    ) -> bool {
        if input.flush {
            self.advance_terminal_bytes(term, input, None, observer, emit);
            return true;
        }
        let bytes = input.bytes;
        if bytes.is_empty() {
            for _ in 0..std::mem::take(&mut term.saved_history_clears) {
                emit(term, ShellEvent::HistoryCleared);
            }
            return false;
        }
        // A host-side clear outside this stream is not a peer command.
        term.saved_history_clears = 0;
        if matches!(self.shell, ShellState::Idle)
            && let Some(scan) = input.verbatim
        {
            if let Some(payload) = scan.osc_payload() {
                self.dispatch_osc(term, bytes, payload, recordable, observer, emit);
                return true;
            }
            self.advance_terminal_bytes(term, input, recordable, observer, emit);
            return false;
        }
        let mut changed = false;
        let mut index = 0usize;
        let mut normal_start = 0usize;

        while index < bytes.len() {
            if matches!(self.shell, ShellState::Escape) {
                self.shell = ShellState::Idle;
                if bytes[index] == b']' {
                    self.shell = ShellState::Osc(OscCapture::new());
                    index += 1;
                    normal_start = index;
                    changed = true;
                    continue;
                }
                self.advance_terminal_bytes(term, ShellInput::new(&[0x1b], None, None), recordable.as_deref_mut(), observer, emit);
            }
            if let ShellState::Osc(capture) = &mut self.shell {
                debug_assert_eq!(normal_start, index);
                let (consumed, frame) = capture.consume(&bytes[index..]);
                if let Some(frame) = frame {
                    self.shell = ShellState::Idle;
                    match frame {
                        CapturedOsc::Discard => (),
                        CapturedOsc::Escape => self.shell = ShellState::Escape,
                        CapturedOsc::Complete { raw, payload_end } => {
                            self.dispatch_osc(term, &raw, &raw[2..payload_end], recordable.as_deref_mut(), observer, emit);
                        },
                        CapturedOsc::Replay(raw) => {
                            if let Some(buffer) = recordable.as_deref_mut() {
                                buffer.extend_from_slice(&raw);
                            }
                            self.advance_observed(term, ShellInput::new(&raw, None, None), observer);
                        },
                    }
                }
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
                            observer,
                            emit,
                        );
                    }
                    // OSC payload bytes are opaque metadata, not terminal CSI.
                    if let Some(frame) = Verbatim::scan_osc(&bytes[index..])
                        && let Some(payload) = frame.osc_payload()
                    {
                        self.dispatch_osc(term, frame.bytes(), payload, recordable.as_deref_mut(), observer, emit);
                        index += frame.bytes().len();
                    } else {
                        self.shell = ShellState::Osc(OscCapture::new());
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
                            observer,
                            emit,
                        );
                    }
                    self.shell = ShellState::Escape;
                    index += 1;
                    normal_start = index;
                    changed = true;
                    continue;
                }
            }

            index += 1;
        }

        if normal_start < bytes.len() {
            self.advance_terminal_bytes(term, ShellInput::new(&bytes[normal_start..], input.valid.and_then(|s| s.get(normal_start..)), None), recordable, observer, emit);
        }

        changed
    }

    fn advance_terminal_bytes<T: EventListener>(
        &mut self,
        term: &mut Term<T>,
        input: ShellInput<'_>,
        recordable: Option<&mut Vec<u8>>,
        observer: &mut dyn TextObserver,
        emit: &mut impl FnMut(&Term<T>, ShellEvent<'_>),
    ) {
        if let Some(recordable) = recordable {
            self.recording.append(
                input.bytes, recordable, crate::ansi::Handler::legacy_encoding(term),
                crate::ansi::Handler::c1_controls(term),
            );
        }
        let scrolled_out_before = term.primary_scrolled_out_lines();
        self.advance_observed(term, input, observer);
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
        observer: &mut dyn TextObserver,
        emit: &mut impl FnMut(&Term<T>, ShellEvent<'_>),
    ) {
        let private = is_private_oxideterm_osc(payload);
        let sensitive = state::sensitive_osc(payload);
        if !private
            && !sensitive
            && !state::confidential_metadata(payload)
            && let Some(recordable) = recordable
        {
            recordable.extend_from_slice(raw);
        }
        let mut handled = false;
        if !sensitive && payload.len() <= EDITOR_PROTOCOL_PAYLOAD_LIMIT && !crate::ansi::Handler::vt52(term) {
            emit(
                term,
                ShellEvent::Osc {
                    payload,
                    handled: &mut handled,
                },
            );
        }
        if !private && (!handled || payload.starts_with(b"133;A") || payload.starts_with(b"133;N")
            || payload.starts_with(b"133;P") || payload.starts_with(b"633;A")) {
            let mut visible = crate::stream::Visible { state: &mut self.visibility, sink: observer };
            self.ansi.advance_osc(term, raw, payload, &mut visible);
        }
    }
}
