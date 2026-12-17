use super::session_manager::{
    SessionManagerDisplayItem, SessionManagerOpenTarget, saved_session_manager_items,
};
use super::*;
mod entity;
use entity::DesktopPalette;

pub(in crate::workspace) use entity::CommandPaletteEntity;
use oxideterm_connections::{resolve_ssh_config_alias, saved_connection_from_ssh_host};
use oxideterm_gpui_settings_view::{OXIDE_THEME_IDS, built_in_theme_exists, is_oxide_theme};
use oxideterm_gpui_shell::palette::CommandPaletteView;
use oxideterm_gpui_shell::tabs::GroupClose;
use oxideterm_gpui_ui::modal::{
    TauriBackdropRole, dialog_content, overlay_content_boundary, rounded_shell_child_radius,
    staged_overlay_root, staged_overlay_scrim,
};
use oxideterm_gpui_ui::motion::{ExitPhase, MotionDuration};
use oxideterm_remote_desktop::{RemoteDesktopConnectionProfile, RemoteDesktopProtocol};
use oxideterm_ssh_launch::{format_user_host_port_target, parse_explicit_user_host_port_target};
use oxideterm_theme::BUILT_IN_THEMES;
use oxideterm_workspace::{command_palette_match, parse_command_palette_query};
use std::borrow::Cow;

const SHORTCUTS_MODAL_LIST_MAX_HEIGHT: f32 = 420.0;
const SHORTCUTS_MODAL_VIRTUAL_ROW_HEIGHT: f32 = 32.0;
const SHORTCUTS_MODAL_VIRTUAL_OVERSCAN: usize = 8; // Tauri shortcuts modal uses the same command-row rhythm.
use oxideterm_gpui_shell::palette::{self, PaletteContent, ShellPaletteRequest, model::*};
type PaletteItem = palette::model::PaletteItem<PaletteAction>;
type RankedItem = palette::model::RankedItem<PaletteAction>;

#[derive(Clone)]
pub(super) enum PaletteAction {
    SelectQuickBarCategory(Option<String>),
    RunQuickCommand(String),
    SelectTabScope(tabs::TabScope),
    BackgroundTask(background_tasks::BackgroundTaskTarget),
    Keybinding(&'static str),
    ActivateTab(TabId),
    OpenSavedConnection(String),
    OpenSavedLocalTerminal(String),
    OpenSavedProfile(SessionManagerOpenTarget),
    QuickConnectHost {
        username: String,
        host: String,
        port: u16,
    },
    QuickConnectAlias(String),
    OpenTelnetTerminal,
    OpenSerialTerminal,
    DeployPublicKey,
    OpenRemoteDesktopPreview(RemoteDesktopProtocol),
    OpenRemoteDesktopConnection(RemoteDesktopConnectionProfile),
    Sidebar(SidebarSection),
    OpenSftp,
    OpenSftpConsole,
    OpenSavedConnections,
    OpenSessionManager,
    OpenRuntime(ConnectionRuntimeSection),
    OpenTopology,
    OpenPluginManager,
    OpenCloudSync,
    ManageTerminalTriggers,
    ReloadWindow,
    CloseTab,
    CloseOtherTabs,
    CloseAllTabs,
    DisconnectAll,
    ReconnectAll,
    CancelReconnect,
    HealthCheck,
    ResetPanes,
    DetachTerminal,
    CleanupDead,
    ResetSettings,
    ThemeNext(bool),
    CursorStyle(SettingsCursorStyle),
    ToggleTerminalPerformance,
    ToggleTerminalLongLineView,
    KermitUpload,
    KermitReceive,
    ShowWelcome,
    ShowVersionMigration,
    RuntimePluginCommand {
        plugin_id: String,
        command: String,
    },
    PluginCommandPending,
}

type PaletteExecution = palette::PaletteExecution<PaletteAction>;

fn quick_command_category_lucide_icon(icon: quick_commands::QuickCommandIcon) -> LucideIcon {
    match icon {
        quick_commands::QuickCommandIcon::Terminal => LucideIcon::Terminal,
        quick_commands::QuickCommandIcon::Server => LucideIcon::Server,
        quick_commands::QuickCommandIcon::Folder => LucideIcon::Folder,
        quick_commands::QuickCommandIcon::Docker => LucideIcon::Server,
        quick_commands::QuickCommandIcon::Zap => LucideIcon::Zap,
    }
}

#[derive(Clone)]
struct CommandSpec {
    id: &'static str,
    label_key: Cow<'static, str>,
    icon: LucideIcon,
    shortcut_action: Option<&'static str>,
    action: PaletteAction,
}

#[derive(Clone)]
enum ShortcutsModalVirtualRow {
    Heading(String),
    Row {
        row: ShortcutModalRow,
        show_separator: bool,
    },
    Empty,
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
        let existing_names = self.command_palette_existing_connection_names();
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
        let existing_names = self.command_palette_existing_connection_names();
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
        self.shortcuts_modal.exit_task = None;
        self.shortcuts_modal.presence.reopen();
        if !self.shortcuts_modal.open {
            self.shortcuts_modal.motion_generation =
                self.shortcuts_modal.motion_generation.wrapping_add(1);
        }
        self.shortcuts_modal.open = true;
        self.shortcuts_modal.query.clear();
        self.shortcuts_modal.scroll_handle = UniformListScrollHandle::new();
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
        if self.shortcuts_modal.presence.finish_exit(generation) {
            self.shortcuts_modal.open = false;
            self.shortcuts_modal.query.clear();
            self.shortcuts_modal.exit_task = None;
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
        if let Some(request) = palette::key_request(
            &event.keystroke,
            palette.query(),
            palette.selected_index(),
            || self.ranked_command_palette_items(cx),
        ) {
            let reveal = matches!(request, ShellPaletteRequest::Select(_));
            self.palette_request(request, window, cx);
            if reveal {
                self.scroll_selected_command_palette_item_into_view(cx);
            }
        }
    }

