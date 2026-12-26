//! Window transients share one deadline, including the exit animation after dismissal.
use gpui::{
    AnchoredPositionMode, Animation, AnimationExt, AnyElement, App, Context, Corner, MouseButton,
    Task, Window, anchored, deferred, prelude::*, px,
};
use oxideterm_gpui_ui::{
    motion::ExitPhase,
    toast::{ToastVariant, ToastView, toast_close},
    toaster::toaster,
    tooltip::tooltip_surface,
};
use oxideterm_theme::ThemeTokens;
use std::{collections::HashMap, rc::Rc, time::Duration};
use web_time::Instant;
const TOAST_LIMIT: usize = oxideterm_notification_center::DEFAULT_NOTIFICATION_CAPACITY;
const VISIBLE_TOASTS: usize = 6;

/// Display-only delivery. Action callbacks stay on the owning entity.
#[derive(Clone)]
pub struct ToastInbox<N> {
    pending: std::sync::Arc<std::sync::Mutex<std::collections::VecDeque<N>>>,
    wake: oxideterm_workspace::delivery::ActiveDeliveryWake,
    prepare: fn(N) -> N,
    important: fn(&N) -> bool,
    same: fn(&N, &N) -> bool,
}

impl<N> ToastInbox<N> {
    pub fn new(
        wake: oxideterm_workspace::delivery::ActiveDeliveryWake,
        prepare: fn(N) -> N,
        important: fn(&N) -> bool,
        same: fn(&N, &N) -> bool,
    ) -> Self {
        Self {
            pending: Default::default(),
            wake,
            prepare,
            important,
            same,
        }
    }

    pub fn send(&self, notice: N) -> Result<(), std::sync::mpsc::SendError<N>> {
        let notice = (self.prepare)(notice);
        let mut queue = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        if self.wake.is_stopped() {
            return Err(std::sync::mpsc::SendError(notice));
        }
        if queue.back().is_some_and(|last| (self.same)(last, &notice)) {
            return Ok(());
        }
        if queue.len() >= TOAST_LIMIT {
            if let Some(i) = queue.iter().position(|item| !(self.important)(item)) {
                queue.remove(i);
            } else if (self.important)(&notice) {
                queue.pop_front();
            } else {
                return Err(std::sync::mpsc::SendError(notice));
            }
        }
        queue.push_back(notice);
        drop(queue);
        self.wake.mark();
        Ok(())
    }

    pub fn drain(&self, mut receive: impl FnMut(N)) -> bool {
        let start = Instant::now();
        let mut processed = 0;
        while oxideterm_workspace::delivery::NOTIFICATION_DELIVERY_BUDGET
            .allows_next(processed, start.elapsed())
        {
            let next = self
                .pending
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .pop_front();
            let Some(notice) = next else {
                return false;
            };
            receive(notice);
            processed += 1;
        }
        !self
            .pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_empty()
    }
}

pub const TOOLTIP_DELAY: Duration = Duration::from_millis(300);
pub const TOOLTIP_EXIT_DURATION: Duration = Duration::from_millis(90);
pub const TOOLTIP_REENTRY_WINDOW: Duration = Duration::from_millis(250);
pub const TOOLTIP_ENTER_OFFSET_Y: f32 = 3.0;
pub const TOOLTIP_SWITCH_ROW_TOLERANCE: f32 = 12.0;
pub const TOOLTIP_SWITCH_MAX_DISTANCE: f32 = 96.0;
#[derive(Clone, Debug)]
pub struct OverlayToast<N, A> {
    id: u64,
    pub notice: N,
    important: bool,
    pub action: Option<A>,
    expires_at: Instant,
    remove_at: Option<Instant>,
    presence: oxideterm_gpui_ui::motion::ExitPresence,
}
#[derive(Clone, Debug)]
pub struct WorkspaceTooltip {
    generation: u64,
    remove_at: Option<Instant>,
    fade_from: f32,
    pub opacity: std::rc::Rc<std::cell::Cell<f32>>,
    position_from: gpui::Point<f32>,
    pub position: std::rc::Rc<std::cell::Cell<gpui::Point<f32>>>,
    pub switching: bool,
    pub id: String,
    pub label: String,
    pub x: f32,
    pub y: f32,
}

