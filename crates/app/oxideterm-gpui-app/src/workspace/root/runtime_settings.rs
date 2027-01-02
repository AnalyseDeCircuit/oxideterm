use super::super::*;
use super::init::{terminal_highlight_rules, terminal_preference_overrides};
use oxideterm_network_proxy::install_application_proxy_policy_from_settings;
use oxideterm_settings::PersistedSettings;

impl WorkspaceApp {
    pub(in crate::workspace) fn apply_loaded_settings_to_runtime(
        &mut self,
        previous_settings: &PersistedSettings,
        settings: &PersistedSettings,
        cx: &mut Context<Self>,
    ) {
        self.apply_settings_changes(previous_settings, settings, false, cx);
    }

    pub(in crate::workspace) fn apply_settings_changes(
        &mut self,
        previous_settings: &PersistedSettings,
        settings: &PersistedSettings,
        connections_changed: bool,
        cx: &mut Context<Self>,
    ) {
        let locale_changed = previous_settings.general.language != settings.general.language;
        let before = &previous_settings.terminal;
        let after = &settings.terminal;
        let old_bar = &before.command_bar;
        let bar = &after.command_bar;
        macro_rules! changed {
            ($($field:ident),+ $(,)?) => { $(before.$field != after.$field)||+ };
        }
        let appearance_changed = previous_settings.appearance != settings.appearance
            || previous_settings.custom_themes != settings.custom_themes;
        // Backgrounds also feed the shared window tokens. Toolbar-only changes do not.
        let visual = appearance_changed
            || changed!(
                theme,
                system_themes,
                background_enabled,
                background_image,
                background_opacity,
                background_blur,
                background_fit,
                background_alignment,
                background_effect,
                background_readability,
                background_surface_opacity,
                background_pause_on_input,
                background_parallax,
                background_camera,
                background_day_cycle,
                system_backgrounds,
                background_max_width,
                background_max_height,
                background_max_fps,
                background_scope,
                background_enabled_tabs,
            );
        let typography = changed!(
            font_family,
            custom_font_family,
            cjk_font_family,
            font_size,
            font_weight,
            line_height
        );
        let awareness_changed =
            old_bar.current_directory_awareness != bar.current_directory_awareness;
        let pane_changed = visual
            || typography
            || awareness_changed
            || before.autosuggest.enabled != after.autosuggest.enabled
            || before.autosuggest.ssh_client_side_history_fallback
                != after.autosuggest.ssh_client_side_history_fallback
            || changed!(
                font_ligatures,
                character_spacing,
                padding_horizontal,
                padding_vertical,
                cursor_style,
                cursor_blink,
                cursor_trail,
                scrollback,
                smooth_scroll,
                optical_bloom,
                crt_effect,
                bell_style,
                terminal_encoding,
                backspace_sequence,
                delete_sequence,
                show_fps_overlay,
                paste_protection,
                smart_copy,
                osc52_clipboard,
                osc52_clipboard_read,
                osc_notifications,
                osc_png_read,
                osc_png_write,
                local_resume,
                copy_on_select,
                middle_click_paste,
                right_click_paste,
                right_click_paste_respects_mouse_tracking,
                open_links_with_modifier,
                detect_file_paths_as_links,
                timestamp_hover,
                timestamp_precision,
                application_mouse_first,
                selection_requires_shift,
                free_type_mode,
                session_log,
                command_marks,
                semantic_coloring,
                selection_highlighting,
                semantic_scheme,
                semantic_custom_scheme,
                custom_semantic_schemes,
                highlight_rules,
                highlight_rule_sets,
                default_highlight_rule_set,
                in_band_transfer,
                terminal_drop_fallback,
                xmodem_block_size,
                kermit,
                graphics,
                unicode,
            );
        let bar_enabled_changed = old_bar.enabled != bar.enabled;
        let metadata_changed = bar_enabled_changed
            || awareness_changed
            || old_bar.git_status != bar.git_status
            || old_bar.project_tasks != bar.project_tasks;
        let sidebar_changed = previous_settings.sidebar_ui != settings.sidebar_ui;
        if previous_settings.diagnostics.log_level != settings.diagnostics.log_level {
            crate::logging::set_log_level(settings.diagnostics.log_level, settings);
        }
        tracing::debug!(
            theme = %settings.appearance.theme,
            language = ?settings.general.language,
            update_channel = ?settings.general.update_channel,
            update_source = ?settings.general.update_source,
            log_level = ?settings.diagnostics.log_level,
            "applied runtime settings"
        );
        if previous_settings.sidebar_ui.zen_mode != settings.sidebar_ui.zen_mode
            || previous_settings.appearance.zen_mode_keep_tabbar
                != settings.appearance.zen_mode_keep_tabbar
        {
            self.zen_exit.reset();
            self.apply_workspace_overlay_intent(WorkspaceOverlayIntent::ClearZenHint, cx);
        }
        if previous_settings.sidebar_ui.expand_groups_by_default
            != settings.sidebar_ui.expand_groups_by_default
        {
            self.apply_host_list_expand_groups_default(cx);
        }
        if previous_settings.sidebar_ui.show_connection_type_badges
            != settings.sidebar_ui.show_connection_type_badges
        {
            self.connections.session_manager.update(cx, |_, cx| {
                cx.notify();
            });
        }
        if previous_settings.keybindings != settings.keybindings {
            crate::keybindings::install_keybinding_settings(&settings.keybindings, cx);
            #[cfg(target_os = "macos")]
            {
                let menus = crate::platform::app_menus(settings);
                // Settings callbacks install the new bindings after this settings update.
                cx.defer(move |cx| cx.set_menus(menus));
            }
        }
        let network_changed = previous_settings.network != settings.network;
        if network_changed {
            install_application_proxy_policy_from_settings(settings, &self.connection_store);
        }
        let previous = &previous_settings.ai.providers;
        let current = &settings.ai.providers;
        fn route(
            p: &serde_json::Value,
        ) -> (Option<&serde_json::Value>, Option<&serde_json::Value>) {
            (p.get("id"), p.get("proxy"))
        }
        if network_changed || previous.iter().map(route).ne(current.iter().map(route)) {
            oxideterm_ai::provider_proxy::configure(settings, &self.connection_store);
            // A password draft belongs to the provider and endpoint where it was entered.
            if let Some(SettingsInput::AiProxyPassword(index)) = self
                .settings_workspace
                .read(cx)
                .settings_entity_focused_input()
                && previous.get(index).map(route) != current.get(index).map(route)
            {
                self.settings_workspace
                    .update(cx, |state, cx| state.blur_settings_entity_input(cx));
            }
            self.ai.state.update(cx, |ai, _| {
                for (index, provider) in current.iter().enumerate() {
                    if (network_changed || previous.get(index).map(route) != Some(route(provider)))
                        && let Some(id) = oxideterm_ai::provider_id(provider)
                    {
                        ai.invalidate_selector_provider_status(&id);
                    }
                }
            });
        }
        let was_catalog_allowed = previous_settings.ai.model_catalog_sync_enabled
            && !previous_settings.general.effective_offline_mode();
        let is_catalog_allowed =
            settings.ai.model_catalog_sync_enabled && !settings.general.effective_offline_mode();
        if previous_settings.ai.model_catalog_sync_enabled != settings.ai.model_catalog_sync_enabled
            || was_catalog_allowed != is_catalog_allowed
            || previous_settings.general != settings.general
        {
            oxideterm_ai::set_models_dev_catalog_sync_policy(
                settings.ai.model_catalog_sync_enabled,
                settings.general.effective_offline_mode(),
            );
        }
        if !was_catalog_allowed && is_catalog_allowed {
            let task = self
                .forwarding_runtime
                .spawn(oxideterm_ai::refresh_models_dev_catalog_if_stale(false));
            cx.spawn(async move |weak, cx| {
                if matches!(task.await, Ok(Ok(true))) {
                    let _ = weak.update(cx, |workspace, cx| {
                        workspace
                            .settings_views
                            .surface
                            .update(cx, |_, cx| cx.notify());
                        cx.notify();
                    });
                }
            })
            .detach();
        }
        if previous_settings.network.upstream_proxy != settings.network.upstream_proxy {
            self.discovery
                .set_global_proxy(&settings.network.upstream_proxy);
        }
        if previous_settings.appearance.app_icon != settings.appearance.app_icon {
            // Replacing the macOS application icon decodes the bundled image on the main thread,
            // so unrelated form edits must not repeat that work.
            crate::app_icon::install_runtime_app_icon(settings.appearance.app_icon);
        }
        if previous_settings.terminal.cjk_font_family != settings.terminal.cjk_font_family
            || previous_settings.terminal.font_family != settings.terminal.font_family
        {
            let has_terminal = !self.tab_host.read(cx).panes().is_empty();
            let load_fonts = if has_terminal {
                bundled_fonts::load_terminal_font_open_critical
            } else {
                bundled_fonts::load_ui_startup_fonts
            };
            if let Err(error) = load_fonts(settings, &cx.text_system()) {
                tracing::warn!(
                    error = %format!("{error:#}"),
                    "failed to load selected bundled terminal font; falling back to system fonts"
                );
            }

            cx.set_global(bundled_fonts::terminal_font_loader(settings));
        }
        if locale_changed {
            self.i18n
                .set_locale(locale_from_settings(settings.general.language));
            let compact_placeholder = self.i18n.t("terminal.command_bar.command_placeholder");
            let expanded_placeholder = self.i18n.t("terminal.sender.placeholder");
            let context_menu_labels = oxideterm_gpui_editor::EditorContextMenuLabels {
                copy: self.i18n.t("menu.copy"),
                cut: self.i18n.t("fileManager.cut"),
                paste: self.i18n.t("menu.paste"),
                select_all: self.i18n.t("fileManager.selectAll"),
            };
            self.terminal_command_sender.update(cx, |sender, cx| {
                sender.set_localized_labels(
                    compact_placeholder,
                    expanded_placeholder,
                    context_menu_labels,
                    cx,
                );
            });
        }
        let local_history = settings.terminal.autosuggest.local_shell_history;
        if previous_settings.terminal.autosuggest.local_shell_history != local_history {
            self.local_terminal_histories.set_enabled(local_history);
            if self.active_terminal_kind(cx)
                == Some(oxideterm_terminal::TerminalSessionKind::LocalPty)
            {
                self.terminal_command_sender.update(cx, |sender, cx| {
                    sender.dismiss_compact_suggestions();
                    cx.notify();
                });
            }
        }
        if previous_settings.terminal.autosuggest.save_history
            != settings.terminal.autosuggest.save_history
            || previous_settings
                .terminal
                .autosuggest
                .history_retention_days
                != settings.terminal.autosuggest.history_retention_days
        {
            self.terminal_history_store.configure(
                settings.terminal.autosuggest.save_history,
                settings.terminal.autosuggest.history_retention_days,
            );
        }
        if previous_settings.general.language != settings.general.language {
            self.refresh_native_plugin_terminal_hooks(cx);
            cx.set_menus(crate::platform::app_menus(settings));
            oxideterm_gpui_editor::EditorLanguagePlugins::set_labels(
                self.i18n.t("plugin.language_missing"),
                self.i18n.t("plugin.load_failed_default"),
                self.i18n.t("plugin.language_manage"),
                self.i18n.t("plugin.language_dismiss"),
                cx,
            );
        }
        if previous_settings.general.minimize_to_tray_on_close
            != settings.general.minimize_to_tray_on_close
        {
            oxideterm_desktop_presence::set_keep_running_on_close(
                settings.general.minimize_to_tray_on_close,
            );
        }
        if visual {
            self.refresh_settings_visuals(settings, cx);
        }

        if previous_settings.sftp != settings.sftp {
            self.sftp_transfer_manager
                .apply_settings(sftp_runtime_settings_from_settings(&settings));
        }
        if settings.sftp.follow_terminal_directory
            && !previous_settings.sftp.follow_terminal_directory
        {
            self.maybe_auto_follow_sftp_terminal_directory(None, cx);
        }
        if previous_settings.terminal.command_bar.show_command_sender
            != settings.terminal.command_bar.show_command_sender
        {
            let show_command_sender = settings.terminal.command_bar.show_command_sender;
            self.terminal_command_sender.update(cx, |sender, cx| {
                sender.set_visible(show_command_sender, cx);
            });
        }
        if metadata_changed || old_bar.show_current_directory != bar.show_current_directory {
            if !settings.terminal.command_bar.enabled
                || !settings.terminal.command_bar.project_tasks
            {
                // Close stale project task UI when the owning awareness feature is disabled.
                self.close_terminal_project_panel(cx);
            }
            if !settings.terminal.command_bar.enabled
                || !settings.terminal.command_bar.current_directory_awareness
                || !settings.terminal.command_bar.show_current_directory
            {
                // CWD picker state is transient command-bar chrome; disabling the
                // feature should not leave an orphaned popover around.
                self.close_terminal_cwd_picker(cx);
            }
        }
        if previous_settings.terminal.broadcast_groups != settings.terminal.broadcast_groups {
            let saved_group_ids = settings
                .terminal
                .broadcast_groups
                .iter()
                .map(|group| group.id)
                .collect();
            self.terminal.update(cx, |terminal, _| {
                // Settings refresh cannot recruit new windows into an already-running group.
                terminal
                    .broadcast
                    .sync_groups_mut()
                    .retain_groups(&saved_group_ids);
                if terminal
                    .broadcast
                    .selected_broadcast_group_id()
                    .is_some_and(|id| !saved_group_ids.contains(&id))
                {
                    terminal.broadcast.clear_selected_broadcast_group();
                }
            });
        }
        if previous_settings.sidebar_ui.closed_session_retention_secs
            != settings.sidebar_ui.closed_session_retention_secs
        {
            self.configure_session_retention(cx);
        }
        if previous_settings.connection_pool.idle_timeout_secs
            != settings.connection_pool.idle_timeout_secs
        {
            self.ssh_registry
                .set_idle_timeout(settings.connection_pool.idle_timeout());
        }
        let shell_changed = previous_settings.terminal.remote_shell_integration_mode
            != settings.terminal.remote_shell_integration_mode
            || previous_settings.terminal.remote_shell_integration_deferred
                != settings.terminal.remote_shell_integration_deferred
            || awareness_changed;
        let latency_changed = (old_bar.enabled && old_bar.ssh_latency)
            != (bar.enabled && bar.ssh_latency)
            || old_bar.ssh_latency_interval_secs != bar.ssh_latency_interval_secs;
        if latency_changed || previous_settings.reconnect != settings.reconnect || shell_changed {
            self.workspace_runtime.update(cx, |runtime, cx| {
                if latency_changed {
                    runtime.configure_ssh_latency(
                        settings.terminal.command_bar.enabled
                            && settings.terminal.command_bar.ssh_latency,
                        settings.terminal.command_bar.ssh_latency_interval_secs,
                        cx,
                    );
                }
                if previous_settings.reconnect != settings.reconnect {
                    runtime.configure_reconnect(
                        settings.reconnect.enabled,
                        reconnect_timing_from_settings(&settings),
                        reconnect_max_attempts_from_settings(&settings),
                        cx,
                    );
                }
                if shell_changed {
                    runtime.configure_remote_shell_integration(
                        settings.terminal.remote_shell_integration_mode,
                        settings.terminal.command_bar.current_directory_awareness,
                        settings.terminal.remote_shell_integration_deferred.clone(),
                    );
                }
            });
        }
        if previous_settings.terminal.highlight_tab_on_new_output
            != settings.terminal.highlight_tab_on_new_output
        {
            self.tab_host.update(cx, |tab_host, _cx| {
                tab_host.configure_terminal_output_highlight(
                    settings.terminal.highlight_tab_on_new_output,
                );
            });
        }
        if previous_settings.ide.agent_mode != settings.ide.agent_mode {
            self.ide_workspace.update(cx, |ide, _cx| {
                ide.set_automation_mode(crate::workspace::ide::node_agent_mode_from_settings(
                    &settings,
                ));
            });
        }
        // Monitoring settings own recurring remote shells and page-scoped GPU work.
        if connections_changed
            || locale_changed
            || sidebar_changed
            || previous_settings.host_tools != settings.host_tools
            || previous_settings.local_host_tools != settings.local_host_tools
            || previous_settings.ai.enabled != settings.ai.enabled
        {
            self.apply_host_tool_monitoring_settings(cx);
        }
        if !self.tokens.motion.enabled {
            self.disclosure_motions.clear();
        }
        let before = &previous_settings.sidebar_ui;
        let after = &settings.sidebar_ui;
        if before.zen_mode != after.zen_mode
            || before.navigation_hidden != after.navigation_hidden
            || before.tools_hidden != after.tools_hidden
            || before.navigation_floating != after.navigation_floating
            || before.tools_floating != after.tools_floating
            || before.collapsed != after.collapsed
            || before.ai_sidebar_collapsed != after.ai_sidebar_collapsed
            || before.width != after.width
            || before.ai_sidebar_width != after.ai_sidebar_width
            || before.active_section != after.active_section
            || before.context_panel != after.context_panel
            || before.host_tool != after.host_tool
            || (previous_settings.ai.enabled
                && !settings.ai.enabled
                && self.rails.context_panel == ContextSidebarPanel::Assistant)
        {
            self.restore_sidebar_layout(cx);
        }
        if connections_changed
            || pane_changed
            || locale_changed
            || previous_settings.local_terminal != settings.local_terminal
            || previous_settings.buffer != settings.buffer
            || previous_settings.keybindings.overrides != settings.keybindings.overrides
        {
            self.apply_terminal_preferences_to_panes(cx);
        }
        if locale_changed {
            self.sync_plugin_toolbar_state(cx);
        }
        if sidebar_changed
            || appearance_changed
            || previous_settings.ai.enabled != settings.ai.enabled
        {
            self.sync_plugin_overlay_visibility(cx);
        }
        if visual || typography || locale_changed || previous_settings.ide != settings.ide {
            self.apply_ide_runtime_settings_to_surfaces(cx);
        }
        if previous_settings.connection_defaults.video_decode
            != settings.connection_defaults.video_decode
        {
            self.remote_desktop.update(cx, |desktops, cx| {
                desktops.sync_decode_preference(settings.connection_defaults.video_decode, cx);
            });
        }
        if visual
            || locale_changed
            || previous_settings.keybindings.remote_desktop != settings.keybindings.remote_desktop
        {
            self.remote_desktop.update(cx, |desktops, cx| {
                desktops.sync_keyboard_settings(&settings.keybindings.remote_desktop, cx);
                desktops.notify_panels(cx);
            });
        }
        if visual
            || typography
            || locale_changed
            || bar_enabled_changed
            || old_bar.quick_commands_enabled != bar.quick_commands_enabled
        {
            self.sync_terminal_command_sender_appearance(cx);
        }
        if old_bar.quick_commands_enabled != bar.quick_commands_enabled {
            self.sync_terminal_pane_quick_commands(cx);
        }
        if visual || locale_changed {
            self.sync_search_editor_appearance(cx);
        }
        if connections_changed || metadata_changed || sidebar_changed {
            self.sync_active_terminal_metadata_context(cx);
        }
    }

