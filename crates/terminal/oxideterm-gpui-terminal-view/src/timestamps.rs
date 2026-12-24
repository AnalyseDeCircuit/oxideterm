use std::{
    collections::{BTreeMap, hash_map::DefaultHasher},
    hash::{Hash, Hasher},
};

use crate::metrics::terminal_row_timestamp_identity;
use oxideterm_terminal_emulator::{TerminalCell, TerminalRow, TerminalSnapshot};

#[derive(Clone, Copy, Debug)]
pub struct TerminalRowTimestamp {
    // Capture local wall time when the row changes, not when history is revisited.
    pub millis: u32,
    pub signature: u64,
    pub source_signature: u64,
}

impl TerminalRowTimestamp {
    pub fn label(&self) -> String {
        let seconds = self.millis / 1_000;
        format!(
            "[{:02}:{:02}:{:02}.{:03}]",
            seconds / 3_600,
            seconds / 60 % 60,
            seconds % 60,
            self.millis % 1_000
        )
    }
}

/// Visual metadata follows the emulator row, independent of viewport coordinates.
#[derive(Clone, Default)]
pub struct TerminalRowTimestampStore {
    pub entries: BTreeMap<u64, TerminalRowTimestamp>,
}

impl TerminalRowTimestampStore {
    pub fn get(&self, identity: u64) -> Option<&TerminalRowTimestamp> {
        self.entries.get(&identity)
    }

    // Old frames must not hold the entire history alive or force a whole-table copy.
    pub fn for_rows(&self, rows: &[TerminalRow]) -> Self {
        let entries = rows
            .iter()
            .filter_map(|row| {
                let key = terminal_row_timestamp_identity(row);
                self.get(key).copied().map(|timestamp| (key, timestamp))
            })
            .collect();
        Self { entries }
    }

    #[cfg(test)]
    pub fn insert_millis(&mut self, identity: u64, millis: u32) {
        self.entries.insert(
            identity,
            TerminalRowTimestamp {
                millis,
                signature: 0,
                source_signature: 0,
            },
        );
    }
}

pub fn record_timestampable_snapshot_rows(
    store: &mut TerminalRowTimestampStore,
    snapshot: &TerminalSnapshot,
    millis: u32,
) {
    record_timestampable_rows(store, &snapshot.lines, millis);
}

pub fn record_timestampable_rows(
    store: &mut TerminalRowTimestampStore,
    rows: &[TerminalRow],
    millis: u32,
) {
    for row in rows {
        let key = terminal_row_timestamp_identity(row);
        if key == 0 {
            continue;
        }
        // The snapshot signature is a cheap invalidation key. Cursor-only changes
        // still fall through to the content signature comparison below.
        if store
            .entries
            .get(&key)
            .is_some_and(|timestamp| timestamp.source_signature == row.signature)
        {
            continue;
        }

        if terminal_row_has_timestamp_content(row) {
            let timestamp_signature = terminal_row_timestamp_signature(row);
            if let Some(timestamp) = store.entries.get_mut(&key) {
                if timestamp.signature != timestamp_signature {
                    timestamp.millis = millis;
                    timestamp.signature = timestamp_signature;
                }
                timestamp.source_signature = row.signature;
            } else {
                store.entries.insert(
                    key,
                    TerminalRowTimestamp {
                        millis,
                        signature: timestamp_signature,
                        source_signature: row.signature,
                    },
                );
            }
        } else {
            // Blank viewport rows are recycled later. Removing their metadata
            // prevents new output from inheriting a stale line-modification time.
            store.entries.remove(&key);
        }
    }
}

pub fn trim_row_timestamp_history(
    row_timestamps: &mut BTreeMap<u64, TerminalRowTimestamp>,
    retained_rows: usize,
) {
    // IDs are process-wide; other terminals can make them arbitrarily sparse.
    // Batch pruning bounds memory without scanning the cache on every frame.
    if row_timestamps.len() <= retained_rows.saturating_add(1024) {
        return;
    }
    while row_timestamps.len() > retained_rows {
        row_timestamps.pop_first();
    }
}

fn terminal_row_timestamp_signature(row: &TerminalRow) -> u64 {
    let mut hasher = DefaultHasher::new();
    row.wrapped.hash(&mut hasher);
    // Ignore unstyled trailing padding so a grid resize does not restamp output.
    // Styled blanks and links remain part of the content signature.
    let content_end = row.cells.iter().rposition(terminal_cell_has_content);
    let Some(content_end) = content_end else {
        return hasher.finish();
    };
    for cell in &row.cells[..=content_end] {
        cell.ch.hash(&mut hasher);
        cell.zerowidth().hash(&mut hasher);
        cell.wide.hash(&mut hasher);
        cell.fg.hash(&mut hasher);
        cell.bg.hash(&mut hasher);
        cell.attrs.hash(&mut hasher);
        cell.hyperlink().hash(&mut hasher);
    }
    hasher.finish()
}

fn terminal_row_has_timestamp_content(row: &TerminalRow) -> bool {
    row.cells.iter().any(terminal_cell_has_content)
}

/// Explicit styling and links distinguish meaningful blanks from grid padding.
fn terminal_cell_has_content(cell: &TerminalCell) -> bool {
    !cell.ch.is_whitespace()
        || !cell.zerowidth().is_empty()
        || cell.style_origin.foreground_explicit()
        || cell.style_origin.background_explicit()
        || cell.attrs != Default::default()
        || cell.hyperlink().is_some()
}
