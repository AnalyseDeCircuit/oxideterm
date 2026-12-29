// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
impl PluginWorkspaceEntity {
    pub fn update_storage(
        &mut self,
        plugin_id: &str,
        key: &str,
        value: Option<serde_json::Value>,
    ) -> Result<(), String> {
        if let Some(write) = self
            .registry_mut()
            .stage_storage_change(plugin_id, key, value)?
        {
            let delivery = self.runtime_delivery_tx.clone();
            let ticket = oxideterm_workspace::shutdown::register();
            self.task_runtime.spawn_blocking(move || {
                let _ticket = ticket;
                if let Err((owners, error)) = write() {
                    let _ =
                        delivery.send(NativePluginRuntimeDelivery::StorageFailed { owners, error });
                }
            });
        }
        Ok(())
    }

    pub fn view_requester(
        &self,
    ) -> Arc<dyn Fn(oxideterm_plugin_host_api::bridge::dispatch::ViewRequest) -> bool + Send + Sync>
    {
        let sender = self.runtime_delivery_tx.clone();
        Arc::new(move |request| {
            !sender.wake().is_stopped()
                && sender
                    .send(NativePluginRuntimeDelivery::PrepareView(request))
                    .is_ok()
        })
    }

    pub fn runtime_request_senders(&self) -> PluginRuntimeRequestSenders {
        // These are lightweight channel endpoints; request payloads stay unique
        // and are moved through the channels without being cloned.
        PluginRuntimeRequestSenders {
            confirm: self.confirm_tx.clone(),
            terminal: self.terminal_tx.clone(),
            sync: self.sync_tx.clone(),
        }
    }

    pub fn promote_confirm_request(&mut self) -> bool {
        if self.confirm.is_some() {
            return false;
        }
        let Ok(request) = self.confirm_rx.try_recv() else {
            return false;
        };
        self.confirm = Some(request.into());
        self.confirm_presence.reopen();
        true
    }

    pub fn confirm_dialog(&self) -> Option<&NativePluginConfirmDialog> {
        self.confirm.as_ref()
    }

    pub fn confirm_phase(&self) -> oxideterm_gpui_ui::motion::ExitPhase {
        self.confirm_presence.phase()
    }

    pub fn begin_confirm_exit(&mut self, confirmed: bool) -> Option<u64> {
        let dialog = self.confirm.as_mut()?;
        let generation = self.confirm_presence.begin_exit()?;
        // Resolve exactly once while retaining the dialog for its exit frame.
        dialog.respond(confirmed);
        Some(generation)
    }

    pub fn finish_confirm_exit(&mut self, generation: u64) -> bool {
        if !self.confirm_presence.finish_exit(generation) {
            return false;
        }
        self.confirm = None;
        self.promote_confirm_request()
    }

    pub fn take_terminal_requests(
        &mut self,
    ) -> delivery::ChannelDrain<NativePluginTerminalRequest> {
        delivery::drain_channel(&self.terminal_rx, delivery::USER_ACTION_DELIVERY_BUDGET)
    }

    pub fn take_sync_requests(&mut self) -> delivery::ChannelDrain<NativePluginSyncRequest> {
        delivery::drain_channel(&self.sync_rx, delivery::USER_ACTION_DELIVERY_BUDGET)
    }

    pub fn enqueue_product_ui_effect(&mut self, effect: NativePluginProductUiEffect) {
        self.product_ui_effects.push_back(effect);
        self.runtime_request_wake.mark();
    }

    pub fn take_product_ui_effects(&mut self) -> (VecDeque<NativePluginProductUiEffect>, bool) {
        let started_at = Instant::now();
        let mut effects = VecDeque::new();
        while delivery::USER_ACTION_DELIVERY_BUDGET.allows_next(effects.len(), started_at.elapsed())
        {
            let Some(effect) = self.product_ui_effects.pop_front() else {
                break;
            };
            effects.push_back(effect);
        }
        (effects, !self.product_ui_effects.is_empty())
    }

    pub fn mark_runtime_requests_ready(&self) {
        self.runtime_request_wake.mark();
    }

    pub fn start_runtime_services(&mut self) -> bool {
        if self.runtime_services_started || self.release_shutdown_started {
            return false;
        }
        self.runtime_services_started = true;
        true
    }

    pub(super) fn schedule_release_shutdown(&self, cx: &mut Context<Self>) {
        cx.on_release(|entity, _| {
            entity.begin_release_shutdown();
        })
        .detach();
    }

