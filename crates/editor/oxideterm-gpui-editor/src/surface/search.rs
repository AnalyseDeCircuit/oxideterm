// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use gpui::Context;
use oxideterm_editor_core::{
    BufferOffset, EditTransaction, FindMatch, FindMatches, FindOptions, Selection, TextEdit,
    TextRange, TextSnapshot,
};
use oxideterm_user_regex::{
    MatchBudget, RegexProfile, UserCaptures, UserRegex, UserRegexError, UserRegexOptions,
};
use std::{
    collections::VecDeque,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

use super::TextEditorView;

pub(super) struct FindPatternCache {
    query: String,
    case_sensitive: bool,
    whole_word: bool,
    pattern: Result<UserRegex, UserRegexError>,
}

// Only literals and linear patterns are safe to evaluate inline.
const INLINE_SEARCH_BYTES: usize = 64 * 1024;

#[derive(Default)]
pub(super) struct FindWork {
    pub(super) painted: std::cell::RefCell<Vec<std::ops::Range<usize>>>,
    generation: Arc<AtomicU64>,
    task: Option<gpui::Task<()>>,
    pub(super) pending: bool,
    selection_target: Option<FindTarget>,
    pub(super) project_query: bool,
    reveal_pending: bool,
    pub(super) horizontal_reveal: Option<BufferOffset>,
    actions: VecDeque<FindAction>,
    anchor: Option<usize>,
    replacing: Option<gpui::Task<()>>,
}

impl Drop for FindWork {
    fn drop(&mut self) {
        self.generation.fetch_add(1, Ordering::AcqRel);
    }
}

enum FindTarget {
    First,
    Line(u32),
}

enum FindAction {
    At(BufferOffset),
    Next,
    Previous,
    AddCursor,
    Replace(String),
    ReplaceAll(String),
}

fn linear_regex_edits(
    text: &str,
    pattern: &regex::Regex,
    replacement: &str,
    cancelled: impl Fn() -> bool,
) -> Option<EditTransaction> {
    let mut edits = Vec::new();
    for captures in pattern.captures_iter(text) {
        if cancelled() {
            return None;
        }
        let matched = captures.get(0)?;
        if matched.is_empty() {
            continue;
        }
        let mut expanded = String::new();
        captures.expand(replacement, &mut expanded);
        edits.push(TextEdit::new(
            TextRange::new(BufferOffset(matched.start()), BufferOffset(matched.end())),
            expanded,
        ));
    }
    Some(EditTransaction::new(edits))
}

enum RegexReplacement {
    Current(TextRange, String),
    All(EditTransaction),
}

fn expand_advanced_replacement(
    pattern: &UserRegex,
    text: &str,
    captures: &UserCaptures,
    replacement: &str,
) -> Result<String, UserRegexError> {
    // Repeating a large capture can exhaust memory inside a single expansion,
    // before the next budget check. Bound that allocation as well as staged text.
    let limit = pattern.profile().max_haystack_bytes();
    if replacement.len() > limit {
        return Err(UserRegexError::ResourceLimit);
    }
    let references = replacement.matches('$').count();
    if references > 1
        && (0..captures.len())
            .filter_map(|i| captures.get(i))
            .any(|range| range.len() > limit / references)
    {
        return Err(UserRegexError::ResourceLimit);
    }
    let expanded = pattern.expand_editor_replacement(text, captures, replacement);
    if expanded.len() > limit {
        return Err(UserRegexError::ResourceLimit);
    }
    Ok(expanded)
}

fn regex_edits(
    text: &str,
    pattern: &UserRegex,
    replacement: &str,
    budget: &mut MatchBudget,
) -> Result<EditTransaction, UserRegexError> {
    let outcome = pattern.captures_all(text, true, budget)?;
    // A capped result is not a complete replace-all transaction.
    if outcome.truncated_by_hit_limit {
        return Err(UserRegexError::ResourceLimit);
    }
    let mut edits = Vec::with_capacity(outcome.matches.len());
    let mut remaining = pattern.profile().max_haystack_bytes();
    for captures in outcome.matches {
        budget.check()?;
        let matched = captures
            .full_match()
            .expect("captures_all requires group zero");
        let expanded = expand_advanced_replacement(pattern, text, &captures, replacement)?;
        remaining = remaining
            .checked_sub(expanded.len())
            .ok_or(UserRegexError::ResourceLimit)?;
        edits.push(TextEdit::new(
            TextRange::new(BufferOffset(matched.start), BufferOffset(matched.end)),
            expanded,
        ));
    }
    Ok(EditTransaction::new(edits))
}

fn advanced_find(
    snapshot: &TextSnapshot,
    pattern: &UserRegex,
    budget: &mut MatchBudget,
) -> Result<FindMatches, UserRegexError> {
    // Reject large piece tables before materializing a contiguous copy.
    if snapshot.len() > pattern.profile().max_haystack_bytes() {
        return Err(UserRegexError::InputTooLarge);
    }
    let outcome = snapshot.with_text(|text| pattern.find_all(text, true, budget))?;
    if outcome.truncated_by_hit_limit {
        return Err(UserRegexError::ResourceLimit);
    }
    let mut matches = FindMatches::default();
    for hit in outcome.matches {
        matches.push(FindMatch {
            range: TextRange::new(BufferOffset(hit.start), BufferOffset(hit.end)),
        });
    }
    Ok(matches)
}

fn search_snapshot(
    text: &TextSnapshot,
    query: &str,
    options: FindOptions,
    pattern: Option<&regex::Regex>,
    cancelled: impl Fn() -> bool,
) -> Option<FindMatches> {
    if cancelled() {
        return None;
    }
    if let Some(pattern) = pattern {
        text.with_text(|text| {
            let mut matches = FindMatches::default();
            for hit in pattern.find_iter(text) {
                if cancelled() {
                    return None;
                }
                if !hit.is_empty() {
                    matches.push(FindMatch {
                        range: TextRange::new(BufferOffset(hit.start()), BufferOffset(hit.end())),
                    });
                }
            }
            (!cancelled()).then_some(matches)
        })
    } else {
        text.find_all_controlled(query, options, cancelled)
    }
}

impl TextEditorView {
    pub fn set_find_query(&mut self, query: impl Into<String>, cx: &mut Context<Self>) {
        self.set_find_query_with_target(query.into(), FindTarget::First, cx);
    }

    /// Project search reports one result per line and uses case-insensitive literals.
    pub fn set_find_query_at_line(
        &mut self,
        query: impl Into<String>,
        line: u32,
        cx: &mut Context<Self>,
    ) {
        self.set_find_query_with_target(query.into(), FindTarget::Line(line), cx);
    }

    fn set_find_query_with_target(
        &mut self,
        query: String,
        target: FindTarget,
        cx: &mut Context<Self>,
    ) {
        self.find_work.project_query = matches!(target, FindTarget::Line(_));
        self.find_query = query;
        self.sync_search_input(cx);
        self.find_work.actions.clear();
        self.request_find(Some(target), cx);
        cx.notify();
    }

    /// Keep the clicked project result selected even when the document scan finishes asynchronously.
    pub fn show_project_match(
        &mut self,
        query: String,
        line: u32,
        column: u32,
        cx: &mut Context<Self>,
    ) {
        self.reveal_line_column(line, column, cx);
        self.find_work.project_query = true;
        self.find_query = query;
        self.sync_search_input(cx);
        self.active_find_index = None;
        self.find_work.actions.clear();
        self.find_work
            .actions
            .push_back(FindAction::At(self.cursor.selection().head));
        self.request_find(None, cx);
        cx.notify();
    }

    pub fn find_query(&self) -> &str {
        &self.find_query
    }

    pub fn find_matches(&self) -> &FindMatches {
        &self.find_matches
    }

    pub fn active_find_position(&self) -> Option<(usize, usize)> {
        self.active_find_index
            .map(|index| (index + 1, self.find_matches.len()))
            .filter(|(_, total)| *total > 0)
    }

    pub fn set_find_case_sensitive(&mut self, case_sensitive: bool, cx: &mut Context<Self>) {
        if self.settings.find_case_sensitive == case_sensitive && !self.find_work.project_query {
            return;
        }
        self.find_work.project_query = false;
        self.settings.find_case_sensitive = case_sensitive;
        self.find_work.actions.clear();
        self.request_find(Some(FindTarget::First), cx);
        cx.notify();
    }

    pub fn set_find_whole_word(&mut self, whole_word: bool, cx: &mut Context<Self>) {
        if self.settings.find_whole_word == whole_word && !self.find_work.project_query {
            return;
        }
        self.find_work.project_query = false;
        self.settings.find_whole_word = whole_word;
        self.find_work.actions.clear();
        self.request_find(Some(FindTarget::First), cx);
        cx.notify();
    }

    pub fn set_find_regex(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.find_regex == enabled && !self.find_work.project_query {
            return;
        }
        self.find_work.project_query = false;
        self.find_regex = enabled;
        self.find_work.actions.clear();
        self.request_find(Some(FindTarget::First), cx);
        cx.notify();
    }

    fn find_pattern(&self) -> Result<UserRegex, UserRegexError> {
        let mut cache = self.find_pattern_cache.borrow_mut();
        if let Some(cached) = cache.as_ref()
            && cached.query == self.find_query
            && cached.case_sensitive == self.settings.find_case_sensitive
            && cached.whole_word == self.settings.find_whole_word
        {
            return cached.pattern.clone();
        }
        let pattern = UserRegex::compile(
            &self.find_query,
            UserRegexOptions {
                case_insensitive: !self.settings.find_case_sensitive,
                multi_line: true,
                whole_word: self.settings.find_whole_word,
                allow_advanced: true,
            },
            RegexProfile::EditorSearch,
        );
        *cache = Some(FindPatternCache {
            query: self.find_query.clone(),
            case_sensitive: self.settings.find_case_sensitive,
            whole_word: self.settings.find_whole_word,
            pattern: pattern.clone(),
        });
        pattern
    }

    pub fn select_next_find_match(&mut self, cx: &mut Context<Self>) {
        if self.find_work.pending {
            self.find_work.actions.push_back(FindAction::Next);
            return;
        }
        if self.find_matches.is_empty() {
            return;
        }
        let next = self
            .active_find_index
            .map(|index| (index + 1) % self.find_matches.len())
            .unwrap_or(0);
        self.active_find_index = Some(next);
        self.select_active_find_match();
        cx.notify();
    }

    pub fn select_previous_find_match(&mut self, cx: &mut Context<Self>) {
        if self.find_work.pending {
            self.find_work.actions.push_back(FindAction::Previous);
            return;
        }
        if self.find_matches.is_empty() {
            return;
        }
        let previous = self
            .active_find_index
            .map(|index| {
                if index == 0 {
                    self.find_matches.len() - 1
                } else {
                    index - 1
                }
            })
            .unwrap_or(0);
        self.active_find_index = Some(previous);
        self.select_active_find_match();
        cx.notify();
    }

    pub fn replace_current_find_match(
        &mut self,
        replacement: impl Into<String>,
        cx: &mut Context<Self>,
    ) {
        if self.read_only {
            return;
        }
        let replacement = replacement.into();
        if self.find_work.pending {
            self.find_work
                .actions
                .push_back(FindAction::Replace(replacement));
            return;
        }
        let Some(hit) = self.active_find_match() else {
            return;
        };
        let mut replacement = replacement;
        if self.find_uses_regex() {
            let Ok(pattern) = self.find_pattern() else {
                return;
            };
            let Some(pattern) = pattern.as_linear() else {
                self.start_regex_replacement(pattern, Some(hit.range), replacement, cx);
                return;
            };
            let expanded = self.buffer.with_temporary_text(|text| {
                let captures = pattern.captures_at(text, hit.range.start.0)?;
                let matched = captures.get(0)?;
                if matched.start() != hit.range.start.0 || matched.end() != hit.range.end.0 {
                    return None;
                }
                let mut expanded = String::new();
                captures.expand(&replacement, &mut expanded);
                Some(expanded)
            });
            let Some(expanded) = expanded else {
                return;
            };
            replacement = expanded;
        }
        self.replace_range_with_caret(hit.range, replacement, cx);
    }

    pub fn replace_all_find_matches(
        &mut self,
        replacement: impl Into<String>,
        cx: &mut Context<Self>,
    ) {
        if self.read_only || self.find_query.is_empty() {
            return;
        }
        let replacement = replacement.into();
        if self.find_work.pending {
            self.find_work
                .actions
                .push_back(FindAction::ReplaceAll(replacement));
            return;
        }
        let transaction = if self.find_uses_regex() {
            let Ok(pattern) = self.find_pattern() else {
                return;
            };
            if pattern.is_advanced() || self.buffer.len() > INLINE_SEARCH_BYTES {
                self.start_regex_replacement(pattern, None, replacement, cx);
                return;
            }
            self.buffer.with_temporary_text(|text| {
                linear_regex_edits(text, pattern.as_linear().unwrap(), &replacement, || false)
                    .unwrap()
            })
        } else {
            oxideterm_editor_core::literal_replacements(
                self.find_matches.iter(),
                replacement.into(),
            )
        };
        self.apply_replacements(transaction, cx);
    }

    fn start_regex_replacement(
        &mut self,
        pattern: UserRegex,
        current: Option<TextRange>,
        replacement: String,
        cx: &mut Context<Self>,
    ) {
        if self.find_work.replacing.is_some() {
            return;
        }
        let snapshot = self.buffer.shared_snapshot();
        let version = self.buffer.version();
        let token = self.find_work.generation.clone();
        let generation = token.load(Ordering::Acquire);
        let worker = cx.background_executor().spawn(async move {
            if let Some(linear) = pattern.as_linear() {
                return snapshot.with_text(|text| {
                    linear_regex_edits(text, linear, &replacement, || {
                        token.load(Ordering::Acquire) != generation
                    })
                    .map(RegexReplacement::All)
                    .ok_or(UserRegexError::Cancelled)
                });
            }
            if snapshot.len() > pattern.profile().max_haystack_bytes() {
                return Err(UserRegexError::InputTooLarge);
            }
            let mut budget =
                MatchBudget::with_generation(RegexProfile::EditorSearch, token, generation);
            snapshot.with_text(|text| {
                let Some(range) = current else {
                    return regex_edits(text, &pattern, &replacement, &mut budget)
                        .map(RegexReplacement::All);
                };
                // Keep the prefix for lookbehind. captures_at may find a later
                // occurrence, which must never replace the selected range.
                let captures = pattern
                    .captures_at(text, range.start.0, &mut budget)?
                    .filter(|caps| caps.full_match() == Some(range.start.0..range.end.0))
                    .ok_or(UserRegexError::Cancelled)?;
                let expanded =
                    expand_advanced_replacement(&pattern, text, &captures, &replacement)?;
                Ok(RegexReplacement::Current(range, expanded))
            })
        });
        self.find_work.replacing = Some(cx.spawn(async move |weak, cx| {
            let result = worker.await;
            let _ = weak.update(cx, |this, cx| {
                if this.find_work.generation.load(Ordering::Acquire) != generation {
                    return;
                }
                this.find_work.replacing = None;
                if this.buffer.version() != version || this.read_only {
                    return;
                }
                match result {
                    Ok(RegexReplacement::Current(range, text)) => {
                        if this
                            .active_find_match()
                            .is_some_and(|hit| hit.range == range)
                        {
                            this.replace_range_with_caret(range, text, cx);
                        }
                    }
                    Ok(RegexReplacement::All(edits)) => this.apply_replacements(edits, cx),
                    Err(UserRegexError::Cancelled) => {}
                    Err(_) => {
                        this.find_regex_error = true;
                        cx.notify();
                    }
                }
            });
        }));
    }

    fn apply_replacements(&mut self, transaction: EditTransaction, cx: &mut Context<Self>) {
        if transaction.is_empty() {
            return;
        }
        let folds = self.shifted_folds(transaction.edits());
        let before = self.selections_primary_first().collect();
        if self
            .buffer
            .apply_transaction_with_selections(
                transaction,
                Some((before, vec![Selection::caret(BufferOffset::ZERO)])),
            )
            .is_ok()
        {
            self.cursor
                .set_selection(Selection::caret(BufferOffset::ZERO));
            self.secondary_cursors.clear();
            self.marked_text = None;
            self.save_status = super::EditorSaveStatus::Dirty;
            // Replace-all can touch many ranges, so rebuild tree-sitter state
            // instead of pretending a single incremental edit exists.
            self.request_syntax(None, true, cx);
            self.restore_folds(folds);
            self.refresh_find_matches(cx);
            if self.render_cache_active {
                self.viewport
                    .clamp(self.document_row_count(), self.metrics.line_height);
            }
            cx.notify();
        }
    }

    pub(super) fn refresh_find_matches(&mut self, cx: &mut Context<Self>) {
        self.request_find(None, cx);
    }

    fn request_find(&mut self, target: Option<FindTarget>, cx: &mut Context<Self>) {
        self.find_work.anchor = None;
        self.find_work.painted.get_mut().clear();
        self.start_find_request(target, cx);
    }

    pub(super) fn refresh_find_after_edit(
        &mut self,
        edits: &[(TextRange, usize)],
        cx: &mut Context<Self>,
    ) {
        let options = self.find_options();
        if let Some(start) = self
            .find_work
            .anchor
            .or_else(|| self.active_find_match().map(|hit| hit.range.start.0))
        {
            let mut position = start;
            for &(range, inserted) in edits {
                if range.end.0 <= start {
                    position = position - range.len() + inserted;
                } else if range.start.0 <= start {
                    position -= start - range.start.0;
                    break;
                } else {
                    break;
                }
            }
            self.find_work.anchor = Some(position);
        }
        if !self.find_work.pending
            && !self.find_uses_regex()
            && let [(edit, inserted)] = edits
            && self.find_matches.update_literal(
                &self.buffer,
                &self.find_query,
                options,
                *edit,
                *inserted,
            )
        {
            self.find_work.painted.get_mut().clear();
            self.restore_find_anchor();
            return;
        }
        let boundary_sensitive = self.find_uses_regex() || self.find_options().whole_word;
        let painted = self.find_work.painted.get_mut();
        if boundary_sensitive {
            painted.retain(|range| {
                // A neighboring edit can change a word boundary or an anchor.
                let next = edits.partition_point(|(edit, _)| edit.end.0 < range.start);
                edits
                    .get(next)
                    .is_none_or(|(edit, _)| edit.start.0 > range.end)
            });
        }
        painted.retain_mut(super::rebase_painted_ranges(edits));
        self.start_find_request(None, cx);
    }

    pub(super) fn cache_visible_find_matches(&self) -> bool {
        !self.find_work.pending
            && !self.find_matches.is_empty()
            && self.buffer.len() > INLINE_SEARCH_BYTES
    }

    fn start_find_request(&mut self, target: Option<FindTarget>, cx: &mut Context<Self>) {
        self.find_work.replacing = None;
        self.find_work.selection_target = target;
        self.find_work.generation.fetch_add(1, Ordering::AcqRel);
        self.find_regex_error = false;
        self.find_matches = FindMatches::default();
        self.find_work.pending = !self.find_query.is_empty();
        if self.find_query.is_empty() {
            self.find_pattern_cache.borrow_mut().take();
            self.active_find_index = None;
            self.find_work.selection_target = None;
            self.find_work.reveal_pending = false;
            self.find_work.actions.clear();
            return;
        }
        if self.buffer.len() <= INLINE_SEARCH_BYTES || self.find_work.task.is_none() {
            self.start_find(cx);
        }
    }

    fn start_find(&mut self, cx: &mut Context<Self>) {
        let pattern = if self.find_uses_regex() {
            match self.find_pattern() {
                Ok(pattern) => Some(pattern),
                Err(_) => {
                    self.publish_find_error(cx);
                    return;
                }
            }
        } else {
            None
        };
        let advanced = pattern.as_ref().is_some_and(UserRegex::is_advanced);
        if advanced && self.find_work.task.is_some() {
            // The obsolete worker will start the latest generation on completion.
            return;
        }
        let snapshot = self.buffer.shared_snapshot();
        let options = self.find_options();
        if !advanced && snapshot.len() <= INLINE_SEARCH_BYTES {
            let matches = search_snapshot(
                &snapshot,
                &self.find_query,
                options,
                pattern.as_ref().and_then(UserRegex::as_linear),
                || false,
            )
            .unwrap();
            self.publish_find(matches, cx);
            return;
        }
        let query = self.find_query.clone();
        let token = self.find_work.generation.clone();
        let generation = token.load(Ordering::Acquire);
        let version = self.buffer.version();
        let background = cx.background_executor().spawn(async move {
            if let Some(pattern) = pattern.as_ref().filter(|p| p.is_advanced()) {
                let mut budget =
                    MatchBudget::with_generation(RegexProfile::EditorSearch, token, generation);
                return advanced_find(&snapshot, pattern, &mut budget);
            }
            search_snapshot(
                &snapshot,
                &query,
                options,
                pattern.as_ref().and_then(UserRegex::as_linear),
                || token.load(Ordering::Acquire) != generation,
            )
            .ok_or(UserRegexError::Cancelled)
        });
        self.find_work.task = Some(cx.spawn(async move |weak, cx| {
            let result = background.await;
            let _ = weak.update(cx, |this, cx| {
                this.find_work.task = None;
                if !this.find_work.pending {
                    return;
                }
                if this.find_work.generation.load(Ordering::Acquire) != generation
                    || this.buffer.version() != version
                {
                    this.start_find(cx);
                } else {
                    match result {
                        Ok(matches) => this.publish_find(matches, cx),
                        Err(UserRegexError::Cancelled) => {}
                        Err(_) => this.publish_find_error(cx),
                    }
                }
            });
        }));
    }

    fn publish_find_error(&mut self, cx: &mut Context<Self>) {
        self.find_regex_error = true;
        // A queued replace-all must not retry a failed search.
        self.find_work.actions.clear();
        self.find_work.painted.get_mut().clear();
        self.publish_find(FindMatches::default(), cx);
    }

    fn restore_find_anchor(&mut self) {
        if let Some(start) = self.find_work.anchor.take() {
            let index = self
                .find_matches
                .partition_point(|hit| hit.range.start.0 < start);
            self.active_find_index = self
                .find_matches
                .len()
                .checked_sub(1)
                .map(|last| index.min(last));
        }
    }

    fn publish_find(&mut self, matches: FindMatches, cx: &mut Context<Self>) {
        self.find_matches = matches;
        self.find_work.pending = false;
        self.restore_find_anchor();
        if let Some(target) = self.find_work.selection_target.take() {
            self.active_find_index = match target {
                FindTarget::First => (!self.find_matches.is_empty()).then_some(0),
                FindTarget::Line(line) => {
                    let line_index = line.saturating_sub(1) as usize;
                    let index = self.buffer.line_start_offset(line_index).and_then(|start| {
                        let index = self
                            .find_matches
                            .partition_point(|hit| hit.range.start < start);
                        let hit = self.find_matches.get(index)?;
                        (hit.range.start <= self.buffer.line_end_offset(line_index)?)
                            .then_some(index)
                    });
                    if index.is_none() {
                        self.reveal_line_column(line, 1, cx);
                    }
                    index
                }
            };
            self.select_active_find_match();
        }
        if self
            .active_find_index
            .is_some_and(|index| index >= self.find_matches.len())
        {
            self.active_find_index = self.find_matches.len().checked_sub(1);
        }
        for action in std::mem::take(&mut self.find_work.actions) {
            match action {
                FindAction::At(offset) => {
                    let i = self
                        .find_matches
                        .partition_point(|hit| hit.range.start < offset);
                    if self
                        .find_matches
                        .get(i)
                        .is_some_and(|hit| hit.range.start == offset)
                    {
                        self.active_find_index = Some(i);
                        self.select_active_find_match();
                    }
                }
                FindAction::Next => self.select_next_find_match(cx),
                FindAction::Previous => self.select_previous_find_match(cx),
                FindAction::AddCursor => self.add_next_find_match_as_cursor(cx),
                FindAction::Replace(text) => self.replace_current_find_match(text, cx),
                FindAction::ReplaceAll(text) => self.replace_all_find_matches(text, cx),
            }
        }
        cx.notify();
    }

    pub(super) fn active_find_match(&self) -> Option<oxideterm_editor_core::FindMatch> {
        self.active_find_index
            .and_then(|index| self.find_matches.get(index))
    }

    pub(super) fn select_current_word_for_find(&mut self, cx: &mut Context<Self>) {
        let selection = self.cursor.selection();
        let range = if selection.is_caret() {
            self.buffer.word_selection(selection.head)
        } else {
            selection.range()
        };
        let query = self.buffer.slice(range).unwrap_or_default();
        if !query.is_empty() {
            if selection.is_caret() {
                self.cursor
                    .set_selection(Selection::new(range.start, range.end));
            }
            self.find_work.project_query = false;
            self.find_regex = false;
            self.find_query = query;
            self.sync_search_input(cx);
            self.active_find_index = None;
            self.find_work.actions.clear();
            self.request_find(None, cx);
            cx.notify();
        }
    }

    pub(super) fn add_next_find_match_as_cursor(&mut self, cx: &mut Context<Self>) {
        let primary = self.cursor.selection();
        if primary.is_caret() {
            self.select_current_word_for_find(cx);
            return;
        }
        if self.find_uses_regex()
            || self
                .buffer
                .slice(primary.range())
                .is_ok_and(|text| text != self.find_query)
        {
            self.select_current_word_for_find(cx);
        }
        if self.find_work.pending {
            self.find_work.selection_target = None;
            self.find_work.actions.push_back(FindAction::AddCursor);
            return;
        }
        if self.find_matches.is_empty() {
            return;
        }
        let from = self
            .active_find_match()
            .filter(|hit| {
                self.secondary_cursors
                    .iter()
                    .any(|cursor| cursor.selection().range() == hit.range)
            })
            .map_or(primary.range().end, |hit| hit.range.end);
        let first = self
            .find_matches
            .partition_point(|hit| hit.range.start < from);
        let selected = self.active_selections();
        let Some(index) = (first..self.find_matches.len())
            .chain(0..first)
            .find(|index| {
                let hit = self.find_matches.get(*index).unwrap();
                let i =
                    selected.partition_point(|selection| selection.range().end <= hit.range.start);
                selected
                    .get(i)
                    .is_none_or(|selection| selection.range().start >= hit.range.end)
            })
        else {
            return;
        };
        self.active_find_index = Some(index);
        let hit = self.find_matches.get(index).unwrap();
        self.secondary_cursors
            .push(Selection::new(hit.range.start, hit.range.end).into());
        self.find_work.horizontal_reveal = Some(hit.range.end);
        self.reveal_find_match(hit);
        cx.notify();
    }

    fn select_active_find_match(&mut self) {
        let Some(hit) = self.active_find_match() else {
            return;
        };
        self.cursor
            .set_selection(Selection::new(hit.range.start, hit.range.end));
        self.secondary_cursors.clear();
        self.reveal_find_match(hit);
    }

    fn reveal_find_match(&mut self, hit: FindMatch) {
        if !self.render_cache_active {
            self.find_work.reveal_pending = true;
            return;
        }
        self.find_work.reveal_pending = false;
        if let Ok(position) = self.buffer.offset_to_line_col(hit.range.start) {
            self.unfold_line_if_hidden(position.line);
            let text = self.buffer.line_text(position.line).unwrap_or_default();
            let column = super::coords::visual_column_for_byte_column(&text, position.column);
            if let Some((index, _, _)) = super::wrap::display_row_for_visual_column(
                &self.display_rows(),
                position.line,
                column,
            ) {
                self.reveal_display_row(index);
            }
        }
    }

    pub(super) fn reveal_pending_find_match(&mut self) {
        if std::mem::take(&mut self.find_work.reveal_pending)
            && let Some(hit) = self.active_find_match()
        {
            self.reveal_find_match(hit);
        }
    }

    pub(super) fn find_uses_regex(&self) -> bool {
        !self.find_work.project_query && self.find_regex
    }

    pub(super) fn find_options(&self) -> FindOptions {
        if self.find_work.project_query {
            return FindOptions::default();
        }
        FindOptions {
            case_sensitive: self.settings.find_case_sensitive,
            whole_word: self.settings.find_whole_word,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::AppContext;

    #[cfg(not(target_family = "wasm"))]
    #[gpui::test]
    fn advanced_replacements_keep_lookbehind_and_expand_backreferences(
        cx: &mut gpui::TestAppContext,
    ) {
        let source = "red red id=red red id=red blue id=tan tan";
        let editor =
            cx.new(|cx| TextEditorView::new(source, &oxideterm_theme::default_tokens(), cx));
        editor.update(cx, |editor, cx| {
            editor.set_find_regex(true, cx);
            editor.set_find_query(r"(?<=id=)(?P<name>[a-z]+) (?P=name)", cx);
            assert!(editor.find_work.pending);
        });
        cx.run_until_parked();
        editor.update(cx, |editor, cx| {
            assert_eq!(editor.active_find_position(), Some((1, 2)));
            assert_eq!(
                editor.cursor.selection().range(),
                TextRange::new(BufferOffset(11), BufferOffset(18))
            );
            editor.replace_current_find_match("$1/${name}", cx);
            assert_eq!(editor.buffer.text(), source);
        });
        cx.run_until_parked();
        editor.update(cx, |editor, cx| {
            let after_current = "red red id=red/red id=red blue id=tan tan";
            assert_eq!(editor.buffer.text(), after_current);
            editor.replace_all_find_matches("$1/${name}", cx);
            assert_eq!(editor.buffer.text(), after_current);
        });
        cx.run_until_parked();
        editor.read_with(cx, |editor, _| {
            assert_eq!(
                editor.buffer.text(),
                "red red id=red/red id=red blue id=tan/tan"
            );
            assert!(editor.find_matches.is_empty());
            assert!(!editor.find_regex_error);
        });
    }

    #[cfg(not(target_family = "wasm"))]
    #[gpui::test]
    fn backtrack_limit_aborts_replace_all_after_an_earlier_match(cx: &mut gpui::TestAppContext) {
        let source = format!("abc\n{}\nabc", "ab".repeat(28));
        let editor = cx
            .new(|cx| TextEditorView::new(source.clone(), &oxideterm_theme::default_tokens(), cx));
        editor.update(cx, |editor, cx| {
            editor.set_find_regex(true, cx);
            editor.set_find_query(r"(?i)(a|b|ab)*(?>c)", cx);
        });
        cx.run_until_parked();
        let pattern = editor.read_with(cx, |editor, _| {
            assert!(editor.find_regex_error);
            assert!(editor.find_matches.is_empty());
            editor.find_pattern().unwrap()
        });
        let mut budget = MatchBudget::for_profile(RegexProfile::EditorSearch);
        assert_eq!(pattern.find_at(&source, 0, &mut budget), Ok(Some(0..3)));
        assert_eq!(
            regex_edits(&source, &pattern, "changed", &mut budget),
            Err(UserRegexError::BacktrackLimit)
        );
        editor.update(cx, |editor, cx| {
            editor.replace_all_find_matches("changed", cx);
        });
        cx.run_until_parked();
        editor.read_with(cx, |editor, _| {
            assert_eq!(editor.buffer.text(), source);
            assert!(editor.find_regex_error);
        });
    }

    #[gpui::test]
    fn add_next_literal_match_reveals_folded_text_from_the_body_selection(
        cx: &mut gpui::TestAppContext,
    ) {
        let source = format!(
            "// .\n// .\nfn f() {{\n\n\n\n\n\n    // {}.\n}}\n",
            "x".repeat(100)
        );
        let last = source.rfind('.').unwrap();
        let (editor, cx) = cx.add_window_view(|_, cx| {
            crate::grammar_fixture::install_rust(cx);
            let mut editor = TextEditorView::new(source, &oxideterm_theme::default_tokens(), cx);
            editor.settings.soft_wrap = false;
            editor.set_language(Some(oxideterm_editor_syntax::LanguageId::Rust), cx);
            editor
        });
        cx.simulate_resize(gpui::size(gpui::px(360.0), gpui::px(100.0)));
        cx.run_until_parked();
        for regex in [false, true] {
            editor.update(cx, |editor, cx| {
                editor.set_find_regex(regex, cx);
                editor.set_find_query(".", cx);
                editor.select_previous_find_match(cx);
                assert!(editor.toggle_fold_at_line(2, cx));
                editor.viewport.scroll_x_px = 0.0;
                editor.viewport.scroll_y_px = 0.0;
                editor
                    .cursor
                    .set_selection(Selection::new(BufferOffset(9), BufferOffset(8)));
                editor.add_next_find_match_as_cursor(cx);
            });
            cx.update(|window, app| {
                window.draw(app).clear(app);
                editor.update(app, |editor, _| {
                    assert_eq!(
                        editor.cursor.selection(),
                        Selection::new(BufferOffset(9), BufferOffset(8))
                    );
                    let expected = Selection::new(BufferOffset(last), BufferOffset(last + 1));
                    assert_eq!(
                        editor
                            .selections_primary_first()
                            .skip(1)
                            .collect::<Vec<_>>(),
                        [expected]
                    );
                    let line = editor
                        .buffer
                        .offset_to_line_col(expected.head)
                        .unwrap()
                        .line;
                    assert!(editor.folded_range_containing_line(line).is_none());
                    let bounds = editor.content_bounds.unwrap();
                    let caret = editor.bounds_for_byte_offset(expected.head, bounds, window);
                    assert!(caret.left() >= bounds.left() && caret.right() <= bounds.right());
                    assert!(caret.top() >= bounds.top() && caret.bottom() <= bounds.bottom());
                });
            });
        }
    }

    #[gpui::test]
    fn literal_replacement_tracks_shifted_targets_and_skips_overlapping_hits(
        cx: &mut gpui::TestAppContext,
    ) {
        let editor = cx
            .new(|cx| TextEditorView::new("hit hit aaaaa", &oxideterm_theme::default_tokens(), cx));
        editor.update(cx, |editor, cx| {
            editor.set_find_query("hit", cx);
            editor.select_next_find_match(cx);
            editor.replace_range_with_caret(TextRange::caret(BufferOffset::ZERO), "hit ", cx);
            assert_eq!(editor.active_find_position(), Some((3, 3)));
            editor.replace_current_find_match("done", cx);
            assert_eq!(editor.buffer.text(), "hit hit done aaaaa");
            editor.set_find_query("aaa", cx);
            assert_eq!(editor.active_find_position(), Some((1, 3)));
            editor.replace_all_find_matches("X", cx);
            assert_eq!(editor.buffer.text(), "hit hit done Xaa");
            editor.undo(cx);
            assert_eq!(editor.buffer.text(), "hit hit done aaaaa");
        });
    }

    #[gpui::test]
    fn pending_search_uses_latest_query_and_version_before_navigation_or_replacement(
        cx: &mut gpui::TestAppContext,
    ) {
        let source = format!("hit\n{}hit", "x\n".repeat(35_000));
        let editor =
            cx.new(|cx| TextEditorView::new(source, &oxideterm_theme::default_tokens(), cx));
        editor.update(cx, |editor, cx| {
            editor.set_find_query("x", cx);
            editor.set_find_query_at_line("hit", 35_002, cx);
            assert!(editor.find_work.pending);
            editor.select_next_find_match(cx);
            editor.set_render_cache_active(false, cx);
        });
        cx.run_until_parked();
        editor.update(cx, |editor, cx| {
            assert_eq!(editor.active_find_position(), Some((1, 2)));
            assert!(editor.display_rows_cache.borrow().is_none());
            editor.select_next_find_match(cx);
            editor.set_render_cache_active(true, cx);
            assert_eq!(
                editor.cursor.selection().range(),
                TextRange::new(BufferOffset(70_004), BufferOffset(70_007))
            );
            editor.replace_range_with_caret(TextRange::caret(BufferOffset(0)), "z", cx);
            editor.replace_current_find_match("done", cx);
        });
        cx.run_until_parked();
        editor.update(cx, |editor, cx| {
            assert_eq!(editor.buffer.line_text(0).as_deref(), Some("zhit"));
            assert_eq!(editor.buffer.line_text(35_001).as_deref(), Some("done"));
            assert_eq!(
                editor
                    .find_matches
                    .iter()
                    .map(|hit| hit.range.start.0..hit.range.end.0)
                    .collect::<Vec<_>>(),
                [1..4]
            );
            editor.undo(cx);
            editor.set_find_regex(true, cx);
            editor.set_find_query("hit$", cx);
        });
        cx.run_until_parked();
        editor.update(cx, |editor, cx| {
            assert_eq!(
                editor
                    .find_matches
                    .iter()
                    .map(|hit| hit.range.start.0..hit.range.end.0)
                    .collect::<Vec<_>>(),
                [1..4, 70_005..70_008]
            );
            editor.replace_all_find_matches("stale", cx);
            editor.set_find_query("x", cx);
            editor.set_find_query("", cx);
        });
        cx.run_until_parked();
        editor.read_with(cx, |editor, _| {
            assert_eq!(editor.buffer.line_text(0).as_deref(), Some("zhit"));
            assert_eq!(editor.buffer.line_text(35_001).as_deref(), Some("hit"));
            assert!(!editor.find_work.pending);
            assert!(editor.find_matches.is_empty());
            assert_eq!(editor.active_find_position(), None);
        });
        editor.update(cx, |editor, cx| {
            editor.set_find_query("(hi)t$", cx);
            editor.replace_all_find_matches("${1}!", cx);
        });
        cx.run_until_parked();
        editor.read_with(cx, |editor, _| {
            assert_eq!(editor.buffer.line_text(0).as_deref(), Some("zhi!"));
            assert_eq!(editor.buffer.line_text(35_001).as_deref(), Some("hi!"));
        });
    }
}
