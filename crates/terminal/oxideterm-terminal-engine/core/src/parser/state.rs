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
}

impl OscCapture {
    pub(super) fn new() -> Self {
        Self { raw: Zeroizing::new(b"\x1b]".to_vec()), ..Self::default() }
    }

    fn push_payload(&mut self, mut bytes: &[u8]) {
        let prefix_len = 2 + OXIDETERM_REMOTE_METADATA_OSC.len() + 1;
        if self.raw.len() < prefix_len {
            let n = (prefix_len - self.raw.len()).min(bytes.len());
            self.raw.extend_from_slice(&bytes[..n]);
            self.private =
                is_private_oxideterm_osc(&self.raw[2..]) || sensitive_osc(&self.raw[2..]);
            bytes = &bytes[n..];
        }
        if self.private {
            let remaining = (2 + EDITOR_PROTOCOL_PAYLOAD_LIMIT).saturating_sub(self.raw.len());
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
            self.push_payload(b"\x1b");
        }
        while index < bytes.len() {
            let run_len =
                memchr::memchr2(0x07, 0x1b, &bytes[index..]).unwrap_or(bytes.len() - index);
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
                _ => {
                    self.push_payload(&bytes[index..index + 1]);
                    index += 1;
                },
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
        let payload_end = self.raw.len();
        self.raw.extend_from_slice(terminator);
        CapturedOsc::Complete { raw: std::mem::take(&mut self.raw), payload_end }
    }
}

pub(super) enum CapturedOsc {
    Complete { raw: Zeroizing<Vec<u8>>, payload_end: usize },
    Replay(Zeroizing<Vec<u8>>),
}

pub(super) fn sensitive_osc(payload: &[u8]) -> bool {
    matches!(
        payload.get(..5),
        Some(b"7501;" | b"3008;" | b"5522;" | b"7577;")
    )
}

pub(super) fn is_private_oxideterm_osc(payload: &[u8]) -> bool {
    payload
        .strip_prefix(OXIDETERM_REMOTE_METADATA_OSC.as_bytes())
        .is_some_and(|remaining| remaining.first() == Some(&b';'))
}
