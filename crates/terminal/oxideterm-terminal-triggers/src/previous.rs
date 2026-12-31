// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use oxideterm_user_regex::{
    MatchBudget, RegexProfile, UserRegex, UserRegexError, UserRegexOptions,
};
use regex::{Captures, Regex};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::collections::VecDeque;
use zeroize::{Zeroize, Zeroizing};

use crate::{
    TerminalTriggerError as Error, TerminalTriggerMatch, TerminalTriggerMatchMode,
    compiler::{MAX_PATTERN_BYTES, compile_pattern},
    scanner::whole_word_matches,
    template::{
        MAX_EXPANDED_ACTION_BYTES, template_variables, valid_capture_reference, valid_variable_name,
    },
};

pub const DEFAULT_HISTORY_LINES: u8 = 20;
pub const MAX_HISTORY_LINES: u8 = 100;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct PreviousMatch {
    pub lines: u8,
    pub matcher: TerminalTriggerMatch,
}

impl Default for PreviousMatch {
    fn default() -> Self {
        Self {
            lines: DEFAULT_HISTORY_LINES,
            matcher: TerminalTriggerMatch {
                mode: TerminalTriggerMatchMode::Literal,
                pattern: String::new(),
                case_sensitive: true,
                whole_word: false,
            },
        }
    }
}

/// Only complete lines are visible. All rules borrow suffixes of the same allocation.
#[derive(Default)]
pub struct OutputHistory {
    text: Zeroizing<String>,
    starts: VecDeque<usize>,
    limit: usize,
}

impl OutputHistory {
    pub fn new(lines: u8) -> Self {
        Self {
            limit: usize::from(lines.min(MAX_HISTORY_LINES)),
            ..Self::default()
        }
    }
    pub fn clear(&mut self) {
        self.text.zeroize();
        self.starts.clear();
    }
    pub fn push(&mut self, line: &str) {
        if self.limit == 0 {
            return;
        }
        if line.len() > crate::MAX_LOGICAL_LINE_BYTES {
            self.clear();
            return;
        }
        if self.starts.len() == self.limit {
            let evicted = self.starts.pop_front().unwrap();
            if let Some(&start) = self.starts.front() {
                // Scrub evicted lines immediately. Compact in batches, not on each line.
                self.text.as_mut_str()[evicted..start].zeroize();
                if start >= self.text.len() / 2 {
                    self.text.drain(..start);
                    for offset in &mut self.starts {
                        *offset -= start;
                    }
                }
            } else {
                self.text.zeroize();
            }
        }
        if !self.starts.is_empty() {
            self.text.push('\n');
        }
        self.starts.push_back(self.text.len());
        self.text.push_str(line);
    }
    fn window(&self, n: u8) -> Option<&str> {
        let start = *self
            .starts
            .get(self.starts.len().saturating_sub(n as usize))?;
        Some(&self.text[start..])
    }
}

fn login_regex_error(error: UserRegexError) -> Error {
    // Never forward engine diagnostics containing user patterns or terminal text.
    match error {
        UserRegexError::InvalidPattern(_)
        | UserRegexError::UnsupportedFeature(_)
        | UserRegexError::PatternTooLarge
        | UserRegexError::TooManyCaptures => Error::InvalidRegex,
        UserRegexError::BacktrackLimit
        | UserRegexError::InputTooLarge
        | UserRegexError::ResourceLimit
        | UserRegexError::Cancelled
        | UserRegexError::Runtime(_) => Error::RegexResourceLimit,
    }
}

fn login_previous_regex(rule: &TerminalTriggerMatch) -> Result<UserRegex, Error> {
    const FIELD: &str = "trigger.match.pattern";
    if rule.pattern.trim().is_empty() {
        return Err(Error::EmptyField { field: FIELD });
    }
    if rule.pattern.len() > MAX_PATTERN_BYTES {
        return Err(Error::FieldTooLong {
            field: FIELD,
            limit: MAX_PATTERN_BYTES,
        });
    }
    let pattern = match rule.mode {
        TerminalTriggerMatchMode::Literal => {
            if rule.pattern.contains(['\r', '\n']) {
                return Err(Error::InvalidHistory);
            }
            Cow::Owned(regex::escape(&rule.pattern))
        }
        TerminalTriggerMatchMode::Regex => Cow::Borrowed(rule.pattern.as_str()),
    };
    let regex = UserRegex::compile(
        &pattern,
        UserRegexOptions {
            case_insensitive: !rule.case_sensitive,
            multi_line: true,
            // Apply the terminal's word boundaries to group zero after matching.
            whole_word: false,
            allow_advanced: true,
        },
        RegexProfile::LoginPrevious,
    )
    .map_err(login_regex_error)?;
    let mut budget = MatchBudget::for_profile(RegexProfile::LoginPrevious);
    if regex.is_match("", &mut budget).map_err(login_regex_error)? {
        return Err(Error::EmptyRegexMatch);
    }
    Ok(regex)
}

