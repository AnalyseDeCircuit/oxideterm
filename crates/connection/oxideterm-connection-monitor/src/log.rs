use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use serde::{Deserialize, Serialize};

use crate::shell::{posix_shell_command, shell_quote, windows_encoded_command};

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResourceLogEntry {
    pub timestamp: String,
    pub level: String,
    pub source: String,
    pub unit: String,
    pub message: String,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LogCommandCapability {
    #[default]
    Unknown,
    Full,
    Partial,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LogPreset {
    #[default]
    All,
    Errors,
    Auth,
    Kernel,
    System,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResourceLogStatus {
    #[default]
    Unknown,
    Available {
        capability: LogCommandCapability,
        platform: String,
    },
    Unavailable,
    Error {
        message: String,
    },
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResourceLogSnapshot {
    pub status: ResourceLogStatus,
    pub entries: Vec<ResourceLogEntry>,
    #[serde(default)]
    pub truncated: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LogCaptureCommand {
    pub command: String,
    pub capability: LogCommandCapability,
}

const LOG_UNAVAILABLE_MARKER: &str = "__OXIDE_LOG_UNAVAILABLE__";
const LOG_ERROR_MARKER: &str = "__OXIDE_LOG_ERROR__";
const LOG_CAPABILITY_MARKER: &str = "__OXIDE_LOG_CAPABILITY__";

pub fn build_log_snapshot_command(
    os_type: &str,
    preset: LogPreset,
    limit: usize,
) -> Result<LogCaptureCommand, String> {
    let limit = sanitize_log_limit(limit);
    let (command, capability) = match normalized_log_os(os_type) {
        LogOs::Linux => (
            build_linux_log_snapshot_command(preset, limit),
            LogCommandCapability::Full,
        ),
        LogOs::Mac => (
            build_macos_log_snapshot_command(preset, limit),
            LogCommandCapability::Partial,
        ),
        LogOs::Bsd => (
            build_bsd_log_snapshot_command(preset, limit),
            LogCommandCapability::Partial,
        ),
        LogOs::Windows => (
            build_windows_log_snapshot_command(preset, limit),
            LogCommandCapability::Partial,
        ),
        LogOs::Unsupported => {
            return Err(format!(
                "Host logs are not supported for remote OS {os_type}."
            ));
        }
    };
    Ok(LogCaptureCommand {
        command,
        capability,
    })
}

pub fn build_log_follow_command(
    os_type: &str,
    preset: LogPreset,
) -> Result<LogCaptureCommand, String> {
    let (command, capability) = match normalized_log_os(os_type) {
        LogOs::Linux => (
            build_linux_log_follow_command(preset),
            LogCommandCapability::Full,
        ),
        LogOs::Mac => (
            build_macos_log_follow_command(preset),
            LogCommandCapability::Partial,
        ),
        LogOs::Bsd => (
            build_bsd_log_follow_command(preset),
            LogCommandCapability::Partial,
        ),
        LogOs::Windows => (
            build_windows_log_follow_command(preset),
            LogCommandCapability::Partial,
        ),
        LogOs::Unsupported => {
            return Err(format!(
                "Host log following is not supported for remote OS {os_type}."
            ));
        }
    };
    Ok(LogCaptureCommand {
        command,
        capability,
    })
}

pub fn parse_log_snapshot(output: &str) -> ResourceLogSnapshot {
    let Some(section) = extract_section(output, "HOST_LOGS") else {
        return parse_loose_log_snapshot(output);
    };

    let mut truncated = false;
    let mut entries = Vec::new();
    let mut capability = LogCommandCapability::Unknown;
    let mut platform = "unknown".to_string();
    for line in section
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
    {
        if line == "__OXIDE_LOG_TRUNCATED__" {
            truncated = true;
            continue;
        }
        if line == LOG_UNAVAILABLE_MARKER {
            return ResourceLogSnapshot {
                status: ResourceLogStatus::Unavailable,
                truncated,
                entries: Vec::new(),
            };
        }
        if let Some(status) = line.strip_prefix("MACOS_LOG_EXIT\t") {
            if status != "0" {
                return ResourceLogSnapshot {
                    status: ResourceLogStatus::Error {
                        message: "macOS log query failed.".into(),
                    },
                    truncated,
                    entries: Vec::new(),
                };
            }
            continue;
        }
        if let Some(message) = line.strip_prefix(LOG_ERROR_MARKER) {
            return ResourceLogSnapshot {
                status: ResourceLogStatus::Error {
                    message: clean_marker_message(message, "Host log command failed."),
                },
                truncated,
                entries: Vec::new(),
            };
        }
        if let Some((next_capability, next_platform)) = parse_log_capability_line(line) {
            capability = next_capability;
            platform = next_platform;
            continue;
        }
        if let Some(entry) = parse_macos_log_line(line)
            .or_else(|| parse_log_json_line(line))
            .or_else(|| parse_log_row_line(line))
        {
            entries.push(entry);
        }
    }

    ResourceLogSnapshot {
        status: ResourceLogStatus::Available {
            capability,
            platform,
        },
        entries,
        truncated,
    }
}

pub fn visible_log_rows(
    entries: &[ResourceLogEntry],
    query: &str,
    preset: LogPreset,
) -> Vec<ResourceLogEntry> {
    visible_log_indices(entries, query, preset)
        .into_iter()
        .map(|i| entries[i].clone())
        .collect()
}

pub fn visible_log_indices(
    entries: &[ResourceLogEntry],
    query: &str,
    preset: LogPreset,
) -> Vec<usize> {
    let mut query = crate::InventoryQuery::new(query);
    entries
        .iter()
        .enumerate()
        .filter(|(_, entry)| log_entry_matches_preset(entry, preset))
        .filter(|(_, entry)| query.text.is_empty() || log_entry_matches_query(entry, &mut query))
        .map(|(i, _)| i)
        .collect()
}

/// Produces a stable log-entry identity without treating presentation metadata as row geometry.
pub fn log_row_signature(entry: &ResourceLogEntry) -> u64 {
    let mut hasher = DefaultHasher::new();
    entry.timestamp.hash(&mut hasher);
    entry.source.hash(&mut hasher);
    entry.unit.hash(&mut hasher);
    entry.message.hash(&mut hasher);
    hasher.finish()
}

pub fn log_level_label_key(level: &str) -> &'static str {
    match normalized_log_level(level).as_str() {
        "error" => "sidebar.host_logs.levels.error",
        "warning" => "sidebar.host_logs.levels.warning",
        "info" => "sidebar.host_logs.levels.info",
        "debug" => "sidebar.host_logs.levels.debug",
        _ => "sidebar.host_logs.levels.unknown",
    }
}

pub fn log_preset_label_key(preset: LogPreset) -> &'static str {
    match preset {
        LogPreset::All => "sidebar.host_logs.presets.all",
        LogPreset::Errors => "sidebar.host_logs.presets.errors",
        LogPreset::Auth => "sidebar.host_logs.presets.auth",
        LogPreset::Kernel => "sidebar.host_logs.presets.kernel",
        LogPreset::System => "sidebar.host_logs.presets.system",
    }
}

// File presets and macOS log show keep the most recent matching records.
// Evict whole entries, not bytes from the front of a JSON object.
const LOG_TAIL: &str = concat!(
    "BEGIN { first=0 } ",
    crate::bounded::status!(),
    r#"/^__OXIDE_LOG_TRUNCATED__$/ { cut=1; next } "#,
    r#"!NF { next } length>16384 { cut=1; next } "#,
    r#"{ while (first<last && last-first>=limit) { used-=length(rows[first])+2; delete rows[first++] } "#,
    r#"while (first<last && used+length+2>kb*1024) { used-=length(rows[first])+2; delete rows[first++]; cut=1 } "#,
    r#"rows[last++]=$0; used+=length+2 } "#,
    r#"END { for (i=first+0;i<last;i++) print rows[i]; finish("LOG") }"#,
);

fn file_log_capture(candidates: &str, filter: &str, limit: usize) -> String {
    const FILE_ROWS: &str = concat!(
        // Only the final record comes from the runner, not the log file.
        r#"/^__OXIDE_RC__\t/ { status=substr($0,1,540); next } "#,
        r#"NF && (filter=="" || tolower($0) ~ filter) { if (length>16384) { cut=1; next } "#,
        r#"gsub(/\t/," "); print "ROW\t\tinfo\t" src "\t\t" $0 } "#,
        r#"END { print status; if (cut) print "__OXIDE_LOG_TRUNCATED__" }"#,
    );
    format!(
        "found=0; for file in {candidates}; do if [ -r \"$file\" ]; then found=1; fi; done; \
         if [ \"$found\" = 1 ]; then for file in {candidates}; do [ -r \"$file\" ] || continue; \
         oxide_run tail -n {limit} \"$file\" | LC_ALL=C awk -v src=\"$file\" -v filter='{filter}' '{FILE_ROWS}'; \
         done | LC_ALL=C awk -v kb=190 -v limit={limit} '{LOG_TAIL}'; \
         else echo '__OXIDE_LOG_UNAVAILABLE__'; fi"
    )
}

fn build_linux_log_snapshot_command(preset: LogPreset, limit: usize) -> String {
    let journal_args = linux_journalctl_preset_args(preset);
    let files = file_log_capture(
        &linux_log_file_candidates(preset).join(" "),
        linux_log_grep_filter(preset),
        limit,
    );
    const JOURNAL_ROWS: &str = concat!(
        crate::bounded::rows!(),
        r#"length>16384 { cut=1; next } NF && !full { emit("JSON\t" $0) } END { finish("LOG") }"#,
    );
    posix_shell_command(&format!(
        concat!(
            "echo '===HOST_LOGS==='; {runner}",
            "if command -v journalctl >/dev/null 2>&1; then ",
            "echo '__OXIDE_LOG_CAPABILITY__\tfull\tlinux_systemd'; ",
            // Field selection requires systemd 236; older hosts keep their existing log support.
            "oxide_log_fields=''; ",
            "if journalctl --help 2>/dev/null | grep -q -- '--output-fields'; then ",
            "oxide_log_fields='--output-fields=MESSAGE,PRIORITY,SYSLOG_IDENTIFIER,_COMM,_TRANSPORT,_SYSTEMD_UNIT,UNIT,__REALTIME_TIMESTAMP,_SOURCE_REALTIME_TIMESTAMP,__MONOTONIC_TIMESTAMP'; fi; ",
            "oxide_run journalctl {journal_args} -n {limit} --no-pager -o json $oxide_log_fields | LC_ALL=C awk -v kb=190 '{rows}'; ",
            "else echo '__OXIDE_LOG_CAPABILITY__\tpartial\tlinux_files'; {files}; fi; ",
            "echo '===HOST_LOGS_END==='"
        ),
        runner = crate::bounded::runner!(),
        journal_args = journal_args,
        limit = limit,
        rows = JOURNAL_ROWS,
        files = files,
    ))
}

fn build_linux_log_follow_command(preset: LogPreset) -> String {
    let journal_args = linux_journalctl_preset_args(preset);
    let file_candidates = linux_log_file_candidates(preset).join(" ");
    posix_shell_command(&format!(
        "if command -v journalctl >/dev/null 2>&1; then journalctl {journal_args} -f --no-pager; else tail -f {file_candidates}; fi"
    ))
}

fn build_macos_log_snapshot_command(preset: LogPreset, limit: usize) -> String {
    let predicate = macos_log_predicate(preset);
    let runner = crate::bounded::runner!();
    posix_shell_command(&format!(
        "echo '===HOST_LOGS==='; {runner}if [ -x /usr/bin/log ]; then \
         echo '__OXIDE_LOG_CAPABILITY__\tpartial\tmacos_log'; \
         oxide_run /usr/bin/log show --last 1h --style ndjson {predicate} | \
         LC_ALL=C awk -v kb=190 -v limit={limit} '{LOG_TAIL}'; \
         else echo '__OXIDE_LOG_UNAVAILABLE__'; fi; echo '===HOST_LOGS_END==='"
    ))
}

fn build_macos_log_follow_command(preset: LogPreset) -> String {
    let predicate = macos_log_predicate(preset);
    format!("log stream --style compact {predicate}")
}

fn build_bsd_log_snapshot_command(preset: LogPreset, limit: usize) -> String {
    let runner = crate::bounded::runner!();
    let files = file_log_capture("/var/log/messages", bsd_log_grep_filter(preset), limit);
    posix_shell_command(&format!(
        "echo '===HOST_LOGS==='; {runner}echo '__OXIDE_LOG_CAPABILITY__\tpartial\tbsd_messages'; \
         {files}; echo '===HOST_LOGS_END==='"
    ))
}

fn build_bsd_log_follow_command(preset: LogPreset) -> String {
    let grep_filter = bsd_log_grep_filter(preset);
    if grep_filter.is_empty() {
        "tail -f /var/log/messages".to_string()
    } else {
        format!(
            "tail -f /var/log/messages | grep --line-buffered -E -i {}",
            shell_quote(grep_filter)
        )
    }
}

fn build_windows_log_snapshot_command(preset: LogPreset, limit: usize) -> String {
    let script = windows_log_script(preset, limit, false);
    format!("powershell -NoProfile -ExecutionPolicy Bypass -Command \"{script}\"")
}

fn build_windows_log_follow_command(preset: LogPreset) -> String {
    // The follow line is typed into a terminal, so it must survive whatever
    // shell the user runs locally.
    windows_encoded_command(&windows_log_script(preset, 100, true))
}

fn windows_log_script(preset: LogPreset, limit: usize, follow: bool) -> String {
    let log_name = match preset {
        LogPreset::Auth => "Security",
        _ => "System",
    };
    let level_filter = if matches!(preset, LogPreset::Errors) {
        "|Where-Object{$_.LevelDisplayName -match 'Error|Critical'}"
    } else if matches!(preset, LogPreset::Kernel) {
        "|Where-Object{$_.ProviderName -match 'Kernel'}"
    } else {
        ""
    };
    let emit = format!(
        concat!(
            "$events=Get-WinEvent -LogName '{log_name}' -MaxEvents {limit} -ErrorAction Stop{level_filter};",
            "$events|Sort-Object TimeCreated|ForEach-Object{{",
            "$msg=([string]$_.Message -replace '[\\r\\n\\t]+',' ');",
            "$level=if($_.LevelDisplayName){{[string]$_.LevelDisplayName}}else{{'Info'}};",
            "$provider=if($_.ProviderName){{[string]$_.ProviderName}}else{{'{log_name}'}};",
            "{write} ('ROW'+[char]9+$_.TimeCreated.ToString('s')+[char]9+$level+[char]9+$provider+[char]9+'{log_name}'+[char]9+$msg)",
            "}};"
        ),
        log_name = log_name,
        limit = limit,
        level_filter = level_filter,
        write = if follow {
            "Write-Output"
        } else {
            "Write-OxideRow"
        },
    );
    let body = if follow {
        format!(
            "while($true){{try{{{emit}}}catch{{Write-Output ('__OXIDE_LOG_ERROR__'+[char]9+$_.Exception.Message)}};Start-Sleep -Seconds 2}}"
        )
    } else {
        format!(
            "{}try{{{emit}}}catch{{Write-Output ('__OXIDE_LOG_ERROR__'+[char]9+$_.Exception.Message)}};",
            crate::bounded::windows_rows!("LOG", "190"),
        )
    };
    format!(
        // PowerShell 5.1 writes redirected output in the console OEM code page
        // (936 on Chinese Windows), but the capture decodes UTF-8. Force UTF-8
        // before any event text reaches stdout or the follow terminal.
        "[Console]::OutputEncoding=[System.Text.Encoding]::UTF8;$OutputEncoding=[System.Text.Encoding]::UTF8;Write-Output '===HOST_LOGS===';Write-Output ('__OXIDE_LOG_CAPABILITY__'+[char]9+'partial'+[char]9+'windows_powershell');{body}Write-Output '===HOST_LOGS_END===';"
    )
}

fn parse_loose_log_snapshot(output: &str) -> ResourceLogSnapshot {
    let entries = output
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| ResourceLogEntry {
            timestamp: String::new(),
            level: infer_log_level(line),
            source: String::new(),
            unit: String::new(),
            message: line.trim().to_string(),
        })
        .collect();
    ResourceLogSnapshot {
        status: ResourceLogStatus::Available {
            capability: LogCommandCapability::Unknown,
            platform: "plain_text".to_string(),
        },
        entries,
        truncated: false,
    }
}

fn parse_log_capability_line(line: &str) -> Option<(LogCommandCapability, String)> {
    let payload = line.strip_prefix(LOG_CAPABILITY_MARKER)?;
    let parts = payload
        .trim_start_matches('\t')
        .split('\t')
        .collect::<Vec<_>>();
    let capability = match parts.first().copied().unwrap_or("unknown") {
        "full" => LogCommandCapability::Full,
        "partial" => LogCommandCapability::Partial,
        _ => LogCommandCapability::Unknown,
    };
    Some((
        capability,
        parts
            .get(1)
            .copied()
            .unwrap_or("unknown")
            .trim()
            .to_string(),
    ))
}

fn parse_log_json_line(line: &str) -> Option<ResourceLogEntry> {
    let json = line.strip_prefix("JSON\t").unwrap_or(line);
    let value: serde_json::Value = serde_json::from_str(json).ok()?;
    let message = json_string(&value, "MESSAGE")?;
    let level = value
        .get("PRIORITY")
        .and_then(journal_priority_value)
        .as_deref()
        .map(journal_priority_label)
        .unwrap_or_else(|| infer_log_level(&message));
    let source = json_string(&value, "SYSLOG_IDENTIFIER")
        .or_else(|| json_string(&value, "_COMM"))
        .or_else(|| json_string(&value, "_TRANSPORT"))
        .unwrap_or_default();
    let unit = json_string(&value, "_SYSTEMD_UNIT")
        .or_else(|| json_string(&value, "UNIT"))
        .unwrap_or_default();
    let timestamp = json_string(&value, "__REALTIME_TIMESTAMP")
        .or_else(|| json_string(&value, "_SOURCE_REALTIME_TIMESTAMP"))
        .or_else(|| json_string(&value, "__MONOTONIC_TIMESTAMP"))
        .unwrap_or_default();
    Some(ResourceLogEntry {
        timestamp,
        level,
        source,
        unit,
        message,
    })
}

fn parse_macos_log_line(line: &str) -> Option<ResourceLogEntry> {
    let value: serde_json::Value = serde_json::from_str(line).ok()?;
    let message = value.get("eventMessage")?.as_str()?.to_string();
    let process = value
        .get("processImagePath")
        .and_then(|v| v.as_str())
        .and_then(|path| path.rsplit('/').next())
        .unwrap_or_default();
    let source = match value.get("processID").and_then(|v| v.as_u64()) {
        Some(pid) => format!("{process}[{pid}]"),
        None => process.to_string(),
    };
    let level = match value
        .get("messageType")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
    {
        "Error" | "Fault" => "error",
        "Info" | "Default" => "info",
        "Debug" => "debug",
        _ => "unknown",
    };
    Some(ResourceLogEntry {
        timestamp: value
            .get("timestamp")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .into(),
        level: level.into(),
        source,
        unit: value
            .get("subsystem")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .into(),
        message,
    })
}

fn journal_priority_value(value: &serde_json::Value) -> Option<String> {
    value
        .as_str()
        .map(ToString::to_string)
        .or_else(|| value.as_u64().map(|priority| priority.to_string()))
}

fn parse_log_row_line(line: &str) -> Option<ResourceLogEntry> {
    let payload = line.strip_prefix("ROW\t")?;
    let parts = payload.splitn(5, '\t').collect::<Vec<_>>();
    if parts.len() < 5 {
        return None;
    }
    Some(ResourceLogEntry {
        timestamp: clean_log_field(parts[0]),
        level: normalize_log_level_or_infer(parts[1], parts[4]),
        source: clean_log_field(parts[2]),
        unit: clean_log_field(parts[3]),
        message: clean_log_field(parts[4]),
    })
}

fn json_string(value: &serde_json::Value, key: &str) -> Option<String> {
    value
        .get(key)
        .and_then(|field| field.as_str())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToString::to_string)
}

fn journal_priority_label(priority: &str) -> String {
    match priority.trim() {
        "0" | "1" | "2" | "3" => "error".to_string(),
        "4" => "warning".to_string(),
        "7" => "debug".to_string(),
        _ => "info".to_string(),
    }
}

fn infer_log_level(message: &str) -> String {
    let lower = message.to_lowercase();
    if lower.contains("panic")
        || lower.contains("critical")
        || lower.contains("error")
        || lower.contains("failed")
        || lower.contains("failure")
    {
        "error".to_string()
    } else if lower.contains("warn") {
        "warning".to_string()
    } else if lower.contains("debug") {
        "debug".to_string()
    } else {
        "info".to_string()
    }
}

fn normalize_log_level_or_infer(level: &str, message: &str) -> String {
    let normalized = normalized_log_level(level);
    if normalized == "unknown" {
        infer_log_level(message)
    } else if normalized == "info" {
        let inferred = infer_log_level(message);
        if inferred == "info" {
            normalized
        } else {
            inferred
        }
    } else {
        normalized
    }
}

fn normalized_log_level(level: &str) -> String {
    match level.trim().to_lowercase().as_str() {
        "0" | "1" | "2" | "3" | "err" | "error" | "critical" | "crit" => "error".to_string(),
        "4" | "warn" | "warning" => "warning".to_string(),
        "7" | "debug" => "debug".to_string(),
        "5" | "6" | "info" | "notice" | "information" | "informational" => "info".to_string(),
        _ => "unknown".to_string(),
    }
}

fn log_entry_matches_query(entry: &ResourceLogEntry, query: &mut crate::InventoryQuery) -> bool {
    query.matches(&entry.timestamp)
        || query.matches(&entry.level)
        || query.matches(&entry.source)
        || query.matches(&entry.unit)
        || query.matches(&entry.message)
}

fn log_entry_matches_preset(entry: &ResourceLogEntry, preset: LogPreset) -> bool {
    match preset {
        LogPreset::All => true,
        LogPreset::Errors => {
            normalized_log_level(&entry.level) == "error"
                || infer_log_level(&entry.message) == "error"
        }
        LogPreset::Auth => {
            let haystack = format!(
                "{} {} {}",
                entry.source.to_lowercase(),
                entry.unit.to_lowercase(),
                entry.message.to_lowercase()
            );
            haystack.contains("ssh")
                || haystack.contains("auth")
                || haystack.contains("sudo")
                || haystack.contains("login")
        }
        LogPreset::Kernel => {
            let haystack = format!(
                "{} {} {}",
                entry.source.to_lowercase(),
                entry.unit.to_lowercase(),
                entry.message.to_lowercase()
            );
            haystack.contains("kernel") || haystack.contains("kern")
        }
        LogPreset::System => true,
    }
}

fn linux_journalctl_preset_args(preset: LogPreset) -> &'static str {
    match preset {
        LogPreset::All | LogPreset::System => "",
        LogPreset::Errors => "-p err..alert",
        LogPreset::Auth => "-u ssh -u sshd -u systemd-logind",
        LogPreset::Kernel => "-k",
    }
}

