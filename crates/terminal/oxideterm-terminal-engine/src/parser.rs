use alacritty_terminal::{event::EventListener, term::Term, vte::ansi::Processor};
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
    // Private editor clipboard payloads may contain selected text, so both
    // encoded copies are cleared when the streaming capture leaves scope.
    raw: Zeroizing<Vec<u8>>,
    payload: Zeroizing<Vec<u8>>,
    pending_escape: bool,
    private: bool,
    complete: bool,
}

impl OscCapture {
    fn new(introducer: &[u8]) -> Self {
        Self {
            raw: Zeroizing::new(introducer.to_vec()),
            ..Self::default()
        }
    }

    fn push_payload_byte(&mut self, byte: u8) {
        if !self.private {
            self.raw.push(byte);
        }
        if self.payload.len() < EDITOR_PROTOCOL_PAYLOAD_LIMIT {
            self.payload.push(byte);
            self.private = is_private_oxideterm_osc(&self.payload);
        }
    }

    fn push_payload(&mut self, mut bytes: &[u8]) {
        // Identify the private prefix before copying a run into recordable bytes.
        while self.payload.len() <= OXIDETERM_REMOTE_METADATA_OSC.len() && !bytes.is_empty() {
            self.push_payload_byte(bytes[0]);
            bytes = &bytes[1..];
        }
        if !self.private {
            self.raw.extend_from_slice(bytes);
        }
        let retained = bytes
            .len()
            .min(EDITOR_PROTOCOL_PAYLOAD_LIMIT - self.payload.len());
        self.payload.extend_from_slice(&bytes[..retained]);
    }

    fn finish(&mut self, terminator: &[u8]) {
        // Once OSC 7719 is identified, retain only its bounded payload and
        // discard the remaining private bytes until the real terminator.
        if !self.private {
            self.raw.extend_from_slice(terminator);
        }
        self.complete = true;
    }
}

