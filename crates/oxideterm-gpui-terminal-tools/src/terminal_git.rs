// Copyright (C) 2026 OxideTerm contributors.
// SPDX-License-Identifier: GPL-3.0-only

use crate::TerminalTools;
use gpui::Context;
use oxideterm_ai::AiChatStreamConfig;
use oxideterm_editor_core::utf16::replace_utf16;
use oxideterm_environment::*;
use oxideterm_ssh::NodeId;
pub use oxideterm_terminal_tools::commit::TERMINAL_GIT_AI_DIFF_MAX_CHARS;
use oxideterm_terminal_tools::{commit::*, git::*};
use oxideterm_workspace::delivery;
use std::time::{SystemTime, UNIX_EPOCH};
pub(super) const TERMINAL_GIT_PROBE_TTL_MS: u64 = 5_000;
pub(super) const TERMINAL_GIT_REMOTE_MAX_OUTPUT: usize = 8 * 1024;
const TERMINAL_GIT_AI_DIFF_REMOTE_MAX_OUTPUT: usize = 128 * 1024;
#[derive(Debug)]
pub(crate) enum TerminalGitDelivery {
    BranchList {
        key: GitProbeKey,
        generation: u64,
        outcome: GitBranchListOutcome,
    },
    AiCommitMessage {
        generation: u64,
        outcome: TerminalGitAiCommitMessageOutcome,
    },
}

#[derive(Debug, Eq, PartialEq)]
pub enum TerminalGitBranchError {
    NotRepository,
    GitUnavailable,
    CwdUnavailable,
    NodeUnavailable,
    Message(String),
}

#[derive(Debug, Eq, PartialEq)]
pub enum TerminalGitAiCommitError {
    NoStagedChanges,
    NotRepository,
    GitUnavailable,
    CwdUnavailable,
    NodeUnavailable,
    InvalidMessage,
    Message(String),
}

pub struct TerminalGitAiCommitRequest {
    pub config: AiChatStreamConfig,
    pub provider_id: Option<String>,
    pub requires_key: bool,
    pub key_store: oxideterm_ai::AiProviderKeyStore,
    pub api_key_not_found: String,
    pub failed_to_get_key: String,
    pub max_context_chars: usize,
}

#[derive(Default)]
pub(crate) struct TerminalGitBranchPickerState {
    open: bool,
    active_section: TerminalGitPanelSection,
    key: Option<GitProbeKey>,
    query: String,
    commit_message: String,
    branches: Vec<GitBranchReference>,
    highlighted_branch: Option<String>,
    loading: bool,
    error: Option<TerminalGitBranchError>,
    ai_commit_loading: bool,
    ai_commit_error: Option<TerminalGitAiCommitError>,
    ai_commit_generation: u64,
    generation: u64,
}

impl TerminalGitBranchPickerState {
    fn next_generation(&mut self) -> u64 {
        self.generation = self.generation.saturating_add(1);
        self.generation
    }

    fn close(&mut self) {
        let generation = self.generation;
        let ai_commit_generation =
            terminal_git_now_ms().max(self.ai_commit_generation.saturating_add(1));
        *self = Self::default();
        // Generations belong to the Entity lifetime, not one panel mount. Keep
        // them monotonic and invalidate any AI completion from the closed panel.
        self.generation = generation;
        self.ai_commit_generation = ai_commit_generation;
    }

    fn next_ai_commit_generation(&mut self) -> u64 {
        let next = terminal_git_now_ms().max(self.ai_commit_generation.saturating_add(1));
        self.ai_commit_generation = next;
        next
    }

