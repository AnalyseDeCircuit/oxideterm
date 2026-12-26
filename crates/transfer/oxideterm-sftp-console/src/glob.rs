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
    scan_local(&local_path(cwd, parent)?, SCAN).await
}

async fn scan_local(path: &Path, limit: usize) -> Result<BoundedDirListing> {
    let mut dir = tokio::fs::read_dir(path).await?;
    let mut result = BoundedDirListing::default();
    for _ in 0..limit {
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
    result.truncated = dir.next_entry().await?.is_some();
    Ok(result)
}

pub(crate) fn magic(path: &str) -> bool {
    let mut rest = path;
    while let Some(i) = rest.find(['*', '?', '[']) {
        rest = &rest[i..];
        if !rest.starts_with("[[]") && !rest.starts_with("[*]") && !rest.starts_with("[?]") {
            return true;
        }
        rest = &rest[3..];
    }
    false
}

// Bracket literals survive both quoting and Windows path separators.
pub(crate) fn literal(path: &str) -> String {
    let mut decoded = String::with_capacity(path.len());
    let mut rest = path;
    while let Some(i) = rest.find('[') {
        decoded.push_str(&rest[..i]);
        rest = &rest[i..];
        if rest.starts_with("[[]") || rest.starts_with("[*]") || rest.starts_with("[?]") {
            decoded.push(rest.as_bytes()[1] as char);
            rest = &rest[3..];
        } else {
            decoded.push('[');
            rest = &rest[1..];
        }
    }
    decoded.push_str(rest);
    decoded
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
    listing: &BoundedDirListing,
) -> Result<Vec<String>> {
    let mut matches = Vec::new();
    for entry in &listing.entries {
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
    paths: &[String],
) -> Result<Vec<String>> {
    ensure!(paths.len() <= LIMIT, "Too many transfer sources");
    if let [path] = paths
        && !magic(path)
    {
        return Ok(vec![literal(path)]);
    }
    let mut groups = std::collections::BTreeMap::<String, Vec<(usize, &str)>>::new();
    let mut expanded = vec![Vec::new(); paths.len()];
    let mut count = 0;
    for (index, path) in paths.iter().enumerate() {
        if !magic(path) {
            expanded[index].push(literal(path));
            count += 1;
            continue;
        }
        let (parent, leaf) = split(path, session.is_none());
        ensure!(
            !magic(parent),
            "Globs are only supported in the final path component"
        );
        groups
            .entry(literal(parent))
            .or_default()
            .push((index, leaf));
    }
    // Keep one listing at a time, but preserve argument order and duplicate matches.
    for (parent, patterns) in groups {
        let listing = scan(session, cwd, &parent).await?;
        for (index, leaf) in patterns {
            let matches = collect(&pattern(leaf)?, &parent, leaf.starts_with('.'), &listing)?;
            count += matches.len();
            ensure!(count <= LIMIT, "Too many transfer sources");
            expanded[index] = matches;
        }
    }
    Ok(expanded.into_iter().flatten().collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn completion_selects_literal_file_at_listing_limit() {
        let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        std::fs::create_dir(&root).unwrap();
        for name in ["report[1].log", "report1.log"] {
            std::fs::write(root.join(name), b"").unwrap();
        }
        let full = scan_local(&root, 2).await.unwrap();
        let partial = scan_local(&root, 1).await.unwrap();
        let completion = crate::completion::complete("put report[", None, &root, &mut None)
            .await
            .unwrap();
        let cmd = crate::parser::parse(&format!("put {}", completion.replacement))
            .unwrap()
            .unwrap();
        let sources = expand(None, &root, &cmd.args).await.unwrap();
        std::fs::remove_dir_all(root).unwrap();
        assert!(!full.truncated);
        assert!(partial.truncated);
        assert_eq!(sources, ["report[1].log"]);
    }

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
            collect(&pattern("[ab]?.t*").unwrap(), "dir/", false, &listing(12)).unwrap(),
            (0..10).map(|i| format!("dir/a{i}.txt")).collect::<Vec<_>>()
        );
        assert!(pattern("**").is_err());
        assert!(
            collect(&pattern("*").unwrap(), "", false, &listing(1001))
                .unwrap_err()
                .to_string()
                .contains("1000")
        );
    }
}
