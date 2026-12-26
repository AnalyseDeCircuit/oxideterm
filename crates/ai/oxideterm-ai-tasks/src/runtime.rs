// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use async_trait::async_trait;
use chrono::Utc;
use oxideterm_audit::{
    AuditCategory, AuditContext, AuditEvidence, AuditOperation, AuditOutcome, AuditSource,
};
use parking_lot::Mutex;
use tokio::{sync::Notify, task::AbortHandle};
use zeroize::Zeroizing;

use crate::{
    BackgroundTaskCondition, BackgroundTaskEvent, BackgroundTaskExecution,
    BackgroundTaskExecutionResult, BackgroundTaskId, BackgroundTaskLimits, BackgroundTaskMode,
    BackgroundTaskSnapshot, BackgroundTaskSpec, BackgroundTaskState, BackgroundTaskValidationError,
    validate_background_task_spec,
};

const MAX_ACTIVE_TASKS_PER_OWNER: usize = 32;
const MAX_RETAINED_TASKS: usize = 128;

#[async_trait]
pub trait BackgroundTaskExecutor: Send + Sync + 'static {
    async fn execute(
        &self,
        execution: BackgroundTaskExecution,
    ) -> Result<BackgroundTaskExecutionResult, String>;
}

struct OwnedTask {
    snapshot: BackgroundTaskSnapshot,
    live: Option<LiveTask>,
    // Shutdown must still be able to stop a cancelled executor until it returns.
    abort_handle: Option<AbortHandle>,
}

struct LiveTask {
    audit: Option<AuditContext>,
    arguments_json: Zeroizing<String>,
    last_fingerprint: Option<Zeroizing<String>>,
    had_failure: bool,
    cancelled: Arc<AtomicBool>,
    cancellation: Arc<Notify>,
}

#[derive(Clone)]
pub struct BackgroundTaskRuntime {
    inner: Arc<Mutex<HashMap<BackgroundTaskId, OwnedTask>>>,
    executor: Arc<dyn BackgroundTaskExecutor>,
    runtime: tokio::runtime::Handle,
    event_tx: tokio::sync::mpsc::UnboundedSender<BackgroundTaskEvent>,
    limits: BackgroundTaskLimits,
}

impl BackgroundTaskRuntime {
    pub fn new(
        executor: Arc<dyn BackgroundTaskExecutor>,
        runtime: tokio::runtime::Handle,
    ) -> (
        Self,
        tokio::sync::mpsc::UnboundedReceiver<BackgroundTaskEvent>,
    ) {
        let (event_tx, event_rx) = tokio::sync::mpsc::unbounded_channel();
        (
            Self {
                inner: Arc::new(Mutex::new(HashMap::new())),
                executor,
                runtime,
                event_tx,
                limits: BackgroundTaskLimits::default(),
            },
            event_rx,
        )
    }

