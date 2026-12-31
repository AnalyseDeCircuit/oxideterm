use std::ops::Deref;

use crate::{TerminalSearchMatch, TerminalSearchRange};
use oxideterm_terminal_engine::{
    event::EventListener,
    grid::Dimensions,
    index::Line,
    screen::{
        Term,
        cell::{Cell, Flags},
    },
};
use oxideterm_user_regex::{
    MatchBudget, RegexProfile, UserRegex, UserRegexError, UserRegexOptions,
};

const CHUNK_ROWS: i32 = 32;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TerminalSearchOptions {
    pub case_sensitive: bool,
    pub regex: bool,
}

impl Default for TerminalSearchOptions {
    fn default() -> Self {
        Self {
            case_sensitive: true,
            regex: false,
        }
    }
}

impl TerminalSearchOptions {
    pub fn compile(self, query: &str) -> Result<regex::Regex, regex::Error> {
        let pattern = if self.regex {
            query.to_owned()
        } else {
            regex::escape(query)
        };
        regex::RegexBuilder::new(&pattern)
            .case_insensitive(!self.case_sensitive)
            .multi_line(true)
            .build()
    }
}

#[derive(Clone)]
enum SearchPattern {
    Literal,
    Linear(regex::Regex),
    Advanced(UserRegex),
}

/// A compiled query is shared by refreshes until its text or options change.
#[derive(Clone)]
pub struct TerminalSearchQuery {
    query: String,
    pattern: SearchPattern,
    across_lines: bool,
    context_required: bool,
}

impl TerminalSearchQuery {
    pub fn new(query: &str, options: TerminalSearchOptions) -> Result<Self, UserRegexError> {
        let pattern = if options.regex {
            let compiled = UserRegex::compile(
                query,
                UserRegexOptions {
                    case_insensitive: !options.case_sensitive,
                    multi_line: true,
                    whole_word: false,
                    allow_advanced: true,
                },
                RegexProfile::TerminalSearch,
            )?;
            match compiled.as_linear() {
                Some(re) => SearchPattern::Linear(re.clone()),
                None => SearchPattern::Advanced(compiled),
            }
        } else if !options.case_sensitive || query.contains('\n') {
            SearchPattern::Linear(
                options
                    .compile(query)
                    .map_err(|e| UserRegexError::InvalidPattern(e.to_string()))?,
            )
        } else {
            SearchPattern::Literal
        };
        // Backtracking never sees multiple logical lines. The resolver's
        // neighboring-row and buffer-edge checks require a contiguous scan.
        let across_lines = !matches!(pattern, SearchPattern::Advanced(_))
            && (options.regex || query.contains('\n'));
        Ok(Self {
            query: query.into(),
            pattern,
            across_lines,
            context_required: options.regex && across_lines,
        })
    }

    pub fn is_advanced(&self) -> bool {
        matches!(self.pattern, SearchPattern::Advanced(_))
    }
}

struct SearchRow {
    identity: usize,
    start: usize,
    len: usize,
    revision: u64,
    wrapped: bool,
    line: i32,
    // ASCII columns are implicit; only width/UTF-8 deviations need coordinates.
    adjustments: Option<Box<ColumnMap>>,
}

#[derive(PartialEq, Eq)]
enum ColumnMap {
    Compact(Vec<[u32; 3]>),
    Wide(Vec<[usize; 3]>),
}

impl Default for ColumnMap {
    fn default() -> Self {
        Self::Compact(Vec::new())
    }
}

impl ColumnMap {
    fn push(&mut self, (byte, col, end): (usize, usize, usize)) {
        match self {
            Self::Compact(entries) => {
                if let (Ok(byte), Ok(col), Ok(end)) =
                    (u32::try_from(byte), u32::try_from(col), u32::try_from(end))
                {
                    entries.push([byte, col, end]);
                    return;
                }
                // Combining sequences can make a row's UTF-8 offsets exceed its
                // column count. Promote only that row without truncating offsets.
                let mut wide = Vec::with_capacity(entries.len() + 1);
                wide.extend(
                    entries
                        .iter()
                        .map(|entry| entry.map(|value| value as usize)),
                );
                wide.push([byte, col, end]);
                *self = Self::Wide(wide);
            }
            Self::Wide(entries) => entries.push([byte, col, end]),
        }
    }

