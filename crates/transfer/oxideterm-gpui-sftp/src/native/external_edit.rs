// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use oxideterm_settings::SftpExternalEditConflictAction;
use oxideterm_sftp::{
    ExternalEditSyncOutcome, ExternalEditWatcher, SFTP_EXTERNAL_EDIT_DEBOUNCE,
    SFTP_EXTERNAL_EDIT_MAX_BYTES, SftpExternalEditSessionSnapshot, SftpExternalEditState,
    SftpExternalEditTarget, build_external_editor_command, cleanup_external_edit_dir,
    create_secure_edit_dir, download_file_for_external_edit, launch_external_editor,
    sanitize_external_edit_filename, sync_local_file_to_sftp,
};
use parking_lot::Mutex;
use std::path::PathBuf;
use tokio::sync::mpsc;

pub enum ExternalEditCommand {
    SyncNow { force_overwrite: bool },
    ReloadRemote,
    SetAutoUpload(bool),
    Stop,
}

struct ActiveExternalEditEntry {
    snapshot: SftpExternalEditSessionSnapshot,
    session_dir: PathBuf,
    local_path: PathBuf,
    elevated_handle: Option<Arc<SftpElevatedHandle>>,
    command_tx: mpsc::UnboundedSender<ExternalEditCommand>,
    task: tokio::task::JoinHandle<()>,
    synced: Option<String>,
    _route_lease: Option<Arc<ConnectionConsumerLease>>,
}

impl ActiveExternalEditEntry {
    async fn keep_local_copy(&self) -> bool {
        // The watcher may still be debouncing the editor's last save.
        if self.snapshot.has_unsynced_changes {
            return true;
        }
        match &self.synced {
            Some(version) => {
                !oxideterm_sftp::local_edit_matches_version(&self.local_path, version).await
            }
            None => self.local_path.try_exists().unwrap_or(true),
        }
    }
}

#[derive(Default)]
struct ExternalEditStore {
    closed: bool,
    sessions: Vec<ActiveExternalEditEntry>,
    listeners: Vec<delivery::ActiveDeliverySender<SftpWorkerResult>>,
}

/// Owns all active external-editor file-watch sessions independently of terminal panes.
#[derive(Clone, Default)]
pub struct SftpExternalEditManager {
    inner: Arc<Mutex<ExternalEditStore>>,
}

pub struct SftpExternalEditLaunch {
    pub remote_id: SftpRemoteId,
    pub remote_path: String,
    pub file_name: String,
    pub target: SftpExternalEditTarget,
    pub backend: SftpRemoteBackend,
    pub route_lease: Option<Arc<ConnectionConsumerLease>>,
    pub auto_upload: bool,
    pub conflict_action: SftpExternalEditConflictAction,
    pub delivery: delivery::ActiveDeliverySender<SftpWorkerResult>,
}

impl SftpExternalEditManager {
    pub fn snapshots(&self) -> Vec<SftpExternalEditSessionSnapshot> {
        self.inner
            .lock()
            .sessions
            .iter()
            .map(|entry| entry.snapshot.clone())
            .collect()
    }

    pub fn register_listener(&self, tx: delivery::ActiveDeliverySender<SftpWorkerResult>) {
        let mut store = self.inner.lock();
        store
            .listeners
            .retain(|listener| !listener.wake().is_stopped());
        if !store
            .listeners
            .iter()
            .any(|listener| listener.same_channel(&tx))
        {
            store.listeners.push(tx);
        }
    }

