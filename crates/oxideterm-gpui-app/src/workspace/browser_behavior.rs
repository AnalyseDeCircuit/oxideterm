pub(crate) use oxideterm_gpui_ui::context_menu::clamp_context_menu_position;

use super::WorkspaceApp;
use gpui::Context;

pub(crate) use oxideterm_gpui_ui::select::{
    BrowserFocusOrigin, BrowserSelectKeyDirection, browser_select_next_index,
    close_browser_trigger_select,
};

pub(crate) use oxideterm_gpui_ui::confirm::{
    ModalFooterInputKeyAction, ModalFooterKeyAction, modal_footer_input_key_action,
    modal_footer_key_action,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum BrowserPointerCaptureOwner {
    SidebarResize,
    EmbeddedSftpSidebarResize,
    AiSidebarResize,
    SftpPaneResize,
    SftpQueueResize,
    TerminalCommandSenderResize,
    TerminalQuickCommandsResize,
    PaneSplitter,
    SettingsSlider,
    TerminalCastSeekbar,
    TextSelection,
    SftpFileDrag,
    TabDrag,
}

#[derive(Clone, Copy, Debug, Default)]
struct BrowserPointerCaptureState {
    sidebar_resizing: bool,
    embedded_sftp_sidebar_resizing: bool,
    ai_sidebar_resizing: bool,
    sftp_pane_resizing: bool,
    sftp_queue_resizing: bool,
    terminal_command_sender_resizing: bool,
    terminal_quick_commands_resizing: bool,
    pane_splitter_dragging: bool,
    settings_slider_dragging: bool,
    terminal_cast_seekbar_dragging: bool,
    text_selection_dragging: bool,
    sftp_file_dragging: bool,
    tab_dragging: bool,
}

pub(crate) fn pointer_capture_needs_workspace_overlay(owner: BrowserPointerCaptureOwner) -> bool {
    // Structural resizes and thin scrollbars must keep receiving movement after
    // the pointer crosses terminal, list, or selectable-text event owners.
    matches!(
        owner,
        BrowserPointerCaptureOwner::SidebarResize
            | BrowserPointerCaptureOwner::EmbeddedSftpSidebarResize
            | BrowserPointerCaptureOwner::AiSidebarResize
            | BrowserPointerCaptureOwner::SftpPaneResize
            | BrowserPointerCaptureOwner::SftpQueueResize
            | BrowserPointerCaptureOwner::TerminalCommandSenderResize
            | BrowserPointerCaptureOwner::TerminalQuickCommandsResize
            | BrowserPointerCaptureOwner::TabDrag
    )
}

impl WorkspaceApp {
    pub(super) fn browser_pointer_capture_owner(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<BrowserPointerCaptureOwner> {
        let sftp = self.sftp_view().read(cx);
        resolve_browser_pointer_capture_owner(BrowserPointerCaptureState {
            sidebar_resizing: self.rails.left.resizing(),
            embedded_sftp_sidebar_resizing: self.embedded_sftp_sidebar_resizing,
            ai_sidebar_resizing: self.rails.right.resizing(),
            sftp_pane_resizing: sftp.pane_resize_active(),
            sftp_queue_resizing: sftp.queue_resize_active(),
            terminal_command_sender_resizing: self.terminal_command_sender.read(cx).is_resizing(),
            terminal_quick_commands_resizing: self
                .terminal
                .read(cx)
                .quick_commands
                .panel
                .is_resizing(),
            pane_splitter_dragging: self.split_drag.is_some() || self.group_resize.is_some(),
            settings_slider_dragging: self.settings_workspace.read(cx).slider_drag().is_some(),
            terminal_cast_seekbar_dragging: self.terminal.read(cx).cast_seek_dragging(),
            text_selection_dragging: self.ime_drag_selection.is_some(),
            sftp_file_dragging: sftp.has_drag_capture(),
            tab_dragging: self.drag_strip(cx).read(cx).state.drag.is_some(),
        })
    }
}

fn resolve_browser_pointer_capture_owner(
    state: BrowserPointerCaptureState,
) -> Option<BrowserPointerCaptureOwner> {
    // Browser pointer capture has a single active owner. The order below favors
    // structural resize handles over content drags because resize gestures must
    // keep winning even when the cursor crosses selectable text or list rows.
    if state.sidebar_resizing {
        Some(BrowserPointerCaptureOwner::SidebarResize)
    } else if state.embedded_sftp_sidebar_resizing {
        Some(BrowserPointerCaptureOwner::EmbeddedSftpSidebarResize)
    } else if state.ai_sidebar_resizing {
        Some(BrowserPointerCaptureOwner::AiSidebarResize)
    } else if state.sftp_pane_resizing {
        Some(BrowserPointerCaptureOwner::SftpPaneResize)
    } else if state.sftp_queue_resizing {
        Some(BrowserPointerCaptureOwner::SftpQueueResize)
    } else if state.terminal_quick_commands_resizing {
        Some(BrowserPointerCaptureOwner::TerminalQuickCommandsResize)
    } else if state.terminal_command_sender_resizing {
        Some(BrowserPointerCaptureOwner::TerminalCommandSenderResize)
    } else if state.pane_splitter_dragging {
        Some(BrowserPointerCaptureOwner::PaneSplitter)
    } else if state.settings_slider_dragging {
        Some(BrowserPointerCaptureOwner::SettingsSlider)
    } else if state.terminal_cast_seekbar_dragging {
        Some(BrowserPointerCaptureOwner::TerminalCastSeekbar)
    } else if state.text_selection_dragging {
        Some(BrowserPointerCaptureOwner::TextSelection)
    } else if state.sftp_file_dragging {
        Some(BrowserPointerCaptureOwner::SftpFileDrag)
    } else if state.tab_dragging {
        Some(BrowserPointerCaptureOwner::TabDrag)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::{
        BrowserPointerCaptureOwner, BrowserPointerCaptureState,
        pointer_capture_needs_workspace_overlay, resolve_browser_pointer_capture_owner,
    };

    #[test]
    fn pointer_capture_owner_follows_priority_and_active_gesture() {
        let cases = [
            (BrowserPointerCaptureState::default(), None),
            (
                BrowserPointerCaptureState {
                    sidebar_resizing: true,
                    text_selection_dragging: true,
                    sftp_file_dragging: true,
                    ..BrowserPointerCaptureState::default()
                },
                Some(BrowserPointerCaptureOwner::SidebarResize),
            ),
            (
                BrowserPointerCaptureState {
                    terminal_quick_commands_resizing: true,
                    ..BrowserPointerCaptureState::default()
                },
                Some(BrowserPointerCaptureOwner::TerminalQuickCommandsResize),
            ),
            (
                BrowserPointerCaptureState {
                    terminal_command_sender_resizing: true,
                    ..BrowserPointerCaptureState::default()
                },
                Some(BrowserPointerCaptureOwner::TerminalCommandSenderResize),
            ),
            (
                BrowserPointerCaptureState {
                    sftp_file_dragging: true,
                    tab_dragging: true,
                    ..BrowserPointerCaptureState::default()
                },
                Some(BrowserPointerCaptureOwner::SftpFileDrag),
            ),
        ];

        for (state, expected) in cases {
            assert_eq!(resolve_browser_pointer_capture_owner(state), expected);
        }
    }

    #[test]
    fn pointer_capture_overlay_covers_structural_and_scrollbar_drags() {
        assert!(pointer_capture_needs_workspace_overlay(
            BrowserPointerCaptureOwner::SidebarResize
        ));
        assert!(pointer_capture_needs_workspace_overlay(
            BrowserPointerCaptureOwner::EmbeddedSftpSidebarResize
        ));
        assert!(pointer_capture_needs_workspace_overlay(
            BrowserPointerCaptureOwner::AiSidebarResize
        ));
        assert!(pointer_capture_needs_workspace_overlay(
            BrowserPointerCaptureOwner::SftpPaneResize
        ));
        assert!(pointer_capture_needs_workspace_overlay(
            BrowserPointerCaptureOwner::SftpQueueResize
        ));
        assert!(pointer_capture_needs_workspace_overlay(
            BrowserPointerCaptureOwner::TerminalCommandSenderResize
        ));
        assert!(pointer_capture_needs_workspace_overlay(
            BrowserPointerCaptureOwner::TerminalQuickCommandsResize
        ));
        assert!(pointer_capture_needs_workspace_overlay(
            BrowserPointerCaptureOwner::TabDrag
        ));
        assert!(!pointer_capture_needs_workspace_overlay(
            BrowserPointerCaptureOwner::TextSelection
        ));
        assert!(!pointer_capture_needs_workspace_overlay(
            BrowserPointerCaptureOwner::SftpFileDrag
        ));
    }
}
