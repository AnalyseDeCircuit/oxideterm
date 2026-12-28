//! One borrowed display batch fans out to the active session consumers.
//! Trigger matching runs on the parser thread after releasing the grid.

use std::time::Instant;

use oxideterm_terminal_engine::stream::TextObserver;
use oxideterm_terminal_triggers::TerminalTriggerStream;
use zeroize::Zeroizing;

use crate::privilege_prompt::{PromptBatch, TerminalPrivilegePromptStream};
use crate::{TerminalEvent, TerminalPrivilegePromptEvent};

pub(crate) use oxideterm_modem_transfer::consumer::ScannedText;

pub(crate) fn prepare_output<'a>(
    engine: &mut oxideterm_terminal_engine::TerminalEngine,
    bytes: &'a [u8],
    scan: Option<ScannedText<'a>>,
) -> oxideterm_terminal_engine::Input<'a> {
    // A plugin transform, a reassembled UTF-8 suffix or a sub-slice invalidates
    // the original framing proof even if the decoded text looks identical.
    if let Some(scan) =
        scan.filter(|s| !s.private_or_partial() && std::ptr::eq(s.text().as_bytes(), bytes))
    {
        engine.prepare_prescanned(oxideterm_terminal_engine::stream::Verbatim::prescanned(
            scan.text(),
            scan.ascii(),
            scan.has_csi(),
        ))
    } else {
        engine.prepare_input(bytes)
    }
}

#[derive(Clone, Copy)]
pub struct OutputCapture {
    pub raw: bool,
    pub printable: bool,
    /// Optional marker notifications, independent of the transfer protocol consumer.
    pub magic: bool,
}

// This tap is owned by the parser. Only callbacks inside a single dispatch
// share it; it never enters the foreground event queue.
#[derive(Default, Clone)]
pub(crate) struct ManualCapture(
    Option<std::sync::Arc<std::sync::Mutex<oxideterm_terminal_recording::RecordingFeed>>>,
);

impl ManualCapture {
    pub(crate) fn set(
        &mut self,
        next: Option<oxideterm_terminal_recording::RecordingFeed>,
        cols: usize,
        rows: usize,
    ) {
        self.0.take();
        let mut active = None;
        oxideterm_terminal_recording::RecordingFeed::install(&mut active, next, cols, rows);
        self.0 = active.map(|feed| std::sync::Arc::new(std::sync::Mutex::new(feed)));
    }
    pub(crate) fn enabled(&self) -> bool {
        self.0
            .as_ref()
            .is_some_and(|feed| feed.lock().unwrap().enabled())
    }
    pub(crate) fn resize(&self, cols: usize, rows: usize) {
        if let Some(feed) = &self.0 {
            feed.lock().unwrap().resize(cols, rows);
        }
    }
    pub(crate) fn output(&self, bytes: &[u8]) {
        if let Some(feed) = &self.0 {
            feed.lock().unwrap().output(bytes);
        }
    }
    pub(crate) fn output_owned(&self, bytes: Vec<u8>) -> Vec<u8> {
        if let Some(feed) = &self.0 {
            return feed.lock().unwrap().output_owned(bytes);
        }
        Vec::new()
    }
}

// Only adjacent trims commute. Never move one past a created mark,
// a prompt or any other event with a position in terminal history.
pub(crate) fn merge_trim(mut last: Option<&mut TerminalEvent>, next: &TerminalEvent) -> bool {
    use crate::TerminalCommandMarkEvent::HistoryTrimmed;
    if let (
        Some(TerminalEvent::TmuxShell(id, active, a)),
        TerminalEvent::TmuxShell(other, foreground, b),
    ) = (&mut last.as_deref_mut(), next)
        && id == other
        && active == foreground
    {
        return merge_trim(Some(a), b);
    }
    if let (
        Some(TerminalEvent::CommandMark(HistoryTrimmed { lines })),
        TerminalEvent::CommandMark(HistoryTrimmed { lines: additional }),
    ) = (last, next)
    {
        *lines = lines.saturating_add(*additional);
        return true;
    }
    false
}

impl Default for OutputCapture {
    fn default() -> Self {
        Self {
            raw: false,
            printable: false,
            magic: true,
        }
    }
}

