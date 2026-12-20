// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! UTF-16 editing shared by single-line and multiline text fields.
use gpui::Keystroke;
use oxideterm_editor_core::utf16::{
    control_k_delete_end, line_end_for_utf16_offset, line_ranges_utf16,
    line_start_for_utf16_offset, next_utf16_boundary, next_word_boundary, previous_utf16_boundary,
    previous_word_boundary, vertical_line_navigation_destination,
};
use std::{collections::VecDeque, ops::Range};
use zeroize::Zeroizing;

const READ_ONLY_TEXT_EM_WIDTH: f32 = 16.0;
const READ_ONLY_TEXT_LINE_HEIGHT_ESTIMATE: f32 = 28.0;
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InputSelection<T> {
    pub target: T,
    pub range: Range<usize>,
    pub reversed: bool,
}

impl<T> InputSelection<T> {
    /// Returns the moving edge that a text viewport must keep visible.
    pub fn active_offset(&self) -> usize {
        if self.reversed {
            self.range.start
        } else {
            self.range.end
        }
    }
}

pub fn selection_from_anchor<T>(target: T, anchor: usize, index: usize) -> InputSelection<T> {
    InputSelection {
        target,
        range: anchor.min(index)..anchor.max(index),
        reversed: index < anchor,
    }
}
pub fn selection_anchor<T>(selection: &InputSelection<T>) -> usize {
    if selection.reversed {
        selection.range.end
    } else {
        selection.range.start
    }
}

const MAX_EDITS: usize = 128;
const MAX_TEXT_BYTES: usize = 4 * 1024 * 1024;

pub struct InputSnapshot<T> {
    pub text: Zeroizing<String>,
    pub selection: InputSelection<T>,
}

struct InputEdit<T> {
    target: T,
    before: InputSnapshot<T>,
    after: InputSnapshot<T>,
}

impl<T> InputEdit<T> {
    fn bytes(&self) -> usize {
        self.before.text.len() + self.after.text.len()
    }
}

/// Window-owned, bounded history. Drafts may contain credentials even in plain inputs.
pub struct InputHistory<T> {
    undo: VecDeque<InputEdit<T>>,
    redo: VecDeque<InputEdit<T>>,
}

impl<T> Default for InputHistory<T> {
    fn default() -> Self {
        Self {
            undo: VecDeque::new(),
            redo: VecDeque::new(),
        }
    }
}
impl<T: Copy + Eq> InputHistory<T> {
    pub fn record(&mut self, before: InputSnapshot<T>, after: InputSnapshot<T>) {
        if before.text == after.text {
            return;
        }
        let target = before.selection.target;
        // A programmatic replacement starts a new history for this input only.
        if self
            .undo
            .iter()
            .rfind(|edit| edit.target == target)
            .is_some_and(|edit| edit.after.text != before.text)
        {
            self.clear(target);
        }
        self.redo.retain(|edit| edit.target != target);
        self.undo.push_back(InputEdit {
            target,
            before,
            after,
        });
        while self.undo.len() + self.redo.len() > MAX_EDITS
            || self
                .undo
                .iter()
                .chain(&self.redo)
                .map(InputEdit::bytes)
                .sum::<usize>()
                > MAX_TEXT_BYTES
        {
            if self.undo.pop_front().is_none() {
                self.redo.pop_front();
            }
        }
    }

    pub fn restore(&mut self, target: T, current: &str, redo: bool) -> Option<InputSnapshot<T>> {
        let source = if redo { &mut self.redo } else { &mut self.undo };
        let index = source.iter().rposition(|edit| edit.target == target)?;
        let edit = source.remove(index)?;
        let (expected, restored) = if redo {
            (&edit.before, &edit.after)
        } else {
            (&edit.after, &edit.before)
        };
        if expected.text.as_str() != current {
            self.clear(target);
            return None;
        }
        let snapshot = InputSnapshot {
            text: restored.text.clone(),
            selection: restored.selection.clone(),
        };
        if redo {
            self.undo.push_back(edit);
        } else {
            self.redo.push_back(edit);
        }
        Some(snapshot)
    }

    fn clear(&mut self, target: T) {
        self.clear_matching(|candidate| candidate == target);
    }

