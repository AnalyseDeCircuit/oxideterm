#[derive(Clone, Debug)]
pub struct NodeRouter {
    registry: SshConnectionRegistry,
    runtime: NodeRuntimeStore,
    emitter: NodeEventEmitter,
}

impl NodeRouter {
    pub fn new(registry: SshConnectionRegistry) -> Self {
        Self::with_runtime_store(registry, NodeRuntimeStore::default())
    }

    pub fn with_runtime_store(registry: SshConnectionRegistry, runtime: NodeRuntimeStore) -> Self {
        Self::with_runtime_store_and_emitter(registry, runtime, NodeEventEmitter::default())
    }

    pub fn with_runtime_store_and_emitter(
        registry: SshConnectionRegistry,
        runtime: NodeRuntimeStore,
        emitter: NodeEventEmitter,
    ) -> Self {
        registry.set_node_event_emitter(emitter.clone());
        Self {
            registry,
            runtime,
            emitter,
        }
    }

    pub fn runtime_store(&self) -> NodeRuntimeStore {
        self.runtime.clone()
    }

    /// Resets the one-shot pre-connect gate marker after an attempt consumed it.
    pub fn clear_pre_connect_completed(&self, node_id: &NodeId) {
        self.runtime.clear_pre_connect_completed(node_id);
    }

    pub fn emitter(&self) -> &NodeEventEmitter {
        &self.emitter
    }

    pub fn upsert_node(&self, node_id: NodeId, config: SshConfig) {
        self.runtime.upsert_node(node_id, config);
    }

    pub fn upsert_node_with_origin(&self, node_id: NodeId, config: SshConfig, origin: NodeOrigin) {
        self.runtime
            .upsert_node_with_origin(node_id, config, origin);
    }

    pub fn export_tree_snapshot(&self) -> NodeTreeSnapshot {
        self.runtime.export_snapshot()
    }

    pub fn export_persistence_snapshot(&self) -> NodeTreePersistenceSnapshot {
        self.runtime.export_persistence_snapshot()
    }

    pub fn root_node_ids(&self) -> Vec<NodeId> {
        self.runtime.root_node_ids()
    }

    pub fn audit_context(&self, node_id: &NodeId) -> Option<oxideterm_audit::AuditContext> {
        let context = self
            .runtime
            .connection_id_for_node(node_id)
            .and_then(|connection_id| self.registry.get(&connection_id))
            .and_then(|handle| handle.audit_context())
            .or_else(|| self.registry.audit_context())?;
        self.runtime.audit_context(node_id, context.for_request())
    }

    fn observe_node_state(
        &self,
        node_id: &NodeId,
        state: &NodeReadiness,
        generation: u64,
        cause: &'static str,
    ) {
        let Some(mut context) = self.audit_context(node_id) else {
            return;
        };
        if cause != "explicit_disconnect"
            || oxideterm_audit::AuditContext::current_request().is_none()
        {
            context.source = oxideterm_audit::AuditSource::System;
        }
        let state_code = match state {
            NodeReadiness::Ready => "ready",
            NodeReadiness::Connecting => "connecting",
            NodeReadiness::Error => "error",
            NodeReadiness::Disconnected => "disconnected",
        };
        let outcome = match state {
            NodeReadiness::Ready => oxideterm_audit::AuditOutcome::Succeeded,
            NodeReadiness::Connecting => oxideterm_audit::AuditOutcome::Started,
            NodeReadiness::Error => oxideterm_audit::AuditOutcome::Failed,
            NodeReadiness::Disconnected if cause == "explicit_disconnect" => {
                oxideterm_audit::AuditOutcome::Succeeded
            }
            NodeReadiness::Disconnected => oxideterm_audit::AuditOutcome::Interrupted,
        };
        context.observe(
            oxideterm_audit::AuditCategory::Connection,
            "ssh_node_state",
            Some(&format!(
                "state={state_code} cause={cause} node_generation={generation}"
            )),
            outcome,
            oxideterm_audit::AuditEvidence::Lifecycle,
            oxideterm_audit::AuditAuthorization::NotRequired,
        );
    }

    pub fn node_metadata(&self, node_id: &NodeId) -> Option<NodeMetadataSnapshot> {
        self.runtime.metadata_snapshot(node_id)
    }

    pub fn node_ssh_tools(
        &self,
        node_id: &NodeId,
    ) -> Option<oxideterm_connections::ConnectionSshTools> {
        self.runtime.ssh_tools(node_id)
    }

    pub fn available_node_ssh_tools(
        &self,
        node_id: &NodeId,
    ) -> Option<oxideterm_connections::ConnectionSshTools> {
        self.runtime.available_ssh_tools(node_id)
    }

