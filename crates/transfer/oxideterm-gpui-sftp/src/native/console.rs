// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use oxideterm_sftp_console::{BoxFuture, ConsoleSession, SftpConsoleController, SftpConsoleHost};
use oxideterm_terminal::UnicodeWidthPolicy;
pub struct SftpConsoleRuntime {
    pub remote_id: SftpRemoteId,
    pub title: String,
    pub controller: SftpConsoleController,
    // Keeps a standalone SFTP endpoint's SSH connection registered while this
    // console is open, independent of any GUI SFTP browser tab.
    pub backend: Arc<parking_lot::RwLock<SftpRemoteBackend>>,
    pub connected: bool,
    pub _standalone_lease: Option<ConnectionConsumerLease>,
}

pub struct WorkspaceSftpConsoleHost {
    pub remote_id: SftpRemoteId,
    pub worker: delivery::ActiveDeliverySender<SftpWorkerResult>,
    pub backend: Arc<parking_lot::RwLock<SftpRemoteBackend>>,
    pub transfer_manager: Arc<SftpTransferManager>,
    pub label: String,
    pub unicode_width_policy: UnicodeWidthPolicy,
}

impl SftpConsoleHost for WorkspaceSftpConsoleHost {
    fn acquire_session(&self) -> BoxFuture<'_, Result<ConsoleSession, String>> {
        Box::pin(async move {
            let backend = self.backend.read().clone();
            if backend.is_elevated() {
                return Err(
                    "Elevated SFTP sessions do not expose the shared normal SFTP channel".into(),
                );
            }
            let connection = backend.resolve_connection().await?;
            let shared = connection
                .acquire_sftp_with_meta()
                .await
                .map_err(|e| e.to_string())?;
            let generation = shared.generation;
            // Release the shared mutex immediately; `share()` gives the console
            // an independent cwd over the multiplexed SFTP subsystem.
            let session = shared.session.lock().await.share();
            Ok(ConsoleSession {
                session,
                invalidate: Box::pin(async move {
                    connection
                        .invalidate_sftp_if_generation(Some(generation))
                        .await;
                }),
            })
        })
    }

    fn transfer_manager(&self) -> Arc<SftpTransferManager> {
        self.transfer_manager.clone()
    }

    fn notify_remote_changed(&self, paths: Vec<String>) {
        let changes = paths
            .into_iter()
            .map(|path| {
                SftpDirectoryChange::remote(self.remote_id.clone(), path, &self.backend.read())
            })
            .collect();
        // The console reports its own result. Only invalidate matching browser surfaces.
        let _ = self.worker.send(SftpWorkerResult::RemoteMutationComplete {
            result: Ok(()),
            changes,
            toast: None,
        });
    }

    fn connection_label(&self) -> String {
        self.label.clone()
    }

    fn unicode_width_policy(&self) -> UnicodeWidthPolicy {
        self.unicode_width_policy
    }
}
