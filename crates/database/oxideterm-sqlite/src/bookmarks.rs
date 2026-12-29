// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use crate::engine::SqliteOpenMode;
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const MAX_RECENT_SQLITE_DATABASES: usize = 20;

const SQLITE_EXTENSIONS: &[&str] = &["db", "sqlite", "sqlite3", "db3", "s3db", "sl3"];

/// Returns true when `path` carries a common SQLite database file extension.
pub fn is_sqlite_database_path(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            SQLITE_EXTENSIONS
                .iter()
                .any(|candidate| ext.eq_ignore_ascii_case(candidate))
        })
}

/// Returns true when a bare filename (e.g. from SFTP listing) has a SQLite extension.
pub fn is_sqlite_database_filename(name: &str) -> bool {
    is_sqlite_database_path(Path::new(name))
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SqliteBookmarkEntry {
    pub path: PathBuf,
    pub name: String,
    pub default_read_only: bool,
    pub pinned: bool,
    pub last_opened_unix: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SqliteLibraryData {
    #[serde(default)]
    pub entries: Vec<SqliteBookmarkEntry>,
}

/// Local-machine store for pinned and recently opened SQLite database files.
///
/// Kept outside synced connection profiles because SQLite files are machine-local
/// paths with no credentials or remote transport metadata.
#[derive(Clone, Debug, Default)]
pub struct SqliteLibraryStore {
    storage_path: Option<PathBuf>,
    data: SqliteLibraryData,
}

impl SqliteLibraryStore {
    pub fn load(storage_path: PathBuf) -> Self {
        let data = std::fs::read_to_string(&storage_path)
            .ok()
            .and_then(|raw| serde_json::from_str::<SqliteLibraryData>(&raw).ok())
            .unwrap_or_default();
        Self {
            storage_path: Some(storage_path),
            data,
        }
    }

    pub fn in_memory() -> Self {
        Self::default()
    }

    pub fn entries(&self) -> &[SqliteBookmarkEntry] {
        &self.data.entries
    }

    pub fn pinned(&self) -> Vec<&SqliteBookmarkEntry> {
        self.data.entries.iter().filter(|e| e.pinned).collect()
    }

    pub fn recent(&self) -> Vec<&SqliteBookmarkEntry> {
        self.data.entries.iter().filter(|e| !e.pinned).collect()
    }

    pub fn is_pinned(&self, path: &Path) -> bool {
        self.data.entries.iter().any(|e| e.pinned && e.path == path)
    }

    pub fn record_open(
        &mut self,
        path: PathBuf,
        display_name: Option<String>,
        mode: SqliteOpenMode,
    ) -> Result<()> {
        let now = unix_now();
        let read_only = mode == SqliteOpenMode::ReadOnly;
        let fallback_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("SQLite")
            .to_string();

        if let Some(existing) = self.data.entries.iter_mut().find(|e| e.path == path) {
            if let Some(name) = display_name {
                existing.name = name;
            }
            existing.default_read_only = read_only;
            existing.last_opened_unix = now;
        } else {
            self.data.entries.push(SqliteBookmarkEntry {
                path,
                name: display_name.unwrap_or(fallback_name),
                default_read_only: read_only,
                pinned: false,
                last_opened_unix: now,
            });
        }
        self.sort_and_trim();
        self.save()
    }

    pub fn toggle_pin(
        &mut self,
        path: &Path,
        display_name: Option<String>,
        default_read_only: bool,
    ) -> Result<bool> {
        let now = unix_now();
        let pinned_now =
            if let Some(existing) = self.data.entries.iter_mut().find(|e| e.path == path) {
                existing.pinned = !existing.pinned;
                existing.last_opened_unix = now;
                existing.pinned
            } else {
                let name = display_name.unwrap_or_else(|| {
                    path.file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("SQLite")
                        .to_string()
                });
                self.data.entries.push(SqliteBookmarkEntry {
                    path: path.to_path_buf(),
                    name,
                    default_read_only,
                    pinned: true,
                    last_opened_unix: now,
                });
                true
            };
        self.sort_and_trim();
        self.save()?;
        Ok(pinned_now)
    }

    pub fn remove(&mut self, path: &Path) -> Result<bool> {
        let before = self.data.entries.len();
        self.data.entries.retain(|e| e.path != path);
        let removed = self.data.entries.len() != before;
        if removed {
            self.save()?;
        }
        Ok(removed)
    }

    fn sort_and_trim(&mut self) {
        self.data.entries.sort_by(|a, b| {
            b.pinned
                .cmp(&a.pinned)
                .then_with(|| b.last_opened_unix.cmp(&a.last_opened_unix))
                .then_with(|| a.name.cmp(&b.name))
        });
        let mut unpinned_seen = 0usize;
        self.data.entries.retain(|entry| {
            if entry.pinned {
                return true;
            }
            unpinned_seen += 1;
            unpinned_seen <= MAX_RECENT_SQLITE_DATABASES
        });
    }

    fn save(&self) -> Result<()> {
        let Some(path) = &self.storage_path else {
            return Ok(());
        };
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let payload = serde_json::to_string_pretty(&self.data)?;
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, payload)?;
        std::fs::rename(&tmp, path)?;
        Ok(())
    }
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}
