// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! One-shot SSH terminal automation. A ticket is valid for exactly one prompt
//! on one parser; neither the node nor another terminal can consume it.

use crate::TerminalEvent;
use crate::activity::TerminalActivitySender;
use oxideterm_i18n::I18n;
use oxideterm_ssh::{SshOutputBoundary, SshTrackedWriteOutcome, SshTransportCommand};
use oxideterm_terminal_encoding::TerminalInputEncoder;
use oxideterm_terminal_triggers::{
    MAX_LOGICAL_LINE_BYTES, TerminalTriggerMatch, TerminalTriggerMatchMode, compile_output_pattern,
};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex, Weak},
    time::{Duration, Instant},
};
use tokio_util::sync::CancellationToken;
use zeroize::{Zeroize, Zeroizing};

pub const MAX_STEPS: usize = 32;

pub struct Plan {
    pub steps: VecDeque<Step>,
    pub timeout: Duration,
    pub i18n: I18n,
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

pub struct Step {
    pattern: regex::Regex,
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
        let pattern = compile_output_pattern(&TerminalTriggerMatch {
            pattern: expect.to_owned(),
            mode: if regex {
                TerminalTriggerMatchMode::Regex
            } else {
                TerminalTriggerMatchMode::Literal
            },
            case_sensitive: true,
            whole_word: false,
        })
        .ok()?;
        Some(Self {
            pattern,
            reply,
            enter,
        })
    }
}

#[derive(Clone)]
pub struct Notice {
    pub message: String,
    pub i18n: I18n,
    pub credential: Option<Credential>,
    pub id: uuid::Uuid,
    deadline: Instant,
    ticket: Weak<Mutex<Phase>>,
    wake: TerminalActivitySender,
}

impl Notice {
    pub fn active(&self) -> bool {
        Instant::now() < self.deadline && self.ticket.strong_count() != 0
    }

    pub fn cancel(&self) {
        if let Some(ticket) = self.ticket.upgrade() {
            *ticket.lock().unwrap() = Phase::Cancelled;
            self.wake.notify();
        }
    }

    pub fn approve(&self, secret: Zeroizing<String>) {
        if !self.active() || self.credential.is_none() {
            return;
        }
        if let Some(ticket) = self.ticket.upgrade() {
            let mut phase = ticket.lock().unwrap();
            if matches!(*phase, Phase::Confirm) {
                *phase = if secret.is_empty()
                    || secret.len() > 4096
                    || secret.chars().any(char::is_control)
                {
                    Phase::Failed
                } else {
                    Phase::Approved(secret)
                };
                self.wake.notify();
            }
        }
    }
}

enum Phase {
    Waiting,
    Confirm,
    Approved(Zeroizing<String>),
    Sending,
    Sent,
    Cancelled,
    Failed,
}

pub(crate) struct Run {
    plan: Box<Plan>,
    total: usize,
    phase: Arc<Mutex<Phase>>,
    wake: TerminalActivitySender,
    cancel: CancellationToken,
    line: Zeroizing<String>,
    matched: bool,
    approved_boundary: Option<u64>,
    pub(crate) deadline: Instant,
}

impl Drop for Run {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

pub(crate) enum Poll {
    Continue,
    Write(SshTransportCommand, Option<Echo>),
    Stop,
    Complete,
}

impl Run {
    pub(crate) fn start(
        plan: Box<Plan>,
        wake: TerminalActivitySender,
        events: &mut Vec<TerminalEvent>,
    ) -> Box<Self> {
        let run = Box::new(Self {
            total: plan.steps.len(),
            deadline: Instant::now() + plan.timeout,
            plan,
            wake,
            phase: Arc::new(Mutex::new(Phase::Waiting)),
            cancel: CancellationToken::new(),
            line: Zeroizing::default(),
            matched: false,
            approved_boundary: None,
        });
        run.publish(None, None, events);
        run
    }

    fn publish(
        &self,
        credential: Option<Credential>,
        failure: Option<&str>,
        events: &mut Vec<TerminalEvent>,
    ) {
        let message = if let Some(key) = failure {
            self.plan.i18n.t(key)
        } else {
            self.plan
                .i18n
                .t("ssh.login_actions.progress")
                .replace(
                    "{{step}}",
                    &(self.total - self.plan.steps.len() + 1).to_string(),
                )
                .replace("{{total}}", &self.total.to_string())
        };
        events.push(TerminalEvent::LoginAction(Some(Box::new(Notice {
            message,
            credential,
            id: uuid::Uuid::new_v4(),
            deadline: self.deadline,
            wake: self.wake.clone(),
            ticket: if failure.is_some() {
                Weak::new()
            } else {
                Arc::downgrade(&self.phase)
            },
            i18n: self.plan.i18n.clone(),
        }))));
    }

    pub(crate) fn fail(&self, events: &mut Vec<TerminalEvent>) {
        self.publish(None, Some("ssh.login_actions.failed"), events);
    }

    pub(crate) fn observe(&mut self, text: &str) {
        if self.matched {
            return;
        }
        let Some(step) = self.plan.steps.front() else {
            return;
        };
        for segment in text.split_inclusive(['\r', '\n']) {
            let line = segment.trim_end_matches(['\r', '\n']);
            if self.line.len().saturating_add(line.len()) > MAX_LOGICAL_LINE_BYTES {
                *self.phase.lock().unwrap() = Phase::Failed;
                return;
            }
            self.line.push_str(line);
            if step.pattern.find(&self.line).is_some_and(|m| !m.is_empty()) {
                self.matched = true;
                self.line.zeroize();
                break;
            }
            if line.len() != segment.len() {
                self.line.zeroize();
            }
        }
    }

