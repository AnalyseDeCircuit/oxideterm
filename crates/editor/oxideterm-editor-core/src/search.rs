// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    BufferOffset, EditTransaction, FindMatches, TextBuffer, TextEdit, TextRange, TextSnapshot,
};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct FindOptions {
    pub case_sensitive: bool,
    pub whole_word: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FindMatch {
    pub range: TextRange,
}

pub fn find_all(source: &str, query: &str, options: FindOptions) -> Vec<FindMatch> {
    if query.is_empty() {
        return Vec::new();
    }

    let mut matches = Vec::new();
    scan_chunks(
        std::iter::once(source),
        source.len(),
        query,
        options,
        &|| false,
        &mut |hit| {
            matches.push(hit);
            true
        },
    );
    matches
}

impl TextBuffer {
    /// Search pieces with bounded overlap, including matches crossing edits or newlines.
    pub fn find_all(&self, query: &str, options: FindOptions) -> Vec<FindMatch> {
        let mut matches = Vec::new();
        scan_chunks(
            self.chunks(),
            self.len(),
            query,
            options,
            &|| false,
            &mut |hit| {
                matches.push(hit);
                true
            },
        );
        matches
    }
}

impl TextSnapshot {
    /// Cancellation returns no partial result, so obsolete searches cannot be published.
    pub fn find_all_controlled(
        &self,
        query: &str,
        options: FindOptions,
        cancelled: impl Fn() -> bool,
    ) -> Option<FindMatches> {
        let mut matches = FindMatches::default();
        scan_chunks(
            self.chunks(),
            self.len(),
            query,
            options,
            &cancelled,
            &mut |hit| {
                if cancelled() {
                    return false;
                }
                matches.push(hit);
                true
            },
        )
        .then_some(matches)
    }
}

fn scan_chunks<'a>(
    chunks: impl Iterator<Item = &'a str>,
    len: usize,
    query: &str,
    options: FindOptions,
    cancelled: &impl Fn() -> bool,
    emit: &mut impl FnMut(FindMatch) -> bool,
) -> bool {
    if query.is_empty() {
        return true;
    }
    if query.len() > len {
        return !cancelled();
    }
    // KMP carries a prefix length across pieces, including overlapping hits.
    // ASCII folding cannot change UTF-8 boundaries or byte offsets.
    let fold = |byte: u8| {
        if options.case_sensitive {
            byte
        } else {
            byte.to_ascii_lowercase()
        }
    };
    let pattern = query.as_bytes();
    let mut prefix = vec![0usize; pattern.len()];
    let mut matched = 0;
    for i in 1..pattern.len() {
        while matched > 0 && fold(pattern[i]) != fold(pattern[matched]) {
            matched = prefix[matched - 1];
        }
        if fold(pattern[i]) == fold(pattern[matched]) {
            matched += 1;
        }
        prefix[i] = matched;
    }
    let mut before = vec![
        false;
        if options.whole_word {
            pattern.len() + 1
        } else {
            0
        }
    ];
    let mut prev_word = false;
    let mut end = 0;
    let mut next_check = 0;
    matched = 0;
    let mut chars = chunks.flat_map(str::chars).peekable();
    while let Some(ch) = chars.next() {
        if end >= next_check {
            if cancelled() {
                return false;
            }
            next_check = end + 16384;
        }
        if options.whole_word {
            before[end % (pattern.len() + 1)] = prev_word;
            prev_word = is_word_char(ch);
        }
        for &byte in ch.encode_utf8(&mut [0; 4]).as_bytes() {
            end += 1;
            while matched > 0 && fold(byte) != fold(pattern[matched]) {
                matched = prefix[matched - 1];
            }
            if fold(byte) == fold(pattern[matched]) {
                matched += 1;
            }
            if matched == pattern.len() {
                let start = end - matched;
                if (!options.whole_word
                    || (!before[start % (pattern.len() + 1)]
                        && !chars.peek().copied().is_some_and(is_word_char)))
                    && !emit(FindMatch {
                        range: TextRange::new(BufferOffset(start), BufferOffset(end)),
                    })
                {
                    return false;
                }
                matched = prefix[matched - 1];
            }
        }
    }
    !cancelled()
}