/// Only completed SSH login history may use advanced syntax, never the live prompt.
pub fn compile_login_previous_pattern(rule: &TerminalTriggerMatch) -> Result<(), Error> {
    login_previous_regex(rule).map(|_| ())
}

/// Menu candidates use the regex engine's group indices, including unnamed groups.
fn variable_name(group: (usize, Option<String>)) -> String {
    match group {
        (0, _) => "match".to_owned(),
        (_, Some(name)) if name != "match" && valid_variable_name(&name) => name,
        (i, _) => i.to_string(),
    }
}

pub fn variable_names(rule: &TerminalTriggerMatch) -> Result<Vec<String>, Error> {
    let matcher = crate::compile_output_pattern(rule)?;
    Ok(matcher
        .capture_names()
        .enumerate()
        .map(|(i, name)| variable_name((i, name.map(str::to_owned))))
        .collect())
}

pub fn login_previous_variable_names(rule: &TerminalTriggerMatch) -> Result<Vec<String>, Error> {
    Ok(login_previous_regex(rule)?
        .capture_names()
        .into_iter()
        .map(variable_name)
        .collect())
}

fn capture_index(regex: &Regex, key: &str) -> Option<usize> {
    resolve_capture(key, regex.captures_len(), || {
        regex.capture_names().position(|name| name == Some(key))
    })
}

fn resolve_capture(
    key: &str,
    count: usize,
    named: impl FnOnce() -> Option<usize>,
) -> Option<usize> {
    if key == "match" {
        return Some(0);
    }
    if let Ok(i) = key.parse::<usize>() {
        return (i > 0 && i < count).then_some(i);
    }
    named()
}

pub(crate) type PreviousValues = Vec<(String, Zeroizing<String>)>;

enum PreviousRegex {
    Trigger(Regex),
    Login(UserRegex),
}

struct CompiledPrevious {
    regex: PreviousRegex,
    lines: u8,
    whole_word: bool,
    references: Vec<(String, usize)>,
}

impl CompiledPrevious {
    fn compile(p: &PreviousMatch, allow_advanced: bool) -> Result<Self, Error> {
        if !(1..=MAX_HISTORY_LINES).contains(&p.lines) {
            return Err(Error::InvalidHistory);
        }
        let regex = if allow_advanced {
            PreviousRegex::Login(login_previous_regex(&p.matcher)?)
        } else {
            PreviousRegex::Trigger(compile_pattern(&p.matcher, true)?.0)
        };
        Ok(Self {
            regex,
            lines: p.lines,
            whole_word: p.matcher.whole_word,
            references: Vec::new(),
        })
    }

    fn bind(&mut self, name: &str, key: &str) -> Option<usize> {
        if let Some(index) = self.references.iter().position(|(k, _)| k == name) {
            return Some(index);
        }
        let capture = match &self.regex {
            PreviousRegex::Trigger(regex) => capture_index(regex, key),
            PreviousRegex::Login(regex) => {
                resolve_capture(key, regex.captures_len(), || regex.capture_index(key))
            }
        }?;
        self.references.push((name.to_owned(), capture));
        Some(self.references.len() - 1)
    }

