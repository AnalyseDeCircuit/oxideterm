// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

#![cfg(unix)]

use std::{collections::HashMap, path::PathBuf, time::Duration};

use oxideterm_terminal::{
    GraphicsOptions, LocalPtyConfig, LocalPtySession, ShellInfo, TerminalCwdIntegrationLaunchState,
    TerminalEncoding, TerminalEvent,
};

#[test]
fn direct_command_preserves_arguments_cwd_and_exit_without_shell_initialization() {
    let directory = tempfile::tempdir().unwrap();
    let output = directory.path().join("result");
    let command = oxideterm_terminal::LocalCommand {
        program: "/bin/sh".into(),
        args: zeroize::Zeroizing::new(vec![
            "-c".into(),
            "{ printf '<%s>\\n' \"$PWD\" \"$@\"; } > result; exit 7".into(),
            "test".into(),
            "argument with spaces".into(),
            "$(touch should-not-exist)".into(),
            "".into(),
        ]),
    };
    let config = LocalPtyConfig {
        command: Some(command),
        shell: Some(ShellInfo::new(
            "zsh",
            "Unrelated shell",
            "/nonexistent/default-shell",
        )),
        cwd: Some(directory.path().canonicalize().unwrap()),
        load_profile: true,
        current_directory_shell_integration: true,
        oh_my_posh_enabled: true,
        ..Default::default()
    };
    let mut session = LocalPtySession::spawn_with_config_graphics_and_encoding(
        80,
        24,
        config,
        GraphicsOptions::default(),
        TerminalEncoding::Utf8,
        100,
    )
    .unwrap();
    assert_eventually(
        Duration::from_secs(3),
        || {
            session.drain_output();
            session.take_events();
            !session.lifecycle().is_running()
        },
        "direct command should exit",
    );
    assert_eq!(
        std::fs::read_to_string(output).unwrap(),
        format!(
            "<{}>\n<argument with spaces>\n<$(touch should-not-exist)>\n<>\n",
            directory.path().canonicalize().unwrap().display()
        )
    );
    assert!(!directory.path().join("should-not-exist").exists());
    assert_eq!(
        session.shell_integration_launch_state(),
        TerminalCwdIntegrationLaunchState::NotRequested
    );
    session.shutdown();
}

