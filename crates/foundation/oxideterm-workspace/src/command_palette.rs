// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Query parsing and text matching for workspace command palettes.

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CommandPaletteMode {
    All,
    Commands,
    Sessions,
    Connections,
    QuickCommands,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CommandPaletteMatch {
    pub score: f32,
    pub highlights: Vec<usize>,
}

pub fn parse_command_palette_query(raw_query: &str) -> (CommandPaletteMode, String) {
    let trimmed = raw_query.trim_start();
    if let Some(rest) = trimmed.strip_prefix('>') {
        (CommandPaletteMode::Commands, rest.trim_start().to_string())
    } else if let Some(rest) = trimmed.strip_prefix('@') {
        (CommandPaletteMode::Sessions, rest.trim_start().to_string())
    } else if let Some(rest) = trimmed.strip_prefix('#') {
        (
            CommandPaletteMode::Connections,
            rest.trim_start().to_string(),
        )
    } else if let Some(rest) = trimmed.strip_prefix('!') {
        (
            CommandPaletteMode::QuickCommands,
            rest.trim_start().to_string(),
        )
    } else {
        (CommandPaletteMode::All, trimmed.to_string())
    }
}

pub fn command_palette_match(
    label: &str,
    searchable_value: &str,
    query: &str,
) -> Option<CommandPaletteMatch> {
    PaletteSearchQuery::new(query).match_text(label, searchable_value)
}

/// The normalized query is scoped to one search, not retained in the catalog.
pub struct PaletteSearchQuery {
    terms: Vec<String>,
}

pub struct PaletteSearchText {
    label: String,
    indices: Option<Vec<usize>>,
    value: String,
}

impl PaletteSearchText {
    pub fn new(label: &str, value: &str) -> Self {
        let (label, indices) = if label.is_ascii() {
            (label.to_ascii_lowercase(), None)
        } else {
            let (label, indices) = lowercase_with_original_indices(label);
            (label, Some(indices))
        };
        Self {
            label,
            indices,
            value: value.to_lowercase(),
        }
    }
}

impl PaletteSearchQuery {
    /// For short-lived picker rows without a persistent search index.
    pub fn match_text(&self, label: &str, value: &str) -> Option<CommandPaletteMatch> {
        if self.terms.is_empty() {
            return Some(CommandPaletteMatch {
                score: 1.0,
                highlights: Vec::new(),
            });
        }
        self.matches(&PaletteSearchText::new(label, value))
    }

    pub fn new(query: &str) -> Self {
        if query.trim().is_empty() {
            return Self { terms: Vec::new() };
        }
        Self {
            terms: query
                .to_lowercase()
                .split_whitespace()
                .map(str::to_owned)
                .collect(),
        }
    }

    pub fn detail_highlights(&self, detail: &str) -> Vec<usize> {
        if self.terms.is_empty() {
            return Vec::new();
        }
        let text = PaletteSearchText::new(detail, "");
        let mut highlights = Vec::new();
        for term in &self.terms {
            if let Some((indices, _)) =
                substring_highlights(&text.label, text.indices.as_deref(), term)
            {
                highlights.extend(indices);
            }
        }
        highlights.sort_unstable();
        highlights.dedup();
        highlights
    }

    pub fn matches(&self, text: &PaletteSearchText) -> Option<CommandPaletteMatch> {
        if self.terms.is_empty() {
            return Some(CommandPaletteMatch {
                score: 1.0,
                highlights: Vec::new(),
            });
        }
        let (value, initials) = text.value.split_once('\x1f').unwrap_or((&text.value, ""));
        let (raw_value, full_pinyin) = value.split_once('\x1e').unwrap_or((value, ""));
        let label_lower = text.label.as_str();
        let indices = text.indices.as_deref();
        let mut result = CommandPaletteMatch {
            score: 4.0,
            highlights: Vec::new(),
        };
        // Each term must match, but separators and term order need not match the label.
        for term in self.terms.iter().map(String::as_str) {
            let term_score = if let Some((highlights, whole_word)) =
                substring_highlights(label_lower, indices, term)
            {
                result.highlights.extend(highlights);
                if label_lower == term {
                    4.0
                } else if label_lower.starts_with(term) {
                    3.5
                } else if whole_word {
                    3.0
                } else {
                    2.0
                }
            } else if raw_value.contains(term) {
                1.0
            } else if full_pinyin.contains(term) {
                0.85
            } else if initials.contains(term) {
                0.70
            } else {
                result
                    .highlights
                    .extend(subsequence_highlights(label_lower, indices, term)?);
                0.5
            };
            // The weakest term determines the tier so auxiliary fields cannot
            // outrank a name that directly matches every keyword.
            result.score = result.score.min(term_score);
        }
        result.highlights.sort_unstable();
        result.highlights.dedup();
        Some(result)
    }
}

fn substring_highlights(
    normalized_label: &str,
    original_indices: Option<&[usize]>,
    normalized_query: &str,
) -> Option<(Vec<usize>, bool)> {
    let mut first = None;
    let whole_word = normalized_label
        .match_indices(normalized_query)
        .find(|(start, matched)| {
            first.get_or_insert(*start);
            normalized_label[..*start]
                .chars()
                .next_back()
                .is_none_or(|ch| !ch.is_alphanumeric())
                && normalized_label[start + matched.len()..]
                    .chars()
                    .next()
                    .is_none_or(|ch| !ch.is_alphanumeric())
        })
        .map(|(start, _)| start);
    let start_byte = whole_word.or(first)?;
    let Some(original_indices) = original_indices else {
        return Some((
            (start_byte..start_byte + normalized_query.len()).collect(),
            whole_word.is_some(),
        ));
    };
    let start = normalized_label[..start_byte].chars().count();
    let len = normalized_query.chars().count();
    Some((
        unique_original_indices(&original_indices[start..start + len]),
        whole_word.is_some(),
    ))
}

fn subsequence_highlights(
    normalized_label: &str,
    original_indices: Option<&[usize]>,
    normalized_query: &str,
) -> Option<Vec<usize>> {
    let mut highlights = Vec::new();
    let mut query_chars = normalized_query.chars();
    let mut current = query_chars.next()?;
    for (normalized_index, character) in normalized_label.chars().enumerate() {
        if character == current {
            let original_index =
                original_indices.map_or(normalized_index, |indices| indices[normalized_index]);
            if highlights.last().copied() != Some(original_index) {
                highlights.push(original_index);
            }
            if let Some(next) = query_chars.next() {
                current = next;
            } else {
                return Some(highlights);
            }
        }
    }
    None
}

fn lowercase_with_original_indices(input: &str) -> (String, Vec<usize>) {
    let mut normalized = String::new();
    let mut original_indices = Vec::new();
    for (original_index, character) in input.chars().enumerate() {
        for lowercase_character in character.to_lowercase() {
            normalized.push(lowercase_character);
            original_indices.push(original_index);
        }
    }
    (normalized, original_indices)
}

fn unique_original_indices(indices: &[usize]) -> Vec<usize> {
    let mut unique = Vec::new();
    for index in indices {
        if unique.last() != Some(index) {
            unique.push(*index);
        }
    }
    unique
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn query_prefix_selects_mode_and_trims_only_leading_space() {
        assert_eq!(
            parse_command_palette_query("  >  close tab"),
            (CommandPaletteMode::Commands, "close tab".to_string())
        );
        assert_eq!(
            parse_command_palette_query("@server "),
            (CommandPaletteMode::Sessions, "server ".to_string())
        );
        assert_eq!(
            parse_command_palette_query(" !  restart "),
            (CommandPaletteMode::QuickCommands, "restart ".to_string())
        );
        assert_eq!(
            parse_command_palette_query("plain"),
            (CommandPaletteMode::All, "plain".to_string())
        );
    }

    #[test]
    fn matching_prefers_substring_then_falls_back_to_label_subsequence() {
        assert_eq!(
            command_palette_match("Open Settings", "open settings preferences", "settings"),
            Some(CommandPaletteMatch {
                score: 3.0,
                highlights: (5..13).collect(),
            })
        );
        assert_eq!(
            command_palette_match("Open Settings", "open settings preferences", "osg"),
            Some(CommandPaletteMatch {
                score: 0.5,
                highlights: vec![0, 5, 11],
            })
        );
        assert_eq!(
            command_palette_match("Open Settings", "open settings preferences", "xyz"),
            None
        );
    }

    #[test]
    fn literal_names_rank_above_metadata_then_full_pinyin_then_initials() {
        let server = "北京生产服务器";
        let channels = "北京生产服务器\x1ebeijingshengchanfuwuqi\x1fbjscfwq";
        for (label, value, query, score) in [
            ("bj", "bj", "bj", 4.0),
            ("bj-production", "", "bj", 3.5),
            ("production", "zone bj", "bj", 1.0),
            ("北京DB节点", "\x1ebeijingdbjiedian\x1fbjdbjd", "bj", 0.85),
            (server, channels, "bj", 0.70),
            (server, channels, "beijing", 0.85),
        ] {
            let matched = command_palette_match(label, value, query).unwrap();
            assert_eq!(matched.score, score, "{label}: {query}");
            if score <= 1.0 {
                assert!(matched.highlights.is_empty());
            }
        }
    }

    #[test]
    fn multiple_keywords_require_every_term_regardless_of_order_or_separator() {
        let names = [
            "xxxxx-xxxxxxxxxxx-user_prod",
            "xxxxx-xxxxxxxxxxx-user_test",
            "xxxxx-xxxxxxxxxxx-order_prod",
            "xxxxx-xxxxxxxxxxx-order_test",
            "yyyyy-yyyyyyyyyyyyyyyyy-aaaa-bbb",
            "service-user-extra-prod",
        ];
        for query in [
            "user prod",
            "prod user",
            " USER \t prod  ",
            "user\u{3000}prod",
        ] {
            let matches: Vec<_> = names
                .iter()
                .copied()
                .filter(|name| command_palette_match(name, name, query).is_some())
                .collect();
            assert_eq!(matches, vec![names[0], names[5]], "query={query:?}");
        }
        assert_eq!(
            command_palette_match(names[0], names[0], "user missing"),
            None
        );
    }

    #[test]
    fn name_matches_rank_above_auxiliary_fields_and_fuzzy_matches() {
        let candidates = [
            ("sample-worker-off", "sample-worker-off zone-on"),
            ("sample-worker-on", "sample-worker-on"),
            ("sample-worker-only", "sample-worker-only"),
            ("sample-worker-ocean", "sample-worker-ocean"),
        ];
        let mut results: Vec<_> = candidates
            .iter()
            .filter_map(|(label, value)| {
                command_palette_match(label, value, "sample on")
                    .map(|matched| (*label, matched.score))
            })
            .collect();
        results.sort_by(|left, right| right.1.total_cmp(&left.1));
        assert_eq!(
            results.iter().map(|(label, _)| *label).collect::<Vec<_>>(),
            vec![
                "sample-worker-on",
                "sample-worker-only",
                "sample-worker-off",
                "sample-worker-ocean"
            ]
        );
        assert_eq!(
            command_palette_match("sample-worker-off", "sample-worker-off", "sample on"),
            None
        );
        assert_eq!(
            command_palette_match("only-on", "only-on", "on")
                .unwrap()
                .highlights,
            vec![5, 6]
        );
    }

    #[test]
    fn keyword_highlights_merge_label_matches_and_allow_other_search_fields() {
        assert_eq!(
            command_palette_match(
                "user_prod",
                "user_prod operator@db.example ssh",
                "prod ssh user user"
            ),
            Some(CommandPaletteMatch {
                score: 1.0,
                highlights: vec![0, 1, 2, 3, 5, 6, 7, 8]
            }),
        );
        assert_eq!(
            command_palette_match("user_prod", "user_prod ssh", "usr prod"),
            Some(CommandPaletteMatch {
                score: 0.5,
                highlights: vec![0, 1, 3, 5, 6, 7, 8]
            }),
        );
        assert_eq!(
            command_palette_match("İnfo 设置", "İnfo 设置", "设置 i"),
            Some(CommandPaletteMatch {
                score: 3.0,
                highlights: vec![0, 5, 6]
            }),
        );
        assert_eq!(
            command_palette_match("user_prod", "user_prod", " \t "),
            Some(CommandPaletteMatch {
                score: 1.0,
                highlights: vec![]
            }),
        );
    }
}
