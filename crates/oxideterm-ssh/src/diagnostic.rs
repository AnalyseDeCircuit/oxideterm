//! Failure evidence for one SSH attempt. Never capture endpoints, credentials or prompts.
use crate::{ConnectionTraceStage as Stage, SshTransportError as Error};
use russh::MethodKind;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SshFailureKind {
    Dns,
    Refused,
    Unreachable,
    Timeout,
    Reset,
    Algorithm,
    HostKeyChanged,
    HostKey,
    PasswordRejected,
    PublicKeyRejected,
    InteractiveRejected,
    AuthRejected,
    MethodUnavailable,
    AdditionalAuth,
    KeyUnavailable,
    KeyPassphrase,
    AgentUnavailable,
    Pty,
    Shell,
    Unknown,
}

impl SshFailureKind {
    pub fn code(self) -> &'static str {
        use SshFailureKind::*;
        match self {
            Dns => "SSH_DNS_FAILED",
            Refused => "SSH_CONNECTION_REFUSED",
            Unreachable => "SSH_NETWORK_UNREACHABLE",
            Timeout => "SSH_TIMEOUT",
            Reset => "SSH_CONNECTION_RESET",
            Algorithm => "SSH_HANDSHAKE_NO_MATCH",
            HostKeyChanged => "SSH_HOST_KEY_CHANGED",
            HostKey => "SSH_HOST_KEY_UNVERIFIED",
            PasswordRejected | PublicKeyRejected | InteractiveRejected | AuthRejected => {
                "SSH_AUTH_REJECTED"
            }
            MethodUnavailable => "SSH_AUTH_METHOD_UNAVAILABLE",
            AdditionalAuth => "SSH_AUTH_ADDITIONAL_REQUIRED",
            KeyUnavailable => "SSH_KEY_UNAVAILABLE",
            KeyPassphrase => "SSH_KEY_PASSPHRASE",
            AgentUnavailable => "SSH_AGENT_UNAVAILABLE",
            Pty => "SSH_PTY_FAILED",
            Shell => "SSH_SHELL_FAILED",
            Unknown => "SSH_UNKNOWN",
        }
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct AuthenticationFacts {
    attempted: Vec<&'static str>,
    remaining: Vec<MethodKind>,
    partial: Option<bool>,
}

impl AuthenticationFacts {
    pub(crate) fn begin(&mut self, method: &str) {
        let method = match method {
            "password" => "password",
            "publickey" => "publickey",
            "certificate" => "certificate",
            "security-key" => "security-key",
            "agent" => "agent",
            "keyboard-interactive" => "keyboard-interactive",
            "gssapi-with-mic" => "gssapi-with-mic",
            _ => return,
        };
        // Multiple key signatures or challenge rounds are one method, not a retry suggestion.
        if self.attempted.last() != Some(&method) {
            self.attempted.push(method);
        }
        self.remaining.clear();
        self.partial = None;
    }

    pub(crate) fn rejected(&mut self, remaining: &[MethodKind], partial: bool) {
        self.remaining.extend_from_slice(remaining);
        self.partial = Some(partial);
    }

    fn rejection(&self) -> SshFailureKind {
        use SshFailureKind::*;
        if self.partial == Some(true) {
            return AdditionalAuth;
        }
        match self.attempted.last().copied() {
            Some("password")
                if !self.remaining.is_empty()
                    && !self.remaining.contains(&MethodKind::Password) =>
            {
                MethodUnavailable
            }
            Some("password") => PasswordRejected,
            Some("keyboard-interactive") => InteractiveRejected,
            Some("agent" | "publickey" | "certificate" | "security-key") => PublicKeyRejected,
            _ => AuthRejected,
        }
    }
}

#[derive(Clone, Debug)]
pub struct SshFailureDiagnostic {
    pub kind: SshFailureKind,
    auth: AuthenticationFacts,
}

impl SshFailureDiagnostic {
    pub fn shell_stage(detail: &str) -> Option<Stage> {
        if detail.contains("SSH PTY request") || detail.contains("SSH PTY confirmation") {
            Some(Stage::Pty)
        } else if detail.contains("SSH shell request") || detail.contains("SSH shell confirmation")
        {
            Some(Stage::ShellReady)
        } else {
            None
        }
    }

