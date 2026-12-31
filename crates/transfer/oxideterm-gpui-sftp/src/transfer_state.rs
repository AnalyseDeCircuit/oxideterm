// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;

pub struct SftpTransferLaunch {
    pub id: u64,
    pub transfer_id: String,
    pub remote_id: SftpRemoteId,
    pub direction: SftpTransferDirection,
    pub is_directory: bool,
    pub local_path: String,
    pub remote_path: String,
    pub resume_progress: Option<StoredTransferProgress>,
    pub download_disposition: LocalDownloadDisposition,
    pub protocol_override: Option<RemoteTransferProtocol>,
}

pub struct SftpRelayLaunch {
    pub id: u64,
    pub remote_id: SftpRemoteId,
    pub source: SftpRemoteId,
    pub destination: SftpRemoteId,
    pub profile_id: Option<String>,
    pub request: oxideterm_sftp::SftpRelayRequest,
}

impl SftpTransferLaunch {
    pub fn into_relay(self, primary: SftpRemoteId, secondary: SftpRemoteId) -> SftpRelayLaunch {
        use oxideterm_sftp::{RemoteRelayDisposition, SftpRelayRequest};

        let profile_id = primary.standalone_endpoint_id().map(ToOwned::to_owned);
        let (source, destination, source_path, destination_path) = match self.direction {
            SftpTransferDirection::Upload => (
                primary,
                secondary.clone(),
                self.local_path,
                self.remote_path,
            ),
            SftpTransferDirection::Download => (
                secondary.clone(),
                primary,
                self.remote_path,
                self.local_path,
            ),
        };
        let disposition = match self.download_disposition {
            LocalDownloadDisposition::ReplaceExisting => RemoteRelayDisposition::ReplaceExisting,
            LocalDownloadDisposition::CreateNew | LocalDownloadDisposition::ResumeVerified => {
                RemoteRelayDisposition::CreateNew
            }
        };
        SftpRelayLaunch {
            id: self.id,
            remote_id: secondary,
            source,
            destination,
            profile_id,
            request: SftpRelayRequest {
                transfer_id: self.transfer_id,
                direction: self.direction,
                is_directory: self.is_directory,
                source_path,
                destination_path,
                disposition,
                context: None,
                resume: self.resume_progress,
            },
        }
    }
}

impl SftpRelayLaunch {
    pub fn storage_key(&self) -> String {
        format!(
            "relay:{}:{}",
            self.source.storage_key(),
            self.destination.storage_key()
        )
    }

    pub fn bind_profile_revision(&mut self, revision: Option<String>) {
        self.request.context =
            self.profile_id
                .clone()
                .zip(revision)
                .and_then(|(profile_id, profile_revision)| {
                    Some(oxideterm_sftp::RemoteRelayProgressContext {
                        profile_id,
                        profile_revision,
                        source_endpoint_id: self.source.standalone_endpoint_id()?.to_owned(),
                        destination_endpoint_id: self
                            .destination
                            .standalone_endpoint_id()?
                            .to_owned(),
                    })
                });
    }
}

pub enum SftpResumeLaunch {
    Transfer(SftpTransferLaunch),
    Relay(SftpRelayLaunch),
}

pub enum SftpTransferControl {
    Pause(String),
    Resume(String),
    Cancel(String),
}

impl SftpWorkspaceEntity {
    #[cfg(not(target_family = "wasm"))]
    pub fn prepare_preview_download(
        &mut self,
        remote_id: SftpRemoteId,
        name: &str,
        policy: oxideterm_settings::ConflictAction,
        protocol: RemoteTransferProtocol,
        cx: &mut Context<Self>,
    ) -> Option<SftpTransferLaunch> {
        let remote_path = self.preview_path.clone()?;
        if self.pair_primary_remote_id.is_none() {
            let source = self
                .remote_files
                .iter()
                .find(|file| file.path == remote_path)
                .cloned()
                .unwrap_or_else(|| {
                    sftp_file_entry(name.to_owned(), remote_path, SftpFileType::File, 0, None)
                });
            let pending = self.pending_tree_download(source);
            self.queue_local_download(remote_id, vec![pending], policy, protocol, cx);
            return None;
        }
        let local_path = join_local_path(&self.local_path, name);
        let size = self
            .remote_files
            .iter()
            .find(|file| file.path == remote_path)
            .map_or(1, |file| file.size.max(1));
        let transfer_id = new_sftp_transfer_id(&remote_id, name);
        let id = self.next_transfer_id;
        self.next_transfer_id += 1;
        self.transfers.push(SftpTransferItem {
            id,
            transfer_id: transfer_id.clone(),
            batch_id: None,
            remote_id: remote_id.clone(),
            name: name.to_owned(),
            local_path: local_path.clone(),
            remote_path: remote_path.clone(),
            direction: SftpTransferDirection::Download,
            protocol,
            size,
            transferred: 0,
            speed: 0,
            state: SftpTransferState::Pending,
            error: None,
        });
        cx.notify();
        Some(SftpTransferLaunch {
            id,
            transfer_id,
            remote_id,
            direction: SftpTransferDirection::Download,
            is_directory: false,
            local_path,
            remote_path,
            resume_progress: None,
            download_disposition: LocalDownloadDisposition::CreateNew,
            protocol_override: None,
        })
    }

