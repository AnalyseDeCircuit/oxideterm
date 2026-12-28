use std::{cell::OnceCell, collections::BTreeMap, ops::Range};

use foldhash::{HashMap, HashMapExt};
use gpui::{Hsla, rgba};
use regex::RegexBuilder;

use crate::TransientCommandHighlight;
use crate::element::{TerminalRect, to_hsla};
use crate::theme::{
    MAX_HIGHLIGHT_PATTERN_LENGTH, MAX_HIGHLIGHT_RULES, TerminalHighlightMatchScope,
    TerminalHighlightRenderMode, TerminalHighlightRule,
};
use oxideterm_terminal_emulator::{TerminalColor, TerminalRow, TerminalSnapshot};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct TerminalHighlightForeground {
    pub(crate) color: Hsla,
    pub(crate) ansi_color: Option<TerminalColor>,
}

impl TerminalHighlightForeground {
    pub(crate) fn static_color(color: Hsla) -> Self {
        Self {
            color,
            ansi_color: None,
        }
    }
}

#[derive(Clone)]
pub(crate) struct TerminalHighlightLayout {
    // Cached entries use logical-line coordinates; standalone layouts start at zero.
    pub(crate) origin: usize,
    pub(crate) backgrounds: Vec<TerminalRect>,
    pub(crate) underlines: Vec<TerminalRect>,
    pub(crate) outlines: Vec<TerminalRect>,
    pub(crate) foregrounds: HashMap<(usize, usize), TerminalHighlightForeground>,
}

impl TerminalHighlightLayout {
    pub(crate) fn empty() -> Self {
        Self {
            origin: 0,
            backgrounds: Vec::new(),
            underlines: Vec::new(),
            outlines: Vec::new(),
            foregrounds: HashMap::new(),
        }
    }

    pub(crate) fn foreground_for_cell(
        &self,
        row: usize,
        col: usize,
    ) -> Option<TerminalHighlightForeground> {
        self.foregrounds.get(&(row, col)).copied()
    }
}

#[derive(Clone)]
pub(super) struct LogicalLine {
    pub(super) text: zeroize::Zeroizing<String>,
    pub(super) map: Vec<TextCell>,
    // The line paint range excludes fixed-width terminal padding.
    content_len: usize,
}

#[derive(Clone)]
pub(super) struct TextCell {
    pub(super) byte: usize,
    pub(super) row: usize,
    pub(super) col: usize,
    pub(super) cells: usize,
}

impl LogicalLine {
    pub(super) fn bytes(&self, range: Range<usize>) -> &[TextCell] {
        let first = self.map.partition_point(|cell| cell.byte < range.start);
        let end = self.map.partition_point(|cell| cell.byte < range.end);
        &self.map[first..end]
    }
}

/// Borrow the snapshot's column maps instead of expanding a full logical
/// line into a second per-character table. Hidden history has no entries.
pub(super) struct WrappedColumns<'a>(Vec<(usize, &'a [(usize, usize)])>);

impl<'a> WrappedColumns<'a> {
    pub(super) fn new(
        snapshot: &TerminalSnapshot,
        rows: Range<usize>,
        context: &'a oxideterm_terminal_emulator::TerminalLogicalContext,
    ) -> Self {
        Self(
            rows.enumerate()
                .filter_map(|(offset, row)| {
                    let columns = context.columns_for(offset, snapshot.lines[row].source_id)?;
                    (!columns.is_empty()).then_some((row, columns))
                })
                .collect(),
        )
    }

    pub(super) fn matching(
        &self,
        range: Range<usize>,
    ) -> impl Iterator<Item = (usize, &'a [(usize, usize)])> + '_ {
        let first = self
            .0
            .partition_point(|(_, cols)| cols[cols.len() - 1].0 < range.start);
        self.0[first..]
            .iter()
            .take_while(move |(_, cols)| cols[0].0 < range.end)
            .filter_map(move |&(row, cols)| {
                let start = cols.partition_point(|&(byte, _)| byte < range.start);
                let end = cols.partition_point(|&(byte, _)| byte < range.end);
                (start < end).then(|| (row, &cols[start..end]))
            })
    }
}

#[derive(Clone)]
struct MatchCandidate<'a> {
    rule: &'a RuntimeHighlightRule,
    start: usize,
    len: usize,
}

#[derive(Clone)]
pub(super) struct RuntimeHighlightRule {
    source: TerminalHighlightRule,
    foreground: Option<Hsla>,
    decoration: Hsla,
    matcher: RuntimeHighlightMatcher,
}

#[derive(Clone)]
enum RuntimeHighlightMatcher {
    Literal {
        needle: String,
        case_sensitive: bool,
    },
    Regex(regex::Regex),
}

