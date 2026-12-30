// SPDX-License-Identifier: Apache-2.0
//
// This module was originally part of the `alacritty_terminal` crate, which is
// licensed under the Apache License, Version 2.0 and is part of the Alacritty
// project (https://github.com/alacritty/alacritty).
// Adapted by OxideTerm from vte 0.15.0, src/ansi.rs. See ../../NOTICE.

use crate::stream::TextObserver;
use crate::parser::{ByteParser, EventSink, Params, SgrLines};

use super::synchronized::SyncState;
use super::{Handler, StdSyncHandler, Timeout, control, esc, osc};

/// REP and synchronized output belong to the display stream, not the byte parser.
#[derive(Debug, Default)]
pub(super) struct ProcessorState<T: Timeout> {
    /// Last processed character for repetition.
    pub(super) preceding_char: Option<(super::StandardCharset, char)>,

    // Only recognized queries allocate storage. Never retain opaque DCS
    // data or include untrusted payloads in diagnostic output.
    query: Option<Box<DeviceQuery>>,

    /// State for synchronized terminal updates.
    pub(super) sync_state: SyncState<T>,
}

struct DeviceQuery {
    kind: char,
    params: Vec<u16>,
    data: zeroize::Zeroizing<Vec<u8>>,
}

impl std::fmt::Debug for DeviceQuery {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("DeviceQuery")
    }
}

/// Interprets byte-parser callbacks against a borrowed terminal screen.
#[derive(Default)]
pub struct Processor<T: Timeout = StdSyncHandler> {
    pub(super) state: ProcessorState<T>,
    pub(super) parser: ByteParser,
}

impl<T: Timeout> Processor<T> {
    #[inline]
    pub fn new() -> Self {
        Self::default()
    }

    /// Advance arbitrary fragments, including incomplete or malformed UTF-8.
    #[inline]
    pub fn advance<H>(&mut self, handler: &mut H, bytes: &[u8])
    where
        H: Handler,
    {
        self.advance_inner(handler, bytes, None, &mut ());
    }

    pub(crate) fn at_text_boundary(&self) -> bool {
        self.parser.at_boundary() && !self.state.sync_state.timeout.pending_timeout()
    }

    /// A frame captured by shell integration can bypass byte assembly only
    /// between controls. Never apply it ahead of a pending synchronized update.
    pub(crate) fn advance_osc<H: Handler>(&mut self, handler: &mut H, raw: &[u8], payload: &[u8], observer: &mut impl TextObserver) {
        let _batch = crate::grid::OutputBatch::begin();
        if !handler.vt52() && !self.state.sync_state.timeout.pending_timeout() {
            let mut performer = Performer::new(&mut self.state, handler, observer);
            if self.parser.try_dispatch_osc(&mut performer, payload, raw.ends_with(b"\x07")) {
                return;
            }
        }
        self.advance_inner(handler, raw, None, observer);
    }

    /// A buffered sync frame owns different bytes and never inherits this proof.
    #[inline]
    pub fn advance_utf8<H: Handler>(&mut self, handler: &mut H, text: &str) {
        self.advance_inner(handler, text.as_bytes(), Some(text), &mut ());
    }

    #[inline]
    pub(crate) fn advance_inner<H: Handler>(
        &mut self, handler: &mut H, bytes: &[u8], valid: Option<&str>, observer: &mut impl TextObserver,
    ) {
        let _batch = crate::grid::OutputBatch::begin();
        let mut processed = 0;
        while processed != bytes.len() {
            if self.state.sync_state.timeout.pending_timeout() {
                processed += self.advance_sync(handler, &bytes[processed..], observer);
            } else {
                let mut performer = Performer::new(&mut self.state, handler, observer);
                processed += match valid.and_then(|text| text.get(processed..)) {
                    Some(text) => self.parser.advance_utf8_until_terminated(&mut performer, text),
                    None => self.parser.advance_until_terminated(&mut performer, &bytes[processed..]),
                };
            }
        }
    }
}

/// Callbacks borrow the screen only until the next synchronized-update boundary.
pub(super) struct Performer<'a, H: Handler, T: Timeout, O: TextObserver> {
    pub(super) state: &'a mut ProcessorState<T>,
    pub(super) handler: &'a mut H,
    observer: &'a mut O,

    /// Whether the parser should be prematurely terminated.
    pub(super) terminated: bool,
}

impl<'a, H: Handler, T: Timeout, O: TextObserver> Performer<'a, H, T, O> {
    #[inline]
    pub(super) fn new(state: &'a mut ProcessorState<T>, handler: &'a mut H, observer: &'a mut O) -> Self {
        Self { state, handler, observer, terminated: false }
    }
}

