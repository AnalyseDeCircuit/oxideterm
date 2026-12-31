// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;

// The queued task owns credentials until the zeroizing protocol request takes them.
struct ConnectionArguments(serde_json::Value);

impl Drop for ConnectionArguments {
    fn drop(&mut self) {
        oxideterm_plugin_protocol::zeroize_json_value(&mut self.0);
    }
}

use tokio_util::sync::CancellationToken;

enum Invocation {
    Command(String, ConnectionArguments),
    Event(QueuedEvent),
}

struct QueuedEvent(plugin_runtime::PluginEvent);

impl Drop for QueuedEvent {
    fn drop(&mut self) {
        oxideterm_plugin_protocol::zeroize_json_value(&mut self.0.payload);
    }
}

struct Pending {
    resolver: Option<plugin_runtime::NativeHostApiResolver>,
    invocation: Invocation,
    audit: Option<oxideterm_audit::AuditContext>,
}

impl Pending {
    fn replaces(&self, previous: &Self) -> bool {
        // Only consecutive snapshots for the same subscription can supersede one
        // another. Commands, audited calls and incremental events are barriers.
        if self.audit.is_some() || previous.audit.is_some() {
            return false;
        }
        let (Invocation::Event(new), Invocation::Event(old)) =
            (&self.invocation, &previous.invocation)
        else {
            return false;
        };
        let (new, old) = (&new.0, &old.0);
        if new.name != old.name {
            return false;
        }
        let same = |key: &str| {
            new.payload
                .get(key)
                .and_then(|v| v.as_str())
                .is_some_and(|id| old.payload.get(key).and_then(|v| v.as_str()) == Some(id))
        };
        match new.name.as_str() {
            oxideterm_plugin_registry::NATIVE_PLUGIN_UI_LAYOUT_CHANGED_EVENT => {
                same("registrationId")
            }
            oxideterm_plugin_registry::NATIVE_PLUGIN_PROFILER_METRICS_EVENT => {
                same("registrationId") && same("nodeId")
            }
            oxideterm_plugin_registry::NATIVE_PLUGIN_TRANSFER_PROGRESS_EVENT => {
                same("registrationId") && same("id")
            }
            // Coalesce consecutive continuous input drafts for the exact same control
            // so rapid typing or slider drags cannot overflow the queue.
            oxideterm_plugin_registry::NATIVE_PLUGIN_UI_EVENT => {
                new.payload.get("type").and_then(|v| v.as_str()) == Some("input")
                    && old.payload.get("type").and_then(|v| v.as_str()) == Some("input")
                    && same("surfaceKind")
                    && same("surfaceId")
                    && same("sectionId")
                    && same("controlId")
            }
            _ => false,
        }
    }
}

#[derive(Default)]
pub(super) struct InvocationQueue {
    pub(super) wasm: bool,
    pub(super) lifetime: CancellationToken,
    pending: VecDeque<Pending>,
    busy: bool,
}

impl InvocationQueue {
    const CAPACITY: usize = 256;

    fn activating(wasm: bool) -> Self {
        Self {
            wasm,
            busy: true,
            pending: VecDeque::new(),
            lifetime: CancellationToken::new(),
        }
    }

    fn push(&mut self, pending: Pending) -> bool {
        if let Some(last) = self.pending.back_mut()
            && pending.replaces(last)
        {
            *last = pending;
        } else if self.pending.len() < Self::CAPACITY {
            self.pending.push_back(pending);
        } else {
            return false;
        }
        true
    }
}

impl Drop for InvocationQueue {
    fn drop(&mut self) {
        self.lifetime.cancel();
    }
}

impl PluginWorkspaceEntity {
    pub fn set_plugin_setting_value(
        &mut self,
        plugin_id: &str,
        setting_id: &str,
        value: serde_json::Value,
    ) -> Result<(), String> {
        // AI-provided settings must remain on the declared non-secret settings
        // path; plugin-scoped secrets have a separate user-approved host API.
        if oxideterm_ai::sanitize_json_for_ai(&value) != value {
            return Err("Secret-like plugin settings must be entered by the user.".to_string());
        }
        self.registry_mut()
            .set_plugin_setting_value(plugin_id, setting_id, value)
    }

    pub fn runtime_hosts(&self) -> &plugin_runtime::NativePluginRuntimeHosts {
        &self.runtime_hosts
    }

