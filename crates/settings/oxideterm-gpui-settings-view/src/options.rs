use std::path::Path;

use oxideterm_gpui_ui::select::SelectAnchorId;
use oxideterm_i18n::I18n;
#[cfg(not(target_family = "wasm"))]
use oxideterm_settings::StartupWorkspaceRestoreMode;
use oxideterm_settings::{
    AiThinkingStyle, AnimationSpeed, BackgroundFit, ConflictAction,
    CursorStyle as SettingsCursorStyle, DiagnosticsLogLevel, FontFamily, IdeAgentMode, Language,
    PersistedSettings, TerminalBackspaceSequence, TerminalDeleteSequence, TerminalEncoding,
    TerminalRightClickAction, TerminalSessionLogFileMode, TerminalSessionLogSizeLimitPolicy,
    TerminalUnicodeWidthMode, UiDensity, UpdateChannel, UpdateProxyMode, UpdateProxyProtocol,
    UpdateSource,
};
pub use oxideterm_settings_model::{background_tab_options, theme_display_name};
use oxideterm_theme::BUILT_IN_THEMES;

use crate::SettingsSlider;

pub fn set_terminal_cursor_blink(settings: &mut PersistedSettings, value: bool) {
    settings.terminal.cursor_blink = value;
}

pub fn set_terminal_cursor_trail_enabled(settings: &mut PersistedSettings, value: bool) {
    settings.terminal.cursor_trail.enabled = value;
}

pub fn set_show_terminal_performance_overlay(settings: &mut PersistedSettings, value: bool) {
    settings.terminal.show_fps_overlay = value;
}

pub fn set_highlight_tab_on_new_output(settings: &mut PersistedSettings, value: bool) {
    settings.terminal.highlight_tab_on_new_output = value;
}

pub fn set_terminal_smooth_scroll(settings: &mut PersistedSettings, value: bool) {
    settings.terminal.smooth_scroll = value;
}

pub fn set_terminal_optical_bloom(settings: &mut PersistedSettings, value: bool) {
    settings.terminal.optical_bloom = value;
}

pub fn set_terminal_crt_effect(settings: &mut PersistedSettings, value: bool) {
    settings.terminal.crt_effect = value;
}

pub fn set_paste_protection(settings: &mut PersistedSettings, value: bool) {
    settings.terminal.paste_protection = value;
}

pub fn set_smart_copy(settings: &mut PersistedSettings, value: bool) {
    settings.terminal.smart_copy = value;
}

pub fn set_copy_on_select(settings: &mut PersistedSettings, value: bool) {
    settings.terminal.copy_on_select = value;
}

pub fn set_osc52_clipboard(settings: &mut PersistedSettings, value: bool) {
    settings.terminal.osc52_clipboard = value;
}

pub fn set_osc_png_read(settings: &mut PersistedSettings, value: bool) {
    settings.terminal.osc_png_read = value;
}

pub fn set_osc_png_write(settings: &mut PersistedSettings, value: bool) {
    settings.terminal.osc_png_write = value;
}

pub fn set_local_resume(settings: &mut PersistedSettings, value: bool) {
    settings.terminal.local_resume = value;
}

pub fn set_osc_notifications(settings: &mut PersistedSettings, value: bool) {
    settings.terminal.osc_notifications = value;
}

pub fn set_osc52_clipboard_read(settings: &mut PersistedSettings, value: bool) {
    settings.terminal.osc52_clipboard_read = value;
}

pub fn set_middle_click_paste(settings: &mut PersistedSettings, value: bool) {
    settings.terminal.middle_click_paste = value;
}

mod right_click {
    use super::{I18n, TerminalRightClickAction};

    pub const TERMINAL_RIGHT_CLICK_ACTIONS: [TerminalRightClickAction; 3] = [
        TerminalRightClickAction::Menu,
        TerminalRightClickAction::PasteWithoutMouseTracking,
        TerminalRightClickAction::PasteAlways,
    ];

    pub fn terminal_right_click_action_label(
        action: TerminalRightClickAction,
        i18n: &I18n,
    ) -> String {
        i18n.t(match action {
            TerminalRightClickAction::Menu => "settings_view.terminal.right_click_menu",
            TerminalRightClickAction::PasteWithoutMouseTracking => {
                "settings_view.terminal.right_click_paste_untracked"
            }
            TerminalRightClickAction::PasteAlways => {
                "settings_view.terminal.right_click_paste_always"
            }
        })
    }
}

