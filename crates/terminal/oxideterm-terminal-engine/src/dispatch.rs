use std::cell::Cell;

use alacritty_terminal::{event::EventListener, term::Term};
use oxideterm_terminal_graphics::{
    GraphicsIngress, GraphicsOptions, TerminalGraphicsEvent, TerminalGraphicsSegment,
};
use web_time::Instant;

use crate::{
    TerminalParser, TerminalSize,
    graphics::{apply_graphics_terminal_event, graphics_cursor_from_term},
};

/// Only ingress can certify a verbatim batch. It has already consumed the
/// protocol state for these bytes, so the batch must not be scanned again.
#[must_use]
pub struct PreparedText<'a>(&'a [u8]);

pub enum Input<'a> {
    Bytes(&'a [u8]),
    Prepared(PreparedText<'a>),
    /// Publish an outstanding synchronized update on timeout or EOF.
    Flush,
}

/// Text may need a transport-specific decoder before it can enter the ANSI
/// parser. Graphics cursor effects have already been applied to the grid.
pub enum Dispatch<'a, T: EventListener> {
    Text {
        parser: &'a mut TerminalParser,
        term: &'a mut Term<T>,
        bytes: &'a [u8],
    },
    Graphics(TerminalGraphicsEvent),
}

/// One engine per display stream, including each independent tmux pane.
pub struct TerminalEngine {
    parser: TerminalParser,
    ingress: GraphicsIngress,
}

impl TerminalEngine {
    pub fn new(options: GraphicsOptions) -> Self {
        Self {
            parser: TerminalParser::new(),
            ingress: GraphicsIngress::new(options),
        }
    }

    /// For already separated local ANSI updates, not raw transport input.
    pub fn parser_mut(&mut self) -> &mut TerminalParser {
        &mut self.parser
    }

    pub fn options(&self) -> &GraphicsOptions {
        self.ingress.options()
    }

    pub fn sync_deadline(&self) -> Option<Instant> {
        self.ingress
            .sync_deadline()
            .into_iter()
            .chain(self.parser.deadline())
            .min()
    }

    pub fn sync_bytes_count(&self) -> usize {
        self.parser.sync_bytes_count()
    }

    pub fn end_stream(&mut self) {
        self.ingress.end_stream();
    }

    pub fn restart(&mut self) {
        self.ingress.reset_stream();
        self.parser = TerminalParser::new();
    }

    /// Resize can generate placement changes without an input packet.
    pub fn synchronize_grid(&mut self) -> Vec<TerminalGraphicsEvent> {
        self.ingress.synchronize_grid()
    }

    pub fn attach_grid<T: EventListener>(&mut self, term: &mut Term<T>) {
        self.ingress.attach_grid(term.graphics_events());
    }

    /// A successful preflight lets the PTY decode and observe text outside
    /// the grid lock. Failure leaves the whole input for ordered dispatch.
    pub fn prepare_plain<'a>(&mut self, bytes: &'a [u8]) -> Option<PreparedText<'a>> {
        self.ingress
            .try_advance_plain_bytes(bytes)
            .then_some(PreparedText(bytes))
    }

    /// The cursor is sampled again after each segment, including when text
    /// switches screens. Never queue borrowed slices past this call.
    pub fn dispatch<T: EventListener>(
        &mut self,
        term: &mut Term<T>,
        size: TerminalSize,
        input: Input<'_>,
        mut emit: impl FnMut(Dispatch<'_, T>),
    ) {
        self.attach_grid(term);
        let cursor = Cell::new(graphics_cursor_from_term(term, size));
        let parser = &mut self.parser;
        let mut advance = |segment: TerminalGraphicsSegment<'_>| {
            match segment {
                TerminalGraphicsSegment::Terminal(bytes) => {
                    emit(Dispatch::Text {
                        parser,
                        term,
                        bytes: &bytes,
                    });
                }
                TerminalGraphicsSegment::Event(event) => {
                    apply_graphics_terminal_event(term, &event);
                    emit(Dispatch::Graphics(event));
                }
            }
            cursor.set(graphics_cursor_from_term(term, size));
        };
        match input {
            Input::Bytes(bytes) => self
                .ingress
                .advance_ordered(bytes, advance, || cursor.get()),
            Input::Prepared(PreparedText(bytes)) => {
                for event in self.ingress.synchronize_grid() {
                    advance(TerminalGraphicsSegment::Event(event));
                }
                advance(TerminalGraphicsSegment::Terminal(bytes.into()));
                for event in self.ingress.synchronize_grid() {
                    advance(TerminalGraphicsSegment::Event(event));
                }
            }
            Input::Flush => {
                self.ingress
                    .commit_synchronized(&mut advance, &mut || cursor.get());
                if parser.deadline().is_some() {
                    parser.stop_sync(term);
                }
            }
        }
    }
}
