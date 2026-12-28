use super::TerminalSearchSource;
use crate::TerminalSearchMatch;
use oxideterm_terminal_engine::{
    grid::{Dimensions, Grid, Row},
    index::Line,
    screen::{
        TermMode,
        cell::{Cell, CellRef, Flags},
    },
};
use std::collections::{BTreeMap, VecDeque};
use zeroize::Zeroizing;

// Charge wrap probes and searched cells even on a miss. Context extraction has its
// own allowance so matches at the scan boundary can still return neighboring rows.
const SCAN_WORK: usize = 128 * 1024;
const MAX_RANGES: usize = 4096;

pub struct TerminalFindContextRow {
    pub line: i32,
    pub start_col: usize,
    pub text: Zeroizing<String>,
    pub soft_wrapped: bool,
    pub truncated: bool,
}

pub struct TerminalFindResult {
    pub matches: Vec<TerminalSearchMatch>,
    pub context: Vec<TerminalFindContextRow>,
    pub alternate: bool,
    pub truncated: bool,
}

impl TerminalSearchSource {
    /// Match coordinates and text come from the same grid revision, independent of view scrolling.
    pub fn find_literal(
        &self,
        query: &str,
        primary: bool,
        context_lines: Option<u8>,
        limit: usize,
        byte_limit: usize,
        cancelled: &dyn Fn() -> bool,
    ) -> Option<TerminalFindResult> {
        let pattern = Literal::new(query.trim());
        let term = self.term.lock();
        let alternate = !primary && term.mode().contains(TermMode::ALT_SCREEN);
        let grid = if primary {
            term.primary_grid()
        } else {
            term.grid()
        };
        let bottom = grid.screen_lines() as i32;
        let top = -(grid.history_size() as i32);
        let newest = context_lines.is_some();
        let mut result = TerminalFindResult {
            matches: Vec::new(),
            context: Vec::new(),
            alternate,
            truncated: false,
        };
        if pattern.chars.is_empty() || limit == 0 {
            return Some(result);
        }
        let mut cursor = if newest { bottom } else { top };
        let mut matched_positions = VecDeque::with_capacity(pattern.chars.len());
        let mut work = SCAN_WORK;
        let mut ranges = 0;
        'scan: while if newest {
            cursor > top
        } else {
            cursor < bottom
        } {
            if cancelled() {
                return None;
            }
            // Scan logical lines from the requested end; within a wrapped line retain the same
            // non-overlapping literal match boundaries as a forward search.
            let (first, end) = if newest {
                let mut first = cursor - 1;
                while first > top && wrapped(&grid[Line(first - 1)]) {
                    if cancelled() {
                        return None;
                    }
                    if work == 0 {
                        result.truncated = true;
                        break 'scan;
                    }
                    work -= 1;
                    first -= 1;
                }
                (first, cursor)
            } else {
                let mut end = cursor + 1;
                while end < bottom && wrapped(&grid[Line(end - 1)]) {
                    if cancelled() {
                        return None;
                    }
                    if work == 0 {
                        result.truncated = true;
                        break;
                    }
                    work -= 1;
                    end += 1;
                }
                (cursor, end)
            };
            cursor = if newest { first } else { end };
            matched_positions.clear();
            let capacity = limit - result.matches.len();
            let mut group: VecDeque<TerminalSearchMatch> = VecDeque::new();
            'group: for line in first..end {
                if cancelled() {
                    return None;
                }
                let row = &grid[Line(line)];
                // A match cannot begin in an implicit tail that lacks its first character.
                // Keep enough columns for a match that began in the stored prefix.
                let columns = if !wrapped(row)
                    && row.last().is_some_and(|cell| {
                        cell.zerowidth().is_none_or(<[char]>::is_empty)
                            && cell_chars(cell).next() != Some(pattern.chars[0])
                    }) {
                    row.len()
                        .min(row.stored_columns().saturating_add(pattern.chars.len()))
                } else {
                    row.len()
                };
                for (col, cell) in row.iter().take(columns).enumerate() {
                    if work == 0 {
                        if newest {
                            group.clear();
                        }
                        result.truncated = true;
                        break 'group;
                    }
                    work -= 1;
                    if spacer(cell) {
                        continue;
                    }
                    let end_col = (col
                        + if let Some(block) = cell.sized() {
                            usize::from(block.cols)
                        } else if cell.flags.contains(Flags::WIDE_CHAR) {
                            2
                        } else {
                            1
                        })
                    .min(grid.columns());
                    for (index, ch) in cell_chars(cell).enumerate() {
                        if index > 0 {
                            if work == 0 {
                                if newest {
                                    group.clear();
                                }
                                result.truncated = true;
                                break 'group;
                            }
                            work -= 1;
                        }
                        if !pattern.advance(ch, (line, col, end_col), &mut matched_positions) {
                            continue;
                        }
                        if group.len() == capacity {
                            result.truncated = true;
                            if !newest || capacity == 0 {
                                break 'group;
                            }
                            ranges -= group.pop_front().unwrap().ranges.len();
                        }
                        // Only the matched characters need a coordinate map, even when the
                        // entire scrollback consists of one soft-wrapped logical line.
                        if let Some(hit) = TerminalSearchMatch::from_cell_map(
                            matched_positions.make_contiguous(),
                            0,
                            pattern.chars.len(),
                            grid.columns(),
                        ) {
                            if ranges + hit.ranges.len() > MAX_RANGES {
                                result.truncated = true;
                                if !newest {
                                    break 'group;
                                }
                                while ranges + hit.ranges.len() > MAX_RANGES {
                                    let Some(old) = group.pop_front() else {
                                        break 'group;
                                    };
                                    ranges -= old.ranges.len();
                                }
                            }
                            ranges += hit.ranges.len();
                            group.push_back(hit);
                        }
                        matched_positions.clear();
                    }
                }
            }
            if newest {
                result.matches.extend(group.into_iter().rev());
            } else {
                result.matches.extend(group);
            }
            if result.truncated {
                break;
            }
        }
        if let Some(radius) = context_lines {
            let mut rows = BTreeMap::new();
            let mut remaining = byte_limit;
            let mut context_work = SCAN_WORK;
            // Newer hits have first claim on the shared byte budget. A row appears only once
            // even if several matched spans or neighboring context windows cover it.
            for hit in &result.matches {
                if cancelled() {
                    return None;
                }
                for range in &hit.ranges {
                    add_row(
                        grid,
                        range.line,
                        Some(range.start_col),
                        &mut remaining,
                        &mut context_work,
                        &mut rows,
                        &mut result.truncated,
                    );
                }
                let first = hit.line;
                let last = hit.ranges.last().map_or(first, |r| r.line);
                for distance in 1..=i32::from(radius) {
                    for line in [
                        first.saturating_sub(distance),
                        last.saturating_add(distance),
                    ] {
                        if (top..bottom).contains(&line) {
                            add_row(
                                grid,
                                line,
                                None,
                                &mut remaining,
                                &mut context_work,
                                &mut rows,
                                &mut result.truncated,
                            );
                        }
                    }
                }
                if remaining == 0 && result.truncated {
                    break;
                }
            }
            result.context = rows.into_values().collect();
        }
        Some(result)
    }
}

