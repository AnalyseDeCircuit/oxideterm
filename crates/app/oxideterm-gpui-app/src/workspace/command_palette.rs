use super::*;
use oxideterm_connections::{resolve_ssh_config_alias, saved_connection_from_ssh_host_with_policy};
use oxideterm_gpui_palette::{
    self as desktop, DesktopPalette, PaletteExecution, PaletteItem,
    shortcuts::{ShortcutFrame, ShortcutHost},
};
pub(super) use oxideterm_gpui_palette::{CommandPaletteEntity, PaletteAction};
use oxideterm_gpui_shell::palette::CommandPaletteView;
use oxideterm_gpui_shell::tabs::GroupClose;

use oxideterm_gpui_shell::palette::{
    self, PaletteContent, PaletteResults, ShellPaletteRequest, Source,
};
type Results = Rc<PaletteResults<PaletteAction>>;
use oxideterm_gpui_ui::motion::{ExitPhase, MotionDuration};
struct ShortcutWindow(gpui::WeakEntity<WorkspaceApp>);
impl ShortcutHost for ShortcutWindow {
    fn close(&self, window: &mut Window, cx: &mut App) {
        let _ = self.0.update(cx, |this, cx| {
            this.close_shortcuts_modal(cx);
            window.focus(&this.focus_handle, cx);
        });
    }
    fn selectable(
        &self,
        scope: &str,
        key: &str,
        text: String,
        color: u32,
        cx: &mut App,
    ) -> AnyElement {
        self.0
            .update(cx, |this, cx| {
                this.render_selectable_display_text(scope, key, text, color, cx)
            })
            .unwrap_or_else(|_| div().into_any_element())
    }
    fn search(&self, placeholder: String, cx: &mut App) -> AnyElement {
        self.0
            .update(cx, |this, cx| {
                this.render_overlay_query_input(
                    WorkspaceImeTarget::ShortcutsModalSearch,
                    this.shortcuts_modal.query.clone(),
                    placeholder,
                    this.tokens.metrics.ui_text_sm,
                    20.,
                    cx,
                )
            })
            .unwrap_or_else(|_| div().into_any_element())
    }
}
impl WorkspaceApp {
    pub(in crate::workspace) fn open_quick_bar_category_picker(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.prepare_modal_interaction_boundary(cx);
        let selected = self
            .settings_store
            .settings()
            .terminal
            .command_bar
            .quick_bar_category
            .as_deref();
        let index = self
            .quick_bar_category_choices(cx)
            .iter()
            .position(|(id, _, _)| id.as_deref() == selected)
            .unwrap_or(0);
        self.command_palette.update(cx, |palette, cx| {
            palette.open_content(PaletteContent::QuickBarCategories, cx);
            palette.set_selected_index(Some(index), cx);
        });
        self.scroll_selected_command_palette_item_into_view(cx);
        self.clear_ime_selection();
        self.show_active_input_caret(cx);
        self.needs_active_pane_focus = false;
        self.command_palette
            .update(cx, |p, cx| p.focus.enter(&self.focus_handle, window, cx));
        cx.notify();
    }

    pub(in crate::workspace) fn open_tab_scope_picker(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.prepare_modal_interaction_boundary(cx);
        self.refresh_tab_affinities(cx);
        let scope = self.tab_host.read(cx).scope();
        let index = self
            .tab_scope_choices(cx)
            .iter()
            .position(|(choice, _, _)| choice == scope)
            .unwrap_or(0);
        self.command_palette.update(cx, |palette, cx| {
            palette.open_content(PaletteContent::TabScopes, cx);
            palette.set_selected_index(Some(index), cx);
        });
        self.scroll_selected_command_palette_item_into_view(cx);
        self.clear_ime_selection();
        self.show_active_input_caret(cx);
        self.needs_active_pane_focus = false;
        self.command_palette
            .update(cx, |p, cx| p.focus.enter(&self.focus_handle, window, cx));
        cx.notify();
    }

    pub(in crate::workspace) fn open_background_task_picker(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.onboarding_disclaimer_locked() {
            return;
        }
        self.prepare_modal_interaction_boundary(cx);
        self.command_palette.update(cx, |palette, cx| {
            palette.open_content(PaletteContent::BackgroundTasks, cx)
        });
        self.clear_ime_selection();
        self.show_active_input_caret(cx);
        self.needs_active_pane_focus = false;
        self.command_palette
            .update(cx, |p, cx| p.focus.enter(&self.focus_handle, window, cx));
        cx.notify();
    }

