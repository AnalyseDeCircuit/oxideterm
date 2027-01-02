// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Pure settings page identity types.
//!
//! These enums describe settings navigation, editable fields, selects, and
//! sliders without depending on GPUI. View crates can map them to anchors and
//! controls, while app code can use the same model keys for focus and drafts.

const PLUGIN_MANAGER_INPUT_ANCHOR_BASE: u64 = 28_000;
const PLUGIN_SETTING_INPUT_ANCHOR_BASE: u64 = 29_000;
const SETTINGS_SEARCH_INPUT_ANCHOR_KEY: u64 = 34_000;
const DEFAULT_SETTINGS_TEXTAREA_LINE_HEIGHT: f32 = 20.0;

/// Describes the installed CLI companion relative to the bundled executable.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct CliCompanionStatus {
    pub bundled: bool,
    pub installed: bool,
    pub install_path: Option<String>,
    pub legacy_installed: bool,
    pub legacy_install_path: Option<String>,
    pub bundle_path: Option<String>,
    pub app_version: String,
    pub matches_bundled: Option<bool>,
    pub needs_reinstall: bool,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum SettingsTab {
    General,
    Terminal,
    Appearance,
    Themes,
    Connections,
    Discovery,
    Privilege,
    Network,
    Sftp,
    Ide,
    Ai,
    Keybindings,
    Help,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConnectionsSettingsPage {
    General,
    KeysAndTrust,
    Import,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TerminalSettingsPage {
    Display,
    Input,
    Local,
    Highlight,
    Transfer,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AiSettingsPage {
    General,
    Providers,
    Context,
    Tools,
    Mcp,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SettingsKeybindingScopeFilter {
    All,
    Global,
    Terminal,
    Split,
    Palette,
    Editor,
    Sftp,
    Files,
    Preview,
    RemoteDesktop,
    Plugins,
    AiPanel,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SettingsSelect {
    PluginMarketplaceSort,
    Language,
    #[cfg(not(target_family = "wasm"))]
    StartupWorkspaceRestore,
    UpdateChannel,
    UpdateSource,
    DiagnosticsLogLevel,
    UpdateProxyMode,
    UpdateProxyProtocol,
    AppearanceTheme,
    AppearanceTerminalTheme,
    AppearanceThemeLight,
    AppearanceThemeDark,
    AppearanceTerminalThemeLight,
    AppearanceTerminalThemeDark,
    AppearanceDensity,
    AppearanceUiFont,
    AppearanceAnimation,
    AppearanceRenderProfile,
    AppearanceGpuBackend,
    AppearanceDisplayProtocol,
    AppearanceFrostedGlass,
    AppearanceBackgroundFit,
    CustomThemeDuplicate,
    IdeFontFamily,
    IdeCjkFontFamily,
    TerminalFontFamily,
    TerminalCjkFontFamily,
    TerminalEncoding,
    TerminalUnicodeWidth,
    SshLatencyInterval,
    TerminalBackspaceSequence,
    TerminalDeleteSequence,
    TerminalMousePriority,
    TerminalRightClickAction,
    TerminalSessionLogFileMode,
    TerminalSessionLogSizeLimitPolicy,
    TerminalCursorStyle,
    TerminalBellStyle,
    RemoteShellIntegrationMode,
    TerminalDropFallback,
    XmodemBlockSize,
    KermitMode,
    KermitConflict,
    TerminalTriggerMatchMode,
    TerminalTriggerAction,
    TerminalTriggerClickAction,
    TerminalTriggerProcessMode,
    TerminalTriggerQuickCommand,
    TerminalTriggerTiming,
    TerminalTriggerScope,
    IdeAgentMode,
    LocalShell,
    LocalShellSemanticScheme(usize),
    LocalPrivilegePromptType,
    LocalPrivilegeResponseMode,
    LocalPrivilegeTotpCredential,
    LoginKeySource,
    LoginManagedKey,
    ConnectionIdleTimeout,
    ClosedSessionRetention,
    DesktopVideoDecode,
    MonitorSamplingInterval,
    GpuSamplingInterval,
    ProcessesSamplingInterval,
    ContainerSamplingInterval,
    ServicesSamplingInterval,
    LogsSamplingInterval,
    PortsSamplingInterval,
    FilesystemsSamplingInterval,
    ReconnectMaxAttempts,
    ReconnectBaseDelay,
    ReconnectMaxDelay,
    NetworkApplicationProxyMode,
    NetworkProxyProtocol,
    NetworkProxyAuth,
    AiProviderTemplate,
    AiProviderProxy(usize),
    AiEmbeddingProvider,
    AiWebSearchProvider,
    AiSubagentModel,
    KnowledgeCollectionScope,
    KnowledgeDocumentFormat,
    AiMcpTransport,
    AiMcpAuthMode,
    SftpPresentation,
    SftpProtocol,
    SftpDefaultEditor,
    SftpExternalEditConflict,
    SftpConcurrent,
    SftpDirectoryParallelism,
    SftpConflict,
    TerminalSemanticScheme,
    SemanticSchemeRuleClass(usize),
    SemanticSchemeRuleContext(usize),
    HighlightRuleSet,
    HighlightPreset,
    HighlightRenderMode(usize),
    HighlightMatchScope(usize),
    DiscoveryProvider,
    DiscoveryChoice(usize),
    ConnectionImportSource,
    ConnectionImportDuplicateStrategy,
}

impl SettingsSelect {
    pub fn theme_target(self) -> Option<crate::ThemeTarget> {
        match self {
            Self::AppearanceTheme | Self::AppearanceThemeLight | Self::AppearanceThemeDark => {
                Some(crate::ThemeTarget::Application)
            }
            Self::AppearanceTerminalTheme
            | Self::AppearanceTerminalThemeLight
            | Self::AppearanceTerminalThemeDark => Some(crate::ThemeTarget::Terminal),
            _ => None,
        }
    }

    pub fn theme_system_dark(self) -> Option<bool> {
        match self {
            Self::AppearanceThemeLight | Self::AppearanceTerminalThemeLight => Some(false),
            Self::AppearanceThemeDark | Self::AppearanceTerminalThemeDark => Some(true),
            _ => None,
        }
    }

    pub fn selected_theme_id(
        self,
        settings: &oxideterm_settings::PersistedSettings,
    ) -> Option<&str> {
        let target = self.theme_target()?;
        Some(match self.theme_system_dark() {
            Some(true) => &target.system_themes(settings).dark,
            Some(false) => &target.system_themes(settings).light,
            None => target.selected_id(settings),
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum SettingsInput {
    SettingsSearch,
    TerminalCustomFontFamily,
    TerminalCjkFontFamily,
    TerminalFontSize,
    TerminalFontWeight,
    TerminalScrollback,
    CommandHistoryRetention,
    TerminalCharacterSpacing,
    TerminalLineHeight,
    TerminalPaddingHorizontal,
    TerminalPaddingVertical,
    TerminalCursorTrailColor,
    TerminalCursorTrailOpacity,
    TerminalCursorTrailFastDecayMs,
    TerminalCursorTrailSlowDecayMs,
    TerminalCursorTrailStartThreshold,
    IdeFontWeight,
    IdeCustomFontFamily,
    IdeCjkFontFamily,
    IdeFontSize,
    IdeLineHeight,
    AppearanceUiFont,
    BackgroundMaxWidth,
    BackgroundMaxHeight,
    BackgroundMaxFps,
    BackgroundEffectMaxFps,
    BackgroundEffectColor(usize),
    LocalDefaultCwd,
    LocalShellPath(usize),
    LocalOhMyPoshTheme,
    LocalPrivilegeLabel,
    LocalPrivilegeUsernameHint,
    LocalPrivilegeSecret,
    LoginName,
    LoginKey,
    LoginCertificate,
    LoginAgentEndpoint,
    LoginSecret,
    TotpName,
    TotpSecret,
    TotpPattern,
    TotpPeriod,
    LocalPrivilegePromptPatterns,
    LocalPrivilegeHostPatterns,
    LocalPrivilegeSecondFactorPatterns,
    LocalPrivilegeSecondFactorUserHint,
    ConnectionDefaultUsername,
    ConnectionDefaultPort,
    ConnectionImportTargetGroup,
    ConnectionImportMasterPassword,
    ConnectionImportAiText,
    ConnectionImportAiDocUrl,
    ConnectionImportAiDocText,
    KnownHostsSearch,
    NetworkProxyHost,
    NetworkProxyPort,
    NetworkProxyNoProxy,
    NetworkProxyUsername,
    NetworkProxyPassword,
    NetworkProxyTestHost,
    NetworkProxyTestPort,
    PublicMcpPort,
    PublicMcpNewName,
    PublicMcpEditName,
    UpdateProxyHost,
    UpdateProxyPort,
    UpdateProxyNoProxy,
    SftpSpeedLimitKbps,
    SftpPreviewMaxSizeMb,
    LocalPreviewMaxSizeMb,
    SftpEditorName,
    SftpEditorExecutable,
    SftpEditorArgs,
    SftpEditorExtensions,
    InBandTransferMaxChunkBytes,
    InBandTransferMaxFileCount,
    InBandTransferMaxTotalBytes,
    TerminalSessionLogRetentionDays,
    TerminalSessionLogMaxFileSizeMib,
    TerminalSessionLogDirectory,
    TerminalSessionLogDirectoryTemplate,
    TerminalSessionLogFileNameTemplate,
    TerminalSessionLogContentTemplate,
    TerminalCommandBarFocusHandoff,
    TerminalCommandSpecsJson,
    TerminalTriggerName,
    TerminalTriggerDescription,
    TerminalTriggerPattern,
    TerminalTriggerPreviousPattern,
    TerminalTriggerPreviousLines,
    TerminalTriggerBinding(usize),
    TerminalTriggerActionValue,
    TerminalTriggerMenuLabel,
    TerminalTriggerTooltipText,
    TerminalTriggerExecutable,
    TerminalTriggerArguments,
    TerminalTriggerWorkingDirectory,
    TerminalTriggerDelayMs,
    TerminalTriggerCooldownMs,
    TerminalTriggerConnectionSearch,
    KeybindingSearch,
    SkillSearch,
    AiContextWindowSearch,
    CustomThemeName,
    CustomThemeTerminalColor(usize),
    CustomThemeUiColor(usize),
    SemanticSchemeName,
    SemanticSchemeRulePattern(usize),
    SemanticSchemeRuleCapture(usize),
    SemanticSchemeColor(usize),
    HighlightRuleSetName,
    HighlightLabel(usize),
    HighlightPattern(usize),
    HighlightForeground(usize),
    HighlightBackground(usize),
    AiProviderName(usize),
    AiProviderBaseUrl(usize),
    AiProviderNewModel(usize),
    AiProviderNewHeaderKey(usize),
    AiProviderNewHeaderValue(usize),
    AiProxyHost(usize),
    AiProxyPort(usize),
    AiProxyUsername(usize),
    AiProxyNoProxy(usize),
    AiProxyPassword(usize),
    AiProviderApiKey(usize),
    AiAcpAgentDisplayName(usize),
    AiAcpAgentCommand(usize),
    AiAcpAgentCwd(usize),
    AiAcpAgentArgs(usize),
    AiAcpAgentEnv(usize),
    AiSystemPrompt,
    AiMemoryContent,
    AiToolUseMaxRounds,
    AiToolUseMaxCallsPerRound,
    AiModelContextWindow(usize, usize),
    AiEmbeddingModel,
    AiMcpName,
    AiMcpCommand,
    AiMcpArgs,
    AiMcpUrl,
    AiMcpAuthHeaderName,
    AiMcpAuthToken,
    AiMcpRequestTimeoutSecs,
    AiMcpEnvKey(usize),
    AiMcpEnvValue(usize),
    AiMcpHeaderKey(usize),
    AiMcpHeaderValue(usize),
    KnowledgeCollectionName,
    KnowledgeDocumentTitle,
    CloudSyncEndpoint,
    CloudSyncNamespace,
    CloudSyncS3Bucket,
    CloudSyncS3Region,
    CloudSyncGitRepository,
    CloudSyncGitBranch,
    CloudSyncGithubOauthClientId,
    CloudSyncMicrosoftOauthClientId,
    CloudSyncGoogleOauthClientId,
    CloudSyncToken,
    CloudSyncGitToken,
    CloudSyncBasicUsername,
    CloudSyncBasicPassword,
    CloudSyncAccessKeyId,
    CloudSyncSecretAccessKey,
    CloudSyncSessionToken,
    CloudSyncSyncPassword,
    CloudSyncAutoUploadInterval,
    PortableCurrentPassword,
    PortableNewPassword,
    PortableConfirmPassword,
    VaultCurrentPassword,
    VaultNewPassword,
    VaultConfirmPassword,
    AppLockCurrentPassword,
    AppLockNewPassword,
    AppLockConfirmPassword,
    NativePluginInstallUrl,
    NativePluginInstallChecksum,
    NativePluginRegistryUrl,
    NativePluginMarketplaceSearch,
    NativePluginInstalledPageSize,
    NativePluginMarketplacePageSize,
    NativePluginInstalledPageJump,
    NativePluginMarketplacePageJump,
    ManagedKeyFilePath,
    ManagedKeyFileName,
    ManagedKeyFilePassphrase,
    ManagedKeyPasteName,
    ManagedKeyPastePrivateKey,
    ManagedKeyPastePassphrase,
    ManagedKeyRenameName,
    ManagedKeyGenerateName,
    ManagedKeyGenerateComment,
    ManagedKeyGeneratePassphrase,
    DiscoveryField(usize),
    DiscoverySecret(usize),
    DiscoveryMultiline(usize),
    PluginSetting(usize),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SettingsSlider {
    TerminalFontSize,
    AppearanceUiFontSize,
    AiFontSize,
    AppearanceBorderRadius,
    OnboardingBorderRadius,
    AppearanceWindowOpacity,
    AppearanceFrostedGlassOpacity,
    AppearanceFrostedGlassBlurStrength,
    AppearanceBackgroundOpacity,
    AppearanceBackgroundBlur,
    BackgroundSurfaceOpacity,
    BackgroundReadability,
    BackgroundEffectStrength,
    BackgroundEffectSheen,
    BackgroundEffectSpeed,
    BackgroundEffectSize,
    BackgroundEffectBrightness,
    BackgroundEffectRoughness,
    BackgroundEffectDirection,
    BackgroundParticleCount,
    BackgroundCameraAmount,
    BackgroundCameraSpeed,
}

impl ConnectionsSettingsPage {
    pub fn all() -> &'static [Self] {
        &[Self::General, Self::KeysAndTrust, Self::Import]
    }

    pub fn label_key(self) -> &'static str {
        match self {
            Self::General => "settings_view.connections.page_general",
            Self::KeysAndTrust => "settings_view.connections.page_keys_trust",
            Self::Import => "settings_view.connections.page_import",
        }
    }
}

impl TerminalSettingsPage {
    pub fn all() -> &'static [Self] {
        &[
            Self::Display,
            Self::Input,
            Self::Local,
            Self::Highlight,
            Self::Transfer,
        ]
    }

    pub fn label_key(self) -> &'static str {
        match self {
            Self::Display => "settings_view.terminal.page_display",
            Self::Input => "settings_view.terminal.page_input",
            Self::Local => "settings_view.terminal.page_local",
            Self::Highlight => "settings_view.terminal.page_highlight",
            Self::Transfer => "settings_view.terminal.page_transfer",
        }
    }
}

impl AiSettingsPage {
    pub fn all() -> &'static [Self] {
        &[
            Self::General,
            Self::Providers,
            Self::Context,
            Self::Tools,
            Self::Mcp,
        ]
    }

    pub fn label_key(self) -> &'static str {
        match self {
            Self::General => "settings_view.ai.page_general",
            Self::Providers => "settings_view.ai.page_providers",
            Self::Context => "settings_view.ai.page_context",
            Self::Tools => "settings_view.ai.page_tools",
            Self::Mcp => "settings_view.ai.page_mcp",
        }
    }
}

impl SettingsKeybindingScopeFilter {
    pub fn all() -> &'static [Self] {
        &[
            Self::All,
            Self::Global,
            Self::Terminal,
            Self::Split,
            Self::Palette,
            Self::Editor,
            Self::Sftp,
            Self::Files,
            Self::Preview,
            Self::RemoteDesktop,
            Self::Plugins,
            Self::AiPanel,
        ]
    }

    pub fn label_key(self) -> &'static str {
        match self {
            Self::All => "settings_view.keybindings.scope_all",
            Self::Global => "settings_view.keybindings.scope_global",
            Self::Terminal => "settings_view.keybindings.scope_terminal",
            Self::Split => "settings_view.keybindings.scope_split",
            Self::Palette => "settings_view.keybindings.scope_palette",
            Self::Editor => "settings_view.keybindings.scope_editor",
            Self::Sftp => "settings_view.keybindings.scope_sftp",
            Self::Files => "settings_view.keybindings.scope_files",
            Self::Preview => "settings_view.keybindings.scope_preview",
            Self::RemoteDesktop => "settings_view.keybindings.scope_remote_desktop",
            Self::Plugins => "settings_view.keybindings.scope_plugins",
            Self::AiPanel => "settings_view.keybindings.scope_ai_panel",
        }
    }
}

impl SettingsTab {
    pub fn all() -> &'static [Self] {
        &[
            Self::General,
            Self::Appearance,
            Self::Themes,
            Self::Terminal,
            Self::Ide,
            Self::Keybindings,
            Self::Connections,
            Self::Discovery,
            Self::Sftp,
            Self::Privilege,
            Self::Network,
            Self::Ai,
            Self::Help,
        ]
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::General => "general",
            Self::Terminal => "terminal",
            Self::Appearance => "appearance",
            Self::Themes => "themes",
            Self::Connections => "connections",
            Self::Discovery => "discovery",
            Self::Privilege => "privilege",
            Self::Network => "network",
            Self::Sftp => "sftp",
            Self::Ide => "ide",
            Self::Ai => "ai",
            Self::Keybindings => "keybindings",
            Self::Help => "help",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        match id {
            // Preserve persisted custom sidebar layouts saved before Portable
            // was merged into General and Knowledge into AI.
            "portable" => Some(Self::General),
            "knowledge" => Some(Self::Ai),
            _ => Self::all().iter().copied().find(|tab| tab.id() == id),
        }
    }

    pub fn groups() -> &'static [&'static [Self]] {
        // Group settings by domain and task frequency: application basics,
        // workspace & terminal, remote access & network, AI & knowledge, support.
        &[
            &[Self::General, Self::Appearance, Self::Themes],
            &[Self::Terminal, Self::Ide, Self::Keybindings],
            &[
                Self::Connections,
                Self::Discovery,
                Self::Sftp,
                Self::Privilege,
                Self::Network,
            ],
            &[Self::Ai],
            &[Self::Help],
        ]
    }

    pub fn label_key(self) -> &'static str {
        match self {
            Self::General => "settings.general.title",
            Self::Terminal => "settings.terminal.title",
            Self::Appearance => "settings_view.tabs.appearance",
            Self::Themes => "settings_view.tabs.themes",
            Self::Connections => "settings_view.connections.keys_and_connections_title",
            Self::Discovery => "settings_view.discovery.title",
            Self::Privilege => "settings_view.tabs.privilege",
            Self::Network => "settings_view.tabs.network",
            Self::Sftp => "settings_view.tabs.sftp",
            Self::Ide => "settings_view.tabs.ide",
            Self::Ai => "settings_view.tabs.ai",
            Self::Keybindings => "settings_view.tabs.keybindings",
            Self::Help => "settings_view.tabs.help",
        }
    }

    pub fn title_key(self) -> &'static str {
        match self {
            Self::General => "settings_view.general.title",
            Self::Terminal => "settings_view.terminal.title",
            Self::Appearance => "settings_view.appearance.title",
            Self::Themes => "settings_view.themes.title",
            Self::Connections => "settings_view.connections.keys_and_connections_title",
            Self::Discovery => "settings_view.discovery.title",
            Self::Privilege => "settings_view.credentials.title",
            Self::Network => "settings_view.network.title",
            Self::Sftp => "settings_view.sftp.title",
            Self::Ide => "settings_view.ide.title",
            Self::Ai => "settings_view.ai.title",
            Self::Keybindings => "settings_view.keybindings.title",
            Self::Help => "settings_view.help.title",
        }
    }

    pub fn description_key(self) -> &'static str {
        match self {
            Self::General => "settings_view.general.description",
            Self::Terminal => "settings_view.terminal.description",
            Self::Appearance => "settings_view.appearance.description",
            Self::Themes => "settings_view.themes.description",
            Self::Connections => "settings_view.connections.keys_and_connections_description",
            Self::Discovery => "settings_view.discovery.description",
            Self::Privilege => "settings_view.credentials.description",
            Self::Network => "settings_view.network.description",
            Self::Sftp => "settings_view.sftp.description",
            Self::Ide => "settings_view.ide.description",
            Self::Ai => "settings_view.ai.description",
            Self::Keybindings => "settings_view.keybindings.description",
            Self::Help => "settings_view.help.description",
        }
    }

    pub fn icon(self) -> SettingsTabIcon {
        match self {
            Self::General => SettingsTabIcon::SlidersHorizontal,
            Self::Appearance => SettingsTabIcon::Monitor,
            Self::Themes => SettingsTabIcon::WandSparkles,
            Self::Sftp => SettingsTabIcon::HardDrive,
            Self::Terminal => SettingsTabIcon::Terminal,
            Self::Connections => SettingsTabIcon::Shield,
            Self::Privilege => SettingsTabIcon::Key,
            Self::Discovery => SettingsTabIcon::Radio,
            Self::Network => SettingsTabIcon::Network,
            Self::Ide => SettingsTabIcon::Code2,
            Self::Ai => SettingsTabIcon::Sparkles,
            Self::Keybindings => SettingsTabIcon::Keyboard,
            Self::Help => SettingsTabIcon::HelpCircle,
        }
    }
}