    fn reset_ai_commit_message(&mut self) {
        self.ai_commit_loading = false;
        self.ai_commit_error = None;
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum TerminalGitPanelSection {
    Branches,
    #[default]
    Changes,
    Resolve,
    More,
}

impl TerminalGitPanelSection {
    pub fn label_key(self) -> &'static str {
        match self {
            Self::Branches => "terminal.git.section_branches",
            Self::Changes => "terminal.git.section_changes",
            Self::Resolve => "terminal.git.section_resolve",
            Self::More => "terminal.git.section_more",
        }
    }
}

pub use oxideterm_environment::{
    GitPathAction as TerminalGitPathAction, GitRepositoryAction as TerminalGitRepositoryAction,
};

// Translation ownership stays in the presentation layer instead of leaking UI keys into the domain crate.
pub fn terminal_git_repository_action_label_key(
    action: TerminalGitRepositoryAction,
) -> &'static str {
    match action {
        TerminalGitRepositoryAction::Fetch => "terminal.git.action_fetch",
        TerminalGitRepositoryAction::Pull => "terminal.git.action_pull",
        TerminalGitRepositoryAction::Push => "terminal.git.action_push",
        TerminalGitRepositoryAction::Publish => "terminal.git.action_publish",
        TerminalGitRepositoryAction::Status => "terminal.git.action_status",
        TerminalGitRepositoryAction::Diff => "terminal.git.action_diff",
        TerminalGitRepositoryAction::DiffStaged => "terminal.git.action_diff_staged",
        TerminalGitRepositoryAction::Log => "terminal.git.action_log",
        TerminalGitRepositoryAction::Stash => "terminal.git.action_stash",
        TerminalGitRepositoryAction::StashList => "terminal.git.action_stash_list",
        TerminalGitRepositoryAction::StashPop => "terminal.git.action_stash_pop",
        TerminalGitRepositoryAction::StageAll => "terminal.git.action_stage_all",
        TerminalGitRepositoryAction::UnstageAll => "terminal.git.action_unstage_all",
        TerminalGitRepositoryAction::Commit => "terminal.git.action_commit",
        TerminalGitRepositoryAction::CommitVerbose => "terminal.git.action_commit_verbose",
        TerminalGitRepositoryAction::CommitSignoff => "terminal.git.action_commit_signoff",
        TerminalGitRepositoryAction::Amend => "terminal.git.action_amend",
        TerminalGitRepositoryAction::AmendNoEdit => "terminal.git.action_amend_no_edit",
        TerminalGitRepositoryAction::RebasePull => "terminal.git.action_rebase_pull",
        TerminalGitRepositoryAction::RebaseInteractive => "terminal.git.action_rebase_interactive",
        TerminalGitRepositoryAction::FetchAll => "terminal.git.action_fetch_all",
        TerminalGitRepositoryAction::PushTags => "terminal.git.action_push_tags",
        TerminalGitRepositoryAction::LogStat => "terminal.git.action_log_stat",
        TerminalGitRepositoryAction::Reflog => "terminal.git.action_reflog",
        TerminalGitRepositoryAction::BranchVerbose => "terminal.git.action_branch_verbose",
        TerminalGitRepositoryAction::RemoteList => "terminal.git.action_remote_list",
        TerminalGitRepositoryAction::TagList => "terminal.git.action_tag_list",
        TerminalGitRepositoryAction::WorktreeList => "terminal.git.action_worktree_list",
        TerminalGitRepositoryAction::StashShowLatest => "terminal.git.action_stash_show_latest",
        TerminalGitRepositoryAction::StashApplyLatest => "terminal.git.action_stash_apply_latest",
        TerminalGitRepositoryAction::StashDropLatest => "terminal.git.action_stash_drop_latest",
        TerminalGitRepositoryAction::ConflictFiles => "terminal.git.action_conflict_files",
        TerminalGitRepositoryAction::Continue(_) => "terminal.git.action_continue",
        TerminalGitRepositoryAction::Abort(_) => "terminal.git.action_abort",
        TerminalGitRepositoryAction::Skip(_) => "terminal.git.action_skip",
    }
}

// Path-action labels follow the same app-owned internationalization boundary.
pub fn terminal_git_path_action_label_key(action: TerminalGitPathAction) -> &'static str {
    match action {
        TerminalGitPathAction::Stage => "terminal.git.path_action_stage",
        TerminalGitPathAction::Unstage => "terminal.git.path_action_unstage",
        TerminalGitPathAction::Diff => "terminal.git.path_action_diff",
        TerminalGitPathAction::DiffStaged => "terminal.git.path_action_diff_staged",
        TerminalGitPathAction::Open => "terminal.git.path_action_open",
        TerminalGitPathAction::Ours => "terminal.git.path_action_ours",
        TerminalGitPathAction::Theirs => "terminal.git.path_action_theirs",
    }
}

