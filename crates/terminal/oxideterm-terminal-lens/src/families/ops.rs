use super::shared::{path, short};
use super::{Parser, rows, session, table_rows};
use crate::parse::{badge, entry, fields_with_tail, metadata, percent_cell, text};
use crate::{
    HeaderTable, KeyValueEntry, Lens, LensCell, LensDescriptor, LensFamily, LensNode, LensTable,
    LensTone, MAX_LENS_ROWS, ParsedCommand, TextSpan,
};
use LensTone::{Error, Info, Success, Warning};

const NVIDIA_SMI: LensDescriptor = LensDescriptor {
    id: "ops.nvidia_smi",
    title: "nvidia-smi",
};
const JOURNALCTL: LensDescriptor = LensDescriptor {
    id: "ops.journalctl",
    title: "journalctl",
};
const ZFS: LensDescriptor = LensDescriptor {
    id: "ops.zfs",
    title: "ZFS",
};
const PACKAGES: LensDescriptor = LensDescriptor {
    id: "ops.packages",
    title: "Packages",
};
const MOUNTS: LensDescriptor = LensDescriptor {
    id: "ops.mounts",
    title: "Mounts",
};
const CRON: LensDescriptor = LensDescriptor {
    id: "ops.cron",
    title: "crontab -l",
};

pub(super) const FAMILY: LensFamily = LensFamily {
    id: "ops",
    lenses: &[NVIDIA_SMI, JOURNALCTL, ZFS, PACKAGES, MOUNTS, CRON],
    open,
};

fn open(cmd: &ParsedCommand, cwd: Option<&str>) -> Option<Box<dyn Lens>> {
    let sub = || cmd.subcommand(&[]);
    match cmd.program() {
        "nvidia-smi"
            if !cmd.has_any_flag_prefix(&["-x", "-l", "--loop", "--query-"])
                && !cmd.has_flag(&["--xml-format", "--format"]) =>
        {
            Some(session(NVIDIA_SMI, Gpus::new()))
        }
        "journalctl"
            if !short(cmd, "f")
                && !cmd.has_flag(&["--follow"])
                && !cmd
                    .flag_value(&["-o", "--output"])
                    .is_some_and(|s| s.starts_with("json")) =>
        {
            Some(rows(JOURNALCTL, ["Timestamp", "Unit", "Message"], journal))
        }
        "zpool" | "zfs" if !short(cmd, "H") => match sub()? {
            "list" => Some(session(ZFS, Zfs::default())),
            "status" if cmd.program() == "zpool" => Some(session(ZFS, Pool::default())),
            _ => None,
        },
        "apt" if sub() == Some("list") => Some(packages(apt)),
        "dpkg"
            if cmd.has_flag(&["-l"]) && !cmd.has_flag(&["-i", "-r", "--install", "--remove"]) =>
        {
            Some(packages(dpkg))
        }
        "brew" => match sub()? {
            "outdated" => Some(packages(|line| brew(line, true))),
            "list" if cmd.has_flag(&["--versions"]) => Some(packages(|line| brew(line, false))),
            _ => None,
        },
        "mount"
            if cmd.args().is_empty()
                || matches!(cmd.args(), [t, value] if t == "-t" && !value.starts_with('-')) =>
        {
            let cwd = cwd.map(str::to_owned);
            Some(table_rows(
                MOUNTS,
                ["Source", "Target", "FSType", "Options"],
                |_| false,
                move |line| mount(line, cwd.as_deref()),
            ))
        }
        "findmnt" if !short(cmd, "JPr") && !cmd.has_flag(&["--json", "--pairs", "--raw"]) => {
            Some(session(
                MOUNTS,
                Findmnt {
                    cwd: cwd.map(str::to_owned),
                    table: LensTable::new(["Source", "Target", "FSType", "Options"], |_| false),
                    header: None,
                },
            ))
        }
        "crontab" if lists_cron(cmd) => Some(rows(CRON, ["Schedule", "Command"], cron)),
        _ => None,
    }
}

