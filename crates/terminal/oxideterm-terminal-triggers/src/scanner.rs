// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::{
    collections::VecDeque,
    sync::Arc,
    time::{Duration, Instant},
};

use oxideterm_terminal_engine_core::stream::{TextObserver, TextStream};
use zeroize::Zeroizing;

use crate::{CompiledTriggerSet, TerminalTriggerDispatch};

pub const MAX_LOGICAL_LINE_BYTES: usize = 16 * 1024;
const RETAINED_LOGICAL_LINE_BYTES: usize = 8 * 1024;
const _: () = assert!(crate::compiler::MAX_TRIGGERS <= 128);

#[derive(Clone, Default)]
struct ScanPosition {
    resume: usize,
    pending_end: bool,
}
#[derive(Clone, Default)]
pub struct MatchValidity {
    stream: Option<std::sync::Weak<()>>,
    command: Option<std::sync::Weak<()>>,
}
impl MatchValidity {
    pub fn is_current(&self) -> bool {
        [&self.stream, &self.command]
            .into_iter()
            .all(|ticket| ticket.as_ref().is_none_or(|weak| weak.strong_count() > 0))
    }
}
/// A compact semantic match event. Output-derived values are redacted and zeroized.
#[derive(Clone)]
pub struct TriggerMatched {
    trigger_id: String,
    generation: u64,
    delay_ms: u64,
    full_match: Zeroizing<String>,
    compact: bool,
    previous: crate::previous::PreviousValues,
    pub validity: MatchValidity,
    source_index: usize,
    names: Arc<[(usize, String)]>,
    captures: Vec<Option<std::ops::Range<usize>>>,
}

impl TriggerMatched {
    /// Retained allocation size for bounded cross-thread event delivery.
    pub fn retained_bytes(&self) -> usize {
        self.trigger_id.capacity()
            + self.full_match.capacity()
            + self
                .previous
                .iter()
                .map(|(k, v)| {
                    k.capacity() + v.capacity() + std::mem::size_of::<(String, Zeroizing<String>)>()
                })
                .sum::<usize>()
            + self.captures.capacity() * std::mem::size_of::<Option<std::ops::Range<usize>>>()
    }
    pub fn source_index(&self) -> usize {
        self.source_index
    }

    fn from_range(
        rule: &crate::compiler::CompiledTrigger,
        generation: u64,
        text: &str,
        range: std::ops::Range<usize>,
    ) -> Self {
        // Captures are slices of group zero, including nested and optional groups.
        let mut captures: Vec<Option<std::ops::Range<usize>>> = if rule.capture_names.is_empty() {
            Vec::new()
        } else {
            let groups = rule.matcher.captures_at(text, range.start);
            rule.capture_names
                .iter()
                .map(|(i, _)| {
                    groups
                        .as_ref()?
                        .get(*i)
                        .map(|m| m.start() - range.start..m.end() - range.start)
                })
                .collect()
        };
        let full_match = if rule.compact {
            let bytes = captures.iter().flatten().map(|r| r.len()).sum::<usize>();
            let mut retained = Zeroizing::new(String::with_capacity(bytes));
            for r in captures.iter_mut().flatten() {
                let start = retained.len();
                retained.push_str(&text[range.start + r.start..range.start + r.end]);
                *r = start..retained.len();
            }
            retained
        } else {
            Zeroizing::new(text[range].to_owned())
        };
        Self {
            trigger_id: rule.id.clone(),
            generation,
            source_index: rule.source_index,
            delay_ms: if rule.interaction.is_some() {
                0
            } else {
                rule.delay_ms
            },
            previous: Vec::new(),
            validity: Default::default(),
            full_match,
            compact: rule.compact,
            names: rule.capture_names.clone(),
            captures,
        }
    }
    pub fn trigger_id(&self) -> &str {
        &self.trigger_id
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn delay_ms(&self) -> u64 {
        self.delay_ms
    }

    pub fn is_output(&self) -> bool {
        self.validity.stream.is_some()
    }
    pub fn capture(&self, name: &str) -> Option<&str> {
        if name == "match" {
            return (!self.compact).then_some(self.full_match.as_str());
        }
        if name.starts_with("prev.") {
            return self
                .previous
                .iter()
                .find(|(k, _)| k == name)
                .map(|(_, v)| v.as_str());
        }
        let index = self.names.iter().position(|(_, key)| key == name)?;
        Some(
            self.captures[index]
                .as_ref()
                .map_or("", |range| &self.full_match[range.clone()]),
        )
    }
}

impl std::fmt::Debug for TriggerMatched {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("TriggerMatched")
            .field("trigger_id", &self.trigger_id)
            .field("generation", &self.generation)
            .field("delay_ms", &self.delay_ms)
            .field("capture_count", &self.captures.len())
            .field("content", &"<redacted>")
            .finish()
    }
}

/// Per-session mutable state for bounded scanning of already-decoded output.
pub struct TerminalTriggerStream {
    rules: Arc<CompiledTriggerSet>,
    current_line: Zeroizing<String>,
    history: Option<crate::OutputHistory>,
    truncated: bool,
    stream: Arc<()>,
    // Standalone raw API only. Live sessions borrow the display parser.
    standalone: Option<Box<TextStream>>,
    positions: Vec<ScanPosition>,
    scanned_line_bytes: usize,
    pending_carriage_return: bool,
    last_triggered_at: Vec<Option<Instant>>,
    pending_rules: u128,
    pending_matches: VecDeque<TriggerMatched>,
}