impl SettingsInput {
    pub fn is_background(self) -> bool {
        matches!(
            self,
            Self::BackgroundMaxWidth
                | Self::BackgroundMaxHeight
                | Self::BackgroundMaxFps
                | Self::BackgroundEffectMaxFps
                | Self::BackgroundEffectColor(_)
        )
    }
    pub fn accepts_newline(self) -> bool {
        // Keep multiline behavior beside the input identity so IME handling and
        // render controls cannot drift when new settings fields are added.
        matches!(
            self,
            Self::DiscoveryMultiline(_)
                | Self::TerminalCommandBarFocusHandoff
                | Self::TerminalCommandSpecsJson
                | Self::TerminalTriggerArguments
                | Self::TerminalTriggerTooltipText
                | Self::AiSystemPrompt
                | Self::AiMemoryContent
                | Self::AiAcpAgentArgs(_)
                | Self::AiAcpAgentEnv(_)
                | Self::AiMcpArgs
                | Self::LocalPrivilegePromptPatterns
                | Self::LocalPrivilegeHostPatterns
                | Self::LocalPrivilegeSecondFactorPatterns
                | Self::ManagedKeyPastePrivateKey
                | Self::ConnectionImportAiText
                | Self::ConnectionImportAiDocText
        )
    }

    pub fn textarea_line_height(self) -> f32 {
        // These values describe settings text areas in logical pixels; GPUI
        // converts them to concrete units at the view boundary.
        match self {
            Self::TerminalCommandBarFocusHandoff | Self::TerminalCommandSpecsJson => 20.0,
            Self::TerminalTriggerArguments => 20.0,
            Self::AiSystemPrompt | Self::AiMemoryContent => 22.0,
            Self::AiAcpAgentArgs(_)
            | Self::AiAcpAgentEnv(_)
            | Self::AiMcpArgs
            | Self::LocalPrivilegePromptPatterns
            | Self::LocalPrivilegeHostPatterns
            | Self::LocalPrivilegeSecondFactorPatterns
            | Self::ManagedKeyPastePrivateKey
            | Self::ConnectionImportAiText
            | Self::ConnectionImportAiDocText => 20.0,
            _ => DEFAULT_SETTINGS_TEXTAREA_LINE_HEIGHT,
        }
    }

