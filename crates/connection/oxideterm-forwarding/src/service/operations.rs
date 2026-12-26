// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
impl ForwardingRuntimeService {
    pub fn submit_operation(
        &self,
        tab_id: TabId,
        node_id: NodeId,
        owner_connection_id: Option<String>,
        message_key: &'static str,
        sync_saved_forwards_on_success: bool,
        operation: ForwardingRuntimeOperation,
        worker_tx: delivery::ActiveDeliverySender<ForwardingWorkerResult>,
    ) {
        let stop = match &operation {
            ForwardingRuntimeOperation::Create { rule, .. } => {
                self.request_forward_start(&rule.id);
                None
            }
            ForwardingRuntimeOperation::Restart { forward_id } => {
                self.request_forward_start(forward_id);
                None
            }
            ForwardingRuntimeOperation::Stop { forward_id } => {
                Some(self.request_forward_stop(forward_id, false))
            }
            ForwardingRuntimeOperation::Delete { forward_id } => {
                Some(self.request_forward_stop(forward_id, true))
            }
            _ => None,
        };
        let starting = matches!(
            &operation,
            ForwardingRuntimeOperation::Create { .. }
                | ForwardingRuntimeOperation::Restart { .. }
                | ForwardingRuntimeOperation::Quick { .. }
        );
        let handoff = starting
            .then(|| self.connection_handoff(&node_id))
            .flatten();
        let reader = self.track_forward_restore();
        let service = self.clone();
        self.task_runtime.spawn(async move {
            let (_handoff, _reader) = (handoff, reader);
            let result = service
                .execute_operation(node_id, owner_connection_id, operation, stop)
                .await;
            let _ = worker_tx.send(ForwardingWorkerResult::Operation {
                tab_id,
                message_key,
                sync_saved_forwards_on_success,
                result,
            });
        });
    }

    pub fn submit_port_scan(
        &self,
        node_id: NodeId,
        owner_connection_id: Option<String>,
        restart_degraded_profiler: bool,
        worker_tx: delivery::ActiveDeliverySender<ForwardingWorkerResult>,
    ) {
        let service = self.clone();
        self.task_runtime.spawn(async move {
            let (connection_id, result) = service
                .scan_ports(
                    node_id.clone(),
                    owner_connection_id,
                    restart_degraded_profiler,
                )
                .await;
            let _ = worker_tx.send(ForwardingWorkerResult::PortScan {
                node_id,
                connection_id,
                result,
            });
        });
    }

    pub fn submit_session_restore(&self, node_id: NodeId) {
        let reader = self.track_forward_restore();
        if !self.node_has_restorable_rules(&node_id) {
            return;
        }
        let Some(connection) = self.node_router.connection_id_for_node(&node_id) else {
            return;
        };
        let key = (node_id.clone(), connection);
        if !self
            .suppressed_restores
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .sessions
            .insert(key.clone())
        {
            return;
        }
        let handoff = self.connection_handoff(&node_id);
        let service = self.clone();
        self.task_runtime.spawn(async move {
            let (_handoff, _reader) = (handoff, reader);
            if service
                .node_router
                .connection_id_for_node(&node_id)
                .as_ref()
                == Some(&key.1)
            {
                service.restore_session_for_node(&node_id).await;
            }
            service
                .suppressed_restores
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .sessions
                .remove(&key);
        });
    }

    pub async fn suspend_session(&self, session: &str, connection: Option<&str>) {
        let Some(connection) = connection else {
            return;
        };
        self.registry
            .stop_session_port_profiler(session, connection);
        let Some(manager) = self.registry.get(session) else {
            return;
        };
        let _reader = self.track_forward_restore();
        let node_id = Self::node_id_for_session(session);
        if let Some(id) = &node_id
            && manager.ssh_connection_handle().connection_id() == connection
        {
            for binding in self
                .remote_desktop_tunnel_state()
                .leases
                .values()
                .filter(|b| &b.node_id == id)
            {
                binding.ready.send_replace(false);
            }
        }
        for rule in manager.suspend_connection_forwards(Some(connection)).await {
            if let Some(node_id) = &node_id {
                let _ = self.enforce_forward_policy(node_id, &manager, &rule).await;
            }
            // Suspension removes a listener while it awaits shutdown, then publishes the row again.
            let _ = self.discard_blocked_restore(&manager, &rule.id).await;
        }
    }

