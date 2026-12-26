// Copyright (C) 2026 OxideTerm contributors.
// SPDX-License-Identifier: GPL-3.0-only

//! Local filesystem behavior for terminal current-directory awareness.

use std::{collections::BTreeMap, path::PathBuf};

use super::model::{CurrentDirectoryEntry, CurrentDirectoryEntryKind};

/// List a local directory using the same normalized paths exposed to shells.
pub fn list_local_current_directory(
    cwd: &str,
    max_entries: usize,
) -> Option<Vec<CurrentDirectoryEntry>> {
    let actual_cwd = expand_local_home_path(cwd);
    let entries = std::fs::read_dir(&actual_cwd).ok()?;
    if max_entries == 0 {
        return Some(Vec::new());
    }
    // The ordinal preserves read_dir order for equal case-folded names.
    let mut rows = BTreeMap::new();
    for (index, entry) in entries.flatten().enumerate() {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        let kind = if file_type.is_dir() {
            CurrentDirectoryEntryKind::Directory
        } else if file_type.is_file() || file_type.is_symlink() {
            CurrentDirectoryEntryKind::File
        } else {
            continue;
        };
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let key = (
            kind != CurrentDirectoryEntryKind::Directory,
            name.trim().to_lowercase(),
            index,
        );
        if rows.len() == max_entries && rows.last_key_value().is_some_and(|(last, _)| last < &key) {
            continue;
        }
        let path = display_child_path(cwd, &entry.path(), &name);
        if let Some(row) = CurrentDirectoryEntry::new_with_kind(name.into_owned(), path, kind) {
            rows.insert(key, row);
            if rows.len() > max_entries {
                rows.pop_last();
            }
        }
    }
    Some(rows.into_values().collect())
}

/// Sort directories before files and compare names case-insensitively.
pub fn sort_current_directory_entries(entries: &mut [CurrentDirectoryEntry]) {
    entries.sort_by_cached_key(|entry| {
        (
            entry.kind() != CurrentDirectoryEntryKind::Directory,
            entry.name().to_lowercase(),
        )
    });
}

/// Return whether a typed value is an explicit path rather than a bare name.
pub fn current_directory_path_is_explicit(value: &str) -> bool {
    value == "~"
        || value.starts_with("~/")
        || value.starts_with('/')
        || value.starts_with("\\\\")
        || (value.len() > 2 && value.as_bytes().get(1) == Some(&b':'))
}

pub(crate) fn expand_local_home_path(path: &str) -> PathBuf {
    let path = path.trim();
    if path == "~" {
        return local_home().unwrap_or_else(|| PathBuf::from(path));
    }
    if let Some(rest) = path.strip_prefix("~/")
        && let Some(home) = local_home()
    {
        return home.join(rest);
    }
    PathBuf::from(path)
}

fn local_home() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .filter(|home| !home.is_empty())
        .map(PathBuf::from)
}

fn display_child_path(cwd: &str, absolute_path: &std::path::Path, name: &str) -> String {
    let cwd = cwd.trim_end_matches(['/', '\\']);
    if cwd == "~" {
        format!("~/{name}")
    } else if cwd.starts_with("~/") {
        format!("{cwd}/{name}")
    } else {
        absolute_path.to_string_lossy().to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temporary_directory(name: &str) -> PathBuf {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!(
            "oxideterm-environment-{name}-{}-{nonce}",
            std::process::id()
        ))
    }

    #[test]
    fn explicit_path_detection_rejects_bare_names() {
        assert!(!current_directory_path_is_explicit("Documents"));
        assert!(current_directory_path_is_explicit("~/Documents"));
        assert!(current_directory_path_is_explicit("/Users/example"));
        assert!(current_directory_path_is_explicit("C:\\Users"));
    }

    #[test]
    fn local_listing_returns_sorted_domain_entries() {
        let root = temporary_directory("cwd-list");
        std::fs::create_dir_all(root.join("z-dir")).unwrap();
        std::fs::write(root.join("A.txt"), "test").unwrap();

        let entries = list_local_current_directory(&root.to_string_lossy(), 10).unwrap();

        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].name(), "z-dir");
        assert_eq!(entries[0].kind(), CurrentDirectoryEntryKind::Directory);
        assert_eq!(entries[1].name(), "A.txt");
        std::fs::create_dir(root.join("B-dir")).unwrap();
        std::fs::create_dir(root.join("a-dir")).unwrap();
        let limited = list_local_current_directory(&root.to_string_lossy(), 2).unwrap();
        assert_eq!(
            limited
                .iter()
                .map(CurrentDirectoryEntry::name)
                .collect::<Vec<_>>(),
            ["a-dir", "B-dir"]
        );
        std::fs::remove_dir_all(&root).unwrap();
    }
}
