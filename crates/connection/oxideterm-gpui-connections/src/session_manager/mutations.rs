use gpui::Context;
use oxideterm_connections::ConnectionStore;
use oxideterm_i18n::I18n;
use oxideterm_terminal_triggers::SavedConnectionKind;

use super::{
    SessionManagerRowActionTarget as Row, SessionManagerSelectionTarget as Target,
    SessionManagerState, connections_deleted_label,
};

impl SessionManagerState {
    pub fn request_row_delete(
        &mut self,
        target: Row,
        store: &ConnectionStore,
        cx: &mut Context<Self>,
    ) {
        let name = match &target {
            Row::Connection(id) => store.get(id).map(|p| &p.name),
            Row::Serial(id) => store
                .serial_profiles()
                .iter()
                .find(|p| p.id == *id)
                .map(|p| &p.name),
            Row::Container(id) => store.get_container_profile(id).map(|p| &p.name),
            Row::Sqlite(id) => store.get_sqlite_profile(id).map(|p| &p.name),
            Row::Ble(id) => store
                .ble_profiles()
                .iter()
                .find(|p| p.id == *id)
                .map(|p| &p.name),
            Row::LocalTerminal(id) => store
                .local_terminal_profiles()
                .iter()
                .find(|p| p.id == *id)
                .map(|p| &p.name),
            Row::Telnet(id) => store
                .telnet_profiles()
                .iter()
                .find(|p| p.id == *id)
                .map(|p| &p.name),
            Row::Mosh(id) => store.get_mosh_profile(id).map(|p| &p.name),
            Row::Et(id) => store.get_et_profile(id).map(|p| &p.name),
            Row::StandaloneSftp(id) => store.get_standalone_sftp_profile(id).map(|p| &p.name),
            Row::RemoteDesktop(id) => store.get_remote_desktop_profile(id).map(|p| &p.name),
            _ => None,
        };
        self.request_display_delete(target, name.cloned(), cx);
    }

    pub fn finish_single_delete(
        &mut self,
        target: Target,
        result: anyhow::Result<bool>,
        i18n: &I18n,
        cx: &mut Context<Self>,
    ) -> bool {
        let (success, failure) = match &target {
            Target::Connection(_) => ("sessionManager.toast.connection_deleted", ""),
            Target::Serial(_) => (
                "sessionManager.serial_profiles.delete",
                "sessionManager.serial_profiles.delete_failed",
            ),
            Target::Container(_) => (
                "sessionManager.container_profiles.delete",
                "sessionManager.container_profiles.delete_failed",
            ),
            Target::Sqlite(_) => (
                "sessionManager.sqlite_profiles.delete",
                "sessionManager.sqlite_profiles.delete_failed",
            ),
            Target::Ble(_) => (
                "sessionManager.ble_profiles.delete",
                "sessionManager.ble_profiles.delete_failed",
            ),
            Target::LocalTerminal(_) => (
                "sessionManager.local_terminal_profiles.delete",
                "sessionManager.local_terminal_profiles.delete_failed",
            ),
            Target::Telnet(_) => (
                "sessionManager.telnet_profiles.delete",
                "sessionManager.telnet_profiles.delete_failed",
            ),
            Target::Mosh(_) => (
                "sessionManager.mosh_profiles.delete",
                "sessionManager.mosh_profiles.delete_failed",
            ),
            Target::Et(_) => (
                "sessionManager.et_profiles.delete",
                "sessionManager.et_profiles.delete_failed",
            ),
            Target::StandaloneSftp(_) => (
                "sessionManager.standalone_sftp_profiles.delete",
                "sessionManager.standalone_sftp_profiles.delete_failed",
            ),
            Target::RemoteDesktop(_) => (
                "sessionManager.remote_desktop_profiles.delete",
                "sessionManager.remote_desktop_profiles.delete_failed",
            ),
            _ => return false,
        };
        let changed = matches!(result, Ok(true));
        if changed {
            self.selected_items.remove(&target);
        }
        let status = match result {
            Ok(true) => i18n.t(success),
            Ok(false) => i18n.t(failure),
            Err(error) if failure.is_empty() => error.to_string(),
            Err(error) => format!("{}: {error}", i18n.t(failure)),
        };
        self.status = Some(status);
        cx.notify();
        changed
    }

    pub fn finish_batch_delete(&mut self, deleted: usize, i18n: &I18n, cx: &mut Context<Self>) {
        self.selected_items.clear();
        self.multi_select_mode = false;
        self.selection_anchor = None;
        self.show_batch_move = false;
        self.status = (deleted > 0).then(|| connections_deleted_label(i18n, deleted));
        cx.notify();
    }
}

impl Target {
    pub fn deletion(&self) -> Option<(oxideterm_connections::ProfileKind, &str)> {
        use oxideterm_connections::ProfileKind;
        Some(match self {
            Self::Tunnel(_) => return None,
            Self::Connection(id) => (ProfileKind::Connection, id),
            Self::Serial(id) => (ProfileKind::Serial, id),
            Self::Container(id) => (ProfileKind::Container, id),
            Self::Ble(id) => (ProfileKind::Ble, id),
            Self::Telnet(id) => (ProfileKind::Telnet, id),
            Self::Mosh(id) => (ProfileKind::Mosh, id),
            Self::Et(id) => (ProfileKind::Et, id),
            Self::StandaloneSftp(id) => (ProfileKind::StandaloneSftp, id),
            Self::RemoteDesktop(id) => (ProfileKind::RemoteDesktop, id),
            Self::Ftp(id) => (ProfileKind::Ftp, id),
            Self::Plugin(id) => (ProfileKind::Plugin, id),
            Self::LocalTerminal(id) => (ProfileKind::LocalTerminal, id),
            Self::Sqlite(id) => (ProfileKind::Sqlite, id),
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SavedConsoleProfileKind {
    Telnet,
    Mosh,
    Et,
    Serial,
}

impl SavedConsoleProfileKind {
    pub fn connection_kind(self) -> SavedConnectionKind {
        match self {
            Self::Telnet => SavedConnectionKind::Telnet,
            Self::Mosh => SavedConnectionKind::Mosh,
            Self::Et => SavedConnectionKind::Et,
            Self::Serial => SavedConnectionKind::Serial,
        }
    }
}

impl Target {
    pub fn console_history(&self) -> Option<(SavedConsoleProfileKind, &str)> {
        Some(match self {
            Self::Serial(id) => (SavedConsoleProfileKind::Serial, id),
            Self::Telnet(id) => (SavedConsoleProfileKind::Telnet, id),
            Self::Mosh(id) => (SavedConsoleProfileKind::Mosh, id),
            Self::Et(id) => (SavedConsoleProfileKind::Et, id),
            _ => return None,
        })
    }
}