    pub fn create(
        &self,
        spec: BackgroundTaskSpec,
    ) -> Result<BackgroundTaskId, BackgroundTaskValidationError> {
        validate_background_task_spec(&spec, self.limits)?;
        let task_id = BackgroundTaskId::new();
        let mut context = AuditContext::current_request().or_else(AuditContext::current);
        if let Some(context) = &mut context {
            if context.source == AuditSource::Application {
                context.source = AuditSource::User;
            }
        }
        let audit = AuditOperation::in_context(
            context.as_ref(),
            AuditCategory::Automation,
            "background_task_create",
            Some(&format!(
                "task={}; tool={}",
                task_id.as_str(),
                spec.tool_name
            )),
        );
        if let Some(context) = &mut context {
            context.parent_id = audit.id().map(str::to_owned);
        }
        let now = Utc::now();
        let normalized_title = spec.normalized_title();
        let snapshot = BackgroundTaskSnapshot {
            id: task_id.clone(),
            owner: spec.owner,
            title: normalized_title,
            tool_name: spec.tool_name,
            mode: spec.mode,
            state: BackgroundTaskState::Queued,
            run_count: 0,
            last_summary: None,
            last_error_code: None,
            created_at: now,
            updated_at: now,
        };
        let cancellation = Arc::new(Notify::new());
        let cancelled = Arc::new(AtomicBool::new(false));
        let removed_task = {
            let mut tasks = self.inner.lock();
            let active_for_owner = tasks
                .values()
                .filter(|task| {
                    task.snapshot.owner == snapshot.owner && !is_terminal_state(task.snapshot.state)
                })
                .count();
            if active_for_owner >= MAX_ACTIVE_TASKS_PER_OWNER {
                audit.finish(AuditOutcome::Failed, AuditEvidence::Request, None, None);
                return Err(BackgroundTaskValidationError::TooManyActiveTasks);
            }
            let removed_task = if tasks.len() >= MAX_RETAINED_TASKS {
                let oldest_terminal = tasks
                    .iter()
                    .filter(|(_, task)| is_terminal_state(task.snapshot.state))
                    .min_by_key(|(_, task)| task.snapshot.updated_at)
                    .map(|(task_id, _)| task_id.clone());
                let Some(oldest_terminal) = oldest_terminal else {
                    audit.finish(AuditOutcome::Failed, AuditEvidence::Request, None, None);
                    return Err(BackgroundTaskValidationError::TaskCapacityReached);
                };
                tasks.remove(&oldest_terminal);
                Some(oldest_terminal)
            } else {
                None
            };
            tasks.insert(
                task_id.clone(),
                OwnedTask {
                    snapshot: snapshot.clone(),
                    live: Some(LiveTask {
                        audit: context,
                        arguments_json: spec.arguments_json,
                        last_fingerprint: None,
                        had_failure: false,
                        cancelled,
                        cancellation,
                    }),
                    abort_handle: None,
                },
            );
            removed_task
        };
        if let Some(removed_task) = removed_task {
            self.emit(BackgroundTaskEvent::Removed(removed_task));
        }
        audit.finish(
            AuditOutcome::Succeeded,
            AuditEvidence::Lifecycle,
            None,
            None,
        );
        self.emit(BackgroundTaskEvent::Changed(snapshot));

        let mut tasks = self.inner.lock();
        if let Some(task) = tasks.get_mut(&task_id).filter(|task| task.live.is_some()) {
            let runtime = self.clone();
            let id = task_id.clone();
            let handle = self.runtime.spawn(async move {
                runtime.run_task(&id).await;
                if let Some(task) = runtime.inner.lock().get_mut(&id) {
                    task.abort_handle = None;
                }
            });
            task.abort_handle = Some(handle.abort_handle());
        }
        Ok(task_id)
    }

    pub fn cancel(&self, task_id: &BackgroundTaskId) -> bool {
        let snapshot = {
            let mut tasks = self.inner.lock();
            let Some(task) = tasks.get_mut(task_id) else {
                return false;
            };
            let Some(live) = task.live.take() else {
                return false;
            };
            let mut context = live.audit;
            if let Some(context) = &mut context {
                *context = context.for_request();
                if AuditContext::current_request().is_none() {
                    context.source = AuditSource::User;
                    context.agent_id = None;
                }
            }
            let audit = AuditOperation::in_context(
                context.as_ref(),
                AuditCategory::Automation,
                "background_task_cancel",
                Some(&format!("task={}", task_id.as_str())),
            );
            audit.finish(
                AuditOutcome::CancelRequested,
                AuditEvidence::Request,
                None,
                None,
            );
            live.cancelled.store(true, Ordering::Release);
            // Only the interval sleeper waits here. Retain the permit even if
            // cancellation races the transition from execution to sleep.
            live.cancellation.notify_one();
            task.snapshot.state = BackgroundTaskState::Cancelled;
            task.snapshot.updated_at = Utc::now();
            task.snapshot.clone()
        };
        self.emit(BackgroundTaskEvent::Changed(snapshot));
        true
    }