impl TerminalTriggerStream {
    /// A new shell keeps the rules but cannot complete matches from the old stream.
    pub fn reset_stream(&mut self) {
        *self = Self::new(self.rules.clone());
    }

    pub fn new(rules: Arc<CompiledTriggerSet>) -> Self {
        let trigger_count = rules.len();
        let lines = rules
            .triggers
            .iter()
            .map(|r| r.output.lines())
            .max()
            .unwrap_or_default();
        Self {
            history: (lines > 0).then(|| crate::OutputHistory::new(lines)),
            truncated: false,
            stream: Arc::new(()),
            rules,
            current_line: Zeroizing::new(String::new()),
            standalone: None,
            positions: vec![ScanPosition::default(); trigger_count],
            scanned_line_bytes: 0,
            pending_carriage_return: false,
            last_triggered_at: vec![None; trigger_count],
            pending_rules: 0,
            pending_matches: VecDeque::new(),
        }
    }

    /// Replaces immutable rules and drops all prior stream and capture state.
    pub fn replace_rules(&mut self, rules: Arc<CompiledTriggerSet>) {
        *self = Self::new(rules);
    }

    pub fn generation(&self) -> u64 {
        self.rules.generation()
    }

    pub fn has_output_triggers(&self) -> bool {
        self.rules.has_output_triggers()
    }

    /// Consume a printable span already classified by the terminal engine.
    /// A style change is not a match boundary, even for whole-word rules.
    pub fn push_printable(
        &mut self,
        text: &str,
        now: Instant,
        mut sink: impl FnMut(TriggerMatched),
    ) {
        if text.is_empty() || !self.rules.has_output_triggers() {
            return;
        }
        if self.pending_carriage_return {
            self.reset_line();
            self.pending_carriage_return = false;
        }
        self.append_plain_text(text, now, &mut sink);
    }

    pub fn push_control(&mut self, byte: u8, now: Instant, mut sink: impl FnMut(TriggerMatched)) {
        if self.rules.has_output_triggers() {
            self.apply_character(char::from(byte), now, &mut sink);
        }
    }

    pub fn finish_output(&mut self, now: Instant, mut sink: impl FnMut(TriggerMatched)) {
        if self.rules.has_output_triggers() {
            self.scan_current_line(now, false, &mut sink);
        }
    }

    /// Observes decoded terminal text and calls the sink only for semantic matches.
    pub fn observe(&mut self, output: &str, sink: impl FnMut(TriggerMatched)) {
        self.observe_at(output, Instant::now(), sink);
    }

    pub fn observe_validated(&mut self, text: &str, sink: impl FnMut(TriggerMatched)) {
        self.observe(text, sink);
    }

    pub fn observe_bytes(&mut self, output: &[u8], sink: impl FnMut(TriggerMatched)) {
        self.observe_bytes_at(output, Instant::now(), sink);
    }

    #[doc(hidden)]
    pub fn observe_bytes_at(
        &mut self,
        output: &[u8],
        now: Instant,
        sink: impl FnMut(TriggerMatched),
    ) {
        self.observe_standalone(now, sink, |parser, observer| {
            parser.advance(output, observer)
        });
    }

