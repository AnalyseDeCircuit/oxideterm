use super::shared::{mono, short};
use super::{Parser, session};
use crate::parse::{entry, text};
use crate::{
    KeyValueSection, Lens, LensDescriptor, LensFamily, LensNode, LensTable, LensTone,
    MAX_LENS_ROWS, ParsedCommand,
};

const HELP: LensDescriptor = LensDescriptor {
    id: "docs.help",
    title: "Help",
};
const MAN: LensDescriptor = LensDescriptor {
    id: "docs.man",
    title: "Manual",
};
const TLDR: LensDescriptor = LensDescriptor {
    id: "docs.tldr",
    title: "Examples",
};
const CAL: LensDescriptor = LensDescriptor {
    id: "docs.cal",
    title: "Calendar",
};

pub(super) const FAMILY: LensFamily = LensFamily {
    id: "docs",
    lenses: &[HELP, MAN, TLDR, CAL],
    open,
};

pub(crate) fn help() -> Box<dyn Lens> {
    session(HELP, Sections::default())
}

fn open(cmd: &ParsedCommand, _: Option<&str>) -> Option<Box<dyn Lens>> {
    match cmd.program() {
        "man" if !short(cmd, "kfw") && !cmd.has_flag(&["--path"]) => Some(session(
            MAN,
            Sections {
                manual: true,
                ..Sections::default()
            },
        )),
        "tldr" if !short(cmd, "ul") && !cmd.has_flag(&["--update", "--list"]) => Some(session(
            TLDR,
            Examples {
                subtitle: None,
                description: None,
                table: LensTable::new(["Description", "Example"], |_| false),
            },
        )),
        "cal" | "ncal" => Some(session(CAL, Calendar::default())),
        _ => None,
    }
}

#[derive(Default)]
struct Sections {
    manual: bool,
    sections: Vec<KeyValueSection>,
    heading: Option<String>,
    rows: usize,
    recognized: bool,
}

impl Sections {
    fn add(&mut self, key: &str, value: &str) {
        if let Some(title) = self.heading.take() {
            self.sections.push(KeyValueSection {
                title: Some(title),
                entries: Vec::new(),
            });
        }
        if let Some(section) = self.sections.last_mut() {
            section.entries.push(entry(key, value));
            self.rows += 1;
        }
    }

    fn title(&self) -> Option<&str> {
        self.heading
            .as_deref()
            .or_else(|| self.sections.last()?.title.as_deref())
    }

    fn manual_line(&mut self, line: &str) {
        let s = line.trim();
        if !line.starts_with(char::is_whitespace)
            && s.chars().all(|c| c.is_ascii_uppercase() || c == ' ')
        {
            self.heading = Some(s.into());
            self.recognized |= matches!(
                s,
                "NAME" | "SYNOPSIS" | "DESCRIPTION" | "OPTIONS" | "EXAMPLES"
            );
        } else if let Some(title) = self.title() {
            let (key, value) = if title == "NAME" {
                s.split_once(" - ").unwrap_or(("", s))
            } else if s.starts_with('-') {
                columns(s).unwrap_or((s, ""))
            } else {
                ("", s)
            };
            self.add(key, value);
        }
    }

    fn help_line(&mut self, s: &str) {
        if let Some((title, rest)) = s.split_once(':') {
            if title.eq_ignore_ascii_case("usage") {
                self.recognized = true;
                self.heading = Some("Usage".into());
                if !rest.trim().is_empty() {
                    self.add("", rest.trim());
                }
                return;
            }
            if rest.is_empty() && !title.starts_with('-') {
                self.heading = Some(title.into());
                return;
            }
        }
        if s.starts_with('-')
            && s.trim_start_matches('-')
                .starts_with(|c: char| c.is_alphanumeric())
        {
            if self.title().is_none_or(|t| t == "Usage") {
                self.heading = Some("Options".into());
            }
            let (key, value) = columns(s).or_else(|| s.split_once(' ')).unwrap_or((s, ""));
            self.recognized |= !value.trim().is_empty();
            self.add(key, value.trim());
        } else if let Some(title) = self.title() {
            if title == "Usage" {
                self.add("", s);
            } else if let Some((key, value)) = columns(s).or_else(|| {
                matches!(title, "Commands" | "Subcommands" | "Arguments")
                    .then(|| s.split_once(' '))
                    .flatten()
            }) {
                self.add(key, value);
            } else if self.heading.is_none()
                && let Some(last) = self.sections.last_mut().and_then(|s| s.entries.last_mut())
            {
                self.recognized |= last.key.starts_with('-');
                if !last.value.is_empty() {
                    last.value.push(' ');
                }
                last.value.push_str(s);
                self.rows += 1;
            } else {
                self.add(s, "");
            }
        }
    }
}

