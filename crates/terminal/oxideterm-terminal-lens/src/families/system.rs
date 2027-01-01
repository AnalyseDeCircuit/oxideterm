use super::shared::{mono, short};
use super::{Parser, rows, session, table_rows};
use crate::parse::{badge, entry, fields_with_tail, metadata, percent_cell, text};
pub(super) use crate::sensitive;
use crate::{
    KeyValueEntry, Lens, LensCell, LensDescriptor, LensFamily, LensNode, LensTable, LensTone,
    MAX_LENS_ROWS, ParsedCommand, classify_status_tone,
};

const DF: LensDescriptor = LensDescriptor {
    id: "system.df",
    title: "df",
};
const FREE: LensDescriptor = LensDescriptor {
    id: "system.free",
    title: "free",
};
const PORTS: LensDescriptor = LensDescriptor {
    id: "system.ports",
    title: "ss",
};
const PS: LensDescriptor = LensDescriptor {
    id: "system.ps",
    title: "ps",
};
const LSBLK: LensDescriptor = LensDescriptor {
    id: "system.lsblk",
    title: "lsblk",
};
const UPTIME: LensDescriptor = LensDescriptor {
    id: "system.uptime",
    title: "uptime",
};
const LAST: LensDescriptor = LensDescriptor {
    id: "system.last",
    title: "last",
};
const ENV: LensDescriptor = LensDescriptor {
    id: "system.env",
    title: "env",
};
const SYSCTL: LensDescriptor = LensDescriptor {
    id: "system.sysctl",
    title: "sysctl",
};
const HARDWARE: LensDescriptor = LensDescriptor {
    id: "system.hardware",
    title: "Hardware",
};
const HISTORY: LensDescriptor = LensDescriptor {
    id: "system.history",
    title: "Command history",
};

pub(super) const FAMILY: LensFamily = LensFamily {
    id: "system",
    lenses: &[
        DF, FREE, PORTS, PS, LSBLK, UPTIME, LAST, ENV, SYSCTL, HARDWARE, HISTORY,
    ],
    open,
};

fn open(cmd: &ParsedCommand, _: Option<&str>) -> Option<Box<dyn Lens>> {
    match cmd.program() {
        "history" | "fc" if cmd.program() == "history" || short(cmd, "l") => {
            Some(table_rows(HISTORY, ["#", "Command"], |s| s == "#", history))
        }
        "df" => Some(session(DF, Disk::default())),
        "free" => Some(session(FREE, Memory::default())),
        "ss" => Some(session(PORTS, Ports::default())),
        "ps" if !cmd.has_flag(&["--no-headers", "--no-heading"]) => {
            Some(session(PS, Columns::default()))
        }
        "lsblk"
            if !cmd.has_flag(&["--json", "--pairs", "--noheadings", "--raw"])
                && !cmd.flags().any(|s| {
                    s.starts_with('-')
                        && !s.starts_with("--")
                        && s[1..]
                            .split(['o', 'x', 'I', 'e'])
                            .next()
                            .is_some_and(|flags| flags.contains(['J', 'P', 'n', 'r']))
                }) =>
        {
            Some(session(
                LSBLK,
                Columns {
                    block: true,
                    ..Columns::default()
                },
            ))
        }
        "uptime" | "who" | "w" => Some(session(
            UPTIME,
            Sessions {
                uptime: cmd.program() == "uptime",
                ..Sessions::default()
            },
        )),
        "last" => Some(rows(LAST, ["User", "TTY", "Host", "Session"], last)),
        "env" | "printenv" if cmd.args().is_empty() => Some(session(
            ENV,
            Environment {
                table: LensTable::new(["Variable", "Value"], |_| false),
            },
        )),
        "sysctl"
            if !cmd.args().is_empty()
                && cmd.args().iter().all(|s| {
                    !s.contains('=')
                        && (!s.starts_with('-')
                            || matches!(s.as_str(), "-a" | "--all" | "-A" | "-e" | "-q"))
                }) =>
        {
            Some(rows(SYSCTL, ["Parameter", "Value"], sysctl))
        }
        "lscpu" | "uname" => Some(session(
            HARDWARE,
            Hardware {
                uname: cmd.program() == "uname",
                entries: Vec::new(),
            },
        )),
        _ => None,
    }
}

