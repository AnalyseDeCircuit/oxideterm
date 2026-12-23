use super::*;
use oxideterm_connection_monitor::container::{clamp_interval, effective_interval};
use oxideterm_ssh::{DockerMonitor, DockerMonitorError, DockerMonitorSample, SshTransportIdentity};
use tokio::sync::{mpsc, watch};

pub(crate) type MonitorOwner = (String, SshTransportIdentity);

// The panel is the only reader. Neither the shared profiler nor the ordinary
// container action state should ever acquire this inventory or channel.
pub(crate) struct MonitorSession {
    owner: MonitorOwner,
    pub(crate) sample: Option<Result<DockerMonitorSample, DockerMonitorError>>,
    cadence: watch::Sender<Duration>,
    worker: tokio::task::AbortHandle,
    _delivery: Task<()>,
}

impl Drop for MonitorSession {
    fn drop(&mut self) {
        self.worker.abort();
    }
}

impl MonitorSession {
    pub(crate) fn refresh(&self) {
        self.cadence.send_modify(|_| {});
    }
}

impl HostToolsEntity {
    pub(crate) fn docker_monitor(&self) -> Option<&MonitorSession> {
        let HostBackend::Desktop(host) = &self.backend else {
            return None;
        };
        host.docker_monitor.as_ref()
    }

    pub(crate) fn docker_monitor_owner(&self) -> Option<MonitorOwner> {
        let HostBackend::Desktop(host) = &self.backend else {
            return None;
        };
        let id = self.selected_connection_id()?;
        if id == LOCAL_HOST_CONNECTION_ID
            || self.active_tool() != ContextSidebarTool::Container
            || !self.effective_sampling_config().containers
            || self.waiting_for_transport()
            || !host.connection_allows_host_tools(id)
            || host.prompt_handler().is_none()
            || host.connection_os_type(id)?.eq_ignore_ascii_case("windows")
        {
            return None;
        }
        let handle = host.registry.get(id)?;
        if !handle.has_open_transport()
            || !handle.allows_additional_channels()
            || !handle.allows_target_operations()
        {
            return None;
        }
        Some((id.to_owned(), handle.transport_identity()?))
    }

    pub(crate) fn sync_docker_monitor(&mut self) -> bool {
        let Some(session) = self.docker_monitor() else {
            return false;
        };
        if self.docker_monitor_owner().as_ref() != Some(&session.owner) {
            self.stop_docker_monitor();
            return false;
        }
        let interval = self.docker_monitor_interval();
        if *session.cadence.borrow() != interval {
            session.cadence.send_replace(interval);
        }
        true
    }

    pub(crate) fn stop_docker_monitor(&mut self) {
        if let HostBackend::Desktop(host) = &mut self.backend {
            host.docker_monitor = None;
        }
    }

    fn docker_monitor_interval(&self) -> Duration {
        effective_interval(
            !self.window_active,
            clamp_interval(self.monitoring.container_sampling_interval_secs),
        )
    }

    pub(crate) fn start_docker_monitor(
        &mut self,
        owner: MonitorOwner,
        i18n: &I18n,
        cx: &mut Context<Self>,
    ) {
        if self.docker_monitor_owner().as_ref() != Some(&owner) {
            return;
        }
        let HostBackend::Desktop(host) = &self.backend else {
            return;
        };
        let (Some(runtime), Some(handler), Some(handle)) = (
            self.lifecycle_runtime.clone(),
            host.prompt_handler(),
            host.registry.get(&owner.0),
        ) else {
            return;
        };
        let node = host
            .router()
            .and_then(|router| router.node_id_for_connection(&owner.0));
        let dedicated = host.dedicated_sampler(node);
        let transport = owner.1.clone();
        let instructions = i18n.t("sidebar.host_container.sudo.prompt");
        let password = i18n.t("sidebar.host_container.sudo.password");
        let audit = self.host_tool_audit(
            AuditCaptureKind::Query,
            &owner.0,
            "docker_sudo_monitor",
            None,
        );
        self.stop_docker_monitor();
        self.cancel_page_reads(cx);
        self.remove_profiler_connection(&owner.0);
        let (cadence, mut refresh) = watch::channel(self.docker_monitor_interval());
        let (tx, mut rx) = mpsc::channel(1);
        let worker = runtime
            .spawn(async move {
                let result = DockerMonitor::open(
                    handle,
                    transport,
                    dedicated,
                    handler.as_ref(),
                    instructions,
                    password,
                )
                .await;
                audit.finish(Some(result.is_ok()), None, None);
                let (mut monitor, mut sample) = match result {
                    Ok(value) => value,
                    Err(error) => {
                        let _ = tx.send(Err(error)).await;
                        return;
                    }
                };
                loop {
                    if tx.send(Ok(sample)).await.is_err() {
                        return;
                    }
                    let interval = *refresh.borrow_and_update();
                    if let Ok(Err(_)) = tokio::time::timeout(interval, refresh.changed()).await {
                        return;
                    }
                    match monitor.refresh().await {
                        Ok(next) => sample = next,
                        Err(error) => {
                            let _ = tx.send(Err(error)).await;
                            return;
                        }
                    }
                }
            })
            .abort_handle();
        let source = cadence.clone();
        let delivery = cx.spawn(async move |weak, cx| {
            loop {
                let sample = rx
                    .recv()
                    .await
                    .unwrap_or(Err(DockerMonitorError::Unavailable));
                let failed = sample.is_err();
                let delivered = weak.update(cx, |tools, cx| {
                    if !tools.sync_docker_monitor() {
                        return false;
                    }
                    let HostBackend::Desktop(host) = &mut tools.backend else {
                        return false;
                    };
                    let Some(session) = host
                        .docker_monitor
                        .as_mut()
                        .filter(|session| session.cadence.same_channel(&source))
                    else {
                        return false;
                    };
                    session.sample = Some(sample);
                    cx.notify();
                    true
                });
                if failed || !matches!(delivered, Ok(true)) {
                    break;
                }
            }
        });
        if let HostBackend::Desktop(host) = &mut self.backend {
            host.docker_monitor = Some(MonitorSession {
                owner,
                sample: None,
                cadence,
                worker,
                _delivery: delivery,
            });
        }
        cx.notify();
    }
}
