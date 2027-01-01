use super::{Parser, session};
use crate::parse::{badge, percent_cell, text};
use crate::{
    HeaderTable, Lens, LensDescriptor, LensFamily, LensNode, LensTable, LensTone, MAX_LENS_ROWS,
    ParsedCommand, SummaryBadge, TextSpan, classify_status_tone,
};

const PS: LensDescriptor = LensDescriptor {
    id: "docker.ps",
    title: "docker ps",
};
const IMAGES: LensDescriptor = LensDescriptor {
    id: "docker.images",
    title: "docker images",
};
const VOLUMES: LensDescriptor = LensDescriptor {
    id: "docker.volumes",
    title: "docker volume ls",
};
const NETWORKS: LensDescriptor = LensDescriptor {
    id: "docker.networks",
    title: "docker network ls",
};
const STATS: LensDescriptor = LensDescriptor {
    id: "docker.stats",
    title: "docker stats",
};
const LOGS: LensDescriptor = LensDescriptor {
    id: "docker.logs",
    title: "docker logs",
};

pub(super) const FAMILY: LensFamily = LensFamily {
    id: "docker",
    lenses: &[PS, IMAGES, VOLUMES, NETWORKS, STATS, LOGS],
    open,
};

fn open(cmd: &ParsedCommand, _: Option<&str>) -> Option<Box<dyn Lens>> {
    if cmd.program() != "docker"
        || cmd.has_flag(&["-q", "--quiet", "--format"])
        || cmd.flags().any(|a| {
            a.strip_prefix('-')
                .is_some_and(|s| s.contains('q') && s.chars().all(|c| "aqsl".contains(c)))
        })
    {
        return None;
    }
    let globals = &[
        "--context",
        "-c",
        "--host",
        "-H",
        "--config",
        "--log-level",
        "-l",
        "--file",
        "-f",
        "--project-name",
        "-p",
        "--profile",
        "--env-file",
        "--project-directory",
    ];
    let descriptor = match cmd.subcommand_pair(globals) {
        (Some("ps"), _) | (Some("container"), Some("ls")) | (Some("compose"), Some("ps")) => PS,
        (Some("images"), _) | (Some("image"), Some("ls")) => IMAGES,
        (Some("volume"), Some("ls")) => VOLUMES,
        (Some("network"), Some("ls")) => NETWORKS,
        (Some("stats"), _)
            if cmd
                .flags()
                .filter(|s| *s == "--no-stream" || s.starts_with("--no-stream="))
                .last()
                .is_some_and(|s| matches!(s, "--no-stream" | "--no-stream=true")) =>
        {
            STATS
        }
        (Some("logs"), _) | (Some("compose"), Some("logs")) => {
            // Before "logs", compose -f names a file rather than requesting follow mode.
            if cmd.flags().skip_while(|s| *s != "logs").any(|s| {
                s == "--follow"
                    || s.starts_with("-f=")
                    || s.starts_with("--follow=")
                    || s.strip_prefix('-')
                        .is_some_and(|f| f.contains('f') && f.chars().all(|c| "ftn".contains(c)))
            }) {
                return None;
            }
            return Some(session(LOGS, Logs::default()));
        }
        _ => return None,
    };
    Some(session(
        descriptor,
        Docker {
            kind: descriptor.id,
            ..Docker::default()
        },
    ))
}

#[derive(Default)]
struct Logs {
    spans: Vec<TextSpan>,
    lines: usize,
    recognized: bool,
}

impl Parser for Logs {
    fn push(&mut self, line: &str) {
        if self.lines >= MAX_LENS_ROWS || line.is_empty() {
            return;
        }
        self.lines += 1;
        let mut message = line;
        if let Some((service, rest)) = line.split_once('|')
            && !service.trim().is_empty()
            && !service.trim().contains(char::is_whitespace)
        {
            self.recognized = true;
            self.spans.push(TextSpan {
                text: format!("{} | ", service.trim()),
                tone: LensTone::Accent,
                mono: true,
                ..TextSpan::default()
            });
            message = rest.trim_start();
        }
        if let Some((stamp, rest)) = message.split_once(' ')
            && stamp.as_bytes().get(4) == Some(&b'-')
            && stamp.as_bytes().get(10) == Some(&b'T')
            && stamp.contains(':')
        {
            self.recognized = true;
            self.spans.push(TextSpan {
                text: format!("{stamp} "),
                tone: LensTone::Muted,
                mono: true,
                ..TextSpan::default()
            });
            message = rest;
        }
        let tone = message
            .split(|c: char| !c.is_ascii_alphabetic())
            .find_map(|word| {
                Some(match word {
                    "ERROR" | "FATAL" => LensTone::Error,
                    "WARN" | "WARNING" => LensTone::Warning,
                    "INFO" => LensTone::Info,
                    "DEBUG" => LensTone::Muted,
                    _ => return None,
                })
            });
        self.recognized |= tone.is_some();
        self.spans.push(TextSpan {
            text: format!("{message}\n"),
            mono: true,
            tone: tone.unwrap_or_default(),
            ..TextSpan::default()
        });
    }

    fn body(&self) -> Option<LensNode> {
        self.recognized.then(|| LensNode::Text(self.spans.clone()))
    }
}

#[derive(Default)]
struct Docker {
    kind: &'static str,
    layout: Option<HeaderTable>,
    status: Option<usize>,
    table: LensTable,
    running: usize,
}

impl Parser for Docker {
    fn push(&mut self, line: &str) {
        let Some(layout) = &self.layout else {
            let Some(header) = HeaderTable::parse(line) else {
                return;
            };
            let labels = header.headers();
            let index = |label: &str| labels.iter().position(|s| s == label);
            let required: &[&str] = match self.kind {
                "docker.ps" => &["STATUS", "IMAGE"],
                "docker.images" => &["SIZE", "IMAGE ID"],
                "docker.volumes" => &["DRIVER", "VOLUME NAME"],
                "docker.networks" => &["NETWORK ID", "NAME", "DRIVER", "SCOPE"],
                "docker.stats" => &["CPU %", "MEM %"],
                _ => return,
            };
            if required.iter().any(|s| index(s).is_none()) {
                return;
            }
            self.status = index("STATUS");
            self.table = LensTable::new(labels.iter().map(String::as_str), |s| {
                s == "SIZE"
                    || (self.kind == STATS.id
                        && !matches!(s, "CONTAINER ID" | "CONTAINER" | "NAME"))
            });
            self.layout = Some(header);
            return;
        };
        let fields = layout.row(line);
        if fields[0].is_empty() {
            return;
        }
        if let Some(i) = self.status {
            let status = fields[i];
            if status.is_empty() {
                return;
            }
            if matches!(status.split_whitespace().next(), Some("Up" | "Running")) {
                self.running += 1;
            }
        } else if fields.last() == Some(&"") {
            return;
        }
        self.table.push_fields(&fields, |label, s| match label {
            "STATUS" => badge(s, classify_status_tone(s)),
            "CPU %" | "MEM %" => percent_cell(s),
            _ => text(s),
        });
    }

    fn body(&self) -> Option<LensNode> {
        self.table.node()
    }

    fn summary(&self) -> Vec<SummaryBadge> {
        if self.kind != PS.id {
            return Vec::new();
        }
        let total = self.table.rows.len() + self.table.truncated_rows;
        [
            (total, "total", LensTone::Default),
            (self.running, "running", LensTone::Success),
            (total - self.running, "stopped", LensTone::Muted),
        ]
        .map(|(count, name, tone)| SummaryBadge {
            label: format!("{count} {name}"),
            tone,
        })
        .into()
    }
}