#[derive(Default)]
struct Columns {
    block: bool,
    pid: Option<usize>,
    table: LensTable,
}

impl Parser for Columns {
    fn push(&mut self, line: &str) {
        if self.table.columns.is_empty() {
            let labels: Vec<_> = line.split_whitespace().collect();
            if labels.len() < 2 {
                return;
            }
            if self.block {
                if !labels.contains(&"NAME") {
                    return;
                }
            } else {
                self.pid = labels.iter().position(|s| *s == "PID");
                if self.pid.is_none()
                    && !labels.iter().any(|s| {
                        matches!(*s, "CMD" | "COMMAND" | "ARGS" | "PPID" | "%CPU" | "%MEM")
                    })
                {
                    return;
                }
            }
            self.table = LensTable::new(labels, |s| {
                matches!(s, "PID" | "PPID" | "%CPU" | "%MEM" | "VSZ" | "RSS" | "SIZE")
            });
            return;
        }
        // A nested tree can contain padding between the vertical bars and the branch.
        let line = line.trim_end();
        let (prefix, row) = if self.block && self.table.columns[0].label == "NAME" {
            let row = line.trim_start_matches([' ', '│']);
            (&line[..line.len() - row.len()], row)
        } else {
            ("", line)
        };
        let Some(mut fields) = fields_with_tail(row, self.table.columns.len()) else {
            return;
        };
        if self.block {
            if fields[0].is_empty() || fields[0].ends_with(':') {
                return;
            }
            if fields[0].starts_with(['└', '├']) {
                fields[0] = &line[..prefix.len() + fields[0].len()];
            }
        } else if self.pid.is_some_and(|i| fields[i].parse::<u32>().is_err()) {
            return;
        }
        self.table.push_row(fields.into_iter().map(text));
    }

    fn body(&self) -> Option<LensNode> {
        self.table.node()
    }
}

#[derive(Default)]
struct Sessions {
    uptime: bool,
    who: bool,
    header: Option<String>,
    entries: Vec<KeyValueEntry>,
    table: LensTable,
}

fn uptime(line: &str) -> Option<Vec<KeyValueEntry>> {
    let (time, rest) = line.split_once(" up ")?;
    let (rest, load) = rest.split_once("load average")?;
    let load = load
        .strip_prefix('s')
        .unwrap_or(load)
        .trim_start_matches([':', ' ']);
    let (up, users) = rest.trim_end_matches([',', ' ']).rsplit_once(',')?;
    let users = users.split_whitespace().next()?;
    users.parse::<usize>().ok()?;
    Some(vec![
        entry("Time", time.trim()),
        entry("Up", up.trim()),
        entry("Users", users),
        entry("Load Average", load),
    ])
}

impl Parser for Sessions {
    fn push(&mut self, line: &str) {
        let line = line.trim();
        if let Some(entries) = uptime(line) {
            self.entries = entries;
            self.header = Some(line.into());
            return;
        }
        if self.uptime || line.is_empty() {
            return;
        }
        if self.table.columns.is_empty() {
            let labels: Vec<_> = line.split_whitespace().collect();
            if labels.starts_with(&["USER", "TTY"]) {
                self.table = LensTable::new(labels, |_| false);
                return;
            }
            if !labels.iter().skip(2).any(|s| s.contains(':')) {
                return;
            }
            self.table = LensTable::new(["User", "TTY", "Login", "From"], |_| false);
            self.who = true;
        }
        if self.who {
            let Some((user, tail)) = line.split_once(char::is_whitespace) else {
                return;
            };
            let Some((tty, tail)) = tail.trim_start().split_once(char::is_whitespace) else {
                return;
            };
            let (login, from) = tail.split_once('(').unwrap_or((tail, ""));
            if login.contains(':') {
                self.table.push_row([
                    text(user),
                    text(tty),
                    text(login.trim()),
                    text(from.trim_end_matches(')')),
                ]);
            }
        } else if let Some(fields) = fields_with_tail(line, self.table.columns.len()) {
            self.table.push_row(fields.into_iter().map(text));
        }
    }

