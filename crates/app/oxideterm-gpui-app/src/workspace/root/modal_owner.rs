// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::super::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::workspace) enum ActiveTabWindowModalKind {
    Ide,
    SettingsNavigationEditor,
    AiMcpServer,
    KnowledgeLeaveConfirmation,
    KnowledgeRename,
    KnowledgeCollectionCreate,
    KnowledgeDocumentCreate,
    KnowledgeDelete,
    KeybindingReset,
    ManagedKey,
    PortablePassword,
    VaultPassword,
    ReleaseHistory,
    SessionManagerGroupManager,
    SessionManagerDelete,
    ForwardEdit,
    ForwardDelete,
    SftpEditor,
    SftpDialog,
    FileManagerDialog,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::workspace) struct ActiveTabWindowModalSnapshot {
    kind: ActiveTabWindowModalKind,
    phase: oxideterm_gpui_ui::motion::ExitPhase,
}

/// Redis workspace dialogs, ordered the way root/render.rs stacks them: the
/// highest kind is the one whose backdrop the user sees last.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::workspace) enum HostRedisDialogKind {
    Value,
    Delete,
    Rename,
    SetValue,
    Ttl,
    CreateKey,
}

impl HostRedisDialogKind {
    /// Only the editors own a text field; the read-only value viewer and the
    /// delete confirmation must not open an IME composition.
    fn accepts_text_input(self) -> bool {
        matches!(
            self,
            Self::Rename | Self::SetValue | Self::Ttl | Self::CreateKey
        )
    }
}

/// Identifies the top blocking portal that owns window keyboard input.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::workspace) enum ActiveWindowModalOwner {
    NewConnection,
    SftpPresentation,
    LocalShellLauncher,
    JumpServer,
    HostKeyChallenge,
    KeyboardInteractiveChallenge,
    AiEnable {
        phase: oxideterm_gpui_ui::motion::ExitPhase,
    },
    AiProviderKeyRemove {
        phase: oxideterm_gpui_ui::motion::ExitPhase,
    },
    AiProviderRemove {
        phase: oxideterm_gpui_ui::motion::ExitPhase,
    },
    AiSafety {
        phase: oxideterm_gpui_ui::motion::ExitPhase,
    },
    AiSummarize {
        phase: oxideterm_gpui_ui::motion::ExitPhase,
    },
    AiClearAll {
        phase: oxideterm_gpui_ui::motion::ExitPhase,
    },
    AiDeleteConversation {
        phase: oxideterm_gpui_ui::motion::ExitPhase,
    },
    AiDeleteMessage {
        phase: oxideterm_gpui_ui::motion::ExitPhase,
    },
    SettingsReset {
        phase: oxideterm_gpui_ui::motion::ExitPhase,
    },
    CommandHistoryClear {
        phase: oxideterm_gpui_ui::motion::ExitPhase,
    },
    SettingsDataDirectory {
        phase: oxideterm_gpui_ui::motion::ExitPhase,
    },
    RemoteShellIntegration,
    TerminalTriggerQuickCommand,
    ProgramResume,
    CloudSync {
        phase: oxideterm_gpui_ui::motion::ExitPhase,
    },
    NodeDisconnect {
        phase: oxideterm_gpui_ui::motion::ExitPhase,
    },
    TabClose {
        phase: oxideterm_gpui_ui::motion::ExitPhase,
    },
    HostProcessConfirm {
        phase: oxideterm_gpui_ui::motion::ExitPhase,
    },
    HostContainerConfirm {
        phase: oxideterm_gpui_ui::motion::ExitPhase,
    },
    HostContainerText,
    HostContainerInput,
    /// Inline Redis credential field; it is not a portal and only owns keys
    /// while no portal is open.
    HostRedisPassword,
    HostRedisDialog(HostRedisDialogKind),
    HostServiceConfirm {
        phase: oxideterm_gpui_ui::motion::ExitPhase,
    },
    HostServiceLogs,
    HostTmuxConfirm {
        phase: oxideterm_gpui_ui::motion::ExitPhase,
    },
    HostTmuxInput,
    HostMuxConfirm {
        phase: oxideterm_gpui_ui::motion::ExitPhase,
    },
    HostMuxInput,
    HostMuxSudo,
    HostMuxRead,
    HostScheduleConfirm {
        phase: oxideterm_gpui_ui::motion::ExitPhase,
    },
    HostPackageConfirm {
        phase: oxideterm_gpui_ui::motion::ExitPhase,
    },
    HostScheduleLogs,
    NativePluginConfirm {
        phase: oxideterm_gpui_ui::motion::ExitPhase,
    },
    TabRename,
    ArchiveCommand,
    SshTunnel,
    ActiveTabWindowModal {
        kind: ActiveTabWindowModalKind,
        phase: oxideterm_gpui_ui::motion::ExitPhase,
    },
    TerminalCastPlayer,
    TerminalSessionLogs,
    ThemeEditor {
        phase: oxideterm_gpui_ui::motion::ExitPhase,
    },
    SettingsSshConfigImport {
        phase: oxideterm_gpui_ui::motion::ExitPhase,
    },
    TerminalCommandSpecsEditor,
    TerminalTriggerEditor,
    SemanticSchemeEditor,
    HighlightRuleEditor,
    PublicMcpClientEditor,
    QuickCommandsManager,
    AiTextEditor,
    OxideImport {
        phase: oxideterm_gpui_ui::motion::ExitPhase,
    },
    OxideExport {
        phase: oxideterm_gpui_ui::motion::ExitPhase,
    },
    BatchAdd {
        phase: oxideterm_gpui_ui::motion::ExitPhase,
    },
    CommandPalette,
    ModernUiPrompt,
    Onboarding,
    LegalNotice {
        phase: oxideterm_gpui_ui::motion::ExitPhase,
    },
    NativeUpdateReleaseNotes {
        phase: oxideterm_gpui_ui::motion::ExitPhase,
    },
    Shortcuts,
    AppLockDialog,
    MermaidZoom,
}

#[derive(Clone, Copy)]
#[repr(u16)]
pub(super) enum DesktopPortal {
    Base,
    ConnectionForm,
    SftpPresentation,
    Launcher,
    FormDialogs,
    HostKeyChallenge,
    KeyboardInteractiveChallenge,
    AiEnable,
    AiProviderKeyRemove,
    AiProviderRemove,
    AiSafety,
    AiSummarize,
    AiClearAll,
    AiDeleteConversation,
    AiDeleteMessage,
    SettingsReset,
    SettingsDataDirectory,
    RemoteShellIntegration,
    TerminalTriggerQuickCommand,
    ProgramResume,
    CloudSync,
    NodeDisconnect,
    TabClose,
    HostProcessConfirm,
    HostPackageConfirm,
    HostContainerConfirm,
    HostContainerText,
    HostContainerInput,
    RedisValue,
    RedisDelete,
    RedisEdit,
    HostServiceConfirm,
    HostServiceLogs,
    HostTmuxConfirm,
    HostTmuxInput,
    HostMuxConfirm,
    HostMuxInput,
    HostMuxRead,
    HostScheduleConfirm,
    HostScheduleLogs,
    NativePluginConfirm,
    TabRename,
    ArchiveCommand,
    ActiveTabWindowModal,
    TerminalCastPlayer,
    TerminalSessionLogs,
    ThemeEditor,
    SettingsSshConfigImport,
    TerminalCommandSpecsEditor,
    TerminalTriggerEditor,
    SemanticSchemeEditor,
    HighlightRuleEditor,
    PublicMcpClientEditor,
    QuickCommandsManager,
    AiTextEditor,
    OxideImport,
    OxideExport,
    BatchAdd,
    CommandPalette,
    ModernUiPrompt,
    LegalNotice,
    NativeUpdateReleaseNotes,
    Shortcuts,
    AppLockDialog,
    MermaidZoom,
    AiFloatingApproval,
}