    pub fn database_transport(
        &self,
        plugin_id: &str,
    ) -> Option<std::sync::Arc<crate::database_backend::HostPluginDbTransport>> {
        let generation = self.runtime_generations.get(plugin_id).copied()?;
        let host = self.runtime_hosts.for_plugin(plugin_id);
        Some(std::sync::Arc::new(
            crate::database_backend::HostPluginDbTransport::new(
                host,
                plugin_id.to_owned(),
                generation,
                self.task_runtime.handle().clone(),
            ),
        ))
    }

    pub(super) fn spawn_owned_task<F>(&self, future: F)
    where
        F: Future<Output = ()> + Send + 'static,
    {
        let task_id = self.next_owned_task_id.fetch_add(1, Ordering::Relaxed);
        {
            let mut tasks = self
                .owned_tasks
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            tasks.insert(task_id, None);
        }
        let owned_tasks = Arc::clone(&self.owned_tasks);
        let task = self.task_runtime.spawn(async move {
            future.await;
            owned_tasks
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .remove(&task_id);
        });
        let abort_handle = task.abort_handle();
        let mut tasks = self
            .owned_tasks
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(handle) = tasks.get_mut(&task_id) {
            *handle = Some(abort_handle);
        }
    }

    /// Registers a mode-gated plugin that must not start with the supervisor
    /// bootstrap. The feature surface owns activation and calls this before
    /// `start_runtime_bootstrap` runs.
    pub fn defer_bootstrap_activation(&mut self, plugin_id: String) {
        self.bootstrap_deferred_plugin_ids.insert(plugin_id);
    }

    pub fn start_runtime_bootstrap(
        &mut self,
        host_api_resolver: plugin_runtime::NativeHostApiResolver,
    ) -> bool {
        if self.release_shutdown_started || self.compatibility_refresh_pending {
            return false;
        }
        let process_plans = self
            .registry
            .process_activation_plans()
            .into_iter()
            .filter(|plan| !self.bootstrap_deferred_plugin_ids.contains(&plan.plugin_id))
            .collect::<Vec<_>>();
        let wasm_plans = self.registry.wasm_activation_plans();
        if process_plans.is_empty() && wasm_plans.is_empty() {
            return false;
        }
        self.start_runtime_services();
        let mut process_lifetimes = Vec::with_capacity(process_plans.len());
        for plan in &process_plans {
            process_lifetimes.push(self.prepare_process_queue(&plan.manifest));
            let _ = self.registry_mut().mark_runtime_loading(&plan.plugin_id);
        }
        let mut wasm_lifetimes = Vec::with_capacity(wasm_plans.len());
        for plan in &wasm_plans {
            if self.invocation_queues.contains_key(&plan.plugin_id) {
                self.start_runtime_deactivation(plan.plugin_id.clone(), RuntimeStop::Disabled);
                self.registry_mut()
                    .cleanup_runtime_plugin_contributions(&plan.plugin_id);
            }
            self.runtime_hosts.prepare_wasm(&plan.plugin_id);
            let queue = InvocationQueue::activating(true);
            wasm_lifetimes.push(queue.lifetime.clone());
            self.invocation_queues.insert(plan.plugin_id.clone(), queue);
            let _ = self.registry_mut().mark_runtime_loading(&plan.plugin_id);
        }

        let hosts = self.runtime_hosts.clone();
        let delivery_tx = self.runtime_delivery_tx.clone();
        self.spawn_owned_task(async move {
            // Preserve deterministic activation order across process and WASM runtimes.
            for (plan, lifetime) in process_plans.into_iter().zip(process_lifetimes) {
                let plugin_id = plan.plugin_id.clone();
                let host = hosts.for_plugin(&plugin_id);
                let mut host = host.lock().await;
                if lifetime.is_cancelled() { continue; }
                host.set_host_api_resolver(host_api_resolver.clone());
                let result = match oxideterm_plugin_host_api::bridge::native_plugin_permissions(
                    &plan.manifest,
                    true,
                ) {
                    Ok(permissions) => {
                        tokio::select! {
                            biased;
                            _ = lifetime.cancelled() => continue,
                            result = host.activate_process_plugin(
                            plan.manifest,
                            plan.install_dir,
                            plan.entry,
                            permissions,
                            NATIVE_PLUGIN_LIFECYCLE_TIMEOUT,
                        ) => result,
                        }
                    }
                    Err(error) => Err(error),
                };
                if delivery_tx
                    .send(NativePluginRuntimeDelivery::Scoped { plugin_id: plugin_id.clone(), lifetime, delivery: Box::new(NativePluginRuntimeDelivery::Activation { plugin_id, result }) })
                    .is_err()
                {
                    return;
                }
            }
            for (plan, lifetime) in wasm_plans.into_iter().zip(wasm_lifetimes) {
                let plugin_id = plan.plugin_id.clone();
                let host = hosts.for_plugin(&plugin_id);
                let mut host = host.lock().await;
                if lifetime.is_cancelled() { continue; }
                let result = match oxideterm_plugin_host_api::bridge::native_plugin_permissions(
                    &plan.manifest,
                    false,
                ) {
                    Ok(permissions) => {
                        tokio::select! {
                            biased;
                            _ = lifetime.cancelled() => continue,
                            result = host.activate_wasm_plugin(plan.manifest, plan.install_dir, plan.entry, permissions, NATIVE_PLUGIN_LIFECYCLE_TIMEOUT) => result,
                        }
                    }
                    Err(error) => Err(error),
                };
                if delivery_tx
                    .send(NativePluginRuntimeDelivery::Scoped { plugin_id: plugin_id.clone(), lifetime, delivery: Box::new(NativePluginRuntimeDelivery::Activation { plugin_id, result }) })
                    .is_err()
                {
                    return;
                }
            }
        });
        true
    }

