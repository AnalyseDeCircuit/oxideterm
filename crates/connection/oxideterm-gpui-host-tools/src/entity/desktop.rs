use super::*;

pub(super) struct DesktopHost {
    pub(super) docker_monitor: Option<super::docker_monitor::MonitorSession>,
    pub(super) profiler_update_tx: tokio::sync::mpsc::Sender<()>,
    pub(super) registry: SshConnectionRegistry,
    pub(super) page_transport: Option<(String, oxideterm_ssh::SshTransportIdentity)>,
    pub(super) profiler_transports:
        std::collections::HashMap<String, oxideterm_ssh::SshTransportIdentity>,
    /// Physical transport that should still own the container discovery marker.
    pub(super) container_discovery_transport: Option<(String, oxideterm_ssh::SshTransportIdentity)>,
    ssh_consumer_context: Option<HostToolsSshConsumerContext>,
}
#[derive(Clone)]
struct HostToolsSshConsumerContext {
    node_router: NodeRouter,
    prompt_handler: Arc<dyn SshPromptHandler>,
    managed_key_resolver: ManagedKeyResolver,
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
            profiler_transports: Default::default(),
            container_discovery_transport: None,
            ssh_consumer_context: None,
        }
    }
    pub(super) fn set_consumer_context(
        &mut self,
        node_router: NodeRouter,
        prompt_handler: Arc<dyn SshPromptHandler>,
        managed_key_resolver: ManagedKeyResolver,
    ) {
        self.ssh_consumer_context = Some(HostToolsSshConsumerContext {
            node_router,
            prompt_handler,
            managed_key_resolver,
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
        connection_id == LOCAL_HOST_CONNECTION_ID
            || self.ssh_consumer_context.as_ref().is_none_or(|context| {
                let router = &context.node_router;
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

    pub(super) fn remote_sampler(
        &self,
        handle: oxideterm_ssh::SshConnectionHandle,
        node: Option<NodeId>,
    ) -> Arc<dyn ResourceSampler> {
        if let Some(sampler) = self.dedicated_sampler(node) {
            return Arc::new(sampler);
        }
        Arc::new(handle)
    }

    pub(super) fn prompt_handler(&self) -> Option<Arc<dyn SshPromptHandler>> {
        Some(self.ssh_consumer_context.as_ref()?.prompt_handler.clone())
    }

    pub(super) fn dedicated_sampler(
        &self,
        node: Option<NodeId>,
    ) -> Option<oxideterm_ssh::DedicatedNodeResourceSampler> {
        if let Some(context) = self.ssh_consumer_context.as_ref()
            && let Some(node_id) = node
            && context
                .node_router
                .node_runtime_snapshot(&node_id)
                .is_some_and(|snapshot| {
                    snapshot
                        .config
                        .ssh_channel_strategy
                        .requires_dedicated_consumers()
                })
        {
            return Some(oxideterm_ssh::DedicatedNodeResourceSampler::new(
                context.node_router.clone(),
                node_id,
                context.prompt_handler.clone(),
                context.managed_key_resolver.clone(),
            ));
        }
        None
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
    pub(super) fn host_command_target(&self, connection_id: &str) -> Option<HostCaptureTarget> {
        if !self.connection_allows_host_tools(connection_id) {
            return None;
        }
        if connection_id == LOCAL_HOST_CONNECTION_ID {
            return Some(Arc::new(HostCommandTarget::Local));
        }
        self.registry
            .get(connection_id)
            .map(|h| Arc::new(HostCommandTarget::Ssh(h)) as HostCaptureTarget)
    }
    pub(super) fn remote_env_detection_running(&self, connection_id: &str) -> bool {
        self.registry
            .get(connection_id)
            .is_some_and(|handle| handle.remote_env_detection_running())
    }
}

impl HostToolsEntity {
    pub(super) fn desktop_sampler(
        &self,
        host: &DesktopHost,
        id: &str,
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
        let os = handle.remote_env()?.os_type;
        #[cfg(test)]
        if let Some(sampler) = self.test_resource_sampler.as_ref() {
            return Some((sampler.clone(), os));
        }
        let node = host
            .router()
            .and_then(|router| router.node_id_for_connection(id));
        Some((host.remote_sampler(handle, node), os))
    }
}
