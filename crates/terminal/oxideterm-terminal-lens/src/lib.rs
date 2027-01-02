//! Command lenses consume terminal output without executing commands or accessing the host.

mod command;
mod families;
mod line;
pub mod parse;
mod view;

use std::collections::HashSet;

pub use command::{CommandInvocation, ParsedCommand};
pub use families::FAMILIES;
pub use line::*;
pub use parse::{HeaderTable, classify_percent_tone, classify_status_tone, resolve_path_target};
pub use view::*;

pub trait Lens: Send {
    fn id(&self) -> &'static str;
    fn live(&self) -> bool {
        false
    }
    fn dirty(&self) -> bool {
        true
    }
    fn push_line(&mut self, line: &OutputLine);
    fn set_tail(&mut self, _tail: &[OutputLine]) {}
    fn finish(&mut self, exit_status: Option<i32>);
    /// None leaves the original grid authoritative for unrecognized output.
    fn render(&mut self) -> Option<LensDocument>;
}

#[derive(Clone, Copy, Debug)]
pub struct LensDescriptor {
    pub id: &'static str,
    pub title: &'static str,
}

pub struct LensFamily {
    pub id: &'static str,
    pub lenses: &'static [LensDescriptor],
    pub(crate) open: fn(&ParsedCommand, Option<&str>) -> Option<Box<dyn Lens>>,
}

#[derive(Default)]
pub struct LensRegistry {
    disabled: HashSet<String>,
}

impl LensRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn families(&self) -> &'static [LensFamily] {
        FAMILIES
    }

    pub fn set_disabled(&mut self, id: &str, disabled: bool) {
        if disabled {
            self.disabled.insert(id.to_owned());
        } else {
            self.disabled.remove(id);
        }
    }

    pub fn is_disabled(&self, id: &str) -> bool {
        self.disabled.contains(id)
    }

    pub fn open(&self, invocation: &CommandInvocation<'_>) -> Option<Box<dyn Lens>> {
        let line = if invocation.line.trim().is_empty() {
            invocation.typed
        } else {
            invocation.line
        };
        let command = ParsedCommand::parse(line)?;
        if command.has_flag(&["--help"]) {
            return (!self.is_disabled("docs.help")).then(families::docs::help);
        }
        self.families()
            .iter()
            .find_map(|family| (family.open)(&command, invocation.cwd))
            .filter(|lens| !self.is_disabled(lens.id()))
    }
}

fn sensitive(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    [
        "SECRET",
        "TOKEN",
        "PASS",
        "KEY",
        "AUTH",
        "COOKIE",
        "CREDENTIAL",
        "PRIVATE",
        "CERT",
        "DSN",
        "JWT",
        "SIG",
    ]
    .iter()
    .any(|s| upper.contains(s))
}

/// Mask inline credentials in command history and other command displays.
pub fn redact_command_secrets(command: &str) -> String {
    // Scan the original text, not shell argv: headers are often inside a quoted
    // argument, and splitting on whitespace would expose parts of quoted secrets.
    let mut rest = command;
    let mut out = String::new();
    while let Some(start) = rest.find(key_char) {
        out.push_str(&rest[..start]);
        let wrapper = rest[..start]
            .chars()
            .next_back()
            .filter(|c| matches!(c, '\'' | '"'));
        rest = &rest[start..];
        let end = rest.find(|c| !key_char(c)).unwrap_or(rest.len());
        let (key, tail) = rest.split_at(end);
        if key.starts_with('-')
            && command[..command.len() - rest.len()]
                .chars()
                .next_back()
                .is_none_or(|c| {
                    c.is_whitespace() || matches!(c, ';' | '|' | '&' | '(' | '\'' | '"')
                })
            && let Some((prefix, remaining)) = user_credentials(rest, key, wrapper)
        {
            out.push_str(prefix);
            out.push_str("••••");
            rest = remaining;
            continue;
        }
        out.push_str(key);
        rest = tail;
        if let Some(authority) = rest.strip_prefix("://") {
            // A port or an @ in the path/query is not a userinfo password.
            let end = authority
                .find(|c: char| c.is_whitespace() || matches!(c, '/' | '?' | '#'))
                .unwrap_or(authority.len());
            if let Some(at) = authority[..end].rfind('@')
                && let Some(colon) = authority[..at].find(':')
                && colon + 1 < at
            {
                out.push_str("://");
                out.push_str(&authority[..=colon]);
                out.push_str("••••");
                rest = &authority[at..];
            }
            continue;
        }
        let value = if rest.starts_with('=') && sensitive(key) {
            &rest[1..]
        } else if key.starts_with("--")
            && rest.starts_with(char::is_whitespace)
            && matches!(
                key.to_ascii_lowercase().as_str(),
                "--token" | "--password" | "--secret" | "--api-key" | "--access-token"
            )
        {
            rest.trim_start()
        } else if key.eq_ignore_ascii_case("authorization") && rest.starts_with(':') {
            let header = rest[1..].trim_start();
            match header.split_once(char::is_whitespace) {
                Some((scheme, token))
                    if scheme.eq_ignore_ascii_case("bearer")
                        || scheme.eq_ignore_ascii_case("basic") =>
                {
                    token.trim_start()
                }
                _ => header,
            }
        } else {
            continue;
        };
        out.push_str(&rest[..rest.len() - value.len()]);
        out.push_str("••••");
        rest = &value[secret_end(value, wrapper)..];
    }
    out.push_str(rest);
    out
}

fn key_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '-')
}

// curl accepts both separate and attached credentials, including short option
// clusters. Require the separator so e.g. "git push -u origin" stays readable.
fn user_credentials<'a>(
    argument: &'a str,
    key: &str,
    wrapper: Option<char>,
) -> Option<(&'a str, &'a str)> {
    let long = key.starts_with("--");
    let flag_end = if long {
        matches!(key, "--user" | "--proxy-user").then_some(key.len())?
    } else {
        key.find(['u', 'U'])? + 1
    };
    let tail = &argument[flag_end..];
    let (tail, wrapper) = match wrapper.and_then(|quote| tail.strip_prefix(quote)) {
        Some(after_quote) => (after_quote, None),
        None => (tail, wrapper),
    };
    if long && !tail.starts_with('=') && !tail.starts_with(char::is_whitespace) {
        return None;
    }
    let value = tail.strip_prefix('=').unwrap_or_else(|| tail.trim_start());
    let end = secret_end(value, wrapper);
    value[..end]
        .contains(':')
        .then(|| (&argument[..argument.len() - value.len()], &value[end..]))
}

fn secret_end(value: &str, wrapper: Option<char>) -> usize {
    let mut quote = None;
    let mut chars = value.char_indices();
    while let Some((i, c)) = chars.next() {
        match (quote, c) {
            (Some(q), _) if q == c => quote = None,
            (Some('\''), _) => {}
            (_, '\\') => {
                chars.next();
            }
            (None, _) if wrapper == Some(c) => return i,
            (None, '\'' | '"') => quote = Some(c),
            (None, _)
                if wrapper.is_none() && (c.is_whitespace() || matches!(c, ';' | '|' | '&')) =>
            {
                return i;
            }
            _ => {}
        }
    }
    value.len()
}

#[cfg(test)]
mod tests;