pub(super) fn append_highlights(
    line: &LogicalLine,
    rules: &[RuntimeHighlightRule],
    transient: Option<(&TransientCommandHighlight, Hsla)>,
    layout: &mut TerminalHighlightLayout,
) {
    let folded = OnceCell::new();
    if !rules.is_empty() {
        apply_matches(
            line,
            accepted_matches(&line.text, line.content_len, rules, &folded),
            layout,
        );
    }
    if let Some((highlight, color)) = transient {
        for_each_literal_match(
            &line.text,
            &highlight.query,
            highlight.case_sensitive,
            &folded,
            |start, len| {
                if let Some(cells) = line.map.get(start..start + len) {
                    layout.backgrounds.extend(rects_for_match(cells, color));
                }
            },
        );
    }
}

pub(crate) fn selection_match_rects(
    snapshot: &TerminalSnapshot,
    query: Option<&str>,
    rows: Range<usize>,
    color: Hsla,
) -> Vec<TerminalRect> {
    let Some(query) = query.filter(|query| !query.is_empty()) else {
        return Vec::new();
    };
    let mut rects = Vec::new();
    let mut row = rows.start.min(snapshot.lines.len());
    while row < rows.end.min(snapshot.lines.len()) {
        let Some(range) = logical_line_range(snapshot, row) else {
            break;
        };
        let start = range.start;
        let end = range.end;
        let line = build_logical_line(snapshot, start..end);
        for (start_byte, _) in line.text.match_indices(query) {
            let cells = line.bytes(start_byte..start_byte + query.len());
            rects.extend(rects_for_match(cells, color).filter(|rect| rows.contains(&rect.row)));
        }
        row = end;
    }
    rects
}

pub(super) fn logical_line_overlaps_transient_output(
    snapshot: &TerminalSnapshot,
    rows: Range<usize>,
    highlight: &TransientCommandHighlight,
) -> bool {
    // Row identities retain physical grid coordinates even in a folded viewport.
    let top = snapshot
        .scrollback_lines
        .saturating_sub(snapshot.display_offset);
    let end = rows.end.min(snapshot.lines.len());
    rows.start < end
        && top + end > highlight.output_start_global_line
        && highlight
            .output_end_global_line
            .is_none_or(|last| top + rows.start <= last)
}

pub(super) fn build_runtime_rules(rules: &[TerminalHighlightRule]) -> Vec<RuntimeHighlightRule> {
    let mut rules = rules
        .iter()
        .take(MAX_HIGHLIGHT_RULES)
        .filter(|rule| rule.enabled && !rule.pattern.trim().is_empty())
        .filter_map(|rule| {
            let mut rule = rule.clone();
            rule.pattern = rule.pattern.trim().to_string();
            if rule.pattern.chars().count() > MAX_HIGHLIGHT_PATTERN_LENGTH {
                return None;
            }
            let foreground = rule.foreground.as_deref().and_then(parse_hex_color);
            let decoration = rule
                .background
                .as_deref()
                .and_then(parse_hex_color)
                .or(foreground)
                .unwrap_or_else(|| rgba(0xf59e0bff).into());
            runtime_matcher(&rule).map(|matcher| RuntimeHighlightRule {
                foreground,
                decoration,
                source: rule,
                matcher,
            })
        })
        .collect::<Vec<_>>();
    rules.sort_by_key(|rule| std::cmp::Reverse(rule.source.priority));
    rules
}

fn runtime_matcher(rule: &TerminalHighlightRule) -> Option<RuntimeHighlightMatcher> {
    if !rule.is_regex {
        return Some(RuntimeHighlightMatcher::Literal {
            needle: if rule.case_sensitive {
                rule.pattern.clone()
            } else {
                rule.pattern.to_lowercase()
            },
            case_sensitive: rule.case_sensitive,
        });
    }
    let Ok(regex) = RegexBuilder::new(&rule.pattern)
        .case_insensitive(!rule.case_sensitive)
        .unicode(true)
        .build()
    else {
        return None;
    };
    (!regex.is_match("")).then_some(RuntimeHighlightMatcher::Regex(regex))
}

pub(super) fn logical_line_range(snapshot: &TerminalSnapshot, row: usize) -> Option<Range<usize>> {
    if row >= snapshot.lines.len() {
        return None;
    }
    let mut start = row;
    while start > 0
        && !snapshot.lines[start].cells.is_empty()
        && snapshot
            .lines
            .get(start - 1)
            .is_some_and(|line| line.wrapped)
    {
        start -= 1;
    }
    let mut end = row + 1;
    while end < snapshot.lines.len()
        && !snapshot.lines[end].cells.is_empty()
        && snapshot.lines.get(end - 1).is_some_and(|line| line.wrapped)
    {
        end += 1;
    }
    Some(start..end)
}

