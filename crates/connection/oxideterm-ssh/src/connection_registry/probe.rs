use super::{REMOTE_ENV_PHASE_A_CMD, REMOTE_ENV_PHASE_B_UNIX_CMD, REMOTE_ENV_PHASE_B_WINDOWS_CMD};
use crate::SshTransportError;
use oxideterm_terminal_encoding::{TerminalEncoding, TerminalInputEncoder, TerminalOutputDecoder};
use oxideterm_terminal_engine_core::stream::{TextObserver, TextStream};
use regex::Regex;
use russh::ChannelMsg;
use std::{fmt, sync::LazyLock};
use zeroize::{Zeroize, Zeroizing};

#[derive(Debug, Eq, PartialEq)]
pub struct RemoteEnvDiagnostics {
    pub attempts: Vec<(crate::SshCommandChannel, RemoteEnvProbe)>,
}

#[derive(Clone, Eq, PartialEq)]
pub struct RemoteEnvProbe {
    pub stage: RemoteEnvStage,
    pub failure: RemoteEnvFailure,
    last_line: Option<Zeroizing<String>>,
}

impl RemoteEnvProbe {
    pub fn last_line(&self) -> Option<&str> {
        self.last_line.as_ref().map(|line| line.as_str())
    }
}

// Even sanitized remote text belongs only in the local, expanded view.
impl fmt::Debug for RemoteEnvProbe {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RemoteEnvProbe")
            .field("stage", &self.stage)
            .field("failure", &self.failure)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum RemoteEnvStage {
    #[default]
    OpenChannel,
    RequestPty,
    StartShell,
    LoginAction(usize),
    WaitForStableOutput,
    WaitForShell,
    CheckCommand,
    WaitForChannel,
    DetectPlatform,
    ReadEnvironment,
}

impl RemoteEnvStage {
    pub fn code(self) -> &'static str {
        match self {
            Self::OpenChannel => "open_channel",
            Self::RequestPty => "request_pty",
            Self::StartShell => "start_shell",
            Self::LoginAction(_) => "login_action",
            Self::WaitForStableOutput => "wait_for_stable_output",
            Self::WaitForShell => "wait_for_shell",
            Self::CheckCommand => "check_command",
            Self::WaitForChannel => "wait_for_channel",
            Self::DetectPlatform => "detect_platform",
            Self::ReadEnvironment => "read_environment",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RemoteEnvFailure {
    NoOutput,
    Unrecognized,
    Timeout,
    Rejected,
    Unavailable,
    Channel,
    OutputLimit,
    CredentialRequired,
    InvalidLogin,
    Exit(u32),
}

impl RemoteEnvFailure {
    pub(crate) fn from_transport(error: &SshTransportError) -> Self {
        match error {
            SshTransportError::Timeout => Self::Timeout,
            SshTransportError::LoginAction(failure)
            | SshTransportError::ShellReadiness(failure) => *failure,
            SshTransportError::CommandChannelUnavailable
            | SshTransportError::ConnectionFailed(_) => Self::Unavailable,
            SshTransportError::CommandRejected => Self::Rejected,
            SshTransportError::SampleOutputLimit { .. } => Self::OutputLimit,
            _ => Self::Channel,
        }
    }

    pub(crate) fn blocks_shell_retry(self) -> bool {
        matches!(self, Self::CredentialRequired | Self::InvalidLogin)
    }

    pub fn code(self) -> &'static str {
        match self {
            Self::NoOutput => "no_output",
            Self::Unrecognized => "unrecognized",
            Self::Timeout => "timeout",
            Self::Rejected => "rejected",
            Self::Unavailable => "unavailable",
            Self::Channel => "channel",
            Self::OutputLimit => "output_limit",
            Self::CredentialRequired => "credential_required",
            Self::InvalidLogin => "invalid_login",
            Self::Exit(_) => "exit",
        }
    }
}

/// Short-lived observer for SSH startup probes. Never attach to user traffic.
#[derive(Default)]
pub struct ProbeCapture {
    pub stage: RemoteEnvStage,
    encoding: TerminalEncoding,
    pub(crate) login: Option<std::sync::Arc<crate::login::ShellLogin>>,
    pub(crate) template_replies: Option<Vec<Zeroizing<String>>>,
    failure: Option<RemoteEnvFailure>,
    sequence: usize,
    stdout: Option<Box<ProbeStream>>,
    stderr: Option<Box<ProbeStream>>,
}

impl ProbeCapture {
    pub(crate) fn for_connection(handle: &crate::SshConnectionHandle) -> Self {
        Self {
            encoding: handle.config().shell_encoding,
            // A fresh observer can inherit a shell that already sent its login replies.
            login: handle
                .config()
                .shell_login
                .clone()
                .filter(|_| handle.has_shell_login()),
            ..Default::default()
        }
    }

