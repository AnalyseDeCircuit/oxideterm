// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use gpui::{
    Animation, AnimationExt, AnyElement, App, MouseButton, Window, canvas, deferred, div, point,
    prelude::*, px, relative, rgb, rgba, svg,
};
use oxideterm_gpui_shell::overlays::transients::min_deadline;
use oxideterm_gpui_ui::scroll::ScrollableElement;
use oxideterm_i18n::I18n;
use oxideterm_ssh::{
    ConnectionTraceEvent, ConnectionTraceMode, ConnectionTraceStage, ConnectionTraceStatus, NodeId,
};
use oxideterm_theme::ThemeTokens;
use std::{
    collections::{HashMap, VecDeque},
    sync::Arc,
    time::{Duration, Instant},
};

pub const CONNECTION_TRACE_UPDATE_COALESCE: Duration = Duration::from_millis(45);
pub const CONNECTION_TRACE_SUCCESS_TTL: Duration = Duration::from_millis(720);
const CONNECTION_TRACE_HISTORY_LIMIT: usize = 12;
const DISMISSED_CONNECTION_TRACE_LIMIT: usize = 64;
const CONNECTION_CARD_LAYER_PRIORITY: usize = 40;
#[derive(Clone, Debug)]
pub struct ActiveConnectionCard {
    visible: bool,
    pub details_open: bool,
    pub copied: bool,
    // The physical node may be discarded after authentication fails. Keep the
    // original preflight identity independent of the bounded stage history.
    pub preflight_target: Option<NodeId>,
    pub latest: ConnectionTraceEvent,
    pub displayed: Option<ConnectionTraceEvent>,
    history: VecDeque<ConnectionTraceEvent>,
    started_at: Instant,
    pub flush_deadline: Option<(Instant, u64)>,
    flush_generation: u64,
    pub expires_at: Option<Instant>,
    remove_at: Option<Instant>,
    presence: oxideterm_gpui_ui::motion::ExitPresence,
}

impl ActiveConnectionCard {
    pub fn phase(&self) -> oxideterm_gpui_ui::motion::ExitPhase {
        self.presence.phase()
    }
}

#[derive(Default)]
pub struct ConnectionCards {
    cards: HashMap<String, ActiveConnectionCard>,
    dismissed: VecDeque<String>,
}
impl ConnectionCards {
    pub fn cards(&self) -> &HashMap<String, ActiveConnectionCard> {
        &self.cards
    }
    pub fn dismissed(&self) -> &VecDeque<String> {
        &self.dismissed
    }

    pub fn current_failure(
        &mut self,
        attempt: &str,
        expected: &Arc<oxideterm_ssh::SshFailureDiagnostic>,
    ) -> Option<&mut ActiveConnectionCard> {
        self.cards.get_mut(attempt).filter(|card| {
            card.latest.status == ConnectionTraceStatus::Failed
                && card
                    .latest
                    .diagnostic
                    .as_ref()
                    .is_some_and(|d| Arc::ptr_eq(d, expected))
                && card.phase() == oxideterm_gpui_ui::motion::ExitPhase::Visible
        })
    }
    pub fn apply(
        &mut self,
        events: Vec<ConnectionTraceEvent>,
        now: Instant,
        exit_duration: Duration,
    ) -> bool {
        let mut changed = false;
        for mut event in coalesce_connection_trace_running_events(events) {
            let attempt_id = event.attempt_id.clone();
            if let Some(position) = self
                .dismissed
                .iter()
                .position(|dismissed| dismissed == &attempt_id)
            {
                if matches!(
                    event.status,
                    ConnectionTraceStatus::Ready | ConnectionTraceStatus::Cancelled
                ) {
                    self.dismissed.remove(position);
                }
                continue;
            }
            if self
                .cards
                .get(&attempt_id)
                .is_none_or(|card| card.latest.node_id != event.node_id)
            {
                // A node owns one visible connection trace. A retry replaces the
                // failed physical attempt instead of accumulating another card.
                let superseded_attempt_ids = self
                    .cards
                    .iter()
                    .filter(|(id, trace)| {
                        *id != &attempt_id
                            && (trace.latest.node_id == event.node_id
                                || trace.preflight_target.as_ref() == Some(&event.node_id))
                    })
                    .map(|(attempt_id, _)| attempt_id.clone())
                    .collect::<Vec<_>>();
                for superseded_attempt_id in superseded_attempt_ids {
                    self.cards.remove(&superseded_attempt_id);
                    self.dismissed
                        .retain(|dismissed| dismissed != &superseded_attempt_id);
                }
            }
            let trace =
                self.cards
                    .entry(attempt_id.clone())
                    .or_insert_with(|| ActiveConnectionCard {
                        visible: false,
                        details_open: false,
                        copied: false,
                        preflight_target: (event.stage == ConnectionTraceStage::Preparing)
                            .then(|| event.node_id.clone()),
                        latest: event.clone(),
                        displayed: None,
                        history: VecDeque::from([event.clone()]),
                        started_at: now,
                        flush_deadline: None,
                        flush_generation: 0,
                        expires_at: None,
                        remove_at: None,
                        presence: oxideterm_gpui_ui::motion::ExitPresence::visible(),
                    });
            // A routed preflight knows the whole chain; its transport may only know one hop.
            if trace.latest.total_steps > event.total_steps
                && trace.latest.total_steps > Some(1)
                && trace.latest.mode == ConnectionTraceMode::Connect
            {
                event.step_index = trace.latest.step_index;
                event.total_steps = trace.latest.total_steps;
            }
            if event.status == ConnectionTraceStatus::Failed
                && matches!(connection_trace_transport(event.stage), TraceTransport::Ssh)
                && event.diagnostic.is_none()
            {
                let diagnostic = oxideterm_ssh::SshFailureDiagnostic::from_detail(
                    event.detail.as_deref().unwrap_or_default(),
                    event.stage,
                );
                event.stage = diagnostic.stage(event.stage);
                event.diagnostic = Some(Arc::new(diagnostic));
            }
            if event.status != ConnectionTraceStatus::Failed || trace.latest.status != event.status
            {
                trace.details_open = false;
                trace.copied = false;
            }
            if trace.presence.phase() == oxideterm_gpui_ui::motion::ExitPhase::Exiting {
                trace.presence.reopen();
            }
            if trace.history.back().is_none_or(|previous| {
                previous.stage != event.stage || previous.status != event.status
            }) {
                trace.history.push_back(event.clone());
                if trace.history.len() > CONNECTION_TRACE_HISTORY_LIMIT {
                    trace.history.pop_front();
                }
            }
            trace.latest = event.clone();
            trace.expires_at = None;
            trace.remove_at = None;

            match event.status {
                ConnectionTraceStatus::Running => {
                    if !trace.visible {
                        // Show the first stage immediately so a fast connection cannot finish
                        // before the card has ever entered the rendered overlay tree.
                        trace.visible = true;
                        trace.displayed = Some(event);
                        changed = true;
                    } else {
                        trace.flush_generation = trace.flush_generation.wrapping_add(1);
                        trace.flush_deadline = Some((
                            now + CONNECTION_TRACE_UPDATE_COALESCE,
                            trace.flush_generation,
                        ));
                        // Scheduling the deadline is the only way `displayed` catches up
                        // with `latest`; without marking the intent as changed the owner
                        // never arms the timer, leaving the stage path frozen on the
                        // first stage while the history list keeps updating.
                        changed = true;
                    }
                }
                ConnectionTraceStatus::Ready => {
                    trace.flush_deadline = None;
                    let mut success = event;
                    success.elapsed_ms = now
                        .saturating_duration_since(trace.started_at)
                        .as_millis()
                        .min(u128::from(u64::MAX)) as u64;
                    trace.visible = true;
                    trace.latest = success.clone();
                    trace.displayed = Some(success);
                    trace.expires_at = Some(now + CONNECTION_TRACE_SUCCESS_TTL);
                    changed = true;
                }
                ConnectionTraceStatus::Failed => {
                    trace.visible = true;
                    trace.flush_deadline = None;
                    trace.latest = event.clone();
                    trace.displayed = Some(event);
                    trace.expires_at = None;
                    changed = true;
                }
                ConnectionTraceStatus::Cancelled => {
                    trace.flush_deadline = None;
                    if trace.displayed.is_some() {
                        self.begin_trace_exit(&attempt_id, now, exit_duration);
                    } else {
                        self.cards.remove(&attempt_id);
                    }
                    changed = true;
                }
            }
        }
        changed
    }

