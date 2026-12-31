// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;

use oxideterm_sftp::{
    SftpRemoteLoadState, apply_tauri_transfer_completion, apply_tauri_transfer_progress,
    remote_list_result_is_superseded,
};

struct SftpRemoteListOutcome {
    bind_session: Option<(SftpRemoteId, String, String)>,
    load_transfer_state_for: Option<SftpRemoteId>,
    changed: bool,
}

#[derive(Default)]
pub(crate) struct TransferRefresh {
    changes: Vec<SftpDirectoryChange>,
    recovery: bool,
}

impl SftpWorkspaceEntity {
    #[cfg(not(target_family = "wasm"))]
    fn take_remote_browse_request(
        &mut self,
        remote_id: &SftpRemoteId,
        path: &str,
    ) -> Option<oxideterm_audit::AuditContext> {
        self.remote_browse_request
            .take()
            .and_then(|(requested_remote, requested_path, context)| {
                (requested_remote == *remote_id && requested_path == path).then_some(context)
            })
    }

    pub fn remote_load_state(&self) -> SftpRemoteLoadState {
        SftpRemoteLoadState {
            loading: self.remote_loading,
            pending: self.remote_load_pending,
            inflight: self.remote_load_inflight,
        }
    }

    pub fn set_remote_load_state(&mut self, state: SftpRemoteLoadState) {
        self.remote_loading = state.loading;
        self.remote_load_pending = state.pending;
        self.remote_load_inflight = state.inflight;
    }

    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn begin_browse(&mut self, pane: SftpPane) -> native::BrowseTicket {
        self.cancel_drag_capture();
        self.clear_context_menu_immediately();
        self.clear_selection(pane);
        self.browse[pane as usize].begin(pane)
    }

    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn reset_browse(&mut self, pane: SftpPane) {
        self.browse[pane as usize] = Default::default();
        self.clear_selection(pane);
        self.cancel_drag_capture();
        self.clear_context_menu_immediately();
        match pane {
            SftpPane::Remote => {
                self.reset_transfer_scope();
                self.remote_load_inflight = false;
                self.remote_loading = self.remote_load_pending;
                self.replace_pane_files(SftpPane::Remote, Vec::new());
                self.clear_sftp_tree_state();
                self.remote_load_retry_task = None;
            }
            SftpPane::Local => {
                self.pair_primary_loading = false;
                self.replace_pane_files(SftpPane::Local, Vec::new());
            }
        }
    }

    pub fn request_remote_load(&mut self) {
        #[cfg(not(target_family = "wasm"))]
        if self.browse[SftpPane::Remote as usize].stop() {
            self.remote_load_inflight = false;
        }
        self.remote_load_retry_task = None;
        let state = self.remote_load_state().request();
        self.set_remote_load_state(state);
    }

    pub fn start_remote_load(
        &mut self,
        surface_id: SftpSurfaceId,
        remote_id: &SftpRemoteId,
    ) -> Option<SftpRemoteLoadRequest> {
        if self.current_surface_id != Some(surface_id)
            || self.current_remote_id.as_ref() != Some(remote_id)
        {
            return None;
        }
        let started = self.remote_load_state().start()?;
        self.set_remote_load_state(started);
        self.init_error = None;
        let path = self.remote_path.clone();
        #[cfg(not(target_family = "wasm"))]
        let audit_request = self.take_remote_browse_request(remote_id, &path);
        Some(SftpRemoteLoadRequest {
            #[cfg(not(target_family = "wasm"))]
            ticket: self.begin_browse(SftpPane::Remote),
            surface_id,
            remote_id: remote_id.clone(),
            view_generation: self.view_generation,
            path,
            #[cfg(not(target_family = "wasm"))]
            audit_request,
        })
    }

    pub fn activate_view(&mut self, surface_id: SftpSurfaceId, remote_id: SftpRemoteId) {
        self.restore_transfers = true;
        let surface_changed = self.current_surface_id != Some(surface_id);
        #[cfg(not(target_family = "wasm"))]
        if self.pair_primary_remote_id.is_some() {
            self.reset_browse(SftpPane::Local);
        }
        if surface_changed || self.current_remote_id.as_ref() != Some(&remote_id) {
            #[cfg(not(target_family = "wasm"))]
            self.downloads.cancel();
            #[cfg(not(target_family = "wasm"))]
            self.reset_browse(SftpPane::Remote);
            self.sync_browsing = false;
            self.bookmark_menu = None;
            self.action_menu = None;
            self.folder_picker_task = None;
        }
        self.pair_primary_remote_id = None;
        self.pair_primary_loading = false;
        self.pair_primary_elevation = None;
        #[cfg(not(target_family = "wasm"))]
        {
            self.pair_primary_elevated_handle = None;
        }
        self.current_surface_id = Some(surface_id);
        if self.current_remote_id.as_ref() == Some(&remote_id) {
            if surface_changed {
                // Elevation is scoped to a single SFTP surface; switching between sidebar and tab resets it.
                self.remote_elevation = None;
                #[cfg(not(target_family = "wasm"))]
                {
                    self.remote_elevated_handle = None;
                }
                self.request_local_listing(surface_id);
            }
            // Returning to a hidden view consumes any pending load directly;
            // no workspace heartbeat is involved.
            self.request_remote_load();
            return;
        }

        self.remote_elevation = None;
        #[cfg(not(target_family = "wasm"))]
        {
            self.remote_elevated_handle = None;
        }

        if let Some(previous_remote_id) = self.current_remote_id.take() {
            self.local_path_by_remote
                .insert(previous_remote_id.clone(), self.local_path.clone());
            if !self.remote_path.is_empty() {
                self.remote_path_by_remote
                    .insert(previous_remote_id, self.remote_path.clone());
            }
        }

        self.current_remote_id = Some(remote_id.clone());
        self.view_generation = self.view_generation.wrapping_add(1);
        self.clear_sftp_tree_state();
        let local_path = self
            .local_path_by_remote
            .get(&remote_id)
            .cloned()
            .unwrap_or_else(|| self.default_local_path.clone());
        self.apply_local_listing(local_path, Vec::new());
        self.request_local_listing(surface_id);

        let remembered_remote = self
            .remote_path_by_remote
            .get(&remote_id)
            .cloned()
            .unwrap_or_default();
        // Identical paths on different hosts are different directories.
        self.clear_pane_filter(SftpPane::Remote);
        self.remote_path = remembered_remote.clone();
        self.remote_path_input = remembered_remote;
        self.remote_path_completion.dismiss();
        self.completion_selection.clear();
        self.replace_pane_files(SftpPane::Remote, Vec::new());
        self.remote_selected.clear();
        self.remote_last_selected = None;
        self.remote_path_scroll
            .set_offset(Point::new(px(0.0), px(0.0)));
        self.request_remote_load();
        self.remote_load_retry_count = 0;
        self.remote_load_retry_task = None;
        self.init_error = None;
    }