    pub(super) fn begin_release_shutdown(&mut self) -> bool {
        if self.release_shutdown_started {
            return false;
        }
        self.release_shutdown_started = true;
        self.invocation_queues.clear();
        for (_, live) in self.discovery_lifetimes.drain() {
            live.cancel();
        }
        self.retire_security_key(None);
        #[cfg(windows)]
        self.x11_reapers.extend(self.x11_runtime.configure(None));
        self.uninstall_task.take();
        self.runtime_services_started = false;
        self.manager_operation_in_flight = false;
        // Dropping queued requests erases their URL buffers with the runtime owner.
        self.manager_state.install_queue.clear();
        self.manager_state.active_install = None;
        self.manager_state.pending_overwrite = None;
        self.manager_state.pending_local_install = None;
        self.subscription_sampler_running = false;
        self.subscription_sampler_generation = self.subscription_sampler_generation.wrapping_add(1);
        self.subscription_sampler_task.take();
        self.sample_timers.clear();
        self.pending_samples.set(0);
        self.subscription_samples.clear();
        self.subscription_snapshots.clear();

        // Stopping every wake rejects new foreground delivery before receivers drop.
        self.manager_delivery_tx.wake().stop();
        self.runtime_delivery_tx.wake().stop();
        self.runtime_request_wake.stop();
        self.oxide_import_delivery_tx.wake().stop();
        self.subscription_wake.stop();
        self.reject_pending_runtime_requests();

        let abort_handles = self
            .owned_tasks
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .drain()
            .filter_map(|(_, handle)| handle)
            .collect::<Vec<_>>();
        for abort_handle in abort_handles {
            abort_handle.abort();
        }
        // Dropping queued producer results releases owned URLs and import data promptly.
        while let Ok(delivery) = self.runtime_delivery_rx.try_recv() {
            drop(delivery);
        }
        while let Ok(delivery) = self.manager_delivery_rx.try_recv() {
            drop(delivery);
        }
        while let Ok(delivery) = self.oxide_import_delivery_rx.try_recv() {
            drop(delivery);
        }

        let mut plugin_ids = std::mem::take(&mut self.active_runtime_plugin_ids);
        plugin_ids.extend(
            self.registry
                .plugins()
                .iter()
                .filter(|plugin| {
                    matches!(
                        plugin.state,
                        plugin_host::NativePluginState::ReadyProcess
                            | plugin_host::NativePluginState::ReadyWasm
                            | plugin_host::NativePluginState::Loading
                            | plugin_host::NativePluginState::Active
                    )
                })
                .map(|plugin| plugin.manifest.id.clone()),
        );
        let mut plugin_ids = plugin_ids.into_iter().collect::<Vec<_>>();
        plugin_ids.sort_unstable();

        #[cfg(test)]
        {
            if let Some(invocations) = &self.release_shutdown_invocations {
                invocations.fetch_add(1, Ordering::SeqCst);
            }
            if let Some(targets) = &self.release_shutdown_targets {
                targets.store(plugin_ids.len(), Ordering::SeqCst);
            }
        }

        let hosts = self.runtime_hosts.clone();
        self.task_runtime.spawn(async move {
            // One total deadline bounds lock acquisition and every process/WASM teardown.
            let _ = tokio::time::timeout(NATIVE_PLUGIN_RELEASE_SHUTDOWN_TIMEOUT, async move {
                for plugin_id in plugin_ids {
                    let host = hosts.for_plugin(&plugin_id);
                    let _ = host.lock().await.deactivate_plugin(&plugin_id).await;
                }
            })
            .await;
        });
        true
    }

    pub(super) fn reject_pending_runtime_requests(&mut self) {
        if let Some(mut dialog) = self.confirm.take() {
            dialog.respond(false);
        }
        while let Ok(request) = self.confirm_rx.try_recv() {
            let _ = request.response_tx.send(false);
        }
        while let Ok(request) = self.terminal_rx.try_recv() {
            let response = plugin_workspace_released_response(request.request_id);
            let _ = request.response_tx.send(response);
            // The action is dropped in place; terminal text is never cloned for shutdown.
            drop(request.action);
        }
        while let Ok(request) = self.sync_rx.try_recv() {
            let response = plugin_workspace_released_response(request.request_id);
            let _ = request.response_tx.send(response);
            // ImportOxide owns a Zeroizing password that is erased when this action drops.
            drop(request.action);
        }
        for (_, context) in self.oxide_import_contexts.drain() {
            let response = plugin_workspace_released_response(context.request_id);
            let _ = context.response_tx.send(response);
        }
        while let Some(intent) = self.oxide_import_intents.pop_front() {
            if let PluginOxideImportIntent::Complete {
                request_id,
                response_tx,
                ..
            } = intent
            {
                let _ = response_tx.send(plugin_workspace_released_response(request_id));
            }
        }
        self.product_ui_effects.clear();
        self.runtime_intents.clear();
        self.manager_deliveries.clear();
    }

