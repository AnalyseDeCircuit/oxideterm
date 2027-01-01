use std::collections::{HashMap, HashSet};

use serde_json::Value;

use super::Parser;
use crate::parse::{entry, metadata, summary};
use crate::{
    LensCell, LensNode, LensTable, LensTone, MAX_LENS_ROWS, ParsedCommand, PathTarget, StatusItem,
    StatusSection, SummaryBadge, TextSpan, resolve_path_target,
};
use LensTone::{Error, Info, Muted, Success, Warning};

pub(super) fn short(cmd: &ParsedCommand, flags: &str) -> bool {
    cmd.flags().any(|arg| {
        arg.strip_prefix('-')
            .is_some_and(|s| !s.starts_with('-') && s.chars().any(|c| flags.contains(c)))
    })
}

pub(super) fn path(display: &str, cwd: Option<&str>) -> LensCell {
    LensCell::Path {
        display: display.into(),
        target: resolve_path_target(display, cwd, None, None),
    }
}

pub(super) fn mono(value: impl Into<String>, tone: LensTone) -> LensCell {
    LensCell::Spans(vec![TextSpan {
        text: value.into(),
        mono: true,
        tone,
        ..TextSpan::default()
    }])
}

pub(super) fn coordinates(position: &str) -> Option<(&str, u32, u32)> {
    let (prefix, col) = position.rsplit_once(':')?;
    let (file, line) = prefix.rsplit_once(':')?;
    Some((file, line.parse().ok()?, col.parse().ok()?))
}

// Terse listings have no header or fixed fields to distinguish stderr from a name.
pub(super) fn listing(line: &str) -> bool {
    !line.trim().is_empty()
        && !line.contains('\0')
        && !line.contains(": ")
        && !line.starts_with("Usage:")
        && !line.eq_ignore_ascii_case("permission denied")
        && !line.ends_with(" not found")
}

pub(super) fn severity(s: &str) -> Option<LensTone> {
    match s.to_ascii_lowercase().as_str() {
        "critical" | "high" => Some(Error),
        "medium" | "moderate" => Some(Warning),
        "low" => Some(Info),
        _ => None,
    }
}

#[derive(Default)]
pub(super) struct Statuses {
    sections: Vec<StatusSection>,
    by_file: HashMap<String, usize>,
    len: usize,
    errors: usize,
    warnings: usize,
}

impl Statuses {
    // Count all diagnostics, even after the last visible row. Test failures
    // and other status rows can have the same tone without being diagnostics.
    pub fn diagnostic(
        &mut self,
        file: Option<&str>,
        badge: &str,
        tone: LensTone,
        title: &str,
        target: Option<PathTarget>,
    ) -> Option<&mut StatusItem> {
        self.errors += usize::from(tone == Error);
        self.warnings += usize::from(tone == Warning);
        self.add(file, badge, tone, title, target)
    }

    pub fn add(
        &mut self,
        file: Option<&str>,
        badge: &str,
        tone: LensTone,
        title: &str,
        target: Option<PathTarget>,
    ) -> Option<&mut StatusItem> {
        if self.len >= MAX_LENS_ROWS {
            return None;
        }
        let key = file.unwrap_or_default();
        let index = if let Some(&index) = self.by_file.get(key) {
            index
        } else {
            let index = self.sections.len();
            self.sections.push(StatusSection {
                title: file.map(str::to_owned),
                items: Vec::new(),
            });
            self.by_file.insert(key.into(), index);
            index
        };
        self.len += 1;
        let items = &mut self.sections[index].items;
        items.push(StatusItem {
            badge: badge.into(),
            tone,
            title: title.into(),
            detail: None,
            target,
        });
        items.last_mut()
    }

    // Only ungrouped parsers attach continuation lines to the previous item.
    pub fn last(&mut self) -> Option<&mut StatusItem> {
        self.sections.last_mut()?.items.last_mut()
    }

    pub fn node(&self) -> Option<LensNode> {
        (!self.sections.is_empty()).then(|| LensNode::StatusList(self.sections.clone()))
    }

    pub fn problems(&self) -> Vec<SummaryBadge> {
        problem_counts(self.errors, self.warnings)
    }
}

