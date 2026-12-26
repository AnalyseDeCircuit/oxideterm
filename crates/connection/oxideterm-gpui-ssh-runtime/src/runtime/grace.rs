// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;

impl WorkspaceRuntimeEntity {
    pub fn start_reconnect_grace_probe(&mut self, request: ReconnectGraceProbeRequest) {
        self.cancel_reconnect_grace_probe(&request.node_id);
        let registry = self.ssh_registry.clone();
        let reconnect_tx = self.reconnect_worker_tx.clone();
        let timing = self.reconnect_orchestrator.timing();
        let task_node_id = request.node_id.clone();
        let task_job_id = request.job_id.clone();
        let task = self.task_runtime.spawn(async move {
            let ReconnectGraceProbeRequest {
                node_id,
                connection_id,
                old_connections_by_node,
                old_connection_count,
                progress_store,
                transfers,
                job_id,
            } = request;
            use futures_util::{StreamExt, stream};
            // Both operations belong to this cancellable probe. Publish the inventory
            // before the outcome, even when the first round trip completes early.
            let inventory = async {
                let routes = old_connections_by_node
                    .iter()
                    .map(|s| (s.node_id.as_str(), s.old_connection_id.as_str()))
                    .collect::<HashMap<_, _>>();
                let candidates =
                    transfers
                        .recovery_candidates()
                        .into_iter()
                        .filter(|(_, node, old)| {
                            routes.get(node.as_str()).copied() == Some(old.as_str())
                        });
                let mut pending = stream::iter(candidates)
                    .map(|(id, node, old)| {
                        let store = &progress_store;
                        let manager = &transfers;
                        async move {
                            tokio::time::timeout(
                                timing.proactive_keepalive_timeout,
                                manager.wait_for_interrupted_transfer(&id),
                            )
                            .await
                            .ok()?;
                            if manager.get_control(&id).is_some()
                                || !manager.owns_recovery(&id, &node, &old)
                            {
                                return None;
                            }
                            let item = store.load(&id).await.ok()??;
                            (item.transfer_id == id && item.is_incomplete()).then_some((node, id))
                        }
                    })
                    .buffered(RECONNECT_PARALLELISM);
                let mut grouped = HashMap::<String, Vec<String>>::new();
                while let Some(entry) = pending.next().await {
                    if let Some((node, id)) = entry {
                        grouped.entry(node).or_default().push(id);
                    }
                }
                grouped
                    .into_iter()
                    .map(|(node_id, transfer_ids)| ReconnectNodeTransferSnapshot {
                        node_id,
                        transfer_ids,
                    })
                    .collect::<Vec<_>>()
            };
            let probe = async {
                let deadline = tokio::time::Instant::now() + timing.grace_period;
                loop {
                    match registry
                        .probe_single_connection(&connection_id, timing.proactive_keepalive_timeout)
                        .await
                    {
                        ProbeConnectionStatus::Alive => {
                            let recovered = stream::iter(0..old_connections_by_node.len())
                                .map(|index| {
                                    let old = &old_connections_by_node[index];
                                    let registry = &registry;
                                    let root = &node_id;
                                    async move {
                                        if old.node_id == root.0 {
                                            return None;
                                        }
                                        matches!(
                                            registry
                                                .probe_single_connection(
                                                    &old.old_connection_id,
                                                    timing.proactive_keepalive_timeout
                                                )
                                                .await,
                                            ProbeConnectionStatus::Alive
                                        )
                                        .then(|| {
                                            (
                                                NodeId::new(old.node_id.clone()),
                                                old.old_connection_id.clone(),
                                            )
                                        })
                                    }
                                })
                                .buffered(RECONNECT_PARALLELISM)
                                .filter_map(std::future::ready)
                                .collect::<Vec<_>>()
                                .await;
                            break Ok(recovered);
                        }
                        ProbeConnectionStatus::NotFound => {
                            break Err(format!(
                                "connection {connection_id} is unavailable for grace probe"
                            ));
                        }
                        ProbeConnectionStatus::Dead | ProbeConnectionStatus::NotApplicable => {
                            let now = tokio::time::Instant::now();
                            if now >= deadline {
                                break Err(format!(
                                    "connection {connection_id} did not recover within {:?}",
                                    timing.grace_period
                                ));
                            }
                            tokio::time::sleep_until(deadline.min(now + Duration::from_secs(3)))
                                .await;
                        }
                    }
                }
            };
            let (transfers_by_node, outcome) = tokio::join!(inventory, probe);
            let transfer_count = transfers_by_node
                .iter()
                .map(|entry| entry.transfer_ids.len())
                .sum::<usize>();
            let detail =
                format!("{transfer_count} transfer(s), {old_connection_count} connection(s)");
            let _ = reconnect_tx.send(ReconnectWorkerResult::SftpTransfersSnapshotted {
                node_id: node_id.clone(),
                transfers_by_node,
                detail,
                job_id: job_id.clone(),
            });

            let _ = reconnect_tx.send(match outcome {
                Ok(recovered_connections) => ReconnectWorkerResult::GraceRecovered {
                    node_id,
                    connection_id,
                    recovered_connections,
                    job_id,
                },
                Err(detail) => ReconnectWorkerResult::GraceExpired {
                    node_id,
                    connection_id,
                    detail,
                    job_id,
                },
            });
        });
        // A reconnect probe can outlive its initiating UI action, so the
        // runtime owner retains cancellation until the terminal result arrives.
        self.reconnect_grace_probe_tasks
            .insert(task_node_id, (task_job_id, task.abort_handle()));
    }

