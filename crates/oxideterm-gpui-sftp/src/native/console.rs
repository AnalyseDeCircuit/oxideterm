// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use oxideterm_sftp_console::{BoxFuture, SftpConsoleController, SftpConsoleHost};
use oxideterm_terminal::UnicodeWidthPolicy;
pub struct SftpConsoleRuntime {
    pub remote_id: SftpRemoteId,
    pub title: String,
    pub controller: SftpConsoleController,
    // Keeps a standalone SFTP endpoint's SSH connection registered while this
    // console is open, independent of any GUI SFTP browser tab.
    pub _standalone_lease: Option<ConnectionConsumerLease>,
}

pub struct WorkspaceSftpConsoleHost {
    pub backend: SftpRemoteBackend,
    pub transfer_manager: Arc<SftpTransferManager>,
    pub label: String,
    pub unicode_width_policy: UnicodeWidthPolicy,
}

impl SftpConsoleHost for WorkspaceSftpConsoleHost {
    fn acquire_session(&self) -> BoxFuture<'_, Result<SftpSession, String>> {
        Box::pin(async move {
            let shared = self.backend.acquire_sftp().await?;
            // Release the shared mutex immediately; `share()` gives the console
            // an independent cwd over the multiplexed SFTP subsystem.
            let session = shared.lock().await.share();
            Ok(session)
        })
    }

    fn invalidate_session(&self) -> BoxFuture<'_, ()> {
        Box::pin(async move {
            if let Ok(handle) = self.backend.resolve_connection().await {
                let _ = handle.invalidate_sftp().await;
            }
        })
    }

    fn transfer_manager(&self) -> Arc<SftpTransferManager> {
        self.transfer_manager.clone()
    }

    fn notify_remote_changed(&self, _paths: Vec<String>) {}

    fn connection_label(&self) -> String {
        self.label.clone()
    }

    fn unicode_width_policy(&self) -> UnicodeWidthPolicy {
        self.unicode_width_policy
    }
}
