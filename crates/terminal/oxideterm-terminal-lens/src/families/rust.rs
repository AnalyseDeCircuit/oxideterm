use super::shared::{Results, Statuses, coordinates, result_tone, severity};
use super::{Parser, rows, session};
use crate::parse::{fields_with_tail, text};
use crate::{
    Lens, LensCell, LensDescriptor, LensFamily, LensNode, LensTone, ParsedCommand, SummaryBadge,
    resolve_path_target,
};
use LensTone::{Error, Info, Muted, Success, Warning};

const TEST: LensDescriptor = LensDescriptor {
    id: "rust.test",
    title: "cargo test",
};
const CHECK: LensDescriptor = LensDescriptor {
    id: "rust.check",
    title: "cargo check",
};
const TREE: LensDescriptor = LensDescriptor {
    id: "rust.tree",
    title: "cargo tree",
};
const RUSTUP: LensDescriptor = LensDescriptor {
    id: "rust.rustup",
    title: "rustup",
};
const AUDIT: LensDescriptor = LensDescriptor {
    id: "rust.audit",
    title: "cargo audit",
};

pub(super) const FAMILY: LensFamily = LensFamily {
    id: "rust",
    lenses: &[TEST, CHECK, TREE, RUSTUP, AUDIT],
    open,
};

fn open(cmd: &ParsedCommand, cwd: Option<&str>) -> Option<Box<dyn Lens>> {
    match cmd.program() {
        "rustup"
            if matches!(
                cmd.subcommand_pair(&[]),
                (Some("toolchain" | "component" | "target"), Some("list"))
            ) =>
        {
            Some(session(RUSTUP, Rustup::default()))
        }
        "cargo" => match cmd.subcommand_pair(&["--color", "--config", "-Z"]) {
            (Some("test"), _) | (Some("nextest"), Some("run"))
                if !cmd.args().iter().any(|s| s == "--list") =>
            {
                Some(session(TEST, Results::new("ignored", test_result)))
            }
            (Some("check" | "build" | "clippy"), _)
                if !cmd
                    .flag_value(&["--message-format"])
                    .is_some_and(|s| s.starts_with("json")) =>
            {
                Some(session(CHECK, Check::new(cwd)))
            }
            (Some("tree"), _) => Some(rows(TREE, ["Crate", "Version", "Details"], dependency)),
            (Some("audit" | "outdated"), _) if !cmd.has_flag(&["--json"]) => {
                Some(session(AUDIT, Audit::default()))
            }
            _ => None,
        },
        _ => None,
    }
}

fn test_result(line: &str) -> Option<(&str, LensTone, &str)> {
    let (name, status) = if let Some(test) = line.strip_prefix("test ") {
        let (name, status) = test.rsplit_once(" ... ")?;
        (name, status.split([',', ' ']).next()?)
    } else {
        let (status, rest) = line.split_once(char::is_whitespace)?;
        if !matches!(status, "PASS" | "FAIL" | "SKIP") {
            return None;
        }
        let rest = rest.trim_start();
        let name = if rest.starts_with('[') {
            rest.split_once(']')?.1.trim_start()
        } else {
            rest
        };
        (name, status)
    };
    Some((status, result_tone(status)?, name))
}

#[derive(Default)]
pub(super) struct Check {
    cwd: Option<String>,
    diagnostics: Statuses,
    pending: bool,
    plain_error: Option<String>,
}

impl Check {
    pub fn new(cwd: Option<&str>) -> Self {
        Self {
            cwd: cwd.map(str::to_owned),
            ..Self::default()
        }
    }
}

impl Parser for Check {
    fn push(&mut self, line: &str) {
        let line = line.trim();
        if let Some(location) = line.strip_prefix("-->")
            && (self.pending || self.plain_error.is_some())
        {
            if let Some((file, row, col)) = coordinates(location.trim()) {
                let target = resolve_path_target(file, self.cwd.as_deref(), Some(row), Some(col));
                if let Some(message) = self.plain_error.take() {
                    self.diagnostics
                        .diagnostic(None, "error", Error, &message, target);
                } else if let Some(item) = self.diagnostics.last() {
                    item.target = target;
                }
            }
            self.pending = false;
            return;
        }
        let Some((kind, message)) = line.split_once(": ") else {
            return;
        };
        let tone = match kind {
            "warning" => Warning,
            "error" => Error,
            _ if kind.starts_with("error[") && kind.ends_with(']') => Error,
            _ => return,
        };
        self.pending = false;
        // Cargo itself and compiler footers also use "error:". Only promote
        // an unnumbered error when a source location identifies a diagnostic.
        self.plain_error = None;
        if kind == "error" {
            self.plain_error = Some(message.into());
            return;
        }
        if message.contains(" warnings emitted")
            || message.contains(" warning emitted")
            || message.contains(" generated ") && message.contains(" warning")
        {
            return;
        }
        self.pending = self
            .diagnostics
            .diagnostic(None, kind, tone, message, None)
            .is_some();
    }
    fn body(&self) -> Option<LensNode> {
        self.diagnostics.node()
    }
    fn summary(&self) -> Vec<SummaryBadge> {
        self.diagnostics.problems()
    }
}

fn dependency(line: &str) -> Option<[LensCell; 3]> {
    let line = line.trim_start_matches([' ', '│', '├', '└', '─']);
    let fields = fields_with_tail(line, 3)?;
    let v = fields[1].strip_prefix('v')?;
    if !v.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    Some([text(fields[0]), text(fields[1]), text(fields[2])])
}

#[derive(Default)]
struct Rustup(Statuses);

impl Parser for Rustup {
    fn push(&mut self, line: &str) {
        let (name, flags) = line.trim().split_once(" (").unwrap_or((line.trim(), ""));
        if name.is_empty()
            || !name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
        {
            return;
        }
        let flags = flags.trim_end_matches(')');
        let tone = if flags
            .split(", ")
            .any(|s| matches!(s, "default" | "active" | "installed"))
        {
            Success
        } else {
            Muted
        };
        self.0.add(None, flags, tone, name, None);
    }
    fn body(&self) -> Option<LensNode> {
        self.0.node()
    }
}

#[derive(Default)]
struct Audit {
    items: Statuses,
    current: bool,
    outdated: bool,
}

impl Parser for Audit {
    fn push(&mut self, line: &str) {
        let line = line.trim();
        if line.starts_with("Name") && line.contains("Latest") {
            self.outdated = true;
        } else if self.outdated {
            if let Some(parts) = fields_with_tail(line, 3)
                && parts[1].starts_with(|c: char| c.is_ascii_digit())
                && let Some(item) = self.items.add(None, "outdated", Warning, parts[0], None)
            {
                item.detail = Some(line[parts[0].len()..].trim().into());
            }
        } else if let Some((key, value)) = line.split_once(':') {
            let value = value.trim();
            if key == "Crate" && !value.is_empty() {
                self.current = self
                    .items
                    .add(None, "advisory", Info, value, None)
                    .is_some();
            } else if self.current
                && let Some(item) = self.items.last()
            {
                match key {
                    "Title" => item.detail = Some(value.into()),
                    "Severity" => {
                        if let Some((label, tone)) = value
                            .split(|c: char| !c.is_ascii_alphabetic())
                            .find_map(|s| severity(s).map(|t| (s, t)))
                        {
                            item.badge = label.into();
                            item.tone = tone;
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    fn body(&self) -> Option<LensNode> {
        self.items.node()
    }
}
