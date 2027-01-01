use super::*;
use gpui::{Div, Stateful, WeakEntity};
use oxideterm_gpui_ui::text_input::{text_input_anchor_probe, text_input_value_segments};
use oxideterm_settings_model::{settings_multiline_line_ranges, settings_multiline_line_selection};
use std::rc::Rc;

impl WorkspaceApp {
    pub(in crate::workspace) fn mount_host_tools_panel(
        host: Entity<HostToolsEntity>,
        cx: &mut Context<Self>,
    ) -> Entity<HostToolsContextPanelView> {
        let window = HostToolsWindow(cx.weak_entity());
        cx.new(|cx| HostToolsContextPanelView::new(host, Box::new(window), cx))
    }

    pub(in crate::workspace) fn mount_host_tool_dialogs(
        host: Entity<HostToolsEntity>,
        tokens: ThemeTokens,
        i18n: I18n,
        font: SharedString,
        cx: &mut Context<Self>,
    ) -> Entity<HostToolsDialogs> {
        let window = HostToolsWindow(cx.weak_entity());
        cx.new(|cx| HostToolsDialogs::new(host, Box::new(window), tokens, i18n, font, cx))
    }

    pub(in crate::workspace) fn host_tools_portal(
        &self,
        cx: &mut Context<Self>,
    ) -> Entity<HostToolsDialogs> {
        self.host_tool_dialogs.update(cx, |view, _| {
            view.sync_window(
                self.tokens,
                &self.i18n,
                settings_mono_font_family(self.settings_store.settings()),
                self.standard_confirm_focus(),
            );
        });
        self.host_tool_dialogs.clone()
    }

    pub(in crate::workspace) fn host_tools_terminal_node(
        &self,
        connection_id: &str,
        cx: &App,
    ) -> Option<NodeId> {
        self.host_tools
            .read(cx)
            .node_for_connection(connection_id)
            .filter(|node| self.ssh_nodes.contains_key(node) && self.node_allows_host_tools(node))
    }

    pub(in crate::workspace) fn update_host_tool_preference(
        &mut self,
        id: &str,
        profile: Option<&str>,
        tool: ContextSidebarTool,
        change: oxideterm_settings::HostToolChange,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        let host = self.host_tools.read(cx);
        if host.active_tool() != tool || !host.visibility.sidebar_is_visible() {
            return Ok(());
        }
        let selected = host.selected_connection_id() == Some(id);
        let valid_target = if selected {
            host.selected_host_config_id().as_deref() == profile
        } else {
            host.selector_open()
                && host
                    .monitor_connections()
                    .iter()
                    .any(|row| row.connection_id == id)
        };
        if !valid_target {
            return Ok(());
        }
        let redis_was_enabled = host.monitoring.redis_enabled;
        if id == LOCAL_HOST_CONNECTION_ID {
            if profile.is_some() {
                return Ok(());
            }
            let previous = self.settings_store.settings().local_host_tools.clone();
            if !self
                .settings_store
                .settings_mut()
                .local_host_tools
                .set(tool.into(), change)?
            {
                return Ok(());
            }
            if let Err(error) = self.settings_store.save() {
                self.settings_store.settings_mut().local_host_tools = previous;
                return Err(error);
            }
            self.settings_workspace.update(cx, |settings, _| {
                settings.acknowledge_external_store_state()
            });
        } else {
            let Some(node) = host.node_for_connection(id) else {
                return Ok(());
            };
            if !self.save_remote_tool_preference(&node, id, profile, tool.into(), change, cx)? {
                return Ok(());
            }
        }
        if !selected {
            // Other rows need a redraw without taking ownership of the active page's sampler.
            let local = &self.settings_store.settings().local_host_tools;
            self.host_tools.update(cx, |host, cx| {
                if id == LOCAL_HOST_CONNECTION_ID {
                    host.set_local_host_overrides(local);
                }
                cx.notify();
            });
        } else if profile.is_none() {
            self.apply_host_tool_monitoring_settings(cx);
        }
        if redis_was_enabled && !self.host_tools.read(cx).monitoring.redis_enabled {
            self.clear_host_tools_composition(cx);
        }
        Ok(())
    }