    pub fn node_has_in_flight_transport(&self, node_id: &NodeId) -> bool {
        self.node_transport_attempts.contains_key(node_id)
    }

    pub fn node_has_in_flight_connection(&self, node_id: &NodeId) -> bool {
        self.node_transport_attempts.contains_key(node_id)
            || self.connection_chain_contains(node_id)
    }

    pub fn cancel_reconnect_grace_probe(&mut self, node_id: &NodeId) {
        if let Some((_, abort_handle)) = self.reconnect_grace_probe_tasks.remove(node_id) {
            abort_handle.abort();
        }
    }

    pub(super) fn complete_reconnect_grace_probe(&mut self, node_id: &NodeId, job_id: &str) {
        if self
            .reconnect_grace_probe_tasks
            .get(node_id)
            .is_some_and(|(current_job_id, _)| current_job_id == job_id)
        {
            self.reconnect_grace_probe_tasks.remove(node_id);
        }
    }

    pub fn apply_grace_recovery(
        &self,
        root_node_id: &NodeId,
        root_connection_id: &str,
        recovered_connections: Vec<(NodeId, String)>,
    ) -> Vec<NodeId> {
        let mut recovered_node_ids = Vec::new();
        for (node_id, connection_id) in
            std::iter::once((root_node_id.clone(), root_connection_id.to_string()))
                .chain(recovered_connections)
        {
            let connection_matches_node =
                self.node_router.connection_id_for_node(&node_id).as_deref()
                    == Some(connection_id.as_str());
            let has_physical_transport = self
                .ssh_registry
                .get(&connection_id)
                .is_some_and(|handle| handle.has_physical());
            if !connection_matches_node
                || !has_physical_transport
                || self
                    .node_router
                    .runtime_store()
                    .discovery_origin(&node_id)
                    .is_some_and(|origin| origin.invalidation().is_cancelled())
            {
                continue;
            }
            let Some(connection) = self
                .ssh_registry
                .mark_state_without_event(&connection_id, ConnectionState::Active)
            else {
                continue;
            };
            let _ =
                self.node_router
                    .sync_connection_state(&node_id, &connection, "grace recovered");
            if self
                .node_router
                .node_state(&node_id)
                .is_ok_and(|snapshot| snapshot.state.readiness == NodeReadiness::Ready)
            {
                recovered_node_ids.push(node_id);
            }
        }
        recovered_node_ids
    }

    pub(super) fn apply_grace_expiration(&self, connection_id: &str) {
        if let Some(connection) = self
            .ssh_registry
            .mark_state_without_event(connection_id, ConnectionState::LinkDown)
            && let Some(event) = self
                .node_router
                .sync_connection_state_by_connection_id(&connection, "grace expired")
        {
            self.node_router.emitter().emit(event);
        }
    }

    pub fn cascade_connection_status_to_children(
        &self,
        root_node_id: &NodeId,
        affected_connection_ids: Option<&[String]>,
        state: NodeReadiness,
        reason: String,
    ) -> Vec<NodeId> {
        let connection_state = match state {
            NodeReadiness::Error => ConnectionState::LinkDown,
            NodeReadiness::Disconnected => ConnectionState::Disconnected,
            NodeReadiness::Ready | NodeReadiness::Connecting => return Vec::new(),
        };
        let affected_node_ids = self
            .node_router
            .connection_id_for_node(root_node_id)
            .map(|root_connection_id| {
                affected_connection_ids
                    .map(|connection_ids| connection_ids.to_vec())
                    .unwrap_or_else(|| {
                        self.ssh_registry
                            .descendant_connection_ids(&root_connection_id)
                    })
                    .into_iter()
                    .filter_map(|connection_id| {
                        self.node_router.node_id_for_connection(&connection_id)
                    })
                    .filter(|node_id| node_id != root_node_id)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        for affected_node_id in &affected_node_ids {
            let _ = self.node_router.sync_node_readiness_event(
                affected_node_id,
                state.clone(),
                reason.clone(),
            );
            if let Some(connection_id) = self.node_router.connection_id_for_node(affected_node_id) {
                let _ = self
                    .ssh_registry
                    .mark_state_without_event(&connection_id, connection_state.clone());
            }
        }
        affected_node_ids
    }
}
