use std::collections::HashSet;

use oxideterm_i18n::I18n;
use oxideterm_settings_model::{
    AiSettingsPage, ConnectionsSettingsPage, SettingsDynamicSectionCounts, SettingsSectionId,
    SettingsTab, TerminalSettingsPage, settings_section_index,
};

const SETTINGS_SEARCH_RESULT_LIMIT: usize = 40;

#[derive(Clone, Debug)]
pub struct SettingsSearchResult {
    pub tab: SettingsTab,
    pub connections_page: Option<ConnectionsSettingsPage>,
    pub terminal_page: Option<TerminalSettingsPage>,
    pub ai_page: Option<AiSettingsPage>,
    pub section: SettingsSectionId,
    section_rank: usize,
    pub label: String,
    pub breadcrumb: String,
    score: usize,
}

#[derive(Clone, Copy)]
struct SettingsSearchEntrySpec {
    tab: SettingsTab,
    connections_page: Option<ConnectionsSettingsPage>,
    terminal_page: Option<TerminalSettingsPage>,
    ai_page: Option<AiSettingsPage>,
    section: SettingsSectionId,
    title_key: &'static str,
    search_keys: &'static [&'static str],
}

const fn settings_search_entry(
    tab: SettingsTab,
    section: SettingsSectionId,
    title_key: &'static str,
    search_keys: &'static [&'static str],
) -> SettingsSearchEntrySpec {
    SettingsSearchEntrySpec {
        tab,
        connections_page: None,
        terminal_page: None,
        ai_page: None,
        section,
        title_key,
        search_keys,
    }
}

const fn connections_search_entry(
    page: ConnectionsSettingsPage,
    section: SettingsSectionId,
    title_key: &'static str,
    search_keys: &'static [&'static str],
) -> SettingsSearchEntrySpec {
    SettingsSearchEntrySpec {
        tab: SettingsTab::Connections,
        connections_page: Some(page),
        terminal_page: None,
        ai_page: None,
        section,
        title_key,
        search_keys,
    }
}

const fn terminal_search_entry(
    page: TerminalSettingsPage,
    section: SettingsSectionId,
    title_key: &'static str,
    search_keys: &'static [&'static str],
) -> SettingsSearchEntrySpec {
    SettingsSearchEntrySpec {
        tab: SettingsTab::Terminal,
        connections_page: None,
        terminal_page: Some(page),
        ai_page: None,
        section,
        title_key,
        search_keys,
    }
}

const fn ai_search_entry(
    page: AiSettingsPage,
    section: SettingsSectionId,
    title_key: &'static str,
    search_keys: &'static [&'static str],
) -> SettingsSearchEntrySpec {
    SettingsSearchEntrySpec {
        tab: SettingsTab::Ai,
        connections_page: None,
        terminal_page: None,
        ai_page: Some(page),
        section,
        title_key,
        search_keys,
    }
}

