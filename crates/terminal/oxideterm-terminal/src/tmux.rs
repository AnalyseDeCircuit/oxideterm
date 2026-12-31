// Copyright (C) 2026 OxideTerm contributors.
// SPDX-License-Identifier: GPL-3.0-only

mod recording;

use std::{
    collections::{BTreeSet, HashMap, HashSet, VecDeque},
    sync::{Arc, Mutex, OnceLock, RwLock},
    time::Instant,
};

use oxideterm_terminal_encoding::{TerminalEncoding, TerminalOutputDecoder};
use oxideterm_terminal_engine::{Dispatch, GraphicsTarget, Input, TerminalEngine};
use oxideterm_terminal_engine::{
    attributes::NamedColor,
    event::EventListener,
    grid::Dimensions,
    screen::{Term, TermMode},
    sync::FairMutex,
};
use oxideterm_terminal_graphics::GraphicsOptions;
use oxideterm_tmux::{
    CommandGuard, ControlEvent, ControlStream, ControlStreamError, Layout, LayoutKind,
    Notification, PaneId, SessionId, SplitDirection, StreamEvent, WindowId,
};

use crate::{
    AlacEvent, LocalEventListener, LocalEventReceiver, TerminalEvent, TerminalGraphicsState,
    TerminalPalette, TerminalSize, TerminalSnapshot, blank_snapshot_row, default_terminal_cell,
    incremental_snapshot_from_term, interactive_terminal_config,
    shell_integration::TerminalShellIntegration,
};

const INPUT_BYTES_PER_COMMAND: usize = 512;
const CONTROL_PAUSE_AFTER_SECONDS: u64 = 5;

pub(crate) type SharedTmuxTerm = Arc<FairMutex<Term<LocalEventListener>>>;

#[derive(Clone)]
pub(crate) struct SharedTmuxPane {
    // Copy-mode captures have a display grid but no shell parser to acknowledge clears.
    pub(crate) shell_id: Option<u64>,
    term: SharedTmuxTerm,
    graphics: Arc<Mutex<TerminalGraphicsState>>,
}

impl SharedTmuxPane {
    pub(crate) fn clear_buffer(&self) {
        let mut term = self.term.lock();
        crate::session::clear_terminal_buffer(&mut term);
        self.graphics
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clear();
    }
}

