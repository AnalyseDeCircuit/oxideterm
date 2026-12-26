// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;

pub enum SftpConflictDecision {
    Cancel,
    #[cfg(not(target_family = "wasm"))]
    Queued,
    Continue,
    Execute {
        pending_transfers: Vec<SftpPendingTransfer>,
        resolved_actions: HashMap<String, SftpConflictResolution>,
    },
}

impl SftpWorkspaceEntity {
    pub fn dismiss_context_menu(&mut self, cx: &mut Context<Self>) -> bool {
        let changed = self.clear_context_menu_immediately();
        if changed {
            cx.notify();
        }
        changed
    }

    pub fn open_context_menu(
        &mut self,
        pane: SftpPane,
        file: Option<SftpFileEntry>,
        x: f32,
        y: f32,
        cx: &mut Context<Self>,
    ) {
        self.active_pane = pane;
        if let Some(file) = file.as_ref() {
            let selected = match pane {
                SftpPane::Local => &mut self.local_selected,
                SftpPane::Remote => &mut self.remote_selected,
            };
            if oxideterm_gpui_ui::context_menu::preserve_or_move_context_selection(
                selected,
                file.name.clone(),
            ) {
                match pane {
                    SftpPane::Local => self.local_last_selected = Some(file.name.clone()),
                    SftpPane::Remote => self.remote_last_selected = Some(file.name.clone()),
                }
            }
        }
        self.bookmark_menu = None;
        self.action_menu = None;
        self.context_menu_presence.reopen();
        self.context_menu_exit_generation = None;
        self.context_menu = Some(SftpContextMenu {
            pane,
            file,
            x,
            y,
            tree: false,
            page: SftpContextMenuPage::Main,
        });
        cx.notify();
    }

    /// Open the flat-pane menu for a tree row. Tree children are not part of
    /// `remote_files`, so the row itself becomes the absolute operation target.
    pub fn open_tree_context_menu(
        &mut self,
        file: SftpFileEntry,
        x: f32,
        y: f32,
        cx: &mut Context<Self>,
    ) {
        self.set_input_focus(None, cx);
        self.select_tree_file(file.path.clone());
        self.bookmark_menu = None;
        self.action_menu = None;
        self.context_menu_presence.reopen();
        self.context_menu_exit_generation = None;
        self.context_menu = Some(SftpContextMenu {
            pane: SftpPane::Remote,
            file: Some(file),
            x,
            y,
            tree: true,
            page: SftpContextMenuPage::Main,
        });
        cx.notify();
    }

    pub fn open_rename_dialog(
        &mut self,
        pane: SftpPane,
        old_name: String,
        old_path: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.dialog_value.clone_from(&old_name);
        self.set_dialog(SftpDialog::Rename {
            pane,
            old_name,
            old_path,
        });
        self.set_input_focus(Some(SftpInput::DialogValue), cx);
        cx.notify();
    }

    pub fn open_new_folder_dialog(
        &mut self,
        pane: SftpPane,
        remote_path: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.dialog_value.clear();
        self.set_dialog(SftpDialog::NewFolder { pane, remote_path });
        self.set_input_focus(Some(SftpInput::DialogValue), cx);
        cx.notify();
    }

    pub fn open_permissions_dialog(
        &mut self,
        pane: SftpPane,
        targets: Vec<oxideterm_sftp::ChmodTarget>,
        cx: &mut Context<Self>,
    ) {
        if targets.is_empty() {
            return;
        }
        let modes = targets
            .iter()
            .map(|target| target.current_mode)
            .collect::<Vec<_>>();
        let initial_draft = oxideterm_sftp::PermissionModeDraft::from_modes(&modes);
        let special_expanded = initial_draft.has_special_bits_active_or_mixed(&modes);
        let display_path = if targets.len() == 1 {
            oxideterm_sftp::display_remote_path(&targets[0].path).into_owned()
        } else {
            String::new()
        };
        self.dialog_value = initial_draft.format_exact_octal().unwrap_or_default();
        self.set_dialog(SftpDialog::Permissions {
            pane,
            targets,
            display_path,
            initial_draft,
            draft: initial_draft,
            special_expanded,
            octal_invalid: false,
        });
        self.set_input_focus(None, cx);
        cx.notify();
    }

