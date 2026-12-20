use super::ime::WorkspaceImeTarget;
use super::*;
use gpui::{Entity, PathPromptOptions, SharedString, Subscription, prelude::*};
use oxideterm_gpui_sftp::*;
pub(super) use oxideterm_gpui_sftp::{
    SftpDialog, SftpInput, SftpRemoteId, SftpSurfaceId, SftpTransferState, SftpWorkspaceEntity,
    SftpWorkspaceEvent,
};
use oxideterm_preview::TextLineEnding;
pub(super) use oxideterm_sftp::SftpFileEntry;
use oxideterm_sftp::{
    RemoteSftpListing, SftpFileType, StoredTransferProgress,
    TransferDirection as SftpTransferDirection, TransferProtocol as RemoteTransferProtocol,
    browser_files::parent_path,
};
pub(in crate::workspace) mod bookmarks;
pub(in crate::workspace) mod console;
pub(super) mod ftp;
pub(super) use oxideterm_gpui_sftp::native_video;

pub(super) use oxideterm_gpui_sftp::SftpPane;
use oxideterm_gpui_sftp::native::{
    DedicatedSftpConnectionSlot, SftpRoutes, SftpWorkers, configured_transfer_protocol,
    load_remote_sftp_completion_listing, load_remote_sftp_listing, sftp_terminal_directory_pane,
};
pub(super) use oxideterm_gpui_sftp::native::{
    DedicatedSftpRouteSlot, SftpRemoteBackend, SftpSurfaceLease, StandaloneSftpRuntime,
    StandaloneSftpTabBinding,
};
use oxideterm_sftp::join_remote_path as join_sftp_path;
impl SftpRoutes for WorkspaceApp {
    fn backend(&self, id: &SftpRemoteId) -> Option<SftpRemoteBackend> {
        self.sftp_remote_backend(id)
    }
    fn transfer_backend(
        &self,
        id: &SftpRemoteId,
        transfer_id: &str,
    ) -> Option<(SftpRemoteBackend, Option<ConnectionConsumerLease>)> {
        self.acquire_sftp_transfer_backend(id, transfer_id)
    }
}
impl WorkspaceApp {
    fn sftp_workers(&self) -> SftpWorkers<'_> {
        SftpWorkers {
            routes: self,
            runtime: &self.forwarding_runtime,
            transfers: &self.sftp_transfer_manager,
            progress: &self.sftp_progress_store,
            connection_store: &self.connection_store,
            preference: self.settings_store.settings().sftp.transfer_protocol,
            i18n: &self.i18n,
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct SftpPresentationRequest {
    node_id: NodeId,
    remote_path: Option<String>,
}

mod actions;
mod dialogs;
#[cfg(test)]
mod file_list;

mod layout;
mod runtime;
mod surface;
mod tree;
pub(super) mod views;