fn search_spec_section_rank(spec: &SettingsSearchEntrySpec) -> usize {
    let dynamic = SettingsDynamicSectionCounts {
        connections_page: spec
            .connections_page
            .unwrap_or(ConnectionsSettingsPage::General),
        terminal_page: spec.terminal_page.unwrap_or(TerminalSettingsPage::Display),
        ai_page: spec.ai_page.unwrap_or(AiSettingsPage::General),
        visible_keybinding_scope_count: 1,
    };
    settings_section_index(spec.tab, spec.section, dynamic).unwrap_or(usize::MAX)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum SettingsHost {
    Desktop,
    Managed,
    Browser,
}

fn settings_search_specs(host: SettingsHost) -> Vec<SettingsSearchEntrySpec> {
    let desktop_operations = host == SettingsHost::Desktop;
    let mut specs = vec![
        settings_search_entry(
            SettingsTab::General,
            SettingsSectionId::GeneralLanguage,
            "settings_view.general.language",
            &["settings_view.general.language_hint"],
        ),
        settings_search_entry(
            SettingsTab::General,
            SettingsSectionId::GeneralPrivacy,
            "settings_view.general.privacy_title",
            &[
                "settings_view.general.privacy_screen_capture_protection",
                "settings_view.general.privacy_blur_inactive_panes",
                "settings_view.general.privacy_redact_terminal_secrets",
                "settings_view.general.privacy_redact_terminal_endpoints",
                "settings_view.general.privacy_mask_dashboard_names",
                "settings_view.general.privacy_mask_sftp_files",
                "settings_view.general.privacy_mask_local_files",
            ],
        ),
        settings_search_entry(
            SettingsTab::General,
            SettingsSectionId::GeneralOfflineMode,
            "settings_view.general.offline_mode",
            &[
                "settings_view.general.offline_mode_hint",
                "settings_view.general.offline_mode_env_hint",
            ],
        ),
        settings_search_entry(
            SettingsTab::General,
            SettingsSectionId::GeneralExternalConnectionUris,
            "settings_view.general.connection_uri_integration",
            &[
                "settings_view.general.connection_uri_integration_hint",
                "settings_view.general.external_connection_uris",
                "settings_view.general.external_connection_uris_hint",
            ],
        ),
        settings_search_entry(
            SettingsTab::General,
            SettingsSectionId::GeneralDataDirectory,
            "settings_view.general.data_directory",
            &["settings_view.general.data_directory_hint"],
        ),
        settings_search_entry(
            SettingsTab::General,
            SettingsSectionId::GeneralCliCompanion,
            "settings_view.general.cli_companion",
            &[
                "settings_view.general.cli_tool",
                "settings_view.general.cli_tool_hint",
            ],
        ),
        settings_search_entry(
            SettingsTab::General,
            SettingsSectionId::GeneralStartup,
            "settings_view.general.startup",
            &[
                "settings_view.general.startup_hint",
                "settings_view.general.launch_at_login",
            ],
        ),
        settings_search_entry(
            SettingsTab::General,
            SettingsSectionId::PortableRuntime,
            "settings_view.general.portable_runtime",
            &[
                "settings_view.general.portable_runtime_hint",
                "settings_view.general.portable_biometric",
            ],
        ),
        settings_search_entry(
            SettingsTab::General,
            SettingsSectionId::PortableRuntime,
            "settings_view.general.portable_migration",
            &[
                "settings_view.general.portable_migration_installed_hint",
                "settings_view.general.portable_migration_portable_hint",
            ],
        ),
        terminal_search_entry(
            TerminalSettingsPage::Display,
            SettingsSectionId::TerminalDisplayFont,
            "settings_view.terminal.font",
            &[
                "settings_view.terminal.font_family",
                "settings_view.terminal.cjk_font_family",
                "settings_view.terminal.font_ligatures",
                "settings_view.terminal.font_size",
                "settings_view.terminal.character_spacing",
                "settings_view.terminal.line_height",
            ],
        ),
        terminal_search_entry(
            TerminalSettingsPage::Display,
            SettingsSectionId::TerminalDisplayBehavior,
            "settings_view.terminal.display_behavior",
            &[
                "settings_view.terminal.display_behavior_hint",
                "settings_view.terminal.padding_horizontal",
                "settings_view.terminal.padding_vertical",
                "settings_view.terminal.smooth_scroll",
                "settings_view.terminal.optical_bloom",
                "settings_view.terminal.optical_bloom_hint",
                "settings_view.terminal.crt_effect",
                "settings_view.terminal.crt_effect_hint",
                "settings_view.terminal.bell_style",
                "settings_view.terminal.bell_style_hint",
                "settings_view.terminal.encoding",
                "settings_view.terminal.unicode_width",
                "settings_view.terminal.unicode_width_hint",
            ],
        ),
        terminal_search_entry(
            TerminalSettingsPage::Display,
            SettingsSectionId::TerminalDisplayCursor,
            "settings_view.terminal.cursor",
            &[
                "settings_view.terminal.cursor_style",
                "settings_view.terminal.cursor_blink",
                "settings_view.terminal.cursor_trail",
                "settings_view.terminal.cursor_trail_hint",
                "settings_view.terminal.cursor_trail_color",
                "settings_view.terminal.cursor_trail_opacity",
                "settings_view.terminal.cursor_trail_fast_decay_ms",
                "settings_view.terminal.cursor_trail_slow_decay_ms",
                "settings_view.terminal.cursor_trail_start_threshold",
            ],
        ),
        terminal_search_entry(
            TerminalSettingsPage::Display,
            SettingsSectionId::TerminalDisplayCommandMarks,
            "settings_view.terminal.command_marks",
            &[
                "settings_view.terminal.command_marks_highlight",
                "settings_view.terminal.command_marks_hint",
                "settings_view.terminal.command_marks_detect",
                "settings_view.terminal.command_marks_detect_hint",
                "settings_view.terminal.command_folding",
                "settings_view.terminal.command_folding_hint",
                "settings_view.terminal.command_marks_hover_actions",
                "settings_view.terminal.command_marks_outline",
            ],
        ),
        terminal_search_entry(
            TerminalSettingsPage::Display,
            SettingsSectionId::TerminalDisplayBuffer,
            "settings_view.terminal.buffer",
            &[
                "settings_view.terminal.scrollback",
                "settings_view.terminal.scrollback_hint",
                "settings_view.terminal.highlight_tab_on_new_output",
                "settings_view.terminal.highlight_tab_on_new_output_hint",
            ],
        ),
        terminal_search_entry(
            TerminalSettingsPage::Input,
            SettingsSectionId::TerminalInputClipboard,
            "settings_view.terminal.input_clipboard",
            &[
                "settings_view.terminal.paste_protection",
                "settings_view.terminal.paste_protection_hint",
                #[cfg(target_os = "windows")]
                "settings_view.terminal.windows_ctrl_v_paste",
                #[cfg(target_os = "windows")]
                "settings_view.terminal.windows_ctrl_v_paste_hint",
                "settings_view.terminal.osc52_clipboard",
                "settings_view.terminal.osc52_clipboard_hint",
                "settings_view.terminal.osc52_clipboard_read",
                "settings_view.terminal.osc52_clipboard_read_hint",
                "settings_view.terminal.osc_notifications",
                "settings_view.terminal.osc_notifications_hint",
                "settings_view.terminal.osc_png_read",
                "settings_view.terminal.osc_png_read_hint",
                "settings_view.terminal.osc_png_write",
                "settings_view.terminal.osc_png_write_hint",
                "settings_view.terminal.local_resume",
                "settings_view.terminal.local_resume_hint",
                "settings_view.terminal.copy_on_select",
                "settings_view.terminal.copy_on_select_hint",
                "settings_view.terminal.middle_click_paste",
                "settings_view.terminal.middle_click_paste_hint",
                "settings_view.terminal.right_click_paste",
                "settings_view.terminal.right_click_paste_hint",
                "settings_view.terminal.right_click_paste_untracked",
                "settings_view.terminal.right_click_paste_always",
            ],
        ),
        terminal_search_entry(
            TerminalSettingsPage::Input,
            SettingsSectionId::TerminalInputMouseLinks,
            "settings_view.terminal.input_mouse_links",
            &[
                #[cfg(not(target_family = "wasm"))]
                "settings_view.terminal.mouse_priority",
                #[cfg(not(target_family = "wasm"))]
                "settings_view.terminal.mouse_priority_hint",
                #[cfg(not(target_family = "wasm"))]
                "settings_view.terminal.mouse_priority_disabled_hint",
                "settings_view.terminal.selection_requires_shift",
                "settings_view.terminal.selection_requires_shift_hint",
                "settings_view.terminal.open_links_with_modifier",
                "settings_view.terminal.open_links_with_modifier_hint",
                "settings_view.terminal.detect_file_paths_as_links",
                "settings_view.terminal.detect_file_paths_as_links_hint",
                "settings_view.terminal.timestamp_hover",
                "settings_view.terminal.timestamp_hover_hint",
            ],
        ),
        terminal_search_entry(
            TerminalSettingsPage::Input,
            SettingsSectionId::TerminalInputKeyboard,
            "settings_view.terminal.input_keyboard",
            &[
                "settings_view.terminal.free_type_mode",
                "settings_view.terminal.free_type_mode_hint",
                "settings_view.terminal.backspace_sequence",
                "settings_view.terminal.backspace_sequence_hint",
                "settings_view.terminal.delete_sequence",
                "settings_view.terminal.delete_sequence_hint",
            ],
        ),
        terminal_search_entry(
            TerminalSettingsPage::Local,
            SettingsSectionId::TerminalLocalShell,
            "settings_view.local_terminal.shell",
            &[
                "settings_view.local_terminal.default_shell",
                "settings_view.local_terminal.default_cwd",
                "settings_view.local_terminal.shell_path",
                "settings_view.local_terminal.shell_scheme",
            ],
        ),
        terminal_search_entry(
            TerminalSettingsPage::Local,
            SettingsSectionId::TerminalLocalShellProfile,
            "settings_view.local_terminal.shell_profile",
            &["settings_view.local_terminal.load_shell_profile"],
        ),
        terminal_search_entry(
            TerminalSettingsPage::Local,
            SettingsSectionId::TerminalLocalPrivilegeCredentials,
            "settings_view.local_terminal.privilege_credentials",
            &["settings_view.local_terminal.privilege_credentials_hint"],
        ),
        terminal_search_entry(
            TerminalSettingsPage::Input,
            SettingsSectionId::TerminalCommandHistory,
            "settings_view.terminal.command_history",
            if host == SettingsHost::Browser {
                &["settings_view.terminal.autosuggest_enabled"]
            } else {
                &[
                    "settings_view.terminal.autosuggest_enabled",
                    "settings_view.terminal.autosuggest_enabled_hint",
                    "settings_view.terminal.autosuggest_local_history",
                    "settings_view.terminal.autosuggest_local_history_hint",
                    "settings_view.terminal.autosuggest_ssh_fallback",
                    "settings_view.terminal.autosuggest_ssh_fallback_hint",
                    "terminal.history.save",
                    "terminal.history.save_hint",
                    "terminal.history.retention",
                    "terminal.history.retention_hint",
                    "terminal.history.clear_all",
                ]
            },
        ),
        terminal_search_entry(
            TerminalSettingsPage::Input,
            SettingsSectionId::TerminalCommandBarControls,
            "settings_view.terminal.command_bar",
            if host == SettingsHost::Browser {
                &[
                    "settings_view.terminal.command_bar_show_command_sender",
                    "settings_view.terminal.command_bar_show_command_sender_hint",
                    "settings_view.terminal.command_bar_current_directory_awareness",
                ]
            } else {
                &[
                    "settings_view.terminal.command_bar_show_command_sender",
                    "settings_view.terminal.command_bar_show_command_sender_hint",
                    "settings_view.terminal.command_bar_git_status",
                    "settings_view.terminal.command_bar_project_tasks",
                    "settings_view.terminal.command_bar_ssh_latency",
                    "settings_view.terminal.command_bar_ssh_latency_hint",
                    "settings_view.terminal.ssh_latency_interval",
                    "settings_view.terminal.ssh_latency_interval_hint",
                    "settings_view.terminal.command_bar_current_directory_awareness",
                ]
            },
        ),
        terminal_search_entry(
            TerminalSettingsPage::Input,
            SettingsSectionId::TerminalCommandBarQuickCommands,
            "settings_view.terminal.quick_commands",
            if host == SettingsHost::Browser {
                &[
                    "settings_view.terminal.quick_bar",
                    "settings_view.terminal.quick_commands_confirm",
                    "settings_view.terminal.quick_commands_toast",
                ]
            } else {
                &[
                    "settings_view.terminal.quick_bar",
                    "settings_view.terminal.quick_commands_confirm",
                    "settings_view.terminal.quick_commands_toast",
                    "settings_view.terminal.command_specs",
                ]
            },
        ),
        terminal_search_entry(
            TerminalSettingsPage::Highlight,
            SettingsSectionId::TerminalAwarenessControls,
            "settings_view.terminal.awareness_title",
            if host == SettingsHost::Browser {
                &["settings_view.terminal.awareness_enabled"]
            } else {
                &[
                    "settings_view.terminal.awareness_enabled",
                    "settings_view.connections.shell_integration.mode_label",
                ]
            },
        ),
        terminal_search_entry(
            TerminalSettingsPage::Highlight,
            SettingsSectionId::TerminalAwarenessShellIntegration,
            "settings_view.connections.shell_integration.title",
            &[
                "settings_view.connections.shell_integration.description",
                "settings_view.connections.shell_integration.status",
            ],
        ),
        terminal_search_entry(
            TerminalSettingsPage::Highlight,
            SettingsSectionId::TerminalAwarenessTriggers,
            "settings_view.terminal.triggers.title",
            &[
                "settings_view.terminal.triggers.description",
                "settings_view.terminal.triggers.shell_execution",
            ],
        ),
        terminal_search_entry(
            TerminalSettingsPage::Transfer,
            SettingsSectionId::TerminalTransferInBand,
            "settings_view.terminal.in_band_transfer.title",
            &[
                "settings_view.terminal.in_band_transfer.enabled",
                "settings_view.terminal.in_band_transfer.allow_directory",
                "settings_view.terminal.in_band_transfer.max_chunk_bytes",
                "settings_view.terminal.in_band_transfer.max_file_count",
                "settings_view.terminal.in_band_transfer.max_total_bytes",
                "settings_view.terminal.in_band_transfer.drop_fallback",
                "settings_view.terminal.in_band_transfer.drop_fallback_hint",
            ],
        ),
        terminal_search_entry(
            TerminalSettingsPage::Transfer,
            SettingsSectionId::TerminalTransferXmodem,
            "settings_view.terminal.xmodem.title",
            &[
                "settings_view.terminal.xmodem.block_size",
                "settings_view.terminal.xmodem.block_size_hint",
            ],
        ),
        terminal_search_entry(
            TerminalSettingsPage::Transfer,
            SettingsSectionId::TerminalTransferKermit,
            "settings_view.terminal.kermit.title",
            &[
                "settings_view.terminal.kermit.mode",
                "settings_view.terminal.kermit.mode_hint",
                "settings_view.terminal.kermit.conflict",
                "settings_view.terminal.kermit.conflict_hint",
                "settings_view.terminal.kermit.recursive",
                "settings_view.terminal.kermit.recursive_hint",
                "settings_view.terminal.kermit.resume",
                "settings_view.terminal.kermit.resume_hint",
                "settings_view.terminal.kermit.streaming",
                "settings_view.terminal.kermit.streaming_hint",
            ],
        ),
        terminal_search_entry(
            TerminalSettingsPage::Transfer,
            SettingsSectionId::TerminalLoggingSession,
            "settings_view.terminal.session_log_title",
            &[
                "settings_view.terminal.session_log_automatic",
                "settings_view.terminal.session_log_ask_directory",
                "settings_view.terminal.session_log_file_name_template",
                "settings_view.terminal.session_log_file_mode",
                "settings_view.terminal.session_log_content_template",
                "settings_view.terminal.session_log_control_sequences",
                "settings_view.terminal.session_log_retention_days",
                "settings_view.terminal.session_log_max_file_size",
                "settings_view.terminal.session_log_size_limit_policy",
                "settings_view.terminal.session_log_directory",
                "settings_view.terminal.session_log_directory_template",
            ],
        ),
        terminal_search_entry(
            TerminalSettingsPage::Highlight,
            SettingsSectionId::TerminalHighlightSelection,
            "terminal.highlight_override.selection_matches",
            &["terminal.highlight_override.selection_matches_default_hint"],
        ),
        terminal_search_entry(
            TerminalSettingsPage::Highlight,
            SettingsSectionId::TerminalHighlightSemantic,
            "settings_view.terminal.highlight_rules.semantic_coloring",
            &[
                "settings_view.terminal.highlight_rules.semantic_coloring_hint",
                "settings_view.terminal.highlight_rules.semantic_scheme",
                "settings_view.terminal.highlight_rules.semantic_scheme_hint",
                "settings_view.terminal.highlight_rules.semantic_scheme_balanced",
                "settings_view.terminal.highlight_rules.semantic_scheme_conservative",
            ],
        ),
        terminal_search_entry(
            TerminalSettingsPage::Highlight,
            SettingsSectionId::TerminalHighlightRules,
            "settings_view.terminal.highlight_rules.title",
            if host == SettingsHost::Browser {
                &["settings_view.terminal.highlight_rules.description"]
            } else {
                &[
                    "settings_view.terminal.highlight_rules.description",
                    "settings_view.terminal.highlight_rules.rule_set",
                    "settings_view.terminal.highlight_rules.rule_set_hint",
                    "settings_view.terminal.highlight_rules.pattern",
                    "settings_view.terminal.highlight_rules.foreground",
                    "settings_view.terminal.highlight_rules.background",
                    "settings_view.terminal.highlight_rules.match_scope",
                    "settings_view.terminal.highlight_rules.preserve_background",
                ]
            },
        ),
        settings_search_entry(
            SettingsTab::Themes,
            SettingsSectionId::AppearanceTheme,
            "settings_view.appearance.theme",
            &[
                "settings_view.appearance.color_theme",
                "settings_view.appearance.application_theme",
                "settings_view.appearance.application_theme_hint",
                "settings_view.appearance.terminal_theme",
                "settings_view.appearance.follow_system",
                "settings_view.appearance.mode",
                "settings_view.appearance.edit_scheme",
                "settings_view.appearance.system_light",
                "settings_view.appearance.system_dark",
                "settings_view.custom_theme.create",
                "settings_view.appearance.theme_import",
                "settings_view.appearance.theme_export",
            ],
        ),
        settings_search_entry(
            SettingsTab::Appearance,
            SettingsSectionId::AppearanceLayout,
            "settings_view.appearance.layout",
            &[
                "settings_view.appearance.ui_style",
                "settings_view.appearance.ui_style_classic",
                "settings_view.appearance.ui_style_modern",
                "settings_view.appearance.density",
                "settings_view.appearance.border_radius",
                "settings_view.appearance.corner_style",
                "settings_view.appearance.corner_circular",
                "settings_view.appearance.corner_continuous",
                "settings_view.appearance.ui_font",
                "settings_view.appearance.ui_font_size",
                "settings_view.appearance.zen_mode_keep_tabbar",
                "settings_view.appearance.dim_inactive_panes",
                "settings_view.appearance.dim_inactive_panes_hint",
            ],
        ),
        settings_search_entry(
            SettingsTab::Appearance,
            SettingsSectionId::AppearanceEffects,
            "settings_view.appearance.effects",
            if host == SettingsHost::Browser {
                &["settings_view.appearance.animation"]
            } else {
                &[
                    "settings_view.appearance.window_opacity",
                    "settings_view.appearance.animation",
                    "settings_view.appearance.render_profile",
                    "settings_view.appearance.frosted_glass",
                    "settings_view.appearance.in_app_frosted_glass",
                    "settings_view.appearance.in_app_frosted_glass_opacity",
                    "settings_view.appearance.in_app_frosted_glass_blur_strength",
                ]
            },
        ),
        settings_search_entry(
            SettingsTab::Appearance,
            SettingsSectionId::AppearanceAppIcon,
            "settings_view.appearance.app_icon",
            &["settings_view.appearance.app_icon_variant"],
        ),
        settings_search_entry(
            SettingsTab::Appearance,
            SettingsSectionId::AppearanceBackground,
            "settings_view.terminal.bg_title",
            if host == SettingsHost::Browser {
                &[
                    "settings_view.terminal.bg_gallery",
                    "settings_view.terminal.bg_enabled",
                    "settings_view.terminal.bg_opacity",
                    "settings_view.terminal.bg_scope",
                    "settings_view.terminal.bg_tabs",
                ]
            } else {
                &[
                    "settings_view.terminal.bg_enabled",
                    "settings_view.terminal.bg_scope",
                    "settings_view.terminal.bg_opacity",
                    "settings_view.terminal.bg_fit",
                    "settings_view.terminal.bg_blur",
                    "settings_view.terminal.bg_tabs",
                    "settings_view.terminal.bg_alignment",
                    "settings_view.terminal.bg_source_mineral",
                    "settings_view.terminal.bg_source_fog",
                    "settings_view.terminal.bg_source_tide",
                    "settings_view.terminal.bg_source_meteor",
                    "settings_view.terminal.bg_source_particles",
                    "settings_view.terminal.bg_source_caustics",
                    "settings_view.terminal.bg_camera",
                    "settings_view.terminal.bg_effects",
                    "settings_view.terminal.bg_effect_strength",
                    "settings_view.terminal.bg_surface_opacity",
                    "settings_view.terminal.bg_readability",
                    "settings_view.terminal.bg_pause_input",
                    "settings_view.terminal.bg_parallax",
                    "settings_view.terminal.bg_day_cycle",
                ]
            },
        ),
        connections_search_entry(
            ConnectionsSettingsPage::KeysAndTrust,
            SettingsSectionId::ConnectionsSshKeys,
            "settings_view.ssh_keys.title",
            &[
                "settings_view.ssh_keys.local_section",
                "settings_view.ssh_keys.managed_section",
                "settings_view.ssh_keys.import_file",
                "settings_view.ssh_keys.paste_key",
            ],
        ),
        connections_search_entry(
            ConnectionsSettingsPage::General,
            SettingsSectionId::ConnectionsDefaults,
            "settings_view.connections.title",
            &[
                "settings_view.connections.default_username",
                "settings_view.connections.default_port",
            ],
        ),
        connections_search_entry(
            ConnectionsSettingsPage::General,
            SettingsSectionId::ConnectionsGroups,
            "settings_view.connections.groups.title",
            &["settings_view.connections.expand_groups_by_default"],
        ),
        connections_search_entry(
            ConnectionsSettingsPage::General,
            SettingsSectionId::ConnectionsDisplay,
            "settings_view.connections.display.title",
            &[
                "settings_view.connections.show_connection_type_badges",
                "settings_view.connections.show_connection_type_badges_hint",
            ],
        ),
        connections_search_entry(
            ConnectionsSettingsPage::General,
            SettingsSectionId::ConnectionsIdleTimeout,
            "settings_view.connections.idle_timeout.title",
            &[
                "settings_view.connections.idle_timeout.label",
                "settings_view.connections.idle_timeout.hint",
            ],
        ),
        connections_search_entry(
            ConnectionsSettingsPage::General,
            SettingsSectionId::ConnectionsRetention,
            "sidebar.active_sessions",
            &[
                "settings_view.connections.retention.label",
                "settings_view.connections.retention.hint",
            ],
        ),
        connections_search_entry(
            ConnectionsSettingsPage::General,
            SettingsSectionId::ConnectionsReconnect,
            "settings_view.reconnect.title",
            &[
                "settings_view.reconnect.description",
                "settings_view.reconnect.enabled",
                "settings_view.reconnect.strategy",
                "settings_view.reconnect.max_attempts",
                "settings_view.reconnect.base_delay",
                "settings_view.reconnect.max_delay",
            ],
        ),
        connections_search_entry(
            ConnectionsSettingsPage::General,
            SettingsSectionId::ConnectionsHostTools,
            "settings_view.connections.host_tools.title",
            &[
                "settings_view.connections.host_tools.description",
                "settings_view.connections.host_tools.monitor_interval",
                "settings_view.connections.host_tools.monitor_interval_hint",
                "settings_view.connections.host_tools.quick_monitor",
                "settings_view.connections.host_tools.quick_monitor_hint",
                "settings_view.connections.host_tools.gpu_interval",
                "settings_view.connections.host_tools.gpu_interval_hint",
                "settings_view.connections.host_tools.processes_interval",
                "settings_view.connections.host_tools.processes_interval_hint",
                "settings_view.connections.host_tools.container_interval",
                "settings_view.connections.host_tools.container_interval_hint",
                "settings_view.connections.host_tools.services_interval",
                "settings_view.connections.host_tools.services_interval_hint",
                "settings_view.connections.host_tools.logs_interval",
                "settings_view.connections.host_tools.logs_interval_hint",
                "settings_view.connections.host_tools.ports_interval",
                "settings_view.connections.host_tools.ports_interval_hint",
                "settings_view.connections.host_tools.filesystems_interval",
                "settings_view.connections.host_tools.filesystems_interval_hint",
                "sidebar.panels.tmux",
                "sidebar.panels.schedules",
                "sidebar.panels.packages",
                "sidebar.panels.redis",
            ],
        ),
        settings_search_entry(
            SettingsTab::Discovery,
            SettingsSectionId::DiscoverySources,
            "settings_view.discovery.title",
            &["settings_view.discovery.interval"],
        ),
        connections_search_entry(
            ConnectionsSettingsPage::Import,
            SettingsSectionId::ConnectionsSshConfigImport,
            "settings_view.connections.ssh_config.title",
            &[
                "settings_view.connections.ssh_config.auto_load",
                "settings_view.connections.ssh_config.auto_sync",
                "settings_view.connections.ssh_config.allow_proxy_command",
            ],
        ),
        connections_search_entry(
            ConnectionsSettingsPage::Import,
            SettingsSectionId::ConnectionsImporters,
            "settings_view.connections.importers.title",
            &[
                "settings_view.connections.importers.source",
                "settings_view.connections.importers.paths",
                "settings_view.connections.importers.target_group",
                "settings_view.connections.importers.duplicate",
            ],
        ),
        connections_search_entry(
            ConnectionsSettingsPage::KeysAndTrust,
            SettingsSectionId::ConnectionsKnownHosts,
            "settings_view.known_hosts.title",
            &[
                "settings_view.known_hosts.description",
                "settings_view.known_hosts.source",
                "settings_view.known_hosts.search",
            ],
        ),
        settings_search_entry(
            SettingsTab::Privilege,
            SettingsSectionId::SshLoginCredentials,
            "settings_view.ssh_login.title",
            &["settings_view.ssh_login.description"],
        ),
        settings_search_entry(
            SettingsTab::Privilege,
            SettingsSectionId::PrivilegeCredentials,
            "settings_view.privilege_credentials.title",
            &["settings_view.privilege_credentials.description"],
        ),
        settings_search_entry(
            SettingsTab::Network,
            SettingsSectionId::NetworkSharedProxy,
            "settings_view.network.shared_proxy",
            &[
                "settings_view.network.shared_proxy_hint",
                "settings_view.network.host",
                "settings_view.network.port",
                "settings_view.network.auth",
                "settings_view.network.no_proxy",
                "settings_view.network.remote_dns",
                "settings_view.network.test_title",
            ],
        ),
        settings_search_entry(
            SettingsTab::Network,
            SettingsSectionId::NetworkRouting,
            "settings_view.network.routing",
            &["settings_view.network.routing_hint"],
        ),
        ai_search_entry(
            AiSettingsPage::Mcp,
            SettingsSectionId::NetworkPublicMcp,
            "settings_view.network.public_mcp",
            &[
                "settings_view.network.public_mcp_hint",
                "settings_view.network.public_mcp_port",
                "settings_view.network.external_clients",
                "settings_view.network.mcp_client_name",
                "settings_view.network.mcp_copy_permissions",
                "settings_view.network.mcp_rotate",
                "settings_view.network.pending_approvals",
            ],
        ),
        settings_search_entry(
            SettingsTab::Sftp,
            SettingsSectionId::SftpOpening,
            "settings_view.sftp.opening",
            &[
                "settings_view.sftp.auto_open_on_connect",
                "settings_view.sftp.auto_open_on_connect_hint",
                "settings_view.sftp.follow_terminal_directory",
                "settings_view.sftp.follow_terminal_directory_hint",
                "settings_view.sftp.console_enabled",
                "settings_view.sftp.console_enabled_hint",
                "settings_view.sftp.presentation",
                "settings_view.sftp.presentation_hint",
                "settings_view.sftp.protocol",
                "settings_view.sftp.protocol_hint",
            ],
        ),
        settings_search_entry(
            SettingsTab::Sftp,
            SettingsSectionId::SftpEditing,
            "settings_view.sftp.editing",
            &[
                "settings_view.sftp.default_editor",
                "settings_view.sftp.default_editor_hint",
                "settings_view.sftp.external_editors",
                "settings_view.sftp.external_edit_auto_upload",
                "settings_view.sftp.external_edit_auto_upload_hint",
                "settings_view.sftp.external_edit_conflict",
                "settings_view.sftp.external_edit_conflict_hint",
            ],
        ),
        settings_search_entry(
            SettingsTab::Sftp,
            SettingsSectionId::SftpPerformance,
            "settings_view.sftp.performance",
            &[
                "settings_view.sftp.concurrent",
                "settings_view.sftp.directory_parallelism",
                "settings_view.sftp.preview_max_size",
                "settings_view.sftp.local_preview_max_size",
                "settings_view.sftp.bandwidth",
                "settings_view.sftp.speed_limit",
                "settings_view.sftp.bandwidth_hint",
            ],
        ),
        settings_search_entry(
            SettingsTab::Sftp,
            SettingsSectionId::SftpConflict,
            "settings_view.sftp.conflict",
            &["settings_view.sftp.conflict_hint"],
        ),
        settings_search_entry(
            SettingsTab::Ide,
            SettingsSectionId::IdeEditing,
            "settings_view.ide.editing",
            &[
                "settings_view.ide.auto_save",
                "settings_view.ide.auto_save_hint",
                "settings_view.ide.word_wrap",
                "settings_view.ide.word_wrap_hint",
            ],
        ),
        settings_search_entry(
            SettingsTab::Ide,
            SettingsSectionId::IdeTypography,
            "settings_view.ide.editor_typography",
            &[
                "settings_view.ide.font_family",
                "settings_view.ide.cjk_font_family",
                "settings_view.ide.font_weight",
                "settings_view.ide.font_size",
                "settings_view.ide.line_height",
            ],
        ),
        ai_search_entry(
            AiSettingsPage::Tools,
            SettingsSectionId::AiToolsToolUse,
            "settings_view.ide.agent_mode_label",
            &["settings_view.ide.agent_mode_hint"],
        ),
        settings_search_entry(
            SettingsTab::Ide,
            SettingsSectionId::IdeAgent,
            "settings_view.ide.agent_title",
            &["settings_view.ide.agent_description"],
        ),
        settings_search_entry(
            SettingsTab::Ide,
            SettingsSectionId::IdeAgentPrivacy,
            "settings_view.ide.agent_transparency_title",
            &[
                "settings_view.ide.agent_path_label",
                "settings_view.ide.agent_privacy_label",
                "settings_view.ide.agent_lifecycle_label",
            ],
        ),
        ai_search_entry(
            AiSettingsPage::General,
            SettingsSectionId::AiGeneralSettings,
            "settings_view.ai.general",
            &[
                "settings_view.ai.enable",
                "settings_view.ai.enable_hint",
                "settings_view.ai.conversation_outline",
                "settings_view.ai.font_size",
            ],
        ),
        ai_search_entry(
            AiSettingsPage::General,
            SettingsSectionId::AiGeneralPrivacy,
            "settings_view.ai.privacy_notice",
            &["settings_view.ai.privacy_text"],
        ),
        ai_search_entry(
            AiSettingsPage::Providers,
            SettingsSectionId::AiProvidersSettings,
            "settings_view.ai.provider_settings",
            &[
                "settings_view.ai.provider_settings_summary",
                "settings_view.ai.api_key",
                "settings_view.ai.base_url",
                "settings_view.ai.model",
            ],
        ),
        ai_search_entry(
            AiSettingsPage::Context,
            SettingsSectionId::AiContextSystemPrompt,
            "settings_view.ai.system_prompt_title",
            &["settings_view.ai.system_prompt_hint"],
        ),
        ai_search_entry(
            AiSettingsPage::Context,
            SettingsSectionId::AiContextMemory,
            "settings_view.ai.memory_title",
            &[
                "settings_view.ai.memory_hint",
                "settings_view.ai.memory_enabled",
            ],
        ),
        ai_search_entry(
            AiSettingsPage::Context,
            SettingsSectionId::AiContextModelWindows,
            "settings_view.ai.model_context_windows",
            if host == SettingsHost::Browser {
                &["settings_view.ai.model_context_windows_hint"]
            } else {
                &[
                    "settings_view.ai.model_context_windows_hint",
                    "settings_view.ai.ctx_catalog_sync",
                    "settings_view.ai.ctx_catalog_sync_hint",
                    "settings_view.ai.compaction_title",
                    "settings_view.ai.compaction_auto",
                    "settings_view.ai.compaction_threshold",
                    "settings_view.ai.compaction_prune_tools",
                ]
            },
        ),
        ai_search_entry(
            AiSettingsPage::Tools,
            SettingsSectionId::AiToolsToolUse,
            "settings_view.ai.tool_use",
            &[
                "settings_view.ai.tool_use_enabled",
                "settings_view.ai.tool_use_max_rounds",
                "settings_view.ai.tool_auto_approval_title",
            ],
        ),
        ai_search_entry(
            AiSettingsPage::Tools,
            SettingsSectionId::AiToolsWebSearch,
            "settings_view.ai.web_title",
            &[
                "settings_view.ai.web_enabled",
                "settings_view.ai.web_provider",
            ],
        ),
        ai_search_entry(
            AiSettingsPage::Tools,
            SettingsSectionId::AiToolsAgents,
            "settings_view.ai.conversation_agents",
            &[
                "settings_view.ai.conversation_agents_hint",
                "ai.agents.allow",
                "ai.agents.model",
                "ai.agents.concurrency",
            ],
        ),
        ai_search_entry(
            AiSettingsPage::Tools,
            SettingsSectionId::AiToolsSkills,
            "settings_view.ai.skills_title",
            &[
                "settings_view.ai.skills_hint",
                "settings_view.ai.skills_enabled",
            ],
        ),
        ai_search_entry(
            AiSettingsPage::Mcp,
            SettingsSectionId::AiToolsMcpServers,
            "settings_view.mcp.title",
            &["settings_view.mcp.description"],
        ),
        ai_search_entry(
            AiSettingsPage::Providers,
            SettingsSectionId::KnowledgeEmbeddingConfig,
            "settings_view.knowledge.semantic_search",
            &[
                "settings_view.knowledge.configure_embeddings",
                "settings_view.ai.embedding_title",
                "settings_view.ai.embedding_provider",
                "settings_view.ai.embedding_model",
            ],
        ),
        settings_search_entry(
            SettingsTab::Keybindings,
            SettingsSectionId::KeybindingsToolbar,
            "settings_view.keybindings.title",
            &[
                "settings_view.keybindings.description",
                "settings_view.keybindings.priority",
                "settings_view.keybindings.priority_terminal",
                "settings_view.keybindings.priority_hint",
                "settings_view.keybindings.search_placeholder",
            ],
        ),
        settings_search_entry(
            SettingsTab::Help,
            SettingsSectionId::HelpVersion,
            "settings_view.help.version_info",
            if desktop_operations {
                &[
                    "settings_view.help.update_channel_hint",
                    "settings_view.help.update_source",
                    "settings_view.help.update_source_hint",
                    "settings_view.help.auto_check_updates",
                    "settings_view.help.auto_check_updates_hint",
                    "settings_view.help.check_update",
                    "settings_view.help.release_notes",
                    "settings_view.help.channel_stable",
                ]
            } else if host == SettingsHost::Browser {
                &["settings_view.help.app_name", "settings_view.help.version"]
            } else {
                &[
                    "settings_view.help.update_channel_hint",
                    "settings_view.help.update_source",
                    "settings_view.help.update_source_hint",
                    "settings_view.help.auto_check_updates",
                    "settings_view.help.channel_stable",
                ]
            },
        ),
        settings_search_entry(
            SettingsTab::Help,
            SettingsSectionId::HelpDiagnostics,
            "settings_view.help.diagnostics",
            if desktop_operations {
                &[
                    "settings_view.help.log_level",
                    "settings_view.help.log_level_hint",
                    "settings_view.help.log_level_off",
                    "settings_view.help.log_level_standard",
                    "settings_view.help.log_level_debug",
                    "settings_view.terminal.show_performance_overlay",
                    "settings_view.terminal.show_performance_overlay_hint",
                    "settings_view.help.open_logs",
                ]
            } else if host == SettingsHost::Browser {
                &[
                    "settings_view.help.browser_report",
                    "settings_view.help.memory_export",
                ]
            } else {
                &[
                    "settings_view.help.log_level",
                    "settings_view.help.log_level_hint",
                    "settings_view.terminal.show_performance_overlay",
                    "settings_view.terminal.show_performance_overlay_hint",
                ]
            },
        ),
        settings_search_entry(
            SettingsTab::Help,
            SettingsSectionId::HelpTechStack,
            "settings_view.help.tech_stack",
            &[],
        ),
        settings_search_entry(
            SettingsTab::Help,
            SettingsSectionId::HelpResources,
            "settings_view.help.resources",
            &[
                "settings_view.help.website",
                "settings_view.help.documentation",
                "settings_view.help.github",
                "settings_view.help.atomgit_mirror",
                "settings_view.help.plugins_repo",
                "settings_view.help.mobile_app",
                "settings_view.help.issues",
                "settings_view.help.community",
                "settings_view.help.community_wechat",
                "settings_view.help.community_discussions",
            ],
        ),
        settings_search_entry(
            SettingsTab::Help,
            SettingsSectionId::HelpSafety,
            "settings_view.help.safety_title",
            &[
                "settings_view.help.safety_privacy",
                "settings_view.help.safety_secrets",
                "settings_view.help.safety_ai",
            ],
        ),
        settings_search_entry(
            SettingsTab::Help,
            SettingsSectionId::HelpLegal,
            "settings_view.help.disclaimer",
            &[
                "settings_view.help.copyright",
                "settings_view.help.legal_notice_description",
                "settings_view.help.third_party_notices",
                "settings_view.help.third_party_notices_description",
                "settings_view.help.license",
            ],
        ),
    ];

    #[cfg(not(target_family = "wasm"))]
    if desktop_operations {
        specs.push(settings_search_entry(
            SettingsTab::General,
            SettingsSectionId::GeneralStartup,
            "settings_view.general.startup_workspace_restore",
            &[
                "settings_view.general.startup_workspace_restore_hint",
                "settings_view.general.startup_workspace_restore_off",
                "settings_view.general.startup_workspace_restore_layout_only",
                "settings_view.general.startup_workspace_restore_and_reconnect",
            ],
        ));
    }
    if host == SettingsHost::Browser {
        specs.push(settings_search_entry(
            SettingsTab::Privilege,
            SettingsSectionId::PrivilegeTotp,
            "settings_view.totp.title",
            &["settings_view.totp.description", "settings_view.totp.add"],
        ));
    }
    specs.push(settings_search_entry(
        SettingsTab::General,
        SettingsSectionId::GeneralWindowBehavior,
        "settings_view.general.window_behavior",
        &[
            "settings_view.general.window_behavior_hint",
            "settings_view.general.wrap_tab_switching",
            "settings_view.general.wrap_tab_switching_hint",
        ],
    ));
    specs.push(settings_search_entry(
        SettingsTab::General,
        SettingsSectionId::GeneralAppLock,
        "settings_view.general.app_lock_title",
        &[
            "settings_view.general.app_lock_description",
            "settings_view.general.app_lock_show_sidebar_icon",
        ],
    ));
    #[cfg(not(target_family = "wasm"))]
    if desktop_operations && oxideterm_secret_store::vault::is_initialized() {
        specs.push(settings_search_entry(
            SettingsTab::General,
            SettingsSectionId::GeneralAppLock,
            "settings_view.vault.title",
            &[
                "settings_view.vault.set_password",
                "settings_view.vault.change_password",
                "settings_view.vault.remove_password",
                "settings_view.vault.auto_unlock",
                "settings_view.vault.stop_legacy_lookup",
            ],
        ));
    }
    #[cfg(not(target_os = "macos"))]
    specs.push(terminal_search_entry(
        TerminalSettingsPage::Input,
        SettingsSectionId::TerminalInputClipboard,
        "settings_view.terminal.input_clipboard",
        &[
            "settings_view.terminal.smart_copy",
            "settings_view.terminal.smart_copy_hint",
        ],
    ));
    #[cfg(target_os = "windows")]
    specs.push(terminal_search_entry(
        TerminalSettingsPage::Local,
        SettingsSectionId::TerminalLocalShell,
        "settings_view.local_terminal.shell",
        &["settings_view.local_terminal.oh_my_posh"],
    ));
    #[cfg(target_os = "linux")]
    specs.push(settings_search_entry(
        SettingsTab::Appearance,
        SettingsSectionId::AppearanceLayout,
        "settings_view.appearance.layout",
        &[
            "settings_view.appearance.use_system_titlebar",
            "settings_view.appearance.use_system_titlebar_hint",
            "settings_view.appearance.show_window_titlebar",
        ],
    ));
    if cfg!(target_os = "linux") && desktop_operations {
        specs.extend([
            settings_search_entry(
                SettingsTab::Appearance,
                SettingsSectionId::AppearanceEffects,
                "settings_view.appearance.gpu_backend",
                &[
                    "settings_view.appearance.gpu_backend_hint",
                    "settings_view.appearance.gpu_backend_vulkan",
                    "settings_view.appearance.gpu_backend_opengl",
                    "settings_view.appearance.gpu_backend_software",
                ],
            ),
            settings_search_entry(
                SettingsTab::Appearance,
                SettingsSectionId::AppearanceEffects,
                "settings_view.appearance.display_protocol",
                &[
                    "settings_view.appearance.display_protocol_hint",
                    "settings_view.appearance.display_protocol_wayland",
                    "settings_view.appearance.display_protocol_x11",
                ],
            ),
        ]);
    }
    specs
}

struct SearchEntry {
    spec: SettingsSearchEntrySpec,
    label: String,
    normalized_title: String,
    haystack: String,
}

fn build_index(i18n: &I18n, host: SettingsHost) -> Vec<SearchEntry> {
    settings_search_specs(host)
        .into_iter()
        .map(|spec| {
            let label = i18n.t(spec.title_key);
            let mut text = format!("{} {}", label, spec.title_key.replace(['.', '_', '-'], " "));
            for key in spec.search_keys {
                let plural = i18n.t_plural(key, 2);
                text.push(' ');
                text.push_str(&plural);
                let singular = i18n.t_plural(key, 1);
                if singular != plural {
                    text.push(' ');
                    text.push_str(&singular);
                }
                text.push(' ');
                text.push_str(&key.replace(['.', '_', '-'], " "));
            }
            SearchEntry {
                spec,
                normalized_title: label.to_lowercase(),
                label,
                haystack: text.to_lowercase(),
            }
        })
        .collect()
}

fn settings_search_score(
    entry: &SearchEntry,
    normalized_query: &str,
    terms: &[&str],
) -> Option<usize> {
    let normalized_title = entry.normalized_title.as_str();
    let normalized_haystack = &entry.haystack;
    if !terms.iter().all(|term| normalized_haystack.contains(term)) {
        return None;
    }

    // Prefer direct card-title matches, then exact phrase matches within row
    // labels or hints, before falling back to scattered multi-term matches.
    let score = if normalized_title == normalized_query {
        0
    } else if normalized_title.starts_with(normalized_query) {
        1
    } else if normalized_title
        .split_whitespace()
        .any(|word| word.starts_with(normalized_query))
    {
        2
    } else if normalized_title.contains(normalized_query) {
        3
    } else if normalized_haystack.contains(normalized_query) {
        4
    } else {
        5
    };
    Some(score)
}

pub fn settings_search_results(i18n: &I18n, query: &str) -> Vec<SettingsSearchResult> {
    filtered_results(i18n, query, |_, _| true, SettingsHost::Desktop)
}

pub(crate) fn filtered_results(
    i18n: &I18n,
    query: &str,
    include: fn(SettingsTab, SettingsSectionId) -> bool,
    host: SettingsHost,
) -> Vec<SettingsSearchResult> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return Vec::new();
    }
    let terms = query.split_whitespace().collect::<Vec<_>>();
    // Cache only localized static text. Host capability filters still run per query.
    type Index = (oxideterm_i18n::Locale, SettingsHost, Vec<SearchEntry>);
    thread_local! {
        static INDEX: std::cell::RefCell<Option<Index>> = const {std::cell::RefCell::new(None)};
    }
    let mut results = INDEX.with_borrow_mut(|cache| {
        if cache
            .as_ref()
            .is_some_and(|(locale, platform, _)| *locale != i18n.locale() || *platform != host)
        {
            *cache = None;
        }
        let (_, _, entries) =
            cache.get_or_insert_with(|| (i18n.locale(), host, build_index(i18n, host)));
        entries
            .iter()
            .filter_map(|entry| {
                let spec = entry.spec;
                if !include(spec.tab, spec.section) {
                    return None;
                }
                let score = settings_search_score(entry, &query, &terms)?;
                let label = entry.label.clone();
                let mut breadcrumb = i18n.t(spec.tab.label_key());
                if let Some(page) = spec.connections_page {
                    breadcrumb.push_str(" · ");
                    breadcrumb.push_str(&i18n.t(page.label_key()));
                }
                if let Some(page) = spec.terminal_page {
                    breadcrumb.push_str(" · ");
                    breadcrumb.push_str(&i18n.t(page.label_key()));
                }
                if let Some(page) = spec.ai_page {
                    breadcrumb.push_str(" · ");
                    breadcrumb.push_str(&i18n.t(page.label_key()));
                }
                Some(SettingsSearchResult {
                    tab: spec.tab,
                    connections_page: spec.connections_page,
                    terminal_page: spec.terminal_page,
                    ai_page: spec.ai_page,
                    section: spec.section,
                    section_rank: search_spec_section_rank(&spec),
                    label,
                    breadcrumb,
                    score,
                })
            })
            .collect::<Vec<_>>()
    });
    results.sort_by(|left, right| {
        left.score
            .cmp(&right.score)
            .then_with(|| left.label.chars().count().cmp(&right.label.chars().count()))
            .then_with(|| left.tab.id().cmp(right.tab.id()))
            .then_with(|| left.section_rank.cmp(&right.section_rank))
            .then_with(|| left.label.cmp(&right.label))
    });
    let mut seen = HashSet::new();
    results.retain(|result| {
        seen.insert((
            result.tab,
            result
                .connections_page
                .map(ConnectionsSettingsPage::label_key),
            result.terminal_page.map(TerminalSettingsPage::label_key),
            result.ai_page.map(AiSettingsPage::label_key),
            result.section,
        ))
    });
    results.truncate(SETTINGS_SEARCH_RESULT_LIMIT);
    results
}

