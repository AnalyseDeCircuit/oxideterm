use super::super::*;

impl Focusable for WorkspaceApp {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl WorkspaceApp {
    fn chrome_menu_listener_for(
        action: ChromeMenuAction,
        cx: &Context<Self>,
    ) -> impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static {
        cx.listener(move |this, event: &gpui::MouseDownEvent, window, cx| {
            if !this.onboarding_disclaimer_locked() {
                this.dismiss_workspace_context_menus(cx);
                this.chrome_menu = Some((action, event.position));
                window.prevent_default();
                cx.stop_propagation();
                cx.notify();
            }
        })
    }

    pub(in crate::workspace) fn chrome_menu_listener(
        cx: &Context<Self>,
    ) -> impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static {
        Self::chrome_menu_listener_for(ChromeMenuAction::NewTerminalInGroup, cx)
    }

    pub(in crate::workspace) fn sidebar_placement_menu_listener(
        cx: &Context<Self>,
    ) -> impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static {
        Self::chrome_menu_listener_for(ChromeMenuAction::SwapSidebars, cx)
    }

    pub(in crate::workspace) fn sidebar_placement_menu_target(
        &self,
        cx: &Context<Self>,
    ) -> gpui::Div {
        if self.settings_store.settings().sidebar_ui.zen_mode {
            return div().flex_none();
        }
        div().flex_none().on_mouse_down(
            MouseButton::Right,
            Self::sidebar_placement_menu_listener(cx),
        )
    }

    fn run_chrome_action(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((action, position)) = self.chrome_menu.take() {
            match action {
                ChromeMenuAction::NewTerminalInGroup => {
                    if let Some(right) = self.strip_at(position, cx) {
                        self.new_terminal_in_group(right, window, cx);
                    }
                    cx.notify();
                }
                ChromeMenuAction::SwapSidebars => self.swap_sidebars(cx),
                ChromeMenuAction::PrivacyControls => {}
            }
        }
    }

    fn render_chrome_menu(&self, cx: &Context<Self>) -> Option<AnyElement> {
        use oxideterm_gpui_ui::context_menu::*;
        let (action, position) = self.chrome_menu?;
        let menu = match action {
            ChromeMenuAction::NewTerminalInGroup | ChromeMenuAction::SwapSidebars => {
                let (key, icon) = match action {
                    ChromeMenuAction::NewTerminalInGroup => {
                        ("tabbar.new_terminal_in_group", "lucide/terminal.svg")
                    }
                    ChromeMenuAction::SwapSidebars => {
                        ("sidebar.actions.swap_sides", "lucide/arrow-left-right.svg")
                    }
                    ChromeMenuAction::PrivacyControls => unreachable!(),
                };
                let label = self.i18n.t(key);
                let width = oxideterm_gpui_ui::estimate_menu_width(
                    &self.tokens,
                    180.,
                    380.,
                    true,
                    [label.as_str()],
                );
                let item = context_menu_action(
                    context_menu_item_with_icon(&self.tokens, icon, label, false, false),
                    false,
                    false,
                    cx.listener(|this, _, window, cx| {
                        cx.stop_propagation();
                        this.run_chrome_action(window, cx);
                    }),
                );
                context_menu_event_boundary(
                    context_menu_content(&self.tokens).w(px(width)).child(item),
                )
            }
            ChromeMenuAction::PrivacyControls => {
                let capture_protected = self
                    .settings_store
                    .settings()
                    .privacy
                    .screen_capture_protection;
                let show_capture =
                    cfg!(any(target_os = "macos", target_os = "windows")) || capture_protected;
                let privacy_label = self.i18n.t("privacy.badge.privacy");
                let curtain_label = self.i18n.t("privacy.badge.curtain");
                let capture_label = self.i18n.t("privacy.badge.capture_protected");
                let turn_off_label = self.i18n.t("privacy.badge.turn_off_all");
                let mut labels = vec![
                    privacy_label.as_str(),
                    curtain_label.as_str(),
                    turn_off_label.as_str(),
                ];
                if show_capture {
                    labels.push(capture_label.as_str());
                }
                let width =
                    oxideterm_gpui_ui::estimate_menu_width(&self.tokens, 188., 320., true, labels);
                let privacy_item = context_menu_action(
                    context_menu_item(
                        &self.tokens,
                        privacy_label,
                        ContextMenuItemKind::Checkbox(self.privacy_mode),
                        true,
                        false,
                    ),
                    false,
                    false,
                    cx.listener(|this, _, _, cx| {
                        this.chrome_menu = None;
                        this.toggle_privacy_mode(cx);
                        cx.stop_propagation();
                    }),
                );
                let curtain_item = context_menu_action(
                    context_menu_item(
                        &self.tokens,
                        curtain_label,
                        ContextMenuItemKind::Checkbox(self.privacy_curtain),
                        true,
                        false,
                    ),
                    false,
                    false,
                    cx.listener(|this, _, _, cx| {
                        this.chrome_menu = None;
                        this.toggle_privacy_curtain(cx);
                        cx.stop_propagation();
                    }),
                );
                let capture_item = show_capture.then(|| {
                    context_menu_action(
                        context_menu_item(
                            &self.tokens,
                            capture_label,
                            ContextMenuItemKind::Checkbox(capture_protected),
                            true,
                            false,
                        ),
                        false,
                        false,
                        cx.listener(|this, _, _, cx| {
                            this.chrome_menu = None;
                            this.toggle_screen_capture_protection(cx);
                            cx.stop_propagation();
                        }),
                    )
                });
                let turn_off_item = context_menu_action(
                    context_menu_item(
                        &self.tokens,
                        turn_off_label,
                        ContextMenuItemKind::Plain,
                        true,
                        false,
                    ),
                    false,
                    false,
                    cx.listener(|this, _, _, cx| {
                        this.chrome_menu = None;
                        this.disable_all_privacy_protections(cx);
                        cx.stop_propagation();
                    }),
                );
                context_menu_event_boundary(
                    context_menu_content(&self.tokens)
                        .w(px(width))
                        .child(privacy_item)
                        .child(curtain_item)
                        .children(capture_item)
                        .child(context_menu_separator(&self.tokens))
                        .child(turn_off_item),
                )
            }
        };
        let mut backdrop = context_menu_backdrop();
        for button in [MouseButton::Left, MouseButton::Right] {
            backdrop = backdrop.on_mouse_down(
                button,
                cx.listener(|this, _, _, cx| {
                    this.chrome_menu = None;
                    cx.stop_propagation();
                    cx.notify();
                }),
            );
        }
        Some(
            backdrop
                .child(
                    deferred(
                        anchored()
                            .anchor(gpui::Corner::TopLeft)
                            .position_mode(gpui::AnchoredPositionMode::Window)
                            .position(position)
                            .snap_to_window_with_margin(px(8.))
                            .child(oxideterm_gpui_ui::motion::popover_zoom_enter(
                                &self.tokens,
                                "workspace-chrome-context-menu-motion",
                                menu,
                                -4.0,
                                gpui::point(0.0, 0.0),
                            )),
                    )
                    .with_priority(oxideterm_gpui_ui::modal::TAURI_SELECT_LAYER_PRIORITY),
                )
                .into_any_element(),
        )
    }

    /// Renders modal overlays owned by the tab displayed in the current window.
    pub(in crate::workspace) fn render_tab_window_modals(
        &mut self,
        tab_id: TabId,
        tab_kind: &TabKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut modals = Vec::new();
        if *tab_kind == TabKind::Workspace {
            let page = self.tab_host.read(cx).focused_page_id(tab_id);
            if page != tab_id
                && let Some(kind) = self.tab_by_id(page, cx).map(|tab| tab.kind.clone())
            {
                return self.render_tab_window_modals(page, &kind, window, cx);
            }
        }

        let surface = self.tab_by_id(tab_id, cx).and_then(|tab| {
            tab.active_pane_id
                .and_then(|pane| {
                    self.ide_workspace
                        .read(cx)
                        .shell_surface_for_pane(pane)
                        .map(|(_, surface)| surface)
                })
                .or_else(|| {
                    (*tab_kind == TabKind::Ide)
                        .then(|| self.ide_workspace.read(cx).surface(tab_id))
                        .flatten()
                })
        });
        if let Some(modal) =
            surface.and_then(|surface| self.ide_workspace.read(cx).modal_for_surface(&surface))
        {
            modals.push(modal.into_any_element());
        }

        let window_id = window.window_handle().window_id();
        let document_dialog_owned_by_window = self
            .knowledge_page(cx)
            .read(cx)
            .knowledge_document_dialog_owned_by(window_id);
        match tab_kind {
            TabKind::Settings => {
                let chrome = &self.settings_views.window_chrome.read(cx).state;
                let (
                    navigation,
                    reset,
                    managed_key,
                    portable_password,
                    vault_password,
                    release_history,
                ) = (
                    chrome.navigation_editor,
                    chrome.keybinding_reset.is_some(),
                    chrome.managed_key.is_some(),
                    chrome.portable_password.is_some(),
                    chrome.vault_password.is_some(),
                    chrome.release_history.is_some(),
                );
                if navigation {
                    modals.push(
                        self.settings_views
                            .navigation_editor
                            .clone()
                            .into_any_element(),
                    );
                }
                modals.push(self.settings_views.ai_mcp_dialog.clone().into_any_element());
                if let Some(modal) = self.render_knowledge_create_collection_dialog(cx) {
                    modals.push(modal);
                }
                if document_dialog_owned_by_window
                    && let Some(modal) = self.render_knowledge_new_document_dialog(cx)
                {
                    modals.push(modal);
                }
                if let Some(modal) = self.render_knowledge_delete_confirm_dialog(cx) {
                    modals.push(modal);
                }
                if reset {
                    modals.push(self.render_keybinding_reset_all_confirm_dialog(cx));
                }
                if managed_key && let Some(modal) = self.render_settings_managed_key_dialog(cx) {
                    modals.push(modal);
                }
                if portable_password {
                    modals.push(
                        self.settings_views
                            .portable_password_dialog
                            .clone()
                            .into_any_element(),
                    );
                }
                if vault_password {
                    modals.push(
                        self.settings_views
                            .vault_password_dialog
                            .clone()
                            .into_any_element(),
                    );
                }
                if release_history {
                    modals.push(
                        self.settings_views
                            .release_history_dialog
                            .clone()
                            .into_any_element(),
                    );
                }
            }
            TabKind::Knowledge => {
                if let Some(modal) = self.render_knowledge_create_collection_dialog(cx) {
                    modals.push(modal);
                }
                if document_dialog_owned_by_window
                    && let Some(modal) = self.render_knowledge_new_document_dialog(cx)
                {
                    modals.push(modal);
                }
                if let Some(modal) = self.render_knowledge_delete_confirm_dialog(cx) {
                    modals.push(modal);
                }
            }
            TabKind::SessionManager => {
                modals.extend(self.render_session_manager_window_modals(window, cx));
            }
            TabKind::Forwards => {
                modals.extend(self.render_forwards_dialogs(tab_id, cx));
            }
            TabKind::Sftp => {
                let _scope = self.enter_sftp_surface(sftp::SftpSurfaceId::Tab(tab_id));
                let has_background = self.terminal_background_preferences("sftp").is_some();
                modals.push(self.mount_sftp_dialog(has_background, cx));
            }
            TabKind::FileManager => {
                if self.file_manager.read(cx).dialog.is_some() {
                    let has_background = self
                        .terminal_background_preferences("file_manager")
                        .is_some();
                    modals.push(self.render_file_manager_dialog(window, has_background, cx));
                }
            }
            _ => {}
        }
        modals
    }

