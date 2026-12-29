use std::collections::{BTreeMap, btree_map::Entry};

use crate::metrics::terminal_row_timestamp_identity;
pub use oxideterm_settings::TerminalTimestampPrecision;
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
        self.label_with_precision(TerminalTimestampPrecision::Milliseconds)
    }

    pub fn label_with_precision(&self, precision: TerminalTimestampPrecision) -> String {
        match precision {
            TerminalTimestampPrecision::Minutes => self.minutes_label(),
            TerminalTimestampPrecision::Seconds => self.main_label(),
            TerminalTimestampPrecision::Milliseconds => {
                let seconds = self.millis / 1_000;
                format!(
                    "{:02}:{:02}:{:02}.{:03}",
                    seconds / 3_600,
                    seconds / 60 % 60,
                    seconds % 60,
                    self.millis % 1_000
                )
            }
        }
    }

    pub fn minutes_label(&self) -> String {
        let seconds = self.millis / 1_000;
        format!("{:02}:{:02}", seconds / 3_600, seconds / 60 % 60)
    }

    pub fn main_label(&self) -> String {
        let seconds = self.millis / 1_000;
        format!(
            "{:02}:{:02}:{:02}",
            seconds / 3_600,
            seconds / 60 % 60,
            seconds % 60,
        )
    }

    pub fn millis_label(&self) -> String {
        format!(".{:03}", self.millis % 1_000)
    }
}

// Store both digests at byte alignment to avoid a padding word in every tree slot.
// Native byte order is local to this cache; both full-width signatures survive.
#[derive(Clone, Copy)]
pub struct StoredTimestamp {
    millis: u32,
    signature: [u8; 8],
    source_signature: [u8; 8],
}

/// Visual metadata follows the emulator row, independent of viewport coordinates.
#[derive(Clone, Default)]
pub struct TerminalRowTimestampStore {
    pub entries: BTreeMap<u64, StoredTimestamp>,
}

impl TerminalRowTimestampStore {
    pub fn get(&self, identity: u64) -> Option<TerminalRowTimestamp> {
        self.entries
            .get(&identity)
            .map(|stamp| TerminalRowTimestamp {
                millis: stamp.millis,
                signature: u64::from_ne_bytes(stamp.signature),
                source_signature: u64::from_ne_bytes(stamp.source_signature),
            })
    }

    pub fn storage_bytes(&self) -> usize {
        self.entries.len() * (size_of::<u64>() + size_of::<StoredTimestamp>())
    }

    // Old frames must not hold the entire history alive or force a whole-table copy.
    pub fn for_rows(&self, rows: &[TerminalRow]) -> Self {
        let entries = rows
            .iter()
            .filter_map(|row| {
                let key = terminal_row_timestamp_identity(row);
                self.entries
                    .get(&key)
                    .copied()
                    .map(|timestamp| (key, timestamp))
            })
            .collect();
        Self { entries }
    }

    #[cfg(test)]
    pub fn insert_millis(&mut self, identity: u64, millis: u32) {
        self.entries.insert(
            identity,
            StoredTimestamp {
                millis,
                signature: [0; 8],
                source_signature: [0; 8],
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
                let source = u64::from_ne_bytes(timestamp.source_signature);
                if source == row.signature {
                    continue;
                }
                if source ^ row.signature == 1 {
                    // The row model toggles only bit zero for active input.
                    timestamp.source_signature = row.signature.to_ne_bytes();
                    continue;
                }
                if let Some(signature) = row.timestamp_signature.map(|s| s.digest) {
                    if timestamp.signature != signature.to_ne_bytes() {
                        timestamp.millis = millis;
                        timestamp.signature = signature.to_ne_bytes();
                    }
                    timestamp.source_signature = row.signature.to_ne_bytes();
                } else {
                    slot.remove();
                }
            }
            Entry::Vacant(slot) => {
                if let Some(signature) = row.timestamp_signature.map(|s| s.digest) {
                    slot.insert(StoredTimestamp {
                        millis,
                        signature: signature.to_ne_bytes(),
                        source_signature: row.signature.to_ne_bytes(),
                    });
                }
            }
        }
    }
}

pub fn trim_row_timestamp_history<T>(row_timestamps: &mut BTreeMap<u64, T>, retained_rows: usize) {
    // IDs are process-wide; other terminals can make them arbitrarily sparse.
    // Batch pruning bounds memory without scanning the cache on every frame.
    if row_timestamps.len() <= retained_rows.saturating_add(1024) {
        return;
    }
    while row_timestamps.len() > retained_rows {
        row_timestamps.pop_first();
    }
}