    pub fn update_node_ssh_tools(
        &self,
        node_id: &NodeId,
        tools: oxideterm_connections::ConnectionSshTools,
    ) -> bool {
        self.runtime.update_node_ssh_tools(node_id, tools)
    }

    /// Returns the secret-bearing runtime snapshot only to explicit connection actions.
    pub fn node_runtime_snapshot(&self, node_id: &NodeId) -> Option<NodeRuntimeSnapshot> {
        self.runtime.snapshot(node_id)
    }

    pub fn node_metadata_snapshots(&self) -> Vec<NodeMetadataSnapshot> {
        self.runtime.metadata_snapshots()
    }

    pub fn available_ssh_tools_by_node(
        &self,
    ) -> Vec<(NodeId, oxideterm_connections::ConnectionSshTools)> {
        self.runtime
            .entries()
            .map(|entry| (entry.key().clone(), entry.available_ssh_tools()))
            .collect()
    }

    pub fn path_to_node(&self, node_id: &NodeId) -> Result<Vec<NodeId>, RouteError> {
        self.runtime.path_to_node(node_id)
    }

    pub fn contains_node(&self, node_id: &NodeId) -> bool {
        self.runtime.contains_node(node_id)
    }

    pub fn node_x11_forwarding(
        &self,
        node_id: &NodeId,
    ) -> Result<Option<X11ForwardPolicy>, RouteError> {
        self.runtime.x11_forwarding(node_id)
    }

    pub fn update_saved_connection_x11_forwarding(
        &self,
        saved_connection_id: &str,
        x11_forwarding: Option<X11ForwardPolicy>,
    ) -> usize {
        self.runtime
            .update_saved_connection_x11_forwarding(saved_connection_id, x11_forwarding)
    }

    pub fn update_node_origin(
        &self,
        node_id: &NodeId,
        origin: NodeOrigin,
    ) -> Result<(), RouteError> {
        self.runtime.update_origin(node_id, origin)
    }

    pub fn subtree_postorder(&self, node_id: &NodeId) -> Vec<NodeId> {
        self.runtime.subtree_postorder(node_id)
    }

    pub fn minimal_subtree_roots(
        &self,
        candidate_node_ids: impl IntoIterator<Item = NodeId>,
    ) -> Vec<NodeId> {
        self.runtime.minimal_subtree_roots(candidate_node_ids)
    }

    pub fn apply_tree_snapshot(&self, snapshot: NodeTreeSnapshot) -> Result<(), RouteError> {
        self.runtime.apply_snapshot(snapshot)
    }

    pub fn flatten_tree(&self) -> Vec<FlatNode> {
        self.runtime.flatten()
    }

    pub fn tree_summary(&self) -> SessionTreeSummary {
        self.runtime.summary()
    }

    pub fn drill_down_node(
        &self,
        parent_id: NodeId,
        config: SshConfig,
        saved_connection_id: Option<String>,
        saved_prefix_count: usize,
    ) -> Result<NodeId, RouteError> {
        self.runtime
            .drill_down(parent_id, config, saved_connection_id, saved_prefix_count)
    }

    pub fn expand_temporary_chain(
        &self,
        hops: Vec<SshConfig>,
        target: SshConfig,
    ) -> Result<NodeTreeExpansion, RouteError> {
        self.runtime
            .expand_preset_chain_internal(hops, target, |_| NodeOrigin::Direct)
    }

    pub fn expand_manual_preset(
        &self,
        saved_connection_id: &str,
        hops: Vec<SshConfig>,
        target: SshConfig,
    ) -> Result<NodeTreeExpansion, RouteError> {
        self.runtime
            .expand_manual_preset(saved_connection_id, hops, target)
    }

    pub fn expand_manual_preset_under_parent(
        &self,
        parent_id: NodeId,
        saved_connection_id: &str,
        hops: Vec<SshConfig>,
        target: SshConfig,
    ) -> Result<NodeTreeExpansion, RouteError> {
        self.runtime
            .expand_manual_preset_under_parent(parent_id, saved_connection_id, hops, target)
    }

    pub fn reconcile_runtime_tree(&self) {
        let connections = self
            .registry
            .connection_handles()
            .into_iter()
            .map(|handle| {
                (
                    handle.connection_id().to_owned(),
                    runtime_connection_state(&handle),
                )
            })
            .collect::<HashMap<_, _>>();
        self.runtime.reconcile_with_connections(&connections);
    }

    pub async fn resolve_connection(
        &self,
        node_id: &NodeId,
    ) -> Result<ResolvedConnection, RouteError> {
        self.resolve_connection_wait(node_id, Duration::from_secs(15))
            .await
    }

