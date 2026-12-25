// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use oxideterm_gpui_file_manager::filesystem::FileIo;
use oxideterm_settings::ConflictAction;
use oxideterm_sftp::browser_files::{available_local_download_name, local_download_target};

#[derive(Clone, Debug)]
pub(crate) struct DownloadTarget {
    remote: SftpRemoteId,
    surface: Option<SftpSurfaceId>,
    generation: u64,
    directory: String,
    protocol: RemoteTransferProtocol,
    policy: ConflictAction,
}

impl DownloadTarget {
    fn matches(&self, view: &SftpWorkspaceEntity) -> bool {
        view.current_remote_id.as_ref() == Some(&self.remote)
            && view.current_surface_id == self.surface
            && view.view_generation == self.generation
            && view.local_path == self.directory
            && view.pair_primary_remote_id.is_none()
    }
}

struct DownloadCheck {
    target: DownloadTarget,
    pending: Vec<SftpPendingTransfer>,
    decisions: HashMap<String, SftpConflictResolution>,
}

#[derive(Default)]
pub(crate) struct DownloadQueue {
    waiting: VecDeque<DownloadCheck>,
    task: Option<Task<()>>,
}

impl DownloadQueue {
    pub(crate) fn cancel(&mut self) {
        self.task = None;
        self.waiting.clear();
    }
}

impl DownloadCheck {
    fn can_present(&self, view: &SftpWorkspaceEntity) -> bool {
        match &view.dialog {
            None => true,
            Some(SftpDialog::Preview { .. }) => self
                .pending
                .iter()
                .any(|file| Some(&file.source.path) == view.preview_path.as_ref()),
            _ => false,
        }
    }

    // The sidebar intentionally never lists the local directory. Even in a tab
    // the displayed listing can lag behind a completed download or a local edit.
    fn probe(&mut self) -> std::io::Result<Vec<SftpConflictInfo>> {
        let directory = &self.target.directory;
        let mut conflicts = Vec::new();
        let mut reserved = None;
        for index in 0..self.pending.len() {
            let name = &self.pending[index].name;
            if self.decisions.get(name) == Some(&SftpConflictResolution::Skip) {
                continue;
            }
            let target = local_download_target(directory, name)?;
            if target.is_some() && self.target.policy != ConflictAction::Ask {
                self.decisions
                    .entry(name.clone())
                    .or_insert_with(|| sftp_conflict_resolution_from_settings(self.target.policy));
            }
            if self.decisions.get(name) == Some(&SftpConflictResolution::Rename) {
                // Reserve later original names as well as earlier generated names.
                let reserved = reserved.get_or_insert_with(|| {
                    self.pending
                        .iter()
                        .map(|t| t.name.clone())
                        .collect::<HashSet<_>>()
                });
                let unique = available_local_download_name(directory, name, reserved)?;
                reserved.insert(unique.clone());
                self.decisions.remove(name);
                self.pending[index].name = unique;
            } else if let Some(target) = target {
                let target_modified = target
                    .modified()
                    .ok()
                    .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|duration| duration.as_secs() as i64);
                // Lookup already matched the exact destination, including filesystem
                // case folding. Do not join two large listings again on the UI thread.
                if !self.decisions.contains_key(name) {
                    let source = &self.pending[index].source;
                    conflicts.push(SftpConflictInfo {
                        file_name: name.clone(),
                        source_size: source.size,
                        source_modified: source.modified,
                        target_size: if target.is_dir() { 0 } else { target.len() },
                        target_modified,
                        direction: SftpTransferDirection::Download,
                    });
                } else if self.decisions.get(name) == Some(&SftpConflictResolution::SkipOlder) {
                    // Unknown timestamps (notably quick SCP) never authorize a replacement.
                    let newer = target.is_file()
                        && matches!((self.pending[index].source.modified, target_modified),
                            (Some(source), Some(existing)) if source > existing);
                    self.decisions.insert(
                        name.clone(),
                        if newer {
                            SftpConflictResolution::Overwrite
                        } else {
                            SftpConflictResolution::Skip
                        },
                    );
                }
            } else {
                // An overwrite decision must not turn a now-absent file into
                // an unconditional replacement of a file created later.
                self.decisions.remove(name);
            }
        }
        Ok(conflicts)
    }
}