impl WorkspaceTooltip {
    pub fn new(id: String, label: String, position: gpui::Point<f32>, generation: u64) -> Self {
        let position_from = gpui::point(position.x, position.y + TOOLTIP_ENTER_OFFSET_Y);
        Self {
            generation,
            remove_at: None,
            fade_from: 0.0,
            opacity: std::rc::Rc::new(std::cell::Cell::new(0.0)),
            position_from,
            position: std::rc::Rc::new(std::cell::Cell::new(position_from)),
            switching: false,
            id,
            label,
            x: position.x,
            y: position.y,
        }
    }
}

#[derive(Clone, Debug)]
struct WorkspaceTooltipPending {
    pub id: String,
    pub label: String,
    pub x: f32,
    pub y: f32,
    generation: u64,
    show_at: Instant,
}
pub struct TransientOverlays<N, A> {
    pub control_exit_duration: Duration,
    next_toast_id: u64,
    toast_deadline: Option<Instant>,
    pub standard_toasts: Vec<OverlayToast<N, A>>,
    plugin_progress_toasts: HashMap<String, OverlayToast<N, A>>,
    pub tooltip: Option<WorkspaceTooltip>,
    tooltip_pending: Option<WorkspaceTooltipPending>,
    tooltip_generation: u64,
    tooltip_warm_until: Option<Instant>,
    suppressed_tooltip_id: Option<String>,
}
impl<N, A> TransientOverlays<N, A> {
    pub fn new(control_exit_duration: Duration) -> Self {
        Self {
            control_exit_duration,
            next_toast_id: 1,
            toast_deadline: None,
            standard_toasts: Vec::new(),
            plugin_progress_toasts: HashMap::new(),
            tooltip: None,
            tooltip_pending: None,
            tooltip_generation: 0,
            tooltip_warm_until: None,
            suppressed_tooltip_id: None,
        }
    }
    pub fn set_exit_duration(&mut self, duration: Duration) -> bool {
        self.control_exit_duration = duration;
        if duration.is_zero() && self.tooltip.as_ref().is_some_and(|t| t.remove_at.is_some()) {
            self.tooltip = None;
            true
        } else {
            false
        }
    }
    pub fn push_notice(&mut self, notice: N, ttl: Duration, action: Option<A>, now: Instant) {
        self.push_prioritized(notice, ttl, action, now, false);
    }

    pub fn push_prioritized(
        &mut self,
        notice: N,
        ttl: Duration,
        action: Option<A>,
        now: Instant,
        important: bool,
    ) {
        let important = important || action.is_some();
        if self.standard_toasts.len() >= TOAST_LIMIT {
            let candidate = self
                .standard_toasts
                .iter()
                .position(|t| !t.important)
                .or_else(|| {
                    important
                        .then(|| self.standard_toasts.iter().position(|t| t.action.is_none()))
                        .flatten()
                });
            if let Some(index) = candidate {
                self.standard_toasts.remove(index);
            } else if action.is_none() {
                return;
            } else {
                self.standard_toasts.remove(0);
            }
        }
        self.toast_deadline = min_deadline(self.toast_deadline, Some(now + ttl));
        let id = self.next_toast_id;
        self.next_toast_id = self.next_toast_id.wrapping_add(1).max(1);
        self.standard_toasts.push(OverlayToast {
            id,
            notice,
            important,
            action,
            expires_at: now + ttl,
            remove_at: None,
            presence: oxideterm_gpui_ui::motion::ExitPresence::visible(),
        });
    }