    pub(crate) fn transport(error: &Error, auth: Option<&AuthenticationFacts>) -> Self {
        use SshFailureKind::*;
        let auth = auth.cloned().unwrap_or_default();
        let kind = match error {
            Error::DnsResolution { .. } => Dns,
            Error::Timeout => Timeout,
            Error::AlgorithmNegotiationFailed { .. } => Algorithm,
            Error::HostKeyChanged { .. } => HostKeyChanged,
            Error::HostKeyCheckFailed(_) | Error::HostKeyUnknown { .. } => HostKey,
            Error::AuthenticationFailed(_) if auth.partial.is_some() => auth.rejection(),
            Error::AuthenticationFailed(message) => match classify_detail(message) {
                Unknown => AuthRejected,
                kind => kind,
            },
            Error::UnsupportedAuth(_) => MethodUnavailable,
            _ => classify_detail(&error.to_string()),
        };
        Self { kind, auth }
    }

    // Preflight and shell channels also have producers outside the SSH transport.
    // An unrecognized message is not evidence of a rejected password.
    pub fn from_detail(detail: &str, stage: Stage) -> Self {
        use SshFailureKind::*;
        let kind = match (classify_detail(detail), stage) {
            (Unknown, Stage::Pty) => Pty,
            (Unknown, Stage::ShellReady) => Shell,
            (kind, _) => kind,
        };
        Self {
            kind,
            auth: AuthenticationFacts::default(),
        }
    }

    pub fn stage(&self, observed: Stage) -> Stage {
        use SshFailureKind::*;
        match self.kind {
            KeyUnavailable | KeyPassphrase | AgentUnavailable
                if matches!(observed, Stage::Preparing | Stage::Queued) =>
            {
                observed
            }
            Dns | Refused | Unreachable => Stage::OpeningTransport,
            Timeout | Reset if matches!(observed, Stage::Preparing | Stage::Queued) => {
                Stage::OpeningTransport
            }
            Algorithm => Stage::SshHandshake,
            HostKeyChanged | HostKey => Stage::HostKey,
            KeyUnavailable | KeyPassphrase | AgentUnavailable | PasswordRejected
            | PublicKeyRejected | InteractiveRejected | AuthRejected | MethodUnavailable
            | AdditionalAuth => {
                if matches!(
                    observed,
                    Stage::FallbackAuthentication
                        | Stage::GssapiExchange
                        | Stage::KerberosCredentials
                ) {
                    observed
                } else {
                    Stage::Authentication
                }
            }
            Pty => Stage::Pty,
            Shell => Stage::ShellReady,
            _ => observed,
        }
    }

    pub fn can_try_interactive(&self) -> bool {
        matches!(
            self.kind,
            SshFailureKind::PasswordRejected | SshFailureKind::MethodUnavailable
        ) && self.auth.attempted.last() == Some(&"password")
            && self.auth.partial == Some(false)
            && self
                .auth
                .remaining
                .contains(&MethodKind::KeyboardInteractive)
            && !self.auth.attempted.contains(&"keyboard-interactive")
    }

    pub fn public_key_only(&self) -> bool {
        self.auth.remaining == [MethodKind::PublicKey]
    }