    pub fn start_runtime_command(
        &mut self,
        plugin_id: String,
        command: String,
        host_api_resolver: plugin_runtime::NativeHostApiResolver,
    ) {
        self.start_runtime_command_with_arguments(
            plugin_id,
            command,
            serde_json::Value::Null,
            host_api_resolver,
        );
    }

    pub fn start_connection_open(
        &self,
        plugin_id: String,
        instance_id: String,
        arguments: serde_json::Value,
        cancel: tokio_util::sync::CancellationToken,
        resolver: plugin_runtime::NativeHostApiResolver,
    ) {
        let mut arguments = ConnectionArguments(arguments);
        let Some(generation) = self.runtime_generations.get(&plugin_id).copied() else {
            return;
        };
        let host = self.runtime_hosts.for_plugin(&plugin_id);
        let delivery = self.runtime_delivery_tx.clone();
        self.spawn_owned_task(async move {
            let mut host = tokio::select! {
                _ = cancel.cancelled() => return,
                host = host.lock() => host,
            };
            if cancel.is_cancelled() || host.process_generation(&plugin_id) != Some(generation) { return; }
            host.set_host_api_resolver(resolver);
            let arguments = arguments.0.take();
            let result = host.dispatch_command(&plugin_id, "connection.open".into(), arguments, NATIVE_PLUGIN_LIFECYCLE_TIMEOUT).await;
            if result.is_err() {
                // A timed-out stream cannot safely correlate later responses.
                let _ = host.deactivate_plugin(&plugin_id).await;
            } else if cancel.is_cancelled() {
                let close = host.dispatch_command(&plugin_id, "connection.close".into(), serde_json::json!({"instanceId":instance_id}), NATIVE_PLUGIN_LIFECYCLE_TIMEOUT).await;
                host.dispose_connection_views(&plugin_id, &instance_id);
                if !matches!(close, Ok(ref dispatch) if matches!(dispatch.response.result, plugin_runtime::PluginResponseResult::Ok { .. })) {
                    let _ = host.deactivate_plugin(&plugin_id).await;
                }
                let _ = delivery.send(NativePluginRuntimeDelivery::ConnectionClose { plugin_id: plugin_id.clone(), generation, result: close });
            }
            let _ = delivery.send(NativePluginRuntimeDelivery::ConnectionOpen { plugin_id, instance_id, generation, result });
        });
    }

