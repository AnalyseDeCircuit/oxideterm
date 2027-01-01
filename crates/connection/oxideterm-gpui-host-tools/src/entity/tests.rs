use super::*;
use gpui::TestAppContext;
use oxideterm_connection_monitor::multiplexer::{MuxKind, MuxNode, MuxStatus};
use oxideterm_connection_monitor::{
    GPU_END_MARKER, ProfilerState, ResourceSampleShell, ResourceSamplerFuture,
};
use oxideterm_ssh::{AuthMethod, ConnectionConsumer, RemoteEnvInfo, SshCommandOutput, SshConfig};
use std::sync::atomic::{AtomicUsize, Ordering};

#[test]
fn sampling_controls_update_only_their_own_persisted_interval() {
    use ContextSidebarTool::*;
    use oxideterm_settings::HostToolsSettings;

    let monitor: &[u64] = &[2, 5, 10, 15, 30, 60];
    let snapshot: &[u64] = &[0, 5, 10, 15, 30, 60];
    let mut settings = HostToolsSettings::default();
    for (tool, presets, input, expected) in [
        (Monitor, monitor, 0, 2),
        (Processes, monitor, 59, 60),
        (Gpu, &[1, 2, 5, 10, 15, 30][..], 0, 1),
        (Container, &[5, 15, 30, 60][..], 10, 5),
        (Services, snapshot, 3, 5),
        (Logs, snapshot, 12, 10),
        (Ports, snapshot, 16, 15),
        (Filesystems, snapshot, 28, 30),
    ] {
        assert_eq!(tool.sampling_interval_presets(), Some(presets));
        assert_eq!(
            tool.supports_optional_snapshot_polling(),
            presets == snapshot
        );
        tool.set_sampling_interval_secs(&mut settings, input);
        assert_eq!(tool.sampling_interval_secs(&settings), Some(expected));
    }
    for tool in [Tmux, Schedules, Packages, Redis] {
        tool.set_sampling_interval_secs(&mut settings, 60);
        assert_eq!(tool.sampling_interval_presets(), None);
        assert_eq!(tool.sampling_interval_secs(&settings), None);
        assert!(!tool.supports_optional_snapshot_polling());
    }
    assert_eq!(
        settings,
        HostToolsSettings {
            monitor_sampling_interval_secs: 2,
            processes_sampling_interval_secs: 60,
            gpu_sampling_interval_secs: 1,
            container_sampling_interval_secs: 5,
            services_sampling_interval_secs: 5,
            logs_sampling_interval_secs: 10,
            ports_sampling_interval_secs: 15,
            filesystems_sampling_interval_secs: 30,
            ..Default::default()
        }
    );
}

#[gpui::test]
fn snapshot_timer_tracks_visibility_tool_and_monitoring(cx: &mut TestAppContext) {
    use ContextSidebarTool::{Logs, Tmux};
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let (tx, rx) = tokio::sync::mpsc::channel(1);
    let entity = cx.new(|cx| HostToolsEntity::new(tx, rx, SshConnectionRegistry::default(), cx));
    let config = oxideterm_connection_monitor::ResourceSamplingConfig {
        system: false,
        gpu: false,
        docker: false,
        containers: false,
        processes: false,
        ..Default::default()
    };
    let apply = |host: &mut HostToolsEntity, secs, cx: &mut Context<HostToolsEntity>| {
        let mut settings = host.monitoring.clone();
        settings.logs_sampling_interval_secs = secs;
        host.apply_monitoring_settings(
            HostToolsVisibility::VisibleSidebar,
            settings,
            config,
            runtime.handle().clone(),
            cx,
        );
    };
    entity.update(cx, |host, cx| {
        host.messages = Some(HostToolsMessages::default());
        host.test_snapshot_dispatches = Some(Vec::new());
        host.select_tool(Logs, cx);
        host.select_connection("alpha".into(), None, cx);
        apply(host, 0, cx);
        assert!(host.snapshot_poll_task.is_none());
        assert_eq!(host.snapshot_idle_timeout(Logs), Duration::from_secs(30));
        apply(host, 5, cx);
        assert_eq!(host.snapshot_idle_timeout(Logs), Duration::from_secs(15));
        assert_eq!(
            host.snapshot_poll_key,
            Some((Logs, "alpha".into(), 5, true))
        );
    });
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_secs(5));
    cx.run_until_parked();
    entity.update(cx, |host, cx| {
        assert_eq!(host.test_snapshot_dispatches.as_deref(), Some(&[Logs][..]));
        host.set_window_active(false, cx);
        assert_eq!(host.snapshot_idle_timeout(Logs), Duration::from_secs(45));
        host.select_connection("beta".into(), None, cx);
        assert_eq!(
            host.snapshot_poll_key,
            Some((Logs, "beta".into(), 5, false))
        );
    });
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_secs(10));
    cx.run_until_parked();
    entity.read_with(cx, |host, _| {
        assert_eq!(host.test_snapshot_dispatches.as_deref(), Some(&[Logs][..]));
    });
    cx.executor().advance_clock(Duration::from_secs(5));
    cx.run_until_parked();
    entity.update(cx, |host, cx| {
        assert_eq!(
            host.test_snapshot_dispatches.as_deref(),
            Some(&[Logs, Logs][..])
        );
        host.monitoring.logs_enabled = false;
        apply(host, 5, cx);
        assert!(host.snapshot_poll_task.is_none());
        host.monitoring.logs_enabled = true;
        apply(host, 5, cx);
        assert!(host.snapshot_poll_task.is_some());
        apply(host, 0, cx);
        assert!(host.snapshot_poll_task.is_none());
        apply(host, 5, cx);
        assert!(host.snapshot_poll_task.is_some());
        host.select_tool(Tmux, cx);
        assert!(host.snapshot_poll_task.is_none());
        host.select_tool(Logs, cx);
        assert!(host.snapshot_poll_task.is_some());
        host.update_lifecycle(
            HostToolsVisibility::Hidden,
            host.monitoring.clone(),
            config,
            runtime.handle().clone(),
            false,
            cx,
        );
        assert!(host.snapshot_poll_task.is_none());
        assert_eq!(host.snapshot_poll_key, None);
    });
}

fn log_request() -> HostLogSnapshotRequest {
    HostLogSnapshotRequest {
        connection_id: "alpha".into(),
        preset: LogPreset::All,
        limit: HOST_LOG_SNAPSHOT_LIMIT,
        feedback: HostSnapshotFeedback::Silent,
        failure_fallback: "failed".into(),
    }
}

#[gpui::test]
fn failed_log_deliveries_park_polling_until_explicit_retry(cx: &mut TestAppContext) {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let (tx, rx) = tokio::sync::mpsc::channel(1);
    let entity = cx.new(|cx| HostToolsEntity::new(tx, rx, SshConnectionRegistry::default(), cx));
    entity.update(cx, |host, cx| {
        host.visibility = HostToolsVisibility::VisibleSidebar;
        host.lifecycle_runtime = Some(runtime.handle().clone());
        host.monitoring.logs_sampling_interval_secs = 5;
        host.messages = Some(HostToolsMessages::default());
        host.test_snapshot_dispatches = Some(Vec::new());
        host.select_tool(ContextSidebarTool::Logs, cx);
        host.select_connection("alpha".into(), None, cx);
    });
    for (delay, expected) in [(10, 1), (60, 2), (300, 2)] {
        entity.update(cx, |host, _| {
            let request = log_request();
            host.host_logs.running = Some(request.clone());
            host.host_logs.snapshot_in_flight = true;
            host.reliable_delivery_tx
                .send(super::delivery::HostToolsReliableDelivery::LogSnapshot(
                    HostLogSnapshotDelivery {
                        request,
                        result: Err(()),
                    },
                ))
                .unwrap();
        });
        cx.run_until_parked();
        if expected == 1 {
            cx.executor().advance_clock(Duration::from_secs(6));
            entity.update(cx, |host, cx| {
                host.select_tool(ContextSidebarTool::Ports, cx);
                host.select_tool(ContextSidebarTool::Logs, cx);
                let mut settings = host.global_monitoring().clone();
                settings.logs_sampling_interval_secs = 0;
                host.apply_monitoring_settings(
                    host.visibility,
                    settings,
                    host.sampling_config,
                    runtime.handle().clone(),
                    cx,
                );
                assert_eq!(host.refresh_state().retry_after_secs, 4);
                host.refresh_current_tool(false, cx);
                assert!(host.snapshot_poll_task.is_none());
            });
            cx.executor().advance_clock(Duration::from_secs(4));
            cx.run_until_parked();
            entity.update(cx, |host, cx| {
                assert_eq!(host.test_snapshot_dispatches.as_deref(), Some(&[][..]));
                let mut settings = host.global_monitoring().clone();
                settings.logs_sampling_interval_secs = 15;
                host.apply_monitoring_settings(
                    host.visibility,
                    settings,
                    host.sampling_config,
                    runtime.handle().clone(),
                    cx,
                );
            });
        } else {
            cx.executor().advance_clock(Duration::from_secs(delay));
        }
        cx.run_until_parked();
        entity.read_with(cx, |host, _| {
            assert_eq!(
                host.test_snapshot_dispatches.as_ref().unwrap(),
                &vec![ContextSidebarTool::Logs; expected]
            );
        });
    }
    entity.update(cx, |host, cx| {
        host.select_tool(ContextSidebarTool::Ports, cx);
        host.select_tool(ContextSidebarTool::Logs, cx);
        host.request_active_tool_snapshot(HostSnapshotFeedback::Toast, cx);
        assert_eq!(host.test_snapshot_dispatches.as_deref(),Some(&[ContextSidebarTool::Logs; 2][..]));
        assert!(host.refresh_state().stopped);
        host.refresh_current_tool(true,cx);
        assert_eq!(host.test_snapshot_dispatches.as_deref(),Some(&[ContextSidebarTool::Logs; 3][..]));
        assert!(host.snapshot_poll_task.is_none());
        let request = log_request();
        host.host_logs.running = Some(request.clone());
        host.host_logs.snapshot_in_flight = true;
        host.reliable_delivery_tx.send(super::delivery::HostToolsReliableDelivery::LogSnapshot(HostLogSnapshotDelivery {
            request, result: Ok(SshCommandOutput {
                stdout: "===HOST_LOGS===\n__OXIDE_LOG_CAPABILITY__\tfull\tlinux_systemd\n===HOST_LOGS_END===\n".into(),
                stderr: String::new(), exit_code: Some(0), truncated:false,
            })
        })).unwrap();
    });
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_secs(15));
    cx.run_until_parked();
    entity.read_with(cx, |host, _| {
        assert_eq!(
            host.test_snapshot_dispatches.as_deref(),
            Some(&[ContextSidebarTool::Logs; 4][..])
        );
    });
}

#[gpui::test]
fn switching_away_and_back_rejects_an_identical_old_log_reply(cx: &mut TestAppContext) {
    let (tx, rx) = tokio::sync::mpsc::channel(1);
    let entity = cx.new(|cx| HostToolsEntity::new(tx, rx, SshConnectionRegistry::default(), cx));
    entity.update(cx, |host, cx| {
        host.select_tool(ContextSidebarTool::Logs, cx);
        host.select_connection("alpha".into(), None, cx);
        let request = log_request();
        host.host_logs.running = Some(request.clone());
        host.host_logs.snapshot_in_flight = true;
        let stale = host.reliable_delivery_tx.clone();
        host.host_ports.expanded_index = Some(3);
        host.ui.host_process_expanded_pid = Some("42".into());
        host.select_connection("beta".into(), None, cx);
        assert_eq!(host.ui.host_process_expanded_pid, None);
        assert_eq!(host.host_ports.expanded_index, None);
        assert!(!host.host_logs.snapshot_in_flight);
        host.select_connection("alpha".into(), None, cx);
        host.host_logs.running = Some(request.clone());
        host.host_logs.snapshot_in_flight = true;
        stale
            .send(super::delivery::HostToolsReliableDelivery::LogSnapshot(
                HostLogSnapshotDelivery {
                    request,
                    result: Err(()),
                },
            ))
            .unwrap();
    });
    cx.run_until_parked();
    entity.read_with(cx, |host, _| {
        assert_eq!(host.host_logs.running.as_ref(), Some(&log_request()));
        assert!(host.host_logs.snapshot_in_flight);
        assert!(host.host_logs.snapshot.is_none());
        assert_eq!(host.refresh_state().failures, 0);
        assert!(host.page_failure.is_none());
    });
}

#[gpui::test]
fn manual_first_read_resumes_once_and_respects_local_tool_overrides(cx: &mut TestAppContext) {
    use HostToolsVisibility::{Hidden, VisibleSidebar};
    use oxideterm_settings::{HostToolChange, HostToolId, HostToolOverrides};
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let (tx, rx) = tokio::sync::mpsc::channel(1);
    let entity = cx.new(|cx| HostToolsEntity::new(tx, rx, SshConnectionRegistry::default(), cx));
    entity.update(cx, |host, cx| {
        let mut overrides = HostToolOverrides::default();
        overrides
            .set(HostToolId::Ports, HostToolChange::IntervalSecs(Some(0)))
            .unwrap();
        overrides
            .set(HostToolId::Processes, HostToolChange::Enabled(Some(false)))
            .unwrap();
        let mut defaults = host.global_monitoring().clone();
        defaults.ports_sampling_interval_secs = 5;
        host.set_monitoring_defaults(defaults.clone(), cx);
        host.set_local_host_overrides(&overrides);
        host.messages = Some(HostToolsMessages::default());
        host.test_snapshot_dispatches = Some(Vec::new());
        host.select_tool(ContextSidebarTool::Ports, cx);
        let show = |host: &mut HostToolsEntity, visibility, cx: &mut Context<HostToolsEntity>| {
            host.update_lifecycle(
                visibility,
                defaults.clone(),
                Default::default(),
                runtime.handle().clone(),
                false,
                cx,
            );
        };
        show(host, VisibleSidebar, cx);
        assert_eq!(
            host.selected_connection_id(),
            Some(LOCAL_HOST_CONNECTION_ID)
        );
        assert_eq!(host.monitoring.ports_sampling_interval_secs, 0);
        assert_eq!(host.global_monitoring().ports_sampling_interval_secs, 5);
        assert!(!host.monitoring.processes_enabled);
        assert!(host.snapshot_poll_task.is_none());
        assert_eq!(
            host.test_snapshot_dispatches.as_deref(),
            Some(&[ContextSidebarTool::Ports][..])
        );
        for _ in 0..2 {
            host.host_ports.snapshot_in_flight = true;
            show(host, Hidden, cx);
            assert!(!host.host_ports.snapshot_in_flight);
            show(host, VisibleSidebar, cx);
        }
        assert_eq!(
            host.test_snapshot_dispatches.as_deref(),
            Some(&[ContextSidebarTool::Ports; 2][..])
        );
        host.select_connection("remote".into(), None, cx);
        assert_eq!(host.monitoring, defaults);
    });
}

#[gpui::test]
fn filesystem_panel_routes_search_edits_only_while_focused(cx: &mut TestAppContext) {
    let (profiler_update_tx, profiler_update_rx) = tokio::sync::mpsc::channel(1);
    let entity = cx.new(|cx| {
        HostToolsEntity::new(
            profiler_update_tx,
            profiler_update_rx,
            SshConnectionRegistry::default(),
            cx,
        )
    });
    entity.update(cx, |entity, _cx| {
        let input = HostToolsTextInput::FilesystemSearch;
        entity.ui.focus_input(input);
        assert!(entity.replace_text_input(input, None, "/卷"));
        assert_eq!(entity.filesystem_search_value(), Some("/卷"));

        entity.ui.focus_input(HostToolsTextInput::PortSearch);
        assert!(!entity.replace_text_input(input, None, "stray commit"));
        assert_eq!(entity.filesystem_search_value(), None);
        entity.ui.focus_input(input);
        assert_eq!(entity.filesystem_search_value(), Some("/卷"));
    });
}

#[derive(Default)]
pub(super) struct VisibilityCountingSampler {
    shell_open_count: Arc<AtomicUsize>,
    shell_close_count: Arc<AtomicUsize>,
}

impl ResourceSampler for VisibilityCountingSampler {
    fn open_shell<'a>(
        &'a self,
        _init_command: &'a str,
        _timeout: Duration,
    ) -> ResourceSamplerFuture<'a, Result<Box<dyn ResourceSampleShell>, String>> {
        let shell_open_count = self.shell_open_count.clone();
        let shell_close_count = self.shell_close_count.clone();
        Box::pin(async move {
            shell_open_count.fetch_add(1, Ordering::SeqCst);
            Ok(Box::new(VisibilityCountingShell { shell_close_count })
                as Box<dyn ResourceSampleShell>)
        })
    }
}

struct VisibilityCountingShell {
    shell_close_count: Arc<AtomicUsize>,
}

impl ResourceSampleShell for VisibilityCountingShell {
    fn sample_until<'a>(
        &'a mut self,
        _command: &'a str,
        end_marker: &'a str,
        _timeout: Duration,
        _max_output_size: usize,
    ) -> ResourceSamplerFuture<'a, Result<String, oxideterm_connection_monitor::ResourceSampleError>>
    {
        Box::pin(async move {
            if end_marker == GPU_END_MARKER {
                return Ok(concat!(
                    "===NVIDIA_STATUS===\navailable\n",
                    "===NVIDIA_GPUS===\n",
                    "0, GPU-a, 00000000:01:00.0, NVIDIA L40S, 555.42, P0, 10, 2, 512, 46068, 41, 50, 350, N/A\n",
                    "===NVIDIA_GPU_QUERY_EXIT===\n0\n",
                    "===NVIDIA_PROCESSES===\n",
                    "===NVIDIA_GPU_END==="
                )
                .to_string());
            }
            Ok("===END===\n".to_string())
        })
    }

    fn close<'a>(&'a mut self) -> ResourceSamplerFuture<'a, Result<(), String>> {
        Box::pin(async move {
            self.shell_close_count.fetch_add(1, Ordering::SeqCst);
            Ok(())
        })
    }
}

