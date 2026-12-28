// Copyright (C) 2026 OxideTerm contributors.
// SPDX-License-Identifier: GPL-3.0-only

use std::{
    cell::RefCell,
    collections::hash_map::DefaultHasher,
    hash::{Hash, Hasher},
    ops::Range,
    time::Duration,
};

use crate::TerminalTools;
use gpui::{Context, Entity, ListAlignment, ListState, Task};
use oxideterm_editor_core::utf16::replace_utf16;
use oxideterm_environment::{
    CurrentDirectoryEntry, CurrentDirectoryKey, CurrentDirectoryScope, CurrentDirectorySnapshot,
    CurrentDirectorySource, current_directory_parent, list_local_current_directory,
};
use oxideterm_gpui_terminal::{TerminalPane, TerminalPaneEvent, TerminalWorkingDirectorySource};
use oxideterm_gpui_ui::virtual_list::{
    VirtualListSignatureCache, sync_tauri_variable_list_state_by_signatures,
    tauri_virtual_list_state,
};
use oxideterm_ssh::NodeId;
use oxideterm_workspace::delivery;
const TERMINAL_CWD_REPORT_TIMEOUT: Duration = Duration::from_millis(1_200);
use oxideterm_gpui_command_sender::cwd::MAX_ENTRIES as TERMINAL_CWD_MAX_ENTRIES;
pub use oxideterm_gpui_command_sender::directory::list_spec as terminal_cwd_list_spec;

