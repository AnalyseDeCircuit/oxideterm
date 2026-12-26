// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use crate::{terminal_cwd, terminal_git, terminal_project};
use gpui::Context;
use gpui::Task;
use oxideterm_editor_core::utf16::replace_utf16;
use oxideterm_environment::{
    GitProbeError, GitProbeKey, GitProbeOutcome, GitProbeScope, GitRepositorySnapshot,
    GitStatusStore, ProjectProbeError, ProjectProbeKey, ProjectProbeOutcome, ProjectProbeScope,
    ProjectSnapshot, ProjectStatusStore, ProjectTask, current_directory_cd_command,
    parse_remote_shell_project_probe_output, parse_shell_probe_output, probe_local_project,
    remote_shell_probe_command, remote_shell_project_probe_command,
};
use oxideterm_ssh::{NodeId, NodeRouter};
use oxideterm_workspace::delivery;
use std::{
    collections::HashMap,
    ops::Range,
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const TERMINAL_PROJECT_PROBE_TTL_MS: u64 = 5_000;
const TERMINAL_PROJECT_REMOTE_TIMEOUT: Duration = Duration::from_secs(3);
const TERMINAL_PROJECT_REMOTE_MAX_OUTPUT: usize = 512 * 1024;

#[derive(Clone)]
pub enum ToolEvent {
    GitMetadataChanged,
    ProjectMetadataChanged,
}

enum TerminalGitProbeDelivery {
    Probe {
        key: GitProbeKey,
        generation: u64,
        outcome: GitProbeOutcome,
    },
}

pub(crate) struct PanelJob(pub tokio::task::AbortHandle);
impl Drop for PanelJob {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// Owns terminal-wide delivery channels and their foreground cancellation lifecycle.
pub struct TerminalTools {
    fig_refresh: std::cell::RefCell<Option<Task<()>>>,
    fig_checked: std::cell::Cell<Option<std::time::Instant>>,
    pub(crate) history: std::cell::RefCell<crate::history::HistoryCache>,
    git_tx: delivery::ActiveDeliverySender<TerminalGitProbeDelivery>,
    git_rx: std::sync::mpsc::Receiver<TerminalGitProbeDelivery>,
    git_store: GitStatusStore,
    active_git_probe_key: Option<GitProbeKey>,
    git_jobs: HashMap<u64, tokio::task::AbortHandle>,
    project_jobs: HashMap<u64, tokio::task::AbortHandle>,
    local_probe_slots: Arc<tokio::sync::Semaphore>,
    metadata_generation: u64,
    metadata_task: Option<Task<()>>,
    metadata_backed_off: bool,
    pub(super) git_action_tx: delivery::ActiveDeliverySender<terminal_git::TerminalGitDelivery>,
    pub(super) git_action_rx: std::sync::mpsc::Receiver<terminal_git::TerminalGitDelivery>,
    // The command bar's mutually exclusive panels can stay open while the sender owns input.
    pub command_panel_input_focused: bool,
    pub(super) git_panel: terminal_git::TerminalGitBranchPickerState,
    project_tx: delivery::ActiveDeliverySender<terminal_project::TerminalProjectDelivery>,
    project_rx: std::sync::mpsc::Receiver<terminal_project::TerminalProjectDelivery>,
    project_store: ProjectStatusStore,
    active_project_probe_key: Option<ProjectProbeKey>,
    project_tasks_enabled: bool,
    project_panel: terminal_project::TerminalProjectPanelState,
    pub(super) cwd_tx: delivery::ActiveDeliverySender<terminal_cwd::TerminalCwdDelivery>,
    pub(super) cwd_rx: std::sync::mpsc::Receiver<terminal_cwd::TerminalCwdDelivery>,
    pub(super) cwd_picker: terminal_cwd::TerminalCwdPickerState,
    pub(super) node_router: NodeRouter,
    pub(super) runtime: Arc<tokio::runtime::Runtime>,
}

impl TerminalTools {
    pub fn new(
        runtime: Arc<tokio::runtime::Runtime>,
        node_router: NodeRouter,
        cx: &mut Context<Self>,
    ) -> Self {
        let delivery_wake = delivery::ActiveDeliveryWake::default();
        let (git_tx, git_rx) =
            delivery::ActiveDeliverySender::channel_with_wake(delivery_wake.clone());
        let (git_action_tx, git_action_rx) =
            delivery::ActiveDeliverySender::channel_with_wake(delivery_wake.clone());
        let (project_tx, project_rx) =
            delivery::ActiveDeliverySender::channel_with_wake(delivery_wake.clone());
        let (cwd_tx, cwd_rx) =
            delivery::ActiveDeliverySender::channel_with_wake(delivery_wake.clone());
        let release_wake = delivery_wake.clone();
        cx.on_release(move |terminal, _| {
            for job in terminal
                .git_jobs
                .values()
                .chain(terminal.project_jobs.values())
            {
                job.abort();
            }
            // External sinks may outlive the UI owner, so release must stop
            // the foreground waiter independently of sender lifetime.
            release_wake.stop();
        })
        .detach();
        cx.spawn(async move |terminal, cx| {
            loop {
                delivery_wake.wait().await;
                let should_drain = delivery_wake.take();
                let stopped = delivery_wake.is_stopped();
                if !should_drain {
                    if stopped {
                        break;
                    }
                    continue;
                }
                let backlog_remaining = terminal
                    .update(cx, |terminal, cx| terminal.drain_deliveries(cx))
                    .unwrap_or(false);
                if backlog_remaining {
                    // Preserve bounded batches while guaranteeing eventual delivery.
                    delivery_wake.mark();
                } else if stopped {
                    break;
                }
            }
        })
        .detach();

        Self {
            fig_refresh: Default::default(),
            fig_checked: Default::default(),
            history: Default::default(),
            git_tx,
            git_rx,
            git_store: GitStatusStore::default(),
            active_git_probe_key: None,
            git_jobs: HashMap::new(),
            project_jobs: HashMap::new(),
            local_probe_slots: Arc::new(tokio::sync::Semaphore::new(4)),
            metadata_generation: 0,
            metadata_task: None,
            metadata_backed_off: false,
            git_action_tx,
            git_action_rx,
            command_panel_input_focused: false,
            git_panel: terminal_git::TerminalGitBranchPickerState::default(),
            project_tx,
            project_rx,
            project_store: ProjectStatusStore::default(),
            active_project_probe_key: None,
            project_tasks_enabled: false,
            project_panel: terminal_project::TerminalProjectPanelState::default(),
            cwd_tx,
            cwd_rx,
            cwd_picker: terminal_cwd::TerminalCwdPickerState::default(),
            node_router,
            runtime,
        }
    }

    pub fn refresh_fig_specs<W: 'static>(
        owner: gpui::Entity<Self>,
        path: &std::path::Path,
        cx: &mut Context<W>,
    ) {
        use oxideterm_terminal::command_completion::{cached_fig_specs, terminal_fig_specs};
        let model = owner.read(cx);
        if model.fig_refresh.borrow().is_some() {
            return;
        }
        let before = cached_fig_specs(path);
        if before.is_some()
            && model
                .fig_checked
                .get()
                .is_some_and(|at| at.elapsed() < Duration::from_secs(2))
        {
            return;
        }
        let path = path.to_owned();
        let job = cx
            .background_executor()
            .spawn(async move { terminal_fig_specs(&path) });
        let weak = owner.downgrade();
        let task = cx.spawn(async move |window, cx| {
            let after = job.await;
            let _ = window.update(cx, |_, cx| {
                if let Some(owner) = weak.upgrade() {
                    let model = owner.read(cx);
                    model.fig_checked.set(Some(std::time::Instant::now()));
                    model.fig_refresh.borrow_mut().take();
                    if before.is_none_or(|old| !Arc::ptr_eq(&old, &after)) {
                        cx.notify();
                    }
                }
            });
        });
        *owner.read(cx).fig_refresh.borrow_mut() = Some(task);
    }
    pub fn project_snapshot(&self, key: &ProjectProbeKey) -> Option<Arc<ProjectSnapshot>> {
        self.project_store.shared_snapshot(key)
    }

    pub fn project_panel_open(&self) -> bool {
        self.project_panel.open
    }

    pub fn project_query(&self) -> &str {
        &self.project_panel.query
    }

    pub fn project_task_highlighted(&self, task_id: &str) -> bool {
        self.project_panel.highlighted_task_id.as_deref() == Some(task_id)
    }

    pub fn open_project_panel(&mut self, key: &ProjectProbeKey) {
        self.command_panel_input_focused = true;
        self.project_panel.open = true;
        self.ensure_project_task_highlight(key);
    }

    pub fn close_project_panel(&mut self) -> bool {
        let was_open = self.project_panel.open;
        if was_open {
            self.project_panel.close();
        }
        was_open
    }

    pub fn visible_project_tasks(&self, key: &ProjectProbeKey) -> Arc<[Arc<ProjectTask>]> {
        self.project_snapshot(key)
            .map(|s| self.project_panel.tasks(s))
            .unwrap_or_default()
    }
    pub(crate) fn project_list_state(&self) -> gpui::ListState {
        self.project_panel
            .rows
            .borrow()
            .as_ref()
            .expect("visible project tasks")
            .scroll
            .clone()
    }

    pub fn replace_project_query(
        &mut self,
        key: &ProjectProbeKey,
        replacement_range: Option<Range<usize>>,
        text: &str,
    ) -> bool {
        if !self.project_panel.open {
            return false;
        }
        replace_utf16(&mut self.project_panel.query, replacement_range, text);
        self.project_panel.highlighted_task_id = None;
        self.ensure_project_task_highlight(key);
        true
    }

    pub fn ensure_project_task_highlight(&mut self, key: &ProjectProbeKey) {
        if !self.project_panel.open {
            return;
        }
        let tasks = self.visible_project_tasks(key);
        if self.project_panel.position().is_some() {
            return;
        }
        self.project_panel.highlighted_task_id = tasks.first().map(|task| task.id().to_string());
    }

    pub fn step_project_task_highlight(&mut self, key: &ProjectProbeKey, forward: bool) {
        let tasks = self.visible_project_tasks(key);
        if tasks.is_empty() {
            self.project_panel.highlighted_task_id = None;
            return;
        }
        let current = self.project_panel.position();
        let next = match (current, forward) {
            (Some(index), true) => (index + 1).min(tasks.len() - 1),
            (Some(index), false) => index.saturating_sub(1),
            (None, true) => 0,
            (None, false) => tasks.len() - 1,
        };
        self.project_panel.highlighted_task_id = Some(tasks[next].id().to_string());
        self.project_list_state().scroll_to_reveal_item(next);
    }

    pub fn highlight_project_task_edge(&mut self, key: &ProjectProbeKey, last: bool) {
        let tasks = self.visible_project_tasks(key);
        self.project_panel.highlighted_task_id =
            if last { tasks.last() } else { tasks.first() }.map(|task| task.id().to_string());
        if let Some(i) = self.project_panel.position() {
            self.project_list_state().scroll_to_reveal_item(i);
        }
    }

    pub fn set_project_task_highlight(&mut self, task_id: &str) -> bool {
        if self.project_task_highlighted(task_id) {
            return false;
        }
        self.project_panel.highlighted_task_id = Some(task_id.to_string());
        true
    }

    pub fn selected_project_task(&self, key: &ProjectProbeKey) -> Option<ProjectTask> {
        let tasks = self.visible_project_tasks(key);
        tasks
            .get(self.project_panel.position()?)
            .map(|t| t.as_ref().clone())
    }

    pub fn project_task_command(
        &self,
        key: &ProjectProbeKey,
        task: &ProjectTask,
    ) -> Option<String> {
        let snapshot = self.project_store.snapshot(key)?;
        let cd_command = current_directory_cd_command(snapshot.root_path())?;
        Some(format!("{cd_command} && {}", task.command()))
    }

    pub(crate) fn git_probe_state(
        &self,
        key: &GitProbeKey,
    ) -> Option<&oxideterm_environment::GitProbeState> {
        self.git_store.get(key).map(|entry| entry.state())
    }
    pub fn git_snapshot(&self, key: &GitProbeKey) -> Option<Arc<GitRepositorySnapshot>> {
        self.git_store.shared_snapshot(key)
    }

    pub fn maybe_refresh_git(&mut self, key: GitProbeKey, cx: &mut Context<Self>) {
        let now_ms = terminal_git::terminal_git_now_ms();
        if !self
            .git_store
            .should_probe(&key, now_ms, terminal_git::TERMINAL_GIT_PROBE_TTL_MS)
        {
            return;
        }

        let generation = self.git_store.mark_loading(key.clone(), now_ms);
        let remote_node_id = match key.scope() {
            GitProbeScope::Local => None,
            GitProbeScope::SshNode(node_id) => Some(NodeId::new(node_id.clone())),
        };
        if let Some(node_id) = remote_node_id {
            self.spawn_remote_git_probe(key, generation, node_id, cx);
        } else {
            self.spawn_local_git_probe(key, generation);
        }
    }

    pub fn set_metadata_targets(
        &mut self,
        git: Option<GitProbeKey>,
        project: Option<ProjectProbeKey>,
        cx: &mut Context<Self>,
    ) {
        if self.active_git_probe_key == git && self.active_project_probe_key == project {
            return;
        }
        if let Some(key) = &git {
            self.git_store.touch(key);
        }
        if let Some(key) = &project {
            self.project_store.touch(key);
        }
        if self.git_panel_open() && !self.panel_matches(git.as_ref()) {
            self.close_git_panel();
            cx.notify();
        }
        self.active_git_probe_key = git;
        self.active_project_probe_key = project;
        self.schedule_metadata(cx);
    }

    pub fn forget_node_metadata(&mut self, node_id: &NodeId, cx: &mut Context<Self>) {
        let keep_git = |key: &GitProbeKey| !matches!(key.scope(), GitProbeScope::SshNode(id) if id == &node_id.0);
        let keep_project = |key: &ProjectProbeKey| !matches!(key.scope(), ProjectProbeScope::SshNode(id) if id == &node_id.0);
        self.git_store.retain_keys(keep_git);
        self.project_store.retain_keys(keep_project);
        self.set_metadata_targets(
            self.active_git_probe_key.clone().filter(keep_git),
            self.active_project_probe_key.clone().filter(keep_project),
            cx,
        );
    }

    pub fn metadata_activity(&mut self, cx: &mut Context<Self>) {
        // Never restart a short deadline on every command in a burst.
        if self.metadata_backed_off {
            self.schedule_metadata(cx);
        } else {
            self.refresh_metadata(false, cx);
        }
    }

    fn refresh_metadata(&mut self, idle: bool, cx: &mut Context<Self>) {
        use oxideterm_environment::{GitProbeState, ProjectProbeState};
        const NEGATIVE_TTL_MS: u64 = 60_000;
        if let Some(key) = &self.active_git_probe_key {
            let negative = self.git_store.get(key).is_some_and(|entry| {
                matches!(
                    entry.state(),
                    GitProbeState::NotRepository | GitProbeState::GitUnavailable
                ) && terminal_git::terminal_git_now_ms().saturating_sub(entry.updated_at_ms())
                    < NEGATIVE_TTL_MS
            });
            if !idle || !negative {
                self.maybe_refresh_git(key.clone(), cx);
            }
        }
        if let Some(key) = &self.active_project_probe_key {
            let negative = self.project_store.get(key).is_some_and(|entry| {
                matches!(entry.state(), ProjectProbeState::NoProject)
                    && terminal_project_now_ms().saturating_sub(entry.updated_at_ms())
                        < NEGATIVE_TTL_MS
            });
            if !idle || !negative {
                self.maybe_refresh_project(key.clone(), cx);
            }
        }
    }

    fn schedule_metadata(&mut self, cx: &mut Context<Self>) {
        self.metadata_generation = self.metadata_generation.wrapping_add(1);
        self.metadata_task = None;
        self.metadata_backed_off = false;
        if self.active_git_probe_key.is_none() && self.active_project_probe_key.is_none() {
            return;
        }
        self.refresh_metadata(false, cx);
        let generation = self.metadata_generation;
        self.metadata_task = Some(cx.spawn(async move |terminal, cx| {
            let mut interval = Duration::from_millis(
                terminal_git::TERMINAL_GIT_PROBE_TTL_MS.min(TERMINAL_PROJECT_PROBE_TTL_MS),
            );
            loop {
                cx.background_executor().timer(interval).await;
                let Ok(true) = terminal.update(cx, |terminal, cx| {
                    if generation != terminal.metadata_generation {
                        return false;
                    }
                    terminal.metadata_backed_off = true;
                    terminal.refresh_metadata(true, cx);
                    true
                }) else {
                    return;
                };
                interval = (interval * 2).min(Duration::from_secs(60));
            }
        }));
    }

    pub fn set_project_tasks_enabled(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.project_tasks_enabled == enabled {
            return;
        }
        self.project_tasks_enabled = enabled;
        if !enabled {
            self.set_metadata_targets(self.active_git_probe_key.clone(), None, cx);
            // Disabling invalidates in-flight generations so late completions
            // cannot leave a permanently loading cache entry.
            for (_, job) in self.project_jobs.drain() {
                job.abort();
            }
            self.project_store.retain_keys(|_| false);
            self.project_panel.close();
            cx.emit(ToolEvent::ProjectMetadataChanged);
        }
    }

    pub fn maybe_refresh_project(&mut self, key: ProjectProbeKey, cx: &mut Context<Self>) {
        if !self.project_tasks_enabled {
            return;
        }
        let now_ms = terminal_project_now_ms();
        if !self
            .project_store
            .should_probe(&key, now_ms, TERMINAL_PROJECT_PROBE_TTL_MS)
        {
            return;
        }

        let generation = self.project_store.mark_loading(key.clone(), now_ms);
        let remote_node_id = match key.scope() {
            ProjectProbeScope::Local => None,
            ProjectProbeScope::SshNode(node_id) => Some(NodeId::new(node_id.clone())),
        };
        if let Some(node_id) = remote_node_id {
            self.spawn_remote_project_probe(key, generation, node_id, cx);
        } else {
            self.spawn_local_project_probe(key, generation);
        }
    }

    fn drain_deliveries(&mut self, cx: &mut Context<Self>) -> bool {
        self.drain_git_results(cx)
            | self.drain_git_action_results(cx)
            | self.drain_project_results(cx)
            | self.drain_cwd_results(cx)
    }

    fn drain_project_results(&mut self, cx: &mut Context<Self>) -> bool {
        let delivery_batch =
            delivery::drain_channel(&self.project_rx, delivery::USER_ACTION_DELIVERY_BUDGET);
        if !self.project_tasks_enabled {
            // Results from a disabled project surface are intentionally discarded.
            return delivery_batch.outcome.backlog_remaining;
        }

        let mut changed = false;
        for delivery in delivery_batch.items {
            match delivery {
                terminal_project::TerminalProjectDelivery::Probe {
                    key,
                    generation,
                    outcome,
                } => {
                    self.project_jobs.remove(&generation);
                    let active = self.active_project_probe_key.as_ref();
                    let updated = self.project_store.apply_probe(
                        &key,
                        generation,
                        outcome,
                        terminal_project_now_ms(),
                        active,
                    );
                    changed |= updated == Some(true) && active == Some(&key);
                }
            }
        }
        if changed {
            cx.emit(ToolEvent::ProjectMetadataChanged);
        }
        delivery_batch.outcome.backlog_remaining
    }

    fn drain_git_results(&mut self, cx: &mut Context<Self>) -> bool {
        let delivery_batch =
            delivery::drain_channel(&self.git_rx, delivery::USER_ACTION_DELIVERY_BUDGET);
        let mut changed = false;
        for delivery in delivery_batch.items {
            match delivery {
                TerminalGitProbeDelivery::Probe {
                    key,
                    generation,
                    outcome,
                } => {
                    self.git_jobs.remove(&generation);
                    let active = self.active_git_probe_key.as_ref();
                    let updated = self.git_store.apply_probe(
                        &key,
                        generation,
                        outcome,
                        terminal_git::terminal_git_now_ms(),
                        active,
                    );
                    changed |= updated == Some(true) && active == Some(&key);
                }
            }
        }
        if changed {
            cx.emit(ToolEvent::GitMetadataChanged);
        }
        delivery_batch.outcome.backlog_remaining
    }

    fn spawn_local_git_probe(&mut self, key: GitProbeKey, generation: u64) {
        let git_tx = self.git_tx.clone();
        let slots = self.local_probe_slots.clone();
        let job = self.runtime.spawn(async move {
            let Ok(_slot) = slots.acquire_owned().await else {
                return;
            };
            let outcome = oxideterm_terminal_tools::git::run_local_git_probe(key.cwd()).await;
            let _ = git_tx.send(TerminalGitProbeDelivery::Probe {
                key,
                generation,
                outcome,
            });
        });
        self.git_jobs.insert(generation, job.abort_handle());
    }

    fn spawn_remote_git_probe(
        &mut self,
        key: GitProbeKey,
        generation: u64,
        node_id: NodeId,
        cx: &mut Context<Self>,
    ) {
        let handle = match self.node_router.resolve_connection_now(&node_id) {
            Ok(resolved) => resolved.handle,
            Err(_) => {
                let active = self.active_git_probe_key.as_ref();
                if self.git_store.apply_probe(
                    &key,
                    generation,
                    GitProbeOutcome::Error(GitProbeError::new(
                        "ssh node is not ready for git probing",
                    )),
                    terminal_git::terminal_git_now_ms(),
                    active,
                ) == Some(true)
                    && active == Some(&key)
                {
                    cx.emit(ToolEvent::GitMetadataChanged);
                }
                return;
            }
        };

        let git_tx = self.git_tx.clone();
        let command = remote_shell_probe_command(key.cwd());
        let job = self.runtime.spawn(async move {
            let outcome = match handle
                .run_command_capture(
                    &command,
                    oxideterm_terminal_tools::git::TERMINAL_GIT_PROBE_TIMEOUT,
                    terminal_git::TERMINAL_GIT_REMOTE_MAX_OUTPUT,
                )
                .await
            {
                Ok(output)
                    if !output.truncated
                        && output.exit_code == Some(0)
                        && output.stdout.ends_with('\0') =>
                {
                    parse_shell_probe_output(&output.stdout)
                }
                _ => GitProbeOutcome::Error(GitProbeError::new("ssh git probe failed")),
            };
            let _ = git_tx.send(TerminalGitProbeDelivery::Probe {
                key,
                generation,
                outcome,
            });
        });
        self.git_jobs.insert(generation, job.abort_handle());
    }

    fn spawn_local_project_probe(&mut self, key: ProjectProbeKey, generation: u64) {
        let project_tx = self.project_tx.clone();
        let cwd = key.cwd().to_string();
        let slots = self.local_probe_slots.clone();
        let job = self.runtime.spawn(async move {
            let Ok(slot) = slots.acquire_owned().await else {
                return;
            };
            let outcome = tokio::task::spawn_blocking(move || {
                let _slot = slot;
                probe_local_project(&cwd)
            })
            .await
            .unwrap_or_else(|_| {
                ProjectProbeOutcome::Error(ProjectProbeError::new("local project probe failed"))
            });
            let _ = project_tx.send(terminal_project::TerminalProjectDelivery::Probe {
                key,
                generation,
                outcome,
            });
        });
        self.project_jobs.insert(generation, job.abort_handle());
    }

    fn spawn_remote_project_probe(
        &mut self,
        key: ProjectProbeKey,
        generation: u64,
        node_id: NodeId,
        cx: &mut Context<Self>,
    ) {
        let handle = match self.node_router.resolve_connection_now(&node_id) {
            Ok(resolved) => resolved.handle,
            Err(_) => {
                let active = self.active_project_probe_key.as_ref();
                if self.project_store.apply_probe(
                    &key,
                    generation,
                    ProjectProbeOutcome::Error(ProjectProbeError::new(
                        "ssh node is not ready for project probing",
                    )),
                    terminal_project_now_ms(),
                    active,
                ) == Some(true)
                    && active == Some(&key)
                {
                    cx.emit(ToolEvent::ProjectMetadataChanged);
                }
                return;
            }
        };

        let project_tx = self.project_tx.clone();
        let command = remote_shell_project_probe_command(key.cwd());
        let job = self.runtime.spawn(async move {
            let outcome = match handle
                .run_command_capture(
                    &command,
                    TERMINAL_PROJECT_REMOTE_TIMEOUT,
                    TERMINAL_PROJECT_REMOTE_MAX_OUTPUT,
                )
                .await
            {
                Ok(output)
                    if !output.truncated
                        && output.exit_code.is_none_or(|code| code == 0)
                        && output.stdout.ends_with('\0') =>
                {
                    parse_remote_shell_project_probe_output(&output.stdout)
                }
                Ok(_) => ProjectProbeOutcome::Error(ProjectProbeError::new(
                    "incomplete ssh project probe",
                )),
                Err(_) => {
                    ProjectProbeOutcome::Error(ProjectProbeError::new("ssh project probe failed"))
                }
            };
            let _ = project_tx.send(terminal_project::TerminalProjectDelivery::Probe {
                key,
                generation,
                outcome,
            });
        });
        self.project_jobs.insert(generation, job.abort_handle());
    }
}

impl gpui::EventEmitter<ToolEvent> for TerminalTools {}

fn terminal_project_now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis().min(u128::from(u64::MAX)) as u64)
        .unwrap_or_default()
}
#[cfg(test)]
pub(crate) mod tests;