    fn begin_trace_exit(
        &mut self,
        attempt_id: &str,
        now: Instant,
        exit_duration: Duration,
    ) -> bool {
        let Some(trace) = self.cards.get_mut(attempt_id) else {
            return false;
        };
        if trace.presence.begin_exit().is_none() {
            return false;
        }
        trace.expires_at = None;
        if exit_duration.is_zero() {
            self.cards.remove(attempt_id);
        } else {
            trace.remove_at = Some(now + exit_duration);
        }
        true
    }

    pub fn dismiss(&mut self, attempt_id: &str, now: Instant, exit_duration: Duration) -> bool {
        let Some(trace) = self.cards.get(attempt_id) else {
            return false;
        };
        // Keep a bounded workflow tombstone so retries and late progress cannot
        // reopen a card without cancelling its runtime-owned connection job.
        if !matches!(
            trace.latest.status,
            ConnectionTraceStatus::Ready | ConnectionTraceStatus::Cancelled
        ) && !self
            .dismissed
            .iter()
            .any(|dismissed| dismissed == attempt_id)
        {
            self.dismissed.push_back(attempt_id.to_string());
            if self.dismissed.len() > DISMISSED_CONNECTION_TRACE_LIMIT {
                self.dismissed.pop_front();
            }
        }
        self.begin_trace_exit(attempt_id, now, exit_duration)
    }
    pub fn advance(&mut self, now: Instant, exit_duration: Duration) -> bool {
        let mut changed = false;
        let trace_ids = self.cards.keys().cloned().collect::<Vec<_>>();
        for attempt_id in trace_ids {
            let Some(trace) = self.cards.get_mut(&attempt_id) else {
                continue;
            };
            if let Some((flush_at, generation)) = trace.flush_deadline
                && flush_at <= now
            {
                trace.flush_deadline = None;
                if trace.flush_generation == generation
                    && trace.visible
                    && trace.latest.status == ConnectionTraceStatus::Running
                {
                    trace.displayed = Some(trace.latest.clone());
                    changed = true;
                }
            }
            if trace.expires_at.is_some_and(|expires_at| expires_at <= now)
                && trace.presence.phase() == oxideterm_gpui_ui::motion::ExitPhase::Visible
            {
                changed |= self.begin_trace_exit(&attempt_id, now, exit_duration);
            }
        }
        let trace_remove = self
            .cards
            .iter()
            .filter(|(_, trace)| trace.remove_at.is_some_and(|remove_at| remove_at <= now))
            .map(|(attempt_id, _)| attempt_id.clone())
            .collect::<Vec<_>>();
        for attempt_id in trace_remove {
            self.cards.remove(&attempt_id);
            changed = true;
        }
        changed
    }
    pub fn next_deadline(&self) -> Option<Instant> {
        let mut next = None;
        for trace in self.cards.values() {
            next = min_deadline(next, trace.flush_deadline.map(|(deadline, _)| deadline));
            next = min_deadline(next, trace.expires_at);
            next = min_deadline(next, trace.remove_at);
        }
        next
    }
    pub fn render(
        &self,
        tokens: &ThemeTokens,
        i18n: &I18n,
        mut diagnostic_view: impl FnMut(
            &ActiveConnectionCard,
            &ConnectionTraceEvent,
            &Arc<oxideterm_ssh::SshFailureDiagnostic>,
        ) -> AnyElement,
        dismiss: impl Fn(&str, &mut App) + Clone + 'static,
    ) -> Option<AnyElement> {
        let cards = self
            .cards
            .iter()
            .filter_map(|(attempt_id, trace)| {
                let event = trace.displayed.as_ref()?;
                let error = if let Some(diagnostic) = &event.diagnostic {
                    Some(diagnostic_view(trace, event, diagnostic))
                } else {
                    render_connection_error_log(tokens, event)
                };
                Some(render_connection_card(
                    tokens,
                    i18n,
                    attempt_id,
                    event,
                    &trace.history,
                    trace.phase(),
                    dismiss.clone(),
                    error,
                ))
            })
            .collect::<Vec<_>>();
        if cards.is_empty() {
            return None;
        }

        Some(
            deferred(
                div()
                    .absolute()
                    .top(px(
                        tokens.metrics.titlebar_height + tokens.metrics.tabbar_height
                    ))
                    .right_0()
                    .flex()
                    .flex_col()
                    .gap(px(tokens.spacing.three))
                    .p(px(tokens.metrics.ui_toast_padding))
                    .w(px(tokens.metrics.ui_toast_width))
                    .max_w(px(tokens.metrics.ui_toast_width))
                    .children(cards),
            )
            .with_priority(CONNECTION_CARD_LAYER_PRIORITY)
            .into_any_element(),
        )
    }
}
fn render_connection_card(
    tokens: &ThemeTokens,
    i18n: &I18n,
    attempt_id: &str,
    event: &ConnectionTraceEvent,
    history: &VecDeque<ConnectionTraceEvent>,
    phase: oxideterm_gpui_ui::motion::ExitPhase,
    dismiss: impl Fn(&str, &mut App) + 'static,
    error_log: Option<AnyElement>,
) -> AnyElement {
    let theme = tokens.ui;
    let ready = event.status == ConnectionTraceStatus::Ready;
    let failed = event.status == ConnectionTraceStatus::Failed;
    let status_color = if ready {
        theme.success
    } else if failed {
        theme.error
    } else {
        theme.accent
    };
    let transport = connection_trace_transport(event.stage);
    let transport_icon = match transport {
        TraceTransport::Ssh => "lucide/terminal.svg",
        TraceTransport::Ble => "lucide/bluetooth.svg",
    };
    let title = connection_trace_title(i18n, event);
    let status_text = (!failed).then(|| connection_trace_status_text(i18n, event));
    let endpoint = event.endpoint.clone();
    let elapsed_badge =
        (event.elapsed_ms > 0).then(|| format_connection_trace_elapsed(event.elapsed_ms));
    let attempt_id_for_close = attempt_id.to_string();

    let (stages, current) = connection_trace_stage_list(event.stage, history);
    let step_total = stages.len();
    let step_current = if ready {
        step_total
    } else {
        (current + 1).min(step_total)
    };
    let top_progress = if ready {
        1.0
    } else if failed {
        ((current as f32 + 0.5) / step_total.max(1) as f32).clamp(0.12, 0.92)
    } else {
        (event.progress / 100.0).clamp(0.08, 0.96)
    };

    // Reserve dedicated header space for close so long hostnames truncate cleanly.
    let close = oxideterm_gpui_ui::icon_button(
        tokens,
        svg()
            .path("lucide/x.svg")
            .size(px(13.0))
            .text_color(rgb(theme.text_muted))
            .into_any_element(),
        oxideterm_gpui_ui::IconButtonOptions::opaque_toolbar(
            24.0,
            oxideterm_gpui_ui::button::ButtonRadius::Sm,
        ),
    )
    .flex_none()
    .self_start()
    .debug_selector(|| "connection-card-close".to_string())
    .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
        dismiss(&attempt_id_for_close, cx);
        cx.stop_propagation();
    })
    .into_any_element();

    let header = div()
        .w_full()
        .flex()
        .items_center()
        .gap(px(10.0))
        .child(
            div()
                .size(px(28.0))
                .flex_none()
                .rounded(px(tokens.radii.md))
                .bg(rgba((status_color << 8) | 0x1a))
                .border_1()
                .border_color(rgba((status_color << 8) | 0x45))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    svg()
                        .path(transport_icon)
                        .size(px(14.0))
                        .text_color(rgb(status_color)),
                ),
        )
        .child(
            div()
                .min_w_0()
                .flex_1()
                .debug_selector(|| "connection-card-heading".to_string())
                .overflow_hidden()
                .flex()
                .flex_col()
                .gap(px(1.5))
                .child(
                    div()
                        .truncate()
                        .text_size(px(13.0))
                        .line_height(px(17.0))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(rgb(theme.text_heading))
                        .child(title),
                )
                .when_some(endpoint, |header, endpoint| {
                    header.child(
                        div()
                            .truncate()
                            .font_family(tokens.metrics.markdown_code_font_family)
                            .text_size(px(11.0))
                            .line_height(px(14.0))
                            .text_color(rgb(theme.text_muted))
                            .child(endpoint),
                    )
                }),
        )
        .when_some(elapsed_badge, |row, elapsed| {
            row.child(
                div()
                    .flex_none()
                    .px(px(6.0))
                    .py(px(2.0))
                    .rounded(px(tokens.radii.xs))
                    .bg(rgba(
                        (if ready { theme.success } else { theme.border } << 8)
                            | if ready { 0x1e } else { 0x33 },
                    ))
                    .font_family(tokens.metrics.markdown_code_font_family)
                    .text_size(px(10.5))
                    .line_height(px(13.0))
                    .text_color(rgb(if ready {
                        theme.success
                    } else {
                        theme.text_muted
                    }))
                    .child(elapsed),
            )
        })
        .child(close);

    let top_rail = div()
        .w_full()
        .h(px(2.0))
        .bg(rgba((theme.border << 8) | 0x40))
        .child(
            div()
                .h_full()
                .w(relative(top_progress))
                .bg(rgb(status_color)),
        );

    let mut body = div()
        .w_full()
        .px(px(14.0))
        .py(px(12.0))
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(header)
        .child(render_connection_stage_path(
            tokens, i18n, attempt_id, event, history,
        ));

    if let Some(error_log) = error_log {
        body = body.child(error_log);
    } else if let Some(status_line) = status_text {
        body = body.child(
            div()
                .w_full()
                .pt(px(8.0))
                .border_t_1()
                .border_color(rgba((theme.border << 8) | 0x45))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            div()
                                .size(px(5.0))
                                .flex_none()
                                .rounded_full()
                                .bg(rgb(status_color)),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .truncate()
                                .text_size(px(11.5))
                                .line_height(px(15.0))
                                .text_color(rgb(if ready {
                                    theme.success
                                } else {
                                    theme.text_secondary
                                }))
                                .child(status_line),
                        ),
                )
                .child(
                    div()
                        .flex_none()
                        .font_family(tokens.metrics.markdown_code_font_family)
                        .text_size(px(10.5))
                        .text_color(rgb(theme.text_muted))
                        .child(format!("{step_current}/{step_total}")),
                ),
        );
    }

    let card = oxideterm_gpui_ui::semantic_surface(
        tokens,
        oxideterm_gpui_ui::SurfaceOptions::new(oxideterm_gpui_ui::SurfaceKind::TerminalOverlay)
            .padding(oxideterm_gpui_ui::SurfacePadding::None),
    )
    .w_full()
    .overflow_hidden()
    .debug_selector(|| "connection-card".to_string())
    .flex()
    .flex_col()
    .occlude()
    .on_mouse_down(MouseButton::Left, |_event, _window, cx| {
        cx.stop_propagation();
    })
    .child(top_rail)
    .child(body);

    oxideterm_gpui_ui::motion::fade(
        tokens,
        format!("connection-card-{attempt_id}"),
        card,
        oxideterm_gpui_ui::motion::MotionDuration::Overlay,
        phase == oxideterm_gpui_ui::motion::ExitPhase::Visible,
    )
}