#[cfg(test)]
mod tests {
    use crate::TerminalSession;

    #[test]
    fn bounded_terminal_find_charges_combining_context_characters() {
        let mut term = TerminalSession::recording_playback(16, 3, Default::default(), 10);
        term.feed_recording_output(
            ("x".to_owned() + &"\u{301}".repeat(64) + "\r\nmatch").as_bytes(),
        );
        let source = term.search_source().unwrap();
        let term = source.term.lock();
        let mut rows = Default::default();
        let mut truncated = false;
        let mut work = 4;
        super::add_row(
            term.grid(),
            0,
            None,
            &mut 256,
            &mut work,
            &mut rows,
            &mut truncated,
        );
        assert_eq!(rows[&0].text.as_str(), "x\u{301}\u{301}\u{301}");
        assert!(rows[&0].truncated && truncated);
        assert_eq!(work, 0);
    }

    #[test]
    fn bounded_terminal_find_marks_partial_scans_and_retains_wrapped_coordinates() {
        let mut term = TerminalSession::recording_playback(32, 8, Default::default(), 10000);
        term.feed_recording_output("ab".repeat(150000).as_bytes());
        term.feed_recording_output(b"\r\n");
        term.feed_recording_output((".".repeat(30) + "needle").as_bytes());
        let source = term.search_source().unwrap();
        for context in [None, Some(0)] {
            let miss = source
                .find_literal("missing", true, context, 500, 256 * 1024, &|| false)
                .unwrap();
            assert!(miss.matches.is_empty() && miss.truncated);
        }
        let result = source
            .find_literal("needle", true, Some(0), 1, 256, &|| false)
            .unwrap();
        assert_eq!(
            result.matches[0]
                .ranges
                .iter()
                .map(|r| (r.start_col, r.end_col))
                .collect::<Vec<_>>(),
            [(30, 32), (0, 4)]
        );
        assert!(result.truncated);
    }