    fn observe_standalone(
        &mut self,
        now: Instant,
        mut sink: impl FnMut(TriggerMatched),
        feed: impl FnOnce(&mut TextStream, &mut dyn TextObserver),
    ) {
        if !self.rules.has_output_triggers() {
            return;
        }
        struct Standalone<'a, F>(&'a mut TerminalTriggerStream, Instant, &'a mut F);
        impl<F: FnMut(TriggerMatched)> TextObserver for Standalone<'_, F> {
            fn text(&mut self, text: &str, _: bool) {
                if text != "\x7f" {
                    self.0.push_printable(text, self.1, &mut *self.2);
                }
            }
            fn control(&mut self, byte: u8) {
                self.0.push_control(byte, self.1, &mut *self.2);
            }
        }
        let mut parser = self.standalone.take().unwrap_or_default();
        feed(&mut parser, &mut Standalone(self, now, &mut sink));
        self.standalone = Some(parser);
        self.finish_output(now, sink);
    }

    #[doc(hidden)]
    pub fn observe_at(&mut self, output: &str, now: Instant, sink: impl FnMut(TriggerMatched)) {
        self.observe_standalone(now, sink, |parser, observer| {
            parser.advance_validated(output, observer)
        });
    }

    fn append_plain_text(
        &mut self,
        mut span: &str,
        now: Instant,
        sink: &mut impl FnMut(TriggerMatched),
    ) {
        while !span.is_empty() {
            let mut end = span
                .len()
                .min(MAX_LOGICAL_LINE_BYTES + 1 - self.current_line.len());
            // Scan at exactly the same code point that would first exceed the limit.
            while !span.is_char_boundary(end) {
                end += 1;
            }
            self.current_line.push_str(&span[..end]);
            if self.current_line.len() > MAX_LOGICAL_LINE_BYTES {
                self.scan_current_line(now, false, sink);
                self.bound_current_line();
            }
            span = &span[end..];
        }
    }

    fn apply_character(
        &mut self,
        character: char,
        now: Instant,
        sink: &mut impl FnMut(TriggerMatched),
    ) {
        if character == '\r' {
            self.scan_current_line(now, true, sink);
            self.pending_carriage_return = true;
            return;
        }
        if character == '\n' {
            self.scan_current_line(now, true, sink);
            self.release_pending_matches(sink);
            if !self.truncated
                && let Some(history) = &mut self.history
            {
                history.push(&self.current_line);
            }
            self.truncated = false;
            self.reset_line();
            self.pending_carriage_return = false;
            return;
        }
        if self.pending_carriage_return {
            // A bare carriage return makes following text overwrite the logical line.
            self.reset_line();
            self.pending_carriage_return = false;
        }
        if character == '\u{8}' {
            self.current_line.pop();
            if self.scanned_line_bytes > self.current_line.len() {
                self.scanned_line_bytes = self.current_line.len();
                self.positions.fill(ScanPosition::default());
            }
            return;
        }
        if character.is_control() && !(character == '\t' && self.history.is_some()) {
            return;
        }

        self.current_line.push(character);
        if self.current_line.len() > MAX_LOGICAL_LINE_BYTES {
            self.scan_current_line(now, false, sink);
            self.bound_current_line();
        }
    }

    fn scan_current_line(
        &mut self,
        now: Instant,
        line_terminated: bool,
        sink: &mut impl FnMut(TriggerMatched),
    ) {
        let text = self.current_line.as_str();
        let previous = self.scanned_line_bytes;
        if previous == text.len()
            && !(line_terminated && self.positions.iter().any(|p| p.pending_end))
        {
            return;
        }
        self.scanned_line_bytes = text.len();
        if text.is_empty() {
            return;
        }
        // A cooling rule must not force the whole set back to byte zero.
        let mut ready = 0u128;
        let mut start = text.len();
        for (index, rule) in self.rules.triggers.iter().enumerate() {
            let cooling = self.last_triggered_at[index]
                .and_then(|last| now.checked_duration_since(last))
                .is_some_and(|elapsed| elapsed < Duration::from_millis(rule.cooldown_ms));
            if cooling || self.pending_rules & (1 << index) != 0 {
                self.positions[index].pending_end = rule.whole_word && !line_terminated;
                continue;
            }
            ready |= 1 << index;
            start = start.min(self.positions[index].resume);
        }
        if ready == 0 {
            return;
        }
        let candidates = self.rules.candidates.matches_at(text, start);
        for (index, rule) in self.rules.triggers.iter().enumerate() {
            if ready & (1 << index) == 0 {
                continue;
            }
            let position = &mut self.positions[index];
            let deferred = std::mem::take(&mut position.pending_end);
            // Retain the maximum match width for word boundaries and alternatives.
            // An unbounded expression keeps the complete logical line.
            let stable = text.floor_char_boundary(
                text.len()
                    .saturating_sub(rule.max_bytes.unwrap_or(usize::MAX)),
            );
            if !candidates.matched(index) {
                position.resume = position.resume.max(stable);
                continue;
            }
            let delayed = rule.dispatch == TerminalTriggerDispatch::AfterNextLineBreak;
            let mut cursor = position.resume;
            let mut found = None;
            while let Some(m) = rule.matcher.find_at(text, cursor) {
                if m.is_empty() {
                    break;
                }
                cursor = m.end();
                if m.start() < stable {
                    position.resume = cursor;
                }
                if rule.whole_word && !line_terminated && cursor == text.len() {
                    position.pending_end = true;
                    break;
                }
                if cursor <= previous && !(cursor == previous && deferred) {
                    continue;
                }
                if whole_word_matches(text, m.start(), cursor, line_terminated, rule.whole_word) {
                    found = Some(m.range());
                    break;
                }
            }
            let Some(range) = found else {
                position.resume = position.resume.max(stable);
                continue;
            };
            // Every match in this scan shares one timestamp and cooldowns are positive.
            // A later word at the open edge may become eligible after cooldown.
            position.pending_end = rule.whole_word && !line_terminated;
            let mut event = TriggerMatched::from_range(rule, self.rules.generation, text, range);
            if let Some(history) = &self.history {
                let Ok(Some(values)) = rule.output.extract(history) else {
                    continue;
                };
                event.previous = values;
            }
            let limit = if rule.command_id.is_some() {
                crate::compiler::MAX_ACTION_FIELD_BYTES
            } else {
                crate::template::MAX_EXPANDED_ACTION_BYTES
            };
            // Reject unsafe input before consuming the rule's cooldown or
            // scheduling delayed work. Process argv retains its own boundaries.
            if !rule.output.accepts(
                |key| {
                    event.capture(key).filter(|value| {
                        !rule.terminal_input || !value.chars().any(char::is_control)
                    })
                },
                limit,
            ) {
                continue;
            }
            event.validity.stream = Some(Arc::downgrade(&self.stream));
            if let (Some(id), Some(commands)) = (&rule.command_id, &self.rules.commands) {
                let Some(version) = commands.ticket(id) else {
                    continue;
                };
                event.validity.command = Some(version);
            }
            self.last_triggered_at[index] = Some(now);
            if delayed {
                self.pending_rules |= 1 << index;
                self.pending_matches.push_back(event);
            } else {
                sink(event);
            }
        }
    }

    fn release_pending_matches(&mut self, sink: &mut impl FnMut(TriggerMatched)) {
        self.pending_rules = 0;
        while let Some(event) = self.pending_matches.pop_front() {
            sink(event);
        }
    }

    fn bound_current_line(&mut self) {
        self.truncated = true;
        if let Some(history) = &mut self.history {
            history.clear();
        }
        let mut retained_start = self.current_line.len() - RETAINED_LOGICAL_LINE_BYTES;
        while !self.current_line.is_char_boundary(retained_start) {
            retained_start += 1;
        }
        self.current_line.drain(..retained_start);
        self.scanned_line_bytes = self.scanned_line_bytes.saturating_sub(retained_start);
        for position in &mut self.positions {
            position.resume = position.resume.saturating_sub(retained_start);
        }
    }
    fn reset_line(&mut self) {
        self.current_line.clear();
        self.scanned_line_bytes = 0;
        self.positions.fill(ScanPosition::default());
    }
}

