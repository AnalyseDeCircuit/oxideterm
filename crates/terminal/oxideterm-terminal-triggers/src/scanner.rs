// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::{
    collections::{HashSet, VecDeque},
    sync::Arc,
    time::{Duration, Instant},
};

use zeroize::{Zeroize, Zeroizing};

use crate::{CompiledTriggerSet, TerminalTriggerDispatch};

pub const MAX_LOGICAL_LINE_BYTES: usize = 16 * 1024;
const RETAINED_LOGICAL_LINE_BYTES: usize = 8 * 1024;
const MAX_RETAINED_MATCH_RANGES: usize = 512;
const MAX_PENDING_MATCHES: usize = 128;

// In validated UTF-8, controls are either single-byte ASCII or begin with C2
// (U+0080..U+009F). Stopping at C2 also keeps each span on a code point boundary.
fn plain_text_prefix(text: &str) -> usize {
    const HIGH: u64 = 0x8080_8080_8080_8080;
    const SPACE_TEST: u64 = 0x6060_6060_6060_6060;
    const ONE: u64 = 0x0101_0101_0101_0101;
    const DEL: u64 = 0x7f7f_7f7f_7f7f_7f7f;
    const C2: u64 = 0xc2c2_c2c2_c2c2_c2c2;

    let bytes = text.as_bytes();
    let (words, tail) = bytes.as_chunks::<8>();
    let scalar = |bytes: &[u8]| {
        bytes
            .iter()
            .position(|&byte| byte < b' ' || matches!(byte, 0x7f | 0xc2))
            .unwrap_or(bytes.len())
    };
    for (index, word) in words.iter().enumerate() {
        let word = u64::from_ne_bytes(*word);
        let del = word ^ DEL;
        let c2 = word ^ C2;
        let low = (word & !HIGH).wrapping_add(SPACE_TEST);
        if !(low | word) & HIGH != 0
            || del.wrapping_sub(ONE) & !del & HIGH != 0
            || c2.wrapping_sub(ONE) & !c2 & HIGH != 0
        {
            return index * 8 + scalar(&bytes[index * 8..index * 8 + 8]);
        }
    }
    words.len() * 8 + scalar(tail)
}

#[derive(Clone, Copy, Default, Eq, PartialEq)]
enum ControlSequenceState {
    #[default]
    Ground,
    Escape,
    Csi,
    Osc,
    OscEscape,
    StringControl,
    StringControlEscape,
}

#[derive(Clone)]
struct TriggerCapture {
    name: String,
    value: String,
}

impl Zeroize for TriggerCapture {
    fn zeroize(&mut self) {
        self.name.zeroize();
        self.value.zeroize();
    }
}

/// A compact semantic match event. Output-derived values are redacted and zeroized.
#[derive(Clone)]
pub struct TriggerMatched {
    trigger_id: String,
    generation: u64,
    delay_ms: u64,
    full_match: Zeroizing<String>,
    captures: Zeroizing<Vec<TriggerCapture>>,
}