#[cfg(not(target_family = "wasm"))]
pub(crate) use right_click::{TERMINAL_RIGHT_CLICK_ACTIONS, terminal_right_click_action_label};
#[cfg(target_family = "wasm")]
pub use right_click::{TERMINAL_RIGHT_CLICK_ACTIONS, terminal_right_click_action_label};

pub fn set_open_links_with_modifier(settings: &mut PersistedSettings, value: bool) {
    settings.terminal.open_links_with_modifier = value;
}

pub fn set_detect_file_paths_as_links(settings: &mut PersistedSettings, value: bool) {
    settings.terminal.detect_file_paths_as_links = value;
}

pub fn set_timestamp_hover(settings: &mut PersistedSettings, value: bool) {
    settings.terminal.timestamp_hover = value;
}

pub(crate) fn mouse_priority_label(application_first: bool, i18n: &I18n) -> String {
    if application_first {
        i18n.t("settings_view.terminal.application_first")
    } else {
        i18n.t("settings_view.terminal.terminal_first")
    }
}

pub fn set_selection_requires_shift(settings: &mut PersistedSettings, value: bool) {
    settings.terminal.selection_requires_shift = value;
}

pub fn set_free_type_mode(settings: &mut PersistedSettings, value: bool) {
    settings.terminal.free_type_mode = value;
}

pub fn set_font_ligatures(settings: &mut PersistedSettings, value: bool) {
    settings.terminal.font_ligatures = value;
}

pub fn set_terminal_session_log_ask_directory(settings: &mut PersistedSettings, value: bool) {
    settings.terminal.session_log.ask_directory = value;
}

pub fn set_terminal_session_log_automatic(settings: &mut PersistedSettings, value: bool) {
    settings.terminal.session_log.automatic = value;
}

pub fn set_terminal_session_log_include_control_sequences(
    settings: &mut PersistedSettings,
    value: bool,
) {
    settings.terminal.session_log.include_control_sequences = value;
}

pub fn terminal_semantic_scheme_options() -> &'static [oxideterm_settings::TerminalSemanticScheme] {
    &[
        oxideterm_settings::TerminalSemanticScheme::Balanced,
        oxideterm_settings::TerminalSemanticScheme::Conservative,
    ]
}

pub fn terminal_semantic_scheme_label(
    scheme: oxideterm_settings::TerminalSemanticScheme,
    i18n: &I18n,
) -> String {
    match scheme {
        oxideterm_settings::TerminalSemanticScheme::Balanced => {
            i18n.t("settings_view.terminal.highlight_rules.semantic_scheme_balanced")
        }
        oxideterm_settings::TerminalSemanticScheme::Conservative => {
            i18n.t("settings_view.terminal.highlight_rules.semantic_scheme_conservative")
        }
    }
}

pub fn terminal_session_log_file_mode_options() -> &'static [TerminalSessionLogFileMode] {
    &[
        TerminalSessionLogFileMode::Unique,
        TerminalSessionLogFileMode::Append,
        TerminalSessionLogFileMode::Overwrite,
    ]
}

pub fn terminal_session_log_file_mode_label(
    mode: TerminalSessionLogFileMode,
    i18n: &I18n,
) -> String {
    let key = match mode {
        TerminalSessionLogFileMode::Unique => "settings_view.terminal.session_log_file_mode_unique",
        TerminalSessionLogFileMode::Append => "settings_view.terminal.session_log_file_mode_append",
        TerminalSessionLogFileMode::Overwrite => {
            "settings_view.terminal.session_log_file_mode_overwrite"
        }
    };
    i18n.t(key)
}

pub fn terminal_session_log_size_limit_policy_options()
-> &'static [TerminalSessionLogSizeLimitPolicy] {
    &[
        TerminalSessionLogSizeLimitPolicy::Stop,
        TerminalSessionLogSizeLimitPolicy::Rotate,
    ]
}

pub fn terminal_session_log_size_limit_policy_label(
    policy: TerminalSessionLogSizeLimitPolicy,
    i18n: &I18n,
) -> String {
    let key = match policy {
        TerminalSessionLogSizeLimitPolicy::Stop => {
            "settings_view.terminal.session_log_size_limit_policy_stop"
        }
        TerminalSessionLogSizeLimitPolicy::Rotate => {
            "settings_view.terminal.session_log_size_limit_policy_rotate"
        }
    };
    i18n.t(key)
}

