use super::shared::{Statuses, coordinates, listing, mono, path};
use super::{Parser, rows, rust, session, table_rows};
use crate::parse::{fields_with_tail, summary, text};
use crate::{
    Lens, LensCell, LensDescriptor, LensFamily, LensNode, LensTable, LensTone, ParsedCommand,
    SummaryBadge, resolve_path_target,
};
use LensTone::{Accent, Error, Info, Success, Warning};

const CC: LensDescriptor = LensDescriptor {
    id: "build.cc",
    title: "Compiler diagnostics",
};
const MAKE: LensDescriptor = LensDescriptor {
    id: "build.make",
    title: "Build",
};
const SWIFT: LensDescriptor = LensDescriptor {
    id: "build.swift",
    title: "Swift",
};
const JJ: LensDescriptor = LensDescriptor {
    id: "build.jj",
    title: "Jujutsu",
};
const SYNC: LensDescriptor = LensDescriptor {
    id: "build.vcs_sync",
    title: "Git",
};

pub(super) const FAMILY: LensFamily = LensFamily {
    id: "build",
    lenses: &[CC, MAKE, SWIFT, JJ, SYNC],
    open,
};

fn open(cmd: &ParsedCommand, cwd: Option<&str>) -> Option<Box<dyn Lens>> {
    let descriptor = match cmd.program() {
        "rustc" | "clang" | "clang++" | "gcc" | "g++" | "cc" | "c++"
            if !cmd.has_flag(&["--version"]) && cmd.args() != ["-v"] =>
        {
            if cmd.program() == "rustc" {
                return Some(session(CC, rust::Check::new(cwd)));
            }
            CC
        }
        "just" if cmd.has_flag(&["--list", "-l"]) => {
            return Some(rows(MAKE, ["Recipe", "Description"], recipe));
        }
        "make" | "ninja" | "just" => MAKE,
        "cmake" if cmd.flag_value(&["--build"]).is_some() => MAKE,
        "swift" if matches!(cmd.subcommand(&[]), Some("build" | "test")) => SWIFT,
        "xcodebuild" => SWIFT,
        "jj" => return jj(cmd, cwd),
        _ => return None,
    };
    Some(session(
        descriptor,
        Build {
            cwd: cwd.map(str::to_owned),
            make: descriptor.id == MAKE.id,
            swift: descriptor.id == SWIFT.id,
            ..Build::default()
        },
    ))
}

fn recipe(line: &str) -> Option<[LensCell; 2]> {
    if (!line.starts_with(char::is_whitespace) && !line.contains(" #")) || line.trim().is_empty() {
        return None;
    }
    let (name, description) = line.trim().split_once('#').unwrap_or((line.trim(), ""));
    Some([text(name.trim_end()), text(description.trim_start())])
}

#[derive(Default)]
struct Build {
    cwd: Option<String>,
    make: bool,
    swift: bool,
    statuses: Statuses,
    passed: usize,
    failed: usize,
}

fn level(s: &str) -> Option<(&str, LensTone)> {
    match s {
        "error" | "fatal error" => Some(("error", Error)),
        "warning" => Some(("warning", Warning)),
        "note" => Some(("note", Info)),
        _ => None,
    }
}

fn build_line(line: &str) -> Option<(&str, LensTone, &str)> {
    if line.starts_with("FAILED:")
        || line.starts_with("ninja: error:")
        || line.starts_with("CMake Error")
        || line.starts_with("make") && line.contains("***")
        || line.starts_with("error: Recipe ")
    {
        return Some(("error", Error, line));
    }
    if line.starts_with("CMake Warning")
        || line.contains(": warning: ")
        || line.starts_with("warning: ")
    {
        return Some(("warning", Warning, line));
    }
    if let Some(step) = line.strip_prefix('[')
        && let Some((progress, task)) = step.split_once(']')
        && (progress.contains('/') || progress.ends_with('%'))
        && progress.trim().starts_with(|c: char| c.is_ascii_digit())
    {
        return Some((progress.trim(), Info, task.trim()));
    }
    let (tool, task) = line.split_once(char::is_whitespace)?;
    match tool {
        "CC" | "CXX" | "LD" | "AR" | "LINK" | "Building" | "Linking" | "Compiling" | "cc"
        | "c++" | "gcc" | "g++" | "clang" | "clang++" => Some((tool, Info, task.trim())),
        "Built" if task.starts_with("target ") => Some((tool, Success, task)),
        _ => None,
    }
}

impl Parser for Build {
    fn push(&mut self, line: &str) {
        let line = line.trim();
        if let Some((position, rest)) = line.split_once(": ")
            && let Some((file, row, col)) = coordinates(position)
            && let Some((kind, message)) = rest.split_once(':')
            && let Some((badge, tone)) = level(kind)
        {
            let target = resolve_path_target(file, self.cwd.as_deref(), Some(row), Some(col));
            self.statuses
                .diagnostic(None, badge, tone, message.trim(), target);
        } else if self.swift
            && let Some(test) = line.strip_prefix("Test Case '")
            && let Some((name, result)) = test.split_once("' ")
        {
            let (badge, tone) = match result.split_whitespace().next() {
                Some("passed") => {
                    self.passed += 1;
                    ("passed", Success)
                }
                Some("failed") => {
                    self.failed += 1;
                    ("failed", Error)
                }
                _ => return,
            };
            self.statuses.add(None, badge, tone, name, None);
        } else if self.make
            && let Some((badge, tone, task)) = build_line(line)
        {
            self.statuses.diagnostic(None, badge, tone, task, None);
        }
    }

