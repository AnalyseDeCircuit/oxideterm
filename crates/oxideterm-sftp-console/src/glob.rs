// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use anyhow::{Result, bail, ensure};
use oxideterm_sftp::{BoundedDirEntry, BoundedDirListing, SftpSession};
use regex::Regex;
use std::path::{Path, PathBuf};

const SCAN: usize = 4096;
pub(crate) const LIMIT: usize = 1000;

pub(crate) fn split(path: &str, local: bool) -> (&str, &str) {
    let index = path
        .rfind(|c| c == '/' || (local && c == '\\'))
        .map_or(0, |i| i + 1);
    path.split_at(index)
}

pub(crate) fn local_path(cwd: &Path, path: &str) -> Result<PathBuf> {
    if path == "~" || path.starts_with("~/") {
        let home =
            std::env::home_dir().ok_or_else(|| anyhow::anyhow!("Home directory unavailable"))?;
        return Ok(home.join(path.trim_start_matches('~').trim_start_matches('/')));
    }
    Ok(cwd.join(path))
}

pub(crate) async fn scan(
    session: Option<&SftpSession>,
    cwd: &Path,
    parent: &str,
) -> Result<BoundedDirListing> {
    if let Some(session) = session {
        return Ok(session.list_dir_names_bounded(parent, SCAN).await?);
    }
    let mut dir = tokio::fs::read_dir(local_path(cwd, parent)?).await?;
    let mut result = BoundedDirListing::default();
    for _ in 0..SCAN {
        let Some(entry) = dir.next_entry().await? else {
            return Ok(result);
        };
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| anyhow::anyhow!("Non-UTF-8 local filename"))?;
        let kind = entry.file_type().await?;
        result.entries.push(BoundedDirEntry {
            name,
            is_dir: kind.is_dir(),
            is_symlink: kind.is_symlink(),
        });
    }
    result.truncated = true;
    Ok(result)
}

pub(crate) fn magic(path: &str) -> bool {
    path.contains(['*', '?', '['])
}

fn pattern(leaf: &str) -> Result<Regex> {
    ensure!(!leaf.contains("**"), "Recursive glob ** is unsupported");
    let mut expr = String::from(r"(?s)\A");
    let mut chars = leaf.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '*' => expr.push_str(".*"),
            '?' => expr.push('.'),
            '[' => {
                expr.push('[');
                if chars.next_if(|c| matches!(c, '!' | '^')).is_some() {
                    expr.push('^');
                }
                loop {
                    match chars.next() {
                        None => bail!("Unclosed glob class"),
                        Some(']') => break,
                        Some('-') => expr.push('-'),
                        Some(c) => expr.push_str(&regex::escape(&c.to_string())),
                    }
                }
                expr.push(']');
            }
            _ => expr.push_str(&regex::escape(&c.to_string())),
        }
    }
    expr.push_str(r"\z");
    Ok(Regex::new(&expr)?)
}

fn collect(
    re: &Regex,
    parent: &str,
    hidden: bool,
    listing: BoundedDirListing,
) -> Result<Vec<String>> {
    let mut matches = Vec::new();
    for entry in listing.entries {
        if (hidden || !entry.name.starts_with('.')) && re.is_match(&entry.name) {
            ensure!(matches.len() < LIMIT, "Glob exceeds {LIMIT} matches");
            matches.push(format!("{parent}{}", entry.name));
        }
    }
    ensure!(
        !listing.truncated,
        "Glob scan reached {SCAN} entries; narrow the directory"
    );
    ensure!(!matches.is_empty(), "No matches");
    matches.sort();
    Ok(matches)
}

pub(crate) async fn expand(
    session: Option<&SftpSession>,
    cwd: &Path,
    path: &str,
) -> Result<Vec<String>> {
    if !magic(path) {
        return Ok(vec![path.into()]);
    }
    let (parent, leaf) = split(path, session.is_none());
    ensure!(
        !magic(parent),
        "Globs are only supported in the final path component"
    );
    let re = pattern(leaf)?;
    collect(
        &re,
        parent,
        leaf.starts_with('.'),
        scan(session, cwd, parent).await?,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn glob_limits_reject_partial_batches() {
        let listing = |n| BoundedDirListing {
            entries: (0..n)
                .map(|i| BoundedDirEntry {
                    name: format!("a{i}.txt"),
                    is_dir: false,
                    is_symlink: false,
                })
                .collect(),
            truncated: false,
        };
        assert_eq!(
            collect(&pattern("[ab]?.t*").unwrap(), "dir/", false, listing(12)).unwrap(),
            (0..10).map(|i| format!("dir/a{i}.txt")).collect::<Vec<_>>()
        );
        assert!(pattern("**").is_err());
        assert!(
            collect(&pattern("*").unwrap(), "", false, listing(1001))
                .unwrap_err()
                .to_string()
                .contains("1000")
        );
    }
}