    pub fn prepare_quick_scp_download(
        &mut self,
        missing_path_error: String,
        cx: &mut Context<Self>,
    ) -> Option<SftpPendingTransfer> {
        let remote_path = self.remote_path_input.trim();
        let Some(name) = remote_path
            .trim_end_matches(['/', '\\'])
            .rsplit(['/', '\\'])
            .next()
            .filter(|name| !name.is_empty() && *name != "." && *name != "..")
        else {
            self.init_error = Some(SftpViewError::Operation(missing_path_error));
            cx.notify();
            return None;
        };
        Some(SftpPendingTransfer {
            name: name.to_string(),
            direction: SftpTransferDirection::Download,
            source: sftp_file_entry(
                name.to_owned(),
                remote_path.to_owned(),
                SftpFileType::File,
                0,
                None,
            ),
            protocol_override: Some(RemoteTransferProtocol::Scp),
        })
    }

    // Only reset the page's recovery state. Transfers and their leases belong
    // to the runtime, including when a pane changes login or goes away.
    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn reset_transfer_scope(&mut self) {
        self.transfer_generation = self.transfer_generation.wrapping_add(1);
        self.restore_transfers = true;
        self.incomplete_load_inflight = false;
        self.incomplete_load_remote = None;
        self.incomplete_load_pending_remote = None;
        self.incomplete_transfers.clear();
        self.show_incomplete = false;
        self.background_changes = None;
    }

    pub fn begin_incomplete_transfer_load(&mut self, remote_id: SftpRemoteId) -> bool {
        if self.incomplete_load_inflight {
            if self.incomplete_load_remote.as_ref() != Some(&remote_id) {
                self.incomplete_load_pending_remote = Some(remote_id);
            }
            return false;
        }
        self.incomplete_load_inflight = true;
        self.incomplete_load_remote = Some(remote_id);
        true
    }

    pub fn prepare_manual_resume(
        &mut self,
        remote_id: SftpRemoteId,
        transfer_id: &str,
        cx: &mut Context<Self>,
    ) -> Option<SftpResumeLaunch> {
        let progress = self.take_incomplete_progress_for_resume(transfer_id, cx)?;
        let relay = progress.remote_relay.as_ref().map(|relay| {
            let source = SftpRemoteId::Standalone(relay.source_endpoint_id.clone());
            let destination = SftpRemoteId::Standalone(relay.destination_endpoint_id.clone());
            (source, destination)
        });
        let launch = self.prepare_reconnect_resume(remote_id, progress, true)?;
        let Some((source, destination)) = relay else {
            return Some(SftpResumeLaunch::Transfer(launch));
        };
        if launch.is_directory {
            return None;
        }
        let (primary, secondary) = match launch.direction {
            SftpTransferDirection::Upload => (source, destination),
            SftpTransferDirection::Download => (destination, source),
        };
        Some(SftpResumeLaunch::Relay(
            launch.into_relay(primary, secondary),
        ))
    }

    fn take_incomplete_progress_for_resume(
        &mut self,
        transfer_id: &str,
        cx: &mut Context<Self>,
    ) -> Option<StoredTransferProgress> {
        let index = self
            .incomplete_transfers
            .iter()
            .position(|progress| progress.transfer_id == transfer_id)?;
        if !self.incomplete_transfers[index].is_incomplete() {
            return None;
        }
        let progress = self.incomplete_transfers.remove(index);
        if self.incomplete_transfers.is_empty() {
            self.show_incomplete = false;
        }
        cx.notify();
        Some(progress)
    }

