// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::workspace::root::init::{terminal_highlight_rules, terminal_preference_overrides};
use oxideterm_gpui_terminal_tools::options::{
    OptionsAction, OptionsMenu, TerminalOptionsPopoverPage,
};
use oxideterm_settings_model::TerminalSettingsPage;
impl WorkspaceApp {
    pub(super) fn active_terminal_highlight_override(&self, cx: &App) -> bool {
        self.active_pane(cx).is_some_and(|pane| {
            let pane = pane.read(cx);
            pane.session_highlight_rule_set_id().is_some()
                || pane.session_semantic_coloring_overridden()
                || pane
                    .preference_overrides_snapshot()
                    .highlight_rule_set_id
                    .is_some()
        })
    }

    fn active_terminal_saved_profile_id(&self, cx: &App) -> Option<String> {
        let session_id = self.active_terminal_session_id(cx)?;
        if let Some(profile_id) = self.telnet_terminal_profile_ids.get(&session_id) {
            return Some(profile_id.clone());
        }
        let node_id = self
            .workspace_runtime
            .read(cx)
            .ssh_terminal_node_id(session_id)?;
        self.ssh_nodes.get(&node_id)?.saved_connection_id.clone()
    }

    fn apply_active_saved_highlight_preferences(
        &mut self,
        saved_profile_id: &str,
        cx: &mut Context<Self>,
    ) {
        let Some(session_id) = self.active_terminal_session_id(cx) else {
            return;
        };
        if self
            .telnet_terminal_profile_ids
            .get(&session_id)
            .is_some_and(|profile_id| profile_id == saved_profile_id)
        {
            let Some(terminal_options) = self
                .connection_store
                .telnet_profiles()
                .iter()
                .find(|profile| profile.id == saved_profile_id)
                .map(|profile| profile.terminal.clone())
            else {
                return;
            };
            let preference_overrides = terminal_preference_overrides(
                terminal_options,
                &self.settings_store.settings().terminal,
            );
            let Some(pane_id) = self.active_pane_id(cx) else {
                return;
            };
            let Some(pane) = self.active_pane(cx) else {
                return;
            };
            let application_preferences = self.terminal_preferences_for_pane(pane_id, cx);
            pane.update(cx, |pane, cx| {
                pane.set_preference_overrides(preference_overrides, application_preferences, cx);
            });
            return;
        }

        self.apply_saved_connection_terminal_preferences(saved_profile_id, cx);
    }

    fn active_highlight_source_label(&self, cx: &App) -> String {
        let Some(pane) = self.active_pane(cx) else {
            return self
                .i18n
                .t("terminal.highlight_override.source_global_base");
        };
        let pane = pane.read(cx);
        if let Some(id) = pane.session_highlight_rule_set_id() {
            let name = self.highlight_rule_set_name(id);
            return self
                .i18n
                .t("terminal.highlight_override.source_session")
                .replace("{{name}}", &name);
        }
        if let Some(id) = pane
            .preference_overrides_snapshot()
            .highlight_rule_set_id
            .as_deref()
        {
            let name = self.highlight_rule_set_name(id);
            return self
                .i18n
                .t("terminal.highlight_override.source_connection")
                .replace("{{name}}", &name);
        }
        let name = self
            .settings_store
            .settings()
            .terminal
            .default_highlight_rule_set_name()
            .map(str::to_string)
            .unwrap_or_else(|| {
                self.i18n
                    .t("settings_view.terminal.highlight_rules.rule_set_global_base")
            });
        self.i18n
            .t("terminal.highlight_override.source_global")
            .replace("{{name}}", &name)
    }

    fn highlight_rule_set_name(&self, id: &str) -> String {
        if id == GLOBAL_HIGHLIGHT_RULE_SET_ID {
            return self
                .settings_store
                .settings()
                .terminal
                .default_highlight_rule_set_name()
                .map(str::to_string)
                .unwrap_or_else(|| {
                    self.i18n
                        .t("settings_view.terminal.highlight_rules.rule_set_global_base")
                });
        }
        self.settings_store
            .settings()
            .terminal
            .highlight_rule_set(id)
            .map(|rule_set| rule_set.name.clone())
            .unwrap_or_else(|| id.to_string())
    }