    pub fn resolve_connection_now(
        &self,
        node_id: &NodeId,
    ) -> Result<ResolvedConnection, RouteError> {
        let runtime = self.runtime.connection_runtime(node_id)?;
        let connection_id = runtime.connection_id;

        let handle = self
            .registry
            .get(&connection_id)
            .ok_or_else(|| RouteError::NotConnected(node_id.0.clone()))?;
        let state = handle.state();
        self.require_resolvable_state(node_id, &connection_id, &state)?;
        self.require_physical_transport(node_id, &connection_id, &handle)?;
        Ok(ResolvedConnection {
            connection_id,
            handle,
            terminal_session_id: runtime.terminal_session_id,
            sftp_session_id: runtime.sftp_session_id,
        })
    }

    pub fn acquire_connection(
        &self,
        node_id: &NodeId,
        consumer: ConnectionConsumer,
    ) -> Result<ResolvedConnection, RouteError> {
        self.require_shared_consumer_allowed(node_id, &consumer)?;
        let runtime = self.runtime.connection_runtime(node_id)?;
        let connection_id = runtime.connection_id;
        let handle = self
            .registry
            .get(&connection_id)
            .ok_or_else(|| RouteError::NotConnected(node_id.0.clone()))?;
        let state = handle.state();
        self.require_resolvable_state(node_id, &connection_id, &state)?;
        self.require_physical_transport(node_id, &connection_id, &handle)?;
        let handle = self
            .registry
            .acquire_consumer_for_connection(&connection_id, consumer)
            .ok_or_else(|| RouteError::NotConnected(node_id.0.clone()))?;
        let state = handle.state();
        let _ =
            self.runtime
                .update_connection_state_from_parts(node_id, &state, "connection acquired");

        self.require_resolvable_state(node_id, &connection_id, &state)?;
        self.require_physical_transport(node_id, &connection_id, &handle)?;
        Ok(ResolvedConnection {
            connection_id,
            handle,
            terminal_session_id: runtime.terminal_session_id,
            sftp_session_id: runtime.sftp_session_id,
        })
    }

    pub async fn acquire_connection_wait(
        &self,
        node_id: &NodeId,
        consumer: ConnectionConsumer,
        max_wait: Duration,
    ) -> Result<ResolvedConnection, RouteError> {
        self.resolve_connection_wait_inner(node_id, max_wait, Some(consumer))
            .await
    }

    pub async fn lease_connection_wait(
        &self,
        node_id: &NodeId,
        consumer: ConnectionConsumer,
        max_wait: Duration,
    ) -> Result<crate::ConnectionConsumerLease, RouteError> {
        self.require_shared_consumer_allowed(node_id, &consumer)?;
        let resolved = self.resolve_connection_wait(node_id, max_wait).await?;
        self.registry
            .lease_consumer(&resolved.connection_id, consumer)
            .ok_or_else(|| RouteError::NotConnected(node_id.0.clone()))
    }

    pub fn lease_connection_now(
        &self,
        node_id: &NodeId,
        consumer: ConnectionConsumer,
    ) -> Result<crate::ConnectionConsumerLease, RouteError> {
        self.require_shared_consumer_allowed(node_id, &consumer)?;
        let resolved = self.resolve_connection_now(node_id)?;
        self.registry
            .lease_consumer(&resolved.connection_id, consumer)
            .ok_or_else(|| RouteError::NotConnected(node_id.0.clone()))
    }

    pub async fn acquire_dedicated_connection(
        &self,
        node_id: &NodeId,
        consumer: ConnectionConsumer,
        prompt_handler: Arc<dyn SshPromptHandler>,
        managed_key_resolver: ManagedKeyResolver,
    ) -> Result<DedicatedConnectionLease, RouteError> {
        // Validate the logical node before copying its zeroizing runtime snapshot
        // into the short-lived authentication task owned by this lease request.
        self.resolve_connection_wait(node_id, Duration::from_secs(15))
            .await?;
        let runtime_snapshot = self
            .node_runtime_snapshot(node_id)
            .ok_or_else(|| RouteError::NodeNotFound(node_id.0.clone()))?;
        if runtime_snapshot.config.discovery_origin.is_some() {
            return Err(RouteError::CapabilityUnavailable(
                "Discovery terminal does not authorize a dedicated connection".into(),
            ));
        }
        let parent_connection_id = runtime_snapshot
            .parent_id
            .map(|parent_id| {
                self.connection_id_for_node(&parent_id)
                    .ok_or_else(|| RouteError::ParentNotConnected(parent_id.0))
            })
            .transpose()?;
        SshTransportClient::new(runtime_snapshot.config)
            .with_prompt_handler(prompt_handler)
            .with_managed_key_resolver(managed_key_resolver)
            .connect_dedicated_consumer_with_registry(
                self.registry.clone(),
                consumer,
                parent_connection_id,
            )
            .await
            .map_err(|_| {
                RouteError::CapabilityUnavailable(
                    "Dedicated SSH consumer connection failed".to_string(),
                )
            })
    }

