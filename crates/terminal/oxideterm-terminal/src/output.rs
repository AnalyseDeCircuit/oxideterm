//! One borrowed display batch fans out to the active session consumers.
//! Only file subscribers need to retain output beyond the parser callback.

use std::time::Instant;

use oxideterm_terminal_engine::stream::TextObserver;
use oxideterm_terminal_triggers::{TerminalTriggerStream, TriggerMatched};

use crate::privilege_prompt::{PromptBatch, TerminalPrivilegePromptStream};
use crate::{TerminalEvent, TerminalPrivilegePromptEvent};

#[derive(Clone, Copy, Default)]
pub struct OutputCapture {
    pub raw: bool,
    pub printable: bool,
}

impl From<bool> for OutputCapture {
    fn from(raw: bool) -> Self {
        Self {
            raw,
            printable: false,
        }
    }
}

pub(crate) struct Observers<'a> {
    triggers: Option<&'a mut TerminalTriggerStream>,
    prompts: Option<&'a mut TerminalPrivilegePromptStream>,
    now: Option<Instant>,
    matches: Vec<TriggerMatched>,
    changes: Vec<TerminalPrivilegePromptEvent>,
    printable: Option<Vec<u8>>,
}

impl<'a> Observers<'a> {
    pub(crate) fn new(
        triggers: Option<&'a mut TerminalTriggerStream>,
        prompts: Option<&'a mut TerminalPrivilegePromptStream>,
        printable: bool,
    ) -> Self {
        Self {
            now: triggers.as_ref().map(|_| Instant::now()),
            triggers,
            prompts,
            matches: Vec::new(),
            changes: Vec::new(),
            printable: printable.then(Vec::new),
        }
    }

    pub(crate) fn finish(mut self, mut emit: impl FnMut(TerminalEvent)) {
        if let (Some(stream), Some(now)) = (self.triggers, self.now) {
            stream.finish_output(now, |m| self.matches.push(m));
        }
        for matched in self.matches {
            emit(TerminalEvent::TriggerMatched(matched));
        }
        for change in self.changes {
            emit(TerminalEvent::PrivilegePrompt(change));
        }
        if let Some(bytes) = self.printable
            && !bytes.is_empty()
        {
            emit(TerminalEvent::PrintableOutput(bytes));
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
        if let (Some(stream), Some(now)) = (&mut self.triggers, self.now) {
            stream.push_printable(text, now, |m| self.matches.push(m));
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
        if let (Some(stream), Some(now)) = (&mut self.triggers, self.now) {
            stream.push_control(byte, now, |m| self.matches.push(m));
        }
        if let Some(prompts) = &mut self.prompts {
            PromptBatch(prompts, &mut self.changes).control(byte);
        }
    }

    fn lines(&mut self, text: &str, ends: &[usize], ascii: bool) {
        if let Some(bytes) = &mut self.printable {
            bytes.extend_from_slice(text.as_bytes());
        }
        if let (Some(stream), Some(now)) = (&mut self.triggers, self.now) {
            let mut start = 0;
            for &end in ends {
                let mut matched = |m| self.matches.push(m);
                stream.push_printable(&text[start..end - 2], now, &mut matched);
                stream.push_control(b'\r', now, &mut matched);
                stream.push_control(b'\n', now, &mut matched);
                start = end;
            }
        }
        if let Some(prompts) = &mut self.prompts {
            // A batch with no candidate delimiters cannot open a prompt.
            PromptBatch(prompts, &mut self.changes).lines(text, ends, ascii);
        }
    }
}