    pub(super) fn node_has_restorable_rules(&self, node_id: &NodeId) -> bool {
        if !self.allows_user_forwards(node_id) {
            return self
                .remote_desktop_tunnel_state()
                .leases
                .values()
                .any(|lease| &lease.node_id == node_id);
        }
        if let Some(manager) = self.manager_for_node(node_id) {
            let needs_rebind = (manager.active_forward_count() > 0
                || manager.suspension_in_progress())
                && self.node_router.connection_id_for_node(node_id).as_deref()
                    != Some(manager.ssh_connection_handle().connection_id());
            needs_rebind
                || manager
                    .list_stopped_forwards()
                    .iter()
                    .any(|rule| rule.status == ForwardStatus::Suspended)
        } else {
            self.saved_records_for_node(node_id)
                .iter()
                .any(|saved| saved.auto_start && saved.tunnel.is_none())
        }
    }

    pub(super) async fn restore_session_for_node(&self, node_id: &NodeId) {
        if !self.node_has_restorable_rules(node_id) {
            return;
        }
        let owner = self.saved_owner_for_node(node_id);
        // Private desktop listeners still need rebind when user forwarding is off.
        if let Ok((manager, _operation)) = self
            .acquire_forward_manager(node_id, owner.as_deref())
            .await
        {
            let _ = manager
                .restore_allowed_forwards(manager.ssh_connection_handle(), |rule| {
                    self.restore_block(&rule.id).is_none()
                        && Self::remote_desktop_tunnel_lease_id(rule).map_or_else(
                            || self.allows_user_forwards(node_id),
                            |lease| self.remote_desktop_tunnel_lease_is_active(&lease),
                        )
                })
                .await;
            for rule in manager.list_forwards() {
                let _ = self.discard_blocked_restore(&manager, &rule.id).await;
            }
        }
    }

