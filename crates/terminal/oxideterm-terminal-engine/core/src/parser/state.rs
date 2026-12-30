//! Transport continuation outside ANSI. A pending ESC is either a possible
//! introducer or part of a captured OSC, never both.

use zeroize::Zeroizing;

use super::{EDITOR_PROTOCOL_PAYLOAD_LIMIT, OXIDETERM_REMOTE_METADATA_OSC};

#[derive(Default)]
pub(super) enum ShellState {
    #[default]
    Idle,
    Escape,
    Osc(OscCapture),
}

#[derive(Default)]
pub(super) struct OscCapture {
    // Keep one zeroized wire buffer. A private frame is never recorded, so
    // its tail beyond the shell payload limit can be discarded immediately.
    raw: Zeroizing<Vec<u8>>,
    pending_escape: bool,
    private: bool,
    oversized: bool,
}

impl OscCapture {
    pub(super) fn new() -> Self {
        Self { raw: Zeroizing::new(b"\x1b]".to_vec()), ..Self::default() }
    }

    fn push_payload(&mut self, mut bytes: &[u8]) {
        let prefix_len = 2 + b"1337;SetUserVar=".len();
        if self.raw.len() < prefix_len {
            let n = (prefix_len - self.raw.len()).min(bytes.len());
            self.raw.extend_from_slice(&bytes[..n]);
            self.private =
                is_private_oxideterm_osc(&self.raw[2..]) || sensitive_osc(&self.raw[2..])
                    || confidential_metadata(&self.raw[2..]);
            bytes = &bytes[n..];
        }
        if self.private {
            let limit = if self.raw.starts_with(b"\x1b]52;") {
                super::backend::CLIPBOARD_LIMIT
            } else { EDITOR_PROTOCOL_PAYLOAD_LIMIT };
            let remaining = (2 + limit).saturating_sub(self.raw.len());
            self.oversized |= bytes.len() > remaining;
            bytes = &bytes[..bytes.len().min(remaining)];
        }
        self.raw.extend_from_slice(bytes);
    }

    /// Leave a possible split ST out of the payload until the next byte
    /// disambiguates it. The caller borrows the original wire representation.
    pub(super) fn consume(&mut self, bytes: &[u8]) -> (usize, Option<CapturedOsc>) {
        // Hand off ordinary strings as soon as they outgrow shell capture.
        // A single large transport read must not first be copied in full.
        const REPLAY_AFTER: usize = EDITOR_PROTOCOL_PAYLOAD_LIMIT + 8;
        let bytes = if self.private {
            bytes
        } else {
            &bytes[..bytes.len().min(REPLAY_AFTER + 1 - self.raw.len())]
        };
        let mut index = 0;
        if self.pending_escape && !bytes.is_empty() {
            self.pending_escape = false;
            if bytes[0] == b'\\' {
                return (1, Some(self.finish(b"\x1b\\")));
            }
            return (0, Some(CapturedOsc::Escape));
        }
        while index < bytes.len() {
            let tail = &bytes[index..];
            let end = memchr::memchr3(0x07, 0x1b, 0x18, tail).unwrap_or(tail.len());
            let run_len = memchr::memchr(0x1a, &tail[..end]).unwrap_or(end);
            self.push_payload(&bytes[index..index + run_len]);
            index += run_len;
            match &bytes[index..] {
                [] => break,
                [0x07, ..] => return (index + 1, Some(self.finish(b"\x07"))),
                [0x1b, b'\\', ..] => return (index + 2, Some(self.finish(b"\x1b\\"))),
                [0x1b] => {
                    self.pending_escape = true;
                    index += 1;
                },
                [0x1b, ..] => return (index + 1, Some(CapturedOsc::Escape)),
                _ => return (index, Some(CapturedOsc::Discard)),
            }
        }

        // Only ordinary oversized OSC may fall back to streaming ANSI.
        if !self.private && self.raw.len() > REPLAY_AFTER {
            // Replay owns every consumed byte, including the possible first
            // half of ST. The next read continues in the ANSI parser.
            if self.pending_escape {
                self.raw.push(0x1b);
            }
            return (index, Some(CapturedOsc::Replay(std::mem::take(&mut self.raw))));
        }
        (index, None)
    }

