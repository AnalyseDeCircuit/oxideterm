use std::collections::{BTreeMap, btree_map::Entry};

use crate::metrics::terminal_row_timestamp_identity;
use oxideterm_terminal_emulator::{TerminalRow, TerminalSnapshot};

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
        // Timestamp visibility can change after output scrolls away. Keep
        // the original modification time without a second tree lookup.
        match store.entries.entry(key) {
            Entry::Occupied(mut slot) => {
                let timestamp = slot.get_mut();
                if timestamp.source_signature == row.signature {
                    continue;
                }
                if timestamp.source_signature ^ row.signature == 1 {
                    // The row model toggles only bit zero for active input.
                    timestamp.source_signature = row.signature;
                    continue;
                }
                if let Some(signature) = row.timestamp_signature.map(|s| s.digest) {
                    if timestamp.signature != signature {
                        timestamp.millis = millis;
                        timestamp.signature = signature;
                    }
                    timestamp.source_signature = row.signature;
                } else {
                    slot.remove();
                }
            }
            Entry::Vacant(slot) => {
                if let Some(signature) = row.timestamp_signature.map(|s| s.digest) {
                    slot.insert(TerminalRowTimestamp {
                        millis,
                        signature,
                        source_signature: row.signature,
                    });
                }
            }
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