    pub fn start_session(&self, runtime: &tokio::runtime::Runtime, launch: SftpExternalEditLaunch) {
        self.register_listener(launch.delivery.clone());
        let elevated_handle = match &launch.backend {
            SftpRemoteBackend::Elevated { handle } => Some(handle.clone()),
            _ => None,
        };
        let elevated_user = elevated_handle
            .as_ref()
            .map(|handle| handle.info.target_user.clone());
        let editor_label = match &launch.target {
            SftpExternalEditTarget::SystemDefault => String::new(),
            SftpExternalEditTarget::Custom { name, .. } => name.clone(),
        };

        // Reuse an already-active watch session for the same remote file and privilege scope
        // instead of creating duplicate temp directories or concurrent uploaders.
        {
            let store = self.inner.lock();
            if store.closed {
                return;
            }
            if let Some(existing) = store.sessions.iter().find(|entry| {
                entry.snapshot.remote_id == launch.remote_id
                    && entry.snapshot.remote_path == launch.remote_path
                    && entry.snapshot.elevated_user == elevated_user
                    && entry.snapshot.state != SftpExternalEditState::Stopped
            }) {
                let local_path = existing.local_path.clone();
                let target = launch.target.clone();
                let delivery = launch.delivery.clone();
                let file_name = launch.file_name.clone();
                runtime.spawn(async move {
                    let result = build_external_editor_command(&target, &local_path)
                        .and_then(|plan| launch_external_editor(&plan));
                    if let Err(err) = result {
                        let _ = delivery.send(SftpWorkerResult::ExternalEditNotice {
                            file_name,
                            outcome: SftpExternalEditNoticeKind::LaunchFailed(err),
                        });
                    }
                });
                return;
            }
        }

        let session_id = uuid::Uuid::new_v4().to_string();
        let session_dir = match create_secure_edit_dir(&session_id) {
            Ok(dir) => dir,
            Err(err) => {
                let _ = launch.delivery.send(SftpWorkerResult::ExternalEditNotice {
                    file_name: launch.file_name,
                    outcome: SftpExternalEditNoticeKind::LaunchFailed(err.to_string()),
                });
                return;
            }
        };
        let safe_name = sanitize_external_edit_filename(&launch.remote_path);
        let local_path = session_dir.join(&safe_name);
        let (command_tx, command_rx) = mpsc::unbounded_channel();

        let initial_snapshot = SftpExternalEditSessionSnapshot {
            session_id: session_id.clone(),
            remote_id: launch.remote_id.clone(),
            remote_path: launch.remote_path.clone(),
            file_name: launch.file_name.clone(),
            local_path: local_path.to_string_lossy().into_owned(),
            editor_label,
            elevated_user: elevated_user.clone(),
            auto_upload: launch.auto_upload,
            state: SftpExternalEditState::Downloading,
            last_synced_at: None,
            has_unsynced_changes: false,
        };

        let manager = self.clone();
        let task_session_id = session_id.clone();
        let task_session_dir = session_dir.clone();
        let task_local_path = local_path.clone();
        let task_backend = launch.backend;
        let task_elevated = elevated_handle.clone();
        let task_remote_id = launch.remote_id;
        let task_remote_path = launch.remote_path;
        let task_file_name = launch.file_name;
        let task_target = launch.target;
        let task_auto_upload = launch.auto_upload;
        let task_conflict_action = launch.conflict_action;

        {
            let mut store = self.inner.lock();
            if store.closed {
                drop(store);
                cleanup_external_edit_dir(&session_dir, false);
                return;
            }
            let handle = runtime.spawn(async move {
                run_external_edit_loop(
                    manager,
                    task_session_id,
                    task_session_dir,
                    task_local_path,
                    task_backend,
                    task_elevated,
                    task_remote_id,
                    task_remote_path,
                    task_file_name,
                    task_target,
                    task_auto_upload,
                    task_conflict_action,
                    command_rx,
                )
                .await;
            });

            store.sessions.push(ActiveExternalEditEntry {
                snapshot: initial_snapshot,
                session_dir,
                local_path,
                elevated_handle,
                command_tx,
                task: handle,
                synced: None,
                _route_lease: launch.route_lease,
            });
        }
        self.broadcast(None, None, None);
    }

    pub fn sync_now(&self, session_id: &str, force_overwrite: bool) {
        let store = self.inner.lock();
        if let Some(entry) = store
            .sessions
            .iter()
            .find(|item| item.snapshot.session_id == session_id)
        {
            let _ = entry
                .command_tx
                .send(ExternalEditCommand::SyncNow { force_overwrite });
        }
    }

    pub fn reload_remote(&self, session_id: &str) {
        let store = self.inner.lock();
        if let Some(entry) = store
            .sessions
            .iter()
            .find(|item| item.snapshot.session_id == session_id)
        {
            let _ = entry.command_tx.send(ExternalEditCommand::ReloadRemote);
        }
    }