fn wait_for_counter(counter: &AtomicUsize, expected: usize) {
    let deadline = Instant::now() + Duration::from_secs(2);
    while counter.load(Ordering::SeqCst) < expected {
        assert!(
            Instant::now() < deadline,
            "counter did not reach {expected} before the deadline"
        );
        std::thread::yield_now();
    }
}

#[gpui::test]
fn single_channel_is_excluded_while_shared_monitor_and_process_refresh_still_work(
    cx: &mut TestAppContext,
) {
    use oxideterm_connection_monitor::SamplingTarget;

    // Keep the worker parked so the manual reservation remains observable.
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let registry = SshConnectionRegistry::default();
    let terminal = registry.acquire(
        SshConfig {
            ssh_channel_strategy: serde_json::from_str(r#""dedicated_per_consumer""#).unwrap(),
            ..Default::default()
        },
        ConnectionConsumer::Terminal("foreground".into()),
    );
    let shared = registry.acquire(
        SshConfig {
            host: "shared.example".into(),
            ..Default::default()
        },
        ConnectionConsumer::NodeRouter("shared".into()),
    );
    for handle in [&terminal, &shared] {
        handle.set_physical(Arc::new("transport"));
        registry
            .mark_state(
                handle.connection_id(),
                oxideterm_ssh::ConnectionState::Active,
            )
            .unwrap();
        handle.set_remote_env(RemoteEnvInfo {
            os_type: "Linux".into(),
            ..RemoteEnvInfo::unknown()
        });
    }
    let id = shared.connection_id();
    let (tx, rx) = tokio::sync::mpsc::channel(1);
    let entity = cx.new(|cx| HostToolsEntity::new(tx, rx, registry, cx));
    entity.update(cx, |host, cx| {
        host.visibility = HostToolsVisibility::VisibleSidebar;
        host.set_messages(HostToolsMessages::default());
        let connections = host.monitor_connections();
        assert_eq!(
            connections
                .iter()
                .map(|row| row.connection_id.as_str())
                .collect::<Vec<_>>(),
            [id, LOCAL_HOST_CONNECTION_ID]
        );
        assert!(host.host_command_target(terminal.connection_id()).is_none());
        let HostBackend::Desktop(desktop) = &host.backend else {
            unreachable!()
        };
        assert!(
            host.desktop_sampler(desktop, terminal.connection_id(), &host.sampler_report)
                .is_none()
        );
        host.select_connection(id.into(), None, cx);
        for (tool, target) in [
            (ContextSidebarTool::Monitor, SamplingTarget::Monitor),
            (ContextSidebarTool::Processes, SamplingTarget::Processes),
        ] {
            host.active_tool = tool;
            host.profiler_registry.start_with_sampler_on_config(
                id,
                Arc::new(VisibilityCountingSampler {
                    shell_open_count: Default::default(),
                    shell_close_count: Default::default(),
                }),
                "Linux",
                host.effective_sampling_config(),
                None,
                runtime.handle().clone(),
            );
            assert!(
                !host.profiler_registry.sampling_status(id, target).in_flight,
                "{tool:?}"
            );
            host.refresh_current_tool(false, cx);
            assert!(
                host.profiler_registry.sampling_status(id, target).in_flight,
                "{tool:?}"
            );
        }
    });
}

#[gpui::test]
fn visibility_preserves_only_monitor_metrics_across_window_occlusion(cx: &mut TestAppContext) {
    use HostToolsVisibility::{Hidden, OccludedSidebar, VisibleSidebar};
    use oxideterm_connection_monitor::{ProfilerUpdate, parse_top_processes};

    // Keep the sampler parked so the first frame after resuming has no new sample.
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let registry = SshConnectionRegistry::default();
    let handle = registry.acquire(
        SshConfig {
            host: "monitor.example".into(),
            ..Default::default()
        },
        ConnectionConsumer::NodeRouter("monitor".into()),
    );
    let id = handle.connection_id();
    handle.set_physical(Arc::new("first transport"));
    registry
        .mark_state(id, oxideterm_ssh::ConnectionState::Active)
        .unwrap();
    handle.set_remote_env(RemoteEnvInfo {
        os_type: "Linux".into(),
        ..RemoteEnvInfo::unknown()
    });
    let (tx, rx) = tokio::sync::mpsc::channel(1);
    let entity = cx.new(|cx| HostToolsEntity::new(tx, rx, registry, cx));
    entity.update(cx, |host, cx| {
        let show = |host: &mut HostToolsEntity, visibility, cx: &mut Context<HostToolsEntity>| {
            host.update_lifecycle(
                visibility,
                Default::default(),
                Default::default(),
                runtime.handle().clone(),
                false,
                cx,
            );
        };
        let profiler = host.profiler_registry.clone();
        let record = |timestamp_ms, cpu, rx| {
            let mut metrics = ResourceMetrics::empty(timestamp_ms, MetricsSource::Full);
            metrics.cpu_percent = Some(cpu);
            metrics.net_rx_bytes_per_sec = Some(rx);
            metrics.top_processes = parse_top_processes("===TOPPROCS===\n42\t1.5\tdemo\n===END===");
            assert!(profiler.record_metrics(ProfilerUpdate {
                connection_id: id.into(),
                metrics
            }));
        };
        let occluded = OccludedSidebar {
            detached_window: false,
        };
        show(host, VisibleSidebar, cx);
        record(1000, 10.0, 100);
        record(2000, 20.0, 200);
        assert_eq!(profiler.latest(id).unwrap().top_processes[0].pid, "42");
        for _ in 0..2 {
            show(host, occluded, cx);
            assert_eq!(profiler.state(id), None);
            assert!(host.lifecycle_refresh_task.is_none());
            assert_eq!(
                host.monitor_current(id).0.unwrap().net_rx_bytes_per_sec,
                Some(200)
            );
            show(host, VisibleSidebar, cx);
            assert_eq!(
                host.profiler_current(id),
                Some((None, ProfilerState::Running))
            );
            let retained = host.monitor_current(id).0.unwrap();
            assert_eq!(retained.cpu_percent, Some(20.0));
            assert!(retained.top_processes.is_empty());
        }
        record(8000, 30.0, 300);
        assert_eq!(host.monitor_current(id).0.unwrap().cpu_percent, Some(30.0));
        assert_eq!(
            host.monitor_trend_history(id)
                .iter()
                .map(|s| (s.cpu_percent, s.rx_bytes_per_sec))
                .collect::<Vec<_>>(),
            [
                (Some(10.0), Some(100)),
                (Some(20.0), Some(200)),
                (None, None),
                (Some(30.0), Some(300))
            ]
        );

        show(host, occluded, cx);
        handle.set_physical(Arc::new("replacement transport"));
        show(host, VisibleSidebar, cx);
        assert_eq!(host.monitor_current(id), (None, ProfilerState::Stopped));
        assert!(host.monitor_trend_history(id).is_empty());
        handle.set_remote_env(RemoteEnvInfo {
            os_type: "Linux".into(),
            ..RemoteEnvInfo::unknown()
        });
        host.command_channels_changed(id, cx);
        assert_eq!(host.monitor_current(id), (None, ProfilerState::Running));
        assert!(host.monitor_trend_history(id).is_empty());
        record(9000, 40.0, 400);
        show(host, occluded, cx);
        show(host, Hidden, cx);
        show(host, VisibleSidebar, cx);
        assert!(host.monitor_trend_history(id).is_empty());

        record(10000, 50.0, 500);
        show(host, occluded, cx);
        show(host, VisibleSidebar, cx);
        host.select_tool(ContextSidebarTool::Processes, cx);
        assert_eq!(
            host.profiler_current(id),
            Some((None, ProfilerState::Running))
        );
        host.select_tool(ContextSidebarTool::Monitor, cx);
        assert_eq!(host.monitor_current(id), (None, ProfilerState::Running));

        record(11000, 60.0, 600);
        show(host, occluded, cx);
        let mut disabled = host.monitoring.clone();
        disabled.monitor_enabled = false;
        host.set_monitoring_defaults(disabled, cx);
        show(host, VisibleSidebar, cx);
        assert!(host.monitor_trend_history(id).is_empty());

        host.set_messages(HostToolsMessages::default());
        record(12000, 70.0, 700);
        show(host, occluded, cx);
        show(host, VisibleSidebar, cx);
        host.select_connection_for_active_tool(LOCAL_HOST_CONNECTION_ID.into(), None, cx);
        assert_eq!(
            host.selected_connection_id(),
            Some(LOCAL_HOST_CONNECTION_ID)
        );
        host.select_connection_for_active_tool(id.into(), None, cx);
        assert_eq!(host.monitor_current(id), (None, ProfilerState::Running));
    });
}

pub(super) struct NoPrompts;
impl SshPromptHandler for NoPrompts {
    fn keyboard_interactive(
        &self,
        _: oxideterm_ssh::KeyboardInteractivePromptRequest,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<
                    Output = Result<
                        oxideterm_ssh::KeyboardInteractiveResponses,
                        oxideterm_ssh::SshPromptError,
                    >,
                > + Send
                + '_,
        >,
    > {
        unreachable!("sampling must not prompt")
    }
}

#[gpui::test]
fn quick_monitor_isolates_pooled_nodes_and_rejects_stale_schedule_actions(cx: &mut TestAppContext) {
    use oxideterm_connection_monitor::{ProfilerUpdate, parse_scheduled_task_snapshot};
    use oxideterm_settings::{HostToolChange, HostToolId};

    // Keep commands parked so the assertions inspect admission without executing them.
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let registry = SshConnectionRegistry::default();
    let router = NodeRouter::new(registry.clone());
    let first = NodeId::new("first");
    let second = NodeId::new("second");
    let handle = registry.acquire(
        SshConfig::default(),
        ConnectionConsumer::NodeRouter(first.0.clone()),
    );
    let id = handle.connection_id();
    let connect = |name: &'static str| {
        handle.set_physical(Arc::new(name));
        handle.set_remote_env(RemoteEnvInfo {
            os_type: "Linux".into(),
            ..RemoteEnvInfo::unknown()
        });
    };
    connect("original");
    registry
        .mark_state(id, oxideterm_ssh::ConnectionState::Active)
        .unwrap();
    let bind = |node: &NodeId| {
        router.upsert_node(node.clone(), SshConfig::default());
        router.bind_connection(node, id).unwrap();
    };
    let (tx, rx) = tokio::sync::mpsc::channel(1);
    let host = cx.new(|cx| HostToolsEntity::new(tx, rx, registry, cx));
    host.update(cx, |host, cx| {
        host.set_ssh_consumer_context(router.clone(), Arc::new(NoPrompts));
        host.select_connection(id.into(), None, cx);
        host.update_lifecycle(
            HostToolsVisibility::VisibleSidebar,
            Default::default(),
            Default::default(),
            runtime.handle().clone(),
            true,
            cx,
        );
        let record = |host: &HostToolsEntity, timestamp, cpu| {
            let mut metrics = ResourceMetrics::empty(timestamp, MetricsSource::Full);
            metrics.cpu_percent = Some(cpu);
            assert!(host.profiler_registry.record_metrics(ProfilerUpdate {
                connection_id: id.into(),
                metrics
            }));
        };
        record(host, 1000, 12.);
        bind(&first);
        host.refresh_lifecycle_tick(cx);
        assert_eq!(host.profiler_registry.latest(id), None);
        record(host, 2000, 43.);
        bind(&second);
        assert_eq!(router.node_id_for_connection(id).as_ref(), Some(&second));
        let inspect = |host: &mut HostToolsEntity, node| {
            host.inspect_ai_node(node, "overview", false, runtime.handle())
                .unwrap()
                .0
        };
        assert_eq!(inspect(host, &first)["cpuPercent"], 43.);
        assert_eq!(inspect(host, &second), serde_json::Value::Null);
        assert!(host.select_terminal_monitor(&second, id, cx));
        host.sync_selected_sampling(cx);
        assert_eq!(inspect(host, &second), serde_json::Value::Null);

        // The action must remain tied to the transport that supplied its service unit.
        host.host_schedules.snapshot_connection_id = Some(id.into());
        host.host_schedules.snapshot = Some(Arc::new(parse_scheduled_task_snapshot(concat!(
            "===SCHEDULED_TASKS===\n__OXIDE_SCHEDULE_CAPABILITY__\tfull\tlinux_systemd\n",
            "ROW\tbackup.timer\tBackup\tsystemd\tdaily\t-\troot\t",
            "yes\tyes\t-\t-\t-\t-\tbackup.service\n",
            "===SCHEDULED_TASKS_END==="
        ))));
        let run = |host: &mut HostToolsEntity, node: &NodeId, cx: &mut Context<HostToolsEntity>| {
            host.execute_ai_action(node, id.into(), "schedule", "run", "backup.timer", None, cx)
        };
        assert_eq!(
            run(host, &first, cx),
            Err("Refresh scheduled tasks before controlling this task.".into())
        );
        assert!(host.host_schedules.action_running.is_none());
        run(host, &second, cx).unwrap();
        assert_eq!(
            host.host_schedules.action_running.take().unwrap().unit,
            "backup.service"
        );
        host.update_lifecycle(
            HostToolsVisibility::Hidden,
            Default::default(),
            Default::default(),
            runtime.handle().clone(),
            false,
            cx,
        );
        connect("replacement");
        assert_eq!(
            run(host, &second, cx),
            Err("Refresh scheduled tasks before controlling this task.".into())
        );
        assert!(host.host_schedules.action_running.is_none());

        // The same PID could identify a different process after reconnect.
        let signal = |host: &mut HostToolsEntity, cx: &mut Context<HostToolsEntity>| {
            host.execute_ai_action(&second, id.into(), "process", "signal", "42", None, cx)
        };
        assert_eq!(
            signal(host, cx),
            Err("The Host Tools connection is unavailable.".into())
        );
        assert!(host.host_process_actions.running.is_none());
        host.sync_page_transport(cx);
        signal(host, cx).unwrap();
        assert_eq!(
            host.host_process_actions.running.as_ref().unwrap().pid,
            "42"
        );

        router
            .runtime_store()
            .update_temporary_host_tool(
                &first,
                id,
                HostToolId::Container,
                HostToolChange::Enabled(Some(false)),
            )
            .unwrap();
        assert_eq!(
            host.execute_ai_action(
                &first,
                id.into(),
                "docker",
                "restart",
                "abc123def456",
                None,
                cx
            ),
            Err("The requested Host Tool is disabled".into())
        );
    });
}

#[gpui::test]
fn visibility_stops_page_samplers_but_keeps_reliable_actions_and_node_owner(
    cx: &mut TestAppContext,
) {
    // Real Tokio samplers wake delivery tasks from outside the GPUI test scheduler.
    cx.executor().allow_parking();
    let runtime = tokio::runtime::Runtime::new().expect("create test runtime");
    let registry = SshConnectionRegistry::default();
    let node = oxideterm_ssh::NodeId::new("node-visibility");
    let router = NodeRouter::new(registry.clone());
    let node_consumer = ConnectionConsumer::NodeRouter(node.0.clone());
    let config = SshConfig {
        host: "host.example".to_string(),
        username: "alice".to_string(),
        auth: AuthMethod::Agent,
        ..SshConfig::default()
    };
    let handle = registry.acquire(config.clone(), node_consumer.clone());
    router.upsert_node(node.clone(), config);
    router
        .bind_connection(&node, handle.connection_id())
        .unwrap();
    assert!(handle.set_remote_env(RemoteEnvInfo {
        os_type: "Linux".to_string(),
        os_version: None,
        kernel: None,
        arch: None,
        shell: Some("/bin/sh".to_string()),
        home: None,
        zdotdir: None,
        xdg_config_home: None,
        detected_at: 1,
    }));
    let connection_id = handle.connection_id().to_string();
    handle.set_physical(Arc::new("first transport"));
    let other = registry.acquire(
        SshConfig {
            host: "other.example".into(),
            ..Default::default()
        },
        ConnectionConsumer::NodeRouter("other".into()),
    );
    other.set_physical(Arc::new("other transport"));
    // Installing the mock transport does not advance the registry's connection state.
    for id in [handle.connection_id(), other.connection_id()] {
        registry
            .mark_state(id, oxideterm_ssh::ConnectionState::Active)
            .unwrap();
    }
    assert!(other.set_remote_env(handle.remote_env().unwrap()));
    let shell_open_count = Arc::new(AtomicUsize::new(0));
    let shell_close_count = Arc::new(AtomicUsize::new(0));
    let test_sampler: Arc<dyn ResourceSampler> = Arc::new(VisibilityCountingSampler {
        shell_open_count: shell_open_count.clone(),
        shell_close_count: shell_close_count.clone(),
    });
    let (profiler_update_tx, profiler_update_rx) = tokio::sync::mpsc::channel(1);
    let entity =
        cx.new(|cx| HostToolsEntity::new(profiler_update_tx, profiler_update_rx, registry, cx));
    let mut events = cx.events(&entity);
    let monitoring = oxideterm_settings::HostToolsSettings::default();
    let sampling_config = oxideterm_connection_monitor::ResourceSamplingConfig {
        containers: false,
        ..Default::default()
    };

    entity.update(cx, |entity, cx| {
        assert!(entity.lifecycle_refresh_task.is_none());
        entity.lifecycle_runtime = Some(runtime.handle().clone());
        entity.last_pool_refresh = None;
        entity.visibility = HostToolsVisibility::Hidden;
        entity.refresh_lifecycle_tick(cx);
        assert!(entity.last_pool_refresh.is_none());
        assert!(entity.lifecycle_refresh_task.is_none());
        entity.visibility = HostToolsVisibility::VisibleMainTab;
        entity.refresh_lifecycle_tick(cx);
        assert!(entity.last_pool_refresh.is_some());
        assert!(entity.lifecycle_refresh_task.is_some());
        entity.set_ssh_consumer_context(router.clone(), Arc::new(NoPrompts));
        // An explicit request is not a page refresh. Neither the hidden sidebar
        // nor a different selected host/provider may redirect it.
        entity.visibility = HostToolsVisibility::Hidden;
        entity.select_connection(other.connection_id().into(), None, cx);
        entity.active_tool = ContextSidebarTool::Tmux;
        entity.host_tmux.mux.provider = Some(Multiplexer::Zellij);
        let (_, accepted) = entity
            .inspect_ai_node(&node, "tmux", true, runtime.handle())
            .unwrap();
        assert!(accepted);
        assert_eq!(entity.selected_connection_id(), Some(other.connection_id()));
        assert_eq!(entity.host_tmux.mux.provider, Some(Multiplexer::Zellij));
        assert!(entity.host_tmux.mux.snapshot_running.is_none());
        assert!(entity.snapshot_poll_task.is_none());
        entity.clear_ai_reads();
        entity.test_resource_sampler = Some(test_sampler);
        entity.test_snapshot_dispatches = Some(Vec::new());
        entity.messages = Some(HostToolsMessages {
            service_connection_missing: "Service connection missing".to_string(),
            service_load_failed: "Service action failed".to_string(),
            log_load_failed: "Log capture failed".to_string(),
            port_load_failed: "Port capture failed".to_string(),
            filesystem_load_failed: "Filesystem capture failed".to_string(),
            package_load_failed: "Package capture failed".to_string(),
            schedule_load_failed: "Schedule capture failed".to_string(),
            tmux_load_failed: "tmux capture failed".to_string(),
            tmux_unavailable: "tmux unavailable".to_string(),
            local_connection_label: "This machine".to_string(),
            ..HostToolsMessages::default()
        });
        entity.select_connection(connection_id.clone(), None, cx);
        entity.active_tool = ContextSidebarTool::Gpu;
        entity.update_lifecycle(
            HostToolsVisibility::VisibleSidebar,
            monitoring.clone(),
            sampling_config,
            runtime.handle().clone(),
            true,
            cx,
        );
    });

    // The GPU page owns only the detailed sampler, never a summary shell.
    wait_for_counter(&shell_open_count, 1);
    entity.read_with(cx, |entity, _cx| {
        assert_eq!(entity.profiler_registry.state(&connection_id), None);
        assert!(entity.gpu_sampling_is_running(&connection_id));
    });

    let action_request = HostServiceActionRequest {
        connection_id: connection_id.clone(),
        service_id: "ssh.service".to_string(),
        description: "SSH".to_string(),
        action: ServiceActionKind::Restart,
    };
    let reliable_sender = entity.update(cx, |entity, cx| {
        entity.host_services.action_running = Some(action_request.clone());
        entity.update_lifecycle(
            HostToolsVisibility::Hidden,
            monitoring.clone(),
            sampling_config,
            runtime.handle().clone(),
            false,
            cx,
        );
        entity.active_tool = ContextSidebarTool::Services;
        entity.request_active_tool_snapshot(HostSnapshotFeedback::Silent, cx);
        entity.reliable_delivery_tx.clone()
    });

    wait_for_counter(&shell_close_count, 1);
    let hidden_shell_open_count = shell_open_count.load(Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(25));
    assert_eq!(
        shell_open_count.load(Ordering::SeqCst),
        hidden_shell_open_count
    );
    entity.read_with(cx, |entity, _cx| {
        assert_eq!(entity.profiler_registry.state(&connection_id), None);
        assert!(!entity.gpu_sampling_is_running(&connection_id));
        assert!(
            entity
                .test_snapshot_dispatches
                .as_ref()
                .expect("snapshot test hook")
                .is_empty()
        );
    });

    reliable_sender
        .send(super::delivery::HostToolsReliableDelivery::ServiceAction(
            HostServiceActionDelivery {
                request: action_request,
                result: Ok(true),
            },
        ))
        .expect("deliver hidden-page action result");
    cx.run_until_parked();

    entity.read_with(cx, |entity, _cx| {
        assert!(entity.host_services.action_running.is_none());
    });
    assert_eq!(
        events.try_recv().expect("hidden action completion notice"),
        HostToolsEvent::ShowNotice(HostToolsNotice::ServiceActionFinished {
            description: "SSH".to_string(),
            succeeded: true,
        })
    );
    assert!(events.try_recv().is_err());
    assert_eq!(handle.info().ref_count, 1);
    assert_eq!(handle.info().consumers, vec![node_consumer.clone()]);

    entity.update(cx, |entity, cx| {
        entity.update_lifecycle(
            HostToolsVisibility::VisibleSidebar,
            monitoring,
            sampling_config,
            runtime.handle().clone(),
            false,
            cx,
        );
        entity.request_active_tool_snapshot(HostSnapshotFeedback::Silent, cx);
    });

    entity.read_with(cx, |entity, _cx| {
        assert_eq!(
            shell_open_count.load(Ordering::SeqCst),
            hidden_shell_open_count
        );
        assert_eq!(entity.profiler_registry.state(&connection_id), None);
        assert!(!entity.gpu_sampling_is_running(&connection_id));
        assert_eq!(
            entity
                .test_snapshot_dispatches
                .as_ref()
                .expect("snapshot test hook"),
            &[ContextSidebarTool::Services]
        );
    });
    entity.update(cx, |entity, cx| {
        entity.select_tool(ContextSidebarTool::Monitor, cx);
        assert_eq!(
            entity.profiler_registry.state(&connection_id),
            Some(ProfilerState::Running)
        );
        entity.select_tool(ContextSidebarTool::Logs, cx);
        assert_eq!(entity.profiler_registry.state(&connection_id), None);
        entity.select_tool(ContextSidebarTool::Processes, cx);
        assert_eq!(
            entity.profiler_registry.state(&connection_id),
            Some(ProfilerState::Running)
        );
        entity.select_connection_for_active_tool(other.connection_id().into(), None, cx);
        assert_eq!(
            entity.profiler_registry.state(other.connection_id()),
            Some(ProfilerState::Running)
        );
        assert_eq!(entity.profiler_registry.state(&connection_id), None);
        entity.select_connection_for_active_tool(connection_id.clone(), None, cx);
        assert_eq!(entity.profiler_registry.state(other.connection_id()), None);
        assert_eq!(
            entity.profiler_registry.state(&connection_id),
            Some(ProfilerState::Running)
        );
    });
    // A fast reconnect can replace the transport between two pool snapshots.
    handle.set_physical(Arc::new("replacement transport"));
    entity.update(cx, |entity, cx| {
        entity.refresh_pool_snapshot(cx);
        assert_eq!(entity.profiler_registry.state(&connection_id), None);
        assert!(entity.host_command_target(&connection_id).is_some());
        entity.select_tool(ContextSidebarTool::Ports, cx);
        let mut defaults = entity.global_monitoring().clone();
        defaults.processes_enabled = false;
        entity.set_monitoring_defaults(defaults, cx);
        entity.request_host_process_action(
            connection_id.clone(),
            "42".into(),
            Arc::new(zeroize::Zeroizing::new("demo".into())),
            ProcessActionKind::Kill,
            cx,
        );
        assert_eq!(entity.process_confirm_view().unwrap().0.pid, "42");
        assert_eq!(entity.profiler_registry.state(&connection_id), None);
        let mut tools = router.node_ssh_tools(&node).unwrap();
        tools.host_tools = false;
        router.update_node_ssh_tools(&node, tools);
        entity.retire_connection_for_policy(&connection_id, cx);
        assert!(
            entity
                .inspect_ai_node(&node, "tmux", true, runtime.handle())
                .is_err()
        );
        assert!(entity.process_confirm_view().is_none());
        assert_eq!(entity.selected_connection_id(), None);
        assert!(entity.host_command_target(&connection_id).is_none());
        assert!(
            entity
                .host_command_target(LOCAL_HOST_CONNECTION_ID)
                .is_some()
        );
        let HostBackend::Desktop(host) = &entity.backend else {
            unreachable!()
        };
        assert!(
            entity
                .desktop_sampler(host, &connection_id, &Default::default())
                .is_none()
        );
        assert!(
            !entity
                .monitor_connections()
                .iter()
                .any(|item| item.connection_id == connection_id)
        );
    });
    assert_eq!(handle.info().ref_count, 1);
    assert_eq!(handle.info().consumers, vec![node_consumer]);
}

#[gpui::test]
fn process_action_state_and_delivery_are_entity_owned_and_redacted(cx: &mut TestAppContext) {
    let (profiler_update_tx, profiler_update_rx) = tokio::sync::mpsc::channel(1);
    let entity = cx.new(|cx| {
        HostToolsEntity::new(
            profiler_update_tx,
            profiler_update_rx,
            SshConnectionRegistry::default(),
            cx,
        )
    });
    let mut events = cx.events(&entity);
    let display_secret = Arc::new(zeroize::Zeroizing::new(
        "worker --token should-not-reach-delivery".to_string(),
    ));
    let request = HostProcessActionRequest {
        connection_id: "connection-1".to_string(),
        pid: "42".to_string(),
        display_command: display_secret.clone(),
        action: ProcessActionKind::Term,
    };

    let (delivery_tx, delivery) = entity.update(cx, |entity, cx| {
        let invalid_request = HostProcessActionRequest {
            connection_id: "connection-1".to_string(),
            pid: "42".to_string(),
            display_command: display_secret.clone(),
            action: ProcessActionKind::Renice { nice: 20 },
        };
        assert_eq!(
            entity.open_process_action_confirm(invalid_request, cx),
            Some(HostToolsNotice::ProcessInvalidNice)
        );
        assert!(
            entity
                .open_process_action_confirm(request.clone(), cx)
                .is_none()
        );
        let (visible_request, _) = entity.process_confirm_view().unwrap();
        assert!(Arc::ptr_eq(
            &visible_request.display_command,
            &display_secret
        ));
        entity.dismiss_process_confirm(cx);
        assert!(entity.process_confirm_view().is_none());

        let running = HostProcessActionRun {
            connection_id: request.connection_id.clone(),
            pid: request.pid.clone(),
            action: request.action.clone(),
        };
        entity.host_process_actions.running = Some(running.clone());
        (
            entity.reliable_delivery_tx.clone(),
            HostProcessActionDelivery {
                request: running,
                // The delivery type cannot carry captured command output.
                result: Ok(false),
            },
        )
    });

    delivery_tx
        .send(super::delivery::HostToolsReliableDelivery::ProcessAction(
            delivery,
        ))
        .unwrap();
    cx.run_until_parked();

    entity.read_with(cx, |entity, _cx| {
        assert!(entity.host_process_actions.running.is_none());
    });
    let notice = events.try_recv().unwrap();
    assert_eq!(
        notice,
        HostToolsEvent::ShowNotice(HostToolsNotice::ProcessActionFinished {
            pid: "42".to_string(),
            succeeded: false,
        })
    );
    assert!(!format!("{notice:?}").contains(display_secret.as_str()));
    assert!(events.try_recv().is_err());
}

#[gpui::test]
fn docker_actions_reject_missing_hosts_and_ignore_superseded_results(cx: &mut TestAppContext) {
    let runtime = tokio::runtime::Runtime::new().expect("create test runtime");
    let (profiler_update_tx, profiler_update_rx) = tokio::sync::mpsc::channel(1);
    let entity = cx.new(|cx| {
        HostToolsEntity::new(
            profiler_update_tx,
            profiler_update_rx,
            SshConnectionRegistry::default(),
            cx,
        )
    });
    let mut events = cx.events(&entity);
    let action_request = HostDockerActionRequest {
        connection_id: LOCAL_HOST_CONNECTION_ID.to_string(),
        container_id: "abc123def456".to_string(),
        container_name: "web".to_string(),
        action: DockerActionKind::Restart,
    };
    let (action_delivery_tx, action_delivery) = entity.update(cx, |entity, cx| {
        // Without a registered node the action is rejected before capture.
        entity.lifecycle_runtime = Some(runtime.handle().clone());
        assert!(
            entity
                .execute_ai_action(
                    &NodeId::new("missing"),
                    "missing".into(),
                    "docker",
                    "restart",
                    &action_request.container_id,
                    None,
                    cx
                )
                .is_err()
        );
        entity.select_connection(action_request.connection_id.clone(), None, cx);
        let old = Arc::new(action_request.clone());
        entity.host_docker_operations.action_running = Some(old.clone());
        // The guard also covers AI-triggered actions, which never open a dialog.
        assert_eq!(
            entity.start_docker_action(action_request.clone(), None, runtime.handle().clone(), cx),
            vec![HostToolsNotice::DockerActionAlreadyRunning]
        );
        entity.select_connection("other".into(), None, cx);
        assert!(entity.host_docker_operations.action_running.is_none());
        entity.select_connection(action_request.connection_id.clone(), None, cx);
        let retry = Arc::new(action_request);
        entity.host_docker_operations.action_running = Some(retry.clone());
        entity.finish_host_docker_action(
            HostDockerActionDelivery {
                request: old,
                result: Ok(true),
            },
            cx,
        );
        (
            entity.reliable_delivery_tx.clone(),
            HostDockerActionDelivery {
                request: retry,
                // Captured Docker output cannot enter this delivery type.
                result: Ok(false),
            },
        )
    });

    action_delivery_tx
        .send(super::delivery::HostToolsReliableDelivery::DockerAction(
            action_delivery,
        ))
        .unwrap();
    cx.run_until_parked();

    entity.read_with(cx, |entity, _cx| {
        assert!(entity.host_docker_operations.action_running.is_none());
    });
    assert_eq!(
        events.try_recv().unwrap(),
        HostToolsEvent::ShowNotice(HostToolsNotice::DockerConnectionMissing)
    );
    assert_eq!(
        events.try_recv().unwrap(),
        HostToolsEvent::ShowNotice(HostToolsNotice::DockerActionFinished {
            container_name: "web".to_string(),
            succeeded: false,
        })
    );
    assert!(events.try_recv().is_err());
}

#[gpui::test]
fn service_snapshot_actions_and_logs_are_entity_owned_and_redacted(cx: &mut TestAppContext) {
    let runtime = tokio::runtime::Runtime::new().expect("create test runtime");
    let (profiler_update_tx, profiler_update_rx) = tokio::sync::mpsc::channel(1);
    let entity = cx.new(|cx| {
        HostToolsEntity::new(
            profiler_update_tx,
            profiler_update_rx,
            SshConnectionRegistry::default(),
            cx,
        )
    });
    let mut events = cx.events(&entity);
    let snapshot_request = HostServiceSnapshotRequest {
        connection_id: "connection-1".to_string(),
        connection_fallback: "Service connection missing".to_string(),
        failure_fallback: "Service capture failed".to_string(),
    };
    let logs_request = HostServiceLogsRequest {
        generation: 1,
        connection_id: "connection-1".to_string(),
        service_id: "ssh.service".to_string(),
        description: "SSH".to_string(),
        failure_fallback: "Service logs failed".to_string(),
        empty_fallback: "No service logs".to_string(),
    };
    let sender = entity.update(cx, |entity, cx| {
        entity.select_tool(ContextSidebarTool::Services, cx);
        entity.select_connection(snapshot_request.connection_id.clone(), None, cx);
        entity.host_services.snapshot_running = Some(snapshot_request.clone());
        entity.host_services.snapshot_in_flight = true;
        entity.host_services.logs_dialog = Some(HostServiceLogsDialog {
            request: logs_request.clone(),
            output: None,
            error: None,
            loading: true,
        });
        entity.reliable_delivery_tx.clone()
    });
    let secret_marker = "Bearer should-not-reach-service-state";

    let mut details = SnapshotDetails::default();
    let delivery = HostServiceSnapshotDelivery {
        request: snapshot_request,
        result: Ok(SshCommandOutput {
            stdout: secret_marker.into(),
            stderr: secret_marker.into(),
            exit_code: Some(1),
            truncated: false,
        }),
    }
    .prepare(&mut details);
    sender
        .send_observed(
            details,
            super::delivery::HostToolsReliableDelivery::ServiceSnapshot(delivery),
        )
        .unwrap();
    let mut details = SnapshotDetails::default();
    details.record_status(Some(Some(9)));
    sender
        .send_observed(
            details,
            super::delivery::HostToolsReliableDelivery::ServiceLogs(
                HostServiceLogsDelivery {
                    request: HostServiceLogsRequest {
                        generation: 0,
                        ..logs_request.clone()
                    },
                    result: Err(()),
                }
                .prepare(),
            ),
        )
        .unwrap();
    cx.run_until_parked();
    entity.read_with(cx, |host, _| {
        assert!(host.host_services.logs_dialog.as_ref().unwrap().loading);
        assert!(host.dialog_failure.is_none());
    });
    let mut details = SnapshotDetails::default();
    details.record_status(Some(Some(7)));
    sender
        .send_observed(
            details,
            super::delivery::HostToolsReliableDelivery::ServiceLogs(
                HostServiceLogsDelivery {
                    request: logs_request.clone(),
                    result: Ok(SshCommandOutput {
                        stdout: secret_marker.to_string(),
                        stderr: secret_marker.to_string(),
                        exit_code: Some(7),
                        truncated: false,
                    }),
                }
                .prepare(),
            ),
        )
        .unwrap();
    cx.run_until_parked();

    entity.read_with(cx, |entity, _cx| {
        assert!(!entity.host_services.snapshot_in_flight);
        let snapshot = entity.host_services.snapshot.as_ref().unwrap();
        assert_eq!(
            snapshot.status,
            ResourceServiceStatus::Error {
                message: "Service capture failed".to_string(),
            }
        );
        assert!(!format!("{:?}", snapshot.status).contains(secret_marker));
        let dialog = entity.host_services.logs_dialog.as_ref().unwrap();
        assert!(!dialog.loading);
        assert!(dialog.output.is_none());
        assert_eq!(dialog.error.as_deref(), Some("Service logs failed"));
        assert!(!dialog.error.as_deref().unwrap().contains(secret_marker));
        let i18n = I18n::new(oxideterm_i18n::Locale::En);
        assert_eq!(
            entity.dialog_failure.as_ref().unwrap().description(&i18n),
            "Running the query · Command exited with code 7"
        );
        assert_eq!(
            entity.page_failure.as_ref().unwrap().1.description(&i18n),
            "Running the query · Command exited with code 1"
        );
    });
    assert!(events.try_recv().is_err());
    entity.update(cx, |entity, cx| {
        entity.dismiss_service_logs_dialog(cx);
        assert!(entity.dialog_failure.is_none());
    });
    let reply = HostServiceLogsDelivery {
        request: logs_request.clone(),
        result: Ok(SshCommandOutput {
            stdout: format!("{}界{}", "a".repeat(512), "\n".repeat(4001) + "tail"),
            stderr: String::new(),
            exit_code: Some(0),
            truncated: true,
        }),
    }
    .prepare();
    let lines = reply.result.unwrap();
    assert!(lines.truncated);
    assert_eq!(lines.line(1), "界");
    assert_eq!(lines.line(lines.len() - 1), "tail");
    let (sent, closed) = tokio::sync::oneshot::channel::<()>();
    let task = runtime.spawn(async move {
        let _keep = sent;
        std::future::pending::<()>().await;
    });
    entity.update(cx, |host, cx| {
        host.host_services.logs_dialog = Some(HostServiceLogsDialog {
            request: logs_request.clone(),
            output: None,
            error: None,
            loading: true,
        });
        host.host_services.logs_task = Some(task);
        host.dismiss_service_logs_dialog(cx);
    });
    runtime.block_on(async {
        assert!(
            tokio::time::timeout(std::time::Duration::from_secs(2), closed)
                .await
                .expect("closing logs must cancel the capture")
                .is_err()
        );
    });

    let action_request = HostServiceActionRequest {
        connection_id: "connection-1".to_string(),
        service_id: "ssh.service".to_string(),
        description: "SSH".to_string(),
        action: ServiceActionKind::Restart,
    };
    let sender = entity.update(cx, |entity, cx| {
        entity.visibility = HostToolsVisibility::VisibleSidebar;
        entity.lifecycle_runtime = Some(runtime.handle().clone());
        entity.messages = Some(HostToolsMessages {
            service_connection_missing: "Service connection missing".to_string(),
            service_load_failed: "Service capture failed".to_string(),
            log_load_failed: "Log capture failed".to_string(),
            port_load_failed: "Port capture failed".to_string(),
            filesystem_load_failed: "Filesystem capture failed".to_string(),
            package_load_failed: "Package capture failed".to_string(),
            schedule_load_failed: "Schedule capture failed".to_string(),
            tmux_load_failed: "tmux capture failed".to_string(),
            tmux_unavailable: "tmux unavailable".to_string(),
            local_connection_label: "This machine".to_string(),
            ..HostToolsMessages::default()
        });
        entity.select_connection("connection-1".to_string(), None, cx);
        entity.select_tool(ContextSidebarTool::Services, cx);
        assert!(
            entity
                .open_service_action_confirm(action_request.clone(), cx)
                .is_none()
        );
        assert!(entity.service_confirm_view().is_some());
        entity.dismiss_service_confirm(cx);
        assert!(entity.service_confirm_view().is_none());
        entity.host_services.action_running = Some(action_request.clone());
        entity.reliable_delivery_tx.clone()
    });

    let disconnected = SshConnectionRegistry::default().acquire(
        SshConfig::default(),
        ConnectionConsumer::NodeRouter("service".into()),
    );
    let capture = |target| {
        runtime.block_on(
            PendingHostCapture {
                authorized_route: false,
                target: Arc::new(target),
                audit: None,
            }
            .capture_action("exit 7", Duration::from_secs(5), 1024),
        )
    };
    let (result, details) = capture(HostCommandTarget::Ssh(disconnected));
    sender
        .send_observed(
            details,
            super::delivery::HostToolsReliableDelivery::ServiceAction(HostServiceActionDelivery {
                request: action_request.clone(),
                result,
            }),
        )
        .unwrap();
    cx.run_until_parked();
    assert_eq!(
        events.try_recv().unwrap(),
        HostToolsEvent::ShowNotice(HostToolsNotice::ServiceActionFailed)
    );
    entity.update(cx, |host, _| {
        assert!(host.host_services.action_running.is_none());
        host.host_services.action_running = Some(action_request.clone());
    });
    let (result, details) = capture(HostCommandTarget::Local);
    sender
        .send_observed(
            details,
            super::delivery::HostToolsReliableDelivery::ServiceAction(HostServiceActionDelivery {
                request: action_request.clone(),
                result,
            }),
        )
        .unwrap();
    cx.run_until_parked();

    entity.read_with(cx, |entity, _cx| {
        assert!(entity.host_services.action_running.is_none());
        assert_eq!(
            entity.host_services.snapshot.as_ref().unwrap().status,
            ResourceServiceStatus::Error {
                message: "Service connection missing".to_string(),
            }
        );
    });
    assert_eq!(
        events.try_recv().unwrap(),
        HostToolsEvent::ShowNotice(HostToolsNotice::ServiceActionFinished {
            description: "SSH".to_string(),
            succeeded: false,
        })
    );
    assert!(events.try_recv().is_err());
    entity.update(cx, |host, cx| {
        host.host_services.action_running = Some(action_request.clone());
        host.select_connection("other".into(), None, cx);
        host.finish_host_service_action(
            HostServiceActionDelivery {
                request: action_request,
                result: Err(oxideterm_ssh::SshTransportError::CommandOutcomeUnknown.into()),
            },
            cx,
        );
        assert!(host.host_services.action_running.is_none());
        assert!(!host.host_services.snapshot_in_flight);
        assert!(host.host_services.snapshot.is_none());
    });
    cx.run_until_parked();
    assert_eq!(
        events.try_recv().unwrap(),
        HostToolsEvent::ShowNotice(HostToolsNotice::ActionOutcomeUnknown)
    );
    assert!(events.try_recv().is_err());
}

#[gpui::test]
fn tmux_snapshot_action_and_confirm_are_entity_owned_and_redacted(cx: &mut TestAppContext) {
    let runtime = tokio::runtime::Runtime::new().expect("create test runtime");
    let runtime_handle = runtime.handle().clone();
    let (profiler_update_tx, profiler_update_rx) = tokio::sync::mpsc::channel(1);
    let entity = cx.new(|cx| {
        HostToolsEntity::new(
            profiler_update_tx,
            profiler_update_rx,
            SshConnectionRegistry::default(),
            cx,
        )
    });
    let mut events = cx.events(&entity);
    let snapshot_request = HostTmuxSnapshotRequest {
        generation: 1,
        connection_id: "connection-1".to_string(),
        target_user: None,
        feedback: HostSnapshotFeedback::Silent,
        search_query: String::new(),
        failure_fallback: "tmux capture failed".to_string(),
        unavailable_fallback: "tmux unavailable".to_string(),
    };
    let sender = entity.update(cx, |entity, _cx| {
        entity.host_tmux.snapshot_running = Some(snapshot_request.clone());
        entity.host_tmux.snapshot_in_flight = true;
        entity.reliable_delivery_tx.clone()
    });
    let secret_marker = "Authorization: should-not-reach-tmux-state";

    sender
        .send(super::delivery::HostToolsReliableDelivery::TmuxSnapshot(
            HostTmuxSnapshotDelivery {
                sudo_failure: None,
                request: snapshot_request,
                result: Ok(SshCommandOutput {
                    stdout: secret_marker.to_string(),
                    stderr: secret_marker.to_string(),
                    exit_code: Some(1),
                    truncated: false,
                }),
            },
        ))
        .unwrap();
    cx.run_until_parked();

    entity.read_with(cx, |entity, _cx| {
        assert!(!entity.host_tmux.snapshot_in_flight);
        assert_eq!(
            entity.host_tmux.snapshot.as_ref().unwrap().status,
            ResourceTmuxStatus::Error {
                message: "tmux capture failed".to_string(),
            }
        );
        assert!(
            !format!("{:?}", entity.host_tmux.snapshot.as_ref().unwrap().status)
                .contains(secret_marker)
        );
    });
    assert!(events.try_recv().is_err());

    let confirm_request = HostTmuxActionRequest {
        connection_id: "connection-1".to_string(),
        session_id: "$1".to_string(),
        session_name: "work".to_string(),
        target_label: "$1".to_string(),
        action: HostTmuxDestructiveAction::KillSession {
            target: "$1".to_string(),
        },
    };
    let action_request = HostTmuxActionRun {
        connection_id: "connection-1".to_string(),
        session_id: "$1".to_string(),
        session_name: "work".to_string(),
        target_label: "$1".to_string(),
    };
    let sender = entity.update(cx, |entity, cx| {
        assert!(
            entity
                .open_tmux_action_confirm(confirm_request, cx)
                .is_none()
        );
        assert!(entity.tmux_confirm_view().is_some());
        entity.dismiss_tmux_confirm(cx);
        assert!(entity.tmux_confirm_view().is_none());
        let empty_dialog = HostTmuxInputDialog {
            connection_id: "connection-1".to_string(),
            session_id: "$1".to_string(),
            session_name: "work".to_string(),
            target_label: "%1".to_string(),
            value: zeroize::Zeroizing::new("   ".to_string()),
            kind: HostTmuxInputDialogKind::SendPaneCommand {
                target: "%1".to_string(),
            },
        };
        entity.open_tmux_input_dialog(empty_dialog, cx);
        assert_eq!(
            entity.submit_tmux_input(runtime_handle, cx),
            vec![HostToolsNotice::TmuxInputRequired]
        );
        entity.host_tmux.action_running = Some(action_request.clone());
        entity.reliable_delivery_tx.clone()
    });

    sender
        .send(super::delivery::HostToolsReliableDelivery::TmuxAction(
            HostTmuxActionDelivery {
                sudo_failure: None,
                request: action_request,
                // Worker output is intentionally reduced to this boolean.
                result: Ok(false),
            },
        ))
        .unwrap();
    cx.run_until_parked();

    entity.read_with(cx, |entity, _cx| {
        assert!(entity.host_tmux.action_running.is_none());
    });
    assert_eq!(
        events.try_recv().unwrap(),
        HostToolsEvent::ShowNotice(HostToolsNotice::TmuxActionFinished {
            target_label: "$1".to_string(),
            succeeded: false,
        })
    );
    assert!(events.try_recv().is_err());
}

#[gpui::test]
fn mux_capture_failures_are_redacted_and_stale_deliveries_are_ignored(cx: &mut TestAppContext) {
    let (profiler_update_tx, profiler_update_rx) = tokio::sync::mpsc::channel(1);
    let entity = cx.new(|cx| {
        HostToolsEntity::new(
            profiler_update_tx,
            profiler_update_rx,
            SshConnectionRegistry::default(),
            cx,
        )
    });
    let mut events = cx.events(&entity);
    let secret_marker = "Authorization: should-not-reach-mux-state";
    let current = MuxSnapshotRequest {
        target_user: None,
        provider: Multiplexer::Herdr,
        connection_id: "connection-1".to_string(),
        feedback: HostSnapshotFeedback::Silent,
        generation: 3,
    };
    let sender = entity.update(cx, |entity, cx| {
        entity.select_tool(ContextSidebarTool::Tmux, cx);
        entity.select_connection("connection-1".into(), None, cx);
        entity.host_tmux.mux.provider = Some(Multiplexer::Herdr);
        entity.host_tmux.mux.host = "connection-1".to_string();
        entity.host_tmux.mux.snapshot_running = Some(current.clone());
        entity.reliable_delivery_tx.clone()
    });

    sender
        .send(super::delivery::HostToolsReliableDelivery::MuxSnapshot(
            MuxSnapshotDelivery {
                sudo_failure: None,
                request: current.clone(),
                result: Ok(SshCommandOutput {
                    stdout: secret_marker.to_string(),
                    stderr: secret_marker.to_string(),
                    exit_code: Some(1),
                    truncated: false,
                }),
            },
        ))
        .unwrap();
    cx.run_until_parked();

    entity.read_with(cx, |entity, _cx| {
        assert!(entity.host_tmux.mux.snapshot_running.is_none());
        // A capture that contradicts the probe is reported with the panel's
        // own failure text, so nothing from the remote stream rides along.
        assert_eq!(
            entity.host_tmux.mux.snapshot.as_ref().unwrap().status,
            MuxStatus::Error(None)
        );
    });
    assert!(events.try_recv().is_err());

    // An exit status of zero cannot turn an unexpected gateway response into a list.
    entity.update(cx, |host, _| {
        host.host_tmux.mux.snapshot_running = Some(current.clone());
    });
    sender
        .send(super::delivery::HostToolsReliableDelivery::MuxSnapshot(
            MuxSnapshotDelivery {
                sudo_failure: None,
                request: current.clone(),
                result: Ok(SshCommandOutput {
                    stdout: secret_marker.into(),
                    stderr: String::new(),
                    exit_code: Some(0),
                    truncated: false,
                }),
            },
        ))
        .unwrap();
    cx.run_until_parked();
    entity.read_with(cx, |host, _| {
        let i18n = I18n::new(oxideterm_i18n::Locale::En);
        assert_eq!(
            host.page_failure.as_ref().unwrap().1.description(&i18n),
            "Parsing the result · Unrecognized output"
        );
    });

    // A capture that started before the panel moved on answers for a list
    // nobody waits for: same provider, same connection, same feedback, only
    // an older generation. Applying it would clear the in-flight marker of
    // the current capture and leave the replaced inventory on screen.
    let superseded = MuxSnapshotRequest {
        target_user: None,
        generation: 1,
        ..current.clone()
    };
    entity.update(cx, |entity, _cx| {
        entity.host_tmux.mux.snapshot_running = Some(current.clone());
    });
    sender
        .send(super::delivery::HostToolsReliableDelivery::MuxSnapshot(
            MuxSnapshotDelivery {
                sudo_failure: None,
                request: superseded,
                result: Ok(SshCommandOutput {
                    stdout: "dev".to_string(),
                    stderr: String::new(),
                    exit_code: Some(0),
                    truncated: false,
                }),
            },
        ))
        .unwrap();
    cx.run_until_parked();
    entity.read_with(cx, |entity, _cx| {
        assert!(
            entity.host_tmux.mux.snapshot_running.is_some(),
            "a superseded answer must not end the current capture"
        );
        assert_eq!(
            entity
                .host_tmux
                .mux
                .snapshot_running
                .as_ref()
                .map(|request| request.generation),
            Some(current.generation),
            "the current request keeps its slot"
        );
    });
    assert!(events.try_recv().is_err());

    entity.update(cx, |host, cx| {
        host.select_tool(ContextSidebarTool::Tmux, cx);
        host.select_connection("connection-1".into(), None, cx);
        let probe = MuxSnapshotRequest {
            target_user: None,
            provider: Multiplexer::Herdr,
            connection_id: "connection-1".into(),
            feedback: HostSnapshotFeedback::Silent,
            generation: 5,
        };
        host.host_tmux.mux.snapshot_running = Some(probe.clone());
        host.finish_host_mux_snapshot(
            MuxSnapshotDelivery {
                sudo_failure: None,
                request: probe,
                result: Ok(SshCommandOutput {
                    stdout: "===HERDR===\n__OXIDE_HERDR_UNAVAILABLE__\n===HERDR_END===".into(),
                    stderr: String::new(),
                    exit_code: Some(0),
                    truncated: false,
                }),
            },
            cx,
        );
        assert!(host.refresh_state().stopped);
        host.host_tmux.mux.provider = Some(Multiplexer::Zellij);
        assert!(!host.refresh_state().stopped);
        host.host_tmux.mux.provider = Some(Multiplexer::Herdr);
        assert!(host.refresh_state().stopped);
    });
    let sender = entity.read_with(cx, |host, _| host.reliable_delivery_tx.clone());

    // A session subtree follows the same contract: a truncated capture is
    // a failure, never an empty tree, and it keeps no remote text.
    let detail_request = MuxDetailRequest {
        provider: Multiplexer::Herdr,
        connection_id: "connection-1".to_string(),
        session: "default".to_string(),
        generation: 2,
    };
    entity.update(cx, |entity, _cx| {
        entity.host_tmux.mux.detail_running = Some(detail_request.clone());
    });
    sender
        .send(super::delivery::HostToolsReliableDelivery::MuxDetail(
            MuxDetailDelivery {
                sudo_failure: None,
                request: detail_request.clone(),
                result: Ok(SshCommandOutput {
                    stdout: secret_marker.to_string(),
                    stderr: secret_marker.to_string(),
                    exit_code: Some(0),
                    truncated: true,
                }),
            },
        ))
        .unwrap();
    cx.run_until_parked();

    entity.read_with(cx, |entity, _cx| {
        assert!(entity.host_tmux.mux.detail_running.is_none());
        assert!(!entity.host_tmux.mux.details.contains_key("default"));
        assert!(
            entity.host_tmux.mux.detail_failed.contains("default"),
            "a truncated subtree is a failure, not an empty session"
        );
    });
    assert!(events.try_recv().is_err());

    // A delivery from a superseded action must not clear the running slot
    // or report completion for the action the user is waiting on. The two
    // runs share connection, provider, session and label: only the
    // generation tells them apart.
    let active = MuxActionRun {
        provider: Multiplexer::Herdr,
        connection_id: "connection-1".to_string(),
        session: "default".to_string(),
        target_label: "wA:pC".to_string(),
        generation: 9,
    };
    let stale = MuxActionRun {
        generation: 4,
        ..active.clone()
    };
    entity.update(cx, |entity, _cx| {
        entity.host_tmux.mux.action_running = Some(active.clone());
    });
    sender
        .send(super::delivery::HostToolsReliableDelivery::MuxAction(
            MuxActionDelivery {
                sudo_failure: None,
                request: stale,
                result: Ok(true),
            },
        ))
        .unwrap();
    cx.run_until_parked();

    entity.read_with(cx, |entity, _cx| {
        assert_eq!(
            entity
                .host_tmux
                .mux
                .action_running
                .as_ref()
                .map(|run| run.generation),
            Some(active.generation),
            "the older run's completion is not the current action's result"
        );
    });
    assert!(events.try_recv().is_err());

    // Both messages carry the old page epoch. Only the actual mutation owns
    // a completion after the user switches to another host.
    entity.update(cx, |host, cx| {
        host.select_connection("connection-2".into(), None, cx);
        host.host_tmux.mux.provider = Some(Multiplexer::Zellij);
    });
    sender
        .send(super::delivery::HostToolsReliableDelivery::MuxAction(
            MuxActionDelivery {
                sudo_failure: None,
                request: active,
                result: Ok(true),
            },
        ))
        .unwrap();
    cx.run_until_parked();
    assert_eq!(
        events.try_recv().unwrap(),
        HostToolsEvent::ShowNotice(HostToolsNotice::MuxActionSucceeded {
            target_label: "wA:pC".into()
        })
    );
    entity.read_with(cx, |host, _| {
        assert!(!host.mux_action_running());
        assert!(host.host_tmux.mux.snapshot_running.is_none());
    });
}

/// The dialog is the user's typed text: an answer the model will not
/// accept must come back with the text and the reason still in place, and
/// a host that moved under the dialog must not receive the command.
#[gpui::test]
fn mux_input_dialog_answers_its_own_submission(cx: &mut TestAppContext) {
    let runtime = tokio::runtime::Runtime::new().expect("create test runtime");
    let (profiler_update_tx, profiler_update_rx) = tokio::sync::mpsc::channel(1);
    let entity = cx.new(|cx| {
        HostToolsEntity::new(
            profiler_update_tx,
            profiler_update_rx,
            SshConnectionRegistry::default(),
            cx,
        )
    });
    let mut events = cx.events(&entity);
    let target = MuxNode {
        kind: MuxKind::Pane,
        id: "wA:tB:p1".to_string(),
        label: "omp".to_string(),
        children: Vec::new(),
        focused: false,
        status: None,
        agent: None,
        title: None,
        cwd: None,
        orphan_agent: false,
        restore_failed: false,
        tab_count: 0,
        pane_count: 0,
    };
    let dialog = |value: &str, connection_id: &str| MuxInputDialog {
        kind: MuxInputDialogKind::RenamePane {
            target: target.clone(),
        },
        session: "default".to_string(),
        provider: Multiplexer::Herdr,
        connection_id: connection_id.to_string(),
        value: zeroize::Zeroizing::new(value.to_string()),
        error: None,
    };
    entity.update(cx, |entity, _cx| {
        entity.lifecycle_runtime = Some(runtime.handle().clone());
        entity.host_tmux.mux.provider = Some(Multiplexer::Herdr);
        entity.host_tmux.mux.host = "connection-1".to_string();
    });

    // Blank: the dialog stays with its reason.
    entity.update(cx, |entity, cx| {
        entity.ui.host_mux_input_dialog = Some(dialog("   ", "connection-1"));
        entity.submit_mux_input_from_view(cx);
    });
    entity.read_with(cx, |entity, _cx| {
        let stored = entity
            .ui
            .host_mux_input_dialog
            .as_ref()
            .expect("dialog stays");
        assert_eq!(
            stored.error,
            Some("sidebar.multiplexer.inputs.error_required")
        );
        assert!(entity.host_tmux.mux.action_running.is_none());
    });
    assert!(events.try_recv().is_err());

    // Refused by the model's payload grammar: the typed text is kept.
    entity.update(cx, |entity, cx| {
        entity.ui.host_mux_input_dialog = Some(dialog("two\nlines", "connection-1"));
        entity.submit_mux_input_from_view(cx);
    });
    entity.read_with(cx, |entity, _cx| {
        let stored = entity
            .ui
            .host_mux_input_dialog
            .as_ref()
            .expect("dialog stays");
        assert_eq!(stored.value.as_str(), "two\nlines");
        assert_eq!(
            stored.error,
            Some("sidebar.multiplexer.inputs.error_rejected")
        );
        assert!(
            entity.host_tmux.mux.action_running.is_none(),
            "a refused payload never reserves the mutating slot"
        );
    });
    assert!(events.try_recv().is_err());

    // The panel moved to another connection while the dialog was open.
    entity.update(cx, |entity, _cx| {
        entity.host_tmux.mux.host = "connection-2".to_string();
    });
    entity.update(cx, |entity, cx| {
        entity.ui.host_mux_input_dialog = Some(dialog("web", "connection-1"));
        entity.submit_mux_input_from_view(cx);
    });
    entity.read_with(cx, |entity, _cx| {
        assert!(
            entity.ui.host_mux_input_dialog.is_none(),
            "text bound to the old host is dropped, not run here"
        );
        assert!(entity.host_tmux.mux.action_running.is_none());
    });
    assert!(matches!(
        events.try_recv(),
        Ok(HostToolsEvent::ShowNotice(
            HostToolsNotice::MuxConnectionMissing
        ))
    ));

    // A valid payload still cannot start a mutation without its connection.
    entity.update(cx, |entity, cx| {
        entity.ui.host_mux_input_dialog = Some(dialog("web", "connection-2"));
        entity.submit_mux_input_from_view(cx);
    });
    entity.read_with(cx, |entity, _cx| {
        assert!(entity.ui.host_mux_input_dialog.is_none());
        assert!(entity.host_tmux.mux.action_running.is_none());
    });
    assert!(matches!(
        events.try_recv(),
        Ok(HostToolsEvent::ShowNotice(
            HostToolsNotice::MuxConnectionMissing
        ))
    ));
}

/// A pane read belongs to the viewer that asked for it: closing the viewer
/// stops the fetch, and an answer for a replaced capture cannot overwrite
/// the buffer the user is reading.
#[gpui::test]
fn mux_read_delivery_requires_its_own_capture(cx: &mut TestAppContext) {
    let (profiler_update_tx, profiler_update_rx) = tokio::sync::mpsc::channel(1);
    let entity = cx.new(|cx| {
        HostToolsEntity::new(
            profiler_update_tx,
            profiler_update_rx,
            SshConnectionRegistry::default(),
            cx,
        )
    });
    let mut events = cx.events(&entity);
    let current = MuxReadRequest {
        provider: Multiplexer::Herdr,
        connection_id: "connection-1".to_string(),
        session: "default".to_string(),
        target_id: "wA:tB:p1".to_string(),
        target_label: "omp".to_string(),
        generation: 7,
    };
    let sender = entity.update(cx, |entity, cx| {
        entity.select_tool(ContextSidebarTool::Tmux, cx);
        entity.select_connection(current.connection_id.clone(), None, cx);
        entity.host_tmux.mux.read = Some(MuxReadDialog {
            request: current.clone(),
            output: None,
            failed: false,
            loading: true,
        });
        entity.reliable_delivery_tx.clone()
    });
    let secret_marker = "password: should-not-reach-replaced-read";

    sender
        .send(super::delivery::HostToolsReliableDelivery::MuxRead(
            MuxReadDelivery {
                sudo_failure: None,
                request: MuxReadRequest {
                    generation: 6,
                    ..current.clone()
                },
                result: Ok(SshCommandOutput {
                    stdout: secret_marker.to_string(),
                    stderr: String::new(),
                    exit_code: Some(0),
                    truncated: false,
                }),
            },
        ))
        .unwrap();
    cx.run_until_parked();

    entity.read_with(cx, |entity, _cx| {
        let dialog = entity
            .host_tmux
            .mux
            .read
            .as_ref()
            .expect("viewer stays open");
        assert!(
            dialog.loading,
            "the replaced capture is still the one the viewer waits for"
        );
        assert!(dialog.output.is_none());
        assert!(!dialog.failed);
    });
    sender
        .send(super::delivery::HostToolsReliableDelivery::MuxRead(
            MuxReadDelivery {
                sudo_failure: None,
                request: current,
                result: Ok(SshCommandOutput {
                    stdout: secret_marker.into(),
                    stderr: String::new(),
                    exit_code: Some(0),
                    truncated: true,
                }),
            },
        ))
        .unwrap();
    cx.run_until_parked();
    entity.read_with(cx, |host, _| {
        let dialog = host.host_tmux.mux.read.as_ref().unwrap();
        assert!(dialog.failed && dialog.output.is_none());
        assert_eq!(
            host.dialog_failure
                .as_ref()
                .unwrap()
                .description(&I18n::new(oxideterm_i18n::Locale::En)),
            "Parsing the result · Output limit exceeded"
        );
    });
    assert!(events.try_recv().is_err());
}

#[gpui::test]
fn log_snapshot_delivery_is_entity_owned_and_redacted(cx: &mut TestAppContext) {
    let (profiler_update_tx, profiler_update_rx) = tokio::sync::mpsc::channel(1);
    let entity = cx.new(|cx| {
        HostToolsEntity::new(
            profiler_update_tx,
            profiler_update_rx,
            SshConnectionRegistry::default(),
            cx,
        )
    });
    let mut events = cx.events(&entity);
    let request = HostLogSnapshotRequest {
        connection_id: "connection-1".to_string(),
        preset: LogPreset::All,
        limit: HOST_LOG_SNAPSHOT_LIMIT,
        feedback: HostSnapshotFeedback::Toast,
        failure_fallback: "Log capture failed".to_string(),
    };
    let sender = entity.update(cx, |entity, _cx| {
        entity.host_logs.running = Some(request.clone());
        entity.host_logs.snapshot_in_flight = true;
        entity.reliable_delivery_tx.clone()
    });
    let secret_marker = "Bearer should-not-reach-ui";

    sender
        .send(super::delivery::HostToolsReliableDelivery::LogSnapshot(
            HostLogSnapshotDelivery {
                request,
                result: Ok(SshCommandOutput {
                    stdout: format!(
                        "===HOST_LOGS===\n__OXIDE_LOG_ERROR__{secret_marker}\n===HOST_LOGS_END===\n"
                    ),
                    stderr: secret_marker.to_string(),
                    exit_code: Some(0),
                    truncated: false,
                }),
            },
        ))
        .unwrap();
    cx.run_until_parked();

    entity.read_with(cx, |entity, _cx| {
        assert!(!entity.host_logs.snapshot_in_flight);
        let snapshot = entity.host_logs.snapshot.as_ref().unwrap();
        assert_eq!(
            snapshot.status,
            ResourceLogStatus::Error {
                message: "Log capture failed".to_string(),
            }
        );
        assert!(!format!("{:?}", snapshot.status).contains(secret_marker));
    });
    assert!(
        events.try_recv().is_err(),
        "the failed log list already displays the error, including on manual refresh"
    );
}

#[gpui::test]
fn schedule_logs_and_actions_are_entity_owned_and_redacted(cx: &mut TestAppContext) {
    let (profiler_update_tx, profiler_update_rx) = tokio::sync::mpsc::channel(1);
    let entity = cx.new(|cx| {
        HostToolsEntity::new(
            profiler_update_tx,
            profiler_update_rx,
            SshConnectionRegistry::default(),
            cx,
        )
    });
    let mut events = cx.events(&entity);
    let logs_request = HostScheduleLogsRequest {
        generation: 1,
        connection_id: "connection-1".to_string(),
        task_id: "backup.timer".to_string(),
        task_name: "Backup".to_string(),
        task_source: "systemd".to_string(),
        task_unit: "backup.service".to_string(),
        failure_fallback: "Schedule logs failed".to_string(),
        empty_fallback: "No schedule logs".to_string(),
    };
    let sender = entity.update(cx, |entity, _cx| {
        entity.host_schedules.logs_dialog = Some(HostScheduleLogsDialog {
            request: logs_request.clone(),
            output: None,
            error: None,
            loading: true,
        });
        entity.reliable_delivery_tx.clone()
    });
    let secret_marker = "Authorization: should-not-reach-schedule-dialog";

    sender
        .send(super::delivery::HostToolsReliableDelivery::ScheduleLogs(
            HostScheduleLogsDelivery {
                request: logs_request,
                result: Ok(SshCommandOutput {
                    stdout: secret_marker.to_string(),
                    stderr: secret_marker.to_string(),
                    exit_code: Some(1),
                    truncated: false,
                }),
            },
        ))
        .unwrap();
    cx.run_until_parked();

    entity.read_with(cx, |entity, _cx| {
        let dialog = entity.host_schedules.logs_dialog.as_ref().unwrap();
        assert!(!dialog.loading);
        assert!(dialog.output.is_none());
        assert_eq!(dialog.error.as_deref(), Some("Schedule logs failed"));
        // Failed command output must be reduced before it reaches renderable state.
        assert!(!dialog.error.as_deref().unwrap().contains(secret_marker));
    });
    assert!(events.try_recv().is_err());

    let action_request = HostScheduleActionRequest {
        connection_id: "connection-1".to_string(),
        task_id: "backup.timer".to_string(),
        task_name: "Backup".to_string(),
        unit: "backup.service".to_string(),
        action: ScheduledTaskActionKind::RunNow {
            id: "backup.timer".to_string(),
            unit: "backup.service".to_string(),
        },
    };
    let sender = entity.update(cx, |entity, cx| {
        assert!(
            entity
                .open_schedule_action_confirm(action_request.clone(), cx)
                .is_none()
        );
        assert!(entity.schedule_confirm_view().is_some());
        entity.dismiss_schedule_confirm(cx);
        assert!(entity.schedule_confirm_view().is_none());
        entity.host_schedules.action_running = Some(action_request.clone());
        entity.reliable_delivery_tx.clone()
    });

    sender
        .send(super::delivery::HostToolsReliableDelivery::ScheduleAction(
            HostScheduleActionDelivery {
                request: action_request,
                // Worker output is intentionally reduced to this boolean.
                result: Ok(false),
            },
        ))
        .unwrap();
    cx.run_until_parked();

    entity.read_with(cx, |entity, _cx| {
        assert!(entity.host_schedules.action_running.is_none());
    });
    assert_eq!(
        events.try_recv().unwrap(),
        HostToolsEvent::ShowNotice(HostToolsNotice::ScheduleActionFinished {
            kind: ScheduleActionNoticeKind::RunNow,
            task_name: "Backup".to_string(),
            succeeded: false,
        })
    );
    assert!(events.try_recv().is_err());
}

#[gpui::test]
fn disabling_containers_cancels_discovery_and_rejects_late_inventory(cx: &mut TestAppContext) {
    // Keep local captures queued until cancellation so the test never probes the machine.
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let (tx, rx) = tokio::sync::mpsc::channel(1);
    let entity = cx.new(|cx| HostToolsEntity::new(tx, rx, SshConnectionRegistry::default(), cx));
    entity.update(cx, |entity, cx| {
        let tool = ContextSidebarTool::Container;
        let id = LOCAL_HOST_CONNECTION_ID.to_owned();
        entity.lifecycle_runtime = Some(runtime.handle().clone());
        entity.selected_connection_id = Some(id.clone());
        entity.active_tool = tool;
        assert!(tool.monitoring_enabled(&entity.monitoring));
        entity.request_container_discovery_if_needed(cx);
        let probe = entity.host_container.discovery_task.as_ref().unwrap().abort_handle();
        assert!(entity.host_container.discovery_running);
        let issued_epoch = entity.host_container.capture_epoch;
        let issued_generation = entity.host_container.discovery_generation;
        entity.host_container.snapshot_running = true;
        entity.host_container.registries_running = true;
        entity.host_container.stats_running = true;
        entity.host_container.stats = Some(Arc::default());
        entity.host_container.stats_error = Some("previous failure".into());

        let output = "===CONTAINER_DISCOVER===\nINST\tDOCKER\tCLI\t\t28.0.1\t0\n===CONTAINER_DISCOVER_END===";
        let discovery = oxideterm_connection_monitor::container::parse_discovery(output);
        let instance = discovery.instances[0].clone();

        let mut settings = entity.global_monitoring().clone();
        tool.set_monitoring_enabled(&mut settings, false);
        entity.set_monitoring_defaults(settings, cx);
        assert!(!entity.monitoring.docker_enabled);
        assert!(!tool.monitoring_enabled(&entity.monitoring));
        runtime.block_on(tokio::task::yield_now());
        assert!(probe.is_finished());
        let state = &entity.host_container;
        assert!(state.discovery_task.is_none());
        assert!(!state.discovery_running && !state.snapshot_running);
        assert!(!state.registries_running && !state.stats_running);
        assert!(state.stats.is_none() && state.stats_error.is_none());
        assert_eq!(state.capture_epoch, issued_epoch.wrapping_add(1));

        // The completion still matches the disabled state's legacy stale path.
        entity.finish_host_container_capture(HostContainerCaptureDelivery {
            request: HostContainerCaptureRequest {
                connection_id: id.clone(),
                kind: HostContainerCaptureKind::Discovery,
                instance_id: None,
                feedback: HostSnapshotFeedback::Silent,
                capture_epoch: entity.host_container.capture_epoch,
                discovery_generation: entity.host_container.discovery_generation,
                failure_fallback: "failed".into(),
            },
            result: Ok(SshCommandOutput {
                stdout: output.into(), stderr: String::new(), exit_code: Some(0), truncated: false,
            }),
        }.prepare(&mut Default::default()), cx);
        assert!(entity.host_container.discovery.is_none());
        assert!(!entity.host_container.snapshot_running);
        entity.request_container_discovery_if_needed(cx);
        entity.refresh_host_container(id.clone(), cx);
        assert!(entity.host_container.discovery_task.is_none());

        entity.host_container.discovery = Some(discovery);
        entity.request_container_snapshot(id.clone(), instance.clone(), cx);
        entity.request_container_stats(id.clone(), cx);
        entity.request_container_registries(id.clone(), cx);
        assert!(!entity.host_container.snapshot_running);
        assert!(!entity.host_container.stats_running && !entity.host_container.registries_running);
        entity.host_container.discovery = None;

        // Re-enabling the same connection starts a fresh cycle. A capture
        // issued before disabling still carries the retired epoch and must not
        // land, clear the fresh probe, or trigger follow-up reads.
        let mut settings = entity.global_monitoring().clone();
        tool.set_monitoring_enabled(&mut settings, true);
        entity.set_monitoring_defaults(settings, cx);
        entity.request_container_discovery_if_needed(cx);
        assert!(entity.monitoring.docker_enabled);
        assert!(entity.host_container.discovery_running);
        let fresh_generation = entity.host_container.discovery_generation;
        entity.finish_host_container_capture(HostContainerCaptureDelivery {
            request: HostContainerCaptureRequest {
                connection_id: id.clone(),
                kind: HostContainerCaptureKind::Snapshot(instance.clone()),
                instance_id: Some(instance.id()),
                feedback: HostSnapshotFeedback::Silent,
                capture_epoch: issued_epoch,
                discovery_generation: issued_generation,
                failure_fallback: "snapshot failed".into(),
            },
            result: Ok(SshCommandOutput {
                stdout: "===CONTAINER===\nCTR\t{\"ID\":\"stale\",\"Names\":\"stale\",\"Image\":\"alpine\",\"State\":\"running\",\"Status\":\"Up\"}\n===CONTAINER_END===".into(),
                stderr: String::new(),
                exit_code: Some(0),
                truncated: false,
            }),
        }.prepare(&mut Default::default()), cx);
        let state = &entity.host_container;
        assert!(state.snapshot.is_none() && state.snapshot_connection_id.is_none());
        assert!(state.selected_instance_id.is_none());
        assert!(!state.stats_running);
        assert!(
            state.discovery_running && state.discovery_connection_id.as_deref() == Some(id.as_str()),
            "a retired snapshot must not disturb the fresh discovery cycle"
        );
        assert_eq!(state.discovery_generation, fresh_generation);
        entity.cancel_container_discovery();
        runtime.block_on(tokio::task::yield_now());
    });
}

#[gpui::test]
fn disabling_containers_retires_a_running_text_capture_dialog(cx: &mut TestAppContext) {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let (tx, rx) = tokio::sync::mpsc::channel(1);
    let entity = cx.new(|cx| HostToolsEntity::new(tx, rx, SshConnectionRegistry::default(), cx));
    entity.update(cx, |entity, cx| {
        let tool = ContextSidebarTool::Container;
        let id = LOCAL_HOST_CONNECTION_ID.to_owned();
        entity.lifecycle_runtime = Some(runtime.handle().clone());
        entity.selected_connection_id = Some(id.clone());
        entity.host_container.discovery_connection_id = Some(id.clone());
        let discovery = oxideterm_connection_monitor::container::parse_discovery(
            "===CONTAINER_DISCOVER===\nINST\tDOCKER\tCLI\t\t28.0.1\t0\n===CONTAINER_DISCOVER_END===",
        );
        let instance = discovery.instances[0].clone();
        entity.host_container.selected_instance_id = Some(instance.id());
        entity.host_container.discovery = Some(discovery.clone());

        entity.open_container_text_capture(
            oxideterm_connection_monitor::container::ContainerCapture::SystemDf,
            "Disk usage".into(),
            cx,
        );
        assert!(
            entity
                .host_container
                .text_dialog
                .as_ref()
                .is_some_and(|dialog| dialog.loading),
            "the text capture must be in flight before disabling"
        );
        assert!(entity.host_container.text_dialog_running.is_some());
        let stale_request = entity.host_container.text_dialog_running.clone().unwrap();
        let capture = entity
            .host_container
            .text_dialog_task
            .as_ref()
            .unwrap()
            .abort_handle();

        let mut settings = entity.global_monitoring().clone();
        tool.set_monitoring_enabled(&mut settings, false);
        entity.set_monitoring_defaults(settings, cx);
        let state = &entity.host_container;
        assert!(state.text_dialog.is_none());
        assert!(state.text_dialog_running.is_none());
        assert!(state.text_dialog_running_generation.is_none());
        assert!(state.text_dialog_task.is_none());
        runtime.block_on(tokio::task::yield_now());
        assert!(capture.is_finished());

        // The retired delivery arrives after the same connection reopens a
        // dialog; it must leave the new loading capture untouched.
        let mut settings = entity.global_monitoring().clone();
        tool.set_monitoring_enabled(&mut settings, true);
        entity.set_monitoring_defaults(settings, cx);
        entity.host_container.discovery_connection_id = Some(id);
        entity.host_container.selected_instance_id = Some(instance.id());
        entity.host_container.discovery = Some(discovery);
        entity.open_container_text_capture(
            oxideterm_connection_monitor::container::ContainerCapture::SystemDf,
            "Disk usage".into(),
            cx,
        );
        entity.finish_host_container_capture(
            HostContainerCaptureDelivery {
                request: stale_request,
                result: Ok(SshCommandOutput {
                    stdout: "stale dialog output".into(),
                    stderr: String::new(),
                    exit_code: Some(0),
                    truncated: false,
                }),
            }.prepare(&mut Default::default()),
            cx,
        );
        let dialog = entity.host_container.text_dialog.as_ref().unwrap();
        assert!(dialog.loading);
        assert!(dialog.output.is_none());
        let replaced = entity.host_container.text_dialog_running.clone().unwrap();
        entity.dismiss_container_text_dialog(cx);
        entity.open_container_text_capture(
            oxideterm_connection_monitor::container::ContainerCapture::SystemDf,
            "Disk usage".into(),
            cx,
        );
        entity.finish_host_container_capture(
            HostContainerCaptureDelivery { request: replaced, result: Err(()) }.prepare(&mut Default::default()), cx,
        );
        assert!(entity.container_text_dialog().unwrap().loading);
        let mut request = entity.host_container.text_dialog_running.clone().unwrap();
        request.failure_fallback = "Cannot read container details".into();
        assert!(entity.host_container.text_dialog_running_generation.is_some());
        entity.finish_host_container_capture(
            HostContainerCaptureDelivery {
                request,
                result: Ok(SshCommandOutput {
                    stdout: String::new(),
                    stderr: "docker: token=synthetic".into(),
                    exit_code: Some(1),
                    truncated: false,
                }),
            }.prepare(&mut Default::default()),
            cx,
        );
        let dialog = entity.container_text_dialog().unwrap();
        assert_eq!(dialog.error.as_deref(), Some("Cannot read container details"));
        entity.dismiss_container_text_dialog(cx);
    });
}

#[gpui::test]
fn paused_container_snapshot_keeps_diagnostics_until_cancelled(cx: &mut TestAppContext) {
    use crate::delivery::HostToolsReliableDelivery;
    let (tx, rx) = tokio::sync::mpsc::channel(1);
    let entity = cx.new(|cx| HostToolsEntity::new(tx, rx, SshConnectionRegistry::default(), cx));
    entity.update(cx, |host, cx| {
        host.select_tool(ContextSidebarTool::Container, cx);
        host.select_connection("alpha".into(), None, cx);
        let discovery = oxideterm_connection_monitor::container::parse_discovery(
            "===CONTAINER_DISCOVER===\nINST\tDOCKER\tCLI\t\t28.0.1\t0\n===CONTAINER_DISCOVER_END===",
        );
        let instance = discovery.instances[0].clone();
        host.host_container.discovery_connection_id = Some("alpha".into());
        host.host_container.discovery = Some(discovery);
        host.host_container.selected_instance_id = Some(instance.id());
        let mut details = SnapshotDetails::default();
        details.ssh.channel = Some(oxideterm_ssh::SshCommandChannel::PtyShell);
        let delivery=HostContainerCaptureDelivery {
                    request: HostContainerCaptureRequest {
                        connection_id: "alpha".into(),
                        instance_id: Some(instance.id()),
                        kind: HostContainerCaptureKind::Snapshot(instance),
                        feedback: HostSnapshotFeedback::Silent,
                        capture_epoch: host.host_container.capture_epoch,
                        discovery_generation: host.host_container.discovery_generation,
                        failure_fallback: "failed".into(),
                    },
                    result: Ok(SshCommandOutput {
                        stdout: "incomplete inventory".into(),
                        stderr: String::new(),
                        exit_code: Some(0),
                        truncated: false,
                    }),
                }.prepare(&mut details);
host.reliable_delivery_tx.send_observed(details,HostToolsReliableDelivery::ContainerCapture(delivery),
            )
            .unwrap();
    });
    cx.run_until_parked();
    entity.update(cx, |host, cx| {
        host.pause_page_reads(cx);
        let i18n = I18n::new(oxideterm_i18n::Locale::En);
        assert_eq!(
            host.page_failure.as_ref().unwrap().1.description(&i18n),
            "Shell with PTY · Parsing the result · Unrecognized output"
        );
        host.cancel_page_reads(cx);
        assert!(host.page_failure.is_none());
    });
}

#[gpui::test]
fn failed_container_discovery_is_silent_and_one_shot_until_refreshed(cx: &mut TestAppContext) {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let (tx, rx) = tokio::sync::mpsc::channel(1);
    let entity = cx.new(|cx| HostToolsEntity::new(tx, rx, SshConnectionRegistry::default(), cx));
    let mut events = cx.events(&entity);
    let id = LOCAL_HOST_CONNECTION_ID.to_owned();
    entity.update(cx, |entity, cx| {
        entity.lifecycle_runtime = Some(runtime.handle().clone());
        entity.selected_connection_id = Some(id.clone());
        entity.request_container_discovery_if_needed(cx);
        assert!(entity.host_container.discovery_running);
        entity.cancel_container_discovery();

        entity.finish_host_container_capture(
            HostContainerCaptureDelivery {
                request: HostContainerCaptureRequest {
                    connection_id: id.clone(),
                    kind: HostContainerCaptureKind::Discovery,
                    instance_id: None,
                    feedback: HostSnapshotFeedback::Silent,
                    capture_epoch: entity.host_container.capture_epoch,
                    discovery_generation: entity.host_container.discovery_generation,
                    failure_fallback: "detection failed".into(),
                },
                result: Err(()),
            }
            .prepare(&mut Default::default()),
            cx,
        );
        assert!(entity.host_container.discovery.is_none());
        assert_eq!(
            entity.host_container.discovery_connection_id.as_deref(),
            Some(id.as_str())
        );
        assert!(!entity.host_container.discovery_running);
        assert_eq!(
            entity
                .host_container
                .discovery_failed_connection_id
                .as_deref(),
            Some(id.as_str())
        );
        entity.request_container_discovery_if_needed(cx);
        assert!(
            entity.host_container.discovery_task.is_none()
                && !entity.host_container.discovery_running,
            "lifecycle must not retry a failed automatic probe"
        );
    });
    cx.run_until_parked();
    assert!(
        events.try_recv().is_err(),
        "automatic discovery failure must not show a notice"
    );

    entity.update(cx, |entity, cx| {
        entity.refresh_host_container(id.clone(), cx);
        assert!(entity.host_container.discovery_running);
        assert!(
            entity
                .host_container
                .discovery_failed_connection_id
                .is_none()
        );
        entity.cancel_container_discovery();
        entity.finish_host_container_capture(
            HostContainerCaptureDelivery {
                request: HostContainerCaptureRequest {
                    connection_id: id.clone(),
                    kind: HostContainerCaptureKind::Discovery,
                    instance_id: None,
                    feedback: HostSnapshotFeedback::Toast,
                    capture_epoch: entity.host_container.capture_epoch,
                    discovery_generation: entity.host_container.discovery_generation,
                    failure_fallback: "detection failed".into(),
                },
                result: Ok(SshCommandOutput {
                    stdout: String::new(),
                    stderr: "docker: command not found".into(),
                    exit_code: Some(127),
                    truncated: false,
                }),
            }
            .prepare(&mut Default::default()),
            cx,
        );
        assert!(entity.host_container.discovery.is_none());
        assert!(!entity.host_container.discovery_running);
        assert_eq!(
            entity
                .host_container
                .discovery_failed_connection_id
                .as_deref(),
            Some(id.as_str())
        );
    });
    cx.run_until_parked();
    assert!(
        events.try_recv().is_err(),
        "the empty container panel already shows the failure"
    );

    entity.update(cx, |entity, cx| {
        assert_eq!(
            entity
                .host_container
                .discovery_failed_connection_id
                .as_deref(),
            Some(id.as_str())
        );
        entity.request_container_discovery_if_needed(cx);
        assert!(entity.host_container.discovery_task.is_none());

        let tool = ContextSidebarTool::Container;
        entity.active_tool = tool;
        let mut settings = entity.global_monitoring().clone();
        tool.set_monitoring_enabled(&mut settings, false);
        entity.set_monitoring_defaults(settings, cx);
        assert!(
            entity
                .host_container
                .discovery_failed_connection_id
                .is_none()
        );
        let mut settings = entity.global_monitoring().clone();
        tool.set_monitoring_enabled(&mut settings, true);
        entity.set_monitoring_defaults(settings, cx);
        entity.request_container_discovery_if_needed(cx);
        assert!(
            entity.host_container.discovery_running,
            "re-enabling containers must allow a fresh automatic probe"
        );
        let automatic_probe = entity
            .host_container
            .discovery_task
            .as_ref()
            .unwrap()
            .abort_handle();
        let active_generation = entity.host_container.discovery_generation;
        entity.refresh_host_container(id.clone(), cx);
        assert_eq!(
            entity.host_container.discovery_generation,
            active_generation
        );
        assert!(!automatic_probe.is_finished());
        assert!(entity.host_container.discovery_running);
        entity.cancel_container_discovery();
        runtime.block_on(tokio::task::yield_now());
        assert!(automatic_probe.is_finished());
        entity.refresh_host_container(id.clone(), cx);
        assert!(entity.host_container.discovery_running);
        entity.cancel_container_discovery();
        // A failed refresh with a usable inventory must not silently leave stale data.
        let discovery = oxideterm_connection_monitor::container::parse_discovery(
            "===CONTAINER_DISCOVER===\nINST\tDOCKER\tCLI\t\t28.0.1\t0\n===CONTAINER_DISCOVER_END===",
        );
        entity.host_container.selected_instance_id = Some(discovery.instances[0].id());
        entity.host_container.discovery = Some(discovery);
        entity.finish_host_container_capture(
            HostContainerCaptureDelivery {
                request: HostContainerCaptureRequest {
                    connection_id: id,
                    kind: HostContainerCaptureKind::Discovery,
                    instance_id: None,
                    feedback: HostSnapshotFeedback::Toast,
                    capture_epoch: entity.host_container.capture_epoch,
                    discovery_generation: entity.host_container.discovery_generation,
                    failure_fallback: "detection failed".into(),
                },
                result: Err(()),
            }.prepare(&mut Default::default()),
            cx,
        );
    });
    cx.run_until_parked();
    assert_eq!(
        events.try_recv().unwrap(),
        HostToolsEvent::ShowNotice(HostToolsNotice::ContainerCaptureFailed)
    );
    assert!(events.try_recv().is_err());
}

#[gpui::test]
fn closing_container_connection_resets_discovery_and_rejects_old_deliveries(
    cx: &mut TestAppContext,
) {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let registry = SshConnectionRegistry::default();
    let handle = registry.acquire(
        SshConfig {
            host: "container.example".to_string(),
            username: "alice".to_string(),
            auth: AuthMethod::Agent,
            ..SshConfig::default()
        },
        ConnectionConsumer::NodeRouter("container-test".to_string()),
    );
    let connection_id = handle.connection_id().to_string();
    handle.set_physical(Arc::new(()));
    registry.mark_state(&connection_id, oxideterm_ssh::ConnectionState::Active);
    let (tx, rx) = tokio::sync::mpsc::channel(1);
    let entity = cx.new(|cx| HostToolsEntity::new(tx, rx, registry.clone(), cx));
    let mut events = cx.events(&entity);

    entity.update(cx, |entity, cx| {
        entity.lifecycle_runtime = Some(runtime.handle().clone());
        entity.active_tool = ContextSidebarTool::Container;
        entity.selected_connection_id = Some(connection_id.clone());
        entity.request_container_discovery_if_needed(cx);
        assert!(entity.host_container.discovery_running);
        entity.cancel_container_discovery();
        let closed_epoch = entity.host_container.capture_epoch;
        entity.host_container.discovery = Some(Default::default());
        entity.host_container.discovery_failed_connection_id = Some(connection_id.clone());
        entity.host_container.snapshot = Some(Default::default());
        entity.host_container.snapshot_connection_id = Some(connection_id.clone());
        entity.host_container.snapshot_running = true;
        entity.host_container.stats = Some(Arc::default());
        entity.host_container.stats_error = Some("stale stats".into());
        entity.host_container.stats_running = true;
        entity.host_container.registries = Some(Vec::new());
        entity.host_container.registries_error = Some("stale registries".into());
        entity.host_container.registries_running = true;

        runtime.block_on(handle.clear_physical());
        registry.mark_state(&connection_id, oxideterm_ssh::ConnectionState::Disconnected);
        entity.refresh_pool_snapshot(cx);
        let state = &entity.host_container;
        assert_eq!(state.capture_epoch, closed_epoch.wrapping_add(1));
        assert!(state.discovery.is_none() && state.discovery_connection_id.is_none());
        assert!(state.discovery_failed_connection_id.is_none());
        assert!(!state.discovery_running && !state.snapshot_running);
        assert!(!state.stats_running && !state.registries_running);
        assert!(state.snapshot.is_none() && state.stats.is_none() && state.registries.is_none());

        // Match the current attempt generation but keep the closed session's
        // epoch, so only the epoch guard can reject this late successful read.
        entity.finish_host_container_capture(
            HostContainerCaptureDelivery {
                request: HostContainerCaptureRequest {
                    connection_id: connection_id.clone(),
                    kind: HostContainerCaptureKind::Discovery,
                    instance_id: None,
                    feedback: HostSnapshotFeedback::Silent,
                    capture_epoch: closed_epoch,
                    discovery_generation: entity.host_container.discovery_generation,
                    failure_fallback: "detection failed".into(),
                },
                result: Ok(SshCommandOutput {
                    stdout: "===CONTAINER_DISCOVER===\nINST\tDOCKER\tCLI\t\t28.0.1\t0\n===CONTAINER_DISCOVER_END===".into(),
                    stderr: String::new(),
                    exit_code: Some(0),
                    truncated: false,
                }),
            }.prepare(&mut Default::default()),
            cx,
        );
        assert!(entity.host_container.discovery.is_none());
        assert!(entity.host_container.discovery_failed_connection_id.is_none());

        handle.set_physical(Arc::new(()));
        registry.mark_state(&connection_id, oxideterm_ssh::ConnectionState::Active);
        entity.request_container_discovery_if_needed(cx);
        assert!(entity.host_container.discovery_running);
        assert_eq!(
            entity.host_container.discovery_connection_id.as_deref(),
            Some(connection_id.as_str())
        );
        assert_eq!(entity.host_container.capture_epoch, closed_epoch.wrapping_add(1));
        entity.cancel_container_discovery();

        // Replacing the transport under the same logical ID is a new session.
        handle.set_physical(Arc::new(()));
        entity.refresh_pool_snapshot(cx);
        assert_eq!(
            entity.host_container.capture_epoch,
            closed_epoch.wrapping_add(2)
        );
        assert!(entity.host_container.discovery.is_none());
        assert!(entity.host_container.discovery_connection_id.is_none());
        entity.request_container_discovery_if_needed(cx);
        assert!(entity.host_container.discovery_running);
        entity.cancel_container_discovery();
    });
    cx.run_until_parked();
    assert!(
        events.try_recv().is_err(),
        "retiring an old session must not report an automatic discovery failure"
    );
}

#[gpui::test]
fn connection_selector_lists_and_selects_local_after_ssh(cx: &mut TestAppContext) {
    let registry = SshConnectionRegistry::default();
    let handle = registry.acquire(
        SshConfig {
            host: "host.example".to_string(),
            username: "alice".to_string(),
            auth: AuthMethod::Agent,
            ..SshConfig::default()
        },
        ConnectionConsumer::NodeRouter("node-local-target".to_string()),
    );
    let connection_id = handle.connection_id().to_string();
    let (profiler_update_tx, profiler_update_rx) = tokio::sync::mpsc::channel(1);
    let entity =
        cx.new(|cx| HostToolsEntity::new(profiler_update_tx, profiler_update_rx, registry, cx));
    entity.update(cx, |entity, cx| {
        entity.messages = Some(HostToolsMessages {
            service_connection_missing: "Service connection missing".to_string(),
            service_load_failed: "Service action failed".to_string(),
            log_load_failed: "Log capture failed".to_string(),
            port_load_failed: "Port capture failed".to_string(),
            filesystem_load_failed: "Filesystem capture failed".to_string(),
            package_load_failed: "Package capture failed".to_string(),
            schedule_load_failed: "Schedule capture failed".to_string(),
            tmux_load_failed: "tmux capture failed".to_string(),
            tmux_unavailable: "tmux unavailable".to_string(),
            local_connection_label: "This machine".to_string(),
            ..HostToolsMessages::default()
        });
        let connections = entity.monitor_connections();
        assert_eq!(connections.len(), 2);
        assert_eq!(connections[0].connection_id, connection_id);
        assert_eq!(connections[1].connection_id, LOCAL_HOST_CONNECTION_ID);
        assert_eq!(monitor_connection_label(&connections[1]), "This machine");
        assert_eq!(monitor_connection_endpoint(&connections[1]), None);
        entity.set_connection_labels(HashMap::from([(connection_id.clone(), "  ".into())]), cx);
        assert_eq!(
            monitor_connection_label(&entity.monitor_connections()[0]),
            "alice@host.example:22"
        );
        entity.set_connection_labels(
            HashMap::from([
                (connection_id.clone(), "  Production  ".into()),
                (LOCAL_HOST_CONNECTION_ID.into(), "Wrong host".into()),
            ]),
            cx,
        );
        let mut options = entity.monitor_connections();
        assert_eq!(
            monitor_connection_display_label(&options[0], &options),
            "Production"
        );
        assert_eq!(
            monitor_connection_display_label(&options[1], &options),
            "This machine"
        );
        assert_eq!(
            monitor_connection_endpoint(&options[0]).as_deref(),
            Some("alice@host.example:22")
        );
        options.push(MonitorConnectionOption {
            connection_id: "other".into(),
            host: "other.example".into(),
            port: 2222,
            ..options[0].clone()
        });
        assert_eq!(
            monitor_connection_display_label(&options[0], &options),
            "Production (host.example)"
        );
        options[2].host = "host.example".into();
        let labels = ConnectionLabelIndex::new(&options);
        assert_eq!(
            labels.display(&options[0]),
            "Production (alice@host.example:22)"
        );
        assert_eq!(
            labels.display(&options[2]),
            "Production (alice@host.example:2222)"
        );
        assert_eq!(
            monitor_connection_display_label(&options[2], &options),
            "Production (alice@host.example:2222)"
        );

        for key in ["tab", "enter", "down", "escape"] {
            assert!(
                entity.handle_connection_selector_key(&gpui::Keystroke::parse(key).unwrap(), cx),
                "selector did not handle {key}"
            );
        }
        assert!(!entity.selector_open());
        assert_ne!(
            entity.selected_connection_id.as_deref(),
            Some(LOCAL_HOST_CONNECTION_ID)
        );
        for key in ["enter", "down"] {
            assert!(
                entity.handle_connection_selector_key(&gpui::Keystroke::parse(key).unwrap(), cx)
            );
        }
        assert_eq!(
            entity.selector_highlighted_id.as_deref(),
            Some(LOCAL_HOST_CONNECTION_ID)
        );
        let labels = entity.messages.take();
        assert!(
            entity.handle_connection_selector_key(&gpui::Keystroke::parse("enter").unwrap(), cx)
        );
        assert_eq!(entity.selected_connection_id(), None);
        assert!(!entity.selector_open());
        entity.messages = labels;
        for key in ["enter", "down", "enter"] {
            assert!(
                entity.handle_connection_selector_key(&gpui::Keystroke::parse(key).unwrap(), cx),
                "selector did not handle {key}"
            );
        }
        assert_eq!(
            entity.selected_connection_id.as_deref(),
            Some(LOCAL_HOST_CONNECTION_ID)
        );
        assert!(!entity.selector_open());
    });
}

#[gpui::test]
fn connection_selector_stays_in_the_title_bar_and_overlays_the_page(cx: &mut TestAppContext) {
    use oxideterm_gpui_shell::context_panel;
    use oxideterm_settings::{HostToolChange, HostToolId, HostToolOverrides};

    struct MonitorWindow;
    impl HostToolsPanelWindow for MonitorWindow {
        fn panel_frame(&self, _: &App) -> Option<HostToolsPanelFrame> {
            Some(HostToolsPanelFrame {
                render: MonitorRenderContext {
                    tokens: oxideterm_theme::default_tokens(),
                    i18n: I18n::default(),
                    mono_font_family: "monospace".into(),
                    selectable_text: HostToolsText::new(|_, scope, _, text, _, _| {
                        div()
                            .debug_selector(|| match scope {
                                "host-monitor-login-hint" | "monitor-center-state" => text.clone(),
                                _ => scope.into(),
                            })
                            .child(text)
                            .into_any_element()
                    }),
                    sidebar_width: 280.,
                },
                background: rgba(0),
                group_host_tools: true,
                pinned_host_tools: Vec::new(),
                host_tools_layout: Default::default(),
            })
        }
        fn plain_text_ime(&self, _: HostToolsTextInput, _: &App) -> HostToolsPlainTextImeFrame {
            unreachable!()
        }
        fn redis_password_ime(&self, _: &App) -> HostToolsSecretImeFrame {
            unreachable!()
        }
        fn terminal_available(&self, _: &str, _: &App) -> bool {
            false
        }
    }

    struct Sidebar {
        panel: gpui::Entity<HostToolsContextPanelView>,
        changes: Vec<(String, HostToolChange)>,
    }
    impl gpui::Render for Sidebar {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let tokens = oxideterm_theme::default_tokens();
            let title = context_panel::title(
                &tokens,
                div()
                    .size(px(tokens.metrics.tab_icon_size))
                    .into_any_element(),
                I18n::default()
                    .t(ContextSidebarTool::Monitor.label_key())
                    .into_any_element(),
            );
            let drag = div()
                .debug_selector(|| "tool-caption".into())
                .flex()
                .flex_1()
                .min_w_0()
                .h_full()
                .items_center()
                .window_control_area(gpui::WindowControlArea::Drag)
                .child(title);
            let panel = context_panel::panel(
                &tokens,
                div().flex_none(),
                drag.into_any_element(),
                Some(self.panel.read(cx).toolbar().into_any_element()),
                self.panel.clone().into_any_element(),
                rgba(0),
                rgba(0),
                rgba(0),
            );
            div()
                .size_full()
                .flex()
                .on_action(cx.listener(|this, request: &HostToolsWindowRequest, _, _| {
                    let Some(HostToolsWindowIntent::UpdatePreference {
                        connection_id,
                        config_id: None,
                        tool: ContextSidebarTool::Monitor,
                        change,
                    }) = request.take()
                    else {
                        panic!("unexpected host tool request");
                    };
                    this.changes.push((connection_id, change));
                }))
                .child(oxideterm_gpui_ui::surface::tab_surface(&tokens, panel))
        }
    }

    let registry = SshConnectionRegistry::default();
    let handle = registry.acquire(
        SshConfig {
            host: "a-very-long-host-name-that-cannot-fit-in-the-sidebar.example".into(),
            username: "alice".into(),
            auth: AuthMethod::Agent,
            ..SshConfig::default()
        },
        ConnectionConsumer::NodeRouter("test-header".into()),
    );
    // A non-SSH transport produces diagnostics without verifying any channel.
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap();
    registry.set_task_runtime(runtime.handle().clone());
    handle.set_physical(Arc::new("unverified transport"));
    registry
        .mark_state(
            handle.connection_id(),
            oxideterm_ssh::ConnectionState::Active,
        )
        .unwrap();
    let (tx, rx) = tokio::sync::mpsc::channel(1);
    let host = cx.new(|cx| HostToolsEntity::new(tx, rx, registry.clone(), cx));
    host.update(cx, |host, cx| {
        let mut local = HostToolOverrides::default();
        local
            .set(HostToolId::Monitor, HostToolChange::Enabled(Some(false)))
            .unwrap();
        host.set_monitoring_defaults(host.global_monitoring().clone(), cx);
        host.set_local_host_overrides(&local);
        host.set_messages(HostToolsMessages::from_i18n(&I18n::default()));
        host.visibility = HostToolsVisibility::VisibleSidebar;
        host.select_connection(handle.connection_id().to_owned(), None, cx);
        host.sync_selected_sampling(cx);
        host.request_active_tool_snapshot(HostSnapshotFeedback::Silent, cx);
    });
    assert!(!handle.remote_env_detection_running());
    runtime.block_on(handle.ensure_remote_env());
    let (sidebar, window) = cx.add_window_view(|_, cx| Sidebar {
        panel: cx
            .new(|cx| HostToolsContextPanelView::new(host.clone(), Box::new(MonitorWindow), cx)),
        changes: Vec::new(),
    });
    window.simulate_resize(gpui::size(px(280.), px(460.)));
    window.update(|w, app| w.draw(app).clear(app));
    let caption = window.debug_bounds("tool-caption").unwrap();
    let trigger = window.debug_bounds("host-tools-connection").unwrap();
    let body = window.debug_bounds("host-tool-probe").unwrap();
    let refresh = window.debug_bounds("host-tool-refresh").unwrap();
    assert!(window.debug_bounds("host-tool-interval-0").is_none());
    assert!(window.debug_bounds("host-tool-power-0").is_none());
    assert!(
        caption.size.width > px(oxideterm_theme::default_tokens().metrics.tab_icon_size)
            && caption.right() <= trigger.left(),
        "{caption:?} {trigger:?}"
    );
    assert!(trigger.size.width > px(40.) && trigger.bottom() <= body.top());
    assert!(trigger.right() <= refresh.left() && refresh.right() <= body.right());

    let toggle = window.debug_bounds("host-monitor-probe-toggle").unwrap();
    assert!(
        window
            .debug_bounds("SSH 命令通道不可用，请重新连接服务器。")
            .is_some()
    );
    assert!(window.debug_bounds("host-monitor-system-retry").is_none());
    let content = window.debug_bounds("host-tool-probe-content").unwrap();
    assert!(content.top() > body.top() && content.bottom() < body.bottom());
    assert!((content.center().y - body.center().y).abs() <= px(1.));
    assert!((toggle.center().x - body.center().x).abs() <= px(1.));
    let login_hint = "若登录后还需选择账号或主机，可在「编辑连接」中添加「登录动作 (Expect / Send)」，然后重新连接。";
    assert!(window.debug_bounds("host-monitor-probe-details").is_none());
    assert!(window.debug_bounds(login_hint).is_none());
    assert!(
        toggle.top() >= content.top() && toggle.bottom() <= content.bottom(),
        "{toggle:?} {content:?}"
    );
    window.simulate_click(toggle.center(), gpui::Modifiers::default());
    let details = window.debug_bounds("host-monitor-probe-details").unwrap();
    let hint = window.debug_bounds(login_hint).unwrap();
    let line = window.debug_bounds("host-monitor-probe").unwrap();
    let collapse = window.debug_bounds("host-monitor-probe-toggle").unwrap();
    assert!(details.top() >= collapse.bottom() && details.right() <= body.right());
    assert!(hint.top() >= details.top() && hint.bottom() < line.top());
    for label in [hint, line] {
        assert!((label.center().x - body.center().x).abs() <= px(1.));
        assert!(label.left() >= body.left() && label.right() <= body.right());
    }
    window.simulate_click(collapse.center(), gpui::Modifiers::default());
    assert!(window.debug_bounds("host-monitor-probe-details").is_none());
    assert!(window.debug_bounds(login_hint).is_none());
    window.simulate_click(toggle.center(), gpui::Modifiers::default());

    window.simulate_click(trigger.center(), gpui::Modifiers::default());
    let popup = window
        .debug_bounds("host-tools-connection-selector-scroll")
        .unwrap();
    assert!(popup.left() < trigger.left() && popup.right() > refresh.center().x);
    assert!(popup.top() >= body.top() && popup.bottom() <= body.bottom());
    assert_eq!(window.debug_bounds("host-tool-probe").unwrap(), body);
    let surface = window.debug_bounds("host-tools-connection-popup").unwrap();
    window.update(|w, app| {
        w.draw(app).clear(app);
        assert!(
            w.painted_quads().iter().any(|quad| {
                quad.bounds == surface.scale(w.scale_factor())
                    && quad.background.as_solid().is_some_and(|bg| bg.a == 1.)
            }),
            "the host menu must stay opaque inside a translucent sidebar"
        );
    });
    let name = window.debug_bounds("host-tool-name-0").unwrap();
    let interval = window.debug_bounds("host-tool-interval-0").unwrap();
    let power = window.debug_bounds("host-tool-power-0").unwrap();
    let local_interval = window.debug_bounds("host-tool-interval-1").unwrap();
    let local_power = window.debug_bounds("host-tool-power-1").unwrap();
    assert!(name.size.width > px(0.) && name.right() <= interval.left());
    assert!(interval.right() <= power.left() && power.right() <= popup.right());
    assert!(power.bottom() <= local_power.top() && local_power.bottom() <= popup.bottom());
    assert_eq!(power.right(), local_power.right());
    window.simulate_click(power.center(), gpui::Modifiers::default());
    window.simulate_mouse_down(
        power.center(),
        MouseButton::Right,
        gpui::Modifiers::default(),
    );
    window.simulate_mouse_up(
        power.center(),
        MouseButton::Right,
        gpui::Modifiers::default(),
    );
    assert!(window.debug_bounds("host-tool-options").is_none());
    window.simulate_click(local_interval.center(), gpui::Modifiers::default());
    assert!(window.debug_bounds("host-tool-options").is_none());
    window.simulate_click(local_power.center(), gpui::Modifiers::default());
    sidebar.read_with(window, |sidebar, _| {
        assert_eq!(
            sidebar.changes,
            [(
                LOCAL_HOST_CONNECTION_ID.to_owned(),
                HostToolChange::Enabled(Some(true))
            )]
        );
    });
    host.read_with(window, |host, _| {
        assert_eq!(host.selected_connection_id(), Some(handle.connection_id()));
        assert!(host.monitoring.monitor_enabled && host.selector_open());
    });
    window.simulate_click(trigger.center(), gpui::Modifiers::default());
    assert!(
        window
            .debug_bounds("host-tools-connection-selector-scroll")
            .is_none()
    );
    window.simulate_keystrokes("enter down enter");
    host.read_with(window, |host, _| {
        assert_eq!(
            host.selected_connection_id(),
            Some(LOCAL_HOST_CONNECTION_ID)
        );
        assert!(!host.monitoring.monitor_enabled);
        assert!(!host.selector_open());
    });
    let local = window.debug_bounds("host-tools-connection").unwrap();
    assert!(window.debug_bounds("host-tool-disabled").is_some());
    window.simulate_click(local.center(), gpui::Modifiers::default());
    window.simulate_click(power.center(), gpui::Modifiers::default());
    window.simulate_click(interval.center(), gpui::Modifiers::default());
    assert!(window.debug_bounds("host-tool-options").is_none());
    host.read_with(window, |host, _| {
        assert_eq!(
            host.selected_connection_id(),
            Some(LOCAL_HOST_CONNECTION_ID)
        );
        assert!(!host.monitoring.monitor_enabled && host.selector_open());
    });
    window.simulate_click(name.center(), gpui::Modifiers::default());
    assert!(window.debug_bounds("host-monitor-probe-details").is_none());
    host.update(window, |host, cx| {
        host.set_local_host_overrides(&HostToolOverrides::default());
        cx.notify();
    });
    window.simulate_click(trigger.center(), gpui::Modifiers::default());
    window.simulate_click(local_interval.center(), gpui::Modifiers::default());
    let option = window.debug_bounds("host-tool-option-4").unwrap();
    assert!(option.center().y > popup.bottom());
    window.simulate_click(option.center(), gpui::Modifiers::default());
    assert!(window.debug_bounds("host-tool-options").is_none());
    sidebar.read_with(window, |sidebar, _| {
        assert_eq!(
            sidebar.changes[1],
            (
                LOCAL_HOST_CONNECTION_ID.to_owned(),
                HostToolChange::IntervalSecs(Some(15))
            )
        );
    });
    host.read_with(window, |host, _| {
        assert_eq!(host.selected_connection_id(), Some(handle.connection_id()));
        assert!(host.monitoring.monitor_enabled && host.selector_open());
    });
    window.simulate_keystrokes("end tab enter end enter tab space");
    sidebar.read_with(window, |sidebar, _| {
        assert_eq!(
            sidebar.changes[2..],
            [
                (
                    LOCAL_HOST_CONNECTION_ID.to_owned(),
                    HostToolChange::IntervalSecs(Some(60))
                ),
                (
                    LOCAL_HOST_CONNECTION_ID.to_owned(),
                    HostToolChange::Enabled(Some(false))
                ),
            ]
        );
    });
    window.simulate_keystrokes("escape");
    host.read_with(window, |host, _| assert!(!host.selector_open()));
    host.update(window, |host, cx| {
        host.messages = None;
        let mut defaults = host.global_monitoring().clone();
        defaults.monitor_enabled = false;
        host.set_monitoring_defaults(defaults, cx);
    });
    window.simulate_click(trigger.center(), gpui::Modifiers::default());
    assert!(window.debug_bounds("host-tool-power-1").is_none());
    window.simulate_keystrokes("right space");
    host.read_with(window, |host, _| assert!(!host.selector_open()));
    assert!(window.debug_bounds("host-tool-disabled").is_none());
    window.simulate_click(refresh.center(), gpui::Modifiers::default());
    assert!(!handle.remote_env_detection_running());
    assert!(
        window
            .debug_bounds("SSH 命令通道不可用，请重新连接服务器。")
            .is_some()
    );
    host.read_with(window, |host, _| assert!(!host.monitoring.monitor_enabled));
    sidebar.read_with(window, |sidebar, _| {
        assert!(sidebar.changes[4..].is_empty())
    });

    let disabled = registry.acquire(
        SshConfig {
            host: "disabled.example".into(),
            disable_remote_env_detection: true,
            ..SshConfig::default()
        },
        ConnectionConsumer::NodeRouter("disabled".into()),
    );
    disabled.set_physical(Arc::new("unverified transport"));
    registry
        .mark_state(
            disabled.connection_id(),
            oxideterm_ssh::ConnectionState::Active,
        )
        .unwrap();
    host.update(window, |host, cx| {
        host.select_connection(disabled.connection_id().into(), None, cx);
        assert!(!host.channel_ready(disabled.connection_id()));
        assert!(host.host_command_target(disabled.connection_id()).is_none());
    });
    window.update(|w, app| w.draw(app).clear(app));
    assert!(
        window
            .debug_bounds("已关闭自动探测远端环境，请在连接设置中开启后重新连接。")
            .is_some()
    );
    assert!(window.debug_bounds("host-monitor-probe-toggle").is_none());
    assert!(window.debug_bounds("host-monitor-system-retry").is_none());
    assert!(window.debug_bounds("host-tool-disabled").is_none());
    assert!(!disabled.remote_env_detection_running());
}