    pub fn activate_pair_view(
        &mut self,
        surface_id: SftpSurfaceId,
        primary_remote_id: SftpRemoteId,
        secondary_remote_id: SftpRemoteId,
        primary_initial_path: Option<String>,
    ) {
        self.activate_view(surface_id, secondary_remote_id);
        self.set_primary_endpoint(primary_remote_id, primary_initial_path);
    }

    /// Replacing the left endpoint must not restart or clear the right directory.
    pub fn set_primary_endpoint(
        &mut self,
        primary_remote_id: SftpRemoteId,
        primary_initial_path: Option<String>,
    ) {
        #[cfg(not(target_family = "wasm"))]
        self.downloads.cancel();
        self.cancel_local_listing();
        self.local_completion_task = None;
        self.completion_selection.remove(&SftpPane::Local);
        self.local_path_completion.dismiss();
        #[cfg(not(target_family = "wasm"))]
        self.reset_browse(SftpPane::Local);
        if self.pair_primary_remote_id.as_ref() != Some(&primary_remote_id) {
            self.clear_pane_filter(SftpPane::Local);
        }
        self.pair_primary_remote_id = Some(primary_remote_id.clone());
        self.pair_primary_elevation = None;
        #[cfg(not(target_family = "wasm"))]
        {
            self.pair_primary_elevated_handle = None;
        }
        self.sync_browsing = false;
        self.bookmark_menu = None;
        self.action_menu = None;
        self.folder_picker_task = None;
        let path = primary_initial_path
            .filter(|path| !path.trim().is_empty())
            .or_else(|| self.local_path_by_remote.get(&primary_remote_id).cloned())
            .unwrap_or_default();
        self.set_browser_directory(SftpPane::Local, path);
        self.replace_pane_files(SftpPane::Local, Vec::new());
        self.local_selected.clear();
        self.local_last_selected = None;
        self.pair_primary_loading = true;
    }

    pub fn deactivate_view(
        &mut self,
        surface_id: SftpSurfaceId,
        remote_id: &SftpRemoteId,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.current_surface_id != Some(surface_id)
            || self.current_remote_id.as_ref() != Some(remote_id)
        {
            return false;
        }

        self.local_path_by_remote
            .insert(remote_id.clone(), self.local_path.clone());
        if !self.remote_path.is_empty() {
            self.remote_path_by_remote
                .insert(remote_id.clone(), self.remote_path.clone());
        }
        self.current_surface_id = None;
        #[cfg(not(target_family = "wasm"))]
        {
            self.reset_browse(SftpPane::Remote);
            if self.pair_primary_remote_id.is_some() {
                self.reset_browse(SftpPane::Local);
            }
        }
        #[cfg(not(target_family = "wasm"))]
        self.downloads.cancel();
        self.cancel_local_listing();
        self.local_completion_task = None;
        self.sync_browsing = false;
        self.current_remote_id = None;
        self.pair_primary_remote_id = None;
        self.pair_primary_loading = false;
        self.clear_all_elevations();
        self.view_generation = self.view_generation.wrapping_add(1);
        self.remote_load_pending = false;
        self.remote_load_retry_count = 0;
        self.remote_load_retry_task = None;
        self.replace_pane_files(SftpPane::Remote, Vec::new());
        self.remote_selected.clear();
        self.remote_last_selected = None;
        self.remote_path_completion.dismiss();
        self.completion_selection.clear();
        self.set_input_focus(None, cx);
        self.editing_local_path = false;
        self.editing_remote_path = false;
        self.folder_picker_task = None;
        self.drag_state = None;
        self.drag_over_pane = None;
        self.drag_autoscroll_position = None;
        self.drag_autoscroll_scheduled = false;
        self.clear_sftp_tree_state();
        self.clear_context_menu_immediately();
        self.bookmark_menu = None;
        self.action_menu = None;
        self.begin_dialog_exit(Duration::ZERO, cx);
        // Transfer tasks own their remote consumer and survive removal of this UI projection.
        cx.notify();
        true
    }