    pub fn set_auto_upload(&self, session_id: &str, enabled: bool) {
        let store = self.inner.lock();
        if let Some(entry) = store
            .sessions
            .iter()
            .find(|item| item.snapshot.session_id == session_id)
        {
            let _ = entry
                .command_tx
                .send(ExternalEditCommand::SetAutoUpload(enabled));
        }
    }

    pub fn stop_session(&self, session_id: &str) {
        let store = self.inner.lock();
        if let Some(entry) = store
            .sessions
            .iter()
            .find(|item| item.snapshot.session_id == session_id)
        {
            let _ = entry.command_tx.send(ExternalEditCommand::Stop);
        }
    }

    pub fn open_local_copy(&self, session_id: &str) -> Result<(), String> {
        let path = {
            let store = self.inner.lock();
            store
                .sessions
                .iter()
                .find(|item| item.snapshot.session_id == session_id)
                .map(|item| item.local_path.clone())
        };
        let Some(path) = path else {
            return Err("External edit session is no longer active".into());
        };
        let plan = build_external_editor_command(&SftpExternalEditTarget::SystemDefault, &path)?;
        launch_external_editor(&plan)
    }

    /// Mark any sudo-elevated external edit sessions bound to a stale connection as lost
    /// without silently re-elevating or deleting unsynced local files.
    pub fn invalidate_elevated_for_remote(
        &self,
        remote_id: &SftpRemoteId,
        active_connection_id: Option<&str>,
    ) {
        let mut changed = false;
        {
            let mut store = self.inner.lock();
            for entry in &mut store.sessions {
                if let Some(handle) = entry.elevated_handle.as_ref()
                    && &entry.snapshot.remote_id == remote_id
                    && !handle.is_alive_for(remote_id, active_connection_id)
                    && !matches!(
                        entry.snapshot.state,
                        SftpExternalEditState::ElevationLost(_)
                    )
                {
                    entry.snapshot.auto_upload = false;
                    entry.snapshot.state =
                        SftpExternalEditState::ElevationLost("sudo SFTP disconnected".into());
                    changed = true;
                }
            }
        }
        if changed {
            self.broadcast(None, None, None);
        }
    }

    pub async fn stop_all(&self) {
        let entries = {
            let mut store = self.inner.lock();
            store.closed = true;
            std::mem::take(&mut store.sessions)
        };
        for entry in &entries {
            entry.task.abort();
        }
        for mut entry in entries {
            let _ = (&mut entry.task).await;
            cleanup_external_edit_dir(&entry.session_dir, entry.keep_local_copy().await);
        }
    }

    fn synced(&self, id: &str, version: &str) {
        if let Some(entry) = self
            .inner
            .lock()
            .sessions
            .iter_mut()
            .find(|e| e.snapshot.session_id == id)
        {
            entry.synced = Some(version.to_owned());
        }
    }

    fn update_session(
        &self,
        session_id: &str,
        mutate: impl FnOnce(&mut SftpExternalEditSessionSnapshot),
    ) -> Option<SftpExternalEditSessionSnapshot> {
        let mut store = self.inner.lock();
        let entry = store
            .sessions
            .iter_mut()
            .find(|item| item.snapshot.session_id == session_id)?;
        mutate(&mut entry.snapshot);
        Some(entry.snapshot.clone())
    }

    async fn remove_session(&self, session_id: &str) -> Option<(PathBuf, bool)> {
        let entry = {
            let mut store = self.inner.lock();
            let index = store
                .sessions
                .iter()
                .position(|item| item.snapshot.session_id == session_id)?;
            store.sessions.remove(index)
        };
        let keep = entry.keep_local_copy().await;
        Some((entry.session_dir, keep))
    }

