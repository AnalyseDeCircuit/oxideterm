use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use crate::metrics::ResourceTopProcess;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ProcessActionKind {
    Term,
    Kill,
    Stop,
    Cont,
    Renice { nice: i32 },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProcessCommandCapability {
    Full,
    Partial,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProcessActionCommand {
    pub command: String,
    pub capability: ProcessCommandCapability,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum ProcessFilter {
    All,
    Running,
    HighCpu,
    HighMemory,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum ProcessSort {
    Cpu,
    Memory,
    Pid,
    Command,
    User,
}

const PROCESS_HIGH_CPU_THRESHOLD: f64 = 10.0;
const PROCESS_HIGH_MEMORY_THRESHOLD: f64 = 5.0;

/// Builds the remote command for one process action while preserving platform capability semantics.
pub fn build_process_action_command(
    os_type: &str,
    pid: &str,
    action: ProcessActionKind,
) -> Result<ProcessActionCommand, String> {
    let pid = validated_pid(pid)?;
    validate_process_action(&action)?;
    match normalized_process_os(os_type) {
        ProcessOs::LinuxLike => Ok(ProcessActionCommand {
            command: build_unix_process_action_command(pid, &action, true),
            capability: ProcessCommandCapability::Full,
        }),
        ProcessOs::MacOs | ProcessOs::Bsd => Ok(ProcessActionCommand {
            command: build_unix_process_action_command(pid, &action, false),
            capability: ProcessCommandCapability::Partial,
        }),
        ProcessOs::Windows => build_windows_process_action_command(pid, &action),
        ProcessOs::Unsupported => Err(format!(
            "Process management is not supported for remote OS {os_type}."
        )),
    }
}

/// Applies process search, filter, and ordering before the GPUI layer renders the table.
pub fn visible_process_rows(
    processes: &[ResourceTopProcess],
    query: &str,
    filter: ProcessFilter,
    sort: ProcessSort,
    descending: bool,
) -> Vec<ResourceTopProcess> {
    visible_process_indices(processes, query, filter, sort, descending)
        .into_iter()
        .map(|i| processes[i].clone())
        .collect()
}

pub fn visible_process_indices(
    processes: &[ResourceTopProcess],
    query: &str,
    filter: ProcessFilter,
    sort: ProcessSort,
    descending: bool,
) -> Vec<usize> {
    let query = query.trim().to_lowercase();
    let mut rows: Vec<_> = processes
        .iter()
        .enumerate()
        .filter(|(_, process)| {
            process_matches_filter(process, filter) && matches_normalized(process, &query)
        })
        .map(|(index, _)| index)
        .collect();
    sort_rows(&mut rows, sort, descending, processes, |&i, source| {
        &source[i]
    });
    rows
}

/// Produces a stable identity signature without treating sampled metrics as row geometry.
pub fn process_row_signature(process: &ResourceTopProcess) -> u64 {
    let mut hasher = DefaultHasher::new();
    process.pid.hash(&mut hasher);
    hasher.finish()
}

/// Prefers the full command line when the sampler captured it, falling back to the short command.
pub fn process_display_command(process: &ResourceTopProcess) -> String {
    process_usable_command(process.full_command.as_deref())
        .or_else(|| process_usable_command(Some(process.command.as_str())))
        .unwrap_or(process.command.as_str())
        .to_string()
}

/// Uses the short executable name for table rows so narrow sidebars do not hide process identity.
pub fn process_display_name(process: &ResourceTopProcess) -> String {
    process_usable_command(Some(process.command.as_str()))
        .or_else(|| process_usable_command(process.full_command.as_deref()))
        .unwrap_or(process.pid.as_str())
        .to_string()
}

/// Maps platform process states to UI translation keys without making GPUI own state semantics.
pub fn process_state_label_key(state: &str) -> &'static str {
    match state.chars().next() {
        Some('R') => "sidebar.host_processes.states.running",
        Some('S') => "sidebar.host_processes.states.sleeping",
        Some('D') => "sidebar.host_processes.states.waiting",
        Some('T') | Some('t') => "sidebar.host_processes.states.stopped",
        Some('Z') => "sidebar.host_processes.states.zombie",
        Some('I') => "sidebar.host_processes.states.idle",
        _ => "sidebar.host_processes.states.unknown",
    }
}

/// SSH command runners may omit exit status; absence is treated as success for compatibility.
pub fn process_action_succeeded(exit_code: Option<i32>) -> bool {
    exit_code.unwrap_or(0) == 0
}

/// Summarizes successful remote command output without exposing a multiline terminal dump in toasts.
pub fn process_action_success_message(stdout: &str, stderr: &str) -> String {
    compact_process_command_message(stdout)
        .or_else(|| compact_process_command_message(stderr))
        .unwrap_or_else(|| "Process action completed.".to_string())
}

/// Summarizes the remote failure reason, preferring stderr because process tools report there.
pub fn process_action_failure_message(
    stdout: &str,
    stderr: &str,
    exit_code: Option<i32>,
) -> String {
    compact_process_command_message(stderr)
        .or_else(|| compact_process_command_message(stdout))
        .unwrap_or_else(|| {
            exit_code
                .map(|code| format!("Process action failed with exit code {code}."))
                .unwrap_or_else(|| "Process action failed.".to_string())
        })
}

/// Evaluates semantic process filters from the captured snapshot fields.
pub fn process_matches_filter(process: &ResourceTopProcess, filter: ProcessFilter) -> bool {
    match filter {
        ProcessFilter::All => true,
        ProcessFilter::Running => process
            .state
            .as_deref()
            .is_some_and(|state| state.starts_with('R')),
        ProcessFilter::HighCpu => process
            .cpu_percent
            .is_some_and(|value| value >= PROCESS_HIGH_CPU_THRESHOLD),
        ProcessFilter::HighMemory => process.memory_percent >= PROCESS_HIGH_MEMORY_THRESHOLD,
    }
}

/// Checks the user query against PID, user, short command, and full command.
pub fn process_matches_query(process: &ResourceTopProcess, query: &str) -> bool {
    matches_normalized(process, &query.trim().to_lowercase())
}

fn matches_normalized(process: &ResourceTopProcess, query: &str) -> bool {
    if query.is_empty() {
        return true;
    }
    process.pid.to_lowercase().contains(query)
        || process
            .user
            .as_deref()
            .is_some_and(|user| user.to_lowercase().contains(query))
        || process.command.to_lowercase().contains(query)
        || process
            .full_command
            .as_deref()
            .is_some_and(|command| command.to_lowercase().contains(query))
}

/// Orders process rows using monitor-owned semantics instead of app-local table helpers.
pub fn sort_process_rows(rows: &mut [ResourceTopProcess], sort: ProcessSort, descending: bool) {
    sort_rows(rows, sort, descending, &[], |row, _| row);
}

fn sort_rows<T>(
    rows: &mut [T],
    sort: ProcessSort,
    descending: bool,
    source: &[ResourceTopProcess],
    process: impl for<'a> Fn(&'a T, &'a [ResourceTopProcess]) -> &'a ResourceTopProcess,
) {
    // Reverse the key, not the sorted slice, so ties retain the sampler's order.
    if matches!(sort, ProcessSort::Command | ProcessSort::User) {
        let key = |row: &T| {
            let p = process(row, source);
            if sort == ProcessSort::Command {
                p.command.to_lowercase()
            } else {
                p.user.as_deref().unwrap_or("").to_lowercase()
            }
        };
        if descending {
            rows.sort_by_cached_key(|row| std::cmp::Reverse(key(row)));
        } else {
            rows.sort_by_cached_key(key);
        }
        return;
    }
    rows.sort_by(|a, b| {
        let (left, right) = (process(a, source), process(b, source));
        match sort {
            ProcessSort::Cpu => {
                compare_process_samples(left.cpu_percent, right.cpu_percent, descending)
            }
            ProcessSort::Memory => compare_process_samples(
                Some(left.memory_percent),
                Some(right.memory_percent),
                descending,
            ),
            ProcessSort::Pid => {
                let order =
                    process_pid_sort_value(&left.pid).cmp(&process_pid_sort_value(&right.pid));
                if descending { order.reverse() } else { order }
            }
            ProcessSort::Command | ProcessSort::User => unreachable!(),
        }
    });
}

fn validated_pid(pid: &str) -> Result<&str, String> {
    let pid = pid.trim();
    if pid.is_empty() || !pid.chars().all(|character| character.is_ascii_digit()) {
        return Err("PID must be a positive integer.".to_string());
    }
    if pid == "0" {
        return Err("PID 0 cannot be managed from the process table.".to_string());
    }
    Ok(pid)
}

fn validate_process_action(action: &ProcessActionKind) -> Result<(), String> {
    if let ProcessActionKind::Renice { nice } = action
        && !(-20..=19).contains(nice)
    {
        return Err("nice value must be between -20 and 19.".to_string());
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ProcessOs {
    LinuxLike,
    MacOs,
    Bsd,
    Windows,
    Unsupported,
}

fn normalized_process_os(os_type: &str) -> ProcessOs {
    match os_type {
        "Linux" | "linux" | "Windows_MinGW" | "Windows_MSYS" | "Windows_Cygwin" => {
            ProcessOs::LinuxLike
        }
        "macOS" | "macos" | "Darwin" => ProcessOs::MacOs,
        "FreeBSD" | "freebsd" | "OpenBSD" | "NetBSD" => ProcessOs::Bsd,
        "Windows" | "windows" => ProcessOs::Windows,
        _ => ProcessOs::Unsupported,
    }
}

fn build_unix_process_action_command(
    pid: &str,
    action: &ProcessActionKind,
    prefer_proc: bool,
) -> String {
    let existence_check = if prefer_proc {
        format!(
            "if [ ! -d /proc/{pid} ] && ! ps -p {pid} >/dev/null 2>&1; then echo 'Process {pid} not found'; exit 3; fi;"
        )
    } else {
        format!(
            "if ! ps -p {pid} >/dev/null 2>&1; then echo 'Process {pid} not found'; exit 3; fi;"
        )
    };
    let action_command = match action {
        ProcessActionKind::Term => format!("kill -TERM -- {pid}"),
        ProcessActionKind::Kill => format!("kill -KILL -- {pid}"),
        ProcessActionKind::Stop => format!("kill -STOP -- {pid}"),
        ProcessActionKind::Cont => format!("kill -CONT -- {pid}"),
        ProcessActionKind::Renice { nice } => format!("renice -n {nice} -p {pid}"),
    };
    let success = match action {
        ProcessActionKind::Term => format!("Sent TERM to PID {pid}"),
        ProcessActionKind::Kill => format!("Sent KILL to PID {pid}"),
        ProcessActionKind::Stop => format!("Sent STOP to PID {pid}"),
        ProcessActionKind::Cont => format!("Sent CONT to PID {pid}"),
        ProcessActionKind::Renice { nice } => format!("Set PID {pid} nice value to {nice}"),
    };
    crate::shell::posix_shell_command(&format!(
        "{existence_check} if {action_command}; then echo '{success}'; else status=$?; echo 'Process action failed' >&2; exit $status; fi"
    ))
}

fn build_windows_process_action_command(
    pid: &str,
    action: &ProcessActionKind,
) -> Result<ProcessActionCommand, String> {
    let (operation, success) = match action {
        ProcessActionKind::Term => (
            format!("Stop-Process -Id {pid} -ErrorAction Stop"),
            format!("Stopped PID {pid}"),
        ),
        ProcessActionKind::Kill => (
            format!("Stop-Process -Id {pid} -Force -ErrorAction Stop"),
            format!("Force stopped PID {pid}"),
        ),
        ProcessActionKind::Stop | ProcessActionKind::Cont | ProcessActionKind::Renice { .. } => {
            return Err("This process action is not supported on Windows OpenSSH yet.".to_string());
        }
    };
    let script = format!(
        "$ErrorActionPreference='Stop'; try {{ Get-Process -Id {pid} -ErrorAction Stop | Out-Null; {operation}; Write-Output '{success}'; exit 0 }} catch {{ Write-Error $_.Exception.Message; exit 1 }}"
    );
    Ok(ProcessActionCommand {
        command: format!(
            "powershell -NoProfile -ExecutionPolicy Bypass -Command \"{}\"",
            script.replace('"', "`\"")
        ),
        capability: ProcessCommandCapability::Partial,
    })
}

fn compare_process_samples(
    left: Option<f64>,
    right: Option<f64>,
    descending: bool,
) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    match (
        left.filter(|value| value.is_finite()),
        right.filter(|value| value.is_finite()),
    ) {
        (Some(left), Some(right)) if descending => right.total_cmp(&left),
        (Some(left), Some(right)) => left.total_cmp(&right),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

fn process_pid_sort_value(pid: &str) -> u64 {
    pid.parse::<u64>().unwrap_or(0)
}

fn compact_process_command_message(value: &str) -> Option<String> {
    let summary = value
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())?
        .chars()
        .take(180)
        .collect::<String>();
    Some(summary)
}

fn process_usable_command(value: Option<&str>) -> Option<&str> {
    let command = value?.trim();
    (!command.is_empty() && command != "..." && command != "…").then_some(command)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_samples_stay_last_without_disturbing_numeric_order() {
        for sort in [ProcessSort::Cpu, ProcessSort::Memory] {
            for descending in [false, true] {
                let mut rows = Vec::new();
                for (pid, sample) in [
                    ("80", Some(80.0)),
                    ("nan", Some(f64::NAN)),
                    ("2", Some(2.0)),
                    ("inf", Some(f64::INFINITY)),
                    ("none", None),
                ] {
                    let mut row: ResourceTopProcess = serde_json::from_value(serde_json::json!({
                        "pid": pid, "command": pid, "memoryPercent": 0.0
                    }))
                    .unwrap();
                    row.cpu_percent = sample;
                    row.memory_percent = sample.unwrap_or(f64::NEG_INFINITY);
                    rows.push(row);
                }
                sort_process_rows(&mut rows, sort, descending);
                let expected = if descending {
                    vec!["80", "2", "nan", "inf", "none"]
                } else {
                    vec!["2", "80", "nan", "inf", "none"]
                };
                assert_eq!(
                    rows.iter().map(|row| row.pid.as_str()).collect::<Vec<_>>(),
                    expected
                );
            }
        }
    }

    #[test]
    fn process_commands_preserve_platform_capabilities_and_validate_actions() {
        use ProcessActionKind::{Kill, Renice, Stop, Term};
        use ProcessCommandCapability::{Full, Partial};
        for (os, pid, action, expected) in [
            (
                "Linux",
                "123",
                Kill,
                Some((Full, vec!["/proc/123", "kill -KILL -- 123"], vec![])),
            ),
            (
                "macOS",
                "123",
                Term,
                Some((
                    Partial,
                    vec!["ps -p 123", "kill -TERM -- 123"],
                    vec!["/proc/123"],
                )),
            ),
            (
                "FreeBSD",
                "123",
                Renice { nice: 5 },
                Some((
                    Partial,
                    vec!["ps -p 123", "renice -n 5 -p 123"],
                    vec!["/proc/123"],
                )),
            ),
            (
                "Windows",
                "123",
                Term,
                Some((Partial, vec!["powershell", "Stop-Process -Id 123"], vec![])),
            ),
            ("Windows", "123", Stop, None),
            ("Linux", "abc", Term, None),
            ("Linux", "123", Renice { nice: 20 }, None),
        ] {
            let case = format!("{os}: {pid}, {action:?}");
            let result = build_process_action_command(os, pid, action);
            match expected {
                Some((capability, required, forbidden)) => {
                    let command = result.unwrap();
                    assert_eq!(command.capability, capability, "{case}");
                    for fragment in required {
                        assert!(
                            command.command.contains(fragment),
                            "{case}: missing {fragment}"
                        );
                    }
                    for fragment in forbidden {
                        assert!(
                            !command.command.contains(fragment),
                            "{case}: unexpected {fragment}"
                        );
                    }
                }
                None => assert!(result.is_err(), "{case}"),
            }
        }
    }
}