    fn apply_remote_list(
        &mut self,
        surface_id: SftpSurfaceId,
        remote_id: SftpRemoteId,
        view_generation: u64,
        session_id: String,
        path: String,
        result: Result<RemoteSftpListing, String>,
        cx: &mut Context<Self>,
    ) -> SftpRemoteListOutcome {
        self.set_remote_load_state(self.remote_load_state().complete());
        if self.current_surface_id != Some(surface_id)
            || self.current_remote_id.as_ref() != Some(&remote_id)
            || self.view_generation != view_generation
        {
            return SftpRemoteListOutcome {
                bind_session: None,
                load_transfer_state_for: None,
                changed: true,
            };
        }
        if remote_list_result_is_superseded(&path, &self.remote_path, self.remote_load_pending) {
            return SftpRemoteListOutcome {
                bind_session: None,
                load_transfer_state_for: None,
                changed: true,
            };
        }

        match result {
            Ok(listing) => {
                let cwd = listing.cwd;
                self.remote_path_by_remote
                    .insert(remote_id.clone(), cwd.clone());
                self.remote_home_by_remote
                    .entry(remote_id.clone())
                    .or_insert_with(|| cwd.clone());
                self.remote_load_retry_count = 0;
                self.remote_load_retry_task = None;
                self.remote_path.clone_from(&cwd);
                self.remote_path_input.clone_from(&cwd);
                self.replace_shared_files(SftpPane::Remote, listing.files);
                self.clear_sftp_tree_state();
                self.remote_selected.clear();
                self.remote_last_selected = None;
                self.select_completed_path(SftpPane::Remote);
                self.init_error = None;
                #[cfg(not(target_family = "wasm"))]
                {
                    if self.browse[SftpPane::Remote as usize].take_owner_change() {
                        self.reset_transfer_scope();
                    }
                    // Observe lifecycle changes without polling or subscribing to byte progress.
                    if self
                        .background_changes
                        .as_mut()
                        .is_some_and(|changes| changes.has_changed().unwrap_or(true))
                    {
                        self.restore_transfers = true;
                        self.background_changes = None;
                    }
                }
                SftpRemoteListOutcome {
                    bind_session: Some((remote_id.clone(), session_id, cwd)),
                    load_transfer_state_for: std::mem::take(&mut self.restore_transfers)
                        .then_some(remote_id),
                    changed: true,
                }
            }
            Err(error) => {
                if oxideterm_sftp::error_should_retry_initialization(&error)
                    && self.remote_load_retry_count < 3
                {
                    self.remote_load_retry_count += 1;
                    let attempt = self.remote_load_retry_count;
                    self.schedule_remote_load_retry(
                        surface_id,
                        remote_id,
                        view_generation,
                        path,
                        attempt,
                        cx,
                    );
                    self.remote_loading = true;
                    self.init_error = None;
                } else {
                    self.sync_browsing = false;
                    self.replace_pane_files(SftpPane::Remote, Vec::new());
                    self.clear_sftp_tree_state();
                    self.remote_load_retry_count = 0;
                    self.remote_load_retry_task = None;
                    tracing::warn!(
                        remote_id = ?remote_id,
                        path = %path,
                        error = %error,
                        "SFTP directory listing failed"
                    );
                    if oxideterm_sftp::error_is_permission_denied(&error) {
                        if let Some(previous_path) =
                            self.remote_path_by_remote.get(&remote_id).cloned()
                        {
                            self.set_browser_directory(SftpPane::Remote, previous_path);
                        }
                    } else if oxideterm_sftp::error_is_not_found(&error) {
                        self.set_browser_directory(SftpPane::Remote, "/".into());
                        self.remote_path_by_remote
                            .insert(remote_id, "/".to_string());
                        if path != "/" {
                            self.request_remote_load();
                        }
                    }
                    self.init_error = Some(SftpViewError::Directory(format!("{path}: {error}")));
                }
                SftpRemoteListOutcome {
                    bind_session: None,
                    load_transfer_state_for: None,
                    changed: true,
                }
            }
        }
    }

    pub(crate) fn schedule_remote_load_retry(
        &mut self,
        surface_id: SftpSurfaceId,
        remote_id: SftpRemoteId,
        view_generation: u64,
        path: String,
        attempt: u8,
        cx: &mut Context<Self>,
    ) {
        let delay = Duration::from_secs(2_u64.saturating_pow(attempt as u32));
        self.remote_load_retry_task = Some(cx.spawn(async move |entity, cx| {
            cx.background_executor().timer(delay).await;
            let _ = entity.update(cx, |sftp, cx| {
                sftp.remote_load_retry_task = None;
                if sftp.current_surface_id == Some(surface_id)
                    && sftp.current_remote_id.as_ref() == Some(&remote_id)
                    && sftp.view_generation == view_generation
                    && sftp.remote_path == path
                    && !sftp.remote_load_inflight
                {
                    // Hidden surfaces retain the pending request; mounting the
                    // owner later calls the same gate without restarting SSH.
                    sftp.request_remote_load();
                    cx.emit(SftpWorkspaceEvent::RemoteLoadReady {
                        surface_id,
                        remote_id,
                        delivery: sftp.worker_tx.clone(),
                    });
                    cx.notify();
                }
            });
        }));
    }

    pub fn reduce_worker_result(
        &mut self,
        result: SftpWorkerResult,
        effects: &mut VecDeque<SftpWorkspaceEffect>,
        cx: &mut Context<Self>,
    ) -> bool {
        let mut refresh = TransferRefresh::default();
        let changed = self.reduce_in_batch(result, effects, &mut refresh, cx);
        self.flush_transfer_refresh(refresh, effects, cx);
        changed
    }

    fn request_incomplete_refresh(
        &mut self,
        remote_id: SftpRemoteId,
        effects: &mut VecDeque<SftpWorkspaceEffect>,
    ) {
        let generation = self.transfer_generation;
        if self.begin_incomplete_transfer_load(remote_id.clone()) {
            effects.push_back(SftpWorkspaceEffect::LoadIncompleteTransfers {
                remote_id,
                generation,
            });
        } else if !effects.iter().any(|effect| {
            matches!(effect,
            SftpWorkspaceEffect::LoadIncompleteTransfers { generation: current, remote_id: remote }
                if *current == generation && remote == &remote_id)
        }) {
            // A read dispatched in an earlier batch may predate this completion.
            self.incomplete_load_pending_remote = Some(remote_id);
        }
    }

    pub(crate) fn flush_transfer_refresh(
        &mut self,
        refresh: TransferRefresh,
        effects: &mut VecDeque<SftpWorkspaceEffect>,
        cx: &mut Context<Self>,
    ) {
        if refresh.recovery
            && let Some(remote) = self.current_remote_id.clone()
        {
            self.request_incomplete_refresh(remote, effects);
        }
        let mut remote = false;
        let mut local = false;
        let mut branches = HashSet::new();
        // Resolve destinations after the batch: navigation may have replaced either pane.
        for change in refresh.changes {
            for pane in [SftpPane::Local, SftpPane::Remote] {
                if !change.matches(self, pane) {
                    continue;
                }
                #[cfg(not(target_family = "wasm"))]
                self.browse[pane as usize].invalidate_directory(&change.path);
                match pane {
                    SftpPane::Local => local |= self.local_path == change.path,
                    SftpPane::Remote if self.remote_path == change.path => remote = true,
                    SftpPane::Remote => {
                        if self.tree_children.contains_key(&change.path)
                            || self.tree_loading.contains(&change.path)
                        {
                            branches.insert(change.path.clone());
                        }
                    }
                }
            }
        }
        if !remote && !self.remote_load_pending {
            for path in branches {
                self.refresh_tree_branch(path, effects);
            }
        }
        if remote && !self.remote_load_pending {
            // Unlike navigation, a transfer must not retire a user's active browse ticket.
            self.set_remote_load_state(self.remote_load_state().request());
            self.push_remote_load_pending_effect(effects);
        }
        self.local_load_pending |= local;
        if self.local_load_pending
            && self.local_listing_task.is_none()
            && !self.pair_primary_loading
        {
            self.local_load_pending = false;
            if self.pair_primary_remote_id.is_some() {
                effects.push_back(SftpWorkspaceEffect::ReloadPairPrimaryDirectory);
            } else {
                self.reload_local_directory(None, cx);
            }
        }
    }