// Attempts that skipped the scan window render a shorter path so no dead
// node lingers for the scan stages they never entered.
const BLE_DIRECT_STAGES: [(ConnectionTraceStage, &str); 3] = [
    (
        ConnectionTraceStage::BleOpeningAdapter,
        "connections.trace.stage.ble_opening_adapter",
    ),
    (
        ConnectionTraceStage::BleDirectConnect,
        "connections.trace.stage.ble_direct_connect",
    ),
    (
        ConnectionTraceStage::BleVerifyingService,
        "connections.trace.stage.ble_verifying_service",
    ),
];

const BLE_SCAN_STAGES: [(ConnectionTraceStage, &str); 4] = [
    (
        ConnectionTraceStage::BleOpeningAdapter,
        "connections.trace.stage.ble_opening_adapter",
    ),
    (
        ConnectionTraceStage::BleScanning,
        "connections.trace.stage.ble_scanning",
    ),
    (
        ConnectionTraceStage::BleMatching,
        "connections.trace.stage.ble_matching",
    ),
    (
        ConnectionTraceStage::BleVerifyingService,
        "connections.trace.stage.ble_verifying_service",
    ),
];

const SSH_STAGES: [(ConnectionTraceStage, &str); 4] = [
    (
        ConnectionTraceStage::OpeningTransport,
        "connections.trace.stage.opening_transport",
    ),
    (
        ConnectionTraceStage::SshHandshake,
        "connections.trace.stage.ssh_handshake",
    ),
    (
        ConnectionTraceStage::Authentication,
        "connections.trace.stage.authentication",
    ),
    (ConnectionTraceStage::Ready, "connections.trace.stage.ready"),
];