    pub fn start_connection_close(
        &self,
        plugin_id: String,
        instance_id: String,
        resolver: plugin_runtime::NativeHostApiResolver,
    ) {
        let Some(generation) = self.runtime_generations.get(&plugin_id).copied() else {
            return;
        };
        let host = self.runtime_hosts.for_plugin(&plugin_id);
        let delivery = self.runtime_delivery_tx.clone();
        self.spawn_owned_task(async move {
            let mut host = host.lock().await;
            if host.process_generation(&plugin_id) != Some(generation) { return; }
            host.set_host_api_resolver(resolver);
            let result = host.dispatch_command(&plugin_id, "connection.close".into(), serde_json::json!({"instanceId":instance_id}), NATIVE_PLUGIN_LIFECYCLE_TIMEOUT).await;
            host.dispose_connection_views(&plugin_id, &instance_id);
            if !matches!(result, Ok(ref dispatch) if matches!(dispatch.response.result, plugin_runtime::PluginResponseResult::Ok { .. })) {
                let _ = host.deactivate_plugin(&plugin_id).await;
            }
            let _ = delivery.send(NativePluginRuntimeDelivery::ConnectionClose { plugin_id, generation, result });
        });
    }

    pub fn is_wasm_runtime(&self, plugin_id: &str) -> bool {
        self.invocation_queues
            .get(plugin_id)
            .is_some_and(|queue| queue.wasm)
    }

    pub fn start_runtime_command_with_arguments(
        &mut self,
        plugin_id: String,
        command: String,
        arguments: serde_json::Value,
        host_api_resolver: plugin_runtime::NativeHostApiResolver,
    ) -> bool {
        self.enqueue_invocation(
            plugin_id,
            Invocation::Command(command, ConnectionArguments(arguments)),
            Some(host_api_resolver),
        )
    }

    pub fn start_runtime_event(
        &mut self,
        plugin_id: String,
        event: plugin_runtime::PluginEvent,
        host_api_resolver: Option<plugin_runtime::NativeHostApiResolver>,
    ) {
        self.enqueue_invocation(
            plugin_id,
            Invocation::Event(QueuedEvent(event)),
            host_api_resolver,
        );
    }

    fn enqueue_invocation(
        &mut self,
        plugin_id: String,
        invocation: Invocation,
        resolver: Option<plugin_runtime::NativeHostApiResolver>,
    ) -> bool {
        if self.release_shutdown_started {
            return false;
        }
        let Some(queue) = self.invocation_queues.get_mut(&plugin_id) else {
            return false;
        };
        let pending = Pending {
            resolver: if queue.wasm { None } else { resolver },
            invocation,
            audit: plugin_request_audit_context(&plugin_id),
        };
        if !queue.push(pending) {
            self.registry_mut()
                .record_manager_error(plugin_id, NATIVE_PLUGIN_RUNTIME_FAILURE_DIAGNOSTIC.into());
            return false;
        }
        self.start_next_invocation(&plugin_id);
        true
    }

    pub(super) fn start_next_invocation(&mut self, plugin_id: &str) {
        let Some(queue) = self.invocation_queues.get_mut(plugin_id) else {
            return;
        };
        if queue.busy {
            return;
        }
        let Some(pending) = queue.pending.pop_front() else {
            return;
        };
        queue.busy = true;
        let lifetime = queue.lifetime.clone();
        self.dispatch_invocation(plugin_id.to_string(), pending, lifetime);
    }

    pub(super) fn finish_invocation(&mut self, plugin_id: &str) {
        if let Some(queue) = self.invocation_queues.get_mut(plugin_id) {
            queue.busy = false;
            self.start_next_invocation(plugin_id);
        }
    }