pub fn compact_decimal(value: f64) -> String {
    let mut text = format!("{value:.2}");
    while text.contains('.') && text.ends_with('0') {
        text.pop();
    }
    if text.ends_with('.') {
        text.pop();
    }
    text
}

pub fn font_family_options() -> &'static [FontFamily] {
    &[
        FontFamily::Jetbrains,
        FontFamily::Maple,
        FontFamily::Cascadia,
        FontFamily::Consolas,
        FontFamily::Menlo,
        FontFamily::Custom,
    ]
}

pub fn terminal_cjk_font_options() -> &'static [&'static str] {
    &[
        "",
        oxideterm_settings::MAPLE_MONO_SUBSET_FAMILY,
        "Sarasa Fixed SC",
        "Noto Sans Mono CJK SC",
        "Noto Sans Mono CJK TC",
        "Noto Sans Mono CJK JP",
        "Noto Sans Mono CJK KR",
        "PingFang SC",
        "Hiragino Sans GB",
        "Microsoft YaHei UI",
        "Malgun Gothic",
    ]
}

pub fn cjk_font_is_custom(family: &str) -> bool {
    !terminal_cjk_font_options().contains(&family.trim())
}

pub fn terminal_encoding_options() -> &'static [TerminalEncoding] {
    &[
        TerminalEncoding::Utf8,
        TerminalEncoding::Gbk,
        TerminalEncoding::Gb18030,
        TerminalEncoding::Big5,
        TerminalEncoding::ShiftJis,
        TerminalEncoding::EucJp,
        TerminalEncoding::EucKr,
        TerminalEncoding::Windows1252,
    ]
}

pub fn terminal_unicode_width_options() -> &'static [TerminalUnicodeWidthMode] {
    &[
        TerminalUnicodeWidthMode::Codepoint,
        TerminalUnicodeWidthMode::Auto,
        TerminalUnicodeWidthMode::Grapheme,
    ]
}

pub fn terminal_backspace_sequence_options() -> &'static [TerminalBackspaceSequence] {
    &[
        TerminalBackspaceSequence::Delete,
        TerminalBackspaceSequence::ControlH,
    ]
}

pub fn terminal_delete_sequence_options() -> &'static [TerminalDeleteSequence] {
    &[
        TerminalDeleteSequence::Csi3Tilde,
        TerminalDeleteSequence::Delete,
        TerminalDeleteSequence::ControlH,
    ]
}

pub fn cursor_style_options() -> &'static [SettingsCursorStyle] {
    &[
        SettingsCursorStyle::Block,
        SettingsCursorStyle::Underline,
        SettingsCursorStyle::Bar,
    ]
}

pub fn density_options() -> &'static [UiDensity] {
    &[
        UiDensity::Compact,
        UiDensity::Comfortable,
        UiDensity::Spacious,
    ]
}

pub fn animation_options() -> &'static [AnimationSpeed] {
    &[
        AnimationSpeed::Off,
        AnimationSpeed::Reduced,
        AnimationSpeed::Normal,
        AnimationSpeed::Fast,
    ]
}

pub fn background_fit_options() -> &'static [BackgroundFit] {
    &[
        BackgroundFit::Cover,
        BackgroundFit::Contain,
        BackgroundFit::Fill,
        BackgroundFit::Tile,
    ]
}

pub fn is_supported_background_image(path: &Path) -> bool {
    // Keep callers on the established settings-view API while validation lives
    // beside the gallery storage implementation.
    oxideterm_settings::is_supported_background_image(path)
}

pub const OXIDE_THEME_IDS: &[&str] = &[
    "azurite",
    "bismuth",
    "chromium-oxide",
    "cobalt",
    "cuprite",
    "hematite",
    "malachite",
    "magnetite",
    "ochre",
    "oxide",
    "paper-oxide",
    "silver-oxide",
    "verdigris",
];

pub fn is_oxide_theme(id: &str) -> bool {
    OXIDE_THEME_IDS.contains(&id)
}

pub fn built_in_theme_exists(id: &str) -> bool {
    BUILT_IN_THEMES.iter().any(|theme| theme.id == id)
}

pub(crate) struct BuiltInThemeOrder {
    pub by_name: Vec<&'static str>,
    pub oxide: Vec<&'static str>,
    pub classic: Vec<&'static str>,
}