fn redis_endpoint(target: &str) -> oxideterm_connection_monitor::ResourceRedisEndpoint {
    oxideterm_connection_monitor::ResourceRedisEndpoint {
        kind: oxideterm_connection_monitor::ResourceRedisEndpointKind::Host,
        target: target.to_string(),
    }
}

#[gpui::test]
fn redis_writes_distinguish_unsubmitted_input_from_a_lost_reply(cx: &mut TestAppContext) {
    use zeroize::Zeroizing;

    let runtime = tokio::runtime::Runtime::new().unwrap();
    let registry = SshConnectionRegistry::default();
    let handle = registry.acquire(
        SshConfig::default(),
        ConnectionConsumer::NodeRouter("redis".into()),
    );
    let request = HostRedisMutationRequest {
        connection_id: handle.connection_id().into(),
        endpoint: redis_endpoint("direct"),
        database: 0,
        kind: HostRedisMutationKind::Delete,
        key: "key".into(),
        keys: vec![],
        new_key: None,
        ttl_seconds: None,
        password: Zeroizing::new("synthetic-password".into()),
        failure_fallback: "Delete failed".into(),
    };
    let (tx, rx) = tokio::sync::mpsc::channel(1);
    let host = cx.new(|cx| HostToolsEntity::new(tx, rx, registry, cx));
    let mut events = cx.events(&host);
    // This target has no transport on which to start the input protocol.
    let (unsubmitted, _) = runtime.block_on(capture_host_input(
        Arc::new(HostCommandTarget::Ssh(handle)),
        "delete",
        redis_stdin_payload(&request.password, &["0", &request.key]).unwrap(),
        Duration::from_secs(1),
        1024,
    ));
    for (result, expected) in [
        (
            unsubmitted,
            HostToolsNotice::RedisKeyActionFailed {
                message: "Delete failed".into(),
            },
        ),
        (
            Err(oxideterm_ssh::SshTransportError::CommandOutcomeUnknown.into()),
            HostToolsNotice::ActionOutcomeUnknown,
        ),
    ] {
        host.update(cx, |host, cx| {
            host.host_redis.mutation_running = Some(request.clone());
            host.finish_host_redis_mutation(
                HostRedisMutationDelivery {
                    request: request.clone(),
                    result,
                },
                cx,
            );
            assert!(host.host_redis.mutation_running.is_none());
        });
        cx.run_until_parked();
        assert_eq!(
            events.try_recv().unwrap(),
            HostToolsEvent::ShowNotice(expected)
        );
    }
    assert!(events.try_recv().is_err());
}

