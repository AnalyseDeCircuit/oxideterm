// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use gpui::Task;
pub(in crate::workspace) use oxideterm_gpui_terminal_tools::broadcast::TerminalBroadcastGroupEditKind;
use oxideterm_gpui_terminal_tools::broadcast::TerminalBroadcastState;
use std::path::Path;
pub(in crate::workspace) struct WorkspaceTerminalEntity {
    pub(super) last_ssh_terminal_panes: HashMap<NodeId, PaneId>,
    pub(super) sftp_focus_pane: Option<PaneId>,
    pub(super) cast_load: Option<Task<()>>,
    pub(super) cast_load_generation: std::sync::Arc<std::sync::atomic::AtomicU64>,
    pub(super) cast_player: Option<terminal_cast::TerminalCastPlayerState>,
    pub(super) cast_seek_dragging: bool,
    pub(super) cast_tick_generation: u64,
    pub(super) cast_tick_scheduled: bool,
    pub(super) cast_hidden: bool,
    pub(super) cast_tick_task: Option<Task<()>>,
    pub(super) session_log_viewer:
        Option<Entity<oxideterm_gpui_terminal_tools::session_logs::SessionLogManagerView>>,
    pub(super) quick_commands: quick_commands::TerminalQuickCommandsState,
    pub(super) broadcast: TerminalBroadcastState,
}
impl WorkspaceTerminalEntity {
    pub(in crate::workspace) fn new(settings_path: &Path) -> Self {
        Self {
            last_ssh_terminal_panes: HashMap::new(),
            sftp_focus_pane: None,
            cast_load: None,
            cast_load_generation: Default::default(),
            cast_player: None,
            cast_seek_dragging: false,
            cast_tick_generation: 0,
            cast_tick_scheduled: false,
            cast_hidden: false,
            cast_tick_task: None,
            session_log_viewer: None,
            quick_commands: quick_commands::TerminalQuickCommandsState::load(settings_path),
            broadcast: TerminalBroadcastState::default(),
        }
    }

    pub(in crate::workspace) fn cast_player_open(&self) -> bool {
        self.cast_player.is_some()
    }

    pub(in crate::workspace) fn session_log_viewer(
        &self,
    ) -> Option<Entity<oxideterm_gpui_terminal_tools::session_logs::SessionLogManagerView>> {
        self.session_log_viewer.clone()
    }

    pub(in crate::workspace) fn session_log_viewer_open(&self, cx: &App) -> bool {
        self.session_log_viewer
            .as_ref()
            .is_some_and(|view| view.read(cx).is_open())
    }
}
impl WorkspaceApp {
    pub(in crate::workspace) fn remember_ssh_terminal_pane(
        &mut self,
        pane: PaneId,
        cx: &mut App,
    ) -> bool {
        let Some(node) = self.session_id_for_pane(pane, cx).and_then(|session| {
            self.workspace_runtime
                .read(cx)
                .ssh_terminal_node_id(session)
        }) else {
            return false;
        };
        self.terminal.update(cx, |terminal, _cx| {
            // Store only an identity; the file browser never retains a terminal or SSH node.
            terminal.last_ssh_terminal_panes.insert(node, pane) != Some(pane)
        })
    }

    pub(in crate::workspace) fn sync_active_terminal_metadata_context(&mut self, cx: &mut App) {
        if let Some(pane) = self.active_pane_id(cx) {
            self.remember_ssh_terminal_pane(pane, cx);
        }
        let project_tasks_enabled = self.terminal_project_tasks_enabled();
        let visible = !self.app_lock.locked
            && self.window_registry.is_main_window_visible()
            && self.settings_store.settings().terminal.command_bar.enabled;
        let git_key = visible.then(|| self.active_terminal_git_key(cx)).flatten();
        let project_key = (visible && project_tasks_enabled)
            .then(|| self.active_terminal_project_key(cx))
            .flatten();
        self.terminal_tools.update(cx, |terminal, cx| {
            terminal.set_project_tasks_enabled(project_tasks_enabled, cx);
            terminal.set_metadata_targets(git_key, project_key, cx);
        });
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use gpui::TestAppContext;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_TERMINAL_TEST_SETTINGS_ID: AtomicU64 = AtomicU64::new(1);

    pub(in crate::workspace) fn new_terminal_entity(
        cx: &mut TestAppContext,
    ) -> Entity<WorkspaceTerminalEntity> {
        let settings_path = std::env::temp_dir().join(format!(
            "oxideterm-terminal-entity-tests-{}-{}.json",
            std::process::id(),
            NEXT_TERMINAL_TEST_SETTINGS_ID.fetch_add(1, Ordering::Relaxed)
        ));
        cx.new(|_| WorkspaceTerminalEntity::new(&settings_path))
    }

    #[gpui::test]
    fn selecting_another_group_does_not_retarget_input_and_closed_members_never_widen_it(
        cx: &mut TestAppContext,
    ) {
        let terminal = new_terminal_entity(cx);
        let first = uuid::Uuid::from_u128(1);
        let second = uuid::Uuid::from_u128(2);
        let [a, b, c, d, outside] = [1, 2, 3, 4, 5].map(PaneId);
        terminal.update(cx, |terminal, _| {
            terminal.broadcast.select_broadcast_group(first, &[a, b]);
            assert!(!terminal.broadcast.broadcast_enabled());
            terminal.broadcast.toggle_broadcast();
            terminal.broadcast.select_broadcast_group(second, &[c, d]);
            terminal.broadcast.toggle_broadcast();
            assert_eq!(
                terminal.broadcast.selected_broadcast_group_id(),
                Some(second)
            );
            assert_eq!(
                terminal
                    .broadcast
                    .filter_broadcast_targets(a, vec![b, c, d, outside]),
                vec![b]
            );
            assert_eq!(
                terminal
                    .broadcast
                    .filter_broadcast_targets(c, vec![a, b, d, outside]),
                vec![d]
            );
            assert_eq!(
                terminal
                    .broadcast
                    .filter_broadcast_targets(outside, vec![a, b, c, d]),
                vec![]
            );
            terminal
                .broadcast
                .retain_live_broadcast_targets(&HashSet::from([a, outside]));
            assert_eq!(
                terminal
                    .broadcast
                    .filter_broadcast_targets(a, vec![outside]),
                vec![]
            );
            assert!(!terminal.broadcast.broadcast_enabled());

            // An empty named broadcast group cannot be enabled.
            terminal
                .broadcast
                .select_broadcast_group(uuid::Uuid::new_v4(), &[]);
            assert!(!terminal.broadcast.broadcast_enabled());
            terminal.broadcast.toggle_broadcast();
            assert!(!terminal.broadcast.broadcast_enabled());
        });
    }
}