    fn active_highlight_rule_summary(&self, cx: &App) -> String {
        let Some(pane) = self.active_pane(cx) else {
            return self
                .i18n
                .t("settings_view.terminal.highlight_rules.rule_set_global_base");
        };
        let pane = pane.read(cx);
        if let Some(id) = pane.session_highlight_rule_set_id() {
            return self.highlight_rule_set_name(id);
        }
        if let Some(id) = pane
            .preference_overrides_snapshot()
            .highlight_rule_set_id
            .as_deref()
        {
            return self.highlight_rule_set_name(id);
        }
        self.settings_store
            .settings()
            .terminal
            .default_highlight_rule_set_name()
            .map(str::to_string)
            .unwrap_or_else(|| {
                self.i18n
                    .t("settings_view.terminal.highlight_rules.rule_set_global_base")
            })
    }

    pub(super) fn is_terminal_options_popover_open(&self) -> bool {
        self.terminal_options.page != TerminalOptionsPopoverPage::Closed
    }

    pub(super) fn toggle_terminal_options_popover(&mut self, cx: &mut Context<Self>) {
        if self.is_terminal_options_popover_open() {
            self.terminal_options.page = TerminalOptionsPopoverPage::Closed;
        } else {
            self.terminal_options.page = TerminalOptionsPopoverPage::Main;
            self.blur_terminal_quick_commands_input(cx);
            self.dismiss_terminal_recording_menu();
            self.dismiss_terminal_broadcast_menu(cx);
            self.close_terminal_cwd_picker(cx);
            self.close_terminal_git_branch_picker(cx);
            self.close_terminal_project_panel(cx);
        }
        cx.notify();
    }

    pub(in crate::workspace) fn dismiss_terminal_highlight_popover(&mut self) -> bool {
        let was_open = self.is_terminal_options_popover_open();
        self.terminal_options.page = TerminalOptionsPopoverPage::Closed;
        was_open
    }

    fn apply_active_session_highlight_rule_set(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(pane_id) = self.active_pane_id(cx) else {
            return;
        };
        let Some(pane) = self.active_pane(cx) else {
            return;
        };
        let settings = self.settings_store.settings();
        let rules = if id == GLOBAL_HIGHLIGHT_RULE_SET_ID {
            settings.terminal.effective_highlight_rules()
        } else {
            let Some(rule_set) = settings.terminal.highlight_rule_set(&id) else {
                return;
            };
            &rule_set.rules
        };
        let highlight_override = TerminalHighlightRuleSetOverride {
            id,
            rules: terminal_highlight_rules(rules),
        };
        let preferences = self.terminal_preferences_for_pane(pane_id, cx);
        pane.update(cx, |pane, cx| {
            pane.set_session_highlight_override(Some(highlight_override), preferences, cx);
        });
        cx.notify();
    }

    fn clear_active_session_highlight_override(&mut self, cx: &mut Context<Self>) {
        let Some(pane_id) = self.active_pane_id(cx) else {
            return;
        };
        let Some(pane) = self.active_pane(cx) else {
            return;
        };
        let preferences = self.terminal_preferences_for_pane(pane_id, cx);
        pane.update(cx, |pane, cx| {
            pane.set_session_highlight_override(None, preferences, cx);
        });
        cx.notify();
    }

    fn toggle_active_selection_highlighting(&mut self, cx: &mut Context<Self>) {
        let Some(pane) = self.active_pane(cx) else {
            return;
        };
        let enabled = pane.read(cx).selection_highlighting_enabled();
        pane.update(cx, |pane, cx| {
            pane.set_selection_highlighting_override(Some(!enabled), cx)
        });
        cx.notify();
    }

    fn toggle_active_command_context_highlighting(&mut self, cx: &mut Context<Self>) {
        let Some(pane) = self.active_pane(cx) else {
            return;
        };
        let enabled = pane.read(cx).command_context_highlighting_enabled();
        pane.update(cx, |pane, cx| {
            pane.set_command_context_highlighting_enabled(!enabled, cx);
        });
    }

    fn toggle_active_semantic_coloring(&mut self, cx: &mut Context<Self>) {
        let Some(pane) = self.active_pane(cx) else {
            return;
        };
        let enabled = pane.read(cx).semantic_coloring_enabled();
        pane.update(cx, |pane, cx| {
            pane.set_session_semantic_coloring_enabled(!enabled, cx);
        });
    }

