use super::{Parser, rows, session};
use crate::parse::{badge, summary, text};
use crate::{
    Lens, LensCell, LensDescriptor, LensFamily, LensNode, LensTable, LensTone, MAX_LENS_ROWS,
    ParsedCommand, StatusItem, StatusSection, SummaryBadge, TextSpan, resolve_path_target,
};

const STATUS: LensDescriptor = LensDescriptor {
    id: "git.status",
    title: "git status",
};
const LOG: LensDescriptor = LensDescriptor {
    id: "git.log",
    title: "git log",
};
const BRANCH: LensDescriptor = LensDescriptor {
    id: "git.branch",
    title: "git branch",
};
const DIFF_STAT: LensDescriptor = LensDescriptor {
    id: "git.diff_stat",
    title: "git diff --stat",
};
const STASH: LensDescriptor = LensDescriptor {
    id: "git.stash",
    title: "git stash list",
};
const REMOTE: LensDescriptor = LensDescriptor {
    id: "git.remote",
    title: "git remote -v",
};
const TAG: LensDescriptor = LensDescriptor {
    id: "git.tag",
    title: "git tag",
};
const REFLOG: LensDescriptor = LensDescriptor {
    id: "git.reflog",
    title: "git reflog",
};
const BLAME: LensDescriptor = LensDescriptor {
    id: "git.blame",
    title: "git blame",
};

pub(super) const FAMILY: LensFamily = LensFamily {
    id: "git",
    lenses: &[
        STATUS, LOG, BRANCH, DIFF_STAT, STASH, REMOTE, TAG, REFLOG, BLAME,
    ],
    open,
};

fn open(cmd: &ParsedCommand, cwd: Option<&str>) -> Option<Box<dyn Lens>> {
    if cmd.program() != "git" {
        return None;
    }
    let mut directory = cwd.unwrap_or_default().to_owned();
    let mut args = cmd.args().iter().map(String::as_str);
    let subcommand = loop {
        let arg = args.next()?;
        match arg {
            "-c" | "--git-dir" | "--work-tree" | "--namespace" | "--config-env" => {
                args.next()?;
            }
            s if s.starts_with("-C") => {
                let path = if s == "-C" { args.next()? } else { &s[2..] };
                if path.starts_with('/') {
                    directory.clear();
                } else if !directory.is_empty() && !path.is_empty() {
                    directory.push('/');
                }
                directory.push_str(path);
            }
            s if s.starts_with('-') => continue,
            _ => break arg,
        }
    };
    match subcommand {
        "diff" | "show"
            if args
                .clone()
                .take_while(|s| *s != "--")
                .any(|s| s == "--stat" || s.starts_with("--stat=")) =>
        {
            Some(diff_stat(DIFF_STAT, directory))
        }
        "diff" | "show" => {
            if args.take_while(|s| *s != "--").any(|s| {
                matches!(
                    s.split('=').next(),
                    Some("--numstat" | "--shortstat" | "--name-only" | "--name-status" | "--raw")
                )
            }) {
                return None;
            }
            Some(super::view::diff(directory))
        }
        "fetch" | "pull" | "push" | "shortlog" | "ls-files" => {
            super::build::git_sync(subcommand, args, directory)
        }
        "stash" if args.clone().next() == Some("list") => {
            Some(rows(STASH, ["Stash", "Branch", "Message"], stash))
        }
        "remote" if matches!(args.next(), Some("-v" | "--verbose")) && args.next().is_none() => {
            Some(rows(REMOTE, ["Name", "URL", "Type"], remote))
        }
        "tag" => {
            let mut list = false;
            let mut annotated = false;
            for arg in args {
                match arg {
                    "-l" | "--list" => list = true,
                    s if s
                        .strip_prefix("-n")
                        .is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit())) =>
                    {
                        annotated = true
                    }
                    s if list && !s.starts_with('-') => {}
                    _ => return None,
                }
            }
            if annotated {
                Some(rows(TAG, ["Tag", "Message"], |line| {
                    let (name, message) =
                        line.split_once(char::is_whitespace).unwrap_or((line, ""));
                    Some([tag(name)?, text(message.trim_start())])
                }))
            } else {
                Some(rows(TAG, ["Tag"], |line| Some([tag(line)?])))
            }
        }
        "reflog" if matches!(args.clone().next(), None | Some("show")) => {
            Some(rows(REFLOG, ["Commit", "Ref", "Action", "Message"], reflog))
        }
        "blame" if !cmd.has_flag(&["--porcelain", "-p", "--line-porcelain", "--incremental"]) => {
            let mut file = None;
            while let Some(arg) = args.next() {
                match arg {
                    "--" => {
                        file = args.next();
                        break;
                    }
                    "-L" | "-S" | "--contents" | "--date" | "--ignore-rev"
                    | "--ignore-revs-file" => {
                        args.next()?;
                    }
                    s if !s.starts_with('-') => file = Some(s),
                    _ => {}
                }
            }
            Some(session(
                BLAME,
                Blame {
                    file: file
                        .and_then(|path| resolve_path_target(path, Some(&directory), None, None)),
                    table: LensTable::new(["Commit", "Author", "Line", "Code"], |s| s == "Line"),
                },
            ))
        }
        "status"
            if !cmd.has_flag(&["-z", "--null"])
                && !cmd.has_any_flag_prefix(&["--porcelain=v2", "--porcelain=2"]) =>
        {
            Some(session(
                STATUS,
                Status {
                    directory,
                    short: cmd.has_flag(&["-s", "--short", "--porcelain", "-sb", "-bs"]),
                    ..Status::default()
                },
            ))
        }
        "log"
            if cmd
                .flag_value(&["--format", "--pretty"])
                .map_or_else(|| cmd.has_flag(&["--oneline"]), |v| v == "oneline") =>
        {
            Some(session(
                LOG,
                Log {
                    table: LensTable::new(["Commit", "Refs", "Subject"], |_| false),
                    refs: false,
                },
            ))
        }
        "branch" => {
            // Only listing options are safe: a single bare name creates a branch,
            // and mutation flags can also occur in short option clusters.
            let mut verbose = false;
            let mut upstream = false;
            for arg in args {
                if matches!(arg, "--all" | "--remotes" | "--list" | "--no-color") {
                    continue;
                }
                if arg == "--verbose" {
                    upstream |= verbose;
                    verbose = true;
                    continue;
                }
                let flags = arg.strip_prefix('-')?;
                if flags.is_empty() || !flags.chars().all(|c| "arlv".contains(c)) {
                    return None;
                }
                for _ in flags.matches('v') {
                    upstream |= verbose;
                    verbose = true;
                }
            }
            Some(session(BRANCH, Branches::new(verbose, upstream)))
        }
        _ => None,
    }
}

