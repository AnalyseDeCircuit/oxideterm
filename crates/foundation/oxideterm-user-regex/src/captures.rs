use std::ops::Range;

use crate::{Engine, UserRegex};

/// A lookaround can capture text before or after group zero. Every range
/// therefore indexes the original haystack, not the full match.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UserCaptures {
    pub(crate) groups: Vec<Option<Range<usize>>>,
}

impl UserCaptures {
    pub fn full_match(&self) -> Option<Range<usize>> {
        self.get(0)
    }

    pub fn get(&self, index: usize) -> Option<Range<usize>> {
        self.groups.get(index).cloned().flatten()
    }

    pub fn get_str<'a>(&self, text: &'a str, index: usize) -> Option<&'a str> {
        text.get(self.get(index)?)
    }

    pub fn len(&self) -> usize {
        self.groups.len()
    }

    pub fn is_empty(&self) -> bool {
        self.groups.is_empty()
    }
}

impl UserRegex {
    pub fn captures_len(&self) -> usize {
        match &self.engine {
            Engine::Linear(re) => re.captures_len(),
            #[cfg(not(target_family = "wasm"))]
            Engine::Fancy(re) => re.captures_len(),
        }
    }

    /// Include group zero and unnamed slots so numbering never shifts.
    pub fn capture_names(&self) -> Vec<(usize, Option<String>)> {
        let owned = |(i, name): (usize, Option<&str>)| (i, name.map(str::to_owned));
        match &self.engine {
            Engine::Linear(re) => re.capture_names().enumerate().map(owned).collect(),
            #[cfg(not(target_family = "wasm"))]
            Engine::Fancy(re) => re.capture_names().enumerate().map(owned).collect(),
        }
    }

    pub fn capture_index(&self, name: &str) -> Option<usize> {
        match &self.engine {
            Engine::Linear(re) => re.capture_names().position(|n| n == Some(name)),
            #[cfg(not(target_family = "wasm"))]
            Engine::Fancy(re) => re.capture_names().position(|n| n == Some(name)),
        }
    }

    /// Use the editor's regex::Captures::expand syntax for both engines
    /// without running the pattern again or slicing relative to group zero.
    pub fn expand_editor_replacement(
        &self,
        text: &str,
        captures: &UserCaptures,
        mut replacement: &str,
    ) -> String {
        let mut out = String::with_capacity(replacement.len());
        while let Some((literal, tail)) = replacement.split_once('$') {
            out.push_str(literal);
            if let Some(rest) = tail.strip_prefix('$') {
                out.push('$');
                replacement = rest;
                continue;
            }
            let Some((key, rest)) = capture_reference(tail) else {
                out.push('$');
                replacement = tail;
                continue;
            };
            let index = key
                .parse::<usize>()
                .ok()
                .or_else(|| self.capture_index(key));
            if let Some(value) = index.and_then(|i| captures.get_str(text, i)) {
                out.push_str(value);
            }
            replacement = rest;
        }
        out.push_str(replacement);
        out
    }
}

fn capture_reference(tail: &str) -> Option<(&str, &str)> {
    if let Some(braced) = tail.strip_prefix('{') {
        return braced.split_once('}');
    }
    // Unbraced references are greedy: $1x is a name, not group 1 followed by x.
    let len = tail
        .bytes()
        .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_')
        .count();
    (len != 0).then(|| tail.split_at(len))
}
