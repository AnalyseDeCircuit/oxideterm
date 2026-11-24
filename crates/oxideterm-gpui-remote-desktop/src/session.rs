// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    RemoteDesktopFrameApplyStats, RemoteDesktopMappedPoint, RemoteDesktopViewState,
    SharedRemoteDesktopGeometry,
    resize::*,
    worker::{RemoteDesktopWorkerDelivery, RemoteDesktopWorkerOwner, RemoteDesktopWorkerWake},
};
#[cfg(test)]
use gpui::Render;
use gpui::{
    AnyWindowHandle, App, ClipboardEntry, ClipboardItem, Context, Entity, ImageFormat,
    KeyDownEvent, KeyUpEvent, Pixels, Point, Rgba, SharedString, Subscription, Task, Timer, Window,
    div, prelude::*, px, rgb, rgba,
};
#[cfg(test)]
use oxideterm_remote_desktop::builtin_preview_provider_registry;
use oxideterm_remote_desktop::{
    NegotiatedCapabilities, NegotiatedCapabilityStatus, RemoteDesktopClipboardData,
    RemoteDesktopClipboardFormat, RemoteDesktopConnectionProfile, RemoteDesktopEndpoint,
    RemoteDesktopErrorCategory, RemoteDesktopFileConflictPolicy,
    RemoteDesktopFileTransferFailureKind, RemoteDesktopFrameDeliverySlot, RemoteDesktopHelperEvent,
    RemoteDesktopHelperRequest, RemoteDesktopKey, RemoteDesktopKeyState, RemoteDesktopLockKeys,
    RemoteDesktopMonitor, RemoteDesktopMonitorLayout, RemoteDesktopMonitorOrientation,
    RemoteDesktopMouseButton, RemoteDesktopMouseButtonState, RemoteDesktopPointerMode,
    RemoteDesktopProtocol, RemoteDesktopProviderManifest, RemoteDesktopRemoteFileEntry,
    RemoteDesktopRemoteFileKind, RemoteDesktopSecret, RemoteDesktopSessionStatus,
    RemoteDesktopSize, RemoteDesktopWheelDelta,
};
use oxideterm_theme::ThemeTokens;
use oxideterm_workspace::{TabId, delivery};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};
use zeroize::Zeroizing;

mod certificate;
mod clipboard;
mod input;
mod interaction;
mod lifecycle;
mod panel;
mod public_mcp;
mod vendor_files;

pub use certificate::{RemoteDesktopCertificateAcceptance, RemoteDesktopCertificateChallengeState};
use clipboard::*;
use input::*;
pub use input::{DesktopShortcutMatcher, desktop_shortcut_matches};
pub use interaction::remote_desktop_keyboard_capture;
pub use panel::{DesktopWindowAction, RemoteDesktopPanelView};
pub use public_mcp::RemoteDesktopPublicClipboardSnapshot;
use vendor_files::*;

const REMOTE_DESKTOP_SCROLL_LINE: f32 = 38.0;
const REMOTE_DESKTOP_INITIAL_LAYOUT_PROBE_INTERVAL: Duration = Duration::from_millis(16);
const REMOTE_DESKTOP_INITIAL_LAYOUT_PROBE_TICKS: usize = 120;
const REMOTE_DESKTOP_RESIZE_DEBOUNCE: Duration = Duration::from_millis(120);
const REMOTE_DESKTOP_RESIZE_MENU_WIDTH: f32 = 240.0;
const REMOTE_DESKTOP_RESIZE_MENU_GAP: f32 = 4.0;
const REMOTE_DESKTOP_RESIZE_MENU_VIEWPORT_PADDING: f32 = 8.0;
const REMOTE_DESKTOP_COMMON_RESOLUTIONS: [RemoteDesktopSize; 5] = [
    RemoteDesktopSize {
        width: 1280,
        height: 720,
    },
    RemoteDesktopSize {
        width: 1366,
        height: 768,
    },
    RemoteDesktopSize {
        width: 1920,
        height: 1080,
    },
    RemoteDesktopSize {
        width: 2560,
        height: 1440,
    },
    RemoteDesktopSize {
        width: 3840,
        height: 2160,
    },
];
const REMOTE_DESKTOP_SCROLL_PIXEL_STEP: f32 = 120.0;
const REMOTE_DESKTOP_DELIVERY_BUDGET: delivery::DeliveryBudget =
    delivery::DeliveryBudget::new(64, Duration::from_millis(4));
const REMOTE_DESKTOP_FRAME_READY_DRAIN_LIMIT: usize = 32;
const REMOTE_DESKTOP_FRAME_READY_DRAIN_BUDGET: Duration = Duration::from_millis(6);
const REMOTE_DESKTOP_DIAGNOSTICS_ENV: &str = "OXIDETERM_REMOTE_DESKTOP_DIAGNOSTICS";
const REMOTE_DESKTOP_AUTOMATIC_RECONNECT_DELAYS: [Duration; 4] = [
    Duration::from_secs(1),
    Duration::from_secs(2),
    Duration::from_secs(5),
    Duration::from_secs(10),
];

fn remote_desktop_automatic_reconnect_delay(attempt: usize) -> Duration {
    REMOTE_DESKTOP_AUTOMATIC_RECONNECT_DELAYS
        .get(attempt)
        .copied()
        .unwrap_or_else(|| {
            REMOTE_DESKTOP_AUTOMATIC_RECONNECT_DELAYS
                .last()
                .copied()
                .unwrap_or(Duration::ZERO)
        })
}

fn remote_desktop_network_failure_allows_automatic_reconnect(
    has_connected: bool,
    category: Option<RemoteDesktopErrorCategory>,
) -> bool {
    // Initial setup, authentication, protocol, and dependency failures need a
    // user decision. Only a network failure after a proven session is retried.
    has_connected && category == Some(RemoteDesktopErrorCategory::Network)
}

pub fn remote_desktop_tab_visible(main_tab_visible: bool, detached_tab_visible: bool) -> bool {
    main_tab_visible || detached_tab_visible
}

fn remote_desktop_resolution_label(size: RemoteDesktopSize) -> String {
    format!("{} × {}", size.width, size.height)
}

pub(super) enum RemoteDesktopDeliveryIntent {
    CredentialsRequired { generation: u64 },
    ClipboardTransferFailed,
    VncFileTransferCompleted,
    VncFileTransferFailed(RemoteDesktopFileTransferFailureKind),
}

pub(super) struct RemoteDesktopDeliveryOutcome {
    changed: bool,
    backlog_remaining: bool,
    intents: Vec<RemoteDesktopDeliveryIntent>,
}

#[cfg(test)]
mod visibility_tests {
    use super::{
        REMOTE_DESKTOP_AUTOMATIC_RECONNECT_DELAYS, remote_desktop_automatic_reconnect_delay,
        remote_desktop_network_failure_allows_automatic_reconnect,
    };
    use oxideterm_remote_desktop::RemoteDesktopErrorCategory;