impl ActiveWindowModalOwner {
    fn slot(self) -> DesktopPortal {
        match self {
            Self::NewConnection => DesktopPortal::ConnectionForm,
            Self::SftpPresentation => DesktopPortal::SftpPresentation,
            Self::LocalShellLauncher => DesktopPortal::Launcher,
            Self::JumpServer => DesktopPortal::FormDialogs,
            Self::HostKeyChallenge => DesktopPortal::HostKeyChallenge,
            Self::KeyboardInteractiveChallenge => DesktopPortal::KeyboardInteractiveChallenge,
            Self::AiEnable { .. } => DesktopPortal::AiEnable,
            Self::AiProviderKeyRemove { .. } => DesktopPortal::AiProviderKeyRemove,
            Self::AiProviderRemove { .. } => DesktopPortal::AiProviderRemove,
            Self::AiSafety { .. } => DesktopPortal::AiSafety,
            Self::AiSummarize { .. } => DesktopPortal::AiSummarize,
            Self::AiClearAll { .. } => DesktopPortal::AiClearAll,
            Self::AiDeleteConversation { .. } => DesktopPortal::AiDeleteConversation,
            Self::AiDeleteMessage { .. } => DesktopPortal::AiDeleteMessage,
            Self::SettingsReset { .. } => DesktopPortal::SettingsReset,
            // Shares the SettingsReset overlay slot; the two cannot be open
            // together.
            Self::CommandHistoryClear { .. } => DesktopPortal::SettingsReset,
            Self::SettingsDataDirectory { .. } => DesktopPortal::SettingsDataDirectory,
            Self::RemoteShellIntegration => DesktopPortal::RemoteShellIntegration,
            Self::TerminalTriggerQuickCommand => DesktopPortal::TerminalTriggerQuickCommand,
            Self::ProgramResume => DesktopPortal::ProgramResume,
            Self::CloudSync { .. } => DesktopPortal::CloudSync,
            Self::NodeDisconnect { .. } => DesktopPortal::NodeDisconnect,
            Self::TabClose { .. } => DesktopPortal::TabClose,
            Self::HostProcessConfirm { .. } => DesktopPortal::HostProcessConfirm,
            Self::HostPackageConfirm { .. } => DesktopPortal::HostPackageConfirm,
            Self::HostContainerConfirm { .. } => DesktopPortal::HostContainerConfirm,
            Self::HostContainerText => DesktopPortal::HostContainerText,
            Self::HostContainerInput => DesktopPortal::HostContainerInput,
            // Never compared: the inline credential field is only returned when
            // no portal owner exists.
            Self::HostRedisPassword => DesktopPortal::ConnectionForm,
            Self::HostRedisDialog(HostRedisDialogKind::Value) => DesktopPortal::RedisValue,
            Self::HostRedisDialog(HostRedisDialogKind::Delete) => DesktopPortal::RedisDelete,
            // Rename, set-value, TTL and create-key share one dialog.
            Self::HostRedisDialog(_) => DesktopPortal::RedisEdit,
            Self::HostServiceConfirm { .. } => DesktopPortal::HostServiceConfirm,
            Self::HostServiceLogs => DesktopPortal::HostServiceLogs,
            Self::HostTmuxConfirm { .. } => DesktopPortal::HostTmuxConfirm,
            Self::HostTmuxInput => DesktopPortal::HostTmuxInput,
            Self::HostMuxConfirm { .. } => DesktopPortal::HostMuxConfirm,
            Self::HostMuxInput => DesktopPortal::HostMuxInput,
            // The sudo password dialog is mutually exclusive with MuxInput.
            Self::HostMuxSudo => DesktopPortal::HostMuxInput,
            Self::HostMuxRead => DesktopPortal::HostMuxRead,
            Self::HostScheduleConfirm { .. } => DesktopPortal::HostScheduleConfirm,
            Self::HostScheduleLogs => DesktopPortal::HostScheduleLogs,
            Self::NativePluginConfirm { .. } => DesktopPortal::NativePluginConfirm,
            Self::TabRename => DesktopPortal::TabRename,
            Self::ArchiveCommand => DesktopPortal::ArchiveCommand,
            Self::SshTunnel => DesktopPortal::FormDialogs,
            Self::ActiveTabWindowModal { .. } => DesktopPortal::ActiveTabWindowModal,
            Self::TerminalCastPlayer => DesktopPortal::TerminalCastPlayer,
            Self::TerminalSessionLogs => DesktopPortal::TerminalSessionLogs,
            Self::ThemeEditor { .. } => DesktopPortal::ThemeEditor,
            Self::SettingsSshConfigImport { .. } => DesktopPortal::SettingsSshConfigImport,
            Self::TerminalCommandSpecsEditor => DesktopPortal::TerminalCommandSpecsEditor,
            Self::TerminalTriggerEditor => DesktopPortal::TerminalTriggerEditor,
            Self::SemanticSchemeEditor => DesktopPortal::SemanticSchemeEditor,
            Self::HighlightRuleEditor => DesktopPortal::HighlightRuleEditor,
            Self::PublicMcpClientEditor => DesktopPortal::PublicMcpClientEditor,
            Self::QuickCommandsManager => DesktopPortal::QuickCommandsManager,
            Self::AiTextEditor => DesktopPortal::AiTextEditor,
            Self::OxideImport { .. } => DesktopPortal::OxideImport,
            Self::OxideExport { .. } => DesktopPortal::OxideExport,
            Self::BatchAdd { .. } => DesktopPortal::BatchAdd,
            Self::CommandPalette => DesktopPortal::CommandPalette,
            Self::ModernUiPrompt => DesktopPortal::ModernUiPrompt,
            Self::Onboarding => DesktopPortal::Base,
            Self::LegalNotice { .. } => DesktopPortal::LegalNotice,
            Self::NativeUpdateReleaseNotes { .. } => DesktopPortal::NativeUpdateReleaseNotes,
            Self::Shortcuts => DesktopPortal::Shortcuts,
            Self::AppLockDialog => DesktopPortal::AppLockDialog,
            Self::MermaidZoom => DesktopPortal::MermaidZoom,
        }
    }

    pub(in crate::workspace) fn phase(self) -> oxideterm_gpui_ui::motion::ExitPhase {
        match self {
            Self::AiEnable { phase }
            | Self::AiProviderKeyRemove { phase }
            | Self::AiProviderRemove { phase }
            | Self::AiSafety { phase }
            | Self::AiSummarize { phase }
            | Self::AiClearAll { phase }
            | Self::AiDeleteConversation { phase }
            | Self::AiDeleteMessage { phase }
            | Self::SettingsReset { phase }
            | Self::CommandHistoryClear { phase }
            | Self::SettingsDataDirectory { phase }
            | Self::CloudSync { phase }
            | Self::NodeDisconnect { phase }
            | Self::TabClose { phase }
            | Self::HostProcessConfirm { phase }
            | Self::HostContainerConfirm { phase }
            | Self::HostServiceConfirm { phase }
            | Self::HostTmuxConfirm { phase }
            | Self::HostMuxConfirm { phase }
            | Self::HostScheduleConfirm { phase }
            | Self::HostPackageConfirm { phase }
            | Self::NativePluginConfirm { phase }
            | Self::ActiveTabWindowModal { phase, .. }
            | Self::ThemeEditor { phase }
            | Self::SettingsSshConfigImport { phase }
            | Self::OxideImport { phase }
            | Self::OxideExport { phase }
            | Self::BatchAdd { phase }
            | Self::LegalNotice { phase }
            | Self::NativeUpdateReleaseNotes { phase } => phase,
            Self::NewConnection
            | Self::SftpPresentation
            | Self::LocalShellLauncher
            | Self::JumpServer
            | Self::HostKeyChallenge
            | Self::KeyboardInteractiveChallenge
            | Self::RemoteShellIntegration
            | Self::TerminalTriggerQuickCommand
            | Self::ProgramResume
            | Self::HostContainerText
            | Self::HostContainerInput
            | Self::HostRedisPassword
            | Self::HostRedisDialog(_)
            | Self::HostServiceLogs
            | Self::HostTmuxInput
            | Self::HostMuxInput
            | Self::HostMuxSudo
            | Self::HostMuxRead
            | Self::HostScheduleLogs
            | Self::TabRename
            | Self::ArchiveCommand
            | Self::SshTunnel
            | Self::TerminalCastPlayer
            | Self::TerminalSessionLogs
            | Self::TerminalCommandSpecsEditor
            | Self::TerminalTriggerEditor
            | Self::SemanticSchemeEditor
            | Self::HighlightRuleEditor
            | Self::PublicMcpClientEditor
            | Self::QuickCommandsManager
            | Self::AiTextEditor
            | Self::CommandPalette
            | Self::ModernUiPrompt
            | Self::Onboarding
            | Self::Shortcuts
            | Self::AppLockDialog
            | Self::MermaidZoom => oxideterm_gpui_ui::motion::ExitPhase::Visible,
        }
    }

    fn allows_modal_ime(self) -> bool {
        if matches!(
            self,
            Self::ActiveTabWindowModal {
                kind: ActiveTabWindowModalKind::ReleaseHistory,
                ..
            }
        ) {
            return false;
        }
        if let Self::HostRedisDialog(kind) = self {
            // The value viewer and the delete confirmation have no text field.
            return kind.accepts_text_input();
        }
        matches!(
            self,
            Self::NewConnection
                | Self::JumpServer
                | Self::KeyboardInteractiveChallenge
                | Self::HostTmuxInput
                | Self::HostMuxInput
                | Self::HostMuxSudo
                | Self::HostContainerInput
                | Self::HostRedisPassword
                | Self::HostContainerText
                | Self::HostServiceLogs
                | Self::HostScheduleLogs
                | Self::TabRename
                | Self::ActiveTabWindowModal { .. }
                | Self::TerminalCastPlayer
                | Self::ThemeEditor { .. }
                | Self::SettingsSshConfigImport { .. }
                | Self::TerminalCommandSpecsEditor
                | Self::TerminalTriggerEditor
                | Self::SemanticSchemeEditor
                | Self::HighlightRuleEditor
                | Self::PublicMcpClientEditor
                | Self::QuickCommandsManager
                | Self::AiTextEditor
                | Self::ArchiveCommand
                | Self::SshTunnel
                | Self::OxideImport { .. }
                | Self::OxideExport { .. }
                | Self::BatchAdd { .. }
                | Self::CommandPalette
                | Self::Shortcuts
                | Self::AppLockDialog
                | Self::Onboarding
        )
    }

    fn layer(self) -> oxideterm_gpui_shell::overlays::ModalLayer<Self> {
        oxideterm_gpui_shell::overlays::ModalLayer {
            owner: self,
            priority: self.slot() as u16,
            phase: self.phase(),
            editor: matches!(
                self,
                Self::AiTextEditor
                    | Self::ArchiveCommand
                    | Self::ActiveTabWindowModal {
                        kind: ActiveTabWindowModalKind::SftpEditor,
                        ..
                    }
            ),
        }
    }
    fn key_route(self, key: &str) -> oxideterm_gpui_shell::overlays::ModalKeyRoute<Self> {
        self.layer().key_route(key)
    }
}