    pub fn toggle_permissions_bit(&mut self, bit: u32, cx: &mut Context<Self>) {
        let Some(SftpDialog::Permissions {
            draft,
            octal_invalid,
            ..
        }) = self.dialog.as_mut()
        else {
            return;
        };
        draft.toggle_bit(bit);
        let next_octal = draft.format_exact_octal().unwrap_or_default();
        *octal_invalid = false;
        self.dialog_value = next_octal;
        if self.focused_input == Some(SftpInput::DialogValue) {
            self.set_input_focus(None, cx);
        }
        cx.notify();
    }

    pub fn toggle_permissions_special_expanded(&mut self, cx: &mut Context<Self>) {
        let Some(SftpDialog::Permissions {
            special_expanded, ..
        }) = self.dialog.as_mut()
        else {
            return;
        };
        *special_expanded = !*special_expanded;
        cx.notify();
    }

    /// Keep permissions checkboxes or sudo elevation dialog state synchronized with text edits.
    pub fn sync_dialog_input_changed(&mut self, input: SftpInput) {
        if let Some(SftpDialog::Elevate {
            selected_credential,
            error,
            ..
        }) = self.dialog.as_mut()
        {
            if matches!(
                input,
                SftpInput::ElevatePassword | SftpInput::ElevateUser | SftpInput::ElevateServerPath
            ) {
                *error = None;
            }
            if input == SftpInput::ElevatePassword && !self.dialog_elevate_password.is_empty() {
                // Typing a one-shot password switches away from any saved credential chip.
                *selected_credential = None;
            }
            return;
        }
        if input != SftpInput::DialogValue {
            return;
        }
        let raw = self.dialog_value.trim().to_owned();
        let Some(SftpDialog::Permissions {
            initial_draft,
            draft,
            special_expanded,
            octal_invalid,
            ..
        }) = self.dialog.as_mut()
        else {
            return;
        };
        if raw.is_empty() {
            // Clearing a mixed-mode field restores the original per-file tri-state draft.
            if initial_draft.exact_mode().is_none() {
                *draft = *initial_draft;
            }
            *octal_invalid = false;
            return;
        }
        if let Some(mode) = oxideterm_sftp::parse_octal_permissions(&raw) {
            draft.apply_octal(mode);
            *octal_invalid = false;
            if mode & oxideterm_sftp::SPECIAL_MASK != 0 {
                *special_expanded = true;
            }
        } else {
            *octal_invalid = true;
        }
    }

    pub fn can_submit_permissions(&self) -> bool {
        let Some(SftpDialog::Permissions {
            targets,
            draft,
            octal_invalid,
            ..
        }) = self.dialog.as_ref()
        else {
            return false;
        };
        if targets.is_empty() || *octal_invalid {
            return false;
        }
        // Do not submit a stale exact mode if the user cleared the octal field.
        if self.dialog_value.trim().is_empty() && draft.exact_mode().is_some() {
            return false;
        }
        let has_unknown = targets.iter().any(|target| target.current_mode.is_none());
        draft.can_apply(has_unknown)
    }

