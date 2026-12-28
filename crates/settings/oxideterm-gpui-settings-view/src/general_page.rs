use crate::components::SettingsCalloutTone;
use crate::{SettingsInput, labels::remote_shell_integration_mode_label, options::*};
use gpui::{AnyElement, App, div, prelude::*};
use oxideterm_gpui_ui::switch::{SwitchOptions, switch_with};
use oxideterm_settings_model::SettingsSectionId;

use crate::{SettingsSelect, components::SettingsControls, select_menu::language_label};

#[cfg(not(target_family = "wasm"))]
mod desktop;
#[cfg(not(target_family = "wasm"))]
mod device;
#[cfg(not(target_family = "wasm"))]
pub use desktop::*;
#[cfg(not(target_family = "wasm"))]
pub use device::render_data_directory_confirm;

#[derive(Default)]
pub(crate) struct CommandBarControls {
    pub browser: bool,
    pub clear_history: Option<AnyElement>,
    pub history_failed: bool,
    pub focus_handoff: Option<AnyElement>,
    pub command_specs: Option<AnyElement>,
}

impl SettingsControls<'_> {
    pub(crate) fn command_bar_section(
        &self,
        section: SettingsSectionId,
        extras: CommandBarControls,
        cx: &App,
    ) -> AnyElement {
        let settings = self.settings;
        match section {
            SettingsSectionId::TerminalCommandBarControls => {
                let mut rows = vec![
                    self.bool_row(
                        "settings_view.terminal.command_bar",
                        "",
                        settings.terminal.command_bar.enabled,
                        set_command_bar_enabled,
                        cx,
                    ),
                    self.bool_row(
                        "settings_view.terminal.command_bar_show_command_sender",
                        "",
                        settings.terminal.command_bar.show_command_sender,
                        set_command_bar_show_command_sender,
                        cx,
                    ),
                ];
                if !extras.browser {
                    rows.extend([
                        self.bool_row(
                            "settings_view.terminal.command_bar_git_status",
                            "",
                            settings.terminal.command_bar.git_status,
                            set_command_bar_git_status,
                            cx,
                        ),
                        self.bool_row(
                            "settings_view.terminal.command_bar_project_tasks",
                            "",
                            settings.terminal.command_bar.project_tasks,
                            set_command_bar_project_tasks,
                            cx,
                        ),
                        self.bool_row(
                            "settings_view.terminal.command_bar_ssh_latency",
                            "",
                            settings.terminal.command_bar.ssh_latency,
                            set_command_bar_ssh_latency,
                            cx,
                        ),
                        self.select_setting_row(
                            "settings_view.terminal.ssh_latency_interval",
                            "",
                            SettingsSelect::SshLatencyInterval,
                            settings
                                .terminal
                                .command_bar
                                .ssh_latency_interval_secs
                                .to_string(),
                            self.tokens.metrics.settings_select_width,
                            cx,
                        ),
                    ]);
                }
                rows.push(self.bool_row(
                    "settings_view.terminal.command_bar_current_directory_awareness",
                    "",
                    settings.terminal.command_bar.show_current_directory,
                    set_command_bar_show_current_directory,
                    cx,
                ));
                self.settings_card(
                    "settings_view.terminal.command_bar",
                    "",
                    self.separated_settings_rows(rows),
                )
            }
            SettingsSectionId::TerminalCommandHistory => {
                let mut rows = if extras.browser {
                    vec![self.web_unavailable_terminal_row(
                        "settings_view.terminal.autosuggest_enabled",
                        cx,
                    )]
                } else {
                    vec![
                        self.bool_row(
                            "settings_view.terminal.autosuggest_enabled",
                            "",
                            settings.terminal.autosuggest.enabled,
                            set_terminal_autosuggest_enabled,
                            cx,
                        ),
                        self.bool_row(
                            "settings_view.terminal.autosuggest_local_history",
                            "",
                            settings.terminal.autosuggest.local_shell_history,
                            set_autosuggest_local_history,
                            cx,
                        ),
                        self.bool_row(
                            "settings_view.terminal.autosuggest_ssh_fallback",
                            "",
                            settings
                                .terminal
                                .autosuggest
                                .ssh_client_side_history_fallback,
                            set_autosuggest_ssh_fallback,
                            cx,
                        ),
                        self.bool_row(
                            "terminal.history.save",
                            "terminal.history.save_hint",
                            settings.terminal.autosuggest.save_history,
                            set_save_command_history,
                            cx,
                        ),
                        self.number_row(
                            "terminal.history.retention",
                            "",
                            SettingsInput::CommandHistoryRetention,
                            i64::from(settings.terminal.autosuggest.history_retention_days),
                            cx,
                        ),
                    ]
                };
                rows.extend(extras.clear_history);
                if extras.history_failed {
                    rows.push(
                        self.settings_callout(
                            SettingsCalloutTone::Error,
                            Some("lucide/alert-circle.svg"),
                            div()
                                .child(self.i18n.t("terminal.history.error"))
                                .into_any_element(),
                        ),
                    );
                }
                self.settings_card(
                    "settings_view.terminal.command_history",
                    "",
                    self.separated_settings_rows(rows),
                )
            }
            SettingsSectionId::TerminalCommandBarFocusHandoff => {
                let focus_handoff = extras.focus_handoff;
                self.settings_card(
                    "settings_view.terminal.command_bar_focus_handoff",
                    "",
                    focus_handoff.into_iter().collect(),
                )
            }
            SettingsSectionId::TerminalCommandBarQuickCommands => {
                let mut rows = vec![
                    self.bool_row(
                        "settings_view.terminal.quick_commands",
                        "",
                        settings.terminal.command_bar.quick_commands_enabled,
                        set_quick_commands_enabled,
                        cx,
                    ),
                    self.bool_row(
                        "settings_view.terminal.quick_bar",
                        "",
                        settings.terminal.command_bar.quick_bar_enabled,
                        set_quick_bar_enabled,
                        cx,
                    ),
                    self.bool_row(
                        "settings_view.terminal.quick_commands_confirm",
                        "",
                        settings
                            .terminal
                            .command_bar
                            .quick_commands_confirm_before_run,
                        set_quick_commands_confirm,
                        cx,
                    ),
                    self.bool_row(
                        "settings_view.terminal.quick_commands_toast",
                        "",
                        settings.terminal.command_bar.quick_commands_show_toast,
                        set_quick_commands_toast,
                        cx,
                    ),
                ];
                rows.extend(extras.command_specs);
                self.settings_card(
                    "settings_view.terminal.quick_commands",
                    "",
                    self.separated_settings_rows(rows),
                )
            }
            SettingsSectionId::TerminalAwarenessControls => {
                let mut rows = vec![self.bool_row(
                    "settings_view.terminal.awareness_enabled",
                    "",
                    settings.terminal.command_bar.current_directory_awareness,
                    set_command_bar_current_directory_awareness,
                    cx,
                )];
                if !extras.browser {
                    rows.push(self.select_setting_row(
                        "settings_view.connections.shell_integration.mode_label",
                        "",
                        SettingsSelect::RemoteShellIntegrationMode,
                        remote_shell_integration_mode_label(
                            settings.terminal.remote_shell_integration_mode,
                            &self.i18n,
                        ),
                        self.tokens.metrics.settings_select_width,
                        cx,
                    ));
                }
                self.settings_card(
                    "settings_view.terminal.awareness_title",
                    "",
                    self.separated_settings_rows(rows),
                )
            }
            _ => div().into_any_element(),
        }
    }
}