/// Read-only inputs used to select the top blocking portal for a frame.
#[derive(Clone, Copy, Debug, Default)]
pub(in crate::workspace) struct ActiveWindowModalProjection {
    pub(in crate::workspace) new_connection_open: bool,
    pub(in crate::workspace) local_shell_launcher_open: bool,
    pub(in crate::workspace) sftp_presentation_open: bool,
    pub(in crate::workspace) jump_server_open: bool,
    pub(in crate::workspace) host_key_challenge_open: bool,
    pub(in crate::workspace) keyboard_interactive_challenge_open: bool,
    pub(in crate::workspace) ai_enable_phase: Option<oxideterm_gpui_ui::motion::ExitPhase>,
    pub(in crate::workspace) ai_provider_key_remove_phase:
        Option<oxideterm_gpui_ui::motion::ExitPhase>,
    pub(in crate::workspace) ai_provider_remove_phase: Option<oxideterm_gpui_ui::motion::ExitPhase>,
    pub(in crate::workspace) ai_safety_phase: Option<oxideterm_gpui_ui::motion::ExitPhase>,
    pub(in crate::workspace) ai_summarize_phase: Option<oxideterm_gpui_ui::motion::ExitPhase>,
    pub(in crate::workspace) ai_confirm: Option<ai_state::AiChatConfirmOwnerSnapshot>,
    pub(in crate::workspace) overlay_confirm: Option<overlay::WorkspaceOverlayConfirmOwnerSnapshot>,
    pub(in crate::workspace) settings_data_directory_phase:
        Option<oxideterm_gpui_ui::motion::ExitPhase>,
    pub(in crate::workspace) remote_shell_integration_open: bool,
    pub(in crate::workspace) terminal_trigger_quick_command_open: bool,
    pub(in crate::workspace) program_resume_open: bool,
    pub(in crate::workspace) cloud_sync_phase: Option<oxideterm_gpui_ui::motion::ExitPhase>,
    pub(in crate::workspace) tab_close_phase: Option<oxideterm_gpui_ui::motion::ExitPhase>,
    pub(in crate::workspace) host_tools_modal:
        Option<connection_monitor::HostToolsWindowModalSnapshot>,
    pub(in crate::workspace) host_redis_dialog: Option<HostRedisDialogKind>,
    pub(in crate::workspace) native_plugin_phase: Option<oxideterm_gpui_ui::motion::ExitPhase>,
    pub(in crate::workspace) tab_rename_open: bool,
    pub(in crate::workspace) archive_command_open: bool,
    pub(in crate::workspace) ssh_tunnel_open: bool,
    pub(in crate::workspace) active_tab_modal: Option<ActiveTabWindowModalSnapshot>,
    pub(in crate::workspace) terminal_cast_player_open: bool,
    pub(in crate::workspace) terminal_session_logs_open: bool,
    pub(in crate::workspace) theme_editor_phase: Option<oxideterm_gpui_ui::motion::ExitPhase>,
    pub(in crate::workspace) settings_ssh_import_phase:
        Option<oxideterm_gpui_ui::motion::ExitPhase>,
    pub(in crate::workspace) terminal_command_specs_editor_open: bool,
    pub(in crate::workspace) terminal_trigger_editor_open: bool,
    pub(in crate::workspace) semantic_scheme_editor_open: bool,
    pub(in crate::workspace) highlight_rule_editor_open: bool,
    pub(in crate::workspace) public_mcp_client_editor_open: bool,
    pub(in crate::workspace) quick_commands_manager_open: bool,
    pub(in crate::workspace) ai_text_editor_open: bool,
    pub(in crate::workspace) oxide_import_phase: Option<oxideterm_gpui_ui::motion::ExitPhase>,
    pub(in crate::workspace) oxide_export_phase: Option<oxideterm_gpui_ui::motion::ExitPhase>,
    pub(in crate::workspace) batch_add_phase: Option<oxideterm_gpui_ui::motion::ExitPhase>,
    pub(in crate::workspace) command_palette_open: bool,
    pub(in crate::workspace) modern_ui_prompt_open: bool,
    pub(in crate::workspace) onboarding_open: bool,
    pub(in crate::workspace) shortcuts_open: bool,
    pub(in crate::workspace) app_lock_dialog_open: bool,
    pub(in crate::workspace) mermaid_zoom_open: bool,
}

impl ActiveWindowModalProjection {
    pub(in crate::workspace) fn top_owner(self) -> Option<ActiveWindowModalOwner> {
        let new_connection_owner = self
            .new_connection_open
            .then_some(ActiveWindowModalOwner::NewConnection);
        let local_shell_owner = self
            .local_shell_launcher_open
            .then_some(ActiveWindowModalOwner::LocalShellLauncher);
        let jump_server_owner = self
            .jump_server_open
            .then_some(ActiveWindowModalOwner::JumpServer);
        let host_key_owner = self
            .host_key_challenge_open
            .then_some(ActiveWindowModalOwner::HostKeyChallenge);
        let keyboard_interactive_owner = self
            .keyboard_interactive_challenge_open
            .then_some(ActiveWindowModalOwner::KeyboardInteractiveChallenge);
        let ai_enable_owner = self
            .ai_enable_phase
            .map(|phase| ActiveWindowModalOwner::AiEnable { phase });
        let ai_provider_key_remove_owner = self
            .ai_provider_key_remove_phase
            .map(|phase| ActiveWindowModalOwner::AiProviderKeyRemove { phase });
        let ai_provider_remove_owner = self
            .ai_provider_remove_phase
            .map(|phase| ActiveWindowModalOwner::AiProviderRemove { phase });
        let ai_safety_owner = self
            .ai_safety_phase
            .map(|phase| ActiveWindowModalOwner::AiSafety { phase });
        let ai_summarize_owner = self
            .ai_summarize_phase
            .map(|phase| ActiveWindowModalOwner::AiSummarize { phase });
        let ai_owner = self.ai_confirm.map(|snapshot| match snapshot.kind {
            ai_state::AiChatConfirmOwnerKind::ClearAll => ActiveWindowModalOwner::AiClearAll {
                phase: snapshot.phase,
            },
            ai_state::AiChatConfirmOwnerKind::DeleteConversation => {
                ActiveWindowModalOwner::AiDeleteConversation {
                    phase: snapshot.phase,
                }
            }
            ai_state::AiChatConfirmOwnerKind::DeleteMessage => {
                ActiveWindowModalOwner::AiDeleteMessage {
                    phase: snapshot.phase,
                }
            }
        });
        let overlay_owner = self.overlay_confirm.map(|snapshot| match snapshot.kind {
            overlay::WorkspaceOverlayConfirmOwnerKind::CommandHistoryClear => {
                ActiveWindowModalOwner::CommandHistoryClear {
                    phase: snapshot.phase,
                }
            }
            overlay::WorkspaceOverlayConfirmOwnerKind::SettingsReset => {
                ActiveWindowModalOwner::SettingsReset {
                    phase: snapshot.phase,
                }
            }
            overlay::WorkspaceOverlayConfirmOwnerKind::LegalNotice => {
                ActiveWindowModalOwner::LegalNotice {
                    phase: snapshot.phase,
                }
            }
            overlay::WorkspaceOverlayConfirmOwnerKind::NativeUpdateReleaseNotes => {
                ActiveWindowModalOwner::NativeUpdateReleaseNotes {
                    phase: snapshot.phase,
                }
            }
            overlay::WorkspaceOverlayConfirmOwnerKind::NodeDisconnect => {
                ActiveWindowModalOwner::NodeDisconnect {
                    phase: snapshot.phase,
                }
            }
        });
        let tab_owner = self
            .tab_close_phase
            .map(|phase| ActiveWindowModalOwner::TabClose { phase });
        let settings_data_owner = self
            .settings_data_directory_phase
            .map(|phase| ActiveWindowModalOwner::SettingsDataDirectory { phase });
        let remote_shell_owner = self
            .remote_shell_integration_open
            .then_some(ActiveWindowModalOwner::RemoteShellIntegration);
        let terminal_trigger_owner = self
            .terminal_trigger_quick_command_open
            .then_some(ActiveWindowModalOwner::TerminalTriggerQuickCommand);
        let program_resume_owner = self
            .program_resume_open
            .then_some(ActiveWindowModalOwner::ProgramResume);
        let cloud_sync_owner = self
            .cloud_sync_phase
            .map(|phase| ActiveWindowModalOwner::CloudSync { phase });
        let host_tools_owner = self.host_tools_modal.map(|snapshot| match snapshot {
            connection_monitor::HostToolsWindowModalSnapshot::ProcessConfirm(phase) => {
                ActiveWindowModalOwner::HostProcessConfirm { phase }
            }
            connection_monitor::HostToolsWindowModalSnapshot::ContainerConfirm(phase) => {
                ActiveWindowModalOwner::HostContainerConfirm { phase }
            }
            connection_monitor::HostToolsWindowModalSnapshot::ContainerText => {
                ActiveWindowModalOwner::HostContainerText
            }
            connection_monitor::HostToolsWindowModalSnapshot::ContainerInput => {
                ActiveWindowModalOwner::HostContainerInput
            }
            connection_monitor::HostToolsWindowModalSnapshot::ServiceConfirm(phase) => {
                ActiveWindowModalOwner::HostServiceConfirm { phase }
            }
            connection_monitor::HostToolsWindowModalSnapshot::ServiceLogs => {
                ActiveWindowModalOwner::HostServiceLogs
            }
            connection_monitor::HostToolsWindowModalSnapshot::TmuxConfirm(phase) => {
                ActiveWindowModalOwner::HostTmuxConfirm { phase }
            }
            connection_monitor::HostToolsWindowModalSnapshot::TmuxInput => {
                ActiveWindowModalOwner::HostTmuxInput
            }
            connection_monitor::HostToolsWindowModalSnapshot::MuxConfirm(phase) => {
                ActiveWindowModalOwner::HostMuxConfirm { phase }
            }
            connection_monitor::HostToolsWindowModalSnapshot::MuxInput => {
                ActiveWindowModalOwner::HostMuxInput
            }
            connection_monitor::HostToolsWindowModalSnapshot::SudoPassword => {
                ActiveWindowModalOwner::HostMuxSudo
            }
            connection_monitor::HostToolsWindowModalSnapshot::MuxRead => {
                ActiveWindowModalOwner::HostMuxRead
            }
            connection_monitor::HostToolsWindowModalSnapshot::ScheduleConfirm(phase) => {
                ActiveWindowModalOwner::HostScheduleConfirm { phase }
            }
            connection_monitor::HostToolsWindowModalSnapshot::ScheduleLogs => {
                ActiveWindowModalOwner::HostScheduleLogs
            }
            connection_monitor::HostToolsWindowModalSnapshot::PackageConfirm(phase) => {
                ActiveWindowModalOwner::HostPackageConfirm { phase }
            }
        });
        let host_redis_owner = self
            .host_redis_dialog
            .map(ActiveWindowModalOwner::HostRedisDialog);
        let native_plugin_owner = self
            .native_plugin_phase
            .map(|phase| ActiveWindowModalOwner::NativePluginConfirm { phase });
        let tab_rename_owner = self
            .tab_rename_open
            .then_some(ActiveWindowModalOwner::TabRename);
        let archive_command_owner = self
            .archive_command_open
            .then_some(ActiveWindowModalOwner::ArchiveCommand);
        let ssh_tunnel_owner = self
            .ssh_tunnel_open
            .then_some(ActiveWindowModalOwner::SshTunnel);
        let active_tab_owner =
            self.active_tab_modal
                .map(|snapshot| ActiveWindowModalOwner::ActiveTabWindowModal {
                    kind: snapshot.kind,
                    phase: snapshot.phase,
                });
        let command_palette_owner = self
            .command_palette_open
            .then_some(ActiveWindowModalOwner::CommandPalette);
        let terminal_cast_owner = self
            .terminal_cast_player_open
            .then_some(ActiveWindowModalOwner::TerminalCastPlayer);
        let terminal_session_logs_owner = self
            .terminal_session_logs_open
            .then_some(ActiveWindowModalOwner::TerminalSessionLogs);
        let theme_editor_owner = self
            .theme_editor_phase
            .map(|phase| ActiveWindowModalOwner::ThemeEditor { phase });
        let ssh_import_owner = self
            .settings_ssh_import_phase
            .map(|phase| ActiveWindowModalOwner::SettingsSshConfigImport { phase });
        let command_specs_owner = self
            .terminal_command_specs_editor_open
            .then_some(ActiveWindowModalOwner::TerminalCommandSpecsEditor);
        let terminal_trigger_editor_owner = self
            .terminal_trigger_editor_open
            .then_some(ActiveWindowModalOwner::TerminalTriggerEditor);
        let semantic_scheme_owner = self
            .semantic_scheme_editor_open
            .then_some(ActiveWindowModalOwner::SemanticSchemeEditor);
        let highlight_rule_owner = self
            .highlight_rule_editor_open
            .then_some(ActiveWindowModalOwner::HighlightRuleEditor);
        let public_mcp_client_owner = self
            .public_mcp_client_editor_open
            .then_some(ActiveWindowModalOwner::PublicMcpClientEditor);
        let quick_commands_manager_owner = self
            .quick_commands_manager_open
            .then_some(ActiveWindowModalOwner::QuickCommandsManager);
        let ai_text_editor_owner = self
            .ai_text_editor_open
            .then_some(ActiveWindowModalOwner::AiTextEditor);
        let oxide_import_owner = self
            .oxide_import_phase
            .map(|phase| ActiveWindowModalOwner::OxideImport { phase });
        let oxide_export_owner = self
            .oxide_export_phase
            .map(|phase| ActiveWindowModalOwner::OxideExport { phase });
        let batch_add_owner = self
            .batch_add_phase
            .map(|phase| ActiveWindowModalOwner::BatchAdd { phase });
        let modern_ui_prompt_owner = self
            .modern_ui_prompt_open
            .then_some(ActiveWindowModalOwner::ModernUiPrompt);
        let onboarding_owner = self
            .onboarding_open
            .then_some(ActiveWindowModalOwner::Onboarding);
        let shortcuts_owner = self
            .shortcuts_open
            .then_some(ActiveWindowModalOwner::Shortcuts);
        let app_lock_owner = self
            .app_lock_dialog_open
            .then_some(ActiveWindowModalOwner::AppLockDialog);
        let mermaid_owner = self
            .mermaid_zoom_open
            .then_some(ActiveWindowModalOwner::MermaidZoom);

        // Toasts, select popovers, context menus, drag previews, return
        // handoffs, the broadcast menu, and AI floating controls are excluded.
        // They are transient nonblocking layers and keep their own focused
        // input or Escape handling instead of consuming every window key.
        oxideterm_gpui_shell::overlays::top_blocking(
            [
                new_connection_owner,
                self.sftp_presentation_open
                    .then_some(ActiveWindowModalOwner::SftpPresentation),
                local_shell_owner,
                jump_server_owner,
                host_key_owner,
                keyboard_interactive_owner,
                ai_enable_owner,
                ai_provider_key_remove_owner,
                ai_provider_remove_owner,
                ai_safety_owner,
                ai_summarize_owner,
                ai_owner,
                overlay_owner,
                settings_data_owner,
                remote_shell_owner,
                terminal_trigger_owner,
                program_resume_owner,
                cloud_sync_owner,
                tab_owner,
                host_tools_owner,
                host_redis_owner,
                native_plugin_owner,
                tab_rename_owner,
                archive_command_owner,
                ssh_tunnel_owner,
                active_tab_owner,
                terminal_cast_owner,
                terminal_session_logs_owner,
                theme_editor_owner,
                ssh_import_owner,
                command_specs_owner,
                terminal_trigger_editor_owner,
                semantic_scheme_owner,
                highlight_rule_owner,
                public_mcp_client_owner,
                quick_commands_manager_owner,
                ai_text_editor_owner,
                oxide_import_owner,
                oxide_export_owner,
                batch_add_owner,
                command_palette_owner,
                modern_ui_prompt_owner,
                onboarding_owner,
                shortcuts_owner,
                app_lock_owner,
                mermaid_owner,
            ]
            .into_iter()
            .flatten()
            .map(ActiveWindowModalOwner::layer),
        )
        .map(|layer| layer.owner)
    }
}

