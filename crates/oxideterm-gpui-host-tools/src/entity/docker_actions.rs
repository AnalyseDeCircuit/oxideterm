use super::*;

/// Docker actions are shared by the AI tool; the Docker panel was retired in
/// favor of the Container panel. This module keeps the action executor and
/// reliable-delivery plumbing that the AI bridge still depends on.
impl HostToolsEntity {
    pub(crate) fn start_docker_action(
        &mut self,
        request: HostDockerActionRequest,
        runtime: HostToolsRuntime,
        cx: &mut Context<Self>,
    ) -> Vec<HostToolsNotice> {
        if self.host_docker_operations.action_running.is_some() {
            return vec![HostToolsNotice::DockerActionAlreadyRunning];
        }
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
        self.host_docker_operations.action_running = Some(request.clone());
        let connection_id = request.connection_id.clone();
        let spawned = self.spawn_docker_action(
            command.command,
            request,
            HOST_DOCKER_ACTION_TIMEOUT,
            HOST_DOCKER_ACTION_MAX_OUTPUT_SIZE,
            runtime,
        );
        if !spawned {
            self.host_docker_operations.action_running = None;
            return vec![HostToolsNotice::DockerConnectionMissing];
        }
        // A start/stop/restart changes the inventory; wake the container
        // sampler so the panel reflects it without waiting for the next tick.
        let _ = self.request_container_sampling_refresh(&connection_id);
        cx.notify();
        Vec::new()
    }

    pub(crate) fn finish_host_docker_action(
        &mut self,
        delivery: HostDockerActionDelivery,
        cx: &mut Context<Self>,
    ) {
        if self.host_docker_operations.action_running.as_ref() != Some(&delivery.request) {
            return;
        }
        self.host_docker_operations.action_running = None;
        cx.emit(HostToolsEvent::ShowNotice(
            HostToolsNotice::DockerActionFinished {
                container_name: delivery.request.container_name,
                succeeded: delivery.result.unwrap_or(false),
            },
        ));
        self.request_profiler_refresh(delivery.request.connection_id.clone(), cx);
        let _ = self.request_container_sampling_refresh(&delivery.request.connection_id);
        cx.notify();
    }
}
