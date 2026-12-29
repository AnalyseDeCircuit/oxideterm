// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Native candidate providers for the shared desktop and web command palette.
mod catalog;
mod entity;
mod pickers;
pub mod shortcuts;

pub use catalog::{Catalog, preview_selected, ssh_config_items};
pub use entity::{CommandPaletteEntity, DesktopPalette};
use oxideterm_gpui_connections::session_manager::SessionManagerOpenTarget;
use oxideterm_gpui_host_tools::ConnectionRuntimeSection;
use oxideterm_gpui_shell::{
    SidebarSection,
    palette::{self, model::PaletteSection},
};
use oxideterm_remote_desktop::{RemoteDesktopConnectionProfile, RemoteDesktopProtocol};
use oxideterm_settings::CursorStyle as SettingsCursorStyle;
use oxideterm_ssh::NodeId;
use oxideterm_workspace::TabId;
pub use pickers::{background_items, category_items, scope_items};
/// Runtime identity, never a hostname or a saved profile shared by separate connections.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub enum TabAffinity {
    Global,
    LocalTerminal,
    Ssh(NodeId),
    Standalone(String),
    FileTransfer(String),
    Plugin(String),
}

pub type TabScope = oxideterm_gpui_shell::tabs::TabScope<TabAffinity>;
#[derive(Clone)]
pub enum BackgroundTaskTarget {
    Transfer(String),
    Reconnect(NodeId),
}
pub type PaletteItem = palette::model::PaletteItem<PaletteAction>;
pub type RankedItem = palette::model::RankedItem<PaletteAction>;

#[derive(Clone)]
pub enum PaletteAction {
    SelectQuickBarCategory(Option<String>),
    RunQuickCommand(String),
    SelectTabScope(TabScope),
    BackgroundTask(BackgroundTaskTarget),
    Keybinding(&'static str),
    ActivateTab(TabId),
    OpenSavedConnection(String),
    OpenSavedLocalTerminal(String),
    OpenSavedProfile(SessionManagerOpenTarget),
    QuickConnectHost {
        username: String,
        host: String,
        port: u16,
    },
    QuickConnectAlias(String),
    OpenTelnetTerminal,
    OpenSerialTerminal,
    DeployPublicKey,
    OpenRemoteDesktopPreview(RemoteDesktopProtocol),
    OpenRemoteDesktopConnection(RemoteDesktopConnectionProfile),
    Sidebar(SidebarSection),
    ToggleRail(oxideterm_gpui_shell::RailSide),
    OpenSftp,
    OpenSftpConsole,
    OpenSavedConnections,
    OpenSessionManager,
    OpenRuntime(ConnectionRuntimeSection),
    OpenTopology,
    OpenPluginManager,
    OpenCloudSync,
    OpenSqliteWorkbench,
    CreateSqliteDatabase,
    ManageTerminalTriggers,
    ReloadWindow,
    CloseTab,
    CloseOtherTabs,
    CloseAllTabs,
    DisconnectAll,
    ReconnectAll,
    CancelReconnect,
    HealthCheck,
    ResetPanes,
    DetachTerminal,
    CleanupDead,
    ResetSettings,
    ThemeNext(bool),
    CursorStyle(SettingsCursorStyle),
    ToggleTerminalPerformance,
    ToggleTerminalLongLineView,
    KermitUpload,
    KermitReceive,
    ShowWelcome,
    ShowVersionMigration,
    ShowUiStylePrompt,
    TogglePrivacyCurtain,
    ToggleScreenCaptureProtection,
    ToggleTerminalCommandBar,
    RuntimePluginCommand {
        plugin_id: String,
        command: String,
    },
    PluginCommandPending,
}

pub type PaletteExecution = palette::PaletteExecution<PaletteAction>;