    fn render_session_manager_window_modals(
        &self,
        _window: &Window,
        _cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        vec![self.connections.session_manager_dialogs()]
    }
}

impl WorkspaceApp {
    pub(in crate::workspace) fn shell_environment(
        &self,
        window: &Window,
        cx: &App,
    ) -> ShellEnvironment {
        let notices = &self.notification_center.notifications;
        let settings = self.settings_store.settings();
        let zen_mode = settings.sidebar_ui.zen_mode;
        let ai = settings.ai.enabled;
        let unread = self.rails.left.hidden()
            && !notices.dnd_enabled
            && (if ai {
                notices.unread_without_agent_prompts
            } else {
                notices.unread_count
            }) != 0;
        ShellEnvironment {
            swap_sidebars: settings.sidebar_ui.swap_sidebars,
            attention: [
                !self.detached_local_terminals.is_empty() || unread,
                ai && self.ai.state.read(cx).sidebar_attention(),
            ],
            tab_leading_inset: if cfg!(target_os = "macos") && zen_mode && !window.is_fullscreen() {
                self.tokens.metrics.titlebar_label_x()
            } else {
                0.
            },
            tokens: self.tokens,
            i18n: self.i18n.clone(),
            zen_mode,
            titlebar_visible: self.window_titlebar_visible(window),
            tabbar_visible: !zen_mode || settings.appearance.zen_mode_keep_tabbar,
            chrome_locked: self.onboarding_disclaimer_locked(),
            chrome_background: self.workspace_chrome_background(self.tokens.ui.shell_bg()),
            divider: self.workspace_chrome_divider(),
            left_divider: self.workspace_chrome_divider(),
        }
    }