pub(crate) enum ExternalReply {
    Epoch(u64),
    InitialCapture(PaneId),
    Tunnel(std::sync::Weak<TmuxDisplay>, u64, Box<ReplyTag>),
    Ignore,
    Capture(PaneId),
    Action(oxideterm_audit::AuditOperation),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TmuxSessionInfo {
    pub id: u64,
    pub name: String,
    pub active: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TmuxWindowInfo {
    pub id: u64,
    pub index: u64,
    pub name: String,
    pub active: bool,
    pub flags: String,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct TmuxUiState {
    pub ready: bool,
    pub sessions: Arc<[TmuxSessionInfo]>,
    pub windows: Arc<[TmuxWindowInfo]>,
    pub active_pane: Option<u64>,
    pub pane_count: usize,
    pub pane_in_mode: bool,
    pub error: Option<String>,
    pub message: Option<String>,
    pub message_generation: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TmuxSeparatorDirection {
    LeftRight,
    TopBottom,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TmuxSeparator {
    pub direction: TmuxSeparatorDirection,
    depth: u8,
    before_pane: PaneId,
    after_pane: PaneId,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TmuxAction {
    SelectSession(u64),
    SelectWindow(u64),
    PreviousWindow,
    NextWindow,
    NewSession,
    CloseSession,
    NewWindow,
    CloseWindow,
    SplitHorizontal,
    SplitVertical,
    ClosePane,
    ResizePaneLeft,
    ResizePaneRight,
    ResizePaneUp,
    ResizePaneDown,
    Detach,
    CancelPaneMode,
    RenameSession { id: u64, name: String },
    RenameWindow { id: u64, name: String },
    RunCommand(String),
}

impl zeroize::Zeroize for TmuxAction {
    fn zeroize(&mut self) {
        match self {
            Self::RunCommand(text)
            | Self::RenameSession { name: text, .. }
            | Self::RenameWindow { name: text, .. } => zeroize::Zeroize::zeroize(text),
            _ => {}
        }
    }
}

#[derive(Default)]
struct TmuxDisplayState {
    active: bool,
    ready: bool,
    pane: Option<PaneId>,
    term: Option<SharedTmuxTerm>,
    layout: Option<Arc<Layout>>,
    panes: HashMap<PaneId, SharedTmuxPane>,
    children: HashMap<PaneId, Arc<TmuxDisplay>>,
    ui: OnceLock<Arc<TmuxUiState>>,
    sessions: Arc<[TmuxSessionInfo]>,
    windows: Arc<[TmuxWindowInfo]>,
    pane_modes: HashMap<PaneId, bool>,
    pane_count: usize,
    error: Option<String>,
    message: Option<String>,
    message_generation: u64,
    route_keys_through_client: bool,
    // tmux 3.5+ answers pane color queries from colors the client reported earlier.
    report_client_colors: bool,
    version_known: bool,
}

impl TmuxDisplayState {
    fn presented_child(&self, pane: PaneId) -> Option<&Arc<TmuxDisplay>> {
        if self.pane_modes.get(&pane) == Some(&true) {
            return None;
        }
        self.children.get(&pane)
    }
}

#[derive(Default)]
struct SnapshotCache {
    panes: HashMap<PaneId, TerminalSnapshot>,
    viewport: Option<ComposedViewport>,
}

impl SnapshotCache {
    fn clear(&mut self) {
        self.panes.clear();
        self.viewport = None;
    }
}

struct ComposedViewport {
    layout: Arc<Layout>,
    background: Vec<crate::TerminalRow>,
    rows: oxideterm_terminal_emulator::SnapshotRows,
    dirty: Vec<bool>,
}

impl ComposedViewport {
    fn new(layout: &Arc<Layout>, size: TerminalSize, palette: &TerminalPalette) -> Self {
        let blank = blank_snapshot_row(
            size,
            0,
            0,
            default_terminal_cell(palette, &Default::default()),
        );
        let mut background = vec![blank; size.rows];
        for (index, row) in background.iter_mut().enumerate() {
            row.absolute_line = index as i64;
        }
        draw_layout_borders(layout, &mut background, size);
        Self {
            layout: layout.clone(),
            rows: background.clone().into(),
            background,
            dirty: vec![true; size.rows],
        }
    }

    fn compose(&mut self, panes: &HashMap<PaneId, TerminalSnapshot>, size: TerminalSize) {
        if !self.dirty.contains(&true) {
            return;
        }
        // Unchanged rows keep their cell allocation. A changed row must include
        // its unaffected neighbours as well as the pane which damaged it.
        for (index, &dirty) in self.dirty.iter().enumerate() {
            if dirty {
                self.rows[index] = self.background[index].clone();
            }
        }
        for (pane, cell) in self.layout.panes() {
            let Some(snapshot) = panes.get(&pane) else {
                continue;
            };
            let x = usize::from(cell.x);
            let y = usize::from(cell.y);
            if x >= size.cols || y >= size.rows {
                continue;
            }
            for (offset, source) in snapshot
                .lines
                .iter()
                .take((size.rows - y).min(cell.height.into()))
                .enumerate()
            {
                let index = y + offset;
                if !self.dirty[index] {
                    continue;
                }
                let row = &mut self.rows[index];
                let count = source.cells.len().min(size.cols - x).min(cell.width.into());
                if x == 0 && count == size.cols && source.cells.len() == count {
                    row.cells = source.cells.clone();
                } else {
                    row.cells_mut()[x..x + count].clone_from_slice(&source.cells[..count]);
                }
            }
        }
        for (row, dirty) in self.rows.iter_mut().zip(&mut self.dirty) {
            if std::mem::take(dirty) {
                row.refresh_signature();
            }
        }
    }
}

/// Shares only the currently displayed emulator with the pane owner.
///
/// The transport reader retains the complete tmux domain. UI teardown cannot
/// own or cancel the PTY/SSH connection through this display projection.
#[derive(Clone)]
pub struct TmuxReplyTarget(std::sync::Weak<FairMutex<Term<LocalEventListener>>>);

#[derive(Default)]
pub(crate) struct TmuxDisplay {
    epoch: std::sync::atomic::AtomicU64,
    server_theme: std::sync::atomic::AtomicBool,
    state: RwLock<TmuxDisplayState>,
    // Pane emulators resolve colors from the owning session's palette for rendering and replies.
    palette: RwLock<TerminalPalette>,
    unicode_width_policy: RwLock<oxideterm_terminal_engine::screen::UnicodeWidthPolicy>,
    legacy_keys: RwLock<oxideterm_terminal_engine::attributes::LegacyKeys>,
    snapshot_cache: Mutex<SnapshotCache>,
    external_replies: Mutex<VecDeque<ExternalReply>>,
    written_replies: Mutex<VecDeque<ReplyTag>>,
}

pub(crate) enum ReplyTag {
    Query(BootstrapQuery),
    External(ExternalReply),
    PendingExternal,
    AbortedLine,
}

impl ExternalReply {
    pub(crate) fn valid(&self) -> bool {
        match self {
            Self::Tunnel(child, epoch, inner) => {
                child.upgrade().is_some_and(|d| d.epoch() == *epoch) && inner.valid()
            }
            _ => true,
        }
    }
}

impl ReplyTag {
    pub(crate) fn destinations(&self) -> Vec<(std::sync::Weak<TmuxDisplay>, u64)> {
        let mut chain = Vec::new();
        let mut tag = self;
        while let Self::External(ExternalReply::Tunnel(child, epoch, inner)) = tag {
            chain.push((child.clone(), *epoch));
            tag = inner;
        }
        chain
    }

    pub(crate) fn valid(&self) -> bool {
        !matches!(self, Self::External(tag) if !tag.valid())
    }
}

impl TmuxDisplay {
    pub(crate) fn epoch(&self) -> u64 {
        self.epoch.load(std::sync::atomic::Ordering::Acquire)
    }

    pub(crate) fn reply_to(
        &self,
        target: &TmuxReplyTarget,
        bytes: &[u8],
    ) -> Option<(Vec<Vec<u8>>, Vec<ExternalReply>)> {
        self.route_input(bytes, false, Some(target))
    }

    pub(crate) fn set_legacy_keys(&self, keys: oxideterm_terminal_engine::attributes::LegacyKeys) {
        *self.legacy_keys.write().unwrap_or_else(|p| p.into_inner()) = keys;
        let state = self.state.read().unwrap_or_else(|p| p.into_inner());
        for child in state.children.values() {
            child.set_legacy_keys(keys);
        }
        for pane in state.panes.values() {
            pane.term.lock().set_legacy_keys(keys);
        }
        if let Some(term) = &state.term {
            term.lock().set_legacy_keys(keys);
        }
    }
    pub(crate) fn palette(&self) -> TerminalPalette {
        *self
            .palette
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub(crate) fn set_palette(&self, palette: TerminalPalette) {
        for child in self
            .state
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .children
            .values()
        {
            child.set_palette(palette);
        }
        *self
            .palette
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = palette;
        // Cached pane rows were resolved with the previous palette.
        self.snapshot_cache
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clear();
    }

    pub(crate) fn unicode_width_policy(
        &self,
    ) -> oxideterm_terminal_engine::screen::UnicodeWidthPolicy {
        *self
            .unicode_width_policy
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub(crate) fn set_unicode_width_policy(
        &self,
        policy: oxideterm_terminal_engine::screen::UnicodeWidthPolicy,
    ) {
        *self
            .unicode_width_policy
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = policy;
        let state = self
            .state
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        for child in state.children.values() {
            child.set_unicode_width_policy(policy);
        }
        for pane in state.panes.values() {
            pane.term.lock().set_unicode_width_policy(policy);
        }
        if let Some(term) = &state.term {
            term.lock().set_unicode_width_policy(policy);
        }
    }

    pub(crate) fn is_active(&self) -> bool {
        self.state
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .active
    }

    pub(crate) fn reset(&self) {
        self.leave();
    }

    // Pin the grid and its shell together before the worker queues the clear.
    pub(crate) fn clear_target(&self) -> Option<SharedTmuxPane> {
        let state = self.state.read().unwrap_or_else(|p| p.into_inner());
        let id = state.pane?;
        if let Some(child) = state.presented_child(id).cloned() {
            drop(state);
            return child.clear_target();
        }
        state.panes.get(&id).cloned()
    }

    pub(crate) fn logical_viewport(
        &self,
        request: crate::LogicalViewportRequest,
    ) -> Option<crate::LogicalViewport> {
        if let Some((_, child)) = self.child() {
            return child.logical_viewport(request);
        }
        let state = self.state.read().unwrap_or_else(|p| p.into_inner());
        let pane = state.panes.get(&state.pane?)?.clone();
        drop(state);
        let palette = self.palette();
        let term = pane.term.lock();
        let mut graphics = pane.graphics.lock().unwrap_or_else(|p| p.into_inner());
        let mut view =
            oxideterm_terminal_emulator::logical_viewport::capture_logical_viewport_with_graphics(
                &term, &palette, request, &graphics,
            );
        for image in &mut view.images {
            image.id = graphics.composed_id(image.id);
        }
        Some(view)
    }

    fn child(&self) -> Option<(PaneId, Arc<TmuxDisplay>)> {
        let state = self.state.read().unwrap_or_else(|p| p.into_inner());
        let pane = state.pane?;
        Some((pane, state.presented_child(pane)?.clone()))
    }

    pub(crate) fn term(&self) -> Option<SharedTmuxTerm> {
        let state = self.state.read().unwrap_or_else(|p| p.into_inner());
        if let Some(child) = state.presented_child(state.pane?) {
            return child.term();
        }
        state.term.clone()
    }

    /// Best-effort non-blocking sum of all active tmux pane grids, graphics stores,
    /// and cached pane snapshots. Returns `None` if any lock is contended.
    pub(crate) fn try_memory_bytes_into(
        &self,
        seen_image_buffers: &mut std::collections::HashSet<usize>,
    ) -> Option<usize> {
        let state = self.state.try_read().ok()?;
        if !state.active {
            return Some(0);
        }
        let mut total = 0usize;
        for pane in state.panes.values() {
            let term = pane.term.try_lock_unfair()?;
            total = total.saturating_add(term.memory_bytes());
            let graphics = pane.graphics.try_lock().ok()?;
            total = total.saturating_add(graphics.memory_bytes_into(seen_image_buffers));
        }
        let cache = self.snapshot_cache.try_lock().ok()?;
        let mut seen_rows = std::collections::HashSet::new();
        let mut account = |row: &crate::TerminalRow| {
            if seen_rows.insert(Arc::as_ptr(&row.cells) as usize) {
                row.cell_storage_bytes()
            } else {
                0
            }
        };
        if let Some(viewport) = &cache.viewport {
            for row in viewport.rows.iter().chain(&viewport.background) {
                total = total.saturating_add(account(row));
            }
        }
        for snapshot in cache.panes.values() {
            total = total.saturating_add(
                snapshot.lines.capacity() * std::mem::size_of::<crate::TerminalRow>(),
            );
            for row in &snapshot.lines {
                total = total.saturating_add(account(row));
            }
        }
        Some(total)
    }

    fn is_ready(&self) -> bool {
        self.state
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .ready
    }

    pub(crate) fn ui_state(&self) -> Option<Arc<TmuxUiState>> {
        if let Some((_, child)) = self.child() {
            return child.ui_state();
        }
        let state = self
            .state
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        state.active.then(|| {
            state
                .ui
                .get_or_init(|| {
                    Arc::new(TmuxUiState {
                        ready: state.ready,
                        sessions: state.sessions.clone(),
                        windows: state.windows.clone(),
                        active_pane: state.pane.map(|pane| pane.0),
                        pane_count: state.pane_count.max(state.panes.len()),
                        pane_in_mode: state
                            .pane
                            .and_then(|pane| state.pane_modes.get(&pane).copied())
                            .unwrap_or(false),
                        error: state.error.clone(),
                        message: state.message.clone(),
                        message_generation: state.message_generation,
                    })
                })
                .clone()
        })
    }

    pub(crate) fn action_command_with_audit(
        &self,
        action: &TmuxAction,
        audit: oxideterm_audit::AuditOperation,
    ) -> Option<(Vec<u8>, ExternalReply)> {
        if let Some((pane, child)) = self.child() {
            let (command, tag) = child.action_command_with_audit(action, audit)?;
            return Some(tunnel(pane, &child, command, ReplyTag::External(tag)));
        }
        let Some(command) = self.build_action_command(action) else {
            audit.finish(
                oxideterm_audit::AuditOutcome::Unchanged,
                oxideterm_audit::AuditEvidence::Dispatch,
                None,
                None,
            );
            return None;
        };
        Some((command, ExternalReply::Action(audit)))
    }

    fn build_action_command(&self, action: &TmuxAction) -> Option<Vec<u8>> {
        let state = self
            .state
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if !state.ready {
            return None;
        }
        let active_pane = state.pane?;
        let active_window = state.windows.iter().find(|window| window.active);
        let command = match action {
            TmuxAction::SelectSession(id)
                if state.sessions.iter().any(|session| session.id == *id) =>
            {
                format!("switch-client -t ${id}\n")
            }
            TmuxAction::SelectWindow(id) if state.windows.iter().any(|window| window.id == *id) => {
                format!("select-window -t @{id}\n")
            }
            TmuxAction::PreviousWindow => "previous-window\n".to_string(),
            TmuxAction::NextWindow => "next-window\n".to_string(),
            TmuxAction::NewSession => "new-session -d\n".to_string(),
            TmuxAction::CloseSession => {
                let session = state.sessions.iter().find(|session| session.active)?;
                format!("switch-client -n ; kill-session -t ${}\n", session.id)
            }
            TmuxAction::NewWindow => "new-window\n".to_string(),
            TmuxAction::CloseWindow if active_window.is_some() => {
                format!("kill-window -t @{}\n", active_window?.id)
            }
            TmuxAction::SplitHorizontal => format!("split-window -h -t {active_pane}\n"),
            TmuxAction::SplitVertical => format!("split-window -v -t {active_pane}\n"),
            TmuxAction::ClosePane if state.pane_count.max(state.panes.len()) > 1 => {
                format!("kill-pane -t {active_pane}\n")
            }
            TmuxAction::ResizePaneLeft => format!("resize-pane -L 2 -t {active_pane}\n"),
            TmuxAction::ResizePaneRight => format!("resize-pane -R 2 -t {active_pane}\n"),
            TmuxAction::ResizePaneUp => format!("resize-pane -U 1 -t {active_pane}\n"),
            TmuxAction::ResizePaneDown => format!("resize-pane -D 1 -t {active_pane}\n"),
            TmuxAction::Detach => "\n".to_string(),
            TmuxAction::CancelPaneMode if state.pane_modes.get(&active_pane) == Some(&true) => {
                format!("send-keys -X -t {active_pane} cancel\n")
            }
            TmuxAction::RenameSession { id, name }
                if state.sessions.iter().any(|session| session.id == *id) =>
            {
                format!("rename-session -t ${id} {}\n", quote_tmux_argument(&name)?)
            }
            TmuxAction::RenameWindow { id, name }
                if state.windows.iter().any(|window| window.id == *id) =>
            {
                format!("rename-window -t @{id} {}\n", quote_tmux_argument(&name)?)
            }
            TmuxAction::RunCommand(command) => normalize_tmux_command(&command)?,
            _ => return None,
        };
        Some(command.into_bytes())
    }

    fn pane(&self) -> Option<PaneId> {
        self.state
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .pane
    }

    pub(crate) fn input_commands(&self, bytes: &[u8]) -> Option<Vec<Vec<u8>>> {
        let (commands, replies) = self.observed_commands(bytes, true)?;
        self.external_replies
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .extend(replies);
        Some(commands)
    }

    // Guarded input can be refused after encoding. Its reply tags travel with the bytes.
    pub(crate) fn pinned_commands(
        &self,
        bytes: &[u8],
    ) -> Option<(Vec<Vec<u8>>, Vec<ExternalReply>)> {
        self.route_input(bytes, false, None)
    }

    pub(crate) fn observed_commands(
        &self,
        bytes: &[u8],
        text: bool,
    ) -> Option<(Vec<Vec<u8>>, Vec<ExternalReply>)> {
        self.route_input(bytes, text, None)
    }

    fn route_input(
        &self,
        bytes: &[u8],
        text: bool,
        origin: Option<&TmuxReplyTarget>,
    ) -> Option<(Vec<Vec<u8>>, Vec<ExternalReply>)> {
        let state = self.state.read().unwrap_or_else(|p| p.into_inner());
        if !state.ready {
            return state.active.then(|| (Vec::new(), Vec::new()));
        }
        let Some(pane) = state.pane else {
            return Some((Vec::new(), Vec::new()));
        };
        if let Some(child) = state.presented_child(pane) {
            let (commands, replies) = child.route_input(bytes, text, origin)?;
            return Some(
                commands
                    .into_iter()
                    .zip(replies)
                    .map(|(command, tag)| tunnel(pane, child, command, ReplyTag::External(tag)))
                    .unzip(),
            );
        }
        if let Some(origin) = origin
            && !Arc::ptr_eq(state.term.as_ref()?, &origin.0.upgrade()?)
        {
            return None;
        }
        let mut commands = if text {
            encoded_input_commands(pane, bytes, state.route_keys_through_client)
        } else {
            pane_reply_commands(pane, bytes)
        };
        let mut replies: Vec<_> = commands.iter().map(|_| ExternalReply::Ignore).collect();
        if text
            && state.pane_modes.get(&pane) == Some(&true)
            && let Some(tag) = replies.last_mut()
        {
            if state.version_known {
                *tag = ExternalReply::Capture(pane);
            } else {
                // A mode notification can precede the version reply on attach.
                commands.push(format!("capture-pane -p -e -t {pane}\n").into_bytes());
                replies.push(ExternalReply::InitialCapture(pane));
            }
        }
        Some((commands, replies))
    }

    pub(crate) fn paste_commands(&self, bytes: &[u8]) -> Option<Vec<Vec<u8>>> {
        self.literal_input_commands(bytes)
    }

    pub(crate) fn protocol_commands(&self, bytes: &[u8]) -> Option<Vec<Vec<u8>>> {
        self.literal_input_commands(bytes)
    }

    fn literal_input_commands(&self, bytes: &[u8]) -> Option<Vec<Vec<u8>>> {
        let (commands, replies) = self.pinned_commands(bytes)?;
        self.external_replies
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .extend(replies);
        Some(commands)
    }

    pub(crate) fn resize_command(&self, cols: usize, rows: usize) -> Option<Vec<u8>> {
        let command = self
            .state
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .ready
            .then(|| format!("refresh-client -C {cols},{rows}\n").into_bytes());
        if command.is_some() {
            self.expect_ignored_replies(1);
        }
        command
    }

    fn child_at(&self, col: usize, row: usize) -> Option<(PaneId, Arc<TmuxDisplay>, usize, usize)> {
        let state = self.state.read().unwrap_or_else(|p| p.into_inner());
        let pane = state.pane?;
        let child = state.presented_child(pane)?;
        let layout = state.layout.as_ref()?;
        if layout.pane_at(col, row)? != pane {
            return None;
        }
        let (_, cell) = layout.panes().find(|(id, _)| *id == pane)?;
        Some((
            pane,
            child.clone(),
            col - cell.x as usize,
            row - cell.y as usize,
        ))
    }

    pub(crate) fn can_select_pane(&self, col: usize, row: usize) -> bool {
        if let Some((_, child, x, y)) = self.child_at(col, row) {
            return child.can_select_pane(x, y);
        }
        let state = self
            .state
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        state.ready
            && state
                .layout
                .as_ref()
                .and_then(|layout| layout.pane_at(col, row))
                .is_some_and(|pane| state.pane != Some(pane))
    }

    pub(crate) fn select_pane_command(&self, col: usize, row: usize) -> Option<Vec<u8>> {
        if let Some((pane, child, x, y)) = self.child_at(col, row) {
            let command = child.select_pane_command(x, y)?;
            return Some(self.child_command(pane, &child, command));
        }
        let mut state = self
            .state
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if !state.ready {
            return None;
        }
        let pane = state.layout.as_ref()?.pane_at(col, row)?;
        if state.pane == Some(pane) {
            return None;
        }
        state.ui.take();
        state.pane = Some(pane);
        state.term = state.panes.get(&pane).map(|pane| pane.term.clone());
        self.expect_ignored_replies(1);
        Some(format!("select-pane -t {pane}\n").into_bytes())
    }

    pub(crate) fn separator_at(&self, col: usize, row: usize) -> Option<TmuxSeparator> {
        if let Some((_, child, x, y)) = self.child_at(col, row) {
            let mut separator = child.separator_at(x, y)?;
            separator.depth += 1;
            return Some(separator);
        }
        let state = self
            .state
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if !state.ready {
            return None;
        }
        separator_at_layout(state.layout.as_ref()?, col, row)
    }

    pub(crate) fn resize_separator_command(
        &self,
        separator: TmuxSeparator,
        delta: i32,
    ) -> Option<Vec<u8>> {
        if separator.depth > 0 {
            let (pane, child) = self.child()?;
            let separator = TmuxSeparator {
                depth: separator.depth - 1,
                ..separator
            };
            let command = child.resize_separator_command(separator, delta)?;
            return Some(self.child_command(pane, &child, command));
        }
        if delta == 0 {
            return None;
        }
        let state = self
            .state
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if !state.ready
            || !state.panes.contains_key(&separator.before_pane)
            || !state.panes.contains_key(&separator.after_pane)
        {
            return None;
        }
        let amount = delta.unsigned_abs();
        let command = match (separator.direction, delta.is_positive()) {
            (TmuxSeparatorDirection::LeftRight, true) => {
                format!("resize-pane -R {amount} -t {}\n", separator.before_pane)
            }
            (TmuxSeparatorDirection::LeftRight, false) => {
                format!("resize-pane -L {amount} -t {}\n", separator.after_pane)
            }
            (TmuxSeparatorDirection::TopBottom, true) => {
                format!("resize-pane -D {amount} -t {}\n", separator.before_pane)
            }
            (TmuxSeparatorDirection::TopBottom, false) => {
                format!("resize-pane -U {amount} -t {}\n", separator.after_pane)
            }
        };
        drop(state);
        self.expect_ignored_replies(1);
        Some(command.into_bytes())
    }

    fn child_command(&self, pane: PaneId, child: &Arc<TmuxDisplay>, command: Vec<u8>) -> Vec<u8> {
        let tag = child.take_external_reply().unwrap_or(ExternalReply::Ignore);
        let (command, reply) = tunnel(pane, child, command, ReplyTag::External(tag));
        self.external_replies
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .push_back(reply);
        command
    }

    pub(crate) fn local_point(&self, col: usize, row: usize) -> (usize, usize) {
        if let Some((_, child, x, y)) = self.child_at(col, row) {
            return child.local_point(x, y);
        }
        let state = self
            .state
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let Some(active) = state.pane else {
            return (col, row);
        };
        let Some((_, cell)) = state
            .layout
            .as_ref()
            .and_then(|layout| layout.panes().find(|(pane, _)| *pane == active))
        else {
            return (col, row);
        };
        (
            col.saturating_sub(usize::from(cell.x)),
            row.saturating_sub(usize::from(cell.y)),
        )
    }

    pub(crate) fn snapshot(
        &self,
        size: TerminalSize,
        _previous: Option<&TerminalSnapshot>,
    ) -> Option<TerminalSnapshot> {
        let state = self
            .state
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if !state.active {
            return None;
        }
        let layout = state.layout.as_ref()?;
        let mut snapshot_cache = self
            .snapshot_cache
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let palette = self.palette();
        let SnapshotCache { panes, viewport } = &mut *snapshot_cache;
        if viewport.as_ref().is_some_and(|cached| {
            !Arc::ptr_eq(&cached.layout, layout)
                || cached.rows.len() != size.rows
                || cached
                    .rows
                    .first()
                    .is_some_and(|row| row.cells.len() != size.cols)
        }) {
            *viewport = None;
        }
        let viewport =
            viewport.get_or_insert_with(|| ComposedViewport::new(layout, size, &palette));
        let mut cursor_col = 0;
        let mut cursor_row = 0;
        let mut mouse_cursor = None;
        let mut cursor_shape = crate::TerminalCursorShape::Hidden;
        let mut display_offset = 0;
        let mut scrollback_lines = 0;
        let mut images = Vec::new();

        for (pane, cell) in layout.panes() {
            let Some(shared_pane) = state.panes.get(&pane) else {
                continue;
            };
            let pane_size = TerminalSize {
                cols: usize::from(cell.width),
                rows: usize::from(cell.height),
                cell_width: size.cell_width,
                cell_height: size.cell_height,
            };
            let mut pane_snapshot = if let Some(nested) = state.presented_child(pane) {
                let Some(frame) = nested.snapshot(pane_size, None) else {
                    continue;
                };
                frame
            } else {
                let mut term = shared_pane.term.lock();
                let mut graphics = shared_pane
                    .graphics
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                let mut snapshot = if let Some(previous) = panes.get(&pane) {
                    incremental_snapshot_from_term(
                        &mut term, pane_size, &graphics, &palette, previous,
                    )
                } else {
                    oxideterm_terminal_emulator::convert::snapshot_consuming_damage(
                        &mut term, pane_size, &graphics, &palette,
                    )
                };
                drop(term);
                for image in &mut snapshot.images {
                    image.id = graphics.composed_id(image.id);
                }
                snapshot
            };
            let active = state.pane == Some(pane);
            let previous = panes.get(&pane);
            let y = usize::from(cell.y);
            for (offset, row) in pane_snapshot
                .lines
                .iter()
                .take(size.rows.saturating_sub(y))
                .enumerate()
            {
                if !viewport.dirty[y + offset]
                    && previous
                        .and_then(|p| p.lines.get(offset))
                        .is_none_or(|old| !Arc::ptr_eq(&old.cells, &row.cells))
                {
                    viewport.dirty[y + offset] = true;
                }
            }
            if active {
                cursor_col = usize::from(cell.x).saturating_add(pane_snapshot.cursor_col);
                cursor_row = usize::from(cell.y).saturating_add(pane_snapshot.cursor_row);
                mouse_cursor = pane_snapshot.mouse_cursor;
                cursor_shape = pane_snapshot.cursor_shape;
                display_offset = pane_snapshot.display_offset;
                scrollback_lines = pane_snapshot.scrollback_lines;
            }
            for mut image in pane_snapshot.images.drain(..) {
                if !image.clip_to_cells(0, usize::from(cell.height), usize::from(cell.width)) {
                    continue;
                }
                image.row = usize::from(cell.y).saturating_add(image.row);
                image.col = usize::from(cell.x).saturating_add(image.col);
                images.push(image);
            }
            panes.insert(pane, pane_snapshot);
        }
        viewport.compose(panes, size);
        Some(TerminalSnapshot {
            row_reuse: None,
            logical_context: Vec::new(),
            generation: 0,
            cols: size.cols,
            rows: size.rows,
            cursor_col,
            cursor_row,
            mouse_cursor,
            cursor_shape,
            display_offset,
            scrollback_lines,
            lines: viewport.rows.clone(),
            images,
        })
    }

    fn enter(&self) {
        self.written_replies
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clear();
        self.reset_display();
    }

    fn switch_session(&self) {
        // Replies already on the wire still occupy their FIFO positions. Do not
        // let old pane queries consume the new session's bootstrap tags.
        for reply in self
            .written_replies
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .iter_mut()
        {
            if !matches!(
                reply,
                ReplyTag::External(ExternalReply::Action(_)) | ReplyTag::AbortedLine
            ) {
                *reply = ReplyTag::Query(BootstrapQuery::Ignore);
            }
        }
        self.reset_display();
    }

    fn reset_display(&self) {
        self.epoch.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        {
            let mut state = self
                .state
                .write()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            state.ui.take();
            state.sessions = Arc::default();
            state.active = true;
            state.ready = false;
            state.pane = None;
            state.term = None;
            state.layout = None;
            state.panes.clear();
            state.children.clear();
            state.windows = Arc::default();
            state.pane_modes.clear();
            state.pane_count = 0;
            state.version_known = false;
            state.error = None;
            state.message = None;
        }
        self.snapshot_cache
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clear();
        self.external_replies
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clear();
    }

    fn update_pane(
        &self,
        pane: PaneId,
        shell_id: Option<u64>,
        term: SharedTmuxTerm,
        graphics: Arc<Mutex<TerminalGraphicsState>>,
    ) {
        let mut state = self.state.write().unwrap_or_else(|p| p.into_inner());
        if state.pane == Some(pane) {
            state.term = Some(term.clone());
        }
        if state
            .panes
            .insert(
                pane,
                SharedTmuxPane {
                    shell_id,
                    term,
                    graphics,
                },
            )
            .is_none()
        {
            state.ui.take();
        } else {
            self.snapshot_cache
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .panes
                .remove(&pane);
        }
    }

    fn remove_panes(&self, removed: &HashSet<PaneId>) {
        if removed.is_empty() {
            return;
        }
        let mut state = self.state.write().unwrap_or_else(|p| p.into_inner());
        let mut cache = self
            .snapshot_cache
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        state.ui.take();
        cache.viewport = None;
        for id in removed {
            state.pane_modes.remove(id);
            state.panes.remove(id);
            state.children.remove(id);
            cache.panes.remove(id);
        }
        if state.pane.is_some_and(|p| removed.contains(&p)) {
            state.term = None;
            state.pane = None;
            state.ready = false;
        }
    }

    fn set_error(&self, error: Option<String>) {
        let mut state = self.state.write().unwrap_or_else(|p| p.into_inner());
        if state.error != error {
            state.ui.take();
            state.error = error;
        }
    }

    fn set_message(&self, message: String) {
        let mut state = self
            .state
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        state.ui.take();
        state.message_generation = state.message_generation.wrapping_add(1).max(1);
        state.message = Some(message);
    }

    fn set_key_routing(&self, enabled: bool) {
        let mut state = self.state.write().unwrap_or_else(|p| p.into_inner());
        state.version_known = true;
        state.route_keys_through_client = enabled;
    }

    fn set_client_color_reporting(&self, enabled: bool) {
        self.state
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .report_client_colors = enabled;
    }

    /// Refresh tmux's cached colors and notify subscribed applications in their own panes.
    pub(crate) fn palette_report_commands(&self) -> Vec<Vec<u8>> {
        let state = self
            .state
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if !state.ready {
            return Vec::new();
        }
        let palette = self.palette();
        let mut commands = Vec::new();
        for (pane, shared_pane) in &state.panes {
            let term = shared_pane.term.lock();
            if state.report_client_colors {
                for (osc, slot) in [(10, NamedColor::Foreground), (11, NamedColor::Background)] {
                    let color =
                        crate::color_for_alacritty_request(slot as usize, &palette, term.colors());
                    let response = format!(
                        "\x1b]{osc};rgb:{0:02x}{0:02x}/{1:02x}{1:02x}/{2:02x}{2:02x}\x07",
                        color.r, color.g, color.b
                    );
                    commands.extend(tmux_client_report_command(*pane, &response));
                }
            }
            if term.mode().contains(TermMode::REPORT_COLOR_SCHEME)
                && !self.server_theme.load(std::sync::atomic::Ordering::Relaxed)
            {
                commands.extend(pane_reply_commands(
                    *pane,
                    palette.color_scheme_report().as_bytes(),
                ));
            }
        }
        self.expect_ignored_replies(commands.len());
        for (&pane, child) in &state.children {
            for command in child.palette_report_commands() {
                commands.push(self.child_command(pane, child, command));
            }
        }
        commands
    }

    fn expect_ignored_replies(&self, count: usize) {
        self.external_replies
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .extend((0..count).map(|_| ExternalReply::Ignore));
    }

    pub(crate) fn take_external_reply(&self) -> Option<ExternalReply> {
        self.external_replies
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .pop_front()
    }

    pub(crate) fn register_external_write(&self) {
        let reply = self.take_external_reply().unwrap_or(ExternalReply::Ignore);
        self.register_written_reply(ReplyTag::External(reply));
    }

    pub(crate) fn register_written_reply(&self, reply: ReplyTag) {
        // Every enclosing send-keys has its own guard. The child's guard only
        // becomes eligible after the actual transport accepted its command.
        let reply = if let ReplyTag::External(ExternalReply::Tunnel(child, epoch, tag)) = reply {
            if let Some(child) = child.upgrade()
                && child.epoch() == epoch
            {
                child.register_written_reply(*tag);
            }
            ReplyTag::Query(BootstrapQuery::Ignore)
        } else {
            reply
        };
        self.written_replies
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push_back(reply);
    }

    fn take_written_reply(&self) -> Option<ReplyTag> {
        self.written_replies
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .pop_front()
    }

    fn leave(&self) {
        self.epoch.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        {
            let mut state = self
                .state
                .write()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let message_generation = state.message_generation;
            *state = TmuxDisplayState::default();
            // Keep message revisions monotonic across detach and re-entry so a
            // previously dismissed notification cannot hide a later one.
            state.message_generation = message_generation;
        }
        self.snapshot_cache
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clear();
        self.external_replies
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clear();
        self.written_replies
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clear();
    }
}

pub(crate) struct TmuxAdvance {
    pub(crate) commands: Vec<Vec<u8>>,
    pub(crate) replies: Vec<ReplyTag>,
    pub(crate) entered: bool,
    pub(crate) exited: bool,
    pub(crate) changed: bool,
}

impl TmuxAdvance {
    fn new() -> Self {
        Self {
            commands: Vec::new(),
            replies: Vec::new(),
            entered: false,
            exited: false,
            changed: false,
        }
    }

    fn push(&mut self, query: BootstrapQuery, command: Vec<u8>) {
        self.commands.push(command);
        self.replies.push(ReplyTag::Query(query));
    }

    fn absorb(&mut self, pane: PaneId, display: &Arc<TmuxDisplay>, nested: Self) {
        for (bytes, tag) in nested.commands.into_iter().zip(nested.replies) {
            let (command, reply) = tunnel(pane, display, bytes, tag);
            self.commands.push(command);
            self.replies.push(ReplyTag::External(reply));
        }
    }

    fn discard_commands(&mut self) {
        self.commands.clear();
        self.replies.clear();
    }

    fn sessions(&mut self) {
        self.push(
            BootstrapQuery::Sessions,
            b"list-sessions -F '#{session_id} #{session_name}'\n".to_vec(),
        );
    }

    fn windows(&mut self) {
        self.push(BootstrapQuery::Windows, b"list-windows -F '#{window_id} #{window_index} #{window_active} #{window_flags} #{window_visible_layout} #{window_name}'\n".to_vec());
    }

    fn list_panes(&mut self) {
        self.push(BootstrapQuery::Panes, b"list-panes -s -F '#{pane_id} #{window_id} #{pane_active} #{pane_width} #{pane_height} #{cursor_x} #{cursor_y} #{allow-passthrough}:#{set-clipboard}:#{pane_in_mode}:#{alternate_on}#{bracket_paste_flag}#{cursor_flag}#{insert_flag}#{keypad_cursor_flag}#{keypad_flag}#{mouse_all_flag}#{mouse_button_flag}#{mouse_standard_flag}#{mouse_sgr_flag}#{mouse_utf8_flag}#{origin_flag}'\n".to_vec());
    }

    fn capture(&mut self, pane: PaneId) {
        self.push(
            BootstrapQuery::Capture(pane),
            format!("capture-pane -p -e -t {pane}\n").into_bytes(),
        );
    }

    fn cursors(&mut self) {
        self.push(
            BootstrapQuery::Cursors,
            b"list-panes -s -F '#{pane_id} #{cursor_x} #{cursor_y}'\n".to_vec(),
        );
    }
}

#[derive(Clone, Copy)]
struct PaneInfo {
    window: WindowId,
    width: usize,
    height: usize,
    cursor: (usize, usize),
    modes: Option<TermMode>,
    passthrough: u8,
    clipboard: bool,
    in_mode: bool,
}

struct TmuxPane {
    needs_capture: bool,
    identity: u64,
    stream: Option<Box<ControlStream>>,
    passthrough: u8,
    clipboard: bool,
    mode_view: Option<SharedTmuxPane>,
    mode_pending: bool,
    mode_dirty: bool,
    term: SharedTmuxTerm,
    events: LocalEventReceiver,
    decoder: TerminalOutputDecoder,
    window: Option<WindowId>,
    cursor: (usize, usize),
    shell_integration: TerminalShellIntegration,
    engine: TerminalEngine,
    graphics: Arc<Mutex<TerminalGraphicsState>>,
}

#[derive(Clone, Copy)]
pub(crate) enum BootstrapQuery {
    Ignore,
    Configure,
    Version,
    Sessions,
    Windows,
    Panes,
    Capture(PaneId),
    RefreshMode(PaneId),
    ModeScreen(PaneId),
    ModeCursor(PaneId),
    ScrollPosition(PaneId),
    Cursors,
    PaneMode(PaneId),
    ActiveTarget,
}

struct BootstrapReply {
    query: ReplyTag,
    number: u64,
    lines: Vec<Vec<u8>>,
    bytes: usize,
    overflow: bool,
    // The final guard decides whether a response was an error.
    diagnostic: zeroize::Zeroizing<Vec<u8>>,
    seen: bool,
}

impl BootstrapReply {
    fn push(&mut self, line: &[u8]) {
        const MAX_REPLY_BYTES: usize = 32 * 1024 * 1024;
        const MAX_REPLY_LINES: usize = 65536;
        const PREVIEW_BYTES: usize = 256 * 4;
        if self.overflow || matches!(self.query, ReplyTag::AbortedLine) {
            return;
        }
        if self.diagnostic.len() < PREVIEW_BYTES {
            if self.seen {
                self.diagnostic.push(b'\n');
            }
            let count = line.len().min(PREVIEW_BYTES - self.diagnostic.len());
            self.diagnostic.extend_from_slice(&line[..count]);
        }
        self.seen = true;
        match &self.query {
            ReplyTag::Query(BootstrapQuery::Ignore | BootstrapQuery::Configure)
            | ReplyTag::External(ExternalReply::Ignore | ExternalReply::Action(_))
            | ReplyTag::PendingExternal => return,
            ReplyTag::Query(
                BootstrapQuery::Version
                | BootstrapQuery::PaneMode(_)
                | BootstrapQuery::ActiveTarget,
            ) if !self.lines.is_empty() => return,
            _ => {}
        }
        self.bytes = self.bytes.saturating_add(line.len());
        if self.lines.len() >= MAX_REPLY_LINES || self.bytes > MAX_REPLY_BYTES {
            self.overflow = true;
            self.lines.clear();
            return;
        }
        self.lines.push(line.to_vec());
    }
}

pub(crate) struct TmuxController {
    stream: ControlStream,
    // A session switch invalidates targets but does not replace the outer line reader.
    control_since: Option<u64>,
    display: Arc<TmuxDisplay>,
    listener: LocalEventListener,
    panes: HashMap<PaneId, TmuxPane>,
    cold: HashMap<PaneId, PaneInfo>,
    visible_panes: HashSet<PaneId>,
    children: HashMap<PaneId, Box<TmuxController>>,
    recording: Option<recording::Recorder>,
    mode_capture: bool,
    depth: u8,
    foreground: bool,
    focus: u64,
    retired: Vec<u64>,
    active_session: Option<SessionId>,
    active_window: Option<WindowId>,
    active_pane: Option<PaneId>,
    window_active_panes: HashMap<WindowId, PaneId>,
    window_layouts: HashMap<WindowId, Arc<Layout>>,
    deadlines: BTreeSet<(Instant, PaneId)>,
    sessions_dirty: bool,
    windows_dirty: bool,
    sessions: HashMap<SessionId, String>,
    windows: HashMap<WindowId, TmuxWindowInfo>,
    route_keys_through_client: bool,
    report_client_colors: bool,
    active_reply: Option<BootstrapReply>,
    size: TerminalSize,
    measured: Option<crate::TerminalResize>,
    encoding: TerminalEncoding,
    scrollback_lines: usize,
    graphics_options: GraphicsOptions,
}

impl TmuxController {
    pub(crate) fn owns_control_line(&self, epoch: u64) -> bool {
        self.control_since
            .is_some_and(|since| epoch >= since && epoch <= self.epoch())
    }

    pub(crate) fn epoch(&self) -> u64 {
        self.display.epoch()
    }

    pub(crate) fn at_terminal_boundary(&self) -> bool {
        self.stream.at_terminal_boundary()
    }

    pub(crate) fn active_display_term(&self) -> Option<SharedTmuxTerm> {
        self.display.term()
    }

    pub(crate) fn is_active(&self) -> bool {
        self.display.is_active()
    }

    pub(crate) fn restart_transport(&mut self) {
        self.leave(&mut TmuxAdvance::new());
        self.stream = ControlStream::new();
    }

    pub(crate) fn register_written_reply(&self, reply: ReplyTag) {
        self.display.register_written_reply(reply);
    }

    pub(crate) fn new(
        display: Arc<TmuxDisplay>,
        listener: LocalEventListener,
        size: TerminalSize,
        encoding: TerminalEncoding,
        scrollback_lines: usize,
        graphics_options: GraphicsOptions,
    ) -> Self {
        Self {
            stream: ControlStream::new(),
            control_since: None,
            display,
            listener,
            panes: HashMap::new(),
            children: HashMap::new(),
            cold: HashMap::new(),
            visible_panes: HashSet::new(),
            recording: None,
            mode_capture: false,
            depth: 0,
            foreground: true,
            focus: 0,
            retired: Vec::new(),
            active_session: None,
            active_window: None,
            active_pane: None,
            window_active_panes: HashMap::new(),
            window_layouts: HashMap::new(),
            sessions: HashMap::new(),
            windows: HashMap::new(),
            deadlines: BTreeSet::new(),
            sessions_dirty: false,
            windows_dirty: false,
            route_keys_through_client: false,
            report_client_colors: false,
            active_reply: None,
            size,
            measured: None,
            encoding,
            scrollback_lines,
            graphics_options,
        }
    }

    pub(crate) fn finish_terminal(&mut self, emit: impl FnMut(&[u8])) -> bool {
        self.stream.finish_terminal(emit)
    }

    pub(crate) fn set_recording(&mut self, enabled: bool) {
        if enabled {
            self.recording.get_or_insert_default();
        } else {
            self.recording = None;
        }
    }

    pub(crate) fn initial_frame(&mut self) -> Option<Vec<u8>> {
        if !self.display.is_ready() {
            return None;
        }
        let frame = self.display.snapshot(self.size, None)?;
        Some(self.recording.insert(Default::default()).frame(frame))
    }

    fn record_frame(&mut self, changed: bool, emit: &mut dyn FnMut(TerminalEvent)) {
        if let Some(recorder) = &mut self.recording
            && (changed || !recorder.started())
            && self.display.is_ready()
            && let Some(snapshot) = self.display.snapshot(self.size, None)
        {
            let bytes = recorder.frame(snapshot);
            if !bytes.is_empty() {
                emit(TerminalEvent::TmuxFrame(bytes));
            }
        }
    }

    pub(crate) fn sync_deadline(&self) -> Option<Instant> {
        self.deadlines
            .first()
            .map(|&(at, _)| at)
            .into_iter()
            .chain(
                self.children
                    .values()
                    .filter_map(|child| child.sync_deadline()),
            )
            .min()
    }

    fn update_deadline(&mut self, pane: PaneId, before: Option<Instant>, after: Option<Instant>) {
        if before == after {
            return;
        }
        if let Some(at) = before {
            self.deadlines.remove(&(at, pane));
        }
        if let Some(at) = after {
            self.deadlines.insert((at, pane));
        }
    }

    pub(crate) fn flush_synchronized(
        &mut self,
        eof: bool,
        record_output: impl Into<crate::OutputCapture>,
        mut emit: impl FnMut(TerminalEvent),
    ) -> TmuxAdvance {
        let record_output = record_output.into();
        let mut outcome = TmuxAdvance::new();
        let now = Instant::now();
        let due: Vec<_> = self
            .deadlines
            .iter()
            .take_while(|(at, _)| eof || *at <= now)
            .map(|&(_, id)| id)
            .collect();
        for pane in due {
            self.feed_pane(
                pane,
                Input::flush(eof),
                record_output,
                &mut emit,
                &mut outcome,
            );
            outcome.changed |= self.visible(pane);
        }
        for (&pane, child) in &mut self.children {
            if child.sync_deadline().is_some_and(|at| eof || at <= now) {
                let nested = child.flush_synchronized(
                    eof,
                    record_output,
                    &mut emit as &mut dyn FnMut(TerminalEvent),
                );
                outcome.changed |= nested.changed && self.visible_panes.contains(&pane);
                outcome.absorb(pane, &child.display, nested);
            }
        }
        self.record_frame(outcome.changed, &mut emit);
        outcome
    }

    fn focus_id(&self) -> u64 {
        let Some(pane) = self.display.pane() else {
            return 0;
        };
        if let Some(child) = self.children.get(&pane)
            && !self.in_mode(pane)
        {
            return child.focus_id();
        }
        self.panes.get(&pane).map_or(0, |p| p.identity)
    }

    fn publish_focus(&mut self, emit: &mut dyn FnMut(TerminalEvent)) {
        let focus = self.focus_id();
        if focus != self.focus {
            self.focus = focus;
            emit(TerminalEvent::TmuxFocus(focus));
        }
        for id in self.retired.drain(..) {
            emit(TerminalEvent::TmuxRetired(id));
        }
    }

    fn retire_all(&mut self) {
        self.retired.extend(self.panes.values().map(|p| p.identity));
        for child in self.children.values_mut() {
            child.retire_all();
            self.retired.append(&mut child.retired);
        }
        self.panes.clear();
        self.children.clear();
    }

    pub(crate) fn advance(
        &mut self,
        bytes: &[u8],
        mut terminal_output: impl FnMut(&[u8]),
        record_output: impl Into<crate::OutputCapture>,
        mut emit: impl FnMut(TerminalEvent),
    ) -> Result<TmuxAdvance, ControlStreamError> {
        let record_output = record_output.into();
        let mut outcome = TmuxAdvance::new();
        let mut stream = std::mem::take(&mut self.stream);
        stream.set_utf8_wire(self.encoding.is_utf8());
        let result = stream.advance(bytes, |event| match event {
            StreamEvent::TerminalOutput(bytes) => terminal_output(bytes.as_ref()),
            StreamEvent::ControlModeEntered => self.enter(&mut outcome),
            StreamEvent::Control(event) => {
                self.handle_control_event(event, record_output, &mut emit, &mut outcome)
            }
            StreamEvent::ControlModeExited => {
                self.record_frame(outcome.changed, &mut emit);
                if let Some(recorder) = &mut self.recording
                    && recorder.started()
                {
                    emit(TerminalEvent::TmuxFrame(
                        b"\x1b[0m\x1b[?7h\x1b[?25h\x1b[0 q\x1b[?1049l".to_vec(),
                    ));
                    *recorder = Default::default();
                }
                self.leave(&mut outcome);
                self.publish_focus(&mut emit);
            }
            _ => {}
        });
        self.stream = stream;
        if let Err(error) = result {
            if self.stream.recovering() {
                self.leave(&mut outcome);
                // Suppress input while the transport requests a detach.
                self.display.enter();
                self.publish_focus(&mut emit);
                return Err(error);
            }
            // The same read already contained the exit. Never send a detach
            // newline to the shell that resumed after the rejected record.
            tracing::warn!(%error, "tmux control stream ended after a rejected record");
        }
        self.publish_metadata();
        if outcome.changed || !self.retired.is_empty() {
            self.publish_focus(&mut emit);
        }
        self.record_frame(outcome.changed, &mut emit);
        Ok(outcome)
    }

    pub(crate) fn set_graphics_limits(&mut self, limits: crate::GraphicsLimits) -> bool {
        self.graphics_options.set_limits(limits);
        let mut changed = false;
        for child in self.children.values_mut() {
            changed |= child.set_graphics_limits(limits);
        }
        for pane in self.panes.values_mut() {
            let mut graphics = pane.graphics.lock().unwrap_or_else(|p| p.into_inner());
            changed |= pane
                .engine
                .set_graphics_limits(limits, GraphicsTarget::Direct(&mut graphics));
        }
        if changed {
            self.display
                .snapshot_cache
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .clear();
        }
        changed
    }

    pub(crate) fn set_encoding(&mut self, encoding: TerminalEncoding) {
        if self.encoding == encoding {
            return;
        }
        self.encoding = encoding;
        for child in self.children.values_mut() {
            child.set_encoding(encoding);
        }
        for pane in self.panes.values_mut() {
            pane.engine.set_utf8_wire(encoding.is_utf8());
            pane.decoder.set_encoding(encoding);
            pane.decoder.reset();
        }
    }

    pub(crate) fn resize(
        &mut self,
        size: TerminalSize,
        measured: Option<crate::TerminalResize>,
    ) -> TmuxAdvance {
        self.size = size;
        self.measured = measured;
        let mut outcome = TmuxAdvance::new();
        // A DPI change need not produce a tmux layout notification. Reply to
        // each pane's own PTY, never through the currently focused pane.
        let panes: Vec<_> = self.panes.keys().copied().collect();
        for id in panes {
            if let Some(pane) = self.panes.get_mut(&id) {
                let mut term = pane.term.lock();
                let (cols, rows) = (term.columns(), term.screen_lines());
                term.resize_with_area(
                    TerminalSize { cols, rows, ..size },
                    measured.and_then(|r| r.area_for(cols, rows)),
                );
                if let Some(changes) = pane.engine.grid_changes() {
                    pane.graphics
                        .lock()
                        .unwrap_or_else(|p| p.into_inner())
                        .handle_event(changes);
                }
            }
            self.drain_pane_events(id, self.active_pane == Some(id), &mut outcome);
            if let Some(child) = self.children.get_mut(&id) {
                let child_size = TerminalSize {
                    cols: child.size.cols,
                    rows: child.size.rows,
                    ..size
                };
                let nested = child.resize(child_size, measured);
                outcome.absorb(id, &child.display, nested);
            }
        }
        outcome
    }

    fn enter(&mut self, outcome: &mut TmuxAdvance) {
        self.retire_all();
        self.cold.clear();
        self.visible_panes.clear();
        self.active_session = None;
        self.active_window = None;
        self.active_pane = None;
        self.window_active_panes.clear();
        self.window_layouts.clear();
        self.sessions.clear();
        self.windows.clear();
        self.deadlines.clear();
        self.sessions_dirty = true;
        self.windows_dirty = true;
        self.route_keys_through_client = false;
        self.report_client_colors = false;
        self.mode_capture = false;
        self.display.set_client_color_reporting(false);
        self.display.enter();
        self.control_since = Some(self.epoch());
        outcome.discard_commands();
        self.active_reply = None;
        outcome.push(
            BootstrapQuery::Configure,
            format!("refresh-client -C {},{}\n", self.size.cols, self.size.rows).into_bytes(),
        );
        outcome.push(
            BootstrapQuery::Version,
            b"display-message -p '#{version}'\n".to_vec(),
        );
        outcome.sessions();
        outcome.windows();
        outcome.list_panes();
        outcome.entered = true;
        outcome.changed = true;
    }

    fn leave(&mut self, outcome: &mut TmuxAdvance) {
        self.control_since = None;
        self.display.leave();
        outcome.discard_commands();
        outcome.entered = false;
        self.active_reply = None;
        self.retire_all();
        self.cold.clear();
        self.visible_panes.clear();
        self.active_session = None;
        self.active_window = None;
        self.active_pane = None;
        self.window_active_panes.clear();
        self.window_layouts.clear();
        self.sessions.clear();
        self.windows.clear();
        self.deadlines.clear();
        self.route_keys_through_client = false;
        self.report_client_colors = false;
        self.display.set_client_color_reporting(false);
        outcome.exited = true;
        outcome.changed = true;
    }

    fn handle_control_event(
        &mut self,
        event: ControlEvent<'_>,
        record_output: crate::OutputCapture,
        emit: &mut dyn FnMut(TerminalEvent),
        outcome: &mut TmuxAdvance,
    ) {
        match event {
            ControlEvent::Begin(guard) => self.begin_reply(guard),
            ControlEvent::CommandOutput(line) => {
                if let Some(reply) = self.active_reply.as_mut() {
                    reply.push(line);
                }
            }
            ControlEvent::End(guard) => self.finish_reply(guard, true, outcome),
            ControlEvent::Error(guard) => self.finish_reply(guard, false, outcome),
            ControlEvent::Notification(notification) => {
                self.handle_notification(notification, record_output, emit, outcome)
            }
            ControlEvent::Text(_) => {}
            _ => {}
        }
    }

    fn begin_reply(&mut self, guard: CommandGuard) {
        if !guard.is_control_command() {
            return;
        }
        if self.active_reply.is_none() {
            let query = self
                .display
                .take_written_reply()
                .unwrap_or(ReplyTag::Query(BootstrapQuery::Ignore));
            self.active_reply = Some(BootstrapReply {
                query,
                number: guard.number,
                lines: Vec::new(),
                bytes: 0,
                overflow: false,
                diagnostic: Default::default(),
                seen: false,
            });
        }
    }

    fn finish_reply(&mut self, guard: CommandGuard, succeeded: bool, outcome: &mut TmuxAdvance) {
        let Some(reply) = self.active_reply.take() else {
            return;
        };
        if reply.number != guard.number {
            self.active_reply = Some(reply);
            return;
        }
        // Consume the outer parse error without exposing a partial command in diagnostics.
        if matches!(reply.query, ReplyTag::AbortedLine) {
            return;
        }
        let succeeded = succeeded && !reply.overflow;
        if reply.overflow {
            self.display
                .set_error(Some(std::io::ErrorKind::FileTooLarge.to_string()));
        } else if !succeeded {
            self.display.set_error(Some(
                String::from_utf8_lossy(&reply.diagnostic)
                    .chars()
                    .take(256)
                    .collect(),
            ));
        }

        let query = match reply.query {
            ReplyTag::External(ExternalReply::Action(audit)) => {
                audit.finish(
                    if succeeded {
                        oxideterm_audit::AuditOutcome::Succeeded
                    } else {
                        oxideterm_audit::AuditOutcome::Failed
                    },
                    oxideterm_audit::AuditEvidence::Protocol,
                    None,
                    None,
                );
                BootstrapQuery::Ignore
            }
            ReplyTag::External(ExternalReply::InitialCapture(pane)) => {
                BootstrapQuery::Capture(pane)
            }
            ReplyTag::External(ExternalReply::Capture(pane)) => BootstrapQuery::RefreshMode(pane),
            ReplyTag::External(
                ExternalReply::Ignore | ExternalReply::Epoch(_) | ExternalReply::Tunnel(..),
            ) => BootstrapQuery::Ignore,
            ReplyTag::Query(query) => query,
            ReplyTag::PendingExternal | ReplyTag::AbortedLine => BootstrapQuery::Ignore,
        };
        match query {
            BootstrapQuery::Ignore => {
                if succeeded {
                    self.display.set_error(None);
                }
            }
            BootstrapQuery::Configure => {}
            BootstrapQuery::Version => {
                let version = reply.lines.first().map(Vec::as_slice).unwrap_or_default();
                self.mode_capture = tmux_version_at_least(version, 3, 6);
                self.display.server_theme.store(
                    tmux_version_at_least(version, 3, 6),
                    std::sync::atomic::Ordering::Relaxed,
                );
                self.route_keys_through_client = tmux_version_at_least(version, 3, 4);
                self.report_client_colors = tmux_version_at_least(version, 3, 5);
                self.display
                    .set_client_color_reporting(self.report_client_colors);
                self.display.set_key_routing(self.route_keys_through_client);
            }
            BootstrapQuery::Sessions => {
                if succeeded {
                    self.sessions.clear();
                    self.sessions_dirty = true;
                    for line in &reply.lines {
                        self.apply_session_record(line);
                    }
                }
            }
            BootstrapQuery::Windows => {
                if succeeded {
                    self.windows.clear();
                    self.windows_dirty = true;
                    for line in &reply.lines {
                        self.apply_window_record(line);
                    }
                }
            }
            BootstrapQuery::Panes => {
                if succeeded {
                    for line in &reply.lines {
                        self.apply_pane_record(line);
                    }
                }
                self.load_visible(outcome);
                outcome.cursors();
                outcome.push(
                    BootstrapQuery::ActiveTarget,
                    b"display-message -p '#{session_id} #{window_id} #{pane_id}'\n".to_vec(),
                );
            }
            BootstrapQuery::Capture(pane) => {
                if succeeded {
                    self.apply_capture(pane, &reply.lines);
                    outcome.changed |= self.visible(pane);
                    if self.in_mode(pane) {
                        self.request_mode_capture(pane, outcome);
                    }
                }
            }
            BootstrapQuery::RefreshMode(pane) => {
                if succeeded {
                    self.request_mode_capture(pane, outcome);
                }
            }
            BootstrapQuery::ModeScreen(pane) => {
                if let Some(state) = self.panes.get_mut(&pane) {
                    state.mode_pending = false;
                    let repeat = std::mem::take(&mut state.mode_dirty);
                    if succeeded && self.in_mode(pane) {
                        self.apply_mode_capture(pane, &reply.lines);
                        outcome.changed |= self.visible(pane);
                    }
                    if repeat {
                        self.request_mode_capture(pane, outcome);
                    }
                }
            }
            BootstrapQuery::ScrollPosition(pane) => {
                if let Some(state) = self.panes.get_mut(&pane) {
                    if succeeded
                        && let Some(scroll) = reply.lines.first().and_then(|line| parse_usize(line))
                    {
                        let height = state.term.lock().screen_lines();
                        let end =
                            height.saturating_sub(1) as i64 - scroll.min(i64::MAX as usize) as i64;
                        outcome.push(
                            BootstrapQuery::ModeScreen(pane),
                            format!("capture-pane -p -e -S -{scroll} -E {end} -t {pane}\n")
                                .into_bytes(),
                        );
                        outcome.push(BootstrapQuery::ModeCursor(pane),format!("display-message -p -t {pane} '#{{copy_cursor_x}} #{{copy_cursor_y}}'\n").into_bytes());
                    } else {
                        state.mode_pending = false;
                    }
                }
            }
            BootstrapQuery::ModeCursor(pane) => {
                if let Some(view) = self.panes.get(&pane).and_then(|p| p.mode_view.as_ref())
                    && let Some(line) = reply.lines.first()
                {
                    let (x, y) = split_wire_field(line);
                    if let (Some(x), Some(y)) = (parse_usize(x), parse_usize(y)) {
                        view.term.lock().position_capture_cursor(x, y);
                        outcome.changed |= self.visible(pane);
                    }
                }
            }
            BootstrapQuery::Cursors => {
                if succeeded {
                    for line in &reply.lines {
                        self.apply_cursor_record(line);
                    }
                }
            }
            BootstrapQuery::PaneMode(pane) => {
                if succeeded && self.panes.contains_key(&pane) {
                    let in_mode = reply.lines.first().is_some_and(|line| line == b"1");
                    let mut state = self
                        .display
                        .state
                        .write()
                        .unwrap_or_else(|p| p.into_inner());
                    if state.pane_modes.insert(pane, in_mode) != Some(in_mode) {
                        state.ui.take();
                    }
                    drop(state);
                    if in_mode {
                        self.request_mode_capture(pane, outcome);
                    } else if let Some(live) = self.panes.get_mut(&pane) {
                        live.mode_view = None;
                        live.mode_dirty = false;
                        self.display.update_pane(
                            pane,
                            Some(live.identity),
                            live.term.clone(),
                            live.graphics.clone(),
                        );
                        outcome.cursors();
                    }
                    outcome.changed |= self.visible(pane);
                }
            }
            BootstrapQuery::ActiveTarget => {
                if succeeded && let Some(line) = reply.lines.first() {
                    self.apply_active_record(line);
                }
                if self.active_pane.is_none() {
                    self.active_pane = self.panes.keys().copied().min_by_key(|pane| pane.0);
                }
                self.refresh_display(outcome);
                if succeeded {
                    self.display.set_error(None);
                }
                // Pause mode is enabled only after bootstrap so its command
                // response cannot be mistaken for one of the startup queries.
                outcome.push(
                    BootstrapQuery::Ignore,
                    format!("refresh-client -f pause-after={CONTROL_PAUSE_AFTER_SECONDS} -B 'oxide-policy:%*:#{{allow-passthrough}}:#{{set-clipboard}}'\n")
                        .into_bytes(),
                );
            }
        }
        outcome.changed = true;
    }

    fn handle_notification(
        &mut self,
        notification: Notification<'_>,
        record_output: crate::OutputCapture,
        emit: &mut dyn FnMut(TerminalEvent),
        outcome: &mut TmuxAdvance,
    ) {
        match notification {
            Notification::Output { pane, bytes }
            | Notification::ExtendedOutput { pane, bytes, .. } => {
                if !self.panes.contains_key(&pane)
                    && let Some(info) = self.cold.remove(&pane)
                {
                    // Preserve live background output without fetching its initial screen yet.
                    self.install_info(pane, info);
                    self.panes.get_mut(&pane).unwrap().needs_capture = true;
                }
                self.feed_stream(pane, &bytes, record_output, emit, outcome);
            }
            Notification::Pause(pane) => {
                // Capture before resuming: tmux drops the paused pane's output.
                outcome.capture(pane);
                outcome.push(
                    BootstrapQuery::Ignore,
                    format!("refresh-client -A {pane}:continue\n").into_bytes(),
                );
                outcome.cursors();
            }
            Notification::PaneModeChanged(pane) => {
                outcome.push(
                    BootstrapQuery::PaneMode(pane),
                    format!("display-message -p -t {pane} '#{{pane_in_mode}}'\n").into_bytes(),
                );
            }
            Notification::LayoutChanged {
                window,
                layout,
                visible_layout,
                flags,
            } => {
                // Zoom hides panes but never retires their emulators or history.
                if let Ok(full) = Layout::parse(layout) {
                    let visible = visible_layout
                        .filter(|&bytes| bytes != layout)
                        .and_then(|bytes| Layout::parse(bytes).ok());
                    let preferred = self.window_active_panes.get(&window).copied();
                    let mut first = None;
                    let mut found = false;
                    let mut members = HashMap::new();
                    for (id, cell) in full.panes() {
                        if visible.is_none() {
                            first.get_or_insert(id);
                            found |= Some(id) == preferred;
                        }
                        members.insert(id, cell);
                    }
                    let shown = if let Some(visible) = visible {
                        for (id, cell) in visible.panes() {
                            if let Some(geometry) = members.get_mut(&id) {
                                *geometry = cell;
                                first.get_or_insert(id);
                                found |= Some(id) == preferred;
                            }
                        }
                        visible
                    } else {
                        full
                    };
                    self.retire_panes(window, |id| !members.contains_key(id));
                    for (id, cell) in members {
                        let (width, height) = (usize::from(cell.width), usize::from(cell.height));
                        if let Some(info) = self.cold.get_mut(&id) {
                            info.width = width;
                            info.height = height;
                        }
                        if self.panes.contains_key(&id) {
                            self.ensure_pane(id, width, height).window = Some(window);
                            if let Some(child) = self.children.get_mut(&id) {
                                child.size.cols = width;
                                child.size.rows = height;
                                if let Some(command) = child.display.resize_command(width, height) {
                                    outcome.commands.push(self.display.child_command(
                                        id,
                                        &child.display,
                                        command,
                                    ));
                                    outcome.replies.push(ReplyTag::External(
                                        self.display
                                            .take_external_reply()
                                            .unwrap_or(ExternalReply::Ignore),
                                    ));
                                }
                            }
                        } else {
                            self.cold.entry(id).or_insert(PaneInfo {
                                window,
                                width,
                                height,
                                cursor: (0, 0),
                                passthrough: 0,
                                clipboard: false,
                                in_mode: false,
                                modes: None,
                            });
                        }
                    }
                    if !found && let Some(id) = first {
                        self.window_active_panes.insert(window, id);
                    }
                    self.window_layouts.insert(window, Arc::new(shown));
                }
                let current_window = flags.is_some_and(|flags| flags.contains(&b'*'))
                    || self.active_window == Some(window);
                if let Some(window_state) = self.windows.get_mut(&window)
                    && let Some(flags) = flags
                    && window_state.flags.as_bytes() != flags
                {
                    window_state.flags = String::from_utf8_lossy(flags).into_owned();
                    self.windows_dirty = true;
                }
                if current_window {
                    self.windows_dirty |= self.active_window != Some(window);
                    self.active_window = Some(window);
                    self.active_pane = self.window_active_panes.get(&window).copied();
                    self.refresh_display(outcome);
                }
                outcome.changed = true;
            }
            Notification::WindowPaneChanged { window, pane } => {
                self.window_active_panes.insert(window, pane);
                if self.active_window == Some(window) {
                    self.active_pane = Some(pane);
                    self.refresh_display(outcome);
                }
                outcome.changed = true;
            }
            Notification::SessionWindowChanged { session, window } => {
                if self.active_session.is_none() || self.active_session == Some(session) {
                    self.sessions_dirty |= self.active_session != Some(session);
                    self.windows_dirty |= self.active_window != Some(window);
                    self.active_session = Some(session);
                    self.active_window = Some(window);
                    self.active_pane = self.window_active_panes.get(&window).copied();
                    self.refresh_display(outcome);
                }
                outcome.changed = true;
            }
            Notification::SessionChanged { session, name } => {
                let session_changed = self.active_session != Some(session);
                self.sessions_dirty = true;
                self.active_session = Some(session);
                self.sessions
                    .insert(session, String::from_utf8_lossy(name).into_owned());
                if session_changed && self.display.is_ready() {
                    self.begin_session_sync(outcome);
                }
                outcome.changed = true;
            }
            Notification::SessionRenamed { session, name } => {
                self.sessions_dirty = true;
                self.sessions
                    .insert(session, String::from_utf8_lossy(name).into_owned());
                outcome.changed = true;
            }
            Notification::SessionsChanged => {
                outcome.sessions();
            }
            Notification::WindowAdded(window) => {
                self.windows_dirty = true;
                self.windows
                    .entry(window)
                    .or_insert_with(|| TmuxWindowInfo {
                        id: window.0,
                        index: window.0,
                        name: window.to_string(),
                        active: false,
                        flags: String::new(),
                    });
                outcome.windows();
                outcome.changed = true;
            }
            Notification::WindowRenamed { window, name } => {
                if let Some(window) = self.windows.get_mut(&window) {
                    self.windows_dirty = true;
                    window.name = String::from_utf8_lossy(name).into_owned();
                }
                outcome.changed = true;
            }
            Notification::WindowClosed(window) => {
                self.window_active_panes.remove(&window);
                self.window_layouts.remove(&window);
                self.windows.remove(&window);
                self.windows_dirty = true;
                self.retire_panes(window, |_| true);
                if self.active_window == Some(window) {
                    self.active_window = None;
                    self.active_pane = None;
                }
                self.refresh_display(outcome);
                outcome.changed = true;
            }
            Notification::SubscriptionChanged {
                name: b"oxide-policy",
                session,
                pane: Some(pane),
                value,
                ..
            } if self.active_session == Some(session) => {
                let mut fields = value.split(|b| *b == b':');
                let (passthrough, clipboard) = pane_policy(&mut fields);
                if let Some(state) = self.panes.get_mut(&pane) {
                    state.passthrough = passthrough;
                    state.clipboard = clipboard;
                }
                if let Some(info) = self.cold.get_mut(&pane) {
                    info.passthrough = passthrough;
                    info.clipboard = clipboard;
                }
            }
            Notification::ConfigError { message } => {
                self.display
                    .set_error(Some(String::from_utf8_lossy(message).into_owned()));
                outcome.changed = true;
            }
            Notification::Message { message } => {
                self.display
                    .set_message(String::from_utf8_lossy(message).into_owned());
                outcome.changed = true;
            }
            Notification::Exit { reason } => {
                self.display
                    .set_error(reason.map(|reason| String::from_utf8_lossy(reason).into_owned()));
            }
            _ => {}
        }
    }

    fn feed_stream(
        &mut self,
        pane: PaneId,
        bytes: &[u8],
        capture: crate::OutputCapture,
        emit: &mut dyn FnMut(TerminalEvent),
        outcome: &mut TmuxAdvance,
    ) {
        let visible = self.visible(pane);
        let active = self.foreground && self.display.pane() == Some(pane);
        let utf8_wire = self.encoding.is_utf8();
        let state = self.ensure_pane_preserving_layout(pane);
        let shown = visible && state.mode_view.is_none();
        let allow = state.passthrough == 2 || (state.passthrough == 1 && visible);
        let mut rejected_depth = false;
        let mut child_changed = false;
        let Some(mut stream) = state.stream.take().or_else(|| {
            (memchr::memchr(0x1b, bytes).is_some() || (utf8_wire && !bytes.is_ascii()))
                .then(|| Box::new(ControlStream::pane()))
        }) else {
            self.feed_pane(pane, Input::Bytes(bytes), capture, emit, outcome);
            outcome.changed |= shown;
            return;
        };
        let mut nested = TmuxAdvance::new();
        stream.set_utf8_wire(utf8_wire);
        let result = stream.advance(bytes, |event| match event {
            StreamEvent::TerminalOutput(data) => {
                outcome.changed |= shown;
                self.feed_pane(pane, Input::Bytes(&data), capture, emit, outcome)
            }
            StreamEvent::Passthrough(data) if allow => {
                outcome.changed |= shown;
                self.dispatch_pane(pane, Input::Bytes(data), capture, emit, outcome, true);
            }
            StreamEvent::ControlModeEntered if self.depth < 4 => {
                child_changed = true;
                let term = self.panes[&pane].term.lock();
                let size = TerminalSize {
                    cols: term.columns(),
                    rows: term.screen_lines(),
                    ..self.size
                };
                drop(term);
                let display = Arc::new(TmuxDisplay::default());
                display.set_palette(self.display.palette());
                display.set_unicode_width_policy(self.display.unicode_width_policy());
                display.set_legacy_keys(
                    *self
                        .display
                        .legacy_keys
                        .read()
                        .unwrap_or_else(|p| p.into_inner()),
                );
                let mut child = Box::new(Self::new(
                    display.clone(),
                    self.listener.clone(),
                    size,
                    self.encoding,
                    self.scrollback_lines,
                    self.graphics_options.clone(),
                ));
                child.depth = self.depth + 1;
                child.enter(&mut nested);
                self.children.insert(pane, child);
                self.display
                    .state
                    .write()
                    .unwrap_or_else(|p| p.into_inner())
                    .children
                    .insert(pane, display);
            }
            StreamEvent::ControlModeEntered => rejected_depth = true,
            StreamEvent::Control(event) => {
                if let Some(child) = self.children.get_mut(&pane) {
                    child.foreground = active && shown;
                    child.handle_control_event(event, capture, emit, &mut nested);
                }
            }
            StreamEvent::ControlModeExited => {
                child_changed = true;
                if let Some(mut child) = self.children.remove(&pane) {
                    child.leave(&mut nested);
                    self.retired.append(&mut child.retired);
                }
                self.display
                    .state
                    .write()
                    .unwrap_or_else(|p| p.into_inner())
                    .children
                    .remove(&pane);
            }
            _ => {}
        });
        outcome.changed |= shown && (child_changed || nested.changed);
        if child_changed {
            // A composed child and the restored parent cannot reuse one another's rows.
            let mut cache = self
                .display
                .snapshot_cache
                .lock()
                .unwrap_or_else(|p| p.into_inner());
            cache.panes.remove(&pane);
            cache.viewport = None;
        }
        if result.is_err() || rejected_depth {
            outcome.push(BootstrapQuery::Ignore, encoded_command(pane, b"\n", false));
        }
        if let Some(child) = self.children.get_mut(&pane) {
            child.publish_metadata();
            self.retired.append(&mut child.retired);
            outcome.absorb(pane, &child.display, nested);
        }
        if let Some(state) = self.panes.get_mut(&pane) {
            state.stream = Some(stream);
        }
    }

    fn visible(&self, pane: PaneId) -> bool {
        self.visible_panes.contains(&pane)
    }

    fn install_info(&mut self, pane: PaneId, info: PaneInfo) {
        let fresh = !self.panes.contains_key(&pane);
        let state = self.ensure_pane(pane, info.width, info.height);
        if fresh && let Some(modes) = info.modes {
            state.term.lock().restore_viewport_modes(
                CAPTURE_MODES
                    .iter()
                    .copied()
                    .fold(TermMode::empty(), |a, b| a | b),
                modes,
            );
        }
        state.window = Some(info.window);
        state.cursor = info.cursor;
        state.passthrough = info.passthrough;
        state.clipboard = info.clipboard;
        if info.in_mode {
            self.display
                .state
                .write()
                .unwrap_or_else(|p| p.into_inner())
                .pane_modes
                .insert(pane, true);
        }
    }

    fn load_visible(&mut self, outcome: &mut TmuxAdvance) {
        self.visible_panes.clear();
        if let Some(layout) = self.active_window.and_then(|w| self.window_layouts.get(&w)) {
            for (id, _) in layout.panes() {
                self.visible_panes.insert(id);
                if let Some(state) = self.panes.get_mut(&id)
                    && std::mem::take(&mut state.needs_capture)
                {
                    outcome.capture(id);
                }
            }
        }
        if self.cold.is_empty() {
            return;
        }
        let pending: Vec<_> = self
            .visible_panes
            .iter()
            .filter_map(|id| self.cold.remove(id).map(|info| (*id, info)))
            .collect();
        for (pane, info) in pending {
            if !self.panes.contains_key(&pane) {
                self.install_info(pane, info);
            }
            outcome.capture(pane);
        }
    }

    fn feed_pane(
        &mut self,
        pane: PaneId,
        input: Input<'_>,
        capture: impl Into<crate::OutputCapture>,
        emit: &mut dyn FnMut(TerminalEvent),
        outcome: &mut TmuxAdvance,
    ) {
        self.dispatch_pane(pane, input, capture, emit, outcome, false)
    }

    fn dispatch_pane(
        &mut self,
        pane: PaneId,
        input: Input<'_>,
        record_output: impl Into<crate::OutputCapture>,
        emit: &mut dyn FnMut(TerminalEvent),
        outcome: &mut TmuxAdvance,
        passthrough: bool,
    ) {
        let record_output = record_output.into();
        let active = self.foreground && self.display.pane() == Some(pane);
        let configured_size = self.size;
        let display = &self.display;
        let listener = &self.listener;
        let report_client_colors = self.report_client_colors;
        let (graphics_commands, before, after) = {
            let Some(pane_state) = self.panes.get_mut(&pane) else {
                return;
            };
            let before = pane_state.engine.sync_deadline();
            let term = pane_state.term.lock();
            let pane_size = TerminalSize {
                cols: term.columns(),
                rows: term.screen_lines(),
                ..configured_size
            };
            let mut initial = Some(term);
            let mut updates = Vec::new();
            let decoder = &mut pane_state.decoder;
            let shell_integration = &mut pane_state.shell_integration;
            let mut graphics_commands = Vec::new();
            let _guard = pane_state.engine.dispatch_locked(
                || initial.take().unwrap_or_else(|| pane_state.term.lock()),
                pane_size,
                input,
                GraphicsTarget::Deferred(&mut updates),
                |segment| match segment {
                    Dispatch::Text {
                        parser,
                        term,
                        bytes: terminal_bytes,
                        proof,
                    } => {
                        let decoded = decoder.decode_to_utf8_bytes(terminal_bytes);
                        let input =
                            oxideterm_terminal_engine::ShellInput::new(&decoded, None, proof);
                        let recordable = shell_integration.advance_display(
                            parser,
                            term,
                            input,
                            active && record_output.raw,
                            None,
                            active && record_output.printable,
                            &mut crate::output::Delivery::new(None, &mut |event| {
                                route_shell(pane_state.identity, active, event, emit)
                            }),
                        );
                        decoder.recycle(decoded);
                        if !recordable.is_empty() {
                            emit(TerminalEvent::Output(recordable));
                        }
                    }
                    Dispatch::Flush { parser, term } => {
                        shell_integration.advance_display(
                            parser,
                            term,
                            oxideterm_terminal_engine::ShellInput::sync_flush(),
                            false,
                            None,
                            active && record_output.printable,
                            &mut crate::output::Delivery::new(None, &mut |event| {
                                route_shell(pane_state.identity, active, event, emit)
                            }),
                        );
                    }
                    Dispatch::Reply(response) => {
                        // Drain earlier text replies before the next graphics response.
                        Self::collect_events(
                            &pane_state.events,
                            &pane_state.term,
                            display,
                            listener,
                            pane,
                            active,
                            report_client_colors,
                            pane_size,
                            passthrough,
                            pane_state.clipboard,
                            &mut graphics_commands,
                            emit,
                        );
                        graphics_commands.extend(pane_reply_commands(pane, &response));
                    }
                },
            );
            if !updates.is_empty() {
                pane_state
                    .graphics
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .handle_event(oxideterm_terminal_graphics::TerminalGraphicsEvent::Batch(
                        updates,
                    ));
            }
            if !pane_state.events.is_empty() {
                Self::collect_events(
                    &pane_state.events,
                    &pane_state.term,
                    display,
                    listener,
                    pane,
                    active,
                    report_client_colors,
                    pane_size,
                    passthrough,
                    pane_state.clipboard,
                    &mut graphics_commands,
                    emit,
                );
            }
            (graphics_commands, before, pane_state.engine.sync_deadline())
        };
        self.update_deadline(pane, before, after);
        for command in graphics_commands {
            outcome.push(BootstrapQuery::Ignore, command);
        }
    }

    fn drain_pane_events(&mut self, pane: PaneId, active: bool, outcome: &mut TmuxAdvance) {
        let Some(state) = self.panes.get(&pane) else {
            return;
        };
        let mut commands = Vec::new();
        Self::collect_events(
            &state.events,
            &state.term,
            &self.display,
            &self.listener,
            pane,
            active,
            self.report_client_colors,
            self.size,
            false,
            false,
            &mut commands,
            &mut |_| {},
        );
        for command in commands {
            outcome.push(BootstrapQuery::Ignore, command);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn collect_events(
        events: &LocalEventReceiver,
        term: &SharedTmuxTerm,
        display: &TmuxDisplay,
        listener: &LocalEventListener,
        pane: PaneId,
        active: bool,
        report_client_colors: bool,
        size: TerminalSize,
        passthrough: bool,
        clipboard: bool,
        pane_inputs: &mut Vec<Vec<u8>>,
        emit: &mut dyn FnMut(TerminalEvent),
    ) {
        while let Ok(event) = events.try_recv() {
            match event {
                // Control clients see the same bytes as tmux's input parser. Only
                // explicitly passed-through requests bypass its built-in answers.
                AlacEvent::PtyWriteC1(bytes) if passthrough || !server_reply(&bytes) => {
                    pane_inputs.extend(pane_reply_commands(pane, &bytes))
                }
                AlacEvent::PtyWrite(text) if passthrough || !server_reply(text.as_bytes()) => {
                    pane_inputs.extend(pane_reply_commands(pane, text.as_bytes()));
                }
                AlacEvent::ColorSchemeRequest
                    if passthrough
                        || !display
                            .server_theme
                            .load(std::sync::atomic::Ordering::Relaxed) =>
                {
                    pane_inputs.extend(pane_reply_commands(
                        pane,
                        display.palette().color_scheme_report().as_bytes(),
                    ));
                }
                AlacEvent::ColorBatch(batch) => {
                    let response = display.palette().color_batch_reply(&batch);
                    pane_inputs.extend(pane_reply_commands(pane, response.as_bytes()));
                }
                AlacEvent::ColorRequest(index, formatter) => {
                    let response = formatter(display.palette().base_color(index));
                    if passthrough || !report_client_colors || !matches!(index, 256 | 257) {
                        pane_inputs.extend(pane_reply_commands(pane, response.as_bytes()));
                    } else if report_client_colors
                        && let Some(report) = tmux_client_report_command(pane, &response)
                    {
                        pane_inputs.push(report);
                    }
                }
                AlacEvent::TextAreaSizeRequest(formatter) if passthrough => {
                    pane_inputs.extend(pane_reply_commands(
                        pane,
                        formatter(crate::window_size(size)).as_bytes(),
                    ));
                }
                AlacEvent::ColorSchemeRequest
                | AlacEvent::PtyWriteC1(_)
                | AlacEvent::PtyWrite(_)
                | AlacEvent::TextAreaSizeRequest(_) => {}
                AlacEvent::MimeClipboard(request) => {
                    // A clipboard response must never follow focus into another pane.
                    let kind =
                        if matches!(&request.action, crate::mime_clipboard::Action::Read { .. }) {
                            "read"
                        } else {
                            "write"
                        };
                    pane_inputs.extend(pane_reply_commands(
                        pane,
                        crate::mime_clipboard::packet(kind, &request.id, "EPERM").as_bytes(),
                    ));
                }
                AlacEvent::ProgramResume(_) => {}
                AlacEvent::ClipboardStore(..) if !passthrough && !clipboard => {}
                AlacEvent::ClipboardLoad(..) if !passthrough => {}
                AlacEvent::ClipboardLoad(_, formatter) if !active => {
                    // Background panes must not read the user's clipboard.
                    pane_inputs.extend(pane_reply_commands(pane, formatter("").as_bytes()));
                }
                AlacEvent::Wakeup | AlacEvent::MouseCursorDirty => {}
                AlacEvent::ChildExit(_) | AlacEvent::Exit => {}
                AlacEvent::ClipboardLoad(target, formatter) => {
                    emit(TerminalEvent::TmuxClipboardLoad(
                        target,
                        formatter,
                        TmuxReplyTarget(Arc::downgrade(term)),
                    ))
                }
                event if active => listener.send_event(event),
                _ => {}
            }
        }
    }

    fn begin_session_sync(&mut self, outcome: &mut TmuxAdvance) {
        self.retire_all();
        self.cold.clear();
        self.visible_panes.clear();
        self.active_window = None;
        self.active_pane = None;
        self.window_active_panes.clear();
        self.window_layouts.clear();
        self.windows.clear();
        self.deadlines.clear();
        self.sessions_dirty = true;
        self.windows_dirty = true;
        outcome.discard_commands();
        self.active_reply = None;
        self.display.switch_session();
        self.display.set_key_routing(self.route_keys_through_client);
        outcome.sessions();
        outcome.windows();
        outcome.list_panes();
        outcome.changed = true;
    }

    fn retire_panes(&mut self, window: WindowId, retire: impl Fn(&PaneId) -> bool) {
        let mut removed = HashSet::new();
        self.panes.retain(|id, pane| {
            if pane.window == Some(window) && retire(id) {
                self.retired.push(pane.identity);
                removed.insert(*id);
                if let Some(at) = pane.engine.sync_deadline() {
                    self.deadlines.remove(&(at, *id));
                }
                false
            } else {
                true
            }
        });
        if self
            .window_active_panes
            .get(&window)
            .is_some_and(|id| removed.contains(id))
        {
            self.window_active_panes.remove(&window);
        }
        if self.active_pane.is_some_and(|id| removed.contains(&id)) {
            self.active_pane = None;
        }
        self.cold
            .retain(|id, info| info.window != window || !retire(id));
        for id in &removed {
            if let Some(mut child) = self.children.remove(id) {
                child.retire_all();
                self.retired.append(&mut child.retired);
            }
        }
        self.display.remove_panes(&removed);
    }

    fn ensure_pane(&mut self, pane: PaneId, cols: usize, rows: usize) -> &mut TmuxPane {
        self.pane_with_size(pane, Some((cols, rows)))
    }

    fn ensure_pane_preserving_layout(&mut self, pane: PaneId) -> &mut TmuxPane {
        self.pane_with_size(pane, None)
    }

    fn pane_with_size(&mut self, pane: PaneId, requested: Option<(usize, usize)>) -> &mut TmuxPane {
        use std::collections::hash_map::Entry;
        let slot = match self.panes.entry(pane) {
            Entry::Occupied(entry) => {
                let state = entry.into_mut();
                if let Some((cols, rows)) = requested {
                    let size = TerminalSize {
                        cols: cols.max(2),
                        rows: rows.max(2),
                        ..self.size
                    };
                    let mut term = state.term.lock();
                    term.resize_with_area(
                        size,
                        self.measured.and_then(|r| r.area_for(size.cols, size.rows)),
                    );
                    if let Some(changes) = state.engine.grid_changes() {
                        state
                            .graphics
                            .lock()
                            .unwrap_or_else(|p| p.into_inner())
                            .handle_event(changes);
                    }
                }
                return state;
            }
            Entry::Vacant(slot) => slot,
        };
        let (cols, rows) = requested.unwrap_or((self.size.cols, self.size.rows));
        let size = TerminalSize {
            cols: cols.max(2),
            rows: rows.max(2),
            ..self.size
        };
        let (listener, events) = crate::local_event_channel();
        let mut config = interactive_terminal_config(self.scrollback_lines);
        config.unicode_width_policy = self.display.unicode_width_policy();
        let mut term = Term::new(config, &size, listener.clone());
        term.set_legacy_keys(
            *self
                .display
                .legacy_keys
                .read()
                .unwrap_or_else(|p| p.into_inner()),
        );
        term.resize_with_area(
            size,
            self.measured.and_then(|r| r.area_for(size.cols, size.rows)),
        );
        // A shared pane must not inherit a file-read grant from the outer shell.
        let mut options = self.graphics_options.clone();
        options.kitty_file_transmission = crate::KittyFileTransmissionControl::new();
        options.kitty_file_transmission.close_session();
        let mut engine = TerminalEngine::new(options);
        engine.set_utf8_wire(self.encoding.is_utf8());
        let state = TmuxPane {
            needs_capture: false,
            identity: term.history_identity(),
            stream: None,
            passthrough: 0,
            clipboard: false,
            mode_view: None,
            mode_pending: false,
            mode_dirty: false,
            term: Arc::new(FairMutex::new(term)),
            events,
            decoder: TerminalOutputDecoder::new(self.encoding),
            window: None,
            cursor: (0, 0),
            shell_integration: TerminalShellIntegration::default(),
            engine,
            graphics: Arc::new(Mutex::new(crate::desktop_graphics_state())),
        };
        self.display.update_pane(
            pane,
            Some(state.identity),
            state.term.clone(),
            state.graphics.clone(),
        );
        slot.insert(state)
    }

    fn apply_pane_record(&mut self, line: &[u8]) {
        let mut fields = line.split(|byte| *byte == b' ');
        let (
            Some(pane),
            Some(window),
            Some(active),
            Some(width),
            Some(height),
            Some(cursor_x),
            Some(cursor_y),
            Some(layout),
        ) = (
            fields.next().and_then(oxideterm_tmux::PaneId::parse_wire),
            fields.next().and_then(oxideterm_tmux::WindowId::parse_wire),
            fields.next().and_then(parse_u64),
            fields.next().and_then(parse_usize),
            fields.next().and_then(parse_usize),
            fields.next().and_then(parse_usize),
            fields.next().and_then(parse_usize),
            fields.next(),
        )
        else {
            return;
        };
        if fields.next().is_some() {
            return;
        }
        let mut options = layout.split(|b| *b == b':');
        let (passthrough, clipboard) = pane_policy(&mut options);
        let in_mode = options.next() == Some(b"1");
        let modes = options.next().and_then(pane_modes);
        let info = PaneInfo {
            window,
            width,
            height,
            cursor: (cursor_x, cursor_y),
            passthrough,
            clipboard,
            in_mode,
            modes,
        };
        if let Some(state) = self.panes.get_mut(&pane) {
            // Output can arrive before the initial list-panes reply. The bytes
            // do not include content that was already visible before attach.
            state.needs_capture |= state.window.is_none();
            self.install_info(pane, info);
        } else {
            self.cold.insert(pane, info);
        }
        if !self.window_layouts.contains_key(&window)
            && let Ok(layout) = Layout::parse(layout)
        {
            self.window_layouts.insert(window, Arc::new(layout));
        }
        if active != 0 {
            self.window_active_panes.insert(window, pane);
        }
    }

    fn apply_session_record(&mut self, line: &[u8]) {
        let (id, name) = split_wire_field(line);
        let Some(id) = oxideterm_tmux::SessionId::parse_wire(id) else {
            return;
        };
        self.sessions
            .insert(id, String::from_utf8_lossy(name).into_owned());
    }

    fn apply_window_record(&mut self, line: &[u8]) {
        let mut fields = line.splitn(5, |byte| *byte == b' ');
        let (Some(id), Some(index), Some(active), Some(flags), Some(name)) = (
            fields.next().and_then(oxideterm_tmux::WindowId::parse_wire),
            fields.next().and_then(parse_u64),
            fields.next().and_then(parse_u64),
            fields.next(),
            fields.next(),
        ) else {
            return;
        };
        let (encoded, title) = split_wire_field(name);
        let name = if let Ok(layout) = Layout::parse(encoded) {
            self.window_layouts.insert(id, Arc::new(layout));
            title
        } else {
            name
        };
        if active != 0 {
            self.active_window = Some(id);
        }
        self.windows.insert(
            id,
            TmuxWindowInfo {
                id: id.0,
                index,
                name: String::from_utf8_lossy(name).into_owned(),
                active: active != 0,
                flags: String::from_utf8_lossy(flags).into_owned(),
            },
        );
    }

    fn apply_active_record(&mut self, line: &[u8]) {
        let mut fields = line.split(|byte| *byte == b' ');
        let (Some(session), Some(window), Some(pane)) = (
            fields
                .next()
                .and_then(oxideterm_tmux::SessionId::parse_wire),
            fields.next().and_then(oxideterm_tmux::WindowId::parse_wire),
            fields.next().and_then(oxideterm_tmux::PaneId::parse_wire),
        ) else {
            return;
        };
        if fields.next().is_some() {
            return;
        }
        self.sessions_dirty |= self.active_session != Some(session);
        self.windows_dirty |= self.active_window != Some(window);
        self.active_session = Some(session);
        self.active_window = Some(window);
        self.active_pane = Some(pane);
        self.window_active_panes.insert(window, pane);
        if let Some(state) = self.panes.get_mut(&pane) {
            state.window = Some(window);
        }
    }

    fn apply_cursor_record(&mut self, line: &[u8]) {
        let mut fields = line.split(|byte| *byte == b' ');
        let (Some(pane), Some(cursor_x), Some(cursor_y)) = (
            fields.next().and_then(oxideterm_tmux::PaneId::parse_wire),
            fields.next().and_then(parse_usize),
            fields.next().and_then(parse_usize),
        ) else {
            return;
        };
        if fields.next().is_some() {
            return;
        }
        let Some(pane_state) = self.panes.get_mut(&pane) else {
            return;
        };
        pane_state.cursor = (cursor_x, cursor_y);
        pane_state
            .term
            .lock()
            .position_capture_cursor(cursor_x, cursor_y);
    }

    fn in_mode(&self, pane: PaneId) -> bool {
        self.display
            .state
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .pane_modes
            .get(&pane)
            == Some(&true)
    }

    fn request_mode_capture(&mut self, pane: PaneId, outcome: &mut TmuxAdvance) {
        if !self.in_mode(pane) || !self.visible(pane) {
            return;
        }
        let Some(state) = self.panes.get_mut(&pane) else {
            return;
        };
        if state.mode_pending {
            state.mode_dirty = true;
            return;
        }
        state.mode_pending = true;
        if !self.mode_capture {
            outcome.push(
                BootstrapQuery::ScrollPosition(pane),
                format!("display-message -p -t {pane} '#{{scroll_position}}'\n").into_bytes(),
            );
            return;
        }
        outcome.push(
            BootstrapQuery::ModeScreen(pane),
            format!("capture-pane -p -e -M -t {pane}\n").into_bytes(),
        );
        outcome.push(
            BootstrapQuery::ModeCursor(pane),
            format!("display-message -p -t {pane} '#{{copy_cursor_x}} #{{copy_cursor_y}}'\n")
                .into_bytes(),
        );
    }

    fn apply_mode_capture(&mut self, pane: PaneId, lines: &[Vec<u8>]) {
        let Some(state) = self.panes.get_mut(&pane) else {
            return;
        };
        let live = state.term.lock();
        let size = TerminalSize {
            cols: live.columns(),
            rows: live.screen_lines(),
            ..self.size
        };
        drop(live);
        let view = state.mode_view.get_or_insert_with(|| {
            let mut config = interactive_terminal_config(0);
            config.unicode_width_policy = self.display.unicode_width_policy();
            SharedTmuxPane {
                shell_id: None,
                term: Arc::new(FairMutex::new(Term::new(
                    config,
                    &size,
                    crate::local_event_channel().0,
                ))),
                graphics: Arc::new(Mutex::new(crate::desktop_graphics_state())),
            }
        });
        let mut term = view.term.lock();
        term.resize_with_area(size, None);
        term.replace_viewport(|term| {
            let mut parser = oxideterm_terminal_engine::TerminalParser::new();
            for (row, line) in lines.iter().take(size.rows).enumerate() {
                term.position_capture_cursor(0, row);
                parser.advance(term, line);
            }
        });
        drop(term);
        self.display.update_pane(
            pane,
            view.shell_id,
            view.term.clone(),
            view.graphics.clone(),
        );
    }

    fn apply_capture(&mut self, pane: PaneId, lines: &[Vec<u8>]) {
        let Some(state) = self.panes.get_mut(&pane) else {
            return;
        };
        let before = state.engine.sync_deadline();
        let mut term = state.term.lock();
        state.decoder.reset();
        state.engine.replace_capture(&mut term, lines);
        term.position_capture_cursor(state.cursor.0, state.cursor.1);
        state
            .graphics
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clear();
        drop(term);
        let after = state.engine.sync_deadline();
        self.update_deadline(pane, before, after);
    }

    fn refresh_display(&mut self, outcome: &mut TmuxAdvance) {
        let before = outcome.commands.len();
        self.load_visible(outcome);
        if before != outcome.commands.len() {
            outcome.cursors();
        }
        let layout = self
            .active_window
            .and_then(|window| self.window_layouts.get(&window))
            .cloned();
        let pane = self.active_pane.filter(|id| {
            self.panes
                .get(id)
                .is_some_and(|p| p.window == self.active_window)
        });
        let mut state = self
            .display
            .state
            .write()
            .unwrap_or_else(|p| p.into_inner());
        state.layout = layout;
        let count = self.panes.len() + self.cold.len();
        if state.pane_count != count {
            state.pane_count = count;
            state.ui.take();
        }
        state.active = true;
        if state.pane != pane || state.ready != pane.is_some() {
            state.ui.take();
        }
        state.pane = pane;
        state.term = pane.and_then(|id| state.panes.get(&id).map(|p| p.term.clone()));
        state.ready = state.term.is_some();
    }

    fn publish_metadata(&mut self) {
        if !self.sessions_dirty && !self.windows_dirty {
            return;
        }
        let sessions = std::mem::take(&mut self.sessions_dirty).then(|| {
            let mut rows = self
                .sessions
                .iter()
                .map(|(id, name)| TmuxSessionInfo {
                    id: id.0,
                    name: name.clone(),
                    active: self.active_session == Some(*id),
                })
                .collect::<Vec<_>>();
            rows.sort_unstable_by_key(|s| s.id);
            Arc::from(rows)
        });
        let windows = std::mem::take(&mut self.windows_dirty).then(|| {
            let mut rows = self.windows.values().cloned().collect::<Vec<_>>();
            for window in &mut rows {
                window.active = self
                    .active_window
                    .is_some_and(|active| active.0 == window.id);
            }
            rows.sort_unstable_by_key(|w| w.index);
            Arc::from(rows)
        });
        let mut state = self
            .display
            .state
            .write()
            .unwrap_or_else(|p| p.into_inner());
        state.ui.take();
        if let Some(rows) = sessions {
            state.sessions = rows;
        }
        if let Some(rows) = windows {
            state.windows = rows;
        }
    }
}

const CAPTURE_MODES: [TermMode; 12] = [
    TermMode::ALT_SCREEN,
    TermMode::BRACKETED_PASTE,
    TermMode::SHOW_CURSOR,
    TermMode::INSERT,
    TermMode::APP_CURSOR,
    TermMode::APP_KEYPAD,
    TermMode::MOUSE_MOTION,
    TermMode::MOUSE_DRAG,
    TermMode::MOUSE_REPORT_CLICK,
    TermMode::SGR_MOUSE,
    TermMode::UTF8_MOUSE,
    TermMode::ORIGIN,
];

fn pane_policy<'a>(fields: &mut impl Iterator<Item = &'a [u8]>) -> (u8, bool) {
    let passthrough = match fields.next() {
        Some(b"all") => 2,
        Some(b"on" | b"1") => 1,
        _ => 0,
    };
    (passthrough, matches!(fields.next(), Some(b"on" | b"1")))
}

fn pane_modes(flags: &[u8]) -> Option<TermMode> {
    if flags.len() != CAPTURE_MODES.len() {
        return None;
    }
    let mut modes = TermMode::empty();
    for (&flag, mode) in flags.iter().zip(CAPTURE_MODES) {
        match flag {
            b'1' => modes.insert(mode),
            b'0' => {}
            _ => return None,
        }
    }
    Some(modes)
}

fn route_shell(
    identity: u64,
    active: bool,
    event: TerminalEvent,
    emit: &mut dyn FnMut(TerminalEvent),
) {
    match event {
        TerminalEvent::CommandMark(_)
        | TerminalEvent::ShellIntegration(_)
        | TerminalEvent::CwdChanged { .. }
        | TerminalEvent::ShellProperty(..) => {
            emit(TerminalEvent::TmuxShell(identity, active, Box::new(event)))
        }
        TerminalEvent::EditorIntegration(_) | TerminalEvent::EditorClipboard(_) => {}
        _ if active => emit(event),
        _ => {}
    }
}

fn tunnel(
    pane: PaneId,
    child: &Arc<TmuxDisplay>,
    mut command: Vec<u8>,
    tag: ReplyTag,
) -> (Vec<u8>, ExternalReply) {
    let encoded = encoded_command(pane, &command, false);
    zeroize::Zeroize::zeroize(&mut command);
    (
        encoded,
        ExternalReply::Tunnel(Arc::downgrade(child), child.epoch(), Box::new(tag)),
    )
}

fn server_reply(bytes: &[u8]) -> bool {
    if let Some(body) = bytes
        .strip_prefix(b"\x1b[")
        .or_else(|| bytes.strip_prefix(b"\x9b"))
    {
        return body == b"0n"
            || body.ends_with(b"$y")
            || matches!(body.last(), Some(b'c' | b'S'))
            || (body.ends_with(b"R") && !body.starts_with(b"?"));
    }
    bytes
        .strip_prefix(b"\x1bP")
        .or_else(|| bytes.strip_prefix(b"\x90"))
        .is_some_and(|body| body.starts_with(b">|") || body.get(1..3) == Some(b"$r"))
}

fn pane_reply_commands(pane: PaneId, bytes: &[u8]) -> Vec<Vec<u8>> {
    encoded_input_commands(pane, bytes, false)
}

fn tmux_client_report_command(pane: PaneId, response: &str) -> Option<Vec<u8>> {
    let report = quote_tmux_argument(&format!("{pane}:{response}"))?;
    Some(format!("refresh-client -r {report}\n").into_bytes())
}

fn encoded_input_commands(pane: PaneId, bytes: &[u8], through_client: bool) -> Vec<Vec<u8>> {
    bytes
        .chunks(INPUT_BYTES_PER_COMMAND)
        .map(|chunk| encoded_command(pane, chunk, through_client))
        .collect()
}

fn encoded_command(pane: PaneId, chunk: &[u8], through_client: bool) -> Vec<u8> {
    let mut command = if through_client {
        // User keys pass through the client key tables; protocol
        // replies bypass them and return literally to the pane.
        format!("send-keys -K -H -t {pane}").into_bytes()
    } else {
        format!("send-keys -H -t {pane}").into_bytes()
    };
    command.reserve(chunk.len() * 3 + 1);
    for byte in chunk {
        command.push(b' ');
        command.push(hex_digit(byte >> 4));
        command.push(hex_digit(byte & 0x0f));
    }
    command.push(b'\n');
    command
}

fn draw_layout_borders(layout: &Layout, lines: &mut [crate::TerminalRow], size: TerminalSize) {
    let LayoutKind::Split {
        direction,
        children,
    } = &layout.kind
    else {
        return;
    };
    for child in children.iter().skip(1) {
        match direction {
            SplitDirection::LeftRight => {
                let Some(col) = usize::from(child.cell.x).checked_sub(1) else {
                    continue;
                };
                let start = usize::from(layout.cell.y);
                let end = start
                    .saturating_add(usize::from(layout.cell.height))
                    .min(size.rows);
                for row in start..end {
                    set_border_cell(lines, row, col, '│', size);
                }
            }
            SplitDirection::TopBottom => {
                let Some(row) = usize::from(child.cell.y).checked_sub(1) else {
                    continue;
                };
                let start = usize::from(layout.cell.x);
                let end = start
                    .saturating_add(usize::from(layout.cell.width))
                    .min(size.cols);
                for col in start..end {
                    set_border_cell(lines, row, col, '─', size);
                }
            }
        }
    }
    for child in children {
        draw_layout_borders(child, lines, size);
    }
}

fn separator_at_layout(layout: &Layout, col: usize, row: usize) -> Option<TmuxSeparator> {
    let LayoutKind::Split {
        direction,
        children,
    } = &layout.kind
    else {
        return None;
    };
    if let Some(separator) = children
        .iter()
        .find_map(|child| separator_at_layout(child, col, row))
    {
        return Some(separator);
    }

    for pair in children.windows(2) {
        let before = &pair[0];
        let after = &pair[1];
        let (on_separator, before_point, after_point, separator_direction) = match direction {
            SplitDirection::LeftRight => {
                let boundary = usize::from(before.cell.x) + usize::from(before.cell.width);
                let vertical_start = usize::from(before.cell.y).max(usize::from(after.cell.y));
                let vertical_end = (usize::from(before.cell.y) + usize::from(before.cell.height))
                    .min(usize::from(after.cell.y) + usize::from(after.cell.height));
                (
                    col == boundary && row >= vertical_start && row < vertical_end,
                    (boundary.saturating_sub(1), row),
                    (boundary.saturating_add(1), row),
                    TmuxSeparatorDirection::LeftRight,
                )
            }
            SplitDirection::TopBottom => {
                let boundary = usize::from(before.cell.y) + usize::from(before.cell.height);
                let horizontal_start = usize::from(before.cell.x).max(usize::from(after.cell.x));
                let horizontal_end = (usize::from(before.cell.x) + usize::from(before.cell.width))
                    .min(usize::from(after.cell.x) + usize::from(after.cell.width));
                (
                    row == boundary && col >= horizontal_start && col < horizontal_end,
                    (col, boundary.saturating_sub(1)),
                    (col, boundary.saturating_add(1)),
                    TmuxSeparatorDirection::TopBottom,
                )
            }
        };
        if !on_separator {
            continue;
        }
        let before_pane = before
            .pane_at(before_point.0, before_point.1)
            .or_else(|| before.panes().next().map(|(pane, _)| pane))?;
        let after_pane = after
            .pane_at(after_point.0, after_point.1)
            .or_else(|| after.panes().next().map(|(pane, _)| pane))?;
        return Some(TmuxSeparator {
            direction: separator_direction,
            depth: 0,
            before_pane,
            after_pane,
        });
    }
    None
}

fn set_border_cell(
    lines: &mut [crate::TerminalRow],
    row: usize,
    col: usize,
    border: char,
    size: TerminalSize,
) {
    if row >= size.rows || col >= size.cols {
        return;
    }
    let Some(cell) = lines
        .get_mut(row)
        .and_then(|line| line.cells_mut().get_mut(col))
    else {
        return;
    };
    cell.ch = match (cell.ch, border) {
        ('│', '─') | ('─', '│') | ('┼', _) => '┼',
        _ => border,
    };
}

fn quote_tmux_argument(value: &str) -> Option<String> {
    if value.is_empty()
        || value
            .chars()
            .any(|character| matches!(character, '\0' | '\r' | '\n'))
    {
        return None;
    }
    Some(format!("'{}'", value.replace('\'', "'\\''")))
}

fn normalize_tmux_command(command: &str) -> Option<String> {
    let command = command.trim();
    if command.is_empty()
        || command
            .chars()
            .any(|character| matches!(character, '\0' | '\r' | '\n'))
    {
        return None;
    }
    Some(format!("{command}\n"))
}

fn hex_digit(value: u8) -> u8 {
    match value {
        0..=9 => b'0' + value,
        _ => b'a' + value - 10,
    }
}

fn parse_u64(bytes: &[u8]) -> Option<u64> {
    std::str::from_utf8(bytes).ok()?.parse().ok()
}

fn parse_usize(bytes: &[u8]) -> Option<usize> {
    usize::try_from(parse_u64(bytes)?).ok()
}

fn split_wire_field(bytes: &[u8]) -> (&[u8], &[u8]) {
    bytes
        .iter()
        .position(|byte| *byte == b' ')
        .map_or((bytes, &[]), |index| (&bytes[..index], &bytes[index + 1..]))
}

fn tmux_version_at_least(version: &[u8], required_major: u64, required_minor: u64) -> bool {
    let version = version.strip_prefix(b"next-").unwrap_or(version);
    let (major, remainder) = split_wire_version(version, b'.');
    let major = parse_leading_decimal(major).unwrap_or(0);
    let minor = parse_leading_decimal(remainder).unwrap_or(0);
    (major, minor) >= (required_major, required_minor)
}

fn split_wire_version(bytes: &[u8], delimiter: u8) -> (&[u8], &[u8]) {
    bytes
        .iter()
        .position(|byte| *byte == delimiter)
        .map_or((bytes, &[]), |index| (&bytes[..index], &bytes[index + 1..]))
}

fn parse_leading_decimal(bytes: &[u8]) -> Option<u64> {
    let length = bytes
        .iter()
        .take_while(|byte| byte.is_ascii_digit())
        .count();
    parse_u64(&bytes[..length])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn composed_sixel_fragments_keep_native_pixels_inside_the_pane() {
        let (listener, _) = crate::local_event_channel();
        let display = Arc::new(TmuxDisplay::default());
        let size = TerminalSize {
            cols: 8,
            rows: 6,
            cell_width: 2,
            cell_height: 2,
        };
        let mut controller = TmuxController::new(
            display.clone(),
            listener,
            size,
            TerminalEncoding::Utf8,
            100,
            GraphicsOptions::default(),
        );
        controller.apply_pane_record(b"%1 @1 1 4 4 0 0 4x4,1,1,1");
        controller.apply_active_record(b"$1 @1 %1");
        controller.refresh_display(&mut TmuxAdvance::new());
        controller.feed_pane(
            PaneId(1),
            Input::Bytes(b"\x1b[?80h\x1bP9;1q#1;2;100;0;0!12~-!12~\x1b\\\x1b[1;2HX"),
            false,
            &mut |_| {},
            &mut TmuxAdvance::new(),
        );
        let snapshot = display.snapshot(size, None).unwrap();
        let mut rects = snapshot
            .images
            .iter()
            .map(|p| {
                let s = p.sixel.as_ref().unwrap();
                assert_eq!(
                    (
                        p.source_width,
                        p.source_height,
                        p.pixel_width,
                        p.pixel_height
                    ),
                    (12, 12, 12, 12)
                );
                (
                    p.row + s.clip_top,
                    p.row + p.rows - s.clip_bottom,
                    (p.col as i64 + s.column_offset) as usize + s.clip_left,
                    (p.col as i64 + s.column_offset) as usize + p.cols - s.clip_right,
                )
            })
            .collect::<Vec<_>>();
        rects.sort_unstable();
        assert_eq!(rects, [(1, 2, 1, 2), (1, 2, 3, 5), (2, 5, 1, 5)]);
        assert!(snapshot.images.iter().all(|p| Arc::ptr_eq(
            p.data.as_ref().unwrap(),
            snapshot.images[0].data.as_ref().unwrap()
        )));
    }

    #[test]
    fn layout_sized_panes_survive_active_sync_and_output() {
        let (listener, _) = crate::local_event_channel();
        let display = Arc::new(TmuxDisplay::default());
        let size = TerminalSize {
            cols: 80,
            rows: 24,
            cell_width: 0,
            cell_height: 0,
        };
        let mut controller = TmuxController::new(
            display,
            listener,
            size,
            TerminalEncoding::Utf8,
            100,
            GraphicsOptions::default(),
        );
        let upper_pane = PaneId(1);
        let left_pane = PaneId(2);
        controller.ensure_pane(upper_pane, 80, 11).window = Some(WindowId(1));
        controller.ensure_pane(left_pane, 39, 24).window = Some(WindowId(2));

        controller.apply_active_record(b"$1 @1 %1");
        let mut outcome = TmuxAdvance::new();
        controller.feed_pane(
            upper_pane,
            Input::Bytes(b"\x1b[?2026hvertical output"),
            false,
            &mut |_| {},
            &mut outcome,
        );
        controller.feed_pane(
            left_pane,
            Input::Bytes(b"horizontal output"),
            false,
            &mut |_| {},
            &mut outcome,
        );

        assert!(controller.sync_deadline().is_some());
        controller.flush_synchronized(true, false, |_| {});
        assert!(controller.sync_deadline().is_none());
        let upper_term = controller.panes[&upper_pane].term.lock();
        assert_eq!(
            upper_term.grid()[oxideterm_terminal_engine::index::Line(0)]
                .cell(oxideterm_terminal_engine::index::Column(0))
                .c,
            'v'
        );
        assert_eq!((upper_term.columns(), upper_term.screen_lines()), (80, 11));
        drop(upper_term);
        let left_term = controller.panes[&left_pane].term.lock();
        assert_eq!((left_term.columns(), left_term.screen_lines()), (39, 24));
    }

    #[test]
    fn control_mode_takes_over_the_existing_stream_and_restores_it_on_exit() {
        let (listener, _) = crate::local_event_channel();
        let display = Arc::new(TmuxDisplay::default());
        let size = TerminalSize {
            cols: 80,
            rows: 24,
            cell_width: 0,
            cell_height: 0,
        };
        let mut controller = TmuxController::new(
            display.clone(),
            listener,
            size,
            TerminalEncoding::Utf8,
            100,
            GraphicsOptions::default(),
        );
        let mut ordinary = Vec::new();

        let candidate = controller
            .advance(
                b"prompt\x1bP1000p",
                |bytes| ordinary.extend_from_slice(bytes),
                false,
                |_| {},
            )
            .unwrap();
        assert_eq!(ordinary, b"prompt");
        assert!(!candidate.entered);
        assert!(
            candidate.commands.is_empty(),
            "ordinary output must not send tmux commands"
        );
        assert!(!display.is_active());
        let entered = controller
            .advance(b"%begin 0 0 0\n%end 0 0 0\n", |_| {}, false, |_| {})
            .unwrap();
        assert!(entered.entered);
        assert_eq!(entered.commands.len(), 5);
        for reply in entered.replies {
            display.register_written_reply(reply);
        }

        controller
            .advance(b"%begin 1 1 1\n%end 1 1 1\n", |_| {}, false, |_| {})
            .unwrap();
        controller
            .advance(b"%begin 1 2 1\n3.4\n%end 1 2 1\n", |_| {}, false, |_| {})
            .unwrap();
        controller
            .advance(
                b"%begin 1 3 1\n$1 demo\n%end 1 3 1\n",
                |_| {},
                false,
                |_| {},
            )
            .unwrap();
        controller
            .advance(
                b"%begin 1 4 1\n@1 0 1 * shell\n%end 1 4 1\n",
                |_| {},
                false,
                |_| {},
            )
            .unwrap();
        let bootstrap = controller
            .advance(
                b"%begin 1 5 1\n%1 @1 1 80 24 5 2 80x24,0,0,1\n%end 1 5 1\n",
                |_| {},
                false,
                |_| {},
            )
            .unwrap();
        assert_eq!(bootstrap.commands.len(), 3);
        for reply in bootstrap.replies {
            display.register_written_reply(reply);
        }
        controller
            .advance(
                b"%begin 1 6 1\nready\n%end 1 6 1\n%begin 1 7 1\n%1 5 2\n%end 1 7 1\n%begin 1 8 1\n$1 @1 %1\n%end 1 8 1\n%output %1 \\015next\n",
                |_| {},
                false,
                |_| {},
            )
            .unwrap();

        let snapshot = display.snapshot(size, None).expect("composed tmux layout");
        {
            let cache = display.snapshot_cache.lock().unwrap();
            assert!(Arc::ptr_eq(
                &snapshot.lines[0].cells,
                &cache.panes[&PaneId(1)].lines[0].cells
            ));
        }
        let text = snapshot
            .lines
            .iter()
            .flat_map(|line| line.cells.iter().map(|cell| cell.ch))
            .collect::<String>();
        assert!(text.contains("ready"));
        assert!(text.contains("next"));

        controller
            .advance(
                b"%exit\n\x1b\\shell",
                |bytes| ordinary.extend_from_slice(bytes),
                false,
                |_| {},
            )
            .unwrap();
        assert!(!display.is_active());
        assert!(ordinary.ends_with(b"shell"));

        let immediate = controller
            .advance(
                b"\x1bP1000p%begin 1 9 0\n%end 1 9 0\n%sessions-changed\n%exit\n\x1b\\prompt",
                |bytes| ordinary.extend_from_slice(bytes),
                false,
                |_| {},
            )
            .unwrap();
        assert!(immediate.exited && !immediate.entered);
        assert!(immediate.commands.is_empty() && immediate.replies.is_empty());
        assert!(ordinary.ends_with(b"shellprompt"));
    }

    #[test]
    fn tmux_zoom_keeps_hidden_output_and_routes_input_to_the_confirmed_pane() {
        let (listener, _) = crate::local_event_channel();
        let display = Arc::new(TmuxDisplay::default());
        let size = TerminalSize {
            cols: 9,
            rows: 3,
            cell_width: 0,
            cell_height: 0,
        };
        let mut controller = TmuxController::new(
            display.clone(),
            listener,
            size,
            TerminalEncoding::Utf8,
            100,
            GraphicsOptions::default(),
        );
        let full = "9x3,0,0{4x3,0,0,1,4x3,5,0,2}";
        let normal = format!("%layout-change @1 {full} {full} *\n");
        let mut send = |bytes: &[u8]| controller.advance(bytes, |_| {}, false, |_| {}).unwrap();
        send(b"\x1bP1000p%begin 0 0 0\n%end 0 0 0\n");
        send(normal.as_bytes());
        send(b"%output %1 A\n%output %2 B\n%window-pane-changed @1 %2\n");
        assert_eq!(
            display.input_commands(b"x").unwrap(),
            [b"send-keys -H -t %2 78\n".to_vec()]
        );
        let ui = display.ui_state().unwrap();
        let first = display.snapshot(size, None).unwrap();
        assert_eq!(first.lines[0].text(), "A   │B   ");
        send(b"%output %2 C\n");
        let updated = display.snapshot(size, Some(&first)).unwrap();
        assert_eq!(updated.lines[0].text(), "A   │BC  ");
        assert_eq!(first.lines[0].text(), "A   │B   ");
        assert!(Arc::ptr_eq(&first.lines[2].cells, &updated.lines[2].cells));
        assert!(Arc::ptr_eq(&ui, &display.ui_state().unwrap()));
        let narrow = display
            .snapshot(TerminalSize { cols: 3, ..size }, None)
            .unwrap();
        assert_eq!(narrow.lines[0].text(), "A  ");

        send(format!("%layout-change @1 {full} 9x3,0,0,1 *Z\n").as_bytes());
        assert_eq!(display.ui_state().unwrap().pane_count, 2);
        send(b"%output %2 D\n");
        send(normal.as_bytes());
        let restored = display.snapshot(size, None).unwrap();
        assert_eq!(restored.lines[0].text(), "A   │BCD ");
        send(b"%window-pane-changed @1 %2\n");
        display.register_written_reply(ReplyTag::Query(BootstrapQuery::PaneMode(PaneId(2))));
        send(b"%begin 1 2 1\n1\n%end 1 2 1\n");
        assert!(display.ui_state().unwrap().pane_in_mode);
        send(b"%layout-change @1 9x3,0,0,1 9x3,0,0,1 *\n");
        assert_eq!(display.ui_state().unwrap().active_pane, Some(1));
        assert!(
            !display
                .state
                .read()
                .unwrap()
                .pane_modes
                .contains_key(&PaneId(2))
        );
        send(b"%window-close @1\n");
        assert_eq!(display.ui_state().unwrap().active_pane, None);
        assert!(display.term().is_none());
    }

    #[test]
    fn tmux_replies_bound_ignored_output_and_keep_the_error_prefix() {
        let (listener, _) = crate::local_event_channel();
        let display = Arc::new(TmuxDisplay::default());
        let size = TerminalSize {
            cols: 80,
            rows: 24,
            cell_width: 0,
            cell_height: 0,
        };
        let mut controller = TmuxController::new(
            display.clone(),
            listener,
            size,
            TerminalEncoding::Utf8,
            100,
            GraphicsOptions::default(),
        );
        controller
            .advance(
                b"\x1bP1000p%begin 0 0 0\n%end 0 0 0\n%begin 1 1 1\n",
                |_| {},
                false,
                |_| {},
            )
            .unwrap();
        let text = format!("first\n{}\n", "界".repeat(4096));
        controller
            .advance(text.as_bytes(), |_| {}, false, |_| {})
            .unwrap();
        let reply = controller.active_reply.as_ref().unwrap();
        assert!(reply.lines.is_empty());
        assert!(reply.diagnostic.len() <= 1024);
        controller
            .advance(b"%error 1 1 1\n", |_| {}, false, |_| {})
            .unwrap();
        assert_eq!(
            display.ui_state().unwrap().error,
            Some(format!("first\n{}", "界".repeat(250)))
        );
        display.register_written_reply(ReplyTag::AbortedLine);
        display.register_written_reply(ReplyTag::Query(BootstrapQuery::Sessions));
        controller
            .advance(
                b"%begin 1 5 1\nparse error: partial key data\n%error 1 5 1\n",
                |_| {},
                false,
                |_| {},
            )
            .unwrap();
        assert_eq!(
            display.ui_state().unwrap().error,
            Some(format!("first\n{}", "界".repeat(250)))
        );
        controller
            .advance(b"%begin 1 2 1\n$1 partial\n", |_| {}, false, |_| {})
            .unwrap();
        let excess = vec![b'\n'; 65536];
        controller.advance(&excess, |_| {}, false, |_| {}).unwrap();
        controller
            .advance(b"%end 1 2 1\n", |_| {}, false, |_| {})
            .unwrap();
        assert_eq!(
            display.ui_state().unwrap().error,
            Some(std::io::ErrorKind::FileTooLarge.to_string())
        );
        assert!(!controller.sessions.contains_key(&SessionId(1)));
    }

    #[test]
    fn palette_change_re_reports_client_colors_only_when_tmux_caches_them() {
        for (version, expect_reports) in [("3.4", false), ("3.5", true)] {
            let (listener, _) = crate::local_event_channel();
            let display = Arc::new(TmuxDisplay::default());
            let size = TerminalSize {
                cols: 80,
                rows: 24,
                cell_width: 0,
                cell_height: 0,
            };
            let mut controller = TmuxController::new(
                display.clone(),
                listener,
                size,
                TerminalEncoding::Utf8,
                100,
                GraphicsOptions::default(),
            );
            let mut advance = |bytes: &[u8]| {
                let outcome = controller.advance(bytes, |_| {}, false, |_| {}).unwrap();
                for reply in outcome.replies {
                    display.register_written_reply(reply);
                }
                outcome.commands
            };
            advance(b"\x1bP1000p%begin 0 0 0\n%end 0 0 0\n");
            advance(b"%begin 1 1 1\n%end 1 1 1\n");
            advance(format!("%begin 1 2 1\n{version}\n%end 1 2 1\n").as_bytes());
            advance(b"%begin 1 3 1\n$1 demo\n%end 1 3 1\n");
            advance(b"%begin 1 4 1\n@1 0 1 * shell\n%end 1 4 1\n");
            advance(b"%begin 1 5 1\n%1 @1 1 80 24 5 2 80x24,0,0,1\n%end 1 5 1\n");
            advance(b"%begin 1 6 1\n%end 1 6 1\n%begin 1 7 1\n%1 5 2\n%end 1 7 1\n%begin 1 8 1\n$1 @1 %1\n%end 1 8 1\n");
            assert!(display.is_ready(), "tmux {version} bootstrap");

            let mut ansi = [crate::TerminalColor::rgb(0, 0, 0); 16];
            ansi[0] = crate::TerminalColor::rgb(0x07, 0x36, 0x42);
            display.set_palette(TerminalPalette::new(
                crate::TerminalColor::rgb(0x65, 0x7b, 0x83),
                crate::TerminalColor::rgb(0xfd, 0xf6, 0xe3),
                crate::TerminalColor::rgb(0x58, 0x6e, 0x75),
                ansi,
            ));

            let expected: Vec<Vec<u8>> = if expect_reports {
                vec![
                    b"refresh-client -r '%1:\x1b]10;rgb:6565/7b7b/8383\x07'\n".to_vec(),
                    b"refresh-client -r '%1:\x1b]11;rgb:fdfd/f6f6/e3e3\x07'\n".to_vec(),
                ]
            } else {
                Vec::new()
            };
            assert_eq!(
                display.palette_report_commands(),
                expected,
                "tmux {version}"
            );
            let theme_report = b"send-keys -H -t %1 1b 5b 3f 39 39 37 3b 32 6e\n".to_vec();
            assert_eq!(
                advance(b"%output %1 \\033[?2031h\\033[?996n\n"),
                vec![theme_report.clone()],
                "tmux {version} must send DSR to the querying pane"
            );
            let mut subscribed = expected.clone();
            subscribed.push(theme_report);
            assert_eq!(
                display.palette_report_commands(),
                subscribed,
                "tmux {version}"
            );
            advance(b"%output %1 \\033[?2031l\n");
            assert_eq!(
                display.palette_report_commands(),
                expected,
                "tmux {version}"
            );
        }
    }

    #[test]
    fn external_reply_before_later_internal_query_keeps_query_result_aligned() {
        let (listener, _) = crate::local_event_channel();
        let display = Arc::new(TmuxDisplay::default());
        let size = TerminalSize {
            cols: 80,
            rows: 24,
            cell_width: 0,
            cell_height: 0,
        };
        let mut controller = TmuxController::new(
            display.clone(),
            listener,
            size,
            TerminalEncoding::Utf8,
            100,
            GraphicsOptions::default(),
        );
        controller
            .advance(
                b"\x1bP1000p%begin 0 0 0\n%end 0 0 0\n",
                |_| {},
                false,
                |_| {},
            )
            .unwrap();
        display.written_replies.lock().unwrap().clear();
        // Refusing encoded input must leave the next pane's capture associated with its owner.
        {
            let mut state = display.state.write().unwrap();
            state.ready = true;
            state.pane = Some(PaneId(3));
            state.pane_modes.insert(PaneId(3), true);
        }
        drop(display.observed_commands(b"x", true).unwrap());
        controller.ensure_pane(PaneId(7), 80, 24);
        {
            let mut state = display.state.write().unwrap();
            state.pane = Some(PaneId(7));
            state.pane_modes.insert(PaneId(7), true);
        }
        let commands = display.input_commands(b"y").unwrap();
        assert_eq!(commands.last().unwrap(), b"capture-pane -p -e -t %7\n");
        for _ in &commands {
            display.register_external_write();
        }
        for _ in 1..commands.len() {
            controller
                .advance(b"%begin 1 1 1\n%end 1 1 1\n", |_| {}, false, |_| {})
                .unwrap();
        }
        controller
            .advance(
                b"%begin 1 2 1\nCURRENT\n%end 1 2 1\n",
                |_| {},
                false,
                |_| {},
            )
            .unwrap();
        let pane = controller.panes.get(&PaneId(7)).unwrap().term.lock();
        let contents: String = pane.grid()[oxideterm_terminal_engine::index::Line(0)]
            .iter()
            .take(7)
            .map(|cell| cell.c)
            .collect();
        assert_eq!(contents, "CURRENT");
        drop(pane);
        display.expect_ignored_replies(1);
        display.register_external_write();
        let internal = controller
            .advance(b"%sessions-changed\n", |_| {}, false, |_| {})
            .unwrap();
        assert_eq!(internal.commands.len(), 1);
        for reply in internal.replies {
            display.register_written_reply(reply);
        }
        controller
            .advance(
                b"%begin 1 1 1\n$9 external\n%end 1 1 1\n",
                |_| {},
                false,
                |_| {},
            )
            .unwrap();
        assert!(
            controller.sessions.is_empty(),
            "an external reply must not populate the later internal query"
        );
        controller
            .advance(
                b"%begin 1 2 1\n$1 internal\n%end 1 2 1\n",
                |_| {},
                false,
                |_| {},
            )
            .unwrap();
        assert_eq!(
            controller.sessions.get(&SessionId(1)).map(String::as_str),
            Some("internal")
        );
    }

    #[test]
    fn toolbar_action_uses_protocol_reply_and_stream_exit_interrupts_pending_action() {
        use oxideterm_audit::{
            AuditCategory, AuditContext, AuditEvidence, AuditOperation, AuditOutcome, AuditQuery,
            AuditService, AuditSource,
        };

        struct Keys;
        impl oxideterm_audit::AuditKeyProvider for Keys {
            fn load(
                &self,
                _: &str,
            ) -> Result<zeroize::Zeroizing<Vec<u8>>, oxideterm_audit::AuditError> {
                Ok(zeroize::Zeroizing::new(vec![7; 32]))
            }
            fn create(
                &self,
                id: &str,
            ) -> Result<zeroize::Zeroizing<Vec<u8>>, oxideterm_audit::AuditError> {
                self.load(id)
            }
        }

        let directory = tempfile::tempdir().unwrap();
        oxideterm_audit::AuditStore::open(&directory.path().join("audit.db"), &Keys)
            .unwrap()
            .set_policy(oxideterm_audit::AuditPolicy {
                enabled: true,
                ..Default::default()
            })
            .unwrap();
        let service =
            AuditService::with_key_provider(directory.path().join("audit.db"), Keys).unwrap();
        let context =
            AuditContext::new(service.client(), AuditSource::User).session("local", "localhost");
        let (listener, _) = crate::local_event_channel();
        let display = Arc::new(TmuxDisplay::default());
        let size = TerminalSize {
            cols: 80,
            rows: 24,
            cell_width: 0,
            cell_height: 0,
        };
        let mut controller = TmuxController::new(
            display.clone(),
            listener,
            size,
            TerminalEncoding::Utf8,
            100,
            GraphicsOptions::default(),
        );
        controller
            .advance(
                b"\x1bP1000p%begin 0 0 0\n%end 0 0 0\n",
                |_| {},
                false,
                |_| {},
            )
            .unwrap();
        {
            let mut state = display.state.write().unwrap();
            state.ready = true;
            state.pane = Some(PaneId(1));
        }
        for (action, response) in [
            (
                TmuxAction::PreviousWindow,
                b"%begin 1 1 1\n%end 1 1 1\n".as_slice(),
            ),
            (
                TmuxAction::NextWindow,
                b"%begin 1 2 1\nrejected\n%error 1 2 1\n".as_slice(),
            ),
        ] {
            let audit = AuditOperation::in_context(
                Some(&context),
                AuditCategory::Automation,
                "tmux_control",
                None,
            );
            let (_, reply) = display.action_command_with_audit(&action, audit).unwrap();
            display.register_written_reply(ReplyTag::External(reply));
            controller.advance(response, |_| {}, false, |_| {}).unwrap();
        }
        let audit = AuditOperation::in_context(
            Some(&context),
            AuditCategory::Automation,
            "tmux_control",
            None,
        );
        let (_, reply) = display
            .action_command_with_audit(&TmuxAction::NewWindow, audit)
            .unwrap();
        display.register_written_reply(ReplyTag::External(reply));
        controller
            .advance(b"%exit\n\x1b\\", |_| {}, false, |_| {})
            .unwrap();

        let page = tokio::runtime::Runtime::new()
            .unwrap()
            .block_on(service.client().query(AuditQuery {
                limit: 20,
                ..Default::default()
            }))
            .unwrap();
        let mut results = page
            .records
            .iter()
            .filter_map(|record| record.details.operation.as_ref())
            .filter(|operation| {
                operation.action == "tmux_control"
                    && operation.phase == Some(oxideterm_audit::AuditPhase::Result)
            })
            .map(|operation| {
                (
                    operation.outcome,
                    operation.evidence,
                    operation.session_id.clone(),
                )
            })
            .collect::<Vec<_>>();
        results.sort_by_key(|(outcome, _, _)| format!("{outcome:?}"));
        assert_eq!(results.len(), 3);
        assert!(results.contains(&(
            AuditOutcome::Succeeded,
            AuditEvidence::Protocol,
            context.session_id.clone()
        )));
        assert!(results.contains(&(
            AuditOutcome::Failed,
            AuditEvidence::Protocol,
            context.session_id.clone()
        )));
        assert!(results.contains(&(
            AuditOutcome::Unknown,
            AuditEvidence::Lifecycle,
            context.session_id
        )));
    }
}