    pub fn configure_subscription_samples(
        &mut self,
        samples: Vec<(PluginSubscriptionSample, serde_json::Value)>,
        event_log_last_id: Option<u64>,
        cx: &mut Context<Self>,
    ) {
        if self.release_shutdown_started {
            return;
        }
        // These samples serve registered runtime event subscriptions. They are
        // intentionally independent from Plugin Manager page visibility.
        let sample_kinds = samples.iter().map(|(kind, _)| *kind).collect::<Vec<_>>();
        use PluginSubscriptionSample::{EventLog, Profiler, Transfers};
        let added_transfers = !self.subscription_snapshots.contains_key(&Transfers)
            && sample_kinds.contains(&Transfers);
        if !self.subscription_snapshots.contains_key(&EventLog)
            && let Some(id) = event_log_last_id
        {
            self.event_log_last_id = id;
        }
        self.subscription_snapshots
            .retain(|kind, _| sample_kinds.contains(kind));
        self.sample_timers
            .retain(|kind, _| sample_kinds.contains(kind));
        if !sample_kinds.contains(&Profiler) {
            self.runtime_profiler_last_emitted = None;
        }
        if !sample_kinds.contains(&Transfers) {
            self.transfer_progress_last_emitted = None;
        }
        let mut mask = 0;
        for (kind, snapshot) in samples {
            mask |= 1 << kind as u8;
            self.subscription_snapshots.entry(kind).or_insert(snapshot);
        }
        self.pending_samples.set(self.pending_samples.get() & mask);
        self.subscription_samples = sample_kinds;

        if self.subscription_samples.is_empty() {
            self.subscription_sampler_running = false;
            self.subscription_sampler_generation =
                self.subscription_sampler_generation.wrapping_add(1);
            self.subscription_wake.stop();
            self.subscription_sampler_task.take();
            return;
        }
        if self.subscription_sampler_running {
            if added_transfers {
                self.request_subscription_samples(&[Transfers]);
            }
            return;
        }

        self.subscription_sampler_running = true;
        self.subscription_sampler_generation = self.subscription_sampler_generation.wrapping_add(1);
        self.subscription_wake = delivery::ActiveDeliveryWake::default();
        self.request_subscription_samples(&[PluginSubscriptionSample::Transfers]);
        let generation = self.subscription_sampler_generation;
        let wake = self.subscription_wake.clone();
        self.subscription_sampler_task = Some(cx.spawn(async move |entity, cx| {
            // Event-driven delivery: sleep indefinitely on `Notify` while idle
            // and coalesce bursts within one 80ms window.
            let mut last_sampled_at: Option<Instant> = None;
            loop {
                while !wake.take() {
                    if wake.is_stopped() {
                        return;
                    }
                    wake.wait().await;
                }
                if let Some(last) = last_sampled_at {
                    let remaining = NATIVE_PLUGIN_DELIVERY_COALESCE_INTERVAL.saturating_sub(
                        cx.background_executor()
                            .now()
                            .saturating_duration_since(last),
                    );
                    if !remaining.is_zero() {
                        cx.background_executor().timer(remaining).await;
                        if wake.is_stopped() {
                            break;
                        }
                        // Absorb any edges marked while coalescing.
                        let _ = wake.take();
                    }
                }
                let keep_running = entity
                    .update(cx, |entity, cx| {
                        if !entity.subscription_sampler_running
                            || entity.subscription_sampler_generation != generation
                        {
                            return false;
                        }
                        if entity.pending_samples.get() != 0 {
                            cx.emit(PluginWorkspaceEvent::RuntimeSubscriptionSampleDue);
                        }
                        true
                    })
                    .unwrap_or(false);
                if !keep_running {
                    break;
                }
                last_sampled_at = Some(cx.background_executor().now());
            }
        }));
    }

    pub fn request_subscription_sample(&self) {
        self.request_subscription_samples(self.subscription_samples());
    }

    pub fn request_subscription_samples(&self, kinds: &[PluginSubscriptionSample]) {
        if !self.subscription_sampler_running {
            return;
        }
        let pending = self.pending_samples.get();
        let mut next = pending;
        for &kind in kinds {
            if self.subscription_snapshots.contains_key(&kind)
                && !(kind == PluginSubscriptionSample::Profiler
                    && self.sample_timers.contains_key(&kind))
            {
                next |= 1 << kind as u8;
            }
        }
        if next != pending {
            self.pending_samples.set(next);
            self.subscription_wake.mark();
        }
    }

    pub fn subscription_samples(&self) -> &[PluginSubscriptionSample] {
        &self.subscription_samples
    }

    pub fn take_pending_subscription_samples(&self) -> Vec<PluginSubscriptionSample> {
        let pending = self.pending_samples.take();
        self.subscription_samples
            .iter()
            .copied()
            .filter(|&kind| pending & (1 << kind as u8) != 0)
            .collect()
    }

    pub fn update_subscription_snapshot(
        &mut self,
        kind: PluginSubscriptionSample,
        next: serde_json::Value,
    ) -> (Option<serde_json::Value>, serde_json::Value) {
        let Some(previous) = self.subscription_snapshots.get_mut(&kind) else {
            return (None, next);
        };
        if *previous == next {
            return (None, next);
        }
        let retained = next.clone();
        let previous = std::mem::replace(previous, retained);
        (Some(previous), next)
    }

    pub fn transfer_progress_due(&mut self, interval: Duration, now: Instant) -> bool {
        let due = self
            .transfer_progress_last_emitted
            .map(|last_emitted| now.saturating_duration_since(last_emitted) >= interval)
            .unwrap_or(true);
        if due {
            self.transfer_progress_last_emitted = Some(now);
        }
        due
    }

    pub fn runtime_profiler_metrics_due(&mut self, interval: Duration, now: Instant) -> bool {
        let due = self
            .runtime_profiler_last_emitted
            .map(|last_emitted| now.saturating_duration_since(last_emitted) >= interval)
            .unwrap_or(true);
        if due {
            self.runtime_profiler_last_emitted = Some(now);
        }
        due
    }

    pub fn advance_event_log_last_id(&mut self, next_last_id: u64) -> u64 {
        std::mem::replace(&mut self.event_log_last_id, next_last_id)
    }

    pub(super) fn schedule_runtime_delivery(&self, cx: &mut Context<Self>) {
        let delivery_wake = self.runtime_delivery_tx.wake();
        let release_wake = delivery_wake.clone();
        cx.on_release(move |_, _| {
            // Runtime workers may finish independently, but this UI waiter is workspace-scoped.
            release_wake.stop();
        })
        .detach();
        cx.spawn(async move |entity, cx| {
            loop {
                delivery_wake.wait().await;
                let should_drain = delivery_wake.take();
                let stopped = delivery_wake.is_stopped();
                if should_drain {
                    let backlog_remaining = entity
                        .update(cx, |entity, cx| entity.drain_runtime_deliveries(cx))
                        .unwrap_or(false);
                    if backlog_remaining {
                        delivery_wake.mark();
                    }
                }
                if stopped {
                    break;
                }
            }
        })
        .detach();
    }

