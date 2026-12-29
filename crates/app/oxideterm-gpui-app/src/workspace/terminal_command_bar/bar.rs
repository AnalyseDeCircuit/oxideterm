use oxideterm_gpui_terminal_tools::broadcast::{BroadcastAction, BroadcastHost, BroadcastMenu};
// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use oxideterm_gpui_command_sender::toolbar::{
    BarButton, Buttons, COMMAND_BAR_BG_ALPHA, COMMAND_BAR_BORDER_ALPHA, ToolbarAction,
};
use oxideterm_gpui_terminal_tools::{
    bar::{BarContent, BarEvent, BarHost, CaptureAction, TerminalBar, capture_menu},
    view::PanelKind,
};

impl BarHost for ToolWindow {
    fn event(&self, event: BarEvent, cx: &mut App) {
        let _ = self.0.update(cx, |this, cx| match event {
            BarEvent::Directory => {
                if !this.close_terminal_cwd_picker(cx) {
                    this.open_terminal_cwd_picker(cx);
                }
                cx.notify();
            }
            BarEvent::Git => {
                if this.close_terminal_git_branch_picker(cx) {
                    cx.notify();
                } else {
                    this.open_terminal_git_branch_picker(cx);
                }
            }
            BarEvent::Project => {
                if this.close_terminal_project_panel(cx) {
                    cx.notify();
                } else {
                    this.open_terminal_project_panel(cx);
                }
            }
            BarEvent::Broadcast => {
                this.dismiss_terminal_highlight_popover();
                this.toggle_terminal_broadcast_menu(cx);
                cx.notify();
            }
            BarEvent::Options => this.toggle_terminal_options_popover(cx),
            BarEvent::Capture => this.toggle_terminal_recording_menu(cx),
            BarEvent::LongLine => this.toggle_active_terminal_long_line_view(cx),
        });
    }
    fn action(&self, action: ToolbarAction, window: &mut Window, cx: &mut App) {
        let _ = self
            .0
            .update(cx, |this, cx| this.toolbar_action(action, window, cx));
    }
    fn anchor(&self, anchor: OverlayAnchor, cx: &mut App) {
        let _ = self
            .0
            .update(cx, |this, cx| this.update_select_anchor(anchor, cx));
    }
    fn hint(&self, id: &'static str, data: Option<(String, f32, f32)>, cx: &mut App) {
        let _ = self.0.update(cx, |this, cx| {
            if let Some((text, x, y)) = data {
                this.queue_workspace_tooltip(id, text, x, y, cx);
            } else {
                this.clear_workspace_tooltip(id, cx);
            }
        });
    }
}