// Only the first matching rule owns a byte. Store bounded offsets rather than
// materializing captures and actions for all possible pointer positions.
pub struct InteractionLine {
    rules: Arc<CompiledTriggerSet>,
    text: Zeroizing<String>,
    hits: Vec<Option<(u16, u16, u16)>>,
}
impl InteractionLine {
    pub fn at(
        &self,
        byte: usize,
    ) -> Option<(
        std::ops::Range<usize>,
        TriggerMatched,
        &crate::TerminalTriggerAction,
    )> {
        let (index, start, end) = (*self.hits.get(byte)?)?;
        let rule = &self.rules.interactions[index as usize];
        let range = start as usize..end as usize;
        Some((
            range.clone(),
            TriggerMatched::from_range(rule, self.rules.generation, &self.text, range),
            rule.interaction.as_ref()?,
        ))
    }
}
impl CompiledTriggerSet {
    pub fn index_interactions(
        self: &Arc<Self>,
        mut text: Zeroizing<String>,
    ) -> Option<InteractionLine> {
        const _: () = assert!(MAX_LOGICAL_LINE_BYTES <= u16::MAX as usize);
        if text.len() > MAX_LOGICAL_LINE_BYTES {
            return None;
        }
        // Capture extraction must see exactly the same end anchor as indexing.
        let visible_len = text.trim_end_matches(' ').len();
        text.truncate(visible_len);
        let visible = text.as_str();
        let mut hits = vec![None; visible.len()];
        for i in self.interactive_candidates.matches(visible).iter() {
            let rule = &self.interactions[i];
            for m in rule.matcher.find_iter(visible) {
                if whole_word_matches(visible, m.start(), m.end(), true, rule.whole_word) {
                    for byte in &mut hits[m.range()] {
                        byte.get_or_insert((i as u16, m.start() as u16, m.end() as u16));
                    }
                }
            }
        }
        Some(InteractionLine {
            rules: self.clone(),
            text,
            hits,
        })
    }

    /// Pointer interactions inspect only the bounded visible logical line under the cursor.
    pub fn interaction_at(
        &self,
        text: &str,
        byte: usize,
    ) -> Option<(
        std::ops::Range<usize>,
        TriggerMatched,
        &crate::TerminalTriggerAction,
    )> {
        if text.len() > MAX_LOGICAL_LINE_BYTES {
            return None;
        }
        for index in self.interactive_candidates.matches(text).iter() {
            let rule = &self.interactions[index];
            let Some(action) = rule.interaction.as_ref() else {
                continue;
            };
            for matched in rule.matcher.find_iter(text) {
                if matched.start() > byte {
                    break;
                }
                if !(matched.start()..matched.end()).contains(&byte)
                    || !whole_word_matches(
                        text,
                        matched.start(),
                        matched.end(),
                        true,
                        rule.whole_word,
                    )
                {
                    continue;
                }
                return Some((
                    matched.range(),
                    TriggerMatched::from_range(rule, self.generation, text, matched.range()),
                    action,
                ));
            }
        }
        None
    }
}

pub(crate) fn whole_word_matches(
    line: &str,
    start: usize,
    end: usize,
    line_terminated: bool,
    whole_word: bool,
) -> bool {
    if !whole_word {
        return true;
    }
    let starts_at_boundary = start == 0
        || line[..start]
            .chars()
            .next_back()
            .is_none_or(|character| !is_word_character(character));
    let ends_at_boundary = if end < line.len() {
        line[end..]
            .chars()
            .next()
            .is_none_or(|character| !is_word_character(character))
    } else {
        line_terminated
    };
    starts_at_boundary && ends_at_boundary
}

