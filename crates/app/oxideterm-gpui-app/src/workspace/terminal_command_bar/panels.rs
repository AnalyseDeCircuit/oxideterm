// Copyright (C) 2026 OxideTerm contributors.
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use oxideterm_gpui_terminal_tools::view::{
    PanelAction, PanelButton, PanelHost, PanelInput, PanelKind, ToolPanel,
};

impl PanelHost for ToolWindow {
    fn dispatch(&self, action: PanelAction, window: &mut Window, cx: &mut App) {
        let _ = self.0.update(cx, |this, cx| match action {
            PanelAction::Repository(target) => this.run_terminal_git_repository_action(target, cx),
            PanelAction::Path(target, value) => {
                this.run_terminal_git_path_action(target, value, cx)
            }
            PanelAction::Commit => this.commit_terminal_git_message(cx),
            PanelAction::Suggest => this.generate_terminal_git_ai_commit_message(cx),
            PanelAction::Branch(target) => this.select_terminal_git_branch(target, cx),
            PanelAction::Checkout => this.checkout_terminal_git_query(cx),
            PanelAction::Rebase => this.rebase_terminal_git_query(cx),
            PanelAction::Create => this.create_terminal_git_query_branch(cx),
            PanelAction::Rename => this.rename_terminal_git_query_branch(cx),
            PanelAction::Track => this.track_terminal_git_query_remote_branch(cx),
            PanelAction::Copy(target) => this.copy_terminal_cwd_path(target, cx),
            PanelAction::OpenLocal(target) => {
                this.open_terminal_cwd_path_in_file_manager(target, window, cx)
            }
            PanelAction::OpenSftp(target, value) => {
                this.open_terminal_cwd_path_in_sftp(target, value, window, cx)
            }
            PanelAction::OpenIde(target, value) => {
                this.open_terminal_cwd_path_in_ide(target, value, window, cx)
            }
            PanelAction::InsertPath(target) => this.insert_terminal_cwd_file_path(target, cx),
            PanelAction::Switch(target, value) => {
                this.select_terminal_cwd_path(target, value, window, cx)
            }
            PanelAction::Run(target) => this.run_terminal_project_task(target, cx),
            PanelAction::InsertTask(target) => {
                this.insert_terminal_project_task(target, window, cx)
            }
        });
    }
    fn input(&self, input: PanelInput, cx: &mut App) -> AnyElement {
        self.0
            .update(cx, |this, cx| this.command_panel_input(input, cx))
            .unwrap_or_else(|_| div().into_any_element())
    }
    fn button(&self, button: PanelButton, cx: &App) -> AnyElement {
        let Some(workspace) = self.0.upgrade() else {
            return div().into_any_element();
        };
        workspace.read(cx).workspace_tooltip_icon_button(
            button.icon,
            button.size,
            button.color,
            button.options,
            button.label,
            button.id,
            true,
            button.listener,
            workspace.clone(),
        )
    }
    fn hint(&self, id: &str, content: Option<(String, f32, f32)>, cx: &mut App) {
        let _ = self.0.update(cx, |this, cx| {
            if let Some((label, x, y)) = content {
                this.queue_workspace_tooltip(id.to_string(), label, x, y, cx);
            } else {
                this.clear_workspace_tooltip(id, cx);
            }
        });
    }
}

impl WorkspaceApp {
    pub(super) fn tool_panel(&self, kind: PanelKind, cx: &mut Context<Self>) -> ToolPanel {
        let anchor = match kind {
            PanelKind::Directory => SelectAnchorId::TerminalCwdMenu,
            PanelKind::Git => SelectAnchorId::TerminalGitBranchMenu,
            PanelKind::Project => SelectAnchorId::TerminalProjectMenu,
        };
        let remote = if matches!(kind, PanelKind::Directory) {
            match self.terminal_tools.read(cx).cwd_snapshot_scope() {
                Some(CurrentDirectoryScope::SshNode(id)) => Some(NodeId::new(id)),
                _ => None,
            }
        } else {
            None
        };
        ToolPanel {
            kind,
            terminal: self.terminal_tools.clone(),
            tokens: self.tokens,
            i18n: self.i18n.clone(),
            mono_font: settings_mono_font_family(self.settings_store.settings()),
            git_key: (!matches!(kind, PanelKind::Directory))
                .then(|| self.active_terminal_git_key(cx))
                .flatten(),
            project_key: matches!(kind, PanelKind::Project)
                .then(|| self.active_terminal_project_key(cx))
                .flatten(),
            current_path: matches!(kind, PanelKind::Directory)
                .then(|| self.active_terminal_cwd_snapshot(cx))
                .flatten()
                .map(|s| s.path().to_string()),
            allow_sftp: remote.as_ref().is_some_and(|id| self.node_allows_sftp(id)),
            allow_ide: remote.as_ref().is_some_and(|id| self.node_allows_ide(id)),
            anchor: self.select_anchors.get(&anchor).map(|a| a.bounds),
            bar: self
                .select_anchors
                .get(&SelectAnchorId::TerminalCommandBar)
                .map(|a| a.bounds),
            host: Box::new(ToolWindow(cx.weak_entity())),
        }
    }
    fn command_panel_input(&self, input: PanelInput, cx: &mut Context<Self>) -> AnyElement {
        let terminal = self.terminal_tools.read(cx);
        let (target, value, placeholder, active) = match input {
            PanelInput::Branch => (
                WorkspaceImeTarget::TerminalGitBranchSearch,
                terminal.git_panel_query(),
                self.i18n.t("terminal.git.search_branches"),
                terminal.git_panel_open(),
            ),
            PanelInput::Commit => (
                WorkspaceImeTarget::TerminalGitCommitMessage,
                terminal.git_commit_message(),
                self.i18n.t("terminal.git.commit_message_placeholder"),
                terminal.git_panel_open()
                    && terminal.git_panel_active_section() == TerminalGitPanelSection::Changes,
            ),
            PanelInput::Directory => (
                WorkspaceImeTarget::TerminalCwdSearch,
                terminal.cwd_query(),
                self.i18n.t("terminal.cwd.search_directories"),
                terminal.cwd_picker_open(),
            ),
            PanelInput::Project => (
                WorkspaceImeTarget::TerminalProjectSearch,
                terminal.project_query(),
                self.i18n.t("terminal.project.search_tasks"),
                terminal.project_panel_open(),
            ),
        };
        let focused = terminal.command_panel_input_focused && active;
        let selected_range = self.ime_selected_range_for_target(target, cx);
        let marked_text = self.marked_text_for_target(target, cx);
        self.text_input_with_workspace_ime(
            target,
            self.workspace_text_input(
                target,
                TextInputView {
                    value,
                    placeholder,
                    focused,
                    caret_visible: self.input_caret.visible(),
                    secret: false,
                    selected_all: false,
                    selected_range,
                    marked_text,
                },
            )
            .h(px(28.0))
            .when(matches!(input, PanelInput::Commit), |field| field.flex_1()),
            Self::focus_command_panel_input,
            cx,
        )
        .into_any_element()
    }
}
