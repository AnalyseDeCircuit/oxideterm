//! Window transients share one deadline, including the exit animation after dismissal.
use gpui::{
    AnchoredPositionMode, Animation, AnimationExt, AnyElement, App, Context, Corner, MouseButton,
    SharedString, Task, Window, anchored, deferred, prelude::*, px,
};
use oxideterm_gpui_ui::{
    motion::{ExitPhase, ExitPresence},
    rising_notice::{RisingNoticeKind, is_docked_notice},
    toast::{ToastVariant, ToastView, toast_close},
    toaster::toaster,
    tooltip::tooltip_surface,
};
use oxideterm_theme::ThemeTokens;
use std::{cell::Cell, collections::HashMap, rc::Rc, time::Duration};
use web_time::Instant;
pub const TOOLTIP_DELAY: Duration = Duration::from_millis(300);
pub const TOOLTIP_EXIT_DURATION: Duration = Duration::from_millis(90);
pub const TOOLTIP_REENTRY_WINDOW: Duration = Duration::from_millis(250);
pub const TOOLTIP_ENTER_OFFSET_Y: f32 = 3.0;
pub const TOOLTIP_SWITCH_ROW_TOLERANCE: f32 = 12.0;
pub const TOOLTIP_SWITCH_MAX_DISTANCE: f32 = 96.0;
/// Rising notices are transient confirmations, so they never take the whole
/// viewport; older rows leave first once the limit is exceeded.
pub const RISING_NOTICE_VISIBLE_LIMIT: usize = 3;
/// Docked persistent notices never expire, so the dock column is capped: once
/// a new arrival lands (`finish_dock_rise`) and the cap is exceeded, the
/// oldest docked notice glides up past the window top (no fade: these are
/// opaque persistent rows) while the remaining rows glide up one slot.
pub const RISING_NOTICE_DOCK_LIMIT: usize = 4;
/// A window that never paints (occluded or minimized) cannot start any dwell
/// clocks, and `enforce_rising_limit` may only evict rows the host has already
/// painted. This ceiling bounds that backlog; the oldest never-painted rows go
/// because the user could not have read them, while the newest ones survive so
/// restoring the window still shows what just happened.
pub const RISING_NOTICE_PENDING_LIMIT: usize = RISING_NOTICE_VISIBLE_LIMIT;
#[derive(Clone, Debug)]
pub struct OverlayToast<N, A> {
    id: u64,
    pub notice: N,
    pub action: Option<A>,
    expires_at: Instant,
    remove_at: Option<Instant>,
    presence: ExitPresence,
}
#[derive(Clone, Debug)]
struct RisingNoticeEntry {
    id: u64,
    key: String,
    /// Resolved display content, cached at push time so per-frame snapshots
    /// never re-derive or clone the message text.
    content: RisingNoticeContent,
    count: u32,
    foreground: Option<u32>,
    /// Persistent notices dock at the top edge once the dwell ends and are
    /// removed only by an explicit close, never by a deadline.
    persistent: bool,
    /// Whether the arrival flash plays for this notice.
    flash: bool,
    ttl: Duration,
    expires_at: Instant,
    remove_at: Option<Instant>,
    presence: ExitPresence,
    /// Whether the host has painted this notice at least once; the dwell clock
    /// stays stopped until then so a busy UI thread cannot eat the reading time.
    presented: bool,
    /// Bumped on every aggregate so the host can replay the arrival flash when
    /// the counter grows; the flash element id embeds it, and a new id remounts
    /// the animation.
    generation: u64,
    /// Generation recorded when this notice docked; a dock-time remount of the
    /// flash element must not replay the flash, so the host suppresses it while
    /// the two generations match.
    dock_generation: u64,
    /// When the pointer started resting on this notice; while set the whole
    /// lifecycle is frozen so hovering cannot consume the reading time.
    hovered_at: Option<Instant>,
}
/// Host-supplied display fields for one queued rising notice. Text lives in
/// `SharedString` so the per-frame render snapshot only bumps refcounts.
#[derive(Clone, Debug)]
pub struct RisingNoticeContent {
    pub title: SharedString,
    pub description: Option<SharedString>,
    pub kind: RisingNoticeKind,
}
/// Read-only snapshot consumed by the host that owns text selection and copy.
pub struct RisingNoticeViewData {
    pub id: u64,
    pub phase: ExitPhase,
    pub count: u32,
    /// Aggregation generation; changes whenever the counter grows so the host
    /// can replay the arrival flash.
    pub generation: u64,
    pub title: SharedString,
    pub description: Option<SharedString>,
    pub kind: RisingNoticeKind,
    pub foreground: Option<u32>,
    pub hovered: bool,
    pub persistent: bool,
    /// Whether the arrival flash plays for this notice.
    pub flash: bool,
    /// Whether the flash overlay should currently render: false only for a
    /// persistent notice whose dock-time remount would otherwise replay the
    /// flash without a count bump.
    pub flash_replay: bool,
    /// The dock depth cap chose this docked notice for eviction: it glides up
    /// out of the dock stack instead of rising, and the queue drops its row
    /// once the glide clears the window top.
    pub dock_evicted: bool,
}
#[derive(Clone, Debug)]
pub struct WorkspaceTooltip {
    generation: u64,
    remove_at: Option<Instant>,
    fade_from: f32,
    pub opacity: Rc<Cell<f32>>,
    position_from: gpui::Point<f32>,
    pub position: Rc<Cell<gpui::Point<f32>>>,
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
            opacity: Rc::new(Cell::new(0.0)),
            position_from,
            position: Rc::new(Cell::new(position_from)),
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
    /// Rising notices drift for much longer than control surfaces; keep their
    /// removal deadline separate so the queue is not cut mid-flight. `None`
    /// until the host configures it: an exit before that removes instantly
    /// instead of cutting a longer animation short.
    rising_exit_duration: Option<Duration>,
    next_toast_id: u64,
    pub standard_toasts: Vec<OverlayToast<N, A>>,
    plugin_progress_toasts: HashMap<String, OverlayToast<N, A>>,
    rising_notices: Vec<RisingNoticeEntry>,
    pub tooltip: Option<WorkspaceTooltip>,
    tooltip_pending: Option<WorkspaceTooltipPending>,
    tooltip_generation: u64,
    tooltip_warm_until: Option<Instant>,
}
impl<N, A> TransientOverlays<N, A> {
    pub fn new(control_exit_duration: Duration) -> Self {
        Self {
            control_exit_duration,
            rising_exit_duration: None,
            next_toast_id: 1,
            standard_toasts: Vec::new(),
            plugin_progress_toasts: HashMap::new(),
            rising_notices: Vec::new(),
            tooltip: None,
            tooltip_pending: None,
            tooltip_generation: 0,
            tooltip_warm_until: None,
        }
    }
    pub fn set_rising_exit_duration(&mut self, duration: Duration) {
        self.rising_exit_duration = Some(duration);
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
        let id = self.alloc_id();
        self.standard_toasts.push(OverlayToast {
            id,
            notice,
            action,
            expires_at: now + ttl,
            remove_at: None,
            presence: ExitPresence::visible(),
        });
    }

