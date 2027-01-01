use super::shared::{listing, path, short};
use super::{Parser, session, table_rows};
use crate::parse::{badge, entry, fields_with_tail, metadata, summary, text};
use crate::{
    KeyValueEntry, Lens, LensCell, LensDescriptor, LensFamily, LensNode, LensTable, LensTone,
    MAX_LENS_ROWS, ParsedCommand, SummaryBadge, resolve_path_target,
};

const LS: LensDescriptor = LensDescriptor {
    id: "files.ls",
    title: "ls -l",
};
const DU: LensDescriptor = LensDescriptor {
    id: "files.du",
    title: "du",
};
const FIND: LensDescriptor = LensDescriptor {
    id: "files.find",
    title: "find",
};
const STAT: LensDescriptor = LensDescriptor {
    id: "files.stat",
    title: "stat",
};
const WC: LensDescriptor = LensDescriptor {
    id: "files.wc",
    title: "wc",
};
const FILE: LensDescriptor = LensDescriptor {
    id: "files.file",
    title: "file",
};
const WHICH: LensDescriptor = LensDescriptor {
    id: "files.which",
    title: "which",
};

pub(super) const FAMILY: LensFamily = LensFamily {
    id: "files",
    lenses: &[LS, DU, FIND, STAT, WC, FILE, WHICH],
    open,
};

fn open(cmd: &ParsedCommand, cwd: Option<&str>) -> Option<Box<dyn Lens>> {
    let program = cmd.program();
    let dir = || cwd.map(str::to_owned);
    match program {
        "ls" | "ll" | "eza" | "lsd"
            if program == "ll" || short(cmd, "l") || cmd.has_flag(&["--long"]) =>
        {
            let cwd = dir();
            let style = match program {
                "eza" => "eza",
                "lsd" => "lsd",
                _ => "ls",
            };
            Some(table_rows(
                LS,
                [
                    "Permissions",
                    "Links",
                    "Owner",
                    "Group",
                    "Size",
                    "Modified",
                    "Name",
                ],
                |s| matches!(s, "Links" | "Size"),
                move |line| long_list(line, cwd.as_deref(), style),
            ))
        }
        "du" => {
            let cwd = dir();
            Some(table_rows(
                DU,
                ["Size", "Path"],
                |s| s == "Size",
                move |line| {
                    let (size, name) = line.trim_start().split_once(char::is_whitespace)?;
                    (size.starts_with(|c: char| c.is_ascii_digit()) && !name.trim().is_empty())
                        .then(|| [text(size), path(name.trim_start(), cwd.as_deref())])
                },
            ))
        }
        "find" | "fd"
            if !cmd.args().iter().any(|a| {
                matches!(
                    a.split_once('=').map_or(a.as_str(), |(name, _)| name),
                    "-exec"
                        | "-execdir"
                        | "-ok"
                        | "-okdir"
                        | "-delete"
                        | "-x"
                        | "-X"
                        | "--exec"
                        | "--exec-batch"
                        | "-0"
                        | "-print0"
                        | "--print0"
                )
            }) && !(program == "fd" && short(cmd, "xX0")) =>
        {
            Some(session(
                FIND,
                Paths {
                    cwd: dir(),
                    table: LensTable::new(["Path"], |_| false),
                    mode: PathMode::Find,
                },
            ))
        }
        "stat" => Some(session(STAT, Stat::default())),
        "wc" => {
            let mut labels = Vec::new();
            for (flag, long, label) in [
                ("l", "--lines", "Lines"),
                ("w", "--words", "Words"),
                ("c", "--bytes", "Bytes"),
            ] {
                if short(cmd, flag) || cmd.has_flag(&[long]) {
                    labels.push(label);
                }
            }
            if labels.is_empty() {
                labels.extend(["Lines", "Words", "Bytes"]);
            }
            labels.push("File");
            Some(session(
                WC,
                WordCount {
                    cwd: dir(),
                    table: LensTable::new(labels, |s| s != "File"),
                },
            ))
        }
        "file" if !short(cmd, "b") && !cmd.has_flag(&["--brief"]) => {
            let cwd = dir();
            Some(table_rows(
                FILE,
                ["File", "Type"],
                |_| false,
                move |line| {
                    let (name, kind) = line.split_once(": ")?;
                    let kind = kind.trim_start();
                    (!matches!(name, "error" | "file" | "usage" | "fatal")
                        && !name.is_empty()
                        && !kind.is_empty()
                        && !kind.starts_with("cannot open"))
                    .then(|| [path(name, cwd.as_deref()), text(kind)])
                },
            ))
        }
        "which" | "whereis" => Some(session(
            WHICH,
            Paths {
                cwd: dir(),
                table: LensTable::new(["Command", "Location"], |_| false),
                mode: if program == "whereis" {
                    PathMode::Whereis
                } else {
                    PathMode::Which
                },
            },
        )),
        _ => None,
    }
}

fn word<'a>(rest: &mut &'a str) -> Option<&'a str> {
    let (s, tail) = rest.split_once(char::is_whitespace)?;
    *rest = tail.trim_start();
    Some(s)
}

