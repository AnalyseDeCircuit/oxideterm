use super::*;
use oxideterm_public_mcp::TerminalOpenSource;

#[derive(Clone)]
pub struct DiscoveryTerminalOpen {
    pub client: ClientRef,
    pub target: DiscoveredTargetBinding,
    pub title: Option<String>,
    pub grid: (u16, u16),
    pub cancel_transport: CancellationToken,
    finished: CancellationToken,
    state: Arc<Mutex<OpenState>>,
}

struct OpenState {
    stage: &'static str,
    instance: Option<String>,
    session: Option<TerminalSessionId>,
    backend: Option<(
        std::sync::Weak<Mutex<oxideterm_terminal::TerminalSession>>,
        u64,
    )>,
    needs_node: bool,
    terminal: Option<TerminalRef>,
    error: Option<&'static str>,
}

impl DiscoveryTerminalOpen {
    pub(crate) fn new(
        client: ClientRef,
        target: DiscoveredTargetBinding,
        title: Option<String>,
        grid: (u16, u16),
    ) -> Self {
        Self {
            client,
            target,
            title,
            grid,
            cancel_transport: Default::default(),
            finished: Default::default(),
            state: Arc::new(Mutex::new(OpenState {
                stage: "preparing",
                instance: None,
                session: None,
                backend: None,
                needs_node: false,
                terminal: None,
                error: None,
            })),
        }
    }
    pub fn bind_instance(&self, id: String) {
        self.state.lock().instance = Some(id);
    }
    pub fn instance(&self) -> Option<String> {
        self.state.lock().instance.clone()
    }
    pub fn session(&self) -> Option<TerminalSessionId> {
        self.state.lock().session
    }
    pub fn set_session(
        &self,
        session: TerminalSessionId,
        backend: &Arc<Mutex<oxideterm_terminal::TerminalSession>>,
    ) {
        let identity = backend.lock().backend_generation();
        let mut state = self.state.lock();
        state.session = Some(session);
        state.backend = Some((Arc::downgrade(backend), identity));
    }
    pub fn owns_backend(&self, backend: &Arc<Mutex<oxideterm_terminal::TerminalSession>>) -> bool {
        let identity = backend.lock().backend_generation();
        self.state
            .lock()
            .backend
            .as_ref()
            .is_some_and(|(original, id)| {
                original.ptr_eq(&Arc::downgrade(backend)) && *id == identity
            })
    }
    pub fn is_finished(&self) -> bool {
        self.finished.is_cancelled()
    }
    pub async fn wait_finished(&self) {
        self.finished.cancelled().await;
    }
    pub fn set_stage(&self, stage: &'static str) {
        let mut state = self.state.lock();
        if !self.is_finished() {
            state.stage = stage;
        }
    }
    pub fn require_ssh(&self, service: &PublicMcpState) -> bool {
        let mut state = self.state.lock();
        if self.is_finished() {
            return false;
        }
        if !service.clients.get(&self.client).is_some_and(|c| {
            c.enabled
                && c.tool_groups.contains(&ToolGroup::TerminalSession)
                && c.tool_groups.contains(&ToolGroup::NodeSession)
        }) {
            state.stage = "failed";
            state.error = Some("SSH node access is required for this discovery target");
            self.cancel_transport.cancel();
            self.finished.cancel();
            return false;
        }
        state.needs_node = true;
        true
    }
    pub(crate) fn needs_node(&self) -> bool {
        self.state.lock().needs_node
    }
    pub(crate) fn permitted(&self, service: &PublicMcpState) -> bool {
        let ssh = self.state.lock().needs_node;
        service.clients.get(&self.client).is_some_and(|c| {
            c.enabled
                && c.tool_groups.contains(&ToolGroup::TerminalSession)
                && (!ssh || c.tool_groups.contains(&ToolGroup::NodeSession))
        })
    }
    /// A provider may take time to start its local PTY before publishing the new handle.
    pub fn pty_delivery_authority(&self, service: &PublicMcpState) -> Result<(), &'static str> {
        self.delivery_authority(service, false)
    }

    fn delivery_authority(&self, service: &PublicMcpState, ssh: bool) -> Result<(), &'static str> {
        if !service.clients.get(&self.client).is_some_and(|client| {
            client.enabled
                && client.tool_groups.contains(&ToolGroup::TerminalSession)
                && (!ssh || client.tool_groups.contains(&ToolGroup::NodeSession))
        }) {
            Err("The terminal could not be delivered with the current authorization")
        } else if !self.target.is_current() {
            Err("The discovery target is no longer available")
        } else {
            Ok(())
        }
    }

    pub fn finish(
        &self,
        service: &PublicMcpState,
        register: impl FnOnce() -> Result<TerminalRef, &'static str>,
    ) -> bool {
        let mut state = self.state.lock();
        if self.is_finished() {
            return false;
        }
        let result = self
            .delivery_authority(service, state.needs_node)
            .and_then(|()| register());
        let success = result.is_ok();
        match result {
            Ok(terminal) => {
                state.terminal = Some(terminal);
                state.stage = "completed";
            }
            Err(error) => {
                state.error = Some(error);
                state.stage = "failed";
                self.cancel_transport.cancel();
            }
        }
        self.finished.cancel();
        success
    }
    fn end(&self, stage: &'static str, error: Option<&'static str>) -> bool {
        let mut state = self.state.lock();
        if self.is_finished() {
            return false;
        }
        state.stage = stage;
        state.error = error;
        self.cancel_transport.cancel();
        self.finished.cancel();
        true
    }
    pub fn fail(&self, error: &'static str) {
        self.end("failed", Some(error));
    }
    pub fn cancel(&self) -> bool {
        self.end("cancelled", None)
    }
    pub(crate) fn projection(
        &self,
        id: &OperationRef,
        service: &PublicMcpState,
    ) -> Option<serde_json::Value> {
        if !self.permitted(service) {
            return None;
        }
        let state = self.state.lock();
        Some(
            json!({"operation_ref":id, "kind":"discovery_open","stage":state.stage,"terminal_ref":state.terminal,
            "error":state.error,"cancellable":!self.is_finished()}),
        )
    }
}