    fn refresh_tree_branch(&mut self, path: String, effects: &mut VecDeque<SftpWorkspaceEffect>) {
        self.invalidate_tree_rows(Some(&path));
        if !self.tree_expanded.contains(&path) {
            self.tree_children.remove(&path);
            return;
        }
        let (Some(surface_id), Some(remote_id)) =
            (self.current_surface_id, self.current_remote_id.clone())
        else {
            return;
        };
        if self.tree_pending.contains(&path) {
            return;
        }
        if !self.tree_loading.is_empty() {
            self.tree_pending.push_back(path);
            return;
        }
        self.tree_loading.insert(path.clone());
        effects.push_back(SftpWorkspaceEffect::StartTreeChildrenLoad {
            surface_id,
            remote_id,
            view_generation: self.view_generation,
            tree_generation: self.tree_generation,
            path,
        });
    }

    pub(crate) fn reduce_in_batch(
        &mut self,
        result: SftpWorkerResult,
        effects: &mut VecDeque<SftpWorkspaceEffect>,
        refresh: &mut TransferRefresh,
        cx: &mut Context<Self>,
    ) -> bool {
        match result {
            #[cfg(not(target_family = "wasm"))]
            SftpWorkerResult::Browse {
                pane,
                ticket,
                update,
            } => {
                // Test the request itself, not just its path: A → B → A can
                // otherwise release the new slot with an old completion.
                if ticket.strong_count() == 0 {
                    return false;
                }
                let slot = &mut self.browse[pane as usize];
                match update {
                    native::BrowseUpdate::Delayed => slot.delayed = true,
                    native::BrowseUpdate::Preview(files) => {
                        match pane {
                            SftpPane::Local => self.local_selected.invalidate_size(),
                            SftpPane::Remote => self.remote_selected.invalidate_size(),
                        }
                        slot.preview_order = Default::default();
                        slot.preview = Some(files);
                    }
                    native::BrowseUpdate::Finished(result) => {
                        slot.stop();
                        return self.reduce_in_batch(*result, effects, refresh, cx);
                    }
                }
                true
            }
            SftpWorkerResult::StartRemoteLoad {
                surface_id,
                remote_id,
            } => {
                let Some(request) = self.start_remote_load(surface_id, &remote_id) else {
                    return false;
                };
                effects.push_back(SftpWorkspaceEffect::StartRemoteLoad(request));
                true
            }
            SftpWorkerResult::RemoteList {
                surface_id,
                remote_id,
                view_generation,
                session_id,
                path,
                result,
            } => {
                let outcome = self.apply_remote_list(
                    surface_id,
                    remote_id,
                    view_generation,
                    session_id,
                    path,
                    result,
                    cx,
                );
                if let Some((remote_id, session_id, cwd)) = outcome.bind_session {
                    effects.push_back(SftpWorkspaceEffect::BindSession {
                        remote_id,
                        session_id,
                        cwd,
                    });
                }
                if let Some(remote_id) = outcome.load_transfer_state_for {
                    effects.push_back(SftpWorkspaceEffect::LoadBackgroundTransfers {
                        remote_id: remote_id.clone(),
                        generation: self.transfer_generation,
                    });
                    self.request_incomplete_refresh(remote_id, effects);
                }
                self.reap_closed_elevations(effects);
                self.push_remote_load_pending_effect(effects);
                outcome.changed
            }
            SftpWorkerResult::TreeChildren {
                surface_id,
                remote_id,
                view_generation,
                tree_generation,
                path,
                result,
            } => {
                // A root reload or navigation clears the tree state but keeps
                // `view_generation`, so the tree epoch is the authoritative
                // invalidation for in-flight child listings.
                if self.current_surface_id != Some(surface_id)
                    || self.current_remote_id.as_ref() != Some(&remote_id)
                    || self.view_generation != view_generation
                    || self.tree_generation != tree_generation
                {
                    return false;
                }
                self.invalidate_tree_rows(Some(&path));
                self.tree_loading.remove(&path);
                match result {
                    Ok(listing) => {
                        self.tree_children
                            .insert(path, Arc::unwrap_or_clone(listing.files));
                    }
                    Err(error) => {
                        self.tree_expanded.remove(&path);
                        effects
                            .push_back(SftpWorkspaceEffect::TreeChildrenLoadFailed { path, error });
                    }
                }
                self.reap_closed_elevations(effects);
                // Failed loads must advance the queue just like successful ones.
                if let Some(next) = self.tree_pending.pop_front() {
                    self.tree_loading.insert(next.clone());
                    effects.push_back(SftpWorkspaceEffect::StartTreeChildrenLoad {
                        surface_id,
                        remote_id,
                        view_generation,
                        tree_generation: self.tree_generation,
                        path: next,
                    });
                }
                true
            }
            SftpWorkerResult::PairPrimaryList {
                surface_id,
                remote_id,
                view_generation,
                path,
                result,
            } => {
                if self.current_surface_id != Some(surface_id)
                    || self.pair_primary_remote_id.as_ref() != Some(&remote_id)
                    || self.view_generation != view_generation
                    || self.local_path != path
                {
                    return false;
                }
                self.pair_primary_loading = false;
                match result {
                    Ok(listing) => {
                        let cwd = listing.cwd;
                        self.local_path_by_remote
                            .insert(remote_id.clone(), cwd.clone());
                        self.remote_home_by_remote
                            .entry(remote_id)
                            .or_insert_with(|| cwd.clone());
                        self.local_path.clone_from(&cwd);
                        self.local_path_input = cwd;
                        self.replace_shared_files(SftpPane::Local, listing.files);
                        self.local_selected.clear();
                        self.local_last_selected = None;
                        self.select_completed_path(SftpPane::Local);
                        self.init_error = None;
                    }
                    Err(error) => {
                        self.replace_pane_files(SftpPane::Local, Vec::new());
                        self.init_error =
                            Some(SftpViewError::Directory(format!("{path}: {error}")));
                    }
                }
                self.reap_closed_elevations(effects);
                true
            }
            SftpWorkerResult::RemotePathCompletion {
                generation,
                remote_id,
                parent_path,
                result,
            } => self.apply_remote_path_completion(generation, &remote_id, &parent_path, result),
            SftpWorkerResult::PairPrimaryPathCompletion {
                generation,
                remote_id,
                parent_path,
                result,
            } => {
                if self.pair_primary_remote_id.as_ref() != Some(&remote_id) {
                    return false;
                }
                self.local_path_completion.apply_entries(
                    generation,
                    &parent_path,
                    result.unwrap_or_default(),
                )
            }
            SftpWorkerResult::TransferProgress {
                id,
                transferred,
                total,
                speed,
            } => self.apply_transfer_progress(id, transferred, total, speed),
            SftpWorkerResult::TransferProtocolResolved { id, protocol } => {
                self.apply_transfer_protocol(id, protocol)
            }
            #[cfg(not(target_family = "wasm"))]
            SftpWorkerResult::LocalDownloadCollision {
                remote_id,
                transfer_id,
                id,
                error,
            } => {
                if self.retry_local_collision(id, &remote_id, &transfer_id, effects, cx) {
                    effects.push_back(SftpWorkspaceEffect::TransferFinishedForReconnect {
                        id,
                        remote_id,
                        transfer_id,
                        success: false,
                    });
                    return true;
                }
                self.reduce_in_batch(
                    SftpWorkerResult::TransferComplete {
                        remote_id,
                        transfer_id,
                        id,
                        result: Err(error),
                        destination: None,
                    },
                    effects,
                    refresh,
                    cx,
                )
            }
            SftpWorkerResult::TransferComplete {
                remote_id,
                transfer_id,
                id,
                result,
                destination,
            } => {
                let success = result.is_ok();
                effects.push_back(SftpWorkspaceEffect::TransferFinishedForReconnect {
                    id,
                    remote_id: remote_id.clone(),
                    transfer_id,
                    success,
                });
                let mut batch_update = None;
                let should_refresh = if let Some(item) = self.transfer_mut(id) {
                    let should_refresh = apply_tauri_transfer_completion(item, &result);
                    batch_update = item.batch_id.take().map(|batch_id| (batch_id, item.state));
                    should_refresh
                } else {
                    success
                };
                if let Some((batch_id, state)) = batch_update
                    && let Some(batch) = self.complete_transfer_batch_item(batch_id, state)
                {
                    effects.push_back(SftpWorkspaceEffect::TransferBatchCompleted(batch));
                }
                if self.current_remote_id.as_ref() == Some(&remote_id) {
                    if should_refresh {
                        refresh.changes.extend(destination);
                    }
                    refresh.recovery = true;
                }
                self.reap_closed_elevations(effects);
                true
            }
            SftpWorkerResult::RemoteMutationComplete {
                result,
                changes,
                toast,
            } => {
                match result {
                    Ok(()) => {
                        if let Some(toast) = toast {
                            effects.push_back(SftpWorkspaceEffect::Toast {
                                title: toast.success_title,
                                description: toast.success_description,
                                variant: TerminalNoticeVariant::Success,
                            });
                        }
                    }
                    Err(error) => {
                        tracing::warn!(
                            remote_id = ?self.current_remote_id,
                            error = %error,
                            "SFTP remote operation failed"
                        );
                        if let Some(toast) = toast {
                            effects.push_back(SftpWorkspaceEffect::Toast {
                                title: toast.error_title,
                                description: Some(error),
                                variant: TerminalNoticeVariant::Error,
                            });
                        } else {
                            self.init_error = Some(SftpViewError::Operation(error));
                        }
                    }
                }
                refresh.changes.extend(changes);
                self.reap_closed_elevations(effects);
                true
            }
            SftpWorkerResult::IncompleteTransfersLoaded {
                remote_id,
                generation,
                result,
            } => {
                if generation != self.transfer_generation {
                    return false;
                }
                let (changed, next_load) = self.apply_incomplete_transfers(&remote_id, result);
                if let Some(remote_id) = next_load {
                    effects.push_back(SftpWorkspaceEffect::LoadIncompleteTransfers {
                        remote_id,
                        generation,
                    });
                }
                changed
            }
            SftpWorkerResult::IncompleteTransferDiscarded {
                transfer_id,
                result,
            } => {
                self.incomplete_revision = self.incomplete_revision.wrapping_add(1);
                match result {
                    Ok(()) => {
                        self.incomplete_transfers
                            .retain(|progress| progress.transfer_id != transfer_id);
                        if self.incomplete_transfers.is_empty() {
                            self.show_incomplete = false;
                        }
                    }
                    Err(error) => {
                        tracing::warn!(
                            transfer_id = %transfer_id,
                            error = %error,
                            "failed to discard incomplete SFTP transfer"
                        );
                        if let Some(progress) = self
                            .incomplete_transfers
                            .iter_mut()
                            .find(|progress| progress.transfer_id == transfer_id)
                        {
                            progress.error = Some(error);
                        }
                    }
                }
                true
            }
            SftpWorkerResult::BackgroundTransfersLoaded {
                remote_id,
                generation,
                result,
                #[cfg(not(target_family = "wasm"))]
                changes,
            } => {
                if generation != self.transfer_generation
                    || self.current_remote_id.as_ref() != Some(&remote_id)
                {
                    return false;
                }
                match result {
                    Ok(snapshots) => {
                        #[cfg(not(target_family = "wasm"))]
                        {
                            self.background_changes = Some(changes);
                        }
                        self.merge_background_transfers(remote_id, snapshots);
                    }
                    Err(error) => {
                        self.restore_transfers = true;
                        tracing::warn!(
                            remote_id = ?remote_id,
                            error = %error,
                            "failed to load background SFTP transfers"
                        );
                        self.init_error = Some(SftpViewError::Operation(error));
                    }
                }
                true
            }
            SftpWorkerResult::PreviewLoaded {
                asset_owner,
                generation,
                path,
                result,
            } => self.apply_preview_loaded(generation, path, result, asset_owner, cx),
            SftpWorkerResult::PreviewHexLoaded {
                generation,
                path,
                error_prefix,
                result,
            } => self.apply_preview_hex_loaded(generation, &path, result, &error_prefix),
            SftpWorkerResult::PreviewSaved {
                generation,
                path,
                content,
                network_error_message,
                result,
            } => {
                let (changed, refresh_remote) = self.apply_preview_saved(
                    generation,
                    path,
                    content,
                    result,
                    &network_error_message,
                    cx,
                );
                if refresh_remote {
                    self.request_remote_load();
                    self.push_remote_load_pending_effect(effects);
                }
                self.reap_closed_elevations(effects);
                changed
            }
            SftpWorkerResult::ElevationComplete {
                surface_id,
                pane,
                remote_id,
                view_generation,
                result,
            } => {
                let pane_matches = self.current_surface_id == Some(surface_id)
                    && self.view_generation == view_generation
                    && match pane {
                        SftpPane::Local => self.pair_primary_remote_id.as_ref() == Some(&remote_id),
                        SftpPane::Remote => self.current_remote_id.as_ref() == Some(&remote_id),
                    };
                let dialog_still_waiting = matches!(
                    self.dialog.as_ref(),
                    Some(SftpDialog::Elevate {
                        pane: dialog_pane,
                        remote_id: dialog_remote,
                        submitting: true,
                        ..
                    }) if *dialog_pane == pane && *dialog_remote == remote_id
                );
                if !pane_matches || !dialog_still_waiting {
                    // Dropping `result` closes any orphaned elevated sftp-server channel cleanly.
                    return false;
                }
                match result {
                    Ok(elevated) => {
                        #[cfg(not(target_family = "wasm"))]
                        let info = elevated.info.clone();
                        #[cfg(not(target_family = "wasm"))]
                        self.reset_browse(pane);
                        #[cfg(target_family = "wasm")]
                        let info = elevated;
                        match pane {
                            SftpPane::Local => {
                                self.pair_primary_elevation = Some(info.clone());
                                #[cfg(not(target_family = "wasm"))]
                                {
                                    self.pair_primary_elevated_handle = Some(elevated);
                                }
                            }
                            SftpPane::Remote => {
                                self.remote_elevation = Some(info.clone());
                                #[cfg(not(target_family = "wasm"))]
                                {
                                    self.remote_elevated_handle = Some(elevated);
                                }
                            }
                        }
                        self.init_error = None;
                        self.begin_dialog_exit(Duration::ZERO, cx);
                        match pane {
                            SftpPane::Local => {
                                effects.push_back(SftpWorkspaceEffect::ReloadPairPrimaryDirectory);
                            }
                            SftpPane::Remote => {
                                self.request_remote_load();
                                self.push_remote_load_pending_effect(effects);
                            }
                        }
                        effects.push_back(SftpWorkspaceEffect::ElevationEnabled {
                            target_user: info.target_user,
                            server_path: info.server_path,
                        });
                        true
                    }
                    Err(err) => {
                        let prompt_password = matches!(
                            err,
                            oxideterm_sftp::SftpElevationError::PasswordRequired
                                | oxideterm_sftp::SftpElevationError::AuthFailed
                        );
                        if let Some(SftpDialog::Elevate {
                            selected_credential,
                            submitting,
                            error,
                            ..
                        }) = self.dialog.as_mut()
                        {
                            *submitting = false;
                            *error = Some(err);
                            if prompt_password {
                                *selected_credential = None;
                            }
                        }
                        if prompt_password {
                            self.set_input_focus(Some(SftpInput::ElevatePassword), cx);
                        }
                        true
                    }
                }
            }
            SftpWorkerResult::ExternalEditUpdated {
                sessions,
                conflict_session,
                change,
            } => {
                self.external_edit_sessions = sessions;
                if let Some(conflict) = conflict_session
                    && self.dialog.is_none()
                {
                    self.set_dialog(SftpDialog::ExternalEditConflict {
                        session_id: conflict.session_id,
                        file_name: conflict.file_name,
                        remote_path: conflict.remote_path,
                        local_path: conflict.local_path,
                    });
                }
                refresh.changes.extend(change);
                true
            }
            SftpWorkerResult::ExternalEditNotice { file_name, outcome } => {
                effects.push_back(SftpWorkspaceEffect::ExternalEditNotice { file_name, outcome });
                false
            }
        }
    }