    fn dispatch_invocation(
        &self,
        plugin_id: String,
        pending: Pending,
        lifetime: CancellationToken,
    ) {
        let host = self.runtime_hosts.for_plugin(&plugin_id);
        let delivery_tx = self.runtime_delivery_tx.clone();
        let Pending {
            resolver,
            invocation,
            audit: audit_context,
        } = pending;
        self.spawn_owned_task(oxideterm_audit::AuditContext::scope_optional(
            audit_context.clone(),
            async move {
                let dispatch = async {
                    let mut host = host.lock().await;
                    if let Some(resolver) = resolver {
                        host.set_host_api_resolver(resolver);
                    }
                    match invocation {
                        Invocation::Command(command, mut args) => {
                            let result = host
                                .dispatch_command(
                                    &plugin_id,
                                    command,
                                    args.0.take(),
                                    NATIVE_PLUGIN_LIFECYCLE_TIMEOUT,
                                )
                                .await;
                            NativePluginRuntimeDelivery::CommandDispatch {
                                plugin_id: plugin_id.clone(),
                                audit_context,
                                result,
                            }
                        }
                        Invocation::Event(mut queued) => {
                            let event = plugin_runtime::PluginEvent {
                                name: std::mem::take(&mut queued.0.name),
                                payload: queued.0.payload.take(),
                            };
                            let result = host
                                .dispatch_event(&plugin_id, event, NATIVE_PLUGIN_LIFECYCLE_TIMEOUT)
                                .await;
                            NativePluginRuntimeDelivery::EventDispatch {
                                plugin_id: plugin_id.clone(),
                                audit_context,
                                result,
                            }
                        }
                    }
                };
                let delivery = {
                    let result = tokio::select! {
                        biased;
                        _ = lifetime.cancelled() => return,
                        result = dispatch => result,
                    };
                    NativePluginRuntimeDelivery::Scoped {
                        plugin_id,
                        lifetime,
                        delivery: Box::new(result),
                    }
                };
                let _ = delivery_tx.send(delivery);
            },
        ));
    }

    pub fn set_plugin_deactivation_sink(
        &mut self,
        sink: tokio::sync::mpsc::UnboundedSender<String>,
    ) {
        self.plugin_deactivation_sink = Some(sink);
    }

    // Registry state may lag deactivation. Use the live set and in-flight loads.
    pub fn runtime_active_or_loading(&self, plugin_id: &str) -> bool {
        self.active_runtime_plugin_ids.contains(plugin_id)
            || self.registry.plugins().iter().any(|plugin| {
                plugin.manifest.id == plugin_id
                    && plugin.state == plugin_host::NativePluginState::Loading
            })
    }

    fn prepare_process_queue(
        &mut self,
        manifest: &plugin_host::NativePluginManifest,
    ) -> CancellationToken {
        let id = &manifest.id;
        if self.invocation_queues.contains_key(id) {
            self.start_runtime_deactivation(id.clone(), RuntimeStop::Disabled);
            self.registry_mut().cleanup_runtime_plugin_contributions(id);
        }
        self.runtime_hosts.prepare_process(manifest);
        let queue = InvocationQueue::activating(false);
        let lifetime = queue.lifetime.clone();
        self.invocation_queues.insert(id.clone(), queue);
        lifetime
    }

    /// Activates one deferred process plugin on demand. Returns false when the
    /// plugin is not an activatable process runtime (missing, disabled, or
    /// pending permission review).
    pub fn start_runtime_plugin_activation(
        &mut self,
        plugin_id: &str,
        host_api_resolver: plugin_runtime::NativeHostApiResolver,
    ) -> bool {
        if self.release_shutdown_started {
            return false;
        }
        if self.runtime_active_or_loading(plugin_id) {
            return false;
        }
        let Some(plan) = self.registry.process_activation_plan(plugin_id) else {
            return false;
        };
        let _ = self.registry_mut().mark_runtime_loading(&plan.plugin_id);
        self.start_runtime_services();
        let lifetime = self.prepare_process_queue(&plan.manifest);
        let host = self.runtime_hosts.for_plugin(plugin_id);
        let delivery_tx = self.runtime_delivery_tx.clone();
        self.spawn_owned_task(async move {
            let mut host = host.lock().await;
            if lifetime.is_cancelled() {
                return;
            }
            host.set_host_api_resolver(host_api_resolver);
            let result = match oxideterm_plugin_host_api::bridge::native_plugin_permissions(
                &plan.manifest,
                true,
            ) {
                Ok(permissions) => {
                    tokio::select! {
                        biased;
                        _ = lifetime.cancelled() => return,
                        result = host.activate_process_plugin(
                        plan.manifest,
                        plan.install_dir,
                        plan.entry,
                        permissions,
                        NATIVE_PLUGIN_LIFECYCLE_TIMEOUT,
                        ) => result,
                    }
                }
                Err(error) => Err(error),
            };
            let _ = delivery_tx.send(NativePluginRuntimeDelivery::Scoped {
                plugin_id: plan.plugin_id.clone(),
                lifetime,
                delivery: Box::new(NativePluginRuntimeDelivery::Activation {
                    plugin_id: plan.plugin_id,
                    result,
                }),
            });
        });
        true
    }

