use super::*;

pub(super) struct DesktopHost {
    // A later pool binding cannot take ownership of the selected page's snapshots.
    pub(super) page_owner: Option<(String, NodeId)>,
    pub(super) quick_monitor_focus: Option<gpui::WeakFocusHandle>,
    pub(super) docker_monitor: Option<super::docker_monitor::MonitorSession>,
    pub(super) profiler_update_tx: tokio::sync::mpsc::Sender<()>,
    pub(super) registry: SshConnectionRegistry,
    pub(super) page_transport: Option<(String, oxideterm_ssh::SshTransportIdentity)>,
    // Only the selected host owns these slots. A tool switch keeps idle shells
    // available, while replacing the host or its physical route retires them.
    pub(super) snapshot_shells:
        RefCell<HashMap<ContextSidebarTool, Arc<oxideterm_ssh::SshSnapshotShell>>>,
    pub(super) profiler_transports:
        std::collections::HashMap<String, oxideterm_ssh::SshTransportIdentity>,
    /// Physical transport that should still own the container discovery marker.
    pub(super) container_discovery_transport: Option<(String, oxideterm_ssh::SshTransportIdentity)>,
    ssh_consumer_context: Option<HostToolsSshConsumerContext>,
}

struct HostToolsSshConsumerContext {
    node_router: NodeRouter,
    prompt_handler: Arc<dyn SshPromptHandler>,
}

impl DesktopHost {
    pub(super) fn new(
        registry: SshConnectionRegistry,
        profiler_update_tx: tokio::sync::mpsc::Sender<()>,
    ) -> Self {
        Self {
            page_owner: None,
            quick_monitor_focus: None,
            docker_monitor: None,
            profiler_update_tx,
            registry,
            page_transport: None,
            snapshot_shells: Default::default(),
            profiler_transports: Default::default(),
            container_discovery_transport: None,
            ssh_consumer_context: None,
        }
    }
    pub(super) fn set_consumer_context(
        &mut self,
        node_router: NodeRouter,
        prompt_handler: Arc<dyn SshPromptHandler>,
    ) {
        self.ssh_consumer_context = Some(HostToolsSshConsumerContext {
            node_router,
            prompt_handler,
        });
    }
    pub(super) fn router_for_node(&self, node: &NodeId, id: &str) -> Option<&NodeRouter> {
        let router = self.router()?;
        (router.connection_id_for_node(node).as_deref() == Some(id)
            && router.available_node_ssh_tools(node)?.host_tools)
            .then_some(router)
    }

    pub(super) fn page_node(&self, id: &str) -> Option<&NodeId> {
        self.page_owner
            .as_ref()
            .filter(|(connection, _)| connection == id)
            .map(|(_, node)| node)
    }

    pub(super) fn owns_page_snapshot(
        &self,
        node: &NodeId,
        id: &str,
        transport: &oxideterm_ssh::SshTransportIdentity,
    ) -> bool {
        self.page_node(id) == Some(node)
            && self
                .page_transport
                .as_ref()
                .is_some_and(|(owner, current)| owner == id && current == transport)
    }

    fn node_for_connection(&self, id: &str) -> Option<NodeId> {
        let router = self.router()?;
        if let Some(node) = self.page_node(id) {
            // Losing a pinned route must not redirect a sidebar action to another node.
            self.router_for_node(node, id)?;
            return Some(node.clone());
        }
        router.node_id_for_connection(id)
    }

    pub(super) fn preferences(
        &self,
        id: &str,
    ) -> Option<(Option<String>, oxideterm_settings::HostToolOverrides)> {
        let router = &self.ssh_consumer_context.as_ref()?.node_router;
        let node = self.node_for_connection(id)?;
        router.runtime_store().host_tool_preferences(&node)
    }

    pub(super) fn connection_allows_host_tools(&self, connection_id: &str) -> bool {
        if connection_id == LOCAL_HOST_CONNECTION_ID {
            return true;
        }
        // The pool can expose a connection before the router binds a node.
        if self
            .registry
            .get(connection_id)
            .is_some_and(|handle| handle.requires_dedicated_consumers())
        {
            return false;
        }
        self.node_for_connection(connection_id)
            .and_then(|node| self.router()?.available_node_ssh_tools(&node))
            .map_or_else(
                || self.page_node(connection_id).is_none(),
                |tools| tools.host_tools,
            )
    }

    pub(super) fn router(&self) -> Option<&NodeRouter> {
        self.ssh_consumer_context
            .as_ref()
            .map(|ctx| &ctx.node_router)
    }

    pub(super) fn prompt_handler(&self) -> Option<Arc<dyn SshPromptHandler>> {
        Some(self.ssh_consumer_context.as_ref()?.prompt_handler.clone())
    }