    fn extract(&self, history: &OutputHistory) -> Result<Option<PreviousValues>, Error> {
        let Some(text) = history.window(self.lines) else {
            return Ok(None);
        };
        match &self.regex {
            PreviousRegex::Trigger(regex) => {
                if self.references.is_empty() && !self.whole_word {
                    return Ok(regex.is_match(text).then(Vec::new));
                }
                let Some(captures) = regex.captures_iter(text).find(|c| {
                    let m = c.get(0).unwrap();
                    whole_word_matches(text, m.start(), m.end(), true, self.whole_word)
                }) else {
                    return Ok(None);
                };
                self.values(|index| captures.get(index).map(|m| m.as_str()))
            }
            PreviousRegex::Login(regex) => {
                // LoginPrevious allows one hit, but the first raw hit may fail a
                // word boundary or lack a required capture. Budget the entire scan.
                let mut budget = MatchBudget::for_profile(RegexProfile::LoginPrevious);
                let mut start = 0;
                while let Some(caps) = regex
                    .captures_at(text, start, &mut budget)
                    .map_err(login_regex_error)?
                {
                    let range = caps.full_match().ok_or(Error::RegexResourceLimit)?;
                    start = range.end;
                    if range.is_empty() {
                        let Some(ch) = text[start..].chars().next() else {
                            break;
                        };
                        start += ch.len_utf8();
                        continue;
                    }
                    // Lookaround groups can lie outside group zero on either side.
                    if whole_word_matches(text, range.start, range.end, true, self.whole_word)
                        && let Some(values) = self.values(|index| caps.get_str(text, index))?
                    {
                        return Ok(Some(values));
                    }
                }
                Ok(None)
            }
        }
    }

    fn values<'a>(
        &self,
        capture: impl Fn(usize) -> Option<&'a str>,
    ) -> Result<Option<PreviousValues>, Error> {
        let mut values = Vec::with_capacity(self.references.len());
        for (name, index) in &self.references {
            let Some(value) = capture(*index).filter(|s| !s.is_empty()) else {
                return Ok(None);
            };
            if value.len() > MAX_EXPANDED_ACTION_BYTES {
                return Err(Error::ExpandedActionTooLarge);
            }
            values.push((name.clone(), Zeroizing::new(value.to_owned())));
        }
        Ok(Some(values))
    }
}

struct Field {
    fixed: usize,
    keys: Vec<String>,
}

pub struct OutputPattern {
    previous: Option<CompiledPrevious>,
    fields: Vec<Field>,
    pub(crate) numeric: Vec<(usize, String)>,
    strict: bool,
}

impl OutputPattern {
    pub fn new<'a>(
        current: &Regex,
        previous: Option<&PreviousMatch>,
        templates: impl IntoIterator<Item = &'a str>,
        strict: bool,
    ) -> Result<Self, Error> {
        let mut previous = previous
            .map(|p| CompiledPrevious::compile(p, false))
            .transpose()?;
        let mut fields = Vec::new();
        let mut numeric = Vec::new();
        for template in templates {
            let mut fixed = template.len();
            let mut keys = Vec::new();
            for name in template_variables(template)? {
                let invalid = || Error::UnknownCapture(name.to_owned());
                if let Some(key) = name.strip_prefix("prev.") {
                    previous
                        .as_mut()
                        .and_then(|p| p.bind(name, key))
                        .ok_or_else(invalid)?;
                } else {
                    let i = capture_index(current, name).ok_or_else(invalid)?;
                    if name.as_bytes()[0].is_ascii_digit() && !numeric.iter().any(|(n, _)| *n == i)
                    {
                        numeric.push((i, name.to_owned()));
                    }
                }
                fixed -= name.len() + 3;
                keys.push(name.to_owned());
            }
            fields.push(Field { fixed, keys });
        }
        Ok(Self {
            strict: strict || previous.is_some() || !numeric.is_empty(),
            fields,
            previous,
            numeric,
        })
    }

    pub(crate) fn variables(&self) -> impl Iterator<Item = &str> {
        self.fields
            .iter()
            .flat_map(|field| field.keys.iter().map(String::as_str))
    }

    pub fn lines(&self) -> u8 {
        self.previous.as_ref().map_or(0, |p| p.lines)
    }

    pub(crate) fn extract(&self, history: &OutputHistory) -> Result<Option<PreviousValues>, Error> {
        match &self.previous {
            Some(p) => p.extract(history),
            None => Ok(Some(Vec::new())),
        }
    }

    pub(crate) fn accepts<'a>(&self, get: impl Fn(&str) -> Option<&'a str>, limit: usize) -> bool {
        self.fields.iter().all(|field| {
            let mut len = field.fixed;
            for key in &field.keys {
                let Some(value) = get(key) else { return false };
                if self.strict && value.is_empty() {
                    return false;
                }
                len += value.len();
                if len > limit {
                    return false;
                }
            }
            len <= limit
        })
    }
}

