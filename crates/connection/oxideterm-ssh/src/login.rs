// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Login steps shared by the visible terminal and independent SSH channels.

use crate::{
    ProbeCapture, RemoteEnvFailure, RemoteEnvStage, SshConnectionHandle, SshTransportError,
};
use oxideterm_terminal_encoding::{TerminalEncoding, TerminalInputEncoder, TerminalOutputDecoder};
use oxideterm_terminal_engine_core::stream::PrintableTextFilter;
use oxideterm_terminal_triggers::{
    MAX_LOGICAL_LINE_BYTES, TerminalTriggerMatch, TerminalTriggerMatchMode, compile_output_pattern,
};
use russh::{Channel, ChannelMsg, client};
use sha2::{Digest, Sha256};
use std::{collections::VecDeque, time::Duration};
use zeroize::{Zeroize, Zeroizing};

pub const MAX_STEPS: usize = 32;

/// Immutable profile data. Each new channel owns its own matching state and deadlines.
pub struct ShellLogin {
    pool_suffix: String,
    host: String,
    port: u16,
    username: String,
    timeout: Duration,
    pub(crate) encoding: TerminalEncoding,
    steps: Option<VecDeque<Step>>,
}

impl PartialEq for ShellLogin {
    fn eq(&self, other: &Self) -> bool {
        self.pool_suffix == other.pool_suffix
    }
}
impl Eq for ShellLogin {}

impl ShellLogin {
    pub fn new(
        owner_id: &str,
        (host, port, username): (&str, u16, &str),
        encoding: TerminalEncoding,
        timeout: Duration,
        steps: Option<VecDeque<Step>>,
    ) -> Self {
        let mut hash = Sha256::new();
        let mut field = |bytes: &[u8]| {
            hash.update(bytes.len().to_be_bytes());
            hash.update(bytes);
        };
        field(owner_id.as_bytes());
        field(host.as_bytes());
        field(&port.to_be_bytes());
        field(username.as_bytes());
        field(encoding.label().as_bytes());
        field(&timeout.as_secs().to_be_bytes());
        for step in steps.iter().flatten() {
            field(step.pattern.matcher.as_str().as_bytes());
            field(&[step.enter as u8]);
            match &step.reply {
                Reply::Text(text) => {
                    field(b"text");
                    field(text.as_bytes());
                }
                Reply::Credential(reference) => {
                    field(b"credential");
                    field(reference.id.as_bytes());
                    field(reference.revision.as_bytes());
                }
            }
        }
        Self {
            pool_suffix: format!("|shell-login={:x}", hash.finalize()),
            host: host.to_owned(),
            port,
            username: username.to_owned(),
            timeout,
            encoding,
            steps,
        }
    }

    pub(crate) fn pool_suffix(&self) -> &str {
        &self.pool_suffix
    }

    pub(crate) fn text_replies(&self) -> impl Iterator<Item = &str> {
        self.steps
            .iter()
            .flatten()
            .filter_map(|step| match step.reply() {
                Reply::Text(text) if !text.trim().is_empty() => Some(text.trim()),
                _ => None,
            })
    }
}

#[derive(Clone)]
pub struct Credential {
    pub connection_id: String,
    pub id: String,
    pub label: String,
    pub revision: String,
}

pub enum Reply {
    Text(Zeroizing<String>),
    Credential(Credential),
}

struct PromptPattern {
    source: String,
    regex: bool,
    matcher: regex::Regex,
}

impl PromptPattern {
    fn compile(expect: &str, regex: bool) -> Option<std::sync::Arc<Self>> {
        use std::sync::{Arc, Weak};
        // Only share the matcher while a real plan owns it. Never cache replies,
        // credential references, timeouts or the stream position of a session.
        static RECENT: parking_lot::Mutex<VecDeque<Weak<PromptPattern>>> =
            parking_lot::Mutex::new(VecDeque::new());
        let existing = RECENT
            .lock()
            .iter()
            .rev()
            .filter_map(Weak::upgrade)
            .find(|p| p.regex == regex && p.source == expect);
        if existing.is_some() {
            return existing;
        }
        let rule = TerminalTriggerMatch {
            pattern: expect.to_owned(),
            mode: if regex {
                TerminalTriggerMatchMode::Regex
            } else {
                TerminalTriggerMatchMode::Literal
            },
            case_sensitive: true,
            whole_word: false,
        };
        let matcher = compile_output_pattern(&rule).ok()?;
        let result = Arc::new(Self {
            source: rule.pattern,
            regex,
            matcher,
        });
        let mut recent = RECENT.lock();
        recent.retain(|entry| entry.strong_count() != 0);
        if recent.len() >= 64 {
            recent.pop_front();
        }
        recent.push_back(Arc::downgrade(&result));
        Some(result)
    }
}

pub struct Step {
    pattern: std::sync::Arc<PromptPattern>,
    reply: Reply,
    enter: bool,
}

impl Step {
    pub fn new(expect: &str, regex: bool, reply: Reply, enter: bool) -> Option<Self> {
        if let Reply::Text(text) = &reply
            && (text.len() > 4096
                || text.chars().any(char::is_control)
                || (!enter && text.is_empty()))
        {
            return None;
        }
        let pattern = PromptPattern::compile(expect, regex)?;
        Some(Self {
            pattern,
            reply,
            enter,
        })
    }

    pub fn reply(&self) -> &Reply {
        &self.reply
    }

    pub fn encode(&self, encoder: TerminalInputEncoder, value: &str) -> Zeroizing<Vec<u8>> {
        let mut encoded = Zeroizing::new(encoder.encode_text(value).into_owned());
        if self.enter {
            let mut line = Zeroizing::new(Vec::with_capacity(encoded.len() + 1));
            line.extend_from_slice(&encoded);
            line.push(b'\r');
            encoded = line;
        }
        encoded
    }
}

