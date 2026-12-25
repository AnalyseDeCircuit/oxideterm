// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use zeroize::Zeroizing;

pub const DEFAULT_SUDO_USER: &str = "root";
const MAX_SERVER_PATH_BYTES: usize = 256;
pub const STANDARD_SFTP_SERVER_PATHS: &[&str] = &[
    "/usr/lib/openssh/sftp-server",
    "/usr/libexec/openssh/sftp-server",
    "/usr/lib/ssh/sftp-server",
    "/usr/lib64/misc/sftp-server",
    "/usr/libexec/sftp-server",
    "/usr/lib/sftp-server",
];

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SftpElevationConfig {
    pub target_user: String,
    pub custom_server_path: Option<String>,
}

impl Default for SftpElevationConfig {
    fn default() -> Self {
        Self {
            target_user: DEFAULT_SUDO_USER.into(),
            custom_server_path: None,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SftpElevationInfo {
    pub target_user: String,
    pub server_path: String,
}

#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
pub enum SftpElevationError {
    #[error("Invalid sudo user: {0}")]
    InvalidUser(String),
    #[error("Invalid SFTP server path: {0}")]
    InvalidServerPath(String),
    #[error("No external SFTP server found")]
    InternalSftpOnly,
    #[error("sudo requires a terminal")]
    RequireTty,
    #[error("sudo requires a password")]
    PasswordRequired,
    #[error("sudo authentication failed")]
    AuthFailed,
    #[error("sudo execution is not permitted")]
    NotPermitted,
    #[error("sudo is unavailable")]
    SudoUnavailable,
    #[error("SFTP elevation timed out")]
    Timeout,
    #[error("SFTP elevation failed: {0}")]
    Transport(String),
}

fn name_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-')
}

pub fn validate_sudo_user(user: &str) -> Result<String, SftpElevationError> {
    let user = user.trim();
    if user.is_empty() || user.len() > 64 || user.starts_with('-') || !user.bytes().all(name_byte) {
        return Err(SftpElevationError::InvalidUser(
            "expected 1–64 ASCII name characters without a leading dash".into(),
        ));
    }
    Ok(user.into())
}

pub fn validate_sftp_server_path(path: &str) -> Result<String, SftpElevationError> {
    let path = path.trim();
    if !(2..=MAX_SERVER_PATH_BYTES).contains(&path.len())
        || !path.starts_with('/')
        || path.split('/').any(|part| part == "..")
        || !path
            .bytes()
            .all(|b| name_byte(b) || matches!(b, b'/' | b'+'))
    {
        return Err(SftpElevationError::InvalidServerPath(
            "expected an absolute executable path without traversal or shell syntax".into(),
        ));
    }
    Ok(path.into())
}

pub fn build_sudo_sftp_exec_command(
    target_user: &str,
    server_path: &str,
    prompt_sentinel: Option<&str>,
) -> Result<String, SftpElevationError> {
    let user = validate_sudo_user(target_user)?;
    let path = validate_sftp_server_path(server_path)?;
    let mut command = match prompt_sentinel {
        None => "sudo -n".to_owned(),
        Some(s)
            if !s.is_empty()
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b':')) =>
        {
            format!("sudo -S -p {s}")
        }
        Some(_) => {
            return Err(SftpElevationError::Transport(
                "invalid sudo prompt marker".into(),
            ));
        }
    };
    if user != DEFAULT_SUDO_USER {
        command.push_str(" -u ");
        command.push_str(&user);
    }
    Ok(format!("{command} -- {path}"))
}

const STDERR_LIMIT: usize = 16 * 1024;

