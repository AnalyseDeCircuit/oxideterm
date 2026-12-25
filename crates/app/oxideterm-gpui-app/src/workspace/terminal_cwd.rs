// Copyright (C) 2026 OxideTerm contributors.
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use oxideterm_environment::{
    CurrentDirectoryScope, CurrentDirectorySnapshot, current_directory_cd_command,
    current_directory_parent, current_directory_report_command,
    current_directory_shell_path_argument,
};
pub(in crate::workspace) use oxideterm_gpui_terminal_tools::terminal_cwd::terminal_cwd_snapshot_from_pane;
use oxideterm_gpui_terminal_tools::terminal_cwd::{TerminalCwdError, TerminalCwdVisibleEntryKind};
impl WorkspaceApp {
    pub(in crate::workspace) fn terminal_current_directory_awareness_enabled(&self) -> bool {
        self.settings_store
            .settings()
            .terminal
            .command_bar
            .current_directory_awareness
    }

    pub(in crate::workspace) fn active_terminal_cwd_snapshot(
        &self,
        cx: &App,
    ) -> Option<CurrentDirectorySnapshot> {
        let (scope, pane_id) = self.active_terminal_cwd_scope_and_pane(cx)?;
        self.terminal_cwd_snapshot_for_pane(scope, pane_id, cx)
    }

    pub(in crate::workspace) fn active_terminal_cwd_host(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        let (_, pane_id) = self.active_terminal_cwd_scope_and_pane(cx)?;
        self.tab_host
            .read(cx)
            .panes()
            .get(&pane_id)?
            .read(cx)
            .current_working_directory_host()
    }

    pub(in crate::workspace) fn active_terminal_cwd_is_pending(
        &self,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some((_, pane_id)) = self.active_terminal_cwd_scope_and_pane(cx) else {
            return false;
        };
        self.tab_host
            .read(cx)
            .panes()
            .get(&pane_id)
            .is_some_and(|pane| pane.read(cx).current_working_directory_is_pending())
    }

    pub(in crate::workspace) fn active_local_terminal_cwd_path(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        if !self.terminal_current_directory_awareness_enabled() {
            return None;
        }
        let (scope, pane_id) = self.active_terminal_cwd_scope_and_pane(cx)?;
        if !matches!(&scope, CurrentDirectoryScope::Local) {
            return None;
        }
        self.terminal_cwd_snapshot_for_pane(scope, pane_id, cx)
            .map(|snapshot| snapshot.path().to_string())
    }

    pub(in crate::workspace) fn pane_default_project_directory(
        &self,
        pane_id: PaneId,
        cx: &App,
    ) -> Option<String> {
        use super::standalone_connections::{
            StandaloneConnectionLaunch as Launch, StandaloneConnectionSurface,
        };
        let session_id = self.session_id_for_pane(pane_id, cx)?;
        if let Some(node_id) = self
            .workspace_runtime
            .read(cx)
            .ssh_terminal_node_id(session_id)
        {
            return self.ssh_node_default_project_directory(&node_id);
        }
        let record = self
            .standalone_connections
            .records()
            .iter()
            .find(|record| {
                record.surface == Some(StandaloneConnectionSurface::Terminal(session_id))
            })?;
        match &record.launch {
            Launch::SavedMosh { profile_id } => self
                .connection_store
                .get_mosh_profile(profile_id)?
                .default_project_directory
                .clone(),
            Launch::SavedEt { profile_id } => self
                .connection_store
                .get_et_profile(profile_id)?
                .default_project_directory
                .clone(),
            Launch::RestoredMosh { profile } => profile.default_project_directory.clone(),
            Launch::RestoredEt { profile } => profile.default_project_directory.clone(),
            Launch::MoshPreflight { options, .. } => options.default_project_directory.clone(),
            Launch::EtPreflight { options, .. } => options.default_project_directory.clone(),
            _ => None,
        }
    }