    fn shrink_to_fit(&mut self) {
        match self {
            Self::Compact(entries) => entries.shrink_to_fit(),
            Self::Wide(entries) => entries.shrink_to_fit(),
        }
    }

    fn is_empty(&self) -> bool {
        match self {
            Self::Compact(entries) => entries.is_empty(),
            Self::Wide(entries) => entries.is_empty(),
        }
    }

    fn preceding(&self, byte: usize) -> Option<(usize, usize, usize)> {
        let [start, col, end] = match self {
            Self::Compact(entries) => {
                let index = entries.partition_point(|entry| entry[0] as usize <= byte);
                entries
                    .get(index.checked_sub(1)?)?
                    .map(|value| value as usize)
            }
            Self::Wide(entries) => {
                let index = entries.partition_point(|entry| entry[0] <= byte);
                *entries.get(index.checked_sub(1)?)?
            }
        };
        Some((start, col, end))
    }
}

impl SearchRow {
    fn from_grid(
        row: &oxideterm_terminal_engine::grid::Row<Cell>,
        cols: usize,
        trim_padding: bool,
        text: &mut String,
    ) -> Self {
        let start = text.len();
        let wrapped = row
            .last()
            .is_some_and(|cell| cell.flags.contains(Flags::WRAPLINE));
        let cols = if trim_padding && !wrapped {
            row.occupied_len().min(cols)
        } else {
            cols
        };
        if let Some(prefix) = row.ascii_prefix() {
            let cols = cols.min(row.len());
            text.reserve(cols);
            text.push_str(&prefix[..prefix.len().min(cols)]);
            if cols > prefix.len() {
                text.extend(std::iter::repeat_n(
                    char::from(*prefix.as_bytes().last().unwrap()),
                    cols - prefix.len(),
                ));
            }
            return Self {
                identity: row.identity(),
                start,
                len: text.len() - start,
                revision: row.revision(),
                wrapped,
                line: 0,
                adjustments: None,
            };
        }
        text.reserve(cols);
        let mut adjustments = ColumnMap::default();
        let mut next_col = 0;
        for (col, cell) in row.iter().take(cols).enumerate() {
            if cell.flags.intersects(
                Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER | Flags::MULTI_SPACER,
            ) {
                continue;
            }
            let ch = if cell.c == '\0' { ' ' } else { cell.c };
            let end_col = (col
                + if let Some(block) = cell.sized() {
                    block.cols as usize
                } else if cell.flags.contains(Flags::WIDE_CHAR) {
                    2
                } else {
                    1
                })
            .min(cols);
            if !ch.is_ascii() || col != next_col || end_col != col + 1 {
                adjustments.push((text.len() - start, col, end_col));
            }
            text.push(ch);
            for ch in cell.zerowidth().into_iter().flatten() {
                adjustments.push((text.len() - start, col, end_col));
                text.push(*ch);
            }
            next_col = end_col;
        }
        adjustments.shrink_to_fit();
        Self {
            identity: row.identity(),
            start,
            len: text.len() - start,
            revision: row.revision(),
            wrapped,
            line: 0,
            adjustments: (!adjustments.is_empty()).then(|| Box::new(adjustments)),
        }
    }

    fn text<'a>(&self, text: &'a str) -> &'a str {
        &text[self.start..self.start + self.len]
    }

    fn cell_at(&self, byte: usize, text: &str) -> (usize, usize) {
        let Some((start, col, end_col)) = self
            .adjustments
            .as_ref()
            .and_then(|map| map.preceding(byte))
        else {
            return (byte, byte + 1);
        };
        if byte == start {
            return (col, end_col);
        }
        let char_len = self.text(text)[start..].chars().next().unwrap().len_utf8();
        let col = end_col + byte - start - char_len;
        (col, col + 1)
    }
}

/// Results retain row identities so output arriving during a scan can be reconciled.
// Immutable history needs only its identity and version. Live rows retain
// their searchable contents so an unrelated style edit need not discard a hit.
struct MatchedRow {
    identity: usize,
    revision: u64,
    live: Option<Box<LiveRow>>,
}

struct LiveRow {
    text: Box<str>,
    wrapped: bool,
    adjustments: Option<Box<ColumnMap>>,
}

