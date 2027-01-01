use super::shared::{Json, Statuses, mono, short};
use super::system::sensitive;
use super::{Parser, rows, session};
use crate::parse::{entry, metadata, summary, text};
use crate::{
    HeaderTable, KeyValueEntry, KeyValueSection, Lens, LensCell, LensDescriptor, LensFamily,
    LensNode, LensTable, LensTone, MAX_LENS_ROWS, ParsedCommand, SummaryBadge, resolve_path_target,
};
use LensTone::{Accent, Error, Info, Muted, Success};

const DIFF: LensDescriptor = LensDescriptor {
    id: "view.diff",
    title: "Unified diff",
};
const JSON: LensDescriptor = LensDescriptor {
    id: "view.json",
    title: "JSON / YAML",
};
const DB: LensDescriptor = LensDescriptor {
    id: "view.db_table",
    title: "Query results",
};
const CSV: LensDescriptor = LensDescriptor {
    id: "view.csv_table",
    title: "Table",
};
const GRON: LensDescriptor = LensDescriptor {
    id: "view.gron",
    title: "gron",
};
const TAIL: LensDescriptor = LensDescriptor {
    id: "view.tail",
    title: "File contents",
};

pub(super) const FAMILY: LensFamily = LensFamily {
    id: "view",
    lenses: &[DIFF, JSON, DB, CSV, GRON, TAIL],
    open,
};

fn open(cmd: &ParsedCommand, cwd: Option<&str>) -> Option<Box<dyn Lens>> {
    match cmd.program() {
        "diff" if short(cmd, "u") || cmd.has_flag(&["--unified"]) => {
            Some(diff(cwd.unwrap_or_default().into()))
        }
        "jq" | "yq" => Some(session(JSON, Structured(Json::default()))),
        "gron" if !short(cmd, "u") && !cmd.has_flag(&["--ungron"]) => {
            Some(rows(GRON, ["Path", "Value"], gron))
        }
        "head" | "tail" | "cat" | "bat" if !short(cmd, "fF") && !cmd.has_flag(&["--follow"]) => {
            Some(session(TAIL, Files::default()))
        }
        "column" if short(cmd, "t") || cmd.has_flag(&["--table"]) => Some(csv()),
        "csvlook" => Some(csv()),
        "xsv" | "qsv" if cmd.subcommand(&[]) == Some("table") => Some(csv()),
        "mlr" if cmd.has_flag(&["--opprint"]) => Some(csv()),
        _ if query(cmd) => Some(session(DB, Grid::default())),
        _ => None,
    }
}

fn query(cmd: &ParsedCommand) -> bool {
    let flags: &[&str] =
        match cmd.program() {
            "psql" => &["-c", "--command", "-f", "--file"],
            "mysql" | "mariadb" => &["-e", "--execute"],
            "clickhouse-client" => &["-q", "--query", "--queries-file"],
            "sqlite3" | "duckdb" => {
                if cmd.has_flag(&["-interactive", "-i"]) {
                    return false;
                }
                let valued = [
                    "-init",
                    "-separator",
                    "-nullvalue",
                    "-newline",
                    "-cmd",
                    "-o",
                    "-s",
                ];
                if cmd.positionals(&valued).nth(1).is_some() {
                    return true;
                }
                // DuckDB also has single-dash options like -csv and -column.
                return cmd.program() == "duckdb"
                    && (cmd.args().windows(2).any(|pair| {
                        matches!(pair[0].as_str(), "-c" | "-f") && !pair[1].is_empty()
                    }) || cmd
                        .flag_value(&["--command", "--file"])
                        .is_some_and(|s| !s.is_empty()));
            }
            _ => return false,
        };
    cmd.flag_value(flags).is_some_and(|s| !s.is_empty())
}

pub(super) fn diff(directory: String) -> Box<dyn Lens> {
    session(
        DIFF,
        Diff {
            directory,
            ..Diff::default()
        },
    )
}

#[derive(Default)]
struct Diff {
    directory: String,
    old: Option<String>,
    file: Option<String>,
    hunk: Option<(u32, u32)>,
    target: Option<crate::PathTarget>,
    changes: Statuses,
    added: usize,
    removed: usize,
}