    pub(in crate::workspace) fn refresh_settings_visuals(
        &mut self,
        settings: &PersistedSettings,
        cx: &mut Context<Self>,
    ) {
        self.settings_workspace.update(cx, |state, _| {
            state.appearance_edit_dark.get_or_insert_with(|| {
                settings
                    .appearance
                    .active_scheme(self.system_dark)
                    .is_some_and(oxideterm_settings::AppearanceScheme::is_dark)
            });
        });
        // A new settings update supersedes an in-flight appearance transition.
        self.theme_transition = None;
        self.tokens = tokens_from_settings(&settings, self.system_dark);
        oxideterm_gpui_ui::app_prompt::sync_app_prompt_tokens(self.tokens, cx);
        self.active_background = settings.resolved_background(self.system_dark);
        self.render_policy = compute_render_policy(
            self.render_profile_override
                .unwrap_or(settings.appearance.render_profile),
            &self.detected_graphics,
        );
        // Settings changes can flip the render profile while a modal is open;
        // update the shared backdrop gate before the next top-layer render.
        set_tauri_backdrop_blur_allowed(self.render_policy.allow_background_blur);
        set_in_app_frosted_glass_state(
            settings.appearance.in_app_frosted_glass,
            settings.appearance.in_app_frosted_glass_opacity as f32,
            settings.appearance.in_app_frosted_glass_blur_strength as f32,
        );
    }

