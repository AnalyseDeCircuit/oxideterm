use std::collections::{HashMap, HashSet};

use oxideterm_forwarding::{ForwardRule, ForwardStatus, ForwardType, ForwardUpdate};
use oxideterm_public_mcp::{
    ClientRef, DomainRequest, ForwardKind, ForwardRef, NodeRef, PublicToolCall, ToolEnvelope,
    calls::{ForwardPatch, ForwardsOpenArgs},
};
use oxideterm_ssh::NodeId;
use serde::Serialize;
use serde_json::json;
use sha2::{Digest, Sha256};

use super::{
    PublicMcpBackground, PublicMcpForwardRecord, PublicMcpRuntimeHandles, finish_serialized,
    node_lease_for_client,
};
use super::{
    PublicMcpForwardMutation, PublicMcpForwardPort, PublicMcpForwardStopHandoff,
    PublicMcpHostEffect,
};

const PUBLIC_MCP_FORWARD_CAPACITY: usize = 512;
const PUBLIC_MCP_FORWARD_CAPACITY_PER_CLIENT: usize = 128;

#[derive(Serialize)]
struct PublicForwardProjection {
    forward_ref: ForwardRef,
    node_ref: NodeRef,
    kind: &'static str,
    bind_address: String,
    bind_port: u16,
    target_host: Option<String>,
    target_port: Option<u16>,
    status: &'static str,
    description: String,
    persisted: bool,
    created_by_client: bool,
    revision: String,
}

impl PublicMcpBackground {
    pub fn revoke_public_mcp_client_forwards(&self, client_ref: &ClientRef) {
        let records = revoke_client_forwards(&self.runtime_handles, client_ref);
        for record in records {
            let service = self.forwarding_service.clone();
            self.forwarding_runtime.spawn(async move {
                service
                    .public_mcp_revoke_forward(
                        &record.node_id,
                        &record.forward_id,
                        record.persisted,
                    )
                    .await;
            });
        }
    }

    fn node_allows_forwards(&self, node_id: &NodeId) -> bool {
        self.node_router
            .available_node_ssh_tools(node_id)
            .is_some_and(|tools| tools.port_forwarding)
    }

    pub(super) fn handle_public_mcp_forwards_list(&self, request: DomainRequest) {
        let PublicToolCall::ForwardsList(args) = &request.call else {
            return;
        };
        let targets = public_forward_targets(
            &self.runtime_handles,
            &request.client_ref,
            args.node_ref.as_ref(),
        );
        if args.node_ref.is_some() && targets.is_empty() {
            request.finish(ToolEnvelope::failed("The node handle is unavailable"));
            return;
        }
        let include_stopped = args.include_stopped.unwrap_or(true);
        let mut forwards = Vec::new();
        for (node_ref, node_id) in targets {
            if !self.node_allows_forwards(&node_id) {
                continue;
            }
            let rules = self.forwarding_service.public_mcp_rules_for_node(&node_id);
            sync_forward_refs(
                &self.runtime_handles,
                self.forwarding_service.as_ref(),
                &request.client_ref,
                &node_ref,
                &node_id,
                &rules,
            );
            let handles = self.runtime_handles.lock();
            let refs = handles
                .forwards
                .iter()
                .filter(|(_, record)| {
                    record.client_ref == request.client_ref && record.node_id == node_id
                })
                .map(|(id, record)| (record.forward_id.as_str(), (id, record)))
                .collect::<HashMap<_, _>>();
            for rule in rules
                .iter()
                .filter(|rule| include_stopped || rule.status != ForwardStatus::Stopped)
            {
                let Some(&(forward_ref, record)) = refs.get(rule.id.as_str()) else {
                    continue;
                };
                forwards.push(public_forward_projection(forward_ref.clone(), record, rule));
            }
        }
        finish_serialized(request, json!({ "forwards": forwards }));
    }