    #[test]
    fn bounded_terminal_find_reads_the_latest_primary_context_without_repeating_shared_rows() {
        let mut session = TerminalSession::recording_playback(32, 8, Default::default(), 100);
        session.feed_recording_output(
            b"old ERR\r\nbefore\r\nnew ERR 1\r\nmiddle\r\nnew ERR 2\r\nafter",
        );
        session.feed_recording_output(b"\x1b[?1049h\x1b[Hlive ERR");
        let source = session.search_source().unwrap();
        let find = |primary, radius, limit, bytes| {
            source
                .find_literal("ERR", primary, radius, limit, bytes, &|| false)
                .unwrap()
        };
        let old_order = find(true, None, 1, 256);
        assert_eq!(
            (old_order.matches[0].line, old_order.matches[0].start_col),
            (0, 4)
        );
        assert!(old_order.context.is_empty());
        let recent = find(true, Some(1), 2, 256);
        assert!(recent.truncated);
        assert_eq!(
            recent.matches.iter().map(|m| m.line).collect::<Vec<_>>(),
            [4, 2]
        );
        assert_eq!(
            recent
                .context
                .iter()
                .map(|r| (r.line, r.text.as_str()))
                .collect::<Vec<_>>(),
            [
                (1, "before"),
                (2, "new ERR 1"),
                (3, "middle"),
                (4, "new ERR 2"),
                (5, "after")
            ]
        );
        let clipped = find(true, Some(0), 1, 5);
        assert_eq!(
            (
                clipped.context[0].start_col,
                clipped.context[0].text.as_str(),
                clipped.context[0].truncated
            ),
            (4, "ERR 2", true)
        );
        let active = find(false, Some(0), 1, 256);
        assert_eq!(
            (active.alternate, active.context[0].text.as_str()),
            (true, "live ERR")
        );

        // Repeated nonblank cells are cheap for the grid to retain, but their
        // full text still counts towards the public history snapshot limit.
        let mut large = TerminalSession::recording_playback(4096, 8, Default::default(), 5000);
        let block = format!("{}\r\n", "p".repeat(4096)).repeat(32);
        for _ in 0..128 {
            large.feed_recording_output(block.as_bytes());
        }
        for number in 1..=500 {
            large.feed_recording_output(format!("ERR {number:03}\r\n").as_bytes());
        }
        large.feed_recording_output(b"request 91\r\nERR 501 E_TIMEOUT\r\nretry after 3s\r\n");
        large.feed_recording_output("progress\r\n".repeat(8).as_bytes());
        assert_eq!(
            large
                .history_capture(false, false, None, 16 * 1024 * 1024, &|| false)
                .err(),
            Some(crate::TerminalHistoryError::TooLarge),
        );
        let source = large.search_source().unwrap();
        let find = |radius| {
            source
                .find_literal("ERR", true, radius, 500, 256 * 1024, &|| false)
                .unwrap()
        };
        let earliest = find(None);
        assert_eq!(
            earliest.matches.iter().map(|m| m.line).collect::<Vec<_>>(),
            (-504..=-5).collect::<Vec<_>>()
        );
        let newest = find(Some(1));
        assert_eq!(
            newest.matches.iter().map(|m| m.line).collect::<Vec<_>>(),
            std::iter::once(-3)
                .chain((-503..=-5).rev())
                .collect::<Vec<_>>()
        );
        assert!(newest.truncated);
        assert_eq!(
            newest
                .context
                .iter()
                .filter(|r| (-4..=-2).contains(&r.line))
                .map(|r| (r.line, r.text.as_str()))
                .collect::<Vec<_>>(),
            [
                (-4, "request 91"),
                (-3, "ERR 501 E_TIMEOUT"),
                (-2, "retry after 3s")
            ],
        );
    }
}