    fn reap_closed_elevations(&mut self, effects: &mut VecDeque<SftpWorkspaceEffect>) {
        #[cfg(not(target_family = "wasm"))]
        {
            if self
                .remote_elevated_handle
                .as_ref()
                .is_some_and(|handle| handle.session.is_closed())
            {
                self.reset_browse(SftpPane::Remote);
                self.remote_elevated_handle = None;
                if let Some(info) = self.remote_elevation.take() {
                    effects.push_back(SftpWorkspaceEffect::ElevationLost {
                        target_user: info.target_user,
                    });
                }
            }
            if self
                .pair_primary_elevated_handle
                .as_ref()
                .is_some_and(|handle| handle.session.is_closed())
            {
                self.reset_browse(SftpPane::Local);
                self.pair_primary_elevated_handle = None;
                if let Some(info) = self.pair_primary_elevation.take() {
                    effects.push_back(SftpWorkspaceEffect::ElevationLost {
                        target_user: info.target_user,
                    });
                }
            }
        }
        #[cfg(target_family = "wasm")]
        let _ = effects;
    }

    pub(crate) fn push_remote_load_pending_effect(
        &self,
        effects: &mut VecDeque<SftpWorkspaceEffect>,
    ) {
        if self.remote_load_pending
            && !self.remote_load_inflight
            && let (Some(surface_id), Some(remote_id)) =
                (self.current_surface_id, self.current_remote_id.clone())
        {
            effects.push_back(SftpWorkspaceEffect::RemoteLoadPending {
                surface_id,
                remote_id,
            });
        }
    }
}