    pub fn open_elevate_dialog(
        &mut self,
        pane: SftpPane,
        remote_id: SftpRemoteId,
        host_title: String,
        saved_credentials: Vec<SftpElevationCredentialChoice>,
        cx: &mut Context<Self>,
    ) {
        zeroize::Zeroize::zeroize(&mut *self.dialog_elevate_password);
        self.dialog_elevate_user = oxideterm_sftp::DEFAULT_SUDO_USER.to_owned();
        self.dialog_elevate_server_path.clear();
        let selected_credential = (!saved_credentials.is_empty()).then_some(0);
        if let Some(choice) = selected_credential.and_then(|idx| saved_credentials.get(idx))
            && let Some(user) = choice.username_hint.as_deref().map(str::trim)
            && !user.is_empty()
        {
            self.dialog_elevate_user = user.to_owned();
        }
        let initial_focus = if selected_credential.is_some() {
            None
        } else {
            Some(SftpInput::ElevatePassword)
        };
        self.set_dialog(SftpDialog::Elevate {
            pane,
            remote_id,
            host_title,
            saved_credentials,
            selected_credential,
            advanced_expanded: false,
            submitting: false,
            error: None,
        });
        self.clear_context_menu_immediately();
        self.set_input_focus(initial_focus, cx);
        cx.notify();
    }

    pub fn select_elevate_credential(&mut self, index: Option<usize>, cx: &mut Context<Self>) {
        let Some(SftpDialog::Elevate {
            saved_credentials,
            selected_credential,
            submitting,
            error,
            ..
        }) = self.dialog.as_mut()
        else {
            return;
        };
        if *submitting {
            return;
        }
        let next = index.filter(|&idx| idx < saved_credentials.len());
        if *selected_credential == next {
            // Clicking the active saved credential chip deselects it so the user can enter a temporary password.
            *selected_credential = None;
            *error = None;
            self.set_input_focus(Some(SftpInput::ElevatePassword), cx);
            cx.notify();
            return;
        }
        *selected_credential = next;
        *error = None;
        if let Some(choice) = next.and_then(|idx| saved_credentials.get(idx)) {
            zeroize::Zeroize::zeroize(&mut *self.dialog_elevate_password);
            if let Some(user) = choice.username_hint.as_deref().map(str::trim)
                && !user.is_empty()
            {
                self.dialog_elevate_user = user.to_owned();
            }
            if self.focused_input == Some(SftpInput::ElevatePassword) {
                self.set_input_focus(None, cx);
            }
        } else {
            self.set_input_focus(Some(SftpInput::ElevatePassword), cx);
        }
        cx.notify();
    }

    pub fn toggle_elevate_advanced(&mut self, cx: &mut Context<Self>) {
        let Some(SftpDialog::Elevate {
            advanced_expanded, ..
        }) = self.dialog.as_mut()
        else {
            return;
        };
        *advanced_expanded = !*advanced_expanded;
        cx.notify();
    }

    pub fn can_submit_elevation(&self) -> bool {
        let Some(SftpDialog::Elevate { submitting, .. }) = self.dialog.as_ref() else {
            return false;
        };
        !*submitting
    }

    pub fn pane_elevation(&self, pane: SftpPane) -> Option<&oxideterm_sftp::SftpElevationInfo> {
        match pane {
            SftpPane::Local => self.pair_primary_elevation.as_ref(),
            SftpPane::Remote => self.remote_elevation.as_ref(),
        }
    }

    #[cfg(not(target_family = "wasm"))]
    pub fn pane_elevated_handle(
        &self,
        pane: SftpPane,
    ) -> Option<Arc<crate::native::SftpElevatedHandle>> {
        match pane {
            SftpPane::Local => self.pair_primary_elevated_handle.clone(),
            SftpPane::Remote => self.remote_elevated_handle.clone(),
        }
    }

    pub fn clear_elevation(
        &mut self,
        pane: SftpPane,
        cx: &mut Context<Self>,
    ) -> Option<oxideterm_sftp::SftpElevationInfo> {
        let removed = match pane {
            SftpPane::Local => {
                #[cfg(not(target_family = "wasm"))]
                {
                    self.pair_primary_elevated_handle = None;
                }
                self.pair_primary_elevation.take()
            }
            SftpPane::Remote => {
                #[cfg(not(target_family = "wasm"))]
                {
                    self.remote_elevated_handle = None;
                }
                self.remote_elevation.take()
            }
        };
        if removed.is_some() {
            #[cfg(not(target_family = "wasm"))]
            self.reset_browse(pane);
            cx.notify();
        }
        removed
    }