pub(super) fn build_logical_line(snapshot: &TerminalSnapshot, rows: Range<usize>) -> LogicalLine {
    let context = snapshot.logical_context_for_row(rows.start);
    build_line_with_context(snapshot, rows, context)
}

pub(super) fn build_line_with_context(
    snapshot: &TerminalSnapshot,
    rows: Range<usize>,
    context: Option<&oxideterm_terminal_emulator::TerminalLogicalContext>,
) -> LogicalLine {
    let mut text = String::new();
    let mut map = Vec::new();
    for (offset, row_index) in rows.enumerate() {
        let Some(row) = snapshot.lines.get(row_index) else {
            continue;
        };
        let context_columns = context.and_then(|ctx| ctx.columns_for(offset, row.source_id));
        append_row_text(
            row,
            row_index,
            snapshot.cols,
            context_columns,
            &mut text,
            &mut map,
        );
    }
    let content_len = text.trim_end_matches(' ').chars().count();
    LogicalLine {
        text: zeroize::Zeroizing::new(text),
        map,
        content_len,
    }
}

fn append_row_text(
    row: &TerminalRow,
    row_index: usize,
    max_cols: usize,
    context_columns: Option<&[(usize, usize)]>,
    text: &mut String,
    map: &mut Vec<TextCell>,
) {
    let mut skip_wide_spacer = false;
    let mut mapped = context_columns.unwrap_or_default().iter().peekable();
    for (col, cell) in row.cells.iter().take(max_cols).enumerate() {
        if skip_wide_spacer {
            skip_wide_spacer = false;
            continue;
        }
        if context_columns.is_some() {
            while mapped.peek().is_some_and(|entry| entry.1 < col) {
                mapped.next();
            }
            if !mapped.peek().is_some_and(|entry| entry.1 == col) {
                continue;
            }
        }
        let cells = if cell.wide { 2 } else { 1 };
        let byte = text.len();
        text.push(cell.ch);
        map.push(TextCell {
            byte,
            row: row_index,
            col,
            cells,
        });
        for ch in cell.zerowidth().chars() {
            let byte = text.len();
            text.push(ch);
            map.push(TextCell {
                byte,
                row: row_index,
                col,
                cells,
            });
        }
        // A wide glyph owns the following terminal spacer cell. Keeping that
        // spacer in logical text breaks matches that cross CJK characters.
        skip_wide_spacer = cell.wide;
    }
}

// Lowercasing may expand one source character into several (e.g. U+0130).
// Only those lines need a map back to original character positions.
struct FoldedText {
    text: zeroize::Zeroizing<String>,
    source: Option<Vec<usize>>,
}

impl FoldedText {
    fn new(input: &str) -> Self {
        let text = zeroize::Zeroizing::new(input.to_lowercase());
        let source =
            (!input.is_ascii() && text.chars().count() != input.chars().count()).then(|| {
                input
                    .chars()
                    .enumerate()
                    .flat_map(|(index, ch)| std::iter::repeat_n(index, ch.to_lowercase().count()))
                    .collect()
            });
        Self { text, source }
    }
}