fn problem_counts(errors: usize, warnings: usize) -> Vec<SummaryBadge> {
    [(errors, "error", Error), (warnings, "warning", Warning)]
        .map(|(count, label, tone)| {
            let plural = if count == 1 { "" } else { "s" };
            summary(format!("{count} {label}{plural}"), tone)
        })
        .into()
}

// Verbose runners print individual results, while quiet runs may only have
// suite lines and a test total. Prefer the runner's totals when present.
pub(super) struct Results {
    parse: fn(&str) -> Option<(&str, LensTone, &str)>,
    statuses: Statuses,
    counts: [usize; 3],
    reported: Option<[usize; 3]>,
    skipped: &'static str,
}

impl Results {
    fn totals(&self) -> [(usize, &'static str, LensTone); 3] {
        let [passed, failed, skipped] = self.reported.unwrap_or(self.counts);
        [
            (passed, "passed", Success),
            (failed, "failed", Error),
            (skipped, self.skipped, Muted),
        ]
    }

    pub fn new(skipped: &'static str, parse: fn(&str) -> Option<(&str, LensTone, &str)>) -> Self {
        Self {
            parse,
            statuses: Statuses::default(),
            counts: [0; 3],
            reported: None,
            skipped,
        }
    }
}

impl Parser for Results {
    fn push(&mut self, line: &str) {
        let line = line.trim();
        if let Some((badge, tone, name)) = (self.parse)(line) {
            self.counts[match tone {
                Success => 0,
                Error => 1,
                _ => 2,
            }] += 1;
            self.statuses.add(None, badge, tone, name, None);
        } else if line.starts_with("Tests ")
            || line.starts_with("Tests:")
            || line.starts_with("test result:")
            || line.starts_with("===")
            || line.ends_with("s")
                && line.contains(" in ")
                && line.starts_with(|c: char| c.is_ascii_digit())
        {
            let mut previous = "";
            for word in line.split_whitespace() {
                let index = match word.trim_end_matches([',', ';']) {
                    "passed" => 0,
                    "failed" | "error" | "errors" => 1,
                    "ignored" | "skipped" | "xfailed" => 2,
                    _ => {
                        previous = word;
                        continue;
                    }
                };
                if let Ok(count) = previous.parse::<usize>() {
                    let totals = self.reported.get_or_insert([0; 3]);
                    totals[index] = totals[index].saturating_add(count);
                }
                previous = word;
            }
        }
    }

    fn body(&self) -> Option<LensNode> {
        if let Some(node) = self.statuses.node() {
            return Some(node);
        }
        self.reported?;
        let mut totals = Statuses::default();
        for (count, label, tone) in self.totals() {
            totals.add(None, &count.to_string(), tone, label, None);
        }
        totals.node()
    }

    fn summary(&self) -> Vec<SummaryBadge> {
        self.totals()
            .into_iter()
            .map(|(count, label, tone)| summary(format!("{count} {label}"), tone))
            .collect()
    }
}

pub(super) fn result_tone(status: &str) -> Option<LensTone> {
    match status {
        "ok" | "PASS" | "PASSED" | "✓" | "✔" | "√" => Some(Success),
        "FAILED" | "FAIL" | "ERROR" | "×" | "✕" | "✗" | "✖" => Some(Error),
        "ignored" | "SKIP" | "SKIPPED" | "XFAIL" | "?" | "↓" | "○" => Some(Muted),
        _ => None,
    }
}

// Both linters and search tools put the optional column before a free-form
// message. Only consume it if it is followed by a field delimiter.
pub(super) fn location(s: &str) -> Option<(u32, Option<u32>, &str)> {
    let (line, rest) = s.split_once(':')?;
    let line = line.parse().ok()?;
    if let Some((col, message)) = rest.split_once(':')
        && let Ok(col) = col.parse()
    {
        return Some((line, Some(col), message));
    }
    Some((line, None, rest))
}

pub(super) struct Diagnostics {
    pub cwd: Option<String>,
    pub file: Option<String>,
    pub statuses: Statuses,
    pub parse: fn(&mut Diagnostics, &str) -> Option<()>,
    summarize: bool,
}

impl Diagnostics {
    pub fn new(cwd: Option<&str>, parse: fn(&mut Diagnostics, &str) -> Option<()>) -> Self {
        Self {
            cwd: cwd.map(str::to_owned),
            file: None,
            statuses: Statuses::default(),
            parse,
            summarize: false,
        }
    }

