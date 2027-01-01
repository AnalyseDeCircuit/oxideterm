use super::{Parser, session};
use crate::parse::{badge, text};
use crate::{
    HeaderTable, Lens, LensDescriptor, LensFamily, LensNode, LensTable, LensTone, ParsedCommand,
};

const PR: LensDescriptor = LensDescriptor {
    id: "gh.pr",
    title: "gh pr list",
};
const ISSUE: LensDescriptor = LensDescriptor {
    id: "gh.issue",
    title: "gh issue list",
};
const RUN: LensDescriptor = LensDescriptor {
    id: "gh.run",
    title: "gh run list",
};
const REPO: LensDescriptor = LensDescriptor {
    id: "gh.repo",
    title: "gh repo list",
};
const RELEASE: LensDescriptor = LensDescriptor {
    id: "gh.release",
    title: "gh release list",
};

pub(super) const FAMILY: LensFamily = LensFamily {
    id: "gh",
    lenses: &[PR, ISSUE, RUN, REPO, RELEASE],
    open,
};

fn open(cmd: &ParsedCommand, _: Option<&str>) -> Option<Box<dyn Lens>> {
    if cmd.program() != "gh"
        || cmd.has_flag(&["--json", "--jq", "--template"])
        || cmd.has_any_flag_prefix(&["-q", "-t"])
    {
        return None;
    }
    let (Some(kind), Some("list")) = cmd.subcommand_pair(&["-R", "--repo", "--hostname"]) else {
        return None;
    };
    let (descriptor, labels): (_, &[&str]) = match kind {
        "pr" => (PR, &["#", "Title", "Branch", "State"]),
        "issue" => (ISSUE, &["#", "State", "Title", "Labels", "Updated"]),
        "run" => (
            RUN,
            &[
                "Status",
                "Conclusion",
                "Title",
                "Workflow",
                "Branch",
                "Event",
                "ID",
                "Elapsed",
                "Created",
            ],
        ),
        "repo" => (REPO, &["Name", "Description", "Visibility", "Updated"]),
        "release" => (RELEASE, &["Title", "Type", "Tag", "Published"]),
        _ => return None,
    };
    Some(session(
        descriptor,
        Listing {
            kind: descriptor.id,
            table: LensTable::new(labels.iter().copied(), |s| s == "#"),
            layout: None,
            order: Vec::new(),
        },
    ))
}

struct Listing {
    kind: &'static str,
    table: LensTable,
    layout: Option<HeaderTable>,
    order: Vec<Option<usize>>,
}

fn tone(value: &str) -> Option<LensTone> {
    use LensTone::*;
    Some(match value.to_ascii_lowercase().as_str() {
        "open" | "completed" | "success" | "✓" => Success,
        "merged" | "latest" => Accent,
        "in_progress" | "queued" | "pre-release" | "*" => Warning,
        "failure" | "cancelled" | "x" | "×" => Error,
        "closed" | "draft" | "skipped" | "neutral" => Muted,
        _ => return None,
    })
}

fn header_name(label: &str) -> &str {
    match label {
        "NUMBER" | "#" => "ID",
        "UPDATED AT" => "UPDATED",
        "CREATED AT" => "CREATED",
        "PUBLISHED AT" => "PUBLISHED",
        "DISPLAY TITLE" => "TITLE",
        "PROPERTIES" => "VISIBILITY",
        "REPOSITORY" => "NAME",
        "TAG NAME" => "TAG",
        _ => label,
    }
}

impl Parser for Listing {
    fn push(&mut self, line: &str) {
        if line.trim().is_empty() {
            return;
        }
        if self.layout.is_none()
            && self.table.rows.is_empty()
            && let Some(layout) = HeaderTable::parse(line)
        {
            let headers: Vec<_> = layout
                .headers()
                .iter()
                .map(|s| s.to_ascii_uppercase())
                .collect();
            let order: Vec<_> = self
                .table
                .columns
                .iter()
                .map(|c| {
                    headers
                        .iter()
                        .position(|h| header_name(h) == header_name(&c.label.to_ascii_uppercase()))
                })
                .collect();
            if order.iter().flatten().count() >= 2 {
                self.order = order;
                self.layout = Some(layout);
                return;
            }
        }
        let mut fields: Vec<_> = if let Some(layout) = &self.layout {
            let values = layout.row(line);
            self.order
                .iter()
                .map(|i| i.map_or("", |i| values[i]))
                .collect()
        } else if line.contains('\t') {
            line.split('\t').map(str::trim).collect()
        } else {
            line.split("  ")
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .collect()
        };
        if fields.len() < 2 {
            return;
        }
        fields.resize(self.table.columns.len(), "");
        match self.kind {
            "gh.pr" | "gh.issue" => {
                if fields[0].trim_start_matches('#').parse::<u64>().is_err() {
                    return;
                }
                if self.kind == "gh.pr" && tone(fields[1]).is_some() && tone(fields[3]).is_none() {
                    fields[1..].rotate_left(1);
                }
            }
            "gh.repo" if !fields[0].contains('/') => return,
            "gh.run" if tone(fields[0]).is_none() && tone(fields[1]).is_none() => return,
            "gh.release" if fields[2].is_empty() && tone(fields[1]).is_none() => return,
            _ => {}
        }
        self.table.push_fields(&fields, |label, value| match label {
            "State" | "Status" | "Conclusion" | "Type" if !value.is_empty() => {
                badge(value, tone(value).unwrap_or_default())
            }
            _ => text(value),
        });
    }

    fn body(&self) -> Option<LensNode> {
        self.table.node()
    }
}