    pub(super) fn schedule_runtime_pushes(
        &self,
        host: plugin_runtime::SharedRuntimeHost,
        lifetime: tokio_util::sync::CancellationToken,
    ) {
        let delivery = self.runtime_delivery_tx.clone();
        // The entity cancels this owner on release. Acknowledgement bounds UI
        // backlog even when the plugin produces faster than GPUI can render.
        self.spawn_owned_task(async move {
            let wake = host.lock().await.output_wake();
            loop {
                tokio::select! {
                    _ = lifetime.cancelled() => return,
                    _ = wake.notified() => {}
                }
                let pushes = {
                    let mut host = host.lock().await;
                    if lifetime.is_cancelled() {
                        return;
                    }
                    if !host.has_pending_output() {
                        continue;
                    }
                    host.receive_pending_output().await
                };
                for (plugin_id, generation, result) in pushes {
                    let (consumed, receipt) = tokio::sync::oneshot::channel();
                    if delivery
                        .send(NativePluginRuntimeDelivery::Push {
                            plugin_id,
                            generation,
                            source_action_authority: None,
                            result,
                            consumed,
                        })
                        .is_err()
                    {
                        return;
                    }
                    if receipt.await.is_err() {
                        return;
                    }
                }
            }
        });
    }

    pub(super) fn drain_runtime_deliveries(&mut self, cx: &mut Context<Self>) -> bool {
        let drain = delivery::drain_channel(
            &self.runtime_delivery_rx,
            delivery::LIFECYCLE_DELIVERY_BUDGET,
        );
        if !drain.items.is_empty() {
            let mut changed = false;
            for delivery in drain.items {
                let intent = self.apply_runtime_delivery(delivery);
                changed |= !matches!(&intent, PluginRuntimeIntent::PrepareView(_))
                    && !matches!(&intent, PluginRuntimeIntent::ApplyEffects { effects, refresh: PluginRuntimeAdapterRefresh::None, .. } if effects.is_empty());
                self.runtime_intents.push_back(intent);
            }
            cx.emit(PluginWorkspaceEvent::RuntimeIntentsReady);
            if changed {
                cx.notify();
            }
        }
        drain.outcome.backlog_remaining
    }

    pub(super) fn apply_runtime_delivery(
        &mut self,
        delivery: NativePluginRuntimeDelivery,
    ) -> PluginRuntimeIntent {
        match delivery {
            NativePluginRuntimeDelivery::StorageFailed { owners, error } => {
                for owner in owners {
                    self.registry_mut().record_manager_error(
                        owner,
                        format!("Native plugin storage write failed: {error}"),
                    );
                }
                PluginRuntimeIntent::StateChanged
            }
            NativePluginRuntimeDelivery::Scoped {
                plugin_id,
                lifetime,
                delivery,
            } => {
                if lifetime.is_cancelled() {
                    return PluginRuntimeIntent::StateChanged;
                }
                let activation =
                    matches!(&*delivery, NativePluginRuntimeDelivery::Activation { .. });
                let mut intent = self.apply_runtime_delivery(*delivery);
                if activation && !self.active_runtime_plugin_ids.contains(&plugin_id) {
                    self.invocation_queues.remove(&plugin_id);
                } else {
                    if let PluginRuntimeIntent::ApplyEffects {
                        source_action_authority,
                        ..
                    } = &mut intent
                    {
                        *source_action_authority = Some(lifetime);
                    }
                    // The next invocation cannot finish ahead of the UI accepting this one.
                    self.finish_invocation(&plugin_id);
                }
                intent
            }
            NativePluginRuntimeDelivery::ConnectionClose {
                plugin_id,
                generation,
                result,
            } => {
                if self.runtime_generations.get(&plugin_id) != Some(&generation) {
                    return PluginRuntimeIntent::StateChanged;
                }
                if !matches!(result, Ok(ref dispatch) if matches!(dispatch.response.result, plugin_runtime::PluginResponseResult::Ok { .. }))
                {
                    self.start_runtime_deactivation(plugin_id.clone(), RuntimeStop::Failure);
                    let _ = self.registry_mut().mark_runtime_error(
                        &plugin_id,
                        NATIVE_PLUGIN_RUNTIME_FAILURE_DIAGNOSTIC.into(),
                    );
                    return PluginRuntimeIntent::StateChanged;
                }
                self.apply_command_dispatch_result(plugin_id, None, result)
            }
            NativePluginRuntimeDelivery::ConnectionOpen {
                plugin_id,
                instance_id,
                generation,
                result,
            } => {
                if self.runtime_generations.get(&plugin_id) != Some(&generation) {
                    return PluginRuntimeIntent::StateChanged;
                }
                if result.is_err() {
                    self.start_runtime_deactivation(plugin_id.clone(), RuntimeStop::Failure);
                    let _ = self.registry_mut().mark_runtime_error(
                        &plugin_id,
                        NATIVE_PLUGIN_RUNTIME_FAILURE_DIAGNOSTIC.into(),
                    );
                    return PluginRuntimeIntent::StateChanged;
                }
                let (value, error_message) = result
                    .as_ref()
                    .ok()
                    .map(|dispatch| match &dispatch.response.result {
                        plugin_runtime::PluginResponseResult::Ok { value } => (value.clone(), None),
                        plugin_runtime::PluginResponseResult::Error { error } => {
                            (serde_json::Value::Null, Some(error.message.clone()))
                        }
                    })
                    .unwrap_or((serde_json::Value::Null, None));
                self.enqueue_product_ui_effect(NativePluginProductUiEffect {
                    plugin_id: plugin_id.clone(),
                    audit_context: None,
                    namespace: "pluginConnection".into(),
                    method: "opened".into(),
                    args: serde_json::json!({
                        "instanceId": instance_id,
                        "value": value,
                        "error": error_message,
                    }),
                });
                self.apply_command_dispatch_result(plugin_id, None, result)
            }
            NativePluginRuntimeDelivery::PrepareView(request) => {
                PluginRuntimeIntent::PrepareView(request)
            }
            NativePluginRuntimeDelivery::Push {
                plugin_id,
                generation,
                source_action_authority,
                result,
                consumed,
            } => {
                let intent =
                    self.apply_runtime_push(plugin_id, generation, source_action_authority, result);
                let _ = consumed.send(());
                intent
            }
            NativePluginRuntimeDelivery::Activation { plugin_id, result } => {
                self.apply_activation_result(plugin_id, result)
            }
            NativePluginRuntimeDelivery::Deactivation { plugin_id, result } => {
                if self.invocation_queues.contains_key(&plugin_id) {
                    return PluginRuntimeIntent::StateChanged;
                }
                self.apply_deactivation_result(plugin_id, result)
            }
            NativePluginRuntimeDelivery::CommandDispatch {
                plugin_id,
                audit_context,
                result,
            } => self.apply_command_dispatch_result(plugin_id, audit_context, result),
            NativePluginRuntimeDelivery::EventDispatch {
                plugin_id,
                audit_context,
                result,
            } => self.apply_event_dispatch_result(plugin_id, audit_context, result),
        }
    }

