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
    sync::Arc,
};

pub(crate) fn capture<T: EventListener>(term: &Term<T>, snapshot: &mut TerminalSnapshot) {
    let history = term.grid().history_size() as i32;
    let screen_end = term.screen_lines() as i32;
    let visible_start = -(snapshot.display_offset as i32);
    let visible_end = (visible_start + snapshot.lines.len() as i32).min(screen_end);
    let wraps = |line: i32| {
        term.grid()[Line(line)]
            .last()
            .is_some_and(|cell| cell.flags.contains(Flags::WRAPLINE))
    };
    let previous = std::mem::take(&mut snapshot.logical_context);
    // A wrapped line may extend through thousands of archived rows. Only
    // skip immutable history, never the writable rows of the preceding frame.
    let anchor = snapshot.row_reuse.as_deref().and_then(|old| {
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
    let mut contexts = Vec::new();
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
                && context.members.len() == (end - start) as usize
                && context
                    .members
                    .iter()
                    .skip(skipped)
                    .zip(start + skipped as i32..end)
                    .all(|(member, line)| {
                        let row = &term.grid()[Line(line)];
                        member.source_id == row.identity() && member.revision == row.revision()
                    })
        });
        let (text, members, signature) = if let Some(context) = reusable {
            (
                context.text.clone(),
                context.members.clone(),
                context.signature,
            )
        } else {
            // Snapshot-owned text is zeroized when the last reader releases it.
            let mut text = zeroize::Zeroizing::new(String::new());
            let mut members = Vec::with_capacity((end - start) as usize);
            if let Some((old, count)) = prefix {
                let bytes = old.members[count].byte_start;
                text.reserve(bytes + (end - start - count as i32) as usize * snapshot.cols);
                text.push_str(&old.text[..bytes]);
                members.extend_from_slice(&old.members[..count]);
            }
            for line in start + skipped as i32..end {
                let row = &term.grid()[Line(line)];
                members.push(TerminalLogicalMember {
                    source_id: row.identity(),
                    revision: row.revision(),
                    byte_start: text.len(),
                });
                for cell in row.iter().take(snapshot.cols) {
                    if cell
                        .flags
                        .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
                    {
                        continue;
                    }
                    text.push(if cell.c == '\0' { ' ' } else { cell.c });
                    if let Some(extra) = cell.zerowidth() {
                        text.extend(extra.iter().copied());
                    }
                }
            }
            let mut hasher = DefaultHasher::new();
            text.hash(&mut hasher);
            start_at_history_boundary.hash(&mut hasher);
            (Arc::new(text), Arc::new(members), hasher.finish())
        };
        let rows = (current..end.min(visible_end))
            .map(|line| {
                let row = &term.grid()[Line(line)];
                let columns = reusable
                    .and_then(|context| {
                        context
                            .rows
                            .iter()
                            .find(|mapped| mapped.source_id == row.identity())
                    })
                    .map(|mapped| mapped.columns.clone())
                    .unwrap_or_else(|| {
                        let mut byte = members[(line - start) as usize].byte_start;
                        let mut columns = Vec::new();
                        for (col, cell) in row.iter().enumerate().take(snapshot.cols) {
                            if cell.flags.intersects(
                                Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER,
                            ) {
                                continue;
                            }
                            columns.push((byte, col));
                            byte += if cell.c == '\0' { 1 } else { cell.c.len_utf8() };
                            if let Some(extra) = cell.zerowidth() {
                                for &ch in extra {
                                    columns.push((byte, col));
                                    byte += ch.len_utf8();
                                }
                            }
                        }
                        Arc::new(columns)
                    });
                TerminalLogicalContextRow {
                    source_id: row.identity(),
                    columns,
                }
            })
            .collect();
        contexts.push(Arc::new(TerminalLogicalContext {
            text,
            members,
            signature,
            cols: snapshot.cols,
            start_line: (history + start) as usize,
            end_line: (history + end - 1) as usize,
            active_input: (start..end).contains(&term.grid().cursor.point.line.0),
            start_at_history_boundary,
            rows,
        }));
        current = end;
    }
    snapshot.logical_context = contexts;
}