#[test]
fn local_pty_shutdown_cleans_background_child_processes() {
    let marker_path = std::env::temp_dir().join(format!(
        "oxideterm-pty-child-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let script = r#"
marker=$1
( trap "" TERM; while :; do sleep 5; done ) &
child=$!
printf '%s\n' "$child" > "$marker"
wait
"#;
    let mut config = LocalPtyConfig::default();
    config.shell = Some(
        ShellInfo::new("test-sh", "Test sh", "/bin/sh").with_args(vec![
            "-c".to_string(),
            script.to_string(),
            "oxideterm-pty-test".to_string(),
            marker_path.display().to_string(),
        ]),
    );
    config.load_profile = false;

    let mut session = LocalPtySession::spawn_with_config_graphics_and_encoding(
        80,
        24,
        config,
        GraphicsOptions::default(),
        TerminalEncoding::Utf8,
        100,
    )
    .expect("spawn local PTY");

    let child_pid = wait_for_child_pid(&marker_path);
    assert!(
        unix_process_is_running(child_pid),
        "test child should be running before PTY shutdown"
    );

    session.shutdown();

    assert_eventually(
        Duration::from_secs(3),
        || !unix_process_is_running(child_pid),
        "background child should stop after PTY shutdown",
    );
    let _ = std::fs::remove_file(marker_path);
}

#[test]
fn local_pty_bulk_output_preserves_queries_and_final_bytes_on_exit() {
    let directory = tempfile::tempdir().unwrap();
    let input = directory.path().join("input");
    let response = directory.path().join("response");
    std::fs::write(&input, "output before cursor query\r\n".repeat(32_768)).unwrap();
    let script = r#"
stty raw -echo
cat "$1"
printf '\033[4;6H\033[6n'
dd bs=1 count=6 of="$2" 2>/dev/null
printf '\033[2J\033[HFINAL-OUTPUT'
"#;
    let config = LocalPtyConfig {
        shell: Some(
            ShellInfo::new("test-sh", "Test sh", "/bin/sh").with_args(vec![
                "-c".into(),
                script.into(),
                "pty-query-test".into(),
                input.display().to_string(),
                response.display().to_string(),
            ]),
        ),
        load_profile: false,
        ..Default::default()
    };
    let mut session = LocalPtySession::spawn_with_config_graphics_and_encoding(
        80,
        24,
        config,
        GraphicsOptions::default(),
        TerminalEncoding::Utf8,
        100,
    )
    .unwrap();
    assert_eventually(
        Duration::from_secs(5),
        || {
            session.drain_output();
            session.take_events();
            !session.lifecycle().is_running()
        },
        "PTY did not complete its cursor query and exit",
    );
    assert_eq!(std::fs::read(response).unwrap(), b"\x1b[4;6R");
    let snapshot = session.snapshot();
    let first_line: String = snapshot.lines[0]
        .cells
        .iter()
        .take(12)
        .map(|cell| cell.ch)
        .collect();
    assert_eq!(first_line, "FINAL-OUTPUT");
}

#[test]
fn concurrent_local_ptys_keep_output_and_shutdown_independent() {
    let mut sessions: Vec<_> = (0..4)
        .map(|index| {
            let config = LocalPtyConfig {
                shell: Some(
                    ShellInfo::new("test-sh", "Test sh", "/bin/sh").with_args(vec![
                        "-c".into(),
                        r#"
n=0
while [ "$n" -lt 2000 ]; do
    printf 'bulk output %s\r\n' "$n"
    n=$((n+1))
done
printf '\033[2J\033[Hsession-%s' "$1"
"#
                        .into(),
                        "pty-isolation-test".into(),
                        index.to_string(),
                    ]),
                ),
                load_profile: false,
                ..Default::default()
            };
            LocalPtySession::spawn_with_config_graphics_and_encoding(
                80,
                24,
                config,
                GraphicsOptions::default(),
                TerminalEncoding::Utf8,
                100,
            )
            .unwrap()
        })
        .collect();
    assert_eventually(
        Duration::from_secs(10),
        || {
            for session in &mut sessions {
                session.drain_output();
                session.take_events();
            }
            sessions
                .iter()
                .all(|session| !session.lifecycle().is_running())
        },
        "concurrent PTYs did not exit",
    );
    for (index, session) in sessions.iter().enumerate() {
        let snapshot = session.snapshot();
        let text: String = snapshot.lines[0]
            .cells
            .iter()
            .take(9)
            .map(|cell| cell.ch)
            .collect();
        assert_eq!(text, format!("session-{index}"));
    }
}

#[test]
fn local_available_shell_integrations_report_initial_cwd() {
    let expected_cwd = std::env::temp_dir();
    for shell_id in ["bash", "zsh", "fish", "pwsh"] {
        let Some(shell_path) = find_test_executable(shell_id) else {
            continue;
        };
        assert_local_shell_reports_initial_cwd(shell_id, shell_path, &expected_cwd);
    }
}

#[test]
fn bash_command_integration_preserves_login_profile_and_first_prompt() {
    let Some(shell) = find_test_executable("bash") else {
        return;
    };
    for prompt in [
        r#"PROMPT_COMMAND='PS1="probe> "'$'\n'"$PROMPT_COMMAND""#,
        r#"PROMPT_COMMAND='count=$((count + 1)); PS1="probe> "'"#,
        r#"PROMPT_COMMAND="$PROMPT_COMMAND"$'\n''PS1="probe> "'"#,
    ] {
        assert_bash_login_prompt(&shell, prompt);
    }
}

fn assert_bash_login_prompt(shell: &std::path::Path, prompt: &str) {
    use oxideterm_terminal::{TerminalCommandMarkEvent, TerminalSession};

    let home = tempfile::tempdir().unwrap();
    std::fs::write(
        home.path().join(".bash_profile"),
        format!(
            r#"shopt -q login_shell && login_count=$((login_count + 1))
HISTFILE="$HOME/custom.history"
{prompt}
trap 'saved=$?; case "$BASH_COMMAND" in echo*) debug=seen;; esac' DEBUG
"#
        ),
    )
    .unwrap();
    std::fs::write(home.path().join("custom.history"), "history-probe\n").unwrap();
    let config = LocalPtyConfig {
        shell: Some(ShellInfo::new("bash", "Bash", shell)),
        cwd: Some(home.path().to_owned()),
        env: HashMap::from([
            ("HOME".into(), home.path().display().to_string()),
            ("PROMPT_COMMAND".into(), "count=$((count + 1))".into()),
        ]),
        command_integration_enabled: true,
        ..Default::default()
    };
    let mut session = TerminalSession::local_with_config_graphics_and_encoding(
        80,
        24,
        config,
        GraphicsOptions::default(),
        TerminalEncoding::Utf8,
        100,
    )
    .unwrap();
    for (command, output) in [
        (
            "echo login=$login_count prompt=$count debug=$debug",
            "login=1 prompt=1 debug=seen",
        ),
        ("false; echo next=$count saved=$saved", "next=2 saved=1"),
    ] {
        session.write_text(&format!("{command}\r")).unwrap();
        assert_eventually(
            Duration::from_secs(5),
            || {
                session.read_pending();
                session.snapshot().lines.windows(2).any(|rows| {
                    rows[0].text().trim() == output && rows[1].text().starts_with("probe>")
                })
            },
            "Bash should load one login profile and run each prompt command once",
        );
        let mut closed = Vec::new();
        for event in session.take_events() {
            match event {
                TerminalEvent::CwdChanged { .. } => panic!("directory reporting was disabled"),
                TerminalEvent::CommandMark(TerminalCommandMarkEvent::Closed(mark)) => {
                    closed.push(mark)
                }
                _ => {}
            }
        }
        assert_eq!(closed.len(), 1);
        assert_eq!(closed[0].copyable_command(), Some(command));
        assert_eq!(
            session.try_command_output(&closed[0], None).as_deref(),
            Some(output)
        );
    }
    assert_eq!(
        session.take_local_history_file().unwrap().commands(),
        ["history-probe"]
    );
    session.shutdown();
}

#[test]
fn zsh_command_integration_captures_output_independently_of_directory_reporting() {
    use oxideterm_terminal::{
        TerminalCommandMarkClosedBy, TerminalCommandMarkConfidence, TerminalCommandMarkEvent,
        TerminalSession,
    };

    let Some(shell_path) = find_test_executable("zsh") else {
        return;
    };
    let config_dir = tempfile::tempdir().unwrap();
    std::fs::write(config_dir.path().join(".zshrc"), "PROMPT='probe> '\n").unwrap();
    for (cwd, commands, expect_mark) in [
        (false, false, false),
        (false, true, true),
        (true, false, true),
        (true, true, true),
    ] {
        let config = LocalPtyConfig {
            shell: Some(ShellInfo::new("zsh", "Zsh", shell_path.clone())),
            cwd: Some(config_dir.path().to_path_buf()),
            env: HashMap::from([("ZDOTDIR".into(), config_dir.path().display().to_string())]),
            current_directory_shell_integration: cwd,
            command_integration_enabled: commands,
            ..Default::default()
        };
        let mut session = TerminalSession::local_with_config_graphics_and_encoding(
            80,
            24,
            config,
            GraphicsOptions::default(),
            TerminalEncoding::Utf8,
            100,
        )
        .unwrap();
        session.write_text("printf 'one\\ntwo\\n'\r").unwrap();
        assert_eventually(
            Duration::from_secs(5),
            || {
                session.read_pending();
                let snapshot = session.snapshot();
                snapshot.lines.windows(3).any(|rows| {
                    rows[0].text().trim() == "one"
                        && rows[1].text().trim() == "two"
                        && rows[2].text().starts_with("probe>")
                })
            },
            "Zsh did not return to the test prompt",
        );
        let mut reported = None;
        let mut closed = Vec::new();
        for event in session.take_events() {
            match event {
                TerminalEvent::CwdChanged { cwd, .. } => reported = Some(PathBuf::from(cwd)),
                TerminalEvent::CommandMark(TerminalCommandMarkEvent::Closed(mark)) => {
                    closed.push(mark)
                }
                _ => {}
            }
        }
        assert_eq!(
            reported,
            cwd.then(|| config_dir.path().canonicalize().unwrap())
        );
        assert_eq!(
            closed.len(),
            usize::from(expect_mark),
            "cwd={cwd}, commands={commands}"
        );
        if expect_mark {
            let mark = &closed[0];
            assert_eq!(
                mark.closed_by,
                Some(TerminalCommandMarkClosedBy::ShellIntegration)
            );
            assert_eq!(mark.output_confidence, TerminalCommandMarkConfidence::High);
            assert_eq!(mark.exit_code, Some(0));
            let start = mark.output_start.unwrap();
            let end = mark.output_end.unwrap();
            assert_eq!((start.column, end.line - start.line, end.column), (0, 2, 0));
            assert_eq!(mark.copyable_command(), Some("printf 'one\\ntwo\\n'"));
            assert_eq!(
                session.try_command_output(mark, None).as_deref(),
                Some("one\ntwo"),
                "copy after Zsh prompt redraw, cwd={cwd}, commands={commands}"
            );
        }
        session.shutdown();
    }
}

#[test]
fn integrated_zsh_loads_history_from_user_config_in_a_real_pty() {
    let Some(shell_path) = find_test_executable("zsh") else {
        return;
    };
    let user_config = tempfile::tempdir().expect("temporary user Zsh directory");
    std::fs::write(
        user_config.path().join(".zshrc"),
        "HISTFILE=\"$ZDOTDIR/custom.history\"\nHISTSIZE=100\nSAVEHIST=100\nsetopt share_history\n",
    )
    .expect("write user Zsh config");
    std::fs::write(
        user_config.path().join("custom.history"),
        "oxideterm-history-probe\n",
    )
    .expect("write user Zsh history");
    let config = LocalPtyConfig {
        shell: Some(ShellInfo::new("zsh", "Zsh", shell_path)),
        env: HashMap::from([(
            "ZDOTDIR".to_string(),
            user_config.path().display().to_string(),
        )]),
        current_directory_shell_integration: true,
        ..LocalPtyConfig::default()
    };
    let mut session = LocalPtySession::spawn_with_config_graphics_and_encoding(
        80,
        24,
        config,
        GraphicsOptions::default(),
        TerminalEncoding::Utf8,
        100,
    )
    .expect("spawn integrated Zsh PTY");

    std::thread::sleep(Duration::from_secs(1));
    session.drain_output();
    session.take_events();
    assert_eq!(
        session
            .take_local_history_file()
            .expect("configured Zsh history file")
            .commands(),
        ["oxideterm-history-probe"]
    );
    session
        .write_text("fc -l 1 -1\n")
        .expect("query Zsh history");

    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    let mut screen = String::new();
    while std::time::Instant::now() < deadline && !screen.contains("oxideterm-history-probe") {
        session.drain_output();
        screen = session
            .snapshot()
            .lines
            .iter()
            .map(|row| row.cells.iter().map(|cell| cell.ch).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n");
        std::thread::sleep(Duration::from_millis(10));
    }
    session.shutdown();

    assert!(
        screen.contains("oxideterm-history-probe"),
        "integrated Zsh PTY did not load configured history"
    );
}

fn assert_local_shell_reports_initial_cwd(
    shell_id: &str,
    shell_path: PathBuf,
    expected_cwd: &std::path::Path,
) {
    let config = LocalPtyConfig {
        shell: Some(ShellInfo::new(shell_id, shell_id, shell_path)),
        cwd: Some(expected_cwd.to_path_buf()),
        load_profile: false,
        current_directory_shell_integration: true,
        ..LocalPtyConfig::default()
    };
    let mut session = LocalPtySession::spawn_with_config_graphics_and_encoding(
        80,
        24,
        config,
        GraphicsOptions::default(),
        TerminalEncoding::Utf8,
        100,
    )
    .unwrap_or_else(|error| panic!("spawn integrated local {shell_id} PTY: {error}"));
    assert_eq!(
        session.shell_integration_launch_state(),
        TerminalCwdIntegrationLaunchState::Prepared
    );

    let deadline = std::time::Instant::now() + local_shell_cwd_report_timeout(shell_id);
    let mut reported_cwd = None;
    while std::time::Instant::now() < deadline && reported_cwd.is_none() {
        session.drain_output();
        reported_cwd = session
            .take_events()
            .into_iter()
            .find_map(|event| match event {
                TerminalEvent::CwdChanged { cwd, .. } => Some(cwd),
                _ => None,
            });
        std::thread::sleep(Duration::from_millis(10));
    }
    session.shutdown();

    assert_eq!(
        reported_cwd.map(PathBuf::from),
        Some(expected_cwd.canonicalize().unwrap()),
        "{shell_id} did not report its initial cwd"
    );
}

fn local_shell_cwd_report_timeout(shell_id: &str) -> Duration {
    // PowerShell's managed runtime can take longer to start on a contended CI runner.
    if shell_id == "pwsh" {
        Duration::from_secs(15)
    } else {
        Duration::from_secs(5)
    }
}

fn find_test_executable(name: &str) -> Option<PathBuf> {
    std::env::var_os("PATH")
        .into_iter()
        .flat_map(|path| std::env::split_paths(&path).collect::<Vec<_>>())
        .map(|directory| directory.join(name))
        .find(|candidate| candidate.is_file())
}

fn wait_for_child_pid(marker_path: &std::path::Path) -> u32 {
    let mut pid = None;
    assert_eventually(
        Duration::from_secs(3),
        || {
            pid = std::fs::read_to_string(marker_path)
                .ok()
                .and_then(|value| value.trim().parse::<u32>().ok());
            pid.is_some()
        },
        "PTY script should write background child PID",
    );
    pid.unwrap()
}

fn unix_process_is_running(pid: u32) -> bool {
    let status = unsafe { libc::kill(pid as libc::pid_t, 0) };
    if status != 0 && std::io::Error::last_os_error().raw_os_error() != Some(libc::EPERM) {
        return false;
    }

    let output = std::process::Command::new("ps")
        .args(["-p", &pid.to_string(), "-o", "stat="])
        .output();
    let Ok(output) = output else {
        return true;
    };
    if !output.status.success() {
        return false;
    }

    !String::from_utf8_lossy(&output.stdout).contains('Z')
}

fn assert_eventually(timeout: Duration, mut predicate: impl FnMut() -> bool, message: &str) {
    let started = std::time::Instant::now();
    while started.elapsed() < timeout {
        if predicate() {
            return;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    assert!(predicate(), "{message}");
}