pub struct TerminalSearchResult {
    rows: Vec<MatchedRow>,
    matches: Vec<TerminalSearchMatch>,
    cols: usize,
    trim_padding: bool,
    context_required: bool,
    pub limit_error: Option<UserRegexError>,
}

impl TerminalSearchResult {
    fn scan_text(
        &mut self,
        text: &mut String,
        rows: &mut Vec<SearchRow>,
        query: &TerminalSearchQuery,
        budget: &mut MatchBudget,
        is_cancelled: &(dyn Fn() -> bool + Send + Sync),
    ) {
        let base = self.rows.len();
        let previous_matches = self.matches.len();
        let mut add_match = |start: usize, end: usize| {
            if start == end {
                return;
            }
            let first = rows.partition_point(|row| row.start + row.len <= start);
            let mut ranges = smallvec::SmallVec::<[TerminalSearchRange; 1]>::new();
            for (index, row) in rows.iter().enumerate().skip(first) {
                if row.start >= end {
                    break;
                }
                let from = start.saturating_sub(row.start);
                let to = end.saturating_sub(row.start).min(row.len);
                if from >= to {
                    continue;
                }
                let last = to - row.text(text)[..to].chars().next_back().unwrap().len_utf8();
                ranges.push(TerminalSearchRange {
                    line: (base + index) as i32,
                    start_col: row.cell_at(from, text).0,
                    end_col: row.cell_at(last, text).1,
                });
            }
            if let Some(first) = ranges.first() {
                self.matches.push(TerminalSearchMatch {
                    // Ranges index the compact row list until resolution. Keep the
                    // original physical coordinate in the otherwise redundant head.
                    line: rows[first.line as usize - base].line,
                    start_col: first.start_col,
                    end_col: first.end_col,
                    ranges,
                });
            }
        };
        match &query.pattern {
            SearchPattern::Advanced(pattern) => {
                let outcome = match pattern.find_all(text, true, budget) {
                    Ok(outcome) => outcome,
                    Err(error) => {
                        self.limit_error = Some(error);
                        return;
                    }
                };
                // find_all caps one line, but the hit allowance belongs to the scan.
                let remaining = pattern.profile().max_hits() - previous_matches;
                if outcome.truncated_by_hit_limit || outcome.matches.len() > remaining {
                    self.limit_error = Some(UserRegexError::ResourceLimit);
                }
                for hit in outcome.matches.into_iter().take(remaining) {
                    if is_cancelled() {
                        break;
                    }
                    add_match(hit.start, hit.end);
                }
            }
            SearchPattern::Linear(pattern) => {
                for hit in pattern.find_iter(text) {
                    if is_cancelled() {
                        break;
                    }
                    add_match(hit.start(), hit.end());
                }
            }
            SearchPattern::Literal => {
                for (start, matched) in text.match_indices(&query.query) {
                    if is_cancelled() {
                        break;
                    }
                    add_match(start, start + matched.len());
                }
            }
        }
        if self.matches.len() != previous_matches {
            self.rows.extend(rows.drain(..).map(|row| MatchedRow {
                identity: row.identity,
                revision: row.revision,
                live: (row.line >= 0).then(|| {
                    Box::new(LiveRow {
                        text: row.text(text).into(),
                        wrapped: row.wrapped,
                        adjustments: row.adjustments,
                    })
                }),
            }));
        }
    }
}

/// Captures bounded groups of rows. The host can yield between groups without
/// holding the grid while matching text or waiting for another frame.
pub struct ScrollbackScan {
    result: TerminalSearchResult,
    budget: MatchBudget,
    query: TerminalSearchQuery,
    next: i32,
    bottom: i32,
    text: String,
    pending: Vec<SearchRow>,
    chunk_text: String,
}

impl ScrollbackScan {
    pub fn new<T: EventListener>(term: &Term<T>, cols: usize, query: &TerminalSearchQuery) -> Self {
        let bottom = term.screen_lines() as i32;
        Self {
            result: TerminalSearchResult {
                rows: Vec::new(),
                matches: Vec::new(),
                cols,
                trim_padding: query.across_lines || query.is_advanced(),
                context_required: query.context_required,
                limit_error: None,
            },
            budget: MatchBudget::for_profile(RegexProfile::TerminalSearch),
            query: query.clone(),
            next: -(term.history_size() as i32),
            bottom,
            text: String::new(),
            pending: Vec::new(),
            chunk_text: String::new(),
        }
    }

