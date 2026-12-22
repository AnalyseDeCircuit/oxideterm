// SPDX-License-Identifier: Apache-2.0
//
// This module was originally part of the `alacritty_terminal` crate, which is
// licensed under the Apache License, Version 2.0 and is part of the Alacritty
// project (https://github.com/alacritty/alacritty).
// Adapted by OxideTerm from vte 0.15.0, src/ansi.rs. See ../../NOTICE.

use vte::{Params, Parser, Perform};

use super::synchronized::SyncState;
use super::{Handler, StdSyncHandler, Timeout, control, esc, osc};

/// REP and synchronized output belong to the display stream, not the byte parser.
#[derive(Debug, Default)]
pub(super) struct ProcessorState<T: Timeout> {
    /// Last processed character for repetition.
    pub(super) preceding_char: Option<char>,

    /// State for synchronized terminal updates.
    pub(super) sync_state: SyncState<T>,
}

/// Interprets byte-parser callbacks against a borrowed terminal screen.
#[derive(Default)]
pub struct Processor<T: Timeout = StdSyncHandler> {
    pub(super) state: ProcessorState<T>,
    pub(super) parser: Parser,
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
        self.advance_inner(handler, bytes, None);
    }

    /// A frame captured by shell integration can bypass byte assembly only
    /// between controls. Never apply it ahead of a pending synchronized update.
    pub(crate) fn advance_osc<H: Handler>(&mut self, handler: &mut H, raw: &[u8], payload: &[u8]) {
        if !self.state.sync_state.timeout.pending_timeout() {
            let mut performer = Performer::new(&mut self.state, handler);
            if self.parser.try_dispatch_osc(&mut performer, payload, raw.ends_with(b"\x07")) {
                return;
            }
        }
        self.advance(handler, raw);
    }

    /// A buffered sync frame owns different bytes and never inherits this proof.
    #[inline]
    pub fn advance_utf8<H: Handler>(&mut self, handler: &mut H, text: &str) {
        self.advance_inner(handler, text.as_bytes(), Some(text));
    }

    #[inline]
    fn advance_inner<H: Handler>(
        &mut self, handler: &mut H, bytes: &[u8], valid: Option<&str>,
    ) {
        let mut processed = 0;
        while processed != bytes.len() {
            if self.state.sync_state.timeout.pending_timeout() {
                processed += self.advance_sync(handler, &bytes[processed..]);
            } else {
                let mut performer = Performer::new(&mut self.state, handler);
                processed += match valid.and_then(|text| text.get(processed..)) {
                    Some(text) => self.parser.advance_utf8_until_terminated(&mut performer, text),
                    None => self.parser.advance_until_terminated(&mut performer, &bytes[processed..]),
                };
            }
        }
    }
}

/// Callbacks borrow the screen only until the next synchronized-update boundary.
pub(super) struct Performer<'a, H: Handler, T: Timeout> {
    pub(super) state: &'a mut ProcessorState<T>,
    pub(super) handler: &'a mut H,

    /// Whether the parser should be prematurely terminated.
    pub(super) terminated: bool,
}

impl<'a, H: Handler, T: Timeout> Performer<'a, H, T> {
    #[inline]
    pub(super) fn new(state: &'a mut ProcessorState<T>, handler: &'a mut H) -> Self {
        Self { state, handler, terminated: false }
    }
}

impl<'a, H, T> Perform for Performer<'a, H, T>
where
    H: Handler + 'a,
    T: Timeout,
{
    #[inline]
    fn print(&mut self, c: char) {
        self.handler.input(c);
        self.state.preceding_char = Some(c);
    }

    #[inline]
    fn print_text(&mut self, text: &str) {
        self.handler.input_text(text);
        if let Some(character) = text.chars().next_back() {
            self.state.preceding_char = Some(character);
        }
    }

    #[inline]
    fn print_ascii(&mut self, text: &str) {
        self.handler.input_ascii(text);
        if let Some(&last) = text.as_bytes().last() {
            self.state.preceding_char = Some(char::from(last));
        }
    }

    #[inline]
    fn print_sgr_lines(&mut self, lines: &mut vte::SgrLines<'_>) {
        if let Some(c) = self.handler.input_sgr_lines(lines) {
            self.state.preceding_char = Some(c);
        }
    }

    #[inline]
    fn print_indexed_lines(&mut self, text: &str, ends: &[usize], ascii_max: Option<usize>) {
        self.handler.input_indexed_lines(text, ends, ascii_max);
        // REP repeats the final printable scalar, skipping any empty records.
        let mut end = text.len();
        for &previous in ends.iter().rev().skip(1).chain(core::iter::once(&0)) {
            if end > previous + 2 {
                self.state.preceding_char = text[previous..end - 2].chars().next_back();
                break;
            }
            end = previous;
        }
    }

    #[inline]
    fn execute(&mut self, byte: u8) {
        control::execute(self.handler, byte);
    }

    // Graphics ingress owns supported DCS payloads. The default Perform
    // hooks discard unsupported DCS without logging private terminal bytes.
    #[inline]
    fn osc_dispatch(&mut self, params: &[&[u8]], bell_terminated: bool) {
        osc::dispatch(self.handler, params, bell_terminated);
    }

    #[inline]
    fn csi_dispatch(
        &mut self, params: &Params, intermediates: &[u8], ignore: bool, action: char,
    ) {
        self.interpret_csi(params, intermediates, ignore, action);
    }

    #[inline]
    fn esc_dispatch(&mut self, intermediates: &[u8], _ignore: bool, byte: u8) {
        esc::dispatch(self.handler, intermediates, byte);
    }

    #[inline]
    fn can_terminate_in_ground(&self) -> bool {
        // Only the synchronized-update CSI can terminate the ANSI performer.
        false
    }

    #[inline]
    fn can_terminate_in_osc(&self) -> bool {
        false
    }

    #[inline]
    fn terminated(&self) -> bool {
        self.terminated
    }
}