fn columns(s: &str) -> Option<(&str, &str)> {
    let (key, value) = s.split_once("  ").or_else(|| s.split_once('\t'))?;
    Some((key, value.trim_start()))
}

impl Parser for Sections {
    fn push(&mut self, line: &str) {
        if self.rows >= MAX_LENS_ROWS || line.trim().is_empty() {
            return;
        }
        if self.manual {
            self.manual_line(line);
        } else {
            self.help_line(line.trim());
        }
    }

    fn body(&self) -> Option<LensNode> {
        (self.recognized && !self.sections.is_empty())
            .then(|| LensNode::KeyValue(self.sections.clone()))
    }
}

struct Examples {
    subtitle: Option<String>,
    description: Option<String>,
    table: LensTable,
}

impl Parser for Examples {
    fn push(&mut self, line: &str) {
        let s = line.trim();
        if s.is_empty() || s.starts_with('#') || s.starts_with("```") {
            return;
        }
        if let Some(description) = s.strip_prefix("- ").or_else(|| s.strip_prefix("• ")) {
            self.description = Some(description.trim_end_matches(':').into());
        } else if let Some(description) = self.description.take() {
            self.table.push_row([
                text(&description),
                mono(s.trim_matches('`'), LensTone::Default),
            ]);
        } else if self.subtitle.is_none()
            && !s.starts_with("More information:")
            && s.contains(char::is_whitespace)
        {
            self.subtitle = Some(s.trim_start_matches("> ").into());
        }
    }

    fn body(&self) -> Option<LensNode> {
        self.table.node()
    }

    fn subtitle(&self) -> Option<String> {
        self.subtitle.clone()
    }
}

const WEEK: [&str; 7] = ["Su", "Mo", "Tu", "We", "Th", "Fr", "Sa"];

#[derive(Default)]
struct Calendar {
    month: Option<String>,
    table: LensTable,
    vertical: Vec<Vec<String>>,
}

fn day(s: &str) -> bool {
    s.parse::<u8>().is_ok_and(|d| (1..=31).contains(&d))
}

impl Parser for Calendar {
    fn push(&mut self, line: &str) {
        let mut words = line.split_whitespace();
        let Some(first) = words.next() else { return };
        if self.month.is_none() {
            if first.chars().all(char::is_alphabetic)
                && words.next().is_some_and(|s| s.parse::<u32>().is_ok())
            {
                self.month = Some(line.trim().into());
            }
            return;
        }
        if self.table.columns.is_empty() {
            let mut labels = WEEK;
            if first == "Mo" {
                labels.rotate_left(1);
            }
            if line.split_whitespace().eq(labels) {
                self.table = LensTable::new(labels, |_| true);
            } else if self.vertical.len() < 7 && WEEK.contains(&first) {
                let days: Vec<_> = words.collect();
                if days.is_empty() || days.len() > 5 || !days.iter().all(|s| day(s)) {
                    return;
                }
                let mut column = vec![first.to_owned()];
                if days[0] != "1" && self.vertical.iter().all(|col| col[1] != "1") {
                    column.push(String::new());
                }
                column.extend(days.into_iter().map(str::to_owned));
                self.vertical.push(column);
            }
        } else if day(first) && self.table.rows.len() < 6 {
            let days: Vec<_> = line.split_whitespace().collect();
            if days.len() > 7 || !days.iter().all(|s| day(s)) {
                return;
            }
            let mut row = Vec::new();
            if self.table.rows.is_empty() {
                row.resize(7 - days.len(), text(""));
            }
            row.extend(days.into_iter().map(text));
            row.resize(7, text(""));
            self.table.push_row(row);
        }
    }

    fn body(&self) -> Option<LensNode> {
        if self.vertical.len() != 7 {
            return self.table.node();
        }
        let mut table = LensTable::new(self.vertical.iter().map(|col| col[0].as_str()), |_| true);
        for week in 1..self.vertical.iter().map(Vec::len).max()? {
            table.push_row(
                self.vertical
                    .iter()
                    .map(|col| text(col.get(week).map_or("", String::as_str))),
            );
        }
        table.node()
    }

    fn subtitle(&self) -> Option<String> {
        self.month.clone()
    }
}