    fn finish(&mut self, terminator: &[u8]) -> CapturedOsc {
        if self.oversized {return CapturedOsc::Discard;}
        let payload_end = self.raw.len();
        self.raw.extend_from_slice(terminator);
        CapturedOsc::Complete { raw: std::mem::take(&mut self.raw), payload_end }
    }
}

pub(super) enum CapturedOsc {
    Escape,
    Discard,
    Complete { raw: Zeroizing<Vec<u8>>, payload_end: usize },
    Replay(Zeroizing<Vec<u8>>),
}

/// Keep downloaded function keys out of recordings, even across packet boundaries.
/// Only DCS headers need buffering; the payload never enters this scratch space.
#[derive(Default)]
pub(super) struct Recording {
    esc: bool,
    header: Vec<u8>,
    private: bool,
    pending: u8,
    st_tail: crate::stream::StTail,
}

impl Recording {
    pub(super) fn append(&mut self, mut bytes: &[u8], out: &mut Vec<u8>, legacy: bool, c1: bool) {
        use crate::stream::{St, utf8_continues, utf8_tail_pending};
        if self.st_tail.pending() {
            let Some((prefix, len)) = self.st_tail.resume(&mut bytes) else { return };
            self.append(&prefix[..len], out, legacy, c1);
        }
        let pending = self.pending;
        self.pending = utf8_tail_pending(bytes, pending);
        let mut i = 0;
        while i < bytes.len() {
            if !self.private && !self.esc && self.header.is_empty() {
                let n = memchr::memchr2(27, 0x90, &bytes[i..]).unwrap_or(bytes.len() - i);
                out.extend_from_slice(&bytes[i..i + n]);
                i += n;
                if i == bytes.len() {
                    break;
                }
            }
            let b = bytes[i];
            i += 1;
            if self.private {
                let mut end = c1 && b == 0x9c;
                if end && !legacy {
                    let before = utf8_tail_pending(&bytes[..i - 1], pending);
                    match self.st_tail.check(before, &bytes[i - 1..]) {
                        St::Data => end = false,
                        St::Pending => {
                            self.pending = before;
                            return;
                        },
                        St::End => (),
                    }
                }
                self.private = !matches!(b, 0x18 | 0x1a)
                    && !end
                    && !(self.esc && b == b'\\');
                self.esc = b == 27;
            } else if !self.header.is_empty() {
                if b == b'|' || self.header.len() == 128 {
                    self.header.clear();
                    self.private = true;
                } else if b == 27 {
                    self.header.clear();
                    self.esc = true;
                } else {
                    self.header.push(b);
                    if (0x40..=0x7e).contains(&b) || matches!(b, 0x18 | 0x1a | 0x9c) {
                        out.append(&mut self.header);
                    }
                }
            } else if self.esc && b == b'P' {
                self.header.extend_from_slice(b"\x1bP");
                self.esc = false;
            } else {
                if self.esc {
                    out.push(27);
                }
                self.esc = b == 27;
                if b == 0x90 && (legacy || !utf8_continues(utf8_tail_pending(&bytes[..i - 1], pending), b)) {
                    self.header.push(b);
                } else if !self.esc {
                    out.push(b);
                }
            }
        }
    }
}

pub(super) fn confidential_metadata(payload: &[u8]) -> bool {
    payload.starts_with(b"1337;SetUserVar=") || payload.starts_with(b"633;E;")
        || payload.starts_with(b"633;P;") || payload.starts_with(b"133;C;")
}

pub(super) fn sensitive_osc(payload: &[u8]) -> bool {
    payload.starts_with(b"52;")
        || matches!(
            payload.get(..5),
            Some(b"7501;" | b"3008;" | b"5522;" | b"7577;")
        )
}

pub(super) fn is_private_oxideterm_osc(payload: &[u8]) -> bool {
    payload
        .strip_prefix(OXIDETERM_REMOTE_METADATA_OSC.as_bytes())
        .is_some_and(|remaining| remaining.first() == Some(&b';'))
}