    pub fn submit_reconnect_restore(
        &self,
        request: ReconnectForwardRestoreRequest,
        worker_tx: delivery::ActiveDeliverySender<ForwardingWorkerResult>,
    ) {
        let handoffs: Vec<_> = request
            .snapshots
            .iter()
            .filter(|entry| !entry.rules.is_empty())
            .filter_map(|entry| self.connection_handoff(&NodeId::new(entry.node_id.clone())))
            .collect();
        let service = self.clone();
        self.task_runtime.spawn(async move {
            let _handoffs = handoffs;
            let ReconnectForwardRestoreRequest {
                root_node_id,
                snapshots,
                snapshot_reader: _snapshot_reader,
                old_connection_ids_by_node,
                owner_connection_ids,
                cancellation,
                job_id,
            } = request;
            let mut restored = 0_u32;
            let mut failures = 0_u32;
            let mut failure_details = Vec::<String>::new();
            let mut created_forwards = Vec::<(Arc<ForwardingManager>, String)>::new();
            for entry in snapshots {
                if !cancellation.load(Ordering::Acquire) {
                    cleanup_reconnect_created_forwards(&created_forwards).await;
                    return;
                }
                let entry_node_id = NodeId::new(entry.node_id.clone());
                let session_id = Self::session_id_for_node(&entry_node_id);
                if !entry.rules.iter().any(|rule| {
                    service.allows_user_forwards(&entry_node_id)
                        || rule
                            .description
                            .starts_with(REMOTE_DESKTOP_TUNNEL_DESCRIPTION_PREFIX)
                }) {
                    continue;
                }
                let lease = match service.lease_operation(&entry_node_id).await {
                    Ok(lease) => lease,
                    Err(error) => {
                        failures += entry.rules.len() as u32;
                        for rule in &entry.rules {
                            failure_details.push(format!(
                                "{}: {}",
                                forward_restore_failure_label(rule),
                                error
                            ));
                        }
                        continue;
                    }
                };
                if !cancellation.load(Ordering::Acquire) {
                    cleanup_reconnect_created_forwards(&created_forwards).await;
                    return;
                }
                let manager = service
                    .registry
                    .register_for_reconnect_restore(
                        session_id.clone(),
                        lease.handle().clone(),
                        old_connection_ids_by_node
                            .get(&entry.node_id)
                            .map(String::as_str),
                    )
                    .await;
                if manager.ssh_connection_handle().connection_id() != lease.handle().connection_id()
                    || service
                        .node_router
                        .connection_id_for_node(&entry_node_id)
                        .as_deref()
                        != Some(lease.handle().connection_id())
                {
                    failures += 1;
                    continue;
                }
                let wanted = entry
                    .rules
                    .iter()
                    .filter(|r| service.should_restore_rule(r))
                    .map(forward_restore_key_for_snapshot_rule)
                    .collect::<HashSet<_>>();
                let resumed = manager
                    .restore_allowed_forwards(lease.handle().clone(), |rule| {
                        cancellation.load(Ordering::Acquire)
                            && wanted.contains(&forward_restore_key_for_rule(rule))
                            && service.restore_block(&rule.id).is_none()
                            && Self::remote_desktop_tunnel_lease_id(rule).map_or_else(
                                || service.allows_user_forwards(&entry_node_id),
                                |id| service.remote_desktop_tunnel_lease_is_active(&id),
                            )
                    })
                    .await;
                for result in resumed {
                    match result {
                        Ok(rule) => {
                            restored += 1;
                            created_forwards.push((manager.clone(), rule.id));
                        }
                        Err(_) => failures += 1,
                    }
                }
                let mut revision = None;
                let mut live_keys = HashSet::new();
                for snapshot_rule in entry.rules {
                    if !service.should_restore_rule(&snapshot_rule) {
                        continue;
                    }
                    let remote_desktop_lease_id = snapshot_rule
                        .description
                        .strip_prefix(REMOTE_DESKTOP_TUNNEL_DESCRIPTION_PREFIX)
                        .map(ToOwned::to_owned);
                    if remote_desktop_lease_id.is_none()
                        && !service.allows_user_forwards(&entry_node_id)
                    {
                        continue;
                    }
                    if remote_desktop_lease_id.as_deref().is_some_and(|lease_id| {
                        !service.remote_desktop_tunnel_lease_is_active(lease_id)
                    }) {
                        // A closed desktop must not be resurrected by a node
                        // reconnect that captured its listener moments earlier.
                        continue;
                    }
                    let key = forward_restore_key_for_snapshot_rule(&snapshot_rule);
                    let current = manager.rules_revision();
                    if revision != Some(current) {
                        revision = Some(current);
                        live_keys.clear();
                        live_keys.extend(
                            manager
                                .unsorted_forwards()
                                .iter()
                                .filter(|rule| rule.status == ForwardStatus::Active)
                                .map(forward_restore_key_for_rule),
                        );
                    }
                    if let Some(lease) = remote_desktop_lease_id.as_deref()
                        && let Some(active) = manager.unsorted_forwards().into_iter().find(|r| {
                            r.status == ForwardStatus::Active
                                && Self::remote_desktop_tunnel_lease_id(r) == Some(lease)
                                && forward_restore_key_for_rule(r) == key
                        })
                    {
                        service.restore_remote_desktop_tunnel_binding(
                            lease,
                            entry_node_id.clone(),
                            active.id.clone(),
                        );
                        continue;
                    }
                    if live_keys.contains(&key) || manager.has_rule(&snapshot_rule.id) {
                        continue;
                    }
                    if !cancellation.load(Ordering::Acquire) {
                        cleanup_reconnect_created_forwards(&created_forwards).await;
                        return;
                    }
                    let failure_label = forward_restore_failure_label(&snapshot_rule);
                    let Some(rule) = forward_rule_from_reconnect_snapshot(&snapshot_rule) else {
                        failures += 1;
                        failure_details.push(format!(
                            "{failure_label}: unsupported forward type '{}'",
                            snapshot_rule.forward_type
                        ));
                        continue;
                    };
                    match manager.create_forward_with_health_check(rule, true).await {
                        Ok(created) => {
                            match service
                                .enforce_forward_policy(&entry_node_id, &manager, &created)
                                .await
                            {
                                Ok(true) => {}
                                Ok(false) => continue,
                                Err(error) => {
                                    failures += 1;
                                    failure_details.push(format!("{failure_label}: {error}"));
                                    continue;
                                }
                            }
                            match service.discard_blocked_restore(&manager, &created.id).await {
                                Ok(true) => continue,
                                Ok(false) => {}
                                Err(error) => {
                                    failures += 1;
                                    failure_details.push(format!("{failure_label}: {error}"));
                                    continue;
                                }
                            }
                            live_keys.insert(forward_restore_key_for_rule(&created));
                            // One status change belongs to this create. Any concurrent edit
                            // advances the revision further and requires a fresh lookup.
                            revision = Some(current.wrapping_add(1));
                            if let Some(lease_id) = remote_desktop_lease_id {
                                if !service.restore_remote_desktop_tunnel_binding(
                                    &lease_id,
                                    entry_node_id.clone(),
                                    created.id.clone(),
                                ) {
                                    let _ = manager.delete_forward(&created.id).await;
                                    continue;
                                }
                            } else if let Some(owner_connection_id) =
                                owner_connection_ids.get(&entry.node_id).cloned().flatten()
                            {
                                let created_id = created.id.clone();
                                match service.persist_started_rule(
                                    &session_id,
                                    Some(owner_connection_id),
                                    created.clone(),
                                ) {
                                    Ok(true) => {}
                                    Ok(false) => {
                                        if let Err(error) = service
                                            .discard_blocked_restore(&manager, &created_id)
                                            .await
                                        {
                                            failures += 1;
                                            failure_details
                                                .push(format!("{failure_label}: {error}"));
                                        }
                                        continue;
                                    }
                                    Err(error) => {
                                        failures += 1;
                                        failure_details.push(format!("{failure_label}: {error}"));
                                    }
                                }
                            }
                            restored += 1;
                            created_forwards.push((manager.clone(), created.id.clone()));
                        }
                        Err(error) => {
                            failures += 1;
                            failure_details.push(format!("{failure_label}: {error}"));
                        }
                    }
                }
            }
            if !cancellation.load(Ordering::Acquire) {
                cleanup_reconnect_created_forwards(&created_forwards).await;
                return;
            }
            let detail = forward_restore_result_detail(restored, failures, &failure_details);
            if let Err(error) = worker_tx.send(ForwardingWorkerResult::ReconnectRestore {
                node_id: root_node_id,
                result: forward_restore_phase_result(failures),
                restored,
                detail,
                job_id,
                created_forwards,
            }) && let ForwardingWorkerResult::ReconnectRestore {
                created_forwards, ..
            } = error.0
            {
                cleanup_reconnect_created_forwards(&created_forwards).await;
            }
        });
    }