#[gpui::test]
fn redis_discovery_failure_keeps_diagnostics_and_the_selected_server(cx: &mut TestAppContext) {
    let (tx, rx) = tokio::sync::mpsc::channel(1);
    let entity = cx.new(|cx| HostToolsEntity::new(tx, rx, SshConnectionRegistry::default(), cx));
    entity.update(cx, |host, cx| {
        host.select_tool(ContextSidebarTool::Redis, cx);
        host.select_connection("first".into(), None, cx);
    });
    for selected in [None, Some(redis_endpoint("direct"))] {
        entity.update(cx, |host, cx| {
            if let Some(endpoint) = &selected {
                host.host_redis.snapshot = Some(ResourceRedisSnapshot {
                    status: ResourceRedisStatus::Available,
                    endpoints: vec![endpoint.clone()],
                });
                host.select_redis_endpoint(endpoint.clone(), cx);
            }
            let request = HostRedisSnapshotRequest {
                connection_id: "first".into(),
                connection_fallback: "Disconnected".into(),
                failure_fallback: "Redis unavailable".into(),
            };
            host.host_redis.snapshot_running = Some(request.clone());
            host.reliable_delivery_tx
                .send(super::delivery::HostToolsReliableDelivery::RedisSnapshot(
                    HostRedisSnapshotDelivery {
                        request,
                        result: Ok(SshCommandOutput {
                            stdout: String::new(),
                            stderr: "token=synthetic".into(),
                            exit_code: Some(3),
                            truncated: false,
                        }),
                    },
                ))
                .unwrap();
        });
        cx.run_until_parked();
        entity.read_with(cx, |host, _| {
            let snapshot = host.host_redis.snapshot.as_ref().unwrap();
            assert_eq!(
                snapshot.status,
                ResourceRedisStatus::Error {
                    message: "Redis unavailable".into()
                }
            );
            assert_eq!(snapshot.endpoints.first(), selected.as_ref());
            assert_eq!(host.host_redis.keys_endpoint, selected);
            assert_eq!(
                host.page_failure
                    .as_ref()
                    .unwrap()
                    .1
                    .description(&I18n::new(oxideterm_i18n::Locale::En)),
                "Running the query · Command exited with code 3"
            );
        });
    }
}