    pub fn upsert_plugin_progress(&mut self, key: String, notice: N, ttl: Duration, now: Instant) {
        let expires_at = now + ttl;
        self.toast_deadline = min_deadline(self.toast_deadline, Some(expires_at));
        if let Some(toast) = self.plugin_progress_toasts.get_mut(&key) {
            toast.notice = notice;
            toast.expires_at = expires_at;
            toast.remove_at = None;
            if toast.presence.phase() == oxideterm_gpui_ui::motion::ExitPhase::Exiting {
                toast.presence.reopen();
            }
            return;
        }
        let id = self.next_toast_id;
        self.next_toast_id = self.next_toast_id.wrapping_add(1).max(1);
        if self.plugin_progress_toasts.len() >= TOAST_LIMIT
            && let Some(old) = self
                .plugin_progress_toasts
                .iter()
                .min_by_key(|(_, t)| t.id)
                .map(|(k, _)| k.clone())
        {
            self.plugin_progress_toasts.remove(&old);
        }
        self.plugin_progress_toasts.insert(
            key,
            OverlayToast {
                id,
                notice,
                action: None,
                important: false,
                expires_at,
                remove_at: None,
                presence: oxideterm_gpui_ui::motion::ExitPresence::visible(),
            },
        );
    }

    pub fn queue_tooltip(
        &mut self,
        id: String,
        label: String,
        x: f32,
        y: f32,
        now: Instant,
    ) -> bool {
        if self.suppressed_tooltip_id.as_deref() == Some(id.as_str()) {
            return false;
        }
        // Entering another trigger lifts any previous trigger's press suppression.
        self.suppressed_tooltip_id = None;
        if let Some(tooltip) = self.tooltip.as_mut()
            && tooltip.id == id
            && tooltip.remove_at.is_none_or(|deadline| now < deadline)
        {
            let resumed = tooltip.remove_at.take().is_some();
            if resumed {
                self.tooltip_generation = self.tooltip_generation.wrapping_add(1);
                tooltip.generation = self.tooltip_generation;
                tooltip.fade_from = tooltip.opacity.get();
                tooltip.position_from = tooltip.position.get();
                tooltip.switching = true;
                tooltip.x = x;
                tooltip.y = y;
            }
            // A visible hint stays still while the pointer moves within its trigger.
            let changed = resumed || tooltip.label != label;
            tooltip.label = label;
            return changed;
        }
        if let Some(pending) = self.tooltip_pending.as_mut()
            && pending.id == id
        {
            pending.label = label;
            pending.x = x;
            pending.y = y;
            return false;
        }
        self.tooltip_generation = self.tooltip_generation.wrapping_add(1);
        let previous = self
            .tooltip
            .take()
            .filter(|tooltip| tooltip.remove_at.is_none_or(|deadline| now < deadline));
        let warm = previous.is_some() || self.tooltip_warm_until.is_some_and(|until| now < until);
        if warm {
            self.tooltip_pending = None;
            let mut tooltip =
                WorkspaceTooltip::new(id, label, gpui::point(x, y), self.tooltip_generation);
            if let Some(previous) = previous
                && (previous.y - y).abs() <= TOOLTIP_SWITCH_ROW_TOLERANCE
                && (previous.x - x).abs() <= TOOLTIP_SWITCH_MAX_DISTANCE
            {
                tooltip.fade_from = previous.opacity.get();
                tooltip.position_from = previous.position.get();
                tooltip.position.set(tooltip.position_from);
                tooltip.switching = true;
            }
            self.tooltip = Some(tooltip);
            return true;
        }
        self.tooltip_pending = Some(WorkspaceTooltipPending {
            id,
            label,
            x,
            y,
            generation: self.tooltip_generation,
            show_at: now + TOOLTIP_DELAY,
        });
        true
    }