    pub fn cancel_owner(&self, conversation_id: &str) -> usize {
        let task_ids = self
            .inner
            .lock()
            .iter()
            .filter(|(_, task)| task.snapshot.owner.conversation_id == conversation_id)
            .map(|(task_id, _)| task_id.clone())
            .collect::<Vec<_>>();
        task_ids
            .iter()
            .filter(|task_id| self.cancel(task_id))
            .count()
    }

    pub fn cancel_all(&self) -> usize {
        let task_ids = self.inner.lock().keys().cloned().collect::<Vec<_>>();
        task_ids
            .iter()
            .filter(|task_id| self.cancel(task_id))
            .count()
    }

    pub fn shutdown(&self) {
        let task_ids = self.inner.lock().keys().cloned().collect::<Vec<_>>();
        for task_id in task_ids {
            let context = self
                .inner
                .lock()
                .get(&task_id)
                .and_then(|task| task.live.as_ref()?.audit.clone())
                .map(|mut context| {
                    context.source = AuditSource::System;
                    context.agent_id = None;
                    context
                });
            AuditContext::with_sync_request(context.as_ref(), || {
                let _ = self.cancel(&task_id);
            });
        }
        for task in self.inner.lock().values_mut() {
            if let Some(handle) = task.abort_handle.take() {
                handle.abort();
            }
        }
    }

    pub fn snapshot(&self, task_id: &BackgroundTaskId) -> Option<BackgroundTaskSnapshot> {
        self.inner
            .lock()
            .get(task_id)
            .map(|task| task.snapshot.clone())
    }

    pub fn snapshots_for_owner(&self, conversation_id: &str) -> Vec<BackgroundTaskSnapshot> {
        let mut snapshots = self
            .inner
            .lock()
            .values()
            .filter(|task| task.snapshot.owner.conversation_id == conversation_id)
            .map(|task| task.snapshot.clone())
            .collect::<Vec<_>>();
        snapshots.sort_by_key(|snapshot| snapshot.created_at);
        snapshots
    }

    /// Same ordering as the reversed owner history, without copying retired tasks.
    pub fn recent_active(
        &self,
        conversation_id: &str,
        limit: usize,
    ) -> Vec<BackgroundTaskSnapshot> {
        let tasks = self.inner.lock();
        let mut recent: Vec<&BackgroundTaskSnapshot> = Vec::with_capacity(limit.min(tasks.len()));
        for task in tasks.values() {
            if task.live.is_none() || task.snapshot.owner.conversation_id != conversation_id {
                continue;
            }
            let index = recent.partition_point(|item| item.created_at > task.snapshot.created_at);
            if index < limit {
                if recent.len() == limit {
                    recent.pop();
                }
                recent.insert(index, &task.snapshot);
            }
        }
        recent.into_iter().cloned().collect()
    }

    async fn run_task(&self, task_id: &BackgroundTaskId) {
        loop {
            let Some(mut execution) = self.prepare_execution(task_id) else {
                break;
            };
            let mut context = execution.audit_context.clone();
            if let Some(context) = &mut context {
                context.source = AuditSource::System;
                context.agent_id = None;
            }
            let audit = AuditOperation::in_context(
                context.as_ref(),
                AuditCategory::Automation,
                "background_task_run",
                Some(&format!(
                    "task={}; run={}; tool={}",
                    execution.task_id.as_str(),
                    execution.run_number,
                    execution.tool_name
                )),
            );
            if let Some(context) = &mut context {
                context.parent_id = audit.id().map(str::to_owned);
            }
            execution.audit_context = context.clone();
            // The executor may cross into UI delivery; it carries this run's
            // context explicitly instead of retaining the caller's task-local scope.
            let result =
                AuditContext::scope_optional(context, self.executor.execute(execution)).await;
            audit.finish(
                if result.is_ok() {
                    AuditOutcome::Succeeded
                } else {
                    AuditOutcome::Failed
                },
                AuditEvidence::Lifecycle,
                None,
                None,
            );
            let decision = self.apply_execution_result(task_id, result);
            match decision {
                NextRun::Stop => break,
                NextRun::Wait {
                    interval,
                    cancellation,
                } => {
                    tokio::select! {
                        _ = tokio::time::sleep(interval) => {}
                        _ = cancellation.notified() => break,
                    }
                }
            }
        }
    }