    pub fn release_consumer(&self, connection_id: &str, consumer: &ConnectionConsumer) {
        self.registry.release(connection_id, consumer);
    }

    pub fn bind_connection(
        &self,
        node_id: &NodeId,
        connection_id: impl Into<String>,
    ) -> Result<NodeStateEvent, RouteError> {
        let connection_id = connection_id.into();
        let handle = self
            .registry
            .get(&connection_id)
            .ok_or_else(|| RouteError::NotConnected(node_id.0.clone()))?;
        let connection = connection_info_for_runtime(&handle);
        self.bind_connection_snapshot(node_id, connection, None)
    }

    fn bind_connection_snapshot(
        &self,
        node_id: &NodeId,
        connection: ConnectionInfo,
        replacement: Option<&SshConfig>,
    ) -> Result<NodeStateEvent, RouteError> {
        let connection_id = &connection.connection_id;
        let previous = self.runtime.connection_id_for_node(node_id);
        self.runtime
            .bind_connection(node_id, connection_id.clone(), &connection, replacement)?;
        if let Some(previous) = previous.filter(|id| id != connection_id) {
            self.emitter.unbind_node(&previous, node_id);
            self.registry.release(
                &previous,
                &ConnectionConsumer::NodeRouter(node_id.0.clone()),
            );
        }
        // Tauri registers connectionId -> nodeId when the runtime tree binds a
        // connection. Native keeps the same translation point so lower-level
        // connection events can be consumed as node events without consulting
        // terminal panes.
        self.emitter
            .register(connection_id.clone(), node_id.clone());
        let event = self.emitter.emit_node_state(
            node_id,
            readiness_for_connection(&connection),
            &NodeEventEmitter::connection_reason(&connection.state, "connection bound".into()),
            None,
        );
        if let NodeStateEvent::ConnectionStateChanged {
            generation, state, ..
        } = &event
        {
            self.observe_node_state(node_id, state, *generation, "connection_bound");
        }
        Ok(event)
    }

    pub fn disconnect_node_runtime(
        &self,
        node_id: &NodeId,
        reason: impl Into<String>,
    ) -> Result<NodeStateEvent, RouteError> {
        // Tauri emits SftpReady(false) as part of connection teardown even
        // though link-down keeps the SFTP owner around for reconnect. Keep the
        // same split here: explicit disconnect clears SFTP before the node
        // state moves to Disconnected, while link-down callers do not come
        // through this path.
        if let Ok(event) = self.runtime.set_sftp_ready(node_id, false, None) {
            self.emitter.dispatch(&event);
        }
        let previous = self.runtime.connection_id_for_node(node_id);
        let event = self.runtime.disconnect_node(node_id, reason)?;
        if let Some(connection_id) = previous {
            self.emitter.unbind_node(&connection_id, node_id);
        }
        if let NodeStateEvent::ConnectionStateChanged {
            generation, state, ..
        } = &event
        {
            self.observe_node_state(node_id, state, *generation, "explicit_disconnect");
        }
        self.emitter.dispatch(&event);
        Ok(event)
    }

    pub fn prepare_node_connection_attempt(&self, node_id: &NodeId) -> Result<(), RouteError> {
        let previous_connection_id = self.runtime.connection_id_for_node(node_id);
        // Connection-chain preparation is an internal ownership transfer, not
        // a user-visible disconnect. Publishing it could overtake the new
        // Connecting event and incorrectly fail the in-flight attempt.
        let _ = self
            .runtime
            .disconnect_node(node_id, "connection attempt preparation")?;
        if let Some(connection_id) = previous_connection_id {
            self.emitter.unbind_node(&connection_id, node_id);
        }
        Ok(())
    }

    pub fn remove_runtime_subtree(&self, node_id: &NodeId) -> Vec<NodeId> {
        for id in self.runtime.subtree_postorder(node_id) {
            if let Some(connection_id) = self.runtime.connection_id_for_node(&id) {
                self.emitter.unbind_node(&connection_id, &id);
            }
        }
        self.runtime.remove_subtree(node_id)
    }

    pub fn bind_terminal_session(
        &self,
        node_id: &NodeId,
        session_id: impl Into<String>,
    ) -> Result<(), RouteError> {
        self.runtime
            .bind_terminal_session(node_id, session_id.into())
    }

    pub fn bind_terminal_endpoint(
        &self,
        node_id: &NodeId,
        endpoint: TerminalEndpoint,
    ) -> Result<NodeStateEvent, RouteError> {
        let event = self.runtime.bind_terminal_endpoint(node_id, endpoint)?;
        self.emitter.dispatch(&event);
        Ok(event)
    }