    pub(super) fn handle_public_mcp_forwards_open(&self, request: DomainRequest) {
        let PublicToolCall::ForwardsOpen(args) = &request.call else {
            return;
        };
        let Some(lease) =
            node_lease_for_client(&self.runtime_handles, &request.client_ref, &args.node_ref)
        else {
            request.finish(ToolEnvelope::failed("The node handle is unavailable"));
            return;
        };
        if !self.node_allows_forwards(&lease.node_id) {
            request.finish(ToolEnvelope::failed(
                "Port forwarding is disabled for this SSH node",
            ));
            return;
        }
        let mut rule = forward_rule_from_open_args(args);
        if let Some(description) = args.description.as_ref() {
            rule.description.clone_from(description);
        }
        let forward_ref = ForwardRef::new();
        {
            let mut handles = self.runtime_handles.lock();
            let client_count = handles
                .forwards
                .values()
                .filter(|record| record.client_ref == request.client_ref)
                .count();
            if handles.forwards.len() >= PUBLIC_MCP_FORWARD_CAPACITY
                || client_count >= PUBLIC_MCP_FORWARD_CAPACITY_PER_CLIENT
            {
                drop(handles);
                request.finish(ToolEnvelope::failed(
                    "The retained forward handle limit has been reached",
                ));
                return;
            }
            handles.forwards.insert(
                forward_ref.clone(),
                PublicMcpForwardRecord {
                    client_ref: request.client_ref.clone(),
                    node_ref: args.node_ref.clone(),
                    node_id: lease.node_id.clone(),
                    owner_connection_id: lease.saved_connection_id.clone(),
                    forward_id: rule.id.clone(),
                    created_by_client: true,
                    persisted: false,
                },
            );
        }

        let service = self.forwarding_service.clone();
        let owner_connection_id = lease.saved_connection_id.clone();
        let check_health = args.check_health.unwrap_or(true);
        let persist = args.persist;
        let node_id = lease.node_id;
        let worker_node_id = node_id.clone();
        let audit_context = request.audit_context.clone();
        let worker = self
            .forwarding_runtime
            .spawn(oxideterm_audit::AuditContext::scope_optional(
                audit_context,
                async move {
                    service
                        .public_mcp_open_forward(
                            &worker_node_id,
                            owner_connection_id.as_deref(),
                            rule,
                            check_health,
                            persist,
                        )
                        .await
                },
            ));
        let host = self.clone();
        self.forwarding_runtime.spawn(async move {
            let result = worker.await;
            host.finish_public_mcp_forward_open(request, forward_ref, node_id, result);
        });
    }

    fn finish_public_mcp_forward_open(
        &self,
        request: DomainRequest,
        forward_ref: ForwardRef,
        node_id: NodeId,
        result: Result<Result<PublicMcpForwardMutation, String>, tokio::task::JoinError>,
    ) {
        let Ok(Ok(mutation)) = result else {
            self.runtime_handles.lock().forwards.remove(&forward_ref);
            request.finish(ToolEnvelope::failed("The forward could not be opened"));
            return;
        };
        if mutation.persisted {
            // Saved forwards are part of both .oxide export and Cloud Sync snapshots.
            let _ = self.effects.send(PublicMcpHostEffect::SavedForwardsChanged);
        }
        let projection = {
            let mut handles = self.runtime_handles.lock();
            handles.forwards.get_mut(&forward_ref).map(|record| {
                record.persisted = mutation.persisted;
                public_forward_projection(forward_ref.clone(), record, &mutation.rule)
            })
        };
        let Some(projection) = projection else {
            let service = self.forwarding_service.clone();
            let forward_id = mutation.rule.id;
            let persisted = mutation.persisted;
            let audit_context = request.audit_context.clone();
            self.forwarding_runtime
                .spawn(oxideterm_audit::AuditContext::scope_optional(
                    audit_context,
                    async move {
                        service
                            .public_mcp_revoke_forward(&node_id, &forward_id, persisted)
                            .await;
                    },
                ));
            request.finish(ToolEnvelope::failed(
                "The forward grant was revoked while opening",
            ));
            return;
        };
        finish_serialized(request, json!({ "forward": projection }));
    }