impl SftpWorkspaceEntity {
    pub(crate) fn retry_local_collision(
        &mut self,
        id: u64,
        remote: &SftpRemoteId,
        transfer_id: &str,
        effects: &mut VecDeque<SftpWorkspaceEffect>,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.current_remote_id.as_ref() != Some(remote) || self.pair_primary_remote_id.is_some()
        {
            return false;
        }
        let Some(index) = self.transfer_index(id).filter(|&index| {
            let item = &self.transfers[index];
            item.transfer_id == transfer_id
                && &item.remote_id == remote
                && item.direction == SftpTransferDirection::Download
                && item.state != SftpTransferState::Cancelled
                && item.batch_id.is_some()
        }) else {
            return false;
        };
        let path = Path::new(&self.transfers[index].local_path);
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            return false;
        };
        if path.parent() != Some(Path::new(&self.local_path)) {
            return false;
        }
        // Only retry this leaf, never its successful siblings. A newly arrived
        // target has no user decision, even if the original batch used overwrite.
        let name = name.to_owned();
        let item = self.transfers.remove(index);
        if let Some(batch_id) = item.batch_id
            && let Some(batch) =
                self.complete_transfer_batch_item(batch_id, SftpTransferState::Cancelled)
        {
            effects.push_back(SftpWorkspaceEffect::TransferBatchCompleted(batch));
        }
        let source = sftp_file_entry(
            name.clone(),
            item.remote_path,
            SftpFileType::File,
            item.size,
            None,
        );
        let pending = SftpPendingTransfer {
            name,
            source,
            direction: SftpTransferDirection::Download,
            protocol_override: Some(item.protocol),
        };
        self.queue_local_download(
            remote.clone(),
            vec![pending],
            ConflictAction::Ask,
            item.protocol,
            cx,
        );
        true
    }

    pub(crate) fn queue_local_download(
        &mut self,
        remote: SftpRemoteId,
        pending: Vec<SftpPendingTransfer>,
        policy: ConflictAction,
        protocol: RemoteTransferProtocol,
        cx: &mut Context<Self>,
    ) {
        let target = DownloadTarget {
            remote,
            surface: self.current_surface_id,
            generation: self.view_generation,
            directory: self.local_path.clone(),
            protocol,
            policy,
        };
        self.queue_download_check(target, pending, HashMap::new(), cx);
    }

    pub(crate) fn queue_download_check(
        &mut self,
        target: DownloadTarget,
        pending: Vec<SftpPendingTransfer>,
        decisions: HashMap<String, SftpConflictResolution>,
        cx: &mut Context<Self>,
    ) {
        let check = DownloadCheck {
            target,
            pending,
            decisions,
        };
        if check.decisions.is_empty() {
            self.downloads.waiting.push_back(check);
        } else {
            self.downloads.waiting.push_front(check);
        }
        self.start_next_download_check(cx);
    }

    pub(crate) fn start_next_download_check(&mut self, cx: &mut Context<Self>) {
        // One modal owns the user's decisions. Keep later batches in order
        // until that modal (including its exit animation) has released them.
        if self.downloads.task.is_some() {
            return;
        }
        while let Some(mut check) = self.downloads.waiting.pop_front() {
            if !check.target.matches(self) {
                continue;
            }
            if !check.can_present(self) {
                self.downloads.waiting.push_front(check);
                return;
            }
            let target = check.target.clone();
            let probe = FileIo::probe(cx, move || {
                let conflicts = check.probe()?;
                Ok((check, conflicts))
            });
            self.downloads.task = probe.deliver(self, cx, move |view, result, cx| {
                view.downloads.task = None;
                if target.matches(view) {
                    match result {
                        Ok((check, conflicts)) => view.apply_download_check(check, conflicts, cx),
                        Err(error) => {
                            view.init_error = Some(SftpViewError::Operation(error));
                            cx.notify();
                        }
                    }
                }
                view.start_next_download_check(cx);
            });
            break;
        }
    }

    fn apply_download_check(
        &mut self,
        check: DownloadCheck,
        conflicts: Vec<SftpConflictInfo>,
        cx: &mut Context<Self>,
    ) {
        if !conflicts.is_empty() {
            if !check.can_present(self) {
                self.downloads.waiting.push_front(check);
                return;
            }
            if self.dialog.is_some() {
                self.stop_preview_media();
            }
            self.begin_transfer_conflicts(conflicts, check.pending, cx);
            if let Some(state) = &mut self.conflict_state {
                state.download = Some(check.target);
                state.resolved_actions = check.decisions;
            }
            return;
        }
        let DownloadCheck {
            target,
            pending,
            decisions,
        } = check;
        let launches = self.prepare_transfer_launches(
            target.remote,
            pending,
            decisions,
            Some((&target.directory, &[])),
            target.protocol,
            cx,
        );
        if !launches.is_empty() {
            cx.emit(SftpWorkspaceEvent::WorkerEffectsReady(
                SftpWorkspaceEffects {
                    delivery: self.worker_sender(),
                    effects: RefCell::new(
                        launches
                            .into_iter()
                            .map(SftpWorkspaceEffect::StartTransfer)
                            .collect(),
                    ),
                },
            ));
        }
    }
}