    pub fn clear_tooltip(&mut self, id: &str, now: Instant) -> bool {
        if self.suppressed_tooltip_id.as_deref() == Some(id) {
            self.suppressed_tooltip_id = None;
        }
        let mut changed = false;
        if self
            .tooltip_pending
            .as_ref()
            .is_some_and(|pending| pending.id == id)
        {
            self.tooltip_pending = None;
            self.tooltip_generation = self.tooltip_generation.wrapping_add(1);
            changed = true;
        }
        if let Some(tooltip) = self.tooltip.as_mut()
            && tooltip.id == id
            && tooltip.remove_at.is_none()
        {
            self.tooltip_warm_until = Some(now + TOOLTIP_REENTRY_WINDOW);
            if self.control_exit_duration.is_zero() {
                self.tooltip = None;
            } else {
                self.tooltip_generation = self.tooltip_generation.wrapping_add(1);
                tooltip.generation = self.tooltip_generation;
                tooltip.fade_from = tooltip.opacity.get();
                tooltip.position_from = tooltip.position.get();
                tooltip.remove_at =
                    Some(now + self.control_exit_duration.min(TOOLTIP_EXIT_DURATION));
            }
            changed = true;
        }
        changed
    }

    /// Immediately dismisses any active or pending tooltip (without exit animation)
    /// and prevents the given trigger from re-queuing until the pointer leaves it.
    pub fn suppress_tooltip(&mut self, id: String) -> bool {
        self.suppressed_tooltip_id = Some(id);
        self.tooltip_warm_until = None;
        let visible = self.tooltip.take().is_some();
        let pending = self.tooltip_pending.take().is_some();
        let changed = visible || pending;
        if changed {
            self.tooltip_generation = self.tooltip_generation.wrapping_add(1);
        }
        changed
    }

    /// Suppresses whichever tooltip is currently visible or queued, typically on pointer press.
    pub fn suppress_active_tooltip(&mut self) -> bool {
        let active_id = self
            .tooltip
            .as_ref()
            .map(|tooltip| tooltip.id.clone())
            .or_else(|| {
                self.tooltip_pending
                    .as_ref()
                    .map(|pending| pending.id.clone())
            });
        if let Some(id) = active_id {
            self.suppress_tooltip(id)
        } else {
            self.tooltip_warm_until = None;
            false
        }
    }

    pub fn clear_all_tooltips(&mut self) -> bool {
        self.tooltip_warm_until = None;
        self.suppressed_tooltip_id = None;
        let visible = self.tooltip.take().is_some();
        let pending = self.tooltip_pending.take().is_some();
        let changed = visible || pending;
        if changed {
            self.tooltip_generation = self.tooltip_generation.wrapping_add(1);
        }
        changed
    }

    pub fn begin_standard_exit(&mut self, toast_id: u64, now: Instant) -> bool {
        let Some(toast) = self
            .standard_toasts
            .iter_mut()
            .find(|toast| toast.id == toast_id)
        else {
            return false;
        };
        if toast.presence.begin_exit().is_none() {
            return false;
        }
        if self.control_exit_duration.is_zero() {
            self.standard_toasts.retain(|toast| toast.id != toast_id);
        } else {
            toast.remove_at = Some(now + self.control_exit_duration);
        }
        self.recompute_toast_deadline();
        true
    }

    pub fn dismiss_plugin_progress(&mut self, key: &str, now: Instant) -> bool {
        let Some(toast) = self.plugin_progress_toasts.get_mut(key) else {
            return false;
        };
        if toast.presence.begin_exit().is_none() {
            return false;
        }
        if self.control_exit_duration.is_zero() {
            self.plugin_progress_toasts.remove(key);
        } else {
            toast.remove_at = Some(now + self.control_exit_duration);
        }
        self.recompute_toast_deadline();
        true
    }

    pub fn process_due_deadlines(&mut self, now: Instant) -> bool {
        let mut changed = false;
        if self
            .tooltip
            .as_ref()
            .is_some_and(|tooltip| tooltip.remove_at.is_some_and(|deadline| deadline <= now))
        {
            self.tooltip = None;
            changed = true;
        }
        if self
            .tooltip_pending
            .as_ref()
            .is_some_and(|pending| pending.show_at <= now)
            && let Some(pending) = self.tooltip_pending.take()
            && pending.generation == self.tooltip_generation
        {
            self.tooltip = Some(WorkspaceTooltip::new(
                pending.id,
                pending.label,
                gpui::point(pending.x, pending.y),
                pending.generation,
            ));
            changed = true;
        }
        if self.toast_deadline.is_some_and(|at| at <= now) {
            let mut next = None;
            let duration = self.control_exit_duration;
            let mut keep = |toast: &mut OverlayToast<N, A>| {
                if toast.remove_at.is_none()
                    && toast.expires_at <= now
                    && toast.presence.begin_exit().is_some()
                {
                    changed = true;
                    toast.remove_at = Some(now + duration);
                }
                let deadline = toast.remove_at.unwrap_or(toast.expires_at);
                if deadline <= now {
                    changed = true;
                    return false;
                }
                next = min_deadline(next, Some(deadline));
                true
            };
            self.standard_toasts.retain_mut(&mut keep);
            self.plugin_progress_toasts.retain(|_, toast| keep(toast));
            self.toast_deadline = next;
        }
        changed
    }