    pub fn clear_matching(&mut self, matches: impl Fn(T) -> bool) {
        self.undo.retain(|edit| !matches(edit.target));
        self.redo.retain(|edit| !matches(edit.target));
    }
}
pub fn navigation_destination<T>(
    text: &str,
    selection: &InputSelection<T>,
    keystroke: &Keystroke,
    is_multiline: bool,
) -> Option<usize> {
    let text_len = text.encode_utf16().count();
    let key = keystroke.key.as_str();
    let focus = selection.active_offset();
    let has_selection = selection.range.start < selection.range.end;
    let destination = match key {
        "a" if keystroke.modifiers.control => {
            if is_multiline {
                line_start_for_utf16_offset(text, focus)
            } else {
                0
            }
        }
        "e" if keystroke.modifiers.control => {
            if is_multiline {
                line_end_for_utf16_offset(text, focus)
            } else {
                text_len
            }
        }
        "b" if keystroke.modifiers.control => previous_utf16_boundary(text, focus),
        "f" if keystroke.modifiers.control => next_utf16_boundary(text, focus),
        "p" if keystroke.modifiers.control && is_multiline => {
            vertical_line_navigation_destination(text, focus, false)
        }
        "n" if keystroke.modifiers.control && is_multiline => {
            vertical_line_navigation_destination(text, focus, true)
        }
        "left" | "arrowleft" if keystroke.modifiers.platform && is_multiline => {
            line_start_for_utf16_offset(text, focus)
        }
        "right" | "arrowright" if keystroke.modifiers.platform && is_multiline => {
            line_end_for_utf16_offset(text, focus)
        }
        "left" | "arrowleft" if keystroke.modifiers.platform => 0,
        "right" | "arrowright" if keystroke.modifiers.platform => text_len,
        "left" | "arrowleft" if keystroke.modifiers.alt || keystroke.modifiers.control => {
            previous_word_boundary(text, focus)
        }
        "right" | "arrowright" if keystroke.modifiers.alt || keystroke.modifiers.control => {
            next_word_boundary(text, focus)
        }
        "left" | "arrowleft" if !keystroke.modifiers.shift && has_selection => {
            selection.range.start
        }
        "right" | "arrowright" if !keystroke.modifiers.shift && has_selection => {
            selection.range.end
        }
        "left" | "arrowleft" => previous_utf16_boundary(text, focus),
        "right" | "arrowright" => next_utf16_boundary(text, focus),
        "up" | "arrowup" if keystroke.modifiers.platform => 0,
        "down" | "arrowdown" if keystroke.modifiers.platform => text_len,
        "pageup" => 0,
        "pagedown" => text_len,
        "up" | "arrowup" if is_multiline => {
            vertical_line_navigation_destination(text, focus, false)
        }
        "down" | "arrowdown" if is_multiline => {
            vertical_line_navigation_destination(text, focus, true)
        }
        "up" | "arrowup" => 0,
        "down" | "arrowdown" => text_len,
        "home" if is_multiline => line_start_for_utf16_offset(text, focus),
        "end" if is_multiline => line_end_for_utf16_offset(text, focus),
        "home" => 0,
        "end" => text_len,
        _ => return None,
    };
    Some(destination.min(text_len))
}
pub fn delete_range(
    text: &str,
    caret: usize,
    keystroke: &Keystroke,
    is_multiline: bool,
) -> Option<Range<usize>> {
    let text_len = text.encode_utf16().count();
    match keystroke.key.as_str() {
        "backspace" if keystroke.modifiers.platform && is_multiline => {
            let line_start = line_start_for_utf16_offset(text, caret);
            Some(line_start..caret)
        }
        "delete" if keystroke.modifiers.platform && is_multiline => {
            let line_end = line_end_for_utf16_offset(text, caret);
            Some(caret..line_end)
        }
        "backspace" if keystroke.modifiers.platform && caret > 0 => Some(0..caret),
        "delete" if keystroke.modifiers.platform && caret < text_len => Some(caret..text_len),
        "h" if keystroke.modifiers.control && caret > 0 => {
            Some(previous_utf16_boundary(text, caret)..caret)
        }
        "d" if keystroke.modifiers.control && caret < text_len => {
            Some(caret..next_utf16_boundary(text, caret))
        }
        "k" if keystroke.modifiers.control && caret < text_len => {
            Some(caret..control_k_delete_end(text, caret))
        }
        "u" if keystroke.modifiers.control => Some(line_start_for_utf16_offset(text, caret)..caret),
        "backspace" if (keystroke.modifiers.alt || keystroke.modifiers.control) && caret > 0 => {
            Some(previous_word_boundary(text, caret)..caret)
        }
        "delete"
            if (keystroke.modifiers.alt || keystroke.modifiers.control) && caret < text_len =>
        {
            Some(caret..next_word_boundary(text, caret))
        }
        "backspace"
            if !keystroke.modifiers.platform && !keystroke.modifiers.control && caret > 0 =>
        {
            Some(previous_utf16_boundary(text, caret)..caret)
        }
        "delete"
            if !keystroke.modifiers.platform
                && !keystroke.modifiers.control
                && caret < text_len =>
        {
            Some(caret..next_utf16_boundary(text, caret))
        }
        "backspace" | "delete" => Some(caret..caret),
        "h" | "d" | "k" | "u" if keystroke.modifiers.control => Some(caret..caret),
        _ => None,
    }
}
pub fn soft_wrapped_line_ranges_utf16(
    value: &str,
    max_width_px: f32,
    bounds_height_px: f32,
) -> Vec<Range<usize>> {
    let hard_ranges = line_ranges_utf16(value);
    if value.is_empty() || max_width_px <= 1.0 {
        return hard_ranges;
    }

    let target_lines = (bounds_height_px / READ_ONLY_TEXT_LINE_HEIGHT_ESTIMATE)
        .round()
        .max(hard_ranges.len() as f32) as usize;
    let mut scale = 1.0;
    for _ in 0..8 {
        let lines = soft_wrapped_line_ranges_with_scale(value, max_width_px, scale);
        if lines.len() == target_lines || target_lines <= hard_ranges.len() {
            return lines;
        }
        if lines.len() < target_lines {
            scale *= 1.12;
        } else {
            scale *= 0.92;
        }
    }
    soft_wrapped_line_ranges_with_scale(value, max_width_px, scale)
}

