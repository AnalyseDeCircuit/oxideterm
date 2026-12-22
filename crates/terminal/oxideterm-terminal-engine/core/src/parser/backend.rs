//! Transitional byte scanner. Keep the backend's types and callback defaults
//! out of the interpreter, stream observers and screen.

use super::{EventSink, ParamBuffer, Params};

const _: () = assert!(super::params::MAX_PARAMS == vte::MAX_PARAMS);
const _: () = assert!(super::LINE_BATCH_LIMIT == vte::LINE_BATCH_LIMIT);

/// One scanner per stream, including continuation state for incomplete
/// scalars, control parameters and strings. Never mirror its state by rescanning.
#[derive(Default)]
pub(crate) struct ByteParser(vte::Parser);

impl ByteParser {
    #[inline]
    pub(crate) fn at_boundary(&self) -> bool {
        self.0.at_boundary()
    }

    /// Replay and observers always consume the entire slice.
    #[inline]
    pub(crate) fn advance(&mut self, sink: &mut impl EventSink, bytes: &[u8]) {
        self.0.advance(&mut Adapter(sink), bytes);
    }

    #[inline]
    #[must_use]
    pub(crate) fn advance_until_terminated(&mut self, sink: &mut impl EventSink, bytes: &[u8]) -> usize {
        self.0.advance_until_terminated(&mut Adapter(sink), bytes)
    }

    #[inline]
    #[must_use]
    pub(crate) fn advance_utf8_until_terminated(&mut self, sink: &mut impl EventSink, text: &str) -> usize {
        self.0.advance_utf8_until_terminated(&mut Adapter(sink), text)
    }

    #[inline]
    #[must_use]
    pub(crate) fn try_dispatch_osc(&mut self, sink: &mut impl EventSink, payload: &[u8], bell: bool) -> bool {
        self.0.try_dispatch_osc(&mut Adapter(sink), payload, bell)
    }
}

/// Borrowed speculative cursor. Only a whole accepted record may replace
/// the caller's cursor; rejected bytes resume with ordinary CSI handling.
#[derive(Clone, Copy)]
pub struct SgrLines<'a>(vte::SgrLines<'a>);

impl<'a> SgrLines<'a> {
    #[inline]
    pub fn take_ascii(&mut self) -> &'a str {
        self.0.take_ascii()
    }

    /// A failed probe neither exposes unfinished groups nor advances the cursor.
    #[inline]
    pub fn take_sgr<'p>(&mut self, params: &'p mut ParamBuffer) -> Option<Params<'p>> {
        self.0.take_sgr(params).then(|| params.completed())
    }

    #[inline]
    pub fn take_crlf(&mut self) -> bool {
        self.0.take_crlf()
    }
}

impl vte::SgrParams for ParamBuffer {
    #[inline]
    fn reset(&mut self) {
        self.clear();
    }

    #[inline]
    fn field(&mut self, value: u16, continues: bool) {
        self.push(value, continues);
    }

    #[inline]
    fn full(&self) -> bool {
        self.is_full()
    }
}

struct Adapter<'a, S>(&'a mut S);

impl<S: EventSink> vte::Perform for Adapter<'_, S> {
    #[inline]
    fn print(&mut self, c: char) {
        self.0.print(c);
    }

    #[inline]
    fn print_text(&mut self, text: &str) {
        self.0.print_text(text);
    }

    #[inline]
    fn print_ascii(&mut self, text: &str) {
        self.0.print_ascii(text);
    }

    #[inline]
    fn print_indexed_lines(&mut self, text: &str, ends: &[usize], ascii_max: Option<usize>) {
        self.0.print_indexed_lines(text, ends, ascii_max);
    }

    #[inline]
    fn print_sgr_lines(&mut self, lines: &mut vte::SgrLines<'_>) {
        let mut cursor = SgrLines(*lines);
        self.0.print_sgr_lines(&mut cursor);
        *lines = cursor.0;
    }

    #[inline]
    fn execute(&mut self, byte: u8) {
        self.0.execute(byte);
    }

    #[inline]
    fn esc_dispatch(&mut self, intermediates: &[u8], ignore: bool, byte: u8) {
        self.0.esc_dispatch(intermediates, ignore, byte);
    }

    #[inline]
    fn csi_dispatch(&mut self, params: &vte::Params, intermediates: &[u8], ignore: bool, action: char) {
        self.0.csi_dispatch(&Params::new(params.as_parts()), intermediates, ignore, action);
    }

    #[inline]
    fn osc_dispatch(&mut self, fields: &[&[u8]], bell: bool) {
        self.0.osc_dispatch(fields, bell);
    }

    #[inline]
    fn hook(&mut self, params: &vte::Params, intermediates: &[u8], ignore: bool, action: char) {
        self.0.hook(&Params::new(params.as_parts()), intermediates, ignore, action);
    }

    #[inline]
    fn put(&mut self, byte: u8) {
        self.0.put(byte);
    }

    #[inline]
    fn unhook(&mut self) {
        self.0.unhook();
    }

    #[inline]
    fn can_terminate_in_ground(&self) -> bool {
        false
    }

    #[inline]
    fn can_terminate_in_osc(&self) -> bool {
        false
    }

    #[inline]
    fn terminated(&self) -> bool {
        self.0.terminated()
    }
}