struct Gpus {
    devices: LensTable,
    processes: LensTable,
    pending: Option<(String, String)>,
    in_processes: bool,
}

impl Gpus {
    fn new() -> Self {
        Self {
            devices: LensTable::new(
                ["GPU", "Name", "Temp", "Power", "Memory", "GPU-Util"],
                |s| s != "Name",
            ),
            processes: LensTable::new(["GPU", "PID", "Type", "Process", "GPU Memory"], |s| {
                matches!(s, "PID" | "GPU Memory")
            }),
            pending: None,
            in_processes: false,
        }
    }

    fn process(&mut self, line: &str) -> Option<()> {
        let (head, memory) = line.rsplit_once(char::is_whitespace)?;
        let gpu = head.split_whitespace().next()?;
        gpu.parse::<u32>().ok()?;
        // GI/CI fields are absent on older drivers.
        for count in [6, 4] {
            let Some(fields) = fields_with_tail(head, count) else {
                continue;
            };
            let pid = fields[count - 3];
            let kind = fields[count - 2];
            if pid.parse::<u32>().is_ok() && matches!(kind, "C" | "G" | "C+G" | "M" | "M+C") {
                self.processes.push_row([
                    text(gpu),
                    text(pid),
                    text(kind),
                    text(fields[count - 1]),
                    text(memory),
                ]);
                break;
            }
        }
        Some(())
    }

    fn device(&mut self, line: &str) -> Option<()> {
        let mut columns = line.split('|').map(str::trim);
        let first = columns.next()?;
        let memory = columns.next()?;
        let usage = columns.next()?;
        if let Some((index, name)) = first.split_once(char::is_whitespace)
            && index.parse::<u32>().is_ok()
            && !name.trim().is_empty()
        {
            let name = name
                .strip_suffix(" Off")
                .or_else(|| name.strip_suffix(" On"))
                .unwrap_or(name)
                .trim();
            self.pending = Some((index.into(), name.into()));
            return Some(());
        }
        let mut parts = first.split_whitespace();
        let temp = parts.find(|s| s.ends_with('C'))?;
        let n = temp
            .trim_end_matches('C')
            .trim_end_matches('°')
            .parse::<u32>()
            .ok()?;
        let tone = if n >= 85 {
            Error
        } else if n >= 75 {
            Warning
        } else {
            Info
        };
        let power = parts.skip(1).collect::<Vec<_>>().join(" ");
        let util = usage.split_whitespace().next()?;
        let (gpu, name) = self.pending.take()?;
        self.devices.push_row([
            LensCell::Text(gpu),
            LensCell::Text(name),
            badge(temp, tone),
            LensCell::Text(power),
            text(memory),
            percent_cell(util),
        ]);
        Some(())
    }
}

impl Parser for Gpus {
    fn push(&mut self, line: &str) {
        let line = line.trim();
        if !line.starts_with('|') {
            return;
        }
        let line = line.trim_matches('|').trim();
        if line.starts_with("Processes:") {
            self.in_processes = true;
        } else if self.in_processes {
            self.process(line);
        } else {
            self.device(line);
        }
    }
    fn body(&self) -> Option<LensNode> {
        let devices = self.devices.node()?;
        Some(if let Some(processes) = self.processes.node() {
            LensNode::Stack(vec![devices, processes])
        } else {
            devices
        })
    }
}

fn journal(line: &str) -> Option<[LensCell; 3]> {
    let first = line.split_whitespace().next()?;
    let (stamp, rest) = if first.contains('T') && first.contains(':') {
        let fields = fields_with_tail(line, 3)?;
        (first.to_owned(), fields[2])
    } else {
        let fields = fields_with_tail(line, 5)?;
        fields[1].parse::<u8>().ok()?;
        if fields[2].matches(':').count() != 2 {
            return None;
        }
        (fields[..3].join(" "), fields[4])
    };
    let (unit, message) = rest.split_once(": ")?;
    let lower = message.to_ascii_lowercase();
    let tone = if ["error", "crit", "fail"].iter().any(|s| lower.contains(s)) {
        Error
    } else if lower.contains("warn") {
        Warning
    } else {
        LensTone::Default
    };
    let cell = if tone == LensTone::Default {
        text(message)
    } else {
        LensCell::Spans(vec![TextSpan {
            text: message.into(),
            tone,
            ..TextSpan::default()
        }])
    };
    Some([LensCell::Text(stamp), text(unit), cell])
}