pub fn classify_sudo_stderr(
    stderr: &str,
    sentinel: Option<&str>,
    password_supplied: bool,
) -> Option<SftpElevationError> {
    use SftpElevationError::*;
    let stderr = &stderr[..stderr.floor_char_boundary(STDERR_LIMIT)];
    let lower = Zeroizing::new(stderr.to_ascii_lowercase());
    let contains = |phrases: &[&str]| phrases.iter().any(|s| lower.contains(s));
    Some(
        if contains(&[
            "requiretty",
            "must have a tty",
            "no tty present",
            "a terminal is required",
        ]) {
            RequireTty
        } else if contains(&[
            "is not in the sudoers",
            "not allowed to execute",
            "may not run sudo",
        ]) {
            NotPermitted
        } else if contains(&["sudo: command not found", "sudo: not found"]) {
            SudoUnavailable
        } else if contains(&[
            "sorry, try again",
            "incorrect password",
            "authentication failure",
        ]) || (password_supplied
            && sentinel.is_some_and(|s| !s.is_empty() && stderr.matches(s).nth(1).is_some()))
        {
            AuthFailed
        } else if lower.contains("password is required") {
            PasswordRequired
        } else if lower.contains("no such file or directory")
            || (lower.contains("sftp-server") && lower.contains("not found"))
        {
            InternalSftpOnly
        } else {
            return None;
        },
    )
}

#[cfg(not(target_family = "wasm"))]
pub use native::{ElevatedSftpLaunch, open_elevated_sftp_session, probe_sftp_server_path};

#[cfg(not(target_family = "wasm"))]
mod native {
    use super::*;
    use crate::{
        SftpExecChannelOpener, SftpSession,
        session::{SFTP_REQUEST_TIMEOUT, SFTP_SINGLE_FILE_MAX_INFLIGHT_BYTES},
    };
    use bytes::Bytes;
    use parking_lot::Mutex;
    use russh::{Channel, ChannelMsg, ChannelWriteHalf, client::Msg};
    use russh_sftp::client::{
        Config, OwnedSftpWriter, SftpSession as RusshSftpSession, error::Error,
    };
    use std::{io, sync::Arc, time::Duration};
    use tokio::{io::AsyncWriteExt, sync::oneshot, time::timeout};
    use zeroize::Zeroize;

    type Failure = SftpElevationError;
    const CLOSE_WAIT: Duration = Duration::from_millis(300);

    pub struct ElevatedSftpLaunch {
        pub session: SftpSession,
        pub info: SftpElevationInfo,
    }

    // The automatic probe emits one newline-terminated path. A subsystem
    // may name a wrapper or interpreter; only accept those by explicit choice.
    pub(super) fn parse_server_probe(stdout: &[u8]) -> Result<String, Failure> {
        let invalid = || Failure::InvalidServerPath("unexpected SFTP server probe result".into());
        let output = std::str::from_utf8(stdout).map_err(|_| invalid())?;
        if output.trim().is_empty() {
            return Err(Failure::InternalSftpOnly);
        }
        let line = output.strip_suffix('\n').ok_or_else(invalid)?;
        let path = line.strip_suffix('\r').unwrap_or(line);
        if path == "internal-sftp" {
            return Err(Failure::InternalSftpOnly);
        }
        if path != path.trim() || !path.ends_with("/sftp-server") {
            return Err(invalid());
        }
        validate_sftp_server_path(path)
    }

    // Never propagate remote text or the exec request into diagnostics.
    fn transport(operation: &str) -> Failure {
        Failure::Transport(operation.into())
    }

    fn quote_script(script: &str) -> String {
        let mut result = String::from("'");
        for ch in script.chars() {
            match ch {
                '\'' => result.push_str(r"'\''"),
                '\\' => result.push_str(r"'\\'"),
                _ => result.push(ch),
            }
        }
        result.push('\'');
        result
    }