impl SettingsControls<'_> {
    pub(crate) fn general_preference_section(
        &self,
        section: SettingsSectionId,
        show_close_to_background: bool,
        cx: &App,
    ) -> AnyElement {
        let settings = self.settings;
        match section {
            SettingsSectionId::GeneralLanguage => self.settings_card(
                "",
                "",
                vec![self.select_setting_row(
                    "settings_view.general.language",
                    "",
                    SettingsSelect::Language,
                    language_label(settings.general.language),
                    self.tokens.metrics.settings_select_width,
                    cx,
                )],
            ),
            SettingsSectionId::GeneralOfflineMode => {
                let forced = oxideterm_settings::offline_mode_env_override();
                let effective = forced.unwrap_or(settings.general.offline_mode);
                let hint_key = if forced.is_some() {
                    "settings_view.general.offline_mode_env_hint"
                } else {
                    ""
                };
                let row = if forced.is_some() {
                    self.setting_row(
                        "settings_view.general.offline_mode",
                        hint_key,
                        switch_with(
                            &self.tokens,
                            "settings-offline-mode",
                            self.i18n.t("settings_view.general.offline_mode"),
                            effective,
                            SwitchOptions {
                                disabled: true,
                                ..SwitchOptions::default()
                            },
                        )
                        .into_any_element(),
                        cx,
                    )
                } else {
                    self.bool_row(
                        "settings_view.general.offline_mode",
                        hint_key,
                        effective,
                        |settings, enabled| settings.general.offline_mode = enabled,
                        cx,
                    )
                };
                self.settings_card("", "", vec![row])
            }
            SettingsSectionId::GeneralExternalConnectionUris => self.settings_card(
                "settings_view.general.connection_uri_integration",
                "",
                vec![self.bool_row(
                    "settings_view.general.external_connection_uris",
                    "",
                    settings.general.external_connection_uris_enabled,
                    |settings, enabled| settings.general.external_connection_uris_enabled = enabled,
                    cx,
                )],
            ),
            SettingsSectionId::GeneralWindowBehavior => {
                let mut rows = Vec::new();
                if show_close_to_background {
                    let (label_key, hint_key) = close_to_background_label_keys();
                    rows.push(self.bool_row(
                        label_key,
                        hint_key,
                        settings.general.minimize_to_tray_on_close,
                        |settings, enabled| settings.general.minimize_to_tray_on_close = enabled,
                        cx,
                    ));
                }
                rows.push(self.bool_row(
                    "settings_view.general.wrap_tab_switching",
                    "",
                    settings.general.wrap_tab_switching,
                    |settings, enabled| settings.general.wrap_tab_switching = enabled,
                    cx,
                ));
                self.settings_card(
                    "settings_view.general.window_behavior",
                    "",
                    self.separated_settings_rows(rows),
                )
            }
            SettingsSectionId::GeneralPrivacy => {
                let mut rows = Vec::new();
                if cfg!(any(target_os = "macos", target_os = "windows")) {
                    rows.push(self.bool_row(
                        "settings_view.general.privacy_screen_capture_protection",
                        "settings_view.general.privacy_screen_capture_protection_hint",
                        settings.privacy.screen_capture_protection,
                        |settings, enabled| settings.privacy.screen_capture_protection = enabled,
                        cx,
                    ));
                }
                rows.push(self.bool_row(
                    "settings_view.general.privacy_blur_inactive_panes",
                    "",
                    settings.privacy.blur_inactive_panes,
                    |settings, enabled| settings.privacy.blur_inactive_panes = enabled,
                    cx,
                ));
                rows.push(self.bool_row(
                    "settings_view.general.privacy_redact_terminal_secrets",
                    "",
                    settings.privacy.redact_terminal_secrets,
                    |settings, enabled| settings.privacy.redact_terminal_secrets = enabled,
                    cx,
                ));
                rows.push(self.bool_row(
                    "settings_view.general.privacy_redact_terminal_endpoints",
                    "",
                    settings.privacy.redact_terminal_endpoints,
                    |settings, enabled| settings.privacy.redact_terminal_endpoints = enabled,
                    cx,
                ));
                rows.push(self.bool_row(
                    "settings_view.general.privacy_mask_dashboard_names",
                    "",
                    settings.privacy.mask_dashboard_names,
                    |settings, enabled| settings.privacy.mask_dashboard_names = enabled,
                    cx,
                ));
                rows.push(self.bool_row(
                    "settings_view.general.privacy_mask_sftp_files",
                    "",
                    settings.privacy.mask_sftp_files,
                    |settings, enabled| settings.privacy.mask_sftp_files = enabled,
                    cx,
                ));
                rows.push(self.bool_row(
                    "settings_view.general.privacy_mask_local_files",
                    "",
                    settings.privacy.mask_local_files,
                    |settings, enabled| settings.privacy.mask_local_files = enabled,
                    cx,
                ));
                self.settings_card(
                    "settings_view.general.privacy_title",
                    "",
                    self.separated_settings_rows(rows),
                )
            }
            _ => div().into_any_element(),
        }
    }
}

fn close_to_background_label_keys() -> (&'static str, &'static str) {
    if cfg!(target_os = "macos") {
        ("settings_view.general.keep_running_on_close", "")
    } else {
        ("settings_view.general.minimize_to_tray_on_close", "")
    }
}
