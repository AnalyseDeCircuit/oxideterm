// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    TerminalLogicalContext, TerminalLogicalContextRow, TerminalLogicalMember, TerminalSnapshot,
};
use oxideterm_terminal_engine::{
    event::EventListener,
    grid::Dimensions,
    index::Line,
    screen::{Term, cell::Flags},
};
use std::{
    collections::hash_map::DefaultHasher,
    hash::{Hash, Hasher},
    sync::{Arc, OnceLock},
};
use zeroize::Zeroizing;

// Freeze groups of rows instead of retaining chains of previous snapshots.
// A short logical line only uses the inline tail.
const SEGMENT_ROWS: usize = 64;

/// Incremental URL candidate check across physical rows and history segments.
#[derive(Clone, Copy, Default)]
pub struct HttpProbe(u8);

impl HttpProbe {
    pub fn found(&self) -> bool {
        self.0 == 8
    }

    pub fn push(&mut self, ch: char) {
        if self.found() {
            return;
        }
        // The optional s joins the same colon transition for both schemes.
        self.0 = match (self.0, ch) {
            (0, 'h') => 1,
            (1, 't') => 2,
            (2, 't') => 3,
            (3, 'p') => 4,
            (4, 's') => 5,
            (4 | 5, ':') => 6,
            (6, '/') => 7,
            (7, '/') => 8,
            (_, 'h') => 1,
            _ => 0,
        };
    }
}

#[derive(Default)]
struct Segment {
    bytes: Zeroizing<String>,
    members: Vec<TerminalLogicalMember>,
    signature: u64,
    probe: HttpProbe,
}

impl Segment {
    fn finish(&mut self, previous: Option<&Self>) {
        let mut hash = DefaultHasher::new();
        if let Some(previous) = previous {
            previous.signature.hash(&mut hash);
            self.probe = previous.probe;
        }
        self.bytes.hash(&mut hash);
        self.signature = hash.finish();
        // Carry a partial scheme over the seam without joining archived text.
        if !self.probe.found() && (self.probe.0 != 0 || self.bytes.contains('h')) {
            for ch in self.bytes.chars() {
                self.probe.push(ch);
                if self.probe.found() {
                    break;
                }
            }
        }
    }
}

/// Immutable row groups and one lazily materialized view shared by consumers.
#[derive(Default)]
pub struct TerminalLogicalText {
    frozen: Vec<Arc<Segment>>,
    tail: Segment,
    joined: OnceLock<Zeroizing<String>>,
}

impl TerminalLogicalText {
    fn segment(&self, index: usize) -> &Segment {
        self.frozen.get(index).map_or(&self.tail, Arc::as_ref)
    }

    pub fn member(&self, row: usize) -> &TerminalLogicalMember {
        &self.segment(row / SEGMENT_ROWS).members[row % SEGMENT_ROWS]
    }

    fn rows(&self) -> usize {
        self.frozen.len() * SEGMENT_ROWS + self.tail.members.len()
    }

    fn prefix(old: &Self, rows: usize) -> Self {
        let complete = rows / SEGMENT_ROWS;
        let mut next = Self {
            frozen: old.frozen[..complete].to_vec(),
            ..Self::default()
        };
        let count = rows % SEGMENT_ROWS;
        if count != 0 {
            let last = old.segment(complete);
            let bytes = old.member(rows).byte_start - last.members[0].byte_start;
            next.tail.bytes.push_str(&last.bytes[..bytes]);
            next.tail.members.extend_from_slice(&last.members[..count]);
        }
        next
    }

    fn start_row(&mut self, member: TerminalLogicalMember) {
        if self.tail.members.len() == SEGMENT_ROWS {
            self.tail.finish(self.frozen.last().map(Arc::as_ref));
            self.frozen.push(Arc::new(std::mem::take(&mut self.tail)));
        }
        self.tail.members.push(member);
    }

    pub fn may_have_url(&self) -> bool {
        self.tail.probe.found()
    }