    pub(in crate::workspace) fn apply_terminal_preferences_to_panes(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        self.refresh_terminal_panes(false, cx);
    }

    pub(in crate::workspace) fn refresh_terminal_panes(
        &mut self,
        preview: bool,
        cx: &mut Context<Self>,
    ) {
        let host = self.tab_host.read(cx);
        let panes = if preview {
            host.presented_terminals(cx)
        } else {
            host.panes()
                .iter()
                .map(|(id, pane)| (*id, pane.clone()))
                .collect()
        };
        if panes.is_empty() {
            return;
        }
        let mut batch = if preview {
            super::init::TerminalPreferenceBatch::default()
        } else {
            self.terminal_preference_batch(cx)
        };
        for (pane_id, pane) in panes {
            let (preferences, session_id) = batch.for_pane(self, pane_id, cx);
            let retained_overrides = pane.read(cx).preference_overrides_snapshot();
            let session_highlight_rule_set_id = pane
                .read(cx)
                .session_highlight_rule_set_id()
                .map(str::to_string);
            let refreshed_session_highlight_override =
                session_highlight_rule_set_id.and_then(|id| {
                    let terminal = &self.settings_store.settings().terminal;
                    let rules = if id == GLOBAL_HIGHLIGHT_RULE_SET_ID {
                        terminal.effective_highlight_rules()
                    } else {
                        &terminal.highlight_rule_set(&id)?.rules
                    };
                    Some(TerminalHighlightRuleSetOverride {
                        id,
                        rules: terminal_highlight_rules(rules),
                    })
                });
            let local_shell_id = retained_overrides.local_shell_id.clone();

            let ssh_node_id = session_id.and_then(|session_id| {
                self.workspace_runtime
                    .read(cx)
                    .ssh_terminal_node_id(session_id)
            });
            let refreshed_overrides = local_shell_id
                .as_deref()
                .map(|shell_id| {
                    self.terminal_preference_overrides_for_local_shell(Some(&ShellInfo::new(
                        shell_id, shell_id, shell_id,
                    )))
                })
                .or_else(|| {
                    ssh_node_id
                        .as_ref()
                        .map(|node_id| self.terminal_preference_overrides_for_ssh_node(node_id))
                })
                .or_else(|| {
                    let semantic_scheme_id = retained_overrides.semantic_scheme_id.clone();
                    let highlight_rule_set_id = retained_overrides.highlight_rule_set_id.clone();
                    if semantic_scheme_id.is_none() && highlight_rule_set_id.is_none() {
                        return None;
                    }
                    let mut overrides = retained_overrides.clone();
                    let refreshed = terminal_preference_overrides(
                        ConnectionTerminalOptions {
                            semantic_scheme: semantic_scheme_id,
                            highlight_rule_set: highlight_rule_set_id,
                            ..ConnectionTerminalOptions::default()
                        },
                        &self.settings_store.settings().terminal,
                    );
                    overrides.semantic_scheme = refreshed.semantic_scheme;
                    overrides.highlight_rules = refreshed.highlight_rules;
                    Some(overrides)
                });
            pane.update(cx, |pane, cx| {
                pane.refresh_preferences(
                    preferences,
                    refreshed_overrides,
                    refreshed_session_highlight_override,
                    cx,
                );
            });
        }
    }
}
