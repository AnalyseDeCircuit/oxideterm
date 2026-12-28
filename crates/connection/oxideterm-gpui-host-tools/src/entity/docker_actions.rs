use super::*;

/// Docker actions are shared by the AI tool; the Docker panel was retired in
/// favor of the Container panel. This module keeps the action executor and
/// reliable-delivery plumbing that the AI bridge still depends on.
impl HostToolsEntity {
    fn docker_target(&self, id: &str) -> Option<DockerTarget> {
        match &self.backend {
            #[cfg(not(target_family = "wasm"))]
            HostBackend::Desktop(host) if id != LOCAL_HOST_CONNECTION_ID => {
                use oxideterm_ssh::ConnectionState;
                let handle = host.registry.get(id)?;
                if !matches!(
                    handle.state(),
                    ConnectionState::Active | ConnectionState::Idle
                ) || !handle.has_open_transport()
                {
                    return None;
                }
                handle.transport_identity().map(DockerTarget::Ssh)
            }
            HostBackend::Bridge(bridge) => bridge.os_type(id).map(|_| DockerTarget::LocalOrBridge),
            #[cfg(not(target_family = "wasm"))]
            HostBackend::Desktop(_) => Some(DockerTarget::LocalOrBridge),
        }
    }

    pub(super) fn retire_stale_docker_action(&mut self, cx: &mut Context<Self>) {
        if let Some(request) = &self.host_docker_operations.action_running
            && self.docker_target(&request.connection_id).as_ref()
                != Some(&self.host_docker_operations.target)
        {
            // Losing this transport cancels the waiter, so there will be no
            // completion from which to infer whether the command ran.
            self.host_docker_operations = HostDockerOperationsState::new();
            cx.emit(HostToolsEvent::ShowNotice(
                HostToolsNotice::ActionOutcomeUnknown,
            ));
            cx.notify();
        }
    }

    pub(super) fn retire_docker_action(&mut self, id: &str) {
        if self
            .host_docker_operations
            .action_running
            .as_ref()
            .is_some_and(|request| request.connection_id == id)
        {
            self.host_docker_operations = HostDockerOperationsState::new();
        }
    }

    pub(crate) fn start_docker_action(
        &mut self,
        request: HostDockerActionRequest,
        route: Option<&HostCaptureTarget>,
        runtime: HostToolsRuntime,
        cx: &mut Context<Self>,
    ) -> Vec<HostToolsNotice> {
        self.retire_stale_docker_action(cx);
        if self.host_docker_operations.action_running.is_some() {
            return vec![HostToolsNotice::DockerActionAlreadyRunning];
        }
        let Some(target) = self.docker_target(&request.connection_id) else {
            return vec![HostToolsNotice::DockerConnectionMissing];
        };
        let Some(os_type) = self.connection_os_type(&request.connection_id) else {
            return vec![HostToolsNotice::DockerConnectionMissing];
        };
        let command = match build_docker_action_command(
            &os_type,
            &request.container_id,
            request.action.clone(),
        ) {
            Ok(command) => command,
            Err(_) => return vec![HostToolsNotice::DockerActionFailed],
        };
        let request = Arc::new(request);
        let Some(task) = self.spawn_docker_action(
            command.command,
            request.clone(),
            HOST_DOCKER_ACTION_TIMEOUT,
            HOST_DOCKER_ACTION_MAX_OUTPUT_SIZE,
            route,
            runtime,
        ) else {
            return vec![HostToolsNotice::DockerConnectionMissing];
        };
        self.host_docker_operations = HostDockerOperationsState {
            action_running: Some(request),
            task: Some(task),
            target,
        };
        cx.notify();
        Vec::new()
    }

    pub(crate) fn finish_host_docker_action(
        &mut self,
        delivery: HostDockerActionDelivery,
        cx: &mut Context<Self>,
    ) {
        if !self
            .host_docker_operations
            .action_running
            .as_ref()
            .is_some_and(|running| Arc::ptr_eq(running, &delivery.request))
        {
            return;
        }
        let same_target = self.docker_target(&delivery.request.connection_id).as_ref()
            == Some(&self.host_docker_operations.target);
        self.host_docker_operations = HostDockerOperationsState::new();
        let Some(succeeded) = Self::confirmed_action_outcome(
            delivery.result,
            HostToolsNotice::DockerActionFailed,
            cx,
        ) else {
            return;
        };
        if !same_target {
            cx.notify();
            return;
        }
        cx.emit(HostToolsEvent::ShowNotice(
            HostToolsNotice::DockerActionFinished {
                container_name: delivery.request.container_name.clone(),
                succeeded,
            },
        ));
        self.request_profiler_refresh(delivery.request.connection_id.clone(), cx);
        let _ = self.request_container_sampling_refresh(&delivery.request.connection_id);
        cx.notify();
    }
}