fn accepted_matches<'a>(
    text: &str,
    content_len: usize,
    rules: &'a [RuntimeHighlightRule],
    folded: &OnceCell<FoldedText>,
) -> Vec<MatchCandidate<'a>> {
    let mut matches = Vec::new();
    for rule in rules {
        if rule.source.match_scope == TerminalHighlightMatchScope::LogicalLine {
            let hit = match &rule.matcher {
                RuntimeHighlightMatcher::Regex(regex) => {
                    regex.find_iter(text).any(|m| !m.is_empty())
                }
                RuntimeHighlightMatcher::Literal {
                    needle,
                    case_sensitive,
                } => {
                    let haystack = if *case_sensitive {
                        text
                    } else {
                        folded.get_or_init(|| FoldedText::new(text)).text.as_str()
                    };
                    haystack.contains(needle.as_str())
                }
            };
            if hit && content_len > 0 {
                matches.push(MatchCandidate {
                    rule,
                    start: 0,
                    len: content_len,
                });
            }
            continue;
        }
        match &rule.matcher {
            RuntimeHighlightMatcher::Regex(regex) => {
                let (mut byte, mut position) = (0, 0);
                for hit in regex.find_iter(text).filter(|hit| !hit.is_empty()) {
                    position += text[byte..hit.start()].chars().count();
                    let len = hit.as_str().chars().count();
                    matches.push(MatchCandidate {
                        rule,
                        start: position,
                        len,
                    });
                    byte = hit.end();
                    position += len;
                }
            }
            RuntimeHighlightMatcher::Literal {
                needle,
                case_sensitive,
            } => {
                for_each_literal_match(text, needle, *case_sensitive, folded, |start, len| {
                    matches.push(MatchCandidate { rule, start, len });
                });
            }
        }
    }
    if matches.len() < 2 {
        return matches;
    }
    matches.sort_by(|left, right| {
        right
            .rule
            .source
            .priority
            .cmp(&left.rule.source.priority)
            .then_with(|| left.start.cmp(&right.start))
            .then_with(|| right.len.cmp(&left.len))
    });
    // Accepted intervals are disjoint. The last start before our end
    // is therefore the only predecessor that can block this candidate.
    let mut accepted: BTreeMap<usize, MatchCandidate<'a>> = BTreeMap::new();
    for candidate in matches {
        let end = candidate.start + candidate.len;
        if accepted
            .range(..end)
            .next_back()
            .is_some_and(|(_, previous)| previous.start + previous.len > candidate.start)
        {
            continue;
        }
        accepted.insert(candidate.start, candidate);
    }
    accepted.into_values().collect()
}

fn for_each_literal_match(
    text: &str,
    needle: &str,
    case_sensitive: bool,
    folded: &OnceCell<FoldedText>,
    mut visit: impl FnMut(usize, usize),
) {
    if needle.is_empty() {
        return;
    }
    let (haystack, source) = if case_sensitive {
        (text, None)
    } else {
        let folded = folded.get_or_init(|| FoldedText::new(text));
        (folded.text.as_str(), folded.source.as_deref())
    };
    let len = needle.chars().count();
    let (mut byte, mut position) = (0, 0);
    for (offset, _) in haystack.match_indices(needle) {
        position += haystack[byte..offset].chars().count();
        if let Some(map) = source {
            let start = map[position];
            visit(start, map[position + len - 1] + 1 - start);
        } else {
            visit(position, len);
        }
        byte = offset + needle.len();
        position += len;
    }
}

fn apply_matches(
    line: &LogicalLine,
    matches: Vec<MatchCandidate<'_>>,
    layout: &mut TerminalHighlightLayout,
) {
    for matched in matches {
        let end = matched.start + matched.len;
        if matched.start >= end || end > line.map.len() {
            continue;
        }
        let foreground = matched.rule.foreground;
        let decoration_color = matched.rule.decoration;
        let paint_cells = &line.map[matched.start..end];
        for cell in paint_cells {
            if let Some(foreground) = foreground {
                layout.foregrounds.insert(
                    (cell.row - layout.origin, cell.col),
                    TerminalHighlightForeground::static_color(foreground),
                );
            }
        }
        match matched.rule.source.render_mode {
            TerminalHighlightRenderMode::Background => {
                // Omitting the overlay preserves both theme and ANSI cell backgrounds.
                if !matched.rule.source.preserve_background {
                    layout
                        .backgrounds
                        .extend(rects_for_match(paint_cells, decoration_color));
                }
            }
            TerminalHighlightRenderMode::Underline => layout
                .underlines
                .extend(rects_for_match(paint_cells, decoration_color)),
            TerminalHighlightRenderMode::Outline => layout
                .outlines
                .extend(rects_for_match(paint_cells, decoration_color)),
        }
    }
}

fn rects_for_match(cells: &[TextCell], color: Hsla) -> impl Iterator<Item = TerminalRect> + '_ {
    cells
        .chunk_by(|a, b| a.row == b.row && a.col + a.cells == b.col)
        .map(move |span| {
            let first = &span[0];
            let last = &span[span.len() - 1];
            TerminalRect {
                row: first.row,
                col: first.col,
                cells: last.col + last.cells - first.col,
                color,
                powerline_cutout: None,
            }
        })
}

fn parse_hex_color(value: &str) -> Option<Hsla> {
    let hex = value.trim().strip_prefix('#')?;
    let expanded;
    let hex = match hex.len() {
        3 => {
            expanded = hex.chars().flat_map(|ch| [ch, ch]).collect::<String>();
            expanded.as_str()
        }
        6 | 8 => hex,
        _ => return None,
    };
    let rgb = u32::from_str_radix(&hex[..6], 16).ok()?;
    Some(to_hsla(TerminalColor::rgb(
        ((rgb >> 16) & 0xff) as u8,
        ((rgb >> 8) & 0xff) as u8,
        (rgb & 0xff) as u8,
    )))
}