    pub fn prepare_reconnect_resume(
        &mut self,
        remote_id: SftpRemoteId,
        progress: StoredTransferProgress,
        show_in_current_view: bool,
    ) -> Option<SftpTransferLaunch> {
        if !progress.is_incomplete() || !progress.protocol.supports_restart_resume() {
            return None;
        }
        let launch = self.prepare_resumed_transfer(remote_id, progress, show_in_current_view);
        Some(launch)
    }

    pub(crate) fn prepare_resumed_transfer(
        &mut self,
        remote_id: SftpRemoteId,
        progress: StoredTransferProgress,
        show_in_current_view: bool,
    ) -> SftpTransferLaunch {
        let oxideterm_sftp::ResumedTransferPaths {
            direction,
            local_path,
            remote_path,
            name,
            is_directory,
        } = oxideterm_sftp::ResumedTransferPaths::from_progress(&progress);
        let id = self.next_transfer_id;
        self.next_transfer_id += 1;
        let transfer_id = progress.transfer_id.clone();

        if show_in_current_view {
            self.incomplete_transfers
                .retain(|item| item.transfer_id != transfer_id);
            if self.incomplete_transfers.is_empty() {
                self.show_incomplete = false;
            }
            self.transfers.push(SftpTransferItem {
                id,
                transfer_id: transfer_id.clone(),
                batch_id: None,
                remote_id: remote_id.clone(),
                name: if is_directory {
                    format!("{name}/")
                } else {
                    name
                },
                local_path: local_path.clone(),
                remote_path: remote_path.clone(),
                direction,
                protocol: progress.protocol,
                size: progress.total_bytes.max(1),
                transferred: progress.transferred_bytes,
                speed: 0,
                state: SftpTransferState::Pending,
                error: None,
            });
        }

        SftpTransferLaunch {
            id,
            transfer_id,
            remote_id,
            direction,
            is_directory,
            local_path,
            remote_path,
            resume_progress: Some(progress),
            download_disposition: LocalDownloadDisposition::ResumeVerified,
            protocol_override: None,
        }
    }

    // IDs increase on append; removal and retain preserve order. Sidebar
    // priority is a presentation detail and never reorders the backing queue.
    pub(crate) fn transfer_index(&self, id: u64) -> Option<usize> {
        self.transfers
            .binary_search_by_key(&id, |item| item.id)
            .ok()
    }

    pub fn transfer(&self, id: u64) -> Option<&SftpTransferItem> {
        self.transfer_index(id).map(|index| &self.transfers[index])
    }

    pub fn transfer_mut(&mut self, id: u64) -> Option<&mut SftpTransferItem> {
        let index = self.transfer_index(id)?;
        self.queue_revision = self.queue_revision.wrapping_add(1);
        Some(&mut self.transfers[index])
    }

    pub fn set_transfer_state(
        &mut self,
        id: u64,
        state: SftpTransferState,
        cx: &mut Context<Self>,
    ) -> Option<SftpTransferControl> {
        let item = self.transfer_mut(id)?;
        let transfer_id = item.transfer_id.clone();
        item.state = state;
        cx.notify();
        match state {
            SftpTransferState::Paused => Some(SftpTransferControl::Pause(transfer_id)),
            SftpTransferState::Pending | SftpTransferState::Active => {
                Some(SftpTransferControl::Resume(transfer_id))
            }
            SftpTransferState::Cancelled => Some(SftpTransferControl::Cancel(transfer_id)),
            SftpTransferState::Completed | SftpTransferState::Error => None,
        }
    }

    pub fn cancel_or_remove_transfer(
        &mut self,
        id: u64,
        cx: &mut Context<Self>,
    ) -> Option<SftpTransferControl> {
        let index = self.transfer_index(id)?;
        let active = matches!(
            self.transfers[index].state,
            SftpTransferState::Active | SftpTransferState::Pending | SftpTransferState::Paused
        );
        let control = if active {
            let transfer_id = self.transfers[index].transfer_id.clone();
            self.transfers[index].state = SftpTransferState::Cancelled;
            self.queue_revision = self.queue_revision.wrapping_add(1);
            Some(SftpTransferControl::Cancel(transfer_id))
        } else {
            self.transfers.remove(index);
            None
        };
        cx.notify();
        control
    }