    pub(in crate::workspace) fn render_main_window(
        &mut self,
        window_background: &Entity<window_shell::WorkspaceWindowBackgroundEntity>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> ShellContent {
        self.advance_theme_transition(window, cx);
        let window_id = window.window_handle().window_id();
        if !self.app_lock.locked {
            self.rails
                .fit(window.viewport_size().width.into(), &self.tokens);
            self.rails.remember_focus(window, cx);
            let previous_tab = self.active_tab_id(cx);
            self.sync_tab_scope(cx);
            self.sync_visible_main_tabs(cx);
            if previous_tab != self.active_tab_id(cx) {
                self.sync_active_tab_surface(cx);
                self.needs_active_pane_focus = true;
            }
        }
        let mut active_ime_target = self.active_ime_target_for_window(window_id, cx);
        // Shared fields can take focus without changing GPUI's FocusHandle. An
        // independent editor, on the other hand, takes the handle itself.
        if self.terminal_command_sender.read(cx).compact_focused()
            && (active_ime_target != Some(WorkspaceImeTarget::TerminalCommandSenderCompact)
                || !self.focus_handle.is_focused(window))
        {
            self.blur_compact_terminal_command_sender(cx);
            if active_ime_target == Some(WorkspaceImeTarget::TerminalCommandSenderCompact) {
                active_ime_target = None;
            }
        }
        self.workspace_input.update(cx, |input, cx| {
            input.sync_active_target(active_ime_target, cx);
        });
        self.begin_selectable_text_frame();
        self.schedule_pending_auto_close_terminal_sessions(window, cx);
        if self.app_lock.locked {
            let title = self.i18n.t("settings_view.general.app_lock_window_title");
            if !cfg!(target_os = "macos") || window.window_title() != title {
                window.set_window_title(&title);
            }
            return ShellContent::Exclusive(self.render_app_lock_screen(window, cx));
        }
        self.sync_ai_workspace_visibility(cx);
        self.sync_knowledge_cache_visibility(cx);
        self.sync_terminal_render_caches(cx);
        // Confirmation snapshots are immutable frame inputs. Sampling each
        // owner once avoids repeatedly cloning typed payloads during render.
        let ai_chat_confirm_snapshot = self.ai.state.read(cx).chat_confirm_snapshot();
        let overlay_confirm_snapshot = self.overlay.read(cx).confirm_snapshot();
        let host = self.tab_host.read(cx);
        let tab_close_confirm_open =
            host.close_confirm().is_some() && host.detached_close_dialog().is_none();
        let title = self
            .active_tab(cx)
            .map(|tab| self.tab_display_title(tab))
            .unwrap_or_else(|| "OxideTerm".to_string());
        // Keep Entity borrows out of window rendering callbacks.
        let active_tab_projection = self.active_tab(cx).map(|tab| {
            (
                tab.id,
                tab.kind.clone(),
                tab.root_pane.as_ref().map(|root| host.render_tree(root)),
            )
        });
        window.set_window_title(&SharedString::from(title));
        // Modal/command-palette backdrop blur follows the active render profile
        // just like Tauri's linuxBackdropBlurClass compatibility gate.
        set_tauri_backdrop_blur_allowed(self.render_policy.allow_background_blur);
        let appearance = &self.settings_store.settings().appearance;
        set_in_app_frosted_glass_state(
            appearance.in_app_frosted_glass,
            appearance.in_app_frosted_glass_opacity as f32,
            appearance.in_app_frosted_glass_blur_strength as f32,
        );
        let glass = self.workbench_glass_enabled();
        oxideterm_gpui_ui::set_privacy_mode(self.privacy_mode);
        let privacy = &self.settings_store.settings().privacy;
        oxideterm_gpui_ui::set_privacy_terminal_redaction(
            privacy.redact_terminal_secrets,
            privacy.redact_terminal_endpoints,
        );
        oxideterm_gpui_ui::set_privacy_surface_options(
            privacy.mask_dashboard_names,
            privacy.mask_sftp_files,
            privacy.mask_local_files,
        );
        if self.needs_active_pane_focus
            && !window.has_active_prompt()
            && active_tab_projection.as_ref().is_some_and(|(_, kind, _)| {
                !matches!(
                    kind,
                    TabKind::Settings
                        | TabKind::SessionManager
                        | TabKind::FileManager
                        | TabKind::Graphics
                        | TabKind::Runtime
                        | TabKind::ConnectionPool
                        | TabKind::Topology
                        | TabKind::NotificationCenter
                        | TabKind::PluginManager
                        | TabKind::Plugin { .. }
                        | TabKind::CloudSync
                        | TabKind::Knowledge
                        | TabKind::Sqlite
                        | TabKind::RemoteDesktop
                        | TabKind::Onboarding
                )
            })
            && self.focused_search_pane(cx).is_none()
            && self.connection_form_state(cx).form.is_none()
            && let Some(pane) = self.active_pane(cx)
        {
            self.needs_active_pane_focus = false;
            self.clear_ai_sidebar_keyboard_focus(cx);
            if let Some(surface) = self.active_ide_surface(cx) {
                window.on_next_frame(move |window, cx| {
                    if !window.has_active_prompt() {
                        window.focus(&surface.read(cx).focus_handle(cx), cx);
                    }
                });
            } else {
                window.on_next_frame(move |window, cx| {
                    if !window.has_active_prompt() {
                        pane.update(cx, |pane, cx| pane.focus(window, cx));
                    }
                });
            }
        }

        self.split_drop_regions.borrow_mut().clear();
        let content = if let Some((tab_id, tab_kind, root_pane)) = &active_tab_projection {
            match (tab_kind, root_pane) {
                _ if self.is_restored_placeholder(*tab_id) => {
                    self.render_restored_tab(*tab_id, tab_kind, cx)
                }
                (TabKind::Settings, _) => self.render_settings_surface(),
                (TabKind::Onboarding, _) => self.render_onboarding_tab(),
                (TabKind::FileManager, _) => self.render_file_manager_surface(window, cx),
                (TabKind::Graphics, _) => self.render_graphics_surface(),
                (TabKind::Runtime | TabKind::ConnectionPool | TabKind::Topology, _) => {
                    self.render_connection_canvas(*tab_id, tab_kind, cx)
                }
                (TabKind::NotificationCenter, _) => self.render_notification_center_surface(cx),
                (TabKind::Sftp, _) => self.render_sftp_surface(window, cx),
                (TabKind::Ide, _) => self.render_ide_surface(cx),
                (TabKind::Forwards, _) => self.render_forwards_surface(window, cx),
                (TabKind::SessionManager, _) => self.render_session_manager_surface(window, cx),
                (TabKind::PluginManager, _) => self.render_plugin_manager_surface(cx),
                (TabKind::Plugin { plugin_id, tab_id }, _) => {
                    let plugin_id = plugin_id.clone();
                    let tab_id = tab_id.clone();
                    self.render_native_plugin_tab_surface(&plugin_id, &tab_id, cx)
                }
                (TabKind::CloudSync, _) => self.render_cloud_sync_surface(),
                (TabKind::Knowledge, _) => self.render_knowledge_workspace_surface(),
                (TabKind::Sqlite, _) => self.render_sqlite_surface(*tab_id, cx),
                (TabKind::RemoteDesktop, _) => {
                    self.render_remote_desktop_surface(*tab_id, window, cx)
                }
                (_, Some(root_pane)) => self.render_terminal_surface(root_pane, window, cx),
                _ => {
                    let available_width = self.welcome_main_content_width(window, cx);
                    let has_background = glass || self.window_background_active();
                    self.render_empty_workspace(available_width, has_background, cx)
                }
            }
        } else if *self.tab_host.read(cx).scope() != tabs::TabScope::All {
            self.render_empty_tab_scope(cx)
        } else {
            let available_width = self.welcome_main_content_width(window, cx);
            let has_background = glass || self.window_background_active();
            self.render_empty_workspace(available_width, has_background, cx)
        };
        let content = if let Some((tab, _, _)) = &active_tab_projection {
            self.wrap_split_drop_region(*tab, None, content, window)
        } else {
            content
        };
        let content = self.wrap_content_background(
            window_background,
            content,
            active_tab_projection
                .as_ref()
                .and_then(|(_, kind, root_pane)| content_background_key(kind, root_pane.is_some())),
            window,
            cx,
        );
        let content = if self.privacy_curtain {
            div()
                .size_full()
                .relative()
                .child(content)
                .child(oxideterm_gpui_shell::panes::privacy_blur_curtain(
                    &self.tokens,
                    self.render_policy.allow_background_blur,
                ))
                .into_any_element()
        } else {
            content
        };
        let active_tab_window_modals = active_tab_projection
            .as_ref()
            .map(|(tab_id, kind, _)| self.render_tab_window_modals(*tab_id, kind, window, cx))
            .unwrap_or_default();
        // Sidebar dialogs are main-window portals even when no tab is open.
        let sidebar_sftp_modal = self.embedded_sftp_sidebar_is_visible(cx).then(|| {
            let _scope = self.enter_sftp_surface(sftp::SftpSurfaceId::Sidebar);
            self.mount_sftp_dialog(false, cx)
        });
        let sidebar_session_manager_modals = if self.session_manager_sidebar_visible()
            && self
                .active_content_tab(cx)
                .is_none_or(|tab| tab.kind != TabKind::SessionManager)
        {
            self.render_session_manager_window_modals(window, cx)
        } else {
            Vec::new()
        };
        // Settings and Knowledge share one root-mounted select portal. Keeping it
        // above tab-owned modals lets both surfaces use the same anchored control.
        let settings_select_overlay = self.render_settings_select_overlay(window, cx);
        let window_background_layer =
            self.render_workspace_window_background(window_background, window, cx);
        let has_window_background = window_background_layer.is_some();
        let native_update_notification = self
            .settings_views
            .native_update_notice
            .clone()
            .into_any_element();
        let show_connection_cards = !self
            .connections
            .flow
            .read(cx)
            .has_keyboard_interactive_challenge();
        let overlay_layers = {
            let tokens = self.tokens;
            let i18n = &self.i18n;
            let mono_font_family = settings_mono_font_family(self.settings_store.settings());
            let control_exit_duration = oxideterm_gpui_ui::motion::duration(
                &tokens,
                oxideterm_gpui_ui::motion::MotionDuration::Control,
            );
            let owner = cx.weak_entity();
            self.overlay.update(cx, |overlay, cx| {
                overlay.set_control_exit_duration(control_exit_duration, cx);
                overlay.render_layers(
                    &tokens,
                    i18n,
                    mono_font_family,
                    native_update_notification,
                    show_connection_cards.then_some((&*self, owner)),
                    cx,
                )
            })
        };
        let environment = self.shell_environment(window, cx);
        let zen_mode = environment.zen_mode;
        let tabbar_visible = environment.tabbar_visible;
        let effective_titlebar_height = self.window_titlebar_height(window);
        let sidebar_resize_cursor_active =
            self.rails.left.resizing() || self.rails.right.resizing();
        let embedded_sftp_resize_cursor_active = self.embedded_sftp_sidebar_resizing;
        let disclaimer_locked = environment.chrome_locked;
        let read_only_selection_workspace = cx.entity();
        self.tab_strip_window_origin = tabbar_visible.then(|| window.bounds().origin);

        let mut key_context = gpui::KeyContext::new_with_defaults(cx.platform_info().os);
        key_context.add(oxideterm_gpui_shell::shortcuts::WORKSPACE_CONTEXT);
        if let Some(keys) = cx.try_global::<crate::keybindings::TerminalCtrlKeys>() {
            keys.extend_context(&mut key_context);
        }
        #[cfg(target_os = "macos")]
        if self
            .settings_views
            .window_chrome
            .read(cx)
            .state
            .recording_keybinding
        {
            key_context.add(oxideterm_gpui_shell::shortcuts::RECORDING_CONTEXT);
        }
        if self.active_window_modal_owner(cx).is_some() && !self.ide_modal_owns_input(cx) {
            // IDE dialogs register this context on their independently observed window layer.
            key_context.add(oxideterm_gpui_ui::modal::MODAL_KEY_CONTEXT);
        }

        let root = oxideterm_gpui_ui::apply_ui_font(
            div()
                .id("workspace-root")
                .bg(workspace_background(
                    &self.tokens,
                    self.native_vibrancy_active(),
                    glass,
                    has_window_background,
                ))
                .text_color(rgb(self.tokens.ui.text)),
            &self.settings_store.settings().appearance.ui_font_family,
        )
        .when(sidebar_resize_cursor_active, |root| {
            root.cursor(CursorStyle::ResizeColumn)
        })
        .when(embedded_sftp_resize_cursor_active, |root| {
            root.cursor(CursorStyle::ResizeRow)
        })
        .track_focus(&self.focus_handle)
        .key_context(key_context)
        // Host Tools actions bubble here from both sidebar pages and portaled dialogs.
        .on_action(
            cx.listener(|this, request: &HostToolsWindowRequest, window, cx| {
                this.handle_host_tools_window_request(request, window, cx);
                cx.stop_propagation();
            }),
        )
        .on_action(cx.listener(|this, _: &Quit, _window, cx| {
            this.request_application_quit(cx);
            cx.stop_propagation();
        }))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _event: &MouseDownEvent, _window, cx| {
                // Popovers inside the command bar stop propagation. Any
                // remaining workspace click is outside those overlays and
                // should dismiss them without stealing the original click.
                this.close_terminal_command_overlays(cx);
            }),
        )
        .capture_any_mouse_down(cx.listener(|this, event: &MouseDownEvent, _window, cx| {
            // Dismiss any visible/pending tooltip immediately on press and keep it
            // suppressed on the same trigger until the pointer leaves.
            this.suppress_active_workspace_tooltip(cx);
            let Some(target) = this.active_ime_target(cx) else {
                return;
            };
            let owns_selection = matches!(
                target,
                ime::WorkspaceImeTarget::ActiveSessionSearch
                    | ime::WorkspaceImeTarget::KnowledgeSearch
            );
            if owns_selection
                && this
                    .text_input_anchors
                    .get(target.anchor_id())
                    .is_none_or(|anchor| !anchor.bounds.contains(&event.position))
            {
                this.clear_ime_selection();
                cx.notify();
            }
        }))
        .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
            let page = this.active_content_tab_id(cx);
            let kind = page
                .and_then(|id| this.tab_by_id(id, cx))
                .map(|tab| tab.kind.clone());
            let _sftp_scope = this.enter_sftp_surface(if kind == Some(TabKind::Sftp) {
                sftp::SftpSurfaceId::Tab(page.unwrap())
            } else {
                sftp::SftpSurfaceId::Sidebar
            });
            let _forward_scope = (kind == Some(TabKind::Forwards))
                .then(|| this.enter_forwarding_page(page.unwrap(), cx));
            // The top rendered blocking portal owns every key before
            // background IME, terminal, and shortcut routing can observe it.
            if this.capture_active_window_modal_key(event, window, cx) {
                window.prevent_default();
                cx.stop_propagation();
                return;
            }
            if let Some(menu) = &mut this.rails.toolbar_menu {
                if let Some(choice) = menu.key(&event.keystroke.key) {
                    use oxideterm_gpui_shell::{ShellHost, ShellRequest};
                    this.request(ShellRequest::ToolbarChoice(choice), window, cx);
                }
                window.prevent_default();
                cx.stop_propagation();
                cx.notify();
                return;
            }
            if this.chrome_menu.is_some() {
                match event.keystroke.key.as_str() {
                    "escape" => {
                        this.chrome_menu = None;
                        cx.notify();
                    }
                    "enter" => this.run_chrome_action(window, cx),
                    _ => {}
                }
                window.prevent_default();
                cx.stop_propagation();
                return;
            }
            if this.tab_context_menu.is_some() {
                return;
            }
            if this.active_window_modal_owner(cx).is_some() {
                // Yield only to the modal's own input or editor, never background routing.
                return;
            }
            if event.keystroke.key == "escape"
                && this.cancel_file_manager_bookmarks_resize(window.window_handle().window_id(), cx)
            {
                window.prevent_default();
                cx.stop_propagation();
                return;
            }
            if event.keystroke.key == "escape" && this.cancel_tab_merge_drag(cx) {
                window.prevent_default();
                cx.stop_propagation();
                return;
            }
            if this.audit.read(cx).owns_keyboard(window)
                || this.plugin_preview_owns_keyboard(window, cx)
                || this.host_tools.read(cx).quick_monitor_owns_keyboard(window)
                || this
                    .host_tools_panel
                    .read(cx)
                    .toolbar()
                    .read(cx)
                    .owns_keyboard(window)
            {
                return;
            }
            if this.search_editor_focused(window, cx) {
                if this.handle_search_editor_key(event, window, cx) {
                    window.prevent_default();
                    cx.stop_propagation();
                }
                return;
            }
            if this
                .plugin_ui_state(cx)
                .focused_text_area_context(window, cx)
                .is_some()
                || this.quick_command_text_editor_focused(window, cx)
                || this.batch_add_text_editor_focused(window, cx)
                || this
                    .tab_host
                    .read(cx)
                    .panes()
                    .values()
                    .any(|pane| pane.read(cx).paste_editor_focused(window, cx))
            {
                // Windows emits committed characters only after an unhandled
                // keydown. Do not let pane-level capture override the modal
                // route that gives document keys to the focused editor.
                return;
            }
            // The expanded sender has its own editor. Workspace text shortcuts must not
            // consume its keystrokes before the editor receives them.
            let sender_editor_focused = this.terminal_command_sender_editor_focused(window, cx);
            let active_ime_target = if sender_editor_focused {
                None
            } else {
                this.active_ime_target_for_window(window.window_handle().window_id(), cx)
            };
            let active_ime_should_receive_key = active_ime_target.is_some()
                && this.defer_active_ime_key(&event.keystroke, window, cx);
            if active_ime_should_receive_key {
                // Tauri DOM inputs let printable keydown bubble while the
                // browser performs the actual text mutation through the
                // input/composition pipeline. GPUI follows the same shape:
                // if we stop propagation here, the platform input handler
                // may not receive the character or IME candidate control.
                return;
            }
            if active_ime_target.is_some()
                && this.handle_active_text_input_edit_shortcut(&event.keystroke, cx)
            {
                if active_ime_target == Some(WorkspaceImeTarget::TerminalCommandSenderCompact)
                    && this.terminal_command_sender.read(cx).is_expanded()
                {
                    let sender_id = this.terminal_command_sender.read(cx).active_document_id();
                    this.focus_terminal_command_sender_editor(sender_id, window, cx);
                }
                window.prevent_default();
                cx.stop_propagation();
            } else if active_ime_target.is_some()
                && this.handle_active_text_input_delete_selection(&event.keystroke, cx)
            {
                window.prevent_default();
                cx.stop_propagation();
            } else if active_ime_target.is_some()
                && this.handle_active_text_input_newline(&event.keystroke, cx)
            {
                window.prevent_default();
                cx.stop_propagation();
            } else if active_ime_target.is_some()
                && this.handle_active_text_input_transpose(&event.keystroke, cx)
            {
                window.prevent_default();
                cx.stop_propagation();
            } else if this.handle_privilege_credential_picker_key(event, window, cx) {
                window.prevent_default();
                cx.stop_propagation();
            } else if this.handle_terminal_git_branch_picker_key(event, cx) {
                window.prevent_default();
                cx.stop_propagation();
            } else if active_ime_target == Some(WorkspaceImeTarget::TerminalCommandSenderCompact)
                && this.handle_compact_terminal_command_sender_key(event, window, cx)
            {
                window.prevent_default();
                cx.stop_propagation();
            } else if active_ime_target.is_some()
                && this.handle_active_text_input_navigation(&event.keystroke, cx)
            {
                window.prevent_default();
                cx.stop_propagation();
            } else if this.handle_host_tools_key(HostToolsKeyRoute::FocusedInput, event, window, cx)
            {
                window.prevent_default();
                cx.stop_propagation();
            } else if this.handle_cloud_sync_select_key(event, cx) {
                window.prevent_default();
                cx.stop_propagation();
            } else if crate::keybindings::TerminalCtrlKeys::forwards(&event.keystroke, window, cx) {
                // Let the original event bubble to the focused pane, including repeat and IME flags.
                return;
            } else if !this.command_palette.read(cx).is_open()
                && this
                    .settings_workspace
                    .read(cx)
                    .keybinding_recording_action_id()
                    .is_none()
                && crate::keybindings::keystroke_matches_action(
                    &event.keystroke,
                    "app.commandPalette",
                    &this.settings_store.settings().keybindings.overrides,
                )
            {
                this.open_command_palette(window, cx);
                window.prevent_default();
                cx.stop_propagation();
            } else if this
                .settings_workspace
                .read(cx)
                .keybinding_recording_action_id()
                .is_some()
                && this.active_surface == ActiveSurface::Settings
                && this.settings_workspace.read(cx).route_snapshot().active_tab
                    == SettingsTab::Keybindings
            {
                this.handle_keybinding_recording_key(event, cx);
                window.prevent_default();
                cx.stop_propagation();
            } else if {
                let quick_commands = &this.terminal.read(cx).quick_commands;
                quick_commands.is_open() && quick_commands.focused_input().is_some()
            } {
                this.handle_quick_commands_key(event, window, cx);
                window.prevent_default();
                cx.stop_propagation();
            } else if this.handle_terminal_git_branch_picker_key(event, cx) {
                window.prevent_default();
                cx.stop_propagation();
            } else if this.handle_terminal_command_overlay_escape(event, window, cx) {
                window.prevent_default();
                cx.stop_propagation();
            } else if this.handle_ai_inline_panel_key(event, window, cx) {
                window.prevent_default();
                cx.stop_propagation();
            } else if this.handle_transient_workspace_overlay_escape(event, window, cx) {
                window.prevent_default();
                cx.stop_propagation();
            } else if matches!(
                active_ime_target,
                Some(WorkspaceImeTarget::AiChatInput | WorkspaceImeTarget::AiMessageEdit)
            ) && (matches!(event.keystroke.key.as_str(), "enter" | "tab" | "escape")
                || crate::keybindings::keystroke_matches_action(
                    &event.keystroke,
                    "terminal.aiSubmit",
                    &this.settings_store.settings().keybindings.overrides,
                ))
            {
                // The focused prompt owns these keys before the underlying
                // SFTP or file manager tab can open a selected file.
                let _ = this.handle_ai_sidebar_key(event, cx);
                window.prevent_default();
                cx.stop_propagation();
            } else if event.keystroke.key == "escape"
                && this.rails.overlay().is_some()
                && !this.ai.state.read(cx).sidebar_keyboard_target_focused()
                && !matches!(
                    this.active_ime_target(cx),
                    Some(ime::WorkspaceImeTarget::ActiveSessionSearch)
                )
                && this.active_session_manager_input(cx).is_none()
                && !this.sftp_input_owns_keys(cx)
                && !this.session_sort_menu_open
                && this.context_tools_menu.is_none()
            {
                this.dismiss_sidebar_overlay(cx);
                this.rails.restore_focus(&this.focus_handle, window, cx);
                window.prevent_default();
                cx.stop_propagation();
            } else if this.handle_privilege_prompt_helper_key(event, window, cx) {
                window.prevent_default();
                cx.stop_propagation();
            } else if sender_editor_focused
                || (window.context_stack().iter().any(|context| {
                    context
                        .primary()
                        .is_some_and(|entry| entry.key == "TextEditor")
                }) && cx
                    .try_global::<oxideterm_gpui_editor::EditorKeybindings>()
                    .is_some_and(|bindings| bindings.resolve(&event.keystroke).is_some()))
            {
                // The editor owns its complete key model, including Tab and
                // navigation keys that otherwise fall through to the pane.
            } else if this.handle_knowledge_workspace_key(event, window, cx) {
                window.prevent_default();
                cx.stop_propagation();
            } else if this.knowledge_text_editor_focused(window, cx) {
                // Notes editors and menus own their keys instead of falling through
                // to terminal shortcuts.
            } else if this.forward_remote_desktop_key_from_capture(event, cx) {
                window.prevent_default();
                cx.stop_propagation();
            } else if this
                .active_content_tab(cx)
                .is_some_and(|tab| tab.kind == TabKind::Sftp)
                && this.sftp_view().read(cx).dialog.is_none()
                && this.sftp_view().read(cx).focused_input.is_none()
                && let Some(action) = crate::keybindings::matched_scoped_action(
                    &event.keystroke,
                    crate::keybindings::ActionScope::Sftp,
                    &this.settings_store.settings().keybindings.overrides,
                )
                && this.handle_sftp_key_with_action(event, Some(action), window, cx)
            {
                window.prevent_default();
                cx.stop_propagation();
            } else if this
                .active_content_tab(cx)
                .is_some_and(|tab| tab.kind == TabKind::FileManager)
                && this.file_manager.read(cx).dialog.is_none()
                && this.file_manager.read(cx).focused_input.is_none()
                && let Some(action) = crate::keybindings::matched_scoped_action(
                    &event.keystroke,
                    crate::keybindings::ActionScope::FileManager,
                    &this.settings_store.settings().keybindings.overrides,
                )
                && this.handle_file_manager_key_with_action(event, Some(action), cx)
            {
                window.prevent_default();
                cx.stop_propagation();
            } else if active_ime_target.is_none()
                && this.active_window_modal_owner(cx).is_none()
                && !(this.ai_sidebar_visible()
                    && this.ai.state.read(cx).sidebar_keyboard_target_focused())
                && this.handle_sqlite_key(event, window, cx)
            {
                window.prevent_default();
                cx.stop_propagation();
            } else if this.dispatch_workspace_keybinding(event, window, cx) {
                window.prevent_default();
                cx.stop_propagation();
            } else if this.forward_terminal_tab_from_capture(event, window, cx) {
                window.prevent_default();
                cx.stop_propagation();
            } else if this.active_session_manager_input(cx).is_some() {
                let _ = this.handle_session_manager_key(event, cx);
                window.prevent_default();
                cx.stop_propagation();
            } else if this
                .active_content_tab(cx)
                .is_some_and(|tab| tab.kind == TabKind::Forwards)
                && this
                    .forwarding
                    .read(cx)
                    .current_page(cx)
                    .is_some_and(|page| page.focused_input().is_some())
            {
                let _ = this.handle_forwards_key(event, cx);
                window.prevent_default();
                cx.stop_propagation();
            } else if this
                .active_content_tab(cx)
                .is_some_and(|tab| tab.kind == TabKind::Graphics)
                && this.graphics.read(cx).focused_input().is_some()
            {
                let _ = this.handle_graphics_key(event, cx);
                window.prevent_default();
                cx.stop_propagation();
            } else if this.sftp_input_owns_keys(cx)
                || this
                    .active_content_tab(cx)
                    .is_some_and(|tab| tab.kind == TabKind::Sftp)
            {
                // Embedded SFTP inputs keep their keyboard model while a terminal tab is active.
                let _ = this.handle_sftp_key(event, window, cx);
                window.prevent_default();
                cx.stop_propagation();
            } else if this
                .active_content_tab(cx)
                .is_some_and(|tab| tab.kind == TabKind::FileManager)
            {
                let _ = this.handle_file_manager_key(event, cx);
                window.prevent_default();
                cx.stop_propagation();
            } else if this.focused_settings_input.is_some()
                || this
                    .settings_workspace
                    .read(cx)
                    .settings_entity_focused_input()
                    .is_some()
                || this
                    .knowledge_page(cx)
                    .read(cx)
                    .focused_settings_input()
                    .is_some()
            {
                let _ = this.handle_settings_input_key(event, cx);
                window.prevent_default();
                cx.stop_propagation();
            } else if this.ai_sidebar_visible()
                && this.ai.state.read(cx).sidebar_keyboard_target_focused()
            {
                let _ = this.handle_ai_sidebar_key(event, cx);
                window.prevent_default();
                cx.stop_propagation();
            } else if active_ime_target.is_none()
                && this.focus_handle.is_focused(window)
                && this
                    .active_content_tab(cx)
                    .is_some_and(|tab| tab.kind == TabKind::Settings)
                && this.open_settings_select.is_none()
                && this.settings_views.surface.update(cx, |surface, cx| {
                    surface.handle_scroll_key(&event.keystroke, window, cx)
                })
            {
                window.prevent_default();
                cx.stop_propagation();
            }
        }))
        .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
            this.handle_workspace_key(event, window, cx);
        }))
        .on_key_up(cx.listener(|this, event: &KeyUpEvent, _window, cx| {
            if this.forward_remote_desktop_key_up(event, cx) {
                cx.stop_propagation();
            }
        }))
        .on_modifiers_changed(
            cx.listener(|this, event: &ModifiersChangedEvent, _window, cx| {
                let _ = this.forward_remote_desktop_modifiers_changed(event, cx);
            }),
        )
        .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, cx| {
            this.update_rail_resize(event, window, cx);
            this.update_file_manager_bookmarks_resize(event, window, cx);
            this.update_embedded_sftp_sidebar_resize(event, window, cx);
            this.update_sftp_resize(event, window, cx);
            this.update_terminal_command_sender_resize(event, window, cx);
            this.update_terminal_quick_commands_resize(event, cx);
            this.update_group_resize(event, cx);
            this.update_split_drag(event, window, cx);
            this.update_settings_slider_drag(event, window, cx);
            this.update_terminal_cast_seek_drag(event, cx);
            if this.read_only_selection_drag_active() && !event.dragging() {
                // A platform capture loss can omit the matching mouse-up. The
                // next buttonless move must release the logical text drag so
                // it cannot keep swallowing unrelated workspace input.
                this.finish_ime_selection_drag(cx);
                this.stop_selectable_text_autoscroll();
            }
            this.update_ime_selection_drag(event.position, window, cx);
            if this.read_only_selection_drag_active() {
                this.update_selectable_text_autoscroll(event.position, cx);
                cx.stop_propagation();
            }
            this.update_sftp_drag_capture(event.position, cx);
            if let Some(drag) = this.detached_tab_return_drag {
                this.update_detached_tab_return_drag(drag.tab_id, event, window, cx);
            }
            if this.browser_pointer_capture_owner(cx).is_some() {
                cx.stop_propagation();
            }
        }))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _event: &MouseDownEvent, window, cx| {
                this.release_active_remote_desktop_inputs(cx);
                this.dismiss_workspace_overlays_and_blur_inputs(window, cx);
            }),
        )
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(|this, _event: &MouseDownEvent, window, cx| {
                this.release_active_remote_desktop_inputs(cx);
                // Browser context menus and Radix popovers both treat
                // outside pointer activity as a transient-layer dismiss.
                // Right-click keeps input focus alone but must not leave an
                // old menu/select open behind the next context action.
                let _ = this.dismiss_transient_workspace_overlays_from_outside_pointer(window, cx);
            }),
        )
        .on_scroll(cx.listener(|this, _event: &ScrollEvent, _window, cx| {
            // Portal backdrops already occlude wheel input. This catches
            // inline select/popover states that have no full-window layer,
            // closing them before the same wheel event scrolls the page or
            // terminal underneath.
            if this.dismiss_transient_workspace_overlays(cx) {
                cx.stop_propagation();
                cx.notify();
            }
        }))
        .on_mouse_up_all(move |event, phase, hitbox, window, cx| {
            if phase == gpui::DispatchPhase::Capture && event.button == MouseButton::Left {
                read_only_selection_workspace.update(cx, |this, cx| {
                    // The hit-tested capture listener below cannot receive a
                    // sidebar release outside the workspace root.
                    if !hitbox.is_hovered(window) {
                        this.finish_rail_resize(cx);
                    }
                    if this.read_only_selection_drag_active() {
                        // This listener deliberately ignores hit testing: a
                        // release outside the window or behind an occluding
                        // surface still owns the active text selection drag.
                        this.finish_ime_selection_drag(cx);
                        this.stop_selectable_text_autoscroll();
                    }
                });
            }
            if phase == gpui::DispatchPhase::Bubble && event.button == MouseButton::Left {
                // File lists finish valid drops first. A release outside their hitboxes
                // must still retire the SFTP drag, including releases outside the root.
                read_only_selection_workspace.update(cx, |this, cx| {
                    if this.cancel_sftp_drag_capture(cx) {
                        cx.notify();
                    }
                });
            }
        })
        .capture_any_mouse_up(cx.listener(|this, event: &MouseUpEvent, window, cx| {
            if event.button == MouseButton::Left
                && this.browser_pointer_capture_owner(cx).is_some_and(|owner| {
                    // SFTP drop targets consume mouse-up during bubbling, after capture.
                    owner != browser_behavior::BrowserPointerCaptureOwner::SftpFileDrag
                })
            {
                this.finish_workspace_pointer_captures(event, window, cx);
            }
        }))
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(|this, event: &MouseUpEvent, window, cx| {
                this.finish_workspace_pointer_captures(event, window, cx);
            }),
        )
        .on_action(cx.listener(|_this, _: &ToggleFullscreen, window, cx| {
            // Full-screen transitions stay owned by the native window and
            // must not fall through as terminal input.
            window.toggle_fullscreen();
            cx.stop_propagation();
        }))
        .on_action(cx.listener(|this, _: &SwitchLocaleEnglish, _window, cx| {
            this.switch_locale(Locale::En, cx);
        }))
        .on_action(cx.listener(|this, _: &SwitchLocaleChinese, _window, cx| {
            this.switch_locale(Locale::ZhCn, cx);
        }))
        .on_action(
            cx.listener(|this, _: &SwitchLocaleTraditionalChinese, _window, cx| {
                this.switch_locale(Locale::ZhTw, cx);
            }),
        )
        .on_action(cx.listener(|this, _: &SwitchLocaleGerman, _window, cx| {
            this.switch_locale(Locale::De, cx);
        }))
        .on_action(cx.listener(|this, _: &SwitchLocaleSpanish, _window, cx| {
            this.switch_locale(Locale::EsEs, cx);
        }))
        .on_action(cx.listener(|this, _: &SwitchLocaleFrench, _window, cx| {
            this.switch_locale(Locale::FrFr, cx);
        }))
        .on_action(
            cx.listener(|this, _: &SwitchLocaleIndonesian, _window, cx| {
                this.switch_locale(Locale::Id, cx);
            }),
        )
        .on_action(cx.listener(|this, _: &SwitchLocaleItalian, _window, cx| {
            this.switch_locale(Locale::It, cx);
        }))
        .on_action(cx.listener(|this, _: &SwitchLocaleJapanese, _window, cx| {
            this.switch_locale(Locale::Ja, cx);
        }))
        .on_action(cx.listener(|this, _: &SwitchLocaleKorean, _window, cx| {
            this.switch_locale(Locale::Ko, cx);
        }))
        .on_action(cx.listener(|this, _: &SwitchLocalePolish, _window, cx| {
            this.switch_locale(Locale::Pl, cx);
        }))
        .on_action(
            cx.listener(|this, _: &SwitchLocalePortugueseBrazil, _window, cx| {
                this.switch_locale(Locale::PtBr, cx);
            }),
        )
        .on_action(cx.listener(|this, _: &SwitchLocaleRussian, _window, cx| {
            this.switch_locale(Locale::Ru, cx);
        }))
        .on_action(cx.listener(|this, _: &SwitchLocaleTurkish, _window, cx| {
            this.switch_locale(Locale::Tr, cx);
        }))
        .on_action(cx.listener(|this, _: &SwitchLocaleUkrainian, _window, cx| {
            this.switch_locale(Locale::Uk, cx);
        }))
        .on_action(
            cx.listener(|this, _: &SwitchLocaleVietnamese, _window, cx| {
                this.switch_locale(Locale::Vi, cx);
            }),
        )
        .when(!disclaimer_locked, |root| {
            root.on_drop::<gpui::ExternalPaths>(cx.listener(
                |this, paths: &gpui::ExternalPaths, window, cx| {
                    let sqlite_paths: Vec<PathBuf> = paths
                        .paths()
                        .iter()
                        .filter(|p| oxideterm_sqlite::is_sqlite_database_path(p))
                        .cloned()
                        .collect();
                    for path in sqlite_paths {
                        this.open_sqlite_tab(
                            path,
                            None,
                            oxideterm_sqlite::SqliteOpenMode::ReadOnly,
                            window,
                            cx,
                        );
                    }
                },
            ))
            .on_action(cx.listener(|this, _: &NewTerminal, window, cx| {
                let _ = this.create_local_terminal_tab(window, cx);
            }))
            .on_action(cx.listener(
                |this, action: &oxideterm_gpui_editor::ManageLanguagePlugin, window, cx| {
                    this.open_language_plugin(&action.plugin_id, window, cx);
                },
            ))
            .on_action(cx.listener(|this, _: &ShellLauncher, _window, cx| {
                this.open_local_shell_launcher(cx);
            }))
            .on_action(cx.listener(|this, _: &CloseTab, window, cx| {
                this.request_close_active_tab(window, cx);
                // GPUI dispatches the action before the raw key event. Stop here so
                // workspace keybinding capture does not close a second tab.
                cx.stop_propagation();
            }))
            .on_action(cx.listener(|this, _: &CloseOtherTabs, window, cx| {
                this.request_close_other_tabs_or_active_pane(window, cx);
            }))
            .on_action(cx.listener(|this, _: &NewConnection, window, cx| {
                this.open_new_connection_form(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleSidebar, _window, cx| {
                this.toggle_sidebar(cx);
            }))
            .on_action(cx.listener(|this, _: &CommandPalette, window, cx| {
                this.open_command_palette(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ZenMode, _window, cx| {
                this.toggle_zen_mode(cx);
            }))
            .on_action(cx.listener(|this, _: &TogglePrivacyMode, _window, cx| {
                this.toggle_privacy_mode(cx);
            }))
            .on_action(cx.listener(|this, _: &NextTab, window, cx| {
                this.next_tab(true, window, cx);
                // GPUI dispatches the action before the raw key event. Stop here so the
                // workspace keybinding capture does not advance the tab a second time.
                cx.stop_propagation();
            }))
            .on_action(cx.listener(|this, _: &PrevTab, window, cx| {
                this.next_tab(false, window, cx);
                // Keep previous-tab navigation on the same single-dispatch path.
                cx.stop_propagation();
            }))
            .on_action(cx.listener(|this, _: &SplitHorizontal, window, cx| {
                this.split_active_pane(SplitDirection::Horizontal, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SplitVertical, window, cx| {
                this.split_active_pane(SplitDirection::Vertical, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ClosePane, window, cx| {
                this.close_active_pane(window, cx);
            }))
            .on_action(cx.listener(|this, _: &SplitNavLeft, window, cx| {
                this.focus_adjacent_pane(false, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SplitNavRight, window, cx| {
                this.focus_adjacent_pane(true, window, cx);
            }))
            .on_action(cx.listener(|this, _: &Copy, window, cx| {
                if this.handle_ide_modal_edit_action("c", window, cx) {
                    return;
                }
                if this.copy_active_text_input(cx) {
                    return;
                }
                if this.copy_active_ide_selection(cx) {
                    return;
                }
                if this.connection_form_state(cx).form.is_none() {
                    this.copy(cx);
                }
            }))
            .on_action(cx.listener(|this, _: &Cut, window, cx| {
                if this.handle_ide_modal_edit_action("x", window, cx) {
                    return;
                }
                if this.cut_active_text_input(cx) {
                    return;
                }
                if this.cut_active_ide_selection(cx) {
                    return;
                }
                if this.connection_form_state(cx).form.is_none() {
                    let _ = this.cut(cx);
                }
            }))
            .on_action(cx.listener(|this, _: &Paste, window, cx| {
                if this.handle_ide_modal_edit_action("v", window, cx) {
                    return;
                }
                let active_ime_target = this.active_ime_target(cx);
                if this.paste_active_text_input(cx) {
                    if active_ime_target == Some(WorkspaceImeTarget::TerminalCommandSenderCompact)
                        && this.terminal_command_sender.read(cx).is_expanded()
                    {
                        let sender_id = this.terminal_command_sender.read(cx).active_document_id();
                        this.focus_terminal_command_sender_editor(sender_id, window, cx);
                    }
                    return;
                }
                if this.paste_into_active_ide_editor(cx) {
                    return;
                }
                if this.connection_form_state(cx).form.is_some() {
                    this.paste_into_new_connection_field(cx);
                } else {
                    this.paste(cx);
                }
            }))
            .on_action(cx.listener(|this, _: &Find, window, cx| {
                if this.open_active_ide_search(cx) {
                    return;
                }
                this.open_search(window, cx);
            }))
            .on_action(cx.listener(|this, _: &FindNext, _window, cx| {
                if this.select_next_active_ide_search_match(cx) {
                    return;
                }
                this.search_next(true, cx);
            }))
            .on_action(cx.listener(|this, _: &FindPrev, _window, cx| {
                if this.select_previous_active_ide_search_match(cx) {
                    return;
                }
                this.search_next(false, cx);
            }))
            .on_action(cx.listener(|this, _: &CloseSearch, window, cx| {
                this.close_search(window, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenSettings, window, cx| {
                this.open_settings(window, cx);
            }))
            .on_action(cx.listener(|this, _: &FontIncrease, _window, cx| {
                this.adjust_terminal_font_size(1, cx);
            }))
            .on_action(cx.listener(|this, _: &FontDecrease, _window, cx| {
                this.adjust_terminal_font_size(-1, cx);
            }))
            .on_action(cx.listener(|this, _: &FontReset, _window, cx| {
                this.reset_terminal_font_size(cx);
            }))
            .on_action(cx.listener(|this, _: &ShowShortcuts, _window, cx| {
                this.open_shortcuts_modal(cx);
            }))
            .on_action(cx.listener(|this, _: &TerminalAiPanel, _window, cx| {
                this.toggle_terminal_ai_inline_panel(_window, cx);
            }))
            .on_action(cx.listener(|this, _: &TerminalClearScreen, _window, cx| {
                this.clear_active_terminal_screen(cx);
            }))
            .on_action(cx.listener(|this, _: &TerminalRecording, _window, cx| {
                this.toggle_active_terminal_recording(cx);
            }))
            .on_action(cx.listener(|this, _: &TerminalFreeTypeMode, _window, cx| {
                this.toggle_free_type_mode(cx);
            }))
            .on_action(cx.listener(|this, _: &DuplicateTerminal, window, cx| {
                this.duplicate_active_terminal(window, cx);
                // GPUI dispatches the action before raw key capture; stop here
                // so one shortcut press does not open two duplicate terminals.
                cx.stop_propagation();
            }))
            .on_action(cx.listener(|this, _: &PaletteEventLog, window, cx| {
                this.open_notification_center_tab(window, cx);
            }))
            .on_action(cx.listener(|this, _: &PaletteAiSidebar, _window, cx| {
                let _ = this.toggle_ai_sidebar(cx);
            }))
            .on_action(cx.listener(|this, _: &PaletteBroadcast, _window, cx| {
                this.toggle_terminal_broadcast(cx);
            }))
            .on_action(cx.listener(|this, _: &PaletteDisconnectAll, window, cx| {
                this.disconnect_all_ssh_nodes_from_palette(window, cx);
            }))
            .on_action(cx.listener(|this, _: &PaletteReconnectAll, _window, cx| {
                this.reconnect_all_link_down_nodes_from_palette(cx);
            }))
            .on_action(
                cx.listener(|this, _: &PaletteCancelReconnect, _window, cx| {
                    this.cancel_all_reconnects_from_palette(cx);
                }),
            )
            .on_action(cx.listener(|this, _: &PaletteHealthCheck, _window, cx| {
                this.run_connection_health_check_from_palette(cx);
            }))
            .on_action(cx.listener(|this, _: &PaletteResetPanes, window, cx| {
                this.reset_active_tab_to_single_pane(window, cx);
            }))
            .on_action(cx.listener(|this, _: &PaletteDetachTerminal, window, cx| {
                this.detach_active_local_terminal_from_palette(window, cx);
            }))
            .on_action(cx.listener(|this, _: &PaletteCleanupDead, _window, cx| {
                this.cleanup_dead_local_terminal_sessions_from_palette(cx);
            }))
            .on_action(cx.listener(|this, _: &GoToTab1, window, cx| {
                this.go_to_tab(0, window, cx);
            }))
            .on_action(cx.listener(|this, _: &GoToTab2, window, cx| {
                this.go_to_tab(1, window, cx);
            }))
            .on_action(cx.listener(|this, _: &GoToTab3, window, cx| {
                this.go_to_tab(2, window, cx);
            }))
            .on_action(cx.listener(|this, _: &GoToTab4, window, cx| {
                this.go_to_tab(3, window, cx);
            }))
            .on_action(cx.listener(|this, _: &GoToTab5, window, cx| {
                this.go_to_tab(4, window, cx);
            }))
            .on_action(cx.listener(|this, _: &GoToTab6, window, cx| {
                this.go_to_tab(5, window, cx);
            }))
            .on_action(cx.listener(|this, _: &GoToTab7, window, cx| {
                this.go_to_tab(6, window, cx);
            }))
            .on_action(cx.listener(|this, _: &GoToTab8, window, cx| {
                this.go_to_tab(7, window, cx);
            }))
            .on_action(cx.listener(|this, _: &GoToTab9, window, cx| {
                this.go_to_tab(8, window, cx);
            }))
        });
        let (mut tab_bar, content) = self.render_tab_groups(
            content,
            tabbar_visible,
            &environment,
            window_background,
            window,
            cx,
        );
        let merged_tabs =
            (self.tokens.is_modern_shell() && !zen_mode && environment.titlebar_visible)
                .then(|| tab_bar.take())
                .flatten();
        let tabs_in_titlebar = merged_tabs.is_some();
        let (title_row, leading_tabs_aligned) = if environment.titlebar_visible {
            let (row, aligned) = self.render_title_bar(window, &environment, merged_tabs, cx);
            (Some(row), aligned)
        } else {
            (None, false)
        };
        let first_tab_active = {
            let host = self.tab_host.read(cx);
            let active = host.group_selection(false);
            active.is_some()
                && host
                    .group_tabs(false)
                    .next()
                    .is_some_and(|(_, tab)| Some(tab.id) == active)
        };
        let flush_active_leading_tab = tabs_in_titlebar
            && leading_tabs_aligned
            && first_tab_active
            && self.main_window_tabs.read(cx).leading_edge_settled();
        let left_rail = self
            .rails
            .left
            .rail_mounted()
            .then(|| self.render_activity_bar(&environment, cx));
        let left_body = self
            .rails
            .left
            .mounted()
            .then(|| self.render_sidebar_region(window, cx));
        let left_panel = self.rails.left.present(
            left_body,
            !self.rails.left.collapsed(),
            &environment,
            effective_titlebar_height
                + if self.rails.left.floating() && tabbar_visible && !tabs_in_titlebar {
                    self.tokens.metrics.tabbar_height
                } else {
                    0.
                },
            cx,
        );
        let owner = cx.entity().downgrade();
        // Both columns must finish measuring before a drag target can be invalidated.
        let content = div()
            .size_full()
            .child(content)
            .on_children_prepainted(move |_, window, cx| {
                let _ = owner.update(cx, |host, cx| {
                    host.refresh_split_drop_after_layout(window, cx)
                });
            })
            .into_any_element();
        let right_body = self
            .rails
            .right
            .mounted()
            .then(|| self.render_context_right_sidebar_frame(cx));
        let right_visible = self.context_sidebar_visible();
        let right_panel = self.rails.right.present(
            right_body,
            right_visible,
            &environment,
            effective_titlebar_height
                + if self.rails.right.floating() && tabbar_visible && !tabs_in_titlebar {
                    self.tokens.metrics.tabbar_height
                } else {
                    0.
                },
            cx,
        );
        let right_rail = self
            .rails
            .right
            .rail_mounted()
            .then(|| self.render_context_activity_bar(window, &environment, cx));
        let rail = |body| {
            self.sidebar_placement_menu_target(cx)
                .h_full()
                .w(px(self.tokens.metrics.activity_bar_width))
                .child(body)
                .into_any_element()
        };
        let (left_rail, left_panel, right_panel, right_rail) = if environment.swap_sidebars {
            (right_rail, right_panel, left_panel, left_rail)
        } else {
            (left_rail, left_panel, right_panel, right_rail)
        };
        let left_rail = left_rail.map(rail);
        let right_rail = right_rail.map(rail);
        use super::modal_owner::DesktopPortal;
        let frame = ShellFrameSlots {
            root,
            environment,
            background: window_background_layer,
            workbench_tint: glass.then(|| {
                oxideterm_gpui_ui::surface::in_app_frosted_glass_canvas_background(&self.tokens)
            }),
            title_row,
            left_rail,
            left_panel,
            tab_bar,
            tabs_in_titlebar,
            flush_active_leading_tab,
            active_titlebar_tab_opening: tabs_in_titlebar.then(|| {
                let tabs = self.main_window_tabs.clone();
                Rc::new(move |cx: &App| tabs.read(cx).active_tab_opening_span())
                    as Rc<dyn Fn(&App) -> Option<(f32, f32)>>
            }),
            center: content,
            right_panel,
            right_rail,
            overlays: Default::default(),
        }
            .when(embedded_sftp_resize_cursor_active, |root| {
                root.child(
                    canvas(
                        |_, _, _| (),
                        |_, _, window, _| {
                            // Keep the row-resize cursor stable while the
                            // pointer crosses either virtualized sidebar list.
                            window.set_window_cursor_style(CursorStyle::ResizeRow);
                        },
                    )
                    .absolute(),
                )
            })
            .when(zen_mode && !tabbar_visible, |root| {
                let top = window_shell::client_window_top_resize_inset(window);
                root.child(self.zen_exit.hot_zone(top, cx))
                    .when(self.zen_exit.visible(), |root| {
                        let shortcut = tabs::effective_shortcut_label("app.zenMode", &self.settings_store.settings().keybindings.overrides).unwrap_or_default();
                        let pill = self.zen_exit.pill(top, &root.environment, shortcut, &self.rails, cx);
                        root.child(pill)
                    })
            })
            .when(
                self.file_manager_bookmarks_resize_active(window.window_handle().window_id(), cx)
                    || self
                        .browser_pointer_capture_owner(cx)
                        .is_some_and(browser_behavior::pointer_capture_needs_workspace_overlay),
                |root| root.child(self.render_workspace_pointer_capture_overlay(cx)),
            )
            .when_some(self.render_session_sort_menu(cx), |root, menu| {
                root.child(menu)
            })
            .when_some(
                self.render_active_session_selection_menu(window, cx),
                |root, menu| root.child(menu),
            )
            .when_some(self.render_chrome_menu(cx), |root, menu| root.child(menu))
            .when_some(self.render_context_tools_menu(window, cx), |root, menu| {
                root.child(menu)
            })
            .when_some(self.rails.toolbar_menu.as_ref().map(|menu| {
                menu.render(&self.settings_store.settings().sidebar_ui, &self.tokens, &self.i18n, window, cx)
            }), |root, menu| root.child(menu))
            .at(DesktopPortal::ConnectionForm as u16)
            .child(self.connections.form_body())
            .at(DesktopPortal::SftpPresentation as u16)
            .when_some(self.render_sftp_presentation_dialog(cx), |root, dialog| {
                root.child(dialog)
            })
            .at(DesktopPortal::Launcher as u16)
            .when(self.local_shell_launcher_open, |root| {
                root.child(self.render_local_shell_launcher(window, cx))
            })
            .at(DesktopPortal::FormDialogs as u16)
            .child(self.connections.form_overlays())
            .child(self.connections.batch_menus())
            .at(DesktopPortal::HostKeyChallenge as u16)
            .child(self.connections.authentication())
            .child(self.connections.deploy_public_key_dialog())
            .at(DesktopPortal::AiEnable as u16)
            .child(self.settings_views.ai_confirm.clone())
            .at(DesktopPortal::AiSafety as u16)
            .when(
                self.ai.state.read(cx).chat_ui().safety_confirm_open,
                |root| root.child(self.ai_sidebar_layer(oxideterm_gpui_ai::sidebar::transcript::AiSidebarLayerKind::SafetyConfirm)),
            )
            .at(DesktopPortal::AiSummarize as u16)
            .when(
                self.ai.state.read(cx).chat_ui().summarize_confirm_open,
                |root| root.child(self.ai_sidebar_layer(oxideterm_gpui_ai::sidebar::transcript::AiSidebarLayerKind::SummaryConfirm)),
            )
            .at(DesktopPortal::AiClearAll as u16)
            .when(
                ai_chat_confirm_snapshot.as_ref().is_some_and(|snapshot| {
                    matches!(&snapshot.kind, ai_state::AiChatConfirmKind::ClearAll)
                }),
                |root| root.child(self.ai_sidebar_layer(oxideterm_gpui_ai::sidebar::transcript::AiSidebarLayerKind::ClearAllConfirm)),
            )
            .at(DesktopPortal::AiDeleteConversation as u16)
            .when(
                ai_chat_confirm_snapshot.as_ref().is_some_and(|snapshot| {
                    matches!(
                        &snapshot.kind,
                        ai_state::AiChatConfirmKind::DeleteConversation { .. }
                    )
                }),
                |root| root.child(self.ai_sidebar_layer(oxideterm_gpui_ai::sidebar::transcript::AiSidebarLayerKind::DeleteConversationConfirm)),
            )
            .at(DesktopPortal::AiDeleteMessage as u16)
            .when(
                ai_chat_confirm_snapshot.as_ref().is_some_and(|snapshot| {
                    matches!(
                        &snapshot.kind,
                        ai_state::AiChatConfirmKind::DeleteMessage { .. }
                    )
                }),
                |root| root.child(self.ai_sidebar_layer(oxideterm_gpui_ai::sidebar::transcript::AiSidebarLayerKind::DeleteMessageConfirm)),
            )
            .at(DesktopPortal::SettingsReset as u16)
            .when(
                overlay_confirm_snapshot.as_ref().is_some_and(|snapshot| {
                    matches!(
                        &snapshot.kind,
                        WorkspaceOverlayConfirmKind::SettingsReset
                            | WorkspaceOverlayConfirmKind::CommandHistoryClear { .. }
                    )
                }),
                |root| root.child(self.render_settings_reset_confirm_dialog(cx)),
            )
            .at(DesktopPortal::SettingsDataDirectory as u16)
            .when_some(
                self.settings_views.window_chrome.read(cx).state.data_directory
                    .and_then(|_| self.render_settings_data_directory_confirm_dialog(cx)),
                |root, dialog| root.child(dialog),
            )
            .at(DesktopPortal::RemoteShellIntegration as u16)
            .when_some(
                self.render_remote_shell_integration_confirm(cx),
                |root, dialog| root.child(dialog),
            )
            .at(DesktopPortal::TerminalTriggerQuickCommand as u16)
            .when_some(
                self.render_terminal_trigger_quick_command_confirm(cx),
                |root, dialog| root.child(dialog),
            )
            .at(DesktopPortal::ProgramResume as u16)
            .when_some(
                self.render_program_resume_confirm_dialog(cx),
                |root, dialog| root.child(dialog),
            )
            .at(DesktopPortal::CloudSync as u16)
            .child(self.cloud_sync_confirm.clone())
            .at(DesktopPortal::NodeDisconnect as u16)
            .when(
                matches!(
                    overlay_confirm_snapshot
                        .as_ref()
                        .map(|snapshot| &snapshot.kind),
                    Some(WorkspaceOverlayConfirmKind::NodeDisconnect { .. })
                ),
                |root| root.child(self.render_node_disconnect_confirm_dialog(cx)),
            )
            .at(DesktopPortal::TabClose as u16)
            .when(tab_close_confirm_open, |root| {
                root.child(self.render_tab_close_confirm_dialog(cx))
            })
            // Host Tools owns the paint order inside this contiguous portal span.
            .at(DesktopPortal::HostProcessConfirm as u16)
            .child(self.host_tools_portal(cx))
            .at(DesktopPortal::NativePluginConfirm as u16)
            .when_some(
                self.render_native_plugin_confirm_dialog(cx),
                |root, dialog| root.child(dialog),
            )
            // Tab renaming is a main-window portal and never remounts the terminal tab.
            .at(DesktopPortal::TabRename as u16)
            .when_some(self.render_tab_rename_dialog(cx), |root, dialog| {
                root.child(dialog)
            })
            .at(DesktopPortal::ArchiveCommand as u16)
            .when_some(self.render_archive_command(window, cx), |root, dialog| {
                root.child(dialog)
            })
            // Tab-owned dialogs are portaled here so their backdrops cover all window chrome.
            .at(DesktopPortal::ActiveTabWindowModal as u16)
            .children(active_tab_window_modals)
            .children(sidebar_sftp_modal)
            .children(sidebar_session_manager_modals)
            .when_some(settings_select_overlay, |root, overlay| root.child(overlay))
            .when_some(
                self.render_native_plugin_select_overlay(window, cx),
                |root, overlay| root.child(overlay),
            )
            .when_some(
                self.render_ai_sidebar_floating_overlay(window, cx),
                |root, overlay| root.child(overlay),
            )
            .when(self.terminal.read(cx).broadcast.broadcast_menu_open(), |root| {
                let placement = if self.settings_store.settings().terminal.command_bar.enabled {
                    let bar_bottom = self
                        .select_anchors
                        .get(&SelectAnchorId::TerminalCommandBar)
                        .map(|anchor| {
                            let viewport_h = f32::from(window.viewport_size().height);
                            (viewport_h - f32::from(anchor.bounds.top()))
                                .max(oxideterm_gpui_command_sender::toolbar::TERMINAL_COMMAND_TOOLBAR_HEIGHT)
                                + oxideterm_gpui_command_sender::toolbar::TERMINAL_COMMAND_BAR_POPOVER_GAP
                        })
                        .unwrap_or(
                            oxideterm_gpui_command_sender::toolbar::TERMINAL_COMMAND_BAR_POPOVER_BOTTOM,
                        );
                    actions::TerminalBroadcastMenuPlacement::Bottom(bar_bottom)
                } else {
                    actions::TerminalBroadcastMenuPlacement::Top(
                        effective_titlebar_height + self.tokens.metrics.tabbar_height + 6.0,
                    )
                };
                root.child(self.workspace_context_menu_backdrop(
                    self.render_terminal_broadcast_menu(placement, cx),
                    cx,
                ))
            })
            .when_some(
                self.render_detached_tab_return_handoff(window, cx),
                |root, handoff| root.child(handoff),
            )
            .when_some(
                self.render_tab_detach_drag_preview(window, cx),
                |root, preview| root.child(preview),
            )
            .when_some(self.render_split_drop_preview(window), |root, preview| {
                root.child(preview)
            })
            .when_some(self.tab_context_menu.as_ref(), |root, (_, menu)| {
                root.child(menu.clone())
            })
            .at(DesktopPortal::TerminalCastPlayer as u16)
            .when_some(self.render_terminal_cast_player(cx), |root, player| {
                root.child(player)
            })
            .at(DesktopPortal::TerminalSessionLogs as u16)
            .when_some(
                self.terminal
                    .read(cx)
                    .session_log_viewer()
                    .filter(|view| view.read(cx).is_open()),
                |root, viewer| root.child(viewer),
            )
            .at(DesktopPortal::ThemeEditor as u16)
            .when(self.settings_views.window_chrome.read(cx).state.theme_editor.is_some(), |root| {
                // Theme editing is a workspace modal, not a settings-pane overlay.
                // Mount it here so the backdrop covers every persistent chrome region.
                root.child(self.settings_views.theme_editor_dialog.clone())
            })
            .at(DesktopPortal::SettingsSshConfigImport as u16)
            .when_some(
                self.settings_views.window_chrome.read(cx).state.ssh_import
                    .and_then(|_| self.render_settings_ssh_config_import_dialog(cx)),
                |root, modal| {
                    // Both Settings and Connections launch the same workspace
                    // import flow, so its modal cannot be owned by either page.
                    root.child(modal)
                },
            )
            .at(DesktopPortal::TerminalCommandSpecsEditor as u16)
            .when(self.settings_views.window_chrome.read(cx).state.command_specs, |root| {
                // Structured command specs use the same workspace-wide modal
                // ownership so the settings list never contains a nested editor.
                root.child(self.settings_views.command_specs_dialog.clone())
            })
            .at(DesktopPortal::TerminalTriggerEditor as u16)
            .when(self.settings_views.window_chrome.read(cx).state.terminal_trigger_editor, |root| {
                root.child(self.settings_views.terminal_trigger_editor.clone())
            })
            .at(DesktopPortal::SemanticSchemeEditor as u16)
            .when({
                let settings = &self.settings_views.window_chrome.read(cx).state;
                settings.semantic_scheme_editor || settings.highlight_rule_editor_index.is_some()
            }, |root| root.child(self.settings_views.highlight_editor.clone()))
            .at(DesktopPortal::PublicMcpClientEditor as u16)
            .when_some(
                self.settings_views.window_chrome.read(cx).state.public_mcp_client.is_some()
                    .then(|| self.render_public_mcp_client_editor_modal(cx)).flatten(),
                |root, modal| root.child(modal),
            )
            .at(DesktopPortal::QuickCommandsManager as u16)
            .when(
                self.terminal.read(cx).quick_commands.manager_open(),
                |root| {
                    // Quick command editing is independent from the compact
                    // command-bar launcher and must cover all workspace chrome.
                    root.child(self.render_quick_commands_manager_modal(cx))
                },
            )
            .at(DesktopPortal::AiTextEditor as u16)
            .child(self.settings_views.ai_text_editor.clone())
            .at(DesktopPortal::OxideImport as u16)
            .child(self.connections.oxide_dialogs())
            .at(DesktopPortal::BatchAdd as u16)
            .child(self.connections.batch_dialog())
            .at(DesktopPortal::CommandPalette as u16)
            .when(self.command_palette.read(cx).is_open(), |root| {
                root.child(self.palette_surface.clone())
            })
            .at(DesktopPortal::ModernUiPrompt as u16)
            .when(self.modern_ui_prompt_visible(), |root| {
                root.child(self.render_modern_ui_prompt_modal(cx))
            })
            .at(DesktopPortal::LegalNotice as u16)
            .when(
                overlay_confirm_snapshot.as_ref().is_some_and(|snapshot| {
                    matches!(
                        &snapshot.kind,
                        WorkspaceOverlayConfirmKind::LegalNotice
                            | WorkspaceOverlayConfirmKind::ThirdPartyNotices
                    )
                }),
                |root| root.child(self.render_help_legal_notice_dialog(cx)),
            )
            .at(DesktopPortal::NativeUpdateReleaseNotes as u16)
            .when(
                overlay_confirm_snapshot.as_ref().is_some_and(|snapshot| {
                    matches!(
                        &snapshot.kind,
                        WorkspaceOverlayConfirmKind::NativeUpdateReleaseNotes
                    )
                }),
                |root| root.child(self.render_native_update_release_notes_dialog(cx)),
            )
            .at(DesktopPortal::Shortcuts as u16)
            .when(self.shortcuts_modal.open, |root| {
                root.child(self.render_shortcuts_modal(cx))
            })
            .at(DesktopPortal::AppLockDialog as u16)
            .when_some(self.render_app_lock_dialog(cx), |root, dialog| {
                root.child(dialog)
            })
            .at(DesktopPortal::MermaidZoom as u16)
            .when(self.mermaid_zoom.is_some(), |root| {
                root.child(self.render_mermaid_zoom_modal(window, cx))
            })
            .at(DesktopPortal::AiFloatingApproval as u16)
            .child({
                let remote_desktop_fullscreen = window.is_fullscreen()
                    && self
                        .active_content_tab(cx)
                        .is_some_and(|tab| tab.kind == TabKind::RemoteDesktop);
                let right_offset = self.tabbar_right_width();
                let external_approvals = self.pending_public_mcp_floating_approvals(cx);
                self.ai.floating_approval.update(cx, |overlay, cx| {
                    overlay.configure(
                        oxideterm_gpui_ai::floating_approval::FloatingApprovalFrame {
                            ai_sidebar_visible: self.ai_sidebar_visible(),
                            remote_desktop_fullscreen,
                            right_offset,
                            tokens: self.tokens,
                            i18n: self.i18n.clone(),
                            external_approvals,
                        },
                        cx,
                    );
                });
                self.ai.floating_approval.clone()
            })
            .children(overlay_layers)
            .when(self.app_lock.unlock_exiting, |root| {
                root.child(self.render_app_lock_exit_overlay(window, cx))
            })
            .child(WorkspaceImeElement::new(
                cx.entity(),
                self.focus_handle.clone(),
                window.window_handle().window_id(),
            ))
            ;
        ShellContent::Frame(frame)
    }
}

impl WorkspaceApp {
    pub(in crate::workspace) fn render_workspace_pointer_capture_overlay(
        &self,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.rails.resizing_side().is_some() {
            return oxideterm_gpui_shell::rail_resize_capture(cx);
        }
        let cursor = match self.browser_pointer_capture_owner(cx) {
            Some(browser_behavior::BrowserPointerCaptureOwner::TabDrag) => CursorStyle::ClosedHand,
            Some(
                browser_behavior::BrowserPointerCaptureOwner::EmbeddedSftpSidebarResize
                | browser_behavior::BrowserPointerCaptureOwner::SftpQueueResize
                | browser_behavior::BrowserPointerCaptureOwner::TerminalCommandSenderResize
                | browser_behavior::BrowserPointerCaptureOwner::TerminalQuickCommandsResize,
            ) => CursorStyle::ResizeRow,
            _ => CursorStyle::ResizeColumn,
        };
        div()
            .id("workspace-pointer-capture-overlay")
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .bottom_0()
            .cursor(cursor)
            // Scroll-heavy surfaces can stop bubbling after data arrives, so
            // captured resizes and scrollbar drags move through this top layer.
            .occlude()
            .bg(rgba(0x00000000))
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, cx| {
                this.update_file_manager_bookmarks_resize(event, window, cx);
                this.update_embedded_sftp_sidebar_resize(event, window, cx);
                this.update_sftp_resize(event, window, cx);
                this.update_terminal_command_sender_resize(event, window, cx);
                this.update_terminal_quick_commands_resize(event, cx);
                cx.stop_propagation();
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, event: &MouseUpEvent, window, cx| {
                    this.finish_workspace_pointer_captures(event, window, cx);
                    cx.stop_propagation();
                }),
            )
            .into_any_element()
    }

    pub(in crate::workspace) fn finish_workspace_pointer_captures(
        &mut self,
        event: &MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let capture_owner = self.browser_pointer_capture_owner(cx);
        let resized_bookmarks =
            self.finish_file_manager_bookmarks_resize(window.window_handle().window_id(), cx);
        let was_read_only_dragging = self.read_only_selection_drag_active();
        self.finish_rail_resize(cx);
        self.finish_embedded_sftp_sidebar_resize(cx);
        self.finish_sftp_resize(cx);
        self.finish_terminal_command_sender_resize(cx);
        self.finish_terminal_quick_commands_resize(cx);
        self.finish_group_resize(cx);
        self.finish_split_drag(cx);
        self.finish_settings_slider_drag(cx);
        self.finish_terminal_cast_seek_drag(cx);
        self.finish_ime_selection_drag(cx);
        self.stop_selectable_text_autoscroll();
        if let Some(drag) = self.detached_tab_return_drag {
            self.finish_detached_tab_return_drag(drag.tab_id, event, window, cx);
        }
        let cancelled_sftp_drag = self.cancel_sftp_drag_capture(cx);
        if cancelled_sftp_drag {
            cx.notify();
        }
        if capture_owner.is_some()
            || was_read_only_dragging
            || cancelled_sftp_drag
            || resized_bookmarks
        {
            cx.stop_propagation();
        }
    }

    pub(in crate::workspace) fn render_mermaid_zoom_modal(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(state) = self
            .mermaid_zoom
            .as_ref()
            .filter(|state| state.window_id == window.window_handle().window_id())
        else {
            return div().into_any_element();
        };
        let viewport = window.viewport_size();
        let max_width = f32::from(viewport.width) * 0.92;
        let max_height = f32::from(viewport.height) * 0.86;
        let title = self.i18n.t("markdown.mermaid_expand");
        let subtitle = state
            .source
            .lines()
            .find(|line| !line.trim().is_empty())
            .map(|line| line.trim().to_string())
            .unwrap_or_else(|| "Mermaid".to_string());

        let modal_card = oxideterm_gpui_ui::modal_container(&self.tokens)
            .w(px(max_width.min(state.width + 48.0).max(360.0)))
            .max_h(px(max_height))
            .flex()
            .flex_col()
            .on_mouse_down(MouseButton::Left, |_event, _window, cx| {
                cx.stop_propagation();
            })
            .child(oxideterm_gpui_ui::modal_header(
                &self.tokens,
                title,
                subtitle,
            ))
            .when_some(state.render_error.as_ref(), |modal, error| {
                modal.child(
                    div()
                        .px_3()
                        .text_size(px(self.tokens.metrics.ui_text_sm))
                        .text_color(rgb(self.tokens.ui.error))
                        .child(format!(
                            "{}: {error}",
                            self.i18n.t("markdown.mermaid_unsupported")
                        )),
                )
            })
            .child(
                oxideterm_gpui_ui::modal_body(&self.tokens)
                    .id("mermaid-zoom-modal-body-scroll")
                    .flex_1()
                    .min_h(px(0.0))
                    .selectable_overflow_y_scroll(
                        &self.selectable_text_scroll_handle("mermaid-zoom-modal-body-scroll"),
                    )
                    .child(
                        div().w_full().overflow_x_scrollbar().child(
                            div()
                                .w(px(state.width.max(1.0)))
                                .h(px(state.height.max(1.0)))
                                .child(
                                    gpui::img(state.image.clone())
                                        .w(px(state.width.max(1.0)))
                                        .h(px(state.height.max(1.0))),
                                ),
                        ),
                    ),
            );
        deferred(oxideterm_gpui_ui::modal::staged_dialog_overlay(
            &self.tokens,
            "mermaid-zoom-dialog",
            oxideterm_gpui_ui::modal::TauriBackdropRole::Dialog,
            oxideterm_gpui_ui::modal::staged_overlay_root().on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _event, _window, cx| {
                    this.mermaid_zoom = None;
                    cx.stop_propagation();
                    cx.notify();
                }),
            ),
            modal_card,
            8.0,
            oxideterm_gpui_ui::motion::MotionDuration::Control,
            true,
        ))
        .with_priority(oxideterm_gpui_ui::modal::TAURI_POPOVER_LAYER_PRIORITY)
        .into_any_element()
    }
}

impl WorkspaceApp {
    pub(in crate::workspace) fn queue_workspace_tooltip(
        &mut self,
        id: impl Into<String>,
        label: impl Into<String>,
        x: f32,
        y: f32,
        cx: &mut Context<Self>,
    ) {
        self.apply_workspace_overlay_intent(
            WorkspaceOverlayIntent::QueueTooltip {
                id: id.into(),
                label: label.into(),
                x,
                y,
            },
            cx,
        );
    }

    pub(in crate::workspace) fn clear_workspace_tooltip(
        &mut self,
        id: &str,
        cx: &mut Context<Self>,
    ) {
        self.apply_workspace_overlay_intent(
            WorkspaceOverlayIntent::ClearTooltip { id: id.to_string() },
            cx,
        );
    }

    pub(in crate::workspace) fn suppress_workspace_tooltip(
        &mut self,
        id: &str,
        cx: &mut Context<Self>,
    ) {
        self.apply_workspace_overlay_intent(
            WorkspaceOverlayIntent::SuppressTooltip { id: id.to_string() },
            cx,
        );
    }

    pub(in crate::workspace) fn suppress_active_workspace_tooltip(
        &mut self,
        cx: &mut Context<Self>,
    ) -> bool {
        self.apply_workspace_overlay_intent(WorkspaceOverlayIntent::SuppressActiveTooltip, cx)
    }

    pub(in crate::workspace) fn clear_all_workspace_tooltips(
        &mut self,
        cx: &mut Context<Self>,
    ) -> bool {
        self.overlay.update(cx, |overlay, cx| {
            overlay.apply_intent(WorkspaceOverlayIntent::ClearAllTooltips, cx)
        })
    }

    pub(in crate::workspace) fn apply_workspace_overlay_intent(
        &self,
        intent: WorkspaceOverlayIntent,
        cx: &mut Context<Self>,
    ) -> bool {
        self.overlay
            .update(cx, |overlay, cx| overlay.apply_intent(intent, cx))
    }

    pub(in crate::workspace) fn push_workspace_notice(&self, notice: TerminalNotice, cx: &App) {
        // Producers submit through the Entity-owned channel so the root never
        // retains a second sender or owns delivery lifetime.
        let _ = self.overlay.read(cx).notice_sender().send(notice);
    }

    pub(in crate::workspace) fn handle_workspace_terminal_event(
        &mut self,
        event: &WorkspaceTerminalEvent,
        cx: &mut Context<Self>,
    ) {
        match event {
            WorkspaceTerminalEvent::GitMetadataChanged => {
                cx.notify();
            }
            WorkspaceTerminalEvent::ProjectMetadataChanged => {
                if let Some(key) = self.active_terminal_project_key(cx) {
                    self.terminal_tools.update(cx, |terminal, _cx| {
                        terminal.ensure_project_task_highlight(&key);
                    });
                }
                cx.notify();
            }
        }
    }

    pub(in crate::workspace) fn apply_workspace_runtime_connection_trace_event(
        &mut self,
        event: ConnectionTraceEvent,
        cx: &mut Context<Self>,
    ) {
        self.apply_workspace_overlay_intent(
            WorkspaceOverlayIntent::ConnectionTraceEvents(vec![event]),
            cx,
        );
    }
}