    /// Queue a top-center notice. Consecutive updates of the same operation
    /// only bump the counter and restart the timer, so a burst of identical
    /// messages stays one pill instead of stacking duplicates.
    pub fn push_rising_notice(
        &mut self,
        key: String,
        content: RisingNoticeContent,
        foreground: Option<u32>,
        persistent: bool,
        flash: bool,
        ttl: Duration,
        now: Instant,
    ) {
        let expires_at = now + ttl;
        if let Some(entry) = self.rising_notices.last_mut()
            && entry.key == key
            // A row already being squeezed out of the dock is leaving: its
            // view has no dock rise origin, so reviving it by aggregation
            // would replay the whole rise from a stale flow row. The new
            // message gets its own row instead.
            && !(entry.persistent && entry.remove_at.is_some())
        {
            entry.content = content;
            entry.foreground = foreground;
            entry.count = entry.count.saturating_add(1);
            entry.generation = entry.generation.wrapping_add(1);
            // `persistent` is part of the aggregation key, so it already
            // matches this entry.
            entry.flash = flash;
            entry.ttl = ttl;
            entry.expires_at = expires_at;
            entry.remove_at = None;
            // A docked persistent notice keeps its place at the top;
            // reopening would send it back down for another rise.
            if entry.presence.phase() == ExitPhase::Exiting && !entry.persistent {
                entry.presence.reopen();
            }
            self.enforce_rising_limit(now);
            return;
        }
        let id = self.alloc_id();
        self.rising_notices.push(RisingNoticeEntry {
            id,
            key,
            content,
            count: 1,
            foreground,
            persistent,
            flash,
            ttl,
            expires_at,
            remove_at: None,
            presence: ExitPresence::visible(),
            presented: false,
            generation: 0,
            dock_generation: 0,
            hovered_at: None,
        });
        self.enforce_rising_limit(now);
    }