    pub(super) fn apply_runtime_push(
        &mut self,
        plugin_id: String,
        generation: u64,
        source_action_authority: Option<tokio_util::sync::CancellationToken>,
        result: Result<plugin_runtime::NativePluginRuntimePush, plugin_runtime::PluginError>,
    ) -> PluginRuntimeIntent {
        if !self.active_runtime_plugin_ids.contains(&plugin_id)
            || self.runtime_generations.get(&plugin_id) != Some(&generation)
        {
            return PluginRuntimeIntent::StateChanged;
        }
        let push = match result {
            Ok(push) => push,
            Err(error) => {
                self.start_runtime_deactivation(plugin_id.clone(), RuntimeStop::Failure);
                self.registry_mut()
                    .cleanup_runtime_plugin_contributions(&plugin_id);
                let _ = self
                    .registry_mut()
                    .mark_runtime_error(&plugin_id, native_plugin_runtime_failure_message(error));
                return PluginRuntimeIntent::StateChanged;
            }
        };
        let stale_action = source_action_authority
            .as_ref()
            .is_some_and(|token| token.is_cancelled());
        let refresh = self.adapter_refresh(&plugin_id, &push.messages);
        for message in &push.messages {
            // Connection-scoped registrations and instance revocations have independent owners.
            if stale_action
                && let plugin_runtime::PluginOutboundMessage::RegisterContribution { registration } =
                    message
                && matches!(
                    registration.kind,
                    plugin_runtime::PluginRegistrationKind::Tab
                        | plugin_runtime::PluginRegistrationKind::SidebarPanel
                )
                && registration.metadata.get("connectionId").is_none()
            {
                continue;
            }
            if let Err(error) = self.apply_plugin_message(&plugin_id, Some(generation), message) {
                self.start_runtime_deactivation(plugin_id.clone(), RuntimeStop::Failure);
                self.registry_mut()
                    .cleanup_runtime_plugin_contributions(&plugin_id);
                let _ = self.registry_mut().mark_runtime_error(&plugin_id, error);
                return PluginRuntimeIntent::StateChanged;
            }
        }
        PluginRuntimeIntent::ApplyEffects {
            plugin_id: plugin_id.clone(),
            audit_context: None,
            source_action_authority: source_action_authority.or_else(|| {
                self.invocation_queues
                    .get(&plugin_id)
                    .map(|queue| queue.lifetime.clone())
            }),
            effects: push.effects,
            refresh,
        }
    }