/// Login text may contain shell variables. Only references resolved at compile time
/// participate in matching, and a missing value for one of those prevents the reply.
pub struct LoginPattern {
    previous: Option<CompiledPrevious>,
    variables: Vec<(std::ops::Range<usize>, LoginCapture)>,
}

enum LoginCapture {
    Current(usize),
    Previous(usize),
    Literal,
}

impl LoginPattern {
    fn references(text: &str) -> impl Iterator<Item = (std::ops::Range<usize>, &str)> {
        text.match_indices("${").filter_map(move |(start, _)| {
            let (name, _) = text[start + 2..].split_once('}')?;
            valid_capture_reference(name).then_some((start..start + name.len() + 3, name))
        })
    }

    pub fn has_variables(text: &str) -> bool {
        Self::references(text).next().is_some()
    }

    pub fn new(
        current: &Regex,
        previous: Option<&PreviousMatch>,
        text: Option<&str>,
    ) -> Result<Self, Error> {
        let mut previous = previous
            .map(|p| CompiledPrevious::compile(p, true))
            .transpose()?;
        let mut variables = Vec::new();
        if let Some(text) = text {
            for (range, name) in Self::references(text) {
                let capture = if let Some(key) = name.strip_prefix("prev.") {
                    previous
                        .as_mut()
                        .and_then(|p| p.bind(name, key))
                        .map(LoginCapture::Previous)
                } else {
                    capture_index(current, name).map(LoginCapture::Current)
                };
                variables.push((range, capture.unwrap_or(LoginCapture::Literal)));
            }
        }
        Ok(Self {
            previous,
            variables,
        })
    }

    pub fn lines(&self) -> u8 {
        self.previous.as_ref().map_or(0, |p| p.lines)
    }

    pub fn literal_variables<'a>(&'a self, text: &'a str) -> impl Iterator<Item = &'a str> {
        self.variables
            .iter()
            .filter_map(move |(range, source)| match source {
                LoginCapture::Literal => text.get(range.clone()),
                _ => None,
            })
    }

