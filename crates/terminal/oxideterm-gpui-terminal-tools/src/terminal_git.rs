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
pub(super) const TERMINAL_GIT_REMOTE_MAX_OUTPUT: usize = 2 * 1024 * 1024;
const TERMINAL_GIT_AI_DIFF_REMOTE_MAX_OUTPUT: usize = 1024 * 1024;
use crate::model::PanelJob;
use std::sync::Arc;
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
    branches: Vec<(Arc<GitBranchReference>, String)>,
    names: std::collections::HashSet<String>,
    visible: Arc<[Arc<GitBranchReference>]>,
    highlighted: Option<usize>,
    worktrees: usize,
    requested: bool,
    branch_job: Option<PanelJob>,
    ai_job: Option<PanelJob>,
    scroll: Option<gpui::ListState>,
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

    fn cancel_ai(&mut self) {
        self.ai_job = None;
        self.next_ai_commit_generation();
        self.ai_commit_loading = false;
        self.ai_commit_error = None;
    }
    fn filter(&mut self, prefer_current: bool) {
        let query = self.query.trim().to_ascii_lowercase();
        self.visible = self
            .branches
            .iter()
            .filter(|(_, name)| name.contains(&query))
            .map(|(b, _)| b.clone())
            .collect();
        self.highlighted = prefer_current
            .then(|| self.visible.iter().position(|b| b.current()))
            .flatten()
            .or_else(|| (!self.visible.is_empty()).then_some(0));
        self.scroll = Some(crate::view::panel_list_state(self.visible.len()));
        self.reveal();
    }
    fn reveal(&self) {
        if let (Some(state), Some(i)) = (&self.scroll, self.highlighted) {
            state.scroll_to_reveal_item(i);
        }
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

    pub fn set_git_panel_active_section(
        &mut self,
        section: TerminalGitPanelSection,
        cx: &mut Context<Self>,
    ) {
        self.git_panel.active_section = section;
        if matches!(
            section,
            TerminalGitPanelSection::Branches | TerminalGitPanelSection::More
        ) && !self.git_panel.requested
            && let Some(key) = self.git_panel.key.clone()
        {
            self.git_panel.requested = true;
            self.git_panel.loading = true;
            self.spawn_git_branch_list(key, self.git_panel.generation, cx);
        }
    }
    pub(crate) fn git_list_state(&self) -> gpui::ListState {
        self.git_panel.scroll.clone().expect("loaded branch list")
    }
    pub(super) fn panel_matches(&self, key: Option<&GitProbeKey>) -> bool {
        self.git_panel.key.as_ref() == key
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
        self.git_panel.close();
        self.git_panel.next_generation();
        self.command_panel_input_focused = true;
        self.git_panel.open = true;
        self.git_panel.key = Some(key);
        self.set_git_panel_active_section(active_section, cx);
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
        self.git_panel.filter(false);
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
        self.git_panel.cancel_ai();
        true
    }

    pub fn visible_git_branches(&self) -> Arc<[Arc<GitBranchReference>]> {
        self.git_panel.visible.clone()
    }

    pub fn git_query_checkout_candidate(&self) -> Option<String> {
        let query = self.git_panel.query.trim();
        if !git_action_arg_is_valid(query) || self.git_panel.names.contains(query) {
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
        self.git_query_checkout_candidate()
    }

    pub fn git_query_remote_tracking_candidate(&self) -> Option<String> {
        let query = self.git_panel.query.trim();
        if !git_action_arg_is_valid(query) || !query.contains('/') {
            return None;
        }
        (!self.git_panel.names.contains(query)).then(|| query.to_owned())
    }
    pub fn git_branch_highlighted(&self, name: &str) -> bool {
        self.git_panel
            .highlighted
            .and_then(|i| self.git_panel.visible.get(i))
            .is_some_and(|b| b.name() == name)
    }
    pub fn git_worktree_branch_count(&self) -> usize {
        self.git_panel.worktrees
    }
    pub fn set_git_branch_highlight(&mut self, index: usize) -> bool {
        if self.git_panel.highlighted == Some(index) || index >= self.git_panel.visible.len() {
            return false;
        }
        self.git_panel.highlighted = Some(index);
        true
    }
    pub fn selected_git_branch(&self) -> Option<GitBranchReference> {
        self.git_panel
            .visible
            .get(self.git_panel.highlighted.unwrap_or(0))
            .map(|b| b.as_ref().clone())
    }
    pub fn step_git_branch_highlight(&mut self, forward: bool) {
        let Some(last) = self.git_panel.visible.len().checked_sub(1) else {
            return;
        };
        self.git_panel.highlighted = Some(match (self.git_panel.highlighted, forward) {
            (Some(i), true) => (i + 1).min(last),
            (Some(i), false) => i.saturating_sub(1),
            (None, true) => 0,
            (None, false) => last,
        });
        self.git_panel.reveal();
    }
    pub fn highlight_git_branch_edge(&mut self, last: bool) {
        self.git_panel.highlighted = self
            .git_panel
            .visible
            .len()
            .checked_sub(1)
            .map(|i| if last { i } else { 0 });
        self.git_panel.reveal();
    }

    pub fn start_git_ai_commit_message(
        &mut self,
        key: GitProbeKey,
        request: TerminalGitAiCommitRequest,
        cx: &mut Context<Self>,
    ) {
        if self.git_panel.ai_commit_loading || !self.panel_matches(Some(&key)) {
            return;
        }
        let generation = self.git_panel.next_ai_commit_generation();
        self.git_panel.ai_commit_loading = true;
        self.git_panel.ai_commit_error = None;
        let tx = self.git_action_tx.clone();

        match key.scope() {
            GitProbeScope::Local => {
                let cwd = key.cwd().to_string();
                let job = self.runtime.spawn(async move {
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
                self.git_panel.ai_job = Some(PanelJob(job.abort_handle()));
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
                let job = self.runtime.spawn(async move {
                    let diff_outcome = match handle
                        .run_command_capture(
                            &command,
                            TERMINAL_GIT_AI_DIFF_TIMEOUT,
                            TERMINAL_GIT_AI_DIFF_REMOTE_MAX_OUTPUT,
                        )
                        .await
                    {
                        Ok(output)
                            if !output.truncated
                                && output.exit_code == Some(0)
                                && output.stdout.ends_with('\0') =>
                        {
                            parse_shell_staged_diff_output(&output.stdout)
                        }
                        _ => GitStagedDiffOutcome::Error(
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
                self.git_panel.ai_job = Some(PanelJob(job.abort_handle()));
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

    fn spawn_local_git_branch_list(&mut self, key: GitProbeKey, generation: u64) {
        let tx = self.git_action_tx.clone();
        let cwd = key.cwd().to_string();
        let job = self.runtime.spawn(async move {
            let outcome = run_local_git_branch_list(&cwd).await;
            let _ = tx.send(TerminalGitDelivery::BranchList {
                key,
                generation,
                outcome,
            });
        });
        self.git_panel.branch_job = Some(PanelJob(job.abort_handle()));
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
        let job = self.runtime.spawn(async move {
            let outcome = match handle
                .run_command_capture(
                    &command,
                    TERMINAL_GIT_BRANCH_LIST_TIMEOUT,
                    TERMINAL_GIT_REMOTE_MAX_OUTPUT,
                )
                .await
            {
                Ok(output)
                    if !output.truncated
                        && output.exit_code == Some(0)
                        && output.stdout.ends_with('\0') =>
                {
                    parse_shell_branch_list_output(&output.stdout)
                }
                _ => GitBranchListOutcome::Error(oxideterm_environment::GitProbeError::new(
                    "ssh git branch list failed",
                )),
            };
            let _ = tx.send(TerminalGitDelivery::BranchList {
                key,
                generation,
                outcome,
            });
        });
        self.git_panel.branch_job = Some(PanelJob(job.abort_handle()));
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

        self.git_panel.branch_job = None;
        self.git_panel.loading = false;
        match outcome {
            GitBranchListOutcome::Ready(branches) => {
                self.git_panel.error = None;
                self.git_panel.worktrees = branches
                    .iter()
                    .filter(|b| b.worktree_path().is_some())
                    .count();
                self.git_panel.names = branches.iter().map(|b| b.name().to_owned()).collect();
                self.git_panel.branches = branches
                    .into_iter()
                    .map(|b| {
                        let name = b.name().to_ascii_lowercase();
                        (Arc::new(b), name)
                    })
                    .collect();
                self.git_panel.filter(true);
            }
            GitBranchListOutcome::NotRepository => {
                self.git_panel.branches.clear();
                self.git_panel.highlighted = None;
                self.git_panel.error = Some(TerminalGitBranchError::NotRepository);
            }
            GitBranchListOutcome::GitUnavailable => {
                self.git_panel.branches.clear();
                self.git_panel.highlighted = None;
                self.git_panel.error = Some(TerminalGitBranchError::GitUnavailable);
            }
            GitBranchListOutcome::CwdUnavailable => {
                self.git_panel.branches.clear();
                self.git_panel.highlighted = None;
                self.git_panel.error = Some(TerminalGitBranchError::CwdUnavailable);
            }
            GitBranchListOutcome::Error(error) => {
                self.git_panel.branches.clear();
                self.git_panel.highlighted = None;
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

        self.git_panel.ai_job = None;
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
            TerminalGitAiCommitMessageOutcome::InvalidMessage => {
                self.git_panel.ai_commit_error = Some(TerminalGitAiCommitError::InvalidMessage);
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
}

#[cfg(test)]
#[gpui::test]
fn edited_subject_survives_late_generation_and_changes_open_without_listing_branches(
    cx: &mut gpui::TestAppContext,
) {
    let tools = crate::model::tests::new_terminal_entity(cx);
    tools.update(cx, |model, cx| {
        let key = GitProbeKey::new(GitProbeScope::ssh_node("offline"), "/work").unwrap();
        model.open_git_panel(key, TerminalGitPanelSection::Changes, cx);
        assert_eq!(model.git_panel_error(), None);
        let generation = model.git_panel.next_ai_commit_generation();
        model.git_panel.ai_commit_loading = true;
        model.replace_git_commit_message(None, "my draft");
        model.apply_git_ai_commit_message_result(
            generation,
            TerminalGitAiCommitMessageOutcome::Ready("stale".into()),
        );
        assert_eq!(model.git_commit_message(), "my draft");
        assert!(!model.git_ai_commit_loading());
        model.set_git_panel_active_section(TerminalGitPanelSection::Branches, cx);
        assert_eq!(
            model.git_panel_error(),
            Some(&TerminalGitBranchError::NodeUnavailable)
        );
    });
}

pub(super) fn terminal_git_now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis().min(u128::from(u64::MAX)) as u64)
        .unwrap_or(0)
}
