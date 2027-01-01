use super::{Parser, session};
use crate::parse::{badge, entry, fields_with_tail, percent_cell, text};
use crate::{
    HeaderTable, KeyValueSection, Lens, LensDescriptor, LensFamily, LensNode, LensTable, LensTone,
    MAX_LENS_ROWS, ParsedCommand, classify_status_tone,
};

const GET: LensDescriptor = LensDescriptor {
    id: "k8s.get",
    title: "kubectl get",
};
const TOP: LensDescriptor = LensDescriptor {
    id: "k8s.top",
    title: "kubectl top",
};
const DESCRIBE: LensDescriptor = LensDescriptor {
    id: "k8s.describe",
    title: "kubectl describe",
};

pub(super) const FAMILY: LensFamily = LensFamily {
    id: "k8s",
    lenses: &[GET, TOP, DESCRIBE],
    open,
};

fn open(cmd: &ParsedCommand, _: Option<&str>) -> Option<Box<dyn Lens>> {
    if cmd.program() != "kubectl"
        || cmd.has_flag(&["-w", "--watch", "--watch-only", "--no-headers"])
        || (cmd.has_any_flag_prefix(&["-o", "--output"])
            && cmd.flag_value(&["-o", "--output"]) != Some("wide"))
    {
        return None;
    }
    let globals = &[
        "-n",
        "--namespace",
        "--context",
        "--cluster",
        "--user",
        "--kubeconfig",
        "--server",
        "-s",
        "--as",
        "--as-group",
        "--as-uid",
        "--token",
        "--request-timeout",
        "--certificate-authority",
        "--client-certificate",
        "--client-key",
        "--tls-server-name",
        "--cache-dir",
        "--v",
        "-v",
        "--selector",
        "-l",
        "--field-selector",
        "--sort-by",
        "--chunk-size",
        "-o",
        "--output",
    ];
    let descriptor = match cmd.subcommand_pair(globals) {
        (Some("get"), Some(_)) => GET,
        (Some("describe"), Some(_)) => return Some(session(DESCRIBE, Describe::default())),
        (Some("top"), Some("pods" | "pod" | "po" | "nodes" | "node" | "no")) => TOP,
        _ => return None,
    };
    Some(session(
        descriptor,
        Kubernetes {
            top: descriptor.id == TOP.id,
            ..Kubernetes::default()
        },
    ))
}

#[derive(Default)]
struct Describe {
    sections: Vec<KeyValueSection>,
    events: LensTable,
    in_events: bool,
    lines: usize,
}

impl Parser for Describe {
    fn push(&mut self, line: &str) {
        if self.lines >= MAX_LENS_ROWS || line.trim().is_empty() {
            return;
        }
        self.lines += 1;
        if line.starts_with("Name:") {
            self.in_events = false;
            self.sections.push(KeyValueSection {
                title: None,
                entries: Vec::new(),
            });
        }
        let Some(section) = self.sections.last_mut() else {
            return;
        };
        if line.starts_with("Events:") {
            self.in_events = true;
            return;
        }
        if self.in_events {
            let Some(mut fields) = fields_with_tail(line, 5) else {
                return;
            };
            let tone = match fields[0] {
                "Normal" => LensTone::Info,
                "Warning" => LensTone::Warning,
                _ => return,
            };
            if self.events.columns.is_empty() {
                self.events =
                    LensTable::new(["Type", "Reason", "Age", "From", "Message"], |_| false);
            }
            // Repeated events include a parenthesized count in the age column.
            if fields[3].starts_with('(')
                && let Some((age, tail)) = line.trim().split_once(") ")
                && let Some((source, message)) = tail.trim_start().split_once(char::is_whitespace)
            {
                let Some(start) = age.rfind(fields[2]) else {
                    return;
                };
                fields[2] = &line.trim()[start..=age.len()];
                fields[3] = source;
                fields[4] = message.trim_start();
            }
            self.events.push_fields(&fields, |label, s| {
                if label == "Type" {
                    badge(s, tone)
                } else {
                    text(s)
                }
            });
        } else if line.starts_with(char::is_whitespace) {
            if let Some(last) = section.entries.last_mut() {
                if !last.value.is_empty() {
                    last.value.push('\n');
                }
                last.value.push_str(line.trim());
            }
        } else if let Some((key, value)) = line.split_once(':') {
            let mut field = entry(key, value.trim());
            if key == "Status" {
                field.tone = classify_status_tone(value);
            }
            section.entries.push(field);
        }
    }

    fn body(&self) -> Option<LensNode> {
        if self.sections.is_empty() {
            return None;
        }
        let data = LensNode::KeyValue(self.sections.clone());
        Some(match self.events.node() {
            Some(events) => LensNode::Stack(vec![data, events]),
            None => data,
        })
    }
}

#[derive(Default)]
struct Kubernetes {
    top: bool,
    layout: Option<HeaderTable>,
    table: LensTable,
}

impl Parser for Kubernetes {
    fn push(&mut self, line: &str) {
        if self.table.columns.is_empty() {
            let layout = if self.top {
                None
            } else {
                HeaderTable::parse(line)
            };
            let labels: Vec<_> = if let Some(header) = &layout {
                header.headers().iter().map(String::as_str).collect()
            } else {
                line.split_whitespace().collect()
            };
            if !labels.contains(&"NAME") || labels.len() < 2 {
                return;
            }
            let numeric = |s: &str| s.starts_with("CPU") || s.starts_with("MEMORY");
            if self.top && !labels.iter().any(|s| numeric(s)) {
                return;
            }
            self.table = LensTable::new(labels, |s| self.top && numeric(s));
            self.layout = layout;
            return;
        }
        let fields = match &self.layout {
            Some(layout) => layout.row(line),
            None => line.split_whitespace().collect(),
        };
        if fields.len() != self.table.columns.len() || fields[0].is_empty() || fields[1].is_empty()
        {
            return;
        }
        self.table.push_fields(&fields, |label, value| match label {
            "STATUS" => badge(value, classify_status_tone(value)),
            "CPU%" | "MEMORY%" => percent_cell(value),
            _ => text(value),
        });
    }

    fn body(&self) -> Option<LensNode> {
        self.table.node()
    }
}