    pub fn unbind_terminal_session(
        &self,
        node_id: &NodeId,
        session_id: &str,
    ) -> Result<(), RouteError> {
        self.runtime.unbind_terminal_session(node_id, session_id)
    }

    pub fn terminal_url(&self, node_id: &NodeId) -> Result<TerminalEndpoint, RouteError> {
        self.runtime
            .primary_terminal_endpoint(node_id)?
            .ok_or_else(|| {
                RouteError::NotConnected(format!(
                    "No active terminal session for node {}",
                    node_id.0
                ))
            })
    }

    pub fn node_id_for_connection(&self, connection_id: &str) -> Option<NodeId> {
        self.runtime.node_id_for_connection(connection_id)
    }

    pub fn connection_id_for_node(&self, node_id: &NodeId) -> Option<String> {
        self.runtime.connection_id_for_node(node_id)
    }

    pub(crate) fn node_remote_env(&self, node_id: &NodeId) -> Option<crate::RemoteEnvInfo> {
        self.connection_id_for_node(node_id)
            .and_then(|connection_id| self.registry.get(&connection_id))
            .and_then(|handle| handle.remote_env())
    }

    /// Keeps the exact transport alive while work crosses a queue or an async ownership boundary.
    pub fn lease_connection_handoff(
        &self,
        connection_id: &str,
    ) -> Option<crate::ConnectionConsumerLease> {
        self.registry.lease_connection_handoff(connection_id)
    }

    pub fn bind_established_connection(
        &self,
        node_id: &NodeId,
        connection_id: &str,
    ) -> Result<crate::ConnectionConsumerLease, RouteError> {
        // An unbound attempt already prevents idle retirement. Take over before publishing the route.
        let handoff = self
            .lease_connection_handoff(connection_id)
            .ok_or_else(|| RouteError::NotConnected(node_id.0.clone()))?;
        let connection = connection_info_for_runtime(handoff.handle());
        if readiness_for_connection(&connection) != NodeReadiness::Ready {
            return Err(RouteError::NotConnected(node_id.0.clone()));
        }
        let config = handoff.handle().config();
        let replacement = config
            .discovery_origin
            .as_ref()
            .and_then(|origin| origin.reconnect_from.as_ref())
            .map(|_| config);
        self.bind_connection_snapshot(node_id, connection, replacement)?;
        Ok(handoff)
    }

    pub fn bind_sftp_session(
        &self,
        node_id: &NodeId,
        session_id: impl Into<String>,
        cwd: Option<String>,
    ) -> Result<NodeStateEvent, RouteError> {
        self.runtime
            .bind_sftp_session(node_id, session_id.into(), cwd)
    }

    fn lease_sftp_connection(
        &self,
        connection_id: &str,
    ) -> Result<crate::ConnectionConsumerLease, RouteError> {
        self.registry
            .lease_consumer(
                connection_id,
                ConnectionConsumer::Sftp(Uuid::new_v4().to_string()),
            )
            .ok_or_else(|| RouteError::NotConnected(connection_id.into()))
    }

    pub async fn deploy_public_key(
        &self,
        node_id: &NodeId,
        public_key_openssh: &str,
    ) -> Result<crate::AuthorizedKeyDeployResult, crate::AuthorizedKeyDeployError> {
        let key = crate::parse_and_normalize_public_key(public_key_openssh)?;
        let routed = self.acquire_sftp(node_id).await?;
        // Keep the lease and session lock across the entire read-modify-write.
        let sftp = routed.lock().await;
        // `resolve_path("~")` always canonicalizes the SFTP server's login home
        // even if the shared file manager has navigated `cwd` elsewhere.
        let home = sftp.canonicalize("~").await?;
        let paths =
            crate::resolve_authorized_keys_paths(&home, self.node_remote_env(node_id).as_ref());
        crate::authorized_keys::deploy(&sftp, paths, key).await
    }

    pub async fn acquire_sftp(&self, node_id: &NodeId) -> Result<RoutedSftpSession, RouteError> {
        let resolved = self
            .resolve_connection_wait(node_id, Duration::from_secs(15))
            .await?;
        let lease = self.lease_sftp_connection(&resolved.connection_id)?;
        let AcquiredSftpMeta {
            session,
            was_new,
            cwd,
            generation,
        } = resolved
            .handle
            .acquire_sftp_with_meta()
            .await
            .map_err(|error| sftp_route_error("SFTP init failed", error))?;

        if was_new {
            let _ = self
                .registry
                .mark_sftp_session(&resolved.connection_id, true, cwd.clone());
        }
        let event = self.runtime.set_sftp_ready(node_id, true, cwd)?;
        if was_new {
            self.emitter.dispatch(&event);
            // Capability consumers track the exact shared channel generation.
            let owner_event = self.runtime.shared_sftp_session_changed(
                node_id,
                resolved.connection_id,
                Some(generation),
                true,
            )?;
            self.emitter.dispatch(&owner_event);
        }
        Ok(RoutedSftpSession {
            session,
            _lease: Arc::new(lease),
        })
    }