    pub(super) async fn execute_operation(
        &self,
        node_id: NodeId,
        owner_connection_id: Option<String>,
        operation: ForwardingRuntimeOperation,
        stop: Option<ForwardStopRequest>,
    ) -> Result<(), String> {
        let session_id = Self::session_id_for_node(&node_id);
        if !self.allows_user_forwards(&node_id)
            && !matches!(
                &operation,
                ForwardingRuntimeOperation::Stop { .. } | ForwardingRuntimeOperation::Delete { .. }
            )
        {
            return Err(self.forwarding_disabled_error(&node_id));
        }
        // Configuration changes and stopping a listener must never acquire SSH.
        let manager = self.manager_for_node(&node_id);
        let result = match &operation {
            ForwardingRuntimeOperation::Save { rule } => {
                Some(self.persist_rule(&session_id, owner_connection_id.clone(), rule.clone()))
            }
            ForwardingRuntimeOperation::Update { forward_id, update } => {
                let updated =
                    if let Some(manager) = manager.as_ref().filter(|m| m.has_rule(forward_id)) {
                        manager
                            .update_forward(forward_id, update.clone())
                            .map_err(|e| e.to_string())
                    } else {
                        self.saved_rules_for_node(&node_id)
                            .into_iter()
                            .find(|rule| &rule.id == forward_id)
                            .ok_or_else(|| {
                                crate::ForwardingError::NotFound(forward_id.clone()).to_string()
                            })
                            .map(|mut rule| {
                                rule.apply_update(update.clone());
                                rule
                            })
                    };
                Some(updated.and_then(|rule| {
                    self.persist_rule(&session_id, owner_connection_id.clone(), rule)
                }))
            }
            ForwardingRuntimeOperation::Delete { forward_id } => {
                let stop = stop.unwrap_or_else(|| self.request_forward_stop(forward_id, true));
                if let Some(manager) = &manager
                    && !stop.apply(self, manager, forward_id).await?
                {
                    return Ok(());
                }
                if !self.finish_desktop_stop(forward_id, stop, true) {
                    return Ok(());
                }
                Some(self.delete_saved_rule_for_intent(forward_id, stop.intent))
            }
            ForwardingRuntimeOperation::Stop { forward_id } => {
                let stop = stop.unwrap_or_else(|| self.request_forward_stop(forward_id, false));
                if stop.intent.block == ForwardRestoreBlock::Deleted {
                    return Ok(());
                }
                if let Some(manager) = &manager
                    && !stop.apply(self, manager, forward_id).await?
                {
                    return Ok(());
                }
                if !self.finish_desktop_stop(forward_id, stop, true) {
                    return Ok(());
                }
                Some(
                    if self
                        .saved_rules_for_node(&node_id)
                        .iter()
                        .any(|rule| &rule.id == forward_id)
                    {
                        self.registry
                            .update_auto_start(forward_id, false)
                            .map_err(|e| e.to_string())
                    } else {
                        Ok(())
                    },
                )
            }
            _ => None,
        };
        if let Some(result) = result {
            return result;
        }
        let (manager, _operation) = self
            .manager_for_node_async(&node_id, owner_connection_id.as_deref())
            .await?;
        let result = match operation {
            ForwardingRuntimeOperation::Create { rule, check_health } => manager
                .create_forward_with_health_check(rule, check_health)
                .await
                .map_err(|e| e.to_string()),
            ForwardingRuntimeOperation::Restart { forward_id } => {
                if let Some(rule) = manager
                    .list_forwards()
                    .into_iter()
                    .find(|rule| rule.id == forward_id && rule.status == ForwardStatus::Active)
                {
                    Ok(rule)
                } else if manager.has_rule(&forward_id) {
                    manager
                        .restart_forward(&forward_id)
                        .await
                        .map_err(|e| e.to_string())
                } else if let Some(rule) = self
                    .saved_rules_for_node(&node_id)
                    .into_iter()
                    .find(|rule| rule.id == forward_id)
                {
                    manager
                        .create_forward(rule)
                        .await
                        .map_err(|e| e.to_string())
                } else {
                    Err(crate::ForwardingError::NotFound(forward_id).to_string())
                }
            }
            ForwardingRuntimeOperation::Quick { action, port } => {
                let created = match action {
                    ForwardingQuickAction::Jupyter => manager.forward_jupyter(port, port).await,
                    ForwardingQuickAction::Tensorboard => {
                        manager.forward_tensorboard(port, port).await
                    }
                    ForwardingQuickAction::Vscode => manager.forward_vscode(port, port).await,
                };
                created.map_err(|e| e.to_string())
            }
            _ => unreachable!("configuration operations were handled without SSH"),
        };
        match result {
            Ok(rule) => {
                if !self
                    .enforce_forward_policy(&node_id, &manager, &rule)
                    .await?
                {
                    return Err(self.forwarding_disabled_error(&node_id));
                }
                let result =
                    self.persist_started_rule(&session_id, owner_connection_id, rule.clone());
                if matches!(result, Ok(false)) {
                    return self
                        .discard_blocked_restore(&manager, &rule.id)
                        .await
                        .map(|_| ());
                }
                if let Err(save_error) = &result {
                    // Do not leave an unrecorded listener running after a failed durable save.
                    if let Err(stop_error) = manager.stop_forward(&rule.id).await {
                        return Err(format!("{save_error}; {stop_error}"));
                    }
                }
                result.map(|_| ())
            }
            Err(error) => Err(error),
        }
    }