    pub(super) fn handle_public_mcp_forwards_change(&self, request: DomainRequest) {
        let PublicToolCall::ForwardsChange(args) = &request.call else {
            return;
        };
        let Some(record) = forward_record_for_client(
            &self.runtime_handles,
            &request.client_ref,
            &args.forward_ref,
        ) else {
            request.finish(ToolEnvelope::failed("The forward handle is unavailable"));
            return;
        };
        if !self.node_allows_forwards(&record.node_id) {
            request.finish(ToolEnvelope::failed(
                "Port forwarding is disabled for this SSH node",
            ));
            return;
        }
        let Some(current) = current_forward_rule(self.forwarding_service.as_ref(), &record) else {
            request.finish(ToolEnvelope::failed("The forward no longer exists"));
            return;
        };
        if forward_revision(&current) != args.expected_revision {
            request.finish(ToolEnvelope::failed(
                "The forward changed after the expected revision",
            ));
            return;
        }
        let update = forward_update_from_patch(&args.patch);
        let mut candidate = current.clone();
        candidate.apply_update(update.clone());
        if !forward_rule_is_valid(&candidate) {
            request.finish(ToolEnvelope::failed(
                "The resulting forward definition is invalid",
            ));
            return;
        }

        let service = self.forwarding_service.clone();
        let forward_ref = args.forward_ref.clone();
        let compensation_record = record.clone();
        let original_rule = current.clone();
        let owner_connection_id = record.owner_connection_id.clone();
        let audit_context = request.audit_context.clone();
        let worker = self
            .forwarding_runtime
            .spawn(oxideterm_audit::AuditContext::scope_optional(
                audit_context,
                async move {
                    service
                        .public_mcp_change_forward(
                            &record.node_id,
                            owner_connection_id.as_deref(),
                            &record.forward_id,
                            &current,
                            update,
                            record.persisted,
                        )
                        .await
                },
            ));
        let host = self.clone();
        self.forwarding_runtime.spawn(async move {
            let result = worker.await;
            host.finish_public_mcp_forward_change(
                request,
                forward_ref,
                compensation_record,
                original_rule,
                result,
            );
        });
    }

    fn finish_public_mcp_forward_change(
        &self,
        request: DomainRequest,
        forward_ref: ForwardRef,
        record: PublicMcpForwardRecord,
        original_rule: ForwardRule,
        result: Result<Result<PublicMcpForwardMutation, String>, tokio::task::JoinError>,
    ) {
        let Ok(Ok(mutation)) = result else {
            request.finish(ToolEnvelope::failed("The forward could not be changed"));
            return;
        };
        if mutation.persisted {
            // Persisted rule edits must invalidate the structured sync snapshot after completion.
            let _ = self.effects.send(PublicMcpHostEffect::SavedForwardsChanged);
        }
        let projection = {
            let mut handles = self.runtime_handles.lock();
            handles
                .forwards
                .get_mut(&forward_ref)
                .filter(|live| live.client_ref == request.client_ref)
                .map(|live| {
                    live.persisted |= mutation.persisted;
                    public_forward_projection(forward_ref, live, &mutation.rule)
                })
        };
        let Some(projection) = projection else {
            // A revoked grant must not leave a late edit on an existing UI-owned forward.
            self.compensate_revoked_forward_mutation(
                record,
                original_rule,
                mutation.rule,
                None,
                request.audit_context.clone(),
            );
            request.finish(ToolEnvelope::failed(
                "The forward grant was revoked while changing",
            ));
            return;
        };
        finish_serialized(request, json!({ "forward": projection }));
    }

    pub(super) fn handle_public_mcp_forwards_stop(&self, request: DomainRequest) {
        let PublicToolCall::ForwardsStop(args) = &request.call else {
            return;
        };
        let forward_ref = args.forward_ref.clone();
        self.start_public_mcp_forward_stop(request, forward_ref);
    }

    pub(super) fn handle_public_mcp_forwards_restart(&self, request: DomainRequest) {
        let PublicToolCall::ForwardsRestart(args) = &request.call else {
            return;
        };
        let forward_ref = args.forward_ref.clone();
        let Some(record) =
            forward_record_for_client(&self.runtime_handles, &request.client_ref, &forward_ref)
        else {
            request.finish(ToolEnvelope::failed("The forward handle is unavailable"));
            return;
        };
        if !self.node_allows_forwards(&record.node_id) {
            request.finish(ToolEnvelope::failed(
                "Port forwarding is disabled for this SSH node",
            ));
            return;
        }
        let Some(original_rule) = current_forward_rule(self.forwarding_service.as_ref(), &record)
        else {
            request.finish(ToolEnvelope::failed("The forward no longer exists"));
            return;
        };
        let service = self.forwarding_service.clone();
        let compensation_record = record.clone();
        let owner_connection_id = record.owner_connection_id.clone();
        let audit_context = request.audit_context.clone();
        let worker = self
            .forwarding_runtime
            .spawn(oxideterm_audit::AuditContext::scope_optional(
                audit_context,
                async move {
                    service
                        .public_mcp_restart_forward(
                            &record.node_id,
                            owner_connection_id.as_deref(),
                            &record.forward_id,
                            record.persisted,
                        )
                        .await
                },
            ));
        let host = self.clone();
        self.forwarding_runtime.spawn(async move {
            let result = worker.await;
            host.finish_public_mcp_forward_restart(
                request,
                forward_ref,
                compensation_record,
                original_rule,
                result,
            );
        });
    }

