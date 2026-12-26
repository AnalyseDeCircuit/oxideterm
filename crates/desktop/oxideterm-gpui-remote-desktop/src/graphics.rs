// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use gpui::{Context, KeyDownEvent, MouseButton, Pixels, Point, RenderImage};
use oxideterm_editor_core::utf16::replace_utf16;
use oxideterm_workspace::delivery;
use oxideterm_wsl_graphics::{
    WSL_GRAPHICS_UNAVAILABLE, WslDistro, WslGraphicsError, WslGraphicsSession, WslgStatus, wsl,
};
use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::Duration,
};
use tokio::sync::Notify;

use oxideterm_wsl_graphics::vnc::{
    GraphicsVncFrame, GraphicsVncInput, GraphicsVncWorkerEvent, run_graphics_vnc_worker,
};
mod canvas;
mod surface;
use canvas::{SharedGraphicsVncGeometry, graphics_vnc_keysyms, vnc_button_mask, vnc_scroll_masks};
pub use surface::{GraphicsAppearance, GraphicsHost, GraphicsSurfaceView};

#[cfg(test)]
mod delivery_tests;

const GRAPHICS_WORKER_DELIVERY_BUDGET: delivery::DeliveryBudget =
    delivery::DeliveryBudget::new(32, Duration::from_millis(6));

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum GraphicsInput {
    AppCommand,
}