fn connection_trace_stage_list(
    event_stage: ConnectionTraceStage,
    history: &VecDeque<ConnectionTraceEvent>,
) -> (&'static [(ConnectionTraceStage, &'static str)], usize) {
    match connection_trace_transport(event_stage) {
        TraceTransport::Ble => ble_stage_path(event_stage, history),
        TraceTransport::Ssh => (&SSH_STAGES, connection_trace_path_index(event_stage)),
    }
}

/// BLE stage vocabulary and current-node index for an attempt. Split from the
/// renderer so the direct/scan fallback rules are testable without gpui.
fn ble_stage_path(
    event_stage: ConnectionTraceStage,
    history: &VecDeque<ConnectionTraceEvent>,
) -> (&'static [(ConnectionTraceStage, &'static str)], usize) {
    // Once the attempt leaves the direct stage for a scan stage, the path
    // falls back to the scan vocabulary.
    let direct_path = event_stage == ConnectionTraceStage::BleDirectConnect
        || (history
            .iter()
            .any(|entry| entry.stage == ConnectionTraceStage::BleDirectConnect)
            && !matches!(
                event_stage,
                ConnectionTraceStage::BleScanning | ConnectionTraceStage::BleMatching
            ));
    let stages: &'static [(ConnectionTraceStage, &'static str)] = if direct_path {
        &BLE_DIRECT_STAGES
    } else {
        &BLE_SCAN_STAGES
    };
    // Ready is past the last node so every node renders completed.
    let current = stages
        .iter()
        .position(|(stage, _)| *stage == event_stage)
        .unwrap_or(stages.len());
    (stages, current)
}