    #[test]
    fn automatic_reconnect_backoff_caps_at_the_last_delay() {
        assert_eq!(
            remote_desktop_automatic_reconnect_delay(0),
            REMOTE_DESKTOP_AUTOMATIC_RECONNECT_DELAYS[0]
        );
        assert_eq!(
            remote_desktop_automatic_reconnect_delay(usize::MAX),
            *REMOTE_DESKTOP_AUTOMATIC_RECONNECT_DELAYS.last().unwrap()
        );
    }

    #[test]
    fn automatic_reconnect_requires_an_established_network_session() {
        assert!(remote_desktop_network_failure_allows_automatic_reconnect(
            true,
            Some(RemoteDesktopErrorCategory::Network)
        ));
        assert!(!remote_desktop_network_failure_allows_automatic_reconnect(
            false,
            Some(RemoteDesktopErrorCategory::Network)
        ));
        assert!(!remote_desktop_network_failure_allows_automatic_reconnect(
            true,
            Some(RemoteDesktopErrorCategory::Authentication)
        ));
        assert!(!remote_desktop_network_failure_allows_automatic_reconnect(
            true,
            Some(RemoteDesktopErrorCategory::Unknown)
        ));
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct RemoteDesktopRenderDiagnostics {
    batches: u64,
    events_drained: u64,
    drain_budget_hits: u64,
    full_frames: u64,
    frame_updates: u64,
    dirty_updates_applied: u64,
    dirty_updates_rejected: u64,
    full_update_recoveries: u64,
    corrupted_frames: u64,
    first_trace_id: Option<u64>,
    last_trace_id: Option<u64>,
    dirty_rect_pixels: u64,
    dirty_frame_pixels: u64,
    pending_texture_updates: u64,
    pending_texture_upload_bytes: u64,
    dirty_tiles_refreshed: u64,
    frame_tiles_created: u64,
    retired_images: u64,
    total_apply_micros: u64,
    max_apply_micros: u64,
}

impl RemoteDesktopRenderDiagnostics {
    fn record_batch(
        &mut self,
        drained_events: usize,
        budget_hit: bool,
        apply_elapsed: Duration,
        apply_stats: RemoteDesktopFrameApplyStats,
        retired_images: usize,
    ) {
        self.batches = self.batches.saturating_add(1);
        self.events_drained = self.events_drained.saturating_add(drained_events as u64);
        if budget_hit {
            self.drain_budget_hits = self.drain_budget_hits.saturating_add(1);
        }
        self.full_frames = self
            .full_frames
            .saturating_add(apply_stats.full_frames as u64);
        self.frame_updates = self
            .frame_updates
            .saturating_add(apply_stats.frame_updates as u64);
        self.dirty_updates_applied = self
            .dirty_updates_applied
            .saturating_add(apply_stats.dirty_updates_applied as u64);
        self.dirty_updates_rejected = self
            .dirty_updates_rejected
            .saturating_add(apply_stats.dirty_updates_rejected as u64);
        self.full_update_recoveries = self
            .full_update_recoveries
            .saturating_add(apply_stats.full_update_recoveries as u64);
        self.corrupted_frames = self
            .corrupted_frames
            .saturating_add(apply_stats.corrupted_frames as u64);
        if self.first_trace_id.is_none() {
            self.first_trace_id = apply_stats.first_trace_id;
        }
        if apply_stats.last_trace_id.is_some() {
            self.last_trace_id = apply_stats.last_trace_id;
        }
        self.dirty_rect_pixels = self
            .dirty_rect_pixels
            .saturating_add(apply_stats.dirty_rect_pixels);
        self.dirty_frame_pixels = self
            .dirty_frame_pixels
            .saturating_add(apply_stats.dirty_frame_pixels);
        self.pending_texture_updates = apply_stats.pending_texture_updates as u64;
        self.pending_texture_upload_bytes = apply_stats.pending_texture_upload_bytes as u64;
        self.dirty_tiles_refreshed = self
            .dirty_tiles_refreshed
            .saturating_add(apply_stats.dirty_tiles_refreshed as u64);
        self.frame_tiles_created = self
            .frame_tiles_created
            .saturating_add(apply_stats.frame_tiles_created as u64);
        self.retired_images = self.retired_images.saturating_add(retired_images as u64);
        let apply_micros = duration_micros_u64(apply_elapsed);
        self.total_apply_micros = self.total_apply_micros.saturating_add(apply_micros);
        self.max_apply_micros = self.max_apply_micros.max(apply_micros);
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct RemoteDesktopModifierState {
    // GPUI key events carry aggregate modifier state; mirror that state so the
    // helper can correct missed platform modifier key transitions.
    shift: bool,
    ctrl: bool,
    alt: bool,
    meta: bool,
}

impl RemoteDesktopModifierState {
    fn from_gpui(modifiers: gpui::Modifiers) -> Self {
        Self {
            shift: modifiers.shift,
            ctrl: modifiers.control,
            alt: modifiers.alt,
            meta: modifiers.platform,
        }
    }
}

enum RemoteDesktopPublicClipboard {
    Text(Zeroizing<String>),
    Image {
        format: RemoteDesktopClipboardFormat,
        bytes: Zeroizing<Vec<u8>>,
    },
}

pub fn remote_desktop_audit_context(
    profile: &RemoteDesktopConnectionProfile,
) -> Option<oxideterm_audit::AuditContext> {
    oxideterm_audit::AuditContext::current_request()
        .or_else(oxideterm_audit::AuditContext::current)
        .map(|mut context| {
            if context.source == oxideterm_audit::AuditSource::Application {
                context.source = oxideterm_audit::AuditSource::User;
            }
            context.session(
                profile.protocol.provider_id(),
                &format!("{}:{}", profile.endpoint.host, profile.endpoint.port),
            )
        })
}

pub fn desktop_connection_audit(
    context: Option<&oxideterm_audit::AuditContext>,
    action: &str,
    source: Option<oxideterm_audit::AuditSource>,
) -> Option<oxideterm_audit::AuditOperation> {
    context.map(|context| {
        let mut context = context.clone();
        if let Some(source) = source {
            context.source = source;
            context.agent_id = None;
        }
        let mut audit = context.operation(oxideterm_audit::AuditCategory::Connection, action, None);
        let mcp = context.source == oxideterm_audit::AuditSource::Mcp;
        audit.authorization(
            if mcp {
                oxideterm_audit::AuditAuthorization::Approved
            } else {
                oxideterm_audit::AuditAuthorization::NotRequired
            },
            mcp.then_some("mcp_client_policy"),
        );
        audit
    })
}

pub struct RemoteDesktopSshTunnelLease {
    audit_context: Option<oxideterm_audit::AuditContext>,
    connect_audit: Option<oxideterm_audit::AuditOperation>,
    cleanup: Option<Box<dyn FnOnce() + Send>>,
}

pub struct PendingRemoteDesktopSshTunnel {
    audit_context: Option<oxideterm_audit::AuditContext>,
    connect_audit: Option<oxideterm_audit::AuditOperation>,
    cleanup: Option<Box<dyn FnOnce() + Send>>,
    worker: Option<tokio::task::JoinHandle<Result<RemoteDesktopEndpoint, String>>>,
}

impl PendingRemoteDesktopSshTunnel {
    pub fn new(
        cleanup: impl FnOnce() + Send + 'static,
        worker: tokio::task::JoinHandle<Result<RemoteDesktopEndpoint, String>>,
        audit_context: Option<oxideterm_audit::AuditContext>,
        connect_audit: Option<oxideterm_audit::AuditOperation>,
    ) -> Self {
        Self {
            audit_context,
            connect_audit,
            cleanup: Some(Box::new(cleanup)),
            worker: Some(worker),
        }
    }

    pub async fn finish(
        mut self,
    ) -> Result<(RemoteDesktopEndpoint, RemoteDesktopSshTunnelLease), String> {
        // Retain the handle while awaiting so cancellation of this future
        // still aborts setup through the pending owner's Drop implementation.
        let worker = self
            .worker
            .as_mut()
            .expect("pending remote desktop tunnel owns one worker");
        let endpoint = match worker
            .await
            .map_err(|error| error.to_string())
            .and_then(|result| result)
        {
            Ok(endpoint) => endpoint,
            Err(error) => {
                if let Some(audit) = self.connect_audit.take() {
                    audit.finish(
                        oxideterm_audit::AuditOutcome::Failed,
                        oxideterm_audit::AuditEvidence::Protocol,
                        None,
                        None,
                    );
                }
                return Err(error);
            }
        };
        let lease = RemoteDesktopSshTunnelLease {
            cleanup: self.cleanup.take(),
            audit_context: self.audit_context.take(),
            connect_audit: self.connect_audit.take(),
        };
        Ok((endpoint, lease))
    }
}

impl Drop for PendingRemoteDesktopSshTunnel {
    fn drop(&mut self) {
        if let Some(audit) = self.connect_audit.take() {
            audit.finish(
                oxideterm_audit::AuditOutcome::Cancelled,
                oxideterm_audit::AuditEvidence::Lifecycle,
                None,
                None,
            );
        }
        if let Some(worker) = self.worker.take() {
            worker.abort();
        }
        // Cancellation may race with listener creation, so the shared lease
        // registry remains the authoritative cleanup boundary.
        if let Some(cleanup) = self.cleanup.take() {
            cleanup();
        }
    }
}

impl Drop for RemoteDesktopSshTunnelLease {
    fn drop(&mut self) {
        if let Some(audit) = self.connect_audit.take() {
            audit.finish(
                oxideterm_audit::AuditOutcome::Cancelled,
                oxideterm_audit::AuditEvidence::Lifecycle,
                None,
                None,
            );
        }
        // The lease stops only its hidden listener; NodeRouter retains the
        // physical SSH node for every other registered consumer.
        if let Some(cleanup) = self.cleanup.take() {
            cleanup();
        }
    }
}

pub struct RemoteDesktopSessionEntity {
    tab_id: TabId,
    profile: RemoteDesktopConnectionProfile,
    provider: RemoteDesktopProviderManifest,
    provider_lookup: Option<ProviderLookup>,
    password: Option<RemoteDesktopSecret>,
    credential_prompt_task: Option<gpui::Task<()>>,
    credential_prompt_generation: Option<u64>,
    certificate_store_path: PathBuf,
    certificate_challenge: Option<RemoteDesktopCertificateChallengeState>,
    session_trusted_certificate_fingerprint: Option<String>,
    state: RemoteDesktopViewState,
    panel: Option<Entity<RemoteDesktopPanelView>>,
    geometry: SharedRemoteDesktopGeometry,
    frame_slot: RemoteDesktopFrameDeliverySlot,
    ui_frame_visible: bool,
    public_mcp_frame_observers: usize,
    public_mcp_clipboard: Option<RemoteDesktopPublicClipboard>,
    clipboard_activation: Option<Subscription>,
    last_clipboard_files: Option<u64>,
    audit_context: Option<oxideterm_audit::AuditContext>,
    connect_audit: Option<oxideterm_audit::AuditOperation>,
    file_audits: HashMap<String, oxideterm_audit::AuditOperation>,
    ssh_tunnel: Option<RemoteDesktopSshTunnelLease>,
    delivery_tx: mpsc::Sender<RemoteDesktopWorkerDelivery>,
    delivery_rx: mpsc::Receiver<RemoteDesktopWorkerDelivery>,
    worker: Option<RemoteDesktopWorkerOwner>,
    worker_wake: Option<RemoteDesktopWorkerWake>,
    worker_generation: u64,
    has_connected: bool,
    automatic_reconnect_attempt: usize,
    automatic_reconnect_worker_generation: Option<u64>,
    automatic_reconnect_task: Option<Task<()>>,
    window_handle: AnyWindowHandle,
    resize_anchor: Option<oxideterm_gpui_ui::select::OverlayAnchor>,
    last_viewport_size: Option<RemoteDesktopSize>,
    last_sent_resize: Option<RemoteDesktopResizeRequestState>,
    last_viewport_scale_factor: Option<u32>,
    last_monitor_layout: RemoteDesktopMonitorLayout,
    resize_generation: Arc<AtomicU64>,
    follow_window_size: bool,
    last_input_modifiers: RemoteDesktopModifierState,
    last_lock_keys: Option<RemoteDesktopLockKeys>,
    pressed_mouse_buttons: HashSet<RemoteDesktopMouseButton>,
    wheel_pixel_remainder: RemoteDesktopWheelDelta,
    /// Holds the platform guard only while a relative-pointer server is
    /// captured; dropping it restores the OS cursor and rejects raw input.
    pointer_capture: Option<Box<dyn gpui::PlatformMouseCapture>>,
    pointer_activation: Option<Subscription>,
    /// Fractional position of the locally echoed cursor while a relative
    /// server owns the real position. Echoing with integer state would round
    /// every event and let the painted cursor drift away from the guest one.
    relative_cursor_estimate: Option<(f32, f32)>,
    /// Outward travel accumulated while the guest pointer sits on a screen
    /// edge. Keeping the button pressed into the edge hands the pointer back to
    /// the desktop instead of forcing the user to find the release shortcut.
    edge_escape_travel: f32,
    /// Last window position seen while the local pointer drives a relative
    /// server. The server only consumes deltas, so the difference between two
    /// positions is what it needs to move its cursor.
    local_pointer_position: Option<Point<Pixels>>,
    render_diagnostics: RemoteDesktopRenderDiagnostics,
    vnc_files: RemoteDesktopVncFileBrowserState,
}

impl RemoteDesktopSessionEntity {
    pub fn active_session_status(&self) -> RemoteDesktopSessionStatus {
        // The protocol entity remains the authoritative source for sidebar liveness.
        self.state.status()
    }

    pub fn panel(&self) -> Option<Entity<RemoteDesktopPanelView>> {
        self.panel.clone()
    }

    pub fn ai_can_disconnect(&self) -> bool {
        matches!(
            self.state.snapshot().status,
            RemoteDesktopSessionStatus::Connecting
                | RemoteDesktopSessionStatus::Connected
                | RemoteDesktopSessionStatus::Reconnecting
        )
    }

    pub fn new(
        tab_id: TabId,
        profile: RemoteDesktopConnectionProfile,
        provider: RemoteDesktopProviderManifest,
        password: Option<RemoteDesktopSecret>,
        certificate_store_path: PathBuf,
        frame_slot: RemoteDesktopFrameDeliverySlot,
        window_handle: AnyWindowHandle,
    ) -> Self {
        let audit_context = remote_desktop_audit_context(&profile);
        let (delivery_tx, delivery_rx) = mpsc::channel();
        let mut state = RemoteDesktopViewState::new(profile.label.clone(), profile.protocol)
            .with_read_only(profile.read_only);
        state.apply_event(RemoteDesktopHelperEvent::Status {
            status: RemoteDesktopSessionStatus::Connecting,
            message: None,
        });
        Self {
            tab_id,
            profile,
            provider,
            provider_lookup: None,
            // The tab retains one zeroizing credential owner so a reconnect
            // can answer a fresh certificate-gated authentication request.
            password,
            credential_prompt_task: None,
            credential_prompt_generation: None,
            certificate_store_path,
            certificate_challenge: None,
            session_trusted_certificate_fingerprint: None,
            state,
            panel: None,
            geometry: SharedRemoteDesktopGeometry::default(),
            frame_slot,
            ui_frame_visible: false,
            public_mcp_frame_observers: 0,
            public_mcp_clipboard: None,
            clipboard_activation: None,
            last_clipboard_files: None,
            audit_context,
            connect_audit: None,
            file_audits: HashMap::new(),
            ssh_tunnel: None,
            // Each tab owns its delivery mailbox. A wake for one detached window
            // must never drain another tab's lifecycle events or frame notices.
            delivery_tx,
            delivery_rx,
            worker: None,
            worker_wake: None,
            worker_generation: 0,
            has_connected: false,
            automatic_reconnect_attempt: 0,
            automatic_reconnect_worker_generation: None,
            automatic_reconnect_task: None,
            window_handle,
            resize_anchor: None,
            last_viewport_size: None,
            last_sent_resize: None,
            last_viewport_scale_factor: None,
            last_monitor_layout: RemoteDesktopMonitorLayout::default(),
            resize_generation: Arc::new(AtomicU64::new(0)),
            follow_window_size: true,
            last_input_modifiers: RemoteDesktopModifierState::default(),
            last_lock_keys: None,
            pressed_mouse_buttons: HashSet::new(),
            wheel_pixel_remainder: remote_desktop_empty_wheel_delta(),
            pointer_capture: None,
            pointer_activation: None,
            relative_cursor_estimate: None,
            edge_escape_travel: 0.0,
            local_pointer_position: None,
            render_diagnostics: RemoteDesktopRenderDiagnostics::default(),
            vnc_files: RemoteDesktopVncFileBrowserState::default(),
        }
    }

    fn schedule_worker_wake(
        &self,
        generation: u64,
        worker_wake: RemoteDesktopWorkerWake,
        cx: &mut Context<Self>,
    ) {
        cx.spawn(async move |session, cx| {
            loop {
                worker_wake.wait().await;
                let should_deliver = worker_wake.take();
                let stopped = worker_wake.is_stopped();
                if should_deliver {
                    let delivery_available = session
                        .update(cx, |current, cx| {
                            if current.worker_generation != generation {
                                return false;
                            }
                            current.schedule_window_event(
                                DesktopWindowDelivery::Mailbox(generation),
                                cx,
                            );
                            true
                        })
                        .unwrap_or(false);
                    if !delivery_available {
                        break;
                    }
                }
                if stopped {
                    break;
                }
            }
        })
        .detach();
    }

    fn schedule_frame_apply(&self, generation: u64, delay: Duration, cx: &mut Context<Self>) {
        cx.spawn(async move |session, cx| {
            if !delay.is_zero() {
                Timer::after(delay).await;
            }
            let _ = session.update(cx, |current, cx| {
                if current.worker_generation == generation {
                    current.schedule_window_event(DesktopWindowDelivery::Frame(generation), cx);
                }
            });
        })
        .detach();
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RemoteDesktopSessionEvent {
    PluginRequired { protocol: RemoteDesktopProtocol },
    CredentialsRequired { generation: u64 },
    ClipboardTransferFailed,
    VncFileTransferCompleted,
    VncFileTransferFailed(RemoteDesktopFileTransferFailureKind),
}

impl gpui::EventEmitter<RemoteDesktopSessionEvent> for RemoteDesktopSessionEntity {}

/// Owns all remote desktop sessions independently from the workspace window shell.
pub struct RemoteDesktopWorkspaceEntity {
    sessions: HashMap<TabId, Entity<RemoteDesktopSessionEntity>>,
    resize_menu_tab: Option<TabId>,
    session_subscriptions: HashMap<TabId, Vec<Subscription>>,
}

impl RemoteDesktopWorkspaceEntity {
    pub fn stop_plugins(
        &self,
        plugin_id: Option<&str>,
        cx: &mut App,
    ) -> Vec<thread::JoinHandle<()>> {
        self.sessions
            .values()
            .filter_map(|session| {
                session.update(cx, |session, cx| {
                    if session.provider_lookup.is_none()
                        || plugin_id.is_some_and(|id| id != session.provider.id)
                    {
                        return None;
                    }
                    // Reap the helper before replacing its executable, including on Windows.
                    let worker_thread = session
                        .worker
                        .as_mut()
                        .and_then(RemoteDesktopWorkerOwner::close_and_take_thread);
                    session.shutdown(None, cx);
                    session.worker_generation =
                        next_remote_desktop_worker_generation(session.worker_generation);
                    session.state.apply_event(RemoteDesktopHelperEvent::Status {
                        status: RemoteDesktopSessionStatus::Disconnected,
                        message: None,
                    });
                    cx.notify();
                    worker_thread
                })
            })
            .collect()
    }

    pub fn sync_plugins(&self, providers: &[RemoteDesktopProviderManifest], cx: &mut App) {
        for session in self.sessions.values() {
            let current = session.read(cx);
            if current.provider_lookup.is_none()
                || providers
                    .iter()
                    .any(|provider| provider == &current.provider)
            {
                continue;
            }
            session.update(cx, |session, cx| {
                session.shutdown(None, cx);
                session.worker_generation =
                    next_remote_desktop_worker_generation(session.worker_generation);
                session.state.apply_event(RemoteDesktopHelperEvent::Status {
                    status: RemoteDesktopSessionStatus::Disconnected,
                    message: None,
                });
                cx.notify();
            });
        }
    }

    pub fn new() -> Self {
        Self {
            sessions: HashMap::new(),
            session_subscriptions: HashMap::new(),
            resize_menu_tab: None,
        }
    }

    pub fn session(&self, tab_id: TabId) -> Option<Entity<RemoteDesktopSessionEntity>> {
        self.sessions.get(&tab_id).cloned()
    }

    pub fn insert(
        &mut self,
        tab_id: TabId,
        session: Entity<RemoteDesktopSessionEntity>,
        subscriptions: Vec<Subscription>,
    ) {
        self.sessions.insert(tab_id, session);
        self.session_subscriptions.insert(tab_id, subscriptions);
    }

    pub fn remove(&mut self, tab_id: TabId) -> Option<Entity<RemoteDesktopSessionEntity>> {
        if self.resize_menu_tab == Some(tab_id) {
            self.resize_menu_tab = None;
        }
        self.session_subscriptions.remove(&tab_id);
        self.sessions.remove(&tab_id)
    }

    pub fn ai_snapshot(&self, cx: &App) -> serde_json::Value {
        let sessions = self
            .sessions
            .iter()
            .map(|(tab_id, session)| {
                let session = session.read(cx);
                let snapshot = session.state.snapshot();
                serde_json::json!({
                    "tabId": tab_id.0.to_string(),
                    "profileId": session.profile.id,
                    "label": snapshot.title,
                    "protocol": format!("{:?}", snapshot.protocol).to_lowercase(),
                    "host": session.profile.endpoint.host,
                    "port": session.profile.endpoint.port,
                    "status": format!("{:?}", snapshot.status).to_lowercase(),
                    "readOnly": snapshot.read_only,
                    "hasFrame": snapshot.has_frame,
                    "size": snapshot.size.map(|size| serde_json::json!({
                        "width": size.width,
                        "height": size.height,
                    })),
                    "errorCategory": snapshot.error_category
                        .map(|category| format!("{category:?}").to_lowercase()),
                    "negotiatedCapabilities": snapshot.negotiated_capabilities,
                    "canDisconnect": session.ai_can_disconnect(),
                    // Tab-scoped automation handles cannot follow a fresh reconnect tab.
                    "canReconnect": false,
                })
            })
            .collect::<Vec<_>>();
        serde_json::json!({ "sessions": sessions })
    }
}

type ProviderLookup = Box<dyn Fn(&str, &App) -> Option<RemoteDesktopProviderManifest>>;

pub struct DesktopCredentialPrompt {
    pub window: AnyWindowHandle,
    pub name: String,
    pub needs_username: bool,
}

#[derive(Clone, Copy)]
enum DesktopWindowDelivery {
    Mailbox(u64),
    Frame(u64),
}

impl RemoteDesktopSessionEntity {
    pub fn use_plugin_provider(
        &mut self,
        lookup: impl Fn(&str, &App) -> Option<RemoteDesktopProviderManifest> + 'static,
    ) {
        if !self.provider.entry.args.iter().any(|arg| arg == "--fake") {
            self.provider_lookup = Some(Box::new(lookup));
        }
    }

    pub fn attach_tunnel(&mut self, tunnel: Option<RemoteDesktopSshTunnelLease>) {
        if let Some(context) = tunnel
            .as_ref()
            .and_then(|lease| lease.audit_context.clone())
        {
            self.audit_context = Some(context);
        }
        self.ssh_tunnel = tunnel;
    }

    pub fn certificate_prompt(&self) -> Option<(u64, RemoteDesktopCertificateChallengeState)> {
        self.certificate_challenge
            .clone()
            .map(|challenge| (self.worker_generation, challenge))
    }

    pub fn credential_prompt(&self, generation: u64) -> Option<DesktopCredentialPrompt> {
        if self.worker_generation != generation {
            return None;
        }
        let username = self.profile.username.as_deref().unwrap_or_default();
        Some(DesktopCredentialPrompt {
            window: self.window_handle,
            needs_username: self.profile.protocol == RemoteDesktopProtocol::Rdp
                && username.trim().is_empty(),
            name: format!("{}@{}", username, self.profile.endpoint.format_authority()),
        })
    }

    pub fn retain_credential_prompt(&mut self, task: Task<()>) {
        self.credential_prompt_task = Some(task);
    }

    pub fn submit_credentials(
        &mut self,
        generation: u64,
        username: Option<String>,
        password: RemoteDesktopSecret,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A replaced transport cannot consume a stale prompt response.
        if self.worker_generation != generation {
            return;
        }
        if let Some(username) = username {
            self.profile.username = Some(username);
        }
        self.password = Some(password);
        self.restart_worker_preserving_frame(oxideterm_audit::AuditSource::User, window, cx);
        cx.notify();
    }
}

impl RemoteDesktopWorkspaceEntity {
    fn resize_menu_open(&self, tab_id: TabId) -> bool {
        self.resize_menu_tab == Some(tab_id)
    }

    fn toggle_resize_menu(&mut self, tab_id: TabId) {
        self.resize_menu_tab = (!self.resize_menu_open(tab_id)).then_some(tab_id);
    }

    pub fn close_resize_menu(&mut self) -> bool {
        self.resize_menu_tab.take().is_some()
    }
}

pub fn preview_remote_desktop_profile(
    protocol: RemoteDesktopProtocol,
) -> RemoteDesktopConnectionProfile {
    let label = match protocol {
        RemoteDesktopProtocol::Rdp => "RDP Preview",
        RemoteDesktopProtocol::Vnc => "VNC Preview",
        RemoteDesktopProtocol::Spice => "SPICE Preview",
    };

    RemoteDesktopConnectionProfile {
        pre_connect_command: None,
        id: format!("preview-{}", protocol.provider_id()),
        label: label.to_string(),
        protocol,
        endpoint: RemoteDesktopEndpoint::for_protocol("preview.local", protocol),
        transport_endpoint: None,
        socks_proxy: None,
        username: None,
        domain: None,
        credential_ref: None,
        read_only: false,
        session_options: Default::default(),
    }
}

pub(super) fn initial_remote_desktop_sizes_for_session(
    session: &RemoteDesktopSessionEntity,
) -> (RemoteDesktopSize, Option<RemoteDesktopSize>) {
    if let Some(viewport_size) = session.geometry.viewport_size() {
        let viewport_size = RemoteDesktopSize::clamped(viewport_size.width, viewport_size.height);
        return (
            remote_desktop_requested_size_for_viewport(
                viewport_size,
                session.last_viewport_scale_factor,
            ),
            Some(viewport_size),
        );
    }

    (
        session
            .state
            .snapshot()
            .size
            .unwrap_or_else(default_remote_desktop_initial_size),
        None,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Image, TestAppContext};

    struct RemoteDesktopTestRoot;

    impl Render for RemoteDesktopTestRoot {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div()
        }
    }

    #[gpui::test]
    fn session_release_stops_waiter_and_closes_only_its_helper(cx: &mut TestAppContext) {
        let window = cx.add_window(|_window, _cx| RemoteDesktopTestRoot);
        let protocol = RemoteDesktopProtocol::Rdp;
        let profile = preview_remote_desktop_profile(protocol);
        let provider = builtin_preview_provider_registry()
            .unwrap()
            .get_for_protocol(protocol)
            .cloned()
            .unwrap();
        let worker_wake = RemoteDesktopWorkerWake::default();
        let observed_wake = worker_wake.clone();
        let (request_tx, request_rx) = mpsc::channel();
        let session = cx.new(|cx| {
            let mut session = RemoteDesktopSessionEntity::new(
                TabId(9),
                profile,
                provider,
                Some(RemoteDesktopSecret::from("release-test-secret")),
                std::env::temp_dir().join("oxideterm-release-test-certificates.json"),
                RemoteDesktopFrameDeliverySlot::new(),
                window.into(),
            );
            session.worker_wake = Some(worker_wake);
            session.worker = Some(RemoteDesktopWorkerOwner::new(
                request_tx,
                thread::spawn(|| {}),
            ));
            session.install_release_handler(cx);
            session
        });

        drop(session);
        cx.update(|_cx| {});
        cx.run_until_parked();

        assert!(observed_wake.is_stopped());
        assert!(matches!(
            request_rx.recv().unwrap(),
            RemoteDesktopHelperRequest::ReleaseAllInputs
        ));
        assert!(matches!(
            request_rx.recv().unwrap(),
            RemoteDesktopHelperRequest::Close
        ));
        assert!(request_rx.try_recv().is_err());
    }

    #[gpui::test]
    fn relative_pointer_mode_forwards_device_deltas_only_while_captured(cx: &mut TestAppContext) {
        struct TestPointerCapture;

        impl gpui::PlatformMouseCapture for TestPointerCapture {
            fn is_active(&self) -> bool {
                true
            }
        }

        let window = cx.add_window(|_window, _cx| RemoteDesktopTestRoot);
        let protocol = RemoteDesktopProtocol::Rdp;
        let profile = preview_remote_desktop_profile(protocol);
        let provider = builtin_preview_provider_registry()
            .unwrap()
            .get_for_protocol(protocol)
            .cloned()
            .unwrap();
        let (request_tx, request_rx) = mpsc::channel();
        let session = cx.new(|_cx| {
            let mut session = RemoteDesktopSessionEntity::new(
                TabId(11),
                profile,
                provider,
                None,
                std::env::temp_dir().join("oxideterm-pointer-test-certificates.json"),
                RemoteDesktopFrameDeliverySlot::new(),
                window.into(),
            );
            session.worker = Some(RemoteDesktopWorkerOwner::new(
                request_tx,
                thread::spawn(|| {}),
            ));
            session
                .state
                .apply_event(RemoteDesktopHelperEvent::PointerMode {
                    mode: RemoteDesktopPointerMode::Relative,
                });
            // A 2x scaled framebuffer proves device deltas reach the server
            // unchanged: scaling them to the painted size would double the
            // guest cursor's travel and read as pointer drift.
            session.geometry.update(
                Some(gpui::Bounds {
                    origin: gpui::point(px(0.0), px(0.0)),
                    size: gpui::size(px(800.0), px(600.0)),
                }),
                Some(RemoteDesktopSize::clamped(1600, 1200)),
                Some(RemoteDesktopSize::clamped(800, 600)),
                1.0,
            );
            session
        });

        session.update(cx, |session, _cx| {
            assert!(!session.handle_mouse_move(
                gpui::point(px(10.0), px(10.0)),
                Some(gpui::point(px(4.0), px(4.0))),
            ));
            session.pointer_capture = Some(Box::new(TestPointerCapture));
            assert!(session.handle_mouse_move(
                gpui::point(px(10.0), px(10.0)),
                Some(gpui::point(px(4.0), px(4.0))),
            ));
        });

        assert!(matches!(
            request_rx.recv().unwrap(),
            RemoteDesktopHelperRequest::RelativeMouseMove { dx, dy }
                if (dx - 4.0).abs() < f32::EPSILON && (dy - 4.0).abs() < f32::EPSILON
        ));
        assert!(request_rx.try_recv().is_err());

        // The painted cursor follows the forwarded delta immediately so motion
        // does not wait for the guest round trip.
        session.update(cx, |session, _cx| {
            let cursor = session.state.cursor();
            assert_eq!((cursor.x, cursor.y), (4, 4));
        });
    }

    #[gpui::test]
    fn relative_pointer_echo_keeps_subpixel_motion(cx: &mut TestAppContext) {
        struct TestPointerCapture;

        impl gpui::PlatformMouseCapture for TestPointerCapture {
            fn is_active(&self) -> bool {
                true
            }
        }

        let window = cx.add_window(|_window, _cx| RemoteDesktopTestRoot);
        let protocol = RemoteDesktopProtocol::Rdp;
        let profile = preview_remote_desktop_profile(protocol);
        let provider = builtin_preview_provider_registry()
            .unwrap()
            .get_for_protocol(protocol)
            .cloned()
            .unwrap();
        let (request_tx, request_rx) = mpsc::channel();
        let session = cx.new(|_cx| {
            let mut session = RemoteDesktopSessionEntity::new(
                TabId(12),
                profile,
                provider,
                None,
                std::env::temp_dir().join("oxideterm-pointer-echo-test-certificates.json"),
                RemoteDesktopFrameDeliverySlot::new(),
                window.into(),
            );
            session.worker = Some(RemoteDesktopWorkerOwner::new(
                request_tx,
                thread::spawn(|| {}),
            ));
            session
                .state
                .apply_event(RemoteDesktopHelperEvent::PointerMode {
                    mode: RemoteDesktopPointerMode::Relative,
                });
            session.pointer_capture = Some(Box::new(TestPointerCapture));
            session
        });

        for _ in 0..4 {
            session.update(cx, |session, _cx| {
                assert!(session.handle_mouse_move(
                    gpui::point(px(0.0), px(0.0)),
                    Some(gpui::point(px(0.4), px(0.4))),
                ));
            });
        }

        // Four 0.4px steps add up to 1.6px. Rounding each step on its own would
        // leave the painted cursor at the origin and make it trail the guest.
        session.update(cx, |session, _cx| {
            let cursor = session.state.cursor();
            assert_eq!((cursor.x, cursor.y), (2, 2));
        });
        for _ in 0..4 {
            assert!(request_rx.recv().is_ok());
        }
    }

    #[gpui::test]
    fn relative_pointer_motion_is_trimmed_at_the_screen_edge(cx: &mut TestAppContext) {
        struct TestPointerCapture;

        impl gpui::PlatformMouseCapture for TestPointerCapture {
            fn is_active(&self) -> bool {
                true
            }
        }

        let window = cx.add_window(|_window, _cx| RemoteDesktopTestRoot);
        let protocol = RemoteDesktopProtocol::Rdp;
        let profile = preview_remote_desktop_profile(protocol);
        let provider = builtin_preview_provider_registry()
            .unwrap()
            .get_for_protocol(protocol)
            .cloned()
            .unwrap();
        let (request_tx, request_rx) = mpsc::channel();
        let session = cx.new(|_cx| {
            let mut session = RemoteDesktopSessionEntity::new(
                TabId(13),
                profile,
                provider,
                None,
                std::env::temp_dir().join("oxideterm-pointer-edge-test-certificates.json"),
                RemoteDesktopFrameDeliverySlot::new(),
                window.into(),
            );
            session.worker = Some(RemoteDesktopWorkerOwner::new(
                request_tx,
                thread::spawn(|| {}),
            ));
            session
                .state
                .apply_event(RemoteDesktopHelperEvent::PointerMode {
                    mode: RemoteDesktopPointerMode::Relative,
                });
            session.pointer_capture = Some(Box::new(TestPointerCapture));
            // The guest already reported its pointer in the bottom-right corner.
            session.state.apply_event(RemoteDesktopHelperEvent::Cursor {
                x: 1023,
                y: 767,
                width: 0,
                height: 0,
            });
            session.relative_cursor_estimate = Some((1023.0, 767.0));
            session.geometry.update(
                Some(gpui::Bounds {
                    origin: gpui::point(px(0.0), px(0.0)),
                    size: gpui::size(px(1024.0), px(768.0)),
                }),
                Some(RemoteDesktopSize::clamped(1024, 768)),
                Some(RemoteDesktopSize::clamped(1024, 768)),
                1.0,
            );
            session
        });

        // Further motion would leave the surface, so nothing may be forwarded:
        // the guest would drop it while the local estimate advanced.
        session.update(cx, |session, _cx| {
            assert!(!session.handle_mouse_move(
                gpui::point(px(0.0), px(0.0)),
                Some(gpui::point(px(10.0), px(10.0))),
            ));
        });
        assert!(request_rx.try_recv().is_err());

        // Motion back into the surface is still forwarded in full.
        session.update(cx, |session, _cx| {
            assert!(session.handle_mouse_move(
                gpui::point(px(0.0), px(0.0)),
                Some(gpui::point(px(-10.0), px(-10.0))),
            ));
        });
        assert!(matches!(
            request_rx.recv().unwrap(),
            RemoteDesktopHelperRequest::RelativeMouseMove { dx, dy }
                if (dx + 10.0).abs() < f32::EPSILON && (dy + 10.0).abs() < f32::EPSILON
        ));
    }

    #[gpui::test]
    fn relative_pointer_escape_at_the_screen_edge_releases_capture(cx: &mut TestAppContext) {
        struct TestPointerCapture;

        impl gpui::PlatformMouseCapture for TestPointerCapture {
            fn is_active(&self) -> bool {
                true
            }
        }

        let window = cx.add_window(|_window, _cx| RemoteDesktopTestRoot);
        let protocol = RemoteDesktopProtocol::Rdp;
        let profile = preview_remote_desktop_profile(protocol);
        let provider = builtin_preview_provider_registry()
            .unwrap()
            .get_for_protocol(protocol)
            .cloned()
            .unwrap();
        let (request_tx, request_rx) = mpsc::channel();
        let session = cx.new(|_cx| {
            let mut session = RemoteDesktopSessionEntity::new(
                TabId(14),
                profile,
                provider,
                None,
                std::env::temp_dir().join("oxideterm-pointer-escape-test-certificates.json"),
                RemoteDesktopFrameDeliverySlot::new(),
                window.into(),
            );
            session.worker = Some(RemoteDesktopWorkerOwner::new(
                request_tx,
                thread::spawn(|| {}),
            ));
            session
                .state
                .apply_event(RemoteDesktopHelperEvent::PointerMode {
                    mode: RemoteDesktopPointerMode::Relative,
                });
            session.pointer_capture = Some(Box::new(TestPointerCapture));
            session.state.set_pointer_captured(true);
            session.state.apply_event(RemoteDesktopHelperEvent::Cursor {
                x: 1023,
                y: 767,
                width: 0,
                height: 0,
            });
            session.relative_cursor_estimate = Some((1023.0, 767.0));
            session.geometry.update(
                Some(gpui::Bounds {
                    origin: gpui::point(px(0.0), px(0.0)),
                    size: gpui::size(px(1024.0), px(768.0)),
                }),
                Some(RemoteDesktopSize::clamped(1024, 768)),
                Some(RemoteDesktopSize::clamped(1024, 768)),
                1.0,
            );
            session
        });

        // Scrubbing against the edge must not steal the pointer. One nudge of
        // ten pixels stays well below the escape travel.
        session.update(cx, |session, _cx| {
            session.handle_mouse_move(
                gpui::point(px(0.0), px(0.0)),
                Some(gpui::point(px(10.0), px(10.0))),
            );
        });
        session.update(cx, |session, _cx| {
            assert!(session.pointer_is_captured());
        });

        // Keeping the pointer pressed into the same edge is the escape gesture.
        session.update(cx, |session, _cx| {
            session.handle_mouse_move(
                gpui::point(px(0.0), px(0.0)),
                Some(gpui::point(px(10.0), px(10.0))),
            );
            session.handle_mouse_move(
                gpui::point(px(0.0), px(0.0)),
                Some(gpui::point(px(10.0), px(10.0))),
            );
            assert!(!session.pointer_is_captured());
        });
        assert!(request_rx.try_recv().is_err());
    }

    #[gpui::test]
    fn session_window_handoff_resumes_delivery_without_stopping_runtime(cx: &mut TestAppContext) {
        let first_window = cx.add_window(|_window, _cx| RemoteDesktopTestRoot);
        let second_window = cx.add_window(|_window, _cx| RemoteDesktopTestRoot);
        let protocol = RemoteDesktopProtocol::Rdp;
        let profile = preview_remote_desktop_profile(protocol);
        let provider = builtin_preview_provider_registry()
            .unwrap()
            .get_for_protocol(protocol)
            .cloned()
            .unwrap();
        let worker_wake = RemoteDesktopWorkerWake::default();
        let observed_wake = worker_wake.clone();
        let session = cx.new(|_cx| {
            let mut session = RemoteDesktopSessionEntity::new(
                TabId(10),
                profile,
                provider,
                None,
                std::env::temp_dir().join("oxideterm-handoff-test-certificates.json"),
                RemoteDesktopFrameDeliverySlot::new(),
                first_window.into(),
            );
            session.worker_wake = Some(worker_wake);
            session
        });

        session.update(cx, |session, _cx| {
            session.bind_window(second_window.into());
        });

        assert!(observed_wake.take());
        assert!(!observed_wake.is_stopped());
    }

    #[test]
    fn manual_reconnect_is_blocked_only_during_connection_attempts() {
        for (status, expected) in [
            (RemoteDesktopSessionStatus::Disconnected, true),
            (RemoteDesktopSessionStatus::Failed, true),
            (RemoteDesktopSessionStatus::Idle, true),
            (RemoteDesktopSessionStatus::Connected, true),
            (RemoteDesktopSessionStatus::Connecting, false),
            (RemoteDesktopSessionStatus::Reconnecting, false),
        ] {
            assert_eq!(
                remote_desktop_reconnect_enabled(status),
                expected,
                "{status:?}"
            );
        }
    }

    #[test]
    fn clipboard_images_map_between_gpui_and_remote_desktop_formats() {
        let item = ClipboardItem::new_image(&Image::from_bytes(ImageFormat::Png, vec![1, 2, 3]));

        let data = remote_desktop_clipboard_data_from_item(&item).unwrap();

        assert_eq!(data.format, RemoteDesktopClipboardFormat::ImagePng);
        assert_eq!(data.bytes, vec![1, 2, 3]);

        let data =
            RemoteDesktopClipboardData::new(RemoteDesktopClipboardFormat::ImageJpeg, vec![4, 5, 6]);

        let item = remote_desktop_clipboard_item_from_data(data).unwrap();

        assert!(matches!(
            item.entries(),
            [ClipboardEntry::Image(image)]
                if image.format == ImageFormat::Jpeg && image.bytes == vec![4, 5, 6]
        ));
    }

    #[test]
    fn wheel_delta_handles_pixel_accumulation_direction_changes_and_lines() {
        let mut remainder = remote_desktop_empty_wheel_delta();

        assert_eq!(
            remote_desktop_wheel_delta_from_scroll(
                &gpui::ScrollDelta::Pixels(gpui::point(gpui::px(60.0), gpui::px(0.0))),
                &mut remainder,
            ),
            None
        );
        assert_eq!(
            remote_desktop_wheel_delta_from_scroll(
                &gpui::ScrollDelta::Pixels(gpui::point(gpui::px(60.0), gpui::px(0.0))),
                &mut remainder,
            ),
            Some(RemoteDesktopWheelDelta { x: 120.0, y: 0.0 })
        );
        assert_eq!(remainder, remote_desktop_empty_wheel_delta());

        assert_eq!(
            remote_desktop_wheel_delta_from_scroll(
                &gpui::ScrollDelta::Pixels(gpui::point(gpui::px(80.0), gpui::px(0.0))),
                &mut remainder,
            ),
            None
        );
        assert_eq!(
            remote_desktop_wheel_delta_from_scroll(
                &gpui::ScrollDelta::Pixels(gpui::point(gpui::px(-120.0), gpui::px(0.0))),
                &mut remainder,
            ),
            Some(RemoteDesktopWheelDelta { x: -120.0, y: 0.0 })
        );
        assert_eq!(remainder, remote_desktop_empty_wheel_delta());

        remainder = RemoteDesktopWheelDelta { x: 80.0, y: 40.0 };

        assert_eq!(
            remote_desktop_wheel_delta_from_scroll(
                &gpui::ScrollDelta::Lines(gpui::point(0.0, 1.0)),
                &mut remainder,
            ),
            Some(RemoteDesktopWheelDelta {
                x: 0.0,
                y: REMOTE_DESKTOP_SCROLL_LINE,
            })
        );
        assert_eq!(remainder, remote_desktop_empty_wheel_delta());
    }

    #[test]
    fn remote_desktop_clipboard_shortcuts_release_forwarded_modifiers() {
        let mut modifiers = gpui::Modifiers::default();
        modifiers.control = true;
        modifiers.platform = true;
        modifiers.shift = true;

        let codes = remote_desktop_shortcut_modifier_release_codes(&gpui::Keystroke {
            modifiers,
            key: "KeyV".to_string(),
            key_char: Some("v".to_string()),
        });

        assert_eq!(codes, vec!["control", "meta", "shift"]);
    }

    #[test]
    fn modifier_sync_emits_only_changed_modifier_states() {
        let pressed = RemoteDesktopModifierState {
            shift: true,
            ctrl: true,
            alt: false,
            meta: false,
        };
        assert_eq!(
            remote_desktop_modifier_sync_requests(RemoteDesktopModifierState::default(), pressed,),
            vec![
                modifier_request("ShiftLeft", RemoteDesktopKeyState::Pressed),
                modifier_request("ControlLeft", RemoteDesktopKeyState::Pressed),
            ]
        );

        let previous = RemoteDesktopModifierState {
            shift: false,
            ctrl: true,
            alt: false,
            meta: true,
        };

        assert_eq!(
            remote_desktop_modifier_sync_requests(previous, RemoteDesktopModifierState::default()),
            vec![
                modifier_request("ControlLeft", RemoteDesktopKeyState::Released),
                modifier_request("MetaLeft", RemoteDesktopKeyState::Released),
            ]
        );
    }

    #[test]
    fn lock_key_state_tracks_capslock_and_preserves_estimates() {
        let keys = remote_desktop_lock_keys_with_capslock(None, gpui::Capslock { on: true });

        assert_eq!(
            keys,
            RemoteDesktopLockKeys {
                scroll_lock: false,
                num_lock: false,
                caps_lock: true,
                kana_lock: false,
            }
        );
        assert_eq!(
            remote_desktop_lock_key_sync_request(None, keys),
            Some(RemoteDesktopHelperRequest::SynchronizeLockKeys { keys })
        );
        assert_eq!(remote_desktop_lock_key_sync_request(Some(keys), keys), None);

        let previous = RemoteDesktopLockKeys {
            scroll_lock: true,
            num_lock: true,
            caps_lock: false,
            kana_lock: true,
        };

        let keys =
            remote_desktop_lock_keys_with_capslock(Some(previous), gpui::Capslock { on: true });

        assert_eq!(
            keys,
            RemoteDesktopLockKeys {
                scroll_lock: true,
                num_lock: true,
                caps_lock: true,
                kana_lock: true,
            }
        );
    }

    #[test]
    fn lock_key_press_toggles_estimated_non_caps_states() {
        let after_num_lock = remote_desktop_lock_keys_after_pressed_code(None, "NumLock").unwrap();
        assert_eq!(
            after_num_lock,
            RemoteDesktopLockKeys {
                num_lock: true,
                ..RemoteDesktopLockKeys::default()
            }
        );

        let after_scroll_lock =
            remote_desktop_lock_keys_after_pressed_code(Some(after_num_lock), "Scroll_Lock")
                .unwrap();
        assert_eq!(
            after_scroll_lock,
            RemoteDesktopLockKeys {
                scroll_lock: true,
                num_lock: true,
                ..RemoteDesktopLockKeys::default()
            }
        );

        let after_kana =
            remote_desktop_lock_keys_after_pressed_code(Some(after_scroll_lock), "KanaMode")
                .unwrap();
        assert_eq!(
            after_kana,
            RemoteDesktopLockKeys {
                scroll_lock: true,
                num_lock: true,
                kana_lock: true,
                ..RemoteDesktopLockKeys::default()
            }
        );
        assert_eq!(
            remote_desktop_lock_keys_after_pressed_code(Some(after_kana), "CapsLock"),
            None
        );
    }

    fn modifier_request(code: &str, state: RemoteDesktopKeyState) -> RemoteDesktopHelperRequest {
        RemoteDesktopHelperRequest::Key {
            key: RemoteDesktopKey {
                code: code.to_string(),
                text: None,
                alt: false,
                ctrl: false,
                shift: false,
                meta: false,
            },
            state,
        }
    }
}
