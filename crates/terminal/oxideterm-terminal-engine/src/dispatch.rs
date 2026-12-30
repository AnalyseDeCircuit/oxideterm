use std::cell::Cell;

use oxideterm_terminal_engine_core::{
    ansi::Handler, event::EventListener, grid::Dimensions, screen::Term,
};
use oxideterm_terminal_graphics::{
    GraphicsContext, GraphicsIngress, GraphicsOptions, TerminalGraphicsEvent,
    TerminalGraphicsSegment,
};
use web_time::Instant;

use crate::stream::Verbatim;
use crate::{
    GraphicsTarget, TerminalGraphicsState, TerminalParser, TerminalSize,
    graphics::{apply_graphics_terminal_event, graphics_cursor_from_term},
};

/// Only ingress can certify a verbatim batch. It has already consumed the
/// protocol state for these bytes, so the batch must not be scanned again.
#[must_use]
pub struct PreparedText<'a>(Verbatim<'a>);

pub enum Input<'a> {
    Bytes(&'a [u8]),
    /// A self-contained local echo or plugin write, never peer output.
    Local(&'a [u8]),
    Prepared(PreparedText<'a>),
    Ordered(&'a [u8]),
    /// Service due timers without publishing an unrelated synchronized frame.
    Flush,
    /// Publish all outstanding frame data before the stream is retired.
    Finish,
}

impl Input<'static> {
    pub fn flush(eof: bool) -> Self {
        if eof { Self::Finish } else { Self::Flush }
    }
}

/// Text may need a transport-specific decoder before it can enter the ANSI
/// parser. Graphics cursor effects have already been applied to the grid.
pub enum Dispatch<'a, T: EventListener> {
    Text {
        parser: &'a mut TerminalParser,
        term: &'a mut Term<T>,
        bytes: &'a [u8],
        proof: Option<Verbatim<'a>>,
    },
    /// Replay pending ANSI bytes through the same observers as normal input.
    Flush {
        parser: &'a mut TerminalParser,
        term: &'a mut Term<T>,
    },
    Reply(Vec<u8>),
}

/// One engine per display stream, including each independent tmux pane.
pub struct TerminalEngine {
    parser: TerminalParser,
    ingress: GraphicsIngress,
    display_revision: u64,
    clipboard_deadline: Option<Instant>,
}

impl TerminalEngine {
    pub fn new(options: GraphicsOptions) -> Self {
        Self {
            parser: TerminalParser::new(),
            ingress: GraphicsIngress::new(options),
            display_revision: 0,
            clipboard_deadline: None,
        }
    }

    /// Complete, host-generated ANSI (cursor positioning, prompt repair or
    /// prediction) must not consume an unfinished escape from the peer.
    pub fn apply_local_ansi<T: EventListener>(term: &mut Term<T>, bytes: &[u8]) {
        Self::dispatch_notice(term, bytes, |parser, term, bytes| {
            parser.advance(term, bytes)
        });
    }

    /// A local status message may need shell mark tracking but never participates
    /// in a transport's partially received control sequence or audit stream.
    pub fn dispatch_notice<T: EventListener>(
        term: &mut Term<T>,
        bytes: &[u8],
        emit: impl FnOnce(&mut TerminalParser, &mut Term<T>, &[u8]),
    ) {
        emit(&mut TerminalParser::new(), term, bytes);
    }

    /// Capture data already contains ANSI rather than a graphics protocol.
    /// Replace only parser state; the transport and its file grants survive.
    pub fn replace_capture<T: EventListener>(&mut self, term: &mut Term<T>, lines: &[Vec<u8>]) {
        self.ingress.clear_pending_stream();
        self.attach_grid(term);
        self.parser = TerminalParser::new();
        term.replace_viewport(|term| {
            for (index, line) in lines.iter().take(term.screen_lines()).enumerate() {
                if index != 0 {
                    self.parser.advance(term, b"\r\n");
                }
                self.parser.advance(term, line);
            }
        });
    }

    pub fn set_utf8_wire(&mut self, utf8: bool) {
        self.ingress.set_utf8_wire(utf8);
    }

    pub fn options(&self) -> &GraphicsOptions {
        self.ingress.options()
    }

    pub fn set_graphics_limits(
        &mut self,
        limits: oxideterm_terminal_graphics::GraphicsLimits,
        mut target: GraphicsTarget<'_>,
    ) -> bool {
        let events = self.ingress.set_limits(limits);
        if events.is_empty() {
            return false;
        }
        self.display_revision = self.display_revision.wrapping_add(1);
        // Eviction cannot generate a reply or advance a synchronized frame.
        target.apply(TerminalGraphicsEvent::Batch(events));
        true
    }

    pub fn sync_deadline(&self) -> Option<Instant> {
        self.ingress
            .sync_deadline()
            .into_iter()
            .chain(self.parser.deadline())
            .chain(self.clipboard_deadline)
            .min()
    }

    pub fn sync_delay(&self) -> Option<std::time::Duration> {
        self.sync_deadline()
            .map(|at| at.saturating_duration_since(Instant::now()))
    }

    pub fn sync_due(&self, eof: bool) -> bool {
        self.sync_deadline()
            .is_some_and(|at| eof || at <= Instant::now())
    }

    pub fn sync_bytes_count(&self) -> usize {
        self.parser.sync_bytes_count()
    }

    pub fn sync_buffer_capacity(&self) -> usize {
        self.parser.sync_buffer_capacity()
    }

    pub fn release_idle_sync_buffer(&mut self) {
        self.parser.release_idle_sync_buffer();
    }

    pub fn end_stream(&mut self) {
        self.clipboard_deadline = None;
        self.ingress.end_stream();
    }

    pub fn restart(&mut self) {
        self.clipboard_deadline = None;
        self.ingress.reset_stream();
        self.parser = TerminalParser::new();
    }

    /// Geometry-only changes contain no peer requests. Deliver them as one
    /// transaction when the placement owner is independent of the parser.
    pub fn grid_changes(&mut self) -> Option<TerminalGraphicsEvent> {
        let changes = self.ingress.synchronize_grid();
        (!changes.is_empty()).then_some(TerminalGraphicsEvent::Batch(changes))
    }

    /// Resize and reflow can change placements even when the peer is idle.
    /// Defer any protocol replies until after the grid lock is released.
    #[must_use]
    pub fn sync_graphics(&mut self, state: &mut TerminalGraphicsState) -> Vec<Vec<u8>> {
        self.grid_changes()
            .and_then(|event| state.handle_event(event))
            .into_iter()
            .collect()
    }

    pub fn attach_grid<T: EventListener>(&mut self, term: &mut Term<T>) {
        self.ingress.attach_grid(term.graphics_events());
    }

    /// A successful preflight lets the PTY decode and observe text outside
    /// the grid lock. Failure leaves the whole input for ordered dispatch.
    pub fn prepare_input<'a>(&mut self, bytes: &'a [u8]) -> Input<'a> {
        match self.ingress.prepare_verbatim(bytes) {
            Some(proof) => Input::Prepared(PreparedText(proof)),
            None => Input::Ordered(bytes),
        }
    }

    pub fn prepare_prescanned<'a>(&mut self, proof: Verbatim<'a>) -> Input<'a> {
        if !proof.bytes().is_empty() && self.ingress.accepts_prescanned_text() {
            Input::Prepared(PreparedText(proof))
        } else {
            self.prepare_input(proof.bytes())
        }
    }

    pub fn display_revision(&self) -> u64 {
        self.display_revision
    }

    /// The cursor is sampled again after each segment, including when text
    /// switches screens. Never queue borrowed slices past this call.
    pub fn dispatch<'g, T: EventListener>(
        &mut self,
        term: &'g mut Term<T>,
        size: TerminalSize,
        input: Input<'_>,
        graphics: GraphicsTarget<'_>,
        emit: impl FnMut(Dispatch<'_, T>),
    ) {
        self.dispatch_inner(
            term,
            None::<fn() -> &'g mut Term<T>>,
            size,
            input,
            graphics,
            emit,
        );
    }

    /// The parser remains the sole stream owner. Only the grid guard is
    /// released during image decoding; synchronized frames remain atomic.
    pub fn dispatch_locked<T: EventListener, G: std::ops::DerefMut<Target = Term<T>>>(
        &mut self,
        mut lock: impl FnMut() -> G,
        size: TerminalSize,
        input: Input<'_>,
        graphics: GraphicsTarget<'_>,
        emit: impl FnMut(Dispatch<'_, T>),
    ) -> G {
        let guard = lock();
        self.dispatch_inner(guard, Some(lock), size, input, graphics, emit)
    }
    fn dispatch_inner<T: EventListener, G: std::ops::DerefMut<Target = Term<T>>>(
        &mut self,
        mut initial: G,
        mut lock: Option<impl FnMut() -> G>,
        size: TerminalSize,
        input: Input<'_>,
        mut graphics: GraphicsTarget<'_>,
        mut emit: impl FnMut(Dispatch<'_, T>),
    ) -> G {
        let term = &mut *initial;
        if matches!(input, Input::Flush) {
            self.ingress.expire_upload();
            if self.clipboard_deadline.is_some_and(|d| d <= Instant::now()) {
                term.expire_clipboard();
                self.clipboard_deadline = term.clipboard_deadline();
            }
            // A maintenance wake must not publish a future DEC 2026 frame.
            // EOF bypasses maintenance and commits the frame unconditionally.
            if !self.sync_due(false) {
                return initial;
            }
        }
        let input = match input {
            Input::Bytes(bytes) => self.prepare_input(bytes),
            other => other,
        };
        self.attach_grid(term);
        let before = term.display_stamp();
        let mut graphics_changed = false;
        let context = |term: &Term<T>| GraphicsContext {
            cursor: graphics_cursor_from_term(term, size),
            vt52: term.vt52(),
            c1: term.c1_controls(),
            legacy: term.legacy_encoding(),
            substitute: true,
        };
        let cursor = Cell::new(context(term));
        let release = lock.is_some()
            && self.parser.deadline().is_none()
            && matches!(&input, Input::Ordered(bytes) if self.ingress.can_release_grid(bytes));
        let mut held = if release {
            drop(initial);
            None
        } else {
            Some(initial)
        };
        let mut pending = Vec::new();
        let finish_frame = matches!(input, Input::Local(_) | Input::Flush | Input::Finish);
        let mut local;
        let parser = if matches!(input, Input::Local(_)) {
            local = TerminalParser::new();
            &mut local
        } else {
            &mut self.parser
        };
        let mut advance = |segment: TerminalGraphicsSegment<'_>, framing: Option<Verbatim<'_>>| {
            let term = &mut **held.get_or_insert_with(|| lock.as_mut().unwrap()());
            match segment {
                TerminalGraphicsSegment::Terminal(bytes) => {
                    emit(Dispatch::Text {
                        parser,
                        term,
                        bytes: &bytes,
                        proof: framing,
                    });
                }
                TerminalGraphicsSegment::Event(event) => {
                    graphics_changed |= !matches!(event, TerminalGraphicsEvent::Respond(_));
                    apply_graphics_terminal_event(term, &event);
                    match event {
                        TerminalGraphicsEvent::Respond(bytes) => emit(Dispatch::Reply(bytes)),
                        event => match &mut graphics {
                            GraphicsTarget::Direct(_) => pending.push(event),
                            GraphicsTarget::Deferred(events) => events.push(event),
                        },
                    }
                }
            }
            cursor.set(context(term));
            if release {
                held.take();
            }
        };
        match input {
            Input::Bytes(_) => unreachable!("input was preflighted"),
            Input::Ordered(bytes) => self
                .ingress
                .advance_after_probe(bytes, &mut advance, || cursor.get()),
            Input::Local(bytes) => {
                self.ingress
                    .advance_local(bytes, &mut advance, || cursor.get());
            }
            Input::Prepared(PreparedText(scan)) => {
                for event in self.ingress.synchronize_grid() {
                    advance(TerminalGraphicsSegment::Event(event), None);
                }
                advance(
                    TerminalGraphicsSegment::Terminal(scan.bytes().into()),
                    Some(scan),
                );
                for event in self.ingress.synchronize_grid() {
                    advance(TerminalGraphicsSegment::Event(event), None);
                }
            }
            Input::Flush | Input::Finish => {
                self.ingress
                    .commit_synchronized(&mut advance, &mut || cursor.get());
            }
        }
        let mut guard = held.unwrap_or_else(|| lock.as_mut().unwrap()());
        let term = &mut *guard;
        if !pending.is_empty() {
            graphics.apply(TerminalGraphicsEvent::Batch(pending));
        }
        if finish_frame && parser.deadline().is_some() {
            // ANSI replay bypasses the segment callback. Publish its grid
            // changes now: EOF may leave no next packet to collect them.
            emit(Dispatch::Flush { parser, term });
            term.capture_graphics_placeholders();
            for event in self.ingress.synchronize_grid() {
                graphics_changed = true;
                apply_graphics_terminal_event(term, &event);
                if let Some(reply) = graphics.apply(event) {
                    emit(Dispatch::Reply(reply));
                }
            }
        }
        self.clipboard_deadline = term.clipboard_deadline();
        if graphics_changed || before != term.display_stamp() {
            self.display_revision = self.display_revision.wrapping_add(1);
        }
        guard
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxideterm_terminal_engine_core::{
        event::VoidListener,
        index::{Column, Line},
        screen::Config,
    };

    #[test]
    fn capture_uses_utf8_rows_without_consuming_live_status_line_or_single_shift() {
        let size = TerminalSize {
            cols: 20,
            rows: 3,
            cell_width: 8,
            cell_height: 16,
        };
        let mut term = Term::new(Config::default(), &size, VoidListener);
        let mut engine = TerminalEngine::new(GraphicsOptions::default());
        TerminalEngine::apply_local_ansi(&mut term, b"\x1b[2$~\x1b[1$}\x1b%@\x1b*0\x1bN");
        engine.replace_capture(&mut term, &["中文".as_bytes().to_vec(), b"row2".to_vec()]);
        TerminalEngine::apply_local_ansi(&mut term, b"q\xe9");
        assert_eq!(term.grid()[Line(0)].cell(Column(0)).c, '中');
        assert_eq!(term.grid()[Line(1)].cell(Column(0)).c, 'r');
        assert_eq!(term.grid()[Line(2)].cell(Column(0)).c, '─');
        assert_eq!(term.grid()[Line(2)].cell(Column(1)).c, 'é');
    }

    #[test]
    fn only_eof_publishes_the_last_frame_when_maintenance_is_due() {
        let size = TerminalSize {
            cols: 20,
            rows: 3,
            cell_width: 8,
            cell_height: 16,
        };
        let mut term = Term::new(Config::default(), &size, VoidListener);
        let mut engine = TerminalEngine::new(GraphicsOptions::default());
        let mut graphics = TerminalGraphicsState::default();
        let mut dispatch = |engine: &mut TerminalEngine, term: &mut Term<VoidListener>, input| {
            engine.dispatch(
                term,
                size,
                input,
                GraphicsTarget::Direct(&mut graphics),
                |part| match part {
                    Dispatch::Text {
                        parser,
                        term,
                        bytes,
                        ..
                    } => parser.advance(term, bytes),
                    Dispatch::Flush { parser, term } => {
                        parser.stop_sync(term);
                    }
                    Dispatch::Reply(_) => panic!("unexpected reply to plain text"),
                },
            );
        };
        dispatch(&mut engine, &mut term, Input::Bytes(b"\x1b[?2026hEND"));
        for eof in [false, true] {
            engine.clipboard_deadline = Some(Instant::now());
            dispatch(&mut engine, &mut term, Input::flush(eof));
            let text: String = (0..3)
                .map(|x| term.grid()[Line(0)].cell(Column(x)).c)
                .collect();
            assert_eq!(text, if eof { "END" } else { "   " });
        }
    }
}