    // A new prompt can start immediately after a reply, without any CR or LF.
    pub(crate) fn finish_prompt(&mut self) {
        for stream in [&mut self.stdout, &mut self.stderr].into_iter().flatten() {
            stream.lines.commit();
        }
    }

    pub(crate) fn begin_command(&mut self, command: &str) {
        // The next command may use a new exec channel. Do not join its text
        // with a partial line or an escape sequence from a previous step.
        self.stdout = None;
        self.stderr = None;
        self.sequence = 0;
        self.stage = if command == REMOTE_ENV_PHASE_A_CMD {
            RemoteEnvStage::DetectPlatform
        } else {
            RemoteEnvStage::ReadEnvironment
        };
    }

    // Keep evidence for the first failed step. The fallback command may run
    // on a channel already closed by that failure.
    pub(crate) fn active(&mut self) -> Option<&mut Self> {
        self.failure.is_none().then_some(self)
    }

    pub fn observe(&mut self, message: &ChannelMsg) {
        let (stream, data) = match message {
            ChannelMsg::Data { data } => (&mut self.stdout, data),
            ChannelMsg::ExtendedData { data, ext: 1 } => (&mut self.stderr, data),
            ChannelMsg::Failure => return self.fail(RemoteEnvFailure::Rejected),
            ChannelMsg::ExitStatus { exit_status } if *exit_status != 0 => {
                return self.fail(RemoteEnvFailure::Exit(*exit_status));
            }
            _ => return,
        };
        if data.is_empty() {
            return;
        }
        self.sequence += 1;
        let stream = stream.get_or_insert_with(|| {
            Box::new(ProbeStream {
                decoder: TerminalOutputDecoder::new(
                    self.login
                        .as_ref()
                        .map_or(self.encoding, |plan| plan.encoding),
                ),
                parser: Default::default(),
                lines: Default::default(),
            })
        });
        stream.lines.sequence = self.sequence;
        match stream.decoder.decode_to_utf8_bytes(data) {
            std::borrow::Cow::Borrowed(bytes) => stream.parser.advance(bytes, &mut stream.lines),
            std::borrow::Cow::Owned(bytes) => stream
                .parser
                .advance(&Zeroizing::new(bytes), &mut stream.lines),
        }
    }

    pub(crate) fn record_error(&mut self, error: &SshTransportError) {
        self.fail(RemoteEnvFailure::from_transport(error));
    }

    pub fn fail(&mut self, failure: RemoteEnvFailure) {
        self.failure.get_or_insert(failure);
    }

    pub(crate) fn output_failure(&self) -> RemoteEnvFailure {
        if self.sequence == 0 {
            RemoteEnvFailure::NoOutput
        } else {
            RemoteEnvFailure::Unrecognized
        }
    }

    pub fn finish(self) -> RemoteEnvProbe {
        let failure = self.failure.unwrap_or_else(|| self.output_failure());
        let last_line = [self.stdout, self.stderr]
            .into_iter()
            .flatten()
            .filter_map(|mut stream| {
                // Interactive prompts usually arrive without a trailing newline.
                stream.lines.commit();
                stream.lines.last
            })
            .max_by_key(|(sequence, _, _)| *sequence)
            .map(|(_, line, end)| {
                // A login reply can itself contain the start of a probe command.
                // Never expose an unmatched prefix after cutting off the echo.
                // Inherited shells can echo dynamic values whose owner already zeroized them.
                if self
                    .login
                    .as_ref()
                    .is_some_and(|plan| plan.dynamic_replies())
                    && self.template_replies.is_none()
                {
                    return Zeroizing::new("[REDACTED]".into());
                }
                let replies = diagnostic_replies(
                    self.login.as_deref(),
                    self.template_replies.as_deref().unwrap_or_default(),
                );
                if line[..end].char_indices().any(|(at, _)| {
                    let tail = &line[at..];
                    replies.iter().any(|reply| {
                        // An interrupted echo may end in the middle of the answer.
                        at + reply.len() > end
                            && (reply.starts_with(tail) || tail.starts_with(reply.as_str()))
                    })
                }) {
                    return Zeroizing::new("[REDACTED]".into());
                }
                redact_line(&line[..end], &replies)
            });
        RemoteEnvProbe {
            stage: self.stage,
            failure,
            last_line,
        }
    }
}

struct ProbeStream {
    decoder: TerminalOutputDecoder,
    parser: TextStream,
    lines: ProbeLines,
}

const MAX_LINE_BYTES: usize = 2048;

#[derive(Default)]
struct ProbeLines {
    current: Zeroizing<String>,
    skip_line: bool,
    sequence: usize,
    last: Option<(usize, Zeroizing<String>, usize)>,
}

impl TextObserver for ProbeLines {
    fn text(&mut self, text: &str, _: bool) {
        // Never retain a suffix whose credential label may have been truncated.
        if self.current.len() + text.len() > MAX_LINE_BYTES {
            self.skip_line = true;
        }
        if !self.skip_line {
            if self.current.is_empty() {
                self.current.reserve(MAX_LINE_BYTES);
            }
            self.current.push_str(text);
        }
    }