impl WorkspaceApp {
    pub(in crate::workspace) fn ide_modal_owns_input(&self, cx: &App) -> bool {
        matches!(
            self.active_window_modal_owner(cx),
            Some(ActiveWindowModalOwner::ActiveTabWindowModal {
                kind: ActiveTabWindowModalKind::Ide,
                ..
            })
        )
    }

    pub(in crate::workspace) fn active_window_modal_owner(
        &self,
        cx: &App,
    ) -> Option<ActiveWindowModalOwner> {
        let connection_form = self.connection_form_state(cx);
        let new_connection_open = connection_form.form.is_some()
            || self.plugin_entity.read(cx).connections.form.is_some();
        let jump_server_open = connection_form
            .form
            .as_ref()
            .is_some_and(|form| form.jump_server_form.is_some());
        let (ai_enable_phase, ai_provider_key_remove_phase, ai_provider_remove_phase, ai_confirm) = {
            let ai = self.ai.state.read(cx);
            use oxideterm_gpui_settings_view::ai::confirm::AiSettingsConfirmIntent;
            let confirmation = self.settings_views.ai_confirm.read(cx).state();
            (
                confirmation.and_then(|(intent, phase)| {
                    matches!(intent, AiSettingsConfirmIntent::Enable).then_some(phase)
                }),
                confirmation.and_then(|(intent, phase)| {
                    matches!(intent, AiSettingsConfirmIntent::RemoveProviderKey { .. })
                        .then_some(phase)
                }),
                confirmation.and_then(|(intent, phase)| {
                    matches!(intent, AiSettingsConfirmIntent::RemoveProvider { .. })
                        .then_some(phase)
                }),
                ai.chat_confirm_owner_snapshot(),
            )
        };
        let settings_chrome = &self.settings_views.window_chrome.read(cx).state;
        // Read the state entity rather than the render portal; CloudSyncConfirmPortal
        // queries selectable-text / IME state while GPUI holds its render lease.
        let cloud_sync_phase = self.cloud_sync.read(cx).confirm_phase();
        let native_plugin_phase = {
            let plugins = self.plugin_entity.read(cx);
            plugins
                .confirm_dialog()
                .is_some()
                .then_some(plugins.confirm_phase())
        };
        let host_redis_dialog = {
            let host_tools = self.host_tools.read(cx);
            if host_tools.redis_create_key_open() {
                Some(HostRedisDialogKind::CreateKey)
            } else if host_tools.redis_set_value_open() {
                Some(HostRedisDialogKind::SetValue)
            } else if host_tools.redis_ttl_edit_open() {
                Some(HostRedisDialogKind::Ttl)
            } else if host_tools.redis_rename_open() {
                Some(HostRedisDialogKind::Rename)
            } else if host_tools.redis_delete_open() {
                Some(HostRedisDialogKind::Delete)
            } else if host_tools.redis_value_dialog_open() {
                Some(HostRedisDialogKind::Value)
            } else {
                None
            }
        };
        let (oxide_import_phase, oxide_export_phase, batch_add_phase) = {
            let session_manager = self.connections.session_manager.read(cx);
            (
                session_manager
                    .oxide_import_dialog
                    .as_ref()
                    .map(|dialog| dialog.presence.phase()),
                session_manager
                    .oxide_export_dialog
                    .as_ref()
                    .map(|dialog| dialog.presence.phase()),
                session_manager
                    .batch_add
                    .as_ref()
                    .map(|dialog| dialog.presence.phase()),
            )
        };
        let top_owner = ActiveWindowModalProjection {
            new_connection_open,
            local_shell_launcher_open: self.local_shell_launcher_open,
            sftp_presentation_open: self.sftp_presentation_request.is_some(),
            jump_server_open,
            host_key_challenge_open: self.connections.flow.read(cx).has_host_key_challenge(),
            keyboard_interactive_challenge_open: self
                .connections
                .flow
                .read(cx)
                .has_keyboard_interactive_challenge(),
            ai_enable_phase,
            ai_provider_key_remove_phase,
            ai_provider_remove_phase,
            ai_safety_phase: self
                .ai
                .state
                .read(cx)
                .chat_ui()
                .safety_confirm_open
                .then_some(
                    self.ai
                        .state
                        .read(cx)
                        .chat_ui()
                        .safety_confirm_presence
                        .phase(),
                ),
            ai_summarize_phase: self
                .ai
                .state
                .read(cx)
                .chat_ui()
                .summarize_confirm_open
                .then_some(
                    self.ai
                        .state
                        .read(cx)
                        .chat_ui()
                        .summarize_confirm_presence
                        .phase(),
                ),
            ai_confirm,
            overlay_confirm: self.overlay.read(cx).confirm_owner_snapshot(),
            settings_data_directory_phase: settings_chrome.data_directory,
            remote_shell_integration_open: self
                .workspace_runtime
                .read(cx)
                .remote_shell_integration_confirm_open(),
            terminal_trigger_quick_command_open: self.terminal_trigger_quick_command_pending(),
            program_resume_open: self.pending_program_resume.is_some()
                && !self.app_lock.locked
                && !self.privacy_mode,
            cloud_sync_phase,
            tab_close_phase: self
                .tab_host
                .read(cx)
                .close_confirm_phase()
                .filter(|_| self.tab_host.read(cx).detached_close_dialog().is_none()),
            host_tools_modal: self.host_tools.read(cx).window_modal_snapshot(),
            host_redis_dialog,
            native_plugin_phase,
            tab_rename_open: self.tab_rename_dialog.is_some(),
            archive_command_open: self.archive_command.is_some(),
            ssh_tunnel_open: self.ssh_tunnels.form.is_some(),
            active_tab_modal: self.active_tab_window_modal_owner(cx),
            terminal_cast_player_open: self.terminal.read(cx).cast_player_open(),
            terminal_session_logs_open: self.terminal.read(cx).session_log_viewer_open(cx),
            theme_editor_phase: settings_chrome.theme_editor,
            settings_ssh_import_phase: settings_chrome.ssh_import,
            terminal_command_specs_editor_open: settings_chrome.command_specs,
            terminal_trigger_editor_open: settings_chrome.terminal_trigger_editor,
            semantic_scheme_editor_open: settings_chrome.semantic_scheme_editor
                && self
                    .settings_store
                    .settings()
                    .terminal
                    .active_custom_semantic_scheme()
                    .is_some(),
            highlight_rule_editor_open: settings_chrome.highlight_rule_editor_index.is_some_and(
                |index| {
                    index
                        < self
                            .settings_store
                            .settings()
                            .terminal
                            .effective_highlight_rules()
                            .len()
                },
            ),
            public_mcp_client_editor_open: settings_chrome
                .public_mcp_client
                .as_deref()
                .is_some_and(|client_ref| {
                    self.public_mcp
                        .clients()
                        .iter()
                        .any(|client| client.client_ref.as_str() == client_ref)
                }),
            quick_commands_manager_open: self.terminal.read(cx).quick_commands.manager_open(),
            ai_text_editor_open: self.settings_views.ai_text_editor.read(cx).is_open(),
            oxide_import_phase,
            oxide_export_phase,
            batch_add_phase,
            command_palette_open: self.command_palette.read(cx).is_open(),
            modern_ui_prompt_open: self.modern_ui_prompt_visible(),
            onboarding_open: self.onboarding.open
                && (!self.onboarding.disclaimer_accepted
                    || self
                        .active_content_tab(cx)
                        .is_some_and(|tab| tab.kind == TabKind::Onboarding)),
            shortcuts_open: self.shortcuts_modal.open,
            app_lock_dialog_open: self.app_lock.dialog.is_some(),
            mermaid_zoom_open: self.mermaid_zoom.as_ref().is_some_and(|state| {
                self.window_registry
                    .handle_for_role(window_registry::WindowRole::Main)
                    .is_some_and(|handle| handle.window_id() == state.window_id)
            }),
        }
        .top_owner();
        // The credential field is inline rather than a portal, so it may only
        // own keys when no blocking portal exists.
        top_owner.or_else(|| {
            self.redis_password_prompt_owns_keys(cx)
                .then_some(ActiveWindowModalOwner::HostRedisPassword)
        })
    }