impl<'a, H, T, O: TextObserver> EventSink for Performer<'a, H, T, O>
where
    H: Handler + 'a,
    T: Timeout,
{
    #[inline]
    fn print(&mut self, c: char) {
        self.observer.text(c.encode_utf8(&mut [0; 4]), c.is_ascii());
        self.state.preceding_char = Some(self.handler.graphic(c, true));
        self.handler.input(c);
    }

    #[inline]
    fn print_text(&mut self, text: &str) {
        self.observer.text(text, false);
        if let Some(c) = text.chars().next_back() {
            self.state.preceding_char = Some(self.handler.graphic(c, text.len() == c.len_utf8()));
        }
        self.handler.input_text(text);
    }

    #[inline]
    fn print_ascii(&mut self, text: &str) {
        self.observer.text(text, true);
        if let Some(&last) = text.as_bytes().last() {
            self.state.preceding_char = Some(self.handler.graphic(char::from(last), text.len() == 1));
        }
        self.handler.input_ascii(text);
    }

    #[inline]
    fn print_sgr_lines(&mut self, lines: &mut SgrLines<'_>) {
        let last = if self.observer.enabled() {
            self.handler.input_observed_sgr_lines(lines, self.observer)
        } else {
            self.handler.input_sgr_lines(lines)
        };
        if let Some(c) = last {
            self.state.preceding_char = Some(self.handler.graphic(c, false));
        }
    }

    #[inline]
    fn print_indexed_lines(&mut self, text: &str, ends: &[usize], ascii_max: Option<usize>) {
        self.observer.lines(text, ends, ascii_max.is_some());
        self.handler.input_indexed_lines(text, ends, ascii_max);
        // REP repeats the final printable scalar, skipping any empty records.
        let mut end = text.len();
        for &previous in ends.iter().rev().skip(1).chain(core::iter::once(&0)) {
            if end > previous + 2 {
                self.state.preceding_char = text[previous..end - 2].chars().next_back()
                    .map(|c| self.handler.graphic(c, false));
                break;
            }
            end = previous;
        }
    }

    #[inline]
    fn execute(&mut self, byte: u8) {
        self.observer.control(byte);
        control::execute(self.handler, byte);
    }

    fn cancel_string(&mut self, byte: u8) {
        self.observer.control(byte);
    }

    fn hook(&mut self, params: &Params<'_>, intermediates: &[u8], ignore: bool, action: char) {
        self.state.query = None;
        let Some(fields) = params.plain() else { return };
        if ignore { return; }
        let kind = match (action, intermediates) {
            ('q', b"$") if fields == [0] => '$',
            ('q', b"+") if fields == [0] => '+',
            ('Q', b"+") if fields == [0] => 'Q',
            ('t', b"$") if matches!(fields, [1] | [2]) => 't',
            ('{', []) if fields.len() <= 8 => '{',
            ('|', []) if fields.len() <= 3 => '|',
            _ => return,
        };
        self.state.query = Some(Box::new(DeviceQuery {
            kind,
            params: if matches!(action, 'q' | 'Q') { Vec::new() } else { fields.to_vec() },
            data: zeroize::Zeroizing::new(Vec::new()),
        }));
    }

    fn put(&mut self, byte: u8) {
        let Some(query) = self.state.query.as_mut() else { return };
        let limit = match query.kind { '{' | 't' => 8192, '|' => 4096, _ => 1024 };
        if query.data.len() == limit || !(b' '..=b'~').contains(&byte) {
            self.state.query = None;
            return;
        }
        query.data.push(byte);
    }

    fn finish_dcs(&mut self, complete: bool) {
        let Some(query) = self.state.query.take() else { return };
        if !complete { return; }
        match query.kind {
            '$' => self.handler.request_status_string(&query.data),
            '+' => self.handler.request_termcap(&query.data),
            'Q' => self.handler.request_resources(&query.data),
            kind => self.handler.download(kind, &query.params, &query.data),
        }
    }


    #[inline]
    fn osc_dispatch(&mut self, params: &[&[u8]], bell_terminated: bool) {
        if let [b"66", meta, raw] = params {
            if raw.len() <= 4096
                && let Ok(text) = std::str::from_utf8(raw)
                && !text.chars().any(char::is_control)
            {
                self.handler.sized_text(meta, text, &mut |written| {
                    if self.observer.enabled() {
                        self.observer.text(written, written.is_ascii());
                    }
                    if let Some(ch) = written.chars().next_back() {
                        self.state.preceding_char = Some((super::StandardCharset::Ascii, ch));
                    }
                });
            }
            return;
        }
        osc::dispatch(self.handler, params, bell_terminated);
    }

    #[inline]
    fn apc(&mut self, event: crate::parser::Apc<'_>) {
        self.handler.apc(event);
    }

    #[inline]
    fn csi_dispatch(
        &mut self, params: &Params<'_>, intermediates: &[u8], ignore: bool, action: char,
    ) {
        self.interpret_csi(params, intermediates, ignore, action);
    }

    #[inline]
    fn vt52(&self) -> bool {
        self.handler.vt52()
    }
    fn legacy_encoding(&self) -> bool { self.handler.legacy_encoding() }
    fn national_encoding(&self) -> bool { self.handler.national_encoding() }
    fn c1_controls(&self) -> bool {
        self.handler.c1_controls()
    }

    const DISPLAY_STRINGS: bool = true;
    fn vt52_address(&mut self, row: u8, col: u8) {
        self.handler.vt52_address(row, col);
    }

    fn esc_dispatch(&mut self, intermediates: &[u8], ignore: bool, byte: u8) {
        if ignore { return; }
        if self.handler.vt52() {
            self.handler.dec_escape(&[], byte);
            return;
        }
        if intermediates.is_empty() && byte == b'c' {
            self.state.preceding_char = None;
        }
        if intermediates.is_empty() && byte == b'\\' {
            self.observer.control(0x9c);
        }
        esc::dispatch(self.handler, intermediates, byte);
    }

    #[inline]
    fn terminated(&self) -> bool {
        self.terminated
    }
}
