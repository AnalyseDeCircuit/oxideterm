// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Desktop transport leases and workers. Browser views never acquire an SSH session.
use super::*;
use oxideterm_connections::{ConnectionStore, SshChannelStrategy};
use oxideterm_environment::CurrentDirectoryScope;
use oxideterm_i18n::I18n;
use oxideterm_sftp::{
    MutationSession, ProgressStore, SftpError, SftpSession, SftpTransferGuard, SftpTransferManager,
};
use oxideterm_ssh::{
    ConnectionConsumer, ConnectionConsumerLease, ConnectionState, DedicatedConnectionLease,
    ManagedKeyResolver, NodeRouter, SshConnectionHandle, SshPromptHandler,
};
use oxideterm_workspace::PaneId;
mod browsing;
mod console;
pub use browsing::{BrowserEffect, BrowserPolicy, BrowserRoutes, SurfaceBinding};
mod transfers;
pub use console::{SftpConsoleRuntime, WorkspaceSftpConsoleHost};
mod files;
pub use files::{load_remote_sftp_completion_listing, load_remote_sftp_listing};
#[cfg(test)]
mod tests;

pub fn configured_transfer_protocol(
    preference: oxideterm_settings::FileTransferProtocolPreference,
) -> RemoteTransferProtocol {
    match preference {
        oxideterm_settings::FileTransferProtocolPreference::Scp => RemoteTransferProtocol::Scp,
        oxideterm_settings::FileTransferProtocolPreference::Auto
        | oxideterm_settings::FileTransferProtocolPreference::Sftp => RemoteTransferProtocol::Sftp,
    }
}

pub struct StandaloneSftpRuntime {
    pub connection_id: String,
    pub consumer: ConnectionConsumer,
    pub handle: SshConnectionHandle,
    pub title: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StandaloneSftpTabBinding {
    pub primary_endpoint_id: String,
    pub secondary_endpoint_id: Option<String>,
    pub secondary_initial_remote_path: Option<String>,
}

impl StandaloneSftpTabBinding {
    pub fn contains_endpoint(&self, endpoint_id: &str) -> bool {
        self.primary_endpoint_id == endpoint_id
            || self.secondary_endpoint_id.as_deref() == Some(endpoint_id)
    }
}

pub type DedicatedSftpConnectionSlot = tokio::sync::Mutex<Option<Arc<DedicatedConnectionLease>>>;

pub struct DedicatedSftpRouteSlot {
    pub connection_id: String,
    pub slot: std::sync::Weak<DedicatedSftpConnectionSlot>,
}

pub struct SftpSurfaceLease {
    pub node_id: NodeId,
    pub route: Arc<ConnectionConsumerLease>,
    // Pages and in-flight operations share ownership of the browsing connection.
    pub _dedicated_slot: Arc<DedicatedSftpConnectionSlot>,
}

#[derive(Clone)]
pub enum SftpRemoteBackend {
    Ftp {
        runtime: Arc<oxideterm_sftp::FtpRuntime>,
    },
    Container {
        runtime: Arc<oxideterm_sftp::ContainerRuntime>,
    },
    Node {
        router: NodeRouter,
        node_id: NodeId,
        channel_strategy: SshChannelStrategy,
        prompt_handler: Arc<dyn SshPromptHandler>,
        managed_key_resolver: ManagedKeyResolver,
        dedicated_slot: Arc<DedicatedSftpConnectionSlot>,
        _route_lease: Option<Arc<ConnectionConsumerLease>>,
    },
    Standalone {
        handle: SshConnectionHandle,
    },
}

impl SftpRemoteBackend {
    async fn node_connection(&self) -> Result<SshConnectionHandle, String> {
        let Self::Node {
            router,
            node_id,
            channel_strategy,
            prompt_handler,
            managed_key_resolver,
            dedicated_slot,
            ..
        } = self
        else {
            return Err("SFTP backend is not node-backed".to_string());
        };
        if !channel_strategy.requires_dedicated_consumers() {
            return router
                .resolve_connection(node_id)
                .await
                .map(|resolved| resolved.handle)
                .map_err(|error| error.to_string());
        }

        let mut slot = dedicated_slot.lock().await;
        if let Some(lease) = slot.as_ref()
            && matches!(
                lease.handle().state(),
                ConnectionState::Active | ConnectionState::Idle
            )
            && lease.handle().has_physical()
        {
            return Ok(lease.handle().clone());
        }
        *slot = None;
        let consumer = ConnectionConsumer::Sftp(format!("{}:browse", node_id.0));
        let lease = router
            .acquire_dedicated_connection(
                node_id,
                consumer,
                prompt_handler.clone(),
                managed_key_resolver.clone(),
            )
            .await
            .map_err(|error| error.to_string())?;
        let lease = Arc::new(lease);
        let handle = lease.handle().clone();
        // The node-scoped slot owns browsing until explicit disconnect or a
        // failed transport replaces it; individual SFTP views only borrow it.
        *slot = Some(lease);
        Ok(handle)
    }