    fn recompute_toast_deadline(&mut self) {
        self.toast_deadline = self
            .standard_toasts
            .iter()
            .chain(self.plugin_progress_toasts.values())
            .map(|t| t.remove_at.unwrap_or(t.expires_at))
            .min();
    }

    pub fn next_deadline(&self) -> Option<Instant> {
        let mut next = self.tooltip_pending.as_ref().map(|pending| pending.show_at);
        next = min_deadline(
            next,
            self.tooltip.as_ref().and_then(|tooltip| tooltip.remove_at),
        );
        min_deadline(next, self.toast_deadline)
    }
    pub fn render_tooltip(&self, tokens: &ThemeTokens) -> Option<AnyElement> {
        self.tooltip.clone().map(|tip| {
            render_tooltip(
                tokens,
                tip,
                self.control_exit_duration.min(TOOLTIP_EXIT_DURATION),
            )
        })
    }
    pub fn render_toasts(
        &self,
        tokens: &ThemeTokens,
        present: impl Fn(&N) -> ToastContent,
        action_label: impl Fn(&A) -> String,
        request: Rc<dyn Fn(ToastRequest, &mut Window, &mut App)>,
    ) -> gpui::Div {
        let render = |toast: &OverlayToast<N, A>, key: Option<&String>| {
            let id = toast.id;
            let ToastContent {
                title,
                description,
                status_text,
                progress,
                variant,
            } = present(&toast.notice);
            let close_request = key.map_or(ToastRequest::Dismiss(id), |k| {
                ToastRequest::DismissProgress(k.clone())
            });
            let dismiss = request.clone();
            ToastView {
                id: key.map_or_else(|| format!("workspace-{id}"), |key| format!("plugin-{key}")),
                phase: toast.presence.phase(),
                title,
                description,
                status_text,
                progress,
                variant,
                actions: toast.action.as_ref().map(|action| {
                    let invoke = request.clone();
                    oxideterm_gpui_ui::button::button_with(
                        tokens,
                        action_label(action),
                        oxideterm_gpui_ui::button::ButtonOptions {
                            variant: oxideterm_gpui_ui::button::ButtonVariant::Outline,
                            size: oxideterm_gpui_ui::button::ButtonSize::Sm,
                            ..Default::default()
                        },
                    )
                    .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                        invoke(ToastRequest::Invoke(id), window, cx);
                        cx.stop_propagation()
                    })
                    .into_any_element()
                }),
                close: Some(
                    toast_close(tokens)
                        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                            dismiss(close_request.clone(), window, cx);
                            cx.stop_propagation()
                        })
                        .into_any_element(),
                ),
            }
        };
        let mut visible: Vec<_> = self
            .standard_toasts
            .iter()
            .rev()
            .filter(|t| t.important)
            .map(|t| (t, None))
            .chain(
                self.plugin_progress_toasts
                    .iter()
                    .map(|(k, t)| (t, Some(k))),
            )
            .chain(
                self.standard_toasts
                    .iter()
                    .rev()
                    .filter(|t| !t.important)
                    .map(|t| (t, None)),
            )
            .take(VISIBLE_TOASTS)
            .collect();
        visible.sort_unstable_by_key(|(t, _)| t.id);
        toaster(tokens, visible.into_iter().map(|(t, key)| render(t, key)))
    }
    pub fn action(&self, id: u64) -> Option<&A> {
        self.standard_toasts
            .iter()
            .find(|t| t.id == id && t.presence.phase() == ExitPhase::Visible)?
            .action
            .as_ref()
    }
}
#[derive(Clone)]
pub enum ToastRequest {
    Invoke(u64),
    Dismiss(u64),
    DismissProgress(String),
}
#[derive(Clone)]
pub struct ToastContent {
    pub title: String,
    pub description: Option<String>,
    pub status_text: Option<String>,
    pub progress: Option<f32>,
    pub variant: ToastVariant,
}