impl TriggerMatched {
    /// Retained allocation size for bounded cross-thread event delivery.
    pub fn retained_bytes(&self) -> usize {
        self.trigger_id.capacity()
            + self.full_match.capacity()
            + self.captures.capacity() * std::mem::size_of::<TriggerCapture>()
            + self
                .captures
                .iter()
                .map(|capture| capture.name.capacity() + capture.value.capacity())
                .sum::<usize>()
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

    pub fn capture(&self, name: &str) -> Option<&str> {
        if name == "match" {
            return Some(self.full_match.as_str());
        }
        self.captures
            .iter()
            .find(|capture| capture.name == name)
            .map(|capture| capture.value.as_str())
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

struct MatchData {
    trigger_index: usize,
    start: usize,
    end: usize,
    full_match: String,
    captures: Vec<TriggerCapture>,
}

/// Per-session mutable state for bounded scanning of already-decoded output.
pub struct TerminalTriggerStream {
    rules: Arc<CompiledTriggerSet>,
    current_line: Zeroizing<String>,
    utf8_pending: Zeroizing<Vec<u8>>,
    retained_line_start: usize,
    scanned_line_bytes: usize,
    control_state: ControlSequenceState,
    pending_carriage_return: bool,
    emitted_ranges: HashSet<(usize, usize, usize)>,
    emitted_range_order: VecDeque<(usize, usize, usize)>,
    last_triggered_at: Vec<Option<Instant>>,
    pending_matches: VecDeque<TriggerMatched>,
}

impl TerminalTriggerStream {
    /// A new shell keeps the rules but cannot complete matches from the old stream.
    pub fn reset_stream(&mut self) {
        *self = Self::new(self.rules.clone());
    }

    pub fn new(rules: Arc<CompiledTriggerSet>) -> Self {
        let trigger_count = rules.len();
        Self {
            rules,
            current_line: Zeroizing::new(String::new()),
            utf8_pending: Zeroizing::new(Vec::with_capacity(4)),
            retained_line_start: 0,
            scanned_line_bytes: 0,
            control_state: ControlSequenceState::Ground,
            pending_carriage_return: false,
            emitted_ranges: HashSet::new(),
            emitted_range_order: VecDeque::new(),
            last_triggered_at: vec![None; trigger_count],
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

    /// Observes decoded terminal text and calls the sink only for semantic matches.
    pub fn observe(&mut self, output: &str, sink: impl FnMut(TriggerMatched)) {
        self.observe_at(output, Instant::now(), sink);
    }

    /// A previous incomplete scalar must still be resolved before this span.
    pub fn observe_validated(&mut self, text: &str, sink: impl FnMut(TriggerMatched)) {
        if self.utf8_pending.is_empty() {
            self.observe(text, sink);
        } else {
            self.observe_bytes(text.as_bytes(), sink);
        }
    }

    /// Observes UTF-8 bytes while retaining an incomplete multibyte suffix across chunks.
    pub fn observe_bytes(&mut self, output: &[u8], sink: impl FnMut(TriggerMatched)) {
        self.observe_bytes_at(output, Instant::now(), sink);
    }

    #[doc(hidden)]
    pub fn observe_bytes_at(
        &mut self,
        output: &[u8],
        now: Instant,
        mut sink: impl FnMut(TriggerMatched),
    ) {
        if !self.rules.has_output_triggers() {
            return;
        }
        if self.utf8_pending.is_empty() {
            if let Ok(decoded) = std::str::from_utf8(output) {
                self.observe_at(decoded, now, sink);
                return;
            }
            self.observe_utf8_slice(output, now, &mut sink);
            return;
        }

        // Split code points are rare; only that path joins the at-most-three-byte suffix.
        let mut joined = Zeroizing::new(Vec::with_capacity(self.utf8_pending.len() + output.len()));
        joined.extend_from_slice(&self.utf8_pending);
        joined.extend_from_slice(output);
        self.utf8_pending.clear();
        self.observe_utf8_slice(&joined, now, &mut sink);
    }

    #[doc(hidden)]
    pub fn observe_at(
        &mut self,
        mut output: &str,
        now: Instant,
        mut sink: impl FnMut(TriggerMatched),
    ) {
        if !self.rules.has_output_triggers() {
            return;
        }
        while !output.is_empty() {
            if self.control_state == ControlSequenceState::Ground {
                let first = output.as_bytes()[0];
                if first >= b' ' && !matches!(first, 0x7f | 0xc2) {
                    let end = plain_text_prefix(output);
                    if self.pending_carriage_return {
                        self.reset_line();
                        self.pending_carriage_return = false;
                    }
                    self.append_plain_text(&output[..end], now, &mut sink);
                    output = &output[end..];
                    continue;
                }
            } else if self.control_state == ControlSequenceState::Csi {
                let Some(end) = output
                    .as_bytes()
                    .iter()
                    .position(|byte| matches!(byte, b'@'..=b'~'))
                else {
                    break;
                };
                self.control_state = ControlSequenceState::Ground;
                output = &output[end + 1..];
                continue;
            }
            let character = output.chars().next().unwrap();
            self.observe_character(character, now, &mut sink);
            output = &output[character.len_utf8()..];
        }
        self.scan_current_line(now, false, &mut sink);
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

    fn observe_utf8_slice(
        &mut self,
        mut bytes: &[u8],
        now: Instant,
        sink: &mut impl FnMut(TriggerMatched),
    ) {
        while !bytes.is_empty() {
            match std::str::from_utf8(bytes) {
                Ok(decoded) => {
                    self.observe_at(decoded, now, sink);
                    return;
                }
                Err(error) => {
                    let valid_up_to = error.valid_up_to();
                    if valid_up_to > 0 {
                        // SAFETY: `valid_up_to` is guaranteed by `Utf8Error`.
                        let valid = unsafe { std::str::from_utf8_unchecked(&bytes[..valid_up_to]) };
                        self.observe_at(valid, now, &mut *sink);
                    }
                    match error.error_len() {
                        Some(invalid_len) => {
                            // Keep invalid input from joining two otherwise separate matches.
                            self.observe_at("\u{fffd}", now, &mut *sink);
                            bytes = &bytes[valid_up_to + invalid_len..];
                        }
                        None => {
                            self.utf8_pending.extend_from_slice(&bytes[valid_up_to..]);
                            return;
                        }
                    }
                }
            }
        }
    }

    fn observe_character(
        &mut self,
        character: char,
        now: Instant,
        sink: &mut impl FnMut(TriggerMatched),
    ) {
        match self.control_state {
            ControlSequenceState::Escape => {
                self.control_state = match character {
                    '[' => ControlSequenceState::Csi,
                    ']' => ControlSequenceState::Osc,
                    'P' | '_' | '^' => ControlSequenceState::StringControl,
                    _ => ControlSequenceState::Ground,
                };
                return;
            }
            ControlSequenceState::Csi => {
                if ('@'..='~').contains(&character) {
                    self.control_state = ControlSequenceState::Ground;
                }
                return;
            }
            ControlSequenceState::Osc => {
                if matches!(character, '\x07' | '\u{9c}') {
                    self.control_state = ControlSequenceState::Ground;
                } else if character == '\x1b' {
                    self.control_state = ControlSequenceState::OscEscape;
                }
                return;
            }
            ControlSequenceState::OscEscape => {
                self.control_state = if character == '\\' {
                    ControlSequenceState::Ground
                } else {
                    ControlSequenceState::Osc
                };
                return;
            }
            ControlSequenceState::StringControl => {
                if character == '\u{9c}' {
                    self.control_state = ControlSequenceState::Ground;
                } else if character == '\x1b' {
                    self.control_state = ControlSequenceState::StringControlEscape;
                }
                return;
            }
            ControlSequenceState::StringControlEscape => {
                self.control_state = if character == '\\' {
                    ControlSequenceState::Ground
                } else {
                    ControlSequenceState::StringControl
                };
                return;
            }
            ControlSequenceState::Ground => {}
        }

        if character == '\x1b' {
            self.control_state = ControlSequenceState::Escape;
            return;
        }
        if character == '\u{9b}' {
            self.control_state = ControlSequenceState::Csi;
            return;
        }
        if character == '\u{9d}' {
            self.control_state = ControlSequenceState::Osc;
            return;
        }
        if matches!(character, '\u{90}' | '\u{98}' | '\u{9e}' | '\u{9f}') {
            self.control_state = ControlSequenceState::StringControl;
            return;
        }
        if character == '\r' {
            self.scan_current_line(now, true, sink);
            self.pending_carriage_return = true;
            return;
        }
        if character == '\n' {
            self.scan_current_line(now, true, sink);
            self.release_pending_matches(sink);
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
            self.scanned_line_bytes = 0;
            return;
        }
        if character.is_control() {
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
        if self.current_line.is_empty() || self.rules.is_empty() {
            self.scanned_line_bytes = self.current_line.len();
            return;
        }

        let matches = self.collect_new_matches(line_terminated);
        self.scanned_line_bytes = self.current_line.len();
        for matched in matches {
            let range = (
                matched.trigger_index,
                self.retained_line_start + matched.start,
                self.retained_line_start + matched.end,
            );
            if !self.emitted_ranges.insert(range) {
                continue;
            }
            self.emitted_range_order.push_back(range);
            self.bound_emitted_ranges();

            let rule = &self.rules.triggers[matched.trigger_index];
            let cooldown = Duration::from_millis(rule.cooldown_ms);
            if self.last_triggered_at[matched.trigger_index]
                .and_then(|last| now.checked_duration_since(last))
                .is_some_and(|elapsed| elapsed < cooldown)
            {
                continue;
            }
            self.last_triggered_at[matched.trigger_index] = Some(now);
            let event = TriggerMatched {
                trigger_id: rule.id.clone(),
                generation: self.rules.generation,
                delay_ms: rule.delay_ms,
                full_match: Zeroizing::new(matched.full_match),
                captures: Zeroizing::new(matched.captures),
            };
            match rule.dispatch {
                TerminalTriggerDispatch::Immediate => sink(event),
                TerminalTriggerDispatch::AfterNextLineBreak => {
                    if self.pending_matches.len() < MAX_PENDING_MATCHES
                        && !self
                            .pending_matches
                            .iter()
                            .any(|pending| pending.trigger_id == event.trigger_id)
                    {
                        self.pending_matches.push_back(event);
                    }
                }
            }
        }
    }

    fn collect_new_matches(&self, line_terminated: bool) -> Vec<MatchData> {
        let candidate_matches = self.rules.candidates.matches(&self.current_line);
        let mut matches = Vec::new();
        for trigger_index in candidate_matches.iter() {
            let rule = &self.rules.triggers[trigger_index];
            for captures in rule.matcher.captures_iter(&self.current_line) {
                let Some(full_match) = captures.get(0) else {
                    continue;
                };
                let range = (
                    trigger_index,
                    self.retained_line_start + full_match.start(),
                    self.retained_line_start + full_match.end(),
                );
                let deferred_whole_word =
                    rule.whole_word && full_match.end() == self.scanned_line_bytes;
                if (full_match.end() <= self.scanned_line_bytes && !deferred_whole_word)
                    || self.emitted_ranges.contains(&range)
                    || !whole_word_matches(
                        &self.current_line,
                        full_match.start(),
                        full_match.end(),
                        line_terminated,
                        rule.whole_word,
                    )
                {
                    continue;
                }
                let capture_values = rule
                    .capture_names
                    .iter()
                    .map(|name| TriggerCapture {
                        name: name.clone(),
                        value: captures
                            .name(name)
                            .map_or_else(String::new, |capture| capture.as_str().to_owned()),
                    })
                    .collect();
                matches.push(MatchData {
                    trigger_index,
                    start: full_match.start(),
                    end: full_match.end(),
                    full_match: full_match.as_str().to_owned(),
                    captures: capture_values,
                });
            }
        }
        matches
    }

    fn release_pending_matches(&mut self, sink: &mut impl FnMut(TriggerMatched)) {
        while let Some(event) = self.pending_matches.pop_front() {
            sink(event);
        }
    }

    fn bound_current_line(&mut self) {
        let mut retained_start = self.current_line.len() - RETAINED_LOGICAL_LINE_BYTES;
        while !self.current_line.is_char_boundary(retained_start) {
            retained_start += 1;
        }
        self.current_line.drain(..retained_start);
        self.retained_line_start += retained_start;
        self.scanned_line_bytes = self.scanned_line_bytes.saturating_sub(retained_start);
        let retained_line_start = self.retained_line_start;
        self.emitted_ranges
            .retain(|(_, _, end)| *end > retained_line_start);
        self.emitted_range_order
            .retain(|range| self.emitted_ranges.contains(range));
    }

    fn bound_emitted_ranges(&mut self) {
        while self.emitted_range_order.len() > MAX_RETAINED_MATCH_RANGES {
            if let Some(range) = self.emitted_range_order.pop_front() {
                self.emitted_ranges.remove(&range);
            }
        }
    }

    fn reset_line(&mut self) {
        self.current_line.clear();
        self.retained_line_start = 0;
        self.scanned_line_bytes = 0;
        self.emitted_ranges.clear();
        self.emitted_range_order.clear();
    }
}

impl CompiledTriggerSet {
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
            for captures in rule.matcher.captures_iter(text) {
                let matched = captures.get(0)?;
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
                    TriggerMatched {
                        trigger_id: rule.id.clone(),
                        generation: self.generation,
                        delay_ms: 0,
                        full_match: Zeroizing::new(matched.as_str().to_owned()),
                        captures: Zeroizing::new(
                            rule.capture_names
                                .iter()
                                .map(|name| TriggerCapture {
                                    name: name.clone(),
                                    value: captures.name(name).map_or_else(String::new, |value| {
                                        value.as_str().to_owned()
                                    }),
                                })
                                .collect(),
                        ),
                    },
                    action,
                ));
            }
        }
        None
    }
}

fn whole_word_matches(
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

        let mut stream = make_stream(vec![{
            let mut rule = rule("word", "error", TerminalTriggerMatchMode::Literal);
            rule.matcher.whole_word = true;
            rule
        }]);
        assert!(observe_at(&mut stream, "errors ", now).is_empty());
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

    #[test]
    fn expands_capture_into_one_direct_process_argument() {
        let mut process_rule = rule(
            "process",
            r"value=(?P<value>[^\r\n]+)",
            TerminalTriggerMatchMode::Regex,
        );
        process_rule.action = TerminalTriggerAction::LaunchLocalProcess {
            process: LocalProcessSpec::DirectProgram {
                executable: "/usr/bin/printf".to_string(),
                arguments: vec!["%s".to_string(), "${value}".to_string()],
                working_directory: None,
            },
        };
        let action = process_rule.action.clone();
        let mut stream = make_stream(vec![process_rule]);
        let events = observe_at(&mut stream, "value=hello; rm -rf ignored\n", Instant::now());

        let ExpandedTriggerAction::LaunchLocalProcess { process } =
            action.expand(&events[0]).unwrap()
        else {
            unreachable!();
        };
        let ExpandedLocalProcessSpec::DirectProgram { arguments, .. } = process else {
            unreachable!();
        };
        assert_eq!(arguments.len(), 2);
        assert_eq!(arguments[1].as_str(), "hello; rm -rf ignored");
    }
}