fn linux_log_file_candidates(preset: LogPreset) -> Vec<&'static str> {
    match preset {
        LogPreset::Auth => vec!["/var/log/auth.log", "/var/log/secure", "/var/log/messages"],
        LogPreset::Kernel => vec!["/var/log/kern.log", "/var/log/messages", "/var/log/syslog"],
        _ => vec![
            "/var/log/syslog",
            "/var/log/messages",
            "/var/log/auth.log",
            "/var/log/kern.log",
        ],
    }
}

fn linux_log_grep_filter(preset: LogPreset) -> &'static str {
    match preset {
        LogPreset::Errors => "error|failed|failure|critical|panic",
        LogPreset::Auth => "ssh|sshd|auth|sudo|login",
        LogPreset::Kernel => "kernel|kern",
        LogPreset::All | LogPreset::System => "",
    }
}

fn macos_log_predicate(preset: LogPreset) -> String {
    match preset {
        LogPreset::All | LogPreset::System => String::new(),
        LogPreset::Errors => "--predicate 'eventType == logEvent AND (messageType == error OR messageType == fault)'".to_string(),
        LogPreset::Auth => "--predicate 'process == \"sshd\" OR eventMessage CONTAINS \"auth\" OR eventMessage CONTAINS \"login\"'".to_string(),
        LogPreset::Kernel => "--predicate 'sender CONTAINS \"kernel\" OR process == \"kernel\"'".to_string(),
    }
}