    pub(crate) fn clear_all_elevations(&mut self) {
        self.remote_elevation = None;
        self.pair_primary_elevation = None;
        #[cfg(not(target_family = "wasm"))]
        {
            self.remote_elevated_handle = None;
            self.pair_primary_elevated_handle = None;
        }
    }

    /// Drop any elevated SFTP session bound to `remote_id` when its underlying SSH transport disconnects or reconnects.
    pub fn invalidate_elevation_for_remote(
        &mut self,
        remote_id: &SftpRemoteId,
        active_connection_id: Option<&str>,
        cx: &mut Context<Self>,
    ) -> Vec<String> {
        let mut dropped_users = Vec::new();
        #[cfg(not(target_family = "wasm"))]
        {
            if let Some(handle) = self.remote_elevated_handle.as_ref()
                && &handle.remote_id == remote_id
                && !handle.is_alive_for(remote_id, active_connection_id)
            {
                if let Some(info) = self.remote_elevation.take() {
                    dropped_users.push(info.target_user);
                }
                self.remote_elevated_handle = None;
                self.reset_browse(SftpPane::Remote);
            }
            if let Some(handle) = self.pair_primary_elevated_handle.as_ref()
                && &handle.remote_id == remote_id
                && !handle.is_alive_for(remote_id, active_connection_id)
            {
                if let Some(info) = self.pair_primary_elevation.take() {
                    dropped_users.push(info.target_user);
                }
                self.pair_primary_elevated_handle = None;
                self.reset_browse(SftpPane::Local);
            }
        }
        #[cfg(target_family = "wasm")]
        let _ = (remote_id, active_connection_id);
        if !dropped_users.is_empty() {
            cx.notify();
        }
        dropped_users
    }

    pub fn selected_transfer_names(&self, pane: SftpPane) -> Vec<String> {
        match pane {
            SftpPane::Local => self.local_selected.iter().cloned().collect(),
            SftpPane::Remote => self.remote_selected.iter().cloned().collect(),
        }
    }

    pub fn named_files(
        &self,
        pane: SftpPane,
        selected_names: impl Iterator<Item = String>,
    ) -> impl Iterator<Item = (String, &SftpFileEntry)> {
        let source_files = match pane {
            SftpPane::Local => &self.local_files,
            SftpPane::Remote => &self.remote_files,
        };
        let mut by_name = HashMap::new();
        if !matches!(selected_names.size_hint().1, Some(0 | 1)) {
            by_name.reserve(source_files.len());
            for file in source_files.iter() {
                by_name.entry(file.name.as_str()).or_insert(file);
            }
        }
        selected_names.filter_map(move |name| {
            let file = if by_name.is_empty() {
                source_files.iter().find(|file| file.name == name)
            } else {
                by_name.get(name.as_str()).copied()
            };
            file.map(|source| (name, source))
        })
    }

    pub fn pending_named_transfers(
        &self,
        pane: SftpPane,
        direction: SftpTransferDirection,
        selected_names: Vec<String>,
    ) -> Vec<SftpPendingTransfer> {
        self.named_files(pane, selected_names.into_iter())
            .map(|(name, source)| SftpPendingTransfer {
                name: if direction == SftpTransferDirection::Download
                    && self.pair_primary_remote_id.is_none()
                {
                    oxideterm_sftp::local_download_name(&name)
                } else {
                    name
                },
                direction,
                source: source.clone(),
                protocol_override: None,
            })
            .collect()
    }

    pub fn transfer_conflicts(
        &self,
        pending_transfers: &[SftpPendingTransfer],
    ) -> Vec<SftpConflictInfo> {
        let Some(direction) = pending_transfers.first().map(|transfer| transfer.direction) else {
            return Vec::new();
        };
        sftp_transfer_conflicts(pending_transfers, self.target_files(direction))
    }

