// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use crate::command::{Spec, lookup};

pub(crate) struct Command {
    pub spec: Spec,
    pub flags: String,
    pub args: Vec<String>,
    pub mode: Option<u32>,
}

pub(crate) struct Words {
    pub words: Vec<String>,
    pub start: usize,
}

// Backslash is a path separator, including inside quotes. Adjacent quoted
// fragments concatenate, so a literal quote can use the other delimiter.
pub(crate) fn lex(line: &str, partial: bool) -> Result<Words, String> {
    if line.trim_start().starts_with('!') {
        return Err("Local shell escapes (!cmd) are disabled".into());
    }
    let mut words = Vec::new();
    let mut quote = None;
    let mut token = String::new();
    let mut start = None;
    for (i, c) in line.char_indices() {
        if let Some(q) = quote {
            if q == c {
                quote = None;
            } else {
                token.push(c);
            }
        } else if c.is_whitespace() {
            if start.take().is_some() {
                words.push(std::mem::take(&mut token));
            }
        } else {
            start.get_or_insert(i);
            if matches!(c, '\'' | '"') {
                quote = Some(c);
            } else {
                token.push(c);
            }
        }
    }
    if quote.is_some() && !partial {
        return Err("Unclosed quote".into());
    }
    if start.is_some() || partial {
        words.push(token);
    }
    Ok(Words {
        words,
        start: start.unwrap_or(line.len()),
    })
}

pub(crate) fn options(spec: Spec, words: Vec<String>) -> Result<(String, Vec<String>), String> {
    let mut flags = String::new();
    let mut args = Vec::new();
    let mut scanning = true;
    for word in words {
        if scanning && word == "--" {
            scanning = false;
            continue;
        }
        if scanning && word.starts_with('-') && word.len() > 1 {
            for flag in word[1..].chars() {
                if !spec.flags.contains(flag) {
                    return Err(format!("Unknown flag -{flag}. Usage: {}", spec.usage()));
                }
                flags.push(flag);
            }
        } else {
            scanning = false;
            args.push(word);
        }
    }
    Ok((flags, args))
}

pub(crate) fn parse(line: &str) -> Result<Option<Command>, String> {
    let mut words = lex(line, false)?.words.into_iter();
    let Some(name) = words.next() else {
        return Ok(None);
    };
    let spec = lookup(&name).ok_or_else(|| format!("Unknown command: {name}"))?;
    let (flags, args) = options(spec, words.collect())?;
    if args.len() < spec.min
        || (!spec.repeat && args.len() > spec.args.len())
        || args.iter().any(String::is_empty)
    {
        return Err(format!("Usage: {}", spec.usage()));
    }
    let mode = if spec.name() == "chmod" {
        let s = &args[0];
        if s.len() > 4 || !s.bytes().all(|b| matches!(b, b'0'..=b'7')) {
            return Err("Expected octal mode 0000–7777".into());
        }
        Some(u32::from_str_radix(s, 8).map_err(|e| e.to_string())?)
    } else {
        None
    };
    Ok(Some(Command {
        spec,
        flags,
        args,
        mode,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn quoted_paths_flags_and_shell_boundary() {
        let cmd = parse(r#"put -r "C:\Users\Jane Doe\" 'docs here'"#)
            .unwrap()
            .unwrap();
        assert_eq!(cmd.args, [r"C:\Users\Jane Doe\", "docs here"]);
        assert_eq!(cmd.flags, "r");
        assert_eq!(
            parse(r"lcd C:\Users\me").unwrap().unwrap().args,
            [r"C:\Users\me"]
        );
        assert!(matches!(parse(" !echo hi"),Err(s) if s.contains("shell escapes")));
        assert!(parse("get 'unfinished").is_err());
        assert!(parse("chmod 888 file").is_err());
        assert_eq!(parse("chmod 0750 file").unwrap().unwrap().mode, Some(0o750));
    }
}
