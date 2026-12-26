// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    command::{Arg, COMMANDS, lookup},
    glob, parser,
};
use anyhow::{Result, anyhow, ensure};
use oxideterm_sftp::{BoundedDirListing, SftpSession};
use std::{
    path::Path,
    time::{Duration, Instant},
};

pub(crate) struct RecentDirectory {
    parent: String,
    read_at: Instant,
    listing: BoundedDirListing,
}

pub(crate) struct Completion {
    pub start: usize,
    pub replacement: String,
    pub choices: Vec<String>,
}

fn context(mut words: Vec<String>) -> Result<Option<(Arg, bool)>> {
    if words.is_empty() {
        return Ok(None);
    }
    let spec = lookup(&words.remove(0)).ok_or_else(|| anyhow!("Unknown command"))?;
    let (_, args) = parser::options(spec, words).map_err(anyhow::Error::msg)?;
    let arg = spec
        .arg(args.len())
        .ok_or_else(|| anyhow!("Usage: {}", spec.usage()))?;
    let pattern =
        spec.repeat || (args.is_empty() && matches!(spec.name(), "ls" | "lls" | "get" | "put"));
    Ok(Some((arg, pattern)))
}

fn path_word(path: &str, pattern: bool) -> String {
    let mut word = String::new();
    if path.starts_with('-') || path == "~" {
        word.push_str("./");
    }
    for c in path.chars() {
        if pattern && matches!(c, '*' | '?' | '[') {
            word.extend(['[', c, ']']);
        } else {
            word.push(c);
        }
    }
    quote(&word)
}

fn quote(s: &str) -> String {
    if s.contains(['\'', '"']) || s.contains(char::is_whitespace) {
        format!("'{}'", s.replace('\'', r#"'"'"'"#))
    } else {
        s.into()
    }
}

pub(crate) async fn complete(
    line: &str,
    session: Option<&SftpSession>,
    cwd: &Path,
    recent: &mut Option<RecentDirectory>,
) -> Result<Completion> {
    let parser::Words { mut words, start } = parser::lex(line, true).map_err(anyhow::Error::msg)?;
    let prefix = words.pop().unwrap_or_default();
    let mut choices = Vec::new();
    let target = context(words)?;
    match target {
        None => choices.extend(
            COMMANDS
                .iter()
                .flat_map(|s| s.names.iter())
                .filter(|s| s.starts_with(&prefix))
                .map(|s| s.to_string()),
        ),
        Some((Arg::Mode, _)) => return Err(anyhow!("Expected octal permissions")),
        Some((arg, pattern)) => {
            let local = arg == Arg::Local;
            let prefix = if pattern {
                glob::literal(&prefix)
            } else {
                prefix
            };
            let (parent, leaf) = glob::split(&prefix, local);
            let local_listing;
            let listing = if local {
                local_listing = glob::scan(None, cwd, parent).await?;
                &local_listing
            } else {
                let s = session.ok_or_else(|| anyhow!("Disconnected"))?;
                if !recent.as_ref().is_some_and(|r| {
                    r.parent == parent && r.read_at.elapsed() < Duration::from_secs(1)
                }) {
                    let listing = glob::scan(Some(s), cwd, parent).await?;
                    *recent = Some(RecentDirectory {
                        parent: parent.into(),
                        read_at: Instant::now(),
                        listing,
                    });
                }
                &recent.as_ref().unwrap().listing
            };
            ensure!(!listing.truncated, "Completion scan reached 4096 entries");
            let separator = if local && parent.ends_with('\\') {
                "\\"
            } else {
                "/"
            };
            for entry in &listing.entries {
                if !entry.name.starts_with(leaf)
                    || entry.name.contains(char::is_control)
                    || (leaf.is_empty() && entry.name.starts_with('.'))
                {
                    continue;
                }
                ensure!(
                    choices.len() < 100,
                    "More than 100 matches; type a longer prefix"
                );
                let suffix = if entry.is_dir { separator } else { "" };
                let base = if parent.is_empty() && entry.name == "~" {
                    "./"
                } else {
                    parent
                };
                choices.push(format!("{base}{}{suffix}", entry.name));
            }
        }
    }
    choices.sort();
    let first = choices.first().ok_or_else(|| anyhow!("No matches"))?;
    let last = choices.last().unwrap();
    let common: String = first
        .chars()
        .zip(last.chars())
        .take_while(|(a, b)| a == b)
        .map(|(c, _)| c)
        .collect();
    let mut replacement = match target {
        Some((_, pattern)) => path_word(&common, pattern),
        None => common.clone(),
    };
    if choices.len() == 1 {
        if !common.ends_with(['/', '\\']) {
            replacement.push(' ');
        }
        choices.clear();
    }
    Ok(Completion {
        start,
        replacement,
        choices,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn transfer_arguments_switch_sides_after_flags() {
        use Arg::*;
        for (line, expected) in [
            ("get -r ", Remote),
            ("get 'my dir' ", Local),
            ("put ", Local),
            ("put -r src ", Remote),
            ("mput x ", Local),
            ("chmod 755 ", Remote),
            ("mv old ", Remote),
        ] {
            let mut words = parser::lex(line, true).unwrap().words;
            words.pop();
            assert_eq!(
                context(words).unwrap().map(|(arg, _)| arg),
                Some(expected),
                "{line}"
            );
        }
        let path = "a b'c/";
        assert_eq!(parser::lex(&quote(path), false).unwrap().words, [path]);
        let cmd = parser::parse(&format!("get {}", path_word("-report[1] *?.log", true)))
            .unwrap()
            .unwrap();
        assert!(cmd.flags.is_empty());
        assert!(!glob::magic(&cmd.args[0]));
        assert_eq!(glob::literal(&cmd.args[0]), "./-report[1] *?.log");
        assert!(glob::magic("report[1]*.log"));
        assert_eq!(path_word("file[1]", false), "file[1]");
    }
}
