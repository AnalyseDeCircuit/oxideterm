use std::{cell::RefCell, rc::Rc};

use oxideterm_terminal_engine::{Dispatch, GraphicsTarget, Input, TerminalEngine};
use oxideterm_terminal_engine::{
    event::{Event, EventListener},
    grid::Scroll,
    screen::{ClipboardType, Config, MIN_COLUMNS, MIN_SCREEN_LINES, Term},
};
use web_time::Instant;
use zeroize::Zeroizing;

use crate::{
    GraphicsOptions, TermMode, TerminalGraphicsState, TerminalPalette, TerminalSize,
    TerminalSnapshot,
    convert::{incremental_snapshot_from_term, snapshot_consuming_damage},
    palette::color_for_alacritty_request,
    size::window_size,
};

pub enum TerminalEmulatorEvent {
    Activity(crate::signals::Signals),
    /// Write these bytes to the same peer that supplied the input.
    PtyWrite(Zeroizing<Vec<u8>>),
    Title(Zeroizing<String>),
    ResetTitle,
    Bell,
    CursorBlinkingChange,
    Wakeup,
    ClipboardStore(ClipboardType, Zeroizing<String>),
}

pub type TerminalEmulatorEvents = Vec<TerminalEmulatorEvent>;

#[derive(Clone, Default)]
struct Listener(Rc<RefCell<Vec<Event>>>);

impl EventListener for Listener {
    fn send_event(&self, event: Event) {
        self.0.borrow_mut().push(event);
    }
}

impl Listener {
    fn drain(
        &self,
        term: &Term<Self>,
        size: TerminalSize,
        palette: &TerminalPalette,
        out: &mut TerminalEmulatorEvents,
    ) {
        use TerminalEmulatorEvent as Output;
        for event in self.0.borrow_mut().drain(..) {
            let reply = |text: String| Output::PtyWrite(Zeroizing::new(text.into_bytes()));
            out.push(match event {
                Event::PtyWriteC1(bytes) => Output::PtyWrite(Zeroizing::new(bytes)),
                Event::PtyWrite(text) => reply(text),
                Event::ColorRequest(index, format) => reply(format(color_for_alacritty_request(
                    index,
                    palette,
                    term.colors(),
                ))),
                Event::ColorSchemeRequest => reply(palette.color_scheme_report().to_owned()),
                Event::TextAreaSizeRequest(format) => reply(format(window_size(size))),
                Event::Title(text) => Output::Title(Zeroizing::new(text)),
                Event::ResetTitle => Output::ResetTitle,
                Event::Bell => Output::Bell,
                Event::MimeClipboard(_) | Event::ProgramResume(_) => continue,
                Event::Activity(signals) => Output::Activity(signals),
                Event::Notification(_) => continue,
                Event::CursorBlinkingChange => Output::CursorBlinkingChange,
                Event::ClipboardStore(target, text) => {
                    Output::ClipboardStore(target, Zeroizing::new(text))
                }
                Event::Wakeup | Event::MouseCursorDirty => Output::Wakeup,
                // There is no child process, and the grid only accepts clipboard stores.
                Event::Exit | Event::ChildExit(_) | Event::ClipboardLoad(..) => continue,
            });
        }
    }
}

/// One persistent parser and grid per terminal stream. The caller owns I/O and timers.
pub struct TerminalEmulator {
    term: Term<Listener>,
    engine: TerminalEngine,
    listener: Listener,
    graphics: TerminalGraphicsState,
    palette: TerminalPalette,
    size: TerminalSize,
}

impl TerminalEmulator {
    pub fn new(size: TerminalSize, graphics_options: GraphicsOptions) -> Self {
        let size = grid_size(size);
        let listener = Listener::default();
        let config = Config {
            kitty_keyboard: true,
            ..Config::default()
        };
        let mut term = Term::new(config, &size, listener.clone());
        let mut engine = TerminalEngine::new(graphics_options);
        engine.attach_grid(&mut term);
        Self {
            term,
            engine,
            listener,
            graphics: Default::default(),
            palette: Default::default(),
            size,
        }
    }

    /// Feed an empty slice at the sync deadline to publish an unterminated frame.
    #[must_use = "route terminal replies back to the peer"]
    pub fn feed_bytes(&mut self, bytes: &[u8]) -> TerminalEmulatorEvents {
        let mut out = Vec::new();
        let timed_out = self.engine.sync_due(false);
        let redraw = timed_out || !bytes.is_empty();
        if timed_out {
            self.dispatch(Input::Flush, &mut out);
        }
        self.listener
            .drain(&self.term, self.size, &self.palette, &mut out);
        self.dispatch(Input::Bytes(bytes), &mut out);
        if redraw
            && !out
                .iter()
                .any(|event| matches!(event, TerminalEmulatorEvent::Wakeup))
        {
            out.push(TerminalEmulatorEvent::Wakeup);
        }
        out
    }

    /// Locally generated display text cannot finish a peer's pending frame,
    /// issue device replies or write the host clipboard.
    pub fn feed_local(&mut self, bytes: &[u8]) {
        self.dispatch(Input::Local(bytes), &mut Vec::new());
    }

    /// No peer remains to receive replies. Keep the published screen but
    /// discard partial controls and file permissions before a new stream.
    pub fn finish_stream(&mut self) {
        if self.engine.sync_due(true) {
            self.dispatch(Input::Flush, &mut Vec::new());
        }
        self.term.finish_peer();
        self.listener.0.borrow_mut().clear();
        self.engine.restart();
    }