    /// None means an unsatisfied condition, distinct from an invalid expanded login reply.
    pub fn reply(
        &self,
        history: &OutputHistory,
        captures: &Captures<'_>,
        template: Option<&str>,
    ) -> Result<Option<Zeroizing<String>>, Error> {
        let previous = match &self.previous {
            Some(p) => match p.extract(history)? {
                Some(values) => values,
                None => return Ok(None),
            },
            None => Vec::new(),
        };
        let text = template.unwrap_or_default();
        let mut reply = Zeroizing::new(String::with_capacity(text.len()));
        let mut cursor = 0;
        for (range, source) in &self.variables {
            let value = match source {
                LoginCapture::Current(index) => captures.get(*index).map(|m| m.as_str()),
                LoginCapture::Previous(index) => Some(previous[*index].1.as_str()),
                LoginCapture::Literal => continue,
            };
            let Some(value) = value.filter(|s| !s.is_empty()) else {
                return Ok(None);
            };
            let fixed = text
                .get(cursor..range.start)
                .ok_or(Error::InvalidTemplate)?;
            if reply.len() + fixed.len() + value.len() > MAX_EXPANDED_ACTION_BYTES {
                return Err(Error::ExpandedActionTooLarge);
            }
            reply.push_str(fixed);
            reply.push_str(value);
            cursor = range.end;
        }
        reply.push_str(text.get(cursor..).ok_or(Error::InvalidTemplate)?);
        if reply.len() > MAX_EXPANDED_ACTION_BYTES {
            return Err(Error::ExpandedActionTooLarge);
        }
        Ok(Some(reply))
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests {
    use super::*;

    const JUMPSERVER: &str =
        r"(?m)^\t*(?P<id>\d+)\t*\|(?=[^|\r\n]*work)(?![^|\r\n]*vnc)[^|\r\n]*\|";

    fn previous(pattern: &str) -> PreviousMatch {
        let mut previous = PreviousMatch::default();
        previous.matcher.mode = TerminalTriggerMatchMode::Regex;
        previous.matcher.pattern = pattern.into();
        previous
    }

    #[test]
    fn jumpserver_reply_selects_the_non_vnc_account_in_either_order() {
        let prompt = Regex::new("ID>").unwrap();
        let captures = prompt.captures("ID>").unwrap();
        let template = Some("${prev.id}");
        let login = LoginPattern::new(&prompt, Some(&previous(JUMPSERVER)), template).unwrap();
        for (first, second, expected) in [
            ("vnc_work", "work-app01", "2"),
            ("work-db02", "work-vnc", "1"),
        ] {
            let mut history = OutputHistory::new(login.lines());
            history.push("ID\t| 名称          | 用户名");
            history.push("----+---------------+--------");
            history.push(&format!("1\t| {first} | work"));
            history.push(&format!("2\t| {second} | work"));
            history.push("3\t| admin | admin");
            let reply = login.reply(&history, &captures, template).unwrap().unwrap();
            assert_eq!(reply.as_str(), expected);
        }
    }

    #[test]
    fn jumpserver_captures_are_available_only_for_login_history() {
        let previous = previous(JUMPSERVER);
        let rule = &previous.matcher;
        assert_eq!(
            login_previous_variable_names(rule).unwrap(),
            ["match", "id"]
        );
        assert!(matches!(variable_names(rule), Err(Error::InvalidRegex)));
        assert!(matches!(
            crate::compile_login_prompt(rule),
            Err(Error::InvalidRegex)
        ));
        let current = Regex::new("ID>").unwrap();
        assert!(matches!(
            OutputPattern::new(&current, Some(&previous), ["${prev.id}"], true),
            Err(Error::InvalidRegex)
        ));
    }

    #[test]
    fn login_reply_uses_captures_on_both_sides_of_the_full_match() {
        let prompt = Regex::new("ID>").unwrap();
        let captures = prompt.captures("ID>").unwrap();
        let previous = previous(r"(?<=(?P<prefix>foo))bar(?=(?P<suffix>baz))");
        let template = Some("${prev.prefix}/${prev.match}/${prev.suffix}");
        let login = LoginPattern::new(&prompt, Some(&previous), template).unwrap();
        let mut history = OutputHistory::new(login.lines());
        history.push("猫 foobarbaz");
        let reply = login.reply(&history, &captures, template).unwrap().unwrap();
        assert_eq!(reply.as_str(), "foo/bar/baz");
    }

    #[test]
    fn login_history_skips_empty_hits_partial_words_and_empty_captures() {
        let prompt = Regex::new("ID>").unwrap();
        let captures = prompt.captures("ID>").unwrap();
        let mut rule = previous(r"(?=猫)|#(?P<id>[0-9]*)(?=;)");
        rule.matcher.whole_word = true;
        let template = Some("${prev.id}");
        let login = LoginPattern::new(&prompt, Some(&rule), template).unwrap();
        let mut history = OutputHistory::new(login.lines());
        history.push("猫 x#1; #; #2; #3;");
        let reply = login.reply(&history, &captures, template).unwrap().unwrap();
        assert_eq!(reply.as_str(), "2");

        let assertion = previous("(?=猫)");
        let login = LoginPattern::new(&prompt, Some(&assertion), Some("go")).unwrap();
        assert!(matches!(
            login.reply(&history, &captures, Some("go")),
            Ok(None)
        ));
        assert!(matches!(
            compile_login_previous_pattern(&previous("(?!猫)").matcher),
            Err(Error::EmptyRegexMatch)
        ));
    }

    #[test]
    fn login_history_resource_failures_abort_even_a_fixed_reply() {
        let prompt = Regex::new("ID>").unwrap();
        let captures = prompt.captures("ID>").unwrap();
        let template = Some("go");
        let rule = previous(r"(?i)(a|b|ab)*(?>c)");
        let login = LoginPattern::new(&prompt, Some(&rule), template).unwrap();
        let mut history = OutputHistory::new(login.lines());
        history.push("abab");
        assert!(matches!(
            login.reply(&history, &captures, template),
            Ok(None)
        ));
        history.push(&"ab".repeat(28));
        assert!(matches!(
            login.reply(&history, &captures, template),
            Err(Error::RegexResourceLimit)
        ));

        history.clear();
        let line = "c".repeat(crate::MAX_LOGICAL_LINE_BYTES);
        history.push(&line);
        history.push(&line);
        assert!(matches!(
            login.reply(&history, &captures, template),
            Err(Error::RegexResourceLimit)
        ));
    }
}