pub(crate) static BUILT_IN_THEME_ORDER: std::sync::LazyLock<BuiltInThemeOrder> =
    std::sync::LazyLock::new(|| {
        let mut by_name: Vec<_> = BUILT_IN_THEMES.iter().map(|theme| theme.id).collect();
        by_name.sort_unstable();
        BuiltInThemeOrder {
            oxide: OXIDE_THEME_IDS
                .iter()
                .copied()
                .filter(|id| built_in_theme_exists(id))
                .collect(),
            classic: by_name
                .iter()
                .copied()
                .filter(|id| !is_oxide_theme(id))
                .collect(),
            by_name,
        }
    });

pub fn set_terminal_scrollback(settings: &mut PersistedSettings, value: i64) {
    settings.terminal.scrollback = value;
}

pub fn set_load_shell_profile(settings: &mut PersistedSettings, value: bool) {
    settings.local_terminal.load_shell_profile = value;
}

pub fn set_oh_my_posh(settings: &mut PersistedSettings, value: bool) {
    settings.local_terminal.oh_my_posh_enabled = value;
}

pub fn set_connection_default_port(settings: &mut PersistedSettings, value: i64) {
    settings.connection_defaults.port = value;
}

pub fn set_connection_idle_timeout(settings: &mut PersistedSettings, value: i64) {
    settings.connection_pool.idle_timeout_secs = value;
}

pub fn set_ssh_config_auto_load_hosts(settings: &mut PersistedSettings, value: bool) {
    settings.ssh_config.auto_load_hosts = value;
}

pub fn set_ssh_config_auto_sync_hosts(settings: &mut PersistedSettings, value: bool) {
    settings.ssh_config.auto_sync_hosts = value;
}

pub fn set_ssh_config_allow_proxy_command(settings: &mut PersistedSettings, value: bool) {
    settings.ssh_config.allow_proxy_command = value;
}

pub fn sftp_concurrent_options() -> &'static [i64] {
    &[1, 2, 3, 4, 5, 6, 8, 10]
}

pub fn sftp_directory_parallelism_options() -> &'static [i64] {
    &[1, 2, 3, 4, 5, 6, 8, 10, 12, 16]
}

pub fn preview_max_size_mb_options() -> &'static [i64] {
    &[5, 10, 20, 50, 100, 200]
}

pub fn preview_max_size_label(size_mb: i64) -> String {
    format!("{size_mb} MB")
}

pub fn sftp_transfer_count_label(i18n: &I18n, count: i64) -> String {
    i18n.t_count("settings_view.sftp.transfer_count", count.max(0) as u64)
}

pub fn set_reconnect_enabled(settings: &mut PersistedSettings, value: bool) {
    settings.reconnect.enabled = value;
}

pub fn set_reconnect_max_attempts(settings: &mut PersistedSettings, value: i64) {
    settings.reconnect.max_attempts = value;
}

pub fn set_reconnect_base_delay(settings: &mut PersistedSettings, value: i64) {
    settings.reconnect.base_delay_ms = value;
}

pub fn set_reconnect_max_delay(settings: &mut PersistedSettings, value: i64) {
    settings.reconnect.max_delay_ms = value;
}

pub fn set_sftp_concurrent(settings: &mut PersistedSettings, value: i64) {
    settings.sftp.max_concurrent_transfers = value;
}

pub fn set_sftp_directory_parallelism(settings: &mut PersistedSettings, value: i64) {
    settings.sftp.directory_parallelism = value;
}

pub fn set_sftp_speed_limit_enabled(settings: &mut PersistedSettings, value: bool) {
    settings.sftp.speed_limit_enabled = value;
}

pub fn set_sftp_speed_limit_kbps(settings: &mut PersistedSettings, value: i64) {
    settings.sftp.speed_limit_kbps = value;
}

pub fn set_ide_auto_save(settings: &mut PersistedSettings, value: bool) {
    settings.ide.auto_save = value;
}

pub fn set_ide_word_wrap(settings: &mut PersistedSettings, value: bool) {
    settings.ide.word_wrap = value;
}

pub fn set_ide_font_size(settings: &mut PersistedSettings, value: i64) {
    settings.ide.font_size = Some(value);
}

pub fn set_ide_line_height_percent(settings: &mut PersistedSettings, value: i64) {
    settings.ide.line_height = Some(value as f64 / 100.0);
}

pub fn set_ai_enabled(settings: &mut PersistedSettings, value: bool) {
    settings.ai.enabled = value;
}

pub fn set_ai_enabled_confirmed(settings: &mut PersistedSettings, value: bool) {
    settings.ai.enabled_confirmed = value;
}