    /// Monotonic element id for toast entries; 0 stays reserved so a wrapped
    /// counter can never collide with the initial value.
    fn alloc_id(&mut self) -> u64 {
        let id = self.next_toast_id;
        self.next_toast_id = self.next_toast_id.wrapping_add(1).max(1);
        id
    }

    /// A docked notice finished rising into its slot. If the pile now exceeds
    /// the depth limit, squeeze out the oldest live docked row: its removal
    /// deadline is armed and the UI immediately drops it from the dock
    /// column's layout — rendering it as a gliding overlay instead — so the
    /// remaining rows glide up one slot while the squeezed row exits past the
    /// window top. Evicting at dock time instead would shift the pile while
    /// the arriving notice is still mid-flight.
    pub fn finish_dock_rise(&mut self, now: Instant, squeeze_duration: Duration) -> bool {
        // Live rows exclude ones already leaving, so repeated landings can
        // never squeeze the pile below the cap. One scan counts them and
        // records the oldest (push order) as the victim.
        let is_live_docked = |entry: &RisingNoticeEntry| {
            is_docked_notice(entry.persistent, entry.presence.phase()) && entry.remove_at.is_none()
        };
        let mut live = 0usize;
        let mut victim = None;
        for (index, entry) in self.rising_notices.iter().enumerate() {
            if is_live_docked(entry) {
                live += 1;
                if victim.is_none() {
                    victim = Some(index);
                }
            }
        }
        if live <= RISING_NOTICE_DOCK_LIMIT {
            return false;
        }
        let Some(index) = victim else {
            return false;
        };
        let entry = &mut self.rising_notices[index];
        // The row is leaving, so its hover freeze must end with the eviction:
        // the evicted view drops its hover handler and GPUI never fires
        // hover-exit for a removed handler, which would leave `hovered_at` set
        // and block the removal deadline forever.
        entry.hovered_at = None;
        // Drop the row right after the squeeze glide finishes (+frame slack);
        // by then it is fully translated out of the window, so unmounting it
        // never causes a visible jump. The glide runs at the pile's broadcast
        // pace, so the host passes that duration in; arming from the nominal
        // constant instead unmounted slow glides while the row was on screen.
        entry.remove_at = Some(now + squeeze_duration + Duration::from_millis(100));
        true
    }

    fn enforce_rising_limit(&mut self, now: Instant) {
        let mut visible = self
            .rising_notices
            .iter()
            .filter(|entry| entry.presence.phase() == ExitPhase::Visible)
            .count();
        while visible > RISING_NOTICE_VISIBLE_LIMIT {
            // Persistent notices only leave on an explicit close, and a row
            // that has never been painted must not be sacrificed for the cap
            // (it would flash through without ever resting); eviction picks
            // the oldest painted transient instead.
            let Some(oldest) = self
                .rising_notices
                .iter()
                .find(|entry| {
                    entry.presence.phase() == ExitPhase::Visible
                        && !entry.persistent
                        && entry.presented
                })
                .map(|entry| entry.id)
            else {
                break;
            };
            self.begin_rising_exit(oldest, now);
            visible -= 1;
        }
        // A hidden window cannot paint, so its rows stay unpainted and the cap
        // above can never evict them. Bound that backlog on its own; painted
        // rows are already covered by the visible and dock limits. Transients
        // go first: a persistent notice promises to stay until explicitly
        // closed, so it is only sacrificed when the backlog is entirely
        // persistent — a hard bound beats an unreachable close affordance.
        while self
            .rising_notices
            .iter()
            .filter(|entry| !entry.presented)
            .count()
            > RISING_NOTICE_PENDING_LIMIT
        {
            let unpainted = |entry: &RisingNoticeEntry| !entry.presented;
            let oldest = self
                .rising_notices
                .iter()
                .find(|entry| unpainted(entry) && !entry.persistent)
                .or_else(|| self.rising_notices.iter().find(|entry| unpainted(entry)))
                .map(|entry| entry.id);
            let Some(oldest) = oldest else {
                break;
            };
            self.rising_notices.retain(|entry| entry.id != oldest);
        }
    }