fn long_list(line: &str, cwd: Option<&str>, style: &str) -> Option<[LensCell; 7]> {
    let mut rest = line.trim_start();
    let permissions = word(&mut rest)?;
    if permissions.len() < 10 || !permissions.starts_with(['d', 'l', '-', '.', 'b', 'c', 'p', 's'])
    {
        return None;
    }
    let first = word(&mut rest)?;
    let (links, owner, group, size) = if style == "eza"
        && (!first.bytes().all(|c| c.is_ascii_digit())
            || rest.split_whitespace().nth(1)?.parse::<u32>().is_ok())
    {
        let owner = word(&mut rest)?;
        let group = if rest.split_whitespace().next()?.parse::<u32>().is_ok() {
            ""
        } else {
            word(&mut rest)?
        };
        ("", owner, group, first.to_owned())
    } else if style == "lsd" && first.parse::<u64>().is_err() {
        let group = word(&mut rest)?;
        let mut size = word(&mut rest)?.to_owned();
        if matches!(
            rest.split_whitespace().next()?,
            "B" | "KB" | "MB" | "GB" | "TB" | "PB"
        ) {
            size.push(' ');
            size.push_str(word(&mut rest)?);
        }
        ("", first, group, size)
    } else {
        first.parse::<u64>().ok()?;
        (
            first,
            word(&mut rest)?,
            word(&mut rest)?,
            word(&mut rest)?.to_owned(),
        )
    };
    let date = word(&mut rest)?;
    let mut modified = format!("{date} {}", word(&mut rest)?);
    if !date.contains('-') {
        modified.push(' ');
        modified.push_str(word(&mut rest)?);
    }
    if matches!(date, "Mon" | "Tue" | "Wed" | "Thu" | "Fri" | "Sat" | "Sun") {
        modified.push_str(&format!(" {} {}", word(&mut rest)?, word(&mut rest)?));
    }
    let name = rest
        .split_once(" -> ")
        .or_else(|| rest.split_once(" ⇒ "))
        .map_or(rest, |(n, _)| n);
    let display = LensCell::Path {
        display: rest.into(),
        target: resolve_path_target(name.trim_matches(['\'', '"']), cwd, None, None),
    };
    let mode = match permissions.as_bytes()[0] {
        b'd' => badge(permissions, LensTone::Info),
        b'l' => badge(permissions, LensTone::Accent),
        _ => text(permissions),
    };
    Some([
        mode,
        text(links),
        text(owner),
        text(group),
        LensCell::Text(size),
        LensCell::Text(modified),
        display,
    ])
}

enum PathMode {
    Find,
    Which,
    Whereis,
}

struct Paths {
    cwd: Option<String>,
    table: LensTable,
    mode: PathMode,
}

impl Parser for Paths {
    fn push(&mut self, line: &str) {
        let cwd = self.cwd.as_deref();
        if matches!(self.mode, PathMode::Whereis) {
            if let Some((name, locations)) = line.split_once(':') {
                for p in locations.split_whitespace().filter(|p| p.starts_with('/')) {
                    self.table.push_row([text(name), path(p, cwd)]);
                }
            }
        } else if listing(line) {
            if matches!(self.mode, PathMode::Find) {
                self.table.push_row([path(line, cwd)]);
            } else if let Some((_, name)) = line.rsplit_once('/')
                && !name.is_empty()
                && !line.contains(" not in ")
                && !line.contains(" no ")
            {
                self.table.push_row([text(name), path(line, cwd)]);
            }
        }
    }

    fn body(&self) -> Option<LensNode> {
        self.table.node()
    }

    fn summary(&self) -> Vec<SummaryBadge> {
        if matches!(self.mode, PathMode::Find) {
            let n = self.table.rows.len() + self.table.truncated_rows;
            vec![summary(format!("{n} matches"), LensTone::Info)]
        } else {
            Vec::new()
        }
    }
}

struct WordCount {
    cwd: Option<String>,
    table: LensTable,
}

impl Parser for WordCount {
    fn push(&mut self, line: &str) {
        let n = self.table.columns.len();
        if let Some(fields) = fields_with_tail(line, n)
            && fields[..n - 1].iter().all(|s| s.parse::<u64>().is_ok())
        {
            let cwd = self.cwd.as_deref();
            self.table.push_fields(&fields, |label, value| {
                if label == "File" && !matches!(value, "" | "total" | "-") {
                    path(value, cwd)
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
struct Stat(Vec<KeyValueEntry>);

impl Parser for Stat {
    fn push(&mut self, line: &str) {
        if self.0.len() >= MAX_LENS_ROWS {
            return;
        }
        let line = line.trim();
        if let Some((key, value)) = line.split_once(':')
            && matches!(
                key,
                "File"
                    | "Size"
                    | "Device"
                    | "Access"
                    | "Modify"
                    | "Change"
                    | "Birth"
                    | "IO Block"
                    | "Inode"
                    | "Links"
            )
        {
            let value = value.trim_start();
            let value = match key {
                "Size" => value.split_whitespace().next().unwrap_or_default(),
                "Access" => value.split("Uid:").next().unwrap_or_default().trim_end(),
                _ => value,
            };
            self.0.push(entry(key, value));
        } else if let Some((head, times)) = line.split_once('"') {
            // BSD stat: device, inode, mode, links, uid, gid, rdev, size,
            // four quoted timestamps, block size, blocks, flags and path.
            let fields: Vec<_> = head.split_whitespace().collect();
            let parts: Vec<_> = times.splitn(8, '"').collect();
            if fields.len() == 8
                && fields[0].parse::<u64>().is_ok()
                && parts.len() == 8
                && let Some(tail) = fields_with_tail(parts[7], 4)
            {
                self.0.extend([
                    entry("File", tail[3]),
                    entry("Size", fields[7]),
                    entry("Mode", fields[2]),
                    entry("Owner", fields[4]),
                    entry("Group", fields[5]),
                    entry("Access", parts[0]),
                    entry("Modify", parts[2]),
                    entry("Change", parts[4]),
                    entry("Birth", parts[6]),
                ]);
            }
        }
    }

    fn body(&self) -> Option<LensNode> {
        metadata(self.0.clone())
    }
}