    async fn scan_ports(
        &self,
        node_id: NodeId,
        owner_connection_id: Option<String>,
        restart_degraded_profiler: bool,
    ) -> (Option<String>, Result<PortDetectionSnapshot, String>) {
        // A second view of the same saved owner must not keep rebinding its
        // persisted rules while both views poll an existing manager.
        let owner = owner_connection_id
            .as_deref()
            .filter(|_| self.manager_for_node(&node_id).is_none());
        let (_manager, lease) = match self.manager_for_node_async(&node_id, owner).await {
            Ok(value) => value,
            Err(error) => return (None, Err(error)),
        };
        let connection_id = lease.connection_id().to_owned();
        let handle = lease.handle().clone();
        let profiler = if restart_degraded_profiler {
            self.registry
                .restart_degraded_port_profiler(connection_id.clone(), handle)
        } else {
            self.registry
                .start_port_profiler(connection_id.clone(), handle)
        };
        let result = profiler
            .filter(|profiler| profiler.is_running())
            .map(|profiler| profiler.snapshot())
            .ok_or_else(|| "Port detection unavailable".to_owned());
        (Some(connection_id), result)
    }

    fn connection_handoff(&self, node: &NodeId) -> Option<ConnectionConsumerLease> {
        self.connection_id_for_node(node)
            .and_then(|id| self.node_router.lease_connection_handoff(&id))
    }