    pub fn begin_transfer_conflicts(
        &mut self,
        conflicts: Vec<SftpConflictInfo>,
        pending_transfers: Vec<SftpPendingTransfer>,
        cx: &mut Context<Self>,
    ) {
        self.conflict_state = Some(SftpConflictState {
            #[cfg(not(target_family = "wasm"))]
            download: None,
            conflicts,
            current_index: 0,
            pending_transfers,
            resolved_actions: HashMap::new(),
            apply_to_all: false,
        });
        self.set_dialog(SftpDialog::Conflict);
        self.clear_context_menu_immediately();
        cx.notify();
    }

    pub(crate) fn target_files(&self, direction: SftpTransferDirection) -> &[SftpFileEntry] {
        match direction {
            SftpTransferDirection::Upload => &self.remote_files,
            SftpTransferDirection::Download => &self.local_files,
        }
    }

    pub fn prepare_transfer_launches(
        &mut self,
        remote_id: SftpRemoteId,
        pending_transfers: Vec<SftpPendingTransfer>,
        resolved_actions: HashMap<String, SftpConflictResolution>,
        explicit_target: Option<(&str, &[SftpFileEntry])>,
        configured_protocol: RemoteTransferProtocol,
        cx: &mut Context<Self>,
    ) -> Vec<SftpTransferLaunch> {
        if explicit_target.is_none() && self.transfer_blocked() {
            return Vec::new();
        }
        let Some(direction) = pending_transfers.first().map(|transfer| transfer.direction) else {
            return Vec::new();
        };

        // Resolve names against the target snapshot before mutating queue state.
        // Terminal drops and native downloads carry their own destination snapshot.
        let target_files = match explicit_target {
            Some((_, target_files)) => target_files,
            None => self.target_files(direction),
        };
        let mut batch = SftpTransferBatch {
            direction,
            total: 0,
            success: 0,
            failed: 0,
            skipped: 0,
            queued: 0,
        };
        // A generated name must not take an original name from a later file in this batch.
        let mut reserved: HashSet<String> = if resolved_actions
            .values()
            .any(|r| *r == SftpConflictResolution::Rename)
        {
            target_files
                .iter()
                .map(|f| f.name.clone())
                .chain(pending_transfers.iter().map(|p| p.name.clone()))
                .collect()
        } else {
            HashSet::new()
        };
        let mut target_times = HashMap::new();
        if resolved_actions
            .values()
            .any(|action| *action == SftpConflictResolution::SkipOlder)
        {
            for file in target_files
                .iter()
                .filter(|file| file.file_type != SftpFileType::Directory)
            {
                target_times
                    .entry(file.name.as_str())
                    .or_insert(file.modified);
            }
        }
        let planned_transfers = pending_transfers
            .into_iter()
            .filter_map(|transfer| {
                let resolution = resolved_actions.get(&transfer.name).copied();
                // Unknown times never authorize an overwrite.
                let replace = match resolution {
                    Some(SftpConflictResolution::Skip) => {
                        batch.skipped += 1;
                        return None;
                    }
                    Some(SftpConflictResolution::SkipOlder) => {
                        match (
                            transfer.source.modified,
                            target_times.get(transfer.name.as_str()).copied().flatten(),
                        ) {
                            (Some(source), Some(target)) if source <= target => {
                                batch.skipped += 1;
                                return None;
                            }
                            (Some(_), Some(_)) => true,
                            _ => false,
                        }
                    }
                    Some(SftpConflictResolution::Overwrite) => true,
                    _ => false,
                };
                let target_name = if resolution == Some(SftpConflictResolution::Rename) {
                    let name =
                        oxideterm_sftp::unique_conflict_name_by(&transfer.name, |candidate| {
                            reserved.contains(candidate)
                        });
                    reserved.insert(name.clone());
                    name
                } else {
                    transfer.name.clone()
                };
                if transfer.source.file_type == SftpFileType::Directory {
                    batch.queued += 1;
                }
                batch.total += 1;
                Some((transfer, target_name, replace))
            })
            .collect::<Vec<_>>();

        let batch_id = self.next_transfer_batch_id;
        self.next_transfer_batch_id += 1;
        let mut launches = Vec::with_capacity(planned_transfers.len());
        for (transfer, target_name, replace) in planned_transfers {
            let id = self.next_transfer_id;
            self.next_transfer_id += 1;
            let transfer_id = new_sftp_transfer_id(&remote_id, &transfer.name);
            let is_directory = transfer.source.file_type == SftpFileType::Directory;
            let local_path = match direction {
                SftpTransferDirection::Upload => transfer.source.path.clone(),
                SftpTransferDirection::Download => join_local_path(
                    explicit_target.map_or(self.local_path.as_str(), |(directory, _)| directory),
                    &target_name,
                ),
            };
            let remote_path = match direction {
                SftpTransferDirection::Upload => {
                    let target_dir = explicit_target
                        .map(|(target_dir, _)| target_dir)
                        .unwrap_or(&self.remote_path);
                    join_sftp_path(target_dir, &target_name)
                }
                SftpTransferDirection::Download => transfer.source.path,
            };
            let protocol = transfer.protocol_override.unwrap_or(configured_protocol);
            let download_disposition = if replace {
                LocalDownloadDisposition::ReplaceExisting
            } else {
                LocalDownloadDisposition::CreateNew
            };
            self.transfers.push(SftpTransferItem {
                id,
                transfer_id: transfer_id.clone(),
                batch_id: Some(batch_id),
                remote_id: remote_id.clone(),
                name: if is_directory {
                    format!("{target_name}/")
                } else {
                    target_name
                },
                local_path: local_path.clone(),
                remote_path: remote_path.clone(),
                direction,
                protocol,
                size: transfer.source.size.max(1),
                transferred: 0,
                speed: 0,
                state: SftpTransferState::Pending,
                error: None,
            });
            launches.push(SftpTransferLaunch {
                id,
                transfer_id,
                remote_id: remote_id.clone(),
                direction,
                is_directory,
                local_path,
                remote_path,
                resume_progress: None,
                download_disposition,
                protocol_override: transfer.protocol_override,
            });
        }
        if batch.total > 0 {
            self.transfer_batches.insert(batch_id, batch);
            cx.notify();
        }
        launches
    }

