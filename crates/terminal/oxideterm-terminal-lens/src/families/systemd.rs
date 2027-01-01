use super::{Parser, session};
use crate::parse::{badge, fields_with_tail, text};
use crate::{
    KeyValueEntry, KeyValueSection, Lens, LensDescriptor, LensFamily, LensNode, LensTable,
    LensTone, MAX_LENS_ROWS, ParsedCommand, TextSpan, classify_status_tone,
};

const UNITS: LensDescriptor = LensDescriptor {
    id: "systemd.units",
    title: "systemctl list-units",
};
const STATUS: LensDescriptor = LensDescriptor {
    id: "systemd.status",
    title: "systemctl status",
};

pub(super) const FAMILY: LensFamily = LensFamily {
    id: "systemd",
    lenses: &[UNITS, STATUS],
    open,
};

fn open(cmd: &ParsedCommand, _: Option<&str>) -> Option<Box<dyn Lens>> {
    if cmd.program() != "systemctl" || cmd.has_any_flag_prefix(&["--output", "-o"]) {
        return None;
    }
    match cmd.subcommand_pair(&[
        "-H",
        "--host",
        "-M",
        "--machine",
        "-t",
        "--type",
        "--state",
        "-n",
        "--lines",
    ]) {
        (Some("list-units" | "list-unit-files"), _) => Some(session(UNITS, Units::default())),
        (Some("status"), Some(_)) => Some(session(STATUS, Status::default())),
        _ => None,
    }
}

fn strip_marker(line: &str) -> &str {
    line.trim_start_matches([' ', '\t', '●', '○', '×', '◌', '↻'])
}

#[derive(Default)]
struct Units {
    table: LensTable,
}

impl Parser for Units {
    fn push(&mut self, line: &str) {
        let line = strip_marker(line);
        if self.table.columns.is_empty() {
            let labels = match line.split_whitespace().collect::<Vec<_>>().as_slice() {
                ["UNIT", "LOAD", "ACTIVE", "SUB", "DESCRIPTION"] => {
                    vec!["UNIT", "LOAD", "ACTIVE", "SUB", "DESCRIPTION"]
                }
                ["UNIT", "FILE", "STATE", tail @ ..] => {
                    let mut labels = vec!["UNIT FILE", "STATE"];
                    match tail {
                        ["VENDOR", "PRESET"] => labels.push("VENDOR PRESET"),
                        ["PRESET"] => labels.push("PRESET"),
                        [] => {}
                        _ => return,
                    }
                    labels
                }
                _ => return,
            };
            self.table = LensTable::new(labels, |_| false);
            return;
        }
        let Some(fields) = fields_with_tail(line, self.table.columns.len()) else {
            return;
        };
        // Unit names have a type suffix. Legends and counts do not.
        if !fields[0].contains('.') || fields[1].is_empty() {
            return;
        }
        self.table.push_fields(&fields, |label, s| {
            if matches!(label, "ACTIVE" | "SUB" | "STATE") {
                let tone = match s {
                    "exited" | "dead" => LensTone::Muted,
                    _ => classify_status_tone(s),
                };
                badge(s, tone)
            } else {
                text(s)
            }
        });
    }

    fn body(&self) -> Option<LensNode> {
        self.table.node()
    }
}

#[derive(Default)]
struct Status {
    entries: Vec<KeyValueEntry>,
    active: bool,
    journal: Vec<TextSpan>,
    in_journal: bool,
}

impl Parser for Status {
    fn push(&mut self, line: &str) {
        if self.entries.is_empty() {
            let unit = strip_marker(line);
            if unit
                .split_whitespace()
                .next()
                .is_some_and(|name| name.contains('.'))
            {
                self.entries.push(KeyValueEntry {
                    key: "Unit".into(),
                    value: unit.into(),
                    tone: LensTone::Default,
                });
            }
            return;
        }
        if line.trim().is_empty() {
            self.in_journal = self.active;
            return;
        }
        let field = line.trim().split_once(':');
        let metadata = matches!(
            field,
            Some((
                "Loaded" | "Active" | "Main PID" | "Tasks" | "Memory" | "CPU" | "CGroup",
                _
            ))
        );
        if self.in_journal || (self.active && !metadata && !line.starts_with(char::is_whitespace)) {
            self.in_journal = true;
            if self.journal.len() < MAX_LENS_ROWS {
                self.journal.push(TextSpan {
                    text: format!("{line}\n"),
                    mono: true,
                    ..TextSpan::default()
                });
            }
            return;
        }
        let Some((key, value)) = field.filter(|_| metadata) else {
            return;
        };
        let value = value.trim();
        let tone = match key {
            "Active" if !value.is_empty() => {
                self.active = true;
                classify_status_tone(value)
            }
            "Active" => return,
            _ => LensTone::Default,
        };
        if !self.entries.iter().any(|entry| entry.key == key) {
            self.entries.push(KeyValueEntry {
                key: key.into(),
                value: value.into(),
                tone,
            });
        }
    }

    fn body(&self) -> Option<LensNode> {
        if !self.active {
            return None;
        }
        let metadata = LensNode::KeyValue(vec![KeyValueSection {
            title: None,
            entries: self.entries.clone(),
        }]);
        Some(if self.journal.is_empty() {
            metadata
        } else {
            LensNode::Stack(vec![metadata, LensNode::Text(self.journal.clone())])
        })
    }
}