impl SftpWorkspaceEntity {
    pub fn apply_router_sftp_ready(&mut self, ready: bool, cwd: Option<String>) {
        #[cfg(not(target_family = "wasm"))]
        if !ready {
            self.reset_browse(SftpPane::Remote);
        }
        // Channel readiness does not finish a directory load that is pending or still in flight.
        self.remote_loading = !ready || self.remote_load_pending || self.remote_load_inflight;
        if self.remote_load_pending || self.remote_load_inflight {
            // Readiness can report the shared session's older cwd while explicit navigation waits.
            return;
        }
        if let Some(cwd) = cwd.filter(|_| self.remote_path.is_empty()) {
            self.remote_path.clone_from(&cwd);
            self.remote_path_input = cwd;
        }
    }

    pub(crate) fn apply_remote_path_completion(
        &mut self,
        generation: u64,
        remote_id: &SftpRemoteId,
        parent_path: &str,
        result: Result<Vec<PathCompletionCandidate>, String>,
    ) -> bool {
        if self.current_remote_id.as_ref() != Some(remote_id) {
            return false;
        }
        self.remote_path_completion.apply_entries(
            generation,
            parent_path,
            result.unwrap_or_default(),
        )
    }

    pub(crate) fn apply_transfer_progress(
        &mut self,
        id: u64,
        transferred: u64,
        total: u64,
        speed: u64,
    ) -> bool {
        let Some(index) = self.transfer_index(id) else {
            return false;
        };
        let item = &mut self.transfers[index];
        let previous = item.state;
        let changed = apply_tauri_transfer_progress(item, transferred, total, speed);
        if previous != item.state {
            self.queue_revision = self.queue_revision.wrapping_add(1);
        }
        changed
    }