impl TerminalTools {
    pub fn git_panel_open(&self) -> bool {
        self.git_panel.open
    }

    pub fn git_panel_active_section(&self) -> TerminalGitPanelSection {
        self.git_panel.active_section
    }

    pub fn set_git_panel_active_section(&mut self, section: TerminalGitPanelSection) {
        self.git_panel.active_section = section;
    }

    pub fn git_panel_query(&self) -> &str {
        &self.git_panel.query
    }

    pub fn git_commit_message(&self) -> &str {
        &self.git_panel.commit_message
    }

    pub fn git_commit_message_ready(&self) -> bool {
        GitActionPlan::commit_message(&self.git_panel.commit_message).is_some()
    }

    pub fn git_panel_loading(&self) -> bool {
        self.git_panel.loading
    }

    pub fn git_panel_error(&self) -> Option<&TerminalGitBranchError> {
        self.git_panel.error.as_ref()
    }

    pub fn git_ai_commit_loading(&self) -> bool {
        self.git_panel.ai_commit_loading
    }

    pub fn git_ai_commit_error(&self) -> Option<&TerminalGitAiCommitError> {
        self.git_panel.ai_commit_error.as_ref()
    }

    pub fn set_git_panel_error(&mut self, error: TerminalGitBranchError) {
        if self.git_panel.open {
            self.git_panel.loading = false;
            self.git_panel.error = Some(error);
        }
    }

    pub fn set_git_ai_commit_error(&mut self, error: TerminalGitAiCommitError) {
        if self.git_panel.open {
            self.git_panel.ai_commit_loading = false;
            self.git_panel.ai_commit_error = Some(error);
        }
    }

    pub fn open_git_panel(
        &mut self,
        key: GitProbeKey,
        active_section: TerminalGitPanelSection,
        cx: &mut Context<Self>,
    ) {
        let generation = self.git_panel.next_generation();
        self.command_panel_input_focused = true;
        self.git_panel.open = true;
        self.git_panel.active_section = active_section;
        self.git_panel.key = Some(key.clone());
        self.git_panel.query.clear();
        self.git_panel.commit_message.clear();
        self.git_panel.branches.clear();
        self.git_panel.highlighted_branch = None;
        self.git_panel.loading = true;
        self.git_panel.error = None;
        self.git_panel.reset_ai_commit_message();
        self.spawn_git_branch_list(key, generation, cx);
        cx.notify();
    }

    pub fn close_git_panel(&mut self) -> bool {
        let was_open = self.git_panel.open;
        if was_open {
            self.git_panel.close();
        }
        was_open
    }

    pub fn replace_git_panel_query(
        &mut self,
        replacement_range: Option<std::ops::Range<usize>>,
        text: &str,
    ) -> bool {
        if !self.git_panel.open {
            return false;
        }
        replace_utf16(&mut self.git_panel.query, replacement_range, text);
        self.git_panel.highlighted_branch = None;
        self.ensure_git_branch_highlight();
        true
    }

    pub fn replace_git_commit_message(
        &mut self,
        replacement_range: Option<std::ops::Range<usize>>,
        text: &str,
    ) -> bool {
        if !self.git_panel.open {
            return false;
        }
        replace_utf16(&mut self.git_panel.commit_message, replacement_range, text);
        self.git_panel.ai_commit_error = None;
        true
    }

    pub fn visible_git_branches(&self) -> Vec<GitBranchReference> {
        let query = self.git_panel.query.trim().to_ascii_lowercase();
        self.git_panel
            .branches
            .iter()
            .filter(|branch| {
                query.is_empty() || branch.name().to_ascii_lowercase().contains(&query)
            })
            .cloned()
            .collect()
    }

    pub fn git_query_checkout_candidate(&self) -> Option<String> {
        let query = self.git_panel.query.trim();
        if !git_action_arg_is_valid(query)
            || self
                .git_panel
                .branches
                .iter()
                .any(|branch| branch.name() == query)
        {
            return None;
        }
        Some(query.to_string())
    }