    fn finish_public_mcp_forward_restart(
        &self,
        request: DomainRequest,
        forward_ref: ForwardRef,
        record: PublicMcpForwardRecord,
        original_rule: ForwardRule,
        result: Result<Result<PublicMcpForwardMutation, String>, tokio::task::JoinError>,
    ) {
        let Ok(Ok(mutation)) = result else {
            request.finish(ToolEnvelope::failed("The forward could not be restarted"));
            return;
        };
        if mutation.persisted {
            // Restart updates the saved auto-start projection for persisted forwards.
            let _ = self.effects.send(PublicMcpHostEffect::SavedForwardsChanged);
        }
        let handles = self.runtime_handles.lock();
        let Some(live) = handles
            .forwards
            .get(&forward_ref)
            .filter(|live| live.client_ref == request.client_ref)
        else {
            drop(handles);
            // Restart begins from a stopped rule, so compensation restores that exact state.
            self.compensate_revoked_forward_mutation(
                record,
                original_rule,
                mutation.rule,
                None,
                request.audit_context.clone(),
            );
            request.finish(ToolEnvelope::failed(
                "The forward grant was revoked during the operation",
            ));
            return;
        };
        let projection = public_forward_projection(forward_ref, live, &mutation.rule);
        drop(handles);
        finish_serialized(request, json!({ "forward": projection }));
    }

    fn compensate_revoked_forward_mutation(
        &self,
        record: PublicMcpForwardRecord,
        original_rule: ForwardRule,
        revoked_rule: ForwardRule,
        stop_handoff: Option<PublicMcpForwardStopHandoff>,
        audit_context: Option<oxideterm_audit::AuditContext>,
    ) {
        let service = self.forwarding_service.clone();
        let persisted = record.persisted;
        let worker = self
            .forwarding_runtime
            .spawn(oxideterm_audit::AuditContext::scope_optional(
                audit_context,
                async move {
                    service
                        .public_mcp_restore_forward_after_revocation(
                            &record.node_id,
                            record.owner_connection_id.as_deref(),
                            &original_rule,
                            &revoked_rule,
                            stop_handoff.as_ref(),
                            record.created_by_client,
                            persisted,
                        )
                        .await
                },
            ));
        let effects = self.effects.clone();
        self.forwarding_runtime.spawn(async move {
            if worker.await.is_ok_and(|result| result) && persisted {
                let _ = effects.send(PublicMcpHostEffect::SavedForwardsChanged);
            }
        });
    }

    fn start_public_mcp_forward_stop(&self, request: DomainRequest, forward_ref: ForwardRef) {
        let Some(record) =
            forward_record_for_client(&self.runtime_handles, &request.client_ref, &forward_ref)
        else {
            request.finish(ToolEnvelope::failed("The forward handle is unavailable"));
            return;
        };
        let Some(original_rule) = current_forward_rule(self.forwarding_service.as_ref(), &record)
        else {
            request.finish(ToolEnvelope::failed("The forward no longer exists"));
            return;
        };
        let host = self.clone();
        let service = self.forwarding_service.clone();
        let handles = self.runtime_handles.clone();
        let owner_connection_id = record.owner_connection_id.clone();
        let audit_context = request.audit_context.clone();
        self.forwarding_runtime
            .spawn(oxideterm_audit::AuditContext::scope_optional(
                audit_context,
                async move {
                    let result = service
                        .public_mcp_stop_forward(
                            &record.node_id,
                            owner_connection_id.as_deref(),
                            &record.forward_id,
                        )
                        .await;
                    match result {
                        Ok((rule, stop_handoff)) => {
                            let handles = handles.lock();
                            let Some(live) = handles
                                .forwards
                                .get(&forward_ref)
                                .filter(|live| live.client_ref == request.client_ref)
                            else {
                                drop(handles);
                                if !record.created_by_client {
                                    host.compensate_revoked_forward_mutation(
                                        record,
                                        original_rule,
                                        rule,
                                        Some(stop_handoff),
                                        request.audit_context.clone(),
                                    );
                                }
                                request.finish(ToolEnvelope::failed(
                                    "The forward grant was revoked during the operation",
                                ));
                                return;
                            };
                            let projection = public_forward_projection(forward_ref, live, &rule);
                            drop(handles);
                            finish_serialized(request, json!({ "forward": projection }));
                        }
                        Err(_) => {
                            request.finish(ToolEnvelope::failed("The forward could not be stopped"))
                        }
                    }
                },
            ));
    }

