use super::*;
pub(in crate::workspace) use oxideterm_sftp::FtpRuntime;

impl WorkspaceApp {
    pub(super) fn transfer_protocol_for_remote(
        &self,
        remote_id: &SftpRemoteId,
    ) -> RemoteTransferProtocol {
        if let SftpRemoteId::Ftp(id) = remote_id {
            return self
                .ftp_sessions
                .get(id)
                .map_or(RemoteTransferProtocol::Ftp, |runtime| {
                    runtime.transfer_protocol()
                });
        }
        if matches!(remote_id, SftpRemoteId::Container(_)) {
            return RemoteTransferProtocol::Container;
        }
        configured_transfer_protocol(self.settings_store.settings().sftp.transfer_protocol)
    }
}
