// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::collections::VecDeque;

use oxideterm_terminal::UnicodeWidthPolicy;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

#[derive(Debug, PartialEq)]
pub(crate) enum Action {
    Edit,
    Enter(String),
    Complete,
    Clear,
    Interrupt,
    Exit,
    None,
}

#[derive(Default)]
pub(crate) struct Editor {
    text: String,
    cursor: usize,
    utf8: Vec<u8>,
    escape: Vec<u8>,
    history: VecDeque<String>,
    history_index: Option<usize>,
    draft: String,
    cr: bool,
    discarding: bool,
}

impl Editor {
    pub fn prefix(&self) -> &str {
        &self.text[..self.cursor]
    }

    pub fn replace_prefix(&mut self, start: usize, value: &str) {
        if self.text.len() - (self.cursor - start) + value.len() > crate::MAX_INPUT_BYTES {
            self.reset();
            self.discarding = true;
            return;
        }
        self.text.replace_range(start..self.cursor, value);
        self.cursor = start + value.len();
        // Joining a combining sequence can move the boundary past the insertion.
        if self.cursor < self.text.len() {
            self.cursor = self
                .text
                .grapheme_indices(true)
                .map(|(i, _)| i)
                .find(|i| *i >= self.cursor)
                .unwrap_or(self.text.len());
        }
    }

    fn previous(&self) -> usize {
        self.prefix()
            .grapheme_indices(true)
            .next_back()
            .map_or(0, |(i, _)| i)
    }
    fn next(&self) -> usize {
        self.cursor
            + self.text[self.cursor..]
                .graphemes(true)
                .next()
                .map_or(0, str::len)
    }
    fn recall(&mut self, up: bool) {
        let len = self.history.len();
        if self.history_index.is_none() {
            self.draft = self.text.clone();
        }
        let i = self.history_index.unwrap_or(len);
        let i = if up {
            i.saturating_sub(1)
        } else {
            (i + 1).min(len)
        };
        self.history_index = (i < len).then_some(i);
        self.text = self.history.get(i).unwrap_or(&self.draft).clone();
        self.cursor = self.text.len();
    }
    fn delete(&mut self) {
        let end = self.next();
        self.text.drain(self.cursor..end);
    }
    fn reset(&mut self) -> String {
        self.cursor = 0;
        self.history_index = None;
        self.draft.clear();
        self.escape.clear();
        self.utf8.clear();
        std::mem::take(&mut self.text)
    }

    pub fn key(&mut self, b: u8) -> Action {
        let cr = std::mem::replace(&mut self.cr, b == 13);
        if b == 3 {
            self.discarding = false;
            self.reset();
            return Action::Interrupt;
        }
        if self.discarding {
            if matches!(b, 10 | 13) {
                self.discarding = false;
                return Action::Interrupt;
            }
            return Action::None;
        }
        if b == 27 {
            self.escape = vec![27];
            self.utf8.clear();
            return Action::None;
        }
        if !self.escape.is_empty() {
            self.escape.push(b);
            if self.escape.len() < 20
                && (self.escape == b"\x1b[" || self.escape == b"\x1bO" || (0x20..0x40).contains(&b))
            {
                return Action::None;
            }
            match &std::mem::take(&mut self.escape)[2..] {
                b"D" => self.cursor = self.previous(),
                b"C" => self.cursor = self.next(),
                b"H" | b"1~" | b"7~" => self.cursor = 0,
                b"F" | b"4~" | b"8~" => self.cursor = self.text.len(),
                b"A" => self.recall(true),
                b"B" => self.recall(false),
                b"3~" => self.delete(),
                _ => return Action::None,
            }
            return Action::Edit;
        }
        if b.is_ascii() {
            self.utf8.clear();
        }
        match b {
            1 => self.cursor = 0,
            5 => self.cursor = self.text.len(),
            4 if self.text.is_empty() => return Action::Exit,
            4 => self.delete(),
            8 | 127 => self.replace_prefix(self.previous(), ""),
            9 => return Action::Complete,
            10 if cr => return Action::None,
            10 | 13 => {
                let line = self.reset();
                if !line.trim().is_empty()
                    && !line.trim_start().starts_with('!')
                    && self.history.back() != Some(&line)
                {
                    if self.history.len() == 100 {
                        self.history.pop_front();
                    }
                    self.history.push_back(line.clone());
                }
                return Action::Enter(line);
            }
            11 => self.text.truncate(self.cursor),
            12 => return Action::Clear,
            21 => self.replace_prefix(0, ""),
            23 => {
                let end = self.prefix().trim_end();
                let start = end.trim_end_matches(|c: char| !c.is_whitespace()).len();
                self.replace_prefix(start, "");
            }
            0..=31 => return Action::None,
            _ => {
                self.utf8.push(b);
                let c = match std::str::from_utf8(&self.utf8) {
                    Ok(s) => s.chars().next().unwrap(),
                    Err(e) if e.error_len().is_none() => return Action::None,
                    Err(_) => {
                        self.utf8.clear();
                        return Action::None;
                    }
                };
                self.utf8.clear();
                if c.is_control() {
                    return Action::None;
                }
                self.replace_prefix(self.cursor, c.encode_utf8(&mut [0; 4]));
            }
        }
        Action::Edit
    }

    // Keep the cursor in a one-row viewport, even when a resize shrinks the grid.
    pub fn draw(&self, cols: u16, policy: UnicodeWidthPolicy) -> String {
        let width = |g: &str| {
            if policy == UnicodeWidthPolicy::Grapheme {
                g.width()
            } else {
                g.chars().filter_map(UnicodeWidthChar::width).sum()
            }
        };
        let mut left = usize::from(cols).saturating_sub(1);
        let prompt = if left >= 8 {
            "sftp> "
        } else if left >= 2 {
            ">"
        } else {
            ""
        };
        left -= prompt.len();
        let mut start = self.cursor;
        for g in self.prefix().graphemes(true).rev() {
            let n = width(g);
            if n > left {
                break;
            }
            start -= g.len();
            left -= n;
        }
        let mut end = self.cursor;
        let mut back = 0;
        for g in self.text[self.cursor..].graphemes(true) {
            let n = width(g);
            if n > left {
                break;
            }
            end += g.len();
            back += n;
            left -= n;
        }
        let mut line = format!("\r\x1b[2K{prompt}{}", &self.text[start..end]);
        if back > 0 {
            line.push_str(&format!("\x1b[{back}D"));
        }
        line
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn edit_split_utf8_and_whole_graphemes() {
        let mut e = Editor::default();
        for b in "界👩‍💻e\u{301}\x1b[D\x7f".bytes() {
            e.key(b);
        }
        assert_eq!(
            e.draw(20, UnicodeWidthPolicy::Grapheme),
            "\r\x1b[2Ksftp> 界e\u{301}\x1b[1D"
        );
        for b in b"\x1b[3~" {
            e.key(*b);
        }
        assert_eq!(e.key(13), Action::Enter("界".into()));
        for b in b"x\x1b[A" {
            e.key(*b);
        }
        assert_eq!(e.prefix(), "界");
        for b in b"\x1b[B" {
            e.key(*b);
        }
        assert_eq!(e.prefix(), "x");
    }
}