    pub(super) fn handle_public_mcp_forwards_remove(&self, request: DomainRequest) {
        let PublicToolCall::ForwardsRemove(args) = &request.call else {
            return;
        };
        let Some(record) = forward_record_for_client(
            &self.runtime_handles,
            &request.client_ref,
            &args.forward_ref,
        ) else {
            request.finish(ToolEnvelope::failed("The forward handle is unavailable"));
            return;
        };
        let service = self.forwarding_service.clone();
        let handles = self.runtime_handles.clone();
        let owner_connection_id = record.owner_connection_id.clone();
        let remove_saved = args.remove_saved;
        let node_id = record.node_id.clone();
        let forward_id = record.forward_id.clone();
        let audit_context = request.audit_context.clone();
        let worker = self
            .forwarding_runtime
            .spawn(oxideterm_audit::AuditContext::scope_optional(
                audit_context,
                async move {
                    service
                        .public_mcp_remove_forward(
                            &node_id,
                            owner_connection_id.as_deref(),
                            &forward_id,
                            remove_saved,
                        )
                        .await
                },
            ));
        let effects = self.effects.clone();
        self.forwarding_runtime.spawn(async move {
            let result = worker.await;
            let Ok(Ok(saved_removed)) = result else {
                request.finish(ToolEnvelope::failed("The forward could not be removed"));
                return;
            };
            invalidate_forward_records(&handles, &record.node_id, &record.forward_id);
            if saved_removed {
                // Removing a persisted rule changes both export and Cloud Sync contents.
                let _ = effects.send(PublicMcpHostEffect::SavedForwardsChanged);
            }
            finish_serialized(
                request,
                json!({ "removed": true, "saved_definition_removed": saved_removed }),
            );
        });
    }

    pub(super) fn handle_public_mcp_forwards_metrics(&self, request: DomainRequest) {
        let PublicToolCall::ForwardsMetrics(args) = &request.call else {
            return;
        };
        let Some(record) = forward_record_for_client(
            &self.runtime_handles,
            &request.client_ref,
            &args.forward_ref,
        ) else {
            request.finish(ToolEnvelope::failed("The forward handle is unavailable"));
            return;
        };
        if !self.node_allows_forwards(&record.node_id) {
            request.finish(ToolEnvelope::failed(
                "Port forwarding is disabled for this SSH node",
            ));
            return;
        }
        match self
            .forwarding_service
            .public_mcp_forward_stats(&record.node_id, &record.forward_id)
        {
            Ok(stats) => finish_serialized(request, json!({ "metrics": stats })),
            Err(_) => request.finish(ToolEnvelope::failed("Forward metrics are unavailable")),
        }
    }

    pub(super) fn handle_public_mcp_forwards_discover_ports(&self, request: DomainRequest) {
        let PublicToolCall::ForwardsDiscoverPorts(args) = &request.call else {
            return;
        };
        let Some(lease) =
            node_lease_for_client(&self.runtime_handles, &request.client_ref, &args.node_ref)
        else {
            request.finish(ToolEnvelope::failed("The node handle is unavailable"));
            return;
        };
        if !self.node_allows_forwards(&lease.node_id) {
            request.finish(ToolEnvelope::failed(
                "Port forwarding is disabled for this SSH node",
            ));
            return;
        }
        let service = self.forwarding_service.clone();
        let audit_context = request.audit_context.clone();
        self.forwarding_runtime
            .spawn(oxideterm_audit::AuditContext::scope_optional(
                audit_context,
                async move {
                    match service
                        .public_mcp_discover_ports(
                            &lease.node_id,
                            lease.saved_connection_id.as_deref(),
                        )
                        .await
                    {
                        Ok(snapshot) => finish_serialized(
                            request,
                            json!({
                                "has_scanned": snapshot.has_scanned,
                                "new_ports": snapshot.new_ports,
                                "closed_ports": snapshot.closed_ports,
                                "all_ports": snapshot.all_ports,
                            }),
                        ),
                        Err(_) => request.finish(ToolEnvelope::failed(
                            "Remote listening ports could not be discovered",
                        )),
                    }
                },
            ));
    }
}