    fn body(&self) -> Option<LensNode> {
        if self.uptime {
            metadata(self.entries.clone())
        } else {
            self.table.node()
        }
    }

    fn subtitle(&self) -> Option<String> {
        if self.uptime {
            None
        } else {
            self.header.clone()
        }
    }
}

fn last(line: &str) -> Option<[LensCell; 4]> {
    let fields = fields_with_tail(line, 4)?;
    if matches!(fields[0], "wtmp" | "btmp" | "utmp" | "last:") || !fields[3].contains(':') {
        return None;
    }
    let (host, session) = if matches!(
        fields[2],
        "Mon" | "Tue" | "Wed" | "Thu" | "Fri" | "Sat" | "Sun"
    ) {
        ("", format!("{} {}", fields[2], fields[3]))
    } else {
        (fields[2], fields[3].to_owned())
    };
    Some([
        text(fields[0]),
        text(fields[1]),
        text(host),
        LensCell::Text(session),
    ])
}

fn history(line: &str) -> Option<[LensCell; 2]> {
    let (index, command) = line.trim().split_once(char::is_whitespace)?;
    let command = command.trim_start();
    index.trim_end_matches('*').parse::<u64>().ok()?;
    if command.is_empty() {
        return None;
    }
    Some([
        text(index),
        mono(crate::redact_command_secrets(command), LensTone::Default),
    ])
}

struct Environment {
    table: LensTable,
}

impl Parser for Environment {
    fn push(&mut self, line: &str) {
        let Some((name, value)) = line.split_once('=') else {
            return;
        };
        if name.is_empty() || name.contains(char::is_whitespace) {
            return;
        }
        let cell = if sensitive(name) {
            badge("••••", LensTone::Muted)
        } else {
            text(value)
        };
        self.table.push_row([text(name), cell]);
    }

    fn body(&self) -> Option<LensNode> {
        let LensNode::Table(mut table) = self.table.node()? else {
            return None;
        };
        table.rows.sort_by(|a, b| match (&a[0], &b[0]) {
            (LensCell::Text(a), LensCell::Text(b)) => a.cmp(b),
            _ => std::cmp::Ordering::Equal,
        });
        Some(LensNode::Table(table))
    }
}

fn sysctl(line: &str) -> Option<[LensCell; 2]> {
    let (key, value) = line.split_once('=').or_else(|| line.split_once(':'))?;
    let key = key.trim();
    if !key.contains('.') || key.contains(char::is_whitespace) {
        return None;
    }
    Some([text(key), text(value.trim())])
}

struct Hardware {
    uname: bool,
    entries: Vec<KeyValueEntry>,
}

impl Parser for Hardware {
    fn push(&mut self, line: &str) {
        if self.entries.len() >= MAX_LENS_ROWS {
            return;
        }
        if !self.uname {
            if let Some((key, value)) = line.trim().split_once(':')
                && (!self.entries.is_empty()
                    || matches!(
                        key,
                        "Architecture"
                            | "CPU(s)"
                            | "Model name"
                            | "Vendor ID"
                            | "CPU op-mode(s)"
                            | "Byte Order"
                            | "Socket(s)"
                            | "Core(s) per socket"
                    ))
                && !value.trim().is_empty()
            {
                self.entries.push(entry(key, value.trim()));
            }
            return;
        }
        let mut parts = line.split_whitespace();
        let Some(
            kernel @ ("Linux" | "Darwin" | "FreeBSD" | "NetBSD" | "OpenBSD" | "SunOS" | "AIX"
            | "DragonFly"),
        ) = parts.next()
        else {
            return;
        };
        self.entries.push(entry("Kernel", kernel));
        if let (Some(host), Some(release)) = (parts.next(), parts.next()) {
            self.entries
                .extend([entry("Hostname", host), entry("Release", release)]);
            if let Some(arch) = parts
                .rev()
                .find(|s| !matches!(*s, "GNU/Linux" | "Linux" | "unknown"))
            {
                self.entries.push(entry("Arch", arch));
            }
        }
    }

    fn body(&self) -> Option<LensNode> {
        metadata(self.entries.clone())
    }
}

#[derive(Default)]
struct Disk {
    table: LensTable,
    capacity: usize,
    device: Option<String>,
}

