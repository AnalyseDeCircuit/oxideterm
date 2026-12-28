// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use regex::{Captures, Regex};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use zeroize::{Zeroize, Zeroizing};

use crate::{
    TerminalTriggerError as Error, TerminalTriggerMatch, TerminalTriggerMatchMode,
    compiler::compile_pattern,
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

/// Menu candidates use the regex engine's group indices, including unnamed groups.
pub fn variable_names(rule: &TerminalTriggerMatch) -> Result<Vec<String>, Error> {
    let matcher = crate::compile_output_pattern(rule)?;
    let mut names = vec!["match".to_owned()];
    for (i, name) in matcher.capture_names().enumerate().skip(1) {
        names.push(match name {
            Some(name) if name != "match" && valid_variable_name(name) => name.to_owned(),
            _ => i.to_string(),
        });
    }
    Ok(names)
}

fn capture_index(regex: &Regex, key: &str) -> Option<usize> {
    if key == "match" {
        return Some(0);
    }
    if let Ok(i) = key.parse::<usize>() {
        return (i > 0 && i < regex.captures_len()).then_some(i);
    }
    regex.capture_names().position(|name| name == Some(key))
}

pub(crate) type PreviousValues = Vec<(String, Zeroizing<String>)>;

struct CompiledPrevious {
    regex: Regex,
    lines: u8,
    whole_word: bool,
    references: Vec<(String, usize)>,
}

impl CompiledPrevious {
    fn compile(p: &PreviousMatch) -> Result<Self, Error> {
        if !(1..=MAX_HISTORY_LINES).contains(&p.lines) {
            return Err(Error::InvalidHistory);
        }
        Ok(Self {
            regex: compile_pattern(&p.matcher, true)?.0,
            lines: p.lines,
            whole_word: p.matcher.whole_word,
            references: Vec::new(),
        })
    }

    fn bind(&mut self, name: &str, key: &str) -> Option<usize> {
        if let Some(index) = self.references.iter().position(|(k, _)| k == name) {
            return Some(index);
        }
        let capture = capture_index(&self.regex, key)?;
        self.references.push((name.to_owned(), capture));
        Some(self.references.len() - 1)
    }

    fn extract(&self, history: &OutputHistory) -> Result<Option<PreviousValues>, Error> {
        let Some(text) = history.window(self.lines) else {
            return Ok(None);
        };
        if self.references.is_empty() && !self.whole_word {
            return Ok(self.regex.is_match(text).then(Vec::new));
        }
        let Some(captures) = self.regex.captures_iter(text).find(|c| {
            let m = c.get(0).unwrap();
            whole_word_matches(text, m.start(), m.end(), true, self.whole_word)
        }) else {
            return Ok(None);
        };
        let mut values = Vec::with_capacity(self.references.len());
        for (name, index) in &self.references {
            let Some(value) = captures
                .get(*index)
                .map(|m| m.as_str())
                .filter(|s| !s.is_empty())
            else {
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
        let mut previous = previous.map(CompiledPrevious::compile).transpose()?;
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
        let mut previous = previous.map(CompiledPrevious::compile).transpose()?;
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