    fn save_remote_tool_preference(
        &mut self,
        node: &NodeId,
        id: &str,
        profile: Option<&str>,
        tool: oxideterm_settings::HostToolId,
        change: oxideterm_settings::HostToolChange,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<bool> {
        let runtime = self.node_router.runtime_store();
        if runtime.connection_id_for_node(node).as_deref() != Some(id)
            || !self.node_allows_host_tools(node)
            || runtime
                .host_tool_preferences(node)
                .is_none_or(|(owner, _)| owner.as_deref() != profile)
        {
            return Ok(false);
        }
        if let Some(profile) = profile {
            let changed = self
                .connection_store
                .set_host_tool_override(profile, tool, change)?;
            self.sync_saved_ssh_tools(cx);
            if changed {
                self.queue_cloud_sync_dirty_refresh(cx);
            }
            Ok(true)
        } else {
            runtime.update_temporary_host_tool(node, id, tool, change)
        }
    }

    pub(in crate::workspace) fn terminal_quick_monitor(
        &self,
        latency: Option<oxideterm_ssh::SshLatencySnapshot>,
        target_label: String,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        use oxideterm_settings::HostToolId;
        let node = self.active_ssh_terminal_node_id(cx)?;
        if self.app_lock.locked || !self.node_allows_host_tools(&node) {
            return None;
        }
        let id = self.node_router.connection_id_for_node(&node)?;
        if !self.host_tools.read(cx).shows_quick_monitor_entry(&id) {
            return None;
        }
        let owner = cx.weak_entity();
        Some(
            QuickMonitorBar {
                host: self.host_tools.clone(),
                node: node.clone(),
                connection_id: id.clone(),
                runtime: self.forwarding_runtime.handle().clone(),
                tokens: self.tokens,
                i18n: self.i18n.clone(),
                mono_font: settings_mono_font_family(self.settings_store.settings()),
                defaults: self.settings_store.settings().host_tools.clone(),
                latency,
                target_label,
                dispatch: Box::new(move |profile, action, cx| {
                    let _ = owner.update(cx, |app, cx| {
                        if app.app_lock.locked
                            || app.active_ssh_terminal_node_id(cx).as_ref() != Some(&node)
                            || app.node_router.connection_id_for_node(&node).as_ref() != Some(&id)
                            || !app.node_allows_host_tools(&node)
                        {
                            return;
                        }
                        let (tool, change) = match action {
                            QuickMonitorAction::Open => {
                                if app.host_tools.update(cx, |host, cx| {
                                    host.select_terminal_monitor(&node, &id, cx)
                                }) {
                                    app.open_context_sidebar_panel(
                                        ContextSidebarPanel::HostTools,
                                        cx,
                                    );
                                }
                                return;
                            }
                            QuickMonitorAction::Enabled(value) => (
                                HostToolId::QuickMonitor,
                                oxideterm_settings::HostToolChange::Enabled(value),
                            ),
                            QuickMonitorAction::Interval(value) => (
                                HostToolId::Monitor,
                                oxideterm_settings::HostToolChange::IntervalSecs(value),
                            ),
                        };
                        match app.save_remote_tool_preference(&node, &id, profile, tool, change, cx)
                        {
                            Ok(true) if profile.is_none() => {
                                app.apply_host_tool_monitoring_settings(cx)
                            }
                            Ok(_) => {}
                            Err(_) => app.push_host_tools_window_notice(
                                app.i18n.t("sidebar.host_tools_polling.save_failed"),
                                TerminalNoticeVariant::Error,
                                cx,
                            ),
                        }
                        cx.notify();
                    });
                }),
            }
            .into_any_element(),
        )
    }

    pub(in crate::workspace) fn handle_host_tools_key(
        &mut self,
        route: HostToolsKeyRoute,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let confirm = if self.host_tools.read(cx).uses_confirm_footer(route) {
            self.handle_standard_confirm_key(event, cx)
                .map(|action| match action {
                    ConfirmKeyboardAction::Cancel => HostToolsConfirmKey::Cancel,
                    ConfirmKeyboardAction::Confirm => HostToolsConfirmKey::Confirm,
                    ConfirmKeyboardAction::Handled => HostToolsConfirmKey::Handled,
                })
        } else {
            None
        };
        let key = &event.keystroke;
        let outcome = self.host_tools.update(cx, |host, cx| match route {
            HostToolsKeyRoute::WindowModal(modal) => host.handle_window_modal_key(
                modal,
                key,
                confirm,
                &self.tokens,
                &self.i18n,
                self.forwarding_runtime.handle(),
                window,
                cx,
            ),
            _ => host.handle_search_or_input_key(route, key, confirm, &self.i18n, window, cx),
        });
        if outcome.clear_ime {
            self.clear_host_tools_composition(cx);
        }
        if outcome.clear_confirm_focus {
            self.clear_standard_confirm_focus();
        }
        if confirm.is_some() {
            App::notify(cx, self.host_tool_dialogs.entity_id());
        }
        for notice in outcome.notices {
            self.push_host_tools_notice(notice, cx);
        }
        outcome.handled
    }

    fn clear_host_tools_composition(&mut self, cx: &mut Context<Self>) {
        self.ime_marked_text = None;
        self.clear_ime_selection();
        cx.notify();
    }

    pub(in crate::workspace) fn begin_host_tools_ime_selection(
        &mut self,
        target: WorkspaceImeTarget,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.terminal_command_sender.update(cx, |sender, cx| {
            sender.set_compact_focused(false, cx);
        });
        self.ime_marked_text = None;
        self.show_active_input_caret(cx);
        window.focus(&self.focus_handle, cx);
        self.begin_ime_selection_from_mouse_down(target, event, window, cx);
    }
}

struct HostToolsWindow(WeakEntity<WorkspaceApp>);

impl HostToolsWindow {
    fn dialog_target(input: HostToolsTextInput) -> WorkspaceImeTarget {
        match input {
            HostToolsTextInput::TmuxDialog => {
                WorkspaceImeTarget::Host(HostToolsTextInput::TmuxDialog)
            }
            HostToolsTextInput::MuxDialog => {
                WorkspaceImeTarget::Host(HostToolsTextInput::MuxDialog)
            }
            HostToolsTextInput::MuxSudoPassword => {
                WorkspaceImeTarget::Host(HostToolsTextInput::MuxSudoPassword)
            }
            _ => workspace_ime_target_for_plain_host_tools_input(input)
                .expect("dialog field must have a workspace IME target"),
        }
    }