impl oxideterm_discovery::DiscoveryOpenObserver for DiscoveryTerminalOpen {
    fn abandoned(&self) {
        self.fail("The discovery SSH connection ended before a terminal was created");
    }
    fn prompt_busy(&self) {
        self.fail("The workspace is busy with another prompt");
    }
}

impl PublicMcpHost {
    pub fn begin_discovery_open(
        &self,
        request: DomainRequest,
        runtime: &tokio::runtime::Handle,
    ) -> Option<DiscoveryTerminalOpen> {
        if request.is_cancelled() {
            return None;
        }
        let client = request.client_ref.clone();
        if !request.was_approved_in_app()
            || !self
                .state
                .clients
                .get(&client)
                .is_some_and(|c| c.enabled && c.tool_groups.contains(&ToolGroup::TerminalSession))
        {
            request.finish(ToolEnvelope::failed(
                "Discovery opens require interactive approval",
            ));
            return None;
        }
        let PublicToolCall::OpenTerminal(args) = &request.call else {
            request.finish(ToolEnvelope::failed(
                "A discovery terminal request is required",
            ));
            return None;
        };
        let TerminalOpenSource::Discovery { target_ref } = &args.source else {
            request.finish(ToolEnvelope::failed(
                "A discovery terminal source is required",
            ));
            return None;
        };
        let Some(binding) = self.resolve_discovery_target(&client, target_ref) else {
            request.finish(ToolEnvelope::failed(
                "The discovery target changed or is unavailable",
            ));
            return None;
        };
        let op = DiscoveryTerminalOpen::new(
            client.clone(),
            binding,
            args.title.clone(),
            (args.cols, args.rows),
        );
        let id = OperationRef::new();
        let mut handles = self.runtime_handles.lock();
        let retained = handles
            .operations
            .values()
            .filter(|r| matches!(r.target, PublicMcpOperationTarget::Discovery(_)));
        if retained.clone().count() >= PUBLIC_MCP_COMMAND_CAPACITY
            || retained.filter(|r| r.client_ref == client).count()
                >= PUBLIC_MCP_COMMAND_CAPACITY_PER_CLIENT
        {
            request.finish(ToolEnvelope::failed(
                "The retained discovery operation limit has been reached",
            ));
            return None;
        }
        handles.operations.insert(
            id.clone(),
            PublicMcpOperationRecord {
                client_ref: client,
                owner_group: ToolGroup::TerminalSession,
                target: PublicMcpOperationTarget::Discovery(op.clone()),
            },
        );
        drop(handles);
        let deadline = op.clone();
        let cleanup = Arc::downgrade(&self.runtime_handles);
        let expiry_id = id.clone();
        runtime.spawn(async move {
            tokio::select! {
                _ = deadline.finished.cancelled() => {},
                _ = tokio::time::sleep(PUBLIC_MCP_COMMAND_TIMEOUT) => { deadline.end("expired",None); },
            }
            drop(deadline);
            tokio::time::sleep(PUBLIC_MCP_COMMAND_RETENTION).await;
            if let Some(handles) = cleanup.upgrade() { handles.lock().operations.remove(&expiry_id); }
        });
        finish_serialized(request, json!({"operation_ref":id,"stage":"preparing"}));
        Some(op)
    }

    pub fn discovery_open_for_instance(&self, instance: &str) -> Option<DiscoveryTerminalOpen> {
        self.runtime_handles
            .lock()
            .operations
            .values()
            .find_map(|r| match &r.target {
                PublicMcpOperationTarget::Discovery(o)
                    if o.instance().as_deref() == Some(instance) =>
                {
                    Some(o.clone())
                }
                _ => None,
            })
    }

    pub(crate) fn pending_discovery_counts(&self, client: &ClientRef) -> (usize, usize) {
        self.runtime_handles
            .lock()
            .operations
            .values()
            .filter(
                |r| matches!(&r.target, PublicMcpOperationTarget::Discovery(o) if !o.is_finished()),
            )
            .fold((0, 0), |(all, own), r| {
                (all + 1, own + usize::from(&r.client_ref == client))
            })
    }

    pub(crate) fn revoke_discovery_opens(&self, client: &ClientRef, node_only: bool) {
        self.runtime_handles.lock().operations.retain(|_, record| {
            if let PublicMcpOperationTarget::Discovery(op) = &record.target
                && &record.client_ref == client
                && (!node_only || op.needs_node())
            {
                op.cancel();
                return false;
            }
            true
        });
    }
}
