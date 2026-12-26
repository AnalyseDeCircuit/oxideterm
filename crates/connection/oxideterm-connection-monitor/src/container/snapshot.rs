// Copyright (C) 2026 jaime.su
// SPDX-License-Identifier: GPL-3.0-only

//! Snapshot command generation.
//!
//! One remote exec fills the whole inventory: containers first (the fast,
//! frequently changing part) followed by images, volumes, networks and — on
//! Podman — pods. Each section is capped so a host with thousands of images
//! cannot flood the delivery channel. Output never leaves the host's shell: it
//! is parsed by [`crate::container::parse_snapshot`] on the app side.

use crate::container::engine::ContainerEngine;
use crate::container::instance::ContainerInstance;

/// Only the unprivileged parent reads refresh requests. Keep all sudo calls
/// under that same parent for non-PTY timestamps; never elevate a shell, read
/// a command from stdin or inherit an endpoint chosen by discovery.
#[cfg(not(target_family = "wasm"))]
pub fn docker_monitor_command(nonce: u128) -> String {
    let script = r#"LC_ALL=C; export LC_ALL
sudo -S -p 'oxide-password-NONCE' -- docker -H unix:///var/run/docker.sock version --format '{{.Server.Version}}' >/dev/null || exit 41
while :; do
  echo '===CONTAINER==='
  sudo -n -- docker -H unix:///var/run/docker.sock ps -a --no-trunc --format 'CTR\t{"ID":{{json .ID}},"Names":{{json .Names}},"Image":{{json .Image}},"Status":{{json .Status}},"Ports":{{json .Ports}}}' </dev/null || exit 42
  echo '===CONTAINER_END==='
  echo '===CONTAINER_STATS==='
  sudo -n -- docker -H unix:///var/run/docker.sock stats --no-stream --format 'STAT\tFIELDS' </dev/null || exit 43
  echo '===CONTAINER_STATS_END==='
  echo 'oxide-end-NONCE'
  IFS= read -r request && [ "$request" = refresh ] || exit 0
done"#;
    crate::shell::posix_shell_command(
        &script
            .replace("NONCE", &nonce.to_string())
            .replace("FIELDS", super::stats::DOCKER_STATS_FIELDS)
            .replace("\\t", "\t"),
    )
}

pub fn snapshot_command(os_type: &str, instance: &ContainerInstance) -> Result<String, String> {
    let prefix = instance.cli_prefix()?;
    let posix = posix_snapshot(instance, &prefix);
    Ok(wrap_for_host(os_type, &posix))
}

/// Background sampling only needs the container list: it runs on a short
/// cadence, so pulling images, volumes, networks and pods every tick would
/// multiply remote I/O for data the panel already fetches on demand.
pub fn containers_command(os_type: &str, instance: &ContainerInstance) -> Result<String, String> {
    let prefix = instance.cli_prefix()?;
    let mut script = String::new();
    script.push_str(&container_section(instance, &prefix));
    script.push_str("echo '===CONTAINER_END==='");
    Ok(wrap_for_host(os_type, &script))
}

fn wrap_for_host(os_type: &str, posix: &str) -> String {
    match os_type {
        "Windows" | "windows" => crate::container::windows::posix_via_bash(
            posix,
            "CONTAINER",
            "Git Bash (bash.exe) not found",
        ),
        _ => crate::shell::posix_shell_command(posix),
    }
}

/// Records stay one-per-line on every engine: Docker and `nerdctl` project
/// `{{json .}}`, Podman appends explicit columns to the same projection, and
/// `wslc` accepts only the `json` keyword. Arrays are also accepted by the
/// reader, but they are never the projection here because their pretty-printed
/// lines cannot be capped without cutting a record.
fn posix_snapshot(instance: &ContainerInstance, prefix: &str) -> String {
    let mut script = container_section(instance, prefix);
    let pods = instance.engine.supports_pods();
    // Every list reports its own exit code, so a failed inventory is surfaced
    // as an error instead of being piped through `awk` as an empty one.
    script.push_str(&list_section(
        prefix,
        "images",
        list_projection(instance),
        300,
        "IMG",
        "images",
    ));
    script.push_str(&list_section(
        prefix,
        "volume ls",
        list_projection(instance),
        300,
        "VOL",
        "volumes",
    ));
    script.push_str(&list_section(
        prefix,
        "network ls",
        list_projection(instance),
        300,
        "NET",
        "networks",
    ));
    if pods {
        script.push_str(&list_section(
            prefix,
            "pod ps",
            pod_format(),
            200,
            "POD",
            "pods",
        ));
    }
    script.push_str("echo '===CONTAINER_END==='");
    script
}

