use std::ops::Range;

use crate::{Engine, MatchBudget, UserCaptures, UserRegex, UserRegexError};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FindAllOutcome {
    pub matches: Vec<Range<usize>>,
    pub truncated_by_hit_limit: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CapturesAllOutcome {
    pub matches: Vec<UserCaptures>,
    pub truncated_by_hit_limit: bool,
}

impl UserRegex {
    fn check_search(
        &self,
        text: &str,
        start: usize,
        budget: &mut MatchBudget,
    ) -> Result<(), UserRegexError> {
        if self.is_advanced() && text.len() > self.profile.max_haystack_bytes() {
            return Err(UserRegexError::InputTooLarge);
        }
        // Both engines need a valid offset, and slicing away the prefix would
        // change anchors, word boundaries and lookbehind at the search start.
        if !text.is_char_boundary(start) {
            return Err(UserRegexError::Runtime(
                "invalid UTF-8 search offset".into(),
            ));
        }
        budget.check()
    }

    pub fn is_match(&self, text: &str, budget: &mut MatchBudget) -> Result<bool, UserRegexError> {
        self.check_search(text, 0, budget)?;
        match &self.engine {
            Engine::Linear(re) => Ok(re.is_match(text)),
            #[cfg(not(target_family = "wasm"))]
            Engine::Fancy(re) => Ok(re.is_match(text)?),
        }
    }

    pub fn find_at(
        &self,
        text: &str,
        start: usize,
        budget: &mut MatchBudget,
    ) -> Result<Option<Range<usize>>, UserRegexError> {
        self.check_search(text, start, budget)?;
        Ok(match &self.engine {
            Engine::Linear(re) => re.find_at(text, start).map(|m| m.range()),
            #[cfg(not(target_family = "wasm"))]
            Engine::Fancy(re) => re.find_from_pos(text, start)?.map(|m| m.range()),
        })
    }

    /// Finds the next match at or after start, retaining absolute byte offsets.
    pub fn captures_at(
        &self,
        text: &str,
        start: usize,
        budget: &mut MatchBudget,
    ) -> Result<Option<UserCaptures>, UserRegexError> {
        self.check_search(text, start, budget)?;
        Ok(match &self.engine {
            Engine::Linear(re) => re.captures_at(text, start).map(|caps| UserCaptures {
                groups: caps.iter().map(|m| m.map(|m| m.range())).collect(),
            }),
            #[cfg(not(target_family = "wasm"))]
            Engine::Fancy(re) => re.captures_from_pos(text, start)?.map(|caps| {
                let mut groups = Vec::with_capacity(caps.len());
                groups.extend(caps.iter().map(|m| m.map(|m| m.range())));
                UserCaptures { groups }
            }),
        })
    }

    pub fn find_all(
        &self,
        text: &str,
        skip_empty: bool,
        budget: &mut MatchBudget,
    ) -> Result<FindAllOutcome, UserRegexError> {
        let (matches, truncated_by_hit_limit) = self.scan(
            text,
            skip_empty,
            |start| self.find_at(text, start, budget),
            |range| Some(range.clone()),
        )?;
        Ok(FindAllOutcome {
            matches,
            truncated_by_hit_limit,
        })
    }

    pub fn captures_all(
        &self,
        text: &str,
        skip_empty: bool,
        budget: &mut MatchBudget,
    ) -> Result<CapturesAllOutcome, UserRegexError> {
        let (matches, truncated_by_hit_limit) = self.scan(
            text,
            skip_empty,
            |start| self.captures_at(text, start, budget),
            UserCaptures::full_match,
        )?;
        Ok(CapturesAllOutcome {
            matches,
            truncated_by_hit_limit,
        })
    }

    fn scan<T>(
        &self,
        text: &str,
        skip_empty: bool,
        mut next: impl FnMut(usize) -> Result<Option<T>, UserRegexError>,
        full_match: impl Fn(&T) -> Option<Range<usize>>,
    ) -> Result<(Vec<T>, bool), UserRegexError> {
        let mut matches = Vec::new();
        let mut start = 0;
        while let Some(hit) = next(start)? {
            let range = full_match(&hit)
                .ok_or_else(|| UserRegexError::Runtime("missing capture group zero".into()))?;
            if !skip_empty || !range.is_empty() {
                // A full page is only truncated if another eligible hit exists.
                if matches.len() == self.profile.max_hits() {
                    return Ok((matches, true));
                }
                matches.push(hit);
            }
            start = range.end;
            if range.is_empty() {
                // An assertion can succeed later than the requested position.
                // Advance from the actual match even when it was filtered out.
                let Some(ch) = text[start..].chars().next() else {
                    break;
                };
                start += ch.len_utf8();
            }
        }
        Ok((matches, false))
    }
}