    pub(super) fn open_command_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.onboarding_disclaimer_locked() {
            return;
        }
        self.bootstrap_native_plugin_runtime(cx);
        self.prepare_modal_interaction_boundary(cx);
        self.discovery.ensure_visible();
        let auto_load_hosts = self.settings_store.settings().ssh_config.auto_load_hosts;
        let existing_names = if auto_load_hosts {
            self.command_palette_existing_connection_names()
        } else {
            HashSet::new()
        };
        self.command_palette.update(cx, |palette, cx| {
            palette.open(auto_load_hosts, existing_names, cx);
        });
        self.clear_ime_selection();
        self.show_active_input_caret(cx);
        self.needs_active_pane_focus = false;
        self.command_palette
            .update(cx, |p, cx| p.focus.enter(&self.focus_handle, window, cx));
        cx.notify();
    }

    pub(super) fn close_command_palette(&mut self, cx: &mut Context<Self>) {
        let delay = self.palette_exit_delay(cx);
        self.command_palette.update(cx, |palette, cx| {
            palette.begin_close(delay, cx);
        });
        self.ime_marked_text = None;
        cx.notify();
    }

    pub(super) fn load_command_palette_ssh_config_hosts(&mut self, cx: &mut Context<Self>) {
        let auto_load_hosts = self.settings_store.settings().ssh_config.auto_load_hosts;
        let existing_names = if auto_load_hosts {
            self.command_palette_existing_connection_names()
        } else {
            HashSet::new()
        };
        self.command_palette.update(cx, |palette, cx| {
            palette.reload_ssh_config_hosts(auto_load_hosts, existing_names, cx);
        });
    }

    fn command_palette_existing_connection_names(&self) -> HashSet<String> {
        self.connection_store
            .connections()
            .iter()
            .map(|conn| conn.name.clone())
            .collect()
    }

    pub(super) fn open_shortcuts_modal(&mut self, cx: &mut Context<Self>) {
        self.release_active_remote_desktop_inputs(cx);
        self.shortcuts_modal.reopen();
        self.ime_marked_text = None;
        cx.notify();
    }

    fn palette_exit_delay(&self, cx: &App) -> Duration {
        if self.tokens.motion.enabled && !cx.reduce_motion() {
            oxideterm_gpui_ui::motion::exit_settle_duration(&self.tokens, MotionDuration::Control)
        } else {
            Duration::ZERO
        }
    }

    pub(super) fn close_shortcuts_modal(&mut self, cx: &mut Context<Self>) {
        if !self.shortcuts_modal.open {
            return;
        }
        let Some(generation) = self.shortcuts_modal.presence.begin_exit() else {
            return;
        };
        self.ime_marked_text = None;
        let delay = self.palette_exit_delay(cx);
        if delay.is_zero() {
            self.finish_shortcuts_modal_exit(generation, cx);
            return;
        }
        let timer = cx.background_executor().timer(delay);
        self.shortcuts_modal.exit_task = Some(cx.spawn(async move |weak, cx| {
            timer.await;
            let _ = weak.update(cx, |this, cx| {
                this.finish_shortcuts_modal_exit(generation, cx);
            });
        }));
        cx.notify();
    }

    fn finish_shortcuts_modal_exit(&mut self, generation: u64, cx: &mut Context<Self>) {
        if self.shortcuts_modal.finish_exit(generation) {
            cx.notify();
        }
    }
    pub(super) fn handle_command_palette_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if crate::keybindings::keystroke_matches_action(
            &event.keystroke,
            "app.commandPalette",
            &self.settings_store.settings().keybindings.overrides,
        ) {
            if self.command_palette.read(cx).is_closing() {
                self.open_command_palette(window, cx);
            } else {
                self.close_command_palette(cx);
            }
            return;
        }
        if self.command_palette.read(cx).is_closing() {
            return;
        }
        let palette = self.command_palette.read(cx);
        // Reconcile dynamic provider changes before resolving the selected row.
        let ranked =
            palette::needs_results(&event.keystroke).then(|| self.ranked_command_palette_items(cx));
        if let Some(request) = palette::key_request(
            &event.keystroke,
            palette.query(),
            palette.selected_index(),
            || ranked.as_deref().map(|rows| &rows[..]).unwrap_or_default(),
        ) {
            self.palette_request(request, ranked, window, cx);
        }
    }

    fn palette_request(
        &mut self,
        request: ShellPaletteRequest,
        ranked: Option<Results>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.command_palette.read(cx).is_open() || self.command_palette.read(cx).is_closing() {
            return;
        }
        match request {
            ShellPaletteRequest::Execute(id) => {
                // Clicks can outlive their frame. Resolve those IDs against live data.
                if let Some(item) = ranked
                    .unwrap_or_else(|| self.ranked_command_palette_items(cx))
                    .iter()
                    .find(|row| row.item.id == id && !row.item.disabled)
                    .map(|row| row.item.clone())
                {
                    self.execute_command_palette_item(item, window, cx);
                }
            }
            ShellPaletteRequest::Close => self.close_command_palette(cx),
            ShellPaletteRequest::Select(index, id) => {
                self.command_palette
                    .update(cx, |p, cx| p.select_item(index, id, cx));
                if let Some(items) = ranked {
                    self.command_palette.read(cx).reveal_selection(&items);
                }
            }
            ShellPaletteRequest::QueryChanged(text) => {
                let len = self.command_palette.read(cx).query().encode_utf16().count();
                self.command_palette
                    .update(cx, |p, cx| p.replace_query_utf16(Some(0..len), &text, cx));
            }
        }
    }

    fn scroll_selected_command_palette_item_into_view(&self, cx: &Context<Self>) {
        self.command_palette
            .read(cx)
            .reveal_selection(&self.ranked_command_palette_items(cx));
    }

    pub(super) fn render_overlay_query_input(
        &self,
        target: WorkspaceImeTarget,
        value: String,
        placeholder: String,
        text_size: f32,
        line_height: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.text_input_with_workspace_ime(
            target,
            self.workspace_text_input(
                target,
                oxideterm_gpui_ui::text_input::TextInputView {
                    value: &value,
                    placeholder,
                    focused: true,
                    caret_visible: self.input_caret.visible(),
                    secret: false,
                    selected_all: false,
                    selected_range: self.ime_selected_range_for_target(target, cx),
                    marked_text: self.marked_text_for_target(target, cx),
                },
            )
            .flex_1()
            .min_w_0()
            .border_0()
            .bg(gpui::rgba(0x00000000))
            .px(px(0.0))
            .text_size(px(text_size))
            .line_height(px(line_height)),
            |_this, _cx| {},
            cx,
        )
        .into_any_element()
    }

    pub(super) fn handle_shortcuts_modal_key(
        &mut self,
        event: &KeyDownEvent,
        cx: &mut Context<Self>,
    ) {
        if crate::keybindings::keystroke_matches_action(
            &event.keystroke,
            "app.showShortcuts",
            &self.settings_store.settings().keybindings.overrides,
        ) {
            if self.shortcuts_modal.presence.phase() == ExitPhase::Exiting {
                self.open_shortcuts_modal(cx);
            } else {
                self.close_shortcuts_modal(cx);
            }
            return;
        }
        if self.shortcuts_modal.presence.phase() == ExitPhase::Exiting {
            return;
        }
        let key = event.keystroke.key.as_str();
        match key {
            "escape" if !event.keystroke.modifiers.platform => self.close_shortcuts_modal(cx),
            "backspace" if !event.keystroke.modifiers.platform => {
                if self.shortcuts_modal.query.pop().is_some() {
                    // Empty-query Backspace is a browser no-op; only repaint
                    // after the visible filter text actually changes.
                    self.shortcuts_modal.scroll_handle = UniformListScrollHandle::new();
                    cx.notify();
                }
            }
            _ => {
                if let Some(text) = event.keystroke.key_char.as_deref()
                    && !event.keystroke.modifiers.platform
                    && !event.keystroke.modifiers.control
                    && !text.chars().any(char::is_control)
                {
                    self.shortcuts_modal.query.push_str(text);
                    self.shortcuts_modal.scroll_handle = UniformListScrollHandle::new();
                    cx.notify();
                }
            }
        }
    }

    fn execute_command_palette_item(
        &mut self,
        item: PaletteItem,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let close_delay = self.palette_exit_delay(cx);
        let execution = self.command_palette.update(cx, |palette, cx| {
            palette.take_item_action(&item, close_delay, cx)
        });
        let Some(execution) = execution else {
            return;
        };
        self.command_palette.update(cx, |p, _| p.focus.forget());
        self.execute_command_palette_action(execution, window, cx);
    }

    fn execute_command_palette_action(
        &mut self,
        execution: PaletteExecution,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !matches!(
            execution.action,
            PaletteAction::SelectTabScope(_)
                | PaletteAction::BackgroundTask(_)
                | PaletteAction::SelectQuickBarCategory(_)
        ) {
            self.record_command_palette_mru(&execution.id, cx);
        }
        self.ime_marked_text = None;

        match execution.action {
            PaletteAction::SelectQuickBarCategory(category) => {
                let category = category.filter(|id| {
                    self.terminal
                        .read(cx)
                        .quick_commands
                        .store
                        .categories
                        .iter()
                        .any(|c| c.id == *id)
                });
                self.edit_settings(
                    |settings| settings.terminal.command_bar.quick_bar_category = category,
                    cx,
                );
                self.needs_active_pane_focus = true;
            }
            PaletteAction::RunQuickCommand(command_id) => {
                let command = self
                    .terminal
                    .read(cx)
                    .quick_commands
                    .store
                    .commands
                    .iter()
                    .find(|candidate| candidate.id == command_id)
                    .cloned();
                if let Some(command) = command {
                    self.run_quick_command_model(&command, window, cx);
                    if self
                        .terminal
                        .read(cx)
                        .quick_commands
                        .pending_execution
                        .is_none()
                    {
                        self.focus_active_pane(window, cx);
                    }
                }
            }
            PaletteAction::SelectTabScope(scope) => self.select_tab_scope(scope, window, cx),
            PaletteAction::BackgroundTask(target) => {
                self.reveal_background_task(target, window, cx)
            }
            PaletteAction::Keybinding(action_id) => {
                let _ = self.dispatch_keybinding_action(action_id, window, cx);
            }
            PaletteAction::ActivateTab(tab_id) => self.handle_tab_request(
                oxideterm_gpui_shell::tabs::strip::ShellTabRequest::Select(tab_id),
                window,
                cx,
            ),
            PaletteAction::OpenSavedConnection(connection_id) => {
                self.open_saved_connection_from_palette(connection_id, window, cx);
            }
            PaletteAction::OpenSavedLocalTerminal(profile_id) => {
                self.open_saved_local_terminal_profile(&profile_id, window, cx);
            }
            PaletteAction::OpenSavedProfile(target) => {
                self.open_session_manager_target_with_sftp(target, false, window, cx);
            }
            PaletteAction::QuickConnectHost {
                username,
                host,
                port,
            } => self.open_quick_connect_form(username, host, port, window, cx),
            PaletteAction::QuickConnectAlias(alias) => {
                self.open_ssh_config_alias_from_palette(alias, window, cx);
            }
            PaletteAction::OpenTelnetTerminal => self.open_telnet_connection_form(window, cx),
            PaletteAction::OpenSerialTerminal => self.open_serial_connection_form(window, cx),
            PaletteAction::DeployPublicKey => {
                if let Some(node_id) = self
                    .embedded_sftp
                    .bound_node()
                    .cloned()
                    .or_else(|| self.active_ssh_node_id.clone())
                    .filter(|id| {
                        self.node_router
                            .node_state(id)
                            .is_ok_and(|s| s.state.readiness == oxideterm_ssh::NodeReadiness::Ready)
                    })
                {
                    self.open_deploy_public_key_dialog(node_id, cx);
                } else {
                    self.set_sidebar_section(SidebarSection::Sessions, cx);
                }
            }
            PaletteAction::OpenRemoteDesktopPreview(protocol) => {
                self.open_remote_desktop_preview_tab(protocol, window, cx);
            }
            PaletteAction::OpenRemoteDesktopConnection(profile) => {
                self.open_remote_desktop_connection_tab(profile, None, window, cx);
            }
            PaletteAction::ToggleRail(side) => self.toggle_whole_sidebar(side, cx),
            PaletteAction::Sidebar(section) => {
                self.request(ShellRequest::Select(section), window, cx)
            }
            PaletteAction::OpenSftp => {
                // SFTP follows the configured presentation preference; it is
                // no longer represented by an independent sidebar section.
                if let Some(node_id) = self
                    .embedded_sftp
                    .bound_node()
                    .cloned()
                    .or_else(|| self.active_ssh_node_id.clone())
                {
                    self.open_sftp_tab(node_id, window, cx);
                } else {
                    self.set_sidebar_section(SidebarSection::Sessions, cx);
                }
            }
            PaletteAction::OpenSftpConsole => {
                if !self.settings_store.settings().sftp.console_enabled {
                    return;
                }
                if let Some(node_id) = self
                    .embedded_sftp
                    .bound_node()
                    .cloned()
                    .or_else(|| self.active_ssh_node_id.clone())
                {
                    self.open_sftp_console_for_node(node_id, None, window, cx);
                } else {
                    self.set_sidebar_section(SidebarSection::Sessions, cx);
                }
            }
            PaletteAction::OpenSavedConnections => self.open_session_manager_tab(window, cx),
            PaletteAction::OpenSessionManager => self.open_session_manager_tab(window, cx),
            PaletteAction::OpenRuntime(section) => {
                self.open_connection_runtime_tab(section, window, cx)
            }
            PaletteAction::OpenTopology => self.open_topology_tab(window, cx),
            PaletteAction::OpenPluginManager => self.open_plugin_manager_tab(window, cx),
            PaletteAction::OpenCloudSync => self.open_cloud_sync_tab(window, cx),
            PaletteAction::OpenSqliteWorkbench => self.open_sqlite_file_picker(window, cx),
            PaletteAction::CreateSqliteDatabase => self.create_sqlite_database_picker(window, cx),
            PaletteAction::ManageTerminalTriggers => {
                self.open_terminal_trigger_settings(window, cx)
            }
            PaletteAction::ReloadWindow => self.reload_window_from_palette(cx),
            PaletteAction::CloseTab => self.request_close_active_tab(window, cx),
            PaletteAction::CloseOtherTabs => self.close_other_tabs_from_palette(window, cx),
            PaletteAction::CloseAllTabs => self.close_all_tabs_from_palette(window, cx),
            PaletteAction::DisconnectAll => self.disconnect_all_ssh_nodes_from_palette(window, cx),
            PaletteAction::ReconnectAll => self.reconnect_all_link_down_nodes_from_palette(cx),
            PaletteAction::CancelReconnect => self.cancel_all_reconnects_from_palette(cx),
            PaletteAction::HealthCheck => self.run_connection_health_check_from_palette(cx),
            PaletteAction::ResetPanes => self.reset_active_tab_to_single_pane(window, cx),
            PaletteAction::DetachTerminal => {
                self.detach_active_local_terminal_from_palette(window, cx);
            }
            PaletteAction::CleanupDead => {
                self.cleanup_dead_local_terminal_sessions_from_palette(cx)
            }
            PaletteAction::ResetSettings => self.open_reset_settings_confirm_from_palette(cx),
            PaletteAction::ThemeNext(forward) => self.step_terminal_theme(forward, cx),
            PaletteAction::CursorStyle(cursor_style) => {
                self.edit_settings(|settings| settings.terminal.cursor_style = cursor_style, cx);
            }
            PaletteAction::ToggleTerminalPerformance => {
                self.edit_settings(
                    |settings| {
                        settings.terminal.show_fps_overlay = !settings.terminal.show_fps_overlay;
                    },
                    cx,
                );
            }
            PaletteAction::ToggleTerminalLongLineView => {
                self.toggle_active_terminal_long_line_view(cx);
            }
            PaletteAction::KermitUpload => {
                self.start_active_terminal_kermit_upload(cx);
            }
            PaletteAction::KermitReceive => {
                self.start_active_terminal_kermit_receive(cx);
            }
            PaletteAction::ShowWelcome => self.open_onboarding_from_palette(Some(window), cx),
            PaletteAction::ShowVersionMigration => self.open_version_migration_from_palette(cx),
            PaletteAction::ShowUiStylePrompt => self.open_modern_ui_prompt_from_palette(cx),
            PaletteAction::TogglePrivacyCurtain => self.toggle_privacy_curtain(cx),
            PaletteAction::ToggleScreenCaptureProtection => {
                self.toggle_screen_capture_protection(cx);
            }
            PaletteAction::ToggleTerminalCommandBar => {
                self.toggle_terminal_command_bar(cx);
            }
            PaletteAction::RuntimePluginCommand { plugin_id, command } => {
                self.dispatch_native_plugin_command(plugin_id, command, cx);
            }
            PaletteAction::PluginCommandPending => {
                self.command_palette.update(cx, |palette, cx| {
                    palette.set_error(
                        "Plugin command runtime is not available yet.".to_string(),
                        cx,
                    );
                });
            }
        }
        cx.notify();
    }

    pub(super) fn push_command_palette_toast(
        &self,
        title: String,
        description: Option<String>,
        variant: TerminalNoticeVariant,
        cx: &App,
    ) {
        self.push_workspace_notice(
            TerminalNotice {
                title,
                description,
                status_text: None,
                progress: None,
                variant,
            },
            cx,
        );
    }

    pub(super) fn i18n_replace(&self, key: &str, replacements: &[(&str, String)]) -> String {
        let mut text = self.i18n.t(key);
        for (name, value) in replacements {
            text = text.replace(&format!("{{{{{name}}}}}"), value);
        }
        text
    }

    pub(super) fn disconnect_all_ssh_nodes_from_palette(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut root_ids = self.node_router.root_node_ids();
        if root_ids.is_empty() {
            root_ids = self.ssh_nodes.keys().cloned().collect();
        }
        root_ids.sort_by(|left, right| left.0.cmp(&right.0));
        root_ids.dedup();

        self.session_retention.removing_batch = true;
        for node_id in root_ids {
            if self.ssh_nodes.contains_key(&node_id) {
                self.disconnect_ssh_node(&node_id, window, cx);
            }
        }
        self.session_retention.removing_batch = false;
        if !self.sync_session_retention(cx) {
            self.persist_session_tree_snapshot();
        }
    }

    pub(super) fn cancel_all_reconnects_from_palette(&mut self, cx: &mut Context<Self>) {
        self.workspace_runtime
            .update(cx, |runtime, _| runtime.clear_reconnect_queue());
        let active_jobs = self.workspace_runtime.read(cx).active_reconnect_node_ids();
        for node_id in active_jobs {
            self.cancel_reconnect_for_node(&node_id, cx);
        }
    }

    pub(super) fn run_connection_health_check_from_palette(&mut self, cx: &mut Context<Self>) {
        let lifecycles = self
            .workspace_runtime
            .read(cx)
            .terminal_session_lifecycles();
        let (healthy, total) = command_palette_health_counts_from_lifecycles(lifecycles.iter());
        self.sync_host_tools_lifecycle(true, cx);
        self.push_command_palette_toast(
            self.i18n_replace(
                "command_palette.health_result",
                &[
                    ("healthy", healthy.to_string()),
                    ("total", total.to_string()),
                ],
            ),
            None,
            TerminalNoticeVariant::Success,
            cx,
        );
        cx.notify();
    }

    pub(super) fn open_reset_settings_confirm_from_palette(&mut self, cx: &mut Context<Self>) {
        self.overlay.update(cx, |overlay, cx| {
            overlay.open_confirm(WorkspaceOverlayConfirmKind::SettingsReset, cx);
        });
    }

    pub(super) fn begin_settings_reset_confirm_exit(
        &mut self,
        confirmed: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        let delay = oxideterm_gpui_ui::motion::exit_settle_duration(
            &self.tokens,
            oxideterm_gpui_ui::motion::MotionDuration::Control,
        );
        let (started, effect) = self.overlay.update(cx, |overlay, cx| {
            overlay.begin_confirm_exit(confirmed, delay, cx)
        });
        if matches!(effect, Some(WorkspaceOverlayConfirmEffect::ResetSettings)) {
            self.edit_settings(|settings| *settings = PersistedSettings::default(), cx);
        }
        if let Some(WorkspaceOverlayConfirmEffect::ClearCommandHistory { all }) = effect {
            if all {
                self.terminal_history_store.clear();
                for history in self.ssh_terminal_command_histories.values() {
                    history.clear();
                }
            } else if let Some(history) = self.active_command_history(cx) {
                history.clear();
            }
        }
        started
    }

    pub(super) fn render_settings_reset_confirm_dialog(
        &self,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(snapshot) = self.overlay.read(cx).confirm_snapshot() else {
            return div().into_any_element();
        };
        let clear_history = matches!(
            snapshot.kind,
            WorkspaceOverlayConfirmKind::CommandHistoryClear { .. }
        );
        let clear_current = matches!(
            snapshot.kind,
            WorkspaceOverlayConfirmKind::CommandHistoryClear { all: false }
        );
        let title_key = if clear_current {
            "terminal.history.clear_current"
        } else if clear_history {
            "terminal.history.clear_all"
        } else {
            "command_palette.cmd_reset_settings"
        };
        if !clear_history && !matches!(snapshot.kind, WorkspaceOverlayConfirmKind::SettingsReset) {
            return div().into_any_element();
        }
        oxideterm_gpui_ui::confirm::confirm_dialog_with_focus_motion(
            &self.tokens,
            "settings-reset-confirm-motion",
            snapshot.phase,
            ConfirmDialogView {
                variant: ConfirmDialogVariant::Danger,
                title: div().child(self.i18n.t(title_key)).into_any_element(),
                description: Some(
                    div()
                        .child(self.i18n.t(if clear_current {
                            "terminal.history.clear_confirm_current"
                        } else if clear_history {
                            "terminal.history.clear_confirm"
                        } else {
                            "command_palette.confirm_reset_settings"
                        }))
                        .into_any_element(),
                ),
                cancel_label: div()
                    .child(self.i18n.t("common.actions.cancel"))
                    .into_any_element(),
                confirm_label: div().child(self.i18n.t(title_key)).into_any_element(),
            },
            snapshot.focused_action,
            cx.listener(|this, _event, _window, cx| {
                this.begin_settings_reset_confirm_exit(false, cx);
                cx.stop_propagation();
                cx.notify();
            }),
            cx.listener(|this, _event, _window, cx| {
                this.begin_settings_reset_confirm_exit(true, cx);
                cx.stop_propagation();
            }),
        )
    }

    fn record_command_palette_mru(&mut self, id: &str, cx: &mut Context<Self>) {
        if self
            .settings_store
            .settings()
            .command_palette_mru
            .first()
            .is_some_and(|first| first == id)
        {
            return;
        }
        self.settings_store
            .settings_mut()
            .record_command_palette_use(id);
        let task = cx.spawn(async move |weak, cx| {
            Timer::after(Duration::from_millis(300)).await;
            let _ = weak.update(cx, |app, cx| app.flush_palette_mru(cx));
        });
        self.command_palette.update(cx, |model, _| {
            let pending = &mut model.provider.pending_mru;
            pending.retain(|old| old != id);
            pending.insert(0, id.to_owned());
            pending.truncate(self.settings_store.settings().command_palette_mru.len());
            model.provider.mru_task = Some(task);
        });
    }

    pub(super) fn flush_palette_mru(&mut self, cx: &mut App) -> bool {
        let mut saved = true;
        let acknowledged = self.command_palette.update(cx, |model, _| {
            model.provider.mru_task = None;
            let pending = &mut model.provider.pending_mru;
            if pending.is_empty() {
                return false;
            }
            match self.settings_store.save_palette_uses(pending) {
                Ok(acknowledge) => {
                    pending.clear();
                    acknowledge
                }
                Err(_) => {
                    saved = false;
                    tracing::warn!("Failed to save recent command palette entries");
                    false
                }
            }
        });
        if acknowledged {
            self.settings_workspace.update(cx, |settings, _| {
                settings.acknowledge_external_store_state()
            });
        }
        saved
    }

    fn reload_window_from_palette(&mut self, cx: &mut Context<Self>) {
        self.request_restart(cx);
    }

    fn close_other_tabs_from_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(active_tab_id) = self.active_tab_id(cx) else {
            return;
        };
        self.request_group_close(active_tab_id, GroupClose::Others, window, cx);
    }

    fn close_all_tabs_from_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.active_tab_id(cx) {
            self.request_group_close(id, GroupClose::All, window, cx);
        }
    }

    fn open_saved_connection_from_palette(
        &mut self,
        connection_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Route every palette open through the same saved-connection flow as
        // the Sessions table so proxy chains use step-by-step host-key
        // preflight instead of the older direct terminal queue.
        self.open_saved_connection(&connection_id, window, cx);
    }

    fn open_quick_connect_form(
        &mut self,
        username: String,
        host: String,
        port: u16,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.prepare_modal_interaction_boundary(cx);
        let mut form = NewConnectionForm::default();
        form.name = host.clone();
        form.host = host;
        form.port = port.to_string();
        form.username = username;
        form.focused_field = NewConnectionField::Password;
        form.group = self.i18n.t("ssh.form.ungrouped");
        self.update_connection_form_state(cx, |state| state.replace_with_new_form(form));
        self.show_active_input_caret(cx);
        self.needs_active_pane_focus = false;
        window.focus(&self.focus_handle, cx);
        cx.notify();
    }

    pub(super) fn open_ssh_config_alias_from_palette(
        &mut self,
        alias: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let runtime = self.workspace_runtime.read(cx).task_runtime();
        let task = cx.spawn_in(window, async move |workspace, cx| {
            let key = alias.clone();
            let result = runtime
                .spawn_blocking(move || resolve_ssh_config_alias(&key))
                .await
                .map_err(|err| err.to_string())
                .and_then(|r| r.map_err(|err| err.to_string()));
            let _ = workspace.update_in(cx, |this, window, cx| {
                // Do not displace a newer modal, an edited form, or the lock screen.
                if this.app_lock.locked
                    || this.onboarding_disclaimer_locked()
                    || this.connection_form_state(cx).form.is_some()
                    || this.active_window_modal_owner(cx).is_some_and(|owner| {
                        owner != root::modal_owner::ActiveWindowModalOwner::CommandPalette
                            || !this.command_palette.read(cx).is_closing()
                    })
                {
                    return;
                }
                match result {
                    Ok(Some(host)) => match saved_connection_from_ssh_host_with_policy(
                        host,
                        this.settings_store.settings().ssh_config.use_ssh_agent,
                    ) {
                        Ok(conn) => {
                            this.prepare_modal_interaction_boundary(cx);
                            let form =
                                super::session_manager::form_from_saved_connection(&conn, None);
                            this.update_connection_form_state(cx, |state| {
                                state.replace_with_new_form(form);
                            });
                            this.show_active_input_caret(cx);
                            this.needs_active_pane_focus = false;
                            window.focus(&this.focus_handle, cx);
                        }
                        Err(error) => {
                            this.set_command_palette_error(error.to_string(), cx);
                        }
                    },
                    Ok(None) => {
                        this.set_command_palette_error(
                            this.i18n
                                .t("command_palette.quick_connect_alias_not_found")
                                .replace("{{alias}}", &alias),
                            cx,
                        );
                    }
                    Err(error) => {
                        let message = this
                            .i18n
                            .t("command_palette.quick_connect_resolve_failed")
                            .replace("{{alias}}", &alias);
                        this.set_command_palette_error(format!("{message}: {error}"), cx);
                    }
                }
                cx.notify();
            });
        });
        self.command_palette
            .update(cx, |palette, _| palette.provider.alias_task = Some(task));
    }

    fn set_command_palette_error(&mut self, error: String, cx: &mut Context<Self>) {
        self.command_palette
            .update(cx, |palette, cx| palette.set_error(error, cx));
    }

    fn step_terminal_theme(&mut self, forward: bool, cx: &mut Context<Self>) {
        if let Some(next_theme) = oxideterm_gpui_settings_view::next_terminal_theme(
            self.settings_store.settings(),
            forward,
        ) {
            self.edit_settings(|settings| settings.terminal.theme = next_theme, cx);
        }
    }

    fn ranked_command_palette_items(&self, cx: &Context<Self>) -> Results {
        let results = self.palette_results(cx);
        self.command_palette.read(cx).reconcile_selection(&results);
        results
    }

    fn palette_results(&self, cx: &Context<Self>) -> Results {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let model = self.command_palette.read(cx);
        let query = model.query();
        let settings = self.settings_store.settings();
        match model.content() {
            PaletteContent::BackgroundTasks => {
                return PaletteResults::new(
                    desktop::background_items(query, self.background_task_choices(cx)),
                    query,
                );
            }
            PaletteContent::QuickBarCategories => {
                return PaletteResults::new(
                    desktop::category_items(
                        query,
                        settings.terminal.command_bar.quick_bar_category.as_deref(),
                        &self.terminal.read(cx).quick_commands.store.commands,
                        self.quick_bar_category_choices(cx),
                    ),
                    query,
                );
            }
            PaletteContent::TabScopes => {
                return PaletteResults::new(
                    desktop::scope_items(
                        query,
                        self.tab_host.read(cx).scope(),
                        self.tab_scope_counts(cx),
                        self.tab_scope_choices(cx),
                    ),
                    query,
                );
            }
            _ => {}
        }
        let mode = model.mode();
        let commands = Source::Commands.includes(mode);
        let mut bindings = DefaultHasher::new();
        if commands {
            for pair in &settings.keybindings.overrides {
                pair.hash(&mut bindings);
            }
        }
        let manager = self.connections.session_manager.read(cx);
        desktop::Catalog {
            i18n: &self.i18n,
            tabs: self.tabs(cx),
            active_tab_id: self.active_tab_id(cx),
            sftp_console_enabled: settings.sftp.console_enabled,
            auto_load_hosts: settings.ssh_config.auto_load_hosts,
            sftp_disabled: commands
                && self
                    .embedded_sftp
                    .bound_node()
                    .or(self.active_ssh_node_id.as_ref())
                    .is_some_and(|node| !self.node_allows_sftp(node)),
            kermit_available: commands
                && self
                    .active_pane(cx)
                    .is_some_and(|pane| pane.read(cx).can_start_manual_kermit_transfer()),
            quick_commands: &self.terminal.read(cx).quick_commands.store,
            target: Source::Quick
                .includes(mode)
                .then(|| self.active_pane_id(cx))
                .flatten()
                .and_then(|id| self.quick_command_context_for_pane(id, cx)),
            shortcut: &|id| self.palette_shortcut(id),
            plugin_shortcut: &|keybinding| {
                crate::keybindings::plugin_action_definition(keybinding)
                    .and_then(|definition| {
                        crate::keybindings::effective_combo(
                            &definition,
                            &self.settings_store.settings().keybindings.overrides,
                            crate::keybindings::KeybindingSide::current(),
                        )
                    })
                    .map(|combo| crate::keybindings::format_combo(&combo))
            },
        }
        .rank(
            model,
            &settings.command_palette_mru,
            &self.connection_store,
            Source::Saved
                .includes(mode)
                .then(|| self.forwarding_service.registry().saved_store())
                .flatten(),
            &manager.discovery_entries,
            manager.discovery_revision,
            self.plugin_entity.read(cx).registry().contributions(),
            bindings.finish(),
        )
    }
    fn palette_shortcut(&self, action_id: &str) -> Option<String> {
        crate::keybindings::action_definition(action_id).and_then(|definition| {
            crate::keybindings::effective_combo(
                definition,
                &self.settings_store.settings().keybindings.overrides,
                crate::keybindings::KeybindingSide::current(),
            )
            .map(|combo| crate::keybindings::format_combo(&combo))
        })
    }
    fn palette_frame(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> palette::PaletteFrame<PaletteAction> {
        let ranked_items = self.ranked_command_palette_items(cx);

        let palette: CommandPaletteView = self.command_palette.read(cx).view();
        let preview_selected = desktop::preview_selected(
            &ranked_items,
            self.command_palette.read(cx).selected_index(),
        );
        let target = WorkspaceImeTarget::CommandPalette;
        let field = palette::query_input(
            &self.tokens,
            &self.i18n,
            &palette,
            &self.text_input_anchors.viewport(target.anchor_id()),
            self.input_caret.visible(),
            self.ime_selected_range_for_target(target, cx),
            self.ime_active_offset_for_target(target, cx),
            self.marked_text_for_target(target, cx),
        );
        let input = self
            .text_input_with_workspace_ime(target, field, |_, _| {}, cx)
            .into_any_element();
        let scope_counts = (palette.content == PaletteContent::TabScopes).then(|| {
            let host = self.tab_host.read(cx);
            format!(
                "{}/{}",
                host.main_tabs().count(),
                host.unfiltered_main_tabs().count()
            )
        });
        let anchor = (palette.content == PaletteContent::TabScopes)
            .then(|| {
                self.select_anchors
                    .get(&SelectAnchorId::TitlebarTabScope)
                    .map(|anchor| anchor.bounds)
            })
            .flatten();
        palette::PaletteFrame {
            tokens: self.tokens,
            i18n: self.i18n.clone(),
            mono_font: settings_mono_font_family(self.settings_store.settings()),
            selected: self.command_palette.read(cx).selected_index(),
            preview_selected,
            ranked_items,
            palette,
            titlebar_height: self.window_titlebar_height(window),
            scope_counts,
            anchor,
            input,
        }
    }
    pub(super) fn palette_surface(
        model: &Entity<CommandPaletteEntity>,
        cx: &mut Context<Self>,
    ) -> Entity<palette::ShellPalette<PaletteAction>> {
        let host = cx.weak_entity();
        let actions = host.clone();
        cx.new(|cx| {
            palette::ShellPalette::new(
                model,
                move |window, cx| {
                    host.update(cx, |app, cx| app.palette_frame(window, cx))
                        .ok()
                },
                Rc::new(move |request, window, cx| {
                    let _ = actions
                        .update(cx, |app, cx| app.palette_request(request, None, window, cx));
                }),
                cx,
            )
        })
    }

    pub(super) fn render_shortcuts_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        ShortcutFrame {
            tokens: self.tokens,
            i18n: self.i18n.clone(),
            mono_font: settings_mono_font_family(self.settings_store.settings()),
            visible: self.shortcuts_modal.presence.phase() == ExitPhase::Visible,
            motion_generation: self.shortcuts_modal.motion_generation,
            scroll_handle: self.shortcuts_modal.scroll_handle.clone(),
            host: Box::new(ShortcutWindow(cx.weak_entity())),
        }
        .dialog(&self.shortcuts_modal.query, |id| self.palette_shortcut(id))
        .into_any_element()
    }
}
fn command_palette_health_counts_from_lifecycles<'a>(
    lifecycles: impl IntoIterator<Item = &'a TerminalLifecycle>,
) -> (usize, usize) {
    let mut total = 0usize;
    let mut healthy = 0usize;
    for lifecycle in lifecycles {
        total = total.saturating_add(1);
        // Tauri command palette counts QuickHealthCheck::Healthy values from
        // getAllHealthStatus(), whose keys are active terminal session ids.
        // Native has no separate HealthTracker owner, so Running terminal
        // endpoint sessions are the closest equivalent public health signal.
        if lifecycle.is_running() {
            healthy = healthy.saturating_add(1);
        }
    }
    (healthy, total)
}

