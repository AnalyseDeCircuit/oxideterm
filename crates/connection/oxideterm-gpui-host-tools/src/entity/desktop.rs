use super::*;

pub(super) struct DesktopHost {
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
    pub(super) fn preferences(
        &self,
        id: &str,
    ) -> Option<(Option<String>, oxideterm_settings::HostToolOverrides)> {
        let router = &self.ssh_consumer_context.as_ref()?.node_router;
        let node = router.node_id_for_connection(id)?;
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
        self.router().is_none_or(|router| {
            router
                .node_id_for_connection(connection_id)
                .and_then(|id| router.available_node_ssh_tools(&id))
                .is_none_or(|tools| tools.host_tools)
        })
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
        summaries: &[ConnectionPoolEntrySummary],
        messages: Option<&HostToolsMessages>,
        connection_labels: &HashMap<String, String>,
    ) -> Vec<MonitorConnectionOption> {
        let mut connections = if !summaries.is_empty() {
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
                .list()
                .into_iter()
                .map(MonitorConnectionOption::from_connection_info)
                .collect::<Vec<_>>();
            apply_connection_labels(&mut connections, connection_labels);
            connections.sort_by(|left, right| {
                monitor_connection_label(left).cmp(&monitor_connection_label(right))
            });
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
    pub(crate) fn prepare_tool_environment(&self) {
        if self.visibility.sidebar_is_visible()
            && !self.waiting_for_transport()
            && let HostBackend::Desktop(host) = &self.backend
            && let Some(id) = self.selected_connection_id()
            && id != LOCAL_HOST_CONNECTION_ID
            && host.connection_allows_host_tools(id)
        {
            host.registry.ensure_remote_env_detection(id);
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
        let handle = host.registry.get(id)?;
        use oxideterm_ssh::ConnectionState;
        if !matches!(
            handle.state(),
            ConnectionState::Active | ConnectionState::Idle | ConnectionState::Connecting
        ) {
            return None;
        }
        // Environment detection owns the dialect used by both samplers.
        if handle.command_channel_state().blocked() {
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