    pub async fn resolve_connection(&self) -> Result<SshConnectionHandle, String> {
        match self {
            Self::Node { .. } => self.node_connection().await,
            Self::Standalone { handle } => Ok(handle.clone()),
            Self::Ftp { .. } => Err("FTP does not provide an SSH connection".into()),
            Self::Container { .. } => {
                Err("Container files do not provide an SSH connection".into())
            }
        }
    }

    pub async fn acquire_sftp(&self) -> Result<Arc<tokio::sync::Mutex<SftpSession>>, String> {
        match self {
            Self::Ftp { .. } => Err("FTP does not provide an SFTP subsystem".into()),
            Self::Container { .. } => {
                Err("Container files do not provide an SFTP subsystem".into())
            }
            Self::Node { .. } => self
                .node_connection()
                .await?
                .acquire_sftp()
                .await
                .map_err(|error| error.to_string()),
            Self::Standalone { handle } => handle
                .acquire_sftp()
                .await
                .map_err(|error| error.to_string()),
        }
    }

    pub async fn acquire_transfer_sftp(&self) -> Result<SftpSession, String> {
        match self {
            Self::Ftp { .. } => Err("FTP does not provide an SFTP subsystem".into()),
            Self::Container { .. } => {
                Err("Container files do not provide an SFTP subsystem".into())
            }
            Self::Node {
                router,
                node_id,
                channel_strategy,
                prompt_handler,
                managed_key_resolver,
                ..
            } if channel_strategy.requires_dedicated_consumers() => {
                let consumer = ConnectionConsumer::Sftp(format!(
                    "{}:transfer:{}",
                    node_id.0,
                    uuid::Uuid::new_v4()
                ));
                let lease = Arc::new(
                    router
                        .acquire_dedicated_connection(
                            node_id,
                            consumer,
                            prompt_handler.clone(),
                            managed_key_resolver.clone(),
                        )
                        .await
                        .map_err(|error| error.to_string())?,
                );
                let session = lease
                    .handle()
                    .acquire_transfer_sftp()
                    .await
                    .map_err(|error| error.to_string())?;
                let owner: Arc<dyn Send + Sync> = lease;
                Ok(session
                    .with_connection_owner(owner)
                    .with_single_channel_transport())
            }
            Self::Node {
                router, node_id, ..
            } => router
                .acquire_transfer_sftp(node_id)
                .await
                .map_err(|error| error.to_string()),
            Self::Standalone { handle } => handle
                .acquire_transfer_sftp()
                .await
                .map_err(|error| error.to_string()),
        }
    }
}

impl SftpRemoteBackend {
    pub async fn mutation_session(&self) -> Result<MutationSession, String> {
        match self {
            Self::Ftp { runtime } => Ok(MutationSession::Ftp {
                session: tokio::sync::Mutex::new(runtime.transfer().await?),
                cancel: runtime.cancel.clone(),
            }),
            Self::Container { runtime } => Ok(MutationSession::Container {
                runtime: runtime.clone(),
            }),
            _ => self
                .acquire_transfer_sftp()
                .await
                .map(MutationSession::Sftp),
        }
    }
}

pub fn sftp_terminal_directory_pane(
    remote: &SftpRemoteId,
    active: Option<(CurrentDirectoryScope, PaneId)>,
    recent: &HashMap<NodeId, PaneId>,
) -> Option<PaneId> {
    let SftpRemoteId::Node(node) = remote else {
        return None;
    };
    if let Some((CurrentDirectoryScope::SshNode(active_node), pane)) = active
        && active_node == node.0
    {
        return Some(pane);
    }
    recent.get(node).copied()
}

pub trait SftpRoutes {
    fn backend(&self, id: &SftpRemoteId) -> Option<SftpRemoteBackend>;
    fn transfer_backend(
        &self,
        id: &SftpRemoteId,
        transfer_id: &str,
    ) -> Option<(SftpRemoteBackend, Option<ConnectionConsumerLease>)>;
}
pub struct SftpWorkers<'a> {
    pub routes: &'a dyn SftpRoutes,
    pub runtime: &'a Arc<tokio::runtime::Runtime>,
    pub transfers: &'a Arc<SftpTransferManager>,
    pub progress: &'a Arc<dyn ProgressStore>,
    pub connection_store: &'a ConnectionStore,
    pub preference: oxideterm_settings::FileTransferProtocolPreference,
    pub i18n: &'a I18n,
}