    fn build_probe_sftp_server_path_command() -> String {
        let mut command = String::new();
        for path in STANDARD_SFTP_SERVER_PATHS {
            command.push_str(&format!(
                "[ -x {path} ] && printf '%s\\n' {path} && exit 0; "
            ));
        }
        command.push_str("command -v sftp-server 2>/dev/null && exit 0;");

        let sh_script = r#"
        extract_path() {
            awk 'tolower($1) == "subsystem" && $2 == "sftp" {
                p = $3
                if (p ~ /^"[^"]+"$/)
                    p = substr(p, 2, length(p) - 2)
                if (p ~ /^\/[^"[:space:]]+$/) {
                    print p
                    exit
                }
            }'
        }

        check_path() {
            [ -f "$1" ] && [ -x "$1" ] || return 1
            printf '%s\n' "$1"
        }

        for daemon in "$(command -v sshd 2>/dev/null)" \
            /usr/sbin/sshd \
            /usr/local/sbin/sshd \
            /run/current-system/sw/bin/sshd \
            /run/current-system/sw/sbin/sshd
        do
            [ -x "$daemon" ] || continue

            if conf=$("$daemon" -G -f /etc/ssh/sshd_config 2>/dev/null) ||
               conf=$("$daemon" -T -f /etc/ssh/sshd_config 2>/dev/null)
            then
                path=$(printf '%s\n' "$conf" | extract_path)
                check_path "$path" && exit 0
                exit 1
            fi
        done

        path=$(extract_path 2>/dev/null < /etc/ssh/sshd_config)
        check_path "$path" && exit 0

        exit 1
        "#
        .trim();

        command.push_str(sh_script);

        format!("/bin/sh -c {}", quote_script(&command))
    }

    pub async fn probe_sftp_server_path<O: SftpExecChannelOpener>(
        opener: &O,
        timeout: Duration,
    ) -> Result<String, Failure> {
        tokio::time::timeout(timeout, async {
            let command = build_probe_sftp_server_path_command();

            let mut channel = opener
                .open_exec_channel()
                .await
                .map_err(|_| transport("open probe channel"))?;
            channel
                .exec(true, command)
                .await
                .map_err(|_| transport("execute server probe"))?;
            let mut stdout = Vec::new();
            const LIMIT: usize = MAX_SERVER_PATH_BYTES + 2; // Optional CR and final LF.
            let mut failed = false;
            while let Some(msg) = channel.wait().await {
                match msg {
                    ChannelMsg::Data { data } => {
                        if data.len() > LIMIT - stdout.len() {
                            failed = true;
                            break;
                        }
                        stdout.extend_from_slice(&data);
                    }
                    ChannelMsg::ExitStatus { exit_status } => {
                        failed = exit_status != 0;
                        break;
                    }
                    ChannelMsg::Failure | ChannelMsg::ExitSignal { .. } => {
                        failed = true;
                        break;
                    }
                    // SSH may deliver the command status after the stdout EOF.
                    ChannelMsg::Close => break,
                    _ => {}
                }
            }
            let _ = channel.close().await;
            if failed {
                return Err(Failure::InternalSftpOnly);
            }
            parse_server_probe(&stdout)
        })
        .await
        .map_err(|_| Failure::Timeout)?
    }

    #[derive(Default)]
    struct Diagnostics {
        bytes: Zeroizing<Vec<u8>>,
        sentinel: Option<Zeroizing<String>>,
        initialized: bool,
    }

    impl Diagnostics {
        fn failure(&self) -> Option<Failure> {
            let marker = self.sentinel.as_ref().map(|s| s.as_str());
            classify_sudo_stderr(
                &String::from_utf8_lossy(&self.bytes),
                marker,
                marker.is_some(),
            )
        }

        fn append(&mut self, data: &[u8]) -> Result<(), Failure> {
            let count = data.len().min(STDERR_LIMIT - self.bytes.len());
            self.bytes.extend_from_slice(&data[..count]);
            // Once SFTP is live, server warnings cannot be sudo challenges.
            if self.initialized {
                return Ok(());
            }
            if let Some(error) = self.failure() {
                return Err(error);
            }
            if count < data.len() {
                return Err(transport("sudo diagnostic limit exceeded"));
            }
            Ok(())
        }
    }

