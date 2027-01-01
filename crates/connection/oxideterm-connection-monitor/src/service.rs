use std::collections::{HashMap, hash_map::DefaultHasher};
use std::hash::{Hash, Hasher};

use serde::{Deserialize, Serialize};

use crate::shell::{
    encoded_posix_shell_command, posix_shell_command, powershell_quote, shell_quote,
    windows_encoded_command,
};

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResourceService {
    pub id: String,
    pub load_state: String,
    pub active_state: String,
    pub sub_state: String,
    pub enabled_state: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub main_pid: Option<String>,
    pub description: String,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ServiceCommandCapability {
    #[default]
    Unknown,
    Full,
    Partial,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResourceServiceStatus {
    #[default]
    Unknown,
    Available {
        capability: ServiceCommandCapability,
        platform: String,
    },
    Unavailable,
    Error {
        message: String,
    },
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResourceServiceSnapshot {
    pub status: ResourceServiceStatus,
    pub services: Vec<ResourceService>,
    #[serde(default)]
    pub truncated: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ServiceActionKind {
    Start,
    Stop,
    Restart,
    Reload,
    Enable,
    Disable,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ServiceActionAvailability {
    pub can_start: bool,
    pub can_stop: bool,
    pub can_restart: bool,
    pub can_reload: bool,
    pub can_enable: bool,
    pub can_disable: bool,
}

/// Returns the actions supported by the service's active and enabled states.
pub fn service_action_availability(service: &ResourceService) -> ServiceActionAvailability {
    let active = matches!(
        service.active_state.trim().to_ascii_lowercase().as_str(),
        "active" | "running"
    );
    let enabled = matches!(
        service.enabled_state.trim().to_ascii_lowercase().as_str(),
        "enabled" | "enabled-runtime" | "linked" | "linked-runtime" | "static"
    );
    ServiceActionAvailability {
        can_start: !active,
        can_stop: active,
        can_restart: active,
        can_reload: active && !crate::launchd::valid_target(&service.id),
        can_enable: if crate::launchd::valid_target(&service.id) {
            service.enabled_state == "disabled"
        } else {
            !enabled
        },
        can_disable: enabled,
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ServiceActionCommand {
    pub command: String,
    pub capability: ServiceCommandCapability,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ServiceCaptureCommand {
    pub command: String,
    pub capability: ServiceCommandCapability,
}

const SERVICE_UNAVAILABLE_MARKER: &str = "__OXIDE_SERVICE_UNAVAILABLE__";
const SERVICE_ERROR_MARKER: &str = "__OXIDE_SERVICE_ERROR__";
const SERVICE_CAPABILITY_MARKER: &str = "__OXIDE_SERVICE_CAPABILITY__";

// Service sampling emits a small tab-delimited protocol instead of parsing
// localized or width-dependent command tables in the GPUI crate.
const SERVICE_SAMPLE_COMMAND_LINUX_SYSTEMD: &str = concat!(
    "echo '===SERVICES==='; ",
    "if command -v systemctl >/dev/null 2>&1; then ",
    "echo '__OXIDE_SERVICE_CAPABILITY__\tfull\tlinux_systemd'; ",
    crate::bounded::runner!(),
    "oxide_run systemctl list-unit-files --type=service --no-legend --no-pager | LC_ALL=C awk -v kb=48 '",
    crate::bounded::rows!(),
    r#"NF>=2 { emit("UNITFILE\t" $1 "\t" $2) } END { if (cut) print "__OXIDE_SERVICE_TRUNCATED__" }'; "#,
    // Keep escaped unit names intact and out of shell expansion. Bound both
    // argv and the number of show calls, even on hosts with transient units.
    "oxide_show() { oxide_run systemctl show --no-pager --property=Id,LoadState,ActiveState,SubState,UnitFileState,MainPID,Description -- \"$@\" </dev/null; echo; }; ",
    "oxide_run systemctl list-units --type=service --all --no-legend --no-pager --plain | LC_ALL=C awk '",
    r#"/^__OXIDE_RC__\t/ { print; next } NF { id=($1=="●" ? $2 : $1); "#,
    r#"if (length(id)>255 || ++count>2048) cut=1; else if (id ~ /[.]service$/) print id } "#,
    r#"END { if (cut) print "__OXIDE_SERVICE_TRUNCATED__" }' | "#,
    "{ set --; while IFS= read -r id; do case \"$id\" in ",
    r#"__OXIDE_RC__*|__OXIDE_SERVICE_TRUNCATED__) printf '%s\n' "$id";; "#,
    r##"*) set -- "$@" "$id"; if [ "$#" -eq 64 ]; then oxide_show "$@"; set --; fi;; esac; done; "##,
    r##"if [ "$#" -gt 0 ]; then oxide_show "$@"; fi; } | LC_ALL=C awk -v kb=142 '"##,
    crate::bounded::rows!(),
    // A blank line delimits units. Never charge or print half a SHOW record.
    r#"function flush() { if (id && !skip) { seen=1; emit("SHOW" row) } row=""; id=skip=0 } "#,
    r#"/^__OXIDE_SERVICE_TRUNCATED__$/ { cut=1; next } "#,
    r#"!/^[A-Za-z][A-Za-z0-9]*=/ { flush(); next } "#,
    // LC_ALL=C counts bytes; back up if the limit lands inside UTF-8.
    r#"/^Description=/ && length>268 { n=268; while (n>12 && substr($0,n+1,1)~/[\200-\277]/) n--; $0=substr($0,1,n); cut=1 } "#,
    r#"/^Id=/ { if (id) flush(); id=1 } { gsub(/\t/," "); if (length(row)+length>2048) cut=skip=1; else row=row "\t" $0 } "#,
    r#"END { flush(); if (seen) rc=0; finish("SERVICE") }'; "#,
    "else echo '__OXIDE_SERVICE_UNAVAILABLE__'; fi; ",
    "echo '===SERVICES_END==='"
);

const SERVICE_SAMPLE_COMMAND_MACOS_LAUNCHCTL: &str = concat!(
    "echo '===SERVICES==='; ",
    "if command -v launchctl >/dev/null 2>&1; then ",
    "echo '__OXIDE_SERVICE_CAPABILITY__\tpartial\tmacos_launchctl'; ",
    crate::bounded::runner!(),
    "uid=$(id -u); for domain in system \"user/$uid\" \"gui/$uid\"; do ",
    "oxide_run launchctl print \"$domain\" | LC_ALL=C awk -v domain=\"$domain\" -v kb=50 '",
    crate::bounded::rows!(),
    r#"/^[[:space:]]*services = [{]/ { section=found=1; next } /^[[:space:]]*[}]/ { section=0 } "#,
    r#"section && NF==3 && $1~/^[0-9]+$/ && ($2=="-" || $2~/^-?[0-9]+$/) { emit("LAUNCHD_LIVE\t" domain "\t" $1 "\t" $2 "\t" $3) } "#,
    r#"END { if (rc) exit rc; if (!found) print "LAUNCHD_ERROR\tUnrecognized launchd domain inventory."; finish("SERVICE") }' || continue; "#,
    // Missing overrides only mean enabled if the domain was read in full.
    "oxide_run launchctl print-disabled \"$domain\" | LC_ALL=C awk -v domain=\"$domain\" -v kb=12 '",
    crate::bounded::rows!(),
    r#"/=>/ { emit("LAUNCHD_DISABLED\t" domain "\t" $0) } "#,
    r#"END { if (!rc && !cut) print "LAUNCHD_OVERRIDES\t" domain; if (cut) print "__OXIDE_SERVICE_TRUNCATED__" }'; done; "#,
    "else echo '__OXIDE_SERVICE_UNAVAILABLE__'; fi; ",
    "echo '===SERVICES_END==='"
);

const SERVICE_SAMPLE_COMMAND_BSD: &str = concat!(
    "echo '===SERVICES==='; ",
    crate::bounded::runner!(),
    "oxide_bsd() { mode=$1; kb=$2; shift 2; oxide_run \"$@\" | LC_ALL=C awk -v mode=\"$mode\" -v kb=\"$kb\" '",
    crate::bounded::rows!(),
    r#"NF { n=$1; sub("^.*/","",n); if (mode=="on") emit("UNITFILE\t" n "\tenabled"); "#,
    r#"else emit("ROW\t" n "\tunknown\tunknown\tunknown\tunknown\t\t" n) } END { if (mode=="on") rc=0; finish("SERVICE") }'; }; "#,
    "if command -v rcctl >/dev/null 2>&1; then ",
    "echo '__OXIDE_SERVICE_CAPABILITY__\tpartial\tbsd_rcctl'; ",
    "oxide_bsd on 48 rcctl ls on; oxide_bsd all 142 rcctl ls all; ",
    "elif command -v service >/dev/null 2>&1; then ",
    "echo '__OXIDE_SERVICE_CAPABILITY__\tpartial\tbsd_service'; ",
    "oxide_bsd on 48 service -e; oxide_bsd all 142 service -l; ",
    "else echo '__OXIDE_SERVICE_UNAVAILABLE__'; fi; ",
    "echo '===SERVICES_END==='"
);

const SERVICE_SAMPLE_COMMAND_WINDOWS: &str = concat!(
    // Service descriptions are localized; the capture decodes UTF-8, so the
    // console writer must emit UTF-8 instead of the OEM code page.
    "[Console]::OutputEncoding=[System.Text.Encoding]::UTF8;$OutputEncoding=[System.Text.Encoding]::UTF8;",
    "Write-Output '===SERVICES===';",
    crate::bounded::windows_rows!("SERVICE", "180"),
    "Write-Output ('__OXIDE_SERVICE_CAPABILITY__'+[char]9+'partial'+[char]9+'windows_powershell');",
    "try{",
    "Get-CimInstance Win32_Service -Property Name,State,Status,StartMode,ProcessId,DisplayName|ForEach-Object{",
    // `$PID` is a read-only automatic variable, so the service PID needs its
    // own name; assigning to `$PID` aborts the pipeline.
    "$procId=if($_.ProcessId -and $_.ProcessId -ne 0){[string]$_.ProcessId}else{''};",
    "$enabled=if($_.StartMode){[string]$_.StartMode}else{'unknown'};",
    "$desc=if($_.DisplayName){[string]$_.DisplayName}else{[string]$_.Name};",
    "Write-OxideRow ('ROW'+[char]9+$_.Name+[char]9+''+[char]9+$_.State+[char]9+$_.Status+[char]9+$enabled+[char]9+$procId+[char]9+$desc)",
    "}",
    "}catch{Write-Output ('__OXIDE_SERVICE_ERROR__'+[char]9+$_.Exception.Message)};",
    "Write-Output '===SERVICES_END===';"
);

pub fn service_sample_command(os_type: &str) -> &'static str {
    match os_type {
        // Windows_* values here come from POSIX-like SSH environments; native
        // Windows OpenSSH stays on the separate PowerShell command path.
        "Linux" | "linux" | "Windows_MinGW" | "Windows_MSYS" | "Windows_Cygwin" => {
            SERVICE_SAMPLE_COMMAND_LINUX_SYSTEMD
        }
        "macOS" | "macos" | "Darwin" => SERVICE_SAMPLE_COMMAND_MACOS_LAUNCHCTL,
        "FreeBSD" | "freebsd" | "OpenBSD" | "NetBSD" => SERVICE_SAMPLE_COMMAND_BSD,
        "Windows" | "windows" => SERVICE_SAMPLE_COMMAND_WINDOWS,
        _ => SERVICE_SAMPLE_COMMAND_BSD,
    }
}

/// Builds a bounded, page-scoped service inventory command.
pub fn build_service_snapshot_command(os_type: &str) -> ServiceCaptureCommand {
    let (command, capability) = match normalized_service_os(os_type) {
        ServiceOs::LinuxSystemd => (
            posix_shell_command(SERVICE_SAMPLE_COMMAND_LINUX_SYSTEMD),
            ServiceCommandCapability::Full,
        ),
        ServiceOs::MacLaunchctl => (
            posix_shell_command(SERVICE_SAMPLE_COMMAND_MACOS_LAUNCHCTL),
            ServiceCommandCapability::Partial,
        ),
        ServiceOs::Bsd => (
            posix_shell_command(SERVICE_SAMPLE_COMMAND_BSD),
            ServiceCommandCapability::Partial,
        ),
        ServiceOs::Windows => (
            format!(
                "powershell -NoProfile -ExecutionPolicy Bypass -Command \"{}\"",
                SERVICE_SAMPLE_COMMAND_WINDOWS.replace('"', "`\"")
            ),
            ServiceCommandCapability::Partial,
        ),
        ServiceOs::Unsupported => (
            "echo '===SERVICES==='; echo '__OXIDE_SERVICE_UNAVAILABLE__'; echo '===SERVICES_END==='"
                .to_string(),
            ServiceCommandCapability::Unknown,
        ),
    };
    ServiceCaptureCommand {
        command,
        capability,
    }
}

pub fn parse_service_snapshot(output: &str) -> ResourceServiceSnapshot {
    let Some(section) = extract_section(output, "SERVICES") else {
        return ResourceServiceSnapshot::default();
    };

    let mut truncated = false;
    let mut services = Vec::new();
    let mut enabled_by_id = HashMap::new();
    let mut capability = ServiceCommandCapability::Unknown;
    let mut platform = "unknown".to_string();

    for line in section
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
    {
        if line == "__OXIDE_SERVICE_TRUNCATED__" {
            truncated = true;
            continue;
        }
        if line == SERVICE_UNAVAILABLE_MARKER {
            return ResourceServiceSnapshot {
                status: ResourceServiceStatus::Unavailable,
                truncated,
                services: Vec::new(),
            };
        }
        if let Some(message) = line
            .strip_prefix(SERVICE_ERROR_MARKER)
            .or_else(|| line.strip_prefix("LAUNCHD_ERROR\t"))
        {
            return ResourceServiceSnapshot {
                status: ResourceServiceStatus::Error {
                    message: clean_marker_message(message, "Service command failed."),
                },
                truncated,
                services: Vec::new(),
            };
        }
        if let Some((next_capability, next_platform)) = parse_service_capability_line(line) {
            capability = next_capability;
            platform = next_platform;
            continue;
        }
        if let Some((id, enabled)) = parse_service_unit_file_line(line) {
            enabled_by_id.insert(id, enabled);
            continue;
        }
        if let Some(service) =
            parse_service_show_line(line).or_else(|| parse_service_row_line(line))
        {
            services.push(service);
        }
    }

    services.extend(crate::launchd::parse_services(section));
    merge_service_enabled_states(&mut services, &enabled_by_id);
    append_unit_file_only_services(&mut services, &enabled_by_id);
    services.sort_by_cached_key(|service| service.id.to_lowercase());
    services.dedup_by(|left, right| left.id == right.id);

    ResourceServiceSnapshot {
        status: ResourceServiceStatus::Available {
            capability,
            platform,
        },
        services,
        truncated,
    }
}

pub fn visible_service_rows(services: &[ResourceService], query: &str) -> Vec<ResourceService> {
    visible_service_indices(services, query)
        .into_iter()
        .map(|i| services[i].clone())
        .collect()
}

pub fn visible_service_indices(services: &[ResourceService], query: &str) -> Vec<usize> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return (0..services.len()).collect();
    }
    services
        .iter()
        .enumerate()
        .filter(|(_, service)| service_matches_query(service, &query))
        .map(|(i, _)| i)
        .collect()
}

/// Produces a stable identity signature without treating sampled service state as row geometry.
pub fn service_row_signature(service: &ResourceService) -> u64 {
    let mut hasher = DefaultHasher::new();
    service.id.hash(&mut hasher);
    hasher.finish()
}

pub fn service_state_label_key(state: &str) -> &'static str {
    match state.trim().to_lowercase().as_str() {
        "active" | "running" => "sidebar.host_services.states.running",
        "inactive" | "stopped" => "sidebar.host_services.states.stopped",
        "failed" => "sidebar.host_services.states.failed",
        "activating" | "start pending" | "start_pending" => {
            "sidebar.host_services.states.activating"
        }
        "deactivating" | "stop pending" | "stop_pending" => {
            "sidebar.host_services.states.deactivating"
        }
        "reloading" | "continue pending" | "continue_pending" => {
            "sidebar.host_services.states.reloading"
        }
        _ => "sidebar.host_services.states.unknown",
    }
}

pub fn service_enabled_label_key(state: &str) -> &'static str {
    match state.trim().to_lowercase().as_str() {
        "enabled" | "auto" | "automatic" | "boot" | "on" => "sidebar.host_services.enabled.enabled",
        "disabled" | "manual" | "demand" | "off" => "sidebar.host_services.enabled.disabled",
        "masked" => "sidebar.host_services.enabled.masked",
        "static" => "sidebar.host_services.enabled.static",
        "generated" | "transient" | "indirect" | "alias" => "sidebar.host_services.enabled.static",
        _ => "sidebar.host_services.enabled.unknown",
    }
}

pub fn build_service_action_command(
    os_type: &str,
    service_id: &str,
    action: ServiceActionKind,
) -> Result<ServiceActionCommand, String> {
    // The service id crosses into a remote shell command, so validate before
    // selecting the platform-specific action template.
    let service_id = validated_service_id(service_id)?;
    match normalized_service_os(os_type) {
        ServiceOs::LinuxSystemd => Ok(ServiceActionCommand {
            command: build_systemd_service_action_command(service_id, &action),
            capability: ServiceCommandCapability::Full,
        }),
        ServiceOs::MacLaunchctl => Ok(ServiceActionCommand {
            command: build_launchctl_service_action_command(service_id, &action)?,
            capability: ServiceCommandCapability::Partial,
        }),
        ServiceOs::Bsd => Ok(ServiceActionCommand {
            command: build_bsd_service_action_command(service_id, &action),
            capability: ServiceCommandCapability::Partial,
        }),
        ServiceOs::Windows => Ok(ServiceActionCommand {
            command: build_windows_service_action_command(service_id, &action),
            capability: ServiceCommandCapability::Partial,
        }),
        ServiceOs::Unsupported => Err(format!(
            "Service management is not supported for remote OS {os_type}."
        )),
    }
}

pub fn build_service_logs_command(
    os_type: &str,
    service_id: &str,
) -> Result<ServiceCaptureCommand, String> {
    let service_id = validated_service_id(service_id)?;
    let service_id = if matches!(normalized_service_os(os_type), ServiceOs::MacLaunchctl)
        && crate::launchd::valid_target(service_id)
    {
        service_id.rsplit_once('/').unwrap().1
    } else {
        service_id
    };
    let (command, capability) = match normalized_service_os(os_type) {
        ServiceOs::LinuxSystemd => (
            encoded_posix_shell_command(&format!(
                "journalctl -u {} -n 200 --no-pager 2>&1 || sudo -n journalctl -u {} -n 200 --no-pager",
                shell_quote(service_id),
                shell_quote(service_id)
            )),
            ServiceCommandCapability::Full,
        ),
        ServiceOs::MacLaunchctl => (
            encoded_posix_shell_command(&format!(
                "log show --last 1h --style compact --predicate {} 2>&1",
                shell_quote(&format!(
                    "process == \"{service_id}\" OR sender == \"{service_id}\" OR eventMessage CONTAINS \"{service_id}\""
                ))
            )),
            ServiceCommandCapability::Partial,
        ),
        ServiceOs::Bsd => (
            encoded_posix_shell_command(&format!(
                "tail -n 200 /var/log/messages 2>/dev/null | grep -F {} || true",
                shell_quote(service_id)
            )),
            ServiceCommandCapability::Partial,
        ),
        ServiceOs::Windows => (
            build_windows_service_logs_command(service_id, false),
            ServiceCommandCapability::Partial,
        ),
        ServiceOs::Unsupported => {
            return Err(format!(
                "Service logs are not supported for remote OS {os_type}."
            ));
        }
    };
    Ok(ServiceCaptureCommand {
        command,
        capability,
    })
}

pub fn build_service_follow_logs_command(
    os_type: &str,
    service_id: &str,
) -> Result<ServiceCaptureCommand, String> {
    let service_id = validated_service_id(service_id)?;
    let service_id = if matches!(normalized_service_os(os_type), ServiceOs::MacLaunchctl)
        && crate::launchd::valid_target(service_id)
    {
        service_id.rsplit_once('/').unwrap().1
    } else {
        service_id
    };
    let (command, capability) = match normalized_service_os(os_type) {
        ServiceOs::LinuxSystemd => (
            encoded_posix_shell_command(&format!(
                "journalctl -fu {} --no-pager",
                shell_quote(service_id)
            )),
            ServiceCommandCapability::Full,
        ),
        ServiceOs::MacLaunchctl => (
            encoded_posix_shell_command(&format!(
                "log stream --style compact --predicate {}",
                shell_quote(&format!(
                    "process == \"{service_id}\" OR sender == \"{service_id}\" OR eventMessage CONTAINS \"{service_id}\""
                ))
            )),
            ServiceCommandCapability::Partial,
        ),
        ServiceOs::Bsd => (
            encoded_posix_shell_command(&format!(
                "tail -f /var/log/messages 2>/dev/null | grep --line-buffered -F {}",
                shell_quote(service_id)
            )),
            ServiceCommandCapability::Partial,
        ),
        ServiceOs::Windows => (
            build_windows_service_logs_command(service_id, true),
            ServiceCommandCapability::Partial,
        ),
        ServiceOs::Unsupported => {
            return Err(format!(
                "Service log following is not supported for remote OS {os_type}."
            ));
        }
    };
    Ok(ServiceCaptureCommand {
        command,
        capability,
    })
}

pub fn service_action_succeeded(exit_code: Option<i32>) -> bool {
    exit_code.unwrap_or(0) == 0
}

pub fn service_action_success_message(stdout: &str, stderr: &str) -> String {
    compact_service_command_message(stdout)
        .or_else(|| compact_service_command_message(stderr))
        .unwrap_or_else(|| "Service action completed.".to_string())
}

pub fn service_action_failure_message(
    stdout: &str,
    stderr: &str,
    exit_code: Option<i32>,
) -> String {
    compact_service_command_message(stderr)
        .or_else(|| compact_service_command_message(stdout))
        .unwrap_or_else(|| {
            exit_code
                .map(|code| format!("Service action failed with exit code {code}."))
                .unwrap_or_else(|| "Service action failed.".to_string())
        })
}

fn parse_service_capability_line(line: &str) -> Option<(ServiceCommandCapability, String)> {
    let payload = line.strip_prefix(SERVICE_CAPABILITY_MARKER)?;
    let parts = payload
        .trim_start_matches('\t')
        .split('\t')
        .collect::<Vec<_>>();
    let capability = match parts.first().copied().unwrap_or("unknown") {
        "full" => ServiceCommandCapability::Full,
        "partial" => ServiceCommandCapability::Partial,
        _ => ServiceCommandCapability::Unknown,
    };
    let platform = clean_service_field(parts.get(1).copied().unwrap_or("unknown"))
        .unwrap_or_else(|| "unknown".to_string());
    Some((capability, platform))
}

fn parse_service_unit_file_line(line: &str) -> Option<(String, String)> {
    let payload = line.strip_prefix("UNITFILE\t")?;
    let parts = payload.splitn(2, '\t').collect::<Vec<_>>();
    if parts.len() != 2 {
        return None;
    }
    let id = clean_service_id(parts[0])?;
    let enabled = clean_service_field(parts[1]).unwrap_or_else(|| "unknown".to_string());
    Some((id, enabled))
}

fn parse_service_show_line(line: &str) -> Option<ResourceService> {
    let payload = line.strip_prefix("SHOW\t")?;
    let mut values = HashMap::new();
    for part in payload.split('\t') {
        let Some((key, value)) = part.split_once('=') else {
            continue;
        };
        values.insert(key.trim(), value.trim());
    }
    let id = values.get("Id").and_then(|value| clean_service_id(value))?;
    let main_pid = values
        .get("MainPID")
        .and_then(|value| clean_service_pid(value));
    Some(ResourceService {
        id: id.clone(),
        load_state: value_or_unknown(values.get("LoadState").copied()),
        active_state: value_or_unknown(values.get("ActiveState").copied()),
        sub_state: value_or_unknown(values.get("SubState").copied()),
        enabled_state: value_or_unknown(values.get("UnitFileState").copied()),
        main_pid,
        description: clean_service_field(values.get("Description").copied().unwrap_or(""))
            .unwrap_or(id),
    })
}

fn parse_service_row_line(line: &str) -> Option<ResourceService> {
    let payload = line.strip_prefix("ROW\t")?;
    let parts = payload.splitn(7, '\t').collect::<Vec<_>>();
    if parts.len() < 7 {
        return None;
    }
    let id = clean_service_id(parts[0])?;
    Some(ResourceService {
        id: id.clone(),
        load_state: value_or_unknown(Some(parts[1])),
        active_state: value_or_unknown(Some(parts[2])),
        sub_state: value_or_unknown(Some(parts[3])),
        enabled_state: value_or_unknown(Some(parts[4])),
        main_pid: clean_service_pid(parts[5]),
        description: clean_service_field(parts[6]).unwrap_or(id),
    })
}

fn merge_service_enabled_states(
    services: &mut [ResourceService],
    enabled_by_id: &HashMap<String, String>,
) {
    for service in services {
        if service.enabled_state == "unknown"
            && let Some(enabled) = enabled_by_id.get(&service.id)
        {
            service.enabled_state = enabled.clone();
        }
    }
}

fn append_unit_file_only_services(
    services: &mut Vec<ResourceService>,
    enabled_by_id: &HashMap<String, String>,
) {
    let existing: std::collections::HashSet<_> = services.iter().map(|s| s.id.as_str()).collect();
    let missing: Vec<_> = enabled_by_id
        .iter()
        .filter(|(id, _)| !existing.contains(id.as_str()))
        .collect();
    for (id, enabled) in missing {
        services.push(ResourceService {
            id: id.clone(),
            load_state: "unknown".to_string(),
            active_state: "inactive".to_string(),
            sub_state: "unknown".to_string(),
            enabled_state: enabled.clone(),
            main_pid: None,
            description: id.clone(),
        });
    }
}

pub fn service_search_key(service: &ResourceService) -> String {
    [
        service.id.as_str(),
        &service.description,
        &service.active_state,
        &service.sub_state,
        &service.enabled_state,
        service.main_pid.as_deref().unwrap_or_default(),
    ]
    .join("\0")
    .to_lowercase()
}
fn service_matches_query(service: &ResourceService, query: &str) -> bool {
    service.id.to_lowercase().contains(query)
        || service.description.to_lowercase().contains(query)
        || service.active_state.to_lowercase().contains(query)
        || service.sub_state.to_lowercase().contains(query)
        || service.enabled_state.to_lowercase().contains(query)
        || service
            .main_pid
            .as_deref()
            .is_some_and(|pid| pid.contains(query))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ServiceOs {
    LinuxSystemd,
    MacLaunchctl,
    Bsd,
    Windows,
    Unsupported,
}

fn normalized_service_os(os_type: &str) -> ServiceOs {
    match os_type {
        "Linux" | "linux" | "Windows_MinGW" | "Windows_MSYS" | "Windows_Cygwin" => {
            ServiceOs::LinuxSystemd
        }
        "macOS" | "macos" | "Darwin" => ServiceOs::MacLaunchctl,
        "FreeBSD" | "freebsd" | "OpenBSD" | "NetBSD" => ServiceOs::Bsd,
        "Windows" | "windows" => ServiceOs::Windows,
        _ => ServiceOs::Unsupported,
    }
}

fn build_systemd_service_action_command(service_id: &str, action: &ServiceActionKind) -> String {
    let verb = match action {
        ServiceActionKind::Start => "start",
        ServiceActionKind::Stop => "stop",
        ServiceActionKind::Restart => "restart",
        ServiceActionKind::Reload => "reload",
        ServiceActionKind::Enable => "enable",
        ServiceActionKind::Disable => "disable",
    };
    let service = shell_quote(service_id);
    let success = service_action_success_text(service_id, action);
    encoded_posix_shell_command(&format!(
        "if systemctl {verb} {service} 2>&1 || sudo -n systemctl {verb} {service} 2>&1; then echo {}; else status=$?; echo 'Service action failed' >&2; exit $status; fi",
        shell_quote(&success)
    ))
}

fn build_launchctl_service_action_command(
    service_id: &str,
    action: &ServiceActionKind,
) -> Result<String, String> {
    if !crate::launchd::valid_target(service_id) {
        return Err("Refresh services to obtain a scoped launchd service target.".into());
    }
    let verb = match action {
        ServiceActionKind::Start => "kickstart -p",
        ServiceActionKind::Restart => "kickstart -kp",
        ServiceActionKind::Stop => "kill TERM",
        ServiceActionKind::Enable => "enable",
        ServiceActionKind::Disable => "disable",
        ServiceActionKind::Reload => {
            return Err(
                "launchd has no generic reload operation; choose Restart explicitly.".into(),
            );
        }
    };
    Ok(encoded_posix_shell_command(&format!(
        "launchctl {verb} {}",
        shell_quote(service_id)
    )))
}

fn build_bsd_service_action_command(service_id: &str, action: &ServiceActionKind) -> String {
    let service = shell_quote(service_id);
    let operation = match action {
        ServiceActionKind::Start => format!(
            "if command -v rcctl >/dev/null 2>&1; then rcctl start {service}; else service {service} start; fi"
        ),
        ServiceActionKind::Stop => format!(
            "if command -v rcctl >/dev/null 2>&1; then rcctl stop {service}; else service {service} stop; fi"
        ),
        ServiceActionKind::Restart => format!(
            "if command -v rcctl >/dev/null 2>&1; then rcctl restart {service}; else service {service} restart; fi"
        ),
        ServiceActionKind::Reload => format!(
            "if command -v rcctl >/dev/null 2>&1; then rcctl reload {service}; else service {service} reload; fi"
        ),
        ServiceActionKind::Enable => format!(
            "if command -v rcctl >/dev/null 2>&1; then rcctl enable {service}; elif command -v sysrc >/dev/null 2>&1; then sysrc {}_enable=YES; else echo 'No BSD service enable command found' >&2; exit 2; fi",
            shell_escape_sysrc_name(service_id)
        ),
        ServiceActionKind::Disable => format!(
            "if command -v rcctl >/dev/null 2>&1; then rcctl disable {service}; elif command -v sysrc >/dev/null 2>&1; then sysrc {}_enable=NO; else echo 'No BSD service disable command found' >&2; exit 2; fi",
            shell_escape_sysrc_name(service_id)
        ),
    };
    let success = service_action_success_text(service_id, action);
    encoded_posix_shell_command(&format!(
        "if {operation} 2>&1; then echo {}; else status=$?; echo 'Service action failed' >&2; exit $status; fi",
        shell_quote(&success)
    ))
}

fn build_windows_service_action_command(service_id: &str, action: &ServiceActionKind) -> String {
    let name = powershell_quote(service_id);
    let operation = match action {
        ServiceActionKind::Start => format!("Start-Service -Name {name} -ErrorAction Stop"),
        ServiceActionKind::Stop => format!("Stop-Service -Name {name} -ErrorAction Stop"),
        ServiceActionKind::Restart | ServiceActionKind::Reload => {
            format!("Restart-Service -Name {name} -ErrorAction Stop")
        }
        ServiceActionKind::Enable => {
            format!("Set-Service -Name {name} -StartupType Automatic -ErrorAction Stop")
        }
        ServiceActionKind::Disable => {
            format!("Set-Service -Name {name} -StartupType Disabled -ErrorAction Stop")
        }
    };
    let success = powershell_quote(&service_action_success_text(service_id, action));
    let script = format!(
        "$ErrorActionPreference='Stop'; try {{ Get-Service -Name {name} -ErrorAction Stop | Out-Null; {operation}; Write-Output {success}; exit 0 }} catch {{ Write-Error $_.Exception.Message; exit 1 }}"
    );
    format!(
        "powershell -NoProfile -ExecutionPolicy Bypass -Command \"{}\"",
        script.replace('"', "`\"")
    )
}

fn build_windows_service_logs_command(service_id: &str, follow: bool) -> String {
    let script = windows_service_logs_script(service_id, follow);
    if follow {
        // Typed into a terminal, so it must survive whatever shell is local.
        return windows_encoded_command(&script);
    }
    format!(
        "powershell -NoProfile -ExecutionPolicy Bypass -Command \"{}\"",
        script.replace('"', "`\"")
    )
}

fn windows_service_logs_script(service_id: &str, follow: bool) -> String {
    let needle = powershell_quote(service_id);
    let body = "Get-WinEvent -LogName System -MaxEvents 200 -ErrorAction SilentlyContinue | Where-Object { $_.ProviderName -like ('*' + $name + '*') -or $_.Message -like ('*' + $name + '*') } | Select-Object -First 200 | ForEach-Object { $_.TimeCreated.ToString('s') + ' ' + $_.ProviderName + ' ' + $_.Message }";
    if follow {
        format!(
            "[Console]::OutputEncoding=[System.Text.Encoding]::UTF8;$OutputEncoding=[System.Text.Encoding]::UTF8;$name={needle}; while($true){{ {body}; Start-Sleep -Seconds 2 }}"
        )
    } else {
        format!(
            "[Console]::OutputEncoding=[System.Text.Encoding]::UTF8;$OutputEncoding=[System.Text.Encoding]::UTF8;$name={needle}; {body}"
        )
    }
}

fn service_action_success_text(service_id: &str, action: &ServiceActionKind) -> String {
    let verb = match action {
        ServiceActionKind::Start => "Started",
        ServiceActionKind::Stop => "Stopped",
        ServiceActionKind::Restart => "Restarted",
        ServiceActionKind::Reload => "Reloaded",
        ServiceActionKind::Enable => "Enabled",
        ServiceActionKind::Disable => "Disabled",
    };
    format!("{verb} service {service_id}")
}

fn validated_service_id(service_id: &str) -> Result<&str, String> {
    let service_id = service_id.trim();
    if service_id.is_empty() {
        return Err("Service name cannot be empty.".to_string());
    }
    if service_id.starts_with('-')
        || service_id
            .chars()
            .any(|character| character.is_control() || matches!(character, '\n' | '\r' | '\0'))
    {
        return Err("Invalid service name.".to_string());
    }
    Ok(service_id)
}

fn clean_service_id(value: &str) -> Option<String> {
    let value = clean_service_field(value)?;
    validated_service_id(&value).ok()?;
    Some(value)
}

fn clean_service_field(value: &str) -> Option<String> {
    let value = value.trim();
    if value.is_empty() || value.chars().all(|character| character == '.') {
        return None;
    }
    Some(value.to_string())
}

fn clean_service_pid(value: &str) -> Option<String> {
    let value = value.trim();
    if value.is_empty() || value == "0" || value == "-" {
        return None;
    }
    value
        .chars()
        .all(|character| character.is_ascii_digit())
        .then(|| value.to_string())
}

fn value_or_unknown(value: Option<&str>) -> String {
    clean_service_field(value.unwrap_or("")).unwrap_or_else(|| "unknown".to_string())
}

fn clean_marker_message(value: &str, fallback: &str) -> String {
    let value = value.trim_start_matches('\t').trim();
    if value.is_empty() {
        fallback.to_string()
    } else {
        value.chars().take(180).collect()
    }
}

fn compact_service_command_message(value: &str) -> Option<String> {
    let summary = value
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())?
        .chars()
        .take(180)
        .collect::<String>();
    Some(summary)
}

fn shell_escape_sysrc_name(value: &str) -> String {
    value
        .chars()
        .filter(|character| character.is_ascii_alphanumeric() || *character == '_')
        .collect::<String>()
}

fn extract_section<'a>(output: &'a str, name: &str) -> Option<&'a str> {
    let start = format!("==={name}===");
    let end = format!("==={name}_END===");
    let after_start = output.split_once(&start)?.1;
    Some(after_start.split_once(&end)?.0.trim())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn linux_snapshot_batches_units_and_keeps_complete_show_records() {
        let command = build_service_snapshot_command("Linux");
        assert_eq!(command.capability, ServiceCommandCapability::Full);
        let script = crate::shell::decoded_posix_script(&command.command);
        let stub = r##"systemctl() {
            case "$1" in
                list-unit-files) echo 's1.service enabled';;
                list-units) awk 'BEGIN { for(i=1;i<=1024;i++) print "s" i ".service loaded" }';;
                show) while [ "$1" != -- ]; do shift || return 1; done; shift
                    [ "$#" -eq 64 ] || return 2
                    for id do printf 'Id=%s\nDescription=%0400d\nMainPID=42\n\n' "$id" 1; done;;
            esac
        }"##;
        let output = crate::bounded::capture(&script, stub, "SERVICES");
        let snapshot = parse_service_snapshot(&output);
        assert!(snapshot.truncated);
        assert!(snapshot.services.iter().any(|s| s.id == "s65.service"));
        for service in snapshot.services {
            assert_eq!(service.description.len(), 256);
            assert_eq!(service.main_pid.as_deref(), Some("42"));
        }
        let failure = crate::bounded::capture(
            &script,
            "systemctl() { printf 'Failed to connect to bus' >&2; return 7; }",
            "SERVICES",
        );
        assert!(matches!(
            parse_service_snapshot(&failure).status,
            ResourceServiceStatus::Error { message } if message == "Failed to connect to bus"
        ));
    }

    #[test]
    fn windows_snapshot_explicitly_selects_powershell() {
        let command = build_service_snapshot_command("Windows");

        assert_eq!(command.capability, ServiceCommandCapability::Partial);
        assert!(command.command.starts_with("powershell -NoProfile"));
        assert!(command.command.contains("Get-CimInstance Win32_Service -Property Name,State,Status,StartMode,ProcessId,DisplayName"));
    }

    #[cfg(unix)]
    #[test]
    fn unix_snapshot_commands_have_valid_posix_shell_syntax() {
        for os_type in ["Linux", "Darwin", "FreeBSD"] {
            let command = build_service_snapshot_command(os_type);
            assert!(command.command.starts_with("/bin/sh -c "), "{os_type}");
            let inner = crate::shell::decoded_posix_script(&command.command);
            for script in [command.command.as_str(), inner.as_str()] {
                let status = std::process::Command::new("sh")
                    .args(["-n", "-c", script])
                    .status()
                    .expect("run POSIX shell syntax check");

                assert!(status.success(), "{os_type} snapshot command should parse");
            }
        }
    }

    #[test]
    fn parses_service_records_and_merges_unit_file_state() {
        for (platform, capability, output, expected) in [
            (
                "linux_systemd",
                ServiceCommandCapability::Full,
                concat!(
                    "===SERVICES===\n",
                    "__OXIDE_SERVICE_CAPABILITY__\tfull\tlinux_systemd\n",
                    "UNITFILE\tsshd.service\tenabled\n",
                    "UNITFILE\torphan.service\tdisabled\n",
                    "SHOW\tId=sshd.service\tLoadState=loaded\tActiveState=active\tSubState=running\tUnitFileState=enabled\tMainPID=42\tDescription=OpenSSH server daemon\n",
                    "===SERVICES_END===\n",
                ),
                vec![
                    (
                        "orphan.service",
                        "unknown",
                        "inactive",
                        "unknown",
                        "disabled",
                        None,
                        "orphan.service",
                    ),
                    (
                        "sshd.service",
                        "loaded",
                        "active",
                        "running",
                        "enabled",
                        Some("42"),
                        "OpenSSH server daemon",
                    ),
                ],
            ),
            (
                "windows_powershell",
                ServiceCommandCapability::Partial,
                concat!(
                    "===SERVICES===\n",
                    "__OXIDE_SERVICE_CAPABILITY__\tpartial\twindows_powershell\n",
                    "ROW\tSpooler\t\trunning\tOK\tAutomatic\t123\tPrint Spooler\n",
                    "ROW\tManualSvc\t\tstopped\tStopped\tManual\t\tManual Service\n",
                    "===SERVICES_END===\n",
                ),
                vec![
                    (
                        "ManualSvc",
                        "unknown",
                        "stopped",
                        "Stopped",
                        "Manual",
                        None,
                        "Manual Service",
                    ),
                    (
                        "Spooler",
                        "unknown",
                        "running",
                        "OK",
                        "Automatic",
                        Some("123"),
                        "Print Spooler",
                    ),
                ],
            ),
        ] {
            let snapshot = parse_service_snapshot(output);
            assert_eq!(
                snapshot.status,
                ResourceServiceStatus::Available {
                    capability,
                    platform: platform.to_string(),
                },
                "{platform}"
            );
            assert_eq!(
                snapshot
                    .services
                    .iter()
                    .map(|service| (
                        service.id.as_str(),
                        service.load_state.as_str(),
                        service.active_state.as_str(),
                        service.sub_state.as_str(),
                        service.enabled_state.as_str(),
                        service.main_pid.as_deref(),
                        service.description.as_str(),
                    ))
                    .collect::<Vec<_>>(),
                expected,
                "{platform}"
            );
        }
    }

    #[test]
    fn service_actions_use_platform_specific_commands() {
        let linux =
            build_service_action_command("Linux", "sshd.service", ServiceActionKind::Restart)
                .unwrap();
        assert_eq!(linux.capability, ServiceCommandCapability::Full);
        assert!(
            crate::shell::decoded_posix_script(&linux.command)
                .contains("systemctl restart 'sshd.service'")
        );

        let escaped_unit = build_service_action_command(
            "Linux",
            r"dev-disk-by\x2duuid-demo.device",
            ServiceActionKind::Restart,
        )
        .unwrap();
        assert!(!escaped_unit.command.contains("\\\\"));
        assert!(
            crate::shell::decoded_posix_script(&escaped_unit.command)
                .contains(r"systemctl restart 'dev-disk-by\x2duuid-demo.device'")
        );

        let mac = build_service_action_command(
            "macOS",
            "gui/501/com.example.agent",
            ServiceActionKind::Disable,
        )
        .unwrap();
        assert_eq!(mac.capability, ServiceCommandCapability::Partial);
        assert_eq!(
            crate::shell::decoded_posix_script(&mac.command),
            "launchctl disable 'gui/501/com.example.agent'"
        );
        assert!(
            build_service_action_command(
                "Darwin",
                "system/com.example.agent",
                ServiceActionKind::Reload
            )
            .is_err()
        );
        assert!(
            build_service_action_command("Darwin", "com.example.agent", ServiceActionKind::Stop)
                .is_err()
        );

        let windows =
            build_service_action_command("Windows", "Spooler", ServiceActionKind::Enable).unwrap();
        assert_eq!(windows.capability, ServiceCommandCapability::Partial);
        assert!(windows.command.contains("Set-Service"));
        assert!(windows.command.contains("StartupType Automatic"));
    }

    #[test]
    fn service_logs_use_journalctl_for_linux_follow() {
        let logs = build_service_logs_command("Linux", r"dev-disk-by\x2duuid-demo.device").unwrap();
        assert_eq!(logs.capability, ServiceCommandCapability::Full);
        assert!(logs.command.starts_with("/bin/sh -c "));
        assert!(
            crate::shell::decoded_posix_script(&logs.command)
                .contains(r"journalctl -u 'dev-disk-by\x2duuid-demo.device' -n 200 --no-pager")
        );

        let command = build_service_follow_logs_command("Linux", "sshd.service").unwrap();
        assert_eq!(command.capability, ServiceCommandCapability::Full);
        assert!(command.command.starts_with("/bin/sh -c "));
        assert!(
            crate::shell::decoded_posix_script(&command.command)
                .contains("journalctl -fu 'sshd.service'")
        );
    }

    #[test]
    fn visible_service_rows_match_identity_state_and_pid() {
        let rows = vec![ResourceService {
            id: "sshd.service".to_string(),
            load_state: "loaded".to_string(),
            active_state: "active".to_string(),
            sub_state: "running".to_string(),
            enabled_state: "enabled".to_string(),
            main_pid: Some("42".to_string()),
            description: "OpenSSH server daemon".to_string(),
        }];

        let mut rows = rows;
        rows.push(ResourceService {
            id: "postgres.service".to_string(),
            description: "PostgreSQL database".to_string(),
            main_pid: Some("99".to_string()),
            ..rows[0].clone()
        });
        for (query, expected) in [
            ("openssh", vec!["sshd.service"]),
            ("42", vec!["sshd.service"]),
            ("postgres", vec!["postgres.service"]),
            ("missing", vec![]),
        ] {
            assert_eq!(
                visible_service_rows(&rows, query)
                    .iter()
                    .map(|row| row.id.as_str())
                    .collect::<Vec<_>>(),
                expected,
                "{query}"
            );
        }
    }
}