    fn control(&mut self, byte: u8) {
        match byte {
            b'\r' | b'\n' => self.commit(),
            b'\t' => self.text(" ", true),
            8 => {
                self.current.pop();
            }
            _ => {}
        }
    }
}

fn diagnostic_char(c: char) -> bool {
    !c.is_control() && !matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

fn diagnostic_replies(
    login: Option<&crate::login::ShellLogin>,
    dynamic: &[Zeroizing<String>],
) -> Vec<Zeroizing<String>> {
    let mut replies = Vec::new();
    let Some(plan) = login else { return replies };
    let encoder = TerminalInputEncoder::new(plan.encoding);
    let mut add = |text: &str| {
        let mut visible = Zeroizing::new(String::with_capacity(text.len()));
        visible.extend(text.chars().filter(|&c| diagnostic_char(c)));
        let trimmed = visible.trim();
        if !trimmed.is_empty() {
            replies.push(Zeroizing::new(trimmed.to_owned()));
        }
    };
    for text in plan
        .text_replies()
        .chain(dynamic.iter().map(|s| s.as_str()))
    {
        add(text);
        // Legacy encodings can replace unmappable characters on the wire.
        if let std::borrow::Cow::Owned(bytes) = encoder.encode_text(text) {
            let bytes = Zeroizing::new(bytes);
            let decoded = Zeroizing::new(
                TerminalOutputDecoder::new(plan.encoding)
                    .decode_to_utf8_bytes(&bytes)
                    .into_owned(),
            );
            if let Ok(echo) = std::str::from_utf8(&decoded)
                && echo != text
            {
                add(echo);
            }
        }
    }
    replies
}

impl ProbeLines {
    fn commit(&mut self) {
        self.current.retain(diagnostic_char);
        if !self.skip_line
            && let Some(text) = useful_line(&self.current)
        {
            self.last = Some((
                self.sequence,
                Zeroizing::new(self.current.trim().to_owned()),
                text.len(),
            ));
        }
        self.current.zeroize();
        self.skip_line = false;
    }
}

fn useful_line(text: &str) -> Option<&str> {
    // A PTY can echo the probe directly after an unterminated gateway prompt.
    let mut line = text.trim();
    const COMMANDS: [&str; 7] = [
        "echo __OXIDE_MONITOR_READY__",
        "echo __OXIDE_PROBE_",
        "echo __OXIDE_READY_",
        r"printf '\036%s:CHANNEL_READY",
        REMOTE_ENV_PHASE_A_CMD,
        REMOTE_ENV_PHASE_B_UNIX_CMD,
        REMOTE_ENV_PHASE_B_WINDOWS_CMD,
    ];
    for command in COMMANDS {
        if let Some((before, _)) = line.split_once(command) {
            line = before.trim_end();
        }
    }
    let marker = line.starts_with("===")
        && line.ends_with("===")
        && COMMANDS.iter().any(|command| command.contains(line));
    if line.is_empty()
        || line.contains("__OXIDE_MONITOR_READY__")
        || line.contains("__OXIDE_PROBE_")
        || line.contains("__OXIDE_READY_")
        || line.contains(":CHANNEL_READY")
        || marker
        || line.starts_with("PLATFORM=")
    {
        return None;
    }
    Some(line)
}

fn redact_line(line: &str, replies: &[Zeroizing<String>]) -> Zeroizing<String> {
    static EXTRA_SECRETS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?ix)
            ((?:\b(?:bearer|passcode|otp|pin|password|passwd|passphrase|token|secret|verification\s+code)\b
                |密码|密碼|口令|验证码|驗證碼)(?:\s*[:=：]\s*|\s+))\S.*
            |\b[0-9]{6,8}\b|[a-z0-9_+/=-]{32,}
        ").expect("remote prompt redaction")
    });
    let mut safe = oxideterm_audit::redact(line);
    // An empty password prompt is useful for matching. Only mask an actual answer.
    if line.ends_with(':') && safe.strip_suffix("[REDACTED]") == Some(line) {
        safe.truncate(line.len());
    }
    if EXTRA_SECRETS.is_match(&safe) {
        safe = Zeroizing::new(
            EXTRA_SECRETS
                .replace_all(&safe, "$1[REDACTED]")
                .into_owned(),
        );
    }
    if !replies.iter().any(|reply| line.contains(reply.as_str())) {
        return safe;
    }
    // Both checks need the original bytes. A short reply can split an OTP,
    // and generic scrubbing can leave a recognizable prefix of a longer reply.
    if safe.as_str() != line {
        return Zeroizing::new("[REDACTED]".into());
    }
    // Match even inside a previous reply so overlapping answers hide their entire span.
    let mut masked = Zeroizing::new(String::with_capacity(line.len() * '•'.len_utf8()));
    let mut end = 0;
    for (start, c) in line.char_indices() {
        let covered = start < end;
        for reply in replies {
            if line[start..].starts_with(reply.as_str()) {
                end = end.max(start + reply.len());
            }
        }
        if start >= end {
            masked.push(c);
        } else if !covered {
            masked.push('•');
        }
    }
    masked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_env_login_replies_do_not_break_secret_or_overlapping_matches() {
        use crate::login::{Reply, ShellLogin, Step};
        let steps = [
            "1",
            "abc",
            "cde",
            "demotoken=sample",
            "gate\u{202a}way",
            "private echo __OXIDE_PROBE_xyz__",
        ]
        .map(|text| {
            Step::new(
                "Choose>",
                false,
                Reply::Text(Zeroizing::new(text.into())),
                true,
            )
            .unwrap()
        });
        let login = std::sync::Arc::new(ShellLogin::new(
            "profile",
            ("host", 22, "fixture"),
            Default::default(),
            std::time::Duration::from_secs(1),
            Some(steps.into()),
        ));
        for (input, expected) in [
            ("demotoken=sample", "[REDACTED]"),
            ("Confirm 123456", "[REDACTED]"),
            ("abcde选择> 1", "•选择> •"),
            ("gate\u{202a}way>", "•>"),
            ("Choose> private", "[REDACTED]"),
            ("  private echo __OXIDE_PROBE_xyz__\r\n", "[REDACTED]"),
            ("Choose host> echo __OXIDE_PROBE_1__", "Choose host>"),
            ("Choose host>", "Choose host>"),
        ] {
            let mut probe = ProbeCapture {
                login: Some(login.clone()),
                ..Default::default()
            };
            probe.observe(&ChannelMsg::Data {
                data: input.as_bytes().to_vec().into(),
            });
            assert_eq!(probe.finish().last_line(), Some(expected));
        }
    }