/// Drain the whole pipe to preserve exit status but retain only the bounded prefix.
fn capped_capture(command: &str, variable: &str, limit: usize) -> String {
    format!(
        r#"oxide_{variable}=$( ( {command} 2>/dev/null; oxide_{variable}_rc=$?; printf '\n:%s\n' "$oxide_{variable}_rc" ) | LC_ALL=C awk 'NR>1 && NR<={limit}+1 && length(last)>0 {{n+=length(last)+1; if(n<=2097152) print last; else overflow=1}} {{last=$0}} END {{if (overflow) print ":125"; else print last}}' ); oxide_{variable}_rc=${{oxide_{variable}##*:}}; oxide_{variable}=${{oxide_{variable}%:*}}; "#
    )
}

/// The container section shared by the full snapshot and the sampling command.
fn container_section(instance: &ContainerInstance, prefix: &str) -> String {
    let program = instance.engine.program();
    let mut script = String::new();
    script.push_str("echo '===CONTAINER==='; ");
    // One compact object per line keeps the 500-row cap from cutting a record;
    // Podman adds status, ports and the running age because its `{{json .}}`
    // leaves them empty.
    script.push_str(&format!("if command -v {program} >/dev/null 2>&1; then "));
    script.push_str(&capped_capture(
        &format!("{prefix} ps -a --no-trunc {}", row_format(instance)),
        "ctr",
        500,
    ));
    script.push_str("if [ \"$oxide_ctr_rc\" -eq 0 ]; then printf '%s' \"$oxide_ctr\" | awk 'NF {print \"CTR\\t\" $0}'; ");
    if !instance.engine.supports_pods() {
        // Docker's `ps` context has no host PID; one batched `inspect` maps the
        // listed ids. It is best effort: a CLI without `inspect --format`
        // leaves the rows without a PID instead of failing the whole snapshot.
        script.push_str(&pid_section(prefix));
    }
    script.push_str(
        "else printf 'ERR\\t%s\\n' \"$(printf '%s' \"$oxide_ctr\" | head -n 1 | tr '\\t' ' ')\"; fi; ",
    );
    script.push_str(&format!(
        "else printf 'UNAVAILABLE\\t%s\\n' '{program} CLI not found'; fi; "
    ));
    script
}

/// One inventory list. The engine output is captured first so its exit code
/// decides between capped rows and an explicit section error; piping the
/// command straight into `awk` would report a failed listing as empty.
fn list_section(
    prefix: &str,
    command: &str,
    projection: &str,
    limit: usize,
    row: &str,
    name: &str,
) -> String {
    let variable = row.to_ascii_lowercase();
    let mut script = capped_capture(
        &format!("{prefix} {command} {projection}"),
        &variable,
        limit,
    );
    script.push_str(&format!(
        "if [ \"$oxide_{variable}_rc\" -eq 0 ]; then \
         printf '%s' \"$oxide_{variable}\" | awk 'NF {{print \"{row}\\t\" $0}}'; \
         else printf 'SECERR\\t{name}\\t%s\\n' \"$oxide_{variable}_rc\"; fi; "
    ));
    script
}