impl Parser for Disk {
    fn push(&mut self, line: &str) {
        if self.table.columns.is_empty() {
            let mut labels: Vec<_> = line.split_whitespace().collect();
            if labels.first() != Some(&"Filesystem") || !labels.ends_with(&["Mounted", "on"]) {
                return;
            }
            let Some(capacity) = labels
                .iter()
                .position(|s| matches!(*s, "Use%" | "Capacity"))
            else {
                return;
            };
            labels.truncate(labels.len() - 2);
            labels.push("Mounted on");
            self.capacity = capacity;
            self.table = LensTable::new(labels, |s| {
                !matches!(s, "Filesystem" | "Type" | "Mounted on")
            });
            return;
        }
        // GNU df can wrap a long filesystem name onto a line of its own.
        let line = line.trim();
        if line.is_empty() {
            return;
        }
        if !line.contains(char::is_whitespace) {
            self.device = Some(line.into());
            return;
        }
        let device = self.device.take();
        let count = self.table.columns.len() - usize::from(device.is_some());
        let Some(mut fields) = fields_with_tail(line, count) else {
            return;
        };
        if let Some(name) = &device {
            fields.insert(0, name);
        }
        let usage = fields[self.capacity];
        if fields.last() == Some(&"") || !(usage.ends_with('%') || usage == "-") {
            return;
        }
        self.table
            .push_row(fields.iter().enumerate().map(|(i, value)| {
                if i == self.capacity {
                    percent_cell(value)
                } else {
                    text(value)
                }
            }));
    }

    fn body(&self) -> Option<LensNode> {
        self.table.node()
    }
}

#[derive(Default)]
struct Memory {
    table: LensTable,
}

impl Parser for Memory {
    fn push(&mut self, line: &str) {
        let mut words = line.split_whitespace();
        if self.table.columns.is_empty() {
            let labels: Vec<_> = words.collect();
            if labels.starts_with(&["total", "used", "free"]) {
                self.table = LensTable::new(std::iter::once("Type").chain(labels), |label| {
                    label != "Type"
                });
            }
            return;
        }
        let Some(name @ ("Mem" | "Swap")) = words.next().and_then(|s| s.strip_suffix(':')) else {
            return;
        };
        let mut fields = vec![name];
        fields.extend(words);
        let count = self.table.columns.len();
        if fields.len() != count && !(name == "Swap" && fields.len() == 4) {
            return;
        }
        fields.resize(count, "");
        self.table.push_row(fields.into_iter().map(text));
    }

    fn body(&self) -> Option<LensNode> {
        self.table.node()
    }
}

#[derive(Default)]
struct Ports {
    table: LensTable,
    netid: bool,
    process: bool,
}

impl Parser for Ports {
    fn push(&mut self, line: &str) {
        if self.table.columns.is_empty() {
            let words: Vec<_> = line.split_whitespace().collect();
            self.netid = words.first() == Some(&"Netid");
            let header = words.strip_prefix(&["Netid"]).unwrap_or(&words);
            if !header.starts_with(&[
                "State",
                "Recv-Q",
                "Send-Q",
                "Local",
                "Address:Port",
                "Peer",
                "Address:Port",
            ]) {
                return;
            }
            self.process = header.last() == Some(&"Process");
            let mut labels = Vec::new();
            if self.netid {
                labels.push("Netid");
            }
            labels.extend(["State", "Local Address:Port", "Peer Address:Port"]);
            if self.process {
                labels.push("Process");
            }
            self.table = LensTable::new(labels, |_| false);
            return;
        }
        let state = usize::from(self.netid);
        let Some(fields) = fields_with_tail(line, state + 6) else {
            return;
        };
        if !fields[state + 3].contains(':') || !fields[state + 4].contains(':') {
            return;
        }
        let status = fields[state];
        let row = self
            .netid
            .then(|| text(fields[0]))
            .into_iter()
            .chain([
                badge(status, classify_status_tone(status)),
                text(fields[state + 3]),
                text(fields[state + 4]),
            ])
            .chain(self.process.then(|| text(fields[state + 5])));
        self.table.push_row(row);
    }

    fn body(&self) -> Option<LensNode> {
        self.table.node()
    }
}