    fn save_active_highlight_override_to_connection(&mut self, cx: &mut Context<Self>) {
        let Some(saved_profile_id) = self.active_terminal_saved_profile_id(cx) else {
            return;
        };
        let Some(rule_set_id) = self.active_pane(cx).and_then(|pane| {
            pane.read(cx)
                .session_highlight_rule_set_id()
                .map(str::to_string)
        }) else {
            return;
        };
        let saved_rule_set_id =
            (rule_set_id != GLOBAL_HIGHLIGHT_RULE_SET_ID).then_some(rule_set_id);
        match self
            .connection_store
            .set_terminal_highlight_rule_set(&saved_profile_id, saved_rule_set_id)
        {
            Ok(true) => {
                self.queue_cloud_sync_dirty_refresh(cx);
                self.clear_active_session_highlight_override(cx);
                self.apply_active_saved_highlight_preferences(&saved_profile_id, cx);
                self.send_settings_notice(
                    self.i18n
                        .t("terminal.highlight_override.saved_to_connection"),
                    TerminalNoticeVariant::Success,
                    cx,
                );
            }
            Ok(false) => {}
            Err(error) => {
                self.send_settings_notice(error.to_string(), TerminalNoticeVariant::Error, cx)
            }
        }
    }

    fn reset_active_connection_highlight_override(&mut self, cx: &mut Context<Self>) {
        let Some(saved_profile_id) = self.active_terminal_saved_profile_id(cx) else {
            return;
        };
        match self
            .connection_store
            .set_terminal_highlight_rule_set(&saved_profile_id, None)
        {
            Ok(true) => {
                self.queue_cloud_sync_dirty_refresh(cx);
                self.clear_active_session_highlight_override(cx);
                self.apply_active_saved_highlight_preferences(&saved_profile_id, cx);
            }
            Ok(false) => {}
            Err(error) => {
                self.send_settings_notice(error.to_string(), TerminalNoticeVariant::Error, cx)
            }
        }
    }