    pub fn toggle_conflict_apply_all(&mut self, cx: &mut Context<Self>) {
        if let Some(conflict) = self.conflict_state.as_mut() {
            conflict.apply_to_all = !conflict.apply_to_all;
            cx.notify();
        }
    }

    pub fn resolve_transfer_conflict(
        &mut self,
        resolution: SftpConflictResolution,
        cx: &mut Context<Self>,
    ) -> SftpConflictDecision {
        let Some(mut conflict_state) = self.conflict_state.take() else {
            return SftpConflictDecision::Cancel;
        };
        if conflict_state.conflicts.is_empty() {
            cx.notify();
            return SftpConflictDecision::Cancel;
        }

        let current_index = conflict_state.current_index;
        if conflict_state.apply_to_all {
            for conflict in conflict_state.conflicts.iter().skip(current_index) {
                conflict_state
                    .resolved_actions
                    .insert(conflict.file_name.clone(), resolution);
            }
            cx.notify();
            return self.finish_transfer_conflict(conflict_state, cx);
        }

        if let Some(conflict) = conflict_state.conflicts.get(current_index) {
            conflict_state
                .resolved_actions
                .insert(conflict.file_name.clone(), resolution);
        }
        if current_index + 1 < conflict_state.conflicts.len() {
            conflict_state.current_index += 1;
            conflict_state.apply_to_all = false;
            self.conflict_state = Some(conflict_state);
            self.set_dialog(SftpDialog::Conflict);
            cx.notify();
            SftpConflictDecision::Continue
        } else {
            cx.notify();
            self.finish_transfer_conflict(conflict_state, cx)
        }
    }