#[derive(Default)]
struct Status {
    directory: String,
    short: bool,
    branch: Option<String>,
    sections: Vec<StatusSection>,
    count: usize,
    clean: bool,
}

impl Status {
    fn item(&mut self, code: &str, path: &str, tone: LensTone) {
        let (old, path) = if matches!(code.trim(), "renamed" | "copied" | "R" | "C") {
            path.split_once(" -> ")
                .map_or((None, path), |(old, new)| (Some(old.to_owned()), new))
        } else {
            (None, path)
        };
        let path = path
            .strip_prefix('"')
            .and_then(|s| s.strip_suffix('"'))
            .unwrap_or(path);
        if path.is_empty() {
            return;
        }
        if self.sections.is_empty() {
            self.sections.push(StatusSection {
                title: None,
                items: Vec::new(),
            });
        }
        let section = self.sections.last_mut().unwrap();
        section.items.push(StatusItem {
            badge: code.into(),
            title: path.into(),
            detail: old,
            target: resolve_path_target(path, Some(&self.directory), None, None),
            tone,
        });
        self.count += 1;
    }

    fn porcelain(&mut self, line: &str) {
        if let Some(branch) = line.strip_prefix("## ") {
            self.branch = Some(branch.into());
            return;
        }
        let Some((code, rest)) = line.split_at_checked(2) else {
            return;
        };
        let Some(path) = rest.strip_prefix(' ') else {
            return;
        };
        if code == "  " || !code.bytes().all(|b| b" MADRCUT?!".contains(&b)) {
            return;
        }
        let tone = match code {
            "??" => LensTone::Info,
            "!!" => LensTone::Muted,
            "AA" | "DD" => LensTone::Error,
            s if s.contains('U') => LensTone::Error,
            s if s.ends_with(' ') => LensTone::Success,
            _ => LensTone::Warning,
        };
        self.item(code, path, tone);
    }
}

impl Parser for Status {
    fn push(&mut self, line: &str) {
        if self.count >= MAX_LENS_ROWS {
            return;
        }
        if self.short {
            self.porcelain(line);
            return;
        }
        if let Some(branch) = line.strip_prefix("On branch ") {
            self.branch = Some(branch.into());
        } else if line.starts_with("nothing to commit, working tree clean") {
            self.clean = true;
        } else if matches!(
            line,
            "Changes to be committed:"
                | "Changes not staged for commit:"
                | "Untracked files:"
                | "Unmerged paths:"
        ) {
            if self
                .sections
                .last()
                .is_some_and(|section| section.items.is_empty())
            {
                self.sections.pop();
            }
            self.sections.push(StatusSection {
                title: Some(line.trim_end_matches(':').into()),
                items: Vec::new(),
            });
        } else if line.starts_with(char::is_whitespace) {
            let entry = line.trim_start();
            if entry.is_empty() || entry.starts_with("(use ") {
                return;
            }
            let title = self.sections.last().and_then(|s| s.title.as_deref());
            if title == Some("Untracked files") {
                self.item("??", entry, LensTone::Info);
            } else if let Some((code, path)) = entry.split_once(':') {
                let tone = match title {
                    Some("Changes to be committed") => LensTone::Success,
                    Some("Changes not staged for commit") => LensTone::Warning,
                    Some("Unmerged paths") => LensTone::Error,
                    _ => return,
                };
                self.item(code, path.trim_start(), tone);
            }
        }
    }