    fn terminal_available(&self, connection_id: &str, cx: &App) -> bool {
        self.0.upgrade().is_some_and(|owner| {
            connection_id == LOCAL_HOST_CONNECTION_ID
                || owner
                    .read(cx)
                    .host_tools_terminal_node(connection_id, cx)
                    .is_some()
        })
    }

    fn wire_input<E: InteractiveElement>(
        &self,
        element: E,
        input: HostToolsTextInput,
        target: WorkspaceImeTarget,
    ) -> E {
        let click_owner = self.0.clone();
        let drag_owner = self.0.clone();
        element
            .on_mouse_down(MouseButton::Left, move |event, window, cx| {
                let _ = click_owner.update(cx, |app, cx| {
                    app.host_tools.update(cx, |host, cx| {
                        host.ui.focus_input(input);
                        cx.notify();
                    });
                    app.ime_marked_text = None;
                    app.show_active_input_caret(cx);
                    window.focus(&app.focus_handle, cx);
                    app.begin_ime_selection_from_mouse_down(target, event, window, cx);
                    cx.stop_propagation();
                });
            })
            .on_mouse_move(move |event, window, cx| {
                let _ = drag_owner.update(cx, |app, cx| {
                    app.update_ime_selection_drag_from_mouse_move(event, window, cx);
                });
            })
    }

    fn probe(&self, target: WorkspaceImeTarget, element: impl IntoElement) -> AnyElement {
        let owner = self.0.clone();
        text_input_anchor_probe(target.anchor_id(), element, move |anchor, _, cx| {
            let _ = owner.update(cx, |app, cx| app.update_text_input_anchor(anchor, cx));
        })
        .into_any_element()
    }
}

impl HostToolsPanelWindow for HostToolsWindow {
    fn panel_frame(&self, cx: &App) -> Option<HostToolsPanelFrame> {
        let owner = self.0.upgrade()?;
        let app = owner.read(cx);
        let settings = app.settings_store.settings();
        Some(HostToolsPanelFrame {
            render: MonitorRenderContext {
                tokens: app.tokens,
                i18n: app.i18n.clone(),
                mono_font_family: settings_mono_font_family(settings),
                selectable_text: app.host_tools_text_for_entity(owner, cx),
                sidebar_width: app.rails.right.width(),
            },
            background: app.context_sidebar_content_background(app.context_sidebar_base_color()),
            group_host_tools: settings.sidebar_ui.group_host_tools,
            pinned_host_tools: settings.sidebar_ui.pinned_host_tools.clone(),
            host_tools_layout: settings.sidebar_ui.host_tools_layout.clone(),
        })
    }

    fn plain_text_ime(&self, input: HostToolsTextInput, cx: &App) -> HostToolsPlainTextImeFrame {
        self.0
            .upgrade()
            .and_then(|owner| owner.read(cx).host_tools_plain_text_ime_frame(input, cx))
            .expect("context panel only requests registered plain-text inputs")
    }

