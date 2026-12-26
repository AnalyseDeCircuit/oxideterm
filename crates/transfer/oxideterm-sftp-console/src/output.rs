// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use oxideterm_sftp::TransferProgress;
use std::time::{Duration, Instant};

pub(crate) const CLEAR: &str = "\x1b[2J\x1b[H";
pub(crate) const ERASE: &str = "\r\x1b[2K";

pub(crate) fn safe(text: &str) -> String {
    let mut result = String::new();
    for c in text.chars() {
        if c.is_control() || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}') {
            result.extend(c.escape_default());
        } else {
            result.push(c);
        }
    }
    result
}

pub(crate) fn line(text: &str) -> String {
    format!("{}\r\n", safe(text))
}

pub(crate) fn size(bytes: u64, human: bool) -> String {
    if !human || bytes < 1024 {
        return bytes.to_string();
    }
    let mut value = bytes as f64;
    for unit in ["KiB", "MiB", "GiB", "TiB", "PiB", "EiB"] {
        value /= 1024.;
        if value < 1024. {
            return format!("{value:.1}{unit}");
        }
    }
    bytes.to_string()
}

#[derive(Default)]
pub(crate) struct Progress {
    last: Option<Instant>,
    text: String,
    percent: usize,
}

impl Progress {
    pub fn update(&mut self, p: &TransferProgress, cols: u16) -> Option<String> {
        self.percent = ((p.transferred_bytes as u128 * 100) / u128::from(p.total_bytes.max(1)))
            .min(100) as usize;
        self.text = format!(
            "{} / {}  {}/s",
            size(p.transferred_bytes, true),
            size(p.total_bytes, true),
            size(p.speed, true)
        );
        if self
            .last
            .is_some_and(|t| t.elapsed() < Duration::from_millis(100))
        {
            return None;
        }
        self.last = Some(Instant::now());
        Some(self.draw(cols))
    }
    pub fn draw(&self, cols: u16) -> String {
        let width = usize::from(cols).saturating_sub(1);
        let mut label = format!("{:3}%", self.percent);
        if width >= self.text.len() + label.len() + 12 {
            label.push(' ');
            label.push_str(&self.text);
        }
        let room = width.saturating_sub(label.len() + 3).min(48);
        if room >= 5 {
            let filled = room * self.percent / 100;
            label = format!(
                "[{}{}] {label}",
                "=".repeat(filled),
                " ".repeat(room - filled)
            );
        }
        if width < 4 {
            label = format!("{}%", self.percent);
            if label.len() > width {
                label = ".".repeat(width);
            }
        }
        format!("{ERASE}{label}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn filenames_cannot_issue_terminal_commands() {
        assert_eq!(
            line("界\x1b]52;c;abc\x07\r\n\x1b[2J\u{9b}"),
            "界\\u{1b}]52;c;abc\\u{7}\\r\\n\\u{1b}[2J\\u{9b}\r\n"
        );
    }
}