    fn body(&self) -> Option<LensNode> {
        if self.clean && self.count == 0 {
            return Some(LensNode::Text(vec![TextSpan {
                text: "nothing to commit, working tree clean".into(),
                tone: LensTone::Success,
                ..TextSpan::default()
            }]));
        }
        (self.count != 0).then(|| LensNode::StatusList(self.sections.clone()))
    }

    fn subtitle(&self) -> Option<String> {
        self.branch.clone()
    }
}

fn commit_cell(hash: &str) -> Option<LensCell> {
    if !(4..=64).contains(&hash.len()) || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    Some(accent(hash))
}

fn accent(value: &str) -> LensCell {
    LensCell::Spans(vec![TextSpan {
        text: value.into(),
        mono: true,
        tone: LensTone::Accent,
        ..TextSpan::default()
    }])
}

pub(super) fn diff_stat(descriptor: LensDescriptor, directory: String) -> Box<dyn Lens> {
    session(
        descriptor,
        DiffStat {
            directory,
            table: LensTable::new(["Path", "Changes", "Graph"], |s| s == "Changes"),
            totals: Vec::new(),
        },
    )
}

struct DiffStat {
    directory: String,
    table: LensTable,
    totals: Vec<SummaryBadge>,
}

impl Parser for DiffStat {
    fn push(&mut self, line: &str) {
        let line = line.trim();
        let Some((path, stats)) = line.rsplit_once('|') else {
            let mut totals = Vec::new();
            for part in line.split(", ") {
                let Some((count, kind)) = part.split_once(' ') else {
                    return;
                };
                if count.parse::<usize>().is_err() {
                    return;
                }
                let tone = match kind {
                    "file changed" | "files changed" => LensTone::Default,
                    "insertion(+)" | "insertions(+)" => LensTone::Success,
                    "deletion(-)" | "deletions(-)" => LensTone::Error,
                    _ => return,
                };
                totals.push(summary(part, tone));
            }
            self.totals = totals;
            return;
        };
        let stats = stats.trim();
        let (count, graph) = stats.split_once(char::is_whitespace).unwrap_or((stats, ""));
        if path.trim().is_empty() || (count != "Bin" && count.parse::<usize>().is_err()) {
            return;
        }
        let path = path.trim_end();
        let destination = match path.split_once(" => ") {
            Some((before, after)) => match (before.rsplit_once('{'), after.split_once('}')) {
                (Some((prefix, _)), Some((name, suffix))) => format!("{prefix}{name}{suffix}"),
                _ => after.into(),
            },
            None => path.trim_matches('"').into(),
        };
        self.table.push_row([
            LensCell::Path {
                display: path.into(),
                target: resolve_path_target(&destination, Some(&self.directory), None, None),
            },
            text(count),
            text(graph.trim_start()),
        ]);
    }

    fn body(&self) -> Option<LensNode> {
        self.table.node()
    }

    fn summary(&self) -> Vec<SummaryBadge> {
        self.totals.clone()
    }
}

fn stash(line: &str) -> Option<[LensCell; 3]> {
    let (id, rest) = line.split_once(": ")?;
    id.strip_prefix("stash@{")?
        .strip_suffix('}')?
        .parse::<u32>()
        .ok()?;
    let (branch, message) = rest.split_once(": ")?;
    let name = branch
        .strip_prefix("WIP on ")
        .or_else(|| branch.strip_prefix("On "))?;
    Some([accent(id), text(name), text(message)])
}

fn remote(line: &str) -> Option<[LensCell; 3]> {
    let (name, rest) = line.split_once(char::is_whitespace)?;
    let (url, kind) = rest.trim().rsplit_once(char::is_whitespace)?;
    let kind = match kind {
        "(fetch)" => badge("fetch", LensTone::Info),
        "(push)" => badge("push", LensTone::Accent),
        _ => return None,
    };
    Some([text(name), text(url.trim_end()), kind])
}

fn tag(name: &str) -> Option<LensCell> {
    (!name.is_empty()
        && !name.starts_with(['-', '.'])
        && !name.contains([':', '~', '^', '?', '*', '[', '\\'])
        && !name.contains(char::is_whitespace)
        && !name.contains(".."))
    .then(|| text(name))
}

