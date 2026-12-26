// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;

impl WorkspaceRuntimeEntity {
    pub fn configure_ssh_latency(
        &mut self,
        enabled: bool,
        interval_secs: u16,
        cx: &mut Context<Self>,
    ) {
        self.latency_monitor.set_interval_secs(interval_secs);
        self.latency_monitor.set_enabled(enabled);
        self.sync_latency_sampling(cx);
    }

    pub fn set_window_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        self.latency_monitor.set_paused(!visible);
        self.sync_latency_sampling(cx);
    }

    pub fn clear_latency_demand(&mut self, cx: &mut Context<Self>) {
        self.latency_monitor.clear_visible();
        self.sync_latency_sampling(cx);
    }

    pub fn sync_background_timers(&mut self, cx: &mut Context<Self>) {
        self.sync_latency_sampling(cx);
        self.sync_active_probe_timer(cx);
    }

    fn sync_latency_sampling(&mut self, cx: &mut Context<Self>) {
        if self.lifecycle != WorkspaceRuntimeLifecycle::Running
            || !*self.network_epoch.borrow()
            || !self.latency_monitor.has_pending_work(&self.ssh_registry)
        {
            self.latency_timer = None;
            return;
        }
        if self.latency_timer.is_none() {
            self.schedule_latency_sampling(cx);
        }
    }

    pub fn observe_network_clients(&mut self, needed: bool) {
        if self.network_clients != needed {
            self.network_clients = needed;
            self.sync_network_watch();
        }
    }

    pub fn network_availability(&self) -> tokio::sync::watch::Receiver<bool> {
        self.network_epoch.subscribe()
    }

    pub(super) fn pause_network(&mut self) {
        self.network_epoch.send_replace(false);
        self.probe_cancel.cancel();
        self.latency_timer = None;
        self.active_probe_timer_generation = self.active_probe_timer_generation.wrapping_add(1);
        self.active_probe_timer_task = None;
        self.active_probe_immediate_scheduled = false;
        self.network_settle = None;
    }

    pub(super) fn network_change(&mut self, cx: &mut Context<Self>) {
        if self.sleeping || self.lifecycle != WorkspaceRuntimeLifecycle::Running {
            return;
        }
        self.pause_network();
        self.pending_immediate_active_probe = self.ssh_active_probe_in_flight;
        self.network_settle = Some(cx.spawn(async move |weak, cx| {
            Timer::after(RECONNECT_DEBOUNCE_DELAY).await;
            let online = cx
                .background_executor()
                .spawn(async { oxideterm_gpui_platform::network_monitor::network_available() })
                .await;
            let _ = weak.update(cx, |runtime, cx| {
                runtime.network_settle = None;
                if runtime.sleeping || runtime.lifecycle != WorkspaceRuntimeLifecycle::Running {
                    return;
                }
                if !online && runtime.network_watch.is_some() {
                    return;
                }
                runtime.network_epoch.send_replace(true);
                if !runtime.ssh_registry.has_probe_candidates()
                    && runtime.ssh_registry.has_dedicated_transports()
                {
                    runtime.active_probe_immediate_scheduled = true;
                    runtime.start_active_ssh_probe(cx);
                } else {
                    runtime.request_immediate_active_ssh_probe(cx);
                }
                runtime.sync_latency_sampling(cx);
                runtime.push_runtime_effect(WorkspaceRuntimeEffect::NetworkSettled, cx);
            });
        }));
    }

    pub(super) fn sync_network_watch(&mut self) -> bool {
        // The transport pool, not terminal visibility, owns probe demand. Idle
        // connections and non-terminal consumers still need network changes.
        let needed = self.lifecycle == WorkspaceRuntimeLifecycle::Running
            && self.ssh_registry.has_probe_candidates();
        let listen = self.lifecycle == WorkspaceRuntimeLifecycle::Running
            && (needed
                || self.ssh_registry.has_dedicated_transports()
                || self.network_clients
                || !self.reconnect_roots.is_empty()
                || !self.pending_reconnect_node_ids.is_empty()
                || self
                    .reconnect_schedule_tasks
                    .iter()
                    .any(|t| t.retry && !t.task.is_ready()));
        if !listen {
            self.network_watch = None;
            if !self.sleeping && self.network_settle.is_none() && !*self.network_epoch.borrow() {
                self.network_epoch.send_replace(true);
            }
        }
        if !needed || !*self.network_epoch.borrow() {
            self.active_probe_timer_task = None;
            self.active_probe_immediate_scheduled = false;
            self.pending_immediate_active_probe = false;
            self.last_immediate_active_probe_at = None;
        }
        if listen && self.network_watch.is_none() {
            // A callback already dispatched by a retired watcher must not set
            // the pending flag of a later pool generation.
            let pending = Arc::new(AtomicBool::new(false));
            let signal = pending.clone();
            let wake = self.active_probe_tx.wake();
            let subscription = oxideterm_gpui_platform::network_monitor::subscribe_network_changes(
                Arc::new(move || {
                    signal.store(true, Ordering::Release);
                    wake.mark();
                }),
            );
            self.network_watch = Some(NetworkWatch {
                pending,
                _subscription: subscription,
            });
        }
        needed && *self.network_epoch.borrow()
    }

    fn sync_active_probe_timer(&mut self, cx: &mut Context<Self>) {
        if self.sync_network_watch()
            && !self.ssh_active_probe_in_flight
            && self.active_probe_timer_task.is_none()
        {
            self.schedule_active_probe_after(ACTIVE_PROBE_START_DELAY, cx);
        }
    }

    pub fn ssh_latency(
        &mut self,
        node: &NodeId,
        visible: bool,
        cx: &mut Context<Self>,
    ) -> oxideterm_ssh::SshLatencySnapshot {
        let Some(id) = self.node_router.connection_id_for_node(node) else {
            return oxideterm_ssh::SshLatencySnapshot::Unavailable;
        };
        if visible {
            self.latency_monitor.mark_visible(&id);
            if self.latency_timer.is_none() {
                self.sync_latency_sampling(cx);
            }
        }
        self.ssh_registry
            .get(&id)
            .map(|handle| self.latency_monitor.snapshot(&handle))
            .unwrap_or(oxideterm_ssh::SshLatencySnapshot::Unavailable)
    }

    pub(super) fn schedule_latency_sampling(&mut self, cx: &mut Context<Self>) {
        self.latency_timer = Some(cx.spawn(async move |entity, cx| {
            loop {
                Timer::after(Duration::from_secs(5)).await;
                let keep_running = entity
                    .update(cx, |entity, cx| {
                        let changed = entity
                            .latency_monitor
                            .refresh(&entity.ssh_registry, entity.task_runtime.handle());
                        if changed {
                            cx.emit(WorkspaceRuntimeEvent::LatencyUpdated);
                        }
                        let still_needed = entity.lifecycle == WorkspaceRuntimeLifecycle::Running
                            && entity
                                .latency_monitor
                                .has_pending_work(&entity.ssh_registry);
                        if !still_needed {
                            entity.latency_timer = None;
                        }
                        still_needed
                    })
                    .unwrap_or(false);
                if !keep_running {
                    break;
                }
            }
        }));
    }

    pub(super) fn immediate_active_probe_delay(&self, now: std::time::Instant) -> Duration {
        self.last_immediate_active_probe_at
            .map(|last| {
                IMMEDIATE_ACTIVE_PROBE_COOLDOWN.saturating_sub(now.saturating_duration_since(last))
            })
            .unwrap_or(Duration::ZERO)
    }

    /// Coalesces system-wake and network-interface change events into at most
    /// one immediate active SSH keepalive sweep (or one follow-up sweep after an
    /// in-flight sweep finishes).
    pub(super) fn request_immediate_active_ssh_probe(&mut self, cx: &mut Context<Self>) {
        if !self.sync_network_watch() {
            return;
        }
        if self.ssh_active_probe_in_flight {
            self.pending_immediate_active_probe = true;
            return;
        }
        if self.active_probe_immediate_scheduled {
            return;
        }
        let delay = self.immediate_active_probe_delay(std::time::Instant::now());
        self.schedule_active_probe_after(delay, cx);
        self.active_probe_immediate_scheduled = true;
    }

    pub(super) fn schedule_active_probe_after(&mut self, delay: Duration, cx: &mut Context<Self>) {
        self.active_probe_immediate_scheduled = false;
        self.active_probe_timer_generation = self.active_probe_timer_generation.wrapping_add(1);
        let generation = self.active_probe_timer_generation;
        // Only the runtime entity owns the keepalive timer. Replacing or
        // releasing the entity must cancel the previous async wake.
        self.active_probe_timer_task = Some(cx.spawn(async move |entity, cx| {
            Timer::after(delay).await;
            let _ = entity.update(cx, |entity, cx| {
                if entity.active_probe_timer_generation == generation {
                    entity.active_probe_timer_task = None;
                    entity.start_active_ssh_probe(cx);
                }
            });
        }));
    }

    pub(super) fn start_active_ssh_probe(&mut self, cx: &mut Context<Self>) {
        let was_immediate = std::mem::take(&mut self.active_probe_immediate_scheduled);
        if !self.sync_network_watch()
            && !(was_immediate
                && self.lifecycle == WorkspaceRuntimeLifecycle::Running
                && *self.network_epoch.borrow()
                && self.ssh_registry.has_dedicated_transports())
        {
            return;
        }
        if self.ssh_active_probe_in_flight {
            if was_immediate {
                self.pending_immediate_active_probe = true;
                return;
            }
            // A settings change can reschedule while a previous probe is still running.
            self.schedule_active_probe_after(ACTIVE_PROBE_START_DELAY, cx);
            return;
        }
        if was_immediate {
            self.last_immediate_active_probe_at = Some(std::time::Instant::now());
        }
        self.ssh_active_probe_in_flight = true;
        let ssh_registry = self.ssh_registry.clone();
        let timeout = self.reconnect_timing.proactive_keepalive_timeout;
        let result_sender = self.active_probe_tx.clone();
        self.probe_cancel = tokio_util::sync::CancellationToken::new();
        let cancel = self.probe_cancel.clone();
        let visible = if was_immediate {
            self.latency_monitor.visible_connections()
        } else {
            Default::default()
        };
        let task = self.task_runtime.spawn(async move {
            let changed = ssh_registry
                .probe_network_round(timeout, was_immediate, &visible, &cancel)
                .await
                .len();
            let _ = result_sender.send(changed);
        });
        // Workspace shutdown aborts the in-flight probe before retiring its registry.
        self.active_probe_task = Some(task.abort_handle());
    }
}