    pub fn as_str(&self) -> &str {
        if self.frozen.is_empty() {
            return &self.tail.bytes;
        }
        self.joined.get_or_init(|| {
            let len = self.tail.members[0].byte_start + self.tail.bytes.len();
            let mut text = Zeroizing::new(String::with_capacity(len));
            for segment in &self.frozen {
                text.push_str(&segment.bytes);
            }
            text.push_str(&self.tail.bytes);
            text
        })
    }
}

impl std::ops::Deref for TerminalLogicalText {
    type Target = str;
    fn deref(&self) -> &str {
        self.as_str()
    }
}

pub(crate) fn capture<T: EventListener>(
    term: &Term<T>,
    snapshot: &mut TerminalSnapshot,
    prior: Option<&TerminalSnapshot>,
) {
    let mut contexts = Vec::new();
    capture_window(
        term,
        snapshot,
        prior,
        0..snapshot.lines.len(),
        &mut contexts,
    );
    snapshot.logical_context = contexts;
}

/// Ranges start and end at logical boundaries in both frames. The caller
/// verified the history prefix, viewport and source geometry before reuse.
pub(crate) fn capture_edits<T: EventListener>(
    term: &Term<T>,
    snapshot: &mut TerminalSnapshot,
    prior: &TerminalSnapshot,
    ranges: &[std::ops::Range<usize>],
) {
    let history = snapshot.scrollback_lines;
    let mut retained = prior.logical_context.iter().peekable();
    let mut contexts = Vec::with_capacity(prior.logical_context.len());
    for range in ranges {
        while retained
            .peek()
            .is_some_and(|c| c.end_line < history + range.start)
        {
            contexts.push(Arc::clone(retained.next().unwrap()));
        }
        while retained
            .peek()
            .is_some_and(|c| c.start_line < history + range.end)
        {
            retained.next();
        }
        capture_window(term, snapshot, Some(prior), range.clone(), &mut contexts);
    }
    contexts.extend(retained.cloned());
    snapshot.logical_context = contexts;
}