fn is_private_oxideterm_osc(payload: &[u8]) -> bool {
    payload
        .strip_prefix(OXIDETERM_REMOTE_METADATA_OSC.as_bytes())
        .is_some_and(|remaining| remaining.first() == Some(&b';'))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum CsiScanState {
    #[default]
    Ground,
    Escape,
    Csi,
    SavedHistoryParameter,
}

#[derive(Default)]
struct SavedHistoryClearDetector {
    state: CsiScanState,
}

impl SavedHistoryClearDetector {
    fn advance(&mut self, bytes: &[u8]) -> usize {
        let mut clear_count = 0;
        let mut remaining = bytes;
        while !remaining.is_empty() {
            if matches!(self.state, CsiScanState::Ground) {
                let Some(offset) = memchr::memchr2(0x1b, 0x9b, remaining) else {
                    break;
                };
                remaining = &remaining[offset..];
            }
            let byte = remaining[0];
            remaining = &remaining[1..];
            match self.state {
                CsiScanState::Ground => match byte {
                    0x1b => self.state = CsiScanState::Escape,
                    0x9b => self.state = CsiScanState::Csi,
                    _ => {}
                },
                CsiScanState::Escape => match byte {
                    b'[' => self.state = CsiScanState::Csi,
                    0x1b => {}
                    0x9b => self.state = CsiScanState::Csi,
                    _ => self.state = CsiScanState::Ground,
                },
                CsiScanState::Csi => match byte {
                    b'3' => self.state = CsiScanState::SavedHistoryParameter,
                    0x1b => self.state = CsiScanState::Escape,
                    0x9b => {}
                    _ => self.state = CsiScanState::Ground,
                },
                CsiScanState::SavedHistoryParameter => match byte {
                    b'J' => {
                        clear_count += 1;
                        self.state = CsiScanState::Ground;
                    }
                    0x1b => self.state = CsiScanState::Escape,
                    0x9b => self.state = CsiScanState::Csi,
                    _ => self.state = CsiScanState::Ground,
                },
            }
        }
        clear_count
    }

    fn reset(&mut self) {
        self.state = CsiScanState::Ground;
    }
}

#[derive(Default)]
pub struct TerminalParser {
    ansi: Processor,
    pending_osc: Option<OscCapture>,
    pending_escape: bool,
    saved_history_clear_detector: SavedHistoryClearDetector,
}

impl TerminalParser {
    pub fn new() -> Self {
        Self::default()
    }

    pub(crate) fn deadline(&self) -> Option<Instant> {
        self.ansi.sync_timeout().sync_timeout()
    }

    pub(crate) fn sync_bytes_count(&self) -> usize {
        self.ansi.sync_bytes_count()
    }

    pub(crate) fn stop_sync<T: EventListener>(&mut self, term: &mut Term<T>) {
        self.ansi.stop_sync(term);
    }

    /// Preserve entire contiguous spans for the batch parser, including ANSI
    /// boundaries and partial UTF-8 sequences split across transport reads.
    #[inline]
    pub fn advance<T: EventListener>(&mut self, term: &mut Term<T>, bytes: &[u8]) {
        self.ansi.advance(term, bytes);
    }

    /// Return whether the stream contained a complete or partial OSC boundary.
    /// Only the optional recording sink receives the non-private wire bytes.
    pub fn advance_shell<T: EventListener>(
        &mut self,
        term: &mut Term<T>,
        bytes: &[u8],
        mut recordable: Option<&mut Vec<u8>>,
        emit: &mut impl FnMut(&Term<T>, ShellEvent<'_>),
    ) -> bool {
        let mut changed = false;
        let mut index = 0usize;
        let mut normal_start = 0usize;

        if self.pending_escape && !bytes.is_empty() {
            self.pending_escape = false;
            if bytes[0] == b']' {
                // Keep an OSC introducer split across transport packets out of
                // the terminal parser until its protocol ownership is known.
                self.saved_history_clear_detector.reset();
                self.pending_osc = Some(OscCapture::new(&[0x1b, b']']));
                index = 1;
                normal_start = 1;
                changed = true;
            } else {
                self.advance_terminal_bytes(term, &[0x1b], recordable.as_deref_mut(), emit);
            }
        }

        while index < bytes.len() {
            if self.pending_osc.is_some() {
                if normal_start < index {
                    self.advance_terminal_bytes(
                        term,
                        &bytes[normal_start..index],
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
                            &bytes[normal_start..index],
                            recordable.as_deref_mut(),
                            emit,
                        );
                    }
                    // OSC payload bytes are opaque metadata, not terminal CSI.
                    self.saved_history_clear_detector.reset();
                    self.pending_osc = Some(OscCapture::new(&[0x1b, b']']));
                    index += 2;
                    normal_start = index;
                    changed = true;
                    continue;
                }
                if index + 1 == bytes.len() {
                    if normal_start < index {
                        self.advance_terminal_bytes(
                            term,
                            &bytes[normal_start..index],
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
            self.advance_terminal_bytes(term, &bytes[normal_start..], recordable, emit);
        }

        changed
    }

    fn advance_terminal_bytes<T: EventListener>(
        &mut self,
        term: &mut Term<T>,
        bytes: &[u8],
        recordable: Option<&mut Vec<u8>>,
        emit: &mut impl FnMut(&Term<T>, ShellEvent<'_>),
    ) {
        if let Some(recordable) = recordable {
            recordable.extend_from_slice(bytes);
        }
        let saved_history_clear_count = self.saved_history_clear_detector.advance(bytes);
        let scrolled_out_before = term.primary_scrolled_out_lines();
        self.advance(term, bytes);
        let trimmed = term
            .primary_scrolled_out_lines()
            .wrapping_sub(scrolled_out_before);
        if trimmed != 0 {
            emit(term, ShellEvent::HistoryTrimmed(trimmed));
        }
        for _ in 0..saved_history_clear_count {
            emit(term, ShellEvent::HistoryCleared);
        }
    }

    fn continue_osc_capture<T: EventListener>(
        &mut self,
        term: &mut Term<T>,
        bytes: &[u8],
        mut recordable: Option<&mut Vec<u8>>,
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
                capture.push_payload_byte(0x1b);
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

            capture.push_payload_byte(byte);
            index += 1;
        }

        let complete = self
            .pending_osc
            .as_ref()
            .is_some_and(|capture| capture.complete);
        if complete {
            if let Some(capture) = self.pending_osc.take() {
                if !capture.private
                    && let Some(recordable) = recordable.as_deref_mut()
                {
                    recordable.extend_from_slice(&capture.raw);
                }
                let mut handled = false;
                emit(
                    term,
                    ShellEvent::Osc {
                        payload: &capture.payload,
                        handled: &mut handled,
                    },
                );
                if !capture.private && !handled {
                    self.advance(term, &capture.raw);
                }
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
