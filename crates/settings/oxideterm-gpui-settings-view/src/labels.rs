use oxideterm_gpui_platform::vibrancy::NativeVibrancyMode;
use oxideterm_i18n::I18n;
use oxideterm_render_policy::RenderProfile;
use oxideterm_settings::{
    AiThinkingStyle, AnimationSpeed, ConflictAction, DisplayProtocolPreference,
    FileTransferProtocolPreference, FontFamily, FrostedGlassMode, GpuBackendPreference,
    IdeAgentMode, RemoteShellIntegrationMode, UiDensity,
};

pub fn file_transfer_protocol_label(
    protocol: FileTransferProtocolPreference,
    i18n: &I18n,
) -> String {
    match protocol {
        FileTransferProtocolPreference::Auto => i18n.t("settings_view.sftp.protocol_auto"),
        FileTransferProtocolPreference::Sftp => i18n.t("settings_view.sftp.protocol_sftp"),
        FileTransferProtocolPreference::Scp => i18n.t("settings_view.sftp.protocol_scp"),
    }
}

pub fn conflict_label(action: ConflictAction, i18n: &I18n) -> String {
    match action {
        ConflictAction::Ask => i18n.t("settings_view.sftp.conflict_ask"),
        ConflictAction::Overwrite => i18n.t("settings_view.sftp.conflict_overwrite"),
        ConflictAction::Skip => i18n.t("settings_view.sftp.conflict_skip"),
        ConflictAction::Rename => i18n.t("settings_view.sftp.conflict_rename"),
    }
}

pub fn remote_shell_integration_mode_label(
    mode: RemoteShellIntegrationMode,
    i18n: &I18n,
) -> String {
    match mode {
        RemoteShellIntegrationMode::Ask => {
            i18n.t("settings_view.connections.shell_integration.mode_ask")
        }
        RemoteShellIntegrationMode::Enabled => {
            i18n.t("settings_view.connections.shell_integration.mode_enabled")
        }
        RemoteShellIntegrationMode::Disabled => {
            i18n.t("settings_view.connections.shell_integration.mode_disabled")
        }
    }
}

pub fn terminal_drop_fallback_label(
    fallback: oxideterm_settings::TerminalDropFallback,
    i18n: &I18n,
) -> String {
    match fallback {
        oxideterm_settings::TerminalDropFallback::Off => {
            i18n.t("settings_view.terminal.in_band_transfer.drop_fallback_off")
        }
        oxideterm_settings::TerminalDropFallback::Zmodem => {
            i18n.t("settings_view.terminal.in_band_transfer.drop_fallback_zmodem")
        }
        oxideterm_settings::TerminalDropFallback::Trzsz => {
            i18n.t("settings_view.terminal.in_band_transfer.drop_fallback_trzsz")
        }
    }
}

pub fn xmodem_block_size_label(size: oxideterm_settings::XmodemBlockSize, i18n: &I18n) -> String {
    match size {
        oxideterm_settings::XmodemBlockSize::Bytes128 => {
            i18n.t("settings_view.terminal.xmodem.bytes_128")
        }
        oxideterm_settings::XmodemBlockSize::Bytes1024 => {
            i18n.t("settings_view.terminal.xmodem.bytes_1024")
        }
    }
}

pub fn kermit_mode_label(mode: oxideterm_settings::KermitTransferMode, i18n: &I18n) -> String {
    match mode {
        oxideterm_settings::KermitTransferMode::Binary => {
            i18n.t("settings_view.terminal.kermit.mode_binary")
        }
        oxideterm_settings::KermitTransferMode::TextUtf8 => {
            i18n.t("settings_view.terminal.kermit.mode_utf8")
        }
        oxideterm_settings::KermitTransferMode::TextLatin1 => {
            i18n.t("settings_view.terminal.kermit.mode_latin1")
        }
    }
}

pub fn kermit_conflict_label(
    conflict: oxideterm_settings::KermitConflictAction,
    i18n: &I18n,
) -> String {
    match conflict {
        oxideterm_settings::KermitConflictAction::Rename => {
            i18n.t("settings_view.terminal.kermit.conflict_rename")
        }
        oxideterm_settings::KermitConflictAction::Skip => {
            i18n.t("settings_view.terminal.kermit.conflict_skip")
        }
        oxideterm_settings::KermitConflictAction::Replace => {
            i18n.t("settings_view.terminal.kermit.conflict_replace")
        }
    }
}

pub fn ide_agent_label(mode: IdeAgentMode, i18n: &I18n) -> String {
    match mode {
        IdeAgentMode::Ask => i18n.t("settings_view.ide.agent_mode_ask"),
        IdeAgentMode::Enabled => i18n.t("settings_view.ide.agent_mode_enabled"),
        IdeAgentMode::Disabled => i18n.t("settings_view.ide.agent_mode_disabled"),
    }
}

pub fn font_family_label(family: FontFamily, i18n: &I18n) -> String {
    match family {
        FontFamily::Jetbrains => "JetBrains Mono NF (Subset)".to_string(),
        FontFamily::Meslo => "MesloLGM NF".to_string(),
        FontFamily::Maple => "Maple Mono NF CN (Subset)".to_string(),
        FontFamily::Cascadia => "Cascadia Code".to_string(),
        FontFamily::Consolas => "Consolas".to_string(),
        FontFamily::Menlo => "Menlo".to_string(),
        FontFamily::Custom => i18n.t("settings_view.terminal.font_custom"),
    }
}