    async fn answer_prompt(
        channel: &mut Channel<Msg>,
        diagnostics: &mut Diagnostics,
        password: Zeroizing<String>,
    ) -> Result<(), Failure> {
        let prompt = async {
            loop {
                match channel.wait().await {
                    Some(ChannelMsg::ExtendedData { ext: 1, data }) => {
                        diagnostics.append(&data)?;
                        if diagnostics.sentinel.as_ref().is_some_and(|s| {
                            diagnostics
                                .bytes
                                .windows(s.len())
                                .any(|w| w == s.as_bytes())
                        }) {
                            return Ok(());
                        }
                    }
                    Some(
                        ChannelMsg::Eof
                        | ChannelMsg::Close
                        | ChannelMsg::ExitStatus { .. }
                        | ChannelMsg::ExitSignal { .. }
                        | ChannelMsg::Failure,
                    )
                    | None => {
                        return Err(diagnostics
                            .failure()
                            .unwrap_or_else(|| transport("sudo exited before prompt")));
                    }
                    Some(ChannelMsg::Data { .. }) => {
                        return Err(transport("unexpected stdout before SFTP initialization"));
                    }
                    _ => {}
                }
            }
        };
        match timeout(Duration::from_millis(2500), prompt).await {
            // A cached credential or NOPASSWD rule leaves the server waiting for INIT.
            Err(_) if diagnostics.bytes.is_empty() => return Ok(()),
            Err(_) => return Err(Failure::Timeout),
            Ok(result) => result?,
        }
        // Bytes keeps the zeroizing owner alive until SSH releases the last slice.
        let mut line = Zeroizing::new(Vec::with_capacity(password.len() + 1));
        line.extend_from_slice(password.as_bytes());
        line.push(b'\n');
        drop(password);
        channel
            .data_bytes(Bytes::from_owner(line))
            .await
            .map_err(|_| transport("send sudo response"))
    }

    struct Writer {
        channel: Arc<ChannelWriteHalf<Msg>>,
        // Dropped only when the SFTP session closes, signaling the channel pump to exit.
        _shutdown_tx: oneshot::Sender<()>,
    }

    impl OwnedSftpWriter for Writer {
        async fn write_owned(&mut self, data: Bytes) -> io::Result<()> {
            self.channel
                .data_bytes(data)
                .await
                .map_err(|_| io::ErrorKind::BrokenPipe.into())
        }

        async fn shutdown(&mut self) -> io::Result<()> {
            self.channel
                .eof()
                .await
                .map_err(|_| io::ErrorKind::BrokenPipe.into())
        }
    }

    async fn initialize(
        channel: Channel<Msg>,
        diagnostics: Diagnostics,
    ) -> Result<(RusshSftpSession, String), Failure> {
        let (mut input, output) = channel.split();
        let output = Arc::new(output);
        let (shutdown_tx, mut shutdown_rx) = oneshot::channel::<()>();
        let writer = Writer {
            channel: output.clone(),
            _shutdown_tx: shutdown_tx,
        };
        let (mut bridge, reader) = tokio::io::duplex(256 * 1024);
        let diagnostics = Arc::new(Mutex::new(diagnostics));
        let captured = diagnostics.clone();
        let mut pump = tokio::spawn(async move {
            loop {
                let message = tokio::select! {
                    _ = &mut shutdown_rx => {
                        // If INIT failed early, briefly drain trailing sudo stderr so
                        // callers get the classified failure reason instead of a generic error.
                        if !captured.lock().initialized {
                            let _ = timeout(CLOSE_WAIT, async {
                                while let Some(msg) = input.wait().await {
                                    match msg {
                                        ChannelMsg::ExtendedData { ext: 1, data } => {
                                            if captured.lock().append(&data).is_err() {
                                                break;
                                            }
                                        }
                                        ChannelMsg::Eof
                                        | ChannelMsg::Close
                                        | ChannelMsg::Failure => break,
                                        _ => {}
                                    }
                                }
                            })
                            .await;
                        }
                        break;
                    }
                    msg = input.wait() => msg,
                };
                match message {
                    Some(ChannelMsg::Data { data }) => {
                        if bridge.write_all(&data).await.is_err() {
                            break;
                        }
                    }
                    Some(ChannelMsg::ExtendedData { ext: 1, data }) => {
                        if captured.lock().append(&data).is_err() {
                            break;
                        }
                    }
                    Some(ChannelMsg::ExitStatus { .. } | ChannelMsg::ExitSignal { .. }) => {
                        // Signal EOF to INIT but drain any final diagnostics until channel EOF.
                        let _ = bridge.shutdown().await;
                    }
                    Some(ChannelMsg::Eof | ChannelMsg::Close | ChannelMsg::Failure) | None => break,
                    _ => {}
                }
            }
            drop(bridge);
            let _ = timeout(CLOSE_WAIT, output.close()).await;
        });

        let config = Config {
            request_timeout_secs: SFTP_REQUEST_TIMEOUT.as_secs().max(1),
            max_outbound_inflight_bytes: SFTP_SINGLE_FILE_MAX_INFLIGHT_BYTES,
            ..Default::default()
        };
        let init = async {
            let sftp = RusshSftpSession::new_owned_with_config(reader, writer, config).await?;
            let cwd = sftp.canonicalize(".").await?;
            Ok::<_, Error>((sftp, cwd))
        };
        let fallback = match timeout(SFTP_REQUEST_TIMEOUT, init).await {
            Ok(Ok(session)) => {
                let mut diag = diagnostics.lock();
                if let Some(error) = diag.failure() {
                    return Err(error);
                }
                diag.sentinel = None;
                diag.bytes.zeroize();
                diag.initialized = true;
                return Ok(session);
            }
            Ok(Err(Error::Timeout)) | Err(_) => Failure::Timeout,
            Ok(Err(_)) => transport("initialize elevated SFTP session"),
        };
        let _ = timeout(CLOSE_WAIT, &mut pump).await;
        Err(diagnostics.lock().failure().unwrap_or(fallback))
    }