#[cfg(test)]
mod panel_layout_tests {
    use super::*;
    use gpui::TestAppContext;
    use oxideterm_remote_desktop::RemoteDesktopProtocol;
    use oxideterm_workspace::parse_command_palette_query;

    use super::super::session_manager::SessionManagerOpenTarget;
    use oxideterm_gpui_shell::palette::model::{
        PaletteSection, rank_palette_section, section_label_key,
    };
    #[gpui::test]
    async fn saved_rdp_open_and_ssh_config_search_use_existing_palette_flows(
        cx: &mut TestAppContext,
    ) {
        let executable = std::env::current_exe().unwrap();
        let fixture_key = "OXIDETERM_PALETTE_TEST_DIR";
        let Some(fixture_dir) = std::env::var_os(fixture_key) else {
            // Workspace storage is process-wide; keep the fixture out of the user's profile.
            let directory = tempfile::tempdir_in(executable.parent().unwrap()).unwrap();
            let child = directory.path().join(executable.file_name().unwrap());
            std::fs::hard_link(&executable, &child).unwrap();
            std::fs::write(directory.path().join("portable"), []).unwrap();
            let output = std::process::Command::new(child)
                .arg(cx.test_function_name().unwrap())
                .arg("--nocapture")
                .env(fixture_key, directory.path())
                .env_remove("APPIMAGE")
                .current_dir(directory.path())
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}\n{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            return;
        };
        let settings_path = default_settings_path();
        assert!(settings_path.starts_with(PathBuf::from(fixture_dir)));
        let mut settings = SettingsStore::load_from_path(&settings_path).unwrap();
        settings.settings_mut().onboarding_completed = true;
        settings.settings_mut().ssh_config.auto_load_hosts = false;
        settings.settings_mut().onboarding_completed = true;
        settings.save().unwrap();
        cx.executor().allow_parking();
        let (shell, cx) = cx.add_window_view(|window, cx| {
            let workspace = cx.new(|cx| WorkspaceApp::new(window, cx, None, None).unwrap());
            WorkspaceWindowShell::new(workspace, window, cx)
        });
        let workspace = shell.read_with(cx, |shell, _| shell.session_entity());
        let hosts = [oxideterm_connections::SshConfigHost {
            alias: "prod".into(),
            hostname: Some("db.example".into()),
            user: Some("operator".into()),
            ..Default::default()
        }];
        workspace.update(cx, |workspace, _| {
            workspace.settings_store.settings_mut().ssh_config.auto_load_hosts = true;
            for (locale, query, detail) in [
                (oxideterm_i18n::Locale::En, "#prod ssh config", "SSH Config host operator@db.example:22"),
                (oxideterm_i18n::Locale::ZhCn, "#prod SSH 配置", "SSH 配置主机 operator@db.example:22"),
            ] {
                workspace.i18n.set_locale(locale);
                let (_, query) = parse_command_palette_query(query);
                let results = rank_palette_section(desktop::ssh_config_items(&workspace.i18n,workspace.settings_store.settings().ssh_config.auto_load_hosts,&hosts), &query);
                assert_eq!(results.iter().map(|result| result.item.id.as_str()).collect::<Vec<_>>(), vec!["ssh-config:prod"]);
                assert_eq!(results[0].item.detail.as_deref(), Some(detail));
                assert_eq!(results[0].score, 1.0);
                assert!(matches!(&results[0].item.action, PaletteAction::QuickConnectAlias(alias) if alias == "prod"));
            }
        });
        let discovered = oxideterm_discovery::CatalogEntry {
            row_id: "discovery:4:west42".into(),
            source_id: "west".into(),
            target_id: "42".into(),
            label: "Palette Desktop".into(),
            source_name: "West".into(),
            scope: Some("databases".into()),
            detail: Some("10.2.3.4".into()),
            tags: vec!["sql".into()],
            group_paths: [["Prod", "DB/A"].as_slice(), &["Duty"]]
                .map(|path| {
                    path.iter()
                        .map(|label| oxideterm_discovery::DiscoveryGroupSegment {
                            id: format!("internal-{label}"),
                            label: (*label).to_owned(),
                        })
                        .collect()
                })
                .to_vec(),
        };
        cx.update(|window, cx| workspace.update(cx, |workspace, cx| {
            workspace.settings_store.settings_mut().ssh_config.auto_load_hosts = false;
            workspace.connection_store.upsert_remote_desktop_profile(
                oxideterm_connections::SaveRemoteDesktopProfileRequest {
                    pre_connect_command: None,
                    id: Some("palette-rdp".into()),
                    name: "Palette Desktop".into(),
                    protocol: RemoteDesktopProtocol::Rdp,
                    host: "desktop.example".into(),
                    port: 3390,
                    username: Some("operator".into()),
                    ssh_gateway_connection_id: Some("gateway-profile".into()),
                    ..Default::default()
                }
            ).unwrap();
            workspace.connections.session_manager.update(cx, |manager, cx| {
                manager.update_discovery(vec![discovered], vec![], cx);
            });
            for query in ["Palette Desktop", "#Palette Desktop"] {
                workspace.open_command_palette(window, cx);
                workspace.command_palette.update(cx, |palette, cx| {
                    palette.push_query_text(query, cx)
                });
                let matches = workspace.ranked_command_palette_items(cx);
                let headings = matches.iter().map(|row| &row.item)
                    .filter(|item| item.label == "Palette Desktop")
                    .map(|item| (item.id.as_str(), section_label_key(item.section)))
                    .collect::<Vec<_>>();
                assert_eq!(
                    headings,
                    [
                        ("remote-desktop-profile:palette-rdp", "command_palette.section_connections"),
                        ("discovery:4:west42", "settings_view.discovery.title"),
                    ],
                    "{query}"
                );
            }
            for query in ["#Palette Desktop databases", "#Duty", "#DB/A", "#10.2.3.4"] {
                workspace.open_command_palette(window, cx);
                workspace.command_palette.update(cx, |palette, cx| {
                    palette.push_query_text(query, cx)
                });
                let results = workspace.ranked_command_palette_items(cx);
                let [row] = &results[..] else {
                    panic!("expected only the discovered database")
                };
                let target = &row.item;
                assert_eq!(target.detail.as_deref(), Some("West · databases · 10.2.3.4 · sql · Prod › DB/A · Duty"));
                let frame = workspace.palette_frame(window, cx);
                assert!(frame.preview_selected);
                assert!(Rc::ptr_eq(&frame.ranked_items, &results));
                assert!(matches!(
                    &target.action,
                    PaletteAction::OpenSavedProfile(SessionManagerOpenTarget::Discovery((source, target)))
                        if source == "west" && target == "42"
                ));
            }
            workspace.toggle_privacy_mode(cx);
            let hidden = workspace.palette_frame(window, cx);
            assert_eq!(hidden.ranked_items[0].item.id, "discovery:4:west42");
            assert!(!hidden.ranked_items[0].item.detail.as_deref().unwrap().contains("10.2.3.4"));
            workspace.toggle_privacy_mode(cx);
            workspace.open_command_palette(window, cx);
            workspace.command_palette.update(cx, |palette, cx| palette.push_query_text("#desktop.example", cx));
            let results = workspace.ranked_command_palette_items(cx);
            assert_eq!(results.iter().map(|row| row.item.id.as_str()).collect::<Vec<_>>(), vec!["remote-desktop-profile:palette-rdp"]);
            workspace.handle_command_palette_key(&KeyDownEvent{keystroke:gpui::Keystroke::parse("enter").unwrap(),is_held:false,prefer_character_input:false},window,cx);
        }));
        // Credential lookup completes outside the window update that handled Enter.
        let flow = workspace.read_with(cx, |workspace, _| workspace.connections.flow.clone());
        cx.condition(&flow, |flow, _| flow.form.form.is_some())
            .await;
        cx.update(|window, cx| workspace.update(cx, |workspace, cx| {
            let form = workspace.connection_form_state(cx).form.as_ref().expect("missing RDP password opens the existing connection form");
            assert_eq!(form.transport, crate::workspace::new_connection::NewConnectionTransport::Rdp);
            assert_eq!(form.host, "desktop.example");
            assert_eq!(form.port, "3390");
            assert_eq!(form.username, "operator");
            assert_eq!(form.remote_desktop_profile_id.as_deref(), Some("palette-rdp"));
            assert_eq!(form.remote_desktop_ssh_gateway_connection_id.as_deref(), Some("gateway-profile"));
            assert_eq!(form.focused_field, NewConnectionField::Password);
            assert_eq!(form.error.as_deref(), Some(workspace.i18n.t("modals.new_connection.remote_desktop_password_required").as_str()));
            workspace.open_command_palette(window, cx);
            let initial_items = workspace.ranked_command_palette_items(cx);
            let recent = initial_items.iter().filter(|result| result.item.section == PaletteSection::Recent).collect::<Vec<_>>();
            assert_eq!(recent.iter().map(|r| r.item.id.as_str()).collect::<Vec<_>>(), vec!["remote-desktop-profile:palette-rdp"]);
            assert!(matches!(&recent[0].item.action, PaletteAction::OpenSavedProfile(SessionManagerOpenTarget::RemoteDesktop(id)) if id == "palette-rdp"));
            assert!(
                !initial_items
                    .iter()
                    .any(|result| result.item.section == PaletteSection::Connections && result.item.id == "remote-desktop-profile:palette-rdp"),
                "MRU item should not repeat inside its home section when query is empty"
            );
        }));
    }
}