    pub fn anchor_key(self) -> u64 {
        match self {
            Self::SettingsSearch => SETTINGS_SEARCH_INPUT_ANCHOR_KEY,
            Self::TerminalCustomFontFamily => 19,
            Self::TerminalCjkFontFamily => 24,
            Self::TerminalFontSize => 1,
            Self::TerminalFontWeight => 21,
            Self::TerminalScrollback => 33_000,
            Self::CommandHistoryRetention => 33_010,
            Self::TerminalCharacterSpacing => 25,
            Self::TerminalLineHeight => 2,
            Self::TerminalPaddingHorizontal => 22,
            Self::TerminalPaddingVertical => 23,
            Self::TerminalCursorTrailColor => 36_000,
            Self::TerminalCursorTrailOpacity => 36_001,
            Self::TerminalCursorTrailFastDecayMs => 36_002,
            Self::TerminalCursorTrailSlowDecayMs => 36_003,
            Self::TerminalCursorTrailStartThreshold => 36_004,
            Self::IdeFontWeight => 34_010,
            Self::IdeCustomFontFamily => 34_011,
            Self::IdeCjkFontFamily => 34_012,
            Self::IdeFontSize => 3,
            Self::IdeLineHeight => 4,
            Self::AppearanceUiFont => 5,
            Self::BackgroundMaxWidth => 33_001,
            Self::BackgroundMaxHeight => 33_002,
            Self::BackgroundMaxFps => 33_003,
            Self::BackgroundEffectMaxFps => 33_006,
            Self::BackgroundEffectColor(index) => 33_004 + index as u64,
            Self::LocalDefaultCwd => 6,
            Self::LocalShellPath(index) => 35_000 + index as u64,
            Self::LocalOhMyPoshTheme => 8,
            Self::LocalPrivilegeLabel => 31_000,
            Self::LocalPrivilegeUsernameHint => 31_001,
            Self::LocalPrivilegeSecret => 31_002,
            Self::LoginName => 31_014,
            Self::LoginKey => 31_015,
            Self::LoginCertificate => 31_016,
            Self::LoginSecret => 31_017,
            Self::LoginAgentEndpoint => 31_018,
            Self::TotpName => 31_010,
            Self::TotpSecret => 31_011,
            Self::TotpPattern => 31_012,
            Self::TotpPeriod => 31_013,
            Self::LocalPrivilegePromptPatterns => 31_003,
            Self::LocalPrivilegeHostPatterns => 31_004,
            Self::LocalPrivilegeSecondFactorPatterns => 31_005,
            Self::LocalPrivilegeSecondFactorUserHint => 31_006,
            Self::ConnectionDefaultUsername => 9,
            Self::ConnectionDefaultPort => 10,
            Self::ConnectionImportTargetGroup => 20,
            Self::ConnectionImportMasterPassword => 31_021,
            Self::ConnectionImportAiText => 31_022,
            Self::ConnectionImportAiDocUrl => 31_023,
            Self::ConnectionImportAiDocText => 31_024,
            Self::KnownHostsSearch => 31_020,
            Self::NetworkProxyHost => 32_000,
            Self::NetworkProxyPort => 32_001,
            Self::NetworkProxyNoProxy => 32_002,
            Self::NetworkProxyUsername => 32_003,
            Self::NetworkProxyPassword => 32_004,
            Self::NetworkProxyTestHost => 32_005,
            Self::NetworkProxyTestPort => 32_006,
            Self::PublicMcpPort => 32_007,
            Self::PublicMcpNewName => 32_008,
            Self::PublicMcpEditName => 32_009,
            Self::UpdateProxyHost => 32_100,
            Self::UpdateProxyPort => 32_101,
            Self::UpdateProxyNoProxy => 32_102,
            Self::SftpSpeedLimitKbps => 12,
            Self::SftpPreviewMaxSizeMb => 33_304,
            Self::LocalPreviewMaxSizeMb => 33_305,
            Self::SftpEditorName => 33_300,
            Self::SftpEditorExecutable => 33_301,
            Self::SftpEditorArgs => 33_302,
            Self::SftpEditorExtensions => 33_303,
            Self::InBandTransferMaxChunkBytes => 13,
            Self::InBandTransferMaxFileCount => 14,
            Self::InBandTransferMaxTotalBytes => 15,
            Self::TerminalSessionLogRetentionDays => 33_200,
            Self::TerminalSessionLogMaxFileSizeMib => 33_201,
            Self::TerminalSessionLogFileNameTemplate => 33_202,
            Self::TerminalSessionLogContentTemplate => 33_203,
            Self::TerminalSessionLogDirectory => 33_204,
            Self::TerminalSessionLogDirectoryTemplate => 33_205,
            Self::TerminalCommandBarFocusHandoff => 16,
            Self::TerminalCommandSpecsJson => 17,
            Self::TerminalTriggerName => 33_100,
            Self::TerminalTriggerDescription => 33_101,
            Self::TerminalTriggerPattern => 33_102,
            Self::TerminalTriggerPreviousPattern => 33_112,
            Self::TerminalTriggerPreviousLines => 33_113,
            Self::TerminalTriggerBinding(index) => 33_114 + index as u64,
            Self::TerminalTriggerActionValue => 33_103,
            Self::TerminalTriggerMenuLabel => 33_110,
            Self::TerminalTriggerTooltipText => 33_111,
            Self::TerminalTriggerExecutable => 33_104,
            Self::TerminalTriggerArguments => 33_105,
            Self::TerminalTriggerWorkingDirectory => 33_106,
            Self::TerminalTriggerDelayMs => 33_107,
            Self::TerminalTriggerCooldownMs => 33_108,
            Self::TerminalTriggerConnectionSearch => 33_109,
            Self::KeybindingSearch => 18,
            Self::SkillSearch => 22_004,
            Self::AiContextWindowSearch => 22_005,
            Self::CustomThemeName => 10_000,
            Self::CustomThemeTerminalColor(index) => 10_100 + index as u64,
            Self::CustomThemeUiColor(index) => 10_200 + index as u64,
            Self::SemanticSchemeName => 10_300,
            Self::SemanticSchemeRulePattern(index) => 10_400 + index as u64,
            Self::SemanticSchemeRuleCapture(index) => 10_500 + index as u64,
            Self::SemanticSchemeColor(index) => 10_600 + index as u64,
            Self::HighlightRuleSetName => 10_700,
            Self::HighlightLabel(index) => 100 + index as u64 * 4,
            Self::HighlightPattern(index) => 101 + index as u64 * 4,
            Self::HighlightForeground(index) => 102 + index as u64 * 4,
            Self::HighlightBackground(index) => 103 + index as u64 * 4,
            Self::AiProviderName(index) => 20_000 + index as u64 * 4,
            Self::AiProviderBaseUrl(index) => 20_001 + index as u64 * 4,
            Self::AiProviderNewModel(index) => 20_002 + index as u64 * 4,
            Self::AiProviderNewHeaderKey(index) => (2 << 48) + index as u64 * 2,
            Self::AiProviderNewHeaderValue(index) => (2 << 48) + index as u64 * 2 + 1,
            Self::AiProxyHost(index) => 1_100_000 + index as u64 * 5,
            Self::AiProxyPort(index) => 1_100_001 + index as u64 * 5,
            Self::AiProxyUsername(index) => 1_100_002 + index as u64 * 5,
            Self::AiProxyNoProxy(index) => 1_100_003 + index as u64 * 5,
            Self::AiProxyPassword(index) => 1_100_004 + index as u64 * 5,
            Self::AiProviderApiKey(index) => 20_003 + index as u64 * 4,
            Self::AiAcpAgentDisplayName(index) => 21_500 + index as u64 * 6,
            Self::AiAcpAgentCommand(index) => 21_501 + index as u64 * 6,
            Self::AiAcpAgentCwd(index) => 21_502 + index as u64 * 6,
            Self::AiAcpAgentArgs(index) => 21_503 + index as u64 * 6,
            Self::AiAcpAgentEnv(index) => 21_504 + index as u64 * 6,
            Self::AiSystemPrompt => 22_000,
            Self::AiMemoryContent => 22_001,
            Self::AiToolUseMaxRounds => 22_002,
            Self::AiToolUseMaxCallsPerRound => 22_003,
            Self::AiModelContextWindow(provider_index, model_index) => {
                23_000 + provider_index as u64 * 1_000 + model_index as u64
            }
            Self::AiEmbeddingModel => 24_001,
            Self::AiMcpName => 25_000,
            Self::AiMcpCommand => 25_001,
            Self::AiMcpArgs => 25_002,
            Self::AiMcpUrl => 25_003,
            Self::AiMcpAuthHeaderName => 25_004,
            Self::AiMcpAuthToken => 25_005,
            Self::AiMcpRequestTimeoutSecs => 25_006,
            Self::AiMcpEnvKey(index) => 25_100 + index as u64 * 2,
            Self::AiMcpEnvValue(index) => 25_101 + index as u64 * 2,
            Self::AiMcpHeaderKey(index) => 25_300 + index as u64 * 2,
            Self::AiMcpHeaderValue(index) => 25_301 + index as u64 * 2,
            Self::KnowledgeCollectionName => 26_000,
            Self::KnowledgeDocumentTitle => 26_001,
            Self::CloudSyncEndpoint => 27_000,
            Self::CloudSyncNamespace => 27_001,
            Self::CloudSyncS3Bucket => 27_002,
            Self::CloudSyncS3Region => 27_003,
            Self::CloudSyncGitRepository => 27_004,
            Self::CloudSyncGitBranch => 27_005,
            Self::CloudSyncGithubOauthClientId => 27_006,
            Self::CloudSyncMicrosoftOauthClientId => 27_016,
            Self::CloudSyncGoogleOauthClientId => 27_017,
            Self::CloudSyncToken => 27_007,
            Self::CloudSyncGitToken => 27_008,
            Self::CloudSyncBasicUsername => 27_009,
            Self::CloudSyncBasicPassword => 27_010,
            Self::CloudSyncAccessKeyId => 27_011,
            Self::CloudSyncSecretAccessKey => 27_012,
            Self::CloudSyncSessionToken => 27_013,
            Self::CloudSyncSyncPassword => 27_014,
            Self::CloudSyncAutoUploadInterval => 27_015,
            Self::PortableCurrentPassword => 28_000,
            Self::PortableNewPassword => 28_001,
            Self::PortableConfirmPassword => 28_002,
            Self::VaultCurrentPassword => 28_200,
            Self::VaultNewPassword => 28_201,
            Self::VaultConfirmPassword => 28_202,
            Self::AppLockCurrentPassword => 28_100,
            Self::AppLockNewPassword => 28_101,
            Self::AppLockConfirmPassword => 28_102,
            Self::NativePluginInstallUrl => PLUGIN_MANAGER_INPUT_ANCHOR_BASE,
            Self::NativePluginInstallChecksum => PLUGIN_MANAGER_INPUT_ANCHOR_BASE + 1,
            Self::NativePluginRegistryUrl => PLUGIN_MANAGER_INPUT_ANCHOR_BASE + 2,
            Self::NativePluginMarketplaceSearch => PLUGIN_MANAGER_INPUT_ANCHOR_BASE + 3,
            Self::NativePluginInstalledPageSize => PLUGIN_MANAGER_INPUT_ANCHOR_BASE + 4,
            Self::NativePluginMarketplacePageSize => PLUGIN_MANAGER_INPUT_ANCHOR_BASE + 5,
            Self::NativePluginInstalledPageJump => PLUGIN_MANAGER_INPUT_ANCHOR_BASE + 6,
            Self::NativePluginMarketplacePageJump => PLUGIN_MANAGER_INPUT_ANCHOR_BASE + 7,
            Self::ManagedKeyFilePath => 30_000,
            Self::ManagedKeyFileName => 30_001,
            Self::ManagedKeyFilePassphrase => 30_002,
            Self::ManagedKeyPasteName => 30_003,
            Self::ManagedKeyPastePrivateKey => 30_004,
            Self::ManagedKeyPastePassphrase => 30_005,
            Self::ManagedKeyRenameName => 30_006,
            Self::ManagedKeyGenerateName => 30_007,
            Self::ManagedKeyGenerateComment => 30_008,
            Self::ManagedKeyGeneratePassphrase => 30_009,
            Self::DiscoveryField(index)
            | Self::DiscoverySecret(index)
            | Self::DiscoveryMultiline(index) => (1 << 48) + index as u64,
            Self::PluginSetting(index) => PLUGIN_SETTING_INPUT_ANCHOR_BASE + index as u64,
        }
    }