    pub(super) fn apply_activation_result(
        &mut self,
        plugin_id: String,
        result: Result<plugin_runtime::NativePluginRuntimeActivation, plugin_runtime::PluginError>,
    ) -> PluginRuntimeIntent {
        let activation = match result {
            Ok(activation) => activation,
            Err(error) => {
                let message = native_plugin_runtime_failure_message(error);
                let _ = self.registry_mut().mark_runtime_error(&plugin_id, message);
                return PluginRuntimeIntent::StateChanged;
            }
        };

        let plugin_runtime::NativePluginRuntimeActivation {
            plugin_id: activated_plugin_id,
            generation,
            response,
            messages,
            effects,
        } = activation;
        if activated_plugin_id != plugin_id {
            self.start_runtime_deactivation(activated_plugin_id.clone(), RuntimeStop::Failure);
            let _ = self.registry_mut().mark_runtime_error(
                &plugin_id,
                format!(
                    "Runtime activated plugin \"{}\" while loading \"{}\"",
                    activated_plugin_id, plugin_id
                ),
            );
            return PluginRuntimeIntent::StateChanged;
        }

        let refresh = self.adapter_refresh(&plugin_id, &messages);
        for message in &messages {
            if let Err(error) = self.apply_plugin_message(&plugin_id, Some(generation), message) {
                self.registry_mut()
                    .cleanup_runtime_plugin_contributions(&plugin_id);
                let _ = self.registry_mut().mark_runtime_error(&plugin_id, error);
                self.start_runtime_deactivation(plugin_id, RuntimeStop::Failure);
                return PluginRuntimeIntent::StateChanged;
            }
        }

        match response.result {
            plugin_runtime::PluginResponseResult::Ok { .. } => {
                let _ = self.registry_mut().mark_runtime_active(&plugin_id);
                self.active_runtime_plugin_ids.insert(plugin_id.clone());
                self.runtime_intents
                    .push_back(PluginRuntimeIntent::StateChanged);
                if self
                    .registry()
                    .discovery_providers()
                    .any(|(id, _)| id == plugin_id)
                {
                    let lifetime = tokio_util::sync::CancellationToken::new();
                    if let Some(old) = self
                        .discovery_lifetimes
                        .insert(plugin_id.clone(), lifetime.clone())
                    {
                        old.cancel();
                    }
                    self.discovery_catalog_changed = true;
                }
                if let Some(queue) = self.invocation_queues.get(&plugin_id).filter(|q| !q.wasm) {
                    self.schedule_runtime_pushes(
                        self.runtime_hosts.for_plugin(&plugin_id),
                        queue.lifetime.clone(),
                    );
                }
                self.runtime_generations
                    .insert(plugin_id.clone(), generation);
            }
            plugin_runtime::PluginResponseResult::Error { error } => {
                self.registry_mut()
                    .cleanup_runtime_plugin_contributions(&plugin_id);
                let message = native_plugin_runtime_failure_message(error);
                let _ = self.registry_mut().mark_runtime_error(&plugin_id, message);
                self.start_runtime_deactivation(plugin_id.clone(), RuntimeStop::Failure);
            }
        }

        PluginRuntimeIntent::ApplyEffects {
            plugin_id,
            audit_context: None,
            source_action_authority: None,
            effects,
            refresh,
        }
    }

    pub(super) fn apply_deactivation_result(
        &mut self,
        plugin_id: String,
        result: Result<plugin_runtime::PluginResponse, plugin_runtime::PluginError>,
    ) -> PluginRuntimeIntent {
        self.active_runtime_plugin_ids.remove(&plugin_id);
        self.runtime_generations.remove(&plugin_id);
        self.registry_mut()
            .cleanup_runtime_plugin_contributions(&plugin_id);
        match result {
            Ok(response) => {
                if let plugin_runtime::PluginResponseResult::Error { error } = response.result {
                    let message = native_plugin_runtime_failure_message(error);
                    self.registry_mut()
                        .record_manager_error(plugin_id.clone(), message);
                }
            }
            Err(error) => {
                let message = native_plugin_runtime_failure_message(error);
                self.registry_mut()
                    .record_manager_error(plugin_id.clone(), message);
            }
        }
        PluginRuntimeIntent::ApplyEffects {
            plugin_id,
            audit_context: None,
            source_action_authority: None,
            effects: Vec::new(),
            refresh: PluginRuntimeAdapterRefresh::All,
        }
    }

    pub(super) fn apply_command_dispatch_result(
        &mut self,
        plugin_id: String,
        audit_context: Option<oxideterm_audit::AuditContext>,
        result: Result<
            plugin_runtime::NativePluginRuntimeCommandDispatch,
            plugin_runtime::PluginError,
        >,
    ) -> PluginRuntimeIntent {
        let dispatch = match result {
            Ok(dispatch) => dispatch,
            Err(error) => {
                let message = native_plugin_runtime_failure_message(error);
                self.registry_mut().record_manager_error(plugin_id, message);
                return PluginRuntimeIntent::StateChanged;
            }
        };

        let plugin_runtime::NativePluginRuntimeCommandDispatch {
            plugin_id: dispatched_plugin_id,
            command: _command,
            response,
            messages,
            effects,
        } = dispatch;
        if dispatched_plugin_id != plugin_id {
            self.registry_mut().record_manager_error(
                plugin_id,
                NATIVE_PLUGIN_RUNTIME_FAILURE_DIAGNOSTIC.to_string(),
            );
            return PluginRuntimeIntent::StateChanged;
        }

        let refresh = self.adapter_refresh(&dispatched_plugin_id, &messages);
        for message in &messages {
            if let Err(error) = self.apply_plugin_message(&dispatched_plugin_id, None, message) {
                self.registry_mut().record_manager_error(
                    dispatched_plugin_id.clone(),
                    format!("Native plugin command contribution update failed: {error}"),
                );
            }
        }
        if let plugin_runtime::PluginResponseResult::Error { error } = response.result {
            let message = native_plugin_runtime_failure_message(error);
            self.registry_mut()
                .record_manager_error(dispatched_plugin_id.clone(), message);
        }

        PluginRuntimeIntent::ApplyEffects {
            plugin_id: dispatched_plugin_id,
            audit_context,
            source_action_authority: None,
            effects,
            refresh,
        }
    }