impl From<bool> for OutputCapture {
    fn from(raw: bool) -> Self {
        Self {
            raw,
            printable: false,
            ..Self::default()
        }
    }
}

/// One segment of committed text, not raw wire bytes. Controls are indexed
/// as they arrive so the unlocked reader never has to parse ANSI or find LF.
#[derive(Default)]
struct TriggerInput {
    text: Zeroizing<String>,
    controls: Vec<usize>,
}

impl TriggerInput {
    fn control(&mut self, byte: u8) {
        self.controls.push(self.text.len());
        // C1 controls have the same trigger semantics as an ignored C0.
        self.text
            .push(char::from(if byte.is_ascii() { byte } else { 0 }));
    }

    fn lines(&mut self, text: &str, ends: &[usize]) {
        let base = self.text.len();
        self.text.push_str(text);
        self.controls.extend(ends.iter().map(|end| base + end - 1));
    }

    fn scan(
        self,
        stream: &mut TerminalTriggerStream,
        now: Instant,
        emit: &mut dyn FnMut(TerminalEvent),
    ) {
        let mut matched = |m| emit(TerminalEvent::TriggerMatched(m));
        let mut start = 0;
        for at in self.controls {
            let span = &self.text[start..at];
            // Indexed CRLF uses one boundary. LF performs the same terminated
            // scan as CR and releases any after-line matches immediately.
            let byte = self.text.as_bytes()[at];
            let text = if byte == b'\n' {
                span.strip_suffix('\r').unwrap_or(span)
            } else {
                span
            };
            stream.push_printable(text, now, &mut matched);
            stream.push_control(byte, now, &mut matched);
            start = at + 1;
        }
        stream.push_printable(&self.text[start..], now, &mut matched);
        stream.finish_output(now, matched);
    }
}

/// Segment boundaries are also match/cooldown boundaries. Only hold events
/// that would otherwise overtake a deferred match, for this dispatch alone.
pub(crate) struct Delivery<'a> {
    pub(crate) login: Option<&'a mut crate::login::Run>,
    stream: Option<&'a mut TerminalTriggerStream>,
    emit: &'a mut dyn FnMut(TerminalEvent),
    scans: Vec<(usize, Instant, TriggerInput)>,
    delivered: usize,
    events: Vec<TerminalEvent>,
    pub(crate) prompt_changes: u64,
}

/// A single SSH worker turn. Offsets refer to the unpublished session
/// event queue and keep matches ordered with prompts and recordings.
#[derive(Default)]
pub(crate) struct PendingScans(Vec<(usize, Instant, TriggerInput)>);

impl PendingScans {
    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(crate) fn resolve(
        self,
        stream: &mut TerminalTriggerStream,
        events: Vec<TerminalEvent>,
    ) -> Vec<TerminalEvent> {
        let mut result = Vec::with_capacity(events.len());
        let mut events = events.into_iter();
        let mut sent = 0;
        for (before, now, input) in self.0 {
            result.extend(events.by_ref().take(before - sent));
            sent = before;
            input.scan(stream, now, &mut |event| result.push(event));
        }
        result.extend(events);
        result
    }
}

impl<'a> Delivery<'a> {
    pub(crate) fn new(
        stream: Option<&'a mut TerminalTriggerStream>,
        emit: &'a mut dyn FnMut(TerminalEvent),
    ) -> Self {
        Self {
            stream: stream.filter(|s| s.has_output_triggers()),
            login: None,
            emit,
            scans: Vec::new(),
            delivered: 0,
            events: Vec::new(),
            prompt_changes: 0,
        }
    }

    pub(crate) fn emit(&mut self, event: TerminalEvent) {
        if matches!(event, TerminalEvent::PrivilegePrompt(_)) {
            self.prompt_changes += 1;
        }
        if self.scans.is_empty() {
            self.delivered += 1;
            (self.emit)(event);
        } else {
            self.events.push(event);
        }
    }

    pub(crate) fn defer(self, queue: &mut PendingScans, initial_events: usize) {
        if self.login.is_some() || self.scans.is_empty() {
            return self.finish();
        }
        let base = initial_events + self.delivered;
        queue.0.extend(
            self.scans
                .into_iter()
                .map(|(index, now, input)| (base + index, now, input)),
        );
        self.events.into_iter().for_each(self.emit);
    }