    /// Snapshot the queue for the host that renders it; text selection and
    /// copy stay owned by that host instead of this shared state. Clones are
    /// refcount bumps because the cached content holds `SharedString` text.
    pub fn rising_notice_views(&self) -> Vec<RisingNoticeViewData> {
        self.rising_notices
            .iter()
            .map(|entry| {
                let RisingNoticeContent {
                    title,
                    description,
                    kind,
                } = entry.content.clone();
                RisingNoticeViewData {
                    id: entry.id,
                    phase: entry.presence.phase(),
                    count: entry.count,
                    generation: entry.generation,
                    title,
                    description,
                    kind,
                    foreground: entry.foreground,
                    hovered: entry.hovered_at.is_some(),
                    persistent: entry.persistent,
                    flash: entry.flash,
                    flash_replay: match entry.presence.phase() {
                        ExitPhase::Visible => true,
                        // Exiting: only a count bump on a docked persistent
                        // row may replay the flash. A transient exit remounts
                        // the flash element (the motion element id changes),
                        // which would otherwise replay it for free mid-flight;
                        // transients never write `dock_generation`, so gating
                        // on the bump alone let any aggregated transient
                        // (generation > 0) flash again once its exit started.
                        ExitPhase::Exiting => {
                            entry.persistent && entry.generation != entry.dock_generation
                        }
                    },
                    dock_evicted: is_docked_notice(entry.persistent, entry.presence.phase())
                        && entry.remove_at.is_some(),
                }
            })
            .collect()
    }