pub fn literal_replacements(
    matches: impl Iterator<Item = FindMatch>,
    replacement: crate::SharedText,
) -> EditTransaction {
    let mut end = BufferOffset::ZERO;
    EditTransaction::new(
        matches
            .filter_map(|hit| {
                if hit.range.start < end {
                    return None;
                }
                end = hit.range.end;
                Some(TextEdit::with_shared_text(hit.range, replacement.clone()))
            })
            .collect(),
    )
}

pub fn replace_all_transaction(
    source: &str,
    query: &str,
    replacement: &str,
    options: FindOptions,
) -> EditTransaction {
    literal_replacements(
        find_all(source, query, options).into_iter(),
        replacement.into(),
    )
}

fn is_word_char(ch: char) -> bool {
    ch == '_' || ch.is_alphanumeric()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_returns_exact_original_ranges_for_case_and_word_options() {
        for (source, query, case_sensitive, whole_word, ranges) in [
            ("Alpha alpha alp", "ALPHA", false, false, vec![0..5, 6..11]),
            (
                "one stone one_two one",
                "one",
                true,
                true,
                vec![0..3, 18..21],
            ),
            ("İstanbul alpha", "ALPHA", false, true, vec![10..15]),
            ("aaaaa", "aaa", true, false, vec![0..3, 1..4, 2..5]),
            ("你\n好 你\n好", "你\n好", true, false, vec![0..7, 8..15]),
        ] {
            let options = FindOptions {
                case_sensitive,
                whole_word,
            };
            // Force a piece boundary inside the first word without changing the
            // final source, so the buffer path cannot rely on contiguous storage.
            let mut buffer = TextBuffer::new(source);
            let first = source.chars().next().unwrap().len_utf8();
            buffer
                .replace_selection(
                    crate::Selection::new(BufferOffset(0), BufferOffset(first)),
                    &source[..first],
                )
                .unwrap();
            for hits in [
                find_all(source, query, options),
                buffer.find_all(query, options),
                buffer
                    .shared_snapshot()
                    .find_all_controlled(query, options, || false)
                    .unwrap()
                    .iter()
                    .collect(),
            ] {
                assert_eq!(
                    hits.into_iter()
                        .map(|hit| hit.range.as_range())
                        .collect::<Vec<_>>(),
                    ranges,
                    "{source}"
                );
            }
        }
    }

    #[test]
    fn streaming_search_keeps_chunk_boundary_context_and_long_queries() {
        let padding = 64 * 1024 - 2;
        let source = format!("{}你abc\nDEF🙂 abc\nDEF ", " ".repeat(padding));
        let buffer = TextBuffer::new(source);
        let options = FindOptions {
            case_sensitive: false,
            whole_word: true,
        };
        // The first candidate is excluded by its Unicode left neighbour.
        assert_eq!(
            buffer
                .find_all("ABC\nDEF", options)
                .into_iter()
                .map(|hit| hit.range.as_range())
                .collect::<Vec<_>>(),
            [padding + 15..padding + 22]
        );
        let query = format!("{}🙂", "q".repeat(70 * 1024));
        let mut buffer = TextBuffer::new(format!(".{query}."));
        buffer
            .replace_selection(crate::Selection::caret(BufferOffset(20)), "z")
            .unwrap();
        buffer.undo().unwrap();
        assert_eq!(
            buffer
                .find_all(&query, FindOptions::default())
                .into_iter()
                .map(|hit| hit.range.as_range())
                .collect::<Vec<_>>(),
            [1..1 + query.len()]
        );
    }

    #[test]
    fn cancelled_snapshot_search_discards_partial_results() {
        let buffer = TextBuffer::new("word ".repeat(30_000));
        let checkpoints = std::cell::Cell::new(0);
        let result =
            buffer
                .shared_snapshot()
                .find_all_controlled("word", FindOptions::default(), || {
                    checkpoints.set(checkpoints.get() + 1);
                    checkpoints.get() > 10
                });
        assert!(result.is_none());
        assert_eq!(checkpoints.get(), 11);
    }

    #[test]
    fn replace_all_changes_only_matches_and_undo_restores_the_source() {
        let source = "你好 foo bar food foo";
        let mut buffer = crate::TextBuffer::new(source);
        let transaction = replace_all_transaction(
            source,
            "foo",
            "🚀🚀",
            FindOptions {
                case_sensitive: true,
                whole_word: true,
            },
        );
        buffer.apply_transaction(transaction).unwrap();
        assert_eq!(buffer.text(), "你好 🚀🚀 bar food 🚀🚀");
        buffer.undo().unwrap();
        assert_eq!(buffer.text(), source);
    }
}