    pub fn is_vault_password(self) -> bool {
        matches!(
            self,
            Self::VaultCurrentPassword | Self::VaultNewPassword | Self::VaultConfirmPassword
        )
    }

    pub fn is_secret(self) -> bool {
        matches!(
            self,
            Self::AiProxyPassword(_)
                | Self::AiProviderApiKey(_)
                | Self::AiProviderNewHeaderValue(_)
                | Self::DiscoverySecret(_)
                | Self::AiMcpAuthToken
                | Self::CloudSyncToken
                | Self::CloudSyncGitToken
                | Self::CloudSyncBasicUsername
                | Self::CloudSyncBasicPassword
                | Self::CloudSyncAccessKeyId
                | Self::CloudSyncSecretAccessKey
                | Self::CloudSyncSessionToken
                | Self::CloudSyncSyncPassword
                | Self::PortableCurrentPassword
                | Self::PortableNewPassword
                | Self::PortableConfirmPassword
                | Self::VaultCurrentPassword
                | Self::VaultNewPassword
                | Self::VaultConfirmPassword
                | Self::AppLockCurrentPassword
                | Self::AppLockNewPassword
                | Self::AppLockConfirmPassword
                | Self::LocalPrivilegeSecret
                | Self::LoginSecret
                | Self::TotpSecret
                | Self::ManagedKeyFilePassphrase
                | Self::ManagedKeyPastePrivateKey
                | Self::ManagedKeyPastePassphrase
                | Self::ManagedKeyGeneratePassphrase
                | Self::ConnectionImportMasterPassword
                | Self::NetworkProxyPassword
        )
    }