/// Podman projects empty `Status`/`Ports` through `{{json .}}`, so the extra
/// columns supply them. Docker and `nerdctl` keep the explicit template because
/// the `json` format keyword only exists in CLI 23.0+, while `{{json .}}` works
/// back to 19.03; `wslc` is the opposite and rejects a template. `nerdctl`'s
/// `ps` context has no `State`/`RunningFor`, so its state is derived from the
/// status line and the creation column stays unused.
fn row_format(instance: &ContainerInstance) -> &'static str {
    match instance.engine {
        ContainerEngine::Podman => {
            "--format '{{json .}}\\t{{.Status}}\\t{{.Ports}}\\t{{.RunningFor}}\\t{{.Pid}}'"
        }
        ContainerEngine::Docker | ContainerEngine::Nerdctl => "--format '{{json .}}'",
        ContainerEngine::Wslc => "--format json",
    }
}

/// Images, volumes and networks share one projection: `{{json .}}` reaches
/// back to Docker 19.03, while `wslc` is the opposite and rejects a template.
fn list_projection(instance: &ContainerInstance) -> &'static str {
    match instance.engine {
        ContainerEngine::Podman | ContainerEngine::Docker | ContainerEngine::Nerdctl => {
            "--format '{{json .}}'"
        }
        ContainerEngine::Wslc => "--format json",
    }
}

fn pod_format() -> &'static str {
    "--format '{{json .}}\\t{{.Created}}'"
}