    pub(crate) fn finish(mut self) {
        if self.scans.is_empty() {
            return;
        }
        let mut events = self.events.into_iter();
        let mut sent = 0;
        for (before, now, input) in self.scans {
            events
                .by_ref()
                .take(before - sent)
                .for_each(&mut *self.emit);
            sent = before;
            if let Some(login) = self.login.as_deref_mut() {
                login.observe(&input.text);
            }
            if let Some(stream) = self.stream.as_deref_mut() {
                input.scan(stream, now, self.emit);
            }
        }
        events.for_each(self.emit);
    }
}

pub(crate) struct Observers<'a> {
    triggers: Option<(Instant, TriggerInput)>,
    prompts: Option<&'a mut TerminalPrivilegePromptStream>,
    changes: Vec<TerminalPrivilegePromptEvent>,
    printable: Option<Vec<u8>>,
}

impl<'a> Observers<'a> {
    pub(crate) fn new(
        delivery: &Delivery<'_>,
        prompts: Option<&'a mut TerminalPrivilegePromptStream>,
        printable: bool,
    ) -> Self {
        Self {
            triggers: (delivery.stream.is_some() || delivery.login.is_some())
                .then(|| (Instant::now(), TriggerInput::default())),
            prompts,
            changes: Vec::new(),
            printable: printable.then(Vec::new),
        }
    }

    pub(crate) fn finish(self, delivery: &mut Delivery<'_>) {
        if let Some((now, input)) = self.triggers
            && !input.text.is_empty()
        {
            delivery.scans.push((delivery.events.len(), now, input));
        }
        for change in self.changes {
            delivery.emit(TerminalEvent::PrivilegePrompt(change));
        }
        if let Some(bytes) = self.printable
            && !bytes.is_empty()
        {
            delivery.emit(TerminalEvent::PrintableOutput(bytes));
        }
    }
}

impl TextObserver for Observers<'_> {
    fn enabled(&self) -> bool {
        self.triggers.is_some() || self.prompts.is_some() || self.printable.is_some()
    }

    fn text(&mut self, text: &str, ascii: bool) {
        if let Some(bytes) = &mut self.printable {
            bytes.extend_from_slice(text.as_bytes());
        }
        if text == "\x7f" {
            return;
        }
        if let Some((_, input)) = &mut self.triggers {
            input.text.push_str(text);
        }
        if let Some(prompts) = &mut self.prompts {
            PromptBatch(prompts, &mut self.changes).text(text, ascii);
        }
    }

    fn control(&mut self, byte: u8) {
        if matches!(byte, b'\r' | b'\n' | b'\t')
            && let Some(bytes) = &mut self.printable
        {
            bytes.push(byte);
        }
        if let Some((_, input)) = &mut self.triggers {
            input.control(byte);
        }
        if let Some(prompts) = &mut self.prompts {
            PromptBatch(prompts, &mut self.changes).control(byte);
        }
    }

    fn styled_line(&mut self, spans: &[(&str, oxideterm_terminal_engine::screen::cell::Cell)]) {
        if let Some(prompts) = &mut self.prompts {
            prompts.push_styled_line(spans, &mut self.changes);
        }
        if let Some(bytes) = &mut self.printable {
            for (text, _) in spans {
                bytes.extend_from_slice(text.as_bytes());
            }
            bytes.extend_from_slice(b"\r\n");
        }
        if let Some((_, input)) = &mut self.triggers {
            for (text, _) in spans {
                input.text.push_str(text);
            }
            input.control(b'\r');
            input.control(b'\n');
        }
    }

    fn lines(&mut self, text: &str, ends: &[usize], ascii: bool) {
        if let Some(bytes) = &mut self.printable {
            bytes.extend_from_slice(text.as_bytes());
        }
        if let Some((_, input)) = &mut self.triggers {
            input.lines(text, ends);
        }
        if let Some(prompts) = &mut self.prompts {
            // A batch with no candidate delimiters cannot open a prompt.
            PromptBatch(prompts, &mut self.changes).lines(text, ends, ascii);
        }
    }
}