    fn palette_request(
        &mut self,
        request: ShellPaletteRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.command_palette.read(cx).is_open() || self.command_palette.read(cx).is_closing() {
            return;
        }
        match request {
            ShellPaletteRequest::Execute(id) => {
                if let Some(item) = self
                    .filtered_command_palette_items(cx)
                    .into_iter()
                    .find(|item| item.id == id)
                {
                    self.execute_command_palette_item(item, window, cx);
                }
            }
            ShellPaletteRequest::Close => self.close_command_palette(cx),
            ShellPaletteRequest::Select(index) => {
                self.command_palette
                    .update(cx, |p, cx| p.set_selected_index(Some(index), cx));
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
                    .embedded_sftp_node_id
                    .clone()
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
            PaletteAction::Sidebar(section) => {
                self.request(ShellRequest::Select(section), window, cx)
            }
            PaletteAction::OpenSftp => {
                // SFTP follows the configured presentation preference; it is
                // no longer represented by an independent sidebar section.
                if let Some(node_id) = self
                    .embedded_sftp_node_id
                    .clone()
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
                    .embedded_sftp_node_id
                    .clone()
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

        let mut disconnected = 0usize;
        for node_id in root_ids {
            if self.ssh_nodes.contains_key(&node_id) {
                self.disconnect_ssh_node(&node_id, window, cx);
                disconnected += 1;
            }
        }

        let _ = disconnected;
    }

    pub(super) fn cancel_all_reconnects_from_palette(&mut self, cx: &mut Context<Self>) {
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
        self.settings_store
            .settings_mut()
            .record_command_palette_use(id);
        let _ = self.settings_store.save();
        self.settings_workspace.update(cx, |settings, _cx| {
            settings.acknowledge_external_store_state()
        });
    }

    fn reload_window_from_palette(&mut self, cx: &mut Context<Self>) {
        // Tauri's window.location.reload() recreates volatile tabs and runtime
        // ids. In GPUI the closest application-level equivalent is restart().
        cx.restart();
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
        match resolve_ssh_config_alias(&alias) {
            Ok(Some(host)) => match saved_connection_from_ssh_host(host) {
                Ok(conn) => {
                    self.prepare_modal_interaction_boundary(cx);
                    let form = super::session_manager::form_from_saved_connection(&conn, None);
                    self.update_connection_form_state(cx, |state| {
                        state.replace_with_new_form(form);
                    });
                    self.show_active_input_caret(cx);
                    self.needs_active_pane_focus = false;
                    window.focus(&self.focus_handle, cx);
                }
                Err(error) => {
                    self.set_command_palette_error(error.to_string(), cx);
                }
            },
            Ok(None) => {
                self.set_command_palette_error(
                    self.i18n
                        .t("command_palette.quick_connect_alias_not_found")
                        .replace("{{alias}}", &alias),
                    cx,
                );
            }
            Err(error) => {
                let message = self
                    .i18n
                    .t("command_palette.quick_connect_resolve_failed")
                    .replace("{{alias}}", &alias);
                self.set_command_palette_error(format!("{message}: {error}"), cx);
            }
        }
        cx.notify();
    }

    fn set_command_palette_error(&mut self, error: String, cx: &mut Context<Self>) {
        self.command_palette
            .update(cx, |palette, cx| palette.set_error(error, cx));
    }

    fn step_terminal_theme(&mut self, forward: bool, cx: &mut Context<Self>) {
        let settings = self.settings_store.settings();
        let mut theme_ids = settings.custom_themes.keys().cloned().collect::<Vec<_>>();
        theme_ids.sort();
        for &theme_id in OXIDE_THEME_IDS {
            if built_in_theme_exists(theme_id) {
                theme_ids.push(theme_id.to_string());
            }
        }
        let mut classic = BUILT_IN_THEMES
            .iter()
            .filter(|theme| !is_oxide_theme(theme.id))
            .map(|theme| theme.id.to_string())
            .collect::<Vec<_>>();
        classic.sort();
        theme_ids.extend(classic);
        if theme_ids.is_empty() {
            return;
        }
        let current = self.settings_store.settings().terminal.theme.clone();
        let index = theme_ids
            .iter()
            .position(|candidate| candidate == &current)
            .unwrap_or(0);
        let next_index = if forward {
            (index + 1) % theme_ids.len()
        } else if index == 0 {
            theme_ids.len() - 1
        } else {
            index - 1
        };
        let next_theme = theme_ids[next_index].clone();
        self.edit_settings(|settings| settings.terminal.theme = next_theme, cx);
    }

    pub(super) fn selected_palette_item_id(&self, cx: &Context<Self>) -> Option<String> {
        let palette = self.command_palette.read(cx);
        if !palette.is_open() || palette.content() != PaletteContent::Commands {
            return None;
        }
        let ranked = self.ranked_command_palette_items(cx);
        palette.selected_item_id(&ranked).map(str::to_owned)
    }

    pub(super) fn restore_palette_item(&self, id: &str, cx: &mut Context<Self>) {
        let items = self.ranked_command_palette_items(cx);
        self.command_palette.update(cx, |palette, cx| {
            palette.restore_item_selection(id, &items, cx)
        });
    }

    fn filtered_command_palette_items(&self, cx: &Context<Self>) -> Vec<PaletteItem> {
        self.ranked_command_palette_items(cx)
            .into_iter()
            .map(|ranked| ranked.item)
            .collect()
    }

    fn ranked_command_palette_items(&self, cx: &Context<Self>) -> Vec<RankedItem> {
        if self.command_palette.read(cx).content() == PaletteContent::BackgroundTasks {
            let query = self.command_palette.read(cx).query();
            return self
                .background_task_choices(cx)
                .into_iter()
                .filter_map(|(target, label, detail, icon)| {
                    let value = format!("{label} {detail}");
                    let matched = command_palette_match(&label, &value, query)?;
                    let section = match &target {
                        background_tasks::BackgroundTaskTarget::Transfer(_) => {
                            PaletteSection::Transfers
                        }
                        background_tasks::BackgroundTaskTarget::Reconnect(_) => {
                            PaletteSection::Reconnects
                        }
                    };
                    let id = match &target {
                        background_tasks::BackgroundTaskTarget::Transfer(id) => {
                            format!("background-transfer:{id}")
                        }
                        background_tasks::BackgroundTaskTarget::Reconnect(node) => {
                            format!("background-reconnect:{}", node.0)
                        }
                    };
                    Some(RankedItem {
                        score: matched.score,
                        highlights: matched.highlights,
                        item: PaletteItem {
                            id,
                            label,
                            section,
                            icon,
                            detail: Some(detail),
                            shortcut: None,
                            count: None,
                            active: false,
                            value,
                            action: PaletteAction::BackgroundTask(target),
                            disabled: false,
                        },
                    })
                })
                .collect();
        }
        if self.command_palette.read(cx).content() == PaletteContent::QuickBarCategories {
            let query = self.command_palette.read(cx).query();
            let active_category = self
                .settings_store
                .settings()
                .terminal
                .command_bar
                .quick_bar_category
                .as_deref();
            let quick_commands = &self.terminal.read(cx).quick_commands.store.commands;
            return self
                .quick_bar_category_choices(cx)
                .into_iter()
                .enumerate()
                .filter_map(|(index, (id, label, icon))| {
                    let matched = command_palette_match(&label, &label, query)?;
                    let count = match id.as_deref() {
                        Some(cat_id) => quick_commands
                            .iter()
                            .filter(|cmd| cmd.category == cat_id)
                            .count(),
                        None => quick_commands.len(),
                    };
                    let active = id.as_deref() == active_category;
                    Some(RankedItem {
                        score: matched.score,
                        highlights: matched.highlights,
                        item: PaletteItem {
                            id: format!("quick-bar-category-{index}"),
                            value: label.clone(),
                            label,
                            icon,
                            detail: None,
                            section: PaletteSection::Commands,
                            shortcut: None,
                            count: Some(count.to_string()),
                            active,
                            action: PaletteAction::SelectQuickBarCategory(id),
                            disabled: false,
                        },
                    })
                })
                .collect();
        }
        if self.command_palette.read(cx).content() == PaletteContent::TabScopes {
            let query = self.command_palette.read(cx).query();
            let active_scope = self.tab_host.read(cx).scope().clone();
            let (total_tabs, scope_counts) = self.tab_scope_counts(cx);
            return self
                .tab_scope_choices(cx)
                .into_iter()
                .enumerate()
                .filter_map(|(index, (scope, label, detail))| {
                    let value = format!("{label} {}", detail.as_deref().unwrap_or_default());
                    let matched = command_palette_match(&label, &value, query)?;
                    let icon = match &scope {
                        tabs::TabScope::All => LucideIcon::Layers,
                        tabs::TabScope::Affinity(tabs::TabAffinity::Global) => {
                            LucideIcon::AppWindow
                        }
                        tabs::TabScope::Affinity(tabs::TabAffinity::LocalTerminal) => {
                            LucideIcon::Terminal
                        }
                        _ => LucideIcon::Server,
                    };
                    let count = match &scope {
                        tabs::TabScope::All => total_tabs,
                        tabs::TabScope::Affinity(affinity) => {
                            scope_counts.get(affinity).copied().unwrap_or(0)
                        }
                    };
                    let active = scope == active_scope;
                    Some(RankedItem {
                        score: matched.score,
                        highlights: matched.highlights,
                        item: PaletteItem {
                            id: format!("tab-scope-{index}"),
                            label,
                            detail,
                            icon,
                            section: if index < 3 {
                                PaletteSection::Commands
                            } else {
                                PaletteSection::Connections
                            },
                            shortcut: None,
                            count: Some(count.to_string()),
                            active,
                            value,
                            action: PaletteAction::SelectTabScope(scope),
                            disabled: false,
                        },
                    })
                })
                .collect();
        }
        let (raw_query, ssh_config_hosts) = {
            let palette = self.command_palette.read(cx);
            (palette.query().to_string(), palette.ssh_config_hosts())
        };
        let (mode, query) = parse_command_palette_query(&raw_query);
        let command_items = self.command_palette_command_items(cx);
        let quick_command_items = self.command_palette_quick_command_items(mode, cx);
        let session_items = self.command_palette_session_items(cx);
        let mut connection_items = Self::command_palette_connection_items(
            &self.connection_store,
            self.saved_ssh_tunnels(),
        );
        connection_items.extend(self.command_palette_ssh_config_items(&ssh_config_hosts));
        connection_items.extend(Self::command_palette_discovery_items(
            &self.connections.session_manager.read(cx).discovery_entries,
        ));
        let plugin_items = self.command_palette_plugin_items(cx);
        let help_items = self.command_palette_help_items();

        rank_commands(
            mode,
            &query,
            self.quick_connect_item(&query),
            &self.settings_store.settings().command_palette_mru,
            command_items,
            quick_command_items,
            session_items,
            connection_items,
            plugin_items,
            help_items,
        )
    }

    fn quick_connect_item(&self, query: &str) -> Option<PaletteItem> {
        if query.is_empty() || query.contains(char::is_whitespace) {
            return None;
        }
        if let Some(profile) = RemoteDesktopConnectionProfile::parse_quick_connect(query) {
            let target = profile.quick_connect_target();
            return Some(PaletteItem {
                id: format!("quick_remote_desktop:{target}"),
                label: self.quick_connect_label(&target),
                section: PaletteSection::QuickConnect,
                icon: LucideIcon::Monitor,
                detail: None,
                shortcut: None,
                count: None,
                active: false,
                value: format!("quick_remote_desktop {target}"),
                action: PaletteAction::OpenRemoteDesktopConnection(profile),
                disabled: false,
            });
        }
        if let Some((username, host, port)) = parse_explicit_user_host_port_target(query) {
            let target = format_user_host_port_target(&username, &host, port);
            return Some(PaletteItem {
                id: "quick_connect".to_string(),
                label: self.quick_connect_label(&target),
                section: PaletteSection::QuickConnect,
                icon: LucideIcon::Zap,
                detail: None,
                shortcut: None,
                count: None,
                active: false,
                value: format!("quick_connect {target}"),
                action: PaletteAction::QuickConnectHost {
                    username,
                    host,
                    port,
                },
                disabled: false,
            });
        }
        None
    }

    fn command_palette_command_items(&self, cx: &App) -> Vec<PaletteItem> {
        let sftp_console_enabled = self.settings_store.settings().sftp.console_enabled;
        let kermit_available = self
            .active_pane(cx)
            .is_some_and(|pane| pane.read(cx).can_start_manual_kermit_transfer());
        command_palette_specs()
            .into_iter()
            .filter(|spec| match spec.action {
                PaletteAction::OpenSftpConsole => sftp_console_enabled,
                PaletteAction::KermitUpload | PaletteAction::KermitReceive => kermit_available,
                _ => true,
            })
            .map(|spec| self.command_palette_spec_item(spec, PaletteSection::Commands))
            .collect()
    }

    fn command_palette_quick_command_items(
        &self,
        mode: oxideterm_workspace::CommandPaletteMode,
        cx: &App,
    ) -> Vec<PaletteItem> {
        let target = self
            .active_pane_id(cx)
            .and_then(|pane_id| self.quick_command_context_for_pane(pane_id, cx));
        // Only surface disabled quick commands when the user explicitly enters `!` mode
        // outside a terminal tab so global search on non-terminal views stays clean.
        if target.is_none() && mode != oxideterm_workspace::CommandPaletteMode::QuickCommands {
            return Vec::new();
        }
        let store = &self.terminal.read(cx).quick_commands.store;
        let categories_by_id = store
            .categories
            .iter()
            .map(|category| {
                (
                    category.id.as_str(),
                    (category.name.as_str(), category.icon),
                )
            })
            .collect::<HashMap<_, _>>();
        let text_only_badge = self.i18n.t("terminal.quick_commands.text_only_badge");
        store
            .commands
            .iter()
            .filter(|command| {
                target.as_ref().is_none_or(|target| {
                    oxideterm_quick_commands::quick_command_available_for_target(command, target)
                })
            })
            .map(|command| {
                let (category_name, icon) = categories_by_id
                    .get(command.category.as_str())
                    .copied()
                    .map(|(name, icon)| (name, quick_command_category_lucide_icon(icon)))
                    .unwrap_or(("", LucideIcon::Terminal));
                let detail = command
                    .command
                    .replace("\r\n", " ")
                    .replace(['\r', '\n'], " ");
                let value = format!(
                    "{} {} {} {}",
                    command.name,
                    category_name,
                    command.description.as_deref().unwrap_or_default(),
                    detail
                );
                PaletteItem {
                    id: format!("quick_command:{}", command.id),
                    label: command.name.clone(),
                    section: PaletteSection::QuickCommands,
                    icon,
                    detail: Some(detail),
                    shortcut: None,
                    count: (!command.send_enter).then(|| text_only_badge.clone()),
                    active: false,
                    value,
                    action: PaletteAction::RunQuickCommand(command.id.clone()),
                    disabled: target.is_none(),
                }
            })
            .collect()
    }

    fn command_palette_help_items(&self) -> Vec<PaletteItem> {
        help_palette_specs()
            .into_iter()
            .map(|spec| self.command_palette_spec_item(spec, PaletteSection::Help))
            .collect()
    }

    fn command_palette_spec_item(&self, spec: CommandSpec, section: PaletteSection) -> PaletteItem {
        let label = self.i18n.t(spec.label_key.as_ref());
        let shortcut = spec.shortcut_action.and_then(|action_id| {
            crate::keybindings::action_definition(action_id).and_then(|definition| {
                crate::keybindings::effective_combo(
                    definition,
                    &self.settings_store.settings().keybindings.overrides,
                    crate::keybindings::KeybindingSide::current(),
                )
                .map(|combo| crate::keybindings::format_combo(&combo))
            })
        });
        PaletteItem {
            id: spec.id.to_string(),
            label: label.clone(),
            section,
            icon: spec.icon,
            detail: None,
            shortcut,
            count: None,
            active: false,
            value: format!("{} {}", label, spec.id),
            disabled: matches!(
                spec.action,
                PaletteAction::OpenSftp | PaletteAction::OpenSftpConsole
            ) && self
                .embedded_sftp_node_id
                .as_ref()
                .or(self.active_ssh_node_id.as_ref())
                .is_some_and(|node| !self.node_allows_sftp(node)),
            action: spec.action,
        }
    }

    fn command_palette_session_items(&self, cx: &App) -> Vec<PaletteItem> {
        let active_tab_id = self.active_tab_id(cx);
        self.tabs(cx)
            .iter()
            .map(|tab| {
                let detail = match tab.kind {
                    TabKind::Workspace => self.i18n.t("tabbar.workspace"),
                    TabKind::LocalTerminal => self.i18n.t("layout.empty.new_local_terminal"),
                    TabKind::SshTerminal => self.i18n.t("command_palette.session_ssh_terminal"),
                    TabKind::MoshTerminal => self.i18n.t("terminal.typeMosh"),
                    TabKind::EtTerminal => self.i18n.t("terminal.typeEt"),
                    TabKind::Settings => self.i18n.t("settings_view.title"),
                    TabKind::Onboarding => self.i18n.t("onboarding.welcome"),
                    TabKind::SessionManager => self.i18n.t("sidebar.panels.saved_connections"),
                    TabKind::Runtime => self.i18n.t("sidebar.panels.runtime"),
                    TabKind::ConnectionPool => self.i18n.t("sidebar.panels.runtime_overview"),
                    TabKind::Topology => self.i18n.t("topology.title"),
                    TabKind::NotificationCenter => self.i18n.t("sidebar.panels.notifications"),
                    TabKind::PluginManager => self.i18n.t("plugin.manager_title"),
                    TabKind::Plugin { .. } => self.i18n.t("sidebar.panels.plugins"),
                    TabKind::CloudSync => self.i18n.t("plugin.cloud_sync.panel_title"),
                    TabKind::Knowledge => self.i18n.t("sidebar.panels.knowledge"),
                    TabKind::RemoteDesktop => {
                        self.i18n.t("settings_view.terminal.bg_tab_remote_desktop")
                    }
                    TabKind::Forwards => self.i18n.t("sidebar.panels.forwarding"),
                    TabKind::Sftp => self.i18n.t("sidebar.panels.sftp"),
                    TabKind::Ide => self.i18n.t("settings_view.tabs.ide"),
                    TabKind::FileManager => self.i18n.t("settings_view.help.category_file_manager"),
                    TabKind::Graphics => self.i18n.t("settings_view.tabs.graphics"),
                };
                PaletteItem {
                    id: format!("session:{}", tab.id.0),
                    label: tab.title.clone(),
                    section: PaletteSection::Sessions,
                    icon: tab_kind_icon(&tab.kind),
                    detail: Some(detail),
                    shortcut: None,
                    count: None,
                    active: active_tab_id == Some(tab.id),
                    value: tab.title.clone(),
                    action: PaletteAction::ActivateTab(tab.id),
                    disabled: false,
                }
            })
            .collect()
    }

    fn command_palette_connection_items(
        store: &ConnectionStore,
        tunnels: Vec<oxideterm_forwarding::PersistedForward>,
    ) -> Vec<PaletteItem> {
        saved_session_manager_items(store, tunnels)
            .into_iter()
            .filter_map(|item| {
                let (prefix, icon) = match &item {
                    SessionManagerDisplayItem::Connection(_) => ("conn", LucideIcon::Server),
                    SessionManagerDisplayItem::LocalTerminal(_) => {
                        ("local-profile", LucideIcon::Terminal)
                    }
                    SessionManagerDisplayItem::Tunnel(_) => ("tunnel", LucideIcon::Network),
                    SessionManagerDisplayItem::Plugin(_) => ("plugin-profile", LucideIcon::Puzzle),
                    SessionManagerDisplayItem::Serial(_) => ("serial-profile", LucideIcon::Radio),
                    SessionManagerDisplayItem::Container(_) => {
                        ("container-profile", LucideIcon::Docker)
                    }
                    SessionManagerDisplayItem::Ble(_) => ("ble-profile", LucideIcon::Bluetooth),
                    SessionManagerDisplayItem::Telnet(_) => {
                        ("telnet-profile", LucideIcon::Terminal)
                    }
                    SessionManagerDisplayItem::Ftp(_) => ("ftp-profile", LucideIcon::FolderSync),
                    SessionManagerDisplayItem::Mosh(_) => ("mosh-profile", LucideIcon::Wifi),
                    SessionManagerDisplayItem::Et(_) => ("et-profile", LucideIcon::Wifi),
                    SessionManagerDisplayItem::StandaloneSftp(_) => {
                        ("sftp-profile", LucideIcon::FolderSync)
                    }
                    SessionManagerDisplayItem::RemoteDesktop(_) => {
                        ("remote-desktop-profile", LucideIcon::Monitor)
                    }
                    SessionManagerDisplayItem::SshConfig(_) => {
                        ("ssh-config", LucideIcon::FileTerminal)
                    }
                    SessionManagerDisplayItem::Discovery(_) => return None,
                };
                let privacy_mode = oxideterm_gpui_ui::privacy_mode_enabled();
                let (mut label, mut detail, action) = match &item {
                    SessionManagerDisplayItem::Connection(conn) => {
                        let label = command_palette_connection_label(
                            &conn.name,
                            &conn.username,
                            &conn.host,
                        );
                        let mut detail = command_palette_connection_detail(
                            &conn.name,
                            &conn.username,
                            &conn.host,
                            conn.port,
                        );
                        if privacy_mode {
                            detail = oxideterm_gpui_ui::mask_endpoint(&detail);
                        }
                        for tag in &conn.tags {
                            if !tag.is_empty() {
                                detail.push(' ');
                                detail.push_str(tag);
                            }
                        }
                        (
                            if privacy_mode {
                                oxideterm_gpui_ui::mask_display_name(&label, Some(&conn.host))
                            } else {
                                label
                            },
                            detail,
                            PaletteAction::OpenSavedConnection(conn.id.clone()),
                        )
                    }
                    SessionManagerDisplayItem::LocalTerminal(profile) => (
                        profile.name.clone(),
                        {
                            let raw = format!(
                                "{} {}",
                                profile.shell_id.as_deref().unwrap_or_default(),
                                profile.cwd.as_deref().unwrap_or_default()
                            )
                            .trim()
                            .to_string();
                            if privacy_mode && profile.cwd.is_some() {
                                oxideterm_gpui_ui::mask_endpoint(&raw)
                            } else {
                                raw
                            }
                        },
                        PaletteAction::OpenSavedLocalTerminal(profile.id.clone()),
                    ),
                    _ => {
                        let raw_subtitle = item.subtitle();
                        let subtitle = if privacy_mode {
                            oxideterm_gpui_ui::mask_endpoint(&raw_subtitle)
                        } else {
                            raw_subtitle
                        };
                        let mut detail = subtitle;
                        if let SessionManagerDisplayItem::RemoteDesktop(profile) = &item {
                            detail = format!(
                                "{} · {detail}",
                                profile.protocol.provider_id().to_uppercase()
                            );
                        }
                        let label = if item.name().trim().is_empty() {
                            detail.clone()
                        } else if privacy_mode {
                            oxideterm_gpui_ui::mask_display_name(item.name(), None)
                        } else {
                            item.name().to_string()
                        };
                        (
                            label,
                            detail,
                            PaletteAction::OpenSavedProfile(item.open_target()),
                        )
                    }
                };
                if privacy_mode {
                    label = oxideterm_gpui_ui::mask_text_endpoints(&label);
                }
                if let Some(group) = item.group().filter(|group| !group.is_empty()) {
                    if !detail.is_empty() {
                        detail.push(' ');
                    }
                    detail.push_str(group);
                }
                Some(PaletteItem {
                    id: format!("{prefix}:{}", item.id()),
                    label,
                    section: PaletteSection::Connections,
                    icon,
                    detail: Some(detail),
                    shortcut: None,
                    count: None,
                    active: false,
                    value: item.search_text(),
                    action,
                    disabled: false,
                })
            })
            .collect()
    }

    fn command_palette_ssh_config_items(
        &self,
        ssh_config_hosts: &[oxideterm_connections::SshConfigHost],
    ) -> Vec<PaletteItem> {
        if !self.settings_store.settings().ssh_config.auto_load_hosts {
            return Vec::new();
        }
        ssh_config_hosts
            .iter()
            .filter(|host| !host.already_imported)
            .map(|host| {
                let alias = host.alias.clone();
                let hostname = host.hostname.as_deref().unwrap_or(&host.alias);
                let user = host.user.as_deref().unwrap_or_default();
                let port = host.port.unwrap_or(22);
                let detail = if user.is_empty() {
                    format!("{hostname}:{port}")
                } else {
                    format!("{user}@{hostname}:{port}")
                };
                let detail = format!(
                    "{} {detail}",
                    self.i18n.t("command_palette.ssh_config_source")
                );
                let mut value = format!("{alias} {detail}");
                oxideterm_connections::append_pinyin_search_channels(&mut value, [alias.as_str()]);
                PaletteItem {
                    id: format!("ssh-config:{alias}"),
                    label: alias.clone(),
                    section: PaletteSection::Connections,
                    icon: LucideIcon::FileTerminal,
                    detail: Some(detail),
                    shortcut: None,
                    count: None,
                    active: false,
                    value,
                    action: PaletteAction::QuickConnectAlias(alias),
                    disabled: false,
                }
            })
            .collect()
    }

    fn command_palette_discovery_items(
        entries: &[oxideterm_discovery::CatalogEntry],
    ) -> Vec<PaletteItem> {
        entries
            .iter()
            .map(|entry| {
                let detail = entry.display_detail();
                let mut value = format!("{} {}", entry.label, detail);
                oxideterm_connections::append_pinyin_search_channels(
                    &mut value,
                    [entry.label.as_str(), detail.as_str()],
                );
                PaletteItem {
                    id: entry.row_id.clone(),
                    label: entry.label.clone(),
                    section: PaletteSection::Discovery,
                    icon: LucideIcon::FileTerminal,
                    value,
                    detail: Some(detail),
                    shortcut: None,
                    count: None,
                    active: false,
                    action: PaletteAction::OpenSavedProfile(SessionManagerOpenTarget::Discovery(
                        entry.key(),
                    )),
                    disabled: false,
                }
            })
            .collect()
    }

    fn command_palette_plugin_items(&self, cx: &Context<Self>) -> Vec<PaletteItem> {
        let plugin_entity = self.plugin_entity.read(cx);
        let contributions = plugin_entity.registry().contributions();
        let mut items = Vec::new();
        items.extend(contributions.api_commands.iter().map(|command| {
            // Phase 2 mirrors Tauri command registry visibility without
            // executing handlers before the native runtime bridge exists.
            PaletteItem {
                id: format!("plugin-command:{}:{}", command.plugin_id, command.command),
                label: format!("{}: {}", command.plugin_name, command.command),
                section: PaletteSection::Plugins,
                icon: LucideIcon::Puzzle,
                detail: Some(self.i18n.t("plugin.command_runtime_pending")),
                shortcut: None,
                count: None,
                active: false,
                value: format!(
                    "{} {} {}",
                    command.plugin_name, command.plugin_id, command.command
                ),
                action: PaletteAction::PluginCommandPending,
                disabled: true,
            }
        }));
        items.extend(contributions.runtime_commands.iter().map(|command| {
            // Tauri registerCommand installs a command palette entry backed by
            // a plugin handler. Native dispatches the same command id through
            // the process runtime RPC boundary instead of running JS handlers.
            PaletteItem {
                id: format!(
                    "plugin-runtime-command:{}:{}",
                    command.plugin_id, command.registration_id
                ),
                label: format!("{}: {}", command.plugin_name, command.label),
                section: PaletteSection::Plugins,
                icon: LucideIcon::Puzzle,
                detail: Some(self.i18n.t("plugin.command_detail")),
                shortcut: command.shortcut.clone(),
                count: None,
                active: false,
                value: format!(
                    "{} {} {} {}",
                    command.plugin_name, command.plugin_id, command.command, command.label
                ),
                action: PaletteAction::RuntimePluginCommand {
                    plugin_id: command.plugin_id.clone(),
                    command: command.command.clone(),
                },
                disabled: false,
            }
        }));
        items.extend(contributions.runtime_keybindings.iter().map(|keybinding| {
            // Tauri registerKeybinding stores a key combo plus handler. Native
            // keeps the keybinding as host-owned metadata and dispatches the
            // associated command through the same runtime RPC path as commands.
            PaletteItem {
                id: format!(
                    "plugin-runtime-keybinding:{}:{}",
                    keybinding.plugin_id, keybinding.registration_id
                ),
                label: format!("{}: {}", keybinding.plugin_name, keybinding.label),
                section: PaletteSection::Plugins,
                icon: LucideIcon::Keyboard,
                detail: Some(self.i18n.t("plugin.keybinding_detail")),
                shortcut: crate::keybindings::plugin_action_definition(keybinding)
                    .and_then(|definition| {
                        crate::keybindings::effective_combo(
                            &definition,
                            &self.settings_store.settings().keybindings.overrides,
                            crate::keybindings::KeybindingSide::current(),
                        )
                    })
                    .map(|combo| crate::keybindings::format_combo(&combo)),
                count: None,
                active: false,
                value: format!(
                    "{} {} {} {}",
                    keybinding.plugin_name,
                    keybinding.plugin_id,
                    keybinding.command,
                    keybinding.keybinding
                ),
                action: PaletteAction::RuntimePluginCommand {
                    plugin_id: keybinding.plugin_id.clone(),
                    command: keybinding.command.clone(),
                },
                disabled: false,
            }
        }));
        items.extend(
            contributions
                .terminal_shortcuts
                .iter()
                .map(|shortcut| PaletteItem {
                    id: format!(
                        "plugin-shortcut:{}:{}",
                        shortcut.plugin_id, shortcut.definition.command
                    ),
                    label: format!("{}: {}", shortcut.plugin_name, shortcut.definition.command),
                    section: PaletteSection::Plugins,
                    icon: LucideIcon::Keyboard,
                    detail: Some(self.i18n.t("plugin.terminal_shortcut_pending")),
                    shortcut: Some(shortcut.definition.key.clone()),
                    count: None,
                    active: false,
                    value: format!(
                        "{} {} {} {}",
                        shortcut.plugin_name,
                        shortcut.plugin_id,
                        shortcut.definition.command,
                        shortcut.definition.key
                    ),
                    action: PaletteAction::PluginCommandPending,
                    disabled: true,
                }),
        );
        items
    }

    fn quick_connect_label(&self, target: &str) -> String {
        format!("{}: {target}", self.i18n.t("command_palette.quick_connect"))
    }

    fn palette_frame(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> palette::PaletteFrame<PaletteAction> {
        let ranked_items = self.ranked_command_palette_items(cx);

        let palette: CommandPaletteView = self.command_palette.read(cx).view();
        let selected_index = resolve_command_palette_selected_index(
            &ranked_items,
            self.command_palette.read(cx).selected_index(),
        );
        let selected_connection = selected_index
            .and_then(|index| ranked_items.get(index))
            .filter(|ranked| {
                if ranked.item.section == PaletteSection::Discovery {
                    return true;
                }
                matches!(
                    ranked.item.action,
                    PaletteAction::OpenSavedConnection(_)
                        | PaletteAction::OpenSavedProfile(_)
                        | PaletteAction::RunQuickCommand(_)
                ) && (ranked.item.label.chars().count() > 40
                    || ranked
                        .item
                        .detail
                        .as_deref()
                        .is_some_and(|detail| detail.chars().count() > 56))
            })
            .map(|ranked| &ranked.item);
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
        palette::PaletteFrame {
            tokens: self.tokens,
            i18n: self.i18n.clone(),
            mono_font: settings_mono_font_family(self.settings_store.settings()),
            selected: self.command_palette.read(cx).selected_index(),
            preview_selected: selected_connection.is_some(),
            ranked_items,
            palette,
            titlebar_height: self.window_titlebar_height(window),
            scope_counts,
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
                    let _ = actions.update(cx, |app, cx| app.palette_request(request, window, cx));
                }),
                cx,
            )
        })
    }