    pub(in crate::workspace) fn active_ssh_terminal_cwd_path_for_node(
        &self,
        node_id: &NodeId,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        if !self.terminal_current_directory_awareness_enabled() {
            return None;
        }
        let (scope, pane_id) = self.active_terminal_cwd_scope_and_pane(cx)?;
        match &scope {
            CurrentDirectoryScope::SshNode(active_node_id) if active_node_id == &node_id.0 => {}
            _ => return None,
        }
        self.terminal_cwd_snapshot_for_pane(scope, pane_id, cx)
            .map(|snapshot| snapshot.path().to_string())
    }

    pub(in crate::workspace) fn active_terminal_cwd_scope_and_pane(
        &self,
        cx: &App,
    ) -> Option<(CurrentDirectoryScope, PaneId)> {
        let tab = self.active_tab(cx)?;
        let pane_id = tab.active_pane_id?;
        let scope = match self.terminal_kind_for_pane(pane_id, cx)? {
            oxideterm_terminal::TerminalSessionKind::LocalPty => {
                let session = tab.root_pane.as_ref()?.session_id_for_pane(pane_id)?;
                if self
                    .tab_host
                    .read(cx)
                    .local_sessions
                    .get(&session)
                    .is_some_and(|instance| instance.discovery.is_some())
                {
                    // The helper's process cwd belongs to the host, not the discovered target.
                    return None;
                }
                CurrentDirectoryScope::Local
            }
            oxideterm_terminal::TerminalSessionKind::SshPty => {
                let session_id = self.active_terminal_session_id(cx)?;
                let node_id = self
                    .workspace_runtime
                    .read(cx)
                    .ssh_terminal_node_id(session_id)?;
                CurrentDirectoryScope::ssh_node(node_id.0)
            }
            _ => return None,
        };
        Some((scope, pane_id))
    }

    pub(in crate::workspace) fn terminal_cwd_snapshot_for_pane(
        &self,
        scope: CurrentDirectoryScope,
        pane_id: PaneId,
        cx: &App,
    ) -> Option<CurrentDirectorySnapshot> {
        let tab_host = self.tab_host.read(cx);
        let pane = tab_host.panes().get(&pane_id)?.read(cx);
        terminal_cwd_snapshot_from_pane(scope, pane)
    }

    pub(in crate::workspace) fn open_terminal_cwd_picker(&mut self, cx: &mut Context<Self>) {
        if !self.terminal_current_directory_awareness_enabled() {
            return;
        }
        self.prepare_terminal_cwd_picker(cx);

        if let Some(snapshot) = self.active_terminal_cwd_snapshot(cx) {
            self.terminal_tools.update(cx, |terminal, cx| {
                terminal.open_cwd_picker_for_snapshot(snapshot, cx);
            });
            return;
        };

        let Some((scope, pane_id)) = self.active_terminal_cwd_scope_and_pane(cx) else {
            return;
        };
        let Some(pane) = self.tab_host.read(cx).panes().get(&pane_id).cloned() else {
            return;
        };
        let remote_scope = matches!(&scope, CurrentDirectoryScope::SshNode(_));
        let generation = self
            .terminal_tools
            .update(cx, |terminal, _cx| terminal.begin_cwd_probe(scope));

        if remote_scope {
            // SSH fallback probes used to write a hidden-looking command into the
            // interactive PTY, but remote shells can echo it visibly. Until the
            // prompt-owned hook is installed, unknown remote cwd must degrade
            // instead of mutating the user's terminal input stream.
            self.terminal_tools.update(cx, |terminal, _cx| {
                terminal.finish_cwd_probe_unavailable(generation);
            });
            cx.notify();
            return;
        }

        let command = current_directory_report_command();
        if pane.update(cx, |pane, cx| {
            pane.send_internal_control_command_line(command, cx)
        }) {
            self.terminal_tools.update(cx, |terminal, cx| {
                // Subscribe to the pane's CWD change event with one bounded timeout
                // so idle probes never wake on a 40ms timer loop.
                terminal.begin_cwd_report_wait(generation, &pane, cx);
            });
        } else {
            self.terminal_tools.update(cx, |terminal, _cx| {
                terminal.finish_cwd_probe_unavailable(generation);
            });
        }
        cx.notify();
    }

