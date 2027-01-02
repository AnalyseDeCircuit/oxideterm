// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! GPUI adapters for pure settings model types.
//!
//! The page model enums live in `oxideterm-settings-model`; this module keeps
//! only view-layer mapping to GPUI anchors.

use oxideterm_gpui_ui::select::SelectAnchorId;
pub use oxideterm_settings_model::{
    ConnectionsSettingsPage, SettingsBackgroundTabIcon, SettingsInput,
    SettingsKeybindingScopeFilter, SettingsSelect, SettingsSlider, SettingsTab, SettingsTabIcon,
    TerminalSettingsPage,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ActiveSurface {
    Terminal,
    Settings,
}

pub fn settings_tab_from_ai_section(section: &str) -> Option<SettingsTab> {
    match section {
        "general" | "portable" => Some(SettingsTab::General),
        "terminal" => Some(SettingsTab::Terminal),
        "appearance" => Some(SettingsTab::Appearance),
        "themes" | "theme" => Some(SettingsTab::Themes),
        "local" | "local_terminal" => Some(SettingsTab::Terminal),
        "discovery" => Some(SettingsTab::Discovery),
        "connections" | "connection_manager" => Some(SettingsTab::Connections),
        "privilege" | "privilege_credentials" | "sudo" | "su" => Some(SettingsTab::Privilege),
        "ssh" | "ssh_keys" => Some(SettingsTab::Connections),
        "reconnect" => Some(SettingsTab::Connections),
        "sftp" => Some(SettingsTab::Sftp),
        "ide" => Some(SettingsTab::Ide),
        "ai" | "assistant" | "mcp" => Some(SettingsTab::Ai),
        "knowledge" | "rag" => Some(SettingsTab::Ai),
        "keybindings" | "keyboard" => Some(SettingsTab::Keybindings),
        "help" => Some(SettingsTab::Help),
        _ => None,
    }
}

pub fn terminal_settings_page_from_ai_section(section: &str) -> Option<TerminalSettingsPage> {
    match section {
        "local" | "local_terminal" => Some(TerminalSettingsPage::Local),
        _ => None,
    }
}

pub trait SettingsSelectAnchorExt {
    fn anchor_id(self) -> SelectAnchorId;
}

impl SettingsSelectAnchorExt for SettingsSelect {
    fn anchor_id(self) -> SelectAnchorId {
        match self {
            Self::PluginMarketplaceSort => SelectAnchorId::PluginMarketplaceSort,
            Self::Language => SelectAnchorId::SettingsLanguage,
            // General and Help never mount together, so they can share this trigger slot.
            #[cfg(not(target_family = "wasm"))]
            Self::StartupWorkspaceRestore => SelectAnchorId::SettingsUpdateChannel,
            Self::UpdateChannel => SelectAnchorId::SettingsUpdateChannel,
            Self::UpdateSource => SelectAnchorId::SettingsUpdateSource,
            Self::DiagnosticsLogLevel => SelectAnchorId::SettingsDiagnosticsLogLevel,
            Self::UpdateProxyMode => SelectAnchorId::SettingsUpdateProxyMode,
            Self::UpdateProxyProtocol => SelectAnchorId::SettingsUpdateProxyProtocol,
            Self::AppearanceTheme => SelectAnchorId::SettingsAppearanceTheme,
            Self::AppearanceTerminalTheme => SelectAnchorId::SettingsAppearanceTerminalTheme,
            Self::AppearanceThemeLight => SelectAnchorId::SettingsAppearanceThemeLight,
            Self::AppearanceThemeDark => SelectAnchorId::SettingsAppearanceThemeDark,
            Self::AppearanceTerminalThemeLight => {
                SelectAnchorId::SettingsAppearanceTerminalThemeLight
            }
            Self::AppearanceTerminalThemeDark => {
                SelectAnchorId::SettingsAppearanceTerminalThemeDark
            }
            Self::AppearanceDensity => SelectAnchorId::SettingsAppearanceDensity,
            Self::AppearanceUiFont => SelectAnchorId::SettingsAppearanceUiFont,
            Self::AppearanceAnimation => SelectAnchorId::SettingsAppearanceAnimation,
            Self::AppearanceRenderProfile => SelectAnchorId::SettingsAppearanceRenderProfile,
            Self::AppearanceGpuBackend => SelectAnchorId::SettingsAppearanceGpuBackend,
            Self::AppearanceDisplayProtocol => SelectAnchorId::SettingsAppearanceDisplayProtocol,
            Self::AppearanceFrostedGlass => SelectAnchorId::SettingsAppearanceFrostedGlass,
            Self::AppearanceBackgroundFit => SelectAnchorId::SettingsAppearanceBackgroundFit,
            Self::CustomThemeDuplicate => SelectAnchorId::SettingsCustomThemeDuplicate,
            Self::IdeFontFamily => SelectAnchorId::SettingsIdeFontFamily,
            Self::IdeCjkFontFamily => SelectAnchorId::SettingsIdeCjkFontFamily,
            Self::TerminalFontFamily => SelectAnchorId::SettingsTerminalFontFamily,
            Self::TerminalCjkFontFamily => SelectAnchorId::SettingsTerminalCjkFontFamily,
            Self::TerminalEncoding => SelectAnchorId::SettingsTerminalEncoding,
            Self::TerminalUnicodeWidth => SelectAnchorId::SettingsTerminalUnicodeWidth,
            Self::SshLatencyInterval => SelectAnchorId::SettingsSshLatencyInterval,
            Self::TerminalBackspaceSequence => SelectAnchorId::SettingsTerminalBackspaceSequence,
            Self::TerminalDeleteSequence => SelectAnchorId::SettingsTerminalDeleteSequence,
            Self::TerminalMousePriority => SelectAnchorId::SettingsTerminalMousePriority,
            Self::TerminalRightClickAction => SelectAnchorId::SettingsTerminalRightClickAction,
            Self::TerminalSessionLogFileMode => SelectAnchorId::SettingsTerminalSessionLogFileMode,
            Self::TerminalSessionLogSizeLimitPolicy => {
                SelectAnchorId::SettingsTerminalSessionLogSizeLimitPolicy
            }
            Self::TerminalCursorStyle => SelectAnchorId::SettingsTerminalCursorStyle,
            Self::TerminalBellStyle => SelectAnchorId::SettingsTerminalBellStyle,
            Self::RemoteShellIntegrationMode => SelectAnchorId::SettingsRemoteShellIntegrationMode,
            Self::TerminalDropFallback => SelectAnchorId::SettingsTerminalDropFallback,
            Self::XmodemBlockSize => SelectAnchorId::SettingsXmodemBlockSize,
            Self::KermitMode => SelectAnchorId::SettingsKermitMode,
            Self::KermitConflict => SelectAnchorId::SettingsKermitConflict,
            Self::TerminalTriggerMatchMode => SelectAnchorId::SettingsTerminalTriggerMatchMode,
            Self::TerminalTriggerAction => SelectAnchorId::SettingsTerminalTriggerAction,
            Self::TerminalTriggerClickAction => SelectAnchorId::SettingsTerminalTriggerClickAction,
            Self::TerminalTriggerProcessMode => SelectAnchorId::SettingsTerminalTriggerProcessMode,
            Self::TerminalTriggerQuickCommand => {
                SelectAnchorId::SettingsTerminalTriggerQuickCommand
            }
            Self::TerminalTriggerTiming => SelectAnchorId::SettingsTerminalTriggerTiming,
            Self::TerminalTriggerScope => SelectAnchorId::SettingsTerminalTriggerScope,
            Self::IdeAgentMode => SelectAnchorId::SettingsIdeAgentMode,
            Self::LocalShell => SelectAnchorId::SettingsLocalShell,
            Self::LocalShellSemanticScheme(index) => {
                SelectAnchorId::SettingsLocalShellSemanticScheme(index)
            }
            Self::LocalPrivilegePromptType => SelectAnchorId::SettingsLocalPrivilegePromptType,
            Self::LocalPrivilegeResponseMode => SelectAnchorId::SettingsLocalPrivilegeResponseMode,
            Self::LocalPrivilegeTotpCredential => {
                SelectAnchorId::SettingsLocalPrivilegeTotpCredential
            }
            Self::LoginKeySource => SelectAnchorId::SettingsLoginKeySource,
            Self::LoginManagedKey => SelectAnchorId::SettingsLoginManagedKey,
            Self::ConnectionIdleTimeout => SelectAnchorId::SettingsConnectionIdleTimeout,
            Self::ClosedSessionRetention => SelectAnchorId::SettingsClosedSessionRetention,
            Self::DesktopVideoDecode => SelectAnchorId::SettingsDesktopVideoDecode,
            Self::MonitorSamplingInterval => SelectAnchorId::SettingsMonitorSamplingInterval,
            Self::GpuSamplingInterval => SelectAnchorId::SettingsGpuSamplingInterval,
            Self::ProcessesSamplingInterval => SelectAnchorId::SettingsProcessesSamplingInterval,
            Self::ContainerSamplingInterval => SelectAnchorId::SettingsContainerSamplingInterval,
            Self::ServicesSamplingInterval => SelectAnchorId::SettingsServicesSamplingInterval,
            Self::LogsSamplingInterval => SelectAnchorId::SettingsLogsSamplingInterval,
            Self::PortsSamplingInterval => SelectAnchorId::SettingsPortsSamplingInterval,
            Self::FilesystemsSamplingInterval => {
                SelectAnchorId::SettingsFilesystemsSamplingInterval
            }
            Self::ReconnectMaxAttempts => SelectAnchorId::SettingsReconnectMaxAttempts,
            Self::ReconnectBaseDelay => SelectAnchorId::SettingsReconnectBaseDelay,
            Self::ReconnectMaxDelay => SelectAnchorId::SettingsReconnectMaxDelay,
            Self::NetworkApplicationProxyMode => {
                SelectAnchorId::SettingsNetworkApplicationProxyMode
            }
            Self::NetworkProxyProtocol => SelectAnchorId::SettingsNetworkProxyProtocol,
            Self::NetworkProxyAuth => SelectAnchorId::SettingsNetworkProxyAuth,
            Self::AiProviderProxy(index) => SelectAnchorId::SettingsAiProviderProxy(index),
            Self::AiProviderTemplate => SelectAnchorId::SettingsAiProviderTemplate,
            Self::AiEmbeddingProvider => SelectAnchorId::SettingsAiEmbeddingProvider,
            Self::AiWebSearchProvider => SelectAnchorId::SettingsAiWebSearchProvider,
            Self::AiSubagentModel => SelectAnchorId::SettingsAiSubagentModel,
            Self::KnowledgeCollectionScope => SelectAnchorId::SettingsKnowledgeCollectionScope,
            Self::KnowledgeDocumentFormat => SelectAnchorId::SettingsKnowledgeDocumentFormat,
            Self::AiMcpTransport => SelectAnchorId::SettingsAiMcpTransport,
            Self::AiMcpAuthMode => SelectAnchorId::SettingsAiMcpAuthMode,
            Self::SftpPresentation => SelectAnchorId::SettingsSftpPresentation,
            Self::SftpProtocol => SelectAnchorId::SettingsSftpProtocol,
            Self::SftpDefaultEditor => SelectAnchorId::SettingsSftpDefaultEditor,
            Self::SftpExternalEditConflict => SelectAnchorId::SettingsSftpExternalEditConflict,
            Self::SftpConcurrent => SelectAnchorId::SettingsSftpConcurrent,
            Self::SftpDirectoryParallelism => SelectAnchorId::SettingsSftpDirectoryParallelism,
            Self::SftpPreviewMaxSize => SelectAnchorId::SettingsSftpPreviewMaxSize,
            Self::LocalPreviewMaxSize => SelectAnchorId::SettingsLocalPreviewMaxSize,
            Self::SftpConflict => SelectAnchorId::SettingsSftpConflict,
            Self::TerminalSemanticScheme => SelectAnchorId::SettingsTerminalSemanticScheme,
            Self::SemanticSchemeRuleClass(index) => {
                SelectAnchorId::SettingsSemanticSchemeRuleClass(index)
            }
            Self::SemanticSchemeRuleContext(index) => {
                SelectAnchorId::SettingsSemanticSchemeRuleContext(index)
            }
            Self::HighlightRuleSet => SelectAnchorId::SettingsHighlightRuleSet,
            Self::HighlightPreset => SelectAnchorId::SettingsHighlightPreset,
            Self::HighlightRenderMode(index) => SelectAnchorId::SettingsHighlightRenderMode(index),
            Self::HighlightMatchScope(index) => SelectAnchorId::SettingsHighlightMatchScope(index),
            Self::DiscoveryProvider => SelectAnchorId::SettingsDiscoveryProvider,
            Self::DiscoveryChoice(index) => SelectAnchorId::SettingsDiscoveryChoice(index),
            Self::ConnectionImportSource => SelectAnchorId::SettingsConnectionImportSource,
            Self::ConnectionImportDuplicateStrategy => {
                SelectAnchorId::SettingsConnectionImportDuplicateStrategy
            }
        }
    }
}