fn trace_hsla(hex: u32, alpha: f32) -> gpui::Hsla {
    let mut color: gpui::Hsla = rgb(hex).into();
    color.a = alpha.clamp(0.0, 1.0);
    color
}

fn trace_circle_fill(center: gpui::Point<gpui::Pixels>, radius: f32) -> Option<gpui::Path> {
    if radius <= 0.1 {
        return None;
    }
    let mut builder = gpui::PathBuilder::fill();
    let cx = f32::from(center.x);
    let cy = f32::from(center.y);
    let r = px(radius);
    builder.move_to(point(px(cx + radius), px(cy)));
    builder.arc_to(
        point(r, r),
        px(0.0),
        false,
        true,
        point(px(cx - radius), px(cy)),
    );
    builder.arc_to(
        point(r, r),
        px(0.0),
        false,
        true,
        point(px(cx + radius), px(cy)),
    );
    builder.close();
    builder.build().ok()
}

fn trace_circle_ring(
    center: gpui::Point<gpui::Pixels>,
    radius: f32,
    stroke_w: f32,
) -> Option<gpui::Path> {
    if radius <= 0.1 {
        return None;
    }
    let mut builder = gpui::PathBuilder::stroke(px(stroke_w));
    let cx = f32::from(center.x);
    let cy = f32::from(center.y);
    let r = px(radius);
    builder.move_to(point(px(cx + radius), px(cy)));
    builder.arc_to(
        point(r, r),
        px(0.0),
        false,
        true,
        point(px(cx - radius), px(cy)),
    );
    builder.arc_to(
        point(r, r),
        px(0.0),
        false,
        true,
        point(px(cx + radius), px(cy)),
    );
    builder.build().ok()
}