    fn render_shortcut_keycap(
        &self,
        shortcut: String,
        a11y_label: Option<&str>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let content = if let Some(label) = a11y_label {
            self.render_selectable_display_text(
                "shortcuts-modal-shortcut",
                label,
                shortcut,
                self.tokens.ui.text_muted,
                cx,
            )
        } else {
            div().child(shortcut).into_any_element()
        };
        div()
            .flex_none()
            .rounded(px(self.tokens.radii.sm))
            .border_1()
            .border_color(rgba((self.tokens.ui.border << 8) | 0x80))
            .bg(rgb(self.tokens.ui.bg_panel))
            .px(px(6.0))
            .py(px(2.0))
            .font_family(settings_mono_font_family(self.settings_store.settings()))
            .text_size(px(self.tokens.metrics.ui_text_2xs))
            .line_height(px(14.0))
            .text_color(rgb(self.tokens.ui.text_muted))
            .child(content)
            .into_any_element()
    }

    pub(super) fn render_shortcuts_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let categories = self.filtered_shortcut_categories();
        let query_placeholder = self.i18n.t("shortcuts_modal.search_placeholder");
        let shortcut_count = categories
            .iter()
            .map(|category| category.rows.len())
            .sum::<usize>();
        let rows = Arc::new(shortcuts_modal_virtual_rows(categories));
        let row_count = rows.len();
        let rows_height = (row_count as f32 * SHORTCUTS_MODAL_VIRTUAL_ROW_HEIGHT)
            .min(SHORTCUTS_MODAL_LIST_MAX_HEIGHT);
        let virtual_rows = rows;
        let entity = cx.entity();
        let visible = self.shortcuts_modal.presence.phase() == ExitPhase::Visible;
        let card = overlay_content_boundary(
            dialog_content(&self.tokens)
                .w(px(600.0))
                .child(
                    div()
                        .h(px(44.0))
                        .px(px(16.0))
                        .flex()
                        .items_center()
                        .gap(px(12.0))
                        .border_b_1()
                        .border_color(rgb(self.tokens.ui.border))
                        .child(Self::render_lucide_icon(
                            LucideIcon::Search,
                            16.0,
                            rgb(self.tokens.ui.text_muted),
                        ))
                        .child(self.render_overlay_query_input(
                            WorkspaceImeTarget::ShortcutsModalSearch,
                            self.shortcuts_modal.query.clone(),
                            query_placeholder,
                            self.tokens.metrics.ui_text_sm,
                            20.0,
                            cx,
                        ))
                        .child(
                            div()
                                .flex_none()
                                .rounded(px(self.tokens.radii.sm))
                                .border_1()
                                .border_color(rgb(self.tokens.ui.border))
                                .bg(rgb(self.tokens.ui.bg))
                                .px(px(6.0))
                                .py(px(2.0))
                                .font_family(settings_mono_font_family(
                                    self.settings_store.settings(),
                                ))
                                .text_size(px(10.0))
                                .text_color(rgb(self.tokens.ui.text_muted))
                                .child(if cfg!(target_os = "macos") {
                                    "⌘/".to_string()
                                } else {
                                    "Ctrl+/".to_string()
                                }),
                        ),
                )
                .child(
                    div()
                        .h(px(rows_height))
                        .max_h(px(SHORTCUTS_MODAL_LIST_MAX_HEIGHT))
                        .px(px(16.0))
                        .py(px(4.0))
                        .child(tauri_virtual_uniform_list(
                            "shortcuts-modal-virtual-list",
                            row_count,
                            self.shortcuts_modal.scroll_handle.clone(),
                            TauriVirtualListSpec::new(
                                px(SHORTCUTS_MODAL_VIRTUAL_ROW_HEIGHT),
                                SHORTCUTS_MODAL_VIRTUAL_OVERSCAN,
                            ),
                            move |range, _window, cx| {
                                range
                                    .map(|row_index| {
                                        let row = virtual_rows[row_index].clone();
                                        entity.update(cx, |this, cx| {
                                            this.render_shortcuts_modal_virtual_row(row, cx)
                                        })
                                    })
                                    .collect::<Vec<_>>()
                            },
                        )),
                )
                .child(
                    div()
                        .px(px(16.0))
                        .py(px(12.0))
                        .flex()
                        .items_center()
                        .justify_between()
                        .border_t_1()
                        .border_color(rgb(self.tokens.ui.border))
                        .bg(rgb(self.tokens.ui.bg_panel))
                        // This footer paints against the shared DialogContent
                        // bottom edge, so it must own the same clipped inner
                        // corners as Tauri's rounded dialog shell.
                        .rounded_b(px(rounded_shell_child_radius(self.tokens.radii.md)))
                        .text_size(px(11.0))
                        .text_color(rgb(self.tokens.ui.text_muted))
                        .child(self.i18n.t("shortcuts_modal.footer_hint"))
                        .child(
                            div()
                                .font_family(settings_mono_font_family(
                                    self.settings_store.settings(),
                                ))
                                .child(format!(
                                    "{} {}",
                                    shortcut_count,
                                    self.i18n.t("shortcuts_modal.shortcut_count")
                                )),
                        ),
                ),
        );
        staged_overlay_root()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _event, window, cx| {
                    this.close_shortcuts_modal(cx);
                    window.focus(&this.focus_handle, cx);
                    cx.stop_propagation();
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _event, window, cx| {
                    this.close_shortcuts_modal(cx);
                    window.focus(&this.focus_handle, cx);
                    cx.stop_propagation();
                }),
            )
            .child(staged_overlay_scrim(
                &self.tokens,
                (
                    "shortcuts-modal-scrim",
                    self.shortcuts_modal.motion_generation,
                ),
                TauriBackdropRole::Dialog,
                visible,
            ))
            .child(oxideterm_gpui_ui::motion::zoom_fade_y(
                &self.tokens,
                (
                    "shortcuts-modal-motion",
                    self.shortcuts_modal.motion_generation,
                ),
                div().child(card),
                8.0,
                0.95,
                gpui::point(0.5, 0.5),
                MotionDuration::Control,
                visible,
            ))
            .into_any_element()
    }

    fn filtered_shortcut_categories(&self) -> Vec<ShortcutModalCategory> {
        let query = self.shortcuts_modal.query.trim().to_lowercase();
        self.shortcut_modal_categories()
            .into_iter()
            .filter_map(|mut category| {
                category.rows.retain(|row| {
                    query.is_empty()
                        || row.label.to_lowercase().contains(&query)
                        || row.shortcut.to_lowercase().contains(&query)
                        || category.title.to_lowercase().contains(&query)
                });
                if category.rows.is_empty() {
                    None
                } else {
                    Some(category)
                }
            })
            .collect()
    }

    fn shortcut_modal_categories(&self) -> Vec<ShortcutModalCategory> {
        let side = crate::keybindings::KeybindingSide::current();
        let overrides = &self.settings_store.settings().keybindings.overrides;
        let binding = |action_id: &str| {
            crate::keybindings::action_definition(action_id).and_then(|definition| {
                crate::keybindings::effective_combo(definition, overrides, side)
                    .map(|combo| crate::keybindings::format_combo(&combo))
            })
        };
        let registry_row = |action_id: &str, label_key: &str| {
            binding(action_id).map(|shortcut| ShortcutModalRow {
                label: self.i18n.t(label_key),
                shortcut,
            })
        };
        let tab_range = binding("app.goToTab1").map(|shortcut| ShortcutModalRow {
            label: self.i18n.t("settings_view.help.shortcut_go_to_tab"),
            shortcut: format!("{}1-9", shortcut.trim_end_matches('1')),
        });
        let pane_nav = binding("split.navLeft").map(|shortcut| ShortcutModalRow {
            label: self.i18n.t("settings_view.help.shortcut_nav_pane"),
            shortcut: format!("{}Arrow", shortcut.trim_end_matches('←')),
        });

        let mut categories = vec![
            ShortcutModalCategory::new(
                self.i18n.t("settings_view.help.category_app"),
                [
                    registry_row("app.newTerminal", "settings_view.help.shortcut_new_tab"),
                    registry_row(
                        "app.shellLauncher",
                        "settings_view.help.shortcut_shell_launcher",
                    ),
                    registry_row("app.closeTab", "settings_view.help.shortcut_close_tab"),
                    registry_row(
                        "app.closeOtherTabs",
                        "settings_view.help.shortcut_close_other_tabs",
                    ),
                    registry_row("app.nextTab", "settings_view.help.shortcut_next_tab"),
                    registry_row("app.prevTab", "settings_view.help.shortcut_prev_tab"),
                    tab_range,
                    registry_row(
                        "app.newConnection",
                        "settings_view.help.shortcut_new_connection",
                    ),
                    registry_row("app.navBack", "settings_view.help.shortcut_nav_back"),
                    registry_row("app.navForward", "settings_view.help.shortcut_nav_forward"),
                    registry_row(
                        "app.commandPalette",
                        "settings_view.help.shortcut_command_palette",
                    ),
                    registry_row(
                        "app.toggleSidebar",
                        "settings_view.help.shortcut_toggle_sidebar",
                    ),
                    registry_row("app.settings", "settings_view.help.shortcut_settings"),
                    registry_row("app.zenMode", "settings_view.help.shortcut_zen_mode"),
                    registry_row(
                        "app.privacyMode",
                        "settings_view.help.shortcut_privacy_mode",
                    ),
                    registry_row(
                        "app.showShortcuts",
                        "settings_view.help.shortcut_keyboard_shortcuts",
                    ),
                    registry_row(
                        "app.fontIncrease",
                        "settings_view.help.shortcut_font_increase",
                    ),
                    registry_row(
                        "app.fontDecrease",
                        "settings_view.help.shortcut_font_decrease",
                    ),
                    registry_row("app.fontReset", "settings_view.help.shortcut_font_reset"),
                ]
                .into_iter()
                .flatten()
                .collect(),
            ),
            ShortcutModalCategory::new(
                self.i18n.t("settings_view.help.category_terminal"),
                [
                    registry_row("terminal.search", "settings_view.help.shortcut_find"),
                    registry_row("terminal.paste", "settings_view.help.shortcut_paste"),
                    registry_row("terminal.aiPanel", "settings_view.help.shortcut_ai_panel"),
                    registry_row(
                        "terminal.recording",
                        "settings_view.help.shortcut_recording",
                    ),
                    registry_row(
                        "terminal.duplicate",
                        "settings_view.help.shortcut_duplicate_terminal",
                    ),
                    registry_row(
                        "terminal.closePanel",
                        "settings_view.help.shortcut_close_panel",
                    ),
                ]
                .into_iter()
                .flatten()
                .collect(),
            ),
            ShortcutModalCategory::new(
                self.i18n.t("settings_view.help.category_split"),
                [
                    registry_row("split.horizontal", "settings_view.help.shortcut_split_h"),
                    registry_row("split.vertical", "settings_view.help.shortcut_split_v"),
                    registry_row("split.closePane", "settings_view.help.shortcut_close_pane"),
                    pane_nav,
                ]
                .into_iter()
                .flatten()
                .collect(),
            ),
        ];

        for (category_key, shortcut_rows) in shortcut_reference_rows() {
            categories.push(ShortcutModalCategory::new(
                self.i18n.t(category_key),
                shortcut_rows
                    .into_iter()
                    .map(|(label_key, mac, other)| ShortcutModalRow {
                        label: self.i18n.t(label_key),
                        shortcut: if cfg!(target_os = "macos") {
                            mac.to_string()
                        } else {
                            other.to_string()
                        },
                    })
                    .collect(),
            ));
        }

        categories.push(ShortcutModalCategory::new(
            self.i18n.t("settings_view.help.category_palette"),
            [
                registry_row("palette.eventLog", "settings_view.help.shortcut_event_log"),
                registry_row(
                    "palette.aiSidebar",
                    "settings_view.help.shortcut_ai_sidebar",
                ),
                registry_row("palette.broadcast", "settings_view.help.shortcut_broadcast"),
            ]
            .into_iter()
            .flatten()
            .collect(),
        ));

        categories
    }

    fn render_shortcut_modal_row(
        &self,
        row: ShortcutModalRow,
        show_separator: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // Tauri KeyboardShortcutsModal renders each item as
        // `flex items-center justify-between`: the label owns the left side and
        // the kbd badge stays pinned to the row's right edge. Keep the explicit
        // full-width/flex split here so GPUI virtual rows do not shrink to
        // content and pull shortcuts next to the text.
        div()
            .w_full()
            .h(px(SHORTCUTS_MODAL_VIRTUAL_ROW_HEIGHT))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(16.0))
            .when(show_separator, |item| {
                item.border_b_1()
                    .border_color(rgba((self.tokens.ui.border << 8) | 0x33))
            })
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .truncate()
                    .text_size(px(self.tokens.metrics.ui_text_sm))
                    .text_color(rgb(self.tokens.ui.text))
                    .child(self.render_selectable_display_text(
                        "shortcuts-modal-label",
                        &row.shortcut,
                        row.label.clone(),
                        self.tokens.ui.text,
                        cx,
                    )),
            )
            .child(self.render_shortcut_keycap(row.shortcut, Some(&row.label), cx))
            .into_any_element()
    }

    fn render_shortcuts_modal_virtual_row(
        &self,
        row: ShortcutsModalVirtualRow,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match row {
            ShortcutsModalVirtualRow::Heading(title) => div()
                .h(px(SHORTCUTS_MODAL_VIRTUAL_ROW_HEIGHT))
                .flex()
                .items_center()
                .gap(px(6.0))
                .text_size(px(self.tokens.metrics.ui_text_xs))
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(rgb(self.tokens.ui.text_muted))
                .child(Self::render_lucide_icon(
                    LucideIcon::Keyboard,
                    12.0,
                    rgb(self.tokens.ui.text_muted),
                ))
                .child(self.render_selectable_display_text(
                    "shortcuts-modal-heading",
                    &title,
                    title.to_uppercase(),
                    self.tokens.ui.text_muted,
                    cx,
                ))
                .into_any_element(),
            ShortcutsModalVirtualRow::Row {
                row,
                show_separator,
            } => self.render_shortcut_modal_row(row, show_separator, cx),
            ShortcutsModalVirtualRow::Empty => div()
                .h(px(SHORTCUTS_MODAL_VIRTUAL_ROW_HEIGHT))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(self.tokens.metrics.ui_text_sm))
                .text_color(rgb(self.tokens.ui.text_muted))
                .child(self.render_selectable_display_text(
                    "shortcuts-modal-empty",
                    "shortcuts_modal.no_results",
                    self.i18n.t("shortcuts_modal.no_results"),
                    self.tokens.ui.text_muted,
                    cx,
                ))
                .into_any_element(),
        }
    }
}