#[derive(Clone, Debug)]
pub(crate) enum TerminalCwdDelivery {
    DirectoryList {
        key: CurrentDirectoryKey,
        generation: u64,
        outcome: TerminalCwdListOutcome,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum TerminalCwdListOutcome {
    Ready(Vec<CurrentDirectoryEntry>),
    Unavailable,
    RemoteListFailed,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TerminalCwdError {
    Unavailable,
    RemoteListFailed,
}

pub use oxideterm_gpui_command_sender::cwd::{
    Entry as TerminalCwdVisibleEntry, Kind as TerminalCwdVisibleEntryKind,
};

pub(crate) struct TerminalCwdPickerState {
    open: bool,
    key: Option<CurrentDirectoryKey>,
    snapshot: Option<CurrentDirectorySnapshot>,
    query: String,
    entries: Vec<CurrentDirectoryEntry>,
    visible: std::sync::Arc<[TerminalCwdVisibleEntry]>,
    remote_job: Option<crate::model::PanelJob>,
    highlighted_path: Option<String>,
    loading: bool,
    local_list_task: Option<Task<()>>,
    error: Option<TerminalCwdError>,
    list_state: ListState,
    list_cache: RefCell<VirtualListSignatureCache>,
    probe_scope: Option<CurrentDirectoryScope>,
    probe_subscription: Option<gpui::Subscription>,
    probe_timeout_task: Option<Task<()>>,
    generation: u64,
}

impl Default for TerminalCwdPickerState {
    fn default() -> Self {
        Self {
            open: false,
            key: None,
            snapshot: None,
            query: String::new(),
            entries: Vec::new(),
            visible: Default::default(),
            remote_job: None,
            highlighted_path: None,
            loading: false,
            local_list_task: None,
            error: None,
            // Keep the picker scroll owned by GPUI ListState so the visual
            // scrollbar and rendered rows stay synchronized for large folders.
            list_state: tauri_virtual_list_state(0, ListAlignment::Top, terminal_cwd_list_spec()),
            list_cache: RefCell::new(VirtualListSignatureCache::default()),
            probe_scope: None,
            probe_subscription: None,
            probe_timeout_task: None,
            generation: 0,
        }
    }
}

impl TerminalCwdPickerState {
    fn clear_probe_wait(&mut self) {
        self.probe_subscription = None;
        self.probe_timeout_task = None;
    }

    fn next_generation(&mut self) -> u64 {
        self.remote_job = None;
        self.visible = Default::default();
        self.local_list_task = None;
        self.clear_probe_wait();
        self.generation = self.generation.saturating_add(1);
        self.generation
    }

    fn close(&mut self) {
        let generation = self.generation;
        *self = Self::default();
        // A picker close invalidates work but must not reuse its generation
        // when the same directory is opened again before a worker completes.
        self.generation = generation;
    }
}

fn terminal_cwd_entry_signature(entry: &TerminalCwdVisibleEntry) -> u64 {
    // Virtual list state is index-based, so rows need a stable content signature
    // when filtering or changing directories reshuffles the visible entries.
    let mut hasher = DefaultHasher::new();
    terminal_cwd_visible_entry_kind_signature(entry.kind).hash(&mut hasher);
    entry.name.hash(&mut hasher);
    entry.path.hash(&mut hasher);
    hasher.finish()
}

fn terminal_cwd_visible_entry_kind_signature(kind: TerminalCwdVisibleEntryKind) -> u8 {
    match kind {
        TerminalCwdVisibleEntryKind::Parent => 0,
        TerminalCwdVisibleEntryKind::Directory => 1,
        TerminalCwdVisibleEntryKind::File => 2,
        TerminalCwdVisibleEntryKind::TypedPath => 3,
    }
}

impl TerminalTools {
    pub fn cwd_picker_open(&self) -> bool {
        self.cwd_picker.open
    }

    pub fn cwd_picker_loading(&self) -> bool {
        self.cwd_picker.loading
    }

    pub fn cwd_picker_error(&self) -> Option<TerminalCwdError> {
        self.cwd_picker.error
    }

    pub fn cwd_query(&self) -> &str {
        &self.cwd_picker.query
    }

    pub fn cwd_snapshot_scope(&self) -> Option<CurrentDirectoryScope> {
        self.cwd_picker
            .snapshot
            .as_ref()
            .map(|snapshot| snapshot.scope().clone())
    }

    pub fn cwd_browse_path(&self) -> Option<&str> {
        self.cwd_picker
            .key
            .as_ref()
            .map(CurrentDirectoryKey::path)
            .or_else(|| {
                self.cwd_picker
                    .snapshot
                    .as_ref()
                    .map(CurrentDirectorySnapshot::path)
            })
    }

    pub fn cwd_list_state(&self) -> ListState {
        self.cwd_picker.list_state.clone()
    }

    pub fn sync_cwd_list_state(&self, entries: &[TerminalCwdVisibleEntry]) {
        let signatures = entries
            .iter()
            .map(terminal_cwd_entry_signature)
            .collect::<Vec<_>>();
        sync_tauri_variable_list_state_by_signatures(
            &self.cwd_picker.list_state,
            &mut self.cwd_picker.list_cache.borrow_mut(),
            "terminal-cwd-picker",
            &signatures,
            terminal_cwd_list_spec(),
        );
    }

    pub fn cwd_path_highlighted(&self, path: &str) -> bool {
        self.cwd_picker.highlighted_path.as_deref() == Some(path)
    }

    pub fn set_cwd_path_highlight(&mut self, path: &str) -> bool {
        if self.cwd_path_highlighted(path) {
            return false;
        }
        self.cwd_picker.highlighted_path = Some(path.to_string());
        true
    }

    pub fn begin_cwd_probe(&mut self, scope: CurrentDirectoryScope) -> u64 {
        let generation = self.cwd_picker.next_generation();
        self.cwd_picker.open = true;
        self.cwd_picker.key = None;
        self.cwd_picker.snapshot = None;
        self.cwd_picker.query.clear();
        self.cwd_picker.entries.clear();
        self.cwd_picker.highlighted_path = None;
        self.cwd_picker.loading = true;
        self.cwd_picker.error = None;
        self.cwd_picker.probe_scope = Some(scope);
        generation
    }

    pub fn finish_cwd_probe_unavailable(&mut self, generation: u64) {
        if !self.cwd_picker.open || self.cwd_picker.generation != generation {
            return;
        }
        self.cwd_picker.clear_probe_wait();
        self.cwd_picker.loading = false;
        self.cwd_picker.error = Some(TerminalCwdError::Unavailable);
        self.cwd_picker.probe_scope = None;
    }

    pub fn open_cwd_picker_for_snapshot(
        &mut self,
        snapshot: CurrentDirectorySnapshot,
        cx: &mut Context<Self>,
    ) {
        let generation = self.cwd_picker.next_generation();
        self.open_cwd_picker_for_snapshot_generation(snapshot, generation, cx);
    }

    fn open_cwd_picker_for_snapshot_generation(
        &mut self,
        snapshot: CurrentDirectorySnapshot,
        generation: u64,
        cx: &mut Context<Self>,
    ) {
        let key = snapshot.key().clone();
        let scope = snapshot.scope().clone();
        self.cwd_picker.open = true;
        self.cwd_picker.key = Some(key.clone());
        self.cwd_picker.query.clear();
        self.cwd_picker.entries.clear();
        self.cwd_picker.highlighted_path =
            current_directory_parent(snapshot.path()).or_else(|| Some(snapshot.path().to_string()));
        self.cwd_picker.snapshot = Some(snapshot);
        self.cwd_picker.error = None;
        self.cwd_picker.probe_scope = None;
        self.cwd_picker.clear_probe_wait();

        match scope {
            CurrentDirectoryScope::Local => {
                self.spawn_local_cwd_directory_list(key, generation, cx);
            }
            CurrentDirectoryScope::SshNode(node_id) => {
                self.cwd_picker.loading = true;
                self.spawn_remote_cwd_directory_list(key, generation, NodeId::new(node_id));
                cx.notify();
            }
        }
    }

    pub fn begin_cwd_report_wait(
        &mut self,
        generation: u64,
        pane: &Entity<TerminalPane>,
        cx: &mut Context<Self>,
    ) {
        let weak_pane = pane.downgrade();
        if self.apply_cwd_report_if_ready(generation, &weak_pane, cx) {
            return;
        }
        // Wake directly on the pane's OSC 7 / CWD change event instead of
        // polling on a short interval, bounded by one single-shot timeout.
        self.cwd_picker.probe_subscription = Some(cx.subscribe(
            pane,
            move |terminal, pane, event: &TerminalPaneEvent, cx| {
                if matches!(event, TerminalPaneEvent::CurrentDirectoryChanged) {
                    terminal.apply_cwd_report_if_ready(generation, &pane.downgrade(), cx);
                }
            },
        ));
        self.cwd_picker.probe_timeout_task = Some(cx.spawn(async move |terminal, cx| {
            gpui::Timer::after(TERMINAL_CWD_REPORT_TIMEOUT).await;
            let _ = terminal.update(cx, |terminal, cx| {
                terminal.finish_cwd_report_timeout(generation);
                cx.notify();
            });
        }));
    }

    fn apply_cwd_report_if_ready(
        &mut self,
        generation: u64,
        pane: &gpui::WeakEntity<TerminalPane>,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.cwd_picker.open || self.cwd_picker.generation != generation {
            return true;
        }
        if self.cwd_picker.snapshot.is_some() {
            return true;
        }
        let Some(scope) = self.cwd_picker.probe_scope.clone() else {
            return true;
        };
        let Some(pane) = pane.upgrade() else {
            self.finish_cwd_probe_unavailable(generation);
            return true;
        };
        let Some(snapshot) = terminal_cwd_snapshot_from_pane(scope, pane.read(cx)) else {
            return false;
        };
        self.open_cwd_picker_for_snapshot_generation(snapshot, generation, cx);
        true
    }

    fn finish_cwd_report_timeout(&mut self, generation: u64) {
        if !self.cwd_picker.open
            || self.cwd_picker.generation != generation
            || self.cwd_picker.snapshot.is_some()
        {
            return;
        }
        self.cwd_picker.clear_probe_wait();
        self.cwd_picker.loading = false;
        self.cwd_picker.error = Some(TerminalCwdError::Unavailable);
    }

    pub fn close_cwd_picker(&mut self) -> bool {
        let was_open = self.cwd_picker.open;
        if was_open {
            self.cwd_picker.close();
        }
        was_open
    }

    pub fn set_cwd_error(&mut self, error: TerminalCwdError) {
        if self.cwd_picker.open {
            self.cwd_picker.loading = false;
            self.cwd_picker.error = Some(error);
        }
    }

    pub fn visible_cwd_entries(&self) -> std::sync::Arc<[TerminalCwdVisibleEntry]> {
        self.cwd_picker.visible.clone()
    }

    pub fn replace_cwd_query(
        &mut self,
        replacement_range: Option<Range<usize>>,
        text: &str,
    ) -> bool {
        if !self.cwd_picker.open {
            return false;
        }
        replace_utf16(&mut self.cwd_picker.query, replacement_range, text);
        self.cwd_picker.highlighted_path = None;
        self.ensure_cwd_highlight();
        true
    }

    pub fn enter_cwd_directory(&mut self, path: String, cx: &mut Context<Self>) {
        let Some(snapshot) = &self.cwd_picker.snapshot else {
            return;
        };
        let Some(key) = CurrentDirectoryKey::new(snapshot.scope().clone(), path) else {
            return;
        };
        let generation = self.cwd_picker.next_generation();
        self.load_cwd_directory(key, generation, cx);
        cx.notify();
    }

    pub fn selected_cwd_entry(&self) -> Option<TerminalCwdVisibleEntry> {
        let visible = self.visible_cwd_entries();
        self.cwd_picker
            .highlighted_path
            .as_deref()
            .and_then(|path| visible.iter().find(|entry| entry.path == path))
            .or_else(|| visible.first())
            .cloned()
    }

    pub fn step_cwd_highlight(&mut self, forward: bool) {
        let visible = self.visible_cwd_entries();
        if visible.is_empty() {
            self.cwd_picker.highlighted_path = None;
            return;
        }
        let current = self
            .cwd_picker
            .highlighted_path
            .as_deref()
            .and_then(|path| visible.iter().position(|entry| entry.path == path));
        let next = match (current, forward) {
            (Some(index), true) => (index + 1).min(visible.len() - 1),
            (Some(index), false) => index.saturating_sub(1),
            (None, true) => 0,
            (None, false) => visible.len() - 1,
        };
        self.cwd_picker.highlighted_path = Some(visible[next].path.clone());
    }

    pub fn highlight_cwd_edge(&mut self, last: bool) {
        let visible = self.visible_cwd_entries();
        self.cwd_picker.highlighted_path = if last {
            visible.last()
        } else {
            visible.first()
        }
        .map(|entry| entry.path.clone());
    }

    pub(super) fn drain_cwd_results(&mut self, cx: &mut Context<Self>) -> bool {
        let delivery_batch =
            delivery::drain_channel(&self.cwd_rx, delivery::USER_ACTION_DELIVERY_BUDGET);
        let mut changed = false;
        for delivery in delivery_batch.items {
            match delivery {
                TerminalCwdDelivery::DirectoryList {
                    key,
                    generation,
                    outcome,
                } => {
                    changed |= self.apply_cwd_directory_list_result(key, generation, outcome);
                }
            }
        }
        if changed {
            cx.notify();
        }
        delivery_batch.outcome.backlog_remaining
    }

    fn spawn_local_cwd_directory_list(
        &mut self,
        key: CurrentDirectoryKey,
        generation: u64,
        cx: &mut Context<Self>,
    ) {
        self.cwd_picker.loading = true;
        let path = key.path().to_owned();
        let listing = cx.background_executor().spawn(async move {
            list_local_current_directory(&path, TERMINAL_CWD_MAX_ENTRIES)
                .map(TerminalCwdListOutcome::Ready)
                .unwrap_or(TerminalCwdListOutcome::Unavailable)
        });
        // The picker owns result delivery. Closing or navigating drops this
        // task; an already-running filesystem call may finish in the background.
        self.cwd_picker.local_list_task = Some(cx.spawn(async move |terminal, cx| {
            let outcome = listing.await;
            let _ = terminal.update(cx, |terminal, cx| {
                if terminal.apply_cwd_directory_list_result(key, generation, outcome) {
                    terminal.cwd_picker.local_list_task = None;
                    cx.notify();
                }
            });
        }));
        cx.notify();
    }

    fn spawn_remote_cwd_directory_list(
        &mut self,
        key: CurrentDirectoryKey,
        generation: u64,
        node_id: NodeId,
    ) {
        let node_router = self.node_router.clone();
        let tx = self.cwd_tx.clone();
        let cwd = key.path().to_string();
        let job = self.runtime.spawn(async move {
            let remote_result = oxideterm_terminal_tools::directory::list_remote(
                node_router,
                node_id,
                cwd,
                TERMINAL_CWD_MAX_ENTRIES,
            )
            .await;
            let outcome = remote_result
                .map(TerminalCwdListOutcome::Ready)
                .unwrap_or(TerminalCwdListOutcome::RemoteListFailed);
            let _ = tx.send(TerminalCwdDelivery::DirectoryList {
                key,
                generation,
                outcome,
            });
        });
        self.cwd_picker.remote_job = Some(crate::model::PanelJob(job.abort_handle()));
    }

    fn load_cwd_directory(
        &mut self,
        key: CurrentDirectoryKey,
        generation: u64,
        cx: &mut Context<Self>,
    ) {
        self.cwd_picker.key = Some(key.clone());
        self.cwd_picker.query.clear();
        self.cwd_picker.entries.clear();
        self.cwd_picker.highlighted_path =
            current_directory_parent(key.path()).or_else(|| Some(key.path().to_string()));
        self.cwd_picker.error = None;

        match key.scope().clone() {
            CurrentDirectoryScope::Local => {
                self.spawn_local_cwd_directory_list(key, generation, cx);
            }
            CurrentDirectoryScope::SshNode(node_id) => {
                self.cwd_picker.loading = true;
                self.spawn_remote_cwd_directory_list(key, generation, NodeId::new(node_id));
                cx.notify();
            }
        }
    }

    fn apply_cwd_directory_list_result(
        &mut self,
        key: CurrentDirectoryKey,
        generation: u64,
        outcome: TerminalCwdListOutcome,
    ) -> bool {
        if !self.cwd_picker.open
            || self.cwd_picker.key.as_ref() != Some(&key)
            || self.cwd_picker.generation != generation
        {
            return false;
        }
        self.cwd_picker.remote_job = None;
        self.cwd_picker.loading = false;
        match outcome {
            TerminalCwdListOutcome::Ready(entries) => {
                self.cwd_picker.error = None;
                self.cwd_picker.entries = entries;
                self.ensure_cwd_highlight();
            }
            TerminalCwdListOutcome::Unavailable => {
                self.cwd_picker.entries.clear();
                self.cwd_picker.highlighted_path = None;
                self.cwd_picker.error = Some(TerminalCwdError::Unavailable);
            }
            TerminalCwdListOutcome::RemoteListFailed => {
                self.cwd_picker.entries.clear();
                self.cwd_picker.highlighted_path = None;
                self.cwd_picker.error = Some(TerminalCwdError::RemoteListFailed);
            }
        }
        true
    }

    fn ensure_cwd_highlight(&mut self) {
        let Some(path) = self.cwd_browse_path() else {
            return;
        };
        let visible = oxideterm_gpui_command_sender::cwd::choices(
            path,
            &self.cwd_picker.entries,
            &self.cwd_picker.query,
        );
        self.sync_cwd_list_state(&visible);
        self.cwd_picker.visible = visible.into();
        let visible = &self.cwd_picker.visible;
        if visible
            .iter()
            .any(|entry| Some(entry.path.as_str()) == self.cwd_picker.highlighted_path.as_deref())
        {
            return;
        }
        self.cwd_picker.highlighted_path = visible.first().map(|entry| entry.path.clone());
    }
}

pub fn terminal_cwd_snapshot_from_pane(
    scope: CurrentDirectoryScope,
    pane: &TerminalPane,
) -> Option<CurrentDirectorySnapshot> {
    let current_cwd = pane.current_working_directory();
    let current_source = pane.current_working_directory_source();
    // A pending user-selected directory and a shell-owned OSC report are
    // more current than an asynchronous process probe.
    if pane.current_working_directory_is_pending()
        || current_source == Some(TerminalWorkingDirectorySource::ShellIntegration)
    {
        let cwd = current_cwd.clone()?;
        let source = match current_source {
            Some(TerminalWorkingDirectorySource::ShellIntegration) => {
                CurrentDirectorySource::ShellIntegration
            }
            Some(
                TerminalWorkingDirectorySource::VisibleCommand
                | TerminalWorkingDirectorySource::ConfirmedCommand,
            ) => CurrentDirectorySource::UserAction,
            Some(TerminalWorkingDirectorySource::SessionDefault) => {
                CurrentDirectorySource::SessionDefault
            }
            None => CurrentDirectorySource::VisibleText,
        };
        return CurrentDirectorySnapshot::new(scope, cwd, source);
    }
    if matches!(&scope, CurrentDirectoryScope::Local)
        && let Some(snapshot) = pane.process_info().cwd.and_then(|path| {
            CurrentDirectorySnapshot::new(
                scope.clone(),
                path.to_string_lossy().to_string(),
                CurrentDirectorySource::ProcessFallback,
            )
        })
    {
        return Some(snapshot);
    }
    if let Some(cwd) = current_cwd {
        let source = match current_source {
            Some(
                TerminalWorkingDirectorySource::VisibleCommand
                | TerminalWorkingDirectorySource::ConfirmedCommand,
            ) => CurrentDirectorySource::UserAction,
            Some(TerminalWorkingDirectorySource::SessionDefault) => {
                CurrentDirectorySource::SessionDefault
            }
            _ => CurrentDirectorySource::VisibleText,
        };
        return CurrentDirectorySnapshot::new(scope, cwd, source);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::tests::new_terminal_entity;

    #[gpui::test]
    fn local_cwd_listing_is_deferred_and_follows_picker_lifetime(cx: &mut gpui::TestAppContext) {
        let terminal = new_terminal_entity(cx);
        let directory = tempfile::tempdir().unwrap();
        let next = directory.path().join("next");
        std::fs::create_dir(&next).unwrap();
        std::fs::write(next.join("selected.txt"), "").unwrap();
        let snapshot = CurrentDirectorySnapshot::new(
            CurrentDirectoryScope::Local,
            directory.path().to_string_lossy(),
            CurrentDirectorySource::UserAction,
        )
        .unwrap();
        terminal.update(cx, |terminal, cx| {
            terminal.open_cwd_picker_for_snapshot(snapshot.clone(), cx);
            assert!(terminal.cwd_picker.loading);
            assert!(terminal.cwd_picker.entries.is_empty());
            let generation = terminal.cwd_picker.next_generation();
            terminal.load_cwd_directory(
                CurrentDirectoryKey::new(CurrentDirectoryScope::Local, next.to_string_lossy())
                    .unwrap(),
                generation,
                cx,
            );
        });
        cx.run_until_parked();
        terminal.update(cx, |terminal, cx| {
            assert_eq!(
                terminal
                    .cwd_picker
                    .entries
                    .iter()
                    .map(|entry| entry.name())
                    .collect::<Vec<_>>(),
                ["selected.txt"]
            );
            assert!(!terminal.cwd_picker.loading);
            terminal.open_cwd_picker_for_snapshot(snapshot, cx);
            terminal.close_cwd_picker();
        });
        cx.run_until_parked();
        terminal.read_with(cx, |terminal, _| {
            assert!(!terminal.cwd_picker.open);
            assert!(terminal.cwd_picker.entries.is_empty());
            assert!(terminal.cwd_picker.local_list_task.is_none());
        });
    }
}