    pub fn is_ai_mcp(self) -> bool {
        matches!(
            self,
            Self::AiMcpName
                | Self::AiMcpCommand
                | Self::AiMcpArgs
                | Self::AiMcpUrl
                | Self::AiMcpAuthHeaderName
                | Self::AiMcpAuthToken
                | Self::AiMcpRequestTimeoutSecs
                | Self::AiMcpEnvKey(_)
                | Self::AiMcpEnvValue(_)
                | Self::AiMcpHeaderKey(_)
                | Self::AiMcpHeaderValue(_)
        )
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SettingsTabIcon {
    BookOpen,
    Code2,
    HardDrive,
    HelpCircle,
    Key,
    Keyboard,
    Monitor,
    Network,
    Radio,
    Shield,
    SlidersHorizontal,
    Sparkles,
    Square,
    Terminal,
    WandSparkles,
    WifiOff,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SettingsBackgroundTabIcon {
    Activity,
    ArrowLeftRight,
    Bell,
    Cloud,
    Code2,
    Folder,
    FolderInput,
    Gauge,
    ListTree,
    Monitor,
    Network,
    Puzzle,
    Rocket,
    Settings,
    Terminal,
}

pub fn background_tab_options() -> &'static [(&'static str, &'static str, SettingsBackgroundTabIcon)]
{
    // Keys correspond to tab content, not individual pane or session IDs.
    &[
        (
            "terminal",
            "settings_view.terminal.bg_tab_terminal",
            SettingsBackgroundTabIcon::Terminal,
        ),
        (
            "local_terminal",
            "settings_view.terminal.bg_tab_local",
            SettingsBackgroundTabIcon::Monitor,
        ),
        (
            "file_manager",
            "settings_view.terminal.bg_tab_files",
            SettingsBackgroundTabIcon::Folder,
        ),
        (
            "graphics",
            "settings_view.terminal.bg_tab_graphics",
            SettingsBackgroundTabIcon::Monitor,
        ),
        (
            "runtime",
            "settings_view.terminal.bg_tab_runtime",
            SettingsBackgroundTabIcon::Gauge,
        ),
        (
            "connection_monitor",
            "settings_view.terminal.bg_tab_monitor",
            SettingsBackgroundTabIcon::Activity,
        ),
        (
            "topology",
            "settings_view.terminal.bg_tab_topology",
            SettingsBackgroundTabIcon::Network,
        ),
        (
            "notification_center",
            "settings_view.terminal.bg_tab_notifications",
            SettingsBackgroundTabIcon::Bell,
        ),
        (
            "sftp",
            "settings_view.terminal.bg_tab_sftp",
            SettingsBackgroundTabIcon::FolderInput,
        ),
        (
            "ide",
            "settings_view.terminal.bg_tab_ide",
            SettingsBackgroundTabIcon::Code2,
        ),
        (
            "forwards",
            "settings_view.terminal.bg_tab_forwards",
            SettingsBackgroundTabIcon::ArrowLeftRight,
        ),
        (
            "session_manager",
            "settings_view.terminal.bg_tab_sessions",
            SettingsBackgroundTabIcon::ListTree,
        ),
        (
            "plugin_manager",
            "settings_view.terminal.bg_tab_plugins",
            SettingsBackgroundTabIcon::Puzzle,
        ),
        (
            "plugin",
            "settings_view.terminal.bg_tab_plugin",
            SettingsBackgroundTabIcon::Puzzle,
        ),
        (
            "cloud_sync",
            "settings_view.terminal.bg_tab_cloud_sync",
            SettingsBackgroundTabIcon::Cloud,
        ),
        (
            "remote_desktop",
            "settings_view.terminal.bg_tab_remote_desktop",
            SettingsBackgroundTabIcon::Monitor,
        ),
        (
            "settings",
            "settings_view.terminal.bg_tab_settings",
            SettingsBackgroundTabIcon::Settings,
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secret_inputs_are_categorized_in_the_model_layer() {
        assert!(SettingsInput::AiProviderApiKey(0).is_secret());
        assert!(SettingsInput::AiProviderNewHeaderValue(0).is_secret());
        assert!(!SettingsInput::AiProviderNewHeaderKey(0).is_secret());
        assert!(SettingsInput::CloudSyncSecretAccessKey.is_secret());
        assert!(SettingsInput::PortableCurrentPassword.is_secret());
        assert!(SettingsInput::PortableNewPassword.is_secret());
        assert!(SettingsInput::PortableConfirmPassword.is_secret());
        assert!(SettingsInput::AppLockCurrentPassword.is_secret());
        assert!(SettingsInput::AppLockNewPassword.is_secret());
        assert!(SettingsInput::AppLockConfirmPassword.is_secret());
        assert!(SettingsInput::LocalPrivilegeSecret.is_secret());
        assert!(!SettingsInput::TerminalFontSize.is_secret());
    }
}
