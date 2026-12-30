//! Engine-owned incremental byte scanner. Only the current input slice can
//! carry a UTF-8 proof. Incomplete scalars and control strings survive calls.

mod control;
mod ground;
mod scan;
mod strings;
pub(super) use strings::CLIPBOARD_LIMIT;

use arrayvec::ArrayVec;

use super::{Apc, EventSink, ParamBuffer};
pub use control::SgrLines;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum State {
    #[default]
    Ground,
    Escape,
    Vt52Row,
    Vt52Column(u8),
    Csi(Phase),
    Dcs(Phase),
    DcsData,
    IgnoreDcs,
    DcsEscape,
    Osc,
    OscEscape,
    DiscardOsc,
    Apc,
    ApcEscape,
    IgnoreString,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Entry,
    Parameters,
    Intermediate,
    Ignore,
}

/// Incremental scanner for a single transport stream, independent of its screen model.
#[derive(Clone, Default)]
pub struct ByteParser {
    state: State,
    params: ParamBuffer,
    value: u16,
    intermediates: ArrayVec<u8, 3>,
    ignored: bool,
    del_padding: bool,
    partial: ArrayVec<u8, 4>,
    string_pending: u8,
    st_tail: crate::stream::StTail,
    osc: strings::Osc,
}

impl ByteParser {
    /// Screen deltas can replace wire history only between complete controls and scalars.
    #[inline]
    pub fn at_boundary(&self) -> bool {
        self.state == State::Ground && self.partial.is_empty()
    }

    /// Sync replay and stream observers consume the whole slice.
    #[inline]
    pub fn advance(&mut self, sink: &mut impl EventSink, bytes: &[u8]) {
        self.consume::<false>(sink, bytes, None);
    }

    #[inline]
    #[must_use]
    pub(crate) fn advance_until_terminated(&mut self, sink: &mut impl EventSink, bytes: &[u8]) -> usize {
        self.consume::<true>(sink, bytes, None)
    }

    #[inline]
    #[must_use]
    pub(crate) fn advance_utf8_until_terminated(&mut self, sink: &mut impl EventSink, text: &str) -> usize {
        self.consume::<true>(sink, text.as_bytes(), Some(text))
    }

    #[inline]
    fn consume<const STOP: bool>(
        &mut self, sink: &mut impl EventSink, bytes: &[u8], valid: Option<&str>,
    ) -> usize {
        let mut pos = 0;
        if self.st_tail.pending() {
            let mut rest = bytes;
            let Some((prefix, len)) = self.st_tail.resume(&mut rest) else {
                return bytes.len();
            };
            // A resolved suffix contains at most one non-continuation and
            // cannot itself start a synchronized frame.
            self.consume::<false>(sink, &prefix[..len], None);
            pos = bytes.len() - rest.len();
        }
        if !self.partial.is_empty() && !(STOP && sink.terminated()) {
            pos += self.resume_utf8(sink, &bytes[pos..]);
        }
        while pos < bytes.len() && !(STOP && sink.terminated()) {
            let rest = &bytes[pos..];
            // Binary controls may leave the cursor inside a valid scalar.
            pos += match self.state {
                State::Ground if sink.legacy_encoding() => self.legacy_byte(sink, rest[0]),
                State::Ground => match valid.and_then(|text| text.get(pos..)) {
                    Some(text) => self.advance_valid_ground(sink, text),
                    None => self.advance_ground(sink, rest),
                },
                State::Escape | State::ApcEscape | State::DcsEscape => self.escape(sink, rest),
                State::Vt52Row | State::Vt52Column(_) => self.vt52_coordinate(sink, rest[0]),
                State::Csi(phase) => self.header::<false, _>(sink, phase, rest),
                State::Dcs(phase) => self.header::<true, _>(sink, phase, rest),
                State::Osc => self.osc_bytes(sink, rest),
                State::OscEscape => self.finish_osc_escape(sink, rest),
                State::DiscardOsc => self.discard_osc(sink, rest),
                State::DcsData => self.dcs_bytes(sink, rest),
                State::Apc => self.string_bytes::<true>(sink, rest),
                State::IgnoreDcs | State::IgnoreString => self.string_bytes::<false>(sink, rest),
            };
        }
        pos
    }
}