    /// Mirrors the IME gate for `HostToolsTextInput::RedisPassword`: the field
    /// is rendered by the Host Tools sidebar panel, so keys stay in it only
    /// while that panel is mounted and shows the focused credential input.
    fn redis_password_prompt_owns_keys(&self, cx: &App) -> bool {
        let (password_focused, redis_active) = {
            let host_tools = self.host_tools.read(cx);
            (
                host_tools
                    .ui
                    .input_is_focused(connection_monitor::HostToolsTextInput::RedisPassword),
                host_tools.active_tool() == ContextSidebarTool::Redis,
            )
        };
        password_focused && redis_active && self.host_tools_visibility(cx).sidebar_is_visible()
    }

    fn active_tab_window_modal_owner(&self, cx: &App) -> Option<ActiveTabWindowModalSnapshot> {
        let visible = oxideterm_gpui_ui::motion::ExitPhase::Visible;
        // Match the root portal order before consulting the active tab.
        if self.session_manager_sidebar_visible()
            && self
                .active_content_tab(cx)
                .is_none_or(|tab| tab.kind != TabKind::SessionManager)
            && let Some(modal) = self.session_manager_modal_owner(cx)
        {
            return Some(modal);
        }
        if let Some(sftp) = self.embedded_sftp_sidebar_dialog_view(cx) {
            return Some(ActiveTabWindowModalSnapshot {
                kind: if sftp.preview_text_editor_visible() {
                    ActiveTabWindowModalKind::SftpEditor
                } else {
                    ActiveTabWindowModalKind::SftpDialog
                },
                phase: sftp.dialog_phase(),
            });
        }
        if self
            .active_ide_surface(cx)
            .is_some_and(|surface| surface.read(cx).has_modal())
        {
            return Some(ActiveTabWindowModalSnapshot {
                kind: ActiveTabWindowModalKind::Ide,
                phase: visible,
            });
        }
        let active_tab = self.active_content_tab(cx)?;
        match active_tab.kind {
            TabKind::Knowledge => {
                if self
                    .knowledge_input_owner(WorkspaceImeTarget::KnowledgeRename, cx)
                    .is_some()
                {
                    return Some(ActiveTabWindowModalSnapshot {
                        kind: ActiveTabWindowModalKind::KnowledgeRename,
                        phase: visible,
                    });
                }
                if self.knowledge_leave_confirmation_open(cx) {
                    return Some(ActiveTabWindowModalSnapshot {
                        kind: ActiveTabWindowModalKind::KnowledgeLeaveConfirmation,
                        phase: visible,
                    });
                }
                let ai = self.knowledge_page(cx).read(cx);
                if ai.knowledge_delete_confirm().is_some() {
                    return Some(ActiveTabWindowModalSnapshot {
                        kind: ActiveTabWindowModalKind::KnowledgeDelete,
                        phase: visible,
                    });
                }
                let main_window_id = self
                    .window_registry
                    .handle_for_role(window_registry::WindowRole::Main)
                    .map(|handle| handle.window_id());
                if main_window_id
                    .is_some_and(|window_id| ai.knowledge_document_dialog_owned_by(window_id))
                {
                    return Some(ActiveTabWindowModalSnapshot {
                        kind: ActiveTabWindowModalKind::KnowledgeDocumentCreate,
                        phase: ai.knowledge_document_dialog_phase(),
                    });
                }
                if ai.knowledge_create_dialog_open() {
                    return Some(ActiveTabWindowModalSnapshot {
                        kind: ActiveTabWindowModalKind::KnowledgeCollectionCreate,
                        phase: ai.knowledge_create_dialog_phase(),
                    });
                }
                None
            }
            TabKind::Settings => {
                let settings = &self.settings_views.window_chrome.read(cx).state;
                let ai = self.knowledge_page(cx).read(cx);
                if let Some(phase) = settings.release_history {
                    Some(ActiveTabWindowModalSnapshot {
                        kind: ActiveTabWindowModalKind::ReleaseHistory,
                        phase,
                    })
                } else if let Some(phase) = settings.vault_password {
                    Some(ActiveTabWindowModalSnapshot {
                        kind: ActiveTabWindowModalKind::VaultPassword,
                        phase,
                    })
                } else if let Some(phase) = settings.portable_password {
                    Some(ActiveTabWindowModalSnapshot {
                        kind: ActiveTabWindowModalKind::PortablePassword,
                        phase,
                    })
                } else if let Some(phase) = settings.managed_key {
                    Some(ActiveTabWindowModalSnapshot {
                        kind: ActiveTabWindowModalKind::ManagedKey,
                        phase,
                    })
                } else if let Some(phase) = settings.keybinding_reset {
                    Some(ActiveTabWindowModalSnapshot {
                        kind: ActiveTabWindowModalKind::KeybindingReset,
                        phase,
                    })
                } else if ai.knowledge_delete_confirm().is_some() {
                    Some(ActiveTabWindowModalSnapshot {
                        kind: ActiveTabWindowModalKind::KnowledgeDelete,
                        phase: visible,
                    })
                } else if self
                    .window_registry
                    .handle_for_role(window_registry::WindowRole::Main)
                    .is_some_and(|handle| ai.knowledge_document_dialog_owned_by(handle.window_id()))
                {
                    Some(ActiveTabWindowModalSnapshot {
                        kind: ActiveTabWindowModalKind::KnowledgeDocumentCreate,
                        phase: ai.knowledge_document_dialog_phase(),
                    })
                } else if ai.knowledge_create_dialog_open() {
                    Some(ActiveTabWindowModalSnapshot {
                        kind: ActiveTabWindowModalKind::KnowledgeCollectionCreate,
                        phase: ai.knowledge_create_dialog_phase(),
                    })
                } else if self.settings_workspace.read(cx).ai_mcp.draft().is_some() {
                    Some(ActiveTabWindowModalSnapshot {
                        kind: ActiveTabWindowModalKind::AiMcpServer,
                        phase: self.settings_workspace.read(cx).ai_mcp.phase(),
                    })
                } else if settings.navigation_editor {
                    Some(ActiveTabWindowModalSnapshot {
                        kind: ActiveTabWindowModalKind::SettingsNavigationEditor,
                        phase: visible,
                    })
                } else {
                    None
                }
            }
            TabKind::SessionManager => self.session_manager_modal_owner(cx),
            TabKind::Forwards => {
                let forwarding = self.forwarding.read(cx).page_for(active_tab.id, cx)?;
                if forwarding.delete_confirm_open() {
                    Some(ActiveTabWindowModalSnapshot {
                        kind: ActiveTabWindowModalKind::ForwardDelete,
                        phase: visible,
                    })
                } else if forwarding.edit_form_open() {
                    Some(ActiveTabWindowModalSnapshot {
                        kind: ActiveTabWindowModalKind::ForwardEdit,
                        phase: forwarding.edit_form_phase(),
                    })
                } else {
                    None
                }
            }
            TabKind::Sftp => {
                let _scope = self.enter_sftp_surface(sftp::SftpSurfaceId::Tab(active_tab.id));
                let sftp = self.sftp_view().read(cx);
                sftp.dialog_is_open().then(|| ActiveTabWindowModalSnapshot {
                    kind: if sftp.preview_text_editor_visible() {
                        ActiveTabWindowModalKind::SftpEditor
                    } else {
                        ActiveTabWindowModalKind::SftpDialog
                    },
                    phase: sftp.dialog_phase(),
                })
            }
            TabKind::FileManager => self.file_manager.read(cx).dialog.is_some().then_some(
                ActiveTabWindowModalSnapshot {
                    kind: ActiveTabWindowModalKind::FileManagerDialog,
                    phase: visible,
                },
            ),
            _ => None,
        }
    }

    fn session_manager_modal_owner(&self, cx: &App) -> Option<ActiveTabWindowModalSnapshot> {
        let manager = self.connections.session_manager.read(cx);
        let kind = if manager.delete_confirm.is_some() {
            ActiveTabWindowModalKind::SessionManagerDelete
        } else if manager.show_group_manager {
            ActiveTabWindowModalKind::SessionManagerGroupManager
        } else {
            return None;
        };
        Some(ActiveTabWindowModalSnapshot {
            kind,
            phase: oxideterm_gpui_ui::motion::ExitPhase::Visible,
        })
    }