    /// Returns true after the last group. Release a native grid lock before evaluating the query.
    pub fn advance<T: EventListener, G: Deref<Target = Term<T>>>(
        &mut self,
        grid: impl FnOnce() -> G,
        is_cancelled: &(dyn Fn() -> bool + Send + Sync),
    ) -> bool {
        let start = self.next;
        if start >= self.bottom
            || self.query.query.is_empty()
            || self.result.limit_error.is_some()
            || is_cancelled()
        {
            return true;
        }
        let end = start.saturating_add(CHUNK_ROWS).min(self.bottom);
        self.chunk_text.clear();
        let rows = {
            let term = grid();
            let current_top = -(term.total_lines().saturating_sub(term.screen_lines()) as i32);
            (start..end)
                .filter(|line| *line >= current_top && *line < term.screen_lines() as i32)
                .map(|line| {
                    let mut row = SearchRow::from_grid(
                        &term.grid()[Line(line)],
                        self.result.cols,
                        self.result.trim_padding,
                        &mut self.chunk_text,
                    );
                    row.line = line;
                    row
                })
                .collect::<Vec<_>>()
        };
        let text = &mut self.text;
        let pending_rows = &mut self.pending;
        for mut row in rows {
            let row_text = row.text(&self.chunk_text);
            // A single wrapped line can span arbitrarily many grid chunks.
            if self.query.is_advanced() {
                if is_cancelled() {
                    return true;
                }
                if text.len() + row_text.len() > RegexProfile::TerminalSearch.max_haystack_bytes() {
                    self.result.limit_error = Some(UserRegexError::InputTooLarge);
                    return true;
                }
            }
            row.start = text.len();
            text.push_str(row_text);
            let wrapped = row.wrapped;
            pending_rows.push(row);
            if !wrapped {
                if self.query.across_lines {
                    text.push('\n');
                } else {
                    self.result.scan_text(
                        text,
                        pending_rows,
                        &self.query,
                        &mut self.budget,
                        is_cancelled,
                    );
                    pending_rows.clear();
                    text.clear();
                    if self.result.limit_error.is_some() {
                        return true;
                    }
                }
            }
        }

        self.next = end;
        end == self.bottom
    }

    pub fn finish(
        mut self,
        is_cancelled: &(dyn Fn() -> bool + Send + Sync),
    ) -> TerminalSearchResult {
        if self.result.limit_error.is_none() && !is_cancelled() && !self.pending.is_empty() {
            if self.text.ends_with('\n') {
                self.text.pop();
            }
            self.result.scan_text(
                &mut self.text,
                &mut self.pending,
                &self.query,
                &mut self.budget,
                is_cancelled,
            );
        }
        self.result
    }
}

impl TerminalSearchResult {
    pub fn resolve<T: EventListener, G: Deref<Target = Term<T>>>(
        self,
        grid: impl FnOnce() -> G,
    ) -> Vec<TerminalSearchMatch> {
        self.resolve_inner(grid, None, &|| false)
    }

    pub fn resolve_cancellable<T: EventListener, G: Deref<Target = Term<T>>>(
        self,
        grid: impl Fn() -> G,
        is_cancelled: &dyn Fn() -> bool,
    ) -> Vec<TerminalSearchMatch> {
        self.resolve_inner(&grid, Some(&grid), is_cancelled)
    }