    pub fn git_query_rebase_candidate(&self, current_branch: Option<&str>) -> Option<String> {
        let query = self.git_panel.query.trim();
        if !git_action_arg_is_valid(query) || current_branch == Some(query) {
            return None;
        }
        Some(query.to_string())
    }

    pub fn git_query_create_branch_candidate(&self) -> Option<String> {
        let query = self.git_panel.query.trim();
        if !git_action_arg_is_valid(query)
            || self
                .git_panel
                .branches
                .iter()
                .any(|branch| branch.name() == query)
        {
            return None;
        }
        Some(query.to_string())
    }

    pub fn git_query_remote_tracking_candidate(&self) -> Option<String> {
        let query = self.git_panel.query.trim();
        if !git_action_arg_is_valid(query) || !query.contains('/') {
            return None;
        }
        self.git_panel
            .branches
            .iter()
            .all(|branch| branch.name() != query)
            .then(|| query.to_string())
    }

    pub fn git_branch_highlighted(&self, branch_name: &str) -> bool {
        self.git_panel.highlighted_branch.as_deref() == Some(branch_name)
    }

    pub fn git_worktree_branch_count(&self) -> usize {
        self.git_panel
            .branches
            .iter()
            .filter(|branch| branch.worktree_path().is_some())
            .count()
    }

    pub fn set_git_branch_highlight(&mut self, branch_name: &str) -> bool {
        if self.git_branch_highlighted(branch_name) {
            return false;
        }
        self.git_panel.highlighted_branch = Some(branch_name.to_string());
        true
    }

    pub fn selected_git_branch(&self) -> Option<GitBranchReference> {
        let visible = self.visible_git_branches();
        self.git_panel
            .highlighted_branch
            .as_deref()
            .and_then(|highlighted| {
                visible
                    .iter()
                    .find(|branch| branch.name() == highlighted)
                    .cloned()
            })
            .or_else(|| visible.first().cloned())
    }

    pub fn step_git_branch_highlight(&mut self, forward: bool) {
        let visible = self.visible_git_branches();
        if visible.is_empty() {
            self.git_panel.highlighted_branch = None;
            return;
        }
        let current = self
            .git_panel
            .highlighted_branch
            .as_deref()
            .and_then(|highlighted| {
                visible
                    .iter()
                    .position(|branch| branch.name() == highlighted)
            });
        let next = match (current, forward) {
            (Some(index), true) => (index + 1).min(visible.len() - 1),
            (Some(index), false) => index.saturating_sub(1),
            (None, true) => 0,
            (None, false) => visible.len() - 1,
        };
        self.git_panel.highlighted_branch = Some(visible[next].name().to_string());
    }

    pub fn highlight_git_branch_edge(&mut self, last: bool) {
        let visible = self.visible_git_branches();
        self.git_panel.highlighted_branch = if last {
            visible.last()
        } else {
            visible.first()
        }
        .map(|branch| branch.name().to_string());
    }

