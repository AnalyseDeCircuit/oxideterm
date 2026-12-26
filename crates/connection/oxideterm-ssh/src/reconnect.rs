// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::{
    collections::{BTreeMap, HashMap},
    fmt,
    sync::{Arc, LazyLock},
    time::{Duration, SystemTime},
};

use dashmap::{DashMap, mapref::one::Ref};
use oxideterm_audit::{
    AuditCategory, AuditContext, AuditEvidence, AuditOperation, AuditOutcome, AuditSource,
};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub const GRACE_PERIOD: Duration = Duration::from_secs(30);
pub const PROACTIVE_KEEPALIVE_TIMEOUT: Duration = Duration::from_secs(8);
pub const WEBSOCKET_HEARTBEAT_INTERVAL: Duration = Duration::from_secs(30);
pub const WEBSOCKET_HEARTBEAT_TIMEOUT: Duration = Duration::from_secs(300);
pub const SSH_KEEPALIVE_INTERVAL: Duration = Duration::from_secs(15);
pub const MAX_RETAINED_RECONNECT_JOBS: usize = 200;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ReconnectPhase {
    Queued,
    Snapshot,
    GracePeriod,
    SshConnect,
    AwaitTerminal,
    RestoreForwards,
    ResumeTransfers,
    RestoreIde,
    Verify,
    Done,
    Failed,
    Cancelled,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PhaseResult {
    Running,
    Ok,
    Failed,
    Skipped,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PhaseEvent {
    pub phase: ReconnectPhase,
    pub started_at: SystemTime,
    pub ended_at: Option<SystemTime>,
    pub result: PhaseResult,
    pub detail: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReconnectSnapshot {
    pub node_id: String,
    pub terminal_pane_ids: Vec<String>,
    pub old_terminal_session_ids: Vec<String>,
    pub terminal_sessions_by_node: Vec<ReconnectNodeTerminalSnapshot>,
    pub forward_rules: Vec<ReconnectForwardRuleSnapshot>,
    /// Legacy summary retained for existing diagnostics. Reconnect restore uses
    /// `forward_rules`, matching Tauri's rule snapshot semantics.
    pub active_port_forward_ids: Vec<String>,
    pub inflight_sftp_transfer_ids: Vec<String>,
    pub incomplete_sftp_transfers_by_node: Vec<ReconnectNodeTransferSnapshot>,
    pub ide_snapshot: Option<ReconnectIdeSnapshot>,
    /// Tab identities are local to the running workspace, never persisted.
    #[serde(skip)]
    pub ide_projects: Vec<(u64, ReconnectIdeSnapshot)>,
    /// Tauri keeps oldConnectionIds as a nodeId -> connectionId map. Native
    /// retains the legacy flat list below for diagnostics, but reconnect
    /// grace-period recovery uses this node-scoped map.
    pub old_connections_by_node: Vec<ReconnectNodeConnectionSnapshot>,
    pub old_connection_ids: Vec<String>,
    pub snapshot_at: Option<SystemTime>,
}

impl ReconnectSnapshot {
    pub fn for_node(&self, id: &str) -> Self {
        let mut scoped = Self {
            node_id: id.to_owned(),
            snapshot_at: self.snapshot_at,
            ..Self::default()
        };
        scoped.terminal_sessions_by_node = self
            .terminal_sessions_by_node
            .iter()
            .filter(|s| s.node_id == id)
            .cloned()
            .collect();
        scoped.old_terminal_session_ids =
            if self.node_id == id && self.terminal_sessions_by_node.is_empty() {
                self.old_terminal_session_ids.clone()
            } else {
                scoped
                    .terminal_sessions_by_node
                    .iter()
                    .flat_map(|s| s.old_terminal_session_ids.iter().cloned())
                    .collect()
            };
        scoped.forward_rules = self
            .forward_rules
            .iter()
            .filter(|s| s.node_id == id)
            .cloned()
            .collect();
        scoped.active_port_forward_ids = scoped
            .forward_rules
            .iter()
            .flat_map(|s| s.rules.iter().map(|r| r.id.clone()))
            .collect();
        scoped.old_connections_by_node = self
            .old_connections_by_node
            .iter()
            .filter(|s| s.node_id == id)
            .cloned()
            .collect();
        scoped.old_connection_ids = scoped
            .old_connections_by_node
            .iter()
            .map(|s| s.old_connection_id.clone())
            .collect();
        scoped.incomplete_sftp_transfers_by_node = self
            .incomplete_sftp_transfers_by_node
            .iter()
            .filter(|s| s.node_id == id)
            .cloned()
            .collect();
        scoped.inflight_sftp_transfer_ids = scoped
            .incomplete_sftp_transfers_by_node
            .iter()
            .flat_map(|s| s.transfer_ids.iter().cloned())
            .collect();
        scoped.ide_snapshot = self
            .ide_snapshot
            .as_ref()
            .filter(|s| s.connection_id == id)
            .cloned();
        scoped.ide_projects = self
            .ide_projects
            .iter()
            .filter(|(_, s)| s.connection_id == id)
            .cloned()
            .collect();
        scoped
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReconnectIdeFileFormat {
    pub encoding: String,
    pub has_bom: bool,
    pub line_ending: String,
}

#[derive(Clone, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReconnectIdeSnapshot {
    pub project_path: String,
    pub tab_paths: Vec<String>,
    /// Tauri stores nodeId in the ideSnapshot.connectionId slot during
    /// reconnect; keep the field name for parity with its restore phase.
    pub connection_id: String,
    pub dirty_contents: BTreeMap<String, String>,
    #[serde(default)]
    pub file_formats: BTreeMap<String, ReconnectIdeFileFormat>,
}

impl fmt::Debug for ReconnectIdeSnapshot {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ReconnectIdeSnapshot")
            .field("project_path", &"[redacted path]")
            .field("tab_count", &self.tab_paths.len())
            .field("connection_id", &self.connection_id)
            .field("dirty_file_count", &self.dirty_contents.len())
            .finish()
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReconnectNodeTerminalSnapshot {
    pub node_id: String,
    pub old_terminal_session_ids: Vec<String>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReconnectForwardRuleSnapshot {
    pub node_id: String,
    pub rules: Vec<ReconnectForwardRule>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReconnectForwardRule {
    pub id: String,
    pub forward_type: String,
    pub bind_address: String,
    pub bind_port: u16,
    pub target_host: String,
    pub target_port: u16,
    pub status: String,
    pub description: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReconnectNodeTransferSnapshot {
    pub node_id: String,
    pub transfer_ids: Vec<String>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReconnectNodeConnectionSnapshot {
    pub node_id: String,
    pub old_connection_id: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ReconnectTiming {
    pub grace_period: Duration,
    pub retry_base_delay: Duration,
    pub retry_max_delay: Duration,
    pub proactive_keepalive_timeout: Duration,
    pub websocket_heartbeat_interval: Duration,
    pub websocket_heartbeat_timeout: Duration,
    pub ssh_keepalive_interval: Duration,
}

impl Default for ReconnectTiming {
    fn default() -> Self {
        Self {
            grace_period: GRACE_PERIOD,
            retry_base_delay: Duration::from_secs(1),
            retry_max_delay: Duration::from_secs(15),
            proactive_keepalive_timeout: PROACTIVE_KEEPALIVE_TIMEOUT,
            websocket_heartbeat_interval: WEBSOCKET_HEARTBEAT_INTERVAL,
            websocket_heartbeat_timeout: WEBSOCKET_HEARTBEAT_TIMEOUT,
            ssh_keepalive_interval: SSH_KEEPALIVE_INTERVAL,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReconnectJob {
    pub job_id: String,
    pub node_id: String,
    pub node_name: String,
    pub status: ReconnectPhase,
    pub attempt: u32,
    pub max_attempts: u32,
    pub started_at: SystemTime,
    pub ended_at: Option<SystemTime>,
    pub error: Option<String>,
    pub snapshot: Arc<ReconnectSnapshot>,
    pub restored_count: u32,
    pub phase_history: Vec<PhaseEvent>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ReconnectRetry {
    pub attempt: u32,
    pub max_attempts: u32,
    pub delay: Duration,
}

/// Lightweight reconnect state for frequently rendered progress surfaces.
#[derive(Clone, Debug)]
pub struct ReconnectProgress {
    pub status: ReconnectPhase,
    pub attempt: u32,
    pub max_attempts: u32,
    pub phase_history: Vec<PhaseEvent>,
}

/// The reconnect data needed to rebuild forwarding without cloning unrelated snapshots.
#[derive(Clone, Debug)]
pub struct ReconnectForwardRestorePlan {
    pub job_id: String,
    pub forward_rules: Vec<ReconnectForwardRuleSnapshot>,
    pub old_connections_by_node: Vec<ReconnectNodeConnectionSnapshot>,
}

#[derive(Debug)]
pub struct ReconnectOrchestratorStore {
    jobs: LazyLock<DashMap<String, ReconnectJob>>,
    audit_contexts: LazyLock<DashMap<String, AuditContext>>,
    audit_jobs: Mutex<HashMap<String, AuditOperation>>,
    audit_phases: Mutex<HashMap<String, AuditOperation>>,
    timing: ReconnectTiming,
    max_attempts: u32,
}

impl ReconnectOrchestratorStore {
    pub fn new(timing: ReconnectTiming, max_attempts: u32) -> Self {
        Self {
            jobs: LazyLock::default(),
            audit_contexts: LazyLock::default(),
            audit_jobs: Mutex::new(HashMap::new()),
            audit_phases: Mutex::new(HashMap::new()),
            timing,
            max_attempts: max_attempts.max(1),
        }
    }

    pub fn configure(&mut self, timing: ReconnectTiming, max_attempts: u32) {
        self.timing = timing;
        self.max_attempts = max_attempts.max(1);
    }

    pub fn schedule(
        &self,
        node_id: impl Into<String>,
        node_name: impl Into<String>,
        mut snapshot: ReconnectSnapshot,
    ) -> ReconnectJob {
        let node_id = node_id.into();
        snapshot.node_id = node_id.clone();
        snapshot.snapshot_at = Some(SystemTime::now());

        if let Some(job) = self.jobs.get(&node_id) {
            if job.ended_at.is_none() {
                return job.clone();
            }
            drop(job);
            self.jobs.remove(&node_id);
        }

        let mut job = ReconnectJob {
            job_id: Uuid::new_v4().to_string(),
            node_id: node_id.clone(),
            node_name: node_name.into(),
            status: ReconnectPhase::Queued,
            attempt: 0,
            max_attempts: self.max_attempts,
            started_at: SystemTime::now(),
            ended_at: None,
            error: None,
            snapshot: Arc::new(snapshot),
            restored_count: 0,
            phase_history: Vec::new(),
        };
        Self::push_phase(&mut job, ReconnectPhase::Queued, PhaseResult::Running, None);
        self.jobs.insert(node_id, job.clone());
        job
    }

    pub fn schedule_audited(
        &self,
        node_id: impl Into<String>,
        node_name: impl Into<String>,
        snapshot: ReconnectSnapshot,
        audit_context: Option<AuditContext>,
    ) -> ReconnectJob {
        let node_id = node_id.into();
        let active = self.is_active(&node_id);
        let job = self.schedule(node_id.clone(), node_name, snapshot);
        if !active {
            if let Some(mut context) = audit_context {
                context.source = AuditSource::System;
                let operation = context.operation(
                    AuditCategory::Connection,
                    "ssh_reconnect",
                    Some(&format!("job={}", job.job_id)),
                );
                context.parent_id = operation.id().map(str::to_owned);
                self.audit_contexts.insert(node_id.clone(), context);
                self.audit_jobs.lock().insert(node_id.clone(), operation);
                self.begin_audit_phase(&node_id, &job);
            }
        }
        job
    }

    fn begin_audit_phase(&self, node_id: &str, job: &ReconnectJob) {
        self.audit_phase(node_id, &job.job_id, &job.status, job.attempt);
    }

    fn audit_phase(&self, node_id: &str, job_id: &str, phase: &ReconnectPhase, attempt: u32) {
        if let Some(contexts) = LazyLock::get(&self.audit_contexts)
            && let Some(context) = contexts.get(node_id)
        {
            let operation = context.operation(
                AuditCategory::Connection,
                "ssh_reconnect_phase",
                Some(&format!(
                    "job={} phase={:?} attempt={}",
                    job_id, phase, attempt
                )),
            );
            self.audit_phases
                .lock()
                .insert(node_id.to_string(), operation);
        }
    }

    fn remove_audit_context(&self, node_id: &str) {
        if let Some(contexts) = LazyLock::get(&self.audit_contexts) {
            contexts.remove(node_id);
        }
    }

    fn finish_audit_phase(&self, node_id: &str, outcome: AuditOutcome) {
        let operation = self.audit_phases.lock().remove(node_id);
        if let Some(operation) = operation {
            operation.finish(outcome, AuditEvidence::Lifecycle, None, None);
        }
    }

    pub fn advance(&self, node_id: &str, phase: ReconnectPhase) -> Option<()> {
        self.finish_audit_phase(node_id, AuditOutcome::Unknown);
        let mut job = self.jobs.get_mut(node_id)?;
        job.status = phase.clone();
        Self::push_phase(&mut job, phase, PhaseResult::Running, None);
        let audit = (job.job_id.clone(), job.status.clone(), job.attempt);
        drop(job);
        self.audit_phase(node_id, &audit.0, &audit.1, audit.2);
        Some(())
    }

    pub fn complete_phase(
        &self,
        node_id: &str,
        result: PhaseResult,
        detail: Option<String>,
    ) -> Option<()> {
        let mut job = self.jobs.get_mut(node_id)?;
        if let Some(event) = job.phase_history.last_mut() {
            event.ended_at = Some(SystemTime::now());
            event.result = result;
            event.detail = detail;
        }
        drop(job);
        let outcome = match result {
            PhaseResult::Ok => Some(AuditOutcome::Succeeded),
            PhaseResult::Failed => Some(AuditOutcome::Failed),
            PhaseResult::Skipped => Some(AuditOutcome::Unchanged),
            PhaseResult::Running => None,
        };
        if let Some(outcome) = outcome {
            self.finish_audit_phase(node_id, outcome);
        }
        Some(())
    }

    pub fn finish(&self, node_id: &str, result: Result<u32, String>) -> Option<ReconnectJob> {
        self.finish_recovery(node_id, result, false)
    }

    pub fn finish_recovery(
        &self,
        node_id: &str,
        result: Result<u32, String>,
        partial: bool,
    ) -> Option<ReconnectJob> {
        let outcome = if result.is_err() {
            AuditOutcome::Failed
        } else if partial {
            AuditOutcome::Partial
        } else {
            AuditOutcome::Succeeded
        };
        self.finish_audit_phase(node_id, outcome);
        let mut job = self.jobs.get_mut(node_id)?;
        job.ended_at = Some(SystemTime::now());
        match result {
            Ok(restored_count) => {
                job.status = ReconnectPhase::Done;
                job.restored_count = restored_count;
                Self::push_phase(&mut job, ReconnectPhase::Done, PhaseResult::Ok, None);
            }
            Err(error) => {
                job.status = ReconnectPhase::Failed;
                job.error = Some(error.clone());
                Self::push_phase(
                    &mut job,
                    ReconnectPhase::Failed,
                    PhaseResult::Failed,
                    Some(error),
                );
            }
        }
        let finished = job.clone();
        drop(job);
        self.begin_audit_phase(node_id, &finished);
        self.finish_audit_phase(node_id, outcome);
        if let Some(operation) = self.audit_jobs.lock().remove(node_id) {
            operation.finish(outcome, AuditEvidence::Lifecycle, None, None);
        }
        self.remove_audit_context(node_id);
        Some(finished)
    }

    pub fn cleanup_terminal_job(&self, node_id: &str, started_at: SystemTime) -> bool {
        let should_remove = self
            .job_ref(node_id)
            .is_some_and(|job| is_terminal_phase(&job.status) && job.started_at == started_at);
        if should_remove {
            self.jobs.remove(node_id);
            self.remove_audit_context(node_id);
            self.audit_phases.lock().remove(node_id);
            self.audit_jobs.lock().remove(node_id);
        }
        should_remove
    }

    pub fn enforce_terminal_job_cap(&self, max_retained: usize) {
        let mut terminal_jobs = LazyLock::get(&self.jobs)
            .into_iter()
            .flatten()
            .filter(|entry| is_terminal_phase(&entry.status))
            .map(|entry| {
                (
                    entry.key().clone(),
                    entry.ended_at.unwrap_or(entry.started_at),
                    entry.started_at,
                )
            })
            .collect::<Vec<_>>();
        if terminal_jobs.len() <= max_retained {
            return;
        }
        terminal_jobs.sort_by_key(|(_, ended_at, started_at)| (*ended_at, *started_at));
        let to_remove = terminal_jobs.len() - max_retained;
        for (node_id, _, _) in terminal_jobs.into_iter().take(to_remove) {
            self.jobs.remove(&node_id);
            self.remove_audit_context(&node_id);
            self.audit_phases.lock().remove(&node_id);
            self.audit_jobs.lock().remove(&node_id);
        }
    }

    pub fn cancel(&self, node_id: &str) -> Option<ReconnectJob> {
        self.finish_audit_phase(node_id, AuditOutcome::Interrupted);
        let mut job = self.jobs.get_mut(node_id)?;
        job.status = ReconnectPhase::Cancelled;
        job.ended_at = Some(SystemTime::now());
        Self::push_phase(&mut job, ReconnectPhase::Cancelled, PhaseResult::Ok, None);
        let cancelled = job.clone();
        drop(job);
        self.begin_audit_phase(node_id, &cancelled);
        self.finish_audit_phase(node_id, AuditOutcome::Interrupted);
        if let Some(operation) = self.audit_jobs.lock().remove(node_id) {
            operation.finish(
                AuditOutcome::Interrupted,
                AuditEvidence::Lifecycle,
                None,
                None,
            );
        }
        self.remove_audit_context(node_id);
        Some(cancelled)
    }

    fn job_ref(&self, node_id: &str) -> Option<Ref<'_, String, ReconnectJob>> {
        LazyLock::get(&self.jobs)?.get(node_id)
    }

    pub fn job(&self, node_id: &str) -> Option<ReconnectJob> {
        self.job_ref(node_id).map(|job| job.clone())
    }

    pub fn is_active(&self, node_id: &str) -> bool {
        self.job_ref(node_id)
            .is_some_and(|job| job.ended_at.is_none())
    }

    pub fn is_current(&self, node_id: &str, job_id: &str) -> bool {
        self.job_ref(node_id)
            .is_some_and(|job| job.ended_at.is_none() && job.job_id == job_id)
    }

    pub fn active_node_ids(&self) -> Vec<String> {
        LazyLock::get(&self.jobs)
            .into_iter()
            .flatten()
            .filter(|job| job.ended_at.is_none())
            .map(|job| job.node_id.clone())
            .collect()
    }

    pub fn active_attempt(&self, node_id: &str) -> Option<(u32, u32)> {
        // Keep retry scheduling from cloning terminal, transfer, IDE, and forwarding snapshots.
        self.job_ref(node_id).and_then(|job| {
            job.ended_at
                .is_none()
                .then_some((job.attempt, job.max_attempts))
        })
    }

    pub fn active_job_id(&self, node_id: &str) -> Option<String> {
        self.job_ref(node_id)
            .and_then(|job| job.ended_at.is_none().then(|| job.job_id.clone()))
    }

    pub fn active_progress(&self, node_id: &str) -> Option<ReconnectProgress> {
        // Renderers must never clone the full job because it can contain unsaved IDE contents.
        self.job_ref(node_id).and_then(|job| {
            job.ended_at.is_none().then(|| ReconnectProgress {
                status: job.status.clone(),
                attempt: job.attempt,
                max_attempts: job.max_attempts,
                phase_history: job.phase_history.clone(),
            })
        })
    }

    pub fn has_forward_snapshot(&self, node_id: &str) -> bool {
        self.job_ref(node_id)
            .is_some_and(|job| !job.snapshot.forward_rules.is_empty())
    }

    pub fn terminal_session_ids_for_node(&self, node_id: &str) -> Vec<String> {
        // Prefer the node-scoped snapshot while retaining the legacy fallback.
        self.job_ref(node_id)
            .map(|job| {
                job.snapshot
                    .terminal_sessions_by_node
                    .iter()
                    .find(|entry| entry.node_id == node_id)
                    .map(|entry| entry.old_terminal_session_ids.clone())
                    .unwrap_or_else(|| {
                        if job.snapshot.terminal_sessions_by_node.is_empty() {
                            job.snapshot.old_terminal_session_ids.clone()
                        } else {
                            Vec::new()
                        }
                    })
            })
            .unwrap_or_default()
    }

    pub fn incomplete_sftp_transfers(&self, node_id: &str) -> Vec<ReconnectNodeTransferSnapshot> {
        self.job_ref(node_id)
            .map(|job| job.snapshot.incomplete_sftp_transfers_by_node.clone())
            .unwrap_or_default()
    }

    pub fn ide_snapshot(
        &self,
        node_id: &str,
    ) -> Option<(ReconnectIdeSnapshot, Option<SystemTime>)> {
        // The timestamp preserves the user-close guard without copying unrelated restore state.
        self.job_ref(node_id).and_then(|job| {
            job.snapshot
                .ide_snapshot
                .clone()
                .map(|snapshot| (snapshot, job.snapshot.snapshot_at))
        })
    }

    pub fn forward_restore_plan(&self, node_id: &str) -> Option<ReconnectForwardRestorePlan> {
        self.job_ref(node_id)
            .map(|job| ReconnectForwardRestorePlan {
                job_id: job.job_id.clone(),
                forward_rules: job.snapshot.forward_rules.clone(),
                old_connections_by_node: job.snapshot.old_connections_by_node.clone(),
            })
    }

    pub fn forward_rule_snapshots(&self, node_id: &str) -> Vec<ReconnectForwardRuleSnapshot> {
        self.job_ref(node_id)
            .map(|job| job.snapshot.forward_rules.clone())
            .unwrap_or_default()
    }

    pub fn update_snapshot<F>(&self, node_id: &str, update: F) -> Option<()>
    where
        F: FnOnce(&mut ReconnectSnapshot),
    {
        let mut job = self.jobs.get_mut(node_id)?;
        update(Arc::make_mut(&mut job.snapshot));
        Some(())
    }

    pub fn jobs(&self) -> Vec<ReconnectJob> {
        LazyLock::get(&self.jobs)
            .into_iter()
            .flatten()
            .map(|job| job.clone())
            .collect()
    }

    pub fn timing(&self) -> ReconnectTiming {
        self.timing
    }

    pub fn retry_delay_for_attempt(&self, attempt: u32) -> Duration {
        retry_delay(self.timing, attempt)
    }

    pub fn begin_ssh_attempt(&self, node_id: &str) -> Option<u32> {
        let mut job = self.jobs.get_mut(node_id)?;
        if job.ended_at.is_some() {
            return None;
        }
        job.attempt = job.attempt.saturating_add(1).min(job.max_attempts);
        Some(job.attempt)
    }

    pub fn schedule_retry(&self, node_id: &str) -> Option<ReconnectRetry> {
        let mut job = self.jobs.get_mut(node_id)?;
        if job.ended_at.is_some() || job.attempt >= job.max_attempts {
            return None;
        }
        let next_attempt = job.attempt + 1;
        let max_attempts = job.max_attempts;
        let delay = retry_delay(self.timing, job.attempt);
        job.status = ReconnectPhase::Queued;
        Self::push_phase(
            &mut job,
            ReconnectPhase::Queued,
            PhaseResult::Running,
            Some(format!(
                "retry {next_attempt}/{max_attempts} in {:?}",
                delay
            )),
        );
        let job_id = job.job_id.clone();
        let attempt = job.attempt;
        drop(job);
        self.finish_audit_phase(node_id, AuditOutcome::Unknown);
        self.audit_phase(node_id, &job_id, &ReconnectPhase::Queued, attempt);
        Some(ReconnectRetry {
            attempt: next_attempt,
            max_attempts,
            delay,
        })
    }

    fn push_phase(
        job: &mut ReconnectJob,
        phase: ReconnectPhase,
        result: PhaseResult,
        detail: Option<String>,
    ) {
        job.phase_history.push(PhaseEvent {
            phase,
            started_at: SystemTime::now(),
            ended_at: (result != PhaseResult::Running).then(SystemTime::now),
            result,
            detail,
        });
        if job.phase_history.len() > 64 {
            job.phase_history.remove(0);
        }
    }
}

fn is_terminal_phase(phase: &ReconnectPhase) -> bool {
    matches!(
        phase,
        ReconnectPhase::Done | ReconnectPhase::Failed | ReconnectPhase::Cancelled
    )
}

fn retry_delay(timing: ReconnectTiming, attempt: u32) -> Duration {
    retry_delay_with_jitter(timing, attempt, retry_jitter_factor())
}

fn retry_delay_with_jitter(timing: ReconnectTiming, attempt: u32, jitter_factor: f64) -> Duration {
    const BACKOFF_MULTIPLIER: f64 = 1.5;
    let exponent = attempt.saturating_sub(1) as i32;
    let base_ms = timing.retry_base_delay.as_millis() as f64;
    let max_ms = timing.retry_max_delay.as_millis() as f64;
    let delay_ms = (base_ms * BACKOFF_MULTIPLIER.powi(exponent)).min(max_ms);
    Duration::from_millis((delay_ms * jitter_factor).round().max(1.0) as u64)
}

fn retry_jitter_factor() -> f64 {
    let sample = (Uuid::new_v4().as_u128() & 0xffff) as f64 / 65_535.0;
    0.8 + sample * 0.4
}

impl Default for ReconnectOrchestratorStore {
    fn default() -> Self {
        Self::new(ReconnectTiming::default(), 5)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxideterm_audit::{AuditError, AuditKeyProvider, AuditQuery, AuditService};
    use zeroize::Zeroizing;

    struct Keys;

    impl AuditKeyProvider for Keys {
        fn load(&self, _: &str) -> Result<Zeroizing<Vec<u8>>, AuditError> {
            Ok(Zeroizing::new(vec![7; 32]))
        }

        fn create(&self, id: &str) -> Result<Zeroizing<Vec<u8>>, AuditError> {
            self.load(id)
        }
    }

    #[tokio::test]
    async fn reconnect_phases_keep_job_parent_and_exclude_raw_failure() {
        let directory = tempfile::tempdir().unwrap();
        oxideterm_audit::AuditStore::open(&directory.path().join("audit.db"), &Keys)
            .unwrap()
            .set_policy(oxideterm_audit::AuditPolicy {
                enabled: true,
                ..Default::default()
            })
            .unwrap();
        let audit =
            AuditService::with_key_provider(directory.path().join("audit.db"), Keys).unwrap();
        let context =
            AuditContext::new(audit.client(), AuditSource::System).session("ssh", "node-a");
        let store = ReconnectOrchestratorStore::default();
        store.schedule_audited(
            "node-a",
            "Node A",
            ReconnectSnapshot::default(),
            Some(context),
        );
        store.advance("node-a", ReconnectPhase::SshConnect).unwrap();
        store
            .complete_phase(
                "node-a",
                PhaseResult::Failed,
                Some("password=fixture-secret".into()),
            )
            .unwrap();
        store
            .finish("node-a", Err("password=fixture-secret".into()))
            .unwrap();

        let records = audit
            .client()
            .query(AuditQuery {
                category: Some(AuditCategory::Connection),
                limit: 20,
                ..Default::default()
            })
            .await
            .unwrap()
            .records;
        let parent = records
            .iter()
            .find_map(|record| {
                let operation = record.details.operation.as_ref()?;
                (operation.action == "ssh_reconnect").then_some(operation.id.as_str())
            })
            .unwrap();
        let phase_results: Vec<_> = records
            .iter()
            .filter_map(|record| {
                let operation = record.details.operation.as_ref()?;
                (operation.action == "ssh_reconnect_phase"
                    && operation.outcome != AuditOutcome::Started)
                    .then_some((operation.parent_id.as_deref(), operation.outcome))
            })
            .collect();
        assert_eq!(
            phase_results,
            vec![
                (Some(parent), AuditOutcome::Failed),
                (Some(parent), AuditOutcome::Failed),
                (Some(parent), AuditOutcome::Unknown),
            ]
        );
        assert!(records.iter().all(|record| {
            record
                .details
                .detail
                .as_ref()
                .is_none_or(|detail| !detail.contains("fixture-secret"))
        }));
    }

    #[test]
    fn schedule_is_idempotent_per_node() {
        let store = ReconnectOrchestratorStore::default();
        let first = store.schedule("node-a", "Node A", ReconnectSnapshot::default());
        let second = store.schedule("node-a", "Node A", ReconnectSnapshot::default());

        assert_eq!(first.job_id, second.job_id);
        assert_eq!(store.jobs().len(), 1);
    }

    #[test]
    fn narrow_active_queries_do_not_require_job_snapshots() {
        let store = ReconnectOrchestratorStore::default();
        assert!(store.active_node_ids().is_empty());
        assert!(!store.is_active("node-a"));
        assert!(LazyLock::get(&store.jobs).is_none());
        assert!(LazyLock::get(&store.audit_contexts).is_none());

        let snapshot = ReconnectSnapshot {
            terminal_sessions_by_node: vec![ReconnectNodeTerminalSnapshot {
                node_id: "node-a".to_string(),
                old_terminal_session_ids: vec!["terminal-a".to_string()],
            }],
            forward_rules: vec![ReconnectForwardRuleSnapshot {
                node_id: "node-a".to_string(),
                rules: vec![ReconnectForwardRule::default()],
            }],
            incomplete_sftp_transfers_by_node: vec![ReconnectNodeTransferSnapshot {
                node_id: "node-a".to_string(),
                transfer_ids: vec!["transfer-a".to_string()],
            }],
            ide_snapshot: Some(ReconnectIdeSnapshot {
                connection_id: "node-a".to_string(),
                ..ReconnectIdeSnapshot::default()
            }),
            ..ReconnectSnapshot::default()
        };
        let scoped = snapshot.for_node("node-a");
        assert_eq!(scoped.old_terminal_session_ids, ["terminal-a"]);
        assert_eq!(scoped.inflight_sftp_transfer_ids, ["transfer-a"]);
        let other = snapshot.for_node("node-b");
        assert!(
            other.old_terminal_session_ids.is_empty()
                && other.inflight_sftp_transfer_ids.is_empty()
                && other.forward_rules.is_empty()
                && other.ide_snapshot.is_none()
        );
        let job = store.schedule("node-a", "Node A", snapshot);

        assert!(store.is_active("node-a"));
        assert!(store.is_current("node-a", &job.job_id));
        assert_eq!(store.active_node_ids(), vec!["node-a".to_string()]);
        assert_eq!(store.active_attempt("node-a"), Some((0, 5)));
        assert_eq!(store.active_job_id("node-a"), Some(job.job_id.clone()));
        assert_eq!(
            store.active_progress("node-a").unwrap().status,
            ReconnectPhase::Queued
        );
        assert!(store.has_forward_snapshot("node-a"));
        assert_eq!(
            store.terminal_session_ids_for_node("node-a"),
            vec!["terminal-a".to_string()]
        );
        assert_eq!(store.incomplete_sftp_transfers("node-a").len(), 1);
        let (ide_snapshot, snapshot_at) = store.ide_snapshot("node-a").unwrap();
        assert_eq!(ide_snapshot.connection_id, "node-a");
        assert!(snapshot_at.is_some());
        assert_eq!(
            store
                .forward_restore_plan("node-a")
                .unwrap()
                .forward_rules
                .len(),
            1
        );
        assert_eq!(store.forward_rule_snapshots("node-a").len(), 1);

        store.finish("node-a", Ok(0)).unwrap();
        assert!(LazyLock::get(&store.audit_contexts).is_none());
        assert!(!store.is_active("node-a"));
        assert!(!store.is_current("node-a", &job.job_id));
        assert!(store.active_node_ids().is_empty());
        assert!(store.active_attempt("node-a").is_none());
        assert!(store.active_job_id("node-a").is_none());
        assert!(store.active_progress("node-a").is_none());
    }

    #[test]
    fn retry_policy_uses_configured_attempts_and_delays() {
        let store = ReconnectOrchestratorStore::new(
            ReconnectTiming {
                retry_base_delay: Duration::from_millis(500),
                retry_max_delay: Duration::from_secs(2),
                ..ReconnectTiming::default()
            },
            4,
        );
        store.schedule("node-a", "Node A", ReconnectSnapshot::default());

        let attempt_1 = store.begin_ssh_attempt("node-a").unwrap();
        assert_eq!(attempt_1, 1);

        let retry_2 = store.schedule_retry("node-a").unwrap();
        assert_eq!(retry_2.attempt, 2);
        assert_eq!(retry_2.max_attempts, 4);
        assert!(retry_2.delay >= Duration::from_millis(400));
        assert!(retry_2.delay <= Duration::from_millis(600));

        let attempt_2 = store.begin_ssh_attempt("node-a").unwrap();
        assert_eq!(attempt_2, 2);
        let retry_3 = store.schedule_retry("node-a").unwrap();
        assert!(retry_3.delay >= Duration::from_millis(600));
        assert!(retry_3.delay <= Duration::from_millis(900));

        let attempt_3 = store.begin_ssh_attempt("node-a").unwrap();
        assert_eq!(attempt_3, 3);
        let retry_4 = store.schedule_retry("node-a").unwrap();
        assert!(retry_4.delay >= Duration::from_millis(900));
        assert!(retry_4.delay <= Duration::from_millis(1350));

        let attempt_4 = store.begin_ssh_attempt("node-a").unwrap();
        assert_eq!(attempt_4, 4);

        assert!(store.schedule_retry("node-a").is_none());
    }

    #[test]
    fn cleanup_terminal_job_removes_only_matching_finished_job() {
        let store = ReconnectOrchestratorStore::default();
        let job = store.schedule("node-a", "Node A", ReconnectSnapshot::default());
        assert!(!store.cleanup_terminal_job("node-a", job.started_at));

        store.finish("node-a", Ok(0)).unwrap();
        assert!(!store.cleanup_terminal_job("node-a", job.started_at + Duration::from_secs(1)));
        assert_eq!(store.jobs().len(), 1);
        assert!(store.cleanup_terminal_job("node-a", job.started_at));
        assert!(store.jobs().is_empty());
    }

    #[test]
    fn reconnect_snapshot_carries_ide_dirty_contents() {
        let mut dirty_contents = BTreeMap::new();
        dirty_contents.insert(
            "/home/demo/main.rs".to_string(),
            "representative-unsaved-content".to_string(),
        );
        let snapshot = ReconnectSnapshot {
            ide_snapshot: Some(ReconnectIdeSnapshot {
                project_path: "/home/demo".to_string(),
                tab_paths: vec!["/home/demo/main.rs".to_string()],
                connection_id: "node-a".to_string(),
                dirty_contents,
                file_formats: BTreeMap::new(),
            }),
            ..ReconnectSnapshot::default()
        };
        let debug_output = format!("{snapshot:?}");
        assert!(!debug_output.contains("/home/demo"));
        assert!(!debug_output.contains("representative-unsaved-content"));

        let ide_snapshot = snapshot.ide_snapshot.expect("IDE snapshot should exist");
        assert_eq!(ide_snapshot.connection_id, "node-a");
        assert_eq!(
            ide_snapshot.dirty_contents.get("/home/demo/main.rs"),
            Some(&"representative-unsaved-content".to_string())
        );
    }
}