impl WorkspaceApp {
    pub(super) fn render_terminal_command_bar(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let command_bar_background = if self.window_background_preferences().is_some()
            || oxideterm_gpui_ui::in_app_frosted_glass_enabled()
        {
            self.workspace_chrome_background(theme.bg)
        } else {
            rgba((theme.bg << 8) | COMMAND_BAR_BG_ALPHA)
        };
        // The visible chip and completion providers share Tauri's target-label
        // inference so local shells that are currently inside SSH show the
        // remote identity consistently in both places.
        let target_label = {
            let raw = self.terminal_command_active_target_label(cx);
            if self.privacy_mode {
                oxideterm_gpui_ui::mask_text_endpoints(&raw)
            } else {
                raw
            }
        };
        let program_context = (!self.privacy_mode && !self.app_lock.locked)
            .then(|| {
                let pane = self.active_pane(cx)?;
                let path =
                    oxideterm_gpui_terminal::activity::context(&pane.read(cx).program_activity);
                (!path.is_empty()).then_some(path)
            })
            .flatten();
        let cwd_display_enabled = self.terminal_current_directory_awareness_enabled()
            && self
                .settings_store
                .settings()
                .terminal
                .command_bar
                .show_current_directory;
        let project_tasks_enabled = self.terminal_project_tasks_enabled();
        let target = self.active_terminal_cwd_scope_and_pane(cx);
        let cwd_supported = cwd_display_enabled && target.is_some();
        let directory = std::cell::OnceCell::new();
        let lookup = || {
            directory.get_or_init(|| {
                target
                    .clone()
                    .and_then(|(scope, id)| self.terminal_cwd_snapshot_for_pane(scope, id, cx))
            })
        };
        let git_snapshot = self
            .git_key_with_directory(cx, || lookup().clone())
            .and_then(|key| self.terminal_tools.read(cx).git_snapshot(&key));
        let project_snapshot = project_tasks_enabled
            .then(|| lookup().as_ref().and_then(Self::project_key_from_directory))
            .flatten()
            .and_then(|key| self.terminal_tools.read(cx).project_snapshot(&key));
        let cwd_snapshot = cwd_display_enabled.then(|| lookup().clone()).flatten();
        let active_pane_id = self.active_pane_id(cx);
        let split_controls_visible = matches!(
            self.active_terminal_kind(cx),
            Some(
                oxideterm_terminal::TerminalSessionKind::LocalPty
                    | oxideterm_terminal::TerminalSessionKind::SshPty
            )
        );
        let remote_integration_pending = self.remote_shell_integration_pending(cx);
        let visible = window.is_visible() && !window.is_minimized();
        let latency = self
            .active_ssh_terminal_node_id(cx)
            .filter(|_| {
                self.settings_store
                    .settings()
                    .terminal
                    .command_bar
                    .ssh_latency
            })
            .map(|node| {
                self.workspace_runtime
                    .update(cx, |runtime, cx| runtime.ssh_latency(&node, visible, cx))
            });
        let can_split = self.can_split_active_pane(cx);
        let broadcast_enabled = active_pane_id
            .and_then(|pane| self.terminal.read(cx).broadcast.sync_groups().member(pane))
            .is_some_and(|member| {
                !member.isolated
                    && self
                        .terminal
                        .read(cx)
                        .broadcast
                        .sync_groups()
                        .enabled(member.group)
            });
        let broadcast_label = if broadcast_enabled {
            let mut count = 0;
            if let Some(id) = active_pane_id {
                self.visit_broadcast_targets(id, cx, |_, _| count += 1);
            }
            count.to_string()
        } else {
            String::new()
        };
        let quick_commands_enabled = self
            .settings_store
            .settings()
            .terminal
            .command_bar
            .quick_commands_enabled;
        let quick = quick_commands_enabled.then(|| self.terminal.read(cx).quick_commands.is_open());
        let recording_status = self.active_terminal_recording_status(cx);
        let recording_active = recording_status.state != TerminalRecordingState::Idle;
        let session_log_active =
            self.active_terminal_session_log_status(cx).state != TerminalSessionLogState::Idle;
        let timestamps_active = self.active_terminal_timestamps_enabled(cx);
        let line_numbers_active = self.active_terminal_line_numbers_enabled(cx);
        let long_line_view_active = self.active_terminal_long_line_view_enabled(cx);
        let highlight_override_active = self.active_terminal_highlight_override(cx);
        let (encoding_override_active, emulation_override_active, term_type_pending_reconnect) =
            self.active_pane(cx)
                .map(|pane| {
                    let pane = pane.read(cx);
                    let non_utf8 =
                        pane.supports_encoding_switch() && !pane.terminal_encoding().is_utf8();
                    let custom_emulation = pane.supports_emulation_switch()
                        && pane.emulation_mode() != oxideterm_terminal::TerminalEmulationMode::Auto;
                    (
                        non_utf8,
                        custom_emulation,
                        pane.term_type_override_pending_reconnect(),
                    )
                })
                .unwrap_or((false, false, false));
        let options_popover_open = self.is_terminal_options_popover_open();
        let options_has_active_indicator = !options_popover_open
            && (timestamps_active
                || line_numbers_active
                || highlight_override_active
                || remote_integration_pending
                || encoding_override_active
                || emulation_override_active
                || term_type_pending_reconnect);
        let overlays = [
            self.privilege_credential_picker_is_current(cx)
                .then(|| self.render_privilege_credential_picker(cx)),
            options_popover_open.then(|| self.render_terminal_options_popover(cx)),
            self.terminal_tools
                .read(cx)
                .git_panel_open()
                .then(|| self.tool_panel(PanelKind::Git, cx).into_any_element()),
            (cwd_display_enabled && self.terminal_tools.read(cx).cwd_picker_open())
                .then(|| self.tool_panel(PanelKind::Directory, cx).into_any_element()),
            (project_tasks_enabled && self.terminal_tools.read(cx).project_panel_open())
                .then(|| self.tool_panel(PanelKind::Project, cx).into_any_element()),
        ];
        let buttons = Buttons::new(
            &self
                .settings_store
                .settings()
                .sidebar_ui
                .hidden_toolbar_items
                .terminal,
        );
        let quick_monitor = buttons
            .shows(BarButton::QuickMonitor)
            .then(|| self.terminal_quick_monitor(latency, target_label, cx))
            .flatten();
        TerminalBar {
            tokens: self.tokens,
            i18n: self.i18n.clone(),
            mono_font: settings_mono_font_family(self.settings_store.settings()),
            terminal: self.terminal_tools.clone(),
            terminal_command_sender: self.terminal_command_sender.clone(),
            background: command_bar_background,
            border: self.workspace_divider_color(theme.border, COMMAND_BAR_BORDER_ALPHA),
            divider: self.workspace_chrome_divider(),
            host: Box::new(ToolWindow(cx.weak_entity())),
            content: BarContent {
                buttons,
                quick_monitor,
                overlays,
                context: program_context,
                directory: cwd_supported.then(|| {
                    (
                        cwd_snapshot,
                        self.active_terminal_cwd_host(cx),
                        self.active_terminal_cwd_is_pending(cx),
                    )
                }),
                git: git_snapshot,
                project: project_snapshot,
                split: split_controls_visible.then_some(can_split),
                quick,
                search: self.search_visible(cx),
                broadcast_enabled,
                broadcast_label,
                options_popover_open,
                options_has_active_indicator,
                long_line_view_active,
                recording: recording_active.then_some(recording_status.elapsed),
                recording_menu: self
                    .terminal_recording_menu_open
                    .then(|| self.render_terminal_recording_menu(cx)),
                session_log_active,
            },
        }
        .into_any_element()
    }
    pub(super) fn toolbar_action(
        &mut self,
        action: ToolbarAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            ToolbarAction::Customize(position) => {
                use oxideterm_gpui_shell::{ShellHost, ShellRequest, toolbar_menu::Area};
                self.request(
                    ShellRequest::CustomizeToolbar(Area::Terminal, position),
                    window,
                    cx,
                );
            }
            ToolbarAction::Visibility => {
                let visible = self
                    .terminal_command_sender
                    .update(cx, |sender, cx| sender.toggle_visible(cx));
                self.edit_settings(
                    |settings| settings.terminal.command_bar.show_command_sender = visible,
                    cx,
                );
                if visible {
                    self.clear_ime_selection();
                    self.focus_compact_terminal_command_sender(window, cx);
                } else {
                    self.focus_active_pane(window, cx);
                }
            }
            ToolbarAction::Expand => {
                let expanding = !self.terminal_command_sender.read(cx).is_expanded();
                if expanding {
                    self.cleanup_after_terminal_command_sender_expand(cx);
                }
                self.terminal_command_sender.update(cx, |sender, cx| {
                    sender.toggle_expanded(cx);
                });
                let sender_id = self.terminal_command_sender.read(cx).active_document_id();
                if expanding {
                    self.focus_terminal_command_sender_editor(sender_id, window, cx);
                } else {
                    self.clear_ime_selection();
                    self.focus_compact_terminal_command_sender(window, cx);
                }
            }
            ToolbarAction::Split(direction) => {
                self.split_active_pane(direction, window, cx);
            }
            ToolbarAction::QuickCommands => self.toggle_terminal_quick_commands_panel(window, cx),
            ToolbarAction::Search => {
                if self.search_visible(cx) {
                    self.close_search(window, cx);
                } else {
                    self.open_search(window, cx);
                }
            }
        }
    }

    fn toggle_terminal_recording_menu(&mut self, cx: &mut Context<Self>) {
        let should_open = !self.terminal_recording_menu_open;
        self.terminal_recording_menu_open = should_open;
        if should_open {
            self.blur_terminal_quick_commands_input(cx);
            self.dismiss_terminal_broadcast_menu(cx);
            self.dismiss_terminal_highlight_popover();
            self.close_terminal_cwd_picker(cx);
            self.close_terminal_git_branch_picker(cx);
            self.close_terminal_project_panel(cx);
        }
        cx.notify();
    }

    pub(in crate::workspace) fn dismiss_terminal_recording_menu(&mut self) -> bool {
        std::mem::take(&mut self.terminal_recording_menu_open)
    }

    fn render_terminal_recording_menu(&self, cx: &mut Context<Self>) -> AnyElement {
        let pending = oxideterm_gpui_terminal_tools::capture::pending_label(cx).map(str::to_owned);
        capture_menu(
            &self.tokens,
            &self.i18n,
            self.active_terminal_session_log_status(cx),
            self.active_terminal_session_log_available(cx),
            self.active_terminal_recording_status(cx).state != TerminalRecordingState::Idle,
            pending.as_deref(),
            |item, disabled, action| {
                self.workspace_context_menu_styled_action(
                    item,
                    disabled,
                    false,
                    ContextMenuActionableStyle::default(),
                    |this| this.terminal_recording_menu_open = false,
                    move |this, _, window, cx| match action {
                        CaptureAction::SavePending | CaptureAction::DiscardPending => {
                            use oxideterm_gpui_terminal_tools::capture::SessionCaptureHost;
                            this.resolve_pending_capture(
                                matches!(action, CaptureAction::SavePending),
                                cx,
                            );
                        }
                        CaptureAction::Record => this.start_active_terminal_recording(cx),
                        CaptureAction::OpenCast => this.open_terminal_cast_file(window, cx),
                        CaptureAction::StartLog => {
                            this.start_active_terminal_session_log(window, cx)
                        }
                        CaptureAction::PauseLog => this.pause_active_terminal_session_log(cx),
                        CaptureAction::ResumeLog => this.resume_active_terminal_session_log(cx),
                        CaptureAction::StopLog => this.stop_active_terminal_session_log(cx),
                        CaptureAction::SaveOutput => this.save_active_terminal_output_to_file(cx),
                        CaptureAction::BrowseLogs => {
                            this.open_terminal_session_log_viewer(window, cx)
                        }
                        CaptureAction::OpenLog => this.open_active_terminal_session_log(cx),
                        CaptureAction::OpenFolder => this.open_terminal_session_log_directory(cx),
                    },
                    cx,
                )
            },
        )
    }

    pub(in crate::workspace) fn render_terminal_broadcast_menu(
        &self,
        placement: TerminalBroadcastMenuPlacement,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let group_editor = self
            .terminal
            .read(cx)
            .broadcast
            .broadcast_group_editor()
            .map(|(kind, value)| (kind, value.to_string()));
        let editor = group_editor.map(|(edit_kind, value)| {
            let target = WorkspaceImeTarget::TerminalBroadcastGroupName;
            let valid = self.terminal_broadcast_group_name_valid(edit_kind, &value);
            (
                valid,
                self.text_input_with_workspace_ime(
                    target,
                    self.workspace_text_input(
                        target,
                        TextInputView {
                            value: &value,
                            placeholder: self.i18n.t("terminal.broadcast.group_name_placeholder"),
                            focused: self.terminal_tools.read(cx).command_panel_input_focused,
                            caret_visible: self.input_caret.visible(),
                            secret: false,
                            selected_all: false,
                            selected_range: self.ime_selected_range_for_target(target, cx),
                            marked_text: self.marked_text_for_target(target, cx),
                        },
                    )
                    .h(px(28.0)),
                    Self::focus_command_panel_input,
                    cx,
                )
                .into_any_element(),
            )
        });
        let entries = self.terminal_broadcast_entries(cx);
        let tiled_panes = self.selected_terminal_tile_panes(cx);
        BroadcastMenu {
            state: &self.terminal.read(cx).broadcast,
            groups: self.terminal_broadcast_groups(),
            tokens: &self.tokens,
            i18n: &self.i18n,
            entries,
            active_pane_id: self.active_pane_id(cx),
            trigger_right: self
                .select_anchors
                .get(&SelectAnchorId::TerminalBroadcastMenu)
                .map(|anchor| f32::from(anchor.bounds.right())),
            can_tile: self.tab_host.read(cx).can_tile_terminal_panes(&tiled_panes),
            placement,
        }
        .render(self, editor, cx)
    }
    pub(in crate::workspace) fn terminal_sync_action_button(
        &self,
        label: String,
        enabled: bool,
        listener: impl Fn(&mut Self, &MouseDownEvent, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        oxideterm_gpui_terminal_tools::broadcast::sync_button(
            &self.tokens,
            label,
            enabled,
            listener,
            cx,
        )
    }

    pub(in crate::workspace) fn render_terminal_sync_member_header(
        &self,
        pane_id: PaneId,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let member = self
            .terminal
            .read(cx)
            .broadcast
            .sync_groups()
            .member(pane_id)?;
        let enabled = self
            .terminal
            .read(cx)
            .broadcast
            .sync_groups()
            .enabled(member.group);
        let theme = self.tokens.ui;
        let state = if member.isolated {
            "terminal.broadcast.sync_isolated"
        } else if enabled {
            "terminal.broadcast.sync_enabled"
        } else {
            "terminal.broadcast.sync_disabled"
        };
        let status_color = if member.isolated {
            theme.warning
        } else if enabled {
            theme.accent
        } else {
            theme.text_muted
        };
        Some(
            div()
                .w_full()
                .flex_none()
                .h(px(TERMINAL_SYNC_HEADER_HEIGHT))
                .px(px(8.0))
                .flex()
                .items_center()
                .gap(px(8.0))
                .when_some(
                    oxideterm_gpui_ui::in_app_frosted_glass_blur(14.0),
                    |bar, radius| bar.backdrop_blur(radius),
                )
                .bg(self.workspace_chrome_background(theme.bg))
                .border_b_1()
                .border_color(self.workspace_chrome_divider())
                .text_size(px(self.tokens.metrics.ui_text_xs))
                .text_color(rgb(status_color))
                .child(Self::render_lucide_icon(
                    LucideIcon::Radio,
                    12.0,
                    rgb(status_color),
                ))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(self.terminal_sync_group_name(member.group)),
                )
                .child(div().flex_none().child(self.i18n.t(state)))
                .child(self.terminal_sync_action_button(
                    self.i18n.t(if member.isolated {
                        "terminal.broadcast.resume_member"
                    } else {
                        "terminal.broadcast.isolate_member"
                    }),
                    true,
                    move |this, _, _, cx| {
                        this.toggle_terminal_sync_isolation(pane_id, cx);
                        cx.stop_propagation();
                    },
                    cx,
                ))
                .into_any_element(),
        )
    }
}
impl BroadcastHost for WorkspaceApp {
    fn broadcast_action(
        &mut self,
        action: BroadcastAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            BroadcastAction::Create => {
                self.begin_terminal_broadcast_group_create(window, cx);
            }
            BroadcastAction::Temporary => {
                self.terminal.update(cx, |terminal, _cx| {
                    terminal.broadcast.clear_selected_broadcast_group();
                });
                cx.notify();
            }
            BroadcastAction::Rename(group_id) => {
                self.begin_terminal_broadcast_group_rename(group_id, window, cx);
            }
            BroadcastAction::Delete(group_id) => {
                self.delete_terminal_broadcast_group(group_id, cx);
            }
            BroadcastAction::Select(group_id) => {
                self.select_terminal_broadcast_group(group_id, cx);
            }
            BroadcastAction::Commit => {
                self.commit_terminal_broadcast_group_edit(cx);
            }
            BroadcastAction::Cancel => {
                self.terminal.update(cx, |terminal, _cx| {
                    terminal.broadcast.cancel_broadcast_group_edit();
                });
                self.clear_ime_selection();
                cx.notify();
            }
            BroadcastAction::Tile => {
                self.tile_selected_terminal_panes(window, cx);
            }
            BroadcastAction::Toggle => {
                self.terminal
                    .update(cx, |terminal, _| terminal.broadcast.toggle_broadcast());
            }
            BroadcastAction::Isolate(pane_id) => {
                self.toggle_terminal_sync_isolation(pane_id, cx);
            }
            BroadcastAction::Member(pane_id) => {
                self.toggle_terminal_broadcast_group_member(pane_id, cx);
            }
        }
    }
    fn render_terminal_broadcast_menu_action(
        &self,
        item: gpui::Div,
        disabled: bool,
        loading: bool,
        hover_bg: Option<gpui::Rgba>,
        listener: impl Fn(&mut Self, &MouseDownEvent, &mut Window, &mut Context<Self>) + 'static,
        cx: &Context<Self>,
    ) -> gpui::Div {
        // A pane owned by another group stays disabled until explicitly removed there.
        // Persistent menu rows still use one shared cx.listener wrapper so
        // toggling targets cannot re-enter WorkspaceApp during the click.
        self.workspace_context_menu_persistent_styled_action(
            item,
            disabled,
            loading,
            ContextMenuActionableStyle {
                hover_background: hover_bg,
                hover_text_color: None,
            },
            listener,
            cx,
        )
    }
}
