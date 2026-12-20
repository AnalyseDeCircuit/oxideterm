// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    command::{Arg, COMMANDS, lookup},
    glob, parser,
};
use anyhow::{Result, anyhow, ensure};
use oxideterm_sftp::SftpSession;
use std::path::Path;

pub(crate) struct Completion {
    pub start: usize,
    pub replacement: String,
    pub choices: Vec<String>,
}

fn context(mut words: Vec<String>) -> Result<Option<Arg>> {
    if words.is_empty() {
        return Ok(None);
    }
    let spec = lookup(&words.remove(0)).ok_or_else(|| anyhow!("Unknown command"))?;
    let (_, args) = parser::options(spec, words).map_err(anyhow::Error::msg)?;
    Ok(Some(
        spec.arg(args.len())
            .ok_or_else(|| anyhow!("Usage: {}", spec.usage()))?,
    ))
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
) -> Result<Completion> {
    let parser::Words { mut words, start } = parser::lex(line, true).map_err(anyhow::Error::msg)?;
    let prefix = words.pop().unwrap_or_default();
    let mut choices = Vec::new();
    match context(words)? {
        None => choices.extend(
            COMMANDS
                .iter()
                .flat_map(|s| s.names.iter())
                .filter(|s| s.starts_with(&prefix))
                .map(|s| s.to_string()),
        ),
        Some(Arg::Mode) => return Err(anyhow!("Expected octal permissions")),
        Some(arg) => {
            let local = arg == Arg::Local;
            let (parent, leaf) = glob::split(&prefix, local);
            let remote = if local {
                None
            } else {
                Some(session.ok_or_else(|| anyhow!("Disconnected"))?)
            };
            let listing = glob::scan(remote, cwd, parent).await?;
            ensure!(!listing.truncated, "Completion scan reached 4096 entries");
            let separator = if local && parent.ends_with('\\') {
                "\\"
            } else {
                "/"
            };
            for entry in listing.entries {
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
                choices.push(format!("{parent}{}{suffix}", entry.name));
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
    let mut replacement = quote(&common);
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
            assert_eq!(context(words).unwrap(), Some(expected), "{line}");
        }
        let path = "a b'c/";
        assert_eq!(parser::lex(&quote(path), false).unwrap().words, [path]);
    }
}