    fn finish_transfer_conflict(
        &mut self,
        conflict: SftpConflictState,
        _cx: &mut Context<Self>,
    ) -> SftpConflictDecision {
        #[cfg(not(target_family = "wasm"))]
        if let Some(target) = conflict.download {
            self.queue_download_check(
                target,
                conflict.pending_transfers,
                conflict.resolved_actions,
                _cx,
            );
            return SftpConflictDecision::Queued;
        }
        SftpConflictDecision::Execute {
            pending_transfers: conflict.pending_transfers,
            resolved_actions: conflict.resolved_actions,
        }
    }

    pub fn cancel_transfer_conflicts(&mut self, cx: &mut Context<Self>) {
        if self.conflict_state.take().is_some() {
            cx.notify();
        }
    }

    pub fn complete_transfer_batch_item(
        &mut self,
        batch_id: u64,
        state: SftpTransferState,
    ) -> Option<SftpTransferBatch> {
        let batch = self.transfer_batches.get_mut(&batch_id)?;
        match state {
            SftpTransferState::Completed => batch.success += 1,
            SftpTransferState::Error => batch.failed += 1,
            SftpTransferState::Cancelled => {
                batch.skipped += 1;
                batch.total -= 1;
            }
            _ => return None,
        }
        if batch.success + batch.failed < batch.total {
            return None;
        }
        self.transfer_batches.remove(&batch_id)
    }
}

#[cfg(not(target_family = "wasm"))]
pub fn build_sftp_pending_uploads(paths: &[std::path::PathBuf]) -> Vec<SftpPendingTransfer> {
    paths
        .iter()
        .filter_map(|path| {
            let normalized = normalize_external_dropped_path(path)?;
            let metadata = std::fs::symlink_metadata(&normalized).ok()?;
            let name = normalized.file_name()?.to_string_lossy().to_string();
            if name.is_empty() {
                return None;
            }
            let modified = metadata
                .modified()
                .ok()
                .and_then(|mtime| mtime.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|duration| duration.as_secs() as i64);
            let source = SftpFileEntry {
                name: name.clone(),
                path: normalized.to_string_lossy().to_string(),
                file_type: if metadata.is_dir() {
                    SftpFileType::Directory
                } else {
                    SftpFileType::File
                },
                size_known: true,
                size: metadata.len(),
                modified,
                permissions: None,
                owner: None,
                group: None,
                is_symlink: metadata.file_type().is_symlink(),
                symlink_target: std::fs::read_link(&normalized)
                    .ok()
                    .map(|target| target.to_string_lossy().to_string()),
            };
            Some(SftpPendingTransfer {
                name,
                direction: SftpTransferDirection::Upload,
                source,
                protocol_override: None,
            })
        })
        .collect()
}

pub fn sftp_terminal_drop_conflict_resolution(
    action: oxideterm_settings::ConflictAction,
) -> SftpConflictResolution {
    match action {
        // A terminal drop has no visible SFTP dialog to ask through; keep both
        // files instead of silently overwriting the destination.
        oxideterm_settings::ConflictAction::Ask => SftpConflictResolution::Rename,
        other => sftp_conflict_resolution_from_settings(other),
    }
}