    pub(crate) fn merge_background_transfers(
        &mut self,
        remote_id: SftpRemoteId,
        snapshots: Vec<BackgroundTransferSnapshot>,
    ) {
        if snapshots.len() <= 1 {
            if let Some(snapshot) = snapshots.into_iter().next() {
                let index = self
                    .transfers
                    .iter()
                    .position(|item| item.transfer_id == snapshot.id)
                    .unwrap_or(self.transfers.len());
                self.merge_background_transfer(remote_id, snapshot, index);
            }
            return;
        }
        // A resumed transfer may have more than one row. Preserve first-match semantics.
        let mut positions = HashMap::with_capacity(self.transfers.len() + snapshots.len());
        for (index, item) in self.transfers.iter().enumerate() {
            positions.entry(item.transfer_id.as_str()).or_insert(index);
        }
        let mut next = self.transfers.len();
        let indices = snapshots
            .iter()
            .map(|snapshot| {
                *positions.entry(snapshot.id.as_str()).or_insert_with(|| {
                    let index = next;
                    next += 1;
                    index
                })
            })
            .collect::<Vec<_>>();
        drop(positions);
        for (snapshot, index) in snapshots.into_iter().zip(indices) {
            self.merge_background_transfer(remote_id.clone(), snapshot, index);
        }
    }

    fn merge_background_transfer(
        &mut self,
        remote_id: SftpRemoteId,
        snapshot: BackgroundTransferSnapshot,
        index: usize,
    ) {
        let direction = match snapshot.direction {
            BackgroundTransferDirection::Upload => SftpTransferDirection::Upload,
            BackgroundTransferDirection::Download => SftpTransferDirection::Download,
        };
        let state = sftp_transfer_state_from_background(snapshot.state);
        let size = snapshot.size.max(1);
        if let Some(item) = self.transfers.get_mut(index) {
            if item.remote_id != remote_id || item.state != state || item.error != snapshot.error {
                self.queue_revision = self.queue_revision.wrapping_add(1);
            }
            item.remote_id = remote_id;
            item.name = snapshot.name;
            item.local_path = snapshot.local_path;
            item.remote_path = snapshot.remote_path;
            item.direction = direction;
            if snapshot.size > 0 {
                item.size = snapshot.size;
            } else if item.size == 0 {
                item.size = size;
            }
            item.transferred = snapshot.transferred;
            item.speed = snapshot.backend_speed.unwrap_or(item.speed);
            item.state = state;
            item.error = snapshot.error;
            return;
        }

        let id = self.next_transfer_id;
        self.next_transfer_id += 1;
        self.transfers.push(SftpTransferItem {
            id,
            transfer_id: snapshot.id,
            batch_id: None,
            remote_id,
            name: snapshot.name,
            local_path: snapshot.local_path,
            remote_path: snapshot.remote_path,
            direction,
            protocol: snapshot.protocol,
            size,
            transferred: snapshot.transferred,
            speed: snapshot.backend_speed.unwrap_or_default(),
            state,
            error: snapshot.error,
        });
    }

    pub fn interrupt_transfers_by_remote(
        &mut self,
        remote_id: &SftpRemoteId,
        error: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        let mut changed = false;
        for transfer in &mut self.transfers {
            if &transfer.remote_id == remote_id
                && matches!(
                    transfer.state,
                    SftpTransferState::Active
                        | SftpTransferState::Pending
                        | SftpTransferState::Paused
                )
            {
                transfer.state = SftpTransferState::Error;
                transfer.error = Some(error.to_string());
                changed = true;
            }
        }
        if changed {
            self.queue_revision = self.queue_revision.wrapping_add(1);
            cx.notify();
        }
        changed
    }
}

impl SftpWorkspaceEntity {
    // Browser streams finish only after the destination commits the last chunk.
    pub fn update_stream_progress(
        &mut self,
        id: u64,
        size: u64,
        transferred: u64,
        cx: &mut Context<Self>,
    ) {
        let Some(index) = self.transfer_index(id) else {
            return;
        };
        let item = &mut self.transfers[index];
        if item.state != SftpTransferState::Active {
            item.state = SftpTransferState::Active;
            self.queue_revision = self.queue_revision.wrapping_add(1);
        } else if item.size == size && item.transferred == transferred {
            return;
        }
        item.size = size;
        item.transferred = transferred;
        self.notify_transfer_queue(cx);
    }

    pub fn notify_transfer_queue(&self, cx: &mut Context<Self>) {
        if let Some(view) = &self.feature_views.queue {
            view.update(cx, |_, cx| cx.notify());
        }
    }
}