    fn open_highlight_rule_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.terminal_options.page = TerminalOptionsPopoverPage::Closed;
        self.settings_workspace.update(cx, |settings, cx| {
            settings.set_active_tab(SettingsTab::Terminal, cx);
            settings.set_terminal_page(TerminalSettingsPage::Highlight, cx);
        });
        self.open_settings(window, cx);
    }

    pub(super) fn render_terminal_options_popover(&self, cx: &mut Context<Self>) -> AnyElement {
        let highlight = self.terminal_options.page == TerminalOptionsPopoverPage::Highlight;
        let encoding = self.active_pane(cx).and_then(|pane| {
            let pane = pane.read(cx);
            pane.supports_encoding_switch()
                .then(|| pane.terminal_encoding())
        });
        let (emulation, term_type, term_type_pending_reconnect, can_reconnect_with_term) = self
            .active_pane(cx)
            .map(|pane| {
                let pane = pane.read(cx);
                let emulation = pane
                    .supports_emulation_switch()
                    .then(|| pane.emulation_mode());
                let term_type = pane
                    .supports_term_type_override()
                    .then(|| pane.effective_term_type().to_string());
                let pending = pane.term_type_override_pending_reconnect();
                let can_reconnect = term_type.is_some()
                    && (self.active_ssh_terminal_node_id(cx).is_some()
                        || self
                            .active_terminal_session_id(cx)
                            .and_then(|sid| self.standalone_connection_id_for_terminal_session(sid))
                            .is_some()
                        || pane.session_kind()
                            == oxideterm_terminal::TerminalSessionKind::LocalPty);
                (emulation, term_type, pending, can_reconnect)
            })
            .unwrap_or((None, None, false, false));
        let workspace = cx.weak_entity();
        OptionsMenu {
            tokens: self.tokens,
            i18n: &self.i18n,
            state: &self.terminal_options,
            settings: &self.settings_store.settings().terminal,
            pane: highlight.then(|| self.active_pane(cx)).flatten(),
            pane_id: self.active_pane_id(cx),
            anchor_right: self
                .select_anchors
                .get(&SelectAnchorId::TerminalHighlightRuleSet)
                .map(|a| a.bounds.right().into()),
            timestamps: !highlight && self.active_terminal_timestamps_enabled(cx),
            timestamp_precision: self.settings_store.settings().terminal.timestamp_precision,
            line_numbers: !highlight && self.active_terminal_line_numbers_enabled(cx),
            long_line: !highlight && self.active_terminal_long_line_view_enabled(cx),
            command_outline: !highlight
                && self
                    .settings_store
                    .settings()
                    .terminal
                    .command_marks
                    .show_command_outline,
            encoding: (!highlight).then_some(encoding).flatten(),
            emulation: (!highlight).then_some(emulation).flatten(),
            term_type: (!highlight).then_some(term_type).flatten(),
            term_type_pending_reconnect: !highlight && term_type_pending_reconnect,
            can_reconnect_with_term: !highlight && can_reconnect_with_term,
            remote: !highlight && self.active_ssh_terminal_node_id(cx).is_some(),
            pending: !highlight && self.remote_shell_integration_pending(cx),
            saved: highlight && self.active_terminal_saved_profile_id(cx).is_some(),
            summary: if highlight {
                self.active_highlight_source_label(cx)
            } else {
                self.active_highlight_rule_summary(cx)
            },
            separator: &|| self.card_separator(),
            dispatch: std::rc::Rc::new(move |action, window, cx| {
                let _ = workspace.update(cx, |this, cx| {
                    this.apply_terminal_option(action, window, cx)
                });
            }),
        }
        .render(cx)
    }

    fn apply_terminal_option(
        &mut self,
        action: OptionsAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            OptionsAction::Timestamps => self.toggle_active_terminal_timestamps(cx),
            OptionsAction::TimestampPrecision(precision) => self.edit_settings(
                |settings| {
                    settings.terminal.timestamp_precision = precision;
                },
                cx,
            ),
            OptionsAction::LineNumbers => self.toggle_active_terminal_line_numbers(cx),
            OptionsAction::LongLine => self.toggle_active_terminal_long_line_view(cx),
            OptionsAction::CommandOutline => self.edit_settings(
                |settings| {
                    settings.terminal.command_marks.show_command_outline =
                        !settings.terminal.command_marks.show_command_outline;
                },
                cx,
            ),
            OptionsAction::Encoding(encoding) => {
                if let Some(pane) = self.active_pane(cx) {
                    pane.update(cx, |pane, cx| pane.set_session_encoding(encoding, cx));
                }
                cx.notify();
            }
            OptionsAction::Emulation(mode) => {
                if let Some(pane) = self.active_pane(cx) {
                    pane.update(cx, |pane, cx| pane.set_session_emulation_mode(mode, cx));
                }
                cx.notify();
            }
            OptionsAction::TermType(term_type) => {
                if let Some(pane) = self.active_pane(cx) {
                    pane.update(cx, |pane, cx| {
                        pane.set_session_term_type_override(term_type, cx)
                    });
                }
                cx.notify();
            }
            OptionsAction::ReconnectWithTerm => {
                self.dismiss_terminal_highlight_popover();
                self.reconnect_active_terminal_with_term(window, cx);
                cx.notify();
            }
            OptionsAction::Page(page) => {
                self.terminal_options.page = page;
                cx.notify();
            }
            OptionsAction::Triggers(pane_id) => {
                self.dismiss_terminal_highlight_popover();
                self.open_terminal_trigger_settings_for_pane(pane_id, window, cx);
            }
            OptionsAction::Integration => {
                self.dismiss_terminal_highlight_popover();
                self.open_remote_shell_integration_confirm(cx);
            }
            OptionsAction::InheritRules => self.clear_active_session_highlight_override(cx),
            OptionsAction::Rules(id) => self.apply_active_session_highlight_rule_set(id, cx),
            OptionsAction::SaveRules => self.save_active_highlight_override_to_connection(cx),
            OptionsAction::ResetRules => self.reset_active_connection_highlight_override(cx),
            OptionsAction::Manage => self.open_highlight_rule_settings(window, cx),
            OptionsAction::Semantic => self.toggle_active_semantic_coloring(cx),
            OptionsAction::Context => self.toggle_active_command_context_highlighting(cx),
            OptionsAction::Selection => self.toggle_active_selection_highlighting(cx),
            OptionsAction::InheritSelection => {
                if let Some(pane) = self.active_pane(cx) {
                    pane.update(cx, |pane, cx| {
                        pane.set_selection_highlighting_override(None, cx)
                    });
                }
                cx.notify();
            }
        }
    }

    fn reconnect_active_terminal_with_term(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pane) = self.active_pane(cx) else {
            return;
        };
        let Some(session_id) = self.active_terminal_session_id(cx) else {
            return;
        };
        let (session_kind, term_override, effective_term, emulation_mode) = {
            let p = pane.read(cx);
            (
                p.session_kind(),
                p.session_term_type_override()
                    .map(|opt| opt.map(str::to_owned)),
                p.effective_term_type().to_owned(),
                p.emulation_mode(),
            )
        };
        if let Some(node_id) = self.active_ssh_terminal_node_id(cx) {
            self.reconnect_ssh_terminal_session_for_term_override(session_id, &node_id, cx);
            return;
        }
        if let Some(connection_id) = self.standalone_connection_id_for_terminal_session(session_id)
        {
            self.reconnect_standalone_connection_with_term_override(
                &connection_id,
                term_override.flatten(),
                window,
                cx,
            );
            return;
        }
        if session_kind == oxideterm_terminal::TerminalSessionKind::LocalPty {
            let Some(pane_id) = self.active_pane_id(cx) else {
                return;
            };
            let (mut config, instance, _) =
                self.duplicated_local_terminal_launch(pane_id, session_id, cx);
            if instance.discovery.is_some() {
                return;
            }
            let profile = instance
                .profile_id
                .as_ref()
                .and_then(|id| {
                    self.connection_store
                        .local_terminal_profiles()
                        .iter()
                        .find(|p| &p.id == id)
                })
                .cloned();
            if instance.profile_id.is_some() && profile.is_none() {
                return;
            }
            let mut terminal_options = profile
                .as_ref()
                .map(|p| p.terminal.clone())
                .unwrap_or_default();
            config.env.insert("TERM".into(), effective_term.clone());
            terminal_options.term_type = Some(effective_term);
            terminal_options.emulation_mode = match emulation_mode {
                oxideterm_terminal::TerminalEmulationMode::Auto => None,
                oxideterm_terminal::TerminalEmulationMode::Xterm => {
                    Some(oxideterm_connections::ConnectionTerminalEmulationMode::Xterm)
                }
                oxideterm_terminal::TerminalEmulationMode::Vt320 => {
                    Some(oxideterm_connections::ConnectionTerminalEmulationMode::Vt320)
                }
                oxideterm_terminal::TerminalEmulationMode::Vt220 => {
                    Some(oxideterm_connections::ConnectionTerminalEmulationMode::Vt220)
                }
                oxideterm_terminal::TerminalEmulationMode::Vt100 => {
                    Some(oxideterm_connections::ConnectionTerminalEmulationMode::Vt100)
                }
                oxideterm_terminal::TerminalEmulationMode::Vt52 => {
                    Some(oxideterm_connections::ConnectionTerminalEmulationMode::Vt52)
                }
            };
            let source = pane.downgrade();
            let launch = move |app: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                app.start_local_build(
                    config,
                    instance,
                    Some(terminal_options),
                    None,
                    None,
                    window,
                    cx,
                    move |ws, instance, session, prefs, overrides, window, cx| {
                        let profile = instance.profile_id.clone();
                        let (id, _) = ws.mount_local_session(
                            instance, None, session, prefs, overrides, window, cx,
                        );
                        ws.mark_manual_terminal_created(id, cx);
                        if profile.is_some() {
                            ws.bind_local_profile(id, profile, cx);
                        }
                        let _ = source.update(cx, |pane, cx| {
                            pane.clear_term_type_override_pending_reconnect(cx)
                        });
                    },
                );
            };
            if let Some(profile) = profile
                && let Some(command) = profile.pre_connect_command.clone()
            {
                let id = profile.id.clone();
                let epoch = self.app_lock.lock_enter_gen;
                let (gate, close) = self.spawn_window_pre_connect(command, window, cx);
                let task = cx.spawn_in(window, async move |weak, cx| {
                    let _close = close;
                    let Ok(result) = gate.await else {
                        return;
                    };
                    let _ = weak.update_in(cx, |app, window, cx| {
                        if !app.accepts_launch(epoch, cx)
                            || app.active_terminal_session_id(cx) != Some(session_id)
                            || !app
                                .connection_store
                                .local_terminal_profiles()
                                .iter()
                                .any(|p| p == &profile)
                        {
                            return;
                        }
                        match result {
                            Ok(()) => launch(app, window, cx),
                            Err(failure) => {
                                app.report_local_pre_connect_failure(failure, &app.i18n.clone(), cx)
                            }
                        }
                    });
                });
                self.track_local_start(Some(id), task, cx);
            } else {
                launch(self, window, cx);
            }
        }
    }
}