    fn body(&self) -> Option<LensNode> {
        self.statuses.node()
    }

    fn summary(&self) -> Vec<SummaryBadge> {
        let mut totals = self.statuses.problems();
        if self.passed + self.failed > 0 {
            totals.push(summary(format!("{} passed", self.passed), Success));
            totals.push(summary(format!("{} failed", self.failed), Error));
        }
        totals
    }
}

fn jj(cmd: &ParsedCommand, cwd: Option<&str>) -> Option<Box<dyn Lens>> {
    match cmd.subcommand_pair(&["-R", "--repository"]) {
        (Some("status" | "st"), _) => Some(session(
            JJ,
            Changes {
                cwd: cwd.map(str::to_owned),
                ..Changes::default()
            },
        )),
        (Some("diff"), _) if cmd.has_flag(&["--stat"]) => {
            Some(super::git::diff_stat(JJ, cwd.unwrap_or_default().into()))
        }
        (Some("log"), _) => Some(rows(JJ, ["Change", "Details"], |line| {
            let line = line.trim_start_matches(|c: char| " @○◆│├╮╯╭╰─×~".contains(c));
            let fields = fields_with_tail(line, 2)?;
            Some([change_id(fields[0])?, text(fields[1])])
        })),
        (Some("bookmark" | "b"), Some("list" | "l")) => {
            Some(rows(JJ, ["Bookmark", "Change", "Details"], |line| {
                let (bookmark, rest) = line.trim().split_once(": ")?;
                let fields = fields_with_tail(rest, 2)?;
                Some([text(bookmark), change_id(fields[0])?, text(fields[1])])
            }))
        }
        _ => None,
    }
}

fn change_id(id: &str) -> Option<LensCell> {
    // Jujutsu uses reverse hex for change IDs, not the commit's hex hash.
    (id.len() >= 4 && id.bytes().all(|c| (b'k'..=b'z').contains(&c))).then(|| mono(id, Accent))
}

#[derive(Default)]
struct Changes {
    cwd: Option<String>,
    statuses: Statuses,
}

impl Parser for Changes {
    fn push(&mut self, line: &str) {
        let Some((code, file)) = line.trim().split_once(' ') else {
            return;
        };
        let tone = match code {
            "A" => Success,
            "M" => Warning,
            "D" => Error,
            _ => return,
        };
        let target = resolve_path_target(file, self.cwd.as_deref(), None, None);
        self.statuses.add(None, code, tone, file, target);
    }

    fn body(&self) -> Option<LensNode> {
        self.statuses.node()
    }
}

// Git owns global option parsing, including chained -C directories.
pub(super) fn git_sync<'a>(
    command: &str,
    mut args: impl Iterator<Item = &'a str>,
    directory: String,
) -> Option<Box<dyn Lens>> {
    match command {
        "ls-files" => {
            if args.any(|s| matches!(s, "-z" | "--stage" | "-s" | "--debug" | "--format")) {
                return None;
            }
            Some(session(
                SYNC,
                Files {
                    directory,
                    table: LensTable::new(["Path"], |_| false),
                },
            ))
        }
        "shortlog" => Some(table_rows(
            SYNC,
            ["Commits", "Author"],
            |s| s == "Commits",
            shortlog,
        )),
        _ => Some(session(SYNC, Updates::default())),
    }
}

fn shortlog(line: &str) -> Option<[LensCell; 2]> {
    if let Some(author) = line.strip_suffix("):") {
        let (author, count) = author.rsplit_once(" (")?;
        count.parse::<usize>().ok()?;
        return Some([text(count), text(author)]);
    }
    let fields = fields_with_tail(line, 2)?;
    fields[0].parse::<usize>().ok()?;
    Some([text(fields[0]), text(fields[1])])
}

struct Files {
    directory: String,
    table: LensTable,
}

impl Parser for Files {
    fn push(&mut self, line: &str) {
        if listing(line) {
            self.table.push_row([path(line, Some(&self.directory))]);
        }
    }

    fn body(&self) -> Option<LensNode> {
        self.table.node()
    }

    fn summary(&self) -> Vec<SummaryBadge> {
        let count = self.table.rows.len() + self.table.truncated_rows;
        let unit = if count == 1 { "file" } else { "files" };
        vec![summary(format!("{count} {unit}"), Info)]
    }
}

#[derive(Default)]
struct Updates(Statuses);

impl Parser for Updates {
    fn push(&mut self, line: &str) {
        let Some((change, dest)) = line.trim().split_once(" -> ") else {
            return;
        };
        let change = change.trim();
        let (badge, tone) = if change.starts_with("* [new branch]") {
            ("new branch", Success)
        } else if change.starts_with("* [new tag]") {
            ("new tag", Success)
        } else if change.starts_with("! [rejected]") || change.starts_with("! [remote rejected]") {
            ("rejected", Error)
        } else if change.starts_with("- [deleted]") {
            ("deleted", Warning)
        } else if change.starts_with('+') && change.contains("...") {
            ("forced", Warning)
        } else if change.contains("..") {
            ("updated", Info)
        } else {
            return;
        };
        if let Some(item) = self.0.add(None, badge, tone, dest, None) {
            item.detail = Some(change.into());
        }
    }

    fn body(&self) -> Option<LensNode> {
        self.0.node()
    }
}