    /// The copy action accepts no free-form values, even for unknown server failures.
    pub fn report(&self, stage: Stage, reconnect: bool, hop: Option<(u32, u32)>) -> String {
        use std::fmt::Write as _;
        let mut result = format!(
            "Platform: {}\nProtocol: SSH\nMode: {}\nStage: {stage:?}\nDiagnostic: {}",
            std::env::consts::OS,
            if reconnect { "Reconnect" } else { "Connect" },
            self.kind.code()
        );
        if let Some((index, total)) = hop {
            let _ = write!(result, "\nHop: {index}/{total}");
        }
        if !self.auth.attempted.is_empty() {
            let _ = write!(
                result,
                "\nMethods tried: {}",
                self.auth.attempted.join(", ")
            );
        }
        if let Some(partial) = self.auth.partial {
            let _ = write!(result, "\nPartial success: {partial}");
        }
        if !self.auth.remaining.is_empty() {
            let methods: Vec<&'static str> = self.auth.remaining.iter().map(Into::into).collect();
            let _ = write!(result, "\nRemaining methods: {}", methods.join(", "));
        }
        result
    }
}

fn classify_detail(detail: &str) -> SshFailureKind {
    use SshFailureKind::*;
    let text = detail.to_ascii_lowercase();
    let has = |terms: &[&str]| terms.iter().any(|term| text.contains(term));
    if has(&[
        "dns resolution failed",
        "failed to lookup address",
        "name or service not known",
    ]) {
        Dns
    } else if has(&["algorithm negotiation failed", "no common algorithm"]) {
        Algorithm
    } else if has(&["host key changed", "host key mismatch"]) {
        HostKeyChanged
    } else if has(&["host key check failed", "host key is unknown"]) {
        HostKey
    } else if has(&["ssh agent", "ssh_auth_sock"]) {
        AgentUnavailable
    } else if has(&[
        "key requires a passphrase",
        "invalid ssh key passphrase",
        "passphrase required",
    ]) {
        KeyPassphrase
    } else if has(&[
        "failed to read ssh key",
        "no default ssh key",
        "unsupported ssh private key",
        "no ssh key",
        "private key file",
        "identityfile",
    ]) {
        KeyUnavailable
    } else if has(&["connection refused", "os error 10061", "actively refused"]) {
        Refused
    } else if has(&[
        "no route to host",
        "network is unreachable",
        "host is unreachable",
        "os error 10051",
        "os error 10065",
    ]) {
        Unreachable
    } else if has(&["timed out", "timeout"]) {
        Timeout
    } else if has(&[
        "connection reset",
        "os error 10054",
        "connection closed",
        "broken pipe",
    ]) {
        Reset
    } else if has(&["pty request", "allocate pty", "pty allocation"]) {
        Pty
    } else if has(&["shell request", "request shell"]) {
        Shell
    } else if has(&["ssh authentication failed", "permission denied ("]) {
        AuthRejected
    } else {
        Unknown
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diagnostic_offers_only_untried_interactive_auth_and_exports_protocol_facts() {
        use MethodKind::{KeyboardInteractive, Password, PublicKey};
        let error = Error::AuthenticationFailed("fixture-user@example.invalid:private-path".into());
        let mut facts = AuthenticationFacts::default();
        facts.begin("none");
        facts.begin("password");
        facts.rejected(&[Password, KeyboardInteractive, PublicKey], false);
        let failure = SshFailureDiagnostic::transport(&error, Some(&facts));
        assert_eq!(failure.kind, SshFailureKind::PasswordRejected);
        assert!(failure.can_try_interactive());
        assert_eq!(
            failure.report(Stage::Authentication, true, Some((2, 3))),
            format!(
                "Platform: {}\nProtocol: SSH\nMode: Reconnect\nStage: Authentication\nDiagnostic: SSH_AUTH_REJECTED\nHop: 2/3\nMethods tried: password\nPartial success: false\nRemaining methods: password, keyboard-interactive, publickey",
                std::env::consts::OS
            )
        );

        facts.begin("keyboard-interactive");
        facts.rejected(&[KeyboardInteractive], false);
        let failure = SshFailureDiagnostic::transport(&error, Some(&facts));
        assert_eq!(failure.kind, SshFailureKind::InteractiveRejected);
        assert!(!failure.can_try_interactive());

        for (remaining, partial, kind) in [
            (&[PublicKey][..], false, SshFailureKind::MethodUnavailable),
            (
                &[KeyboardInteractive][..],
                true,
                SshFailureKind::AdditionalAuth,
            ),
            (&[][..], false, SshFailureKind::PasswordRejected),
        ] {
            let mut facts = AuthenticationFacts::default();
            facts.begin("password");
            facts.rejected(remaining, partial);
            let failure = SshFailureDiagnostic::transport(&error, Some(&facts));
            assert_eq!(failure.kind, kind);
            assert!(!failure.can_try_interactive());
        }
    }
}