pub fn set_ai_memory_enabled(settings: &mut PersistedSettings, value: bool) {
    settings.ai.memory.enabled = value;
}

pub fn set_ai_tool_use_enabled(settings: &mut PersistedSettings, value: bool) {
    settings.ai.tool_use.enabled = value;
}

pub fn set_ai_skills_enabled(settings: &mut PersistedSettings, value: bool) {
    settings.ai.skills.enabled = value;
}

pub fn set_ai_tool_use_max_rounds(settings: &mut PersistedSettings, value: i64) {
    settings.ai.tool_use.max_rounds = Some(value);
}

pub fn set_ai_tool_use_max_calls_per_round(settings: &mut PersistedSettings, value: i64) {
    settings.ai.tool_use.max_calls_per_round = Some(value);
}

pub fn set_command_bar_enabled(settings: &mut PersistedSettings, value: bool) {
    settings.terminal.command_bar.enabled = value;
}

pub fn set_command_bar_show_command_sender(settings: &mut PersistedSettings, value: bool) {
    settings.terminal.command_bar.show_command_sender = value;
}

pub fn set_command_bar_git_status(settings: &mut PersistedSettings, value: bool) {
    settings.terminal.command_bar.git_status = value;
}

pub fn set_command_bar_project_tasks(settings: &mut PersistedSettings, value: bool) {
    settings.terminal.command_bar.project_tasks = value;
}

pub fn set_command_bar_current_directory_awareness(settings: &mut PersistedSettings, value: bool) {
    settings.terminal.command_bar.current_directory_awareness = value;
}

pub fn set_command_bar_ssh_latency(settings: &mut PersistedSettings, value: bool) {
    settings.terminal.command_bar.ssh_latency = value;
}

pub fn set_command_bar_show_current_directory(settings: &mut PersistedSettings, value: bool) {
    settings.terminal.command_bar.show_current_directory = value;
}

pub fn set_quick_commands_enabled(settings: &mut PersistedSettings, value: bool) {
    settings.terminal.command_bar.quick_commands_enabled = value;
}

pub fn set_quick_bar_enabled(settings: &mut PersistedSettings, value: bool) {
    settings.terminal.command_bar.quick_bar_enabled = value;
}

pub fn set_quick_commands_confirm(settings: &mut PersistedSettings, value: bool) {
    settings
        .terminal
        .command_bar
        .quick_commands_confirm_before_run = value;
}

pub fn set_quick_commands_toast(settings: &mut PersistedSettings, value: bool) {
    settings.terminal.command_bar.quick_commands_show_toast = value;
}

pub fn set_terminal_trigger_shell_execution(settings: &mut PersistedSettings, value: bool) {
    settings.terminal.triggers.explicit_shell_enabled = value;
}

pub fn set_diagnostics_log_level(
    settings: &mut PersistedSettings,
    level: oxideterm_settings::DiagnosticsLogLevel,
) {
    settings.diagnostics.set_log_level(level);
}

pub fn set_auto_check_updates(settings: &mut PersistedSettings, value: bool) {
    settings.general.auto_check_updates = value;
}

#[cfg(not(target_family = "wasm"))]
pub fn set_startup_workspace_restore(
    settings: &mut PersistedSettings,
    mode: StartupWorkspaceRestoreMode,
) {
    settings.general.startup_workspace_restore = mode;
}

pub fn set_terminal_autosuggest_enabled(settings: &mut PersistedSettings, value: bool) {
    settings.terminal.autosuggest.enabled = value;
}

pub fn set_autosuggest_local_history(settings: &mut PersistedSettings, value: bool) {
    settings.terminal.autosuggest.local_shell_history = value;
}

pub fn set_autosuggest_ssh_fallback(settings: &mut PersistedSettings, value: bool) {
    settings
        .terminal
        .autosuggest
        .ssh_client_side_history_fallback = value;
}

pub fn set_save_command_history(settings: &mut PersistedSettings, value: bool) {
    settings.terminal.autosuggest.save_history = value;
}

pub fn set_command_marks_enabled(settings: &mut PersistedSettings, value: bool) {
    settings.terminal.command_marks.enabled = value;
}

pub fn set_command_folding_enabled(settings: &mut PersistedSettings, value: bool) {
    settings.terminal.command_marks.folding_enabled = value;
}

pub fn set_auto_detect_command_boundaries(settings: &mut PersistedSettings, value: bool) {
    settings
        .terminal
        .command_marks
        .auto_detect_command_boundaries = value;
}