    fn prepare_execution(&self, task_id: &BackgroundTaskId) -> Option<BackgroundTaskExecution> {
        let (execution, snapshot) = {
            let mut tasks = self.inner.lock();
            let task = tasks.get_mut(task_id)?;
            let live = task.live.as_ref()?;
            task.snapshot.state = BackgroundTaskState::Running;
            task.snapshot.run_count = task.snapshot.run_count.saturating_add(1);
            task.snapshot.updated_at = Utc::now();
            (
                BackgroundTaskExecution {
                    audit_context: live.audit.clone(),
                    cancelled: live.cancelled.clone(),
                    task_id: task_id.clone(),
                    tool_name: task.snapshot.tool_name.clone(),
                    arguments_json: live.arguments_json.clone(),
                    run_number: task.snapshot.run_count,
                },
                task.snapshot.clone(),
            )
        };
        self.emit(BackgroundTaskEvent::Changed(snapshot));
        Some(execution)
    }

    fn apply_execution_result(
        &self,
        task_id: &BackgroundTaskId,
        result: Result<BackgroundTaskExecutionResult, String>,
    ) -> NextRun {
        let (next, snapshot) = {
            let mut tasks = self.inner.lock();
            let Some(task) = tasks.get_mut(task_id) else {
                return NextRun::Stop;
            };
            let Some(live) = task.live.as_mut() else {
                return NextRun::Stop;
            };

            let condition_matched = match result {
                Ok(result) => {
                    let matched = condition_matches(
                        &task.snapshot.mode,
                        live.last_fingerprint.as_deref().map(String::as_str),
                        live.had_failure,
                        &result,
                    );
                    if matches!(
                        task.snapshot.mode,
                        BackgroundTaskMode::Condition {
                            condition: BackgroundTaskCondition::ResultChanged,
                            ..
                        }
                    ) {
                        live.last_fingerprint = Some(Zeroizing::new(result.fingerprint.clone()));
                    }
                    live.had_failure = false;
                    task.snapshot.last_summary = Some(result.summary.clone());
                    task.snapshot.last_error_code = None;
                    matched
                }
                Err(mut error) => {
                    // Executor errors may originate from remote tools and must not outlive the run.
                    use zeroize::Zeroize;
                    error.zeroize();
                    let matched = matches!(
                        task.snapshot.mode,
                        BackgroundTaskMode::Condition {
                            condition: BackgroundTaskCondition::ExecutionFails,
                            ..
                        }
                    );
                    live.had_failure = true;
                    task.snapshot.last_summary = None;
                    task.snapshot.last_error_code = Some("execution_failed".to_string());
                    matched
                }
            };

            let max_runs = maximum_runs(&task.snapshot.mode);
            let finished = matches!(task.snapshot.mode, BackgroundTaskMode::OneShot)
                || condition_matched
                || task.snapshot.run_count >= max_runs;
            if finished {
                task.snapshot.state =
                    if task.snapshot.last_error_code.is_some() && !condition_matched {
                        BackgroundTaskState::Failed
                    } else {
                        BackgroundTaskState::Completed
                    };
                task.snapshot.updated_at = Utc::now();
                task.live = None;
                (NextRun::Stop, task.snapshot.clone())
            } else {
                task.snapshot.state = BackgroundTaskState::Waiting;
                task.snapshot.updated_at = Utc::now();
                (
                    NextRun::Wait {
                        interval: Duration::from_secs(interval_seconds(&task.snapshot.mode)),
                        cancellation: live.cancellation.clone(),
                    },
                    task.snapshot.clone(),
                )
            }
        };
        self.emit(BackgroundTaskEvent::Changed(snapshot));
        next
    }

    fn emit(&self, event: BackgroundTaskEvent) {
        let _ = self.event_tx.send(event);
    }
}

impl Drop for BackgroundTaskRuntime {
    fn drop(&mut self) {
        if Arc::strong_count(&self.inner) != 1 {
            return;
        }
        self.shutdown();
    }
}