    fn broadcast(
        &self,
        conflict_session: Option<SftpExternalEditSessionSnapshot>,
        notice: Option<(String, SftpExternalEditNoticeKind)>,
        change: Option<SftpDirectoryChange>,
    ) {
        let (sessions, listeners) = {
            let mut store = self.inner.lock();
            store
                .listeners
                .retain(|listener| !listener.wake().is_stopped());
            (
                Arc::new(
                    store
                        .sessions
                        .iter()
                        .map(|item| item.snapshot.clone())
                        .collect::<Vec<_>>(),
                ),
                store.listeners.clone(),
            )
        };
        for tx in &listeners {
            let _ = tx.send(SftpWorkerResult::ExternalEditUpdated {
                sessions: sessions.clone(),
                conflict_session: conflict_session.clone(),
                change: change.clone(),
            });
            if let Some((file_name, outcome)) = notice.as_ref() {
                let _ = tx.send(SftpWorkerResult::ExternalEditNotice {
                    file_name: file_name.clone(),
                    outcome: outcome.clone(),
                });
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_external_edit_loop(
    manager: SftpExternalEditManager,
    session_id: String,
    session_dir: PathBuf,
    local_path: PathBuf,
    backend: SftpRemoteBackend,
    elevated_handle: Option<Arc<SftpElevatedHandle>>,
    remote_id: SftpRemoteId,
    remote_path: String,
    file_name: String,
    target: SftpExternalEditTarget,
    mut auto_upload: bool,
    conflict_action: SftpExternalEditConflictAction,
    mut command_rx: mpsc::UnboundedReceiver<ExternalEditCommand>,
) {
    let mut active_sftp = match backend.acquire_transfer_sftp().await {
        Ok(session) => session,
        Err(err) => {
            if let Some((dir, unsynced)) = manager.remove_session(&session_id).await {
                cleanup_external_edit_dir(&dir, unsynced);
            }
            manager.broadcast(
                None,
                Some((file_name, SftpExternalEditNoticeKind::LaunchFailed(err))),
                None,
            );
            return;
        }
    };

    let mut last_synced_version = match download_file_for_external_edit(
        &active_sftp,
        &remote_path,
        &local_path,
        SFTP_EXTERNAL_EDIT_MAX_BYTES,
    )
    .await
    {
        Ok(version) => version,
        Err(err) => {
            if let Some((dir, unsynced)) = manager.remove_session(&session_id).await {
                cleanup_external_edit_dir(&dir, unsynced);
            }
            manager.broadcast(
                None,
                Some((
                    file_name,
                    SftpExternalEditNoticeKind::LaunchFailed(err.to_string()),
                )),
                None,
            );
            return;
        }
    };

    manager.synced(&session_id, &last_synced_version);
    let launch_result = build_external_editor_command(&target, &local_path)
        .and_then(|plan| launch_external_editor(&plan));
    if let Err(err) = launch_result {
        if let Some((dir, unsynced)) = manager.remove_session(&session_id).await {
            cleanup_external_edit_dir(&dir, unsynced);
        }
        manager.broadcast(
            None,
            Some((file_name, SftpExternalEditNoticeKind::LaunchFailed(err))),
            None,
        );
        return;
    }

    let mut watcher = match ExternalEditWatcher::new(&local_path) {
        Ok(watcher) => watcher,
        Err(err) => {
            if let Some((dir, unsynced)) = manager.remove_session(&session_id).await {
                cleanup_external_edit_dir(&dir, unsynced);
            }
            manager.broadcast(
                None,
                Some((
                    file_name,
                    SftpExternalEditNoticeKind::LaunchFailed(err.to_string()),
                )),
                None,
            );
            return;
        }
    };

    manager.update_session(&session_id, |snapshot| {
        snapshot.state = SftpExternalEditState::Watching;
    });
    manager.broadcast(None, None, None);

    let mut pending_conflict = false;
    loop {
        enum LoopEvent {
            FileChanged,
            Command(Option<ExternalEditCommand>),
        }

        let event = tokio::select! {
            changed = watcher.next_debounced_change(SFTP_EXTERNAL_EDIT_DEBOUNCE) => {
                if !changed {
                    break;
                }
                LoopEvent::FileChanged
            }
            cmd = command_rx.recv() => LoopEvent::Command(cmd),
        };

        match event {
            LoopEvent::Command(None) | LoopEvent::Command(Some(ExternalEditCommand::Stop)) => {
                break;
            }
            LoopEvent::Command(Some(ExternalEditCommand::SetAutoUpload(enabled))) => {
                auto_upload = enabled;
                manager.update_session(&session_id, |snapshot| {
                    snapshot.auto_upload = enabled;
                });
                manager.broadcast(None, None, None);
            }
            LoopEvent::Command(Some(ExternalEditCommand::ReloadRemote)) => {
                if let Some(handle) = elevated_handle.as_ref()
                    && handle.session.is_closed()
                {
                    manager.update_session(&session_id, |snapshot| {
                        snapshot.auto_upload = false;
                        snapshot.state = SftpExternalEditState::ElevationLost(
                            "Elevated SFTP session disconnected".into(),
                        );
                    });
                    manager.broadcast(None, None, None);
                    continue;
                }
                if elevated_handle.is_none() && active_sftp.is_closed() {
                    match backend.acquire_transfer_sftp().await {
                        Ok(session) => active_sftp = session,
                        Err(err) => {
                            manager.update_session(&session_id, |snapshot| {
                                snapshot.state = SftpExternalEditState::UploadFailed(err.clone());
                            });
                            manager.broadcast(None, None, None);
                            continue;
                        }
                    }
                }
                match download_file_for_external_edit(
                    &active_sftp,
                    &remote_path,
                    &local_path,
                    SFTP_EXTERNAL_EDIT_MAX_BYTES,
                )
                .await
                {
                    Ok(version) => {
                        last_synced_version = version;
                        manager.synced(&session_id, &last_synced_version);
                        pending_conflict = false;
                        manager.update_session(&session_id, |snapshot| {
                            snapshot.has_unsynced_changes = false;
                            snapshot.state = SftpExternalEditState::Watching;
                        });
                        manager.broadcast(
                            None,
                            Some((file_name.clone(), SftpExternalEditNoticeKind::Reloaded)),
                            None,
                        );
                    }
                    Err(err) => {
                        manager.update_session(&session_id, |snapshot| {
                            snapshot.state = SftpExternalEditState::UploadFailed(err.to_string());
                        });
                        manager.broadcast(None, None, None);
                    }
                }
            }
            LoopEvent::FileChanged
            | LoopEvent::Command(Some(ExternalEditCommand::SyncNow { .. })) => {
                let force_overwrite = matches!(
                    event,
                    LoopEvent::Command(Some(ExternalEditCommand::SyncNow {
                        force_overwrite: true
                    }))
                );
                let is_manual = matches!(
                    event,
                    LoopEvent::Command(Some(ExternalEditCommand::SyncNow { .. }))
                );
                if !is_manual && (!auto_upload || pending_conflict) {
                    // Record unsynced local state when auto-upload is paused or awaiting conflict resolution.
                    if let Ok(bytes) = tokio::fs::read(&local_path).await
                        && oxideterm_sftp::content_changed_from_version(
                            &last_synced_version,
                            &bytes,
                        )
                        .is_some()
                    {
                        manager.update_session(&session_id, |snapshot| {
                            snapshot.has_unsynced_changes = true;
                        });
                        manager.broadcast(None, None, None);
                    }
                    continue;
                }

                // Never silently re-elevate a dropped sudo SFTP session.
                if let Some(handle) = elevated_handle.as_ref()
                    && handle.session.is_closed()
                {
                    auto_upload = false;
                    manager.update_session(&session_id, |snapshot| {
                        snapshot.auto_upload = false;
                        snapshot.has_unsynced_changes = true;
                        snapshot.state = SftpExternalEditState::ElevationLost(
                            "Elevated SFTP session disconnected".into(),
                        );
                    });
                    manager.broadcast(
                        None,
                        Some((file_name.clone(), SftpExternalEditNoticeKind::ElevationLost)),
                        None,
                    );
                    continue;
                }

                // Reacquire normal SFTP transport if disconnected (elevated never takes this branch).
                if elevated_handle.is_none() && active_sftp.is_closed() {
                    match backend.acquire_transfer_sftp().await {
                        Ok(session) => active_sftp = session,
                        Err(err) => {
                            manager.update_session(&session_id, |snapshot| {
                                snapshot.has_unsynced_changes = true;
                                snapshot.state = SftpExternalEditState::UploadFailed(err.clone());
                            });
                            manager.broadcast(
                                None,
                                Some((
                                    file_name.clone(),
                                    SftpExternalEditNoticeKind::SyncFailed(err),
                                )),
                                None,
                            );
                            continue;
                        }
                    }
                }

                manager.update_session(&session_id, |snapshot| {
                    snapshot.state = SftpExternalEditState::Uploading;
                    snapshot.has_unsynced_changes = true;
                });
                manager.broadcast(None, None, None);

                let mut outcome = sync_local_file_to_sftp(
                    &active_sftp,
                    &local_path,
                    &remote_path,
                    Some(&last_synced_version),
                    force_overwrite,
                )
                .await;

                if outcome == ExternalEditSyncOutcome::Conflict
                    && !force_overwrite
                    && conflict_action == SftpExternalEditConflictAction::Overwrite
                {
                    outcome = sync_local_file_to_sftp(
                        &active_sftp,
                        &local_path,
                        &remote_path,
                        None,
                        true,
                    )
                    .await;
                }

                match outcome {
                    ExternalEditSyncOutcome::Uploaded { new_version, .. } => {
                        last_synced_version = new_version;
                        manager.synced(&session_id, &last_synced_version);
                        pending_conflict = false;
                        let now = chrono::Utc::now().timestamp();
                        manager.update_session(&session_id, |snapshot| {
                            snapshot.state = SftpExternalEditState::Synced;
                            snapshot.last_synced_at = Some(now);
                            snapshot.has_unsynced_changes = false;
                        });
                        manager.broadcast(
                            None,
                            Some((file_name.clone(), SftpExternalEditNoticeKind::Synced)),
                            Some(SftpDirectoryChange::remote(
                                remote_id.clone(),
                                oxideterm_sftp::remote_parent_path(&remote_path),
                                &backend,
                            )),
                        );
                    }
                    ExternalEditSyncOutcome::Unchanged => {
                        manager.update_session(&session_id, |snapshot| {
                            snapshot.state = if snapshot.last_synced_at.is_some() {
                                SftpExternalEditState::Synced
                            } else {
                                SftpExternalEditState::Watching
                            };
                            snapshot.has_unsynced_changes = false;
                        });
                        manager.broadcast(None, None, None);
                    }
                    ExternalEditSyncOutcome::Conflict => {
                        pending_conflict = true;
                        let keep_local =
                            conflict_action == SftpExternalEditConflictAction::KeepLocal;
                        if keep_local {
                            auto_upload = false;
                        }
                        let updated = manager.update_session(&session_id, |snapshot| {
                            snapshot.has_unsynced_changes = true;
                            if keep_local {
                                snapshot.auto_upload = false;
                            }
                            snapshot.state = SftpExternalEditState::Conflict;
                        });
                        manager.broadcast(
                            if keep_local { None } else { updated },
                            Some((file_name.clone(), SftpExternalEditNoticeKind::Conflict)),
                            None,
                        );
                    }
                    ExternalEditSyncOutcome::Failed(err) => {
                        let lost_elevation = elevated_handle
                            .as_ref()
                            .is_some_and(|handle| handle.session.is_closed());
                        if lost_elevation {
                            auto_upload = false;
                        }
                        manager.update_session(&session_id, |snapshot| {
                            snapshot.has_unsynced_changes = true;
                            if lost_elevation {
                                snapshot.auto_upload = false;
                                snapshot.state = SftpExternalEditState::ElevationLost(err.clone());
                            } else {
                                snapshot.state = SftpExternalEditState::UploadFailed(err.clone());
                            }
                        });
                        manager.broadcast(
                            None,
                            Some((
                                file_name.clone(),
                                if lost_elevation {
                                    SftpExternalEditNoticeKind::ElevationLost
                                } else {
                                    SftpExternalEditNoticeKind::SyncFailed(err)
                                },
                            )),
                            None,
                        );
                    }
                }
            }
        }
    }

    drop(watcher);
    let unsynced = manager
        .remove_session(&session_id)
        .await
        .map(|(_, unsynced)| unsynced)
        .unwrap_or(true);
    cleanup_external_edit_dir(&session_dir, unsynced);
    manager.broadcast(None, None, None);
}
