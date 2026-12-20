// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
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
        for plan in &process_plans {
            self.runtime_hosts.prepare_process(&plan.manifest);
            let _ = self.registry_mut().mark_runtime_loading(&plan.plugin_id);
        }
        for plan in &wasm_plans {
            let _ = self.registry_mut().mark_runtime_loading(&plan.plugin_id);
        }

        let hosts = self.runtime_hosts.clone();
        let delivery_tx = self.runtime_delivery_tx.clone();
        self.spawn_owned_task(async move {
            // Preserve deterministic activation order across process and WASM runtimes.
            for plan in process_plans {
                let plugin_id = plan.plugin_id.clone();
                let host = hosts.for_plugin(&plugin_id);
                let mut host = host.lock().await;
                host.set_host_api_resolver(host_api_resolver.clone());
                let result = match oxideterm_plugin_host_api::bridge::native_plugin_permissions(
                    &plan.manifest,
                    true,
                ) {
                    Ok(permissions) => {
                        host.activate_process_plugin(
                            plan.manifest,
                            plan.install_dir,
                            plan.entry,
                            permissions,
                            NATIVE_PLUGIN_LIFECYCLE_TIMEOUT,
                        )
                        .await
                    }
                    Err(error) => Err(error),
                };
                if delivery_tx
                    .send(NativePluginRuntimeDelivery::Activation { plugin_id, result })
                    .is_err()
                {
                    return;
                }
            }
            let shared = hosts.shared();
            let mut host = shared.lock().await;
            host.set_host_api_resolver(host_api_resolver);
            for plan in wasm_plans {
                let plugin_id = plan.plugin_id.clone();
                let result = match oxideterm_plugin_host_api::bridge::native_plugin_permissions(
                    &plan.manifest,
                    false,
                ) {
                    Ok(permissions) => {
                        host.activate_wasm_plugin(
                            plan.manifest,
                            plan.install_dir,
                            plan.entry,
                            permissions,
                            NATIVE_PLUGIN_LIFECYCLE_TIMEOUT,
                        )
                        .await
                    }
                    Err(error) => Err(error),
                };
                if delivery_tx
                    .send(NativePluginRuntimeDelivery::Activation { plugin_id, result })
                    .is_err()
                {
                    return;
                }
            }
        });
        true
    }

    pub fn start_runtime_command(
        &self,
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
        let mut arguments = arguments;
        let Some(generation) = self.runtime_generations.get(&plugin_id).copied() else {
            oxideterm_plugin_protocol::zeroize_json_value(&mut arguments);
            return;
        };
        let host = self.runtime_hosts.for_plugin(&plugin_id);
        let delivery = self.runtime_delivery_tx.clone();
        // The owned task and protocol request erase credentials even when activation is retired.
        let encoded =
            Zeroizing::new(serde_json::to_string(&arguments).expect("JSON value serializes"));
        oxideterm_plugin_protocol::zeroize_json_value(&mut arguments);
        self.spawn_owned_task(async move {
            let mut host = tokio::select! {
                _ = cancel.cancelled() => return,
                host = host.lock() => host,
            };
            if cancel.is_cancelled() || host.process_generation(&plugin_id) != Some(generation) { return; }
            host.set_host_api_resolver(resolver);
            let arguments = serde_json::from_str(&encoded).expect("host serialized JSON");
            drop(encoded);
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

    pub fn start_runtime_command_with_arguments(
        &self,
        plugin_id: String,
        command: String,
        arguments: serde_json::Value,
        host_api_resolver: plugin_runtime::NativeHostApiResolver,
    ) {
        if self.release_shutdown_started {
            return;
        }
        let host = self.runtime_hosts.for_plugin(&plugin_id);
        let delivery_tx = self.runtime_delivery_tx.clone();
        let audit_context = plugin_request_audit_context(&plugin_id);
        let scoped_context = audit_context.clone();
        self.spawn_owned_task(oxideterm_audit::AuditContext::scope_optional(
            scoped_context,
            async move {
                let mut host = host.lock().await;
                host.set_host_api_resolver(host_api_resolver);
                let result = host
                    .dispatch_command(
                        &plugin_id,
                        command,
                        arguments,
                        NATIVE_PLUGIN_LIFECYCLE_TIMEOUT,
                    )
                    .await;
                let _ = delivery_tx.send(NativePluginRuntimeDelivery::CommandDispatch {
                    plugin_id,
                    audit_context,
                    result,
                });
            },
        ));
    }

    pub fn start_runtime_event(
        &self,
        plugin_id: String,
        event: plugin_runtime::PluginEvent,
        host_api_resolver: plugin_runtime::NativeHostApiResolver,
    ) {
        if self.release_shutdown_started {
            return;
        }
        let host = self.runtime_hosts.for_plugin(&plugin_id);
        let delivery_tx = self.runtime_delivery_tx.clone();
        let audit_context = plugin_request_audit_context(&plugin_id);
        let scoped_context = audit_context.clone();
        self.spawn_owned_task(oxideterm_audit::AuditContext::scope_optional(
            scoped_context,
            async move {
                let mut host = host.lock().await;
                host.set_host_api_resolver(host_api_resolver);
                let result = host
                    .dispatch_event(&plugin_id, event, NATIVE_PLUGIN_LIFECYCLE_TIMEOUT)
                    .await;
                let _ = delivery_tx.send(NativePluginRuntimeDelivery::EventDispatch {
                    plugin_id,
                    audit_context,
                    result,
                });
            },
        ));
    }

    pub fn set_plugin_deactivation_sink(
        &mut self,
        sink: tokio::sync::mpsc::UnboundedSender<String>,
    ) {
        self.plugin_deactivation_sink = Some(sink);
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
        // Live ownership is authoritative: registry state can lag a completed
        // deactivation, so re-activation keys off the running id set plus the
        // in-flight Loading state instead of ReadyProcess.
        let already_running = self.active_runtime_plugin_ids.contains(plugin_id)
            || self.registry.plugins().iter().any(|plugin| {
                plugin.manifest.id == plugin_id
                    && plugin.state == plugin_host::NativePluginState::Loading
            });
        if already_running {
            return false;
        }
        let Some(plan) = self.registry.process_activation_plan(plugin_id) else {
            return false;
        };
        let _ = self.registry_mut().mark_runtime_loading(&plan.plugin_id);
        self.start_runtime_services();
        self.runtime_hosts.prepare_process(&plan.manifest);
        let host = self.runtime_hosts.for_plugin(plugin_id);
        let delivery_tx = self.runtime_delivery_tx.clone();
        self.spawn_owned_task(async move {
            let mut host = host.lock().await;
            host.set_host_api_resolver(host_api_resolver);
            let result = match oxideterm_plugin_host_api::bridge::native_plugin_permissions(
                &plan.manifest,
                true,
            ) {
                Ok(permissions) => {
                    host.activate_process_plugin(
                        plan.manifest,
                        plan.install_dir,
                        plan.entry,
                        permissions,
                        NATIVE_PLUGIN_LIFECYCLE_TIMEOUT,
                    )
                    .await
                }
                Err(error) => Err(error),
            };
            let _ = delivery_tx.send(NativePluginRuntimeDelivery::Activation {
                plugin_id: plan.plugin_id,
                result,
            });
        });
        true
    }

    /// Stops a running plugin unconditionally (mode switch, not an error path).
    pub fn stop_runtime_plugin(&mut self, plugin_id: &str) {
        let running = self.active_runtime_plugin_ids.contains(plugin_id)
            || self.registry.plugins().iter().any(|plugin| {
                plugin.manifest.id == plugin_id
                    && plugin.state == plugin_host::NativePluginState::Loading
            });
        if running {
            self.start_runtime_deactivation(plugin_id.to_string(), RuntimeStop::Disabled);
        }
    }

    pub(super) fn start_runtime_deactivation(&mut self, plugin_id: String, stop: RuntimeStop) {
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
