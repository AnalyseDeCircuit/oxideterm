// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::collections::HashSet;
use std::fs::{self, File};
use std::path::{Path, PathBuf};

use walkdir::WalkDir;

use crate::error::TrzszError;
use crate::path_guard::{sanitize_upload_rel_path, validate_api_version, validate_owner_id};
use crate::{MAX_TRANSFER_CHUNK_SIZE, TrzszState, TrzszUploadEntryDto, TrzszUploadHandleDto};

pub fn build_upload_entries(
    state: &TrzszState,
    owner_id: &str,
    api_version: u32,
    paths: Vec<String>,
    policy: &crate::TrzszTransferPolicy,
) -> Result<Vec<TrzszUploadEntryDto>, TrzszError> {
    validate_api_version(api_version)?;
    validate_owner_id(owner_id)?;

    if paths.is_empty() {
        return Err(TrzszError::InvalidPath(
            "At least one upload path is required".to_string(),
        ));
    }

    let mut entries = Vec::new();
    let mut authorized_paths = HashSet::new();
    let mut file_count = 0;
    let mut total = 0u64;
    let mut account_file = |size: u64| -> Result<(), TrzszError> {
        file_count += 1;
        if file_count > policy.max_file_count {
            return Err(TrzszError::MaxFileCountExceeded {
                selected: file_count,
                max: policy.max_file_count,
            });
        }
        if size > policy.max_total_bytes - total {
            return Err(TrzszError::MaxTotalBytesExceeded {
                selected: total.saturating_add(size),
                max: policy.max_total_bytes,
            });
        }
        total += size;
        Ok(())
    };

    for (index, raw_path) in paths.iter().enumerate() {
        let root = PathBuf::from(raw_path);
        let root_metadata = fs::symlink_metadata(&root)?;
        if root_metadata.file_type().is_symlink() {
            return Err(TrzszError::SymlinkNotAllowed(root.display().to_string()));
        }
        if root_metadata.is_dir() && !policy.allow_directory {
            return Err(TrzszError::DirectoryNotAllowed(root.display().to_string()));
        }

        let canonical_root = fs::canonicalize(&root)?;
        let rel_root = sanitize_upload_rel_path(
            root.file_name()
                .map(Path::new)
                .ok_or_else(|| TrzszError::InvalidPath(root.display().to_string()))?,
        )?;

        if root_metadata.is_file() {
            account_file(root_metadata.len())?;
            authorized_paths.insert(canonical_root.clone());
            entries.push(TrzszUploadEntryDto {
                path_id: (index + 1) as u64,
                path: canonical_root.to_string_lossy().to_string(),
                rel_path: rel_root,
                size: root_metadata.len(),
                is_dir: false,
                is_symlink: false,
            });
            continue;
        }

        for entry in WalkDir::new(&canonical_root).follow_links(false) {
            let entry = entry.map_err(|error| TrzszError::InvalidPath(error.to_string()))?;
            let metadata = fs::symlink_metadata(entry.path())?;
            if metadata.file_type().is_symlink() {
                return Err(TrzszError::SymlinkNotAllowed(
                    entry.path().display().to_string(),
                ));
            }

            if metadata.is_dir() {
                if !policy.allow_directory {
                    return Err(TrzszError::DirectoryNotAllowed(
                        entry.path().display().to_string(),
                    ));
                }
            } else {
                account_file(if metadata.is_file() {
                    metadata.len()
                } else {
                    0
                })?;
            }
            let relative = entry
                .path()
                .strip_prefix(&canonical_root)
                .map_err(|error| TrzszError::InvalidPath(error.to_string()))?;
            let mut rel_path = rel_root.clone();
            if !relative.as_os_str().is_empty() {
                rel_path.extend(sanitize_upload_rel_path(relative)?);
            }

            authorized_paths.insert(entry.path().to_path_buf());
            entries.push(TrzszUploadEntryDto {
                path_id: (index + 1) as u64,
                path: entry.path().to_string_lossy().to_string(),
                rel_path,
                size: if metadata.is_file() {
                    metadata.len()
                } else {
                    0
                },
                is_dir: metadata.is_dir(),
                is_symlink: false,
            });
        }
    }

    // Tauri authorizes only the exact scanned canonical paths for this owner;
    // open_upload_file must reject arbitrary later paths even if the user can
    // otherwise read them locally.
    state.set_authorized_upload_paths(owner_id, authorized_paths);
    Ok(entries)
}

pub fn open_upload_file(
    state: &TrzszState,
    owner_id: &str,
    api_version: u32,
    path: String,
) -> Result<TrzszUploadHandleDto, TrzszError> {
    validate_api_version(api_version)?;
    validate_owner_id(owner_id)?;

    let target = PathBuf::from(path);
    let metadata = fs::symlink_metadata(&target)?;
    if metadata.file_type().is_symlink() {
        return Err(TrzszError::SymlinkNotAllowed(target.display().to_string()));
    }
    if !metadata.is_file() {
        return Err(TrzszError::InvalidPath(format!(
            "Upload target is not a regular file: {}",
            target.display()
        )));
    }

    let canonical = fs::canonicalize(&target)?;
    if !state.is_upload_path_authorized(owner_id, &canonical) {
        return Err(TrzszError::UnauthorizedPath(
            canonical.display().to_string(),
        ));
    }

    let file = File::open(&canonical)?;
    state.register_upload_handle(owner_id, file, metadata.len())
}