    fn redis_password_ime(&self, cx: &App) -> HostToolsSecretImeFrame {
        let owner = self
            .0
            .upgrade()
            .expect("the mounted panel belongs to a window");
        let app = owner.read(cx);
        let target = WorkspaceImeTarget::Host(HostToolsTextInput::RedisPassword);
        let anchor_id = target.anchor_id();
        let anchors = app.text_input_anchors.clone();
        HostToolsSecretImeFrame {
            anchor_id,
            viewport: anchors.viewport(anchor_id),
            caret_visible: app.input_caret.visible(),
            selected_range: app.ime_selected_range_for_target(target, cx),
            active_offset: app.ime_active_selection_offset(target),
            update_anchor: Rc::new(move |anchor| anchors.update(anchor)),
        }
    }

    fn terminal_available(&self, connection_id: &str, cx: &App) -> bool {
        self.terminal_available(connection_id, cx)
    }
}

impl HostToolDialogWindow for HostToolsWindow {
    fn input(
        &self,
        input: HostToolsTextInput,
        value: &str,
        placeholder: String,
        height: f32,
        cx: &App,
    ) -> AnyElement {
        let Some(owner) = self.0.upgrade() else {
            return div().into_any_element();
        };
        let app = owner.read(cx);
        let target = Self::dialog_target(input);
        let control = app
            .workspace_text_input(
                target,
                TextInputView {
                    value,
                    placeholder,
                    focused: app.host_tools.read(cx).ui.input_is_focused(input),
                    caret_visible: app.input_caret.visible(),
                    secret: input.is_secret(),
                    selected_all: false,
                    selected_range: app.ime_selected_range_for_target(target, cx),
                    marked_text: app.marked_text_for_target(target, cx),
                },
            )
            .h(px(height))
            .cursor(CursorStyle::IBeam);
        self.probe(target, self.wire_input(control, input, target))
    }

    fn multiline_input(
        &self,
        input: HostToolsTextInput,
        value: &str,
        placeholder: Option<String>,
        min_content_width: Option<f32>,
        viewport: Stateful<Div>,
        cx: &App,
    ) -> AnyElement {
        let Some(owner) = self.0.upgrade() else {
            return viewport.into_any_element();
        };
        let app = owner.read(cx);
        let target = Self::dialog_target(input);
        let lines = div().w_full().flex().flex_col().items_start();
        let lines =
            if let Some(placeholder) = placeholder.filter(|_| value.is_empty()) {
                lines
                    .text_color(rgb(app.tokens.ui.text_muted))
                    .child(placeholder)
            } else {
                // The same line ranges drive both painted selections and pointer-to-IME offsets.
                let selection = app.ime_selected_range_for_target(target, cx);
                let line_height = px(HOST_REDIS_VALUE_EDITOR_LINE_HEIGHT);
                lines
                    .w_auto()
                    .min_w_full()
                    .flex_shrink_0()
                    .whitespace_nowrap()
                    .children(settings_multiline_line_ranges(value).into_iter().map(
                        |(range, text)| {
                            let (selection, caret) =
                                settings_multiline_line_selection(selection.as_ref(), &range);
                            div()
                                .h(line_height)
                                .min_h(line_height)
                                .flex_shrink_0()
                                .whitespace_nowrap()
                                .child(text_input_value_segments(
                                    &app.tokens,
                                    &text,
                                    false,
                                    selection,
                                    caret,
                                    app.input_caret.visible(),
                                ))
                        },
                    ))
            };
        if let Some(width) = min_content_width {
            let lines = self.probe(target, lines.min_w(px(width)));
            self.wire_input(viewport.child(lines), input, target)
                .into_any_element()
        } else {
            viewport
                .child(self.probe(target, self.wire_input(lines, input, target)))
                .into_any_element()
        }
    }

    fn selection(
        &self,
        group: u64,
        scope: &'static str,
        order: usize,
        text: String,
        color: u32,
        font: Option<SharedString>,
        cx: &mut App,
    ) -> AnyElement {
        self.0
            .update(cx, |app, cx| {
                app.render_row_safe_selectable_display_text_in_group(
                    group, scope, order, order, text, color, font, cx,
                )
            })
            .unwrap_or_else(|_| div().into_any_element())
    }

    fn terminal_available(&self, connection_id: &str, cx: &App) -> bool {
        self.terminal_available(connection_id, cx)
    }

    fn clear_composition(&self, cx: &mut App) {
        let _ = self
            .0
            .update(cx, WorkspaceApp::clear_host_tools_composition);
    }

