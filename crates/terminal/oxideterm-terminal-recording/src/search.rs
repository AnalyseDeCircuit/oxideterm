use super::{AsciicastEvent, AsciicastEventKind, TerminalRecordingSearchResult};
use std::collections::VecDeque;

#[derive(Default)]
enum Escape {
    #[default]
    Text,
    Esc,
    Csi,
    String,
    StringEsc,
}

/// Match a stream of folded scalars while keeping the original text for display.
/// The timestamp is the event that completes the match, not its first fragment.
pub(super) struct Search {
    needle: Vec<char>,
    prefix: Vec<usize>,
    matched: usize,
    window: VecDeque<(char, bool)>,
    escape: Escape,
    space: bool,
    results: Vec<TerminalRecordingSearchResult>,
    tails: Vec<usize>,
}
impl Search {
    pub fn new(query: &str) -> Self {
        let needle: Vec<_> = query.trim().chars().flat_map(char::to_lowercase).collect();
        let mut prefix = vec![0; needle.len()];
        let mut n = 0;
        for i in 1..needle.len() {
            while n > 0 && needle[i] != needle[n] {
                n = prefix[n - 1];
            }
            if needle[n] == needle[i] {
                n += 1;
            }
            prefix[i] = n;
        }
        Self {
            needle,
            prefix,
            matched: 0,
            window: VecDeque::new(),
            escape: Escape::Text,
            space: true,
            results: Vec::new(),
            tails: Vec::new(),
        }
    }
    pub fn push(&mut self, event: &AsciicastEvent) -> bool {
        self.push_parts(event.at, event.kind, &event.data)
    }

    pub fn push_parts(&mut self, at: f64, kind: AsciicastEventKind, data: &str) -> bool {
        if self.needle.is_empty() {
            return false;
        }
        if kind != AsciicastEventKind::Output {
            return true;
        }
        use Escape::*;
        for c in data.chars() {
            self.escape = match (&self.escape, c) {
                (String | StringEsc, '\u{7}' | '\u{9c}' | '\u{18}' | '\u{1a}')
                | (StringEsc, '\\') => Text,
                (String | StringEsc, '\x1b') => StringEsc,
                (String | StringEsc, _) => String,
                (_, '\x1b') => Esc,
                (Esc, '[') | (_, '\u{9b}') => Csi,
                (Esc, ']' | 'P' | '_' | '^' | 'X')
                | (_, '\u{90}' | '\u{9d}' | '\u{9e}' | '\u{9f}' | '\u{98}') => String,
                (Esc, ' '..='/') => Esc,
                (Esc, _) | (Csi, '@'..='~' | '\x18' | '\x1a') => Text,
                (Csi, _) => Csi,
                (Text, _) => {
                    if c.is_whitespace() {
                        if !self.space {
                            self.accept(' ', at);
                        }
                        self.space = true;
                    } else if !c.is_control() {
                        self.space = false;
                        self.accept(c, at);
                    }
                    Text
                }
            };
            if self.results.len() == 50 && self.tails[49] == 0 {
                return false;
            }
        }
        true
    }
    fn accept(&mut self, c: char, at: f64) {
        for (result, left) in self.results.iter_mut().zip(&mut self.tails).rev() {
            if *left == 0 {
                break;
            }
            result.snippet.push(c);
            *left -= 1;
            if *left == 0 {
                result.snippet.push_str("...");
            }
        }
        if self.results.len() == 50 {
            return;
        }
        for (i, folded) in c.to_lowercase().enumerate() {
            self.window.push_back((c, i == 0));
            if self.window.len() > self.needle.len() + 24 {
                self.window.pop_front();
            }
            while self.matched > 0 && self.needle[self.matched] != folded {
                self.matched = self.prefix[self.matched - 1];
            }
            if self.needle[self.matched] == folded {
                self.matched += 1;
            }
            if self.matched == self.needle.len() {
                let mut snippet = std::string::String::new();
                if self.window.len() == self.needle.len() + 24 {
                    snippet.push_str("...");
                }
                for (j, &(ch, first)) in self.window.iter().enumerate() {
                    if j == 0 || first {
                        snippet.push(ch);
                    }
                }
                self.results
                    .push(TerminalRecordingSearchResult { at, snippet });
                self.tails.push(72);
                self.matched = self.prefix[self.matched - 1];
                if self.results.len() == 50 {
                    break;
                }
            }
        }
    }
    pub fn finish(mut self) -> Vec<TerminalRecordingSearchResult> {
        for hit in &mut self.results {
            hit.snippet.truncate(hit.snippet.trim_end().len());
        }
        self.results
    }
}