    fn resolve_inner<T: EventListener, G: Deref<Target = Term<T>>>(
        self,
        grid: impl FnOnce() -> G,
        relock: Option<&dyn Fn() -> G>,
        is_cancelled: &dyn Fn() -> bool,
    ) -> Vec<TerminalSearchMatch> {
        let result = self;
        if result.matches.is_empty() || is_cancelled() {
            return Vec::new();
        }
        let row_count = result.rows.len();
        let context_required = result.context_required;
        let context_bounds = |first: usize, last: usize| {
            if context_required {
                (first.saturating_sub(1), (last + 1).min(row_count - 1))
            } else {
                (first, last)
            }
        };
        let mut lines = vec![None; row_count];
        for (index, hit) in result.matches.iter().enumerate() {
            if index % 256 == 0 && is_cancelled() {
                return Vec::new();
            }
            let first = hit.ranges.first().unwrap().line as usize;
            let last = hit.ranges.last().unwrap().line as usize;
            let (start, end) = context_bounds(first, last);
            let origin = hit.line.saturating_sub((first - start) as i32);
            for (offset, line) in lines[start..=end].iter_mut().enumerate() {
                *line = Some(origin.saturating_add(offset as i32));
            }
        }
        let mut term = grid();
        if term.columns() != result.cols {
            return Vec::new();
        }
        let mut top = -(term.history_size() as i32);
        let mut bottom = term.screen_lines() as i32;
        // The usual case needs only the matched rows and their boundary context,
        // not an identity lookup for every retained line.
        let mut moved = false;
        for (index, (&line, row)) in lines.iter().zip(&result.rows).enumerate() {
            if index % 256 == 0 && is_cancelled() {
                return Vec::new();
            }
            if let Some(line) = line
                && (!(top..bottom).contains(&line)
                    || term.grid()[Line(line)].identity() != row.identity)
            {
                moved = true;
                break;
            }
        }
        let mut positions = std::collections::HashMap::new();
        if moved {
            // Don't charge a growing identity table to the parser's lock budget.
            let mut index_rows = || {
                for (index, (row, line)) in result.rows.iter().zip(&lines).enumerate() {
                    if index % 256 == 0 && is_cancelled() {
                        return false;
                    }
                    if line.is_some() {
                        positions.insert(row.identity, None);
                    }
                }
                true
            };
            if let Some(relock) = relock {
                drop(term);
                if !index_rows() {
                    return Vec::new();
                }
                term = relock();
                if term.columns() != result.cols {
                    return Vec::new();
                }
                top = -(term.history_size() as i32);
                bottom = term.screen_lines() as i32;
            } else if !index_rows() {
                return Vec::new();
            }
            for line in top..bottom {
                if line % 256 == 0 && is_cancelled() {
                    return Vec::new();
                }
                if let Some(position) = positions.get_mut(&term.grid()[Line(line)].identity()) {
                    *position = Some(line);
                }
            }
            for (line, row) in lines.iter_mut().zip(&result.rows) {
                if line.is_some() {
                    *line = positions[&row.identity];
                }
            }
        }
        for (index, (position, row)) in lines.iter_mut().zip(&result.rows).enumerate() {
            if index % 256 == 0 && is_cancelled() {
                return Vec::new();
            }
            let Some(line) = *position else { continue };
            if term.grid()[Line(line)].revision() == row.revision {
                continue;
            }
            if let Some(live) = &row.live {
                let mut current_text = String::new();
                let current = SearchRow::from_grid(
                    &term.grid()[Line(line)],
                    result.cols,
                    result.trim_padding,
                    &mut current_text,
                );
                if current.text(&current_text) == live.text.as_ref()
                    && current.wrapped == live.wrapped
                    && current.adjustments == live.adjustments
                {
                    continue;
                }
            }
            *position = None;
        }
        // All positions and boundary checks below refer to this captured revision.
        // Constructing, sorting and dropping potentially large result sets needs no grid lock.
        drop(term);
        drop(positions);
        let mut matches: Vec<_> = result
            .matches
            .into_iter()
            .filter_map(|mut hit| {
                let first = hit.ranges.first()?.line as usize;
                let last = hit.ranges.last()?.line as usize;
                let (first, last) = context_bounds(first, last);
                let first_line = lines[first]?;
                // Anchors and word boundaries also depend on neighboring rows and buffer edges.
                if context_required
                    && ((first == 0 && first_line != top)
                        || (last + 1 == row_count && lines[last] != Some(bottom - 1)))
                {
                    return None;
                }
                // Cross-line matches must still refer to consecutive, unchanged rows.
                if (first..=last)
                    .any(|index| lines[index] != Some(first_line + (index - first) as i32))
                {
                    return None;
                }
                for range in &mut hit.ranges {
                    range.line = lines[range.line as usize]?;
                }
                hit.line = hit.ranges[0].line;
                Some(hit)
            })
            .collect();
        if is_cancelled() {
            return Vec::new();
        }
        matches.sort_by_key(|hit| (hit.line, hit.start_col, hit.end_col));
        matches.dedup();
        matches
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(not(target_family = "wasm"))]
    use oxideterm_terminal_engine::{TerminalParser, event::VoidListener, screen::Config};