    fn adapter_refresh(
        &self,
        plugin: &str,
        messages: &[plugin_runtime::PluginOutboundMessage],
    ) -> PluginRuntimeAdapterRefresh {
        use plugin_runtime::{PluginOutboundMessage as Message, PluginRegistrationKind as Kind};
        let contributions = self.registry().contributions();
        let mut terminal = false;
        let mut subscriptions = false;
        for message in messages {
            let id = match message {
                Message::RegisterContribution { registration } => {
                    terminal |= matches!(
                        registration.kind,
                        Kind::TerminalInputInterceptor
                            | Kind::TerminalOutputProcessor
                            | Kind::ContextMenu
                    ) || (registration.kind == Kind::Tab
                        && contributions
                            .runtime_context_menus
                            .iter()
                            .any(|m| m.plugin_id == plugin && m.target == "terminal"));
                    subscriptions |= registration.kind == Kind::EventSubscription;
                    &registration.registration_id
                }
                Message::DisposeContribution { registration_id } => registration_id,
                _ => continue,
            };
            // Replacing a registration can also remove an old contribution of another kind.
            macro_rules! owns {
                ($entries:ident) => {
                    contributions
                        .$entries
                        .iter()
                        .any(|entry| entry.plugin_id == plugin && &entry.registration_id == id)
                };
            }
            subscriptions |= owns!(runtime_event_subscriptions);
            terminal |= owns!(runtime_terminal_input_interceptors)
                || owns!(runtime_terminal_output_processors)
                || owns!(runtime_context_menus)
                || (owns!(runtime_tab_views)
                    && contributions
                        .runtime_context_menus
                        .iter()
                        .any(|m| m.plugin_id == plugin && m.target == "terminal"));
        }
        match (terminal, subscriptions) {
            (true, true) => PluginRuntimeAdapterRefresh::All,
            (true, false) => PluginRuntimeAdapterRefresh::TerminalHooks,
            (false, true) => PluginRuntimeAdapterRefresh::Subscriptions,
            (false, false) => PluginRuntimeAdapterRefresh::None,
        }
    }

    pub(super) fn apply_plugin_message(
        &mut self,
        plugin: &str,
        generation: Option<u64>,
        message: &plugin_runtime::PluginOutboundMessage,
    ) -> Result<(), String> {
        // Discovery invalidations also arrive through the generation-tagged process sink.
        // Untagged command/event completions may outlive that process.
        if let plugin_runtime::PluginOutboundMessage::EmitEvent { event } = message
            && event.name == "discovery.instanceInvalidated"
        {
            if let Some(id) =
                self.discovery_instances
                    .invalidate_event(plugin, generation, &event.payload)
            {
                self.runtime_intents
                    .push_back(PluginRuntimeIntent::DiscoveryInstanceInvalidated(
                        id.to_owned(),
                    ));
            }
            return Ok(());
        }
        if let Some(result) = self.connections.apply_message(plugin, message) {
            return result;
        }
        if matches!(
            message,
            plugin_runtime::PluginOutboundMessage::CallHostApi { .. }
                | plugin_runtime::PluginOutboundMessage::ReportProgress { .. }
                | plugin_runtime::PluginOutboundMessage::RuntimeReady
                | plugin_runtime::PluginOutboundMessage::EmitEvent { .. }
        ) {
            return Ok(());
        }
        self.registry_mut()
            .apply_runtime_outbound_message(plugin, message)
    }

    pub(super) fn apply_event_dispatch_result(
        &mut self,
        plugin_id: String,
        audit_context: Option<oxideterm_audit::AuditContext>,
        result: Result<
            plugin_runtime::NativePluginRuntimeEventDispatch,
            plugin_runtime::PluginError,
        >,
    ) -> PluginRuntimeIntent {
        let dispatch = match result {
            Ok(dispatch) => dispatch,
            Err(error) => {
                let message = native_plugin_runtime_failure_message(error);
                self.registry_mut().record_manager_error(plugin_id, message);
                return PluginRuntimeIntent::StateChanged;
            }
        };

        let plugin_runtime::NativePluginRuntimeEventDispatch {
            plugin_id: dispatched_plugin_id,
            event: _event,
            response,
            messages,
            effects,
        } = dispatch;
        if dispatched_plugin_id != plugin_id {
            self.registry_mut().record_manager_error(
                plugin_id,
                NATIVE_PLUGIN_RUNTIME_FAILURE_DIAGNOSTIC.to_string(),
            );
            return PluginRuntimeIntent::StateChanged;
        }

        let refresh = self.adapter_refresh(&dispatched_plugin_id, &messages);
        for message in &messages {
            if let Err(error) = self.apply_plugin_message(&dispatched_plugin_id, None, message) {
                self.registry_mut().record_manager_error(
                    dispatched_plugin_id.clone(),
                    format!("Native plugin event contribution update failed: {error}"),
                );
            }
        }
        if let plugin_runtime::PluginResponseResult::Error { error } = response.result {
            let message = native_plugin_runtime_failure_message(error);
            self.registry_mut()
                .record_manager_error(dispatched_plugin_id.clone(), message);
        }

        PluginRuntimeIntent::ApplyEffects {
            plugin_id: dispatched_plugin_id,
            audit_context,
            source_action_authority: None,
            effects,
            refresh,
        }
    }

    pub(super) fn schedule_manager_delivery(&self, cx: &mut Context<Self>) {
        let delivery_wake = self.manager_delivery_tx.wake();
        let release_wake = delivery_wake.clone();
        cx.on_release(move |_, _| {
            // The entity release path stops this waiter and aborts its package producer.
            release_wake.stop();
        })
        .detach();
        cx.spawn(async move |entity, cx| {
            loop {
                delivery_wake.wait().await;
                let should_drain = delivery_wake.take();
                let stopped = delivery_wake.is_stopped();
                if should_drain {
                    let backlog_remaining = entity
                        .update(cx, |entity, cx| entity.drain_manager_deliveries(cx))
                        .unwrap_or(false);
                    if backlog_remaining {
                        delivery_wake.mark();
                    }
                }
                if stopped {
                    break;
                }
            }
        })
        .detach();
    }