    fn prepare_terminal_cwd_picker(&mut self, cx: &mut Context<Self>) {
        self.focus_command_panel_input(cx);
        self.blur_terminal_quick_commands_input(cx);
        self.dismiss_terminal_recording_menu();
        self.dismiss_terminal_broadcast_menu(cx);
        self.dismiss_terminal_highlight_popover();
        self.close_terminal_git_branch_picker(cx);
        self.close_terminal_project_panel(cx);
        self.ime_marked_text = None;
        self.clear_ime_selection();
        cx.notify();
    }

    pub(in crate::workspace) fn close_terminal_cwd_picker(
        &mut self,
        cx: &mut Context<Self>,
    ) -> bool {
        let was_open = self
            .terminal_tools
            .update(cx, |terminal, _cx| terminal.close_cwd_picker());
        if was_open {
            self.ime_marked_text = None;
            self.clear_ime_selection();
        }
        was_open
    }

    pub(in crate::workspace) fn copy_terminal_cwd_path(
        &mut self,
        path: String,
        cx: &mut Context<Self>,
    ) {
        cx.write_to_clipboard(ClipboardItem::new_string(path));
    }

    pub(in crate::workspace) fn open_terminal_cwd_path_in_file_manager(
        &mut self,
        path: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_terminal_cwd_picker(cx);
        self.open_file_manager_tab_at_path(path, window, cx);
    }

    pub(in crate::workspace) fn open_terminal_cwd_path_in_sftp(
        &mut self,
        node_id: NodeId,
        path: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_terminal_cwd_picker(cx);
        self.open_sftp_tab_at_remote_path(node_id, path, window, cx);
    }

    pub(in crate::workspace) fn open_terminal_cwd_path_in_ide(
        &mut self,
        node_id: NodeId,
        path: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_terminal_cwd_picker(cx);
        self.open_ide_folder_picker_tab_at_path(node_id, path, window, cx);
    }

    pub(in crate::workspace) fn select_terminal_cwd_path(
        &mut self,
        path: String,
        verified_directory: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(command) = current_directory_cd_command(&path) else {
            return;
        };
        let Some(pane_id) = self.active_pane_id(cx) else {
            self.terminal_tools.update(cx, |terminal, _cx| {
                terminal.set_cwd_error(TerminalCwdError::Unavailable);
            });
            cx.notify();
            return;
        };
        let Some(pane) = self.tab_host.read(cx).panes().get(&pane_id).cloned() else {
            self.terminal_tools.update(cx, |terminal, _cx| {
                terminal.set_cwd_error(TerminalCwdError::Unavailable);
            });
            cx.notify();
            return;
        };
        if !pane.read(cx).can_switch_working_directory_from_chrome() {
            self.terminal_tools.update(cx, |terminal, _cx| {
                terminal.set_cwd_error(TerminalCwdError::Unavailable);
            });
            cx.notify();
            return;
        }

        // Directory changes must be visible shell actions on the active pane;
        // background probes never mutate cwd on a reused SSH node.
        pane.update(cx, |pane, cx| {
            pane.send_command_line(&command, cx);
            if verified_directory {
                // Listed directories were resolved in the active pane scope, so
                // the chrome can follow the visible `cd` while the command mark
                // still gets the final say on success or rollback.
                pane.set_pending_current_working_directory_from_terminal_action(
                    path.clone(),
                    command.clone(),
                    cx,
                );
            }
        });
        self.close_terminal_cwd_picker(cx);
        self.focus_active_pane(window, cx);
        cx.notify();
    }

    pub(in crate::workspace) fn insert_terminal_cwd_file_path(
        &mut self,
        path: String,
        cx: &mut Context<Self>,
    ) {
        let Some(argument) = current_directory_shell_path_argument(&path) else {
            return;
        };

        // File rows compose the active sender draft without running shell input
        // or changing the current directory.
        self.append_terminal_command_sender_text(&argument, true, cx);
        self.close_terminal_cwd_picker(cx);
        cx.notify();
    }