impl GraphicsInput {
    pub fn anchor_key(self) -> u64 {
        match self {
            Self::AppCommand => 1,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum GraphicsStatus {
    Idle,
    Starting,
    Active,
    Disconnected,
    Error,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum GraphicsLaunchMode {
    Desktop,
    App,
}

#[derive(Clone, Debug)]
enum GraphicsWorkerResult {
    ListSessions {
        result: Result<Vec<WslGraphicsSession>, String>,
    },
    LoadDistros {
        generation: u64,
        result: Result<Vec<WslDistro>, String>,
    },
    DetectWslg {
        generation: u64,
        distro: String,
        result: Result<WslgStatus, String>,
    },
    Start {
        generation: u64,
        result: Result<WslGraphicsSession, String>,
    },
    StartApp {
        generation: u64,
        result: Result<WslGraphicsSession, String>,
    },
    Stop {
        generation: u64,
        session_id: String,
        result: Result<(), String>,
    },
    Reconnect {
        generation: u64,
        result: Result<WslGraphicsSession, String>,
    },
    VncEvent(u64, GraphicsVncWorkerEvent),
}

fn coalesce_adjacent_graphics_frames(
    results: Vec<GraphicsWorkerResult>,
) -> Vec<GraphicsWorkerResult> {
    let mut coalesced = Vec::with_capacity(results.len());
    for result in results {
        match result {
            GraphicsWorkerResult::VncEvent(
                epoch,
                GraphicsVncWorkerEvent::Frame { session_id, frame },
            ) => {
                let latest_frame = GraphicsWorkerResult::VncEvent(
                    epoch,
                    GraphicsVncWorkerEvent::Frame { session_id, frame },
                );
                let replaces_previous = matches!(
                    (coalesced.last(), &latest_frame),
                    (
                        Some(GraphicsWorkerResult::VncEvent(prev, GraphicsVncWorkerEvent::Frame {
                            session_id: previous_session_id,
                            ..
                        })),
                        GraphicsWorkerResult::VncEvent(next, GraphicsVncWorkerEvent::Frame {
                            session_id: latest_session_id,
                            ..
                        })
                    ) if prev == next && previous_session_id == latest_session_id
                );
                if replaces_previous {
                    // A full frame supersedes only an adjacent frame from the same session.
                    let previous_frame_index = coalesced.len() - 1;
                    coalesced[previous_frame_index] = latest_frame;
                } else {
                    coalesced.push(latest_frame);
                }
            }
            other => {
                // Lifecycle boundaries stay ordered and prevent frame coalescing across them.
                coalesced.push(other);
            }
        }
    }
    coalesced
}

#[derive(Clone)]
struct GraphicsWorkerWake {
    pending: Arc<AtomicBool>,
    stopped: Arc<AtomicBool>,
    notification: Arc<Notify>,
}

impl Default for GraphicsWorkerWake {
    fn default() -> Self {
        Self {
            pending: Arc::new(AtomicBool::new(false)),
            stopped: Arc::new(AtomicBool::new(false)),
            notification: Arc::new(Notify::new()),
        }
    }
}

impl GraphicsWorkerWake {
    fn mark(&self) {
        // Notify stores one permit, while pending coalesces any burst before the UI task runs.
        self.pending.store(true, Ordering::Release);
        self.notification.notify_one();
    }

    fn take(&self) -> bool {
        self.pending.swap(false, Ordering::AcqRel)
    }

    fn stop(&self) {
        self.stopped.store(true, Ordering::Release);
        self.notification.notify_one();
    }

    fn is_stopped(&self) -> bool {
        self.stopped.load(Ordering::Acquire)
    }

    async fn wait(&self) {
        self.notification.notified().await;
    }
}

#[derive(Default)]
struct GraphicsFrameDeliveryState {
    visible: bool,
    latest: Option<(String, GraphicsVncFrame)>,
}

#[derive(Clone, Default)]
struct GraphicsFrameDeliverySlot {
    state: Arc<Mutex<GraphicsFrameDeliveryState>>,
}

impl GraphicsFrameDeliverySlot {
    fn push(&self, session_id: String, frame: GraphicsVncFrame) -> bool {
        let Ok(mut state) = self.state.lock() else {
            return false;
        };
        // Full VNC frames supersede one another before GPUI image allocation.
        state.latest = Some((session_id, frame));
        state.visible
    }

    fn set_visible(&self, visible: bool) -> Option<(String, GraphicsVncFrame)> {
        let Ok(mut state) = self.state.lock() else {
            return None;
        };
        state.visible = visible;
        if visible { state.latest.take() } else { None }
    }

    fn take_visible(&self) -> Option<(String, GraphicsVncFrame)> {
        let Ok(mut state) = self.state.lock() else {
            return None;
        };
        if state.visible {
            state.latest.take()
        } else {
            None
        }
    }

    fn clear(&self) {
        if let Ok(mut state) = self.state.lock() {
            state.latest = None;
        }
    }

    fn clear_session(&self, session_id: &str) {
        if let Ok(mut state) = self.state.lock()
            && state
                .latest
                .as_ref()
                .is_some_and(|(pending_session_id, _)| pending_session_id == session_id)
        {
            state.latest = None;
        }
    }

    #[cfg(test)]
    fn has_pending_frame(&self) -> bool {
        self.state
            .lock()
            .map(|state| state.latest.is_some())
            .unwrap_or(false)
    }
}

#[derive(Clone)]
struct GraphicsWorkerDelivery {
    sender: mpsc::Sender<GraphicsWorkerResult>,
    wake: GraphicsWorkerWake,
    frame_slot: GraphicsFrameDeliverySlot,
    epoch: u64,
}

impl GraphicsWorkerDelivery {
    fn new(sender: mpsc::Sender<GraphicsWorkerResult>) -> Self {
        Self {
            sender,
            wake: GraphicsWorkerWake::default(),
            frame_slot: GraphicsFrameDeliverySlot::default(),
            epoch: 0,
        }
    }

    fn send(&self, result: GraphicsWorkerResult) {
        match result {
            GraphicsWorkerResult::VncEvent(
                _,
                GraphicsVncWorkerEvent::Frame { session_id, frame },
            ) => {
                if self.frame_slot.push(session_id, frame) {
                    self.wake.mark();
                }
            }
            other => {
                if let GraphicsWorkerResult::VncEvent(
                    _,
                    GraphicsVncWorkerEvent::Disconnected { session_id, .. },
                ) = &other
                {
                    // A disconnect is a lifecycle boundary; never recover its preceding frame later.
                    self.frame_slot.clear_session(session_id);
                }
                // Publish before waking so the foreground task observes the queued result.
                if self.sender.send(other).is_ok() {
                    self.wake.mark();
                }
            }
        }
    }
}

/// Owns WSL graphics sessions, VNC input, workers, and delivery lifecycle.
pub struct GraphicsWorkspaceEntity {
    distros: Vec<WslDistro>,
    sessions: Vec<WslGraphicsSession>,
    wslg_statuses: HashMap<String, WslgStatus>,
    selected_distro: Option<String>,
    launch_mode: GraphicsLaunchMode,
    app_command: String,
    status: GraphicsStatus,
    error: Option<String>,
    loading: bool,
    generation: u64,
    reconnect_task: Option<tokio::task::JoinHandle<()>>,
    focused_input: Option<GraphicsInput>,
    session: Option<WslGraphicsSession>,
    vnc_session_id: Option<String>,
    vnc_input: Option<tokio::sync::mpsc::Sender<GraphicsVncInput>>,
    vnc_stop: Option<tokio::sync::oneshot::Sender<()>>,
    vnc_size: Option<(u32, u32)>,
    vnc_render_image: Option<Arc<RenderImage>>,
    vnc_retired_images: Vec<Arc<RenderImage>>,
    vnc_geometry: SharedGraphicsVncGeometry,
    vnc_button_mask: u8,
    worker_delivery: GraphicsWorkerDelivery,
    worker_rx: mpsc::Receiver<GraphicsWorkerResult>,
    backend: Arc<oxideterm_wsl_graphics::WslGraphicsState>,
    runtime: Arc<tokio::runtime::Runtime>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GraphicsWorkspaceEvent {
    WorkerResultsReady,
}

impl GraphicsWorkspaceEntity {
    pub fn new(
        backend: Arc<oxideterm_wsl_graphics::WslGraphicsState>,
        runtime: Arc<tokio::runtime::Runtime>,
        cx: &mut Context<Self>,
    ) -> Self {
        let (worker_tx, worker_rx) = mpsc::channel();
        let worker_delivery = GraphicsWorkerDelivery::new(worker_tx);
        let entity = Self {
            distros: Vec::new(),
            sessions: Vec::new(),
            wslg_statuses: HashMap::new(),
            selected_distro: None,
            launch_mode: GraphicsLaunchMode::Desktop,
            app_command: String::new(),
            status: GraphicsStatus::Idle,
            error: None,
            loading: false,
            generation: 0,
            reconnect_task: None,
            focused_input: None,
            session: None,
            vnc_session_id: None,
            vnc_input: None,
            vnc_stop: None,
            vnc_size: None,
            vnc_render_image: None,
            vnc_retired_images: Vec::new(),
            vnc_geometry: SharedGraphicsVncGeometry::default(),
            vnc_button_mask: 0,
            worker_delivery,
            worker_rx,
            backend,
            runtime,
        };
        entity.schedule_worker_delivery(cx);
        entity
    }

    pub fn focused_input(&self) -> Option<GraphicsInput> {
        self.focused_input
    }

    pub fn input_value(&self, input: GraphicsInput) -> &str {
        match input {
            GraphicsInput::AppCommand => &self.app_command,
        }
    }

    pub fn clear_input_focus(&mut self, cx: &mut Context<Self>) -> bool {
        let changed = self.focused_input.take().is_some();
        if changed {
            cx.notify();
        }
        changed
    }

    pub fn replace_input(
        &mut self,
        input: GraphicsInput,
        replacement_range: Option<std::ops::Range<usize>>,
        text: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.focused_input != Some(input) {
            return false;
        }
        match input {
            GraphicsInput::AppCommand => {
                replace_utf16(&mut self.app_command, replacement_range, text);
            }
        }
        cx.notify();
        true
    }
}

impl Drop for GraphicsWorkspaceEntity {
    fn drop(&mut self) {
        if let Some(task) = self.reconnect_task.take() {
            task.abort();
        }
        // Stop the foreground waiter even if background producers still hold sender clones.
        self.worker_delivery.wake.stop();
    }
}

impl GraphicsWorkspaceEntity {
    pub fn drain_worker_results(&mut self, cx: &mut Context<Self>) -> Vec<Arc<RenderImage>> {
        let drain = delivery::drain_channel(&self.worker_rx, GRAPHICS_WORKER_DELIVERY_BUDGET);
        let mut changed = false;
        for result in coalesce_adjacent_graphics_frames(drain.items) {
            match result {
                GraphicsWorkerResult::ListSessions { result } => {
                    if let Ok(mut sessions) = result {
                        sessions.sort_by(|left, right| {
                            left.distro
                                .cmp(&right.distro)
                                .then_with(|| left.desktop_name.cmp(&right.desktop_name))
                                .then_with(|| left.id.cmp(&right.id))
                        });
                        self.sessions = sessions;
                        changed = true;
                    }
                }
                GraphicsWorkerResult::LoadDistros { generation, result } => {
                    if generation != self.generation {
                        continue;
                    }
                    self.loading = false;
                    match result {
                        Ok(distros) => {
                            self.error = None;
                            self.distros = distros;
                            if self.selected_distro.is_none() {
                                self.selected_distro = self
                                    .distros
                                    .iter()
                                    .find(|distro| distro.is_default)
                                    .or_else(|| self.distros.first())
                                    .map(|distro| distro.name.clone());
                            }
                            self.start_wslg_detection(generation);
                            self.load_sessions();
                        }
                        Err(error) => {
                            self.error = Some(normalize_graphics_error(error));
                            self.distros.clear();
                        }
                    }
                    changed = true;
                }
                GraphicsWorkerResult::DetectWslg {
                    generation,
                    distro,
                    result,
                } => {
                    if generation != self.generation {
                        continue;
                    }
                    if let Ok(status) = result {
                        self.wslg_statuses.insert(distro, status);
                        changed = true;
                    }
                }
                GraphicsWorkerResult::Start { generation, result }
                | GraphicsWorkerResult::StartApp { generation, result } => {
                    if generation != self.generation {
                        continue;
                    }
                    match result {
                        Ok(session) => {
                            self.reset_vnc_viewer(true);
                            self.error = None;
                            self.status = GraphicsStatus::Starting;
                            self.session = Some(session);
                            self.load_sessions();
                        }
                        Err(error) => {
                            self.reset_vnc_viewer(true);
                            self.status = GraphicsStatus::Error;
                            self.error = Some(normalize_graphics_error(error));
                            self.session = None;
                        }
                    }
                    changed = true;
                }
                GraphicsWorkerResult::Stop {
                    generation,
                    session_id,
                    result,
                } => {
                    if generation != self.generation {
                        continue;
                    }
                    if self
                        .session
                        .as_ref()
                        .is_none_or(|session| session.id == session_id)
                    {
                        self.session = None;
                        self.reset_vnc_viewer(true);
                        self.status = GraphicsStatus::Idle;
                        self.load_sessions();
                    }
                    if let Err(error) = result {
                        self.error = Some(normalize_graphics_error(error));
                    }
                    changed = true;
                }
                GraphicsWorkerResult::Reconnect { generation, result } => {
                    if generation != self.generation {
                        continue;
                    }
                    self.reconnect_task = None;
                    match result {
                        Ok(session) => {
                            self.reset_vnc_viewer(true);
                            self.error = None;
                            self.status = GraphicsStatus::Starting;
                            self.session = Some(session);
                            self.load_sessions();
                        }
                        Err(error) => {
                            self.reset_vnc_viewer(true);
                            self.status = GraphicsStatus::Error;
                            self.error = Some(normalize_graphics_error(error));
                        }
                    }
                    changed = true;
                }
                GraphicsWorkerResult::VncEvent(epoch, event) => {
                    if epoch == self.worker_delivery.epoch {
                        changed |= self.apply_vnc_event(event);
                    }
                }
            }
        }
        if let Some((session_id, frame)) = self.worker_delivery.frame_slot.take_visible() {
            changed |= self.apply_vnc_frame(session_id, frame);
        }
        if changed {
            self.ensure_vnc_worker();
            cx.notify();
        }
        if drain.outcome.backlog_remaining {
            self.worker_delivery.wake.mark();
        }
        std::mem::take(&mut self.vnc_retired_images)
    }

    fn schedule_worker_delivery(&self, cx: &mut Context<Self>) {
        let worker_wake = self.worker_delivery.wake.clone();
        cx.spawn(async move |entity, cx| {
            loop {
                worker_wake.wait().await;
                if worker_wake.is_stopped() {
                    break;
                }
                if !worker_wake.take() {
                    continue;
                }
                if entity
                    .update(cx, |_graphics, cx| {
                        // The registry retains this typed notification until a
                        // current native window can release retired image entries.
                        cx.emit(GraphicsWorkspaceEvent::WorkerResultsReady);
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
    }
}

impl gpui::EventEmitter<GraphicsWorkspaceEvent> for GraphicsWorkspaceEntity {}
impl GraphicsWorkspaceEntity {
    pub fn set_surface_visible(&mut self, visible: bool, cx: &mut Context<Self>) -> bool {
        let pending_frame = self.worker_delivery.frame_slot.set_visible(visible);
        let Some((session_id, frame)) = pending_frame else {
            return false;
        };
        // Visibility resumes only presentation; the session and VNC worker survive hiding.
        let changed = self.apply_vnc_frame(session_id, frame);
        if changed {
            cx.notify();
        }
        changed
    }

    fn start_graphics_load_if_needed(&mut self, force: bool) {
        if self.reconnect_task.is_some() || self.loading || (!force && !self.distros.is_empty()) {
            return;
        }
        self.generation = self.generation.saturating_add(1);
        let generation = self.generation;
        self.loading = true;
        self.error = None;
        let delivery = self.worker_delivery.clone();
        self.runtime.spawn(async move {
            let result = wsl::list_distros().map_err(|error| error.to_string());
            delivery.send(GraphicsWorkerResult::LoadDistros { generation, result });
        });
    }

    fn load_sessions(&self) {
        let delivery = self.worker_delivery.clone();
        let backend = self.backend.clone();
        self.runtime.spawn(async move {
            let result = Ok::<_, String>(backend.list_sessions().await);
            delivery.send(GraphicsWorkerResult::ListSessions { result });
        });
    }

    fn start_wslg_detection(&self, generation: u64) {
        for distro in self.distros.iter().filter(|distro| distro.is_running) {
            let delivery = self.worker_delivery.clone();
            let backend = self.backend.clone();
            let distro_name = distro.name.clone();
            self.runtime.spawn(async move {
                let result = backend
                    .detect_wslg(&distro_name)
                    .await
                    .map_err(|error| error.to_string());
                delivery.send(GraphicsWorkerResult::DetectWslg {
                    generation,
                    distro: distro_name,
                    result,
                });
            });
        }
    }

    fn start_graphics_desktop(&mut self, distro: String, cx: &mut Context<Self>) {
        if self.status == GraphicsStatus::Starting {
            return;
        }
        self.generation = self.generation.saturating_add(1);
        let generation = self.generation;
        self.status = GraphicsStatus::Starting;
        self.error = None;
        self.session = None;
        self.reset_vnc_viewer(true);
        let delivery = self.worker_delivery.clone();
        let backend = self.backend.clone();
        self.runtime.spawn(async move {
            let result = backend
                .start_desktop(distro)
                .await
                .map_err(|error| error.to_string());
            delivery.send(GraphicsWorkerResult::Start { generation, result });
        });
        cx.notify();
    }

    fn start_graphics_app(&mut self, cx: &mut Context<Self>) {
        if self.status == GraphicsStatus::Starting {
            return;
        }
        let Some(distro) = self.selected_distro.clone() else {
            return;
        };
        let argv = split_graphics_app_command(&self.app_command);
        if argv.is_empty() {
            return;
        }
        self.generation = self.generation.saturating_add(1);
        let generation = self.generation;
        self.status = GraphicsStatus::Starting;
        self.error = None;
        self.session = None;
        self.reset_vnc_viewer(true);
        let delivery = self.worker_delivery.clone();
        let backend = self.backend.clone();
        self.runtime.spawn(async move {
            let result = backend
                .start_app(distro, argv, None, None)
                .await
                .map_err(|error| error.to_string());
            delivery.send(GraphicsWorkerResult::StartApp { generation, result });
        });
        cx.notify();
    }

    pub fn shutdown_graphics_session(&mut self, cx: &mut Context<Self>) {
        if let Some(task) = self.reconnect_task.take() {
            task.abort();
        }
        self.generation = self.generation.saturating_add(1);
        self.status = GraphicsStatus::Disconnected;
        self.loading = false;
        let Some(session_id) = self.session.as_ref().map(|session| session.id.clone()) else {
            self.reset_vnc_viewer(true);
            cx.notify();
            return;
        };
        let generation = self.generation;
        self.reset_vnc_viewer(true);
        let delivery = self.worker_delivery.clone();
        let backend = self.backend.clone();
        self.runtime.spawn(async move {
            let result = backend
                .stop(&session_id)
                .await
                .map_err(|error| error.to_string());
            delivery.send(GraphicsWorkerResult::Stop {
                generation,
                session_id,
                result,
            });
        });
        cx.notify();
    }

    fn stop_graphics_session(&mut self, cx: &mut Context<Self>) {
        if self.session.is_some() {
            self.shutdown_graphics_session(cx);
        } else {
            self.status = GraphicsStatus::Idle;
            self.error = None;
            self.reset_vnc_viewer(true);
            cx.notify();
        }
    }

    fn stop_graphics_session_id(&mut self, session_id: String, cx: &mut Context<Self>) {
        if self
            .session
            .as_ref()
            .is_some_and(|session| session.id == session_id)
        {
            self.shutdown_graphics_session(cx);
            return;
        }
        let delivery = self.worker_delivery.clone();
        let backend = self.backend.clone();
        self.runtime.spawn(async move {
            let result = backend
                .stop(&session_id)
                .await
                .map_err(|error| error.to_string());
            delivery.send(GraphicsWorkerResult::ListSessions {
                result: result.map(|_| Vec::new()),
            });
            let sessions = backend.list_sessions().await;
            delivery.send(GraphicsWorkerResult::ListSessions {
                result: Ok(sessions),
            });
        });
        cx.notify();
    }

    fn reconnect_graphics_session(&mut self, cx: &mut Context<Self>) {
        let Some(session_id) = self.session.as_ref().map(|session| session.id.clone()) else {
            return;
        };
        self.reconnect_graphics_session_id(session_id, cx);
    }

    fn reconnect_graphics_session_id(&mut self, session_id: String, cx: &mut Context<Self>) {
        if self.reconnect_task.is_some() {
            return;
        }
        self.loading = false;
        self.generation = self.generation.saturating_add(1);
        let generation = self.generation;
        self.status = GraphicsStatus::Starting;
        self.error = None;
        self.reset_vnc_viewer(true);
        let delivery = self.worker_delivery.clone();
        let backend = self.backend.clone();
        self.reconnect_task = Some(self.runtime.spawn(async move {
            let result = backend
                .reconnect(&session_id)
                .await
                .map_err(|error| error.to_string());
            delivery.send(GraphicsWorkerResult::Reconnect { generation, result });
        }));
        cx.notify();
    }

    fn apply_vnc_event(&mut self, event: GraphicsVncWorkerEvent) -> bool {
        match event {
            GraphicsVncWorkerEvent::Connected { session_id } => {
                if !self.session_matches(&session_id) {
                    return false;
                }
                self.status = GraphicsStatus::Active;
                self.error = None;
                true
            }
            GraphicsVncWorkerEvent::Frame { session_id, frame } => {
                self.apply_vnc_frame(session_id, frame)
            }
            GraphicsVncWorkerEvent::Disconnected { session_id, reason } => {
                if !self.session_matches(&session_id) {
                    return false;
                }
                self.vnc_session_id = None;
                self.vnc_input = None;
                self.vnc_stop = None;
                self.vnc_button_mask = 0;
                self.vnc_size = None;
                self.worker_delivery.frame_slot.clear();
                let old_image = self.vnc_render_image.take();
                self.retire_vnc_image(old_image);
                if let Some(reason) = reason {
                    self.status = GraphicsStatus::Error;
                    self.error = Some(normalize_graphics_error(reason));
                } else {
                    self.status = GraphicsStatus::Disconnected;
                }
                true
            }
        }
    }

    fn apply_vnc_frame(&mut self, session_id: String, frame: GraphicsVncFrame) -> bool {
        if !self.session_matches(&session_id) {
            return false;
        }
        self.vnc_size = Some((frame.width, frame.height));
        if let Some(render_image) = canvas::render_image(frame) {
            let old_image = self.vnc_render_image.replace(render_image);
            self.retire_vnc_image(old_image);
        }
        self.status = GraphicsStatus::Active;
        self.error = None;
        true
    }

    fn retire_vnc_image(&mut self, image: Option<Arc<RenderImage>>) {
        if let Some(image) = image {
            self.vnc_retired_images.push(image);
            // Wake the entity-owned cleanup path even when retirement came from a UI action.
            self.worker_delivery.wake.mark();
        }
    }

    fn session_matches(&self, session_id: &str) -> bool {
        self.session
            .as_ref()
            .is_some_and(|session| session.id == session_id)
    }

    fn reset_vnc_viewer(&mut self, clear_frame: bool) {
        // The native VNC worker is a viewer concern: the WSL graphics crate owns
        // VNC/server processes, while GPUI owns the client connection and input
        // routing. Always stop the viewer before switching sessions.
        if let Some(stop) = self.vnc_stop.take() {
            let _ = stop.send(());
        }
        if self.vnc_session_id.is_some() {
            let delivery = &mut self.worker_delivery;
            delivery.epoch = delivery.epoch.wrapping_add(1);
            let visible = delivery
                .frame_slot
                .state
                .lock()
                .is_ok_and(|state| state.visible);
            delivery.frame_slot = GraphicsFrameDeliverySlot::default();
            delivery.frame_slot.set_visible(visible);
        }
        self.vnc_session_id = None;
        self.vnc_input = None;
        self.vnc_button_mask = 0;
        self.vnc_geometry.clear();
        if clear_frame {
            self.worker_delivery.frame_slot.clear();
            self.vnc_size = None;
            let image = self.vnc_render_image.take();
            self.retire_vnc_image(image);
        }
    }

    fn ensure_vnc_worker(&mut self) {
        if self.reconnect_task.is_some() {
            return;
        }
        let Some(session) = self.session.clone() else {
            self.reset_vnc_viewer(true);
            return;
        };
        // A failed or closed viewer stays disconnected until an explicit reconnect.
        if !matches!(
            self.status,
            GraphicsStatus::Starting | GraphicsStatus::Active
        ) {
            return;
        }
        if self.vnc_session_id.as_deref() == Some(session.id.as_str()) && self.vnc_input.is_some() {
            return;
        }

        self.reset_vnc_viewer(true);
        let (input_tx, input_rx) = tokio::sync::mpsc::channel(512);
        let (stop_tx, stop_rx) = tokio::sync::oneshot::channel();
        let event_delivery = self.worker_delivery.clone();
        let session_id = session.id.clone();
        let vnc_port = session.vnc_port;
        self.vnc_session_id = Some(session_id.clone());
        self.vnc_input = Some(input_tx);
        self.vnc_stop = Some(stop_tx);
        self.runtime.spawn(async move {
            let demand = event_delivery.frame_slot.clone();
            run_graphics_vnc_worker(
                session_id,
                vnc_port,
                input_rx,
                move || {
                    demand
                        .state
                        .lock()
                        .is_ok_and(|s| s.visible && s.latest.is_none())
                },
                stop_rx,
                move |event| {
                    event_delivery
                        .send(GraphicsWorkerResult::VncEvent(event_delivery.epoch, event));
                },
            )
            .await;
        });
    }

    fn send_vnc_input(&mut self, input: GraphicsVncInput) -> bool {
        let Some(sender) = &self.vnc_input else {
            return false;
        };
        if sender.try_send(input).is_ok() {
            return true;
        }
        // Do not continue a session after losing a key-up or button transition.
        self.vnc_input.take();
        false
    }

    fn send_vnc_pointer(
        &mut self,
        position: Point<Pixels>,
        button_update: Option<(MouseButton, bool)>,
    ) -> bool {
        let Some((x, y)) = self.vnc_geometry.pointer(position) else {
            return false;
        };
        if let Some((button, pressed)) = button_update {
            let mask = vnc_button_mask(button);
            if pressed {
                self.vnc_button_mask |= mask;
            } else {
                self.vnc_button_mask &= !mask;
            }
        }
        self.send_vnc_input(GraphicsVncInput::Pointer {
            x,
            y,
            buttons: self.vnc_button_mask,
        })
    }

    fn send_vnc_scroll(&mut self, position: Point<Pixels>, delta: &gpui::ScrollDelta) {
        let Some((x, y)) = self.vnc_geometry.pointer(position) else {
            return;
        };
        for mask in vnc_scroll_masks(delta) {
            let _ = self.send_vnc_input(GraphicsVncInput::Pointer {
                x,
                y,
                buttons: self.vnc_button_mask | mask,
            });
            let _ = self.send_vnc_input(GraphicsVncInput::Pointer {
                x,
                y,
                buttons: self.vnc_button_mask,
            });
        }
    }
}

fn split_graphics_app_command(command: &str) -> Vec<String> {
    command
        .split_whitespace()
        .filter(|part| !part.is_empty())
        .map(ToOwned::to_owned)
        .collect()
}

fn normalize_graphics_error(error: String) -> String {
    if error.contains("only available on Windows")
        || error == WslGraphicsError::UnsupportedPlatform.to_string()
    {
        WSL_GRAPHICS_UNAVAILABLE.to_string()
    } else {
        error
    }
}

pub enum GraphicsKeyResult {
    Ignored,
    Handled,
    Escape,
    Backspace { command_changed: bool },
}

impl GraphicsWorkspaceEntity {
    pub fn open(&mut self, cx: &mut Context<Self>) {
        self.start_graphics_load_if_needed(false);
        self.load_sessions();
        cx.notify();
    }
    pub fn focus_command(&mut self, cx: &mut Context<Self>) {
        self.focused_input = Some(GraphicsInput::AppCommand);
        cx.notify();
    }
    pub fn handle_key(
        &mut self,
        event: &KeyDownEvent,
        cx: &mut Context<Self>,
    ) -> GraphicsKeyResult {
        if self.session.is_some()
            && self.focused_input.is_none()
            && let Some(keysym) =
                graphics_vnc_keysyms(&event.keystroke.key, event.keystroke.key_char.as_deref())
        {
            // The host only routes key-down events, so VNC needs both edges here.
            self.send_vnc_input(GraphicsVncInput::Key { keysym, down: true });
            self.send_vnc_input(GraphicsVncInput::Key {
                keysym,
                down: false,
            });
            return GraphicsKeyResult::Handled;
        }
        if self.focused_input != Some(GraphicsInput::AppCommand)
            || event.keystroke.modifiers.platform
        {
            return GraphicsKeyResult::Ignored;
        }
        match event.keystroke.key.as_str() {
            "enter" => self.start_graphics_app(cx),
            "escape" => {
                self.clear_input_focus(cx);
                return GraphicsKeyResult::Escape;
            }
            "backspace" => {
                let command_changed = self.app_command.pop().is_some();
                if command_changed {
                    cx.notify();
                }
                return GraphicsKeyResult::Backspace { command_changed };
            }
            _ => {}
        }
        GraphicsKeyResult::Handled
    }
}