fn range(s: &str, sign: char) -> Option<(u32, u32)> {
    let s = s.strip_prefix(sign)?;
    let (start, count) = s.split_once(',').unwrap_or((s, "1"));
    Some((start.parse().ok()?, count.parse().ok()?))
}

impl Parser for Diff {
    fn push(&mut self, line: &str) {
        if let Some((old, new)) = &mut self.hunk {
            let (sign, tone) = match line.as_bytes().first() {
                Some(b'+') if *new > 0 => {
                    *new -= 1;
                    self.added += 1;
                    ("+", Success)
                }
                Some(b'-') if *old > 0 => {
                    *old -= 1;
                    self.removed += 1;
                    ("-", Error)
                }
                Some(b' ') if *old > 0 && *new > 0 => {
                    *old -= 1;
                    *new -= 1;
                    (" ", Muted)
                }
                Some(b'\\') => return,
                _ => {
                    self.hunk = None;
                    self.push(line);
                    return;
                }
            };
            if let Some(item) = self
                .changes
                .add(self.file.as_deref(), sign, tone, &line[1..], None)
            {
                item.target = self.target.clone();
            }
            if sign != "-"
                && let Some(target) = &mut self.target
            {
                target.line = target.line.map(|n| n.saturating_add(1));
            }
            if *old == 0 && *new == 0 {
                self.hunk = None;
            }
            return;
        }
        if let Some(path) = line.strip_prefix("--- ") {
            self.file = None;
            self.old = path.split('\t').next().map(str::to_owned);
        } else if let Some(path) = line.strip_prefix("+++ ")
            && let Some(old) = self.old.take()
        {
            let path = path.split('\t').next().unwrap_or(path).trim_matches('"');
            let path = if path == "/dev/null" {
                let old = old.trim_matches('"');
                old.strip_prefix("a/").unwrap_or(old)
            } else {
                path.strip_prefix("b/").unwrap_or(path)
            };
            self.file = Some(path.into());
        } else if let Some(file) = self.file.as_deref()
            && let Some((ranges, _)) = line.strip_prefix("@@ ").and_then(|s| s.split_once(" @@"))
            && let Some((before, after)) = ranges.split_once(' ')
            && let Some((_, old)) = range(before, '-')
            && let Some((start, new)) = range(after, '+')
        {
            self.hunk = Some((old, new));
            self.target =
                resolve_path_target(file, Some(&self.directory), Some(start.max(1)), None);
            self.changes
                .add(Some(file), "@@", Info, line, self.target.clone());
        }
    }

    fn body(&self) -> Option<LensNode> {
        self.changes.node()
    }

    fn summary(&self) -> Vec<SummaryBadge> {
        vec![
            summary(format!("+{}", self.added), Success),
            summary(format!("-{}", self.removed), Error),
        ]
    }
}

struct Structured(Json);

impl Parser for Structured {
    fn push(&mut self, line: &str) {
        self.0.push(line);
    }

    fn body(&self) -> Option<LensNode> {
        let source = self.0.contents()?;
        if source.trim_start().starts_with(['{', '[']) {
            return self.0.body();
        }
        let mut entries = Vec::new();
        for line in source.lines().map(str::trim) {
            if matches!(line, "" | "---" | "...") || line.starts_with('#') {
                continue;
            }
            let (key, value) = line.split_once(": ")?;
            if key.is_empty()
                || !key
                    .chars()
                    .all(|c| c.is_alphanumeric() || "._-".contains(c))
                || matches!(
                    key.to_ascii_lowercase().as_str(),
                    "error" | "fatal" | "jq" | "yq"
                )
            {
                return None;
            }
            if entries.len() < MAX_LENS_ROWS {
                entries.push(entry(key, value.trim()));
            }
        }
        metadata(entries)
    }
}

fn gron(line: &str) -> Option<[LensCell; 2]> {
    let (path, value) = line.trim().strip_suffix(';')?.split_once(" = ")?;
    if !(path == "json" || path.starts_with("json.") || path.starts_with("json[")) {
        return None;
    }
    Some([mono(path, Accent), text(value)])
}

fn csv() -> Box<dyn Lens> {
    session(
        CSV,
        Grid {
            aligned: true,
            ..Grid::default()
        },
    )
}

#[derive(Default)]
struct Grid {
    aligned: bool,
    layout: Option<HeaderTable>,
    separator: Option<char>,
    bordered: bool,
    table: LensTable,
    count: Option<SummaryBadge>,
}

