use super::*;
use oxideterm_connection_monitor::ResourceSamplingConfig;
use oxideterm_ssh::{SshConnectionHandle, SshTransportIdentity};

// The bar owns only its system probe. Retry limits belong to the connection
// and the physical SSH transport stays with the node.
struct Probe {
    handle: SshConnectionHandle,
    transport: SshTransportIdentity,
    interval: u64,
    registry: ProfilerRegistry,
}

impl Drop for Probe {
    fn drop(&mut self) {
        let id = self.handle.connection_id();
        // Only a lost route counts as a failed read. A normal unmount or
        // cadence change releases the worker without consuming a retry.
        if !HostToolsEntity::sampling_state_available(&self.handle)
            || !self.handle.has_open_transport()
            || self.handle.transport_identity().as_ref() != Some(&self.transport)
        {
            self.registry.interrupt_monitor(id);
        }
        self.registry.stop(id);
    }
}

#[derive(Default)]
pub(super) struct Samples {
    probe: Option<Probe>,
    demand: Option<Arc<oxideterm_connection_monitor::MonitorDemand>>,
}

impl Samples {
    pub(super) fn pause(&mut self) {
        self.probe = None;
        self.demand = None;
    }

    pub(super) fn current(
        &mut self,
        host: &HostToolsEntity,
        id: &str,
        interval: u64,
        runtime: &HostToolsRuntime,
        updates: &tokio::sync::mpsc::Sender<()>,
        active: bool,
    ) -> (Option<Arc<ResourceMetrics>>, ProfilerState) {
        let HostBackend::Desktop(desktop) = &host.backend else {
            self.pause();
            return Default::default();
        };
        let Some((handle, transport)) = desktop
            .registry
            .get(id)
            .filter(|handle| {
                !handle.requires_dedicated_consumers()
                    && HostToolsEntity::sampling_state_available(handle)
                    && handle.has_open_transport()
                    && !handle.command_channel_state().blocked()
            })
            .and_then(|handle| {
                handle
                    .transport_identity()
                    .map(|transport| (handle, transport))
            })
        else {
            self.pause();
            return Default::default();
        };

        // A process or container page also has a profiler, but no system samples.
        if let Some(config) = host.running_config.filter(|config| config.system)
            && desktop.profiler_transports.get(id) == Some(&transport)
            && let Some(sample) = host.profiler_registry.system_sample(id)
        {
            self.probe = None;
            if interval < config.sample_interval_secs {
                host.profiler_registry
                    .share_monitor_interval(id, interval, &mut self.demand);
            } else {
                self.demand = None;
            }
            return sample;
        }
        self.demand = None;

        if self.probe.as_ref().is_none_or(|probe| {
            probe.handle.connection_id() != id
                || probe.interval != interval
                || probe.transport != transport
                || !probe.registry.owns_monitor(id)
        }) {
            self.pause();
            let report = oxideterm_ssh::SshSamplerDiagnostics::default();
            let Some((sampler, os)) = host.remote_sampler(handle.clone(), &report) else {
                return Default::default();
            };
            let registry = host.profiler_registry.with_shared_sampling_sessions();
            registry.set_background_throttled(!active);
            let config = ResourceSamplingConfig {
                sample_interval_secs: interval,
                system: true,
                gpu: false,
                processes: false,
                docker: false,
                containers: false,
                ..Default::default()
            };
            if !registry.start_with_sampler_on_config(
                id,
                sampler,
                os,
                config,
                Some(updates.clone()),
                runtime.clone(),
            ) {
                return Default::default();
            }
            self.probe = Some(Probe {
                handle,
                transport,
                interval,
                registry,
            });
        }
        let Some(probe) = &self.probe else {
            return Default::default();
        };
        probe.registry.set_background_throttled(!active);
        probe.registry.system_sample(id).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxideterm_connection_monitor::{ProfilerUpdate, SamplingTarget};
    use oxideterm_ssh::{ConnectionConsumer, ConnectionState, RemoteEnvInfo, SshConfig};

    #[gpui::test]
    fn quick_monitor_shares_page_samples_and_stops_on_link_loss(cx: &mut gpui::TestAppContext) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        let registry = SshConnectionRegistry::default();
        let handle = registry.acquire(
            SshConfig::default(),
            ConnectionConsumer::NodeRouter("bar".into()),
        );
        let id = handle.connection_id();
        handle.set_physical(Arc::new("transport"));
        registry.mark_state(id, ConnectionState::Active).unwrap();
        handle.set_remote_env(RemoteEnvInfo {
            os_type: "Linux".into(),
            ..RemoteEnvInfo::unknown()
        });
        let (tx, rx) = tokio::sync::mpsc::channel(1);
        let host = cx.new(|cx| HostToolsEntity::new(tx, rx, registry.clone(), cx));
        host.update(cx, |host, cx| {
            host.test_resource_sampler = Some(Arc::new(
                crate::entity::tests::VisibilityCountingSampler::default(),
            ));
            let (tx, mut rx) = tokio::sync::mpsc::channel(1);
            let mut bar = Samples::default();
            let current = |bar: &mut Samples, host: &HostToolsEntity| {
                bar.current(host, id, 5, runtime.handle(), &tx, true)
            };
            let show =
                |host: &mut HostToolsEntity, visibility, cx: &mut Context<HostToolsEntity>| {
                    host.update_lifecycle(
                        visibility,
                        Default::default(),
                        Default::default(),
                        runtime.handle().clone(),
                        false,
                        cx,
                    );
                };
            assert_eq!(current(&mut bar, host), (None, ProfilerState::Running));
            let original = bar.probe.as_ref().unwrap().registry.clone();
            show(host, HostToolsVisibility::VisibleSidebar, cx);
            let mut metrics = ResourceMetrics::empty(1000, MetricsSource::Full);
            metrics.cpu_percent = Some(43.);
            assert!(host.profiler_registry.record_metrics(ProfilerUpdate {
                connection_id: id.into(),
                metrics
            }));
            assert_eq!(current(&mut bar, host).0.unwrap().cpu_percent, Some(43.));
            assert_eq!(original.state(id), None);
            show(host, HostToolsVisibility::Hidden, cx);
            assert_eq!(current(&mut bar, host), (None, ProfilerState::Running));
            runtime.block_on(async {
                tokio::time::timeout(Duration::from_secs(2), rx.recv())
                    .await
                    .unwrap()
                    .unwrap();
            });
            registry.mark_state(id, ConnectionState::LinkDown).unwrap();
            assert!(handle.has_open_transport());
            assert_eq!(current(&mut bar, host), (None, ProfilerState::Stopped));
            let status = || {
                host.profiler_registry
                    .sampling_status(id, SamplingTarget::Monitor)
            };
            assert_eq!(status().failures, 1);
            registry.retire_connection(id).unwrap();
            assert_eq!(status(), Default::default());
        });
    }
}