pub fn font_family_display_label(
    family: FontFamily,
    custom_font_family: &str,
    i18n: &I18n,
) -> String {
    if family == FontFamily::Custom {
        let trimmed = custom_font_family.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    font_family_label(family, i18n)
}

pub fn terminal_cjk_font_label(family: &str, i18n: &I18n) -> String {
    let family = family.trim();
    if family.is_empty() {
        i18n.t("settings_view.terminal.cjk_font_auto")
    } else if family == oxideterm_settings::MAPLE_MONO_SUBSET_FAMILY {
        "Maple Mono NF CN (Subset)".to_string()
    } else {
        family.to_string()
    }
}

pub fn density_label(density: UiDensity, i18n: &I18n) -> String {
    match density {
        UiDensity::Compact => i18n.t("settings_view.appearance.density_compact"),
        UiDensity::Comfortable => i18n.t("settings_view.appearance.density_comfortable"),
        UiDensity::Spacious => i18n.t("settings_view.appearance.density_spacious"),
    }
}

pub fn animation_label(speed: AnimationSpeed, i18n: &I18n) -> String {
    match speed {
        AnimationSpeed::Off => i18n.t("settings_view.appearance.animation_off"),
        AnimationSpeed::Reduced => i18n.t("settings_view.appearance.animation_reduced"),
        AnimationSpeed::Normal => i18n.t("settings_view.appearance.animation_normal"),
        AnimationSpeed::Fast => i18n.t("settings_view.appearance.animation_fast"),
    }
}

pub fn frosted_glass_mode_from_native(mode: NativeVibrancyMode) -> FrostedGlassMode {
    match mode {
        NativeVibrancyMode::Off => FrostedGlassMode::Off,
        NativeVibrancyMode::System => FrostedGlassMode::System,
        NativeVibrancyMode::Mica => FrostedGlassMode::Mica,
        NativeVibrancyMode::Acrylic => FrostedGlassMode::Acrylic,
    }
}

pub fn frosted_glass_label(mode: FrostedGlassMode, i18n: &I18n) -> String {
    match mode {
        FrostedGlassMode::Off => i18n.t("settings_view.appearance.frosted_glass_off"),
        FrostedGlassMode::Css | FrostedGlassMode::Native | FrostedGlassMode::System => {
            // Legacy "css" and "native" settings now resolve to the native
            // glass label so the obsolete WebView-era blur mode never
            // resurfaces in GPUI.
            i18n.t("settings_view.appearance.frosted_glass_native")
        }
        FrostedGlassMode::Mica => "Mica".to_string(),
        FrostedGlassMode::Acrylic => "Acrylic".to_string(),
    }
}

pub fn render_profile_options() -> &'static [RenderProfile] {
    &[
        RenderProfile::Auto,
        RenderProfile::Quality,
        RenderProfile::LowPower,
        RenderProfile::Compatibility,
    ]
}

pub fn render_profile_label(profile: RenderProfile, i18n: &I18n) -> String {
    match profile {
        RenderProfile::Auto => i18n.t("settings_view.appearance.render_profile_auto"),
        RenderProfile::Quality => i18n.t("settings_view.appearance.render_profile_quality"),
        RenderProfile::LowPower => i18n.t("settings_view.appearance.render_profile_low_power"),
        RenderProfile::Compatibility => {
            i18n.t("settings_view.appearance.render_profile_compatibility")
        }
    }
}

pub fn gpu_backend_options() -> &'static [GpuBackendPreference] {
    &[
        GpuBackendPreference::Auto,
        GpuBackendPreference::Vulkan,
        GpuBackendPreference::OpenGl,
        GpuBackendPreference::Software,
    ]
}

pub fn gpu_backend_label(backend: GpuBackendPreference, i18n: &I18n) -> String {
    match backend {
        GpuBackendPreference::Auto => i18n.t("settings_view.appearance.gpu_backend_auto"),
        GpuBackendPreference::Vulkan => i18n.t("settings_view.appearance.gpu_backend_vulkan"),
        GpuBackendPreference::OpenGl => i18n.t("settings_view.appearance.gpu_backend_opengl"),
        GpuBackendPreference::Software => i18n.t("settings_view.appearance.gpu_backend_software"),
    }
}

pub fn display_protocol_options() -> &'static [DisplayProtocolPreference] {
    &[
        DisplayProtocolPreference::Auto,
        DisplayProtocolPreference::Wayland,
        DisplayProtocolPreference::X11,
    ]
}

pub fn display_protocol_label(protocol: DisplayProtocolPreference, i18n: &I18n) -> String {
    match protocol {
        DisplayProtocolPreference::Auto => i18n.t("settings_view.appearance.display_protocol_auto"),
        DisplayProtocolPreference::Wayland => {
            i18n.t("settings_view.appearance.display_protocol_wayland")
        }
        DisplayProtocolPreference::X11 => i18n.t("settings_view.appearance.display_protocol_x11"),
    }
}

pub fn ai_thinking_label(style: AiThinkingStyle) -> String {
    format!("{style:?}")
}