#[derive(Clone)]
struct ShortcutModalCategory {
    title: String,
    rows: Vec<ShortcutModalRow>,
}

impl ShortcutModalCategory {
    fn new(title: String, rows: Vec<ShortcutModalRow>) -> Self {
        Self { title, rows }
    }
}

#[derive(Clone)]
struct ShortcutModalRow {
    label: String,
    shortcut: String,
}

fn shortcuts_modal_virtual_rows(
    categories: Vec<ShortcutModalCategory>,
) -> Vec<ShortcutsModalVirtualRow> {
    if categories.is_empty() {
        return vec![ShortcutsModalVirtualRow::Empty];
    }

    let mut rows = Vec::new();
    for category in categories {
        rows.push(ShortcutsModalVirtualRow::Heading(category.title));
        let row_count = category.rows.len();
        for (index, row) in category.rows.into_iter().enumerate() {
            rows.push(ShortcutsModalVirtualRow::Row {
                row,
                show_separator: index + 1 < row_count,
            });
        }
    }
    rows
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

fn command_palette_connection_label(name: &str, username: &str, host: &str) -> String {
    if name.is_empty() {
        format!("{username}@{host}")
    } else {
        name.to_string()
    }
}

fn command_palette_connection_detail(name: &str, username: &str, host: &str, port: u16) -> String {
    if name.is_empty() {
        format!(":{port}")
    } else {
        format!("{username}@{host}:{port}")
    }
}

fn tab_kind_icon(kind: &TabKind) -> LucideIcon {
    match kind {
        TabKind::Workspace => LucideIcon::AppWindow,
        TabKind::LocalTerminal
        | TabKind::SshTerminal
        | TabKind::MoshTerminal
        | TabKind::EtTerminal => LucideIcon::Terminal,
        TabKind::FileManager => LucideIcon::FolderOpen,
        TabKind::Graphics => LucideIcon::AppWindow,
        TabKind::Runtime => LucideIcon::Gauge,
        TabKind::ConnectionPool => LucideIcon::Gauge,
        TabKind::Topology => LucideIcon::Network,
        TabKind::NotificationCenter => LucideIcon::Bell,
        TabKind::Forwards => LucideIcon::ArrowLeftRight,
        TabKind::Sftp => LucideIcon::HardDrive,
        TabKind::Ide => LucideIcon::Code2,
        TabKind::PluginManager => LucideIcon::Puzzle,
        TabKind::Plugin { .. } => LucideIcon::Puzzle,
        TabKind::CloudSync => LucideIcon::Cloud,
        TabKind::Knowledge => LucideIcon::BookOpen,
        TabKind::RemoteDesktop => LucideIcon::Monitor,
        TabKind::Settings => LucideIcon::Settings,
        TabKind::Onboarding => LucideIcon::Sparkles,
        TabKind::SessionManager => LucideIcon::LayoutList,
    }
}

fn keybinding_command(
    id: &'static str,
    label_key: &'static str,
    action_id: &'static str,
    icon: LucideIcon,
) -> CommandSpec {
    CommandSpec {
        id,
        label_key: label_key.into(),
        icon,
        shortcut_action: Some(action_id),
        action: PaletteAction::Keybinding(action_id),
    }
}

fn command_palette_specs() -> Vec<CommandSpec> {
    vec![
        keybinding_command(
            "cmd:new_terminal",
            "command_palette.cmd_new_terminal",
            "app.newTerminal",
            LucideIcon::Terminal,
        ),
        keybinding_command(
            "cmd:duplicate_terminal",
            "command_palette.cmd_duplicate_terminal",
            "terminal.duplicate",
            LucideIcon::Copy,
        ),
        keybinding_command(
            "cmd:new_connection",
            "command_palette.cmd_new_connection",
            "app.newConnection",
            LucideIcon::Plus,
        ),
        CommandSpec {
            id: "cmd:open_connection_manager",
            label_key: "command_palette.cmd_open_connection_manager".into(),
            icon: LucideIcon::FolderOpen,
            shortcut_action: None,
            action: PaletteAction::OpenSessionManager,
        },
        keybinding_command(
            "cmd:settings",
            "command_palette.cmd_settings",
            "app.settings",
            LucideIcon::Settings,
        ),
        keybinding_command(
            "cmd:toggle_sidebar",
            "command_palette.cmd_toggle_sidebar",
            "app.toggleSidebar",
            LucideIcon::PanelLeft,
        ),
        keybinding_command(
            "cmd:split_horizontal",
            "command_palette.cmd_split_horizontal",
            "split.horizontal",
            LucideIcon::SplitSquareHorizontal,
        ),
        keybinding_command(
            "cmd:split_vertical",
            "command_palette.cmd_split_vertical",
            "split.vertical",
            LucideIcon::SplitSquareVertical,
        ),
        keybinding_command(
            "cmd:zen_mode",
            "command_palette.cmd_zen_mode",
            "app.zenMode",
            LucideIcon::AppWindow,
        ),
        keybinding_command(
            "cmd:privacy_mode",
            "command_palette.cmd_privacy_mode",
            "app.privacyMode",
            LucideIcon::EyeOff,
        ),
        keybinding_command(
            "cmd:toggle_ai_sidebar",
            "command_palette.cmd_toggle_ai_sidebar",
            "palette.aiSidebar",
            LucideIcon::PanelLeft,
        ),
        keybinding_command(
            "cmd:toggle_panel",
            "command_palette.cmd_toggle_panel",
            "palette.eventLog",
            LucideIcon::LayoutList,
        ),
        CommandSpec {
            id: "cmd:open_telnet_terminal",
            label_key: Cow::Borrowed("command_palette.cmd_open_telnet_terminal"),
            icon: LucideIcon::Network,
            shortcut_action: None,
            action: PaletteAction::OpenTelnetTerminal,
        },
        CommandSpec {
            id: "cmd:open_serial_terminal",
            label_key: Cow::Borrowed("command_palette.cmd_open_serial_terminal"),
            icon: LucideIcon::Radio,
            shortcut_action: None,
            action: PaletteAction::OpenSerialTerminal,
        },
        CommandSpec {
            id: "cmd:deploy_public_key",
            label_key: Cow::Borrowed("command_palette.cmd_deploy_public_key"),
            icon: LucideIcon::KeyRound,
            shortcut_action: None,
            action: PaletteAction::DeployPublicKey,
        },
        CommandSpec {
            id: "cmd:open_rdp_preview",
            label_key: Cow::Borrowed("command_palette.cmd_open_rdp_preview"),
            icon: LucideIcon::Monitor,
            shortcut_action: None,
            action: PaletteAction::OpenRemoteDesktopPreview(RemoteDesktopProtocol::Rdp),
        },
        CommandSpec {
            id: "cmd:open_vnc_preview",
            label_key: Cow::Borrowed("command_palette.cmd_open_vnc_preview"),
            icon: LucideIcon::Monitor,
            shortcut_action: None,
            action: PaletteAction::OpenRemoteDesktopPreview(RemoteDesktopProtocol::Vnc),
        },
        CommandSpec {
            id: "cmd:manage_terminal_triggers",
            label_key: Cow::Borrowed("command_palette.cmd_manage_terminal_triggers"),
            icon: LucideIcon::Zap,
            shortcut_action: None,
            action: PaletteAction::ManageTerminalTriggers,
        },
        CommandSpec {
            id: "cmd:close_tab",
            label_key: "command_palette.cmd_close_tab".into(),
            icon: LucideIcon::X,
            shortcut_action: Some("app.closeTab"),
            action: PaletteAction::CloseTab,
        },
        keybinding_command(
            "cmd:broadcast_toggle",
            "command_palette.cmd_broadcast_toggle",
            "palette.broadcast",
            LucideIcon::Radio,
        ),
        keybinding_command(
            "cmd:next_tab",
            "command_palette.cmd_next_tab",
            "app.nextTab",
            LucideIcon::ChevronRight,
        ),
        keybinding_command(
            "cmd:prev_tab",
            "command_palette.cmd_prev_tab",
            "app.prevTab",
            LucideIcon::ChevronLeft,
        ),
        CommandSpec {
            id: "cmd:close_other_tabs",
            label_key: "command_palette.cmd_close_other_tabs".into(),
            icon: LucideIcon::Layers,
            shortcut_action: Some("app.closeOtherTabs"),
            action: PaletteAction::CloseOtherTabs,
        },
        CommandSpec {
            id: "cmd:close_all_tabs",
            label_key: "command_palette.cmd_close_all_tabs".into(),
            icon: LucideIcon::Layers,
            shortcut_action: None,
            action: PaletteAction::CloseAllTabs,
        },
        keybinding_command(
            "cmd:go_back",
            "command_palette.cmd_go_back",
            "app.navBack",
            LucideIcon::ArrowDownRight,
        ),
        keybinding_command(
            "cmd:go_forward",
            "command_palette.cmd_go_forward",
            "app.navForward",
            LucideIcon::ArrowRight,
        ),
        CommandSpec {
            id: "cmd:theme_next",
            label_key: "command_palette.cmd_theme_next".into(),
            icon: LucideIcon::Sparkles,
            shortcut_action: None,
            action: PaletteAction::ThemeNext(true),
        },
        CommandSpec {
            id: "cmd:theme_prev",
            label_key: "command_palette.cmd_theme_prev".into(),
            icon: LucideIcon::Sparkles,
            shortcut_action: None,
            action: PaletteAction::ThemeNext(false),
        },
        keybinding_command(
            "cmd:font_increase",
            "command_palette.cmd_font_increase",
            "app.fontIncrease",
            LucideIcon::Plus,
        ),
        keybinding_command(
            "cmd:font_decrease",
            "command_palette.cmd_font_decrease",
            "app.fontDecrease",
            LucideIcon::ArrowDown,
        ),
        keybinding_command(
            "cmd:font_reset",
            "command_palette.cmd_font_reset",
            "app.fontReset",
            LucideIcon::RotateCcw,
        ),
        CommandSpec {
            id: "cmd:cursor_block",
            label_key: "command_palette.cmd_cursor_block".into(),
            icon: LucideIcon::Square,
            shortcut_action: None,
            action: PaletteAction::CursorStyle(SettingsCursorStyle::Block),
        },
        CommandSpec {
            id: "cmd:cursor_bar",
            label_key: "command_palette.cmd_cursor_bar".into(),
            icon: LucideIcon::Terminal,
            shortcut_action: None,
            action: PaletteAction::CursorStyle(SettingsCursorStyle::Bar),
        },
        CommandSpec {
            id: "cmd:cursor_underline",
            label_key: "command_palette.cmd_cursor_underline".into(),
            icon: LucideIcon::ArrowDown,
            shortcut_action: None,
            action: PaletteAction::CursorStyle(SettingsCursorStyle::Underline),
        },
        CommandSpec {
            id: "cmd:sidebar_sessions",
            label_key: "command_palette.cmd_sidebar_sessions".into(),
            icon: LucideIcon::ListTree,
            shortcut_action: None,
            action: PaletteAction::Sidebar(SidebarSection::Sessions),
        },
        CommandSpec {
            id: "cmd:sidebar_saved",
            label_key: "command_palette.cmd_sidebar_saved".into(),
            icon: LucideIcon::Server,
            shortcut_action: None,
            action: PaletteAction::OpenSavedConnections,
        },
        CommandSpec {
            id: "cmd:sidebar_sftp",
            label_key: "command_palette.cmd_sidebar_sftp".into(),
            icon: LucideIcon::HardDrive,
            shortcut_action: None,
            action: PaletteAction::OpenSftp,
        },
        CommandSpec {
            id: "cmd:open_sftp_console",
            label_key: "command_palette.cmd_open_sftp_console".into(),
            icon: LucideIcon::FileTerminal,
            shortcut_action: None,
            action: PaletteAction::OpenSftpConsole,
        },
        CommandSpec {
            id: "cmd:sidebar_forwards",
            label_key: "command_palette.cmd_sidebar_forwards".into(),
            icon: LucideIcon::ArrowLeftRight,
            shortcut_action: None,
            action: PaletteAction::Sidebar(SidebarSection::Forwards),
        },
        CommandSpec {
            id: "cmd:sidebar_ai",
            label_key: "command_palette.cmd_sidebar_ai".into(),
            icon: LucideIcon::Bot,
            shortcut_action: None,
            action: PaletteAction::Keybinding("palette.aiSidebar"),
        },
        CommandSpec {
            id: "cmd:open_runtime",
            label_key: "command_palette.cmd_open_runtime".into(),
            icon: LucideIcon::Gauge,
            shortcut_action: None,
            action: PaletteAction::OpenRuntime(ConnectionRuntimeSection::Overview),
        },
        CommandSpec {
            id: "cmd:disconnect_all",
            label_key: "command_palette.cmd_disconnect_all".into(),
            icon: LucideIcon::Power,
            shortcut_action: None,
            action: PaletteAction::DisconnectAll,
        },
        CommandSpec {
            id: "cmd:reconnect_all",
            label_key: "command_palette.cmd_reconnect_all".into(),
            icon: LucideIcon::RefreshCw,
            shortcut_action: None,
            action: PaletteAction::ReconnectAll,
        },
        CommandSpec {
            id: "cmd:cancel_reconnect",
            label_key: "command_palette.cmd_cancel_reconnect".into(),
            icon: LucideIcon::StopCircle,
            shortcut_action: None,
            action: PaletteAction::CancelReconnect,
        },
        CommandSpec {
            id: "cmd:health_check",
            label_key: "command_palette.cmd_health_check".into(),
            icon: LucideIcon::Activity,
            shortcut_action: None,
            action: PaletteAction::HealthCheck,
        },
        CommandSpec {
            id: "cmd:shell_launcher",
            label_key: "command_palette.cmd_shell_launcher".into(),
            icon: LucideIcon::Terminal,
            shortcut_action: Some("app.shellLauncher"),
            action: PaletteAction::Keybinding("app.shellLauncher"),
        },
        CommandSpec {
            id: "cmd:detach_terminal",
            label_key: "command_palette.cmd_detach_terminal".into(),
            icon: LucideIcon::Archive,
            shortcut_action: None,
            action: PaletteAction::DetachTerminal,
        },
        CommandSpec {
            id: "cmd:cleanup_dead",
            label_key: "command_palette.cmd_cleanup_dead".into(),
            icon: LucideIcon::Trash2,
            shortcut_action: None,
            action: PaletteAction::CleanupDead,
        },
        CommandSpec {
            id: "cmd:toggle_terminal_performance",
            label_key: "command_palette.cmd_toggle_terminal_performance".into(),
            icon: LucideIcon::Gauge,
            shortcut_action: None,
            action: PaletteAction::ToggleTerminalPerformance,
        },
        CommandSpec {
            id: "cmd:toggle_long_line_view",
            label_key: "command_palette.cmd_toggle_long_line_view".into(),
            icon: LucideIcon::ArrowLeftRight,
            shortcut_action: None,
            action: PaletteAction::ToggleTerminalLongLineView,
        },
        CommandSpec {
            id: "cmd:kermit_upload",
            label_key: "command_palette.cmd_kermit_upload".into(),
            icon: LucideIcon::Upload,
            shortcut_action: None,
            action: PaletteAction::KermitUpload,
        },
        CommandSpec {
            id: "cmd:kermit_receive",
            label_key: "command_palette.cmd_kermit_receive".into(),
            icon: LucideIcon::Download,
            shortcut_action: None,
            action: PaletteAction::KermitReceive,
        },
        keybinding_command(
            "cmd:toggle_free_type_mode",
            "command_palette.cmd_toggle_free_type_mode",
            "terminal.toggleFreeTypeMode",
            LucideIcon::Pencil,
        ),
        keybinding_command(
            "cmd:close_pane",
            "command_palette.cmd_close_pane",
            "split.closePane",
            LucideIcon::PanelLeftClose,
        ),
        keybinding_command(
            "cmd:focus_next_pane",
            "command_palette.cmd_focus_next_pane",
            "split.navRight",
            LucideIcon::CornerDownLeft,
        ),
        CommandSpec {
            id: "cmd:reset_panes",
            label_key: "command_palette.cmd_reset_panes".into(),
            icon: LucideIcon::Layers,
            shortcut_action: None,
            action: PaletteAction::ResetPanes,
        },
        CommandSpec {
            id: "cmd:open_plugin_manager",
            label_key: "command_palette.cmd_open_plugin_manager".into(),
            icon: LucideIcon::Puzzle,
            shortcut_action: None,
            action: PaletteAction::OpenPluginManager,
        },
        CommandSpec {
            id: "cmd:open_cloud_sync",
            label_key: "command_palette.cmd_open_cloud_sync".into(),
            icon: LucideIcon::Cloud,
            shortcut_action: None,
            action: PaletteAction::OpenCloudSync,
        },
        CommandSpec {
            id: "cmd:open_topology",
            label_key: "command_palette.cmd_open_topology".into(),
            icon: LucideIcon::Network,
            shortcut_action: None,
            action: PaletteAction::OpenTopology,
        },
        CommandSpec {
            id: "cmd:reset_settings",
            label_key: "command_palette.cmd_reset_settings".into(),
            icon: LucideIcon::AlertTriangle,
            shortcut_action: None,
            action: PaletteAction::ResetSettings,
        },
        CommandSpec {
            id: "cmd:reload_window",
            label_key: "command_palette.cmd_reload_window".into(),
            icon: LucideIcon::RefreshCw,
            shortcut_action: None,
            action: PaletteAction::ReloadWindow,
        },
    ]
}

fn help_palette_specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec {
            id: "cmd:show_shortcuts",
            label_key: "command_palette.cmd_show_shortcuts".into(),
            icon: LucideIcon::Keyboard,
            shortcut_action: Some("app.showShortcuts"),
            action: PaletteAction::Keybinding("app.showShortcuts"),
        },
        CommandSpec {
            id: "cmd:show_welcome",
            label_key: "command_palette.cmd_show_welcome".into(),
            icon: LucideIcon::Home,
            shortcut_action: None,
            action: PaletteAction::ShowWelcome,
        },
        CommandSpec {
            id: "cmd:show_version_migration",
            label_key: "command_palette.cmd_show_version_migration".into(),
            icon: LucideIcon::Sparkles,
            shortcut_action: None,
            action: PaletteAction::ShowVersionMigration,
        },
    ]
}