    fn dispatch(&mut self, input: Input<'_>, out: &mut TerminalEmulatorEvents) {
        self.engine.dispatch(
            &mut self.term,
            self.size,
            input,
            GraphicsTarget::Direct(&mut self.graphics),
            |segment| match segment {
                Dispatch::Text {
                    parser,
                    term,
                    bytes,
                    proof,
                } => {
                    parser.advance_framed(
                        term,
                        oxideterm_terminal_engine::ShellInput::new(bytes, None, proof),
                    );
                    self.listener.drain(term, self.size, &self.palette, out);
                }
                Dispatch::Flush { parser, term } => {
                    parser.stop_sync(term);
                }
                Dispatch::Reply(bytes) => {
                    out.push(TerminalEmulatorEvent::PtyWrite(Zeroizing::new(bytes)))
                }
            },
        );
    }

    pub fn sync_deadline(&self) -> Option<Instant> {
        self.engine.sync_deadline()
    }

    pub fn resize(&mut self, size: TerminalSize) -> TerminalEmulatorEvents {
        self.resize_with_area(size, None)
    }
    pub fn resize_with_area(
        &mut self,
        size: TerminalSize,
        area: Option<(u32, u32)>,
    ) -> TerminalEmulatorEvents {
        self.size = grid_size(size);
        self.term.resize_with_area(self.size, area);
        let mut out = Vec::new();
        self.listener
            .drain(&self.term, self.size, &self.palette, &mut out);
        for bytes in self.engine.sync_graphics(&mut self.graphics) {
            out.push(TerminalEmulatorEvent::PtyWrite(Zeroizing::new(bytes)));
        }
        out
    }

    pub fn scroll_display(&mut self, delta: i32) -> TerminalEmulatorEvents {
        self.term.scroll_display(Scroll::Delta(delta));
        let mut out = Vec::new();
        self.listener
            .drain(&self.term, self.size, &self.palette, &mut out);
        out
    }

    pub fn clear_buffer(&mut self) {
        crate::clear_terminal_buffer(&mut self.term);
        self.graphics.clear();
        self.set_selection(None);
    }
    pub fn mode(&self) -> TermMode {
        *self.term.mode()
    }

    pub fn set_scrollback_limit(&mut self, lines: usize) -> bool {
        self.term.set_scrollback_limit(lines)
    }

    pub fn cursor_blinking(&self) -> bool {
        self.term.cursor_style().blinking
    }

    pub fn search_matches(&self, query: &str) -> Vec<crate::TerminalSearchMatch> {
        crate::search::search_matches_from_term(&self.term, self.size.cols, query)
    }

    pub fn begin_search(
        &self,
        query: &crate::search::scrollback::TerminalSearchQuery,
    ) -> crate::search::scrollback::ScrollbackScan {
        crate::search::scrollback::ScrollbackScan::new(&self.term, self.size.cols, query)
    }

    pub fn advance_search(&self, scan: &mut crate::search::scrollback::ScrollbackScan) -> bool {
        scan.advance(|| &self.term, &|| false)
    }

    pub fn finish_search(
        &self,
        scan: crate::search::scrollback::ScrollbackScan,
    ) -> Vec<crate::TerminalSearchMatch> {
        scan.finish(&|| false).resolve(|| &self.term)
    }

    pub fn set_selection(&mut self, selection: Option<crate::TerminalSelectionRange>) {
        crate::selection::set_term_selection(&mut self.term, selection);
    }

    pub fn selection(&self) -> Option<crate::TerminalSelectionRange> {
        crate::selection::term_selection(&self.term)
    }

    pub fn snapshot(&mut self) -> TerminalSnapshot {
        snapshot_consuming_damage(&mut self.term, self.size, &self.graphics, &self.palette)
    }

    /// Pass the last snapshot from this emulator; damage is consumed once per frame.
    pub fn incremental_snapshot(&mut self, previous: &TerminalSnapshot) -> TerminalSnapshot {
        incremental_snapshot_from_term(
            &mut self.term,
            self.size,
            &self.graphics,
            &self.palette,
            previous,
        )
    }

    pub fn palette_mut(&mut self) -> &mut TerminalPalette {
        self.term.mark_fully_damaged();
        &mut self.palette
    }

    pub fn set_palette(&mut self, palette: TerminalPalette) {
        *self.palette_mut() = palette;
    }

    pub fn set_legacy_keys(&mut self, keys: crate::LegacyKeys) {
        self.term.set_legacy_keys(keys);
    }

    pub fn emulation_mode(&self) -> crate::TerminalEmulationMode {
        self.term.emulation_mode()
    }

    pub fn set_emulation_mode(&mut self, mode: crate::TerminalEmulationMode) {
        self.term.set_emulation_mode(mode);
    }

    pub fn set_unicode_width_policy(
        &mut self,
        policy: oxideterm_terminal_engine::screen::UnicodeWidthPolicy,
    ) {
        self.term.set_unicode_width_policy(policy);
    }

    pub fn graphics_options(&self) -> &GraphicsOptions {
        self.engine.options()
    }
}

fn grid_size(size: TerminalSize) -> TerminalSize {
    TerminalSize {
        cols: size.cols.clamp(MIN_COLUMNS, u16::MAX.into()),
        rows: size.rows.clamp(MIN_SCREEN_LINES, u16::MAX.into()),
        ..size
    }
}