fn health(state: &str) -> LensTone {
    match state {
        "ONLINE" => Success,
        "DEGRADED" => Warning,
        "FAULTED" | "UNAVAIL" | "OFFLINE" => Error,
        _ => LensTone::Default,
    }
}

#[derive(Default)]
struct Zfs {
    table: LensTable,
}

impl Parser for Zfs {
    fn push(&mut self, line: &str) {
        let line = line.trim();
        if line.starts_with("NAME ") || line.starts_with("NAME\t") {
            let labels: Vec<_> = line.split_whitespace().collect();
            let Some(header) = HeaderTable::parse(&labels.join("  ")) else {
                return;
            };
            self.table = LensTable::new(header.headers().iter().map(String::as_str), |s| {
                matches!(
                    s,
                    "SIZE"
                        | "ALLOC"
                        | "FREE"
                        | "CAP"
                        | "USED"
                        | "AVAIL"
                        | "REFER"
                        | "FRAG"
                        | "EXPANDSZ"
                        | "CKPOINT"
                )
            });
        } else if !self.table.columns.is_empty()
            && let Some(fields) = fields_with_tail(line, self.table.columns.len())
            && !fields[0].ends_with(':')
            && !fields.last().is_some_and(|s| s.is_empty())
        {
            self.table.push_fields(&fields, |label, s| match label {
                "HEALTH" => badge(s, health(s)),
                "CAP" => percent_cell(s),
                _ => text(s),
            });
        }
    }
    fn body(&self) -> Option<LensNode> {
        self.table.node()
    }
}

#[derive(Default)]
struct Pool {
    entries: Vec<KeyValueEntry>,
    devices: LensTable,
    config: bool,
}

impl Parser for Pool {
    fn push(&mut self, line: &str) {
        let line = line.trim();
        if let Some((key, value)) = line.split_once(':')
            && matches!(key, "pool" | "state" | "scan" | "errors")
        {
            self.config = false;
            if self.entries.len() < MAX_LENS_ROWS {
                let mut field = entry(key, value.trim());
                if key == "state" {
                    field.tone = health(&field.value);
                }
                self.entries.push(field);
            }
        } else if line.starts_with("NAME") && line.contains("STATE") {
            self.config = true;
            if self.devices.columns.is_empty() {
                self.devices = LensTable::new(["NAME", "STATE", "READ", "WRITE", "CKSUM"], |s| {
                    matches!(s, "READ" | "WRITE" | "CKSUM")
                });
            }
        } else if self.config
            && let Some(fields) = fields_with_tail(line, 6)
        {
            self.devices.push_fields(&fields, |label, s| {
                if label == "STATE" {
                    badge(s, health(s))
                } else {
                    text(s)
                }
            });
        }
    }
    fn body(&self) -> Option<LensNode> {
        let info = metadata(self.entries.clone())?;
        Some(if let Some(devices) = self.devices.node() {
            LensNode::Stack(vec![info, devices])
        } else {
            info
        })
    }
}

fn packages(parse: fn(&str) -> Option<[LensCell; 3]>) -> Box<dyn Lens> {
    rows(PACKAGES, ["Package", "Version", "Status"], parse)
}

fn apt(line: &str) -> Option<[LensCell; 3]> {
    let (name, rest) = line.split_once('/')?;
    let parts = fields_with_tail(rest, 3)?;
    if name.contains(' ') {
        return None;
    }
    let state = parts[2]
        .split_once('[')
        .map_or(parts[2], |(_, s)| s.trim_end_matches(']'));
    let tone = if state.contains("upgrad") {
        Warning
    } else if state.contains("installed") {
        Success
    } else {
        Info
    };
    Some([text(name), text(parts[1]), badge(state, tone)])
}