#[gpui::test]
fn redis_credentials_clear_on_endpoint_revocation_and_host_loss(cx: &mut TestAppContext) {
    let (tx, rx) = tokio::sync::mpsc::channel(1);
    let host = cx.new(|cx| HostToolsEntity::new(tx, rx, SshConnectionRegistry::default(), cx));
    host.update(cx, |host, cx| {
        host.messages = Some(HostToolsMessages::default());
        host.select_connection("first".into(), None, cx);
        host.select_redis_endpoint(redis_endpoint("one"), cx);
        host.ui.host_redis_password.push_str("first-only");
        host.select_redis_endpoint(redis_endpoint("two"), cx);
        assert_eq!(host.ui.host_redis_password.as_str(), "");
        host.ui.host_redis_password.push_str("second-only");
        host.select_tool(ContextSidebarTool::Redis, cx);
        let direct = redis_endpoint("direct");
        let container = ResourceRedisEndpoint {
            kind: ResourceRedisEndpointKind::Docker,
            target: "db".into(),
        };
        host.host_redis.snapshot = Some(ResourceRedisSnapshot {
            status: ResourceRedisStatus::Available,
            endpoints: vec![direct.clone(), container.clone()],
        });
        host.select_redis_endpoint(container, cx);
        host.ui.host_redis_password.push_str("container-only");
        let mut settings = host.global_monitoring().clone();
        settings.docker_enabled = false;
        host.set_monitoring_defaults(settings, cx);
        assert_eq!(
            host.host_redis.snapshot.as_ref().unwrap().endpoints,
            vec![direct.clone()]
        );
        assert!(host.host_redis.keys_endpoint.is_none());
        assert_eq!(host.ui.host_redis_password.as_str(), "");
        host.select_redis_endpoint(direct, cx);
        host.ui.host_redis_password.push_str("direct-only");
        for _ in 0..2 {
            assert_eq!(
                host.ensure_selected_connection(&[LOCAL_HOST_CONNECTION_ID.into()], cx),
                None
            );
        }
        assert_eq!(host.ui.host_redis_password.as_str(), "");
        for key in ["tab", "enter", "enter"] {
            assert!(host.handle_connection_selector_key(&gpui::Keystroke::parse(key).unwrap(), cx));
        }
        assert_eq!(
            host.selected_connection_id(),
            Some(LOCAL_HOST_CONNECTION_ID)
        );
    });
}