fn reflog(line: &str) -> Option<[LensCell; 4]> {
    let (hash, rest) = line.split_once(' ')?;
    let (reference, description) = rest.split_once(": ")?;
    if !reference.contains("@{") || !reference.ends_with('}') {
        return None;
    }
    let (action, message) = description.split_once(": ").unwrap_or((description, ""));
    Some([
        commit_cell(hash)?,
        text(reference),
        text(action),
        text(message),
    ])
}

struct Blame {
    file: Option<crate::PathTarget>,
    table: LensTable,
}

impl Parser for Blame {
    fn push(&mut self, line: &str) {
        let Some((prefix, rest)) = line.split_once('(') else {
            return;
        };
        let hash = prefix
            .split_whitespace()
            .next()
            .unwrap_or("")
            .trim_start_matches('^');
        let Some(commit) = commit_cell(hash) else {
            return;
        };
        let Some((author_date, number, line, code)) =
            rest.match_indices(") ").find_map(|(end, _)| {
                let (info, number) = rest[..end].trim_end().rsplit_once(char::is_whitespace)?;
                Some((info, number, number.parse::<u32>().ok()?, &rest[end + 2..]))
            })
        else {
            return;
        };
        // Default blame ends the author field with a date, time and UTC offset.
        let mut parts = author_date.trim_end().rsplitn(4, char::is_whitespace);
        let Some(author) = parts.nth(3) else { return };
        let target = self.file.clone().map(|mut file| {
            file.line = Some(line);
            file
        });
        self.table.push_row([
            commit,
            text(author.trim()),
            text(number),
            LensCell::Spans(vec![TextSpan {
                text: code.into(),
                mono: true,
                target,
                ..TextSpan::default()
            }]),
        ]);
    }

    fn body(&self) -> Option<LensNode> {
        self.table.node()
    }
}

struct Log {
    table: LensTable,
    refs: bool,
}

impl Parser for Log {
    fn push(&mut self, line: &str) {
        let Some((hash, subject)) = line.split_once(' ') else {
            return;
        };
        let Some(commit) = commit_cell(hash) else {
            return;
        };
        let (refs, subject) = match subject.strip_prefix('(').and_then(|s| s.split_once(") ")) {
            Some((refs, subject)) => {
                self.refs = true;
                (badge(refs, LensTone::Info), subject)
            }
            None => (text(""), subject),
        };
        if !subject.is_empty() {
            self.table.push_row([commit, refs, text(subject)]);
        }
    }

    fn body(&self) -> Option<LensNode> {
        let mut node = self.table.node()?;
        if !self.refs
            && let LensNode::Table(table) = &mut node
        {
            table.columns.remove(1);
            for row in &mut table.rows {
                row.remove(1);
            }
        }
        Some(node)
    }
}

struct Branches {
    table: LensTable,
    verbose: bool,
    upstream: bool,
}

impl Branches {
    fn new(verbose: bool, upstream: bool) -> Self {
        let mut labels = vec!["Branch"];
        if verbose {
            labels.push("Commit");
            if upstream {
                labels.push("Upstream");
            }
            labels.push("Subject");
        }
        Self {
            table: LensTable::new(labels, |_| false),
            verbose,
            upstream,
        }
    }
}

impl Parser for Branches {
    fn push(&mut self, line: &str) {
        let Some((marker, line)) = line.split_at_checked(2) else {
            return;
        };
        let tone = match marker {
            "* " => LensTone::Success,
            "+ " => LensTone::Info,
            "  " => LensTone::Default,
            _ => return,
        };
        let (name, rest) = if line.starts_with('(') {
            let Some(end) = line.find(')') else {
                return;
            };
            line.split_at(end + 1)
        } else {
            line.split_once(' ').unwrap_or((line, ""))
        };
        if name.is_empty() {
            return;
        }
        let rest = rest.trim_start();
        let branch = if tone == LensTone::Default {
            text(name)
        } else {
            badge(name, tone)
        };
        if let Some(target) = rest.strip_prefix("-> ") {
            let mut row = vec![text(&format!("{name} -> {target}"))];
            row.resize(self.table.columns.len(), text(""));
            self.table.push_row(row);
        } else if self.verbose {
            let (hash, message) = rest.split_once(' ').unwrap_or((rest, ""));
            let Some(commit) = commit_cell(hash) else {
                return;
            };
            let mut row = vec![branch, commit];
            let mut subject = message.trim_start();
            if self.upstream {
                let (remote, tail) = subject
                    .strip_prefix('[')
                    .and_then(|s| s.split_once(']'))
                    .unwrap_or(("", subject));
                row.push(text(remote));
                subject = tail.trim_start();
            }
            row.push(text(subject));
            self.table.push_row(row);
        } else if rest.is_empty() {
            self.table.push_row([branch]);
        }
    }

    fn body(&self) -> Option<LensNode> {
        self.table.node()
    }
}