    pub async fn open_elevated_sftp_session<O>(
        connection: O,
        session_id: String,
        config: SftpElevationConfig,
        password: Option<Zeroizing<String>>,
    ) -> Result<ElevatedSftpLaunch, Failure>
    where
        O: SftpExecChannelOpener,
    {
        let target_user = match config.target_user.trim() {
            "" => DEFAULT_SUDO_USER.into(),
            user => validate_sudo_user(user)?,
        };
        let server_path = match config.custom_server_path.as_deref().map(str::trim) {
            None | Some("") => probe_sftp_server_path(&connection, SFTP_REQUEST_TIMEOUT).await?,
            Some(path) => validate_sftp_server_path(path)?,
        };
        let mut diagnostics = Diagnostics {
            sentinel: password
                .as_ref()
                .map(|_| Zeroizing::new(format!("OXIDE_SUDO_{}:", uuid::Uuid::new_v4().simple()))),
            ..Default::default()
        };
        let command = build_sudo_sftp_exec_command(
            &target_user,
            &server_path,
            diagnostics.sentinel.as_ref().map(|s| s.as_str()),
        )?;
        let mut channel = timeout(SFTP_REQUEST_TIMEOUT, connection.open_exec_channel())
            .await
            .map_err(|_| Failure::Timeout)?
            .map_err(|_| transport("open sudo channel"))?;
        let start = async {
            channel
                .exec(true, command)
                .await
                .map_err(|_| transport("execute sudo"))?;
            if let Some(password) = password {
                answer_prompt(&mut channel, &mut diagnostics, password).await?;
            }
            Ok(())
        };
        if let Err(error) = timeout(SFTP_REQUEST_TIMEOUT, start)
            .await
            .unwrap_or(Err(Failure::Timeout))
        {
            let _ = timeout(CLOSE_WAIT, channel.close()).await;
            return Err(error);
        }
        let (sftp, cwd) = initialize(channel, diagnostics).await?;
        Ok(ElevatedSftpLaunch {
            session: SftpSession::from_elevated(connection, session_id, sftp, cwd, &target_user),
            info: SftpElevationInfo {
                target_user,
                server_path,
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use SftpElevationError::*;

    #[test]
    fn sudo_arguments_reject_options_traversal_and_shell_syntax() {
        assert_eq!(validate_sudo_user(" svc_1.a-b ").unwrap(), "svc_1.a-b");
        assert_eq!(
            validate_sftp_server_path(" /opt/a+b_1.2/sftp-server ").unwrap(),
            "/opt/a+b_1.2/sftp-server"
        );
        for user in [
            "",
            "-u",
            "a b",
            "a;id",
            "a'b",
            "a\nb",
            "a$(id)",
            &"a".repeat(65),
        ] {
            assert!(
                matches!(validate_sudo_user(user), Err(InvalidUser(_))),
                "{user:?}"
            );
        }
        for path in [
            "/",
            "../server",
            "bin/server",
            "/a/../b",
            "/a b",
            "/a;id",
            "/a\"b",
            "/a'b",
            "/a$HOME",
            "/a|id",
            "/a\nb",
            "/a\0b",
            &format!("/{}", "x".repeat(256)),
        ] {
            assert!(
                matches!(validate_sftp_server_path(path), Err(InvalidServerPath(_))),
                "{path:?}"
            );
        }
    }

    #[cfg(not(target_family = "wasm"))]
    #[test]
    fn automatic_elevation_accepts_only_one_complete_sftp_server_path() {
        use native::parse_server_probe;

        let nix = "/nix/store/0123456789abcdfghijklmnpqrsvwxyz-openssh-10.6p1/libexec/sftp-server";
        for (wire, expected) in [
            (format!("{nix}\n"), nix),
            (
                "/usr/lib/openssh/sftp-server\r\n".into(),
                "/usr/lib/openssh/sftp-server",
            ),
        ] {
            assert_eq!(parse_server_probe(wire.as_bytes()).unwrap(), expected);
        }
        for missing in [b"".as_slice(), b"internal-sftp\n"] {
            assert!(matches!(parse_server_probe(missing), Err(InternalSftpOnly)));
        }
        for wire in [
            "/usr/bin/env\n",
            "/opt/bin/custom-sftp-server\n",
            "/usr/lib/sftp-server -l INFO\n",
            "/opt/../bin/sftp-server\n",
            "/opt/bin/sftp-server\n/usr/lib/sftp-server\n",
            "/opt/bin/sftp-server",
            "relative/sftp-server\n",
        ] {
            assert!(
                matches!(
                    parse_server_probe(wire.as_bytes()),
                    Err(InvalidServerPath(_))
                ),
                "{wire:?}"
            );
        }
    }

    #[test]
    fn sudo_exec_uses_direct_commands_and_redacts_invalid_prompts() {
        let prompt = Some("TEST_1-x:");
        for (user, marker, expected) in [
            ("root", None, "sudo -n -- /bin/server"),
            ("ops", None, "sudo -n -u ops -- /bin/server"),
            ("root", prompt, "sudo -S -p TEST_1-x: -- /bin/server"),
            ("ops", prompt, "sudo -S -p TEST_1-x: -u ops -- /bin/server"),
        ] {
            assert_eq!(
                build_sudo_sftp_exec_command(user, "/bin/server", marker).unwrap(),
                expected
            );
        }
        let invalid = "TEST_MARKER;id";
        let error = build_sudo_sftp_exec_command("root", "/bin/server", Some(invalid)).unwrap_err();
        assert!(!format!("{error} {error:?}").contains("TEST_MARKER"));
    }

    #[test]
    fn sudo_errors_distinguish_policy_authentication_and_missing_executables() {
        for (message, expected) in [
            (
                "no tty present and no askpass program specified",
                RequireTty,
            ),
            ("requiretty: a password is required", RequireTty),
            ("user is not in the sudoers file", NotPermitted),
            ("not allowed to execute sftp-server", NotPermitted),
            ("sudo: command not found", SudoUnavailable),
            ("sh: sudo: not found", SudoUnavailable),
            ("Sorry, try again.", AuthFailed),
            ("incorrect password", AuthFailed),
            ("authentication failure", AuthFailed),
            ("a password is required", PasswordRequired),
            (
                "sudo: /bin/sftp-server: command not found",
                InternalSftpOnly,
            ),
            ("No such file or directory", InternalSftpOnly),
        ] {
            assert_eq!(
                classify_sudo_stderr(message, None, false),
                Some(expected),
                "{message}"
            );
        }
        let marker = Some("PROMPT:");
        assert_eq!(
            classify_sudo_stderr("PROMPT:PROMPT:", marker, true),
            Some(AuthFailed)
        );
        assert_eq!(classify_sudo_stderr("PROMPT:", marker, true), None);
        assert_eq!(classify_sudo_stderr("", None, false), None);
    }
}