    pub fn upsert_plugin_progress(&mut self, key: String, notice: N, ttl: Duration, now: Instant) {
        let expires_at = now + ttl;
        if let Some(toast) = self.plugin_progress_toasts.get_mut(&key) {
            toast.notice = notice;
            toast.expires_at = expires_at;
            toast.remove_at = None;
            if toast.presence.phase() == ExitPhase::Exiting {
                toast.presence.reopen();
            }
            return;
        }
        let id = self.alloc_id();
        self.plugin_progress_toasts.insert(
            key,
            OverlayToast {
                id,
                notice,
                action: None,
                expires_at,
                remove_at: None,
                presence: ExitPresence::visible(),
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

    pub fn clear_all_tooltips(&mut self) -> bool {
        self.tooltip_warm_until = None;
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
        true
    }

    /// Explicit dismissal skips the drift: the user already saw the notice and
    /// asked for it to leave, so waiting for a long rise would feel unresponsive.
    pub fn remove_rising_notice(&mut self, id: u64) -> bool {
        let count = self.rising_notices.len();
        self.rising_notices.retain(|entry| entry.id != id);
        count != self.rising_notices.len()
    }

    /// Start each notice's dwell clock on the first frame that can paint it.
    /// Entries waiting in the queue keep their full TTL even if the UI thread
    /// was blocked past the original enqueue-based deadline.
    pub fn mark_rising_presented(&mut self, now: Instant) -> bool {
        let mut changed = false;
        for entry in &mut self.rising_notices {
            if entry.presented {
                continue;
            }
            entry.presented = true;
            entry.expires_at = now + entry.ttl;
            changed = true;
        }
        changed
    }

    /// Freeze a notice while the pointer rests on it. Deadlines are shifted by
    /// the hover duration on release so the remaining reading time is preserved
    /// instead of expiring underneath the pointer.
    pub fn set_rising_hovered(&mut self, id: u64, hovered: bool, now: Instant) -> bool {
        let Some(entry) = self.rising_notices.iter_mut().find(|entry| entry.id == id) else {
            return false;
        };
        if hovered {
            if entry.hovered_at.is_some() {
                return false;
            }
            entry.hovered_at = Some(now);
            return true;
        }
        let Some(started) = entry.hovered_at.take() else {
            return false;
        };
        let paused = now.duration_since(started);
        entry.expires_at += paused;
        if let Some(remove_at) = entry.remove_at.as_mut() {
            *remove_at += paused;
        }
        true
    }

    pub fn begin_rising_exit(&mut self, id: u64, now: Instant) -> bool {
        let Some(index) = self.rising_notices.iter().position(|entry| entry.id == id) else {
            return false;
        };
        if self.rising_notices[index].presence.begin_exit().is_none() {
            return false;
        }
        if self.rising_notices[index].persistent {
            // The dock rise carries the notice into the top dock column, but no
            // removal deadline is armed; only the close affordance clears it.
            // Overflow eviction waits for the rise to land (`finish_dock_rise`)
            // so the pile never shifts while the notice is still traveling.
            self.rising_notices[index].remove_at = None;
            // Record the generation at dock time: the stack move remounts the
            // flash element, which would replay the arrival flash for free.
            // Gating replays on `generation != dock_generation` keeps that
            // remount quiet while aggregate bumps still flash at the top.
            self.rising_notices[index].dock_generation = self.rising_notices[index].generation;
        } else if self
            .rising_exit_duration
            .as_ref()
            .is_none_or(Duration::is_zero)
        {
            self.rising_notices.remove(index);
        } else {
            self.rising_notices[index].remove_at =
                Some(now + self.rising_exit_duration.expect("checked above"));
        }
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
        let standard_expired = self
            .standard_toasts
            .iter()
            .filter(|toast| {
                toast.expires_at <= now
                    && toast.presence.phase() == ExitPhase::Visible
            })
            .map(|toast| toast.id)
            .collect::<Vec<_>>();
        for toast_id in standard_expired {
            changed |= self.begin_standard_exit(toast_id, now);
        }
        let standard_count = self.standard_toasts.len();
        self.standard_toasts
            .retain(|toast| !toast.remove_at.is_some_and(|remove_at| remove_at <= now));
        changed |= self.standard_toasts.len() != standard_count;

        let rising_expired = self
            .rising_notices
            .iter()
            .filter(|entry| {
                entry.presented
                    && entry.hovered_at.is_none()
                    && entry.expires_at <= now
                    && entry.presence.phase() == ExitPhase::Visible
            })
            .map(|entry| entry.id)
            .collect::<Vec<_>>();
        for id in rising_expired {
            changed |= self.begin_rising_exit(id, now);
        }
        let rising_count = self.rising_notices.len();
        self.rising_notices.retain(|entry| {
            !(entry.presented
                && entry.hovered_at.is_none()
                && entry.remove_at.is_some_and(|remove_at| remove_at <= now))
        });
        changed |= self.rising_notices.len() != rising_count;

        let plugin_expired = self
            .plugin_progress_toasts
            .iter()
            .filter(|(_, toast)| {
                toast.expires_at <= now
                    && toast.presence.phase() == ExitPhase::Visible
            })
            .map(|(key, _)| key.clone())
            .collect::<Vec<_>>();
        for key in plugin_expired {
            changed |= self.dismiss_plugin_progress(&key, now);
        }
        let plugin_remove = self
            .plugin_progress_toasts
            .iter()
            .filter(|(_, toast)| toast.remove_at.is_some_and(|remove_at| remove_at <= now))
            .map(|(key, _)| key.clone())
            .collect::<Vec<_>>();
        for key in plugin_remove {
            self.plugin_progress_toasts.remove(&key);
            changed = true;
        }

        changed
    }
    pub fn next_deadline(&self) -> Option<Instant> {
        let mut next = self.tooltip_pending.as_ref().map(|pending| pending.show_at);
        next = min_deadline(
            next,
            self.tooltip.as_ref().and_then(|tooltip| tooltip.remove_at),
        );
        for toast in &self.standard_toasts {
            next = min_deadline(
                next,
                if toast.presence.phase() == ExitPhase::Visible {
                    Some(toast.expires_at)
                } else {
                    toast.remove_at
                },
            );
        }
        for toast in self.plugin_progress_toasts.values() {
            next = min_deadline(
                next,
                if toast.presence.phase() == ExitPhase::Visible {
                    Some(toast.expires_at)
                } else {
                    toast.remove_at
                },
            );
        }
        for entry in &self.rising_notices {
            // Unpainted and hovered notices have no live deadline; both resume
            // with a shifted deadline instead of firing early.
            if !entry.presented || entry.hovered_at.is_some() {
                continue;
            }
            next = min_deadline(
                next,
                if entry.presence.phase() == ExitPhase::Visible {
                    Some(entry.expires_at)
                } else {
                    entry.remove_at
                },
            );
        }
        next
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
        toaster(
            tokens,
            self.standard_toasts.iter().map(|t| render(t, None)).chain(
                self.plugin_progress_toasts
                    .iter()
                    .map(|(k, t)| render(t, Some(k))),
            ),
        )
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