pub(crate) fn capture_window<T: EventListener>(
    term: &Term<T>,
    snapshot: &TerminalSnapshot,
    prior: Option<&TerminalSnapshot>,
    range: std::ops::Range<usize>,
    contexts: &mut Vec<Arc<TerminalLogicalContext>>,
) {
    let history = term.grid().history_size() as i32;
    let screen_end = term.screen_lines() as i32;
    let offset = snapshot.display_offset as i32;
    let visible_start = range.start as i32 - offset;
    let visible_end = (range.end as i32 - offset).min(screen_end);
    let wraps = |line: i32| {
        term.grid()[Line(line)]
            .last()
            .is_some_and(|cell| cell.flags.contains(Flags::WRAPLINE))
    };
    let previous = prior.map_or(&[][..], |frame| frame.logical_context.as_slice());
    // A wrapped line may extend through thousands of archived rows. Only
    // skip immutable history, never the writable rows of the preceding frame.
    let anchor = prior
        .and_then(|frame| frame.row_reuse.as_deref())
        .and_then(|old| {
            if old.history.0 != term.history_identity()
                || old.history.1 != term.history_switches()
                || old.prefix != term.grid().history_prefix_stamp()
                || old.history_len > history as usize
                || old.history_len == 0
            {
                return None;
            }
            previous
                .iter()
                .find(|c| {
                    c.cols == snapshot.cols
                        && c.start_line < old.history_len
                        && c.end_line >= old.history_len
                })
                .map(|c| (old.history_len as i32 - history, c))
        });
    let mut current = visible_start;
    while current < visible_end {
        if !wraps(current) && (current == -history || !wraps(current - 1)) {
            current += 1;
            continue;
        }
        let mut start = current;
        let mut prefix = None;
        while start > -history && wraps(start - 1) {
            if let Some((limit, context)) = anchor
                && start == limit
            {
                let head = context.start_line as i32 - history;
                prefix = Some((context, (start - head) as usize));
                start = head;
                break;
            }
            start -= 1;
        }
        let mut end = current + 1;
        while end < screen_end && wraps(end - 1) {
            end += 1;
        }
        let start_at_history_boundary = start == -history;
        // Validate every member not already certified by the grid's history stamp.
        let skipped = prefix.map_or(0, |(_, count)| count);
        let reusable = previous.iter().find(|context| {
            context.cols == snapshot.cols
                && prefix.is_none_or(|(old, _)| Arc::ptr_eq(old, context))
                && context.start_at_history_boundary == start_at_history_boundary
                && context.text.rows() == (end - start) as usize
                && (start + skipped as i32..end).all(|line| {
                    let member = context.text.member((line - start) as usize);
                    let row = &term.grid()[Line(line)];
                    member.source_id == row.identity() && member.revision == row.revision()
                })
        });
        let first = (history + start) as usize;
        let last = (history + end - 1) as usize;
        let active = (start..end).contains(&term.grid().cursor.point.line.0);
        let stop = end.min(visible_end);
        let visible_count = (stop - current) as usize;
        if let Some(context) = reusable
            && context.start_line == first
            && context.end_line == last
            && context.active_input == active
            && context.rows.len() == visible_count
            && context
                .rows
                .iter()
                .zip(current..stop)
                .all(|(mapped, line)| mapped.source_id == term.grid()[Line(line)].identity())
        {
            contexts.push(Arc::clone(context));
            current = end;
            continue;
        }

        let mut rows = Vec::with_capacity(visible_count);
        let mut built = reusable.is_none().then(|| {
            prefix.map_or_else(TerminalLogicalText::default, |(old, count)| {
                TerminalLogicalText::prefix(&old.text, count)
            })
        });
        let begin = if reusable.is_some() {
            current
        } else {
            start + skipped as i32
        };
        let limit = if reusable.is_some() { stop } else { end };
        let mut offset = prefix.map_or(0, |(old, count)| old.text.member(count).byte_start);
        for line in begin..limit {
            let row = &term.grid()[Line(line)];
            let source_id = row.identity();
            if let Some(context) = reusable {
                if let Some(mapped) = context.rows.iter().find(|m| m.source_id == source_id) {
                    rows.push(mapped.clone());
                    continue;
                }
                offset = context.text.member((line - start) as usize).byte_start;
            }
            let mut bytes = built.as_mut().map(|text| {
                text.start_row(TerminalLogicalMember {
                    source_id,
                    revision: row.revision(),
                    byte_start: offset,
                });
                &mut text.tail.bytes
            });
            // Only visible members need column maps. Record offsets as we
            // append the original scalars, never by decoding the row twice.
            let visible = (current..stop).contains(&line);
            let mut columns = if visible {
                Vec::with_capacity(snapshot.cols)
            } else {
                Vec::new()
            };
            for (col, cell) in row.iter().enumerate().take(snapshot.cols) {
                if cell.flags.intersects(
                    Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER | Flags::MULTI_SPACER,
                ) {
                    continue;
                }
                let mut append = |ch: char| {
                    if visible {
                        columns.push((offset, col));
                    }
                    if let Some(text) = bytes.as_mut() {
                        text.push(ch);
                    }
                    offset += ch.len_utf8();
                };
                append(if cell.c == '\0' { ' ' } else { cell.c });
                if let Some(extra) = cell.zerowidth() {
                    for &ch in extra {
                        append(ch);
                    }
                }
            }
            if visible {
                let mut hash = DefaultHasher::new();
                columns.hash(&mut hash);
                rows.push(TerminalLogicalContextRow {
                    source_id,
                    column_signature: hash.finish(),
                    columns: Arc::new(columns),
                });
            }
        }
        let (text, signature) = if let Some(mut text) = built {
            text.tail.finish(text.frozen.last().map(Arc::as_ref));
            let mut hash = DefaultHasher::new();
            text.tail.signature.hash(&mut hash);
            start_at_history_boundary.hash(&mut hash);
            (Arc::new(text), hash.finish())
        } else {
            let old = reusable.expect("a borrowed context owns the unchanged text");
            (old.text.clone(), old.signature)
        };
        contexts.push(Arc::new(TerminalLogicalContext {
            text,
            signature,
            mapping_signature: TerminalLogicalContextRow::mapping_signature(&rows),
            cols: snapshot.cols,
            start_line: first,
            end_line: last,
            active_input: active,
            start_at_history_boundary,
            rows,
        }));
        current = end;
    }
}
