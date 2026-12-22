use super::*;
use oxideterm_ssh::{ConnectionChainProgress, ConnectionTraceStage, ConnectionTraceStatus};
use tokio::sync::watch;

const SYNC_WAIT: Duration = Duration::from_secs(30);
const BACKGROUND_WAIT: Duration = Duration::from_secs(5 * 60);

type Progress = watch::Receiver<ConnectionChainProgress>;

#[derive(Clone)]
pub(crate) struct NodeConnect {
    node_ref: NodeRef,
    state: ConnectState,
    finished_at: Option<Instant>,
}

#[derive(Clone)]
enum ConnectState {
    Pending {
        progress: Option<Progress>,
        cancel: CancellationToken,
    },
    Ready {
        delivered: bool,
    },
    Failed(String),
    Cancelled,
}

impl NodeConnect {
    fn finish(&mut self, state: ConnectState) {
        self.state = state;
        self.finished_at = Some(Instant::now());
    }

    fn unclaimed(&self) -> bool {
        !matches!(self.state, ConnectState::Ready { delivered: true })
    }
}

impl PublicMcpRuntimeHandles {
    // Operation retirement must not release a lease already handed to a client.
    fn prune_node_operations(&mut self, remove: impl Fn(&ClientRef, &NodeConnect) -> bool) {
        self.operations.retain(|_, record| {
            let PublicMcpOperationTarget::NodeConnect(op) = &record.target else {
                return true;
            };
            if !remove(&record.client_ref, op) {
                return true;
            }
            if let ConnectState::Pending { cancel, .. } = &op.state {
                cancel.cancel();
            }
            if op.unclaimed() {
                self.nodes.remove(&op.node_ref);
            }
            false
        });
    }

    pub(crate) fn remove_node_operations(&mut self, remove: impl Fn(&ClientRef, &NodeRef) -> bool) {
        self.prune_node_operations(|client, op| remove(client, &op.node_ref));
    }

    pub(crate) fn expire_node_operations(&mut self) {
        self.prune_node_operations(|_, op| {
            op.finished_at
                .is_some_and(|at| at.elapsed() >= PUBLIC_MCP_COMMAND_RETENTION)
        });
    }

    fn node_connect_mut(&mut self, id: &OperationRef) -> Option<&mut NodeConnect> {
        match &mut self.operations.get_mut(id)?.target {
            PublicMcpOperationTarget::NodeConnect(op) => Some(op),
            _ => None,
        }
    }

    pub(crate) fn cancel_node_connect(&mut self, id: &OperationRef) -> bool {
        let Some(op) = self.node_connect_mut(id) else {
            return false;
        };
        let ConnectState::Pending { cancel, .. } = &op.state else {
            return false;
        };
        cancel.cancel();
        let node = op.node_ref.clone();
        op.finish(ConnectState::Cancelled);
        self.nodes.remove(&node);
        true
    }

    pub(crate) fn node_connect_projection(
        &mut self,
        id: &OperationRef,
    ) -> Option<serde_json::Value> {
        let op = self.node_connect_mut(id)?;
        let mut result = json!({"operation_ref":id, "kind":"node_connect","cancellable":false});
        let stage = match &mut op.state {
            ConnectState::Pending { progress, .. } => {
                result["cancellable"] = json!(true);
                match progress.as_ref().map(|rx| *rx.borrow()) {
                    Some(step) => {
                        result["hop"] = json!(step.hop);
                        match step.stage {
                            ConnectionTraceStage::Queued => "queued",
                            ConnectionTraceStage::Authentication
                            | ConnectionTraceStage::KerberosCredentials
                            | ConnectionTraceStage::GssapiExchange
                            | ConnectionTraceStage::FallbackAuthentication => "authenticating",
                            _ => "connecting",
                        }
                    }
                    None => "connecting",
                }
            }
            ConnectState::Ready { delivered } => {
                *delivered = true;
                result["node_ref"] = json!(op.node_ref);
                "ready"
            }
            ConnectState::Failed(message) => {
                result["error"] = json!(message);
                "failed"
            }
            ConnectState::Cancelled => "cancelled",
        };
        result["stage"] = json!(stage);
        Some(result)
    }

    fn begin_node_connect(
        &mut self,
        client: &ClientRef,
        node_ref: &NodeRef,
        progress: Option<Progress>,
        cancel: CancellationToken,
    ) -> Result<OperationRef, &'static str> {
        self.expire_node_operations();
        let retained = self
            .operations
            .values()
            .filter(|record| matches!(record.target, PublicMcpOperationTarget::NodeConnect(_)));
        if retained.clone().count() >= PUBLIC_MCP_COMMAND_CAPACITY
            || retained
                .filter(|record| &record.client_ref == client)
                .count()
                >= PUBLIC_MCP_COMMAND_CAPACITY_PER_CLIENT
        {
            return Err("The retained node operation limit has been reached");
        }
        let id = OperationRef::new();
        self.operations.insert(
            id.clone(),
            PublicMcpOperationRecord {
                client_ref: client.clone(),
                owner_group: ToolGroup::NodeSession,
                target: PublicMcpOperationTarget::NodeConnect(NodeConnect {
                    node_ref: node_ref.clone(),
                    state: ConnectState::Pending { progress, cancel },
                    finished_at: None,
                }),
            },
        );
        Ok(id)
    }
}

enum Delivery {
    Synchronous(DomainRequest),
    Background(OperationRef),
}