#[cfg(test)]
mod settings_search_tests {
    use super::*;

    #[test]
    fn search_routes_visible_controls_to_their_cards_and_omits_removed_controls() {
        let i18n = I18n::new(oxideterm_i18n::Locale::En);
        for (query, tab, connections_page, terminal_page, ai_page, section) in [
            (
                "SFTP follow terminal directory",
                SettingsTab::Sftp,
                None,
                None,
                None,
                SettingsSectionId::SftpOpening,
            ),
            (
                "SSH login credentials",
                SettingsTab::Privilege,
                None,
                None,
                None,
                SettingsSectionId::SshLoginCredentials,
            ),
            (
                "Infer command boundaries",
                SettingsTab::Terminal,
                None,
                Some(TerminalSettingsPage::Display),
                None,
                SettingsSectionId::TerminalDisplayCommandMarks,
            ),
            (
                "Free Type Mode",
                SettingsTab::Terminal,
                None,
                Some(TerminalSettingsPage::Input),
                None,
                SettingsSectionId::TerminalInputKeyboard,
            ),
            (
                "SSH client-side command history fallback",
                SettingsTab::Terminal,
                None,
                Some(TerminalSettingsPage::Input),
                None,
                SettingsSectionId::TerminalCommandHistory,
            ),
            (
                "Local Shell History",
                SettingsTab::Terminal,
                None,
                Some(TerminalSettingsPage::Input),
                None,
                SettingsSectionId::TerminalCommandHistory,
            ),
            (
                "OSC 52 Clipboard Read Access",
                SettingsTab::Terminal,
                None,
                Some(TerminalSettingsPage::Input),
                None,
                SettingsSectionId::TerminalInputClipboard,
            ),
            (
                "Ask Where to Save Manual Logs",
                SettingsTab::Terminal,
                None,
                Some(TerminalSettingsPage::Transfer),
                None,
                SettingsSectionId::TerminalLoggingSession,
            ),
            (
                "Deploy Path",
                SettingsTab::Ide,
                None,
                None,
                None,
                SettingsSectionId::IdeAgentPrivacy,
            ),
            (
                "Semantic Search",
                SettingsTab::Ai,
                None,
                None,
                Some(AiSettingsPage::Providers),
                SettingsSectionId::KnowledgeEmbeddingConfig,
            ),
            (
                "External Connection Links",
                SettingsTab::General,
                None,
                None,
                None,
                SettingsSectionId::GeneralExternalConnectionUris,
            ),
            (
                "Portable Runtime",
                SettingsTab::General,
                None,
                None,
                None,
                SettingsSectionId::PortableRuntime,
            ),
            (
                "Known Hosts",
                SettingsTab::Connections,
                Some(ConnectionsSettingsPage::KeysAndTrust),
                None,
                None,
                SettingsSectionId::ConnectionsKnownHosts,
            ),
            (
                "MCP Servers",
                SettingsTab::Ai,
                None,
                None,
                Some(AiSettingsPage::Mcp),
                SettingsSectionId::AiToolsMcpServers,
            ),
            (
                "External MCP Control",
                SettingsTab::Ai,
                None,
                None,
                Some(AiSettingsPage::Mcp),
                SettingsSectionId::NetworkPublicMcp,
            ),
        ] {
            let results = settings_search_results(&i18n, query);
            let result = results
                .first()
                .unwrap_or_else(|| panic!("missing search result for {query}"));
            assert_eq!(
                (
                    result.tab,
                    result.connections_page,
                    result.terminal_page,
                    result.ai_page,
                    result.section
                ),
                (tab, connections_page, terminal_page, ai_page, section),
                "{query}"
            );
        }
        // Removed controls must not reappear as entries even when a live control's
        // hint mentions overlapping terms such as terminal memory and diagnostics.
        for removed_label in ["Memory Diagnostics", "Custom Environment Variables"] {
            assert!(
                !settings_search_results(&i18n, removed_label)
                    .iter()
                    .any(|result| result.label == removed_label),
                "unexpected unavailable setting: {removed_label}"
            );
        }
    }
}
