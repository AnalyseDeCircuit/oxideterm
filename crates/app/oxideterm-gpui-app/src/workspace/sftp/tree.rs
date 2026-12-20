use super::*;

impl WorkspaceApp {
    pub(in crate::workspace::sftp) fn sftp_tree_mode(&self, cx: &App) -> bool {
        self.sftp_view().read(cx).tree_mode(
            self.settings_store.settings().sftp.sidebar_view_mode
                == oxideterm_settings::SftpSidebarViewMode::Tree,
        )
    }
}
