use super::shared::{Diagnostics, Results, Statuses, coordinates, result_tone, severity};
use super::{Parser, session};
use crate::parse::{badge, fields_with_tail, text};
use crate::{
    HeaderTable, Lens, LensDescriptor, LensFamily, LensNode, LensTable, LensTone, ParsedCommand,
};

const TEST: LensDescriptor = LensDescriptor {
    id: "js.test",
    title: "JavaScript tests",
};
const OUTDATED: LensDescriptor = LensDescriptor {
    id: "js.outdated",
    title: "Outdated packages",
};
const AUDIT: LensDescriptor = LensDescriptor {
    id: "js.audit",
    title: "Package audit",
};
const LINT: LensDescriptor = LensDescriptor {
    id: "js.lint",
    title: "JavaScript diagnostics",
};
const OXLINT: LensDescriptor = LensDescriptor {
    id: "js.oxlint",
    title: "oxlint",
};

pub(super) const FAMILY: LensFamily = LensFamily {
    id: "js",
    lenses: &[TEST, OUTDATED, AUDIT, LINT, OXLINT],
    open,
};

fn open(cmd: &ParsedCommand, cwd: Option<&str>) -> Option<Box<dyn Lens>> {
    let program = cmd.program();
    if program == "oxlint" && !matches!(cmd.flag_value(&["--format", "-f"]), Some("json")) {
        return Some(session(
            OXLINT,
            Oxlint {
                cwd: cwd.map(str::to_owned),
                ..Oxlint::default()
            },
        ));
    }
    if !matches!(
        program,
        "bun" | "npm" | "pnpm" | "yarn" | "vitest" | "jest" | "eslint" | "tsc" | "biome"
    ) {
        return None;
    }
    let sub = cmd.subcommand(&[]);
    if cmd.args().iter().any(|a| {
        matches!(
            a.split_once('=').map_or(a.as_str(), |(k, _)| k),
            "--json" | "--watch" | "--watchAll"
        )
    }) {
        return None;
    }
    match (program, sub) {
        ("jest" | "vitest", _) | ("npm" | "pnpm" | "bun", Some("test")) => {
            Some(session(TEST, Results::new("skipped", test_result)))
        }
        ("npm" | "pnpm" | "bun" | "yarn", Some("outdated")) => {
            Some(session(OUTDATED, Outdated::default()))
        }
        ("npm" | "pnpm", Some("audit"))
            if !cmd.args().iter().any(|a| a == "fix") && !cmd.has_flag(&["--fix"]) =>
        {
            Some(session(AUDIT, Audit::default()))
        }
        ("tsc" | "eslint", _) | ("biome", Some("check"))
            if !cmd.has_flag(&["-w"])
                && !cmd
                    .flag_value(&["--format", "-f", "--reporter"])
                    .is_some_and(|s| s.starts_with("json")) =>
        {
            Some(session(LINT, Diagnostics::new(cwd, diagnostic)))
        }
        _ => None,
    }
}

#[derive(Default)]
struct Oxlint {
    cwd: Option<String>,
    pending: Option<(LensTone, String)>,
    statuses: Statuses,
}

impl Parser for Oxlint {
    fn push(&mut self, line: &str) {
        let line = line.trim();
        if let Some((_, rest)) = line.split_once("╭─[")
            && let Some((position, _)) = rest.split_once(']')
            && let Some((file, row, col)) = coordinates(position)
            && let Some((tone, title)) = self.pending.take()
        {
            let target =
                crate::resolve_path_target(file, self.cwd.as_deref(), Some(row), Some(col));
            let badge = if tone == LensTone::Error {
                "error"
            } else {
                "warning"
            };
            self.statuses
                .diagnostic(Some(file), badge, tone, &title, target);
        } else if let Some((marker, message)) = line.split_once([' ', ':']) {
            let tone = match marker {
                "×" | "error" => LensTone::Error,
                "⚠" | "⚠️" | "warning" => LensTone::Warning,
                _ => return,
            };
            self.pending = Some((tone, message.trim().into()));
        }
    }

    fn body(&self) -> Option<LensNode> {
        self.statuses.node()
    }

    fn summary(&self) -> Vec<crate::SummaryBadge> {
        self.statuses.problems()
    }
}

fn test_result(line: &str) -> Option<(&str, LensTone, &str)> {
    let (status, name) = line.split_once(char::is_whitespace)?;
    let status = status.trim_matches(['(', ')']);
    Some((status, result_tone(status)?, name.trim_start()))
}

#[derive(Default)]
struct Outdated {
    header: Option<HeaderTable>,
    table: LensTable,
}

