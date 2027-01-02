// Copyright (C) 2026 OxideTerm contributors.
// SPDX-License-Identifier: GPL-3.0-only

//! Command history for navigation and search, independent of the terminal renderer.

use std::collections::BTreeMap;

use oxideterm_terminal::TerminalCommandMark;
use oxideterm_terminal_lens::{
    CommandInvocation, LensRegistry, ParsedCommand, redact_command_secrets,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutlineStatus {
    Running,
    Success,
    Failed(i32),
    Unknown,
}

impl OutlineStatus {
    pub fn priority(self) -> u8 {
        match self {
            Self::Failed(_) => 3,
            Self::Running => 2,
            Self::Success => 1,
            Self::Unknown => 0,
        }
    }

    pub fn is_failed(self) -> bool {
        matches!(self, Self::Failed(_))
    }

    pub fn is_running(self) -> bool {
        self == Self::Running
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OutlineFilter {
    #[default]
    All,
    FailedOnly,
    RunningOnly,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OutlineQuery<'a> {
    pub text: &'a str,
    pub filter: OutlineFilter,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandOutlineItem {
    pub command_id: String,
    pub display_command: String,
    pub status: OutlineStatus,
    pub exit_code: Option<i32>,
    pub duration_ms: Option<u64>,
    pub output_lines: usize,
    pub relative_line: usize,
    pub collapsed: bool,
    pub inferred: bool,
    pub can_copy_output: bool,
    pub lens_id: Option<&'static str>,
    pub started_at: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct OutlineScrollbarTick {
    pub top: f32,
    pub status: OutlineStatus,
    pub command_id: String,
    pub relative_line: usize,
    pub merged_count: usize,
}

pub struct OutlineBuildOptions<'a> {
    /// Absolute line of the first row still in scrollback.
    pub origin: usize,
    pub privacy_mode: bool,
    pub cwd: Option<&'a str>,
    pub lens_registry: Option<&'a LensRegistry>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CommandOutlineSnapshot {
    pub items: Vec<CommandOutlineItem>,
    pub total_count: usize,
    pub failed_count: usize,
    pub running_count: usize,
}

impl CommandOutlineSnapshot {
    pub fn from_marks(
        marks: &[TerminalCommandMark],
        options: &OutlineBuildOptions<'_>,
        is_collapsed: impl Fn(&str) -> bool,
    ) -> Self {
        // Match TerminalPane::mark_retained: only explicit marks can outlive their input row.
        let mut retained: Vec<_> = marks
            .iter()
            .enumerate()
            .filter(|(_, mark)| {
                !mark.stale
                    && !mark.is_bookmark()
                    && (mark.command_line >= options.origin || !mark.inferred())
                    && mark.end_line.is_none_or(|line| line >= options.origin)
            })
            .collect();
        retained.sort_unstable_by_key(|(index, mark)| (mark.start_line, *index));

        let mut snapshot = Self {
            items: Vec::with_capacity(retained.len()),
            total_count: retained.len(),
            ..Self::default()
        };
        for (_, mark) in retained {
            let status = match (mark.is_closed, mark.exit_code) {
                (false, _) => OutlineStatus::Running,
                (true, Some(0)) => OutlineStatus::Success,
                (true, Some(code)) => OutlineStatus::Failed(code),
                (true, None) => OutlineStatus::Unknown,
            };
            snapshot.failed_count += usize::from(status.is_failed());
            snapshot.running_count += usize::from(status.is_running());

            // Only the static lens ID may survive the unmasked invocation.
            let raw = mark.command.as_deref();
            let lens_id = options.lens_registry.zip(raw).and_then(|(registry, line)| {
                registry
                    .open(&CommandInvocation {
                        line,
                        typed: line,
                        cwd: options.cwd,
                    })
                    .map(|lens| lens.id())
            });
            let text = raw.or_else(|| mark.copyable_command()).unwrap_or_default();
            snapshot.items.push(CommandOutlineItem {
                command_id: mark.command_id.clone(),
                display_command: display_command(text, options.privacy_mode),
                status,
                exit_code: mark.exit_code,
                duration_ms: mark.duration_ms,
                output_lines: output_lines(mark),
                relative_line: mark.command_line.saturating_sub(options.origin),
                collapsed: is_collapsed(&mark.command_id),
                inferred: mark.inferred(),
                can_copy_output: mark.can_copy_output(),
                lens_id,
                started_at: mark.started_at,
            });
        }
        snapshot
    }

    pub fn filter_indices(&self, query: &OutlineQuery<'_>) -> Vec<usize> {
        let terms = query.text.split_ascii_whitespace();
        self.items
            .iter()
            .enumerate()
            .filter(|(_, item)| match query.filter {
                OutlineFilter::All => true,
                OutlineFilter::FailedOnly => item.status.is_failed(),
                OutlineFilter::RunningOnly => item.status.is_running(),
            })
            .filter(|(_, item)| {
                let mut exit_code = None;
                terms.clone().all(|term| {
                    contains_ignore_case(&item.display_command, term)
                        || item
                            .lens_id
                            .is_some_and(|id| contains_ignore_case(id, term))
                        || match item.status {
                            OutlineStatus::Failed(code) => exit_code
                                .get_or_insert_with(|| code.to_string())
                                .contains(term),
                            _ => false,
                        }
                })
            })
            .map(|(index, _)| index)
            .collect()
    }

    pub fn scrollbar_ticks(
        &self,
        total_lines: usize,
        track_height: f32,
        marker_height: f32,
    ) -> Vec<OutlineScrollbarTick> {
        if self.items.is_empty()
            || total_lines == 0
            || !track_height.is_finite()
            || !marker_height.is_finite()
            || track_height <= 0.0
            || marker_height <= 0.0
        {
            return Vec::new();
        }

        let last = total_lines.saturating_sub(1);
        let height = marker_height.min(track_height);
        let travel = track_height - height;
        let mut buckets = BTreeMap::new();
        for item in &self.items {
            // Match the terminal view's marker_top. Nonnegative tops sort by bit pattern.
            let clamped = item.relative_line.min(last);
            let raw_top = clamped as f32 / last.max(1) as f32 * travel;
            let top = ((raw_top / height).round() * height).min(travel);
            let (winner, count) = buckets.entry(top.to_bits()).or_insert((item, 0));
            *count += 1;
            if (item.status.priority(), item.relative_line)
                >= (winner.status.priority(), winner.relative_line)
            {
                *winner = item;
            }
        }
        // Copy only the IDs of the final representatives, not every collision.
        buckets
            .into_iter()
            .map(|(top, (item, merged_count))| OutlineScrollbarTick {
                top: f32::from_bits(top),
                status: item.status,
                command_id: item.command_id.clone(),
                relative_line: item.relative_line,
                merged_count,
            })
            .collect()
    }
}

fn output_lines(mark: &TerminalCommandMark) -> usize {
    if let (Some(start), Some(end)) = (mark.output_start, mark.output_end) {
        // The end is exclusive: column zero belongs to the next row, not the output.
        return end
            .line
            .saturating_sub(start.line)
            .saturating_add(usize::from(end > start && end.column > 0));
    }
    mark.end_line
        .map_or(0, |end| end.saturating_sub(mark.command_line))
}

fn display_command(raw: &str, privacy_mode: bool) -> String {
    let redacted = redact_command_secrets(raw);
    let mut words = redacted.split_whitespace();
    let Some(program) = words.next() else {
        return String::new();
    };
    if !privacy_mode {
        let mut display = String::with_capacity(redacted.len());
        display.push_str(program);
        for word in words {
            display.push(' ');
            display.push_str(word);
        }
        return display;
    }

    // Assignments can contain quoted spaces. Never mistake part of a value for a program.
    if program.contains('=') {
        return match ParsedCommand::parse(&redacted) {
            Some(cmd) => masked_command(cmd.program(), cmd.args().iter().map(String::as_str)),
            None => "•••".into(),
        };
    }
    masked_command(program, words)
}

fn masked_command<'a>(program: &str, mut words: impl Iterator<Item = &'a str>) -> String {
    let program = program.rsplit(['/', '\\']).next().unwrap_or_default();
    let mut display = program.to_owned();
    if let Some(arg) = words.next() {
        // A bare word can be a host, file or query. Keep a second word only for
        // subcommand-based programs, never by skipping flags and guessing their arity.
        if matches!(
            program,
            "kubectl" | "docker" | "podman" | "git" | "cargo" | "gh" | "npm" | "systemctl"
        ) && arg.starts_with(|c: char| c.is_ascii_alphabetic())
            && arg.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        {
            display.push(' ');
            display.push_str(arg);
            if words.next().is_none() {
                return display;
            }
        }
        display.push_str(" •••");
    }
    display
}

fn contains_ignore_case(value: &str, term: &str) -> bool {
    if value.is_ascii() && term.is_ascii() {
        return value
            .as_bytes()
            .windows(term.len())
            .any(|part| part.eq_ignore_ascii_case(term.as_bytes()));
    }
    // Lowercase lazily so searching Unicode output doesn't copy whole commands.
    value.char_indices().any(|(start, _)| {
        let mut chars = value[start..].chars().flat_map(char::to_lowercase);
        term.chars()
            .flat_map(char::to_lowercase)
            .all(|c| chars.next() == Some(c))
    })
}

pub fn hit_test_scrollbar_tick(
    ticks: &[OutlineScrollbarTick],
    pointer_y: f32,
    marker_height: f32,
    tolerance_px: f32,
) -> Option<usize> {
    if !pointer_y.is_finite()
        || !marker_height.is_finite()
        || !tolerance_px.is_finite()
        || marker_height <= 0.0
    {
        return None;
    }
    let half = marker_height * 0.5;
    ticks
        .iter()
        .enumerate()
        .map(|(index, tick)| (index, (tick.top + half - pointer_y).abs(), tick.status))
        .filter(|(_, distance, _)| *distance <= half + tolerance_px)
        .min_by(|(_, a, left), (_, b, right)| {
            a.total_cmp(b)
                .then_with(|| right.priority().cmp(&left.priority()))
        })
        .map(|(index, _, _)| index)
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxideterm_terminal::{
        TerminalCommandMarkClosedBy, TerminalCommandMarkConfidence as Confidence,
        TerminalCommandMarkDetectionSource, TerminalCommandPosition,
    };

    fn mark(id: &str, line: usize, command: &str, code: Option<i32>) -> TerminalCommandMark {
        TerminalCommandMark {
            command_id: id.into(),
            command: Some(command.into()),
            grid: None,
            start_line: line,
            command_line: line,
            command_line_clipped: false,
            output_start: None,
            output_end: None,
            end_line: code.map(|_| line),
            is_closed: code.is_some(),
            closed_by: code.map(|_| TerminalCommandMarkClosedBy::ShellIntegration),
            exit_code: code,
            duration_ms: None,
            detection_source: TerminalCommandMarkDetectionSource::ShellIntegration,
            submitted_by: None,
            confidence: Confidence::High,
            output_confidence: Confidence::High,
            stale: false,
            started_at: 0,
            finished_at: None,
        }
    }

    fn options() -> OutlineBuildOptions<'static> {
        OutlineBuildOptions {
            origin: 0,
            privacy_mode: false,
            cwd: None,
            lens_registry: None,
        }
    }

    #[test]
    fn retained_marks_follow_prompt_order_and_exclusive_output_ranges() {
        let registry = LensRegistry::new();
        let mut clipped = mark("clipped", 7, "ls", Some(1));
        clipped.end_line = Some(10);
        let position = |line, column| Some(TerminalCommandPosition { line, column });
        let mut first = mark("first", 13, "docker ps", Some(0));
        first.start_line = 12;
        first.output_start = position(14, 0);
        first.output_end = position(16, 2);
        first.end_line = Some(17);
        let mut second = mark("second", 12, "  ", Some(0));
        second.exit_code = None;
        second.output_start = position(13, 4);
        second.output_end = position(15, 0);
        second.end_line = Some(15);
        let mut bookmark = mark("bookmark", 18, "", Some(0));
        bookmark.command = None;
        bookmark.closed_by = Some(TerminalCommandMarkClosedBy::Manual);
        let mut stale = mark("stale", 19, "false", Some(1));
        stale.stale = true;
        let snapshot = CommandOutlineSnapshot::from_marks(
            &[
                mark("live", 20, "watch", None),
                stale,
                first,
                mark("evicted", 9, "false", Some(2)),
                bookmark,
                second,
                clipped,
            ],
            &OutlineBuildOptions {
                origin: 10,
                lens_registry: Some(&registry),
                ..options()
            },
            |id| id == "first",
        );
        assert_eq!(
            (
                snapshot.total_count,
                snapshot.failed_count,
                snapshot.running_count
            ),
            (4, 1, 1)
        );
        let rows: Vec<_> = snapshot
            .items
            .iter()
            .map(|it| {
                (
                    it.command_id.as_str(),
                    it.relative_line,
                    it.output_lines,
                    it.status,
                )
            })
            .collect();
        assert_eq!(
            rows,
            [
                ("clipped", 0, 3, OutlineStatus::Failed(1)),
                ("first", 3, 3, OutlineStatus::Success),
                ("second", 2, 2, OutlineStatus::Unknown),
                ("live", 10, 0, OutlineStatus::Running),
            ]
        );
        assert_eq!(snapshot.items[1].lens_id, Some("docker.ps"));
        assert!(snapshot.items[1].collapsed && snapshot.items[1].can_copy_output);
        assert!(!snapshot.items[0].can_copy_output);
        assert_eq!(snapshot.items[2].display_command, "");
    }

    #[test]
    fn outline_displays_redacted_echo_without_shell_integration() {
        let mut session =
            oxideterm_terminal::TerminalSession::recording_playback(80, 8, Default::default(), 100);
        session.feed_recording_output(b"$ ");
        let mut input = session
            .try_command_submission(|prompt| prompt == "$ ")
            .unwrap();
        input.observe(b"curl --token=example\r");
        session.feed_recording_output(b"curl --token=example\r\nok\r\n$ ");
        let (_, mark) = session
            .try_observe_command(
                &mut Some(input),
                None,
                0,
                || "curl".into(),
                |before, after, _| before == after,
            )
            .unwrap();
        let snapshot = CommandOutlineSnapshot::from_marks(&[mark.unwrap()], &options(), |_| false);
        assert_eq!(snapshot.items[0].display_command, "curl --token=••••");
    }

    #[test]
    fn display_redacts_credentials_and_privacy_keeps_only_command_structure() {
        let registry = LensRegistry::new();
        let marks = [
            mark(
                "auth",
                0,
                "  API_KEY=alpha\tcurl --password 'two words' --token=beta\n  -H 'Authorization: Bearer gamma'  ",
                Some(0),
            ),
            mark("pods", 1, "kubectl get pods --token delta -n staging", None),
            mark("remote", 2, "ssh production", None),
            mark(
                "url",
                3,
                "curl https://dev:pa%40ss:word@[::1]:8443/private?token=beta",
                None,
            ),
            mark("db", 4, "psql -c 'SELECT name FROM users'", None),
            mark("list", 5, "DOCKER_HOST=tcp://internal docker ps -a", None),
            mark("usage", 6, "kubectl top pods", None),
            mark(
                "basic",
                7,
                "curl --user=\"dev:two words\" -suops:other https://host:443/a@b",
                None,
            ),
            mark("push", 8, "git push -u origin main", None),
        ];
        let mut opts = OutlineBuildOptions {
            lens_registry: Some(&registry),
            ..options()
        };
        let normal = CommandOutlineSnapshot::from_marks(&marks, &opts, |_| false);
        assert_eq!(
            normal.items[0].display_command,
            "API_KEY=•••• curl --password •••• --token=•••• -H 'Authorization: Bearer ••••'"
        );
        assert_eq!(
            normal.items[3].display_command,
            "curl https://dev:••••@[::1]:8443/private?token=••••"
        );
        assert_eq!(
            normal.items[7].display_command,
            "curl --user=•••• -su•••• https://host:443/a@b"
        );
        assert_eq!(normal.items[8].display_command, "git push -u origin main");
        opts.privacy_mode = true;
        let private = CommandOutlineSnapshot::from_marks(&marks[1..], &opts, |_| false);
        let labels: Vec<_> = private
            .items
            .iter()
            .map(|it| it.display_command.as_str())
            .collect();
        assert_eq!(
            labels,
            [
                "kubectl get •••",
                "ssh •••",
                "curl •••",
                "psql •••",
                "docker ps •••",
                "kubectl top •••",
                "curl •••",
                "git push •••",
            ]
        );
        assert_eq!(private.items[0].lens_id, Some("k8s.get"));
        assert_eq!(private.items[4].lens_id, Some("docker.ps"));
        // The top lens needs the resource type that privacy mode removed.
        assert_eq!(private.items[5].lens_id, Some("k8s.top"));
    }

    #[test]
    fn filters_intersect_terms_across_display_lens_and_failed_exit_code() {
        let registry = LensRegistry::new();
        let snapshot = CommandOutlineSnapshot::from_marks(
            &[
                mark("ok", 0, "kubectl get pods", Some(0)),
                mark("failed", 1, "kubectl get pods", Some(42)),
                mark("live", 2, "kubectl get pods", None),
                mark("other", 3, "kubectl get nodes", Some(42)),
            ],
            &OutlineBuildOptions {
                lens_registry: Some(&registry),
                ..options()
            },
            |_| false,
        );
        let find = |text, filter| snapshot.filter_indices(&OutlineQuery { text, filter });
        assert_eq!(find("PoDs\tK8S 42", OutlineFilter::All), [1]);
        assert_eq!(find("K8s", OutlineFilter::FailedOnly), [1, 3]);
        assert_eq!(find("PODS", OutlineFilter::RunningOnly), [2]);
        assert!(find("pods 0", OutlineFilter::All).is_empty());
    }

    #[test]
    fn pixel_buckets_keep_the_latest_highest_priority_command() {
        let snapshot = CommandOutlineSnapshot::from_marks(
            &[
                mark("ok", 0, "ls", Some(0)),
                mark("live", 1, "ls", None),
                mark("error", 2, "ls", Some(1)),
                mark("newer", 3, "ls", Some(2)),
                mark("later", 4, "ls", None),
                mark("success", 46, "ls", Some(0)),
                mark("running", 47, "ls", None),
                mark("beyond", 120, "ls", Some(0)),
            ],
            &options(),
            |_| false,
        );
        let ticks = snapshot.scrollbar_ticks(101, 22.0, 2.0);
        let positions: Vec<_> = ticks
            .iter()
            .map(|t| {
                (
                    t.top,
                    t.command_id.as_str(),
                    t.relative_line,
                    t.status,
                    t.merged_count,
                )
            })
            .collect();
        assert_eq!(
            positions,
            [
                (0.0, "newer", 3, OutlineStatus::Failed(2), 5),
                (10.0, "running", 47, OutlineStatus::Running, 2),
                (20.0, "beyond", 120, OutlineStatus::Success, 1),
            ]
        );
        for (lines, track, height) in [
            (0, 22.0, 2.0),
            (101, 0.0, 2.0),
            (101, 22.0, -1.0),
            (101, f32::NAN, 2.0),
            (101, 22.0, f32::INFINITY),
        ] {
            assert!(snapshot.scrollbar_ticks(lines, track, height).is_empty());
        }
    }

    #[test]
    fn hit_testing_prefers_distance_then_priority_within_tolerance() {
        let ticks = [
            OutlineScrollbarTick {
                top: 4.0,
                status: OutlineStatus::Success,
                command_id: "ok".into(),
                relative_line: 10,
                merged_count: 1,
            },
            OutlineScrollbarTick {
                top: 8.0,
                status: OutlineStatus::Failed(2),
                command_id: "error".into(),
                relative_line: 20,
                merged_count: 1,
            },
        ];
        let hit = |y| hit_test_scrollbar_tick(&ticks, y, 2.0, 2.0);
        assert_eq!(hit(6.5), Some(0));
        assert_eq!(hit(7.0), Some(1));
        assert_eq!(hit(12.0), Some(1));
        assert_eq!(hit(12.1), None);
        assert_eq!(hit(f32::NAN), None);
    }
}