    /// Resolves the exact shared SFTP owner validated by an upper-layer
    /// capability. A changed connection or generation fails without rebuilding.
    pub async fn acquire_existing_sftp_generation(
        &self,
        node_id: &NodeId,
        expected_connection_id: &str,
        expected_generation: u64,
    ) -> Result<RoutedSftpSession, RouteError> {
        let resolved = self
            .resolve_connection_wait(node_id, Duration::from_secs(15))
            .await?;
        if resolved.connection_id != expected_connection_id {
            return Err(RouteError::CapabilityUnavailable(
                "Shared SFTP owner changed".to_string(),
            ));
        }
        let lease = self.lease_sftp_connection(&resolved.connection_id)?;
        resolved
            .handle
            .acquire_existing_sftp_generation(expected_generation)
            .await
            .map(|session| RoutedSftpSession {
                session,
                _lease: Arc::new(lease),
            })
            .ok_or_else(|| {
                RouteError::CapabilityUnavailable("Shared SFTP owner changed".to_string())
            })
    }

    pub async fn acquire_transfer_sftp(&self, node_id: &NodeId) -> Result<SftpSession, RouteError> {
        Ok(self.acquire_transfer_sftp_with_meta(node_id).await?.session)
    }

    pub async fn acquire_transfer_sftp_with_meta(
        &self,
        node_id: &NodeId,
    ) -> Result<AcquiredTransferSftp, RouteError> {
        let request = self.audit_context(node_id);
        let resolved = self
            .resolve_connection_wait(node_id, Duration::from_secs(15))
            .await?;
        let lease = self.lease_sftp_connection(&resolved.connection_id)?;
        let connection_id = resolved.connection_id;
        let session = resolved
            .handle
            .acquire_transfer_sftp()
            .await
            .map_err(|error| sftp_route_error("Transfer SFTP init failed", error))?;
        Ok(AcquiredTransferSftp {
            connection_id,
            session: session
                .with_resolved_node_audit(request.as_ref())
                .with_connection_owner(Arc::new(lease)),
        })
    }

    pub fn mark_sftp_ready_from_listing(
        &self,
        node_id: &NodeId,
        connection_id: &str,
        cwd: Option<String>,
    ) -> Result<NodeStateEvent, RouteError> {
        // A listing can finish after a reconnect changed the node's route.
        if self.connection_id_for_node(node_id).as_deref() != Some(connection_id) {
            return Err(RouteError::CapabilityUnavailable("SFTP route changed".into()));
        }
        let _ = self
            .registry
            .mark_sftp_session(connection_id, true, cwd.clone());
        let event = self.runtime.set_sftp_ready(node_id, true, cwd)?;
        self.emitter.dispatch(&event);
        Ok(event)
    }

    pub async fn invalidate_and_reacquire_sftp(
        &self,
        node_id: &NodeId,
    ) -> Result<RoutedSftpSession, RouteError> {
        let resolved = self
            .resolve_connection_wait(node_id, Duration::from_secs(15))
            .await?;
        let lease = self.lease_sftp_connection(&resolved.connection_id)?;
        let had_sftp = resolved.handle.invalidate_sftp().await;
        if had_sftp {
            let _ = self
                .registry
                .mark_sftp_session(&resolved.connection_id, false, None);
            let event = self.runtime.set_sftp_ready(node_id, false, None)?;
            self.emitter.dispatch(&event);
            // Revocation is published before a replacement channel can become
            // visible, preventing the old generation from authorizing later calls.
            let owner_event = self.runtime.shared_sftp_session_changed(
                node_id,
                resolved.connection_id.clone(),
                None,
                false,
            )?;
            self.emitter.dispatch(&owner_event);
        }

        let AcquiredSftpMeta {
            session,
            cwd,
            generation,
            ..
        } = resolved
            .handle
            .acquire_sftp_with_meta()
            .await
            .map_err(|error| sftp_route_error("SFTP rebuild failed", error))?;
        let _ = self
            .registry
            .mark_sftp_session(&resolved.connection_id, true, cwd.clone());
        let event = self.runtime.set_sftp_ready(node_id, true, cwd)?;
        self.emitter.dispatch(&event);
        let owner_event = self.runtime.shared_sftp_session_changed(
            node_id,
            resolved.connection_id,
            Some(generation),
            true,
        )?;
        self.emitter.dispatch(&owner_event);
        Ok(RoutedSftpSession {
            session,
            _lease: Arc::new(lease),
        })
    }

