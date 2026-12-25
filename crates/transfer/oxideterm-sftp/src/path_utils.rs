// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::collections::HashSet;
#[cfg(not(target_family = "wasm"))]
use std::path::PathBuf;

use crate::SftpError;
#[cfg(target_family = "wasm")]
use crate::remote_label::to_bytes;
#[cfg(not(target_family = "wasm"))]
use russh_sftp::path::to_bytes;

pub fn is_absolute_remote_path(path: &str) -> bool {
    if path.starts_with('/') {
        return true;
    }
    if path.len() >= 3 {
        let bytes = path.as_bytes();
        return bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && (bytes[2] == b'/' || bytes[2] == b'\\');
    }
    false
}

#[cfg(not(target_family = "wasm"))]
pub fn join_local_path(base: &str, component: &str) -> String {
    let mut path = PathBuf::from(base);
    path.push(component);
    path.to_string_lossy().to_string()
}

/// Keep undecodable remote bytes distinct on local filesystems with Unicode paths.
pub fn local_download_name(name: &str) -> String {
    name.replace('\0', "%")
}

pub fn validate_remote_entry_name(name: &str) -> Result<(), SftpError> {
    let raw = to_bytes(name).map_err(|error| SftpError::InvalidPath(error.into()))?;
    if name.is_empty()
        || name == "."
        || name == ".."
        || raw
            .iter()
            .any(|byte| matches!(byte, b'/' | b'\\' | b'\n' | b'\r' | 0))
    {
        return Err(SftpError::ProtocolError(
            "SFTP directory entry is not a safe path component".to_string(),
        ));
    }
    Ok(())
}

pub fn join_remote_path(base: &str, component: &str) -> String {
    if base.ends_with('/') {
        format!("{base}{component}")
    } else {
        format!("{base}/{component}")
    }
}

/// Normalizes a remote path to the absolute forward-slash form used by SFTP.
pub fn normalize_remote_path(path: &str) -> String {
    let trimmed = path.trim();
    if trimmed.is_empty() || trimmed == "/" {
        return "/".to_string();
    }
    let normalized = trimmed.replace('\\', "/").replace("//", "/");
    if normalized.starts_with('/') {
        normalized
    } else {
        format!("/{normalized}")
    }
}

/// Returns the parent of an absolute remote path without crossing the root.
pub fn remote_parent_path(path: &str) -> String {
    let normalized = normalize_remote_path(path);
    if normalized == "/" {
        return normalized;
    }
    let mut parts = normalized
        .trim_end_matches('/')
        .split('/')
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>();
    parts.pop();
    if parts.is_empty() {
        "/".to_string()
    } else {
        format!("/{}", parts.join("/"))
    }
}

/// Builds each directory prefix needed before creating a nested remote path.
pub fn remote_directory_prefixes(path: &str) -> Vec<String> {
    let absolute = path.starts_with('/');
    let components = path
        .split('/')
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>();
    (0..components.len())
        .map(|index| {
            let joined = components[..=index].join("/");
            if absolute {
                format!("/{joined}")
            } else {
                joined
            }
        })
        .collect()
}

/// Chooses the first desktop-style numbered name that does not already exist.
pub fn unique_conflict_name<'a>(
    name: &str,
    existing_names: impl IntoIterator<Item = &'a str>,
) -> String {
    let existing_names = existing_names.into_iter().collect::<HashSet<_>>();
    unique_conflict_name_by(name, |candidate| existing_names.contains(candidate))
}

/// Batch callers already reserve both existing and not-yet-planned names.
pub fn unique_conflict_name_by(name: &str, occupied: impl Fn(&str) -> bool) -> String {
    let mut counter = 1;
    loop {
        let candidate = numbered_conflict_name(name, counter);
        if !occupied(&candidate) {
            return candidate;
        }
        counter += 1;
    }
}

pub(crate) fn numbered_conflict_name(name: &str, counter: usize) -> String {
    let (base_name, extension) = match name.rfind('.') {
        Some(index) if index > 0 => (&name[..index], &name[index..]),
        _ => (name, ""),
    };

    format!("{base_name} ({counter}){extension}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_path_helpers_handle_absolute_join_normalize_and_prefixes() {
        assert!(is_absolute_remote_path("/home/me"));
        assert!(is_absolute_remote_path("C:/Users/me"));
        assert!(is_absolute_remote_path("D:\\Data"));
        assert!(!is_absolute_remote_path("relative/path"));

        assert_eq!(join_remote_path("/home", "file.txt"), "/home/file.txt");
        assert_eq!(join_remote_path("/home/", "file.txt"), "/home/file.txt");
        assert_eq!(join_remote_path("/", "home"), "/home");

        assert_eq!(
            normalize_remote_path(" home//user\\docs "),
            "/home/user/docs"
        );
        assert_eq!(remote_parent_path("/home/user/docs"), "/home/user");
        assert_eq!(remote_parent_path("/home"), "/");
        assert_eq!(remote_parent_path("/"), "/");

        assert_eq!(
            remote_directory_prefixes("/home/user/docs"),
            vec!["/home", "/home/user", "/home/user/docs"]
        );
        assert_eq!(
            remote_directory_prefixes("home/user"),
            vec!["home", "home/user"]
        );
    }

    #[test]
    fn rejects_remote_entry_names_that_can_escape_a_local_download_root() {
        assert!(validate_remote_entry_name("notes.txt").is_ok());
        assert!(validate_remote_entry_name("../notes.txt").is_err());
        assert!(validate_remote_entry_name("folder/notes.txt").is_err());
        assert!(validate_remote_entry_name(r"folder\notes.txt").is_err());
        assert!(validate_remote_entry_name("..").is_err());
    }

    #[test]
    fn conflict_name_preserves_extension_and_skips_existing_numbers() {
        let existing = ["report.txt", "report (1).txt", "report (2).txt"];

        assert_eq!(
            unique_conflict_name("report.txt", existing),
            "report (3).txt"
        );
        assert_eq!(unique_conflict_name(".env", [".env"]), ".env (1)");
    }
}