pub fn set_command_marks_hover_actions(settings: &mut PersistedSettings, value: bool) {
    settings.terminal.command_marks.show_hover_actions = value;
}

pub fn set_command_marks_outline(settings: &mut PersistedSettings, value: bool) {
    settings.terminal.command_marks.show_command_outline = value;
}

pub fn set_in_band_transfer_enabled(settings: &mut PersistedSettings, value: bool) {
    settings.terminal.in_band_transfer.enabled = value;
}

pub fn set_in_band_transfer_allow_directory(settings: &mut PersistedSettings, value: bool) {
    settings.terminal.in_band_transfer.allow_directory = value;
}

pub fn set_in_band_transfer_max_chunk_bytes(settings: &mut PersistedSettings, value: i64) {
    settings.terminal.in_band_transfer.max_chunk_bytes = value;
}

pub fn set_in_band_transfer_max_file_count(settings: &mut PersistedSettings, value: i64) {
    settings.terminal.in_band_transfer.max_file_count = value;
}

pub fn set_in_band_transfer_max_total_bytes(settings: &mut PersistedSettings, value: i64) {
    settings.terminal.in_band_transfer.max_total_bytes = value;
}

pub fn set_in_band_transfer_max_total_mb(settings: &mut PersistedSettings, value: i64) {
    settings.terminal.in_band_transfer.max_total_bytes = value * 1024 * 1024;
}

pub fn set_kermit_recursive(settings: &mut PersistedSettings, value: bool) {
    settings.terminal.kermit.recursive = value;
}

pub fn set_kermit_request_resume(settings: &mut PersistedSettings, value: bool) {
    settings.terminal.kermit.request_resume =
        value && settings.terminal.kermit.mode == oxideterm_settings::KermitTransferMode::Binary;
}

pub fn set_kermit_streaming(settings: &mut PersistedSettings, value: bool) {
    settings.terminal.kermit.streaming = value;
}

pub fn set_terminal_background_enabled(settings: &mut PersistedSettings, value: bool) {
    settings.terminal.background_enabled = value;
}

pub fn settings_slider_anchor_id(slider: SettingsSlider) -> SelectAnchorId {
    match slider {
        SettingsSlider::TerminalFontSize => SelectAnchorId::SettingsTerminalFontSizeSlider,
        SettingsSlider::AppearanceUiFontSize => SelectAnchorId::SettingsAppearanceUiFontSizeSlider,
        SettingsSlider::AiFontSize => SelectAnchorId::SettingsAiFontSizeSlider,
        SettingsSlider::AppearanceBorderRadius => {
            SelectAnchorId::SettingsAppearanceBorderRadiusSlider
        }
        SettingsSlider::OnboardingBorderRadius => SelectAnchorId::OnboardingBorderRadiusSlider,
        SettingsSlider::AppearanceWindowOpacity => {
            SelectAnchorId::SettingsAppearanceWindowOpacitySlider
        }
        SettingsSlider::AppearanceFrostedGlassOpacity => {
            SelectAnchorId::SettingsAppearanceFrostedGlassOpacitySlider
        }
        SettingsSlider::AppearanceFrostedGlassBlurStrength => {
            SelectAnchorId::SettingsAppearanceFrostedGlassBlurStrengthSlider
        }
        SettingsSlider::AppearanceBackgroundOpacity => {
            SelectAnchorId::SettingsAppearanceBackgroundOpacitySlider
        }
        SettingsSlider::AppearanceBackgroundBlur => {
            SelectAnchorId::SettingsAppearanceBackgroundBlurSlider
        }
        SettingsSlider::BackgroundEffectSpeed => SelectAnchorId::SettingsBackgroundEffectSpeed,
        SettingsSlider::BackgroundSurfaceOpacity => {
            SelectAnchorId::SettingsBackgroundSurfaceOpacity
        }
        SettingsSlider::BackgroundReadability => SelectAnchorId::SettingsBackgroundReadability,
        SettingsSlider::BackgroundEffectStrength => {
            SelectAnchorId::SettingsBackgroundEffectStrength
        }
        SettingsSlider::BackgroundEffectSheen => SelectAnchorId::SettingsBackgroundEffectSheen,
        SettingsSlider::BackgroundEffectSize => SelectAnchorId::SettingsBackgroundEffectSize,
        SettingsSlider::BackgroundEffectBrightness => {
            SelectAnchorId::SettingsBackgroundEffectBrightness
        }
        SettingsSlider::BackgroundEffectRoughness => {
            SelectAnchorId::SettingsBackgroundEffectRoughness
        }
        SettingsSlider::BackgroundEffectDirection => {
            SelectAnchorId::SettingsBackgroundEffectDirection
        }
        SettingsSlider::BackgroundParticleCount => SelectAnchorId::SettingsBackgroundParticleCount,
        SettingsSlider::BackgroundCameraAmount => SelectAnchorId::SettingsBackgroundCameraAmount,
        SettingsSlider::BackgroundCameraSpeed => SelectAnchorId::SettingsBackgroundCameraSpeed,
    }
}