impl PublicMcpBackground {
    pub fn acquire_node_lease(
        &self,
        request: DomainRequest,
        node_id: NodeId,
        connection_id: String,
        chain: Option<Progress>,
    ) {
        let node_ref = NodeRef::new();
        let lease = PublicMcpNodeRegistration {
            client_ref: request.client_ref.clone(),
            node_id: node_id.clone(),
            saved_connection_id: Some(connection_id),
            connection: None,
        };
        let mut handles = self.runtime_handles.lock();
        if request.is_cancelled() {
            return;
        }
        if !handles.reserve_node(node_ref.clone(), lease) {
            request.finish(ToolEnvelope::failed(
                "The retained SSH node lease limit has been reached",
            ));
            return;
        }
        // A bound target can still be waiting on the outcome of a newly started jump chain.
        let ready = handles.nodes.get_mut(&node_ref).is_some_and(|lease| {
            lease
                .bind_ready_connection(&self.node_router, &node_ref)
                .is_ok()
        });
        if ready
            && chain
                .as_ref()
                .is_none_or(|rx| rx.borrow().status == ConnectionTraceStatus::Ready)
        {
            finish_serialized(request, json!({"node_ref":node_ref,"state":"ready"}));
            return;
        }
        let cancel = request.cancellation_token();
        let audit_context = request.audit_context.clone();
        let (delivery, budget) = if matches!(&request.call, PublicToolCall::ConnectNode(args) if args.background)
        {
            let id = match handles.begin_node_connect(
                &request.client_ref,
                &node_ref,
                chain.clone(),
                cancel.clone(),
            ) {
                Ok(id) => id,
                Err(error) => {
                    handles.nodes.remove(&node_ref);
                    request.finish(ToolEnvelope::failed(error));
                    return;
                }
            };
            finish_serialized(request, json!({"operation_ref":id,"stage":"queued"}));
            (Delivery::Background(id), BACKGROUND_WAIT)
        } else {
            (Delivery::Synchronous(request), SYNC_WAIT)
        };
        drop(handles);
        let router = self.node_router.clone();
        let handles = self.runtime_handles.clone();
        self.forwarding_runtime.spawn(oxideterm_audit::AuditContext::scope_optional(
            audit_context,
            async move {
                let acquired = tokio::select! {
                    biased;
                    _ = cancel.cancelled() => None,
                    result = acquire_ready_target(&router, &node_id,
                        ConnectionConsumer::PublicMcp(format!("connecting:{node_ref}")), budget, chain) => Some(result),
                };
                let mut handles = handles.lock();
                let Some(acquired) = acquired.filter(|_| !cancel.is_cancelled()) else {
                    handles.nodes.remove(&node_ref);
                    if let Delivery::Background(id) = &delivery {
                        handles.cancel_node_connect(id);
                    }
                    return;
                };
                // Keep the handoff alive until registration has acquired its own consumer.
                let result = acquired.and_then(|_handoff| {
                    handles.nodes.get_mut(&node_ref)
                        .ok_or_else(|| "The MCP client was revoked while connecting".to_owned())?
                        .bind_ready_connection(&router, &node_ref)
                        .map_err(|_| "The SSH node did not become ready".to_owned())
                });
                if result.is_err() {
                    handles.nodes.remove(&node_ref);
                }
                match delivery {
                    Delivery::Synchronous(request) => match result {
                        Ok(()) => finish_serialized(request, json!({"node_ref":node_ref,"state":"ready"})),
                        Err(error) => request.finish(ToolEnvelope::failed(error)),
                    },
                    Delivery::Background(id) => {
                        if let Some(op) = handles.node_connect_mut(&id) {
                            op.finish(match result {
                                Ok(()) => ConnectState::Ready {delivered:false},
                                Err(error) => ConnectState::Failed(error),
                            });
                        }
                    }
                }
            }
        ));
    }
}

async fn acquire_ready_target(
    router: &NodeRouter,
    target: &NodeId,
    consumer: ConnectionConsumer,
    budget: Duration,
    chain: Option<Progress>,
) -> Result<oxideterm_ssh::ConnectionConsumerLease, String> {
    let Some(mut progress) = chain else {
        return router
            .lease_connection_wait(target, consumer, budget)
            .await
            .map_err(|_| "The SSH node did not become ready".to_owned());
    };
    let deadline = tokio::time::Instant::now() + budget;
    loop {
        let step = *progress.borrow_and_update();
        // Only the ordinal and the typed stage may cross the public boundary.
        let failure = |reason| format!("SSH hop {} {reason} during {:?}", step.hop, step.stage);
        match step.status {
            ConnectionTraceStatus::Ready => {
                return tokio::time::timeout_at(
                    deadline,
                    router.lease_connection_wait(
                        target,
                        consumer,
                        deadline.saturating_duration_since(tokio::time::Instant::now()),
                    ),
                )
                .await
                .map_err(|_| format!("SSH hop {} timed out acquiring the target lease", step.hop))?
                .map_err(|_| format!("SSH hop {} failed acquiring the target lease", step.hop));
            }
            ConnectionTraceStatus::Failed => return Err(failure("failed")),
            ConnectionTraceStatus::Cancelled => return Err(failure("was cancelled")),
            ConnectionTraceStatus::Running => {}
        }
        tokio::time::timeout_at(deadline, progress.changed())
            .await
            .map_err(|_| failure("timed out"))?
            .map_err(|_| failure("was interrupted"))?;
    }
}