    pub(in crate::workspace) fn handle_terminal_cwd_picker_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let terminal = self.terminal_tools.read(cx);
        if !terminal.command_panel_input_focused || !terminal.cwd_picker_open() {
            return false;
        }
        let key = event.keystroke.key.as_str();
        let modifiers = event.keystroke.modifiers;
        if modifiers.platform || modifiers.control || modifiers.alt {
            return false;
        }

        match key {
            "escape" => {
                self.close_terminal_cwd_picker(cx);
                cx.notify();
                true
            }
            "up" | "arrowup" => {
                self.terminal_tools
                    .update(cx, |terminal, _cx| terminal.step_cwd_highlight(false));
                cx.notify();
                true
            }
            "down" | "arrowdown" => {
                self.terminal_tools
                    .update(cx, |terminal, _cx| terminal.step_cwd_highlight(true));
                cx.notify();
                true
            }
            "home" => {
                self.terminal_tools
                    .update(cx, |terminal, _cx| terminal.highlight_cwd_edge(false));
                cx.notify();
                true
            }
            "end" => {
                self.terminal_tools
                    .update(cx, |terminal, _cx| terminal.highlight_cwd_edge(true));
                cx.notify();
                true
            }
            "right" | "arrowright" if self.terminal_tools.read(cx).cwd_query().is_empty() => {
                if let Some(entry) = self.terminal_tools.read(cx).selected_cwd_entry()
                    && matches!(
                        entry.kind,
                        TerminalCwdVisibleEntryKind::Parent
                            | TerminalCwdVisibleEntryKind::Directory
                    )
                {
                    self.terminal_tools.update(cx, |terminal, cx| {
                        terminal.enter_cwd_directory(entry.path, cx);
                    });
                    cx.notify();
                    return true;
                }
                false
            }
            "left" | "arrowleft" | "backspace"
                if self.terminal_tools.read(cx).cwd_query().is_empty() =>
            {
                let parent = self
                    .terminal_tools
                    .read(cx)
                    .cwd_browse_path()
                    .and_then(current_directory_parent);
                if let Some(parent) = parent {
                    self.terminal_tools.update(cx, |terminal, cx| {
                        terminal.enter_cwd_directory(parent, cx);
                    });
                    cx.notify();
                    return true;
                }
                false
            }
            "enter" => {
                let selected = self.terminal_tools.read(cx).selected_cwd_entry();
                if let Some(entry) = selected {
                    match entry.kind {
                        TerminalCwdVisibleEntryKind::File => {
                            self.insert_terminal_cwd_file_path(entry.path, cx);
                        }
                        _ => self.select_terminal_cwd_path(
                            entry.path,
                            terminal_cwd_entry_confirms_directory(entry.kind),
                            window,
                            cx,
                        ),
                    }
                }
                true
            }
            _ => false,
        }
    }
}

fn terminal_cwd_entry_confirms_directory(kind: TerminalCwdVisibleEntryKind) -> bool {
    // Parent and directory rows come from a resolved listing. Typed rows are
    // user input and may still fail when the shell executes `cd`.
    matches!(
        kind,
        TerminalCwdVisibleEntryKind::Parent | TerminalCwdVisibleEntryKind::Directory
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_resolved_rows_update_cwd_optimistically() {
        assert!(terminal_cwd_entry_confirms_directory(
            TerminalCwdVisibleEntryKind::Parent
        ));
        assert!(terminal_cwd_entry_confirms_directory(
            TerminalCwdVisibleEntryKind::Directory
        ));
        assert!(!terminal_cwd_entry_confirms_directory(
            TerminalCwdVisibleEntryKind::File
        ));
        assert!(!terminal_cwd_entry_confirms_directory(
            TerminalCwdVisibleEntryKind::TypedPath
        ));
    }
}
