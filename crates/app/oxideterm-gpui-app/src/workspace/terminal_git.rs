// Copyright (C) 2026 OxideTerm contributors.
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use oxideterm_ai::provider_chat_requires_key as ai_provider_chat_requires_key;
use oxideterm_environment::{
    GitActionPlan as TerminalGitActionPlan, GitBranchReference, GitProbeKey, GitProbeScope,
    GitRepositorySnapshot, expand_local_git_home, git_cwd_from_directory_snapshot,
    infer_terminal_cwd_from_text, preferred_git_cwd,
};
pub(in crate::workspace) use oxideterm_gpui_terminal_tools::terminal_git::TerminalGitPanelSection;
use oxideterm_gpui_terminal_tools::terminal_git::{
    TERMINAL_GIT_AI_DIFF_MAX_CHARS, TerminalGitAiCommitError, TerminalGitAiCommitRequest,
    TerminalGitBranchError, TerminalGitPathAction, TerminalGitRepositoryAction,
    terminal_git_path_action_label_key, terminal_git_repository_action_label_key,
};

impl WorkspaceApp {
    pub(in crate::workspace) fn active_terminal_git_snapshot(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<std::sync::Arc<GitRepositorySnapshot>> {
        let key = self.active_terminal_git_key(cx)?;
        self.terminal_tools.read(cx).git_snapshot(&key)
    }

    pub(in crate::workspace) fn open_terminal_git_branch_picker(&mut self, cx: &mut Context<Self>) {
        let Some(key) = self.active_terminal_git_key(cx) else {
            return;
        };
        let active_section = if self
            .active_terminal_git_snapshot(cx)
            .and_then(|snapshot| snapshot.status.operation())
            .is_some()
        {
            TerminalGitPanelSection::Resolve
        } else {
            TerminalGitPanelSection::Changes
        };

        self.dismiss_terminal_recording_menu();
        self.dismiss_terminal_broadcast_menu(cx);
        self.dismiss_terminal_highlight_popover();
        self.close_terminal_cwd_picker(cx);
        self.close_terminal_project_panel(cx);
        self.blur_terminal_quick_commands_input(cx);
        self.ime_marked_text = None;
        self.clear_ime_selection();

        self.terminal_tools.update(cx, |terminal, cx| {
            terminal.open_git_panel(key, active_section, cx)
        });
        cx.notify();
    }

    pub(in crate::workspace) fn close_terminal_git_branch_picker(
        &mut self,
        cx: &mut Context<Self>,
    ) -> bool {
        let was_open = self
            .terminal_tools
            .update(cx, |terminal, _cx| terminal.close_git_panel());
        if was_open {
            self.ime_marked_text = None;
            self.clear_ime_selection();
        }
        was_open
    }

    pub(in crate::workspace) fn terminal_git_query_checkout_candidate(
        &self,
        cx: &App,
    ) -> Option<String> {
        self.terminal_tools.read(cx).git_query_checkout_candidate()
    }

    pub(in crate::workspace) fn terminal_git_query_rebase_candidate(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        let current_branch = self
            .active_terminal_git_snapshot(cx)
            .map(|snapshot| snapshot.branch.display_text().to_string());
        self.terminal_tools
            .read(cx)
            .git_query_rebase_candidate(current_branch.as_deref())
    }

    pub(in crate::workspace) fn terminal_git_query_create_branch_candidate(
        &self,
        cx: &App,
    ) -> Option<String> {
        self.terminal_tools
            .read(cx)
            .git_query_create_branch_candidate()
    }

    pub(in crate::workspace) fn terminal_git_query_remote_tracking_candidate(
        &self,
        cx: &App,
    ) -> Option<String> {
        self.terminal_tools
            .read(cx)
            .git_query_remote_tracking_candidate()
    }

    pub(in crate::workspace) fn checkout_terminal_git_query(&mut self, cx: &mut Context<Self>) {
        let Some(branch_name) = self.terminal_git_query_checkout_candidate(cx) else {
            return;
        };
        let Some(plan) = TerminalGitActionPlan::checkout_name(&branch_name) else {
            return;
        };
        let failure_message =
            self.i18n_replace("terminal.git.checkout_failed", &[("branch", branch_name)]);
        self.send_terminal_git_command(plan, failure_message, cx);
    }

    pub(in crate::workspace) fn rebase_terminal_git_query(&mut self, cx: &mut Context<Self>) {
        let Some(branch_name) = self.terminal_git_query_rebase_candidate(cx) else {
            return;
        };
        let Some(plan) = TerminalGitActionPlan::rebase_onto_name(&branch_name) else {
            return;
        };
        let action_label = self.i18n.t("terminal.git.action_rebase");
        let failure_message =
            self.i18n_replace("terminal.git.command_failed", &[("action", action_label)]);
        self.send_terminal_git_command(plan, failure_message, cx);
    }

    pub(in crate::workspace) fn create_terminal_git_query_branch(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        let Some(branch_name) = self.terminal_git_query_create_branch_candidate(cx) else {
            return;
        };
        let Some(plan) = TerminalGitActionPlan::create_branch_name(&branch_name) else {
            return;
        };
        let failure_message =
            self.i18n_replace("terminal.git.checkout_failed", &[("branch", branch_name)]);
        self.send_terminal_git_command(plan, failure_message, cx);
    }

    pub(in crate::workspace) fn rename_terminal_git_query_branch(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        let Some(branch_name) = self.terminal_git_query_create_branch_candidate(cx) else {
            return;
        };
        let Some(plan) = TerminalGitActionPlan::rename_current_branch(&branch_name) else {
            return;
        };
        let action_label = self.i18n.t("terminal.git.action_branch_rename");
        let failure_message =
            self.i18n_replace("terminal.git.command_failed", &[("action", action_label)]);
        self.send_terminal_git_command(plan, failure_message, cx);
    }

    pub(in crate::workspace) fn track_terminal_git_query_remote_branch(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        let Some(branch_name) = self.terminal_git_query_remote_tracking_candidate(cx) else {
            return;
        };
        let Some(plan) = TerminalGitActionPlan::track_remote_branch(&branch_name) else {
            return;
        };
        let action_label = self.i18n.t("terminal.git.action_branch_track_remote");
        let failure_message =
            self.i18n_replace("terminal.git.command_failed", &[("action", action_label)]);
        self.send_terminal_git_command(plan, failure_message, cx);
    }

    pub(in crate::workspace) fn select_terminal_git_branch(
        &mut self,
        branch: GitBranchReference,
        cx: &mut Context<Self>,
    ) {
        let branch_name = branch.name().to_string();
        if branch_name.trim().is_empty() {
            return;
        }
        if branch.current() {
            self.close_terminal_git_branch_picker(cx);
            cx.notify();
            return;
        }

        let Some(plan) = TerminalGitActionPlan::select_branch(&branch) else {
            return;
        };
        let failure_message =
            self.i18n_replace("terminal.git.checkout_failed", &[("branch", branch_name)]);
        self.send_terminal_git_command(plan, failure_message, cx);
    }

    pub(in crate::workspace) fn run_terminal_git_repository_action(
        &mut self,
        action: TerminalGitRepositoryAction,
        cx: &mut Context<Self>,
    ) {
        let plan = TerminalGitActionPlan::repository_action(action);
        let action_label = self
            .i18n
            .t(terminal_git_repository_action_label_key(action));
        let failure_message =
            self.i18n_replace("terminal.git.command_failed", &[("action", action_label)]);
        self.send_terminal_git_command(plan, failure_message, cx);
    }

    pub(in crate::workspace) fn commit_terminal_git_message(&mut self, cx: &mut Context<Self>) {
        let message = self
            .terminal_tools
            .read(cx)
            .git_commit_message()
            .to_string();
        let Some(plan) = TerminalGitActionPlan::commit_message(&message) else {
            return;
        };
        let action_label = self.i18n.t("terminal.git.action_commit");
        let failure_message =
            self.i18n_replace("terminal.git.command_failed", &[("action", action_label)]);
        self.send_terminal_git_command(plan, failure_message, cx);
    }

    pub(in crate::workspace) fn run_terminal_git_path_action(
        &mut self,
        action: TerminalGitPathAction,
        path: String,
        cx: &mut Context<Self>,
    ) {
        let Some(plan) = TerminalGitActionPlan::path_action(action, &path) else {
            return;
        };
        let action_label = self.i18n.t(terminal_git_path_action_label_key(action));
        let failure_message =
            self.i18n_replace("terminal.git.command_failed", &[("action", action_label)]);
        self.send_terminal_git_command(plan, failure_message, cx);
    }

    pub(in crate::workspace) fn generate_terminal_git_ai_commit_message(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        if self.terminal_tools.read(cx).git_ai_commit_loading() {
            return;
        }

        let Some(key) = self.active_terminal_git_key(cx) else {
            self.terminal_tools.update(cx, |terminal, _cx| {
                terminal.set_git_ai_commit_error(TerminalGitAiCommitError::NotRepository);
            });
            cx.notify();
            return;
        };
        let config = match self.resolve_terminal_ai_inline_config() {
            Ok(config) => config,
            Err(message) => {
                self.terminal_tools.update(cx, |terminal, _cx| {
                    terminal.set_git_ai_commit_error(TerminalGitAiCommitError::Message(message));
                });
                cx.notify();
                return;
            }
        };

        let context_max_chars = self.ai_ambient_context_budget();
        let request = TerminalGitAiCommitRequest {
            provider_id: config.provider_id.clone(),
            requires_key: ai_provider_chat_requires_key(&config.provider_type),
            config,
            key_store: self.ai.state.read(cx).key_store().clone(),
            api_key_not_found: self.i18n.t("ai.model_selector.api_key_not_found"),
            failed_to_get_key: self.i18n.t("ai.model_selector.failed_to_get_api_key"),
            max_context_chars: context_max_chars.clamp(4_000, TERMINAL_GIT_AI_DIFF_MAX_CHARS),
        };
        self.terminal_tools.update(cx, |terminal, cx| {
            terminal.start_git_ai_commit_message(key, request, cx);
        });
    }

    fn send_terminal_git_command(
        &mut self,
        plan: TerminalGitActionPlan,
        failure_message: String,
        cx: &mut Context<Self>,
    ) {
        let Some(pane_id) = self.active_pane_id(cx) else {
            self.terminal_tools.update(cx, |terminal, _cx| {
                terminal.set_git_panel_error(TerminalGitBranchError::Message(failure_message));
            });
            cx.notify();
            return;
        };
        let Some(pane) = self.tab_host.read(cx).panes().get(&pane_id).cloned() else {
            self.terminal_tools.update(cx, |terminal, _cx| {
                terminal.set_git_panel_error(TerminalGitBranchError::Message(failure_message));
            });
            cx.notify();
            return;
        };
        // Git actions are sent through the active terminal so the user sees
        // Git's own output, conflict prompts, and any recovery instructions.
        pane.update(cx, |pane, cx| {
            pane.send_command_line(plan.command(), cx);
            if let Some(cwd) = plan.cwd_after_command() {
                pane.set_current_working_directory_from_terminal_action(cwd.to_string(), cx);
            }
        });
        self.close_terminal_git_branch_picker(cx);
        cx.notify();
    }

    pub(in crate::workspace) fn handle_terminal_git_branch_picker_key(
        &mut self,
        event: &KeyDownEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        let terminal = self.terminal_tools.read(cx);
        if !terminal.command_panel_input_focused || !terminal.git_panel_open() {
            return false;
        }
        let key = event.keystroke.key.as_str();
        let modifiers = event.keystroke.modifiers;
        if modifiers.platform || modifiers.control || modifiers.alt {
            return false;
        }

        match key {
            "escape" => {
                self.close_terminal_git_branch_picker(cx);
                cx.notify();
                true
            }
            "up" | "arrowup" => {
                if self.terminal_tools.read(cx).git_panel_active_section()
                    != TerminalGitPanelSection::Branches
                {
                    return false;
                }
                self.terminal_tools.update(cx, |terminal, _cx| {
                    terminal.step_git_branch_highlight(false)
                });
                cx.notify();
                true
            }
            "down" | "arrowdown" => {
                if self.terminal_tools.read(cx).git_panel_active_section()
                    != TerminalGitPanelSection::Branches
                {
                    return false;
                }
                self.terminal_tools
                    .update(cx, |terminal, _cx| terminal.step_git_branch_highlight(true));
                cx.notify();
                true
            }
            "home" => {
                if self.terminal_tools.read(cx).git_panel_active_section()
                    != TerminalGitPanelSection::Branches
                {
                    return false;
                }
                self.terminal_tools.update(cx, |terminal, _cx| {
                    terminal.highlight_git_branch_edge(false)
                });
                cx.notify();
                true
            }
            "end" => {
                if self.terminal_tools.read(cx).git_panel_active_section()
                    != TerminalGitPanelSection::Branches
                {
                    return false;
                }
                self.terminal_tools
                    .update(cx, |terminal, _cx| terminal.highlight_git_branch_edge(true));
                cx.notify();
                true
            }
            "enter" => {
                let active_section = self.terminal_tools.read(cx).git_panel_active_section();
                match active_section {
                    TerminalGitPanelSection::Branches => {
                        let branch = self.terminal_tools.read(cx).selected_git_branch();
                        if let Some(branch) = branch {
                            self.select_terminal_git_branch(branch, cx);
                        }
                    }
                    TerminalGitPanelSection::Changes => {
                        let can_commit = self.terminal_tools.read(cx).git_commit_message_ready()
                            && self
                                .active_terminal_git_snapshot(cx)
                                .is_some_and(|snapshot| snapshot.status.staged() > 0);
                        if can_commit {
                            self.commit_terminal_git_message(cx);
                        }
                    }
                    _ => {}
                }
                // Enter belongs to the open Git panel and must never reach the
                // terminal pane behind it, even when the commit is disabled.
                true
            }
            _ => false,
        }
    }

    pub(in crate::workspace) fn active_terminal_git_key(&self, cx: &App) -> Option<GitProbeKey> {
        let command_bar_settings = &self.settings_store.settings().terminal.command_bar;
        if !command_bar_settings.enabled || !command_bar_settings.git_status {
            return None;
        }

        let tab = self.active_tab(cx)?;
        let pane_id = tab.active_pane_id?;
        let scope = match self.terminal_kind_for_pane(pane_id, cx)? {
            oxideterm_terminal::TerminalSessionKind::LocalPty => GitProbeScope::Local,
            oxideterm_terminal::TerminalSessionKind::SshPty => {
                let session_id = self.active_terminal_session_id(cx)?;
                let node_id = self
                    .workspace_runtime
                    .read(cx)
                    .ssh_terminal_node_id(session_id)?;
                GitProbeScope::ssh_node(node_id.0)
            }
            _ => return None,
        };
        let cwd = self.active_terminal_git_cwd(pane_id, &scope, cx)?;

        GitProbeKey::new(scope, cwd)
    }

    fn active_terminal_git_cwd(
        &self,
        pane_id: PaneId,
        scope: &GitProbeScope,
        cx: &App,
    ) -> Option<String> {
        let snapshot_cwd = self
            .active_terminal_cwd_snapshot(cx)
            .and_then(|snapshot| git_cwd_from_directory_snapshot(scope, &snapshot));
        let tab_host = self.tab_host.read(cx);
        let pane = tab_host.panes().get(&pane_id)?;
        let pane = pane.read(cx);
        let visible_cwd = matches!(scope, GitProbeScope::Local)
            .then(|| infer_terminal_cwd_from_text(&pane.visible_text_snapshot()))
            .flatten();
        let cwd = preferred_git_cwd(scope, snapshot_cwd, visible_cwd)?;
        Some(match scope {
            GitProbeScope::Local => expand_local_git_home(&cwd),
            GitProbeScope::SshNode(_) => cwd,
        })
    }
}
