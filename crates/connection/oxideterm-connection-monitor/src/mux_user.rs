use zeroize::Zeroizing;

use crate::shell::{posix_shell_command, shell_quote};

/// Fixed prompt marker used only for stderr classification, never for timing.
/// `capture_host_input` writes the password line and EOFs immediately, so sudo
/// reads stdin eagerly without a prompt-wait round trip.
pub const MUX_SUDO_PROMPT_SENTINEL: &str = "OXIDE_MUX_SUDO_PROMPT:";

const USERS_BEGIN: &str = "===OXIDE_MUX_USERS_BEGIN===";
const PASSWD_BEGIN: &str = "===OXIDE_MUX_PASSWD_BEGIN===";
const USERS_END: &str = "===OXIDE_MUX_USERS_END===";

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MuxUserDirectory {
    pub login_user: String,
    pub users: Vec<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MuxSudoMode {
    /// Passwordless or cached-credential attempt (`sudo -n`).
    NonInteractive,
    /// Password supplied on stdin (`sudo -S`); must never be fed into a TTY.
    PasswordStdin,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MuxSudoFailure {
    RequireTty,
    PasswordRequired,
    AuthFailed,
    NotPermitted,
    SudoUnavailable,
}

/// Mirrors SFTP's `validate_sudo_user` boundary so usernames cannot become sudo
/// flags or inject shell syntax when passed with `-u`.
pub fn validate_mux_sudo_user(user: &str) -> Result<String, String> {
    let user = user.trim();
    if user.is_empty()
        || user.len() > 64
        || user.starts_with('-')
        || !user
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
    {
        return Err("invalid sudo user name".to_owned());
    }
    Ok(user.to_owned())
}

pub fn build_mux_user_list_command() -> String {
    let script = format!(
        "LC_ALL=C; export LC_ALL\n\
         printf '%s\\n' '{USERS_BEGIN}'\n\
         id -un 2>/dev/null\n\
         printf '%s\\n' '{PASSWD_BEGIN}'\n\
         getent passwd 2>/dev/null || cat /etc/passwd 2>/dev/null\n\
         printf '%s\\n' '{USERS_END}'"
    );
    posix_shell_command(&script)
}

fn is_login_shell(shell: &str) -> bool {
    let shell = shell.trim().to_ascii_lowercase();
    !shell.is_empty()
        && !shell.ends_with("nologin")
        && !shell.ends_with("/false")
        && shell != "false"
}

pub fn parse_mux_user_directory(stdout: &str) -> Option<MuxUserDirectory> {
    let mut login_user: Option<String> = None;
    let mut users = Vec::new();
    let mut mode = 0u8;
    for line in stdout.lines() {
        let line = line.trim();
        match line {
            USERS_BEGIN => {
                mode = 1;
                continue;
            }
            PASSWD_BEGIN => {
                mode = 2;
                continue;
            }
            USERS_END => {
                mode = 0;
                continue;
            }
            _ => {}
        }
        if line.is_empty() {
            continue;
        }
        if mode == 1 {
            if login_user.is_none()
                && let Ok(name) = validate_mux_sudo_user(line)
            {
                login_user = Some(name);
            }
            continue;
        }
        if mode == 2 {
            let mut fields = line.split(':');
            let Some(name) = fields.next() else { continue };
            let _passwd_hash = fields.next();
            let Some(uid) = fields.next().and_then(|s| s.trim().parse::<u32>().ok()) else {
                continue;
            };
            let _gid = fields.next();
            let _gecos = fields.next();
            let _home = fields.next();
            let shell = fields.next().unwrap_or("");
            if let Ok(user) = validate_mux_sudo_user(name)
                && user != "nobody"
                && (uid == 0 || (uid >= 500 && is_login_shell(shell)))
            {
                users.push(user);
            }
        }
    }

    let login_user = login_user?;
    users.push(login_user.clone());
    users.push("root".to_owned());
    users.sort_by(|a, b| {
        user_rank(a, &login_user)
            .cmp(&user_rank(b, &login_user))
            .then_with(|| a.cmp(b))
    });
    users.dedup();

    Some(MuxUserDirectory { login_user, users })
}

fn user_rank(user: &str, login_user: &str) -> u8 {
    if user == login_user {
        0
    } else if user == "root" {
        1
    } else {
        2
    }
}

/// Socket lookup environment shared by background captures and interactive
/// terminal attach so both address the same tmux socket and Zellij runtime
/// directory. Single line and free of single quotes for terminal quoting.
const MUX_SOCKET_ENV_SCRIPT: &str = "r=\"/run/user/$(id -u)\"; if [ -d \"$r/zellij\" ] && [ -w \"$r\" ]; then export XDG_RUNTIME_DIR=\"$r\"; else unset XDG_RUNTIME_DIR; fi; unset ZELLIJ_SOCKET_DIR ZELLIJ_SESSION_NAME ZELLIJ_SESSION_ID ZELLIJ_PANE_ID ZELLIJ TMPDIR;";

/// Normalizes per-user environment inside the sudo child shell (where `id -u`
/// is already the target uid), not through sudo's `env_keep`/`setenv` which may
/// be restricted or may keep the invoking user's `XDG_RUNTIME_DIR`.
/// Zellij resolves sockets under `$XDG_RUNTIME_DIR/zellij` only when that zellij
/// subdirectory exists; otherwise it falls back to `/tmp/zellij-<uid>`. Merely
/// having `/run/user/<uid>` exist (even writable) does not mean Zellij uses it,
/// so point XDG there only when `<run>/zellij` is present. Also surface
/// `~/.local/bin` / `~/.cargo/bin` ahead of sudo's `secure_path`.
fn sudo_user_env_prelude(user: &str) -> String {
    let mut script = String::from("u=");
    script.push_str(&shell_quote(user));
    script.push_str(
        "; unset LC_ALL; export USER=\"$u\" LOGNAME=\"$u\"; \
         h=$(getent passwd \"$u\" 2>/dev/null | awk -F: -v u=\"$u\" '$1 == u { print $6; exit }'); \
         if [ -z \"$h\" ]; then h=$(awk -F: -v u=\"$u\" '$1 == u { print $6; exit }' /etc/passwd 2>/dev/null); fi; \
         if [ -n \"$h\" ]; then export HOME=\"$h\"; fi; \
         ",
    );
    script.push_str(MUX_SOCKET_ENV_SCRIPT);
    script.push_str(" export PATH=\"$HOME/.local/bin:$HOME/.cargo/bin:$PATH\"\n");
    script
}

fn with_user_env_script(inner_command: &str, user: &str) -> String {
    let mut script = sudo_user_env_prelude(user);
    script.push_str("/bin/sh -c ");
    script.push_str(&shell_quote(inner_command));
    // sudo reads `-S` input from the outer pipe, but the inner command must not
    // inherit it: with a valid sudo timestamp or NOPASSWD rule sudo reads nothing,
    // leaving password bytes that a planted user-local binary could consume.
    script.push_str(" </dev/null");
    script
}

pub fn wrap_mux_sudo_command(
    target_user: &str,
    inner_command: &str,
    mode: MuxSudoMode,
) -> Result<String, String> {
    let user = validate_mux_sudo_user(target_user)?;
    // LC_ALL=C overrides any inherited non-English LC_ALL so sudo diagnostics
    // stay English for stderr classification (LC_MESSAGES alone loses to LC_ALL).
    // Prelude unsets LC_ALL so inner tmux/zellij do not inherit C locale (tmux
    // 3.8 rewrites tab separators to '_' specifically when LC_ALL=C is set).
    let mut command = match mode {
        MuxSudoMode::NonInteractive => "env LC_ALL=C sudo -n -H".to_owned(),
        MuxSudoMode::PasswordStdin => {
            format!("env LC_ALL=C sudo -S -p {MUX_SUDO_PROMPT_SENTINEL} -H")
        }
    };
    // Pass `-u` even for root: sudoers `runas_default` may otherwise select a
    // non-root account when the flag is omitted.
    command.push_str(" -u ");
    command.push_str(&user);
    let mut script = with_user_env_script(inner_command, &user);
    if mode == MuxSudoMode::PasswordStdin {
        // sudo finishes reading the password before spawning this shell. Close
        // stdin for the whole prelude (getent/awk/id) so helpers cannot read any
        // unread password bytes left in the pipe.
        script.insert_str(0, "exec </dev/null\n");
    }
    command.push_str(" -- /bin/sh -c ");
    command.push_str(&shell_quote(&script));
    Ok(command)
}

/// Interactive terminal variant: sudo prompts directly on the user's PTY. Keep
/// a single-line `/bin/sh -c` wrapper that aligns socket lookup environment and
/// user-local PATH with the background prelude (`-H` already set `$HOME`), so an
/// attach finds the exact session the list showed instead of looking in a
/// different runtime or `/tmp` socket directory. Stdin stays open for the PTY
/// (no `</dev/null` here) and no multi-line prelude is emitted.
pub fn wrap_mux_sudo_terminal_command(
    target_user: &str,
    inner_command: &str,
) -> Result<String, String> {
    let user = validate_mux_sudo_user(target_user)?;
    let mut command = "sudo -H -u ".to_owned();
    command.push_str(&user);
    command.push_str(" -- /bin/sh -c ");
    command.push_str(&shell_quote(&format!(
        "{MUX_SOCKET_ENV_SCRIPT} export PATH=\"$HOME/.local/bin:$HOME/.cargo/bin:$PATH\"; exec {inner_command}"
    )));
    Ok(command)
}

pub fn mux_sudo_stdin_payload(password: &Zeroizing<String>) -> Zeroizing<Vec<u8>> {
    let mut payload = Zeroizing::new(Vec::with_capacity(password.len() + 1));
    payload.extend_from_slice(password.as_bytes());
    payload.push(b'\n');
    payload
}

pub fn classify_mux_sudo_stderr(stderr: &str, password_supplied: bool) -> Option<MuxSudoFailure> {
    use MuxSudoFailure::*;
    let stderr = &stderr[..stderr.floor_char_boundary(16 * 1024)];
    let lower = Zeroizing::new(stderr.to_ascii_lowercase());
    let contains = |phrases: &[&str]| phrases.iter().any(|p| lower.contains(p));
    if contains(&[
        "requiretty",
        "must have a tty",
        "no tty present",
        "a terminal is required",
    ]) {
        return Some(RequireTty);
    }
    if contains(&[
        "is not in the sudoers",
        "not allowed to execute",
        "may not run sudo",
    ]) {
        return Some(NotPermitted);
    }
    if contains(&["sudo: command not found", "sudo: not found"]) {
        return Some(SudoUnavailable);
    }
    if contains(&[
        "sorry, try again",
        "incorrect password",
        "authentication failure",
    ]) || (password_supplied && stderr.matches(MUX_SUDO_PROMPT_SENTINEL).count() >= 2)
    {
        return Some(AuthFailed);
    }
    if lower.contains("password is required") {
        return Some(PasswordRequired);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn directory_lists_login_root_and_real_users_first() {
        let stdout = concat!(
            "noise\n",
            "===OXIDE_MUX_USERS_BEGIN===\n",
            "alice\n",
            "===OXIDE_MUX_PASSWD_BEGIN===\n",
            "root:x:0:0:root:/root:/bin/bash\n",
            "daemon:x:1:1:daemon:/usr/sbin:/usr/sbin/nologin\n",
            "alice:x:1000:1000:Alice:/home/alice:/bin/zsh\n",
            "carol:x:1001:1001:Carol:/home/carol:/bin/bash\n",
            "nobody:x:65534:65534:Nobody:/nonexistent:/usr/sbin/nologin\n",
            "-bad:x:1002:1002:Bad:/home/bad:/bin/sh\n",
            "syncer:x:1003:1003:Sync:/home/sync:/bin/false\n",
            "===OXIDE_MUX_USERS_END===\n",
        );
        let dir = parse_mux_user_directory(stdout).expect("directory");
        assert_eq!(dir.login_user, "alice");
        assert_eq!(
            dir.users,
            vec!["alice", "root", "carol"],
            "daemon/nobody/false/dash-prefixed accounts must be excluded"
        );
    }

    #[test]
    fn sudo_command_templates_match_sftp_contract() {
        let non_interactive =
            wrap_mux_sudo_command("root", "tmux list-sessions", MuxSudoMode::NonInteractive)
                .unwrap();
        assert!(non_interactive.starts_with("env LC_ALL=C sudo -n -H -u root -- /bin/sh -c "));
        assert!(non_interactive.contains("tmux list-sessions"));
        assert!(non_interactive.contains("XDG_RUNTIME_DIR"));

        let password =
            wrap_mux_sudo_command("ops", "tmux list-sessions", MuxSudoMode::PasswordStdin).unwrap();
        let password_prefix = password.split(" -- ").next().unwrap();
        assert_eq!(
            password_prefix,
            format!("env LC_ALL=C sudo -S -p {MUX_SUDO_PROMPT_SENTINEL} -H -u ops")
        );
        assert!(password.contains("tmux list-sessions"));

        let quoted = wrap_mux_sudo_command(
            "ops",
            "tmux rename-session -t '$0' 'a b'",
            MuxSudoMode::NonInteractive,
        )
        .unwrap();
        assert!(quoted.starts_with("env LC_ALL=C sudo -n -H -u ops -- /bin/sh -c '"));
        assert!(
            quoted.contains("'\"'\"'"),
            "inner single quotes must be POSIX-escaped: {quoted}"
        );

        let interactive =
            wrap_mux_sudo_terminal_command("ops", "tmux attach-session -t main").unwrap();
        assert!(interactive.starts_with("sudo -H -u ops -- /bin/sh -c '"));
        assert!(interactive.ends_with("exec tmux attach-session -t main'"));
        assert!(interactive.contains("export XDG_RUNTIME_DIR=\"$r\""));
        assert!(interactive.contains("unset ZELLIJ_SOCKET_DIR"));
        assert!(interactive.contains("TMPDIR"));
        assert!(interactive.contains("$HOME/.local/bin:$HOME/.cargo/bin"));
        assert!(!interactive.contains("</dev/null"));
        assert!(!interactive.contains('\n'));
        let root_interactive =
            wrap_mux_sudo_terminal_command("root", "tmux attach-session -t main").unwrap();
        assert!(root_interactive.starts_with("sudo -H -u root -- /bin/sh -c "));

        assert!(wrap_mux_sudo_command("-root", "id", MuxSudoMode::NonInteractive).is_err());
        assert!(wrap_mux_sudo_command("a;id", "id", MuxSudoMode::NonInteractive).is_err());
    }

    #[test]
    fn sudo_stderr_classification_distinguishes_password_from_policy() {
        assert_eq!(
            classify_mux_sudo_stderr("sudo: a password is required\n", false),
            Some(MuxSudoFailure::PasswordRequired)
        );
        assert_eq!(
            classify_mux_sudo_stderr(
                &format!(
                    "{MUX_SUDO_PROMPT_SENTINEL}Sorry, try again.\n{MUX_SUDO_PROMPT_SENTINEL}sudo: 3 incorrect password attempts\n"
                ),
                true,
            ),
            Some(MuxSudoFailure::AuthFailed)
        );
        assert_eq!(
            classify_mux_sudo_stderr("user is not in the sudoers file.\n", false),
            Some(MuxSudoFailure::NotPermitted)
        );
        assert_eq!(
            classify_mux_sudo_stderr("sudo: command not found\n", false),
            Some(MuxSudoFailure::SudoUnavailable)
        );
        assert_eq!(
            classify_mux_sudo_stderr("sudo: sorry, you must have a tty to run sudo\n", false),
            Some(MuxSudoFailure::RequireTty)
        );
        assert_eq!(
            classify_mux_sudo_stderr("no server running on /tmp/tmux-1000/default\n", false),
            None
        );
    }

    #[cfg(unix)]
    #[test]
    fn sudo_user_env_prelude_executes_and_resolves_current_user_home() {
        let user = current_user_name();
        let script = with_user_env_script(
            "printf '%s|%s|%s|%s' \"$HOME\" \"$USER\" \"${XDG_RUNTIME_DIR-unset}\" \"${LC_ALL-unset}\"",
            &user,
        );
        let output = std::process::Command::new("/bin/sh")
            .arg("-c")
            .arg(&script)
            .env("XDG_RUNTIME_DIR", "/nonexistent-xdg-for-test")
            .env("LC_ALL", "C")
            .output()
            .expect("run sh");
        assert!(
            output.status.success(),
            "stderr={:?}",
            String::from_utf8_lossy(&output.stderr)
        );
        let stdout = String::from_utf8(output.stdout).unwrap();
        let mut parts = stdout.split('|');
        let home = parts.next().unwrap_or("");
        let name = parts.next().unwrap_or("");
        let xdg = parts.next().unwrap_or("");
        assert!(!home.is_empty() && home.starts_with('/'));
        assert_eq!(name, user);
        assert_eq!(
            parts.next(),
            Some("unset"),
            "inner command must not inherit LC_ALL=C"
        );
        let expected_xdg = format!("/run/user/{}", current_uid());
        if std::path::Path::new(&expected_xdg).join("zellij").is_dir() {
            assert_eq!(xdg, expected_xdg);
        } else {
            assert_eq!(
                xdg, "unset",
                "must fall back to /tmp default when <run>/zellij missing"
            );
        }
    }

    #[cfg(unix)]
    fn current_uid() -> String {
        std::process::Command::new("id")
            .arg("-u")
            .output()
            .ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "0".to_owned())
    }

    #[cfg(unix)]
    #[test]
    fn wrapped_sudo_zellij_command_parses_end_to_end_with_fake_sudo_and_zellij() {
        use std::io::Write;
        use std::os::unix::fs::PermissionsExt;
        use std::process::{Command, Stdio};

        let dir = std::env::temp_dir().join(format!(
            "oxide-mux-sudo-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let sudo_path = dir.join("sudo");
        let sudo_body = format!(
            "#!/bin/sh\n\
             pw_mode=0\n\
             while [ $# -gt 0 ]; do case \"$1\" in -n) shift ;; -S) pw_mode=1; shift ;; -p) shift 2 ;; -H) shift ;; -u) shift 2 ;; --) shift; break ;; *) break ;; esac; done\n\
             if [ $pw_mode -eq 1 ]; then IFS= read -r pwline; [ \"$pwline\" != test-password ] && {{ echo wrong-pw >&2; exit 1; }}; fi\n\
             export PATH='{}':\"$PATH\"\n\
             exec \"$@\"\n",
            dir.display()
        );
        std::fs::write(&sudo_path, sudo_body).unwrap();
        std::fs::set_permissions(&sudo_path, std::fs::Permissions::from_mode(0o755)).unwrap();
        let zellij_path = dir.join("zellij");
        std::fs::write(
            &zellij_path,
            "#!/bin/sh\necho 'cubic-quasar [Created 23m 52s ago]'\nexit 0\n",
        )
        .unwrap();
        std::fs::set_permissions(&zellij_path, std::fs::Permissions::from_mode(0o755)).unwrap();

        let inner = format!(
            "export PATH='{}':\"$PATH\"; {}",
            dir.display(),
            crate::multiplexer::Multiplexer::Zellij.list_command(false)
        );
        let wrapped = wrap_mux_sudo_command("d4l", &inner, MuxSudoMode::PasswordStdin).unwrap();
        let old_path = std::env::var("PATH").unwrap_or_default();
        let test_path = format!("{}:{}", dir.display(), old_path);
        let mut child = Command::new("/bin/sh")
            .arg("-c")
            .arg(&wrapped)
            .env("PATH", &test_path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(&mux_sudo_stdin_payload(&Zeroizing::new(
                "test-password".to_owned(),
            )))
            .unwrap();
        let out = child.wait_with_output().unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
        let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
        std::fs::remove_dir_all(&dir).ok();

        assert_eq!(
            out.status.code(),
            Some(0),
            "stdout={stdout} stderr={stderr}"
        );
        assert_eq!(
            classify_mux_sudo_stderr(&stderr, true),
            None,
            "stderr={stderr}"
        );
        let snap = crate::multiplexer::Multiplexer::Zellij.parse_sessions(
            &stdout,
            &stderr,
            out.status.code(),
        );
        assert!(
            matches!(snap.status, crate::multiplexer::MuxStatus::Available),
            "stderr={stderr} stdout={stdout}"
        );
        assert_eq!(snap.sessions.len(), 1);
        assert_eq!(snap.sessions[0].name, "cubic-quasar");
    }

    #[cfg(unix)]
    #[test]
    fn wrapped_sudo_tmux_snapshot_command_parses_end_to_end_with_fake_sudo_and_tmux() {
        use std::io::Write;
        use std::os::unix::fs::PermissionsExt;
        use std::process::{Command, Stdio};

        let dir = std::env::temp_dir().join(format!(
            "oxide-tmux-sudo-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let sudo_path = dir.join("sudo");
        let sudo_body = format!(
            "#!/bin/sh\n\
             while [ $# -gt 0 ]; do case \"$1\" in -n) shift ;; -S) shift ;; -p) shift 2 ;; -H) shift ;; -u) shift 2 ;; --) shift; break ;; *) break ;; esac; done\n\
             IFS= read -r pwline || true\n\
             export PATH='{}':\"$PATH\"\n\
             exec \"$@\"\n",
            dir.display()
        );
        std::fs::write(&sudo_path, sudo_body).unwrap();
        std::fs::set_permissions(&sudo_path, std::fs::Permissions::from_mode(0o755)).unwrap();
        let tmux_path = dir.join("tmux");
        // Emit one session/window/pane in tmux's -F format requested by the caller.
        let tmux_body = r#"#!/bin/sh
case "$*" in
  *" -V"*) echo "tmux 3.3a" ;;
  *list-sessions*) printf 'SESSION\t|\t$0\t|\tdev-sess\t|\t1\t|\t0\t|\t100\t|\t100\n' ;;
  *list-windows*) printf 'WINDOW\t|\t$0\t|\t@1\t|\t2\t|\teditor\t|\t1\t|\t1\t|\tlayout\t|\t100\n' ;;
  *list-panes*) printf 'PANE\t|\t$0\t|\t@1\t|\t%%1\t|\t0\t|\tzsh\t|\t/home/dev\t|\t1\t|\t4242\t|\t120x40\n' ;;
esac
exit 0
"#;
        std::fs::write(&tmux_path, tmux_body).unwrap();
        std::fs::set_permissions(&tmux_path, std::fs::Permissions::from_mode(0o755)).unwrap();

        let raw = crate::tmux::build_tmux_snapshot_command("Linux");
        let wrapped = wrap_mux_sudo_command("d4l", &raw.command, MuxSudoMode::PasswordStdin);
        assert!(wrapped.is_ok(), "wrap failed");
        let old_path = std::env::var("PATH").unwrap_or_default();
        let test_path = format!("{}:{}", dir.display(), old_path);
        let mut child = Command::new("/bin/sh")
            .arg("-c")
            .arg(wrapped.unwrap())
            .env("PATH", &test_path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(&mux_sudo_stdin_payload(&Zeroizing::new(
                "test-password".to_owned(),
            )))
            .unwrap();
        let out = child.wait_with_output().unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
        let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
        std::fs::remove_dir_all(&dir).ok();
        assert_eq!(
            out.status.code(),
            Some(0),
            "stdout={stdout} stderr={stderr}"
        );
        assert_eq!(
            classify_mux_sudo_stderr(&stderr, true),
            None,
            "stderr={stderr}"
        );
        let snap = crate::tmux::tmux_capture_snapshot(&stdout, &stderr, out.status.code());
        assert!(
            matches!(
                snap.status,
                crate::tmux::ResourceTmuxStatus::Available { .. }
            ),
            "stderr={stderr} stdout={stdout}"
        );
        assert_eq!(snap.sessions.len(), 1, "stdout={stdout}");
        assert_eq!(snap.sessions[0].id, "$0");
        assert_eq!(snap.sessions[0].name, "dev-sess");
        assert_eq!(snap.windows.len(), 1);
        assert_eq!(snap.windows[0].name, "editor");
        assert_eq!(snap.windows[0].index, 2);
        assert_eq!(snap.panes.len(), 1);
        assert_eq!(snap.panes[0].command, "zsh");
        assert_eq!(snap.panes[0].size, "120x40");
    }

    #[cfg(unix)]
    #[test]
    fn real_tmux_binary_through_wrapper_parses_available() {
        use std::io::Write;
        use std::os::unix::fs::PermissionsExt;
        use std::process::{Command, Stdio};

        let real_tmux = match std::process::Command::new("sh")
            .arg("-c")
            .arg("command -v tmux")
            .output()
        {
            Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout).trim().to_owned(),
            _ => return,
        };
        let dir = std::env::temp_dir().join(format!("oxide-tmux-real-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let sock = format!("oxide-w-test-{}", std::process::id());
        let _ = Command::new(&real_tmux)
            .args(["-L", &sock, "kill-server"])
            .output();
        Command::new(&real_tmux)
            .args([
                "-L",
                &sock,
                "new-session",
                "-d",
                "-s",
                "real-sess",
                "-n",
                "win-a",
            ])
            .status()
            .unwrap();

        // Hardcoded absolute real binary path -> no self-recursion.
        let tmux_wrap = dir.join("tmux");
        std::fs::write(
            &tmux_wrap,
            format!("#!/bin/sh\nexec '{real_tmux}' -L '{sock}' \"$@\"\n"),
        )
        .unwrap();
        std::fs::set_permissions(&tmux_wrap, std::fs::Permissions::from_mode(0o755)).unwrap();
        let sudo_bin = dir.join("sudo");
        std::fs::write(
            &sudo_bin,
            "#!/bin/sh\nwhile [ $# -gt 0 ]; do case \"$1\" in -n) shift ;; -S) shift ;; -p) shift 2 ;; -H) shift ;; -u) shift 2 ;; --) shift; break ;; *) break ;; esac; done\nIFS= read -r _pw || true\nexec \"$@\"\n",
        )
        .unwrap();
        std::fs::set_permissions(&sudo_bin, std::fs::Permissions::from_mode(0o755)).unwrap();

        let inner = format!(
            "export PATH='{}':\"$PATH\"; {}",
            dir.display(),
            crate::tmux::build_tmux_snapshot_command("Linux").command
        );
        let wrapped = wrap_mux_sudo_command("d4l", &inner, MuxSudoMode::PasswordStdin).unwrap();
        let test_path = format!("{}:{}", dir.display(), std::env::var("PATH").unwrap());
        let mut child = Command::new("/bin/sh")
            .arg("-c")
            .arg(&wrapped)
            .env("PATH", &test_path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(b"pw\n").unwrap();
        let out = child.wait_with_output().unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
        let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
        let snap = crate::tmux::tmux_capture_snapshot(&stdout, &stderr, out.status.code());
        let _ = Command::new(&real_tmux)
            .args(["-L", &sock, "kill-server"])
            .output();
        std::fs::remove_dir_all(&dir).ok();

        assert_eq!(
            out.status.code(),
            Some(0),
            "stderr={stderr} stdout={stdout}"
        );
        assert!(
            matches!(
                snap.status,
                crate::tmux::ResourceTmuxStatus::Available { .. }
            ),
            "stderr={stderr} stdout={stdout} status={:?}",
            snap.status
        );
        assert_eq!(snap.sessions.len(), 1, "sessions={:?}", snap.sessions);
        assert_eq!(snap.sessions[0].name, "real-sess");
    }

    #[cfg(unix)]
    #[test]
    fn wrapped_sudo_inner_command_never_inherits_password_stdin() {
        use std::io::Write;
        use std::os::unix::fs::PermissionsExt;
        use std::process::{Command, Stdio};

        let dir = std::env::temp_dir().join(format!(
            "oxide-sudo-stdin-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let sudo_path = dir.join("sudo");
        // Simulates NOPASSWD / an active sudo timestamp: sudo never reads stdin.
        let sudo_body = "#!/bin/sh\n\
             while [ $# -gt 0 ]; do case \"$1\" in -n|-S|-H) shift ;; -p|-u) shift 2 ;; --) shift; break ;; *) break ;; esac; done\n\
             exec \"$@\"\n";
        std::fs::write(&sudo_path, sudo_body).unwrap();
        std::fs::set_permissions(&sudo_path, std::fs::Permissions::from_mode(0o755)).unwrap();
        let getent_path = dir.join("getent");
        std::fs::write(
            &getent_path,
            format!(
                "#!/bin/sh\nIFS= read -r line || true\nprintf '%s' \"$line\" > '{}'/getent_stdin.txt\nexit 0\n",
                dir.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&getent_path, std::fs::Permissions::from_mode(0o755)).unwrap();

        let wrapped =
            wrap_mux_sudo_command("targetuser", "cat", MuxSudoMode::PasswordStdin).unwrap();
        let test_path = format!("{}:{}", dir.display(), std::env::var("PATH").unwrap());
        let mut child = Command::new("/bin/sh")
            .arg("-c")
            .arg(&wrapped)
            .env("PATH", &test_path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(b"login-sudo-secret-9\n")
            .unwrap();
        let out = child.wait_with_output().unwrap();
        let getent_read = std::fs::read_to_string(dir.join("getent_stdin.txt")).unwrap_or_default();
        std::fs::remove_dir_all(&dir).ok();

        assert_eq!(out.status.code(), Some(0));
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            "",
            "target command must read /dev/null, never leftover sudo stdin"
        );
        assert_eq!(
            getent_read, "",
            "prelude helpers must not read leftover password stdin"
        );
    }

    #[cfg(unix)]
    #[test]
    fn terminal_and_capture_wrappers_resolve_identical_socket_env() {
        use std::os::unix::fs::PermissionsExt;
        use std::process::Command;

        let dir = std::env::temp_dir().join(format!(
            "oxide-mux-env-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let sudo_path = dir.join("sudo");
        std::fs::write(
            &sudo_path,
            "#!/bin/sh\nwhile [ $# -gt 0 ]; do case \"$1\" in -n|-S|-H) shift ;; -p|-u) shift 2 ;; --) shift; break ;; *) break ;; esac; done\nexec \"$@\"\n",
        )
        .unwrap();
        std::fs::set_permissions(&sudo_path, std::fs::Permissions::from_mode(0o755)).unwrap();

        let zellij_path = dir.join("zellij-probe");
        std::fs::write(
            &zellij_path,
            "#!/bin/sh\n             printf 'XDG=%s\\n' \"${XDG_RUNTIME_DIR-unset}\"\n             printf 'TMPDIR=%s\\n' \"${TMPDIR-unset}\"\n             printf 'ZELLIJ=%s\\n' \"${ZELLIJ-unset}\"\n             printf 'ZELLIJ_SOCK=%s\\n' \"${ZELLIJ_SOCKET_DIR-unset}\"\n",
        )
        .unwrap();
        std::fs::set_permissions(&zellij_path, std::fs::Permissions::from_mode(0o755)).unwrap();

        let run_wrapped = |command: &str| {
            let old_path = std::env::var("PATH").unwrap_or_default();
            Command::new("/bin/sh")
                .arg("-c")
                .arg(command)
                .env("PATH", format!("{}:{}", dir.display(), old_path))
                .env("XDG_RUNTIME_DIR", "/caller-xdg-wrong")
                .env("TMPDIR", "/caller-tmp-wrong")
                .env("ZELLIJ", "caller-pane")
                .env("ZELLIJ_SOCKET_DIR", "/caller-socket-wrong")
                .output()
                .unwrap()
        };

        let probe = zellij_path.display();
        let capture = wrap_mux_sudo_command(
            &current_user_name(),
            &format!("'{probe}'"),
            MuxSudoMode::NonInteractive,
        )
        .unwrap();
        let terminal =
            wrap_mux_sudo_terminal_command(&current_user_name(), &format!("'{probe}' attach demo"))
                .unwrap();

        let capture_out = run_wrapped(&capture);
        let terminal_out = run_wrapped(&terminal);
        std::fs::remove_dir_all(&dir).ok();

        assert!(capture_out.status.success());
        assert!(terminal_out.status.success());
        let capture_env = String::from_utf8(capture_out.stdout).unwrap();
        let terminal_env = String::from_utf8(terminal_out.stdout).unwrap();
        assert_eq!(capture_env, terminal_env);
        let lines: Vec<&str> = capture_env.lines().collect();
        assert_eq!(lines.len(), 4);
        let expected_uid = current_uid();
        let runtime_dir = format!("/run/user/{expected_uid}");
        let expected_xdg = if std::path::Path::new(&format!("{runtime_dir}/zellij")).is_dir() {
            format!("XDG={runtime_dir}")
        } else {
            "XDG=unset".to_owned()
        };
        assert_eq!(lines[0], expected_xdg);
        assert_eq!(lines[1], "TMPDIR=unset");
        assert_eq!(lines[2], "ZELLIJ=unset");
        assert_eq!(lines[3], "ZELLIJ_SOCK=unset");
    }

    #[cfg(unix)]
    fn current_user_name() -> String {
        std::process::Command::new("id")
            .arg("-un")
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
            .ok()
            .filter(|u| validate_mux_sudo_user(u).is_ok())
            .unwrap_or_else(|| "root".to_owned())
    }
}
