// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use oxideterm_ide_fs::{AgentInstallProgress, RemoteAccess};
use oxideterm_terminal::{ShellChannelAcquisition, TerminalSession};

pub enum ShellOpenError {
    Failed,
    Unsupported,
}

struct AbortShellOpen(tokio::task::AbortHandle);
impl Drop for AbortShellOpen {
    fn drop(&mut self) {
        self.0.abort();
    }
}

pub struct ShellOpener {
    fs: NodeAgentIdeFileSystem,
    runtime: Arc<tokio::runtime::Runtime>,
}
impl ShellOpener {
    pub async fn open(
        self,
        owner: Arc<parking_lot::Mutex<TerminalSession>>,
        acquisition: ShellChannelAcquisition,
        access: RemoteAccess,
        fallback_cwd: Option<String>,
        progress_tx: tokio::sync::watch::Sender<AgentInstallProgress>,
    ) -> Result<(NodeAgentIdeFileSystem, String), ShellOpenError> {
        let Self { fs, runtime } = self;
        let job = runtime.spawn(async move {
            let mut channel = tokio::time::timeout(std::time::Duration::from_secs(10), acquisition)
                .await
                .map_err(|_| ShellOpenError::Failed)?
                .map_err(|_| ShellOpenError::Failed)?
                .map_err(|_| ShellOpenError::Failed)?;
            // The IDE keeps this exact terminal consumer alive through agent shutdown.
            channel.retain_terminal(owner);
            let mut released = channel.release_receiver();
            let opened = fs
                .from_shell_channel(channel, access, fallback_cwd, Some(progress_tx))
                .await;
            if opened.is_err() {
                // A transport error can precede its asynchronous PTY cleanup.
                // Keep startup pending until this terminal can accept input or has closed.
                let _ = released.wait_for(|released| *released).await;
            }
            opened.map_err(|error| {
                if error.kind == oxideterm_ide_core::IdeFileErrorKind::Unsupported {
                    ShellOpenError::Unsupported
                } else {
                    ShellOpenError::Failed
                }
            })
        });
        let _cancel = AbortShellOpen(job.abort_handle());
        job.await.map_err(|_| ShellOpenError::Failed)?
    }
}

impl IdeWorkspaceEntity {
    pub fn shell_opener(&self) -> ShellOpener {
        ShellOpener {
            fs: self.fs.clone(),
            runtime: self.backend_runtime.clone(),
        }
    }
    pub fn shell_open_pending(&self, pane: PaneId) -> bool {
        self.shell_open_tasks.contains_key(&pane)
    }
    pub fn track_shell_open(&mut self, pane: PaneId, task: gpui::Task<()>) {
        self.shell_open_tasks.insert(pane, task);
    }
    pub fn finish_shell_open(&mut self, pane: PaneId) {
        self.shell_open_tasks.remove(&pane);
    }
    pub fn shell_source(&self, id: TabId) -> Option<PaneId> {
        self.shell_sources.get(&id).copied()
    }

    pub fn create_shell_surface(
        &mut self,
        tab_id: TabId,
        pane_id: PaneId,
        fs: NodeAgentIdeFileSystem,
        id: String,
        cwd: String,
        tokens: oxideterm_theme::ThemeTokens,
        labels: IdeLabels,
        mut settings: IdeRuntimeSettings,
        cx: &mut Context<Self>,
    ) {
        let node_id = NodeId::new(id.clone());
        settings.agent_mode = NodeAgentMode::Enabled;
        // The registry key identifies this surface without creating another tab or pane.
        // The original terminal entity and layout remain owned by the tab host.
        let runtime = self.backend_runtime.clone();
        let preview_bridge = self.preview_bridge.clone();
        let surface = cx.new(|cx| {
            let mut surface = IdeSurface::new(fs, tokens, labels, settings, runtime, cx);
            surface.set_preview_bridge(preview_bridge);
            surface
        });
        surface.update(cx, |surface, cx| surface.open_remote_project(id, cwd, cx));
        self.register_surface(tab_id, node_id, surface, cx);
        self.shell_sources.insert(tab_id, pane_id);
    }
    pub fn finish_shell_return(
        &mut self,
        surface_id: TabId,
        cx: &mut Context<Self>,
    ) -> Option<PaneId> {
        let source = self.shell_source(surface_id);
        self.close_surface(surface_id, IdeSurfaceCloseReason::UserProjectClose, cx);
        source
    }
    pub fn release_shell_pane(&mut self, pane: PaneId, cx: &mut Context<Self>) {
        self.shell_open_tasks.remove(&pane);
        if let Some((id, _)) = self.shell_surface_for_pane(pane) {
            self.close_surface(id, IdeSurfaceCloseReason::TransientFolderPickerCancel, cx);
        }
    }
}