    fn clear_confirm_focus(&self, cx: &mut App) {
        let _ = self.0.update(cx, |app, cx| {
            app.clear_standard_confirm_focus();
            cx.notify();
        });
    }
}

pub(in crate::workspace) struct HostMuxSudoCredentialsBridge {
    pub(in crate::workspace) connection_store: oxideterm_connections::ConnectionStore,
    pub(in crate::workspace) node_router: oxideterm_ssh::NodeRouter,
}

impl HostMuxSudoCredentialsBridge {
    pub(in crate::workspace) fn new(
        connection_store: oxideterm_connections::ConnectionStore,
        node_router: oxideterm_ssh::NodeRouter,
    ) -> Self {
        Self {
            connection_store,
            node_router,
        }
    }
}

impl WorkspaceApp {
    /// ConnectionStore is a copy-on-write value: credential edits replace the
    /// workspace's store handle. Refresh the bridge with a fresh handle here so
    /// saved sudo choices stay current without the bridge ever borrowing
    /// WorkspaceApp during key handling or HostToolsEntity updates.
    pub(in crate::workspace) fn refresh_mux_sudo_credentials_bridge(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        let bridge = std::sync::Arc::new(HostMuxSudoCredentialsBridge::new(
            self.connection_store.clone(),
            self.node_router.clone(),
        ));
        self.host_tools.update(cx, |host_tools, _| {
            host_tools.set_sudo_credentials_bridge(bridge);
        });
    }
}

impl HostToolsSudoCredentials for HostMuxSudoCredentialsBridge {
    fn saved_credentials(&self, _cx: &App, connection_id: &str) -> Vec<MuxSudoCredentialChoice> {
        // Only independently owned store/router handles are touched here. This
        // bridge can run inside a HostToolsEntity update or a WorkspaceApp key
        // handler, so reading either entity through cx would re-borrow an entity
        // that is already being updated. Filtering mirrors SFTP sudo choices.
        let Some(node_id) = self.node_router.node_id_for_connection(connection_id) else {
            return Vec::new();
        };
        if !self
            .node_router
            .available_node_ssh_tools(&node_id)
            .is_some_and(|tools| tools.host_tools)
            || self
                .node_router
                .runtime_store()
                .discovery_origin(&node_id)
                .is_some()
        {
            return Vec::new();
        }
        let meta = self.node_router.node_metadata(&node_id);
        let origin = meta.as_ref().map(|m| m.origin.clone());
        let host = meta.as_ref().map(|m| m.host.as_str()).unwrap_or("");
        let scope_id = oxideterm_gpui_terminal_tools::privilege::saved_ssh_privilege_scope_id(
            None,
            origin.as_ref(),
        )
        .filter(|id| self.connection_store.get(id).is_some());

        let is_sudo_password = |cred: &oxideterm_connections::SavedPrivilegeCredential| {
            cred.enabled
                && cred.prompt_type == oxideterm_connections::PrivilegePromptType::Sudo
                && cred.response_mode == oxideterm_connections::PrivilegeResponseMode::PasswordOnly
                && cred.keychain_id.is_some()
        };
        let mut choices = Vec::new();
        if let Some(scope_id) = scope_id
            && let Ok(credentials) = self.connection_store.list_privilege_credentials(&scope_id)
        {
            for cred in credentials.into_iter().filter(is_sudo_password) {
                choices.push(MuxSudoCredentialChoice {
                    scope_id: scope_id.clone(),
                    credential_id: cred.id,
                    label: cred.label,
                    username_hint: cred.username_hint,
                });
            }
        }
        if let Ok(common) = self
            .connection_store
            .list_privilege_credentials(oxideterm_connections::SSH_COMMON_PRIVILEGE_SCOPE_ID)
        {
            for cred in common.into_iter().filter(is_sudo_password) {
                let host_matches = cred.host_patterns.is_empty()
                    || (!host.is_empty()
                        && cred.host_patterns.iter().any(|pattern| {
                            oxideterm_connections::privilege_host_pattern_matches(&host, pattern)
                        }));
                if host_matches {
                    choices.push(MuxSudoCredentialChoice {
                        scope_id: oxideterm_connections::SSH_COMMON_PRIVILEGE_SCOPE_ID.to_owned(),
                        credential_id: cred.id,
                        label: cred.label,
                        username_hint: cred.username_hint,
                    });
                }
            }
        }
        choices
    }

    fn credential_password(
        &self,
        _cx: &App,
        scope_id: &str,
        credential_id: &str,
    ) -> Option<zeroize::Zeroizing<String>> {
        // User explicitly selected this saved credential for sudo authorization.
        // Move the secret straight into a Zeroizing buffer with no entity borrow.
        let secret = self
            .connection_store
            .get_privilege_credential_secret(scope_id, credential_id)
            .ok()?;
        let password = zeroize::Zeroizing::new(secret.expose_secret().to_owned());
        drop(secret);
        Some(password)
    }
}