    pub fn start_git_ai_commit_message(
        &mut self,
        key: GitProbeKey,
        request: TerminalGitAiCommitRequest,
        cx: &mut Context<Self>,
    ) {
        if self.git_panel.ai_commit_loading {
            return;
        }
        let generation = self.git_panel.next_ai_commit_generation();
        self.git_panel.ai_commit_loading = true;
        self.git_panel.ai_commit_error = None;
        let tx = self.git_action_tx.clone();

        match key.scope() {
            GitProbeScope::Local => {
                let cwd = key.cwd().to_string();
                self.runtime.spawn(async move {
                    let outcome = terminal_git_generate_ai_commit_message(
                        run_local_git_staged_diff(&cwd).await,
                        request.config,
                        request.provider_id,
                        request.requires_key,
                        request.key_store,
                        request.api_key_not_found,
                        request.failed_to_get_key,
                        request.max_context_chars,
                    )
                    .await;
                    let _ = tx.send(TerminalGitDelivery::AiCommitMessage {
                        generation,
                        outcome,
                    });
                });
            }
            GitProbeScope::SshNode(node_id) => {
                let resolved = self
                    .node_router
                    .resolve_connection_now(&NodeId::new(node_id.clone()));
                let handle = match resolved {
                    Ok(resolved) => resolved.handle,
                    Err(_) => {
                        self.git_panel.ai_commit_loading = false;
                        self.git_panel.ai_commit_error =
                            Some(TerminalGitAiCommitError::NodeUnavailable);
                        cx.notify();
                        return;
                    }
                };
                let command = remote_shell_staged_diff_command(key.cwd());
                self.runtime.spawn(async move {
                    let diff_outcome = match handle
                        .run_command_capture(
                            &command,
                            TERMINAL_GIT_AI_DIFF_TIMEOUT,
                            TERMINAL_GIT_AI_DIFF_REMOTE_MAX_OUTPUT,
                        )
                        .await
                    {
                        Ok(output) => parse_shell_staged_diff_output(&output.stdout),
                        Err(_) => GitStagedDiffOutcome::Error(
                            oxideterm_environment::GitProbeError::new("ssh git staged diff failed"),
                        ),
                    };
                    let outcome = terminal_git_generate_ai_commit_message(
                        diff_outcome,
                        request.config,
                        request.provider_id,
                        request.requires_key,
                        request.key_store,
                        request.api_key_not_found,
                        request.failed_to_get_key,
                        request.max_context_chars,
                    )
                    .await;
                    let _ = tx.send(TerminalGitDelivery::AiCommitMessage {
                        generation,
                        outcome,
                    });
                });
            }
        }
        cx.notify();
    }

    pub(super) fn drain_git_action_results(&mut self, cx: &mut Context<Self>) -> bool {
        let delivery_batch =
            delivery::drain_channel(&self.git_action_rx, delivery::USER_ACTION_DELIVERY_BUDGET);
        let mut changed = false;
        for delivery in delivery_batch.items {
            match delivery {
                TerminalGitDelivery::BranchList {
                    key,
                    generation,
                    outcome,
                } => {
                    changed |= self.apply_git_branch_list_result(key, generation, outcome);
                }
                TerminalGitDelivery::AiCommitMessage {
                    generation,
                    outcome,
                } => {
                    changed |= self.apply_git_ai_commit_message_result(generation, outcome);
                }
            }
        }
        if changed {
            cx.notify();
        }
        delivery_batch.outcome.backlog_remaining
    }

    fn spawn_git_branch_list(&mut self, key: GitProbeKey, generation: u64, cx: &mut Context<Self>) {
        match key.scope() {
            GitProbeScope::Local => self.spawn_local_git_branch_list(key, generation),
            GitProbeScope::SshNode(node_id) => {
                let node_id = NodeId::new(node_id.clone());
                self.spawn_remote_git_branch_list(key, generation, node_id, cx);
            }
        }
    }

    fn spawn_local_git_branch_list(&self, key: GitProbeKey, generation: u64) {
        let tx = self.git_action_tx.clone();
        let cwd = key.cwd().to_string();
        self.runtime.spawn(async move {
            let outcome = run_local_git_branch_list(&cwd).await;
            let _ = tx.send(TerminalGitDelivery::BranchList {
                key,
                generation,
                outcome,
            });
        });
    }

    fn spawn_remote_git_branch_list(
        &mut self,
        key: GitProbeKey,
        generation: u64,
        node_id: NodeId,
        cx: &mut Context<Self>,
    ) {
        let resolved = self.node_router.resolve_connection_now(&node_id);
        let handle = match resolved {
            Ok(resolved) => resolved.handle,
            Err(_) => {
                self.git_panel.loading = false;
                self.git_panel.error = Some(TerminalGitBranchError::NodeUnavailable);
                cx.notify();
                return;
            }
        };

        let tx = self.git_action_tx.clone();
        let command = remote_shell_branch_list_command(key.cwd());
        self.runtime.spawn(async move {
            let outcome = match handle
                .run_command_capture(
                    &command,
                    TERMINAL_GIT_BRANCH_LIST_TIMEOUT,
                    TERMINAL_GIT_REMOTE_MAX_OUTPUT,
                )
                .await
            {
                Ok(output) => parse_shell_branch_list_output(&output.stdout),
                Err(_) => GitBranchListOutcome::Error(oxideterm_environment::GitProbeError::new(
                    "ssh git branch list failed",
                )),
            };
            let _ = tx.send(TerminalGitDelivery::BranchList {
                key,
                generation,
                outcome,
            });
        });
    }

