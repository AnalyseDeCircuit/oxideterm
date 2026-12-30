// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! One-shot SSH terminal automation. A ticket is valid for exactly one prompt
//! on one parser; neither the node nor another terminal can consume it.

use crate::TerminalEvent;
use crate::activity::TerminalActivitySender;
use oxideterm_i18n::I18n;
pub use oxideterm_ssh::login::{Credential, MAX_STEPS, Reply, Step};
use oxideterm_ssh::login::{PromptMatch, PromptMatcher};
use oxideterm_ssh::{SshOutputBoundary, SshTrackedWriteOutcome, SshTransportCommand};
use oxideterm_terminal_encoding::TerminalInputEncoder;
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex, Weak},
    time::{Duration, Instant},
};
use tokio_util::sync::CancellationToken;
use zeroize::{Zeroize, Zeroizing};

pub struct Plan {
    pub steps: VecDeque<Step>,
    pub timeout: Duration,
    pub i18n: I18n,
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
    Queued,
    Superseded,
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
    matcher: PromptMatcher,
    matched: Option<Zeroizing<String>>,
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
            matcher: PromptMatcher::default(),
            matched: None,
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
        if self.approved_boundary.is_some()
            || !matches!(
                *self.phase.lock().unwrap(),
                Phase::Waiting | Phase::Queued | Phase::Superseded
            )
        {
            return;
        }
        let Some(step) = self.plan.steps.front() else {
            return;
        };
        match self.matcher.observe(step, text) {
            PromptMatch::Waiting => {}
            PromptMatch::Replaced(value) => self.matched = value,
            PromptMatch::Invalid | PromptMatch::Overflow => {
                *self.phase.lock().unwrap() = Phase::Failed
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
            self.matched = None;
            self.matcher = PromptMatcher::default();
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
            || (!matches!(*state, Phase::Sending)
                && self
                    .approved_boundary
                    .is_some_and(|seq| seq != boundary.capture()))
        {
            self.fail(events);
            return Poll::Stop;
        }
        if self.matched.is_none()
            || consumed != boundary.capture()
            || matches!(
                *state,
                Phase::Sending | Phase::Confirm | Phase::Queued | Phase::Superseded
            )
        {
            return Poll::Continue;
        }
        let step = self.plan.steps.front().expect("active login step");
        let secret = match step.reply() {
            Reply::Credential(credential) if matches!(*state, Phase::Waiting) => {
                self.approved_boundary = Some(consumed);
                *state = Phase::Confirm;
                self.publish(Some(credential.clone()), None, events);
                return Poll::Continue;
            }
            Reply::Credential(_) => true,
            Reply::Text(_) | Reply::Template(_) => false,
        };
        let value = match (step.reply(), std::mem::replace(&mut *state, Phase::Queued)) {
            (Reply::Text(text), Phase::Waiting) => text.clone(),
            (Reply::Template(_), Phase::Waiting) => self
                .matched
                .as_ref()
                .expect("matched login template")
                .clone(),
            (Reply::Credential(_), Phase::Approved(value)) => value,
            _ => return Poll::Stop,
        };
        let encoded = step.encode(*encoder, &value);
        let echo = secret.then(|| {
            Echo::new(Zeroizing::new(
                encoded.strip_suffix(b"\r").unwrap_or(&encoded).to_vec(),
            ))
        });
        let deadline = self.deadline;
        let done = Arc::downgrade(&phase);
        let wake = self.wake.clone();
        let check = done.clone();
        Poll::Write(
            SshTransportCommand::TrackedData {
                bytes: encoded,
                require_idle_output: true,
                guard: Some((
                    self.cancel.clone(),
                    Box::new(move |write| {
                        let Some(ticket) = check.upgrade() else {
                            return false;
                        };
                        // Serialize cancellation with the first nonblocking write.
                        let mut state = ticket.lock().unwrap();
                        if Instant::now() >= deadline || !matches!(*state, Phase::Queued) {
                            return false;
                        }
                        if boundary.capture() != consumed {
                            // A queued packet isn't a write. Re-evaluate pending text after
                            // draining the new output, but never reuse a credential approval.
                            *state = if secret {
                                Phase::Failed
                            } else {
                                Phase::Superseded
                            };
                            return false;
                        }
                        if write() {
                            *state = Phase::Sending;
                        }
                        true
                    }),
                )),
                completed: Box::new(move |result| {
                    if let Some(active) = done.upgrade() {
                        let mut state = active.lock().unwrap();
                        if matches!(*state, Phase::Superseded) {
                            *state = Phase::Waiting;
                        } else if matches!(*state, Phase::Sending | Phase::Queued) {
                            *state = if result == SshTrackedWriteOutcome::Completed {
                                Phase::Sent
                            } else {
                                Phase::Failed
                            };
                        }
                        wake.notify();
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