    async fn lease_operation(&self, node_id: &NodeId) -> Result<ConnectionConsumerLease, String> {
        self.node_router
            .lease_connection_wait(
                node_id,
                ConnectionConsumer::PortForward(format!("operation:{}", uuid::Uuid::new_v4())),
                Duration::from_secs(15),
            )
            .await
            .map_err(|error| error.to_string())
    }

    pub(super) async fn manager_for_node_async(
        &self,
        node_id: &NodeId,
        owner_connection_id: Option<&str>,
    ) -> Result<(Arc<ForwardingManager>, ConnectionConsumerLease), String> {
        if !self.allows_user_forwards(node_id) {
            return Err(self.forwarding_disabled_error(node_id));
        }
        let result = self
            .acquire_forward_manager(node_id, owner_connection_id)
            .await?;
        if !self.allows_user_forwards(node_id) {
            return Err(self.forwarding_disabled_error(node_id));
        }
        Ok(result)
    }

    pub(super) async fn acquire_forward_manager(
        &self,
        node_id: &NodeId,
        owner_connection_id: Option<&str>,
    ) -> Result<(Arc<ForwardingManager>, ConnectionConsumerLease), String> {
        if !self.registry.accepts_new_work() {
            return Err(FORWARDING_SESSION_SHUTTING_DOWN.to_string());
        }
        let session_id = Self::session_id_for_node(node_id);
        // Internal tunnels can bypass the user preference but still need multiple channels.
        if self.single_channel_node(node_id) {
            return Err(self.single_channel_forwarding_error.as_ref().clone());
        }
        let _reader = self.track_forward_restore();
        let manager_existed = self.registry.get(&session_id).is_some();
        let lease = self.lease_operation(node_id).await?;
        if !self.registry.accepts_new_work() {
            return Err(FORWARDING_SESSION_SHUTTING_DOWN.to_string());
        }
        let (manager, restored) = self
            .registry
            .register_or_rebind_with_policy(session_id.clone(), lease.handle().clone(), |rule| {
                self.allows_user_forwards(node_id)
                    || Self::remote_desktop_tunnel_lease_id(rule).is_some()
            })
            .await;
        if !self.registry.accepts_new_work() {
            let _ = self.registry.remove(&session_id).await;
            return Err(FORWARDING_SESSION_SHUTTING_DOWN.to_string());
        }
        if !restored.is_empty() {
            // Failed restores can leave suspended rows, including ones deleted during startup.
            for rule in manager.list_forwards() {
                self.discard_blocked_restore(&manager, &rule.id).await?;
            }
        }

        // Managers are node-owned. Reacquiring through NodeRouter before every
        // action prevents terminal-pane lifetime from selecting the transport.
        if let Some(owner_connection_id) = owner_connection_id
            && let Some(store) = self.registry.saved_store()
        {
            store
                .bind_owned_forwards_to_session(owner_connection_id, &session_id)
                .map_err(|error| error.to_string())?;
        }
        if manager_existed || !self.allows_user_forwards(node_id) {
            return Ok((manager, lease));
        }

        for mut rule in self
            .saved_records_for_node(node_id)
            .into_iter()
            .filter(|forward| forward.auto_start && forward.tunnel.is_none())
            .map(|forward| forward.rule)
        {
            if !self.allows_user_forwards(node_id) {
                break;
            }
            if self.restore_block(&rule.id).is_some() {
                continue;
            }
            rule.status = ForwardStatus::Starting;
            if let Ok(started) = manager.create_forward(rule).await
                && self
                    .enforce_forward_policy(node_id, &manager, &started)
                    .await?
            {
                self.discard_blocked_restore(&manager, &started.id).await?;
            }
        }

        Ok((manager, lease))
    }

    pub(super) fn persist_rule(
        &self,
        session_id: &str,
        owner_connection_id: Option<String>,
        rule: ForwardRule,
    ) -> Result<(), String> {
        let forward_id = rule.id.clone();
        let durable = owner_connection_id.is_some();
        let saved = self
            .registry
            .sync_persisted_forward_rule(&forward_id, session_id, owner_connection_id, rule)
            .map_err(|error| error.to_string())?;
        if durable && saved.is_none() {
            return Err("Saved forward storage is unavailable".to_string());
        }
        Ok(())
    }
}