fn redis_keys_request(connection_id: &str, target: &str) -> HostRedisKeysRequest {
    HostRedisKeysRequest {
        connection_id: connection_id.to_string(),
        endpoint: redis_endpoint(target),
        password: zeroize::Zeroizing::new(String::new()),
        pattern: None,
        failure_fallback: "failed".to_string(),
    }
}

fn redis_value_request(
    connection_id: &str,
    target: &str,
    database: u32,
    key: &str,
    purpose: HostRedisValuePurpose,
) -> HostRedisValueRequest {
    HostRedisValueRequest {
        connection_id: connection_id.to_string(),
        endpoint: redis_endpoint(target),
        database,
        key: key.to_string(),
        password: zeroize::Zeroizing::new(String::new()),
        purpose,
        failure_fallback: "failed".to_string(),
    }
}

fn redis_value_dialog(
    connection_id: &str,
    target: &str,
    database: u32,
    key: &str,
) -> HostRedisValueDialog {
    HostRedisValueDialog {
        connection_id: connection_id.to_string(),
        endpoint: redis_endpoint(target),
        database,
        key: key.to_string(),
        value: None,
        loading: true,
        error: None,
        json_view: false,
    }
}

#[test]
fn redis_keys_request_is_stale_once_the_selection_moved() {
    let request = redis_keys_request("conn-a", "127.0.0.1:6379");
    assert!(!request.is_stale_for(Some("conn-a"), Some(&redis_endpoint("127.0.0.1:6379"))));
    // Another host, another endpoint, and no selection all invalidate a queued
    // read that was made for the old target.
    assert!(request.is_stale_for(Some("conn-b"), Some(&redis_endpoint("127.0.0.1:6379"))));
    assert!(request.is_stale_for(Some("conn-a"), Some(&redis_endpoint("127.0.0.1:6380"))));
    assert!(request.is_stale_for(None, None));
}