    pub(crate) fn apply_transfer_protocol(
        &mut self,
        id: u64,
        protocol: RemoteTransferProtocol,
    ) -> bool {
        let Some(index) = self.transfer_index(id) else {
            return false;
        };
        let item = &mut self.transfers[index];
        let changed = item.protocol != protocol;
        item.protocol = protocol;
        changed
    }

    pub(crate) fn cancel_local_listing(&mut self) {
        self.local_load_pending = false;
        self.local_listing_task = None;
    }

    pub(crate) fn finish_local_listing(&mut self) {
        self.local_listing_task = None;
        if self.local_load_pending {
            self.worker_tx.wake().mark();
        }
    }

    fn request_local_listing(&mut self, surface: SftpSurfaceId) {
        self.cancel_local_listing();
        // Activation can still replace the left pane with a second remote endpoint.
        // Wait for the owning entity's next delivery before starting any local I/O.
        if matches!(surface, SftpSurfaceId::Tab(_)) {
            self.local_load_pending = true;
            self.worker_tx.wake().mark();
        }
    }

    pub(crate) fn reload_local_directory(
        &mut self,
        audit: Option<BrowseAudit>,
        cx: &mut Context<Self>,
    ) {
        if self.current_surface_id == Some(SftpSurfaceId::Sidebar)
            || self.pair_primary_remote_id.is_some()
        {
            return;
        }
        self.cancel_local_listing();
        let path = self.local_path.clone();
        let finish = audit.map(|audit| audit.begin(&path));
        let listing = self.local_host.list(&path, cx);
        self.local_listing_task = listing.deliver(self, cx, move |state, result, cx| {
            if let Some(finish) = finish {
                finish(&result);
            }
            state.finish_local_listing();
            if state.local_path == path {
                state.replace_pane_files(SftpPane::Local, local_files_or_error(&path, result));
                state.select_completed_path(SftpPane::Local);
                cx.notify();
            }
        });
    }

    pub(crate) fn apply_incomplete_transfers(
        &mut self,
        remote_id: &SftpRemoteId,
        result: Result<Vec<StoredTransferProgress>, String>,
    ) -> (bool, Option<SftpRemoteId>) {
        if self.incomplete_load_remote.as_ref() != Some(remote_id) {
            return (false, None);
        }
        self.incomplete_load_inflight = false;
        self.incomplete_load_remote = None;
        if self.current_remote_id.as_ref() == Some(remote_id) {
            match result {
                Ok(transfers) => {
                    self.incomplete_revision = self.incomplete_revision.wrapping_add(1);
                    self.incomplete_transfers = transfers
                        .into_iter()
                        .filter(StoredTransferProgress::is_incomplete)
                        .collect();
                    if self.incomplete_transfers.is_empty() {
                        self.show_incomplete = false;
                    }
                }
                Err(error) => {
                    self.restore_transfers = true;
                    if !is_sftp_incomplete_store_compat_error(&error) {
                        self.init_error = Some(SftpViewError::Operation(error));
                    }
                    self.incomplete_transfers.clear();
                    self.show_incomplete = false;
                }
            }
        }
        let next_load = self
            .incomplete_load_pending_remote
            .take()
            .filter(|pending| self.current_remote_id.as_ref() == Some(pending));
        if let Some(remote_id) = next_load.as_ref() {
            self.incomplete_load_inflight = true;
            self.incomplete_load_remote = Some(remote_id.clone());
        }
        (true, next_load)
    }

    pub fn apply_preview_loaded(
        &mut self,
        generation: u64,
        path: String,
        result: Result<PreviewContent, String>,
        asset_owner: Option<PreviewAssetOwner>,
        cx: &mut Context<Self>,
    ) -> bool {
        if generation != self.preview_generation {
            return false;
        }
        self.preview_load_task = None;
        self.preview_loading = false;
        self.preview_hex_loading_more = false;
        self.preview_path = Some(path);
        self.preview_markdown_cache
            .release(&mut self.preview_markdown_scroll);
        match result {
            Ok(mut content) => {
                if let PreviewContent::BinaryPage { bytes, offset, .. } = &content {
                    self.hex_pages.borrow_mut().push(*offset, bytes.clone());
                }
                if let Some(owner) = asset_owner.as_ref() {
                    match owner.kind() {
                        AssetFileKind::Document
                            if matches!(
                                owner.mime_type(),
                                "application/vnd.sqlite3" | "application/x-sqlite3"
                            ) =>
                        {
                            let pane = self.preview_pane.unwrap_or(SftpPane::Remote);
                            let remote_path = self.preview_path.clone().unwrap_or_default();
                            let name = Path::new(&remote_path)
                                .file_name()
                                .map(|n| n.to_string_lossy().into_owned())
                                .unwrap_or_else(|| remote_path.clone());
                            self.begin_dialog_exit(std::time::Duration::ZERO, cx);
                            cx.emit(SftpWorkspaceEvent::OpenSqlitePreviewRequested {
                                pane,
                                file: SftpFileEntry {
                                    name,
                                    path: remote_path,
                                    file_type: SftpFileType::File,
                                    size: 0,
                                    size_known: false,
                                    modified: None,
                                    permissions: None,
                                    owner: None,
                                    group: None,
                                    is_symlink: false,
                                    symlink_target: None,
                                },
                            });
                            return true;
                        }
                        AssetFileKind::Document => {
                            if let Some(view) = &self.preview_plugin {
                                view.set_source(owner.clone(), cx);
                            }
                        }
                        AssetFileKind::Audio => {
                            #[cfg(not(target_family = "wasm"))]
                            if let Err(error) = self.preview_audio.load_asset(owner.clone()) {
                                self.preview_error = Some(error);
                                self.preview_open_in_editor = false;
                                return true;
                            }
                            #[cfg(target_family = "wasm")]
                            let _ = self.preview_audio.load(owner.path());
                            self.schedule_preview_audio_tick(cx);
                        }
                        AssetFileKind::Font => {
                            let name = self
                                .preview_path
                                .as_deref()
                                .and_then(|path| Path::new(path).file_name())
                                .map(|n| n.to_string_lossy().into_owned())
                                .unwrap_or_default();
                            let task = self.local_host.preview_font(owner.clone(), cx);
                            self.font_task = task.deliver(self, cx, move |state, result, cx| {
                                match result {
                                    Ok(bytes) => {
                                        state.preview_font_family =
                                            oxideterm_gpui_file_manager::FontSpecimen::new(
                                                bytes, name,
                                            );
                                        if state.preview_font_family.is_none() {
                                            state.preview_font_error =
                                                Some("fileManager.fontLoadError".into());
                                        }
                                    }
                                    Err(e) => state.preview_font_error = Some(e.to_string()),
                                }
                                cx.notify();
                            });
                        }
                        AssetFileKind::Image | AssetFileKind::Video | AssetFileKind::Office => {}
                    }
                }
                self.preview_image = match &mut content {
                    PreviewContent::ImageBytes { data, mime_type } => {
                        gpui::ImageFormat::from_mime_type(mime_type).map(|format| {
                            Arc::new(gpui::Image::from_bytes(format, std::mem::take(data)))
                        })
                    }
                    PreviewContent::Image { data, mime_type } => {
                        use base64::Engine;
                        gpui::ImageFormat::from_mime_type(mime_type).and_then(|format| {
                            base64::engine::general_purpose::STANDARD
                                .decode(&*data)
                                .ok()
                                .map(|bytes| Arc::new(gpui::Image::from_bytes(format, bytes)))
                        })
                    }
                    _ => None,
                };
                self.preview_asset_owner = asset_owner;
                if !matches!(content, PreviewContent::Text { .. }) {
                    // Non-text payloads stay in the preview dialog instead of opening the text editor.
                    self.preview_open_in_editor = false;
                }
                self.preview_content = Some(Arc::new(content));
                self.preview_error = None;
            }
            Err(error) => {
                self.preview_open_in_editor = false;
                self.preview_content = None;
                self.preview_image = None;
                self.preview_asset_owner = None;
                self.preview_error = Some(error);
            }
        }
        true
    }