#[derive(Default)]
pub struct PromptMatcher {
    line: Zeroizing<String>,
}

pub enum PromptMatch {
    Waiting,
    Matched,
    Overflow,
}

impl PromptMatcher {
    // A prompt can be split between reads and need not end with a line break.
    pub fn observe(&mut self, step: &Step, text: &str) -> PromptMatch {
        for segment in text.split_inclusive(['\r', '\n']) {
            let line = segment.trim_end_matches(['\r', '\n']);
            if self.line.len().saturating_add(line.len()) > MAX_LOGICAL_LINE_BYTES {
                return PromptMatch::Overflow;
            }
            self.line.push_str(line);
            if step
                .pattern
                .matcher
                .find(&self.line)
                .is_some_and(|m| !m.is_empty())
            {
                self.line.zeroize();
                return PromptMatch::Matched;
            }
            if line.len() != segment.len() {
                self.line.zeroize();
            }
        }
        PromptMatch::Waiting
    }
}

#[derive(Default)]
struct LoginOutput {
    filter: PrintableTextFilter,
    matcher: PromptMatcher,
}

impl LoginOutput {
    fn observe(
        &mut self,
        decoder: &mut TerminalOutputDecoder,
        step: &Step,
        data: &[u8],
    ) -> PromptMatch {
        let text = Zeroizing::new(match decoder.decode_to_utf8_bytes(data) {
            std::borrow::Cow::Borrowed(bytes) => self.filter.filter(bytes),
            std::borrow::Cow::Owned(bytes) => self.filter.filter(&Zeroizing::new(bytes)),
        });
        self.matcher.observe(step, &text)
    }
}

impl SshConnectionHandle {
    pub fn has_shell_login(&self) -> bool {
        self.config().discovery_origin.is_none() && self.config().shell_login.is_some()
    }

    /// Run only on a newly requested shell. No terminal input or credential
    /// approval belongs to this channel, even if the transport is shared.
    pub async fn run_shell_login(
        &self,
        channel: &mut Channel<client::Msg>,
        mut probe: Option<&mut ProbeCapture>,
    ) -> Result<(), SshTransportError> {
        use RemoteEnvFailure as Failure;
        let config = self.config();
        let Some(plan) = config
            .shell_login
            .as_ref()
            .filter(|_| self.has_shell_login())
        else {
            return Ok(());
        };
        if let Some(report) = probe.as_deref_mut() {
            // Share the immutable plan only until this probe has scrubbed echoed replies.
            report.login = Some(plan.clone());
            report.stage = RemoteEnvStage::LoginAction(1);
        }
        let Some(steps) = plan.steps.as_ref().filter(|steps| {
            (1..=MAX_STEPS).contains(&steps.len())
                && (1..=300).contains(&plan.timeout.as_secs())
                && config.host == plan.host
                && config.port == plan.port
                && config.username == plan.username
        }) else {
            return Err(SshTransportError::LoginAction(Failure::InvalidLogin));
        };
        let encoder = TerminalInputEncoder::new(plan.encoding);
        let mut stdout = TerminalOutputDecoder::new(plan.encoding);
        let mut stderr = TerminalOutputDecoder::new(plan.encoding);
        for (index, step) in steps.iter().enumerate() {
            if let Some(report) = probe.as_deref_mut() {
                report.stage = RemoteEnvStage::LoginAction(index + 1);
            }
            let Reply::Text(text) = &step.reply else {
                return Err(SshTransportError::LoginAction(Failure::CredentialRequired));
            };
            let deadline = tokio::time::Instant::now() + plan.timeout;
            let result = tokio::time::timeout_at(deadline, async {
                use futures_util::FutureExt;
                let mut out = LoginOutput::default();
                let mut err = LoginOutput::default();
                let mut matched = false;
                loop {
                    if tokio::time::Instant::now() >= deadline {
                        return Err(Failure::Timeout);
                    }
                    // Drain already queued output before writing. A following step
                    // must not match a prompt that predates this reply.
                    let message = if matched {
                        let Some(message) = channel.wait().now_or_never() else {
                            break;
                        };
                        message
                    } else {
                        channel.wait().await
                    }
                    .ok_or(Failure::Channel)?;
                    if let Some(report) = probe.as_deref_mut() {
                        report.observe(&message);
                    }
                    let observed = match message {
                        ChannelMsg::Failure => return Err(Failure::Rejected),
                        ChannelMsg::ExitStatus { exit_status } => {
                            return Err(Failure::Exit(exit_status));
                        }
                        ChannelMsg::Eof | ChannelMsg::Close => return Err(Failure::Channel),
                        ChannelMsg::Data { data } if !matched => {
                            out.observe(&mut stdout, step, &data)
                        }
                        ChannelMsg::ExtendedData { data, ext: 1 } if !matched => {
                            err.observe(&mut stderr, step, &data)
                        }
                        _ => continue,
                    };
                    match observed {
                        PromptMatch::Matched => matched = true,
                        PromptMatch::Overflow => return Err(Failure::OutputLimit),
                        PromptMatch::Waiting => {}
                    }
                }
                let bytes = step.encode(encoder, text);
                if let Some(report) = probe.as_deref_mut() {
                    report.finish_prompt();
                }
                channel
                    .data(bytes.as_slice())
                    .await
                    .map_err(|_| Failure::Channel)
            })
            .await
            .unwrap_or(Err(Failure::Timeout));
            result.map_err(SshTransportError::LoginAction)?;
        }
        Ok(())
    }
}