    pub(crate) fn poll(
        &mut self,
        consumed: u64,
        boundary: SshOutputBoundary,
        encoder: &mut TerminalInputEncoder,
        events: &mut Vec<TerminalEvent>,
    ) -> Poll {
        let phase = self.phase.clone();
        let mut state = phase.lock().unwrap();
        if matches!(*state, Phase::Cancelled) {
            events.push(TerminalEvent::LoginAction(None));
            return Poll::Stop;
        }
        if matches!(*state, Phase::Sent) {
            self.plan.steps.pop_front();
            if self.plan.steps.is_empty() {
                events.push(TerminalEvent::LoginAction(None));
                return Poll::Complete;
            }
            self.phase = Arc::new(Mutex::new(Phase::Waiting));
            self.matched = false;
            self.approved_boundary = None;
            self.deadline = Instant::now() + self.plan.timeout;
            self.publish(None, None, events);
            return Poll::Continue;
        }
        if Instant::now() >= self.deadline {
            self.publish(None, Some("ssh.login_actions.timeout"), events);
            return Poll::Stop;
        }
        if matches!(*state, Phase::Failed)
            || self
                .approved_boundary
                .is_some_and(|seq| seq != boundary.capture())
        {
            self.fail(events);
            return Poll::Stop;
        }
        if !self.matched
            || consumed != boundary.capture()
            || matches!(*state, Phase::Sending | Phase::Confirm)
        {
            return Poll::Continue;
        }
        let step = self.plan.steps.front().expect("active login step");
        let secret = match &step.reply {
            Reply::Credential(credential) if matches!(*state, Phase::Waiting) => {
                self.approved_boundary = Some(consumed);
                *state = Phase::Confirm;
                self.publish(Some(credential.clone()), None, events);
                return Poll::Continue;
            }
            Reply::Credential(_) => true,
            Reply::Text(_) => false,
        };
        let value = match (&step.reply, std::mem::replace(&mut *state, Phase::Sending)) {
            (Reply::Text(text), Phase::Waiting) => text.clone(),
            (Reply::Credential(_), Phase::Approved(value)) => value,
            _ => return Poll::Stop,
        };
        self.approved_boundary = None;
        let mut encoded = Zeroizing::new(encoder.encode_text(&value).into_owned());
        let echo = secret.then(|| Echo::new(encoded.clone()));
        if step.enter {
            let mut line = Zeroizing::new(Vec::with_capacity(encoded.len() + 1));
            line.extend_from_slice(&encoded);
            line.push(b'\r');
            encoded = line;
        }
        let deadline = self.deadline;
        let done = Arc::downgrade(&phase);
        let wake = self.wake.clone();
        let check = done.clone();
        Poll::Write(
            SshTransportCommand::TrackedData {
                bytes: encoded,
                guard: Some((
                    self.cancel.clone(),
                    Box::new(move |write| {
                        let Some(ticket) = check.upgrade() else {
                            return false;
                        };
                        // Serialize cancellation with the first nonblocking write.
                        let state = ticket.lock().unwrap();
                        if boundary.capture() != consumed
                            || Instant::now() >= deadline
                            || !matches!(*state, Phase::Sending)
                        {
                            return false;
                        }
                        write();
                        true
                    }),
                )),
                completed: Box::new(move |result| {
                    if let Some(active) = done.upgrade() {
                        let mut state = active.lock().unwrap();
                        if matches!(*state, Phase::Sending) {
                            *state = if result == SshTrackedWriteOutcome::Completed {
                                Phase::Sent
                            } else {
                                Phase::Failed
                            };
                            wake.notify();
                        }
                    }
                }),
            },
            echo,
        )
    }
}

// Filter a remote PTY echo before recording, plugins, the emulator and all
// text observers. Retain only an ambiguous prefix across transport chunks.
pub(crate) struct Echo {
    secret: Zeroizing<Vec<u8>>,
    matched: usize,
    pub(crate) deadline: Instant,
}

impl Echo {
    fn new(secret: Zeroizing<Vec<u8>>) -> Self {
        Self {
            secret,
            matched: 0,
            deadline: Instant::now() + Duration::from_secs(5),
        }
    }

    pub(crate) fn filter(&mut self, bytes: &[u8]) -> (Zeroizing<Vec<u8>>, bool) {
        let mut output = Zeroizing::new(Vec::with_capacity(self.matched + bytes.len()));
        output.extend_from_slice(&self.secret[..self.matched]);
        output.extend_from_slice(bytes);
        if let Some(at) = memchr::memmem::find(&output, &self.secret) {
            output[at..at + self.secret.len()].fill(b'*');
            return (output, true);
        }
        if memchr::memchr2(b'\r', b'\n', &output).is_some() {
            return (output, true);
        }
        // A repeated prefix can overlap a partial match (e.g. aaa + b for aab).
        let bound = output.len().min(self.secret.len().saturating_sub(1));
        self.matched = (1..=bound)
            .rev()
            .find(|&n| output.ends_with(&self.secret[..n]))
            .unwrap_or(0);
        let end = output.len() - self.matched;
        output[end..].zeroize();
        output.truncate(end);
        (output, false)
    }
}