fn paint_connection_signal_track(
    tokens: &ThemeTokens,
    stage_count: usize,
    current: usize,
    ready: bool,
    failed: bool,
    phase: f32,
    window: &mut Window,
    bounds: gpui::Bounds<gpui::Pixels>,
) {
    let count = stage_count.max(2);
    let theme = tokens.ui;
    let light = theme.is_light();
    let left = f32::from(bounds.origin.x);
    let width = f32::from(bounds.size.width).max(1.0);
    let cy = f32::from(bounds.origin.y) + f32::from(bounds.size.height) * 0.5;

    let node_x = |index: usize| -> f32 { left + ((index as f32 + 0.5) / count as f32) * width };
    let first_x = node_x(0);
    let last_x = node_x(count - 1);
    let active_idx = current.min(count - 1);
    let active_color = if failed {
        theme.error
    } else if ready {
        theme.success
    } else {
        theme.accent
    };

    // Baseline recessed optical track connecting all nodes.
    window.paint_quad(gpui::fill(
        gpui::Bounds::new(
            point(px(first_x), px(cy - 1.0)),
            gpui::size(px((last_x - first_x).max(0.0)), px(2.0)),
        ),
        trace_hsla(theme.border, if light { 0.55 } else { 0.42 }),
    ));

    // Lit completed rail up to the active node (or full span when Ready).
    let lit_end_x = if ready { last_x } else { node_x(active_idx) };
    if lit_end_x > first_x + 0.5 {
        let rail_color = if ready {
            theme.success
        } else if failed {
            theme.error
        } else {
            theme.accent
        };
        // Soft ambient under-glow along the energized rail.
        window.paint_quad(gpui::fill(
            gpui::Bounds::new(
                point(px(first_x), px(cy - 3.0)),
                gpui::size(px(lit_end_x - first_x), px(6.0)),
            ),
            trace_hsla(rail_color, if light { 0.14 } else { 0.18 }),
        ));
        window.paint_quad(gpui::fill(
            gpui::Bounds::new(
                point(px(first_x), px(cy - 1.1)),
                gpui::size(px(lit_end_x - first_x), px(2.2)),
            ),
            trace_hsla(rail_color, 0.92),
        ));
    }

    // Live traveling signal comet along the frontier segment while connecting,
    // or a single emerald confirmation shimmer sweeping the whole track on Ready.
    let motion_active = tokens.motion.enabled && tokens.motion.spatial_enabled;
    if !failed && motion_active {
        let (seg_start, seg_end, comet_color) = if ready {
            (first_x, last_x, theme.success)
        } else if active_idx + 1 < count {
            (node_x(active_idx), node_x(active_idx + 1), theme.accent)
        } else {
            (
                node_x(active_idx.saturating_sub(1)),
                node_x(active_idx),
                theme.accent,
            )
        };
        let seg_len = (seg_end - seg_start).max(1.0);
        let travel = oxideterm_gpui_ui::motion::ease_in_out_cubic(phase);
        let head_x = seg_start + seg_len * travel;
        let tail_len = (seg_len * 0.42).min(48.0);
        // 8-step fading luminous comet tail.
        let steps = 8usize;
        for step in 0..steps {
            let f0 = step as f32 / steps as f32;
            let f1 = (step + 1) as f32 / steps as f32;
            let x0 = (head_x - tail_len * f1).max(seg_start);
            let x1 = (head_x - tail_len * f0).max(seg_start);
            if x1 > x0 + 0.25 {
                let fade = (1.0 - f0).powi(2) * (1.0 - (travel - 0.5).abs() * 0.7).max(0.2);
                window.paint_quad(gpui::fill(
                    gpui::Bounds::new(
                        point(px(x0), px(cy - 1.25)),
                        gpui::size(px(x1 - x0), px(2.5)),
                    ),
                    trace_hsla(comet_color, fade * 0.85),
                ));
            }
        }
        // Bright specular pulse head.
        let head_alpha = (1.0 - (travel - 0.5).abs() * 1.4).clamp(0.0, 1.0);
        if head_alpha > 0.05 {
            if let Some(halo) = trace_circle_fill(point(px(head_x), px(cy)), 4.5) {
                window.paint_path(halo, trace_hsla(comet_color, head_alpha * 0.34));
            }
            if let Some(core) = trace_circle_fill(point(px(head_x), px(cy)), 2.2) {
                window.paint_path(core, trace_hsla(0xffffff, head_alpha * 0.92));
            }
        }
    }

    // Paint each precision stage node.
    for index in 0..count {
        let cx = node_x(index);
        let center = point(px(cx), px(cy));
        let completed = ready || index < current;
        let active = !ready && index == active_idx;

        if active && !failed {
            // Dual concentric sonar radar rings on the active handshake node.
            if motion_active {
                let p1 = oxideterm_gpui_ui::motion::ease_out_cubic(phase);
                let r1 = oxideterm_gpui_ui::motion::lerp(6.5, 16.0, p1);
                if let Some(ring1) = trace_circle_ring(center, r1, 1.35) {
                    window.paint_path(ring1, trace_hsla(active_color, (1.0 - p1) * 0.48));
                }
                let p2 = oxideterm_gpui_ui::motion::ease_out_cubic((phase + 0.5) % 1.0);
                let r2 = oxideterm_gpui_ui::motion::lerp(6.5, 15.0, p2);
                if let Some(ring2) = trace_circle_ring(center, r2, 1.0) {
                    window.paint_path(ring2, trace_hsla(active_color, (1.0 - p2) * 0.28));
                }
            }
            // Soft ambient halo + crisp bezel + bright inner spark.
            if let Some(halo) = trace_circle_fill(center, 10.0) {
                window.paint_path(
                    halo,
                    trace_hsla(active_color, if light { 0.16 } else { 0.22 }),
                );
            }
            if let Some(base) = trace_circle_fill(center, 6.5) {
                window.paint_path(base, trace_hsla(theme.bg_elevated, 1.0));
            }
            if let Some(ring) = trace_circle_ring(center, 6.5, 1.6) {
                window.paint_path(ring, trace_hsla(active_color, 0.95));
            }
            if let Some(core) = trace_circle_fill(center, 3.2) {
                window.paint_path(core, trace_hsla(active_color, 1.0));
            }
            if let Some(glint) = trace_circle_fill(point(px(cx - 0.8), px(cy - 0.8)), 1.1) {
                window.paint_path(glint, trace_hsla(0xffffff, 0.85));
            }
        } else if active && failed {
            // Crisp crimson fault beacon with vector × mark.
            if let Some(halo) = trace_circle_fill(center, 11.0) {
                window.paint_path(halo, trace_hsla(theme.error, 0.20));
            }
            if let Some(disc) = trace_circle_fill(center, 6.8) {
                window.paint_path(disc, trace_hsla(theme.error, 1.0));
            }
            let mut cross = gpui::PathBuilder::stroke(px(1.6));
            cross.move_to(point(px(cx - 2.6), px(cy - 2.6)));
            cross.line_to(point(px(cx + 2.6), px(cy + 2.6)));
            cross.move_to(point(px(cx + 2.6), px(cy - 2.6)));
            cross.line_to(point(px(cx - 2.6), px(cy + 2.6)));
            if let Ok(path) = cross.build() {
                window.paint_path(path, trace_hsla(0xffffff, 0.96));
            }
        } else if completed {
            // Completed emerald jewel node with crisp vector checkmark.
            let done_color = theme.success;
            if let Some(halo) = trace_circle_fill(center, 8.5) {
                window.paint_path(
                    halo,
                    trace_hsla(done_color, if light { 0.14 } else { 0.18 }),
                );
            }
            if let Some(disc) = trace_circle_fill(center, 6.0) {
                window.paint_path(disc, trace_hsla(done_color, 1.0));
            }
            let mut check = gpui::PathBuilder::stroke(px(1.55));
            check.move_to(point(px(cx - 2.6), px(cy + 0.1)));
            check.line_to(point(px(cx - 0.7), px(cy + 2.1)));
            check.line_to(point(px(cx + 2.9), px(cy - 2.0)));
            if let Ok(path) = check.build() {
                window.paint_path(path, trace_hsla(0xffffff, 0.96));
            }
        } else {
            // Quiet pending node.
            if let Some(disc) = trace_circle_fill(center, 3.8) {
                window.paint_path(disc, trace_hsla(theme.bg_elevated, 1.0));
            }
            if let Some(ring) = trace_circle_ring(center, 3.8, 1.35) {
                window.paint_path(
                    ring,
                    trace_hsla(theme.border, if light { 0.85 } else { 0.72 }),
                );
            }
        }
    }
}