    /// Stops a running plugin unconditionally (mode switch, not an error path).
    pub fn stop_runtime_plugin(&mut self, plugin_id: &str) {
        if self.runtime_active_or_loading(plugin_id) {
            self.start_runtime_deactivation(plugin_id.to_string(), RuntimeStop::Disabled);
        }
    }

    pub(super) fn start_runtime_deactivation(&mut self, plugin_id: String, stop: RuntimeStop) {
        self.invocation_queues.remove(&plugin_id);
        if let Some(live) = self.discovery_lifetimes.remove(&plugin_id) {
            live.cancel();
            self.discovery_catalog_changed = true;
        }
        self.runtime_intents.extend(
            self.discovery_instances
                .retire_plugin(&plugin_id, stop)
                .into_iter()
                .map(PluginRuntimeIntent::DiscoveryInstanceInvalidated),
        );
        self.connections.stop_plugin(&plugin_id);
        if let Some(sink) = &self.plugin_deactivation_sink {
            // Cancel feature-scoped subscriptions even while the workspace is
            // releasing, so no plugin outlives its notification routes.
            let _ = sink.send(plugin_id.clone());
        }
        if self.release_shutdown_started {
            return;
        }
        // Declarative views are no longer valid once their runtime starts deactivating.
        self.ui_state.remove_plugin(&plugin_id);
        self.active_runtime_plugin_ids.remove(&plugin_id);
        self.runtime_generations.remove(&plugin_id);
        let host = self.runtime_hosts.for_plugin(&plugin_id);
        let delivery_tx = self.runtime_delivery_tx.clone();
        self.spawn_owned_task(async move {
            let result = host.lock().await.deactivate_plugin(&plugin_id).await;
            let _ =
                delivery_tx.send(NativePluginRuntimeDelivery::Deactivation { plugin_id, result });
        });
    }

    pub fn take_runtime_intents(&mut self) -> VecDeque<PluginRuntimeIntent> {
        let mut intents = std::mem::take(&mut self.runtime_intents);
        for intent in &mut intents {
            if let PluginRuntimeIntent::ApplyEffects {
                source_action_authority: Some(authority),
                effects,
                ..
            } = intent
                && authority.is_cancelled()
            {
                // An action can become stale after its response was drained but before
                // the workspace opens its tab or applies other requested UI effects.
                effects.clear();
            }
        }
        intents
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invocation_queue_coalesces_only_adjacent_snapshots_and_rejects_overflow() {
        let mut queue = InvocationQueue::default();
        let event = |subscription: &str, seq: usize| Pending {
            invocation: Invocation::Event(QueuedEvent(plugin_runtime::PluginEvent {
                name: "ui.layoutChanged".into(),
                payload: serde_json::json!({"registrationId":subscription, "sequence":seq}),
            })),
            resolver: None,
            audit: None,
        };
        assert!(queue.push(event("a", 1)));
        assert!(queue.push(event("a", 2)));
        assert!(queue.push(event("b", 3)));
        assert!(queue.push(Pending {
            invocation: Invocation::Command(
                "save".into(),
                ConnectionArguments(serde_json::Value::Null)
            ),
            resolver: None,
            audit: None,
        }));
        assert!(queue.push(event("b", 4)));
        let order = queue
            .pending
            .iter()
            .map(|pending| match &pending.invocation {
                Invocation::Event(event) => event.0.payload["sequence"].to_string(),
                Invocation::Command(name, _) => name.clone(),
            })
            .collect::<Vec<_>>();
        assert_eq!(order, ["2", "3", "save", "4"]);
        let capacity = InvocationQueue::CAPACITY;
        let mut last = "b";
        for seq in queue.pending.len() + 1..=capacity {
            last = if last == "a" { "b" } else { "a" };
            assert!(queue.push(event(last, seq)));
        }
        assert_eq!(queue.pending.len(), capacity);
        assert!(!queue.push(event("other", capacity + 1)));
        assert!(queue.push(event(last, capacity + 2)));
        assert_eq!(queue.pending.len(), capacity);
        let Invocation::Event(event) = &queue.pending.back().unwrap().invocation else {
            panic!("missing snapshot")
        };
        assert_eq!(event.0.payload["sequence"], capacity + 2);
        let lifetime = queue.lifetime.clone();
        drop(queue);
        assert!(lifetime.is_cancelled());
    }
}