    fn apply_git_branch_list_result(
        &mut self,
        key: GitProbeKey,
        generation: u64,
        outcome: GitBranchListOutcome,
    ) -> bool {
        if !self.git_panel.open
            || self.git_panel.key.as_ref() != Some(&key)
            || self.git_panel.generation != generation
        {
            return false;
        }

        self.git_panel.loading = false;
        match outcome {
            GitBranchListOutcome::Ready(branches) => {
                self.git_panel.error = None;
                self.git_panel.highlighted_branch = branches
                    .iter()
                    .find(|branch| branch.current())
                    .or_else(|| branches.first())
                    .map(|branch| branch.name().to_string());
                self.git_panel.branches = branches;
            }
            GitBranchListOutcome::NotRepository => {
                self.git_panel.branches.clear();
                self.git_panel.highlighted_branch = None;
                self.git_panel.error = Some(TerminalGitBranchError::NotRepository);
            }
            GitBranchListOutcome::GitUnavailable => {
                self.git_panel.branches.clear();
                self.git_panel.highlighted_branch = None;
                self.git_panel.error = Some(TerminalGitBranchError::GitUnavailable);
            }
            GitBranchListOutcome::CwdUnavailable => {
                self.git_panel.branches.clear();
                self.git_panel.highlighted_branch = None;
                self.git_panel.error = Some(TerminalGitBranchError::CwdUnavailable);
            }
            GitBranchListOutcome::Error(error) => {
                self.git_panel.branches.clear();
                self.git_panel.highlighted_branch = None;
                self.git_panel.error =
                    Some(TerminalGitBranchError::Message(error.message().to_string()));
            }
        }
        true
    }

    fn apply_git_ai_commit_message_result(
        &mut self,
        generation: u64,
        outcome: TerminalGitAiCommitMessageOutcome,
    ) -> bool {
        if !self.git_panel.open || self.git_panel.ai_commit_generation != generation {
            return false;
        }

        self.git_panel.ai_commit_loading = false;
        match outcome {
            TerminalGitAiCommitMessageOutcome::Ready(message) => {
                let Some(subject) = terminal_git_clean_ai_commit_subject(&message) else {
                    self.git_panel.ai_commit_error = Some(TerminalGitAiCommitError::InvalidMessage);
                    return true;
                };
                // AI output remains an editable, transient draft. It is never
                // persisted or sent back to a model after this boundary.
                self.git_panel.commit_message = subject;
                self.git_panel.ai_commit_error = None;
            }
            TerminalGitAiCommitMessageOutcome::EmptyStagedDiff => {
                self.git_panel.ai_commit_error = Some(TerminalGitAiCommitError::NoStagedChanges);
            }
            TerminalGitAiCommitMessageOutcome::NotRepository => {
                self.git_panel.ai_commit_error = Some(TerminalGitAiCommitError::NotRepository);
            }
            TerminalGitAiCommitMessageOutcome::GitUnavailable => {
                self.git_panel.ai_commit_error = Some(TerminalGitAiCommitError::GitUnavailable);
            }
            TerminalGitAiCommitMessageOutcome::CwdUnavailable => {
                self.git_panel.ai_commit_error = Some(TerminalGitAiCommitError::CwdUnavailable);
            }
            TerminalGitAiCommitMessageOutcome::Error(message) => {
                self.git_panel.ai_commit_error = Some(TerminalGitAiCommitError::Message(message));
            }
        }
        true
    }

    fn ensure_git_branch_highlight(&mut self) {
        let visible = self.visible_git_branches();
        if visible
            .iter()
            .any(|branch| Some(branch.name()) == self.git_panel.highlighted_branch.as_deref())
        {
            return;
        }
        self.git_panel.highlighted_branch = visible.first().map(|branch| branch.name().to_string());
    }
}

pub(super) fn terminal_git_now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis().min(u128::from(u64::MAX)) as u64)
        .unwrap_or(0)
}