    pub(crate) fn apply_preview_hex_loaded(
        &mut self,
        generation: u64,
        path: &str,
        result: Result<PreviewContent, String>,
        error_prefix: &str,
    ) -> bool {
        if generation != self.preview_generation {
            return false;
        }
        if self.preview_path.as_deref() != Some(path) || !self.preview_hex_loading_more {
            return false;
        }
        self.preview_load_task = None;
        self.preview_hex_loading_more = false;
        match result {
            Ok(next) => {
                let valid = if let (
                    Some(PreviewContent::BinaryPage {
                        offset,
                        chunk_size,
                        total_size,
                        modified,
                        ..
                    }),
                    PreviewContent::BinaryPage {
                        offset: at,
                        chunk_size: len,
                        total_size: size,
                        bytes,
                        modified: stamp,
                    },
                ) = (self.preview_content.as_deref(), &next)
                {
                    if modified == stamp
                        && size == total_size
                        && offset.checked_add(*chunk_size) == Some(*at)
                        && *len > 0
                        && *len == bytes.len() as u64
                        && at.checked_add(*len).is_some_and(|end| end <= *size)
                    {
                        self.hex_pages.borrow_mut().push(*at, bytes.clone());
                        true
                    } else {
                        false
                    }
                } else {
                    false
                };
                if valid {
                    self.preview_content = Some(Arc::new(next));
                    self.preview_error = None;
                } else {
                    self.preview_error = Some(error_prefix.to_owned());
                }
            }
            Err(error) => self.preview_error = Some(format!("{error_prefix}: {error}")),
        }
        true
    }

    pub fn apply_preview_saved(
        &mut self,
        generation: u64,
        path: String,
        content: Arc<str>,
        result: Result<SftpPreviewSaveResult, String>,
        network_error_message: &str,
        cx: &mut Context<Self>,
    ) -> (bool, bool) {
        if generation != self.preview_generation {
            return (false, false);
        }
        self.preview_editor_saving = false;
        match result {
            Ok(saved) => {
                let current = self
                    .preview_editor
                    .as_ref()
                    .map(|editor| editor.read(cx).buffer().text_snapshot())
                    .unwrap_or_else(|| self.preview_editor_observed_content.clone());
                self.preview_editor_dirty = current != content;
                self.preview_editor_initial_content = content.clone();
                self.preview_editor_observed_content = current;
                self.preview_editor_save_error = None;
                self.preview_editor_network_error = false;
                self.preview_editor_retry_count = 0;
                self.preview_editor_last_saved_mtime = saved.mtime;
                self.preview_editor_last_atomic_write = Some(saved.atomic_write);
                self.preview_editor_encoding = saved.encoding_used.clone();
                self.preview_path = Some(path.clone());
                if !self.preview_editor_dirty
                    && let Some(editor) = self.preview_editor.clone()
                {
                    editor.update(cx, |editor, cx| editor.mark_saved_external(cx));
                }
                let line_ending = self.preview_editor_line_ending;
                if let Some(preview_content) = self.preview_content.as_mut()
                    && let PreviewContent::Text {
                        data,
                        version,
                        encoding: current_encoding,
                        ..
                    } = Arc::make_mut(preview_content)
                {
                    *data = restore_text_line_endings(content.as_ref(), line_ending);
                    *version = saved.version.clone();
                    *current_encoding = saved.encoding_used.clone();
                }
                if let Some(index) = self.remote_files.iter().position(|file| file.path == path) {
                    self.remote_selected.invalidate_size();
                    self.file_order[SftpPane::Remote as usize] = Default::default();
                    let file = &mut Arc::make_mut(&mut self.remote_files)[index];
                    if let Some(size) = saved.size {
                        file.size = size;
                        file.size_known = true;
                    }
                    file.modified = saved.mtime.map(|mtime| mtime as i64);
                }
                (true, true)
            }
            Err(error) => {
                let network_error = sftp_preview_editor_is_network_error(&error);
                tracing::warn!(
                    path = %path,
                    network_error,
                    error = %error,
                    "SFTP preview editor save failed"
                );
                if network_error {
                    self.preview_editor_network_error = true;
                    self.preview_editor_save_error = Some(network_error_message.to_string());
                } else {
                    self.preview_editor_network_error = false;
                    self.preview_editor_save_error = Some(error);
                }
                (true, false)
            }
        }
    }
}