fn soft_wrapped_line_ranges_with_scale(
    value: &str,
    max_width_px: f32,
    scale: f32,
) -> Vec<Range<usize>> {
    let mut lines = Vec::new();
    let mut line_start = 0usize;
    let mut line_width = 0.0f32;
    let mut offset = 0usize;
    let mut last_break: Option<(usize, f32)> = None;

    for ch in value.chars() {
        let char_len = ch.len_utf16();
        if ch == '\n' {
            lines.push(line_start..offset);
            offset += char_len;
            line_start = offset;
            line_width = 0.0;
            last_break = None;
            continue;
        }

        let char_width = estimated_read_only_char_width(ch) * scale;
        if line_width + char_width > max_width_px && offset > line_start {
            if let Some((break_offset, break_width)) = last_break.take()
                && break_offset > line_start
            {
                lines.push(line_start..break_offset);
                line_start = break_offset;
                line_width = (line_width - break_width).max(0.0);
            } else {
                lines.push(line_start..offset);
                line_start = offset;
                line_width = 0.0;
            }
        }

        line_width += char_width;
        offset += char_len;
        if ch.is_whitespace() || matches!(ch, '-' | '/' | '\\' | ',' | '.' | ';' | ':') {
            last_break = Some((offset, line_width));
        }
    }

    lines.push(line_start..offset);
    lines
}

fn estimated_read_only_char_width(ch: char) -> f32 {
    if ch == '\t' {
        READ_ONLY_TEXT_EM_WIDTH * 1.8
    } else if ch.is_whitespace() {
        READ_ONLY_TEXT_EM_WIDTH * 0.35
    } else if ch.is_ascii() {
        READ_ONLY_TEXT_EM_WIDTH * 0.58
    } else if ch.len_utf16() > 1 {
        READ_ONLY_TEXT_EM_WIDTH * 1.1
    } else {
        READ_ONLY_TEXT_EM_WIDTH
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot(
        target: &'static str,
        text: &str,
        range: std::ops::Range<usize>,
    ) -> InputSnapshot<&'static str> {
        InputSnapshot {
            text: Zeroizing::new(text.to_owned()),
            selection: InputSelection {
                target,
                range,
                reversed: true,
            },
        }
    }

    #[test]
    fn undo_redo_preserves_each_inputs_text_and_selection() {
        let first = "CommandPalette";
        let second = "KnowledgeSearch";
        let mut history = InputHistory::default();
        history.record(snapshot(first, "a🔒b", 1..3), snapshot(first, "a中b", 2..2));
        history.record(snapshot(second, "old", 0..3), snapshot(second, "new", 3..3));
        let restored = history.restore(first, "a中b", false).unwrap();
        assert_eq!(restored.text.as_str(), "a🔒b");
        assert_eq!(restored.selection, snapshot(first, "", 1..3).selection);
        assert_eq!(
            history.restore(second, "new", false).unwrap().text.as_str(),
            "old"
        );
        history.record(
            snapshot(second, "old", 3..3),
            snapshot(second, "other", 5..5),
        );
        assert!(history.restore(second, "other", true).is_none());
        assert_eq!(
            history.restore(first, "a🔒b", true).unwrap().text.as_str(),
            "a中b"
        );
        history.clear_matching(|target| target == first);
        assert!(history.restore(first, "a中b", false).is_none());
        assert_eq!(
            history
                .restore(second, "other", false)
                .unwrap()
                .text
                .as_str(),
            "old"
        );
    }

    #[test]
    fn changed_owner_value_and_oversized_edits_discard_stale_history() {
        let target = "CommandPalette";
        let mut history = InputHistory::default();
        history.record(snapshot(target, "", 0..0), snapshot(target, "query", 5..5));
        assert!(history.restore(target, "new dialog", false).is_none());
        assert!(history.restore(target, "query", false).is_none());
        let oversized = "x".repeat(MAX_TEXT_BYTES + 1);
        history.record(
            snapshot(target, "", 0..0),
            snapshot(target, &oversized, oversized.len()..oversized.len()),
        );
        assert!(history.restore(target, &oversized, false).is_none());
    }
}