pub(super) fn revoke_client_forwards(
    handles: &std::sync::Arc<parking_lot::Mutex<PublicMcpRuntimeHandles>>,
    client_ref: &ClientRef,
) -> Vec<PublicMcpForwardRecord> {
    let mut handles = handles.lock();
    let owned = handles
        .forwards
        .values()
        .filter(|record| record.client_ref == *client_ref && record.created_by_client)
        .cloned()
        .collect::<Vec<_>>();
    let owned_keys = owned
        .iter()
        .map(|record| (record.node_id.clone(), record.forward_id.clone()))
        .collect::<HashSet<_>>();
    handles.forwards.retain(|_, record| {
        record.client_ref != *client_ref
            && !owned_keys.contains(&(record.node_id.clone(), record.forward_id.clone()))
    });
    owned
}

pub(super) fn invalidate_for_disconnected_nodes(
    handles: &mut PublicMcpRuntimeHandles,
    disconnected: &[NodeId],
) {
    handles
        .forwards
        .retain(|_, record| !disconnected.contains(&record.node_id));
}

fn public_forward_targets(
    handles: &std::sync::Arc<parking_lot::Mutex<PublicMcpRuntimeHandles>>,
    client_ref: &ClientRef,
    requested_node_ref: Option<&NodeRef>,
) -> Vec<(NodeRef, NodeId)> {
    let handles = handles.lock();
    let mut targets = HashMap::<NodeRef, NodeId>::new();
    for (node_ref, lease) in &handles.nodes {
        if lease.client_ref == *client_ref {
            targets.insert(node_ref.clone(), lease.node_id.clone());
        }
    }
    for record in handles
        .forwards
        .values()
        .filter(|record| record.client_ref == *client_ref)
    {
        targets
            .entry(record.node_ref.clone())
            .or_insert_with(|| record.node_id.clone());
    }
    if let Some(requested_node_ref) = requested_node_ref {
        return targets
            .remove(requested_node_ref)
            .map(|node_id| vec![(requested_node_ref.clone(), node_id)])
            .unwrap_or_default();
    }
    targets.into_iter().collect()
}

fn sync_forward_refs(
    handles: &std::sync::Arc<parking_lot::Mutex<PublicMcpRuntimeHandles>>,
    service: &dyn PublicMcpForwardPort,
    client_ref: &ClientRef,
    node_ref: &NodeRef,
    node_id: &NodeId,
    rules: &[ForwardRule],
) {
    let live_ids = rules
        .iter()
        .map(|rule| rule.id.as_str())
        .collect::<HashSet<_>>();
    let mut missing = live_ids.clone();
    {
        let locked = handles.lock();
        for record in locked.forwards.values() {
            if record.client_ref == *client_ref && record.node_id == *node_id {
                missing.remove(record.forward_id.as_str());
            }
        }
    }
    let mut owners = if missing.is_empty() {
        HashMap::new()
    } else {
        service.public_mcp_saved_owners(&missing)
    };
    let mut handles = handles.lock();
    let mut client_count = 0;
    handles.forwards.retain(|_, record| {
        if record.client_ref == *client_ref {
            if record.node_id == *node_id {
                if !live_ids.contains(record.forward_id.as_str()) {
                    return false;
                }
                missing.remove(record.forward_id.as_str());
            }
            client_count += 1;
        }
        true
    });
    for rule in rules {
        if missing.remove(rule.id.as_str()) {
            if handles.forwards.len() >= PUBLIC_MCP_FORWARD_CAPACITY
                || client_count >= PUBLIC_MCP_FORWARD_CAPACITY_PER_CLIENT
            {
                break;
            }
            client_count += 1;
            let owner_connection_id = owners.remove(&rule.id);
            handles.forwards.insert(
                ForwardRef::new(),
                PublicMcpForwardRecord {
                    client_ref: client_ref.clone(),
                    node_ref: node_ref.clone(),
                    node_id: node_id.clone(),
                    persisted: owner_connection_id.is_some(),
                    owner_connection_id,
                    forward_id: rule.id.clone(),
                    created_by_client: false,
                },
            );
        }
    }
}

fn forward_record_for_client(
    handles: &std::sync::Arc<parking_lot::Mutex<PublicMcpRuntimeHandles>>,
    client_ref: &ClientRef,
    forward_ref: &ForwardRef,
) -> Option<PublicMcpForwardRecord> {
    handles
        .lock()
        .forwards
        .get(forward_ref)
        .filter(|record| record.client_ref == *client_ref)
        .cloned()
}