impl Parser for Outdated {
    fn push(&mut self, line: &str) {
        let line = line.trim();
        let boxed = line.starts_with('│') || line.starts_with('|');
        let normalized;
        let line = if boxed {
            normalized = line
                .trim_matches(['│', '|'])
                .split(['│', '|'])
                .map(str::trim)
                .collect::<Vec<_>>()
                .join("\t");
            normalized.as_str()
        } else {
            line
        };
        if line.starts_with("Package") && line.contains("Current") && line.contains("Latest") {
            self.header = HeaderTable::parse(line)
                .filter(|h| {
                    ["Package", "Current", "Latest"]
                        .iter()
                        .all(|key| h.headers().iter().any(|s| s == *key))
                })
                .or_else(|| {
                    HeaderTable::parse(&line.split_whitespace().collect::<Vec<_>>().join("  "))
                });
            if let Some(header) = &self.header {
                self.table = LensTable::new(header.headers().iter().map(String::as_str), |_| false);
            }
        } else if let Some(header) = &self.header
            && !line.starts_with(['└', '├', '┌'])
        {
            let mut fields = header.row(line);
            if fields.iter().any(|s| s.is_empty()) && !boxed {
                let Some(parts) = fields_with_tail(line, header.headers().len()) else {
                    return;
                };
                fields = parts;
            }
            let Some(index) = header.headers().iter().position(|s| s == "Current") else {
                return;
            };
            let current = fields[index];
            if current.is_empty() || fields[0].ends_with(':') {
                return;
            }
            self.table.push_fields(&fields, |label, value| {
                if label == "Latest" && !value.is_empty() && value != current {
                    badge(value, LensTone::Warning)
                } else {
                    text(value)
                }
            });
        }
    }
    fn body(&self) -> Option<LensNode> {
        self.table.node()
    }
}

#[derive(Default)]
struct Audit {
    items: Statuses,
    package: Option<String>,
}

impl Parser for Audit {
    fn push(&mut self, line: &str) {
        let line = line.trim().trim_matches(['│', '|']).trim();
        if let Some(level) = line.strip_prefix("Severity: ")
            && let Some(tone) = severity(level)
        {
            let name = self.package.take().unwrap_or_else(|| "Dependency".into());
            self.items.add(None, level, tone, &name, None);
        } else if line.starts_with("0 vulnerabilities")
            || line.starts_with("found 0 vulnerabilities")
        {
            self.items
                .add(None, "0", LensTone::Success, "vulnerabilities", None);
        } else if line.contains("vulnerabilit")
            || line.contains(" | ")
            || line.starts_with("Severity:")
        {
            // npm puts the count first, while pnpm can use "high: 2".
            for part in line.split(['(', ')', ',', '|', '│']) {
                let mut words = part
                    .split([' ', ':'])
                    .filter(|s| !s.is_empty() && *s != "Severity");
                if let (Some(a), Some(b)) = (words.next(), words.next()) {
                    let (count, level) = if a.parse::<u64>().is_ok() {
                        (a, b)
                    } else {
                        (b, a)
                    };
                    if count.parse::<u64>().is_ok()
                        && let Some(tone) = severity(level)
                    {
                        self.items.add(None, level, tone, count, None);
                    }
                }
            }
        } else if let Some((label, description)) =
            line.split_once(['│', '|']).or_else(|| line.split_once(' '))
            && let Some(tone) = severity(label.trim())
        {
            self.items
                .add(None, label.trim(), tone, description.trim(), None);
        } else if line.contains("  ") || line.split_whitespace().count() == 2 {
            self.package = Some(line.into());
        }
    }
    fn body(&self) -> Option<LensNode> {
        self.items.node()
    }
}

fn diagnostic(d: &mut Diagnostics, line: &str) -> Option<()> {
    if let Some((position, message)) = line.split_once("): ")
        && let Some((file, coords)) = position.rsplit_once('(')
    {
        let (row, col) = coords.split_once(',')?;
        d.add(
            Some(file),
            row.parse().ok()?,
            Some(col.parse().ok()?),
            message,
            message.starts_with("warning"),
        )?;
    } else if let Some((position, message)) = line
        .split_once(" - ")
        .or_else(|| line.split_once(char::is_whitespace))
        && position.contains(':')
    {
        let (prefix, col) = position.rsplit_once(':')?;
        let (file, row) = if let Some((file, row)) = prefix.rsplit_once(':') {
            (Some(file), row)
        } else {
            (None, prefix)
        };
        let row = row.parse().ok()?;
        let col = col.parse().ok()?;
        let message = message.trim();
        let warning = message.starts_with("warn") || message.contains(" warning");
        d.add(file, row, Some(col), message, warning)?;
    } else if line.contains('.') && !line.contains(':') && !line.starts_with(['✖', ' ']) {
        d.file = Some(line.into());
    }
    Some(())
}