    pub(in crate::workspace) fn plugin_preview_owns_keyboard(
        &self,
        window: &Window,
        cx: &App,
    ) -> bool {
        let check = |view: &gpui::AnyView| {
            view.clone()
                .downcast::<plugin_preview::PluginFilePreview>()
                .is_ok_and(|preview| preview.read(cx).owns_keyboard(window, cx))
        };
        if self
            .file_manager
            .read(cx)
            .preview_plugin()
            .is_some_and(check)
        {
            return true;
        }
        if self.sftp_views().any(|sftp| {
            sftp.read(cx)
                .preview_plugin
                .as_ref()
                .is_some_and(|preview| check(&preview.view()))
        }) {
            return true;
        }
        self.ide_workspace.read(cx).surfaces().any(|surface| {
            surface
                .read(cx)
                .active_plugin_preview_view()
                .is_some_and(|view| check(&view))
        })
    }

    /// Routes the key only to the top rendered modal and always consumes it so
    /// background inputs, terminals, and shortcuts cannot observe it.
    pub(in crate::workspace) fn capture_active_window_modal_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(owner) = self.active_window_modal_owner(cx) else {
            return false;
        };
        if matches!(
            owner,
            ActiveWindowModalOwner::ActiveTabWindowModal {
                kind: ActiveTabWindowModalKind::FileManagerDialog
                    | ActiveTabWindowModalKind::SftpDialog,
                ..
            }
        ) && owner.phase() == oxideterm_gpui_ui::motion::ExitPhase::Visible
            && self.plugin_preview_owns_keyboard(window, cx)
        {
            // Yield keys directly to the focused LineField / TextEditorView inside
            // the plugin preview (for example, PDF zoom input or hex offset jump);
            // the modal-owner guard still blocks background workspace routing.
            return false;
        }
        if matches!(
            owner,
            ActiveWindowModalOwner::ActiveTabWindowModal {
                kind: ActiveTabWindowModalKind::FileManagerDialog,
                ..
            }
        ) && owner.phase() == oxideterm_gpui_ui::motion::ExitPhase::Visible
            && event.keystroke.key != "escape"
            && self
                .file_manager
                .read(cx)
                .preview_editor()
                .is_some_and(|editor| editor.read(cx).contains_focus(window, cx))
        {
            return false;
        }
        if matches!(
            owner,
            ActiveWindowModalOwner::ActiveTabWindowModal {
                kind: ActiveTabWindowModalKind::SftpEditor,
                ..
            }
        ) && owner.phase() == oxideterm_gpui_ui::motion::ExitPhase::Visible
            && self.handle_sftp_editor_search_key(event, window, cx)
        {
            return true;
        }
        if matches!(
            owner,
            ActiveWindowModalOwner::ActiveTabWindowModal {
                kind: ActiveTabWindowModalKind::Ide,
                ..
            }
        ) {
            return self.active_ide_surface(cx).is_some_and(|surface| {
                surface.update(cx, |surface, cx| {
                    surface.handle_modal_key(event, window, cx)
                        || !surface.focus_handle(cx).contains_focused(window, cx)
                })
            });
        }
        // Exiting search dialogs still own input until their backdrop is removed.
        // Route only their reopen shortcut; do not start a new IME composition.
        if owner == ActiveWindowModalOwner::CommandPalette
            && self.command_palette.read(cx).is_closing()
        {
            self.handle_command_palette_key(event, window, cx);
            return true;
        }
        if owner == ActiveWindowModalOwner::Shortcuts
            && self.shortcuts_modal.presence.phase()
                == oxideterm_gpui_ui::motion::ExitPhase::Exiting
        {
            self.handle_shortcuts_modal_key(event, cx);
            return true;
        }
        if owner == ActiveWindowModalOwner::QuickCommandsManager
            && self.quick_command_text_editor_focused(window, cx)
            && !matches!(event.keystroke.key.as_str(), "escape" | "tab")
        {
            return false;
        }
        if owner.phase() == oxideterm_gpui_ui::motion::ExitPhase::Visible
            && matches!(owner, ActiveWindowModalOwner::BatchAdd { .. })
            && self.batch_add_text_editor_focused(window, cx)
            && !matches!(event.keystroke.key.as_str(), "escape" | "tab")
        {
            // The focused template or data editor owns document keys; Escape
            // and tab stay on the modal route so the dialog can close or cycle.
            return false;
        }
        if owner == ActiveWindowModalOwner::NewConnection
            && self
                .plugin_entity
                .read(cx)
                .connections
                .form
                .as_ref()
                .is_some_and(|form| form.batch.is_some())
            && self.plugin_ui_state(cx).open_select.is_none()
        {
            let modifiers = &event.keystroke.modifiers;
            let ui = self.plugin_ui_state(cx);
            if event.keystroke.key == "tab"
                && !modifiers.control
                && !modifiers.alt
                && !modifiers.platform
                && (modifiers.shift
                    || !ui
                        .focused_text_area_context(window, cx)
                        .is_some_and(|context| {
                            matches!(context.control_kind.as_str(), "codeEditor" | "code-editor")
                        }))
            {
                self.clear_ime_selection();
                let handle = self.update_plugin_ui_state(cx, |ui| {
                    ui.advance_batch_focus(modifiers.shift, window, &self.focus_handle)
                });
                window.focus(&handle, cx);
                if self.plugin_ui_state(cx).focused_input.is_some() {
                    self.show_active_input_caret(cx);
                }
                self.connections.notify_form_input(cx);
                cx.notify();
                return true;
            }
            if matches!(event.keystroke.key.as_str(), "enter" | "space")
                && !modifiers.modified()
                && let Some(key) = ui.focused_batch_action(window)
            {
                if !event.is_held {
                    self.update_plugin_ui_state(cx, |ui| ui.activate_batch_action(key));
                    window.focus(&self.focus_handle, cx);
                    self.connections.notify_form_input(cx);
                    cx.notify();
                }
                return true;
            }
        }
        if owner == ActiveWindowModalOwner::NewConnection
            && self.plugin_entity.read(cx).connections.form.is_some()
            && event.keystroke.key != "escape"
            && self
                .plugin_ui_state(cx)
                .focused_text_area_context(window, cx)
                .is_some_and(|context| context.surface_kind == "connectionForm")
        {
            return false;
        }
        let route = owner.key_route(event.keystroke.key.as_str());
        if route.dispatch_owner.is_some() && owner.allows_modal_ime() {
            #[cfg(target_os = "macos")]
            if self.commit_modal_password_key(owner, &event.keystroke, window, cx) {
                return true;
            }
            if self.defer_active_ime_key(&event.keystroke, window, cx) {
                window.focus(&self.focus_handle, cx);
                // The root keeps background routing blocked while the top modal
                // receives committed text through the platform input pipeline.
                return false;
            }
            // Let a live composition finish first, then dismiss the variable menu before
            // a multiline trigger field can accept Enter as a newline.
            if owner == ActiveWindowModalOwner::TerminalTriggerEditor
                && self.handle_trigger_navigation(&event.keystroke, cx)
            {
                return true;
            }
            if self.handle_active_text_input_edit_shortcut(&event.keystroke, cx)
                || self.handle_active_text_input_delete_selection(&event.keystroke, cx)
                || self.handle_active_text_input_newline(&event.keystroke, cx)
                || self.handle_active_text_input_transpose(&event.keystroke, cx)
                || self.handle_active_text_input_navigation(&event.keystroke, cx)
            {
                // Editable controls inside the top modal own mutation and
                // navigation keys before modal-level Escape/Enter handling.
                return true;
            }
        }
        let Some(owner) = route.dispatch_owner else {
            if route.consumes_key() {
                return true;
            }
            // A document editor may yield only into its own focused subtree.
            return !match owner {
                ActiveWindowModalOwner::AiTextEditor => self
                    .settings_views
                    .ai_text_editor
                    .read(cx)
                    .owns_focus(window, cx),
                ActiveWindowModalOwner::ArchiveCommand => self
                    .archive_command
                    .as_ref()
                    .is_some_and(|p| p.editor.read(cx).contains_focus(window, cx)),
                ActiveWindowModalOwner::ActiveTabWindowModal {
                    kind: ActiveTabWindowModalKind::SftpEditor,
                    ..
                } => self
                    .embedded_sftp_sidebar_dialog_view(cx)
                    .unwrap_or_else(|| self.sftp_view().read(cx))
                    .preview_editor
                    .as_ref()
                    .is_some_and(|e| e.read(cx).contains_focus(window, cx)),
                _ => false,
            };
        };
        match owner {
            ActiveWindowModalOwner::NewConnection | ActiveWindowModalOwner::JumpServer => {
                if self.plugin_entity.read(cx).connections.form.is_some() {
                    if event.keystroke.key == "escape" {
                        self.close_plugin_connection_modal(window, cx);
                    }
                } else {
                    let _ = self.handle_new_connection_key(event, window, cx);
                }
            }
            ActiveWindowModalOwner::SftpPresentation => {
                if event.keystroke.key == "escape" {
                    self.sftp_presentation_request = None;
                    cx.notify();
                }
            }
            ActiveWindowModalOwner::LocalShellLauncher => {
                let _ = self.handle_local_shell_launcher_key(event, window, cx);
            }
            ActiveWindowModalOwner::HostKeyChallenge => {
                if event.keystroke.key.as_str() == "escape" {
                    self.cancel_host_key_challenge(cx);
                }
            }
            ActiveWindowModalOwner::KeyboardInteractiveChallenge => {
                let _ = self.handle_keyboard_interactive_key(event, window, cx);
            }
            ActiveWindowModalOwner::AiEnable { .. }
            | ActiveWindowModalOwner::AiProviderKeyRemove { .. }
            | ActiveWindowModalOwner::AiProviderRemove { .. } => {
                let _ = self.handle_ai_settings_confirm_key(event, cx);
            }
            ActiveWindowModalOwner::AiSafety { .. } => {
                let _ = self.handle_ai_safety_confirm_key(event, cx);
            }
            ActiveWindowModalOwner::AiSummarize { .. } => {
                let _ = self.handle_ai_summarize_confirm_key(event, cx);
            }
            ActiveWindowModalOwner::AiClearAll { .. }
            | ActiveWindowModalOwner::AiDeleteConversation { .. }
            | ActiveWindowModalOwner::AiDeleteMessage { .. } => {
                let _ = self.handle_ai_chat_confirm_key(event, cx);
            }
            ActiveWindowModalOwner::SettingsReset { .. }
            | ActiveWindowModalOwner::CommandHistoryClear { .. } => {
                let _ = self.handle_settings_reset_confirm_key(event, cx);
            }
            ActiveWindowModalOwner::SettingsDataDirectory { .. } => {
                let _ = self.handle_settings_data_directory_confirm_key(event, cx);
            }
            ActiveWindowModalOwner::RemoteShellIntegration => {
                let _ = self.handle_remote_shell_integration_confirm_key(event, cx);
            }
            ActiveWindowModalOwner::ArchiveCommand => {
                if event.keystroke.key == "escape" {
                    self.close_archive_command(window, cx);
                }
            }
            ActiveWindowModalOwner::SshTunnel => {
                let _ = self.handle_new_connection_key(event, window, cx);
            }
            ActiveWindowModalOwner::TerminalTriggerQuickCommand => {
                let _ = self.handle_terminal_trigger_quick_command_key(event, cx);
            }
            ActiveWindowModalOwner::ProgramResume => {
                let _ = self.handle_program_resume_confirm_key(event, window, cx);
            }
            ActiveWindowModalOwner::CloudSync { .. } => {
                let _ = self.handle_cloud_sync_confirm_key(event, cx);
            }
            ActiveWindowModalOwner::NodeDisconnect { .. } => {
                let _ = self.handle_node_disconnect_confirm_key(event, window, cx);
            }
            ActiveWindowModalOwner::TabClose { .. } => {
                let _ = self.handle_tab_close_confirm_key(event, window, cx);
            }
            ActiveWindowModalOwner::HostProcessConfirm { .. }
            | ActiveWindowModalOwner::HostPackageConfirm { .. }
            | ActiveWindowModalOwner::HostContainerConfirm { .. }
            | ActiveWindowModalOwner::HostContainerText
            | ActiveWindowModalOwner::HostContainerInput
            | ActiveWindowModalOwner::HostServiceConfirm { .. }
            | ActiveWindowModalOwner::HostServiceLogs
            | ActiveWindowModalOwner::HostTmuxConfirm { .. }
            | ActiveWindowModalOwner::HostTmuxInput
            | ActiveWindowModalOwner::HostMuxConfirm { .. }
            | ActiveWindowModalOwner::HostMuxInput
            | ActiveWindowModalOwner::HostMuxSudo
            | ActiveWindowModalOwner::HostMuxRead
            | ActiveWindowModalOwner::HostScheduleConfirm { .. }
            | ActiveWindowModalOwner::HostScheduleLogs => {
                let modal = self.host_tools.read(cx).window_modal_snapshot();
                if let Some(modal) = modal {
                    self.handle_host_tools_key(
                        HostToolsKeyRoute::WindowModal(modal),
                        event,
                        window,
                        cx,
                    );
                }
            }
            ActiveWindowModalOwner::HostRedisPassword
            | ActiveWindowModalOwner::HostRedisDialog(_) => {
                self.handle_host_tools_key(HostToolsKeyRoute::Redis, event, window, cx);
            }
            ActiveWindowModalOwner::NativePluginConfirm { .. } => {
                let _ = self.handle_native_plugin_confirm_key(event, cx);
            }
            ActiveWindowModalOwner::TabRename => {
                let _ = self.handle_tab_rename_dialog_key(event, window, cx);
            }
            ActiveWindowModalOwner::ActiveTabWindowModal { kind, .. } => {
                let _ = self.handle_active_tab_window_modal_key(kind, event, window, cx);
            }
            ActiveWindowModalOwner::TerminalCastPlayer => {
                if self.terminal.read(cx).cast_search_focused() {
                    self.handle_terminal_cast_search_key(event, cx);
                } else if event.keystroke.key.as_str() == "escape" {
                    self.close_terminal_cast_player(cx);
                }
            }
            ActiveWindowModalOwner::TerminalSessionLogs => {
                if event.keystroke.key.as_str() == "escape" {
                    self.close_terminal_session_log_viewer(cx);
                }
            }
            ActiveWindowModalOwner::ThemeEditor { .. } => {
                if event.keystroke.key.as_str() == "escape" {
                    self.close_theme_editor(cx);
                }
            }
            ActiveWindowModalOwner::SettingsSshConfigImport { .. } => {
                if event.keystroke.key.as_str() == "escape" {
                    self.close_settings_ssh_config_import_dialog(cx);
                }
            }
            ActiveWindowModalOwner::TerminalCommandSpecsEditor => {
                if event.keystroke.key.as_str() == "escape" {
                    self.close_terminal_command_specs_editor(cx);
                }
            }
            ActiveWindowModalOwner::TerminalTriggerEditor => {
                if event.keystroke.key.as_str() == "escape" {
                    if self
                        .settings_workspace
                        .read(cx)
                        .terminal_triggers
                        .scope_picker_open
                    {
                        self.close_terminal_trigger_scope_picker(cx);
                    } else {
                        self.close_terminal_trigger_editor(cx);
                    }
                }
            }
            ActiveWindowModalOwner::SemanticSchemeEditor => {
                if event.keystroke.key.as_str() == "escape" {
                    self.close_semantic_scheme_editor(cx);
                }
            }
            ActiveWindowModalOwner::HighlightRuleEditor => {
                if event.keystroke.key.as_str() == "escape" {
                    self.close_highlight_rule_editor(cx);
                }
            }
            ActiveWindowModalOwner::PublicMcpClientEditor => {
                if event.keystroke.key.as_str() == "escape" {
                    self.close_public_mcp_client_editor(cx);
                }
            }
            ActiveWindowModalOwner::QuickCommandsManager => {
                if self
                    .terminal
                    .read(cx)
                    .quick_commands
                    .category_delete_pending()
                {
                    match event.keystroke.key.as_str() {
                        "escape" => {
                            self.cancel_quick_command_category_delete(cx);
                        }
                        "enter" => {
                            self.confirm_quick_command_category_delete(cx);
                        }
                        _ => {}
                    }
                } else if self
                    .terminal
                    .read(cx)
                    .quick_commands
                    .focused_input()
                    .is_some()
                {
                    self.handle_quick_commands_key(event, window, cx);
                } else if event.keystroke.key.as_str() == "escape" {
                    self.close_quick_commands_manager(cx);
                }
            }
            ActiveWindowModalOwner::AiTextEditor => {
                if event.keystroke.key.as_str() == "escape" {
                    self.settings_views
                        .ai_text_editor
                        .update(cx, |editor, cx| editor.dismiss(cx));
                }
            }
            ActiveWindowModalOwner::OxideImport { .. } => {
                let _ = self.handle_oxide_import_modal_key(event, cx);
            }
            ActiveWindowModalOwner::OxideExport { .. } => {
                let _ = self.handle_oxide_export_modal_key(event, cx);
            }
            ActiveWindowModalOwner::BatchAdd { .. } => {
                if event.keystroke.key.as_str() == "escape" {
                    // Esc cancels inline naming, then the dropdowns, then the dialog.
                    let consumed =
                        self.connections
                            .session_manager
                            .update(cx, |session_manager, cx| {
                                let Some(dialog) = session_manager.batch_add.as_mut() else {
                                    return false;
                                };
                                if dialog.renaming_id.is_some() || dialog.new_template_naming {
                                    dialog.renaming_id = None;
                                    dialog.new_template_naming = false;
                                    dialog.rename_draft.clear();
                                    cx.notify();
                                    return true;
                                }
                                let open = dialog.template_menu_open || dialog.key_menu_open;
                                if open {
                                    dialog.template_menu_open = false;
                                    dialog.key_menu_open = false;
                                    cx.notify();
                                }
                                open
                            });
                    if !consumed {
                        self.begin_batch_add_dialog_exit(cx);
                    }
                }
            }
            ActiveWindowModalOwner::CommandPalette => {
                self.handle_command_palette_key(event, window, cx);
            }
            ActiveWindowModalOwner::ModernUiPrompt => {
                let _ = self.handle_modern_ui_prompt_key(event, cx);
            }
            ActiveWindowModalOwner::Onboarding => {
                let _ = self.handle_onboarding_key(event, cx);
            }
            ActiveWindowModalOwner::LegalNotice { .. } => {
                let _ = self.handle_help_legal_notice_key(event, cx);
            }
            ActiveWindowModalOwner::NativeUpdateReleaseNotes { .. } => {
                let _ = self.handle_native_update_release_notes_key(event, cx);
            }
            ActiveWindowModalOwner::Shortcuts => {
                self.handle_shortcuts_modal_key(event, cx);
            }
            ActiveWindowModalOwner::AppLockDialog => {
                let _ = self.handle_app_lock_dialog_key(event, cx);
            }
            ActiveWindowModalOwner::MermaidZoom => {
                if event.keystroke.key.as_str() == "escape" {
                    self.mermaid_zoom = None;
                    cx.notify();
                }
            }
        }
        route.consumes_key()
    }

    fn handle_active_tab_window_modal_key(
        &mut self,
        kind: ActiveTabWindowModalKind,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        match kind {
            ActiveTabWindowModalKind::Ide => self.active_ide_surface(cx).is_some_and(|surface| {
                surface.update(cx, |surface, cx| {
                    surface.handle_modal_key(event, window, cx)
                })
            }),
            ActiveTabWindowModalKind::KnowledgeRename => {
                self.handle_knowledge_input_key(event, window, cx)
            }
            ActiveTabWindowModalKind::KnowledgeLeaveConfirmation => {
                self.handle_knowledge_leave_confirmation_key(event, window, cx)
            }
            ActiveTabWindowModalKind::VaultPassword => {
                use oxideterm_gpui_settings_view::entity::VaultSettingsRequest;
                match event.keystroke.key.as_str() {
                    "enter" | "return" => {
                        self.handle_vault_settings_request(VaultSettingsRequest::Submit, cx)
                    }
                    "escape" => {
                        self.handle_vault_settings_request(VaultSettingsRequest::Cancel, cx)
                    }
                    "tab" => self.handle_vault_settings_request(
                        VaultSettingsRequest::CycleInput {
                            backwards: event.keystroke.modifiers.shift,
                        },
                        cx,
                    ),
                    _ => {}
                }
                true
            }
            ActiveTabWindowModalKind::ReleaseHistory => {
                use oxideterm_gpui_settings_view::entity::ReleaseHistoryRequest;
                let request = match event.keystroke.key.as_str() {
                    "escape" => Some(ReleaseHistoryRequest::Close),
                    "up" => Some(ReleaseHistoryRequest::SelectAdjacent { delta: -1 }),
                    "down" => Some(ReleaseHistoryRequest::SelectAdjacent { delta: 1 }),
                    _ => None,
                };
                if let Some(request) = request {
                    self.handle_release_history_request(request, cx);
                }
                true
            }
            ActiveTabWindowModalKind::PortablePassword => {
                if event.keystroke.key.as_str() == "escape" {
                    self.close_portable_password_change_dialog(cx);
                }
                true
            }
            ActiveTabWindowModalKind::ManagedKey => {
                if event.keystroke.key.as_str() == "escape" {
                    self.close_managed_key_dialog(cx);
                }
                true
            }
            ActiveTabWindowModalKind::KeybindingReset => {
                self.handle_keybinding_reset_confirm_key(event, cx)
            }
            ActiveTabWindowModalKind::KnowledgeDelete => {
                self.handle_knowledge_delete_confirm_key(event, cx)
            }
            ActiveTabWindowModalKind::KnowledgeDocumentCreate => {
                self.handle_knowledge_document_dialog_key(event, cx)
            }
            ActiveTabWindowModalKind::KnowledgeCollectionCreate => {
                self.handle_knowledge_collection_dialog_key(event, cx)
            }
            ActiveTabWindowModalKind::AiMcpServer => self.handle_ai_mcp_add_dialog_key(event, cx),
            ActiveTabWindowModalKind::SettingsNavigationEditor => {
                if event.keystroke.key.as_str() == "escape" {
                    self.close_settings_navigation_editor(cx);
                }
                true
            }
            ActiveTabWindowModalKind::SessionManagerGroupManager => {
                if self.handle_session_manager_basic_dialog_footer_key(event, cx) {
                    return true;
                }
                if event.keystroke.key.as_str() == "escape" {
                    if self
                        .connections
                        .session_manager
                        .read(cx)
                        .row_action_menu
                        .is_some()
                    {
                        self.close_session_row_menus(cx);
                    } else {
                        self.close_session_group_manager(cx);
                    }
                }
                true
            }
            ActiveTabWindowModalKind::SessionManagerDelete => {
                self.handle_session_manager_delete_confirm_key(event, cx)
            }
            ActiveTabWindowModalKind::ForwardEdit => self.handle_forward_edit_modal_key(event, cx),
            ActiveTabWindowModalKind::ForwardDelete => {
                self.handle_forward_delete_confirm_key(event, cx)
            }
            ActiveTabWindowModalKind::SftpEditor | ActiveTabWindowModalKind::SftpDialog => {
                self.handle_sftp_key(event, window, cx)
            }
            ActiveTabWindowModalKind::FileManagerDialog => self.handle_file_manager_key(event, cx),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const VISIBLE: oxideterm_gpui_ui::motion::ExitPhase =
        oxideterm_gpui_ui::motion::ExitPhase::Visible;
    const EXITING: oxideterm_gpui_ui::motion::ExitPhase =
        oxideterm_gpui_ui::motion::ExitPhase::Exiting;

    fn ai_clear_all() -> ai_state::AiChatConfirmOwnerSnapshot {
        ai_state::AiChatConfirmOwnerSnapshot {
            kind: ai_state::AiChatConfirmOwnerKind::ClearAll,
            phase: VISIBLE,
        }
    }

    fn settings_reset() -> overlay::WorkspaceOverlayConfirmOwnerSnapshot {
        overlay::WorkspaceOverlayConfirmOwnerSnapshot {
            kind: overlay::WorkspaceOverlayConfirmOwnerKind::SettingsReset,
            phase: VISIBLE,
        }
    }

    #[test]
    fn later_blocking_portals_win_across_the_complete_root_stack() {
        let projection = ActiveWindowModalProjection {
            new_connection_open: true,
            keyboard_interactive_challenge_open: true,
            ai_summarize_phase: Some(VISIBLE),
            settings_data_directory_phase: Some(VISIBLE),
            host_tools_modal: Some(connection_monitor::HostToolsWindowModalSnapshot::ScheduleLogs),
            native_plugin_phase: Some(VISIBLE),
            active_tab_modal: Some(ActiveTabWindowModalSnapshot {
                kind: ActiveTabWindowModalKind::ForwardDelete,
                phase: VISIBLE,
            }),
            terminal_cast_player_open: true,
            theme_editor_phase: Some(VISIBLE),
            settings_ssh_import_phase: Some(VISIBLE),
            oxide_export_phase: Some(VISIBLE),
            command_palette_open: true,
            ..Default::default()
        };
        assert_eq!(
            projection.top_owner(),
            Some(ActiveWindowModalOwner::CommandPalette)
        );
    }

    #[test]
    fn exiting_top_owner_remains_the_only_owner_until_unmounted() {
        let projection = ActiveWindowModalProjection {
            ai_confirm: Some(ai_clear_all()),
            tab_close_phase: Some(EXITING),
            ..Default::default()
        };
        let owner = projection.top_owner().expect("top modal owner");
        assert_eq!(owner, ActiveWindowModalOwner::TabClose { phase: EXITING });
        let route = owner.key_route("enter");
        assert!(route.consumes_key());
        assert_eq!(route.dispatch_owner, None);
    }

    #[test]
    fn exiting_active_tab_modal_blocks_lower_confirm_without_dispatching() {
        let projection = ActiveWindowModalProjection {
            overlay_confirm: Some(settings_reset()),
            active_tab_modal: Some(ActiveTabWindowModalSnapshot {
                kind: ActiveTabWindowModalKind::ForwardEdit,
                phase: EXITING,
            }),
            ..Default::default()
        };
        let owner = projection.top_owner().expect("active tab modal owner");
        assert_eq!(
            owner,
            ActiveWindowModalOwner::ActiveTabWindowModal {
                kind: ActiveTabWindowModalKind::ForwardEdit,
                phase: EXITING,
            }
        );
        let route = owner.key_route("escape");
        assert!(route.consumes_key());
        assert_eq!(route.dispatch_owner, None);
    }

    #[test]
    fn redis_dialogs_own_every_key_and_sit_above_the_host_tools_dialogs() {
        let viewer = ActiveWindowModalOwner::HostRedisDialog(HostRedisDialogKind::Value);
        let route = viewer.key_route("x");
        assert!(route.consumes_key());
        assert_eq!(route.dispatch_owner, Some(viewer));
        assert!(!viewer.allows_modal_ime());

        let editor = ActiveWindowModalOwner::HostRedisDialog(HostRedisDialogKind::CreateKey);
        assert!(editor.allows_modal_ime());

        let password = ActiveWindowModalOwner::HostRedisPassword;
        assert!(password.allows_modal_ime());
        assert!(password.key_route("a").consumes_key());
        assert_eq!(password.key_route("escape").dispatch_owner, Some(password));

        let projection = ActiveWindowModalProjection {
            host_tools_modal: Some(connection_monitor::HostToolsWindowModalSnapshot::ContainerText),
            host_redis_dialog: Some(HostRedisDialogKind::Delete),
            ..Default::default()
        };
        assert_eq!(
            projection.top_owner(),
            Some(ActiveWindowModalOwner::HostRedisDialog(
                HostRedisDialogKind::Delete
            ))
        );

        let projection = ActiveWindowModalProjection {
            host_redis_dialog: Some(HostRedisDialogKind::SetValue),
            host_tools_modal: Some(
                connection_monitor::HostToolsWindowModalSnapshot::ServiceConfirm(VISIBLE),
            ),
            ..Default::default()
        };
        assert_eq!(
            projection.top_owner(),
            Some(ActiveWindowModalOwner::HostServiceConfirm { phase: VISIBLE })
        );
    }

    #[test]
    fn ai_text_editor_yields_document_keys_but_captures_escape() {
        let owner = ActiveWindowModalOwner::AiTextEditor;

        for key in ["enter", "backspace", "left", "tab", "x"] {
            let route = owner.key_route(key);
            assert!(!route.consumes_key(), "{key} must reach the focused editor");
            assert_eq!(route.dispatch_owner, None);
        }

        let escape = owner.key_route("escape");
        assert!(escape.consumes_key());
        assert_eq!(escape.dispatch_owner, Some(owner));
    }

    #[test]
    fn sftp_editor_yields_document_keys_only_while_visible() {
        let visible_owner = ActiveWindowModalOwner::ActiveTabWindowModal {
            kind: ActiveTabWindowModalKind::SftpEditor,
            phase: VISIBLE,
        };

        for key in ["enter", "backspace", "left", "tab", "x"] {
            let route = visible_owner.key_route(key);
            assert!(!route.consumes_key(), "{key} must reach the focused editor");
            assert_eq!(route.dispatch_owner, None);
        }
        let escape = visible_owner.key_route("escape");
        assert!(escape.consumes_key());
        assert_eq!(escape.dispatch_owner, Some(visible_owner));

        let exiting_owner = ActiveWindowModalOwner::ActiveTabWindowModal {
            kind: ActiveTabWindowModalKind::SftpEditor,
            phase: EXITING,
        };
        let exiting_key = exiting_owner.key_route("x");
        assert!(exiting_key.consumes_key());
        assert_eq!(exiting_key.dispatch_owner, None);
    }

    #[test]
    fn settings_editor_modals_allow_ime_and_capture_escape_above_command_specs() {
        for (projection, expected) in [
            (
                ActiveWindowModalProjection {
                    terminal_command_specs_editor_open: true,
                    terminal_trigger_editor_open: true,
                    ..Default::default()
                },
                ActiveWindowModalOwner::TerminalTriggerEditor,
            ),
            (
                ActiveWindowModalProjection {
                    terminal_trigger_editor_open: true,
                    semantic_scheme_editor_open: true,
                    ..Default::default()
                },
                ActiveWindowModalOwner::SemanticSchemeEditor,
            ),
            (
                ActiveWindowModalProjection {
                    semantic_scheme_editor_open: true,
                    highlight_rule_editor_open: true,
                    ..Default::default()
                },
                ActiveWindowModalOwner::HighlightRuleEditor,
            ),
            (
                ActiveWindowModalProjection {
                    highlight_rule_editor_open: true,
                    public_mcp_client_editor_open: true,
                    ..Default::default()
                },
                ActiveWindowModalOwner::PublicMcpClientEditor,
            ),
        ] {
            let owner = projection.top_owner().expect("settings modal owner");
            assert_eq!(owner, expected);
            assert!(owner.allows_modal_ime(), "{owner:?} must allow IME");
            let escape = owner.key_route("escape");
            assert!(escape.consumes_key());
            assert_eq!(escape.dispatch_owner, Some(owner));
        }
    }
}
