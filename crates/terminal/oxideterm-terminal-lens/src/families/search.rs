use super::shared::{Statuses, listing, location, path, short};
use super::{Parser, session};
use crate::parse::{summary, text};
use crate::{
    Lens, LensDescriptor, LensFamily, LensNode, LensTable, LensTone, ParsedCommand, SummaryBadge,
    resolve_path_target,
};

const GREP: LensDescriptor = LensDescriptor {
    id: "search.grep",
    title: "Search",
};
const COUNT: LensDescriptor = LensDescriptor {
    id: "search.count",
    title: "Match counts",
};
const TREE: LensDescriptor = LensDescriptor {
    id: "search.tree",
    title: "tree",
};

pub(super) const FAMILY: LensFamily = LensFamily {
    id: "search",
    lenses: &[GREP, COUNT, TREE],
    open,
};

fn open(cmd: &ParsedCommand, cwd: Option<&str>) -> Option<Box<dyn Lens>> {
    match cmd.program() {
        "tree" if !short(cmd, "JXH") => Some(session(
            TREE,
            Tree {
                table: LensTable::new(["Entry"], |_| false),
                totals: Vec::new(),
                branches: false,
            },
        )),
        "rg" | "grep" | "egrep" | "fgrep" | "ag"
            if !short(cmd, "lq0")
                && !cmd.has_flag(&[
                    "--json",
                    "--files-with-matches",
                    "--files",
                    "--quiet",
                    "--null",
                ]) =>
        {
            let cwd = cwd.map(str::to_owned);
            if short(cmd, "c") || cmd.has_flag(&["--count"]) {
                (cmd.program() != "ag").then(|| {
                    session(
                        COUNT,
                        Count {
                            cwd,
                            table: LensTable::new(["File", "Matches"], |s| s == "Matches"),
                            total: 0,
                        },
                    )
                })
            } else {
                Some(session(
                    GREP,
                    Grep {
                        cwd,
                        heading: None,
                        hits: Statuses::default(),
                    },
                ))
            }
        }
        _ => None,
    }
}

struct Grep {
    cwd: Option<String>,
    heading: Option<String>,
    hits: Statuses,
}

impl Grep {
    fn hit(&mut self, line: &str) -> Option<()> {
        let (first, rest) = line.split_once(':')?;
        let (file, raw) = if first.parse::<u32>().is_ok()
            && let Some(heading) = self.heading.as_deref()
        {
            (heading, line)
        } else {
            (first, rest)
        };
        if file.is_empty() {
            return None;
        }
        let (number, col, title) = location(raw)?;
        let target = resolve_path_target(file, self.cwd.as_deref(), Some(number), col);
        self.hits.add(
            Some(file),
            &number.to_string(),
            LensTone::Info,
            title,
            target,
        );
        Some(())
    }
}

impl Parser for Grep {
    fn push(&mut self, line: &str) {
        if line.is_empty() {
            self.heading = None;
        } else if !line.contains(':') && listing(line) && line != "--" {
            self.heading = Some(line.into());
        } else {
            self.hit(line);
        }
    }
    fn body(&self) -> Option<LensNode> {
        self.hits.node()
    }
}

struct Count {
    cwd: Option<String>,
    table: LensTable,
    total: u64,
}

impl Parser for Count {
    fn push(&mut self, line: &str) {
        if let Some((file, count)) = line.rsplit_once(':')
            && !file.is_empty()
            && let Ok(n) = count.parse::<u64>()
        {
            self.total = self.total.saturating_add(n);
            self.table
                .push_row([path(file, self.cwd.as_deref()), text(count)]);
        }
    }
    fn body(&self) -> Option<LensNode> {
        self.table.node()
    }
    fn summary(&self) -> Vec<SummaryBadge> {
        vec![summary(format!("{} matches", self.total), LensTone::Info)]
    }
}

struct Tree {
    table: LensTable,
    totals: Vec<SummaryBadge>,
    branches: bool,
}

impl Parser for Tree {
    fn push(&mut self, line: &str) {
        if let Some((dirs, files)) = line.split_once(", ")
            && let Some((n, "directory" | "directories")) = dirs.split_once(' ')
            && let Some((m, "file" | "files")) = files.split_once(' ')
            && n.parse::<usize>().is_ok()
            && m.parse::<usize>().is_ok()
        {
            self.totals = vec![
                summary(dirs, LensTone::Info),
                summary(files, LensTone::Default),
            ];
        } else if listing(line) {
            self.branches |= line.contains(['├', '└']) || line.contains("-- ");
            self.table.push_row([text(line)]);
        }
    }
    fn body(&self) -> Option<LensNode> {
        if self.branches || !self.totals.is_empty() {
            self.table.node()
        } else {
            None
        }
    }
    fn summary(&self) -> Vec<SummaryBadge> {
        self.totals.clone()
    }
}