/// Drop or replace the returned task when the owning window changes its earliest deadline.
pub fn at_deadline<T: 'static>(
    deadline: Instant,
    cx: &mut Context<T>,
    due: impl FnOnce(&mut T, Instant, &mut Context<T>) + 'static,
) -> Task<()> {
    let timer = cx
        .background_executor()
        .timer(deadline.saturating_duration_since(cx.background_executor().now()));
    cx.spawn(async move |owner, cx| {
        timer.await;
        let _ = owner.update(cx, |owner, cx| {
            due(owner, cx.background_executor().now(), cx)
        });
    })
}
pub fn min_deadline(current: Option<Instant>, candidate: Option<Instant>) -> Option<Instant> {
    match (current, candidate) {
        (Some(current), Some(candidate)) => Some(current.min(candidate)),
        (Some(current), None) => Some(current),
        (None, candidate) => candidate,
    }
}
pub fn render_tooltip(
    tokens: &ThemeTokens,
    tooltip: WorkspaceTooltip,
    exit_duration: Duration,
) -> AnyElement {
    let exiting = tooltip.remove_at.is_some();
    let target = if exiting { 0.0 } else { 1.0 };
    let target_position = if exiting {
        tooltip.position_from
    } else {
        gpui::point(tooltip.x, tooltip.y)
    };
    let surface = tooltip_surface(tokens, tooltip.label, None)
        .debug_selector(|| "workspace-tooltip-surface".into());
    let anchored_surface = if !tokens.motion.enabled {
        tooltip.opacity.set(target);
        tooltip.position.set(target_position);
        anchored()
            .anchor(Corner::TopLeft)
            .position(gpui::point(px(target_position.x), px(target_position.y)))
            .position_mode(AnchoredPositionMode::Window)
            .child(surface.opacity(target))
            .into_any_element()
    } else {
        let duration = if exiting {
            exit_duration
        } else {
            oxideterm_gpui_ui::motion::duration(
                tokens,
                if tooltip.switching {
                    oxideterm_gpui_ui::motion::MotionDuration::Control
                } else {
                    oxideterm_gpui_ui::motion::MotionDuration::Micro
                },
            )
        };
        let opacity = tooltip.opacity;
        let from = tooltip.fade_from;
        let position = tooltip.position;
        let position_from = tooltip.position_from;
        let spatial = tokens.motion.spatial_enabled;
        let easing = if tooltip.switching && !exiting {
            oxideterm_gpui_ui::motion::ease_in_out_cubic
        } else {
            oxideterm_gpui_ui::motion::ease_out_cubic
        };
        let surface = surface.with_animation(
            ("workspace-tooltip-fade", tooltip.generation as usize),
            Animation::new(duration).with_easing(easing),
            move |surface, progress| {
                let value = from + (target - from) * progress;
                opacity.set(value);
                oxideterm_gpui_ui::motion::surface_opacity(surface, value)
            },
        );
        let anchor = anchored()
            .anchor(Corner::TopLeft)
            .position_mode(AnchoredPositionMode::Window)
            .child(surface);
        if spatial {
            // Move the anchor so viewport fitting applies to every animation frame.
            anchor
                .with_animation(
                    ("workspace-tooltip-position", tooltip.generation as usize),
                    Animation::new(duration).with_easing(easing),
                    move |anchor, progress| {
                        let point = gpui::point(
                            position_from.x + (target_position.x - position_from.x) * progress,
                            position_from.y + (target_position.y - position_from.y) * progress,
                        );
                        position.set(point);
                        anchor.position(gpui::point(px(point.x), px(point.y)))
                    },
                )
                .into_any_element()
        } else {
            position.set(target_position);
            anchor
                .position(gpui::point(px(target_position.x), px(target_position.y)))
                .into_any_element()
        }
    };
    deferred(anchored_surface)
        .with_priority(oxideterm_gpui_ui::modal::TAURI_TOOLTIP_LAYER_PRIORITY)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn burst_expiry_preserves_actions_and_only_removes_due_toasts() {
        let inbox = ToastInbox::new(
            Default::default(),
            |id: usize| id,
            |id| *id == 0,
            |a, b| a == b,
        );
        for id in 0..=TOAST_LIMIT {
            inbox.send(id).unwrap();
            inbox.send(id).unwrap();
        }
        let mut delivered = Vec::new();
        while inbox.drain(|id| delivered.push(id)) {}
        assert_eq!(
            delivered,
            std::iter::once(0)
                .chain(2..=TOAST_LIMIT)
                .collect::<Vec<_>>()
        );

        let now = Instant::now();
        for exit in [Duration::ZERO, Duration::from_millis(80)] {
            let mut overlays = TransientOverlays::new(exit);
            overlays.push_notice("install", Duration::from_secs(5), Some("plugin"), now);
            for _ in 0..TOAST_LIMIT + 10 {
                overlays.push_notice("update", Duration::from_secs(1), None, now);
            }
            assert_eq!(overlays.action(1), Some(&"plugin"));
            let due = now + Duration::from_secs(1);
            overlays.process_due_deadlines(due);
            if !exit.is_zero() {
                assert_eq!(overlays.next_deadline(), Some(due + exit));
                overlays.process_due_deadlines(due + exit);
            }
            assert_eq!(
                overlays
                    .standard_toasts
                    .iter()
                    .map(|t| t.notice)
                    .collect::<Vec<_>>(),
                ["install"]
            );
            assert_eq!(overlays.next_deadline(), Some(now + Duration::from_secs(5)));
        }
    }

    #[test]
    fn suppressed_tooltip_dismisses_immediately_and_stays_hidden_until_leave() {
        let mut overlays: TransientOverlays<(), ()> =
            TransientOverlays::new(Duration::from_millis(120));
        let t0 = Instant::now();

        assert!(overlays.queue_tooltip("copy-btn".into(), "Copy".into(), 10.0, 20.0, t0,));
        let t_shown = t0 + TOOLTIP_DELAY + Duration::from_millis(1);
        assert!(overlays.process_due_deadlines(t_shown));
        assert_eq!(
            overlays.tooltip.as_ref().map(|t| t.id.as_str()),
            Some("copy-btn")
        );

        // Pressing the trigger removes the tooltip immediately (no exit fade)
        // and blocks re-queueing while the pointer remains inside the trigger.
        assert!(overlays.suppress_active_tooltip());
        assert!(overlays.tooltip.is_none());
        assert!(!overlays.queue_tooltip(
            "copy-btn".into(),
            "Copy".into(),
            11.0,
            20.0,
            t_shown + Duration::from_millis(10),
        ));
        assert!(overlays.tooltip.is_none());
        assert!(overlays.next_deadline().is_none());

        // Leaving the trigger lifts suppression so a future hover queues normally.
        overlays.clear_tooltip("copy-btn", t_shown + Duration::from_millis(20));
        assert!(overlays.queue_tooltip(
            "copy-btn".into(),
            "Copy".into(),
            10.0,
            20.0,
            t_shown + Duration::from_millis(30),
        ));
        assert!(overlays.next_deadline().is_some());

        // Suppressing one trigger still allows hovering a different trigger immediately.
        assert!(overlays.suppress_tooltip("copy-btn".into()));
        assert!(overlays.queue_tooltip(
            "paste-btn".into(),
            "Paste".into(),
            40.0,
            20.0,
            t_shown + Duration::from_millis(40),
        ));
        assert!(overlays.next_deadline().is_some());
    }
}