    pub(super) fn schedule_runtime_request_delivery(&self, cx: &mut Context<Self>) {
        let request_wake = self.runtime_request_wake.clone();
        let release_wake = request_wake.clone();
        cx.on_release(move |_, _| {
            // The entity owns this waiter for the full workspace lifetime.
            release_wake.stop();
        })
        .detach();
        cx.spawn(async move |_entity, cx| {
            loop {
                request_wake.wait().await;
                let should_deliver = request_wake.take();
                let stopped = request_wake.is_stopped();
                if should_deliver {
                    let _ = _entity.update(cx, |_entity, cx| {
                        cx.emit(PluginWorkspaceEvent::RuntimeRequestsReady);
                    });
                }
                if stopped {
                    break;
                }
            }
        })
        .detach();
    }

    pub(super) fn schedule_oxide_import_delivery(&self, cx: &mut Context<Self>) {
        let delivery_wake = self.oxide_import_delivery_tx.wake();
        let release_wake = delivery_wake.clone();
        cx.on_release(move |_, _| {
            // Workspace release stops only foreground delivery; an in-flight
            // import still owns and erases its password inside the worker.
            release_wake.stop();
        })
        .detach();
        cx.spawn(async move |entity, cx| {
            loop {
                delivery_wake.wait().await;
                let should_drain = delivery_wake.take();
                let stopped = delivery_wake.is_stopped();
                if should_drain {
                    let backlog_remaining = entity
                        .update(cx, |entity, cx| entity.drain_oxide_import_deliveries(cx))
                        .unwrap_or(false);
                    if backlog_remaining {
                        delivery_wake.mark();
                    }
                }
                if stopped {
                    break;
                }
            }
        })
        .detach();
    }

    pub(super) fn drain_oxide_import_deliveries(&mut self, cx: &mut Context<Self>) -> bool {
        let drain = delivery::drain_channel(
            &self.oxide_import_delivery_rx,
            delivery::USER_ACTION_DELIVERY_BUDGET,
        );
        let mut added_intent = false;
        for delivery in drain.items {
            match delivery {
                NativePluginOxideImportWorkerMessage::Progress {
                    operation_id,
                    stage,
                    current,
                    total,
                } => {
                    let Some(context) = self.oxide_import_contexts.get(&operation_id) else {
                        continue;
                    };
                    let Some(registration_id) = context.progress_registration_id.as_ref() else {
                        continue;
                    };
                    self.oxide_import_intents
                        .push_back(PluginOxideImportIntent::Progress {
                            plugin_id: Arc::clone(&context.plugin_id),
                            registration_id: Arc::clone(registration_id),
                            value:
                                oxideterm_plugin_host_api::sync::native_plugin_sync_progress_value(
                                    "Importing .oxide",
                                    &stage,
                                    current,
                                    total,
                                    false,
                                ),
                        });
                    added_intent = true;
                }
                NativePluginOxideImportWorkerMessage::Done {
                    operation_id,
                    result,
                } => {
                    let Some(context) = self.oxide_import_contexts.remove(&operation_id) else {
                        continue;
                    };
                    self.oxide_import_intents
                        .push_back(PluginOxideImportIntent::Complete {
                            plugin_id: context.plugin_id,
                            progress_registration_id: context.progress_registration_id,
                            request_id: context.request_id,
                            result,
                            options: context.options,
                            response_tx: context.response_tx,
                        });
                    added_intent = true;
                }
            }
        }
        if added_intent {
            cx.emit(PluginWorkspaceEvent::OxideImportIntentsReady);
            cx.notify();
        }
        drain.outcome.backlog_remaining
    }

    pub(super) fn drain_manager_deliveries(&mut self, cx: &mut Context<Self>) -> bool {
        let drain = delivery::drain_channel(
            &self.manager_delivery_rx,
            delivery::USER_ACTION_DELIVERY_BUDGET,
        );
        // Byte counters only repaint the manager, never the entire workspace.
        if !drain.items.is_empty()
            && drain.items.iter().all(|item| {
                matches!(
                    item,
                    plugin_manager::NativePluginManagerDelivery::DownloadProgress { .. }
                )
            })
        {
            for item in drain.items {
                if let plugin_manager::NativePluginManagerDelivery::DownloadProgress {
                    ticket,
                    received,
                    total,
                } = item
                    && let Some(task) = self.manager_state.preparation_mut(ticket)
                {
                    task.progress = Some((received, total));
                }
            }
            cx.emit(InstallProgress);
            return drain.outcome.backlog_remaining;
        }
        if !drain.items.is_empty() {
            if drain.items.iter().any(|delivery| {
                matches!(
                    delivery,
                    plugin_manager::NativePluginManagerDelivery::Install { .. }
                        | plugin_manager::NativePluginManagerDelivery::LocalPackageInspected { .. }
                        | plugin_manager::NativePluginManagerDelivery::LocalPackageInstalled { .. }
                        | plugin_manager::NativePluginManagerDelivery::CheckUpdates(_)
                )
            }) {
                self.manager_operation_in_flight = false;
            }
            if drain.items.iter().any(|delivery| {
                matches!(
                    delivery,
                    plugin_manager::NativePluginManagerDelivery::Install { .. }
                        | plugin_manager::NativePluginManagerDelivery::LocalPackageInstalled { .. }
                )
            }) {
                self.remote_desktop_install_pending.clear();
            }
            self.manager_deliveries.extend(drain.items);
            cx.emit(PluginWorkspaceEvent::ManagerDeliveryReady);
            cx.notify();
        }
        drain.outcome.backlog_remaining
    }
}