fn dpkg(line: &str) -> Option<[LensCell; 3]> {
    let fields = fields_with_tail(line, 4)?;
    let state = fields[0];
    if state.len() != 2 || !state.starts_with(['i', 'r', 'u', 'h', 'p']) {
        return None;
    }
    Some([
        text(fields[1]),
        text(fields[2]),
        badge(state, if state == "ii" { Success } else { Warning }),
    ])
}

fn brew(line: &str, outdated: bool) -> Option<[LensCell; 3]> {
    let mut fields = line.split_whitespace();
    let name = fields.next()?;
    if name.contains(':')
        || !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-@+_./".contains(c))
    {
        return None;
    }
    let version = fields.next().unwrap_or("").trim_matches(['(', ')']);
    if !(outdated && version.is_empty()) && !version.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    let details = fields.collect::<Vec<_>>().join(" ");
    let status = if !details.is_empty() {
        &details
    } else if outdated {
        "outdated"
    } else {
        "installed"
    };
    Some([
        text(name),
        text(version),
        badge(status, if outdated { Warning } else { Success }),
    ])
}

fn mount(line: &str, cwd: Option<&str>) -> Option<[LensCell; 4]> {
    let (source, rest) = line.split_once(" on ")?;
    let (target, options) = rest.rsplit_once(" (")?;
    let options = options.strip_suffix(')')?;
    let (target, kind, options) = if let Some((target, kind)) = target.rsplit_once(" type ") {
        (target, kind, options)
    } else {
        let (kind, options) = options.split_once(", ").unwrap_or((options, ""));
        (target, kind, options)
    };
    Some([text(source), path(target, cwd), text(kind), text(options)])
}

struct Findmnt {
    cwd: Option<String>,
    table: LensTable,
    header: Option<HeaderTable>,
}

impl Parser for Findmnt {
    fn push(&mut self, line: &str) {
        if line.starts_with("TARGET") && line.contains("SOURCE") && line.contains("OPTIONS") {
            self.header = HeaderTable::parse(line).filter(|h| h.headers().len() == 4);
            return;
        }
        let mut fields = self.header.as_ref().map(|h| h.row(line));
        if fields
            .as_ref()
            .is_none_or(|f| f.iter().any(|s| s.is_empty()))
        {
            fields = fields_with_tail(line, 4);
        }
        if let Some(fields) = fields {
            let target = fields[0].trim_start_matches(['│', '├', '└', '─', ' ']);
            if target.starts_with('/') {
                self.table.push_row([
                    text(fields[1]),
                    path(target, self.cwd.as_deref()),
                    text(fields[2]),
                    text(fields[3]),
                ]);
            }
        }
    }
    fn body(&self) -> Option<LensNode> {
        self.table.node()
    }
}

fn lists_cron(cmd: &ParsedCommand) -> bool {
    let mut list = false;
    let mut args = cmd.args().iter().map(String::as_str);
    while let Some(a) = args.next() {
        match a {
            "-l" => list = true,
            "-u" if args.next().is_some_and(|s| !s.starts_with('-')) => {}
            _ => return false,
        }
    }
    list
}

fn cron(line: &str) -> Option<[LensCell; 2]> {
    let line = line.trim();
    if line.starts_with('@') {
        let (schedule, command) = line.split_once(char::is_whitespace)?;
        return Some([text(schedule), text(command.trim_start())]);
    }
    let fields = fields_with_tail(line, 6)?;
    if fields[5].is_empty()
        || !fields[0].starts_with(|c: char| c.is_ascii_digit() || c == '*')
        || fields[..5].iter().any(|s| s.contains('='))
    {
        return None;
    }
    Some([LensCell::Text(fields[..5].join(" ")), text(fields[5])])
}