fn render_connection_stage_path(
    tokens: &ThemeTokens,
    i18n: &I18n,
    attempt_id: &str,
    event: &ConnectionTraceEvent,
    history: &VecDeque<ConnectionTraceEvent>,
) -> AnyElement {
    let (stages, current) = connection_trace_stage_list(event.stage, history);
    let failed = event.status == ConnectionTraceStatus::Failed;
    let ready = event.status == ConnectionTraceStatus::Ready;
    let stage_count = stages.len();
    let tokens_copy = *tokens;

    let build_track_canvas = move |phase: f32| {
        canvas(
            |_, _, _| (),
            move |bounds, (), window, _| {
                paint_connection_signal_track(
                    &tokens_copy,
                    stage_count,
                    current,
                    ready,
                    failed,
                    phase,
                    window,
                    bounds,
                );
            },
        )
        .w_full()
        .h(px(34.0))
    };

    let track_visual: AnyElement =
        if !failed && tokens.motion.enabled && tokens.motion.spatial_enabled {
            if ready {
                div()
                    .w_full()
                    .h(px(34.0))
                    .with_animation(
                        format!("connection-signal-ready-{attempt_id}"),
                        Animation::new(oxideterm_gpui_ui::motion::scaled_duration(tokens, 560)),
                        move |slot, progress| slot.child(build_track_canvas(progress)),
                    )
                    .into_any_element()
            } else {
                div()
                    .w_full()
                    .h(px(34.0))
                    .with_animation(
                        format!("connection-signal-live-{attempt_id}-{current}"),
                        Animation::new(oxideterm_gpui_ui::motion::scaled_duration(tokens, 1350))
                            .repeat(),
                        move |slot, progress| slot.child(build_track_canvas(progress)),
                    )
                    .into_any_element()
            }
        } else {
            build_track_canvas(0.0).into_any_element()
        };

    let labels = stages
        .iter()
        .enumerate()
        .map(|(index, (_, label_key))| {
            let completed = ready || index < current;
            let active = !ready && index == current.min(stage_count.saturating_sub(1));
            let text_color = if failed && active {
                rgb(tokens.ui.error)
            } else if active {
                rgb(tokens.ui.text_heading)
            } else if completed {
                rgb(tokens.ui.text_secondary)
            } else {
                rgba((tokens.ui.text_muted << 8) | 0xa8)
            };
            div()
                .flex_1()
                .min_w_0()
                .px(px(2.0))
                .truncate()
                .text_align(gpui::TextAlign::Center)
                .text_size(px(11.0))
                .line_height(px(14.0))
                .font_weight(if active {
                    gpui::FontWeight::MEDIUM
                } else {
                    gpui::FontWeight::NORMAL
                })
                .text_color(text_color)
                .child(i18n.t(label_key))
                .into_any_element()
        })
        .collect::<Vec<_>>();

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(2.0))
        .child(track_visual)
        .child(div().w_full().flex().items_center().children(labels))
        .into_any_element()
}

fn render_connection_error_log(
    tokens: &ThemeTokens,
    event: &ConnectionTraceEvent,
) -> Option<AnyElement> {
    if event.status != ConnectionTraceStatus::Failed {
        return None;
    }
    let detail = event.detail.clone().filter(|detail| !detail.is_empty())?;
    Some(error_log_surface(tokens, detail))
}

fn error_log_surface(tokens: &ThemeTokens, detail: String) -> AnyElement {
    div()
        .w_full()
        .max_h(px(140.0))
        .overflow_y_scrollbar()
        .px(px(10.0))
        .py(px(8.0))
        .rounded(px(tokens.radii.md))
        .border_1()
        .border_color(rgba((tokens.ui.error << 8) | 0x66))
        .bg(rgba((tokens.ui.error << 8) | 0x12))
        .font_family(tokens.metrics.markdown_code_font_family)
        .text_size(px(11.5))
        .line_height(px(17.0))
        .text_color(rgb(tokens.ui.error))
        .whitespace_normal()
        .child(detail)
        .into_any_element()
}

pub fn diagnostic_detail_surface(tokens: &ThemeTokens, detail: String) -> AnyElement {
    // Structured diagnostic details sit inside an error card that already signals
    // failure in its rail and icon; neutral sunken ink keeps multi-line diffs legible.
    div()
        .w_full()
        .max_h(px(156.0))
        .overflow_y_scrollbar()
        .px(px(10.0))
        .py(px(8.0))
        .rounded(px(tokens.radii.md))
        .border_1()
        .border_color(rgba((tokens.ui.border << 8) | 0x73))
        .bg(rgba((tokens.ui.bg_sunken << 8) | 0xcc))
        .font_family(tokens.metrics.markdown_code_font_family)
        .text_size(px(11.0))
        .line_height(px(16.0))
        .text_color(rgb(tokens.ui.text_secondary))
        .whitespace_normal()
        .child(detail)
        .into_any_element()
}