    pub fn node_state(&self, node_id: &NodeId) -> Result<NodeStateSnapshot, RouteError> {
        let (mut state, generation, connection_id) = self
            .runtime
            .node_ref(node_id)
            .map(|route| {
                (
                    route.state.clone(),
                    route.generation,
                    route.connection_id.clone(),
                )
            })
            .ok_or_else(|| RouteError::NodeNotFound(node_id.0.clone()))?;
        if let Some(connection_id) = connection_id {
            if let Some(handle) = self.registry.get(&connection_id) {
                let connection = runtime_connection_state(&handle);
                state.readiness = readiness_for_connection_state(&connection);
                state.error = match &connection {
                    ConnectionState::Error(error) => Some(error.clone()),
                    ConnectionState::LinkDown => Some("Link down".to_string()),
                    _ => None,
                };
                if let Some(sftp_state) = self.registry.sftp_session_state(&connection_id) {
                    state.sftp_ready = sftp_state.ready;
                    state.sftp_cwd = sftp_state.cwd;
                }
            } else {
                state.readiness = NodeReadiness::Disconnected;
                state.error = None;
                state.sftp_ready = false;
                state.sftp_cwd = None;
            }
        } else if matches!(state.readiness, NodeReadiness::Ready) {
            // A stale runtime projection cannot remain Ready after losing its registry binding.
            state.readiness = NodeReadiness::Disconnected;
            state.error = None;
        }
        Ok(NodeStateSnapshot {
            state,
            generation: self.emitter.sequencer().current(node_id).max(generation),
        })
    }

    pub fn sync_connection_state(
        &self,
        node_id: &NodeId,
        connection: &ConnectionInfo,
        reason: impl Into<String>,
    ) -> Result<NodeStateEvent, RouteError> {
        let previous = self
            .runtime
            .node_ref(node_id)
            .map(|route| route.state.readiness.clone());
        let reason = reason.into();
        let connection = self
            .registry
            .get(&connection.connection_id)
            .map(|handle| runtime_connection_state(&handle))
            .unwrap_or_else(|| connection.state.clone());
        self.runtime
            .update_connection_state_from_parts(node_id, &connection, reason.clone())?;
        let event = self.emitter.emit_node_state(
            node_id,
            readiness_for_connection_state(&connection),
            &NodeEventEmitter::connection_reason(&connection, reason),
            None,
        );
        if let NodeStateEvent::ConnectionStateChanged {
            generation, state, ..
        } = &event
            && previous.as_ref().is_none_or(|previous| *previous != *state)
        {
            self.observe_node_state(node_id, state, *generation, "transport_state");
        }
        Ok(event)
    }

    pub fn sync_connection_state_by_connection_id(
        &self,
        connection: &ConnectionInfo,
        reason: impl Into<String>,
    ) -> Option<NodeStateEvent> {
        let node_id = self
            .emitter
            .node_id_for_connection(&connection.connection_id)
            .or_else(|| self.node_id_for_connection(&connection.connection_id))?;
        self.sync_connection_state(&node_id, connection, reason)
            .ok()
    }

    pub fn sync_node_readiness_event(
        &self,
        node_id: &NodeId,
        readiness: NodeReadiness,
        reason: impl Into<String>,
    ) -> Result<NodeStateEvent, RouteError> {
        let previous = self
            .runtime
            .node_ref(node_id)
            .map(|route| route.state.readiness.clone());
        let event = self
            .runtime
            .apply_node_readiness(node_id, readiness, reason)?;
        if let NodeStateEvent::ConnectionStateChanged {
            generation, state, ..
        } = &event
            && previous.as_ref().is_none_or(|previous| *previous != *state)
        {
            self.observe_node_state(node_id, state, *generation, "readiness_event");
        }
        Ok(event)
    }

    async fn resolve_connection_wait(
        &self,
        node_id: &NodeId,
        max_wait: Duration,
    ) -> Result<ResolvedConnection, RouteError> {
        self.resolve_connection_wait_inner(node_id, max_wait, None)
            .await
    }