impl SftpWorkspaceEntity {
    pub fn prepare_interactive_transfers(
        &mut self,
        remote_id: SftpRemoteId,
        pending: Vec<SftpPendingTransfer>,
        clear_selection: Option<SftpPane>,
        policy: oxideterm_settings::ConflictAction,
        protocol: RemoteTransferProtocol,
        cx: &mut Context<Self>,
    ) -> Vec<SftpTransferLaunch> {
        #[cfg(not(target_family = "wasm"))]
        if self.pair_primary_remote_id.is_none()
            && pending
                .first()
                .is_some_and(|t| t.direction == SftpTransferDirection::Download)
        {
            if let Some(pane) = clear_selection
                && self.clear_selection(pane)
            {
                cx.notify();
            }
            self.queue_local_download(remote_id, pending, policy, protocol, cx);
            return Vec::new();
        }
        let conflicts = self.transfer_conflicts(&pending);
        let launches = if !conflicts.is_empty() && policy == oxideterm_settings::ConflictAction::Ask
        {
            self.begin_transfer_conflicts(conflicts, pending, cx);
            Vec::new()
        } else {
            let decision = sftp_conflict_resolution_from_settings(policy);
            let actions = conflicts
                .into_iter()
                .map(|conflict| (conflict.file_name, decision))
                .collect();
            self.prepare_transfer_launches(remote_id, pending, actions, None, protocol, cx)
        };
        if let Some(pane) = clear_selection
            && self.clear_selection(pane)
        {
            cx.notify();
        }
        launches
    }

    pub fn pending_tree_download(&self, file: SftpFileEntry) -> SftpPendingTransfer {
        SftpPendingTransfer {
            name: if self.pair_primary_remote_id.is_some() {
                file.name.clone()
            } else {
                oxideterm_sftp::local_download_name(&file.name)
            },
            direction: SftpTransferDirection::Download,
            source: file,
            protocol_override: None,
        }
    }
}

impl SftpTransferBatch {
    pub fn notice(self, i18n: &oxideterm_i18n::I18n) -> Option<TerminalNotice> {
        let batch = self;
        let is_upload = batch.direction == SftpTransferDirection::Upload;
        let only_queued_directory_transfers =
            batch.queued > 0 && batch.queued == batch.success && batch.failed == 0;
        if only_queued_directory_transfers {
            return None;
        }

        if batch.success > 0 && batch.failed == 0 {
            let description = if batch.skipped > 0 {
                sftp_i18n_transferred_skipped(
                    i18n.t("sftp.toast.transferred_skipped"),
                    batch.success,
                    batch.skipped,
                )
            } else {
                sftp_i18n_count(i18n.t("sftp.toast.transferred_count"), batch.success)
            };
            Some(transfer_notice(
                if is_upload {
                    i18n.t("sftp.toast.upload_complete")
                } else {
                    i18n.t("sftp.toast.download_complete")
                },
                Some(description),
                TerminalNoticeVariant::Success,
            ))
        } else if batch.failed > 0 && batch.success == 0 {
            Some(transfer_notice(
                if is_upload {
                    i18n.t("sftp.toast.upload_failed")
                } else {
                    i18n.t("sftp.toast.download_failed")
                },
                Some(sftp_i18n_count(
                    i18n.t("sftp.toast.failed_count"),
                    batch.failed,
                )),
                TerminalNoticeVariant::Error,
            ))
        } else if batch.success > 0 || batch.failed > 0 {
            Some(transfer_notice(
                if is_upload {
                    i18n.t("sftp.toast.upload_partial")
                } else {
                    i18n.t("sftp.toast.download_partial")
                },
                Some(sftp_i18n_partial_detail(
                    i18n.t("sftp.toast.partial_detail"),
                    batch.success,
                    batch.failed,
                    batch.skipped,
                )),
                TerminalNoticeVariant::Error,
            ))
        } else {
            None
        }
    }
}

fn transfer_notice(
    title: String,
    description: Option<String>,
    variant: TerminalNoticeVariant,
) -> TerminalNotice {
    TerminalNotice {
        title,
        description,
        variant,
        status_text: None,
        progress: None,
    }
}

fn sftp_i18n_transferred_skipped(template: String, count: usize, skipped: usize) -> String {
    template
        .replace("{{count}}", &count.to_string())
        .replace("{{skipped}}", &skipped.to_string())
}

fn sftp_i18n_partial_detail(
    template: String,
    success: usize,
    failed: usize,
    skipped: usize,
) -> String {
    template
        .replace("{{success}}", &success.to_string())
        .replace("{{failed}}", &failed.to_string())
        .replace("{{skipped}}", &skipped.to_string())
}
