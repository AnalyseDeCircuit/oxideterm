// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Login steps shared by the visible terminal and independent SSH channels.

use crate::{
    ProbeCapture, RemoteEnvFailure, RemoteEnvStage, SshConnectionHandle, SshTransportError,
};
use oxideterm_terminal_encoding::{TerminalEncoding, TerminalInputEncoder, TerminalOutputDecoder};
use oxideterm_terminal_engine_core::stream::{TextObserver, TextStream};
use oxideterm_terminal_triggers::{LoginPattern, OutputHistory, PreviousMatch};
use oxideterm_terminal_triggers::{
    MAX_LOGICAL_LINE_BYTES, TerminalTriggerMatch, TerminalTriggerMatchMode, compile_login_prompt,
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
            field(&[
                step.enter as u8,
                step.pattern.regex as u8,
                step.output.lines(),
            ]);
            if let Some(p) = &step.previous {
                field(&[
                    p.matcher.mode as u8,
                    p.matcher.case_sensitive as u8,
                    p.matcher.whole_word as u8,
                ]);
                field(p.matcher.pattern.as_bytes());
            }
            match &step.reply {
                Reply::Text(text) => {
                    field(b"text");
                    field(text.as_bytes());
                }
                Reply::Template(text) => {
                    field(b"template");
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

    pub(crate) fn dynamic_replies(&self) -> bool {
        self.steps
            .iter()
            .flatten()
            .any(|s| matches!(s.reply, Reply::Template(_)))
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
    Template(Zeroizing<String>),
    Credential(Credential),
}

struct PromptPattern {
    source: String,
    regex: bool,
    matcher: regex::Regex,
    max_bytes: Option<usize>,
    suffix: Option<u8>,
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
        let (matcher, max_bytes, suffix) = compile_login_prompt(&rule).ok()?;
        let result = Arc::new(Self {
            source: rule.pattern,
            regex,
            matcher,
            max_bytes,
            suffix,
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
    output: LoginPattern,
    previous: Option<PreviousMatch>,
    credential_prompt: Option<fn(&str) -> bool>,
}

impl Step {
    pub fn new(expect: &str, regex: bool, reply: Reply, enter: bool) -> Option<Self> {
        Self::with_previous(expect, regex, reply, enter, None)
    }
    pub fn with_previous(
        expect: &str,
        regex: bool,
        reply: Reply,
        enter: bool,
        previous: Option<&PreviousMatch>,
    ) -> Option<Self> {
        if let Reply::Text(text) | Reply::Template(text) = &reply
            && (text.len() > 4096
                || text.chars().any(char::is_control)
                || (!enter && text.is_empty()))
        {
            return None;
        }
        let pattern = PromptPattern::compile(expect, regex)?;
        let template = match &reply {
            Reply::Template(text) if text.is_empty() => return None,
            Reply::Template(text) => Some(text.as_str()),
            _ => None,
        };
        let output = LoginPattern::new(&pattern.matcher, previous, template).ok()?;
        Some(Self {
            pattern,
            output,
            previous: previous.cloned(),
            credential_prompt: None,
            reply,
            enter,
        })
    }

    /// The terminal owns the password prompt classifier. Apply it to the actual line
    /// as well as the saved expression, including in a separate command shell.
    pub fn guard_credential_prompt(mut self, detect: fn(&str) -> bool) -> Self {
        self.credential_prompt = Some(detect);
        self
    }

    pub fn literal_variables(&self) -> impl Iterator<Item = &str> {
        let text = match &self.reply {
            Reply::Template(text) => text.as_str(),
            _ => "",
        };
        self.output.literal_variables(text)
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
    history: Option<OutputHistory>,
    carriage: bool,
    last_match: Option<std::ops::Range<usize>>,
    // Retain the last prompt's start even while it is being corrected.
    // A backspace must not revive a previous match on the same line.
    prompt_start: Option<usize>,
    after_prompt: bool,
}

pub enum PromptMatch {
    Waiting,
    Replaced(Option<Zeroizing<String>>),
    Overflow,
    Invalid,
}

impl PromptMatcher {
    pub fn observe(&mut self, step: &Step, text: &str) -> PromptMatch {
        let mut latest = PromptMatch::Waiting;
        for segment in text.split_inclusive(|c: char| c.is_control() && c != '\t') {
            let body = segment.trim_end_matches(|c: char| c.is_control() && c != '\t');
            let control = segment[body.len()..].chars().next();
            let backspace = control == Some('\x08');
            if !body.is_empty() || backspace {
                if self.carriage {
                    self.end_line(step, false);
                }
                // A prompt may end with CRLF. Only a subsequent visible edit
                // supersedes the reply; a split CRLF alone must not revoke it.
                if std::mem::take(&mut self.after_prompt) {
                    latest = PromptMatch::Replaced(None);
                }
                let before = self.line.len();
                if before.saturating_add(body.len()) > MAX_LOGICAL_LINE_BYTES {
                    return PromptMatch::Overflow;
                }
                self.line.push_str(body);
                // Remember a prompt erased inside this same packet as a menu
                // boundary, just as when its backspace arrives separately.
                if backspace && !body.is_empty() {
                    match self.scan(step, before, false) {
                        PromptMatch::Waiting => {}
                        matched @ PromptMatch::Replaced(_) => latest = matched,
                        error => return error,
                    }
                }
                if backspace && let Some((at, _)) = self.line.char_indices().next_back() {
                    self.line.as_mut_str()[at..].zeroize();
                    self.line.truncate(at);
                }
                match self.scan(
                    step,
                    if backspace { self.line.len() } else { before },
                    backspace,
                ) {
                    PromptMatch::Waiting => {}
                    matched @ PromptMatch::Replaced(_) => latest = matched,
                    error => return error,
                }
            }
            match control {
                Some('\n') => self.end_line(step, true),
                Some('\r') => self.carriage = true,
                _ => {}
            }
        }
        latest
    }

    fn end_line(&mut self, step: &Step, completed: bool) {
        if self.prompt_start.take().is_some() {
            // A new menu must never see rows preceding an earlier prompt,
            // even when that prompt failed its previous-output condition.
            if let Some(history) = &mut self.history {
                history.clear();
            }
            self.after_prompt = true;
        } else if completed && step.output.lines() != 0 {
            self.history
                .get_or_insert_with(|| OutputHistory::new(step.output.lines()))
                .push(&self.line);
        }
        self.line.zeroize();
        self.carriage = false;
        self.last_match = None;
    }

    fn scan(&mut self, step: &Step, before: usize, edited: bool) -> PromptMatch {
        let pattern = &step.pattern;
        let line = self.line.as_str();
        let edge = before.min(line.len());
        // Include matches ending exactly at the old edge: a word boundary,
        // end anchor or greedy capture may have changed. Keep the original
        // haystack so ^ and word boundaries still see the real prefix.
        let overlap = pattern
            .max_bytes
            .map_or(0, |n| line.floor_char_boundary(edge.saturating_sub(n)));
        let old = self.last_match.clone();
        let mut start = overlap.max(self.prompt_start.unwrap_or(0).min(edge));
        let mut found = None;
        if let Some(previous) = &old {
            if previous.start < overlap {
                start = start.max(previous.end);
                found = old.clone();
            }
        }
        let guard = step
            .credential_prompt
            .filter(|_| !matches!(step.reply, Reply::Credential(_)));
        if !edited
            && let Some(byte) = pattern.suffix
            && !line.as_bytes()[edge.saturating_sub(1)..].contains(&byte)
        {
            return if old.is_some() && guard.is_some_and(|detect| detect(line)) {
                PromptMatch::Invalid
            } else {
                PromptMatch::Waiting
            };
        }
        while let Some(m) = pattern.matcher.find_at(line, start) {
            if guard.is_some_and(|detect| detect(m.as_str())) {
                return PromptMatch::Invalid;
            }
            start = m.end();
            found = Some(m.range());
        }
        if found.is_some() && guard.is_some_and(|detect| detect(line)) {
            return PromptMatch::Invalid;
        }
        if found == old && !edited {
            return PromptMatch::Waiting;
        }
        self.last_match = found;
        let Some(range) = &self.last_match else {
            return if old.is_some() {
                PromptMatch::Replaced(None)
            } else {
                PromptMatch::Waiting
            };
        };
        self.prompt_start = Some(range.start);
        if step.previous.is_none() && !matches!(step.reply, Reply::Template(_)) {
            return PromptMatch::Replaced(Some(Zeroizing::default()));
        }
        let Some(captures) = pattern.matcher.captures_at(line, range.start) else {
            return PromptMatch::Invalid;
        };
        let template = match &step.reply {
            Reply::Template(t) => Some(t.as_str()),
            _ => None,
        };
        let history = self
            .history
            .get_or_insert_with(|| OutputHistory::new(step.output.lines()));
        match step.output.reply(history, &captures, template) {
            Ok(Some(value)) if value.len() > 4096 || value.chars().any(char::is_control) => {
                PromptMatch::Invalid
            }
            Ok(value) => PromptMatch::Replaced(value),
            Err(_) => PromptMatch::Invalid,
        }
    }
}

#[derive(Default)]
struct LoginOutput {
    filter: TextStream,
    matcher: PromptMatcher,
}

struct LoginText(Zeroizing<String>);
impl TextObserver for LoginText {
    fn text(&mut self, text: &str, _: bool) {
        self.0.push_str(text)
    }
    fn control(&mut self, byte: u8) {
        if matches!(byte, b'\n' | b'\r' | b'\t' | 8) {
            self.0.push(byte as char)
        }
    }
}
impl LoginOutput {
    fn observe(
        &mut self,
        decoder: &mut TerminalOutputDecoder,
        step: &Step,
        data: &[u8],
    ) -> PromptMatch {
        let mut text = LoginText(Zeroizing::default());
        match decoder.decode_to_utf8_bytes(data) {
            std::borrow::Cow::Borrowed(bytes) => self.filter.advance(bytes, &mut text),
            std::borrow::Cow::Owned(bytes) => {
                self.filter.advance(&Zeroizing::new(bytes), &mut text)
            }
        }
        self.matcher.observe(step, &text.0)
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
            if matches!(step.reply, Reply::Credential(_)) {
                return Err(SshTransportError::LoginAction(Failure::CredentialRequired));
            };
            let deadline = tokio::time::Instant::now() + plan.timeout;
            let result = tokio::time::timeout_at(deadline, async {
                use futures_util::FutureExt;
                let mut out = LoginOutput::default();
                let mut err = LoginOutput::default();
                let mut matched = None;
                loop {
                    if tokio::time::Instant::now() >= deadline {
                        return Err(Failure::Timeout);
                    }
                    // Drain already queued output before writing. A following step
                    // must not match a prompt that predates this reply.
                    let message = if matched.is_some() {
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
                        ChannelMsg::Data { data } => out.observe(&mut stdout, step, &data),
                        ChannelMsg::ExtendedData { data, ext: 1 } => {
                            err.observe(&mut stderr, step, &data)
                        }
                        _ => continue,
                    };
                    match observed {
                        PromptMatch::Replaced(value) => matched = value,
                        PromptMatch::Invalid => return Err(Failure::InvalidLogin),
                        PromptMatch::Overflow => return Err(Failure::OutputLimit),
                        PromptMatch::Waiting => {}
                    }
                }
                let value = matched.ok_or(Failure::InvalidLogin)?;
                let text = match &step.reply {
                    Reply::Text(text) => text,
                    _ => &value,
                };
                let bytes = step.encode(encoder, text);
                if let Some(report) = probe.as_deref_mut() {
                    if matches!(step.reply, Reply::Template(_)) {
                        report.template_replies.get_or_insert_default().push(value);
                    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shell_login_replaces_only_independent_prompts_and_rejects_unsafe_replies() {
        let mut previous = PreviousMatch::default();
        previous.matcher.pattern = r"^ID=(?P<id>[0-9]+)\nready\z".into();
        previous.matcher.mode = TerminalTriggerMatchMode::Regex;
        let step = |template: &str| {
            Step::with_previous(
                r"Pick (\d+)>",
                true,
                Reply::Template(Zeroizing::new(template.to_owned())),
                true,
                Some(&previous),
            )
            .unwrap()
        };
        let action = step("${prev.id}/${1}");
        let mut m = PromptMatcher::default();
        assert!(matches!(m.observe(&action, "ID=2\r"), PromptMatch::Waiting));
        assert!(matches!(
            m.observe(&action, "\nready\nPi"),
            PromptMatch::Waiting
        ));
        assert!(
            matches!(m.observe(&action,"ck 3> Pick 4>"),PromptMatch::Replaced(Some(v)) if v.as_str()=="2/4")
        );
        assert!(matches!(m.observe(&action, "   "), PromptMatch::Waiting));
        assert!(matches!(
            m.observe(&action, "\x08\x08\x08\x08\x08"),
            PromptMatch::Replaced(None)
        ));
        assert!(
            matches!(m.observe(&action, "8>"), PromptMatch::Replaced(Some(v)) if v.as_str() == "2/8")
        );
        assert!(matches!(
            m.observe(&action, "\nno match\nPick 5>"),
            PromptMatch::Replaced(None)
        ));
        assert!(
            matches!(m.observe(&action,"\nID=12\nready\nPick 6>"),PromptMatch::Replaced(Some(v)) if v.as_str()=="12/6")
        );
        let mut other = PromptMatcher::default();
        assert!(matches!(
            other.observe(&action, "Pick 7>"),
            PromptMatch::Replaced(None)
        ));
        let mut split = LoginOutput::default();
        let mut decoder = TerminalOutputDecoder::new(TerminalEncoding::Utf8);
        let _ = split.observe(&mut decoder, &action, b"ID=8\nready\n");
        let mut stderr = LoginOutput::default();
        assert!(matches!(
            stderr.observe(&mut decoder, &action, b"Pick 9>"),
            PromptMatch::Replaced(None)
        ));
        assert!(
            matches!(split.observe(&mut decoder,&action,b"Pick 9>"),PromptMatch::Replaced(Some(v)) if v.as_str()=="8/9")
        );
        let mixed = step("${HOME}:${prev.id}/${1}/${prev.1}/${2}/${match}/${HOME:-none}/${");
        assert_eq!(
            mixed.literal_variables().collect::<Vec<_>>(),
            ["${HOME}", "${2}"]
        );
        assert!(matches!(
            PromptMatcher::default().observe(&mixed, "ID=8\nready\nPick 9>"),
            PromptMatch::Replaced(Some(v)) if v.as_str()=="${HOME}:8/9/8/${2}/Pick 9>/${HOME:-none}/${"
        ));
        let optional = Step::new(
            r"Pick(?: (?P<id>\d*))?>",
            true,
            Reply::Template(Zeroizing::new("${HOME} ${id}".into())),
            true,
        )
        .unwrap();
        let mut matcher = PromptMatcher::default();
        for prompt in ["Pick>", "\nPick >"] {
            assert!(matches!(
                matcher.observe(&optional, prompt),
                PromptMatch::Replaced(None)
            ));
        }
        assert!(
            matches!(matcher.observe(&optional, "\nPick 5>"), PromptMatch::Replaced(Some(v)) if v.as_str() == "${HOME} 5")
        );
        for (template, input) in [
            ("${prev.match}", "ID=2\nready\nPick 1>".into()),
            ("${1}", format!("ID=2\nready\nPick {}>", "2".repeat(4097))),
        ] {
            let mut m = PromptMatcher::default();
            assert!(matches!(
                m.observe(&step(template), &input),
                PromptMatch::Invalid
            ));
        }

        let mut menu = previous.clone();
        menu.lines = 3;
        menu.matcher.pattern = r"^(?P<id>[0-9]+)\. work-api$".into();
        let select = Step::with_previous(
            "Select>",
            false,
            Reply::Template(Zeroizing::new("${prev.id}".into())),
            true,
            Some(&menu),
        )
        .unwrap()
        .guard_credential_prompt(|line| line.ends_with("Password:"));
        for split in 0..="Select>".len() {
            let mut matcher = PromptMatcher::default();
            let (a, b) = "Select>".split_at(split);
            let input = format!("5. work-api\nSelect>\n12. work-api\n{a}");
            let first = matcher.observe(&select, &input);
            let result = if b.is_empty() {
                first
            } else {
                assert!(matches!(first, PromptMatch::Replaced(None)));
                matcher.observe(&select, b)
            };
            assert!(matches!(result, PromptMatch::Replaced(Some(id)) if id.as_str() == "12"));
            assert!(matches!(
                matcher.observe(&select, " Password:"),
                PromptMatch::Invalid
            ));
        }
        let mut matcher = PromptMatcher::default();
        assert!(
            matches!(matcher.observe(&select, "5. work-api\nSelect>\r"), PromptMatch::Replaced(Some(id)) if id.as_str() == "5")
        );
        assert!(matches!(
            matcher.observe(&select, "9. staging\nSelect>"),
            PromptMatch::Replaced(None)
        ));
        let anchored = Step::new(
            r"^ID=(\d{1,3})$",
            true,
            Reply::Template(Zeroizing::new("${1}".into())),
            true,
        )
        .unwrap();
        let mut matcher = PromptMatcher::default();
        assert!(
            matches!(matcher.observe(&anchored, "ID=4"), PromptMatch::Replaced(Some(id)) if id.as_str() == "4")
        );
        assert!(
            matches!(matcher.observe(&anchored, "2"), PromptMatch::Replaced(Some(id)) if id.as_str() == "42")
        );
        assert!(matches!(
            matcher.observe(&anchored, "x"),
            PromptMatch::Replaced(None)
        ));
        let mut matcher = PromptMatcher::default();
        assert!(matches!(
            matcher.observe(&anchored, "前置文本ID="),
            PromptMatch::Waiting
        ));
        assert!(matches!(
            matcher.observe(&anchored, "8"),
            PromptMatch::Waiting
        ));
    }
}