pub fn language_options() -> [Language; 16] {
    [
        Language::De,
        Language::En,
        Language::EsEs,
        Language::FrFr,
        Language::Id,
        Language::It,
        Language::Ko,
        Language::Pl,
        Language::PtBr,
        Language::Ru,
        Language::Tr,
        Language::Uk,
        Language::Vi,
        Language::Ja,
        Language::ZhCn,
        Language::ZhTw,
    ]
}

pub fn cycle_sftp_conflict(settings: &mut PersistedSettings) {
    settings.sftp.conflict_action = match settings.sftp.conflict_action {
        ConflictAction::Ask => ConflictAction::Overwrite,
        ConflictAction::Overwrite => ConflictAction::Skip,
        ConflictAction::Skip => ConflictAction::Rename,
        ConflictAction::Rename => ConflictAction::Ask,
    };
}

pub fn cycle_ide_agent_mode(settings: &mut PersistedSettings) {
    settings.ide.agent_mode = match settings.ide.agent_mode {
        IdeAgentMode::Ask => IdeAgentMode::Enabled,
        IdeAgentMode::Enabled => IdeAgentMode::Disabled,
        IdeAgentMode::Disabled => IdeAgentMode::Ask,
    };
}

pub fn cycle_ai_thinking(settings: &mut PersistedSettings) {
    settings.ai.thinking_style = match settings.ai.thinking_style {
        AiThinkingStyle::Detailed => AiThinkingStyle::Compact,
        AiThinkingStyle::Compact => AiThinkingStyle::Detailed,
    };
}

#[cfg(not(target_family = "wasm"))]
pub(crate) fn startup_workspace_restore_label(
    mode: StartupWorkspaceRestoreMode,
    i18n: &I18n,
) -> String {
    match mode {
        StartupWorkspaceRestoreMode::Off => {
            i18n.t("settings_view.general.startup_workspace_restore_off")
        }
        StartupWorkspaceRestoreMode::LayoutOnly => {
            i18n.t("settings_view.general.startup_workspace_restore_layout_only")
        }
        StartupWorkspaceRestoreMode::RestoreAndReconnect => {
            i18n.t("settings_view.general.startup_workspace_restore_and_reconnect")
        }
    }
}

pub fn update_channel_label(channel: UpdateChannel, i18n: &I18n) -> String {
    match channel {
        UpdateChannel::Stable => i18n.t("settings_view.help.channel_stable"),
        UpdateChannel::Beta => i18n.t("settings_view.help.channel_beta"),
    }
}

pub fn update_source_label(source: UpdateSource, i18n: &I18n) -> String {
    match source {
        UpdateSource::Auto => i18n.t("settings_view.help.source_auto"),
        UpdateSource::Github => i18n.t("settings_view.help.source_github"),
        UpdateSource::Atomgit => i18n.t("settings_view.help.source_atomgit"),
    }
}

pub fn diagnostics_log_level_label(level: DiagnosticsLogLevel, i18n: &I18n) -> String {
    match level {
        DiagnosticsLogLevel::Off => i18n.t("settings_view.help.log_level_off"),
        DiagnosticsLogLevel::Standard => i18n.t("settings_view.help.log_level_standard"),
        DiagnosticsLogLevel::Debug => i18n.t("settings_view.help.log_level_debug"),
    }
}

pub fn update_proxy_mode_label(mode: UpdateProxyMode, i18n: &I18n) -> String {
    match mode {
        UpdateProxyMode::Direct => i18n.t("settings_view.help.update_proxy_mode_direct"),
        UpdateProxyMode::Application => i18n.t("settings_view.help.update_proxy_mode_application"),
        UpdateProxyMode::System => i18n.t("settings_view.help.update_proxy_mode_system"),
        UpdateProxyMode::Custom => i18n.t("settings_view.help.update_proxy_mode_custom"),
    }
}