    #[test]
    fn remote_env_last_line_preserves_prompts_and_redacts_answers_before_display() {
        for (input, expected) in [
            ("Password:", "Password:"),
            ("验证码： 123456", "验证码： [REDACTED]"),
            (
                "Authorization: Bearer synthetic-token",
                "Authorization: [REDACTED]",
            ),
            (
                "Select host> echo __OXIDE_MONITOR_READY__\r\n===END===\n",
                "Select host>",
            ),
            ("Choose> echo __OXIDE_READY_fixture__\r\n", "Choose>"),
            (
                "=== Choose environment ===\x1b]0;hidden\x07",
                "=== Choose environment ===",
            ),
        ] {
            let mut probe = ProbeCapture::default();
            probe.observe(&ChannelMsg::Data {
                data: input.as_bytes().to_vec().into(),
            });
            let report = probe.finish();
            assert_eq!(report.last_line(), Some(expected));
        }

        let mut prompt = ProbeCapture {
            encoding: TerminalEncoding::Gbk,
            ..Default::default()
        };
        for part in [b"\xd1".as_slice(), b"\xa1\xd4\xf1> "] {
            prompt.observe(&ChannelMsg::Data {
                data: part.to_vec().into(),
            });
        }
        assert_eq!(prompt.finish().last_line(), Some("选择>"));

        use crate::login::{Reply, ShellLogin, Step};
        let login = ShellLogin::new(
            "profile",
            ("host", 22, "fixture"),
            TerminalEncoding::Gbk,
            std::time::Duration::from_secs(1),
            Some(
                [Step::new(
                    ">",
                    false,
                    Reply::Text(Zeroizing::new("a😀你".into())),
                    true,
                )
                .unwrap()]
                .into(),
            ),
        );
        let mut prompt = ProbeCapture {
            login: Some(std::sync::Arc::new(login)),
            encoding: TerminalEncoding::Gbk,
            ..Default::default()
        };
        prompt.observe(&ChannelMsg::Data {
            data: b"a?\xc4\xe3>".to_vec().into(),
        });
        assert_eq!(prompt.finish().last_line(), Some("•>"));
    }
}