fn is_word_character(character: char) -> bool {
    character == '_' || character.is_alphanumeric()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        ExpandedLocalProcessSpec, ExpandedTriggerAction, LocalProcessSpec,
        TERMINAL_TRIGGERS_SCHEMA_VERSION, TerminalTrigger, TerminalTriggerAction,
        TerminalTriggerMatch, TerminalTriggerMatchMode, TerminalTriggerScope,
        TerminalTriggerTiming, TerminalTriggersSnapshot, compile_active,
    };

    fn rule(id: &str, pattern: &str, mode: TerminalTriggerMatchMode) -> TerminalTrigger {
        TerminalTrigger {
            id: id.to_string(),
            name: id.to_string(),
            description: None,
            enabled: true,
            previous: None,
            matcher: TerminalTriggerMatch {
                pattern: pattern.to_string(),
                mode,
                case_sensitive: true,
                whole_word: false,
            },
            action: TerminalTriggerAction::SendText {
                text: "${match}".to_string(),
                append_enter: false,
            },
            timing: TerminalTriggerTiming {
                dispatch: TerminalTriggerDispatch::Immediate,
                delay_ms: 0,
                cooldown_ms: 100,
            },
            scope: TerminalTriggerScope::AllTerminals,
            created_at: 1,
            updated_at: 1,
        }
    }

    fn make_stream(rules: Vec<TerminalTrigger>) -> TerminalTriggerStream {
        let snapshot = TerminalTriggersSnapshot {
            version: TERMINAL_TRIGGERS_SCHEMA_VERSION,
            triggers: rules,
            updated_at: 1,
        };
        TerminalTriggerStream::new(compile_active(&snapshot, 11).unwrap().unwrap())
    }

    fn observe_at(
        stream: &mut TerminalTriggerStream,
        input: &str,
        now: Instant,
    ) -> Vec<TriggerMatched> {
        let mut events = Vec::new();
        stream.observe_at(input, now, |event| events.push(event));
        events
    }

    #[test]
    fn literal_matches_survive_every_ascii_and_utf8_chunk_split_exactly_once() {
        for (input, pattern) in [
            ("prefix READY suffix", "READY"),
            ("prefix [ready] suffix", "[ready]"),
            ("prefix 密码 suffix", "密码"),
        ] {
            for split in 0..=input.len() {
                let mut stream = make_stream(vec![rule(
                    "literal",
                    pattern,
                    TerminalTriggerMatchMode::Literal,
                )]);
                let now = Instant::now();
                let mut events = Vec::new();
                stream
                    .observe_bytes_at(&input.as_bytes()[..split], now, |event| events.push(event));
                stream
                    .observe_bytes_at(&input.as_bytes()[split..], now, |event| events.push(event));
                events.extend(observe_at(&mut stream, "", now));
                assert_eq!(events.len(), 1, "{pattern}, split {split}");
                assert_eq!(events[0].capture("match"), Some(pattern));
            }
        }
    }

    #[test]
    fn handles_case_insensitive_and_whole_word_matching() {
        let mut case_rule = rule("case", "error", TerminalTriggerMatchMode::Literal);
        case_rule.matcher.case_sensitive = false;
        case_rule.matcher.whole_word = true;
        let mut stream = make_stream(vec![case_rule]);
        let now = Instant::now();

        assert!(observe_at(&mut stream, "ERROR", now).is_empty());
        let events = observe_at(&mut stream, " ", now);
        assert_eq!(
            events
                .iter()
                .map(|event| event.capture("match"))
                .collect::<Vec<_>>(),
            vec![Some("ERROR")]
        );

        let later = now + Duration::from_secs(1);
        let first = observe_at(&mut stream, "error ERROR", later);
        assert_eq!(first[0].capture("match"), Some("error"));
        let trailing = observe_at(&mut stream, "\n", later + Duration::from_secs(1));
        assert_eq!(trailing[0].capture("match"), Some("ERROR"));

        let mut stream = make_stream(vec![{
            let mut rule = rule("word", "error", TerminalTriggerMatchMode::Literal);
            rule.matcher.whole_word = true;
            rule
        }]);
        assert!(observe_at(&mut stream, "errors ", now).is_empty());
        assert!(observe_at(&mut stream, "error", now).is_empty());
        assert!(observe_at(&mut stream, "\x1b[0m", now).is_empty());
        let boundary = observe_at(&mut stream, "\r", now);
        assert_eq!(
            boundary
                .iter()
                .map(|m| m.capture("match"))
                .collect::<Vec<_>>(),
            [Some("error")]
        );
        assert!(observe_at(&mut stream, "\n", now).is_empty());
    }

    #[test]
    fn preserves_named_captures_and_split_unicode_without_debug_disclosure() {
        let mut capture_rule = rule(
            "capture",
            r"用户=(?P<name>\p{Han}{2})",
            TerminalTriggerMatchMode::Regex,
        );
        capture_rule.action = TerminalTriggerAction::SendText {
            text: "hello ${name}".to_string(),
            append_enter: false,
        };
        let mut stream = make_stream(vec![capture_rule]);
        let now = Instant::now();

        assert!(observe_at(&mut stream, "用户=张", now).is_empty());
        let events = observe_at(&mut stream, "三 ", now);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].capture("name"), Some("张三"));
        assert_eq!(events[0].capture("match"), Some("用户=张三"));
        let debug = format!("{:?}", events[0]);
        assert!(debug.contains("<redacted>"));
        assert!(!debug.contains("张三"));

        let mut tooltip = rule(
            "hover",
            r"用户=(?P<name>.+)$",
            TerminalTriggerMatchMode::Regex,
        );
        tooltip.action = TerminalTriggerAction::ShowTooltip {
            text: "${name}".into(),
        };
        let rules = make_stream(vec![tooltip]).rules;
        let line = rules
            .index_interactions(Zeroizing::new("用户=张三    ".into()))
            .unwrap();
        let (range, hit, _) = line.at("用户=".len()).unwrap();
        assert_eq!(range, 0.."用户=张三".len());
        assert_eq!(hit.capture("name"), Some("张三"));
        assert!(line.at("用户=张三".len()).is_none());
    }

    #[test]
    fn strips_split_ansi_osc_and_string_controls() {
        let mut stream = make_stream(vec![rule(
            "control",
            "ERROR ready",
            TerminalTriggerMatchMode::Literal,
        )]);
        let input = "\x1b[31mER\x1b[1mROR\x1b[0m\x1b]0;ignored\x07 \x1bPignored\x1b\\ready";
        let now = Instant::now();
        let mut events = Vec::new();
        for character in input.chars() {
            let chunk = character.to_string();
            events.extend(observe_at(&mut stream, &chunk, now));
        }

        assert_eq!(events.len(), 1);
        assert_eq!(events[0].capture("match"), Some("ERROR ready"));
    }

    #[test]
    fn applies_carriage_return_backspace_and_line_break_semantics() {
        let mut stream = make_stream(vec![rule(
            "editing",
            "ERROR",
            TerminalTriggerMatchMode::Literal,
        )]);
        let now = Instant::now();

        let mut edited = make_stream(vec![rule(
            "status",
            "YES|NOT",
            TerminalTriggerMatchMode::Regex,
        )]);
        assert_eq!(
            observe_at(&mut edited, "YES", now)[0].capture("match"),
            Some("YES")
        );
        let after = now + Duration::from_millis(101);
        assert_eq!(
            observe_at(&mut edited, "\x08\x08\x08NOT", after)[0].capture("match"),
            Some("NOT")
        );
        let mut dense = make_stream(vec![rule("dense", "x", TerminalTriggerMatchMode::Literal)]);
        let hits = observe_at(&mut dense, &"x".repeat(1024), now);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].capture("match"), Some("x"));
        assert!(observe_at(&mut dense, "\x08!", after).is_empty());
        let events = observe_at(&mut stream, "ERX\u{8}ROR\n", now);
        assert_eq!(
            events
                .iter()
                .map(|event| event.capture("match"))
                .collect::<Vec<_>>(),
            vec![Some("ERROR")]
        );

        let events = observe_at(
            &mut stream,
            "stale\roverwrite ERROR\n",
            now + Duration::from_millis(100),
        );
        assert_eq!(
            events
                .iter()
                .map(|event| event.capture("match"))
                .collect::<Vec<_>>(),
            vec![Some("ERROR")]
        );
    }

    #[test]
    fn suppresses_duplicate_ranges_and_enforces_cooldown() {
        let mut stream = make_stream(vec![rule(
            "cooldown",
            "hit",
            TerminalTriggerMatchMode::Literal,
        )]);
        let now = Instant::now();

        assert_eq!(observe_at(&mut stream, "hit", now).len(), 1);
        assert!(observe_at(&mut stream, "", now).is_empty());
        assert!(observe_at(&mut stream, "\nhit\n", now).is_empty());
        assert_eq!(
            observe_at(&mut stream, "hit\n", now + Duration::from_millis(100)).len(),
            1
        );
    }

    #[test]
    fn releases_after_next_line_break_with_configured_delay() {
        let mut delayed = rule("delayed", "ready", TerminalTriggerMatchMode::Literal);
        delayed.timing.dispatch = TerminalTriggerDispatch::AfterNextLineBreak;
        delayed.timing.delay_ms = 250;
        let mut stream = make_stream(vec![delayed]);
        let now = Instant::now();

        assert!(observe_at(&mut stream, "ready", now).is_empty());
        let events = observe_at(&mut stream, "\n", now);
        assert_eq!(events.len(), 1);
        let mut short = rule("short", r"^id=(\d+) .+$", TerminalTriggerMatchMode::Regex);
        short.timing.delay_ms = 250;
        short.action = TerminalTriggerAction::SendText {
            text: "${1}".into(),
            append_enter: false,
        };
        let mut stream = make_stream(vec![short]);
        let short = observe_at(&mut stream, &format!("id=17 {}\n", "x".repeat(12000)), now);
        assert_eq!(short[0].capture("1"), Some("17"));
        assert!(short[0].retained_bytes() < 1024);
        assert_eq!(events[0].delay_ms(), 250);
        assert_eq!(events[0].generation(), 11);
    }

    #[test]
    fn keeps_long_lines_bounded_and_matches_the_retained_tail() {
        let mut stream = make_stream(vec![
            rule("head", "HEAD-MATCH", TerminalTriggerMatchMode::Literal),
            rule("tail", "TAIL-MATCH", TerminalTriggerMatchMode::Literal),
        ]);
        let mut input = "HEAD-MATCH".to_owned();
        input.push_str(&"x".repeat(MAX_LOGICAL_LINE_BYTES - input.len() - 1));
        input.push('界'); // The first code point past the watermark straddles it in bytes.
        input.push_str(&"x".repeat(MAX_LOGICAL_LINE_BYTES * 2));
        input.push_str("TAIL-\u{9b}0mMATCH");

        let events = observe_at(&mut stream, &input, Instant::now());
        let matches: Vec<_> = events.iter().map(|event| event.capture("match")).collect();
        assert_eq!(matches, [Some("HEAD-MATCH"), Some("TAIL-MATCH")]);
        assert!(stream.current_line.len() <= MAX_LOGICAL_LINE_BYTES);
    }

    #[test]
    fn matches_multiple_candidate_rules() {
        let snapshot = Arc::new(TerminalTriggersSnapshot {
            version: TERMINAL_TRIGGERS_SCHEMA_VERSION,
            triggers: vec![
                rule("literal", "alpha", TerminalTriggerMatchMode::Literal),
                rule("regex", r"beta-\d+", TerminalTriggerMatchMode::Regex),
            ],
            updated_at: 1,
        });
        let mut cache = crate::TriggerRuleCache::default();
        let all = cache.rules_for(&snapshot, 11, |_| true).unwrap().unwrap();
        let shared = cache.rules_for(&snapshot, 11, |_| true).unwrap().unwrap();
        assert!(Arc::ptr_eq(&all, &shared));
        let mut stream = TerminalTriggerStream::new(all);
        let mut peer = TerminalTriggerStream::new(shared);
        let now = Instant::now();
        let events = observe_at(&mut stream, "alpha beta-42", now);
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].source_index(), 0);
        assert_eq!(events[0].trigger_id(), "literal");
        assert_eq!(events[1].trigger_id(), "regex");
        let peer_events = observe_at(&mut peer, "alpha", now);
        assert_eq!(peer_events[0].trigger_id(), "literal");
        let subset = cache
            .rules_for(&snapshot, 11, |rule| rule.id == "regex")
            .unwrap()
            .unwrap();
        let mut filtered = TerminalTriggerStream::new(subset);
        let events = observe_at(&mut filtered, "alpha beta-42", now);
        assert_eq!(
            events
                .iter()
                .map(TriggerMatched::trigger_id)
                .collect::<Vec<_>>(),
            ["regex"]
        );
        let updated = cache.rules_for(&snapshot, 12, |_| true).unwrap().unwrap();
        assert_eq!(updated.generation(), 12);
        let replacement = Arc::new(TerminalTriggersSnapshot {
            version: TERMINAL_TRIGGERS_SCHEMA_VERSION,
            triggers: vec![
                rule("third", "gamma", TerminalTriggerMatchMode::Literal),
                rule("fourth", "delta", TerminalTriggerMatchMode::Literal),
            ],
            updated_at: 1,
        });
        let new_rules = cache
            .rules_for(&replacement, 12, |_| true)
            .unwrap()
            .unwrap();
        let mut replaced = TerminalTriggerStream::new(new_rules);
        let events = observe_at(&mut replaced, "alpha gamma", now);
        assert_eq!(
            events
                .iter()
                .map(TriggerMatched::trigger_id)
                .collect::<Vec<_>>(),
            ["third"]
        );
    }

    fn previous_regex(pattern: &str, lines: u8) -> crate::PreviousMatch {
        crate::PreviousMatch {
            lines,
            matcher: rule("previous", pattern, TerminalTriggerMatchMode::Regex).matcher,
        }
    }

    #[test]
    fn previous_window_uses_first_match_and_limits_each_rule_to_completed_lines() {
        let mut rules = Vec::new();
        for (id, pattern, lines) in [
            ("first", r"(?s)^ID=(?P<id>[0-9]+).*?ready\z", 3),
            ("adjacent", r"^ID=(?P<id>[0-9]+)\nready\z", 3),
            ("last", r"(?ms)\A.*^ID=(?P<id>[0-9]+)$.*?^ready\z", 3),
            ("outside", r"ID=(?P<id>[0-9]+)", 1),
            ("current", r"ID=(?P<id>44)", 3),
        ] {
            let mut t = rule(
                id,
                r"ID=(?P<match>[0-9]+)>",
                TerminalTriggerMatchMode::Regex,
            );
            t.previous = Some(previous_regex(pattern, lines));
            t.action = TerminalTriggerAction::SendText {
                text: "${prev.id}/${prev.1}/${1}/${match}".into(),
                append_enter: false,
            };
            rules.push(t);
        }
        let mut stream = make_stream(rules.clone());
        let now = Instant::now();
        assert!(observe_at(&mut stream, "ID=99\r\n\x1b[32mID=2\x1b[0m\r", now).is_empty());
        let events = observe_at(
            &mut stream,
            "\nID=12\nold\rreade\x08y\nID=44>\nID=55\n",
            now,
        );
        let expanded = events
            .iter()
            .map(|event| {
                let action = &rules[event.source_index()].action;
                let ExpandedTriggerAction::SendText { text, .. } = action.expand(event).unwrap()
                else {
                    unreachable!()
                };
                (event.trigger_id(), text.to_string())
            })
            .collect::<Vec<_>>();
        assert_eq!(
            expanded,
            [
                ("first", "2/2/44/ID=44>".into()),
                ("adjacent", "12/12/44/ID=44>".into()),
                ("last", "12/12/44/ID=44>".into())
            ]
        );
    }

    #[test]
    fn failed_conditions_do_not_consume_cooldown_or_bridge_truncated_lines() {
        let mut filtered = rule("condition", "Choose>", TerminalTriggerMatchMode::Literal);
        filtered.previous = Some(previous_regex(r"\Aend\z", 4));
        let mut bound = filtered.clone();
        bound.id = "bound".into();
        bound.previous = Some(previous_regex(r"^row(?:=(\d+))?$", 3));
        bound.action = TerminalTriggerAction::SendText {
            text: "pick ${prev.1}".into(),
            append_enter: true,
        };
        let mut stream = make_stream(vec![filtered, bound]);
        let now = Instant::now();
        assert!(observe_at(&mut stream, "row\nrow=8\nChoose>\n", now).is_empty());
        let events = observe_at(&mut stream, "row=9\nChoose>\n", now);
        assert_eq!(events[0].capture("prev.1"), Some("8"));
        let input = format!(
            "start\n{}\r\nend\nChoose>",
            "x".repeat(MAX_LOGICAL_LINE_BYTES + 1)
        );
        let events = observe_at(&mut stream, &input, now);
        assert_eq!(
            events
                .iter()
                .map(TriggerMatched::trigger_id)
                .collect::<Vec<_>>(),
            ["condition"]
        );
        assert_eq!(events[0].capture("prev.match"), None);
        stream.reset_stream();
        assert!(!events[0].validity.is_current());
        assert!(observe_at(&mut stream, "Choose>", now).is_empty());
    }

    #[test]
    fn delayed_command_bindings_pin_captures_and_command_version_before_newline() {
        let mut t = rule("quick", "status=(failed)", TerminalTriggerMatchMode::Regex);
        t.previous = Some(previous_regex(r"^Service: (\w+)", 1));
        t.timing.dispatch = TerminalTriggerDispatch::AfterNextLineBreak;
        t.action = TerminalTriggerAction::RunQuickCommand {
            quick_command_id: "show".into(),
            bindings: [("service".into(), "${prev.1} ${1}".into())].into(),
        };
        let snapshot = Arc::new(TerminalTriggersSnapshot {
            version: TERMINAL_TRIGGERS_SCHEMA_VERSION,
            triggers: vec![t],
            updated_at: 1,
        });
        let versions = crate::CommandVersions::default();
        versions.publish([("show", false)].into_iter());
        let mut cache = crate::TriggerRuleCache::default();
        cache.command_versions = Some(versions.clone());
        let mut stream =
            TerminalTriggerStream::new(cache.rules_for(&snapshot, 5, |_| true).unwrap().unwrap());
        let now = Instant::now();
        for (i, changed) in [false, true].into_iter().enumerate() {
            let at = now + Duration::from_secs(i as u64);
            let input = format!("Service: nginx{}\nstatus=failed", " ".repeat(12_000));
            assert!(observe_at(&mut stream, &input, at).is_empty());
            versions.publish([("show", !changed)].into_iter());
            let events = observe_at(&mut stream, "\nService: newer\n", at);
            assert_eq!(events[0].validity.is_current(), !changed);
            assert!(events[0].retained_bytes() < 1024);
            let ExpandedTriggerAction::RunQuickCommand { bindings, .. } =
                snapshot.triggers[0].action.expand(&events[0]).unwrap()
            else {
                unreachable!()
            };
            assert_eq!(bindings["service"].as_str(), "nginx failed");
        }
    }

    #[test]
    fn expands_capture_into_one_direct_process_argument() {
        let mut process_rule = rule(
            "process",
            r"value=(?P<value>[^\r\n]+)",
            TerminalTriggerMatchMode::Regex,
        );
        process_rule.previous = Some(previous_regex(r"first line\n\nsecond line", 3));
        process_rule.action = TerminalTriggerAction::LaunchLocalProcess {
            process: LocalProcessSpec::DirectProgram {
                executable: "/usr/bin/printf".to_string(),
                arguments: vec![
                    "%s".to_string(),
                    "${value}".to_string(),
                    "${prev.match}".into(),
                ],
                working_directory: None,
            },
        };
        let action = process_rule.action.clone();
        let mut stream = make_stream(vec![process_rule]);
        let events = observe_at(
            &mut stream,
            "first line\r\n\nsecond line\nvalue=hello; rm -rf ignored\n",
            Instant::now(),
        );

        let ExpandedTriggerAction::LaunchLocalProcess { process } =
            action.expand(&events[0]).unwrap()
        else {
            unreachable!();
        };
        let ExpandedLocalProcessSpec::DirectProgram { arguments, .. } = process else {
            unreachable!();
        };
        assert_eq!(arguments.len(), 3);
        assert_eq!(arguments[2].as_str(), "first line\n\nsecond line");
        assert_eq!(arguments[1].as_str(), "hello; rm -rf ignored");
        // The same data is not safe as keystrokes, even without a final Enter.
        for action in [
            TerminalTriggerAction::SendText {
                text: "${prev.match}".into(),
                append_enter: false,
            },
            TerminalTriggerAction::RunQuickCommand {
                quick_command_id: "show".into(),
                bindings: [("message".into(), "${prev.match}".into())].into(),
            },
        ] {
            assert!(matches!(
                action.expand(&events[0]),
                Err(crate::TerminalTriggerError::InvalidTemplate)
            ));
        }
        let mut input = rule("input", "Choose>", TerminalTriggerMatchMode::Literal);
        input.previous = Some(previous_regex(r"(?s)ID=(.+)\z", 2));
        input.action = TerminalTriggerAction::SendText {
            text: "selected:\n${prev.1}".into(),
            append_enter: false,
        };
        let mut stream = make_stream(vec![input.clone()]);
        let now = Instant::now();
        assert!(observe_at(&mut stream, "ID=2\n3\nChoose>\n", now).is_empty());
        let clean = observe_at(&mut stream, "ID=12\nChoose>", now);
        let ExpandedTriggerAction::SendText { text, append_enter } =
            input.action.expand(&clean[0]).unwrap()
        else {
            unreachable!()
        };
        assert_eq!((text.as_str(), append_enter), ("selected:\n12", false));
    }
}
