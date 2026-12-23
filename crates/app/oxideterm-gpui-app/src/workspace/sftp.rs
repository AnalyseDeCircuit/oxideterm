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
    RemoteSftpListing, SftpFileType, TransferDirection as SftpTransferDirection,
    TransferProtocol as RemoteTransferProtocol, browser_files::parent_path,
};
pub(in crate::workspace) mod bookmarks;
pub(in crate::workspace) mod console;
pub(super) mod ftp;
pub(super) use oxideterm_gpui_sftp::native_video;

pub(super) use oxideterm_gpui_sftp::SftpPane;
pub(super) use oxideterm_gpui_sftp::native::{
    DedicatedSftpRouteSlot, SftpRemoteBackend, SftpSurfaceLease, StandaloneSftpRuntime,
    StandaloneSftpTabBinding,
};
use oxideterm_gpui_sftp::native::{
    SftpRoutes, SftpWorkers, configured_transfer_protocol, load_remote_sftp_completion_listing,
    sftp_terminal_directory_pane,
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
    fn active_connection_id(&self, id: &SftpRemoteId) -> Option<String> {
        match id {
            SftpRemoteId::Node(node_id) => self.node_router.connection_id_for_node(node_id),
            SftpRemoteId::Standalone(endpoint_id) => self
                .standalone_sftp_sessions
                .get(endpoint_id)
                .map(|runtime| runtime.connection_id.clone()),
            SftpRemoteId::Ftp(_) | SftpRemoteId::Container(_) => None,
        }
    }
    fn lease_elevation_consumer(&self, id: &SftpRemoteId) -> Option<Arc<ConnectionConsumerLease>> {
        let connection_id = self.active_connection_id(id)?;
        let consumer_id = match id {
            SftpRemoteId::Node(node_id) => {
                format!("sftp-elevated:{}:{}", node_id.0, uuid::Uuid::new_v4())
            }
            SftpRemoteId::Standalone(endpoint_id) => {
                format!(
                    "sftp-elevated-standalone:{endpoint_id}:{}",
                    uuid::Uuid::new_v4()
                )
            }
            SftpRemoteId::Ftp(_) | SftpRemoteId::Container(_) => return None,
        };
        self.ssh_registry
            .lease_consumer(
                &connection_id,
                oxideterm_ssh::ConnectionConsumer::Sftp(consumer_id),
            )
            .map(Arc::new)
    }
}
impl WorkspaceApp {
    fn sftp_workers_normal(&self) -> SftpWorkers<'_> {
        SftpWorkers {
            routes: self,
            runtime: &self.forwarding_runtime,
            transfers: &self.sftp_transfer_manager,
            progress: &self.sftp_progress_store,
            connection_store: &self.connection_store,
            preference: self.settings_store.settings().sftp.transfer_protocol,
            i18n: &self.i18n,
            remote_elevated: None,
            pair_primary_elevated: None,
        }
    }

    fn sftp_workers(&self, cx: &App) -> SftpWorkers<'_> {
        let (remote_elevated, pair_primary_elevated) = {
            let sftp = self.sftp_view().read(cx);
            (
                sftp.remote_elevated_handle.clone(),
                sftp.pair_primary_elevated_handle.clone(),
            )
        };
        SftpWorkers {
            routes: self,
            runtime: &self.forwarding_runtime,
            transfers: &self.sftp_transfer_manager,
            progress: &self.sftp_progress_store,
            connection_store: &self.connection_store,
            preference: self.settings_store.settings().sftp.transfer_protocol,
            i18n: &self.i18n,
            remote_elevated,
            pair_primary_elevated,
        }
    }

    pub(in crate::workspace::sftp) fn sftp_pane_backend(
        &self,
        pane: SftpPane,
        remote_id: &SftpRemoteId,
        cx: &App,
    ) -> Option<SftpRemoteBackend> {
        if let Some(handle) = self.sftp_view().read(cx).pane_elevated_handle(pane) {
            let active_connection_id = self.active_connection_id(remote_id);
            if handle.is_alive_for(remote_id, active_connection_id.as_deref()) {
                return Some(SftpRemoteBackend::Elevated { handle });
            }
        }
        self.sftp_remote_backend(remote_id)
    }
}

#[derive(Clone, Debug)]
pub(super) struct SftpPresentationRequest {
    sidebar_generation: Option<u64>,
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