fn current_forward_rule(
    service: &dyn PublicMcpForwardPort,
    record: &PublicMcpForwardRecord,
) -> Option<ForwardRule> {
    service
        .public_mcp_rules_for_node(&record.node_id)
        .into_iter()
        .find(|rule| rule.id == record.forward_id)
}

fn invalidate_forward_records(
    handles: &std::sync::Arc<parking_lot::Mutex<PublicMcpRuntimeHandles>>,
    node_id: &NodeId,
    forward_id: &str,
) {
    handles
        .lock()
        .forwards
        .retain(|_, record| record.node_id != *node_id || record.forward_id != forward_id);
}

fn forward_rule_from_open_args(args: &ForwardsOpenArgs) -> ForwardRule {
    match args.kind {
        ForwardKind::Local => ForwardRule::local(
            &args.bind_address,
            args.bind_port,
            args.target_host.as_deref().unwrap_or_default(),
            args.target_port.unwrap_or_default(),
        ),
        ForwardKind::Remote => ForwardRule::remote(
            &args.bind_address,
            args.bind_port,
            args.target_host.as_deref().unwrap_or_default(),
            args.target_port.unwrap_or_default(),
        ),
        ForwardKind::Dynamic => ForwardRule::dynamic(&args.bind_address, args.bind_port),
    }
}

fn forward_update_from_patch(patch: &ForwardPatch) -> ForwardUpdate {
    ForwardUpdate {
        forward_type: patch.kind.map(forward_type_from_public_kind),
        bind_address: patch.bind_address.clone(),
        bind_port: patch.bind_port,
        target_host: patch.target_host.clone(),
        target_port: patch.target_port,
        description: patch.description.clone(),
    }
}

fn forward_type_from_public_kind(kind: ForwardKind) -> ForwardType {
    match kind {
        ForwardKind::Local => ForwardType::Local,
        ForwardKind::Remote => ForwardType::Remote,
        ForwardKind::Dynamic => ForwardType::Dynamic,
    }
}

fn forward_rule_is_valid(rule: &ForwardRule) -> bool {
    !rule.bind_address.trim().is_empty()
        && match rule.forward_type {
            ForwardType::Local | ForwardType::Remote => {
                !rule.target_host.trim().is_empty() && rule.target_port > 0
            }
            ForwardType::Dynamic => true,
        }
}

fn public_forward_projection(
    forward_ref: ForwardRef,
    record: &PublicMcpForwardRecord,
    rule: &ForwardRule,
) -> PublicForwardProjection {
    let dynamic = rule.forward_type == ForwardType::Dynamic;
    PublicForwardProjection {
        forward_ref,
        node_ref: record.node_ref.clone(),
        kind: public_forward_kind(rule.forward_type),
        bind_address: rule.bind_address.clone(),
        bind_port: rule.bind_port,
        target_host: (!dynamic).then(|| rule.target_host.clone()),
        target_port: (!dynamic).then_some(rule.target_port),
        status: public_forward_status(&rule.status),
        description: rule.description.clone(),
        persisted: record.persisted,
        created_by_client: record.created_by_client,
        revision: forward_revision(rule),
    }
}

fn public_forward_kind(kind: ForwardType) -> &'static str {
    match kind {
        ForwardType::Local => "local",
        ForwardType::Remote => "remote",
        ForwardType::Dynamic => "dynamic",
    }
}

fn public_forward_status(status: &ForwardStatus) -> &'static str {
    match status {
        ForwardStatus::Starting => "starting",
        ForwardStatus::Active => "active",
        ForwardStatus::Stopped => "stopped",
        ForwardStatus::Error => "error",
        ForwardStatus::Suspended => "suspended",
    }
}

fn forward_revision(rule: &ForwardRule) -> String {
    let mut digest = Sha256::new();
    digest.update(public_forward_kind(rule.forward_type).as_bytes());
    digest.update([0]);
    digest.update(rule.bind_address.as_bytes());
    digest.update(rule.bind_port.to_be_bytes());
    digest.update(rule.target_host.as_bytes());
    digest.update(rule.target_port.to_be_bytes());
    digest.update(public_forward_status(&rule.status).as_bytes());
    digest.update(rule.description.as_bytes());
    format!("rev_{:x}", digest.finalize())
}