pub fn update_proxy_protocol_label(protocol: UpdateProxyProtocol, i18n: &I18n) -> String {
    match protocol {
        UpdateProxyProtocol::Http => i18n.t("settings_view.help.update_proxy_protocol_http"),
        UpdateProxyProtocol::Https => i18n.t("settings_view.help.update_proxy_protocol_https"),
        UpdateProxyProtocol::Socks5 => i18n.t("settings_view.help.update_proxy_protocol_socks5"),
    }
}

pub fn terminal_encoding_label(encoding: TerminalEncoding) -> String {
    match encoding {
        TerminalEncoding::Utf8 => "UTF-8",
        TerminalEncoding::Gbk => "GBK",
        TerminalEncoding::Gb18030 => "GB18030",
        TerminalEncoding::Big5 => "Big5",
        TerminalEncoding::ShiftJis => "Shift_JIS",
        TerminalEncoding::EucJp => "EUC-JP",
        TerminalEncoding::EucKr => "EUC-KR",
        TerminalEncoding::Windows1252 => "Windows-1252",
    }
    .to_string()
}

pub fn terminal_unicode_width_label(mode: TerminalUnicodeWidthMode, i18n: &I18n) -> String {
    match mode {
        TerminalUnicodeWidthMode::Auto => i18n.t("settings_view.terminal.unicode_width_auto"),
        TerminalUnicodeWidthMode::Codepoint => {
            i18n.t("settings_view.terminal.unicode_width_codepoint")
        }
        TerminalUnicodeWidthMode::Grapheme => {
            i18n.t("settings_view.terminal.unicode_width_grapheme")
        }
    }
}

pub fn terminal_backspace_sequence_label(sequence: TerminalBackspaceSequence) -> &'static str {
    match sequence {
        TerminalBackspaceSequence::Delete => "DEL (0x7F)",
        TerminalBackspaceSequence::ControlH => "Ctrl+H (0x08)",
    }
}

pub fn terminal_delete_sequence_label(sequence: TerminalDeleteSequence) -> &'static str {
    match sequence {
        TerminalDeleteSequence::Csi3Tilde => "CSI 3~",
        TerminalDeleteSequence::Delete => "DEL (0x7F)",
        TerminalDeleteSequence::ControlH => "Ctrl+H (0x08)",
    }
}

pub fn cursor_style_label(style: SettingsCursorStyle, i18n: &I18n) -> String {
    match style {
        SettingsCursorStyle::Block => i18n.t("settings_view.terminal.cursor_block"),
        SettingsCursorStyle::Underline => i18n.t("settings_view.terminal.cursor_underline"),
        SettingsCursorStyle::Bar => i18n.t("settings_view.terminal.cursor_bar"),
    }
}

pub fn terminal_bell_style_options() -> &'static [oxideterm_settings::TerminalBellStyle] {
    &[
        oxideterm_settings::TerminalBellStyle::Off,
        oxideterm_settings::TerminalBellStyle::SoftFlash,
        oxideterm_settings::TerminalBellStyle::EdgeGlow,
        oxideterm_settings::TerminalBellStyle::CursorPulse,
        oxideterm_settings::TerminalBellStyle::HeaderStrip,
    ]
}

pub fn terminal_bell_style_label(
    style: oxideterm_settings::TerminalBellStyle,
    i18n: &I18n,
) -> String {
    use oxideterm_settings::TerminalBellStyle;
    match style {
        TerminalBellStyle::Off => i18n.t("settings_view.terminal.bell_style_off"),
        TerminalBellStyle::SoftFlash => i18n.t("settings_view.terminal.bell_style_soft_flash"),
        TerminalBellStyle::EdgeGlow => i18n.t("settings_view.terminal.bell_style_edge_glow"),
        TerminalBellStyle::CursorPulse => i18n.t("settings_view.terminal.bell_style_cursor_pulse"),
        TerminalBellStyle::HeaderStrip => i18n.t("settings_view.terminal.bell_style_header_strip"),
    }
}

pub fn background_fit_label(fit: BackgroundFit, i18n: &I18n) -> String {
    match fit {
        BackgroundFit::Cover => i18n.t("settings_view.terminal.bg_fit_cover"),
        BackgroundFit::Contain => i18n.t("settings_view.terminal.bg_fit_contain"),
        BackgroundFit::Fill => i18n.t("settings_view.terminal.bg_fit_fill"),
        BackgroundFit::Tile => i18n.t("settings_view.terminal.bg_fit_tile"),
    }
}
