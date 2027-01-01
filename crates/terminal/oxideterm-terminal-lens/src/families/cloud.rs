use super::shared::Json;
use super::{Parser, session};
use crate::parse::{badge, summary, text};
use crate::{
    HeaderTable, Lens, LensDescriptor, LensFamily, LensNode, LensTable, LensTone, MAX_LENS_ROWS,
    ParsedCommand, StatusItem, StatusSection, SummaryBadge, TextSpan,
};

const HELM: LensDescriptor = LensDescriptor {
    id: "cloud.helm",
    title: "helm list",
};
const TERRAFORM_PLAN: LensDescriptor = LensDescriptor {
    id: "cloud.terraform_plan",
    title: "terraform plan",
};
const JSON: LensDescriptor = LensDescriptor {
    id: "cloud.json",
    title: "Cloud JSON",
};

pub(super) const FAMILY: LensFamily = LensFamily {
    id: "cloud",
    lenses: &[HELM, TERRAFORM_PLAN, JSON],
    open,
};

fn open(cmd: &ParsedCommand, _: Option<&str>) -> Option<Box<dyn Lens>> {
    match cmd.program() {
        "helm"
            if matches!(
                cmd.subcommand(&["-n", "--namespace", "--kube-context", "--kubeconfig"]),
                Some("ls" | "list")
            ) && !cmd.has_flag(&["--short", "-q"])
                && !matches!(cmd.flag_value(&["-o", "--output"]), Some("json" | "yaml")) =>
        {
            Some(session(HELM, Helm::default()))
        }
        "terraform" | "tofu"
            if cmd.subcommand(&["-chdir"]) == Some("plan")
                && !cmd.has_flag(&["-json", "--json"]) =>
        {
            Some(session(TERRAFORM_PLAN, Plan::default()))
        }
        "aws" | "gcloud" | "az" => Some(session(JSON, Json::cloud())),
        _ => None,
    }
}

#[derive(Default)]
struct Helm {
    layout: Option<HeaderTable>,
    table: LensTable,
}

impl Parser for Helm {
    fn push(&mut self, line: &str) {
        let Some(layout) = &self.layout else {
            let Some(header) = HeaderTable::parse(line) else {
                return;
            };
            let labels = header.headers();
            if !labels.iter().any(|s| s == "NAME") || !labels.iter().any(|s| s == "STATUS") {
                return;
            }
            self.table = LensTable::new(labels.iter().map(String::as_str), |s| s == "REVISION");
            self.layout = Some(header);
            return;
        };
        let fields = layout.row(line);
        if fields[0].is_empty() || fields[1].is_empty() {
            return;
        }
        self.table.push_fields(&fields, |key, value| {
            if key != "STATUS" {
                return text(value);
            }
            badge(
                value,
                match value {
                    "deployed" => LensTone::Success,
                    "failed" => LensTone::Error,
                    s if s.starts_with("pending-") => LensTone::Warning,
                    "superseded" | "uninstalled" => LensTone::Muted,
                    _ => LensTone::Default,
                },
            )
        });
    }

    fn body(&self) -> Option<LensNode> {
        self.table.node()
    }
}

#[derive(Default)]
struct Plan {
    items: Vec<StatusItem>,
    totals: Vec<SummaryBadge>,
    described: bool,
    unchanged: bool,
}

impl Plan {
    fn change(&mut self, sign: &str, resource: &str) {
        if self.items.len() >= MAX_LENS_ROWS {
            return;
        }
        let (badge, tone) = match sign {
            "+" => ("+ create", LensTone::Success),
            "~" => ("~ update", LensTone::Warning),
            "-" => ("- destroy", LensTone::Error),
            "-/+" | "+/-" => ("-/+ replace", LensTone::Warning),
            _ => return,
        };
        self.items.push(StatusItem {
            badge: badge.into(),
            tone,
            title: resource.into(),
            detail: None,
            target: None,
        });
    }
}

impl Parser for Plan {
    fn push(&mut self, line: &str) {
        let line = line.trim();
        if line.starts_with("No changes.") {
            self.unchanged = true;
            self.totals = vec![summary("No changes.", LensTone::Success)];
        } else if let Some(counts) = line.strip_prefix("Plan: ") {
            let mut totals = Vec::new();
            for count in counts.trim_end_matches('.').split(", ") {
                let Some((n, action)) = count.split_once(' ') else {
                    return;
                };
                if n.parse::<usize>().is_err() {
                    return;
                }
                let tone = match action {
                    "to add" => LensTone::Success,
                    "to change" => LensTone::Warning,
                    "to destroy" => LensTone::Error,
                    "to import" => LensTone::Info,
                    _ => return,
                };
                totals.push(summary(count, tone));
            }
            self.totals = totals;
        } else if let Some(description) = line.strip_prefix("# ") {
            self.described = false;
            for (phrase, sign) in [
                (" will be created", "+"),
                (" will be updated", "~"),
                (" will be destroyed", "-"),
                (" must be replaced", "-/+"),
                (" is tainted, so must be replaced", "-/+"),
                (" will be replaced", "-/+"),
            ] {
                if let Some((name, _)) = description.split_once(phrase) {
                    self.change(sign, name);
                    self.described = true;
                    break;
                }
            }
        } else if let Some((sign, tail)) = line.split_once(' ')
            && let Some(resource) = tail.trim_start().strip_prefix("resource ")
        {
            // Use the preceding address when available: it includes module and index.
            if !self.described {
                let mut words = resource.split_whitespace();
                if let (Some(kind), Some(name)) = (words.next(), words.next()) {
                    self.change(
                        sign,
                        &format!("{}.{}", kind.trim_matches('"'), name.trim_matches('"')),
                    );
                }
            }
            self.described = false;
        }
    }

    fn body(&self) -> Option<LensNode> {
        if self.unchanged {
            return Some(LensNode::Text(vec![TextSpan {
                text: "No changes.".into(),
                tone: LensTone::Success,
                ..TextSpan::default()
            }]));
        }
        if self.items.is_empty() && self.totals.is_empty() {
            return None;
        }
        Some(LensNode::StatusList(vec![StatusSection {
            title: None,
            items: self.items.clone(),
        }]))
    }

    fn summary(&self) -> Vec<SummaryBadge> {
        self.totals.clone()
    }
}