fn shortcut_reference_rows() -> Vec<(
    &'static str,
    Vec<(&'static str, &'static str, &'static str)>,
)> {
    vec![
        (
            "settings_view.help.category_file_manager",
            vec![
                ("settings_view.help.shortcut_select_all", "⌘A", "Ctrl+A"),
                ("settings_view.help.shortcut_copy", "⌘C", "Ctrl+C"),
                ("settings_view.help.shortcut_cut", "⌘X", "Ctrl+X"),
                ("settings_view.help.shortcut_paste", "⌘V", "Ctrl+V"),
                ("settings_view.help.shortcut_rename", "F2", "F2"),
                ("settings_view.help.shortcut_delete", "Delete", "Delete"),
                ("settings_view.help.shortcut_quick_look", "Space", "Space"),
                ("settings_view.help.shortcut_open", "Enter", "Enter"),
            ],
        ),
        (
            "settings_view.help.category_sftp",
            vec![
                ("settings_view.help.shortcut_select_all", "⌘A", "Ctrl+A"),
                ("settings_view.help.shortcut_quick_look", "Space", "Space"),
                (
                    "settings_view.help.shortcut_sftp_enter_dir",
                    "Enter",
                    "Enter",
                ),
                ("settings_view.help.shortcut_sftp_upload", "→", "→"),
                ("settings_view.help.shortcut_sftp_download", "←", "←"),
                ("settings_view.help.shortcut_rename", "F2", "F2"),
                ("settings_view.help.shortcut_delete", "Delete", "Delete"),
            ],
        ),
        (
            "settings_view.help.category_editor",
            vec![
                ("settings_view.help.shortcut_save", "⌘S", "Ctrl+S"),
                ("settings_view.help.shortcut_find", "⌘F", "Ctrl+F"),
                ("settings_view.help.shortcut_copy", "⌘C", "Ctrl+C"),
                ("settings_view.help.shortcut_paste", "⌘V", "Ctrl+V"),
                ("settings_view.help.shortcut_close", "Esc", "Esc"),
            ],
        ),
    ]
}

#[cfg(test)]
mod panel_layout_tests {
    use super::*;
    use gpui::TestAppContext;

    #[test]
    fn all_saved_connection_types_are_searchable_with_distinct_open_targets() {
        use oxideterm_connections::*;
        use oxideterm_forwarding::{ForwardRule, ForwardType, PersistedForward, SshTunnelProfile};
        use serde_json::json;
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("connections.json");
        let now = chrono::Utc::now();
        let mut data = json!({
            "connections": [{"host":"ssh.example","username":"operator","auth":{"type":"agent"},"created_at":now}],
            "local_terminal_profiles": [{"shell_id":"zsh","cwd":"/work","created_at":now,"updated_at":now}],
            "serial_profiles": [SerialProfile::new("", "/dev/ttyUSB0")],
            "ble_profiles": [BleProfile::new("", "0000180f-0000-1000-8000-00805f9b34fb")],
            "telnet_profiles": [TelnetProfile::new("", "telnet.example", 23)],
            "mosh_profiles": [MoshProfile::new("", "mosh.example", 22, "operator", SavedAuth::Agent)],
            "standalone_sftp_profiles": [StandaloneSftpProfile::new("", "sftp.example", 22, "operator", SavedAuth::Agent)],
            "ftp_profiles": [FtpProfile::new("".into(), "ftp.example".into(), "operator".into(), FtpSecurity::Plain)],
            "plugin_profiles": [{"plugin_id":"test.provider","type_id":"device","config":{},"credential_refs":{},"created_at":now,"updated_at":now}],
            "remote_desktop_profiles": [
                RemoteDesktopProfile::new("", RemoteDesktopProtocol::Rdp, "rdp.example", 3389),
                RemoteDesktopProfile::new("", RemoteDesktopProtocol::Vnc, "vnc.example", 5900)
            ]
        });
        // Reused IDs across profile stores must not collide in search or recent items.
        for profiles in data.as_object_mut().unwrap().values_mut() {
            for (index, profile) in profiles.as_array_mut().unwrap().iter_mut().enumerate() {
                profile["id"] = json!(if index == 0 { "shared" } else { "vnc" });
                profile["name"] = json!("shared target");
                profile["group"] = json!("production");
            }
        }
        std::fs::write(&path, serde_json::to_vec(&data).unwrap()).unwrap();
        let store = ConnectionStore::load(path).unwrap();
        let tunnel = PersistedForward {
            id: "shared".into(),
            session_id: String::new(),
            owner_connection_id: Some("shared".into()),
            forward_type: ForwardType::Local,
            rule: ForwardRule::local("127.0.0.1", 15432, "db.example", 5432),
            created_at: now,
            updated_at: None,
            auto_start: false,
            version: 1,
            tunnel: Some(SshTunnelProfile {
                name: "shared target".into(),
                group: Some("production".into()),
                connect_on_startup: false,
            }),
        };
        let items = WorkspaceApp::command_palette_connection_items(&store, vec![tunnel]);
        let mut results = rank_palette_section(items.clone(), "shared target");
        results.sort_by(|a, b| a.item.id.cmp(&b.item.id));
        let actual = results
            .iter()
            .map(|result| {
                let target = match &result.item.action {
                    PaletteAction::OpenSavedConnection(id) => {
                        SessionManagerOpenTarget::Connection(id.clone())
                    }
                    PaletteAction::OpenSavedLocalTerminal(id) => {
                        SessionManagerOpenTarget::LocalTerminal(id.clone())
                    }
                    PaletteAction::OpenSavedProfile(target) => target.clone(),
                    _ => panic!("saved result must open a saved target"),
                };
                (result.item.id.as_str(), target)
            })
            .collect::<Vec<_>>();
        use SessionManagerOpenTarget as Target;
        assert_eq!(
            actual,
            vec![
                ("ble-profile:shared", Target::Ble("shared".into())),
                ("conn:shared", Target::Connection("shared".into())),
                ("ftp-profile:shared", Target::Ftp("shared".into())),
                (
                    "local-profile:shared",
                    Target::LocalTerminal("shared".into())
                ),
                ("mosh-profile:shared", Target::Mosh("shared".into())),
                ("plugin-profile:shared", Target::Plugin("shared".into())),
                (
                    "remote-desktop-profile:shared",
                    Target::RemoteDesktop("shared".into())
                ),
                (
                    "remote-desktop-profile:vnc",
                    Target::RemoteDesktop("vnc".into())
                ),
                ("serial-profile:shared", Target::Serial("shared".into())),
                (
                    "sftp-profile:shared",
                    Target::StandaloneSftp("shared".into())
                ),
                ("telnet-profile:shared", Target::Telnet("shared".into())),
                ("tunnel:shared", Target::Tunnel("shared".into())),
            ]
        );
        let results = rank_palette_section(items, "rdp.example production");
        assert_eq!(
            results
                .iter()
                .map(|r| r.item.id.as_str())
                .collect::<Vec<_>>(),
            vec!["remote-desktop-profile:shared"]
        );
        assert_eq!(
            results[0].item.detail.as_deref(),
            Some("RDP · rdp.example:3389 production")
        );
    }

    #[gpui::test]
    fn saved_rdp_open_and_ssh_config_search_use_existing_palette_flows(cx: &mut TestAppContext) {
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
                let results = rank_palette_section(workspace.command_palette_ssh_config_items(&hosts), &query);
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
                let matches = workspace.filtered_command_palette_items(cx);
                let headings = matches.iter()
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
                let results = workspace.filtered_command_palette_items(cx);
                let [target] = results.as_slice() else {
                    panic!("expected only the discovered database")
                };
                assert_eq!(target.detail.as_deref(), Some("West · databases · 10.2.3.4 · sql · Prod › DB/A · Duty"));
                assert!(workspace.palette_frame(window, cx).preview_selected);
                assert!(matches!(
                    &target.action,
                    PaletteAction::OpenSavedProfile(SessionManagerOpenTarget::Discovery((source, target)))
                        if source == "west" && target == "42"
                ));
            }
            workspace.open_command_palette(window, cx);
            workspace.command_palette.update(cx, |palette, cx| palette.push_query_text("#desktop.example", cx));
            let results = workspace.filtered_command_palette_items(cx);
            assert_eq!(results.iter().map(|item| item.id.as_str()).collect::<Vec<_>>(), vec!["remote-desktop-profile:palette-rdp"]);
            workspace.handle_command_palette_key(&KeyDownEvent{keystroke:gpui::Keystroke::parse("enter").unwrap(),is_held:false,prefer_character_input:false},window,cx);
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

    #[test]
    fn saved_local_profiles_are_searchable_without_running_tabs() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = ConnectionStore::load(dir.path().join("connections.json")).unwrap();
        for (id, name, shell_id, cwd) in [
            ("linux", "wsl", "wsl-ubuntu", "~/work"),
            ("ps", "PowerShell", "pwsh", "C:/work"),
            ("cmd", "Command Prompt", "cmd", "C:/work"),
        ] {
            store
                .upsert_local_terminal_profile(
                    oxideterm_connections::SaveLocalTerminalProfileRequest {
                        pre_connect_command: None,
                        id: Some(id.into()),
                        name: name.into(),
                        shell_id: Some(shell_id.into()),
                        cwd: Some(cwd.into()),
                        ..Default::default()
                    },
                )
                .unwrap();
        }
        for (query, expected) in [("wsl", vec!["wsl", "PowerShell"]), ("ubuntu", vec!["wsl"])] {
            let results = rank_palette_section(
                WorkspaceApp::command_palette_connection_items(&store, Vec::new()),
                query,
            );
            assert_eq!(
                results
                    .iter()
                    .map(|r| r.item.label.as_str())
                    .collect::<Vec<_>>(),
                expected
            );
            assert!(
                matches!(&results[0].item.action, PaletteAction::OpenSavedLocalTerminal(id) if id == "linux")
            );
            assert_eq!(results[0].item.detail.as_deref(), Some("wsl-ubuntu ~/work"));
        }
    }

    #[test]
    fn search_ranks_across_sections_and_prefers_active_sessions_only_for_ties() {
        let mut ranked = Vec::new();
        for (id, label, section) in [
            ("auxiliary", "demo-worker-off", PaletteSection::Sessions),
            ("saved", "demo-worker-on", PaletteSection::Connections),
            ("active", "demo-worker-on", PaletteSection::Sessions),
        ] {
            let item = PaletteItem {
                id: id.into(),
                label: label.into(),
                section,
                icon: LucideIcon::Terminal,
                detail: Some("zone-on".into()),
                shortcut: None,
                count: None,
                active: false,
                value: format!("{label} zone-on"),
                action: PaletteAction::OpenSavedConnection(id.into()),
                disabled: false,
            };
            ranked.extend(rank_palette_section(vec![item], "demo on"));
        }
        sort_palette_results(&mut ranked);
        assert_eq!(
            ranked
                .iter()
                .map(|result| result.item.id.as_str())
                .collect::<Vec<_>>(),
            vec!["active", "saved", "auxiliary"]
        );
        assert_eq!(
            palette_detail_highlights("operator@db.example:22 zone-on", "#demo on"),
            vec![28, 29]
        );
        let rows = command_palette_virtual_rows(ranked.clone());
        for index in 0..ranked.len() {
            let row_index = command_palette_scroll_child_index(&ranked, index).unwrap();
            assert!(
                matches!(&rows[row_index], CommandPaletteVirtualRow::Item { ranked: row, item_index }
                if *item_index == index && row.item.id == ranked[index].item.id)
            );
        }
    }

    #[test]
    fn palette_list_snaps_to_whole_rows_and_navigation_skips_disabled_items() {
        assert_eq!(
            command_palette_list_max_height(720.0, 720.0 * COMMAND_PALETTE_TOP_RATIO, 0.0, false),
            416.0
        );
        assert_eq!(
            command_palette_list_max_height(900.0, 900.0 * COMMAND_PALETTE_TOP_RATIO, 0.0, false),
            512.0
        );
        assert_eq!(
            command_palette_list_max_height(1200.0, 1200.0 * COMMAND_PALETTE_TOP_RATIO, 0.0, false),
            640.0
        );
        assert_eq!(
            command_palette_list_max_height(900.0, 40.0, 0.0, true),
            384.0
        );
        assert_eq!(compact_palette_panel_width(1200.0), 432.0);

        let ranked = vec![true, false, true, false]
            .into_iter()
            .enumerate()
            .map(|(index, disabled)| RankedItem {
                score: 1.0,
                highlights: Vec::new(),
                item: PaletteItem {
                    id: format!("item-{index}"),
                    label: format!("Item {index}"),
                    section: if index < 2 {
                        PaletteSection::Commands
                    } else {
                        PaletteSection::Connections
                    },
                    icon: LucideIcon::Terminal,
                    detail: None,
                    shortcut: None,
                    count: None,
                    active: false,
                    value: String::new(),
                    action: PaletteAction::CloseTab,
                    disabled,
                },
            })
            .collect::<Vec<_>>();

        assert_eq!(
            resolve_command_palette_selected_index(&ranked, Some(0)),
            Some(1)
        );
        assert_eq!(
            next_enabled_palette_index(&ranked, 1, PaletteStep::Forward(1)),
            Some(3)
        );
        assert_eq!(
            next_enabled_palette_index(&ranked, 3, PaletteStep::Backward(1)),
            Some(1)
        );
        assert_eq!(
            next_enabled_palette_index(&ranked, 1, PaletteStep::Last),
            Some(3)
        );

        let rows = command_palette_virtual_rows(ranked);
        assert!(matches!(
            rows.first(),
            Some(CommandPaletteVirtualRow::Heading {
                section: PaletteSection::Commands,
                show_separator: false,
            })
        ));
        assert!(matches!(
            rows.get(3),
            Some(CommandPaletteVirtualRow::Heading {
                section: PaletteSection::Connections,
                show_separator: true,
            })
        ));
    }
}