fn bsd_log_grep_filter(preset: LogPreset) -> &'static str {
    match preset {
        LogPreset::Errors => "error|failed|failure|critical|panic",
        LogPreset::Auth => "ssh|sshd|auth|sudo|login",
        LogPreset::Kernel => "kernel|kern",
        LogPreset::All | LogPreset::System => "",
    }
}

fn clean_marker_message(message: &str, fallback: &str) -> String {
    let trimmed = message.trim_start_matches('\t').trim();
    if trimmed.is_empty() {
        fallback.to_string()
    } else {
        trimmed.to_string()
    }
}

fn clean_log_field(value: &str) -> String {
    value
        .replace(['\r', '\n', '\t'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn sanitize_log_limit(limit: usize) -> usize {
    limit.clamp(50, 500)
}

fn normalized_log_os(os_type: &str) -> LogOs {
    match os_type {
        "Linux" | "linux" | "Windows_MinGW" | "Windows_MSYS" | "Windows_Cygwin" => LogOs::Linux,
        "macOS" | "macos" | "Darwin" => LogOs::Mac,
        "FreeBSD" | "freebsd" | "OpenBSD" | "NetBSD" => LogOs::Bsd,
        "Windows" | "windows" => LogOs::Windows,
        _ => LogOs::Unsupported,
    }
}

fn extract_section<'a>(output: &'a str, name: &str) -> Option<&'a str> {
    let start = format!("==={name}===");
    let end = format!("==={name}_END===");
    let after_start = output.split_once(&start)?.1;
    Some(
        after_start
            .split_once(&end)
            .map_or(after_start, |(section, _)| section),
    )
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum LogOs {
    Linux,
    Mac,
    Bsd,
    Windows,
    Unsupported,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_structured_logs_preserve_event_fields_and_producer_failure() {
        let raw = concat!(
            "===HOST_LOGS===\n__OXIDE_LOG_CAPABILITY__\tpartial\tmacos_log\n",
            "{\"timestamp\":\"2026-11-07 12:00:00+0800\",\"messageType\":\"Fault\",\"processImagePath\":\"/usr/sbin/example\",\"processID\":42,\"subsystem\":\"com.example.io\",\"eventMessage\":\"failure\\nwith\\ttabs\"}\n",
            "MACOS_LOG_EXIT\t0\n===HOST_LOGS_END==="
        );
        let snapshot = parse_log_snapshot(raw);
        assert_eq!(
            snapshot.entries,
            vec![ResourceLogEntry {
                timestamp: "2026-11-07 12:00:00+0800".into(),
                level: "error".into(),
                source: "example[42]".into(),
                unit: "com.example.io".into(),
                message: "failure\nwith\ttabs".into(),
            }]
        );
        assert_eq!(
            parse_log_snapshot(&raw.replace("MACOS_LOG_EXIT\t0", "MACOS_LOG_EXIT\t1")).status,
            ResourceLogStatus::Error {
                message: "macOS log query failed.".into()
            }
        );
    }

    #[test]
    fn parses_platform_logs_and_selects_matching_records() {
        let fields = |entry: &ResourceLogEntry| {
            [
                entry.timestamp.clone(),
                entry.level.clone(),
                entry.source.clone(),
                entry.unit.clone(),
                entry.message.clone(),
            ]
        };
        for (platform, capability, output, expected, searches) in [
            (
                "linux_systemd",
                LogCommandCapability::Full,
                concat!(
                    "===HOST_LOGS===\n",
                    "__OXIDE_LOG_CAPABILITY__\tfull\tlinux_systemd\n",
                    "JSON\t{\"__REALTIME_TIMESTAMP\":\"1713940000000000\",\"PRIORITY\":\"3\",\"SYSLOG_IDENTIFIER\":\"sshd\",\"_SYSTEMD_UNIT\":\"ssh.service\",\"MESSAGE\":\"Failed password for root\"}\n",
                    "JSON\t{\"PRIORITY\":6,\"_COMM\":\"kernel\",\"MESSAGE\":\"boot complete\"}\n",
                    "===HOST_LOGS_END===\n"
                ),
                vec![
                    [
                        "1713940000000000",
                        "error",
                        "sshd",
                        "ssh.service",
                        "Failed password for root",
                    ],
                    ["", "info", "kernel", "", "boot complete"],
                ],
                vec![],
            ),
            (
                "linux_files",
                LogCommandCapability::Partial,
                concat!(
                    "===HOST_LOGS===\n",
                    "__OXIDE_LOG_CAPABILITY__\tpartial\tlinux_files\n",
                    "ROW\t\tinfo\t/var/log/syslog\t\tApr 24 host sshd[1]: Accepted publickey\n",
                    "ROW\t\tinfo\t/var/log/syslog\t\tApr 24 host kernel: disk error\n",
                    "===HOST_LOGS_END===\n"
                ),
                vec![
                    [
                        "",
                        "info",
                        "/var/log/syslog",
                        "",
                        "Apr 24 host sshd[1]: Accepted publickey",
                    ],
                    [
                        "",
                        "error",
                        "/var/log/syslog",
                        "",
                        "Apr 24 host kernel: disk error",
                    ],
                ],
                vec![
                    ("", LogPreset::Auth, vec![0]),
                    ("disk", LogPreset::Errors, vec![1]),
                ],
            ),
            (
                "macos_log",
                LogCommandCapability::Partial,
                concat!(
                    "===HOST_LOGS===\n",
                    "__OXIDE_LOG_CAPABILITY__\tpartial\tmacos_log\n",
                    "ROW\t\tinfo\tmacos_log\t\t2026-04-24 18:55:39.194 INFO WindowServer ready\n",
                    "===HOST_LOGS_END===\n"
                ),
                vec![[
                    "",
                    "info",
                    "macos_log",
                    "",
                    "2026-04-24 18:55:39.194 INFO WindowServer ready",
                ]],
                vec![],
            ),
            (
                "bsd_messages",
                LogCommandCapability::Partial,
                concat!(
                    "===HOST_LOGS===\n",
                    "__OXIDE_LOG_CAPABILITY__\tpartial\tbsd_messages\n",
                    "ROW\t\tinfo\t/var/log/messages\t\tApr 24 host cron[10]: job started\n",
                    "===HOST_LOGS_END===\n"
                ),
                vec![[
                    "",
                    "info",
                    "/var/log/messages",
                    "",
                    "Apr 24 host cron[10]: job started",
                ]],
                vec![],
            ),
            (
                "windows_powershell",
                LogCommandCapability::Partial,
                concat!(
                    "===HOST_LOGS===\n",
                    "__OXIDE_LOG_CAPABILITY__\tpartial\twindows_powershell\n",
                    "ROW\t2026-04-24T18:55:39\tError\tService Control Manager\tSystem\tService failed to start\n",
                    "===HOST_LOGS_END===\n"
                ),
                vec![[
                    "2026-04-24T18:55:39",
                    "error",
                    "Service Control Manager",
                    "System",
                    "Service failed to start",
                ]],
                vec![],
            ),
        ] {
            let snapshot = parse_log_snapshot(output);
            assert_eq!(
                snapshot.status,
                ResourceLogStatus::Available {
                    capability,
                    platform: platform.to_string(),
                },
                "{platform}"
            );
            assert_eq!(
                snapshot.entries.iter().map(fields).collect::<Vec<_>>(),
                expected,
                "{platform}"
            );
            for (query, preset, indices) in searches {
                let rows = visible_log_rows(&snapshot.entries, query, preset);
                let expected_rows = indices
                    .into_iter()
                    .map(|index| expected[index])
                    .collect::<Vec<_>>();
                assert_eq!(
                    rows.iter().map(fields).collect::<Vec<_>>(),
                    expected_rows,
                    "{platform}: {query:?} / {preset:?}"
                );
            }
        }
    }

    #[test]
    fn log_commands_preserve_platform_syntax_and_linux_follow() {
        for (os_type, capability, required) in [
            (
                "Linux",
                LogCommandCapability::Full,
                vec!["journalctl", "tail -n 300"],
            ),
            ("macOS", LogCommandCapability::Partial, vec!["log show"]),
            (
                "FreeBSD",
                LogCommandCapability::Partial,
                vec!["tail -n 300", "/var/log/messages"],
            ),
            (
                "Windows",
                LogCommandCapability::Partial,
                vec!["Get-WinEvent"],
            ),
        ] {
            let command = build_log_snapshot_command(os_type, LogPreset::All, 300).unwrap();
            assert_eq!(command.capability, capability, "{os_type}");
            for fragment in required {
                assert!(
                    command.command.contains(fragment),
                    "{os_type}: missing {fragment}"
                );
            }
            if os_type == "Windows" {
                assert!(command.command.starts_with("powershell "));
            } else {
                // SSH exec uses the login shell; literal newlines can turn markers into commands.
                assert!(
                    !command.command.contains('\n'),
                    "{os_type}: {}",
                    command.command
                );
            }
            assert!(
                !command
                    .command
                    .contains("else echo '__OXIDE_LOG_UNAVAILABLE__'; done;"),
                "{os_type}"
            );
        }
        let follow = build_log_follow_command("Linux", LogPreset::Kernel).unwrap();
        assert!(follow.command.contains("journalctl -k -f --no-pager"));
    }

    #[cfg(unix)]
    #[test]
    fn journal_skips_oversize_objects_and_reports_late_failure() {
        let command = build_log_snapshot_command("Linux", LogPreset::All, 300).unwrap();
        let script = crate::shell::decoded_posix_script(&command.command);
        let stub = r#"journalctl() {
            [ "$1" != --help ] || return 0
            printf '{"MESSAGE":"%020000d"}\n{"MESSAGE":"survivor"}\n' 1
            awk 'BEGIN { for(i=1;i<=250;i++) printf "{\"MESSAGE\":\"%01000d\"}\n",i }'
            return "$code"
        }"#;
        for code in [0, 13] {
            let stdout =
                crate::bounded::capture(&script, &format!("code={code}; {stub}"), "HOST_LOGS");
            let snapshot = parse_log_snapshot(&stdout);
            assert!(snapshot.truncated);
            if code == 0 {
                assert_eq!(snapshot.entries[0].message, "survivor");
                assert_eq!(snapshot.entries.len(), stdout.matches("JSON\t").count());
                assert!((2..251).contains(&snapshot.entries.len()));
            } else {
                assert!(matches!(snapshot.status, ResourceLogStatus::Error { .. }));
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn journal_field_selection_preserves_entries_on_new_and_old_hosts() {
        use std::os::unix::fs::PermissionsExt;
        let stub_dir = std::env::temp_dir().join(format!("oxide-log-stub-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&stub_dir);
        std::fs::create_dir_all(&stub_dir).unwrap();
        let stub = stub_dir.join("journalctl");
        std::fs::write(
            &stub,
            r#"#!/bin/sh
if [ "$1" = --help ]; then printf '%s\n' "$JOURNAL_HELP"; exit 0; fi
fields=''; for arg; do case "$arg" in --output-fields=*) fields=$arg;; esac; done
[ "$fields" = "$EXPECTED_FIELDS" ] || exit 1
printf '%s\n' '{"MESSAGE":"service started","PRIORITY":"6","_COMM":"worker","UNIT":"worker.service","_SOURCE_REALTIME_TIMESTAMP":"123456"}'
"#,
        )
        .unwrap();
        std::fs::set_permissions(&stub, std::fs::Permissions::from_mode(0o755)).unwrap();
        let path = format!(
            "{}:{}",
            stub_dir.display(),
            std::env::var_os("PATH")
                .unwrap_or_default()
                .to_string_lossy()
        );
        let command = build_log_snapshot_command("Linux", LogPreset::All, 300).unwrap();
        for supported in [true, false] {
            let expected = if supported {
                "--output-fields=MESSAGE,PRIORITY,SYSLOG_IDENTIFIER,_COMM,_TRANSPORT,_SYSTEMD_UNIT,UNIT,__REALTIME_TIMESTAMP,_SOURCE_REALTIME_TIMESTAMP,__MONOTONIC_TIMESTAMP"
            } else {
                ""
            };
            let output = std::process::Command::new("sh")
                .args(["-c", &command.command])
                .env("PATH", &path)
                .env(
                    "JOURNAL_HELP",
                    if supported {
                        "--output-fields=LIST"
                    } else {
                        "--output=MODE"
                    },
                )
                .env("EXPECTED_FIELDS", expected)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            let snapshot = parse_log_snapshot(&String::from_utf8(output.stdout).unwrap());
            assert_eq!(
                snapshot.entries,
                vec![ResourceLogEntry {
                    timestamp: "123456".into(),
                    level: "info".into(),
                    source: "worker".into(),
                    unit: "worker.service".into(),
                    message: "service started".into(),
                }]
            );
        }
        let _ = std::fs::remove_dir_all(&stub_dir);
    }
}