fn connection_trace_path_index(stage: ConnectionTraceStage) -> usize {
    match stage {
        ConnectionTraceStage::Queued
        | ConnectionTraceStage::Preparing
        | ConnectionTraceStage::OpeningTransport => 0,
        ConnectionTraceStage::SshHandshake | ConnectionTraceStage::HostKey => 1,
        ConnectionTraceStage::Authentication
        | ConnectionTraceStage::KerberosCredentials
        | ConnectionTraceStage::GssapiExchange
        | ConnectionTraceStage::FallbackAuthentication => 2,
        ConnectionTraceStage::Pty
        | ConnectionTraceStage::ShellReady
        | ConnectionTraceStage::Ready => 3,
        // BLE stages are rendered through their own path; this SSH mapping is
        // only reached if a BLE stage ever arrives on a non-BLE card.
        ConnectionTraceStage::BleOpeningAdapter
        | ConnectionTraceStage::BleDirectConnect
        | ConnectionTraceStage::BleScanning
        | ConnectionTraceStage::BleMatching
        | ConnectionTraceStage::BleVerifyingService => 0,
        ConnectionTraceStage::BleReady => 3,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum TraceTransport {
    Ssh,
    Ble,
}

/// Derives the card flavor from the stage vocabulary so BLE progress events do
/// not need a parallel event type just to change the badge and stage labels.
fn connection_trace_transport(stage: ConnectionTraceStage) -> TraceTransport {
    match stage {
        ConnectionTraceStage::BleOpeningAdapter
        | ConnectionTraceStage::BleDirectConnect
        | ConnectionTraceStage::BleScanning
        | ConnectionTraceStage::BleMatching
        | ConnectionTraceStage::BleVerifyingService
        | ConnectionTraceStage::BleReady => TraceTransport::Ble,
        _ => TraceTransport::Ssh,
    }
}

pub fn coalesce_connection_trace_running_events(
    events: Vec<ConnectionTraceEvent>,
) -> Vec<ConnectionTraceEvent> {
    let mut coalesced = Vec::with_capacity(events.len());
    let mut pending_running_by_attempt = HashMap::<String, usize>::new();
    for event in events {
        if event.status == ConnectionTraceStatus::Running {
            if let Some(index) = pending_running_by_attempt.get(&event.attempt_id).copied() {
                coalesced[index] = event;
            } else {
                pending_running_by_attempt.insert(event.attempt_id.clone(), coalesced.len());
                coalesced.push(event);
            }
        } else {
            pending_running_by_attempt.remove(&event.attempt_id);
            coalesced.push(event);
        }
    }
    coalesced
}
fn connection_trace_title(i18n: &I18n, event: &ConnectionTraceEvent) -> String {
    let label = event
        .label
        .clone()
        .filter(|label| !label.is_empty())
        .unwrap_or_else(|| {
            if event.node_id.0.is_empty() {
                i18n.t("connections.trace.target_unknown")
            } else {
                event.node_id.0.clone()
            }
        });
    let chain_title = event
        .step_index
        .zip(event.total_steps)
        .filter(|(_, total)| *total > 1);
    if event.status == ConnectionTraceStatus::Failed {
        if let Some((current, total)) = chain_title {
            return i18n
                .t("connections.trace.failure.hop")
                .replace("{{current}}", &current.to_string())
                .replace("{{total}}", &total.to_string())
                .replace("{{label}}", &label);
        }
        return i18n
            .t("connections.trace.failed")
            .replace("{{label}}", &label);
    }
    match (event.mode, chain_title) {
        (ConnectionTraceMode::Reconnect, Some((current, total))) => i18n
            .t("connections.trace.reconnecting_chain")
            .replace("{{current}}", &current.to_string())
            .replace("{{total}}", &total.to_string())
            .replace("{{label}}", &label),
        (ConnectionTraceMode::Connect, Some((current, total))) => i18n
            .t("connections.trace.connecting_chain")
            .replace("{{current}}", &current.to_string())
            .replace("{{total}}", &total.to_string())
            .replace("{{label}}", &label),
        (ConnectionTraceMode::Reconnect, None) => i18n
            .t("connections.trace.reconnecting")
            .replace("{{label}}", &label),
        (ConnectionTraceMode::Connect, None) => i18n
            .t("connections.trace.connecting")
            .replace("{{label}}", &label),
    }
}

fn connection_trace_status_text(i18n: &I18n, event: &ConnectionTraceEvent) -> String {
    if event.status == ConnectionTraceStatus::Ready {
        return i18n.t("connections.trace.connected").replace(
            "{{elapsed}}",
            &format_connection_trace_elapsed(event.elapsed_ms),
        );
    }
    event
        .detail
        .clone()
        .unwrap_or_else(|| i18n.t(connection_trace_stage_key(event.stage)))
}
fn connection_trace_stage_key(stage: ConnectionTraceStage) -> &'static str {
    match stage {
        ConnectionTraceStage::Queued => "connections.trace.stage.queued",
        ConnectionTraceStage::Preparing => "connections.trace.stage.preparing",
        ConnectionTraceStage::OpeningTransport => "connections.trace.stage.opening_transport",
        ConnectionTraceStage::SshHandshake => "connections.trace.stage.ssh_handshake",
        ConnectionTraceStage::HostKey => "connections.trace.stage.host_key",
        ConnectionTraceStage::Authentication => "connections.trace.stage.authentication",
        ConnectionTraceStage::KerberosCredentials => "connections.trace.stage.kerberos_credentials",
        ConnectionTraceStage::GssapiExchange => "connections.trace.stage.gssapi_exchange",
        ConnectionTraceStage::FallbackAuthentication => {
            "connections.trace.stage.fallback_authentication"
        }
        ConnectionTraceStage::Pty => "connections.trace.stage.pty",
        ConnectionTraceStage::ShellReady => "connections.trace.stage.shell_ready",
        ConnectionTraceStage::Ready => "connections.trace.stage.ready",
        ConnectionTraceStage::BleOpeningAdapter => "connections.trace.stage.ble_opening_adapter",
        ConnectionTraceStage::BleDirectConnect => "connections.trace.stage.ble_direct_connect",
        ConnectionTraceStage::BleScanning => "connections.trace.stage.ble_scanning",
        ConnectionTraceStage::BleMatching => "connections.trace.stage.ble_matching",
        ConnectionTraceStage::BleVerifyingService => {
            "connections.trace.stage.ble_verifying_service"
        }
        ConnectionTraceStage::BleReady => "connections.trace.stage.ble_ready",
    }
}

fn format_connection_trace_elapsed(ms: u64) -> String {
    if ms < 10_000 {
        format!("{:.1}s", ms as f64 / 1000.0)
    } else {
        format!("{}s", (ms + 500) / 1000)
    }
}