impl Parser for Grid {
    fn push(&mut self, line: &str) {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            return;
        }
        if let Some(count) = trimmed.strip_prefix('(').and_then(|s| s.strip_suffix(')'))
            && let Some((n, "row" | "rows")) = count.split_once(' ')
            && n.parse::<usize>().is_ok()
        {
            self.count = Some(summary(count, Info));
            return;
        }
        if trimmed.chars().all(|c| "-+:| ─┼┌┬┐├┤└┴┘╭╮╰╯".contains(c)) {
            return;
        }
        if let Some(layout) = &self.layout {
            let fields = layout.row(line);
            if fields.iter().filter(|s| !s.is_empty()).count() >= 2 {
                self.table.push_fields(&fields, |_, s| text(s));
            }
            return;
        }
        if self.separator.is_none() {
            self.separator = trimmed.chars().find(|c| matches!(c, '|' | '│'));
            self.bordered = self
                .separator
                .is_some_and(|sep| trimmed.starts_with(sep) && trimmed.ends_with(sep));
        }
        if let Some(sep) = self.separator {
            if !trimmed.contains(sep) {
                return;
            }
            let inner = if self.bordered {
                let Some(inner) = trimmed.strip_prefix(sep).and_then(|s| s.strip_suffix(sep))
                else {
                    return;
                };
                inner
            } else {
                trimmed
            };
            let fields: Vec<_> = inner.split(sep).map(str::trim).collect();
            if self.table.columns.is_empty() {
                self.table = LensTable::new(fields, |_| false);
            } else if fields.len() == self.table.columns.len() {
                self.table.push_fields(&fields, |_, s| text(s));
            }
        } else if self.aligned
            && let Some(layout) = HeaderTable::parse(line)
        {
            self.table = LensTable::new(layout.headers().iter().map(String::as_str), |_| false);
            self.layout = Some(layout);
        }
    }

    fn body(&self) -> Option<LensNode> {
        self.table.node()
    }

    fn summary(&self) -> Vec<SummaryBadge> {
        self.count.iter().cloned().collect()
    }
}

#[derive(Default)]
struct Files {
    json: Json,
    in_json: bool,
    sections: Vec<KeyValueSection>,
    config: Vec<KeyValueEntry>,
    count: usize,
    plain: bool,
}

fn config(line: &str) -> Option<KeyValueEntry> {
    let (key, value) = line
        .strip_prefix("export ")
        .unwrap_or(line)
        .split_once('=')?;
    if !key.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        || !key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        || value.starts_with('=')
    {
        return None;
    }
    if sensitive(key) {
        let mut field = entry(key, "••••");
        field.tone = Muted;
        return Some(field);
    }
    Some(entry(key, value))
}

impl Parser for Files {
    fn push(&mut self, line: &str) {
        if self.in_json {
            self.json.push(line);
            return;
        }
        if self.count >= MAX_LENS_ROWS || self.plain {
            return;
        }
        let trimmed = line.trim();
        if let Some(path) = trimmed
            .strip_prefix("==> ")
            .and_then(|s| s.strip_suffix(" <=="))
        {
            self.sections.push(KeyValueSection {
                title: Some(path.into()),
                entries: Vec::new(),
            });
            self.count += 1;
        } else if let Some(section) = self.sections.last_mut() {
            if !trimmed.is_empty() {
                let field = config(trimmed).unwrap_or_else(|| entry("", line));
                section.entries.push(field);
                self.count += 1;
            }
        } else if self.config.is_empty() && (trimmed.is_empty() || trimmed.starts_with(['[', '{']))
        {
            // Leading whitespace is part of the JSON byte budget, too.
            self.in_json = !trimmed.is_empty();
            self.json.push(line);
        } else if !trimmed.is_empty() && !trimmed.starts_with('#') {
            if let Some(field) = config(trimmed) {
                self.config.push(field);
                self.count += 1;
            } else {
                self.plain = true;
                self.config.clear();
            }
        }
    }

    fn body(&self) -> Option<LensNode> {
        if self.in_json {
            return self.json.body();
        }
        if !self.sections.is_empty() {
            return Some(LensNode::KeyValue(self.sections.clone()));
        }
        if self.config.len() >= 2 {
            return metadata(self.config.clone());
        }
        None
    }
}