    pub fn with_summary(mut self) -> Self {
        self.summarize = true;
        self
    }

    pub fn add(
        &mut self,
        file: Option<&str>,
        line: u32,
        col: Option<u32>,
        message: &str,
        warning: bool,
    ) -> Option<()> {
        let file = file.or(self.file.as_deref())?;
        let (badge, tone) = if warning {
            ("warning", Warning)
        } else {
            ("error", Error)
        };
        let target = resolve_path_target(file, self.cwd.as_deref(), Some(line), col);
        self.statuses
            .diagnostic(Some(file), badge, tone, message.trim(), target);
        Some(())
    }
}

impl Parser for Diagnostics {
    fn push(&mut self, line: &str) {
        (self.parse)(self, line.trim());
    }

    fn body(&self) -> Option<LensNode> {
        self.statuses.node()
    }

    fn summary(&self) -> Vec<SummaryBadge> {
        if self.summarize {
            self.statuses.problems()
        } else {
            Vec::new()
        }
    }
}

const JSON_LIMIT: usize = 2 * 1024 * 1024;

#[derive(Default)]
pub(super) struct Json {
    records_only: bool,
    buffer: String,
    started: bool,
    overflow: bool,
}

fn display(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        _ => value.to_string(),
    }
}

impl Json {
    pub fn cloud() -> Self {
        Self {
            records_only: true,
            ..Self::default()
        }
    }

    pub fn contents(&self) -> Option<&str> {
        (!self.overflow).then_some(&self.buffer)
    }
}

impl Parser for Json {
    fn push(&mut self, line: &str) {
        if self.overflow {
            return;
        }
        if line.len() + usize::from(self.started) > JSON_LIMIT - self.buffer.len() {
            self.buffer = String::new();
            self.overflow = true;
            return;
        }
        if self.started {
            self.buffer.push('\n');
        }
        self.started = true;
        self.buffer.push_str(line);
    }

    fn body(&self) -> Option<LensNode> {
        let root: Value = serde_json::from_str(self.contents()?).ok()?;
        let objects = match &root {
            Value::Array(rows) => rows,
            Value::Object(map)
                if self.records_only && map.len() == 1 && map.values().next()?.is_array() =>
            {
                map.values().next()?.as_array()?
            }
            Value::Object(map)
                if !self.records_only || map.values().all(|v| !v.is_array() && !v.is_object()) =>
            {
                return metadata(
                    map.iter()
                        .take(MAX_LENS_ROWS)
                        .map(|(k, v)| entry(k, display(v)))
                        .collect(),
                );
            }
            _ => return None,
        };
        if !objects.iter().all(Value::is_object) {
            if self.records_only {
                return None;
            }
            let mut table = LensTable::new(["Value"], |_| false);
            for value in objects.iter().take(MAX_LENS_ROWS) {
                table.push_row([LensCell::Text(display(value))]);
            }
            table.truncated_rows = objects.len() - table.rows.len();
            return table.node();
        }
        let visible = &objects[..objects.len().min(MAX_LENS_ROWS)];
        let mut seen = HashSet::new();
        let mut keys = Vec::new();
        for row in visible {
            for key in row.as_object()?.keys() {
                if seen.insert(key) {
                    keys.push(key.as_str());
                }
            }
        }
        // Sparse records with disjoint keys must not expand into a quadratic grid.
        const MAX_GRID_BYTES: usize = 16 * 1024 * 1024;
        if keys.is_empty() || keys.len() > MAX_GRID_BYTES / size_of::<LensCell>() / visible.len() {
            return None;
        }
        let mut table = LensTable::new(keys.iter().copied(), |_| false);
        for row in visible {
            table.push_row(
                keys.iter()
                    .map(|key| LensCell::Text(row.get(*key).map(display).unwrap_or_default())),
            );
        }
        table.truncated_rows = objects.len() - visible.len();
        Some(LensNode::Table(table))
    }
}