fn wrapped(row: &Row<Cell>) -> bool {
    row.last()
        .is_some_and(|cell| cell.flags.contains(Flags::WRAPLINE))
}

fn spacer(cell: CellRef<'_>) -> bool {
    cell.flags
        .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER | Flags::MULTI_SPACER)
}

fn cell_chars(cell: CellRef<'_>) -> impl Iterator<Item = char> {
    std::iter::once(if cell.c == '\0' { ' ' } else { cell.c })
        .chain(cell.zerowidth().into_iter().flatten().copied())
}

struct Literal {
    chars: Zeroizing<Vec<char>>,
    failure: Vec<usize>,
}

impl Literal {
    fn new(query: &str) -> Self {
        let chars = Zeroizing::new(query.chars().collect::<Vec<_>>());
        let mut failure = vec![0; chars.len()];
        for i in 1..chars.len() {
            let mut n = failure[i - 1];
            while n > 0 && chars[i] != chars[n] {
                n = failure[n - 1];
            }
            failure[i] = n + usize::from(chars[i] == chars[n]);
        }
        Self { chars, failure }
    }

    fn advance(
        &self,
        ch: char,
        position: (i32, usize, usize),
        positions: &mut VecDeque<(i32, usize, usize)>,
    ) -> bool {
        if positions.is_empty() && self.chars[0] != ch {
            return false;
        }
        let mut n = positions.len();
        while n > 0 && self.chars[n] != ch {
            n = self.failure[n - 1];
        }
        if positions.len() != n {
            positions.drain(..positions.len() - n);
        }
        if self.chars[n] == ch {
            positions.push_back(position);
        }
        positions.len() == self.chars.len()
    }
}

fn add_row(
    grid: &Grid<Cell>,
    line: i32,
    match_col: Option<usize>,
    remaining: &mut usize,
    work: &mut usize,
    rows: &mut BTreeMap<i32, TerminalFindContextRow>,
    truncated: &mut bool,
) {
    if rows.contains_key(&line) {
        return;
    }
    let row = &grid[Line(line)];
    let soft_wrapped = wrapped(row);
    let columns = if !soft_wrapped
        && row.last().is_some_and(|cell| {
            matches!(cell.c, ' ' | '\0') && cell.zerowidth().is_none_or(<[char]>::is_empty)
        }) {
        row.stored_columns()
    } else {
        row.len()
    };
    // Give the match first claim on both budgets. Include its prefix only if it fits in full.
    let hit = match_col.unwrap_or(0).min(columns);
    let mut extract = |start, end, limit: usize, trim_tail: bool| {
        let mut text = Zeroizing::new(String::new());
        let mut spaces = 0usize;
        for cell in row.iter().skip(start).take(end - start) {
            if *work == 0 {
                return (text, true);
            }
            if spacer(cell) {
                *work -= 1;
                continue;
            }
            let partial_cell = cell.zerowidth().map_or(0, <[char]>::len) >= *work;
            for ch in cell_chars(cell).take(*work) {
                *work -= 1;
                if trim_tail && ch == ' ' {
                    spaces += 1;
                    continue;
                }
                let room = limit - text.len();
                text.extend(std::iter::repeat_n(' ', spaces.min(room)));
                if ch.len_utf8() > limit - text.len() {
                    return (text, true);
                }
                spaces = 0;
                text.push(ch);
            }
            if partial_cell {
                return (text, true);
            }
        }
        (text, false)
    };
    let (mut text, mut clipped) = extract(hit, columns, *remaining, !soft_wrapped);
    let mut start_col = hit;
    if hit != 0 && !clipped {
        let (mut prefix, lost) = extract(
            0,
            hit,
            *remaining - text.len(),
            !soft_wrapped && text.is_empty(),
        );
        if lost {
            clipped = true;
        } else {
            prefix.push_str(&text);
            text = prefix;
            start_col = 0;
        }
    }
    if text.is_empty() && clipped {
        *truncated = true;
        return;
    }
    *remaining -= text.len();
    *truncated |= clipped;
    rows.insert(
        line,
        TerminalFindContextRow {
            line,
            start_col,
            text,
            soft_wrapped,
            truncated: clipped,
        },
    );
}