/// Maps every listed container to its host-side init PID. Podman exposes the
/// PID in the `ps` template; Docker only reports it through `inspect`, so the
/// ids are inspected in one call and `0` (stopped containers) is dropped.
fn pid_section(prefix: &str) -> String {
    format!(
        r#"oxide_ids=$(printf '%s' "$oxide_ctr" | awk -F'"' '{{for (i=2;i+2<=NF;i+=2) if (tolower($i)=="id" && $(i+1) ~ /^[[:space:]]*:[[:space:]]*$/ && $(i+2) ~ /^[0-9a-fA-F]+$/ && length($(i+2))>=12 && length($(i+2))<=64) {{print $(i+2);break}}}}'); if [ -n "$oxide_ids" ]; then {prefix} inspect --format '{{{{.Id}}}} {{{{.State.Pid}}}}' $oxide_ids 2>/dev/null | awk 'NR<=500 && NF >= 2 && $2 != 0 {{print "PID\t" $1 "\t" $2}}'; fi; "#
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::container::engine::ContainerEngine;
    use crate::container::transport::ContainerTransport;

    fn instance(engine: ContainerEngine, transport: ContainerTransport) -> ContainerInstance {
        ContainerInstance::new(engine, transport, Some("1.0.0"))
    }

    #[test]
    fn docker_snapshots_carry_a_batched_host_pid_map() {
        let script = crate::shell::decoded_posix_script(
            &snapshot_command(
                "Linux",
                &instance(ContainerEngine::Docker, ContainerTransport::Cli),
            )
            .unwrap(),
        );
        assert!(script.contains("inspect --format '{{.Id}} {{.State.Pid}}'"));
        assert!(script.contains("PID\\t"));
        assert!(!script.contains("ps -aq"));
        // Podman reads the pid from the ps template instead of inspecting.
        let podman = crate::shell::decoded_posix_script(
            &snapshot_command(
                "Linux",
                &instance(
                    ContainerEngine::Podman,
                    ContainerTransport::Socket {
                        endpoint: "unix:///run/user/1000/podman/podman.sock".into(),
                    },
                ),
            )
            .unwrap(),
        );
        assert!(podman.contains("\\t{{.Pid}}'"));
        assert!(!podman.contains("inspect --format"));
    }

    #[test]
    fn failed_inventory_lists_report_their_exit_code() {
        let script = snapshot_command(
            "Linux",
            &instance(ContainerEngine::Docker, ContainerTransport::Cli),
        )
        .unwrap();
        for name in ["images", "volumes", "networks"] {
            assert!(
                script.contains(&format!("SECERR\\t{name}\\t%s")),
                "missing marker for {name}"
            );
        }
        // Docker has no pods, so no pod marker is generated for it.
        assert!(!script.contains("SECERR\\tpods"));
        // The exit code comes from the engine, not from `awk` at the end of a
        // pipe, which always succeeds.
        assert!(script.contains("oxide_img_rc=$?"));
        assert!(script.contains("oxide_vol_rc=$?"));
        #[cfg(unix)]
        {
            let fixture = r#"docker() {
                case "$1" in
                    ps) printf '%s\n' '{"ID":"123456789abc","Names":"web"}' ;;
                    inspect) [ "$4" = 123456789abc ] && printf '123456789abc 42\n' ;;
                    images) return 17 ;;
                    volume) awk 'BEGIN{for(i=1;i<=600;i++) print i}' ;;
                    network) printf 'bridge' ;;
                esac
            }"#;
            let result = std::process::Command::new("sh")
                .arg("-c")
                .arg(format!(
                    "{fixture}\n{}",
                    crate::shell::decoded_posix_script(&script)
                ))
                .output()
                .unwrap();
            assert!(
                result.status.success(),
                "{}",
                String::from_utf8_lossy(&result.stderr)
            );
            let rows = String::from_utf8(result.stdout).unwrap();
            assert!(rows.lines().any(|row| row == "PID\t123456789abc\t42"));
            assert!(rows.lines().any(|row| row == "SECERR\timages\t17"));
            assert!(rows.lines().any(|row| row == "NET\tbridge"));
            assert!(rows.lines().any(|row| row == "VOL\t300"));
            assert!(!rows.lines().any(|row| row == "VOL\t301"));
        }
        // The single round trip is preserved: one section pair only.
        assert_eq!(script.matches("===CONTAINER===").count(), 1);
        assert_eq!(script.matches("===CONTAINER_END===").count(), 1);
    }

    #[test]
    fn podman_snapshot_reports_failed_pods_too() {
        let script = snapshot_command(
            "Linux",
            &instance(ContainerEngine::Podman, ContainerTransport::Cli),
        )
        .unwrap();
        assert!(script.contains("SECERR\\tpods\\t%s"));
        assert!(script.contains("oxide_pod_rc=$?"));
    }

    #[test]
    fn docker_snapshot_uses_the_json_projection_and_socket_endpoint() {
        let script = crate::shell::decoded_posix_script(
            &snapshot_command(
                "Linux",
                &instance(
                    ContainerEngine::Docker,
                    ContainerTransport::Socket {
                        endpoint: "unix:///var/run/docker.sock".into(),
                    },
                ),
            )
            .unwrap(),
        );
        // Docker keeps the explicit template: the `json` keyword needs CLI 23.0.
        assert!(script.contains(
            "docker -H 'unix:///var/run/docker.sock' ps -a --no-trunc --format '{{json .}}'"
        ));
        assert!(script.contains("images --format '{{json .}}'"));
        assert!(script.contains("volume ls --format '{{json .}}'"));
        assert!(script.contains("network ls --format '{{json .}}'"));
        assert!(!script.contains("pod ps"));
        assert!(script.contains("UNAVAILABLE"));
        assert!(script.contains("===CONTAINER_END==="));
    }

    #[cfg(all(unix, not(target_family = "wasm")))]
    #[test]
    fn docker_monitor_limits_sudo_to_discovery_and_read_only_refreshes() {
        use std::io::Write;
        use std::process::{Command, Stdio};

        // Exercise the actual remote loop. Only the external sudo executable
        // is replaced, so the test cannot touch a local daemon or sudo cache.
        let script = crate::shell::decoded_posix_script(&docker_monitor_command(42));
        let fixture = r#"
sudo() {
    case "$*" in
        '-S -p oxide-password-42 -- docker -H unix:///var/run/docker.sock version --format {{.Server.Version}}')
            echo prompt >&2
            IFS= read -r reply && [ "$reply" = 'test input' ] || return 1 ;;
        '-n -- docker -H unix:///var/run/docker.sock ps -a --no-trunc --format CTR'*)
            printf 'CTR\t{"ID":"abc123","Names":"web","Image":"nginx","Status":"Up 2 hours"}\n' ;;
        '-n -- docker -H unix:///var/run/docker.sock stats --no-stream --format STAT'*)
            printf 'STAT\tabc123\tweb\t3.5%%\t42MiB / 1GiB\t4%%\t0B\t0B\t2\n' ;;
        *) echo forbidden >&2; return 1 ;;
    esac
}
"#;
        let mut child = Command::new("/bin/sh")
            .args(["-c", &format!("{fixture}{script}")])
            .env_clear()
            .env("PATH", "/nonexistent")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(b"test input\nrefresh\necho forbidden\nrefresh\n")
            .unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success());
        assert_eq!(output.stderr, b"prompt\n");
        let stdout = String::from_utf8(output.stdout).unwrap();
        let frames = stdout
            .split_terminator("oxide-end-42\n")
            .collect::<Vec<_>>();
        assert_eq!(frames.len(), 2);
        for frame in frames {
            let inventory = crate::container::parse_snapshot(frame);
            assert_eq!(inventory.containers[0].name, "web");
            let stats = crate::container::parse_stats(frame).unwrap();
            assert_eq!(stats[0].cpu_percent, "3.5%");
            assert_eq!(stats[0].mem_usage, "42MiB / 1GiB");
        }
    }

    #[test]
    fn podman_snapshot_uses_compact_rows_and_pods() {
        let script = crate::shell::decoded_posix_script(
            &snapshot_command(
                "Linux",
                &instance(
                    ContainerEngine::Podman,
                    ContainerTransport::Socket {
                        endpoint: "unix:///run/user/1000/podman/podman.sock".into(),
                    },
                ),
            )
            .unwrap(),
        );
        assert!(script.contains(
            "podman --url 'unix:///run/user/1000/podman/podman.sock' ps -a --no-trunc --format '{{json .}}\\t{{.Status}}\\t{{.Ports}}\\t{{.RunningFor}}\\t{{.Pid}}'"
        ));
        assert!(script.contains("pod ps --format '{{json .}}\\t{{.Created}}'"));
    }

    #[test]
    fn nerdctl_snapshot_reuses_docker_projections_without_pods() {
        let script = crate::shell::decoded_posix_script(
            &snapshot_command(
                "Linux",
                &instance(ContainerEngine::Nerdctl, ContainerTransport::Cli),
            )
            .unwrap(),
        );
        assert!(script.contains("nerdctl ps -a --no-trunc --format '{{json .}}'"));
        assert!(script.contains("nerdctl images --format '{{json .}}'"));
        assert!(script.contains("nerdctl volume ls --format '{{json .}}'"));
        assert!(script.contains("nerdctl network ls --format '{{json .}}'"));
        // containerd has no pod inventory, and its `ps` context carries no host
        // PID, so the docker-style batched inspect has to fill that column.
        assert!(!script.contains("pod ps"));
        assert!(script.contains("nerdctl inspect --format '{{.Id}} {{.State.Pid}}'"));
    }

    #[test]
    fn cli_transport_has_no_connection_flag() {
        let script = snapshot_command(
            "Linux",
            &instance(ContainerEngine::Podman, ContainerTransport::Cli),
        )
        .unwrap();
        assert!(script.contains("oxide_ctr=$( ( podman ps -a"));
        assert!(!script.contains("--url"));
    }

    #[test]
    fn windows_snapshot_runs_the_posix_script_through_git_bash() {
        let script = snapshot_command(
            "Windows",
            &instance(
                ContainerEngine::Docker,
                ContainerTransport::Socket {
                    endpoint: "npipe:////./pipe/docker_engine".into(),
                },
            ),
        )
        .unwrap();
        assert!(script.contains("FromBase64String("));
        assert!(script.contains("& $oxideBash $oxidePath.Replace"));
        assert!(script.contains("Git Bash"));
        // wslc has no socket/TCP remoting but the shared probe still runs.
        let wslc = snapshot_command(
            "Windows",
            &instance(ContainerEngine::Wslc, ContainerTransport::Cli),
        )
        .unwrap();
        assert!(wslc.contains("FromBase64String("));
    }
}