pub fn read_upload_chunk(
    state: &TrzszState,
    owner_id: &str,
    api_version: u32,
    handle_id: &str,
    offset: u64,
    length: usize,
) -> Result<Vec<u8>, TrzszError> {
    validate_api_version(api_version)?;
    validate_owner_id(owner_id)?;
    if length > MAX_TRANSFER_CHUNK_SIZE {
        return Err(TrzszError::ChunkTooLarge {
            requested: length,
            max: MAX_TRANSFER_CHUNK_SIZE,
        });
    }
    state.read_upload_chunk(owner_id, handle_id, offset, length)
}

pub fn close_upload_file(
    state: &TrzszState,
    owner_id: &str,
    api_version: u32,
    handle_id: &str,
) -> Result<(), TrzszError> {
    validate_api_version(api_version)?;
    validate_owner_id(owner_id)?;
    state.close_upload_handle(owner_id, handle_id)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::time::Duration;

    use tempfile::tempdir;

    use crate::{TRZSZ_API_VERSION, TrzszState};

    use super::{build_upload_entries, close_upload_file, open_upload_file, read_upload_chunk};

    #[test]
    fn builds_entries_and_reads_chunks_for_selected_file() {
        let temp = tempdir().expect("tempdir");
        let file_path = temp.path().join("hello.txt");
        fs::write(&file_path, b"hello world").expect("write file");
        let state = TrzszState::new_for_tests(Duration::from_secs(60));

        let entries = build_upload_entries(
            state.as_ref(),
            "owner-1",
            TRZSZ_API_VERSION,
            vec![file_path.to_string_lossy().to_string()],
            &crate::TrzszTransferPolicy {
                allow_directory: false,
                ..Default::default()
            },
        )
        .expect("build entries");

        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].rel_path, vec!["hello.txt".to_string()]);

        let handle = open_upload_file(
            state.as_ref(),
            "owner-1",
            TRZSZ_API_VERSION,
            file_path.to_string_lossy().to_string(),
        )
        .expect("open file");

        let chunk = read_upload_chunk(
            state.as_ref(),
            "owner-1",
            TRZSZ_API_VERSION,
            &handle.handle_id,
            0,
            5,
        )
        .expect("read chunk");
        assert_eq!(chunk, b"hello");
        fs::write(&file_path, b"hello world appended").unwrap();
        let read = |offset| {
            read_upload_chunk(
                &state,
                "owner-1",
                TRZSZ_API_VERSION,
                &handle.handle_id,
                offset,
                64,
            )
            .unwrap()
        };
        assert_eq!(read(5), b" world");
        assert_eq!(read(11), b"");
        assert_eq!(read(1), b"ello world");

        close_upload_file(
            state.as_ref(),
            "owner-1",
            TRZSZ_API_VERSION,
            &handle.handle_id,
        )
        .expect("close handle");
    }

    #[test]
    fn over_limit_scan_stops_before_next_path_and_grants_nothing() {
        let temp = tempdir().unwrap();
        let selected = temp.path().join("selected");
        fs::write(&selected, b"123").unwrap();
        let state = TrzszState::new_for_tests(Duration::from_secs(60));
        let path = selected.to_string_lossy().into_owned();
        for (count, bytes, expected) in [
            (1, 6, "max_file_count_exceeded"),
            (2, 5, "max_total_bytes_exceeded"),
        ] {
            let policy = crate::TrzszTransferPolicy {
                max_file_count: count,
                max_total_bytes: bytes,
                ..Default::default()
            };
            let error = build_upload_entries(
                &state,
                "owner",
                TRZSZ_API_VERSION,
                vec![
                    path.clone(),
                    path.clone(),
                    temp.path().join("missing").to_string_lossy().into_owned(),
                ],
                &policy,
            )
            .unwrap_err();
            assert_eq!(error.code().as_str(), expected);
            assert!(matches!(
                open_upload_file(&state, "owner", TRZSZ_API_VERSION, path.clone()),
                Err(crate::TrzszError::UnauthorizedPath(_))
            ));
        }
    }

    #[test]
    fn rejects_opening_unscanned_upload_path() {
        let temp = tempdir().expect("tempdir");
        let file_path = temp.path().join("hello.txt");
        fs::write(&file_path, b"hello world").expect("write file");
        let state = TrzszState::new_for_tests(Duration::from_secs(60));

        let error = open_upload_file(
            state.as_ref(),
            "owner-1",
            TRZSZ_API_VERSION,
            file_path.to_string_lossy().to_string(),
        )
        .expect_err("path should not be authorized");

        assert!(error.to_string().contains("not authorized"));
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlink_during_directory_scan() {
        use std::os::unix::fs::symlink;

        let temp = tempdir().expect("tempdir");
        let root = temp.path().join("folder");
        fs::create_dir_all(&root).expect("mkdir");
        fs::write(root.join("file.txt"), b"ok").expect("write file");
        symlink(root.join("file.txt"), root.join("alias.txt")).expect("symlink");
        let state = TrzszState::new_for_tests(Duration::from_secs(60));

        let error = build_upload_entries(
            state.as_ref(),
            "owner-1",
            TRZSZ_API_VERSION,
            vec![root.to_string_lossy().to_string()],
            &crate::TrzszTransferPolicy::default(),
        )
        .expect_err("symlink should be rejected");

        assert!(error.to_string().contains("Symlink is not allowed"));
    }
}