    async fn resolve_connection_wait_inner(
        &self,
        node_id: &NodeId,
        max_wait: Duration,
        consumer: Option<ConnectionConsumer>,
    ) -> Result<ResolvedConnection, RouteError> {
        if let Some(consumer) = consumer.as_ref() {
            self.require_shared_consumer_allowed(node_id, consumer)?;
        }
        let started_at = Instant::now();
        loop {
            let runtime = self.runtime.connection_runtime(node_id)?;
            let connection_id = runtime.connection_id;

            if let Some(handle) = self.registry.get(&connection_id) {
                let state = handle.state();
                match state {
                    ConnectionState::Active | ConnectionState::Idle => {
                        let transport_status = handle.transport_status().await;
                        match transport_status {
                            ConnectionTransportStatus::Open => {
                                let handle = if let Some(consumer) = consumer.clone() {
                                    self.registry
                                        .acquire_consumer_for_connection(&connection_id, consumer)
                                        .ok_or_else(|| {
                                            RouteError::NotConnected(node_id.0.clone())
                                        })?
                                } else {
                                    handle
                                };
                                let state = handle.state();
                                let _ = self.runtime.update_connection_state_from_parts(
                                    node_id,
                                    &state,
                                    "connection acquired",
                                );
                                return Ok(ResolvedConnection {
                                    connection_id,
                                    handle,
                                    terminal_session_id: runtime.terminal_session_id,
                                    sftp_session_id: runtime.sftp_session_id,
                                });
                            }
                            ConnectionTransportStatus::Closed
                            | ConnectionTransportStatus::Missing => {
                                let detail = match transport_status {
                                    ConnectionTransportStatus::Closed => "transport is closed",
                                    ConnectionTransportStatus::Missing => "transport is missing",
                                    ConnectionTransportStatus::Open => unreachable!(),
                                };
                                self.registry.mark_link_down_cascade(&connection_id);
                                return Err(RouteError::NotConnected(format!(
                                    "Connection {connection_id} is stale: {detail}"
                                )));
                            }
                        }
                    }
                    ConnectionState::Error(error) => {
                        return Err(RouteError::ConnectionError(error));
                    }
                    ConnectionState::Disconnecting | ConnectionState::Disconnected => {
                        return Err(RouteError::NotConnected(connection_id));
                    }
                    ConnectionState::Connecting
                    | ConnectionState::Reconnecting
                    | ConnectionState::LinkDown => {}
                }
            }

            if started_at.elapsed() >= max_wait {
                return Err(RouteError::ConnectionTimeout(format!(
                    "Timed out waiting for node {} connection {connection_id} to become active ({max_wait:?})",
                    node_id.0
                )));
            }
            // Re-read the node runtime each lap. Tauri reconnect restores child
            // forwards after connectNodeWithAncestors has rebound the node to a
            // fresh connection id; native must not keep waiting on the old
            // link-down child id captured at the start of the restore phase.
            sleep(Duration::from_millis(200)).await;
        }
    }

    pub fn requires_dedicated_consumers(&self, node_id: &NodeId) -> bool {
        self.runtime.node_ref(node_id).is_some_and(|route| {
            route
                .config
                .ssh_channel_strategy
                .requires_dedicated_consumers()
        })
    }

    fn require_shared_consumer_allowed(
        &self,
        node_id: &NodeId,
        consumer: &ConnectionConsumer,
    ) -> Result<(), RouteError> {
        let dedicated_consumers_required = self.requires_dedicated_consumers(node_id);
        if dedicated_consumers_required && !matches!(consumer, ConnectionConsumer::NodeRouter(_)) {
            return Err(RouteError::CapabilityUnavailable(
                "The SSH node requires a dedicated consumer connection".to_string(),
            ));
        }
        Ok(())
    }

    fn require_resolvable_state(
        &self,
        node_id: &NodeId,
        connection_id: &str,
        state: &ConnectionState,
    ) -> Result<(), RouteError> {
        match state {
            ConnectionState::Active | ConnectionState::Idle => Ok(()),
            ConnectionState::Connecting | ConnectionState::Reconnecting => {
                Err(RouteError::ConnectionTimeout(format!(
                    "Connection {} for node {} is still {:?}",
                    connection_id, node_id.0, state
                )))
            }
            ConnectionState::Error(error) => Err(RouteError::ConnectionError(error.clone())),
            ConnectionState::LinkDown => Err(RouteError::NotConnected(format!(
                "Node {} connection {} is link_down",
                node_id.0, connection_id
            ))),
            ConnectionState::Disconnecting | ConnectionState::Disconnected => {
                Err(RouteError::NotConnected(node_id.0.clone()))
            }
        }
    }

    fn require_physical_transport(
        &self,
        node_id: &NodeId,
        connection_id: &str,
        handle: &SshConnectionHandle,
    ) -> Result<(), RouteError> {
        if handle.transport_status_now() == ConnectionTransportStatus::Open {
            return Ok(());
        }
        self.registry.mark_link_down_cascade(connection_id);
        Err(RouteError::NotConnected(format!(
            "Connection {connection_id} for node {} has no active transport",
            node_id.0
        )))
    }
}