    #[cfg(not(target_family = "wasm"))]
    fn scan_logs(pattern: &str, logs: &str) -> (TerminalSearchResult, Term<VoidListener>) {
        let size = crate::TerminalSize {
            cols: 80,
            rows: 40,
            cell_width: 8,
            cell_height: 16,
        };
        let mut term = Term::new(Config::default(), &size, VoidListener);
        TerminalParser::new().advance(&mut term, logs.as_bytes());
        let query = TerminalSearchQuery::new(
            pattern,
            TerminalSearchOptions {
                regex: true,
                ..Default::default()
            },
        )
        .unwrap();
        assert!(query.is_advanced());
        assert!(!query.across_lines);
        let mut scan = ScrollbackScan::new(&term, size.cols, &query);
        while !scan.advance(|| &term, &|| false) {}
        (scan.finish(&|| false), term)
    }

    #[cfg(not(target_family = "wasm"))]
    #[test]
    fn unordered_log_conditions_match_only_complete_logical_lines() {
        let (result, term) = scan_logs(
            r"^(?=.*\bERROR\b)(?=.*\buser=alice\b)(?=.*\benv=prod\b).*$",
            "INFO user=alice env=prod\r\n\
             ERROR user=alice env=prod\r\n\
             ERROR user=bob env=prod\r\n\
             env=prod ERROR user=alice\r\n\
             user=alice env=prod ERROR\r\n\
             ERROR user=alice env=test",
        );
        assert_eq!(result.limit_error, None);
        let hits = result.resolve(|| &term);
        assert_eq!(
            hits.iter()
                .map(|hit| (hit.line, hit.start_col, hit.end_col))
                .collect::<Vec<_>>(),
            [(1, 0, 25), (3, 0, 25), (4, 0, 25)]
        );
    }

    #[cfg(not(target_family = "wasm"))]
    #[test]
    fn backtrack_limit_stops_before_the_next_log_line() {
        let logs = format!("abc\r\n{}\r\nabc", "ab".repeat(28));
        let (result, term) = scan_logs(r"(?i)(a|b|ab)*(?>c)", &logs);
        assert_eq!(result.limit_error, Some(UserRegexError::BacktrackLimit));
        let hits = result.resolve(|| &term);
        assert_eq!(hits.iter().map(|hit| hit.line).collect::<Vec<_>>(), [0]);
    }

    #[test]
    #[cfg(target_pointer_width = "64")]
    fn search_columns_preserve_offsets_beyond_u32() {
        let mut map = ColumnMap::default();
        map.push((0, 0, 2));
        map.push((u32::MAX as usize + 1, 2, 3));
        assert_eq!(map.preceding(0), Some((0, 0, 2)));
        assert_eq!(map.preceding(u32::MAX as usize), Some((0, 0, 2)));
        assert_eq!(
            map.preceding(u32::MAX as usize + 1),
            Some((4_294_967_296, 2, 3))
        );
    }

    #[test]
    fn search_clamps_requested_columns_to_the_stored_row() {
        let mut grid = oxideterm_terminal_engine::grid::Grid::<Cell>::new(2, 80, 10);
        grid[Line(0)]
            .cell_mut(oxideterm_terminal_engine::index::Column(0))
            .c = 'a';
        grid.scroll_up(&(Line(0)..Line(2)), 1);
        let mut text = String::new();
        SearchRow::from_grid(&grid[Line(-1)], 160, false, &mut text);
        assert_eq!(text, format!("a{}", " ".repeat(79)));

        let query = TerminalSearchQuery::new("a", TerminalSearchOptions::default()).unwrap();
        let mut result = TerminalSearchResult {
            rows: Vec::new(),
            matches: Vec::new(),
            cols: 80,
            trim_padding: false,
            context_required: false,
            limit_error: None,
        };
        text.clear();
        let mut row = SearchRow::from_grid(&grid[Line(-1)], 80, false, &mut text);
        row.line = -1;
        result.scan_text(
            &mut text,
            &mut vec![row],
            &query,
            &mut MatchBudget::for_profile(RegexProfile::TerminalSearch),
            &|| false,
        );
        assert_eq!(result.matches[0].ranges[0].start_col, 0);
        assert_eq!(result.matches[0].ranges[0].end_col, 1);
        assert!(!result.matches[0].ranges.spilled());
        assert!(result.rows[0].live.is_none());
    }
}