enum NextRun {
    Stop,
    Wait {
        interval: Duration,
        cancellation: Arc<Notify>,
    },
}

fn maximum_runs(mode: &BackgroundTaskMode) -> u32 {
    match mode {
        BackgroundTaskMode::OneShot => 1,
        BackgroundTaskMode::Interval { max_runs, .. }
        | BackgroundTaskMode::Condition { max_runs, .. } => *max_runs,
    }
}

fn interval_seconds(mode: &BackgroundTaskMode) -> u64 {
    match mode {
        BackgroundTaskMode::OneShot => 0,
        BackgroundTaskMode::Interval {
            interval_seconds, ..
        }
        | BackgroundTaskMode::Condition {
            interval_seconds, ..
        } => *interval_seconds,
    }
}

fn is_terminal_state(state: BackgroundTaskState) -> bool {
    matches!(
        state,
        BackgroundTaskState::Completed
            | BackgroundTaskState::Failed
            | BackgroundTaskState::Cancelled
    )
}

fn condition_matches(
    mode: &BackgroundTaskMode,
    previous_fingerprint: Option<&str>,
    had_failure: bool,
    result: &BackgroundTaskExecutionResult,
) -> bool {
    let BackgroundTaskMode::Condition { condition, .. } = mode else {
        return false;
    };
    match condition {
        BackgroundTaskCondition::ResultChanged => {
            previous_fingerprint.is_some_and(|previous| previous != result.fingerprint)
        }
        BackgroundTaskCondition::ResultContains { text } => result.summary.contains(text),
        BackgroundTaskCondition::ResultFieldEquals { pointer, expected } => {
            result
                .condition_value
                .as_ref()
                .and_then(|value| value.pointer(pointer))
                == Some(expected)
        }
        BackgroundTaskCondition::ExecutionFails => false,
        BackgroundTaskCondition::ExecutionRecovers => had_failure,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::*;
    use crate::BackgroundTaskOwner;

    struct CountingExecutor {
        calls: AtomicU32,
    }

    #[async_trait]
    impl BackgroundTaskExecutor for CountingExecutor {
        async fn execute(
            &self,
            _execution: BackgroundTaskExecution,
        ) -> Result<BackgroundTaskExecutionResult, String> {
            let call = self.calls.fetch_add(1, Ordering::Relaxed) + 1;
            Ok(BackgroundTaskExecutionResult::sanitized(
                format!("run {call}"),
                call.to_string(),
                None,
            ))
        }
    }

    fn spec(mode: BackgroundTaskMode) -> BackgroundTaskSpec {
        BackgroundTaskSpec {
            owner: BackgroundTaskOwner {
                conversation_id: "conversation".to_string(),
            },
            title: "Task".to_string(),
            tool_name: "list_plugins".to_string(),
            arguments_json: Zeroizing::new("{}".to_string()),
            mode,
        }
    }

    #[tokio::test]
    async fn recurring_runs_keep_creator_links_and_individual_results() {
        use oxideterm_audit::{AuditKeyProvider, AuditPhase, AuditQuery, AuditService};
        struct Keys;
        impl AuditKeyProvider for Keys {
            fn load(&self, _: &str) -> Result<Zeroizing<Vec<u8>>, oxideterm_audit::AuditError> {
                Ok(Zeroizing::new(vec![31; 32]))
            }
            fn create(&self, id: &str) -> Result<Zeroizing<Vec<u8>>, oxideterm_audit::AuditError> {
                self.load(id)
            }
        }
        struct ObservingExecutor(Mutex<Vec<AuditContext>>);
        #[async_trait]
        impl BackgroundTaskExecutor for ObservingExecutor {
            async fn execute(
                &self,
                execution: BackgroundTaskExecution,
            ) -> Result<BackgroundTaskExecutionResult, String> {
                let context = AuditContext::current_request().expect("run scope");
                assert_eq!(
                    execution.audit_context.as_ref().unwrap().parent_id,
                    context.parent_id
                );
                let mut calls = self.0.lock();
                calls.push(context);
                if calls.len() == 1 {
                    Err("private-executor-error".into())
                } else {
                    Ok(BackgroundTaskExecutionResult::sanitized(
                        "done", "second", None,
                    ))
                }
            }
        }
        let directory = tempfile::tempdir().unwrap();
        oxideterm_audit::AuditStore::open(&directory.path().join("audit.db"), &Keys)
            .unwrap()
            .set_policy(oxideterm_audit::AuditPolicy {
                enabled: true,
                ..Default::default()
            })
            .unwrap();
        let service =
            AuditService::with_key_provider(directory.path().join("audit.db"), Keys).unwrap();
        let mut context = AuditContext::new(service.client(), AuditSource::Ai);
        let parent = context.operation(AuditCategory::Automation, "ai_tool_call", None);
        context.parent_id = parent.id().map(str::to_owned);
        let executor = Arc::new(ObservingExecutor(Mutex::new(Vec::new())));
        let (runtime, mut events) =
            BackgroundTaskRuntime::new(executor.clone(), tokio::runtime::Handle::current());
        let mut task_spec = spec(BackgroundTaskMode::Interval {
            interval_seconds: 5,
            max_runs: 2,
        });
        task_spec.arguments_json =
            Zeroizing::new(r#"{"credential":"private-task-argument"}"#.into());
        let id = context
            .scope(async { runtime.create(task_spec).unwrap() })
            .await;
        tokio::time::timeout(Duration::from_secs(10), async {
            while runtime
                .snapshot(&id)
                .is_none_or(|task| task.state != BackgroundTaskState::Completed)
            {
                events.recv().await.expect("task state delivery");
            }
        })
        .await
        .expect("recurring task did not complete");
        let page = service
            .client()
            .query(AuditQuery {
                limit: 30,
                ..Default::default()
            })
            .await
            .unwrap();
        let create = page
            .records
            .iter()
            .filter_map(|record| record.details.operation.as_ref())
            .find(|operation| {
                operation.action == "background_task_create"
                    && operation.phase == Some(AuditPhase::Result)
            })
            .unwrap();
        assert_eq!(create.parent_id.as_deref(), parent.id());
        assert_eq!(create.source, AuditSource::Ai);
        assert_eq!(create.outcome, AuditOutcome::Succeeded);
        let observations = executor.0.lock();
        assert_eq!(observations.len(), 2);
        for (index, expected) in [AuditOutcome::Failed, AuditOutcome::Succeeded]
            .into_iter()
            .enumerate()
        {
            let record = page
                .records
                .iter()
                .find(|record| {
                    record.details.operation.as_ref().is_some_and(|operation| {
                        operation.action == "background_task_run"
                            && operation.phase == Some(AuditPhase::Result)
                    }) && record
                        .details
                        .detail
                        .as_ref()
                        .is_some_and(|detail| detail.contains(&format!("run={};", index + 1)))
                })
                .unwrap();
            let run = record.details.operation.as_ref().unwrap();
            assert_eq!(run.parent_id.as_deref(), Some(create.id.as_str()));
            assert_eq!(run.source, AuditSource::System);
            assert_eq!(run.outcome, expected);
            assert_eq!(
                observations[index].parent_id.as_deref(),
                Some(run.id.as_str())
            );
        }
        assert!(page.records.iter().all(|record| {
            record.details.detail.as_ref().is_none_or(|detail| {
                !detail.contains("private-task-argument")
                    && !detail.contains("private-executor-error")
            })
        }));
        parent.finish(
            AuditOutcome::Succeeded,
            AuditEvidence::Lifecycle,
            None,
            None,
        );
    }

    #[tokio::test]
    async fn one_shot_task_completes_without_polling() {
        let executor = Arc::new(CountingExecutor {
            calls: AtomicU32::new(0),
        });
        let (runtime, mut events) =
            BackgroundTaskRuntime::new(executor.clone(), tokio::runtime::Handle::current());
        let task_id = runtime
            .create(spec(BackgroundTaskMode::OneShot))
            .expect("create task");

        for _ in 0..4 {
            let _ = tokio::time::timeout(Duration::from_secs(1), events.recv()).await;
            if runtime
                .snapshot(&task_id)
                .is_some_and(|snapshot| snapshot.state == BackgroundTaskState::Completed)
            {
                break;
            }
        }

        assert_eq!(executor.calls.load(Ordering::Relaxed), 1);
        assert_eq!(
            runtime.snapshot(&task_id).map(|snapshot| snapshot.state),
            Some(BackgroundTaskState::Completed)
        );
    }

    #[tokio::test]
    async fn owner_cancellation_stops_waiting_task() {
        let executor = Arc::new(CountingExecutor {
            calls: AtomicU32::new(0),
        });
        let (runtime, mut events) =
            BackgroundTaskRuntime::new(executor, tokio::runtime::Handle::current());
        let task_id = runtime
            .create(spec(BackgroundTaskMode::Interval {
                interval_seconds: 5,
                max_runs: 10,
            }))
            .expect("create task");

        while runtime
            .snapshot(&task_id)
            .is_some_and(|snapshot| snapshot.state != BackgroundTaskState::Waiting)
        {
            let _ = tokio::time::timeout(Duration::from_secs(1), events.recv()).await;
        }
        let worker = runtime.inner.lock()[&task_id].abort_handle.clone().unwrap();
        assert_eq!(runtime.cancel_owner("conversation"), 1);
        tokio::time::timeout(Duration::from_secs(1), async {
            while !worker.is_finished() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("cancellation must wake the worker before its next interval");
        assert_eq!(
            runtime.snapshot(&task_id).map(|snapshot| snapshot.state),
            Some(BackgroundTaskState::Cancelled)
        );
    }

    #[tokio::test]
    async fn recent_active_skips_other_owners_and_retired_tasks_without_changing_history() {
        let (runtime, _events) = BackgroundTaskRuntime::new(
            Arc::new(CountingExecutor {
                calls: AtomicU32::new(0),
            }),
            tokio::runtime::Handle::current(),
        );
        let mut ids = Vec::new();
        for index in 0..6 {
            let mut task = spec(BackgroundTaskMode::OneShot);
            if index == 5 {
                task.owner.conversation_id = "other".into();
            }
            let id = runtime.create(task).unwrap();
            // Fix ordering independently of the wall clock's resolution.
            runtime
                .inner
                .lock()
                .get_mut(&id)
                .unwrap()
                .snapshot
                .created_at = chrono::DateTime::from_timestamp(index, 0).unwrap();
            ids.push(id);
        }
        runtime.cancel(&ids[3]);
        assert_eq!(
            runtime
                .recent_active("conversation", 3)
                .into_iter()
                .map(|s| s.id)
                .collect::<Vec<_>>(),
            [ids[4].clone(), ids[2].clone(), ids[1].clone()]
        );
        assert_eq!(
            runtime
                .snapshots_for_owner("conversation")
                .into_iter()
                .map(|s| s.id)
                .collect::<Vec<_>>(),
            ids[..5]
        );
        runtime.shutdown();
    }

    #[tokio::test]
    async fn one_conversation_cannot_create_unbounded_active_tasks() {
        let executor = Arc::new(CountingExecutor {
            calls: AtomicU32::new(0),
        });
        let (runtime, _events) =
            BackgroundTaskRuntime::new(executor, tokio::runtime::Handle::current());

        for _ in 0..MAX_ACTIVE_TASKS_PER_OWNER {
            runtime
                .create(spec(BackgroundTaskMode::Interval {
                    interval_seconds: 60,
                    max_runs: 10,
                }))
                .expect("task below owner limit");
        }

        assert_eq!(
            runtime.create(spec(BackgroundTaskMode::Interval {
                interval_seconds: 60,
                max_runs: 10,
            })),
            Err(BackgroundTaskValidationError::TooManyActiveTasks)
        );
        runtime.shutdown();
    }
}