#[test]
fn redis_value_dialog_only_accepts_the_delivery_for_its_own_target() {
    let dialog = redis_value_dialog("conn-a", "127.0.0.1:6379", 0, "session:1");
    assert!(dialog.matches_request(&redis_value_request(
        "conn-a",
        "127.0.0.1:6379",
        0,
        "session:1",
        HostRedisValuePurpose::Open,
    )));
    // A key name is not unique across hosts, endpoints, or databases.
    for request in [
        redis_value_request(
            "conn-b",
            "127.0.0.1:6379",
            0,
            "session:1",
            HostRedisValuePurpose::Open,
        ),
        redis_value_request(
            "conn-a",
            "127.0.0.1:6380",
            0,
            "session:1",
            HostRedisValuePurpose::Open,
        ),
        redis_value_request(
            "conn-a",
            "127.0.0.1:6379",
            1,
            "session:1",
            HostRedisValuePurpose::Open,
        ),
        redis_value_request(
            "conn-a",
            "127.0.0.1:6379",
            0,
            "session:2",
            HostRedisValuePurpose::Open,
        ),
    ] {
        assert!(!dialog.matches_request(&request));
    }
    // Purpose is not part of the target identity: the receiver decides what a
    // copy or verify read may do with the dialog.
    assert!(dialog.matches_request(&redis_value_request(
        "conn-a",
        "127.0.0.1:6379",
        0,
        "session:1",
        HostRedisValuePurpose::Copy,
    )));

    // The mutation identity is the target too: the same key on another
    // endpoint is not the dialog's key.
    let mutation = |target: &str| HostRedisMutationRequest {
        connection_id: "conn-a".to_string(),
        endpoint: redis_endpoint(target),
        database: 0,
        kind: HostRedisMutationKind::Expire,
        key: "session:1".to_string(),
        keys: Vec::new(),
        new_key: None,
        ttl_seconds: Some(60),
        password: zeroize::Zeroizing::new(String::new()),
        failure_fallback: "failed".to_string(),
    };
    assert!(dialog.matches_mutation(&mutation("127.0.0.1:6379")));
    assert!(!dialog.matches_mutation(&mutation("127.0.0.1:6380")));
}

