use std::collections::HashMap;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResourceDockerContainer {
    pub id: String,
    pub name: String,
    pub image: String,
    pub state: String,
    pub status: String,
    pub ports: Option<String>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResourceDockerStatus {
    #[default]
    Unknown,
    Available,
    Unavailable,
    Incomplete,
    OutputLimit,
    DaemonUnavailable {
        message: String,
    },
    Error {
        message: String,
    },
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResourceDockerSnapshot {
    pub status: ResourceDockerStatus,
    pub containers: Vec<ResourceDockerContainer>,
    #[serde(default)]
    pub truncated: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DockerActionKind {
    Start,
    Stop,
    Restart,
    Pause,
    Unpause,
    Remove,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DockerActionCommand {
    pub command: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct DockerInspectOverride {
    id: String,
    name: Option<String>,
    image: Option<String>,
    state: Option<String>,
}

const DOCKER_UNAVAILABLE_MARKER: &str = "__OXIDE_DOCKER_UNAVAILABLE__";
const DOCKER_ERROR_MARKER: &str = "__OXIDE_DOCKER_ERROR__";

// Generate JSON keys inside the template so legacy PowerShell native argument passing
// cannot strip their quotes. Only fields consumed by this panel cross the SSH channel.
// Docker CLI before 20.10 has no .State in ps templates; inspect supplies the exact state.
macro_rules! docker_ps_format {
    () => { r#"{ {{json `ID`}}:{{json .ID}},{{json `Names`}}:{{json .Names}},{{json `Image`}}:{{json .Image}},{{json `Status`}}:{{json .Status}},{{json `Ports`}}:{{json .Ports}}}"# };
}

macro_rules! docker_inspect_format {
    () => {
        r#"{ {{json `Id`}}:{{json .Id}},{{json `Name`}}:{{json .Name}},{{json `Config`}}:{ {{json `Image`}}:{{json .Config.Image}}},{{json `State`}}:{ {{json `Status`}}:{{json .State.Status}}}}"#
    };
}

// Keep stdout on the record pipeline. Only the bounded stderr summary enters
// the shell, so a failed sudo retry can still report the original error/code.
macro_rules! docker_unix_runner {
    () => {
        concat!(
            "oxide_docker() { msg=$( { docker \"$@\" 2>&1 >&3; printf '\\n__OXIDE_EXIT__\\t%d\\n' \"$?\"; } | LC_ALL=C awk '",
            r#"/^__OXIDE_EXIT__\t/ { rc=$2+0; next } "#,
            r#"NF && (!msg || tolower($0) ~ /permission denied/) { msg=substr($0,1,512); gsub(/[\r\t]/," ",msg) } "#,
            r#"END { print msg; exit rc+0 }'); rc=$?; "#,
            "if [ \"$rc\" -ne 0 ]; then case \"$msg\" in *'permission denied'*|*'Permission denied'*) ",
            "sudo -n docker \"$@\" 2>/dev/null && return 0;; esac; ",
            "printf '%s\\n' \"$msg\" >&2; fi; return \"$rc\"; } 3>&1; "
        )
    };
}

const DOCKER_SAMPLE_COMMAND_UNIX: &str = concat!(
    docker_unix_runner!(),
    "echo '===DOCKER==='; ",
    "if command -v docker >/dev/null 2>&1; then ",
    "oxide_inspect() { oxide_docker inspect --format '",
    docker_inspect_format!(),
    "' \"$@\" </dev/null 2>/dev/null; printf '\\n'; }; ",
    // The fixed template puts ID first. Inspect only IDs from emitted rows;
    // a second ps could see a different inventory or overflow argv.
    "{ oxide_docker ps -a --no-trunc --format '",
    docker_ps_format!(),
    "' || printf '\\n__OXIDE_DOCKER_ERROR__\\t%s\\n' \"$msg\"; } 2>/dev/null | LC_ALL=C awk -v kb=80 '",
    crate::bounded::rows!(),
    r#"/^__OXIDE_DOCKER_ERROR__/ { error=$0; next } "#,
    r#"NF && !full { emit("PS\t" $0); if (!full && split($0,f,"\"")>=4 && f[2]=="ID" && f[4]~/^[0-9a-fA-F]+$/ && length(f[4])<=64) print "ID " f[4] } "#,
    r#"END { finish("DOCKER"); if (error) print error }' | "#,
    r#"{ set --; while IFS= read -r row; do case "$row" in "ID "*) set -- "$@" "${row#ID }"; "#,
    r##"if [ "$#" -eq 50 ]; then oxide_inspect "$@"; set --; fi;; "##,
    r##"*) printf '%s\n' "$row";; esac; done; if [ "$#" -gt 0 ]; then oxide_inspect "$@"; fi; } | LC_ALL=C awk -v kb=100 '"##,
    crate::bounded::rows!(),
    // Inspect is optional: containers may disappear between ps and inspect.
    r#"/^__OXIDE_DOCKER_TRUNCATED__$/ { cut=1; next } "#,
    r#"/^(PS\t|__OXIDE_DOCKER_ERROR__)/ { print; next } NF { emit("INSPECT\t" $0) } END { finish("DOCKER") }'; "#,
    "else echo '__OXIDE_DOCKER_UNAVAILABLE__'; fi; ",
    "echo '===DOCKER_END==='"
);

const DOCKER_SAMPLE_COMMAND_WINDOWS: &str = concat!(
    "Write-Output '===DOCKER===';",
    "if(Get-Command docker -ErrorAction SilentlyContinue){",
    crate::bounded::windows_rows!("DOCKER", "80"),
    "$ids=@();$failure='';& docker ps -a --no-trunc --format '",
    docker_ps_format!(),
    "' 2>&1|ForEach-Object{if($_ -is [System.Management.Automation.ErrorRecord]){",
    "if(!$failure){$failure=([string]$_);$failure=$failure.Substring(0,[Math]::Min(512,$failure.Length))}}",
    "else{Write-OxideRow ('PS'+[char]9+$_);if($script:oxideLeft -ge 0){$ids+=($_|ConvertFrom-Json).ID}}};",
    "if($LASTEXITCODE -eq 0){$script:oxideLeft=100KB;",
    "for($i=0;$i -lt $ids.Count;$i+=50){$batch=$ids[$i..([Math]::Min($i+49,$ids.Count-1))];",
    "& docker inspect --format '",
    docker_inspect_format!(),
    "' @batch 2>$null|ForEach-Object{Write-OxideRow ('INSPECT'+[char]9+$_)}}",
    "}else{Write-Output ('__OXIDE_DOCKER_ERROR__'+[char]9+$failure)}",
    "}else{Write-Output '__OXIDE_DOCKER_UNAVAILABLE__'};",
    "Write-Output '===DOCKER_END===';"
);

pub fn docker_sample_command(os_type: &str) -> &'static str {
    match os_type {
        "Windows" | "windows" => DOCKER_SAMPLE_COMMAND_WINDOWS,
        _ => DOCKER_SAMPLE_COMMAND_UNIX,
    }
}

pub fn parse_docker_snapshot(output: &str) -> ResourceDockerSnapshot {
    let Some(section) = extract_section(output, "DOCKER") else {
        return ResourceDockerSnapshot {
            status: if output.lines().any(|line| line.trim() == "===DOCKER===") {
                ResourceDockerStatus::Incomplete
            } else {
                ResourceDockerStatus::Unknown
            },
            containers: Vec::new(),
            truncated: false,
        };
    };

    let mut truncated = false;
    let mut containers = Vec::new();
    let mut inspect_by_id = HashMap::new();
    for line in section
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
    {
        if line == "__OXIDE_DOCKER_TRUNCATED__" {
            truncated = true;
            continue;
        }
        if line == DOCKER_UNAVAILABLE_MARKER {
            return ResourceDockerSnapshot {
                status: ResourceDockerStatus::Unavailable,
                truncated,
                containers: Vec::new(),
            };
        }
        if let Some(message) = line.strip_prefix(DOCKER_ERROR_MARKER) {
            let lower = message.to_ascii_lowercase();
            let message = clean_error_marker_message(message);
            let daemon_unavailable = !lower.contains("permission denied")
                && (lower.contains("cannot connect to the docker daemon")
                    || lower.contains("is the docker daemon running")
                    || (lower.contains("failed to connect")
                        && lower.contains("docker")
                        && (lower.contains("connection refused")
                            || lower.contains("no such file or directory")))
                    || (lower.contains("open //./pipe/")
                        && lower.contains("the system cannot find the file specified")));
            return ResourceDockerSnapshot {
                status: if daemon_unavailable {
                    ResourceDockerStatus::DaemonUnavailable { message }
                } else {
                    ResourceDockerStatus::Error { message }
                },
                truncated,
                containers: Vec::new(),
            };
        }
        if let Some(inspect) = parse_docker_inspect_line(line) {
            inspect_by_id.insert(inspect.id.clone(), inspect);
            continue;
        }
        if let Some(container) = parse_docker_container_line(line) {
            containers.push(container);
        }
    }
    apply_docker_inspect_overrides(&mut containers, &inspect_by_id);

    ResourceDockerSnapshot {
        status: ResourceDockerStatus::Available,
        containers,
        truncated,
    }
}

pub fn build_docker_action_command(
    os_type: &str,
    container_id: &str,
    action: DockerActionKind,
) -> Result<DockerActionCommand, String> {
    let container_id = validated_container_id(container_id)?;
    let operation = match action {
        DockerActionKind::Start => "start",
        DockerActionKind::Stop => "stop",
        DockerActionKind::Restart => "restart",
        DockerActionKind::Pause => "pause",
        DockerActionKind::Unpause => "unpause",
        DockerActionKind::Remove => "rm",
    };
    let command = build_docker_cli_command(os_type, operation, container_id);
    Ok(DockerActionCommand { command })
}

fn build_docker_cli_command(os_type: &str, operation: &str, container_id: &str) -> String {
    match os_type {
        "Windows" | "windows" => format!(
            "powershell -NoProfile -ExecutionPolicy Bypass -Command \"docker {operation} {container_id}\""
        ),
        _ => crate::shell::posix_shell_command(&format!(
            "{}oxide_docker {operation} {container_id} 2>&1",
            docker_unix_runner!()
        )),
    }
}

fn parse_docker_container_line(line: &str) -> Option<ResourceDockerContainer> {
    let line = line.strip_prefix("PS\t").unwrap_or(line);
    if line.starts_with("INSPECT\t") {
        return None;
    }

    if let Some(container) = parse_docker_container_json_line(line) {
        return Some(container);
    }

    let parts = line.splitn(6, '\t').collect::<Vec<_>>();
    if parts.len() < 5 {
        return None;
    }
    let id = parts[0].trim();
    if id.is_empty() {
        return None;
    }
    Some(ResourceDockerContainer {
        id: id.to_string(),
        name: clean_container_field(parts[1]).unwrap_or_else(|| id.to_string()),
        image: clean_container_field(parts[2]).unwrap_or_else(|| "-".to_string()),
        state: clean_container_field(parts[3]).unwrap_or_else(|| "unknown".to_string()),
        status: clean_container_field(parts[4]).unwrap_or_else(|| "-".to_string()),
        ports: parts.get(5).and_then(|value| clean_container_field(value)),
    })
}

fn parse_docker_inspect_line(line: &str) -> Option<DockerInspectOverride> {
    let payload = line.strip_prefix("INSPECT\t")?;
    let value = serde_json::from_str::<serde_json::Value>(payload).ok()?;
    let id = clean_json_container_field(&value, "Id")
        .or_else(|| clean_json_container_field(&value, "ID"))?;
    if id.is_empty() {
        return None;
    }

    let name = clean_json_container_field(&value, "Name").map(clean_container_name);
    let image = value
        .get("Config")
        .and_then(|config| clean_json_container_field(config, "Image"))
        .or_else(|| clean_json_container_field(&value, "Image"));

    let state = value
        .get("State")
        .and_then(|state| clean_json_container_field(state, "Status"));

    Some(DockerInspectOverride {
        id,
        name,
        image,
        state,
    })
}

fn parse_docker_container_json_line(line: &str) -> Option<ResourceDockerContainer> {
    let value = serde_json::from_str::<serde_json::Value>(line).ok()?;
    let id = clean_json_container_field(&value, "ID")
        .or_else(|| clean_json_container_field(&value, "IDFull"))?;
    if id.is_empty() {
        return None;
    }

    let status = clean_json_container_field(&value, "Status").unwrap_or_else(|| "-".to_string());
    let state = clean_json_container_field(&value, "State")
        .unwrap_or_else(|| docker_state_from_status(&status).to_string());
    Some(ResourceDockerContainer {
        id: id.to_string(),
        name: clean_json_container_field(&value, "Names")
            .or_else(|| clean_json_container_field(&value, "Name"))
            .map(clean_container_name)
            .unwrap_or_else(|| id.to_string()),
        image: clean_json_container_field(&value, "Image").unwrap_or_else(|| "-".to_string()),
        state,
        status,
        ports: clean_json_container_field(&value, "Ports"),
    })
}

fn docker_state_from_status(status: &str) -> &'static str {
    // Inspect can fail independently of ps, for example if a container disappears mid-sample.
    match status.split_whitespace().next() {
        Some("Up") if status.ends_with("(Paused)") => "paused",
        Some("Up") => "running",
        Some("Restarting") => "restarting",
        Some("Exited") => "exited",
        Some("Created") => "created",
        Some("Dead") => "dead",
        _ if status == "Removal In Progress" => "removing",
        _ => "unknown",
    }
}

fn apply_docker_inspect_overrides(
    containers: &mut [ResourceDockerContainer],
    inspect_by_id: &HashMap<String, DockerInspectOverride>,
) {
    for container in containers {
        let Some(inspect) = docker_inspect_for_container(container, inspect_by_id) else {
            continue;
        };
        if let Some(name) = inspect.name.as_ref() {
            container.name = name.clone();
        }
        if let Some(image) = inspect.image.as_ref() {
            container.image = image.clone();
        }
        if let Some(state) = inspect.state.as_ref() {
            container.state = state.clone();
        }
    }
}

fn docker_inspect_for_container<'a>(
    container: &ResourceDockerContainer,
    inspect_by_id: &'a HashMap<String, DockerInspectOverride>,
) -> Option<&'a DockerInspectOverride> {
    inspect_by_id.get(&container.id).or_else(|| {
        inspect_by_id
            .iter()
            .find(|(id, _)| id.starts_with(&container.id) || container.id.starts_with(id.as_str()))
            .map(|(_, inspect)| inspect)
    })
}

pub(crate) fn validated_container_id(container_id: &str) -> Result<&str, String> {
    let container_id = container_id.trim();
    if container_id.len() < 12
        || !container_id
            .chars()
            .all(|character| character.is_ascii_hexdigit())
    {
        return Err("Invalid Docker container id.".to_string());
    }
    Ok(container_id)
}

fn clean_container_field(value: &str) -> Option<String> {
    let value = value.trim();
    if value.is_empty() || value.chars().all(|character| character == '.') {
        return None;
    }
    Some(value.to_string())
}

fn clean_json_container_field(value: &serde_json::Value, key: &str) -> Option<String> {
    value
        .get(key)
        .and_then(serde_json::Value::as_str)
        .and_then(clean_container_field)
}

fn clean_container_name(value: String) -> String {
    value.trim_start_matches('/').to_string()
}

fn clean_error_marker_message(value: &str) -> String {
    let value = value.trim_start_matches('\t').trim();
    if value.is_empty() {
        "Docker command failed.".to_string()
    } else {
        value.chars().take(180).collect()
    }
}

fn extract_section<'a>(output: &'a str, name: &str) -> Option<&'a str> {
    let start = format!("==={name}===");
    let end = format!("==={name}_END===");
    // Match whole lines: PTY command echo and JSON string values may contain marker text.
    let mut section_start = None;
    let mut offset = 0;
    for line in output.split_inclusive('\n') {
        if line.trim() == start {
            section_start = Some(offset + line.len());
        } else if line.trim() == end {
            return section_start.map(|start| output[start..offset].trim());
        }
        offset += line.len();
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    fn write_docker_stub_dir(tag: &str, docker_body: &str, sudo_body: &str) -> std::path::PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("oxide-docker-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for (name, body) in [("docker", docker_body), ("sudo", sudo_body)] {
            let path = dir.join(name);
            std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        dir
    }

    #[cfg(unix)]
    #[test]
    fn docker_commands_preserve_original_failure_when_sudo_cannot_help() {
        for (index, error) in [
            "Cannot connect to the Docker daemon at unix:///var/run/docker.sock. Is the docker daemon running?",
            "permission denied while trying to connect to the Docker daemon socket",
        ]
        .into_iter()
        .enumerate()
        {
            let stub_dir = write_docker_stub_dir(
                &format!("preserve-{index}"),
                &format!("printf '%s\\n' '{error}' >&2; exit 17"),
                "printf '%s\\n' 'sudo: a password is required' >&2; exit 1",
            );
            let path = format!(
                "{}:{}",
                stub_dir.display(),
                std::env::var_os("PATH")
                    .unwrap_or_default()
                    .to_string_lossy()
            );
            for (kind, command) in [
                ("sample", docker_sample_command("Linux").to_string()),
                (
                    "action",
                    build_docker_action_command("Linux", "abc123def456", DockerActionKind::Restart)
                        .unwrap()
                        .command,
                ),
            ] {
                let output = std::process::Command::new("sh")
                    .args(["-c", &command])
                    .env("PATH", &path)
                    .output()
                    .unwrap();
                let stdout = String::from_utf8(output.stdout).unwrap();
                let stderr = String::from_utf8(output.stderr).unwrap();
                assert!(stdout.contains(error), "{kind}: {stdout}");
                assert!(!stdout.contains("sudo:"), "{kind}: {stdout}");
                assert_eq!(stderr, "", "{kind}");
                assert_eq!(
                    output.status.code(),
                    Some(if kind == "sample" { 0 } else { 17 }),
                    "{kind}"
                );
            }
            let _ = std::fs::remove_dir_all(&stub_dir);
        }
    }

    #[cfg(unix)]
    #[test]
    fn docker_commands_retry_only_permission_errors() {
        for (index, (error, expected_sudo)) in [
            (
                "Cannot connect to the Docker daemon. Is the docker daemon running?",
                false,
            ),
            ("Error response from daemon: container is restarting", false),
            (
                "permission denied while trying to connect to the Docker daemon socket",
                true,
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let stub_dir = write_docker_stub_dir(
                &format!("retry-{index}"),
                &format!("printf '%s\\n' '{error}' >&2; exit 17"),
                "printf '%s\\n' 'sudo succeeded'",
            );
            let path = format!(
                "{}:{}",
                stub_dir.display(),
                std::env::var_os("PATH")
                    .unwrap_or_default()
                    .to_string_lossy()
            );
            for command in [
                docker_sample_command("Linux").to_string(),
                build_docker_action_command("Linux", "abc123def456", DockerActionKind::Restart)
                    .unwrap()
                    .command,
            ] {
                let output = std::process::Command::new("sh")
                    .args(["-c", &command])
                    .env("PATH", &path)
                    .output()
                    .unwrap();
                let stdout = String::from_utf8(output.stdout).unwrap();
                assert_eq!(
                    stdout.contains("sudo succeeded"),
                    expected_sudo,
                    "{error}: {stdout}"
                );
                assert_eq!(stdout.contains(error), !expected_sudo, "{error}: {stdout}");
            }
            let _ = std::fs::remove_dir_all(&stub_dir);
        }
    }

    #[cfg(unix)]
    #[test]
    fn docker_bounds_permission_retry_and_inspects_only_visible_ids() {
        let stdout = crate::bounded::capture(
            docker_sample_command("Linux"),
            r##"docker() { echo 'permission denied' >&2; return 17; }
            sudo() {
                [ "$1 $2" = "-n docker" ] || return 1
                case "$3" in
                    ps) awk 'BEGIN { for(i=1;i<=8000;i++) printf "{\"ID\":\"%012d\",\"Status\":\"Up\"}\n",i }';;
                    inspect) shift 5; [ "$#" -le 50 ] || return 2
                        for id do printf '{"Id":"%s","State":{"Status":"paused"}}\n' "$id"; done;;
                esac
            }"##,
            "DOCKER",
        );
        let snapshot = parse_docker_snapshot(&stdout);
        assert!(snapshot.truncated);
        assert!((51..8000).contains(&snapshot.containers.len()));
        assert_eq!(snapshot.containers[50].state, "paused");
        assert_eq!(snapshot.containers.len(), stdout.matches("PS\t").count());
        let inspected = stdout.matches("INSPECT\t").count();
        assert!(inspected < snapshot.containers.len());
        assert_eq!(
            snapshot
                .containers
                .iter()
                .filter(|c| c.state == "paused")
                .count(),
            inspected
        );
        assert_eq!(snapshot.containers.last().unwrap().state, "running");
    }

    #[test]
    fn docker_parser_preserves_container_fields_and_applies_inspect_overrides() {
        for (case, output, expected) in [
            (
                "tab rows",
                "===DOCKER===\nabc123def456\tweb\tnginx:alpine\trunning\tUp 2 minutes\t0.0.0.0:80->80/tcp\nfff111eee222\tdb\tpostgres:16\texited\tExited (0) 1 hour ago\t\n===DOCKER_END===",
                vec![
                    (
                        "abc123def456",
                        "web",
                        "nginx:alpine",
                        "running",
                        "Up 2 minutes",
                        Some("0.0.0.0:80->80/tcp"),
                    ),
                    (
                        "fff111eee222",
                        "db",
                        "postgres:16",
                        "exited",
                        "Exited (0) 1 hour ago",
                        None,
                    ),
                ],
            ),
            (
                "JSON rows",
                concat!(
                    "===DOCKER===\n",
                    "PS\t{\"ID\":\"abc123def4567890\",\"Names\":\"oxideterm-cloud-sync\",\"Image\":\"ghcr.io/analyse-decircuit/oxideterm-cloud-sync:latest\",\"State\":\"running\",\"Status\":\"Up 7 weeks\",\"Ports\":\"0.0.0.0:8730->8730/tcp\"}\n",
                    "PS\t{\"ID\":\"fff111eee2223334\",\"Names\":\"postgres-data\",\"Image\":\"postgres:16\",\"State\":\"exited\",\"Status\":\"Exited (0) 3 months ago\",\"Ports\":\"\"}\n",
                    "===DOCKER_END===",
                ),
                vec![
                    (
                        "abc123def4567890",
                        "oxideterm-cloud-sync",
                        "ghcr.io/analyse-decircuit/oxideterm-cloud-sync:latest",
                        "running",
                        "Up 7 weeks",
                        Some("0.0.0.0:8730->8730/tcp"),
                    ),
                    (
                        "fff111eee2223334",
                        "postgres-data",
                        "postgres:16",
                        "exited",
                        "Exited (0) 3 months ago",
                        None,
                    ),
                ],
            ),
            (
                "inspect overrides",
                concat!(
                    "===DOCKER===\n",
                    "PS\t{\"ID\":\"abc123def4567890\",\"Names\":\"...\",\"Image\":\"...\",\"State\":\"running\",\"Status\":\"Up 7 weeks\",\"Ports\":\"127.0.0.1:2375->2375/tcp\"}\n",
                    "INSPECT\t{\"Id\":\"abc123def4567890\",\"Name\":\"/oxideterm-cloud-sync\",\"Config\":{\"Image\":\"ghcr.io/analyse-decircuit/oxideterm-cloud-sync:latest\"},\"State\":{\"Status\":\"paused\"}}\n",
                    "===DOCKER_END===",
                ),
                vec![(
                    "abc123def4567890",
                    "oxideterm-cloud-sync",
                    "ghcr.io/analyse-decircuit/oxideterm-cloud-sync:latest",
                    "paused",
                    "Up 7 weeks",
                    Some("127.0.0.1:2375->2375/tcp"),
                )],
            ),
        ] {
            let snapshot = parse_docker_snapshot(output);
            assert_eq!(snapshot.status, ResourceDockerStatus::Available, "{case}");
            assert_eq!(
                snapshot
                    .containers
                    .iter()
                    .map(|container| (
                        container.id.as_str(),
                        container.name.as_str(),
                        container.image.as_str(),
                        container.state.as_str(),
                        container.status.as_str(),
                        container.ports.as_deref(),
                    ))
                    .collect::<Vec<_>>(),
                expected,
                "{case}"
            );
        }
    }

    #[test]
    fn docker_status_text_resolves_container_state() {
        for (status, state) in [
            ("Up 2 hours", "running"),
            ("Up 2 hours (healthy)", "running"),
            ("Up 2 hours (unhealthy)", "running"),
            ("Up 2 hours (Paused)", "paused"),
            ("Restarting (1) 5 seconds ago", "restarting"),
            ("Exited (0) 3 days ago", "exited"),
            ("Created", "created"),
            ("Removal In Progress", "removing"),
            ("Dead", "dead"),
            ("", "unknown"),
            ("Unexpected status", "unknown"),
        ] {
            let output = format!(
                "===DOCKER===\nPS\t{{\"ID\":\"abc123def456\",\"Names\":\"web\",\"Image\":\"nginx:alpine\",\"Status\":{}}}\n===DOCKER_END===",
                serde_json::to_string(status).unwrap(),
            );
            let snapshot = parse_docker_snapshot(&output);
            assert_eq!(
                snapshot.containers,
                vec![ResourceDockerContainer {
                    id: "abc123def456".into(),
                    name: "web".into(),
                    image: "nginx:alpine".into(),
                    state: state.into(),
                    status: if status.is_empty() { "-" } else { status }.into(),
                    ports: None,
                }],
                "{status}"
            );
        }
    }

    #[test]
    fn docker_parser_reports_unavailable_and_errors() {
        for output in [
            "===DOCKER===\nPS\t{\"ID\":\"abc123def456\",\"Names\":\"web\"}\n",
            "===DOCKER===\nPS\t{\"ID\":\"abc123def456\",\"Names\":\"===DOCKER_END===\"}\n",
        ] {
            let snapshot = parse_docker_snapshot(output);
            assert_eq!(snapshot.status, ResourceDockerStatus::Incomplete);
            assert!(snapshot.containers.is_empty());
        }
        assert_eq!(
            parse_docker_snapshot("echo '===DOCKER==='; echo '===DOCKER_END==='\n").status,
            ResourceDockerStatus::Unknown
        );
        assert_eq!(
            parse_docker_snapshot("===DOCKER===\n===DOCKER_END===\n").status,
            ResourceDockerStatus::Available
        );
        assert_eq!(
            parse_docker_snapshot("===DOCKER===\n__OXIDE_DOCKER_UNAVAILABLE__\n===DOCKER_END===")
                .status,
            ResourceDockerStatus::Unavailable
        );
        assert_eq!(
            parse_docker_snapshot(
                "===DOCKER===\n__OXIDE_DOCKER_ERROR__\tpermission denied\n===DOCKER_END==="
            )
            .status,
            ResourceDockerStatus::Error {
                message: "permission denied".to_string()
            }
        );
        for (error, unavailable) in [
            (
                "Cannot connect to the Docker daemon at unix:///var/run/docker.sock. Is the docker daemon running?",
                true,
            ),
            (
                "failed to connect to the docker API at unix:///var/run/docker.sock; check if the path is correct and if the daemon is running: dial unix /var/run/docker.sock: connect: no such file or directory",
                true,
            ),
            (
                "failed to connect to the docker API at unix:///run/docker.sock: dial unix /run/docker.sock: connect: connection refused",
                true,
            ),
            (
                "error during connect: Get http://example: open //./pipe/dockerDesktopLinuxEngine: The system cannot find the file specified.",
                true,
            ),
            (
                "permission denied while trying to connect to the Docker daemon socket",
                false,
            ),
            (
                "Cannot connect to the Docker daemon: permission denied",
                false,
            ),
            (
                "Error response from daemon: client version is too old",
                false,
            ),
        ] {
            let output = format!("===DOCKER===\n__OXIDE_DOCKER_ERROR__\t{error}\n===DOCKER_END===");
            let expected_message = error.chars().take(180).collect();
            assert_eq!(
                parse_docker_snapshot(&output).status,
                if unavailable {
                    ResourceDockerStatus::DaemonUnavailable {
                        message: expected_message,
                    }
                } else {
                    ResourceDockerStatus::Error {
                        message: expected_message,
                    }
                },
                "{error}"
            );
        }
    }

    #[test]
    fn docker_actions_validate_container_ids() {
        assert!(
            build_docker_action_command("Linux", "abc123def456", DockerActionKind::Restart)
                .unwrap()
                .command
                .contains("docker restart abc123def456")
        );
        assert!(
            build_docker_action_command("Linux", "abc123;rm -rf /", DockerActionKind::Stop)
                .is_err()
        );
        let pause =
            build_docker_action_command("Linux", "abc123def456", DockerActionKind::Pause).unwrap();
        assert!(pause.command.contains("docker pause abc123def456"));
        let remove =
            build_docker_action_command("Linux", "abc123def456", DockerActionKind::Remove).unwrap();
        assert!(remove.command.contains("docker rm abc123def456"));
    }

    #[test]
    fn docker_sample_command_keeps_machine_readable_format() {
        for os in ["Linux", "Windows"] {
            let command = docker_sample_command(os);
            assert!(
                !command.contains("{{json .}}"),
                "{os}: do not collect full configs or labels"
            );
            assert!(command.contains(r#"docker ps -a --no-trunc --format '{ {{json `ID`}}:{{json .ID}},{{json `Names`}}:{{json .Names}},{{json `Image`}}:{{json .Image}},{{json `Status`}}:{{json .Status}},{{json `Ports`}}:{{json .Ports}}}'"#));
            assert!(command.contains(r#"docker inspect --format '{ {{json `Id`}}:{{json .Id}},{{json `Name`}}:{{json .Name}},{{json `Config`}}:{ {{json `Image`}}:{{json .Config.Image}}},{{json `State`}}:{ {{json `Status`}}:{{json .State.Status}}}}'"#));
        }
    }
}