    pub(super) fn monitor_connections(
        &self,
        summaries: Option<&[ConnectionPoolEntrySummary]>,
        messages: Option<&HostToolsMessages>,
        connection_labels: &HashMap<String, String>,
    ) -> Vec<MonitorConnectionOption> {
        let mut connections = if let Some(summaries) = summaries {
            let mut connections = summaries
                .iter()
                .filter(|summary| summary.is_displayed_in_pool())
                .map(MonitorConnectionOption::from_pool_summary)
                .collect::<Vec<_>>();
            apply_connection_labels(&mut connections, connection_labels);
            connections
        } else {
            let mut connections = self
                .registry
                .list_connection_summaries()
                .iter()
                .map(MonitorConnectionOption::from_pool_summary)
                .collect::<Vec<_>>();
            apply_connection_labels(&mut connections, connection_labels);
            connections.sort_by_cached_key(monitor_connection_label);
            connections
        };
        connections.retain(|item| self.connection_allows_host_tools(&item.connection_id));
        // The local target stays last so an existing SSH selection keeps its
        // position. It appears once the localized label has been delivered.
        if let Some(label) = messages.map(|messages| messages.local_connection_label.clone()) {
            connections.push(MonitorConnectionOption::local(label));
        }
        connections
    }
    pub(super) fn connection_os_type(&self, connection_id: &str) -> Option<String> {
        if connection_id == LOCAL_HOST_CONNECTION_ID {
            return Some(local_host_os_type().to_string());
        }
        self.registry.get(connection_id).map(|handle| {
            handle
                .remote_env()
                .map(|environment| environment.os_type)
                .unwrap_or_else(|| "Unknown".to_string())
        })
    }
    pub(super) fn node_action_target(
        &self,
        node: &NodeId,
        id: &str,
    ) -> Option<(HostCaptureTarget, oxideterm_ssh::SshTransportIdentity)> {
        let route = self
            .router_for_node(node, id)?
            .resolve_connection_now(node)
            .ok()?;
        if route.connection_id != id
            || route.handle.requires_dedicated_consumers()
            || route.handle.command_channel_state().blocked()
        {
            return None;
        }
        // Snapshot lookup and asynchronous submission must use the same physical route.
        let transport = route.handle.transport_identity()?;
        let target = HostCommandTarget::SshAction(route.handle, transport.clone());
        Some((Arc::new(target), transport))
    }

    pub(super) fn host_command_target(
        &self,
        connection_id: &str,
        snapshot: Option<(ContextSidebarTool, Duration)>,
    ) -> Option<HostCaptureTarget> {
        if !self.connection_allows_host_tools(connection_id) {
            return None;
        }
        if connection_id == LOCAL_HOST_CONNECTION_ID {
            return Some(Arc::new(HostCommandTarget::Local));
        }
        let handle = self.registry.get(connection_id)?;
        if handle.command_channel_state().blocked() {
            return None;
        }
        let shell = snapshot.map(|(tool, timeout)| {
            self.snapshot_shells
                .borrow_mut()
                .entry(tool)
                .or_insert_with(|| Arc::new(oxideterm_ssh::SshSnapshotShell::new(timeout)))
                .clone()
        });
        let target = if let Some(shell) = shell {
            HostCommandTarget::SshSnapshot(handle, shell)
        } else {
            HostCommandTarget::Ssh(handle)
        };
        Some(Arc::new(target))
    }
    pub(super) fn remote_env_detection_running(&self, connection_id: &str) -> bool {
        self.registry
            .get(connection_id)
            .is_some_and(|handle| handle.remote_env_detection_running())
    }
}

impl HostToolsEntity {
    pub(super) fn release_page_owner(&mut self) {
        if let HostBackend::Desktop(desktop) = &mut self.backend
            && let Some((id, node)) = desktop.page_owner.take()
            && desktop.node_for_connection(&id).as_ref() != Some(&node)
        {
            // Until the workspace supplies the primary title, show the endpoint.
            self.connection_labels.remove(&id);
        }
    }

    pub fn node_for_connection(&self, id: &str) -> Option<NodeId> {
        match &self.backend {
            HostBackend::Desktop(desktop) => desktop.node_for_connection(id),
            HostBackend::Bridge(_) => None,
        }
    }

    pub(super) fn update_snapshot_timeouts(&self) {
        if let HostBackend::Desktop(host) = &self.backend {
            for (&tool, shell) in host.snapshot_shells.borrow().iter() {
                shell.set_idle_timeout(self.snapshot_idle_timeout(tool));
            }
        }
    }

    pub(super) fn desktop_sampler(
        &self,
        host: &DesktopHost,
        id: &str,
        report: &oxideterm_ssh::SshSamplerDiagnostics,
    ) -> Option<(Arc<dyn ResourceSampler>, String)> {
        if !host.connection_allows_host_tools(id) {
            return None;
        }
        if id == LOCAL_HOST_CONNECTION_ID {
            return Some((
                Arc::new(LocalResourceSampler),
                local_host_os_type().to_owned(),
            ));
        }
        self.remote_sampler(host.registry.get(id)?, report)
    }

    pub(super) fn sampling_state_available(handle: &oxideterm_ssh::SshConnectionHandle) -> bool {
        use oxideterm_ssh::ConnectionState;
        matches!(
            handle.state(),
            ConnectionState::Active | ConnectionState::Idle | ConnectionState::Connecting
        )
    }

    pub(super) fn remote_sampler(
        &self,
        handle: oxideterm_ssh::SshConnectionHandle,
        report: &oxideterm_ssh::SshSamplerDiagnostics,
    ) -> Option<(Arc<dyn ResourceSampler>, String)> {
        // Environment detection owns the dialect used by both samplers.
        if !Self::sampling_state_available(&handle) || handle.command_channel_state().blocked() {
            return None;
        }
        let os = handle.remote_env()?.os_type;
        #[cfg(test)]
        if let Some(sampler) = self.test_resource_sampler.as_ref() {
            return Some((sampler.clone(), os));
        }
        Some((report.sampler(handle), os))
    }
}