fn secret_redis_value(body: &str) -> oxideterm_connection_monitor::ResourceRedisValue {
    oxideterm_connection_monitor::ResourceRedisValue {
        status: oxideterm_connection_monitor::ResourceRedisStatus::Available,
        kind: oxideterm_connection_monitor::ResourceRedisValueKind::Hash,
        raw_type: Some("Timeseries".to_string()),
        ttl: oxideterm_connection_monitor::ResourceRedisTtl::Never,
        memory_usage: Some(64),
        length: Some(2),
        body: body.to_string(),
        elements: vec![b"field".to_vec(), body.as_bytes().to_vec()],
    }
}

#[test]
fn redis_value_wipe_clears_every_secret_bearing_projection() {
    let mut value = secret_redis_value("secret");
    zeroize_redis_value(&mut value);
    assert!(value.body.is_empty());
    assert!(value.elements.is_empty());
    assert_eq!(value.raw_type.as_deref(), Some(""));
    // Metadata that is not secret stays readable for rendering.
    assert_eq!(value.length, Some(2));
    assert_eq!(value.memory_usage, Some(64));
}

#[test]
fn redis_value_dialog_replaces_and_clears_through_the_wiping_path() {
    let mut dialog = redis_value_dialog("conn-a", "127.0.0.1:6379", 0, "session:1");
    dialog.set_value(Some(secret_redis_value("first")));
    assert_eq!(
        dialog.value.as_ref().map(|value| value.body.as_str()),
        Some("first")
    );
    dialog.set_value(Some(secret_redis_value("second")));
    assert_eq!(
        dialog.value.as_ref().map(|value| value.body.as_str()),
        Some("second")
    );
    dialog.clear_value();
    assert!(dialog.value.is_none());
    dialog.set_value(None);
    assert!(dialog.value.is_none());
}

#[test]
fn invalidating_the_container_text_dialog_retires_its_running_capture() {
    let mut state = HostContainerState::new();
    let first = state.begin_container_text_dialog();
    let second = state.begin_container_text_dialog();
    assert_ne!(first, second);

    state.text_dialog_running_generation = Some(second);
    // No dialog was open, so nothing gets reported as closed.
    assert!(!state.invalidate_container_text_dialog());
    assert_ne!(state.text_dialog_generation, second);
    assert!(state.text_dialog_running_generation.is_none());
    assert!(state.text_dialog_running.is_none());
}
