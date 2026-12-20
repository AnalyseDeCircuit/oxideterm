use oxideterm_gpui_command_sender::toolbar::TERMINAL_COMMAND_TOOLBAR_HEIGHT;

use super::actions::TerminalBroadcastMenuPlacement;
use super::ime::WorkspaceImeTarget;
use super::terminal_git::TerminalGitPanelSection;
use super::*;
use oxideterm_connections::{LOCAL_SHELL_PRIVILEGE_CONNECTION_ID, SSH_COMMON_PRIVILEGE_SCOPE_ID};
use oxideterm_environment::CurrentDirectoryScope;
use oxideterm_gpui_ui::button::IconButtonOptions;
use oxideterm_gpui_ui::context_menu::{
    ContextMenuActionableStyle, context_menu_pointer_event_boundary,
};
use oxideterm_gpui_ui::text_input::{
    TextInputView, text_input_anchor_probe, text_input_with_viewport_and_ghost_text,
};
use oxideterm_gpui_ui::{CommandPanelOptions, command_panel};

pub(in crate::workspace) mod completion;

mod bar;
mod highlight;
mod history;
mod panels;
mod privilege;
mod sender;

struct ToolWindow(gpui::WeakEntity<WorkspaceApp>);

pub(in crate::workspace) use history::{SavedConsoleProfileKind, delete_saved_console_profile};
pub(in crate::workspace) const TERMINAL_SYNC_HEADER_HEIGHT: f32 = 26.0;
pub(super) use oxideterm_gpui_terminal_tools::privilege::PrivilegeCredentialPicker;
use oxideterm_gpui_terminal_tools::privilege::*;
pub(super) struct PendingPrivilegeTotp {
    pub(super) pane_id: PaneId,
    pub(super) session_id: TerminalSessionId,
    pub(super) totp_credential_id: String,
    pub(super) first_prompt_text: String,
    pub(super) second_factor_patterns: Vec<String>,
    pub(super) second_factor_user_hint: Option<String>,
    pub(super) expires_at: std::time::Instant,
    pub(super) require_click_to_send: bool,
}
