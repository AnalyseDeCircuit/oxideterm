// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use oxideterm_forwarding::ForwardingRegistry;
use std::time::Duration;

pub(super) const WORKSPACE_SESSION_SERVICE_SHUTDOWN_GRACE_PERIOD: Duration = Duration::from_secs(5);
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct WorkspaceSessionServiceShutdownReport {
    pub sftp: oxideterm_sftp::SftpTransferShutdownReport,
    pub forwarding: oxideterm_forwarding::ForwardingShutdownReport,
}
/// Shuts down all background services owned by one shared WorkspaceSession.
pub(super) async fn shutdown_workspace_session_services(
    sftp_transfer_manager: &oxideterm_sftp::SftpTransferManager,
    registry: &ForwardingRegistry,
    grace_period: Duration,
) -> WorkspaceSessionServiceShutdownReport {
    // Both owners share one wall-clock bound instead of extending window teardown serially.
    let (sftp, forwarding) = tokio::join!(
        sftp_transfer_manager.shutdown_session_transfers(grace_period),
        registry.shutdown(grace_period),
    );
    if !sftp.drained || !forwarding.completed {
        tracing::warn!(
            remaining_transfers = sftp.remaining_transfers,
            forwarding_completed = forwarding.completed,
            "Session shutdown exceeded its grace period"
        );
    }
    WorkspaceSessionServiceShutdownReport { sftp, forwarding }
}

/// Completes final session shutdown before its Tokio runtime field can be dropped.
pub(super) fn shutdown_workspace_session_services_blocking(
    task_runtime: &tokio::runtime::Runtime,
    sftp_transfer_manager: &oxideterm_sftp::SftpTransferManager,
    registry: &ForwardingRegistry,
    grace_period: Duration,
) -> WorkspaceSessionServiceShutdownReport {
    // WorkspaceSession release runs on GPUI's owner thread, outside this Tokio runtime.
    task_runtime.block_on(shutdown_workspace_session_services(
        sftp_transfer_manager,
        registry,
        grace_period,
    ))
}
#[cfg(test)]
mod tests {
    use super::*;
    use oxideterm_ssh::{ConnectionConsumer, SshConnectionRegistry};
    #[test]
    fn workspace_session_service_shutdown_is_exactly_once() {
        let ssh = SshConnectionRegistry::default();
        let (events, _rx) = std::sync::mpsc::channel();
        let registry =
            ForwardingRegistry::new_with_event_sender(events).with_ssh_registry(ssh.clone());
        let task_runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let owner = ConnectionConsumer::Terminal("unrelated".into());
        let handle = ssh.acquire(oxideterm_ssh::SshConfig::default(), owner.clone());
        let profiler = {
            let _entered = task_runtime.enter();
            registry
                .start_port_profiler(handle.connection_id(), handle.clone())
                .unwrap()
        };
        assert!(
            handle
                .info()
                .consumers
                .iter()
                .any(|consumer| matches!(consumer, ConnectionConsumer::Monitor(_)))
        );
        assert!(registry.active_forward_counts_by_connection().is_empty());
        registry.register("node:first", handle.clone());
        registry.register("node:sibling", handle.clone());
        task_runtime.block_on(registry.remove("node:first"));
        assert!(registry.detected_ports(handle.connection_id()).is_some());
        let transfers = oxideterm_sftp::SftpTransferManager::new();

        let first = shutdown_workspace_session_services_blocking(
            &task_runtime,
            &transfers,
            &registry,
            Duration::from_millis(300),
        );
        let second = shutdown_workspace_session_services_blocking(
            &task_runtime,
            &transfers,
            &registry,
            Duration::from_millis(300),
        );

        assert!(first.sftp.started);
        assert!(first.forwarding.started);
        assert!(profiler.is_stopped());
        // The current-thread runtime runs the aborted sampler's destructor on its next turn.
        task_runtime.block_on(tokio::task::yield_now());
        assert_eq!(handle.info().consumers, vec![owner]);
        assert!(!second.sftp.started);
        assert!(!second.forwarding.started);
    }
}
