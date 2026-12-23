// Copyright (C) 2026 jaime.su
// SPDX-License-Identifier: GPL-3.0-only

//! Background container inventory sampling.
//!
//! The shared profiler shell cannot include container discovery: one shell
//! command is built once per tick, while an engine inventory depends on a
//! discovery step that must run first and on the number of engines that
//! answered. This task therefore owns a second shell for the same connection:
//! it discovers engines, samples one container list per engine, and stores the
//! aggregate next to the profiler metrics. Nothing here touches the Docker
//! projection, so MCP, plugins and AI keep reading the same contracts.

use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;

use crate::container::{
    Container, ContainerDiscovery, ContainerEngine, ContainerInstance, ContainerStatus,
    containers_command, discovery_command_for, parse_discovery, parse_snapshot,
    sampling::{ContainerEngineSnapshot, ContainerSamplingSnapshot, clamp_interval},
};
use crate::profiler::{
    ProfilerRegistry, RESOURCE_CHANNEL_OPEN_TIMEOUT, RESOURCE_MAX_OUTPUT_SIZE, ResourceSampleError,
    ResourceSampleShell, ResourceSampler, shell_init_command,
};
use crate::sampling::{Outcome, SamplingTarget, SamplingWorker};

const CONTAINER_DISCOVERY_END_MARKER: &str = "===CONTAINER_DISCOVER_END===";
const CONTAINER_END_MARKER: &str = "===CONTAINER_END===";
/// A discovery run probes every engine with its own deadline, so it needs more
/// room than a single inventory command.
const CONTAINER_DISCOVERY_TIMEOUT: Duration = Duration::from_secs(60);
const CONTAINER_SAMPLE_TIMEOUT: Duration = Duration::from_secs(30);
/// Engines do not change between ticks; re-discovering every fourth tick keeps
/// a daemon that starts after the connection is picked up without paying the
/// probe cost on every sample.
const DISCOVERY_EVERY_TICKS: u32 = 4;
/// The profiler stretches its cadence in the background; container inventory
/// follows the same multiplier so a 5s interval does not keep probing remotely.
const BACKGROUND_INTERVAL_MULTIPLIER: u32 = 3;
/// Closing a shell can itself hang on a wedged channel; the sampler must not
/// wait forever for a clean close.
const SHELL_CLOSE_TIMEOUT: Duration = Duration::from_secs(5);

/// Owner of the sampling task. Dropping it stops the loop, cancels an in-flight
/// remote command, and closes the shell.
pub struct ContainerSamplingTask {
    stop_tx: Option<oneshot::Sender<()>>,
    _task: JoinHandle<()>,
}

impl Drop for ContainerSamplingTask {
    fn drop(&mut self) {
        if let Some(stop_tx) = self.stop_tx.take() {
            let _ = stop_tx.send(());
        }
    }
}

/// Start sampling on the runtime that is already running this connection's
/// profiler. The caller stores the returned handle; dropping it stops sampling.
#[allow(clippy::too_many_arguments)]
pub(crate) fn start_container_sampling_on(
    connection_id: String,
    sampler: Arc<dyn ResourceSampler>,
    os_type: String,
    interval_secs: u64,
    registry: ProfilerRegistry,
    update_tx: Option<mpsc::Sender<()>>,
    worker: SamplingWorker,
    generation: u64,
) -> ContainerSamplingTask {
    let (stop_tx, stop_rx) = oneshot::channel();
    let task = tokio::spawn(run_sampling(
        connection_id,
        sampler,
        os_type,
        clamp_interval(interval_secs),
        registry,
        update_tx,
        worker,
        generation,
        stop_rx,
    ));
    ContainerSamplingTask {
        stop_tx: Some(stop_tx),
        _task: task,
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_sampling(
    connection_id: String,
    sampler: Arc<dyn ResourceSampler>,
    os_type: String,
    interval: Duration,
    registry: ProfilerRegistry,
    update_tx: Option<mpsc::Sender<()>>,
    worker: SamplingWorker,
    generation: u64,
    mut stop_rx: oneshot::Receiver<()>,
) {
    let mut shell: Option<Box<dyn ResourceSampleShell>> = None;
    let mut known: Vec<ContainerInstance> = Vec::new();
    let mut docker_issue = None;
    let mut ticks_since_discovery = DISCOVERY_EVERY_TICKS;
    let mut last_finished: Option<tokio::time::Instant> = None;
    let cadence = || effective_interval(registry.background_throttled(), interval);

    'run: loop {
        let normal = last_finished.map_or(Duration::ZERO, |last| {
            cadence().saturating_sub(last.elapsed())
        });
        let wait = worker.wait(normal).max(worker.engine_wait());
        if !wait.is_zero() {
            tokio::select! {
                biased;
                _ = &mut stop_rx => break,
                _ = worker.wake.notified() => {},
                _ = registry.cadence_wake.notified() => {},
                _ = tokio::time::sleep(wait), if wait != Duration::MAX => {},
            }
            continue;
        }
        let Some(manual) = worker.begin(interval) else {
            break;
        };
        if shell.is_none() {
            match open_shell_cancellable(sampler.as_ref(), &os_type, &mut stop_rx).await {
                Ok(opened) => {
                    shell = Some(opened);
                    // Never run commands for endpoints learned on a previous shell.
                    known.clear();
                    ticks_since_discovery = DISCOVERY_EVERY_TICKS;
                }
                Err(OpenFailure::Stopped) => break,
                Err(OpenFailure::Failed(error)) => {
                    if worker.finish(Outcome::error(&error), cadence()).is_none() {
                        break;
                    }
                    let snapshot = discovery_failure(
                        &registry,
                        &connection_id,
                        ContainerStatus::Unavailable {
                            detail: Some(error),
                        },
                    );
                    if !record(&registry, &update_tx, &connection_id, generation, snapshot) {
                        break;
                    }
                    continue;
                }
            }
        }

        let allowed: Vec<_> = ContainerEngine::ALL
            .into_iter()
            .filter(|engine| worker.eligible(SamplingTarget::Engine(*engine)))
            .collect();
        let retry_missing = allowed.iter().any(|engine| {
            worker.failed(SamplingTarget::Engine(*engine))
                && !known.iter().any(|instance| instance.engine == *engine)
        });
        let mut outcome = Outcome::Success;
        let mut discovery_error = None;
        let mut unavailable = None;
        if manual || retry_missing || ticks_since_discovery >= DISCOVERY_EVERY_TICKS {
            let Some(result) =
                discover_cancellable(shell.as_mut().unwrap(), &os_type, &allowed, &mut stop_rx)
                    .await
            else {
                break;
            };
            match result {
                Err(error) => {
                    if !error.channel_reusable() {
                        release_shell(&mut shell).await;
                    }
                    outcome = Outcome::error(&error.to_string());
                    discovery_error = Some(error.to_string());
                    ticks_since_discovery = DISCOVERY_EVERY_TICKS;
                }
                Ok(discovery) if discovery.error.is_some() => {
                    outcome = Outcome::Unavailable;
                    discovery_error = discovery.error.map(|error| error.message().to_owned());
                    known.clear();
                }
                Ok(discovery) => {
                    if allowed.contains(&ContainerEngine::Docker) {
                        docker_issue = discovery.docker_issue();
                    }
                    // A missing row is inconclusive. Only explicit absence or denial
                    // stops an engine immediately. Successful discovery alone cannot
                    // clear a failed inventory read.
                    for engine in &allowed {
                        if !discovery
                            .instances
                            .iter()
                            .any(|instance| instance.engine == *engine)
                        {
                            let status =
                                match discovery.unavailable.iter().find(|u| u.engine == *engine) {
                                    Some(item) => item
                                        .detail
                                        .as_deref()
                                        .map_or(Outcome::Unavailable, Outcome::error),
                                    None => Outcome::Temporary,
                                };
                            worker.child_result(SamplingTarget::Engine(*engine), status, cadence());
                        }
                    }
                    if discovery.instances.is_empty() {
                        unavailable = Some(discovery.unavailable_summary());
                    }
                    known.retain(|instance| !allowed.contains(&instance.engine));
                    known.extend(
                        discovery
                            .instances
                            .into_iter()
                            .filter(|instance| allowed.contains(&instance.engine)),
                    );
                    ticks_since_discovery = 0;
                }
            }
        }

        let mut engines = Vec::with_capacity(known.len());
        if shell.is_some() {
            for instance in &known {
                if !allowed.contains(&instance.engine) {
                    continue;
                }
                let Some(sampled) = sample_engine_cancellable(
                    shell.as_mut().unwrap(),
                    &os_type,
                    instance,
                    &mut stop_rx,
                )
                .await
                else {
                    break 'run;
                };
                let (status, containers) = match sampled {
                    Ok(sample) => sample,
                    Err(error) => {
                        if !error.channel_reusable() {
                            release_shell(&mut shell).await;
                            outcome = Outcome::Temporary;
                        }
                        (
                            ContainerStatus::Error {
                                message: error.to_string(),
                            },
                            Vec::new(),
                        )
                    }
                };
                engines.push(ContainerEngineSnapshot {
                    instance: instance.clone(),
                    status,
                    containers,
                });
                if shell.is_none() {
                    break;
                }
            }
        }
        // A broken shared channel consumes only the round's budget. For an
        // engine with multiple sockets, one working socket keeps it usable.
        if shell.is_some() {
            for engine in allowed {
                let results = engines
                    .iter()
                    .filter(|sample| sample.instance.engine == engine);
                let mut result = None;
                for sample in results {
                    match &sample.status {
                        ContainerStatus::Available => {
                            result = Some(Outcome::Success);
                            break;
                        }
                        ContainerStatus::Unavailable { .. } => {
                            result.get_or_insert(Outcome::Unavailable);
                        }
                        ContainerStatus::Error { message } => {
                            let status = Outcome::error(message);
                            if result.is_none() || status == Outcome::Temporary {
                                result = Some(status);
                            }
                        }
                        ContainerStatus::Unknown => result = Some(Outcome::Temporary),
                    }
                }
                if let Some(result) = result {
                    worker.child_result(SamplingTarget::Engine(engine), result, cadence());
                }
            }
        }

        if worker.engine_wait() == Duration::MAX {
            outcome = Outcome::Unavailable;
        }
        let mut snapshot = if engines.is_empty() {
            if let Some(message) = discovery_error.take() {
                discovery_failure(
                    &registry,
                    &connection_id,
                    ContainerStatus::Error { message },
                )
            } else {
                ContainerSamplingSnapshot::unavailable(
                    now_ms(),
                    ContainerStatus::Unavailable {
                        detail: unavailable,
                    },
                )
            }
        } else {
            aggregate(now_ms(), engines)
        };
        if let Some(message) = discovery_error {
            if matches!(snapshot.status, ContainerStatus::Available) {
                snapshot.error = Some(message);
            } else {
                snapshot = discovery_failure(
                    &registry,
                    &connection_id,
                    ContainerStatus::Error { message },
                );
            }
        }
        snapshot.docker_issue = docker_issue;
        let Some(stopped) = worker.finish(outcome, cadence()) else {
            break;
        };
        if !record(&registry, &update_tx, &connection_id, generation, snapshot) {
            break;
        }
        if stopped {
            release_shell(&mut shell).await;
        }
        ticks_since_discovery = ticks_since_discovery.saturating_add(1);
        last_finished = Some(tokio::time::Instant::now());
    }
    release_shell(&mut shell).await;
    tracing::debug!(connection_id, "container sampling stopped");
}

pub fn effective_interval(throttled: bool, interval: Duration) -> Duration {
    if throttled {
        interval.saturating_mul(BACKGROUND_INTERVAL_MULTIPLIER)
    } else {
        interval
    }
}

enum OpenFailure {
    Stopped,
    Failed(String),
}

/// A one-shot consumer borrows neither the panel's shell nor its retry budget.
/// Recheck the route before using endpoints discovered by an earlier command.
pub async fn sample_container_inventory_once(
    sampler: &dyn ResourceSampler,
    os_type: &str,
    current: impl Fn() -> bool,
) -> Option<ContainerSamplingSnapshot> {
    let mut shell = open_shell(sampler, os_type).await.ok()?;
    let result = async {
        if !current() {
            return None;
        }
        let discovery = discover(&mut shell, os_type, &ContainerEngine::ALL)
            .await
            .ok()?;
        let mut engines = Vec::new();
        for instance in discovery.instances {
            if !current() {
                return None;
            }
            let (status, containers) = sample_engine(&mut shell, os_type, &instance).await.ok()?;
            engines.push(ContainerEngineSnapshot {
                instance,
                status,
                containers,
            });
        }
        Some(aggregate(now_ms(), engines))
    }
    .await;
    let _ = tokio::time::timeout(SHELL_CLOSE_TIMEOUT, shell.close()).await;
    result
}

async fn open_shell_cancellable(
    sampler: &dyn ResourceSampler,
    os_type: &str,
    stop_rx: &mut oneshot::Receiver<()>,
) -> Result<Box<dyn ResourceSampleShell>, OpenFailure> {
    tokio::select! {
        biased;
        _ = &mut *stop_rx => Err(OpenFailure::Stopped),
        opened = open_shell(sampler, os_type) => opened.map_err(OpenFailure::Failed),
    }
}

async fn open_shell(
    sampler: &dyn ResourceSampler,
    os_type: &str,
) -> Result<Box<dyn ResourceSampleShell>, String> {
    sampler
        .open_shell(shell_init_command(os_type), RESOURCE_CHANNEL_OPEN_TIMEOUT)
        .await
}

async fn discover_cancellable(
    shell: &mut Box<dyn ResourceSampleShell>,
    os_type: &str,
    engines: &[ContainerEngine],
    stop_rx: &mut oneshot::Receiver<()>,
) -> Option<Result<ContainerDiscovery, ResourceSampleError>> {
    tokio::select! {
        biased;
        _ = &mut *stop_rx => None,
        result = discover(shell, os_type, engines) => Some(result),
    }
}

async fn sample_engine_cancellable(
    shell: &mut Box<dyn ResourceSampleShell>,
    os_type: &str,
    instance: &ContainerInstance,
    stop_rx: &mut oneshot::Receiver<()>,
) -> Option<Result<(ContainerStatus, Vec<Container>), ResourceSampleError>> {
    tokio::select! {
        biased;
        _ = &mut *stop_rx => None,
        result = sample_engine(shell, os_type, instance) => Some(result),
    }
}

async fn discover(
    shell: &mut Box<dyn ResourceSampleShell>,
    os_type: &str,
    engines: &[ContainerEngine],
) -> Result<ContainerDiscovery, ResourceSampleError> {
    let command = submit_line(&discovery_command_for(os_type, engines));
    let output = shell
        .sample_until(
            &command,
            CONTAINER_DISCOVERY_END_MARKER,
            CONTAINER_DISCOVERY_TIMEOUT,
            RESOURCE_MAX_OUTPUT_SIZE,
        )
        .await?;
    let discovery = parse_discovery(&output);
    // A complete probe reports even missing CLIs. Empty or malformed output
    // is not evidence that the host has lost all its engines.
    if discovery.instances.is_empty()
        && discovery.unavailable.is_empty()
        && discovery.error.is_none()
    {
        return Err(ResourceSampleError::Failed(
            "Incomplete container discovery".into(),
        ));
    }
    Ok(discovery)
}

async fn sample_engine(
    shell: &mut Box<dyn ResourceSampleShell>,
    os_type: &str,
    instance: &ContainerInstance,
) -> Result<(ContainerStatus, Vec<Container>), ResourceSampleError> {
    let command = match containers_command(os_type, instance) {
        Ok(command) => submit_line(&command),
        Err(message) => {
            return Ok((ContainerStatus::Error { message }, Vec::new()));
        }
    };
    let output = shell
        .sample_until(
            &command,
            CONTAINER_END_MARKER,
            CONTAINER_SAMPLE_TIMEOUT,
            RESOURCE_MAX_OUTPUT_SIZE,
        )
        .await?;
    let snapshot = parse_snapshot(&output);
    Ok((snapshot.status, snapshot.containers))
}

/// The persistent shell echoes input rather than executing an unterminated
/// line, so every command must end with a newline.
fn submit_line(command: &str) -> String {
    if command.ends_with('\n') {
        command.to_string()
    } else {
        format!("{command}\n")
    }
}

/// Close and drop the shell. `take()` removes it from the loop first so a
/// later failure can never leave a half-closed channel in the sampler.
async fn release_shell(shell: &mut Option<Box<dyn ResourceSampleShell>>) {
    if let Some(mut opened) = shell.take() {
        let _ = tokio::time::timeout(SHELL_CLOSE_TIMEOUT, opened.close()).await;
    }
}

/// Aggregate status keeps the panel honest: one healthy engine makes the
/// snapshot available, while an all-failed sample stays an error.
fn aggregate(
    sampled_at_ms: u64,
    engines: Vec<ContainerEngineSnapshot>,
) -> ContainerSamplingSnapshot {
    let status = engines
        .iter()
        .find(|engine| matches!(engine.status, ContainerStatus::Available))
        .map(|engine| engine.status.clone())
        .or_else(|| {
            engines.iter().find_map(|engine| match &engine.status {
                ContainerStatus::Unavailable { .. } => Some(engine.status.clone()),
                _ => None,
            })
        })
        .or_else(|| engines.first().map(|engine| engine.status.clone()))
        .unwrap_or_else(|| ContainerStatus::Unavailable { detail: None });
    ContainerSamplingSnapshot {
        docker_issue: None,
        sampled_at_ms,
        status,
        engines,
        error: None,
    }
}

// Retained rows keep their original sample time. An earlier diagnostic alone
// is not inventory and must not mask a more recent failure.
fn discovery_failure(
    registry: &ProfilerRegistry,
    connection_id: &str,
    status: ContainerStatus,
) -> ContainerSamplingSnapshot {
    let mut failure = ContainerSamplingSnapshot::unavailable(now_ms(), status);
    if let Some(previous) = registry.container_snapshot(connection_id)
        && previous
            .engines
            .iter()
            .any(|engine| matches!(engine.status, ContainerStatus::Available))
    {
        failure.sampled_at_ms = previous.sampled_at_ms;
        failure.engines = previous.engines;
    }
    failure
}

fn record(
    registry: &ProfilerRegistry,
    update_tx: &Option<mpsc::Sender<()>>,
    connection_id: &str,
    generation: u64,
    snapshot: ContainerSamplingSnapshot,
) -> bool {
    let stored = registry.record_containers(connection_id, generation, snapshot);
    if stored {
        if let Some(update_tx) = update_tx {
            let _ = update_tx.try_send(());
        }
    }
    stored
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn inventory_worker(registry: &ProfilerRegistry) -> SamplingWorker {
        registry.sampling.attach(
            "conn",
            SamplingTarget::Containers,
            &Arc::new(tokio::sync::Notify::new()),
        )
    }

    const MISSING_ENGINES: &str = concat!(
        "===CONTAINER_DISCOVER===\n",
        "UNAVAILABLE\tDOCKER\tdocker CLI not found\n",
        "UNAVAILABLE\tPODMAN\tpodman CLI not found\n",
        "UNAVAILABLE\tNERDCTL\tnerdctl CLI not found\n",
        "UNAVAILABLE\tWSLC\twslc CLI not found\n",
        "===CONTAINER_DISCOVER_END===",
    );

    #[test]
    fn interval_is_clamped_to_the_offered_values() {
        assert_eq!(clamp_interval(1), Duration::from_secs(5));
        assert_eq!(clamp_interval(15), Duration::from_secs(15));
        assert_eq!(clamp_interval(600), Duration::from_secs(60));
    }

    #[test]
    fn background_throttling_stretches_the_interval() {
        assert_eq!(
            effective_interval(false, Duration::from_secs(5)),
            Duration::from_secs(5)
        );
        assert_eq!(
            effective_interval(true, Duration::from_secs(5)),
            Duration::from_secs(15)
        );
    }

    #[test]
    fn aggregate_prefers_an_available_engine() {
        let docker = ContainerInstance::new(
            crate::container::ContainerEngine::Docker,
            crate::container::ContainerTransport::Cli,
            Some("28.0.1"),
        );
        let podman = ContainerInstance::new(
            crate::container::ContainerEngine::Podman,
            crate::container::ContainerTransport::Cli,
            Some("5.0.0"),
        );
        let snapshot = aggregate(
            42,
            vec![
                ContainerEngineSnapshot {
                    instance: docker,
                    status: ContainerStatus::Error {
                        message: "daemon down".into(),
                    },
                    containers: Vec::new(),
                },
                ContainerEngineSnapshot {
                    instance: podman,
                    status: ContainerStatus::Available,
                    containers: vec![Container {
                        id: "abc".into(),
                        name: "web".into(),
                        image: "nginx".into(),
                        state: "running".into(),
                        status: "Up".into(),
                        ports: None,
                        created: None,
                        pid: None,
                    }],
                },
            ],
        );
        assert_eq!(snapshot.sampled_at_ms, 42);
        assert!(matches!(snapshot.status, ContainerStatus::Available));
        assert_eq!(snapshot.engines.len(), 2);
        assert_eq!(snapshot.engines[1].containers.len(), 1);
    }

    #[test]
    fn stale_generation_cannot_overwrite_a_new_entry() {
        let registry = ProfilerRegistry::new();
        assert!(registry.start("conn"));
        let snapshot = ContainerSamplingSnapshot::unavailable(
            1,
            ContainerStatus::Unavailable { detail: None },
        );
        assert!(!registry.record_containers("conn", 9, snapshot.clone()));
        assert!(registry.record_containers("conn", 0, snapshot.clone()));
        registry.mark_degraded("conn");
        assert!(registry.container_snapshot("conn").is_none());
        assert!(!registry.record_containers("conn", 0, snapshot));
    }

    #[derive(Clone, Copy)]
    enum Script {
        Empty,
        ReusableLimit,
        BrokenDiscovery,
        BrokenInventory,
        Healthy,
        RediscoveryFailures,
        Partial,
    }

    struct ScriptedShell {
        closes: Arc<AtomicUsize>,
        discovery_calls: Arc<AtomicUsize>,
        sample_delay: Option<Duration>,
        script: Script,
    }

    impl ResourceSampleShell for ScriptedShell {
        fn sample_until<'a>(
            &'a mut self,
            command: &'a str,
            end_marker: &'a str,
            _timeout: Duration,
            _max_output_size: usize,
        ) -> crate::profiler::ResourceSamplerFuture<
            'a,
            Result<String, crate::profiler::ResourceSampleError>,
        > {
            let delay = self.sample_delay;
            let script = self.script;
            let discovery_calls = self.discovery_calls.clone();
            Box::pin(async move {
                if let Some(delay) = delay {
                    tokio::time::sleep(delay).await;
                }
                match (script, end_marker) {
                    // Only inventory updates should wake the lifecycle test.
                    (_, crate::profiler::RESOURCE_END_MARKER) => std::future::pending().await,
                    (Script::Empty, CONTAINER_DISCOVERY_END_MARKER) => Ok(MISSING_ENGINES.into()),
                    (Script::Partial, CONTAINER_DISCOVERY_END_MARKER) => {
                        let round = discovery_calls.fetch_add(1, Ordering::SeqCst);
                        assert!(command.contains("command -v podman"));
                        assert_eq!(command.contains("command -v docker"), matches!(round, 0 | 3));
                        let docker = match round {
                            0 => "UNAVAILABLE\tDOCKER\tpermission denied while trying to connect to unix:///var/run/docker.sock\n",
                            3 => "INST\tDOCKER\tCLI\t\t28.0.1\t0\n",
                            _ => "",
                        };
                        Ok(format!(
                            "===CONTAINER_DISCOVER===\n{docker}INST\tPODMAN\tCLI\t\t5.8.2\t0\nUNAVAILABLE\tWSLC\twslc CLI not found\nUNAVAILABLE\tNERDCTL\tnerdctl CLI not found\n===CONTAINER_DISCOVER_END==="
                        ))
                    }
                    (Script::ReusableLimit, _) => Err(ResourceSampleError::OutputLimit {
                        channel_reusable: true,
                    }),
                    (Script::BrokenDiscovery, CONTAINER_DISCOVERY_END_MARKER) => {
                        Err(ResourceSampleError::Failed("channel closed".into()))
                    }
                    (Script::BrokenInventory, CONTAINER_END_MARKER) => {
                        Err(ResourceSampleError::OutputLimit {
                            channel_reusable: false,
                        })
                    }
                    (
                        Script::RediscoveryFailures,
                        CONTAINER_DISCOVERY_END_MARKER,
                    ) => match discovery_calls.fetch_add(1, Ordering::SeqCst) {
                        0 | 3 => Ok(concat!(
                            "===CONTAINER_DISCOVER===\nINST\tDOCKER\tCLI\t\t28.0.1\t0\n",
                            "===CONTAINER_DISCOVER_END==="
                        )
                        .into()),
                        1 => Err(ResourceSampleError::OutputLimit {
                            channel_reusable: true,
                        }),
                        2 => Err(ResourceSampleError::Failed("channel closed".into())),
                        _ => Ok(MISSING_ENGINES.into()),
                    },
                    (_, CONTAINER_DISCOVERY_END_MARKER) => Ok(concat!(
                        "===CONTAINER_DISCOVER===\nINST\tDOCKER\tCLI\t\t28.0.1\t0\n",
                        "===CONTAINER_DISCOVER_END==="
                    ).into()),
                    (_, CONTAINER_END_MARKER) => Ok(concat!(
                        "===CONTAINER===\n",
                        "CTR\t{\"ID\":\"abc123\",\"Names\":\"web\",\"Image\":\"nginx\",\"State\":\"running\"}\n",
                        "===CONTAINER_END==="
                    ).into()),
                    _ => panic!("unexpected marker: {end_marker}"),
                }
            })
        }

        fn close<'a>(
            &'a mut self,
        ) -> crate::profiler::ResourceSamplerFuture<'a, Result<(), String>> {
            self.closes.fetch_add(1, Ordering::SeqCst);
            Box::pin(async { Ok(()) })
        }
    }

    struct ScriptedSampler {
        opens: Arc<AtomicUsize>,
        closes: Arc<AtomicUsize>,
        discovery_calls: Arc<AtomicUsize>,
        sample_delay: Option<Duration>,
        script: Script,
    }

    impl ResourceSampler for ScriptedSampler {
        fn open_shell<'a>(
            &'a self,
            _init_command: &'a str,
            _timeout: Duration,
        ) -> crate::profiler::ResourceSamplerFuture<'a, Result<Box<dyn ResourceSampleShell>, String>>
        {
            let opened = self.opens.fetch_add(1, Ordering::SeqCst);
            let closes = self.closes.clone();
            let discovery_calls = self.discovery_calls.clone();
            let sample_delay = self.sample_delay;
            let script = match self.script {
                Script::BrokenDiscovery | Script::BrokenInventory if opened > 0 => Script::Healthy,
                script => script,
            };
            Box::pin(async move {
                Ok(Box::new(ScriptedShell {
                    closes,
                    discovery_calls,
                    sample_delay,
                    script,
                }) as Box<dyn ResourceSampleShell>)
            })
        }
    }

    fn sampler_fixture(
        opens: &Arc<AtomicUsize>,
        closes: &Arc<AtomicUsize>,
        sample_delay: Option<Duration>,
        script: Script,
    ) -> Arc<ScriptedSampler> {
        Arc::new(ScriptedSampler {
            opens: opens.clone(),
            closes: closes.clone(),
            discovery_calls: Arc::new(AtomicUsize::new(0)),
            sample_delay,
            script,
        })
    }

    #[tokio::test(start_paused = true)]
    async fn one_shot_inventory_rechecks_the_route_between_discovery_and_capture() {
        let opens = Arc::new(AtomicUsize::new(0));
        let closes = Arc::new(AtomicUsize::new(0));
        let sampler = sampler_fixture(&opens, &closes, None, Script::Healthy);
        let read = sample_container_inventory_once(sampler.as_ref(), "Linux", || true)
            .await
            .unwrap();
        assert_eq!(read.engines[0].containers[0].name, "web");
        let checks = AtomicUsize::new(0);
        let stale = sample_container_inventory_once(sampler.as_ref(), "Linux", || {
            checks.fetch_add(1, Ordering::SeqCst) == 0
        })
        .await;
        assert!(stale.is_none());
        assert_eq!(closes.load(Ordering::SeqCst), 2);
    }

    #[tokio::test(start_paused = true)]
    async fn rediscovery_skips_denied_engine_until_explicit_reprobe() {
        let registry = ProfilerRegistry::new();
        registry.start("conn");
        let sampler = sampler_fixture(
            &Default::default(),
            &Default::default(),
            None,
            Script::Partial,
        );
        let (tx, mut updates) = mpsc::channel(1);
        let _task = start_container_sampling_on(
            "conn".into(),
            sampler.clone(),
            "Linux".into(),
            15,
            registry.clone(),
            Some(tx),
            inventory_worker(&registry),
            0,
        );
        let docker = SamplingTarget::Engine(ContainerEngine::Docker);
        for round in 0..6 {
            if round == 5 {
                assert!(registry.request_container_refresh("conn"));
            }
            updates.recv().await.unwrap();
            let snapshot = registry.container_snapshot("conn").unwrap();
            assert_eq!(snapshot.engines[0].instance.engine, ContainerEngine::Podman);
            assert_eq!(snapshot.engines[0].containers[0].name, "web");
            assert!(registry.sampling_status("conn", docker).stopped);
            assert_eq!(
                snapshot.docker_issue,
                Some(crate::container::DockerIssue::SocketDenied)
            );
        }
        assert_eq!(sampler.discovery_calls.load(Ordering::SeqCst), 3);
        assert!(registry.request_reprobe("conn", docker));
        updates.recv().await.unwrap();
        assert_eq!(sampler.discovery_calls.load(Ordering::SeqCst), 4);
        assert!(!registry.sampling_status("conn", docker).stopped);
        let snapshot = registry.container_snapshot("conn").unwrap();
        assert_eq!(snapshot.docker_issue, None);
        assert!(
            snapshot
                .engines
                .iter()
                .any(|engine| engine.instance.engine == ContainerEngine::Docker
                    && engine.containers[0].name == "web")
        );
    }

    #[tokio::test(start_paused = true)]
    async fn no_engine_releases_the_shell_without_timed_reprobes() {
        let registry = ProfilerRegistry::new();
        assert!(registry.start("conn"));
        let opens = Arc::new(AtomicUsize::new(0));
        let closes = Arc::new(AtomicUsize::new(0));
        let worker = inventory_worker(&registry);
        let sampler = sampler_fixture(&opens, &closes, None, Script::Empty);
        let task = start_container_sampling_on(
            "conn".into(),
            sampler,
            "Linux".into(),
            15,
            registry.clone(),
            None,
            worker,
            0,
        );

        tokio::time::sleep(Duration::from_secs(1)).await;
        assert_eq!(opens.load(Ordering::SeqCst), 1);
        assert_eq!(closes.load(Ordering::SeqCst), 1);
        assert!(matches!(
            registry
                .container_snapshot("conn")
                .map(|snapshot| snapshot.status),
            Some(ContainerStatus::Unavailable { .. })
        ));

        registry.set_background_throttled(true);
        registry.set_background_throttled(false);
        tokio::time::sleep(Duration::from_secs(600)).await;
        assert_eq!(opens.load(Ordering::SeqCst), 1);
        drop(task);
        assert_eq!(closes.load(Ordering::SeqCst), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn explicit_reprobe_reopens_after_empty_discovery() {
        let registry = ProfilerRegistry::new();
        assert!(registry.start("conn"));
        let opens = Arc::new(AtomicUsize::new(0));
        let closes = Arc::new(AtomicUsize::new(0));
        let worker = inventory_worker(&registry);
        let sampler = sampler_fixture(&opens, &closes, None, Script::Empty);
        let task = start_container_sampling_on(
            "conn".into(),
            sampler,
            "Linux".into(),
            15,
            registry.clone(),
            None,
            worker,
            0,
        );

        tokio::time::sleep(Duration::from_secs(1)).await;
        assert_eq!(opens.load(Ordering::SeqCst), 1);
        assert!(!registry.request_container_refresh("conn"));
        assert!(registry.request_reprobe("conn", SamplingTarget::Containers));
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert_eq!(opens.load(Ordering::SeqCst), 2);

        drop(task);
    }

    #[tokio::test(start_paused = true)]
    async fn broken_channels_are_replaced_before_retrying_inventory() {
        for script in [Script::BrokenDiscovery, Script::BrokenInventory] {
            let registry = ProfilerRegistry::new();
            assert!(registry.start("conn"));
            let opens = Arc::new(AtomicUsize::new(0));
            let closes = Arc::new(AtomicUsize::new(0));
            let worker = inventory_worker(&registry);
            let (tx, mut updates) = mpsc::channel(2);
            let _task = start_container_sampling_on(
                "conn".into(),
                sampler_fixture(&opens, &closes, None, script),
                "Linux".into(),
                60,
                registry.clone(),
                Some(tx),
                worker,
                0,
            );

            tokio::time::timeout(Duration::from_secs(1), updates.recv())
                .await
                .expect("channel failure must be reported")
                .unwrap();
            assert!(matches!(
                registry.container_snapshot("conn").unwrap().status,
                ContainerStatus::Error { .. }
            ));
            assert_eq!(closes.load(Ordering::SeqCst), 1);
            assert!(!registry.request_container_refresh("conn"));
            tokio::time::advance(Duration::from_secs(60)).await;
            tokio::time::timeout(Duration::from_secs(1), updates.recv())
                .await
                .expect("the next eligible tick should use a fresh channel")
                .unwrap();
            assert_eq!(opens.load(Ordering::SeqCst), 2);
            let snapshot = registry.container_snapshot("conn").unwrap();
            assert_eq!(snapshot.status, ContainerStatus::Available);
            assert_eq!(snapshot.engines[0].containers[0].name, "web");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn foreground_wakes_throttled_inventory_and_disabled_sampling_rejects_refresh() {
        let registry = ProfilerRegistry::new();
        registry.set_background_throttled(true);
        let sampler = sampler_fixture(
            &Arc::new(AtomicUsize::new(0)),
            &Arc::new(AtomicUsize::new(0)),
            None,
            Script::Healthy,
        );
        let (tx, mut updates) = mpsc::channel(2);
        let mut config = crate::profiler::ResourceSamplingConfig {
            container_interval_secs: 15,
            ..Default::default()
        };
        let start = |config| {
            registry.start_with_sampler_on_config(
                "conn",
                sampler.clone(),
                "Linux",
                config,
                Some(tx.clone()),
                tokio::runtime::Handle::current(),
            )
        };
        assert!(start(config));
        tokio::time::timeout(Duration::from_secs(1), updates.recv())
            .await
            .expect("initial inventory must arrive")
            .unwrap();
        assert_eq!(
            registry.container_snapshot("conn").unwrap().engines[0].containers[0].name,
            "web"
        );
        assert!(
            tokio::time::timeout(Duration::from_secs(16), updates.recv())
                .await
                .is_err()
        );
        registry.set_background_throttled(false);
        tokio::time::timeout(Duration::from_secs(1), updates.recv())
            .await
            .expect("foreground must wake inventory before the 45s background deadline")
            .unwrap();

        config.containers = false;
        assert!(start(config));
        assert!(!registry.request_container_refresh("conn"));
        registry.stop("conn");
    }

    #[tokio::test]
    async fn dropping_the_handle_cancels_an_in_flight_sample() {
        let registry = ProfilerRegistry::new();
        assert!(registry.start("conn"));
        let opens = Arc::new(AtomicUsize::new(0));
        let closes = Arc::new(AtomicUsize::new(0));
        let worker = inventory_worker(&registry);
        let sampler = sampler_fixture(
            &opens,
            &closes,
            Some(Duration::from_secs(60)),
            Script::Empty,
        );
        let task = start_container_sampling_on(
            "conn".into(),
            sampler,
            "Linux".into(),
            15,
            registry,
            None,
            worker,
            0,
        );

        tokio::time::sleep(Duration::from_millis(50)).await;
        drop(task);
        tokio::time::timeout(Duration::from_secs(2), async {
            while closes.load(Ordering::SeqCst) == 0 {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("stopping must close the shell without waiting for the sample timeout");
    }

    #[tokio::test(start_paused = true)]
    async fn rediscovery_failure_keeps_the_last_published_inventory() {
        let registry = ProfilerRegistry::new();
        assert!(registry.start("conn"));
        let opens = Arc::new(AtomicUsize::new(0));
        let closes = Arc::new(AtomicUsize::new(0));
        let worker = inventory_worker(&registry);
        let (tx, mut updates) = mpsc::channel(4);
        let _task = start_container_sampling_on(
            "conn".into(),
            sampler_fixture(&opens, &closes, None, Script::RediscoveryFailures),
            "Linux".into(),
            15,
            registry.clone(),
            Some(tx),
            worker,
            0,
        );

        tokio::time::timeout(Duration::from_secs(1), updates.recv())
            .await
            .expect("initial inventory must arrive")
            .unwrap();
        assert_eq!(
            registry.container_snapshot("conn").unwrap().engines[0].containers[0].name,
            "web"
        );

        assert!(registry.request_container_refresh("conn"));
        tokio::time::timeout(Duration::from_secs(1), updates.recv())
            .await
            .expect("the healthy inventory update must arrive")
            .unwrap();
        let snapshot = registry.container_snapshot("conn").unwrap();
        assert!(matches!(snapshot.status, ContainerStatus::Available));
        assert_eq!(
            snapshot.error.as_deref(),
            Some("Sample output exceeded the size limit")
        );
        assert_eq!(snapshot.engines[0].containers[0].name, "web");
        // The failed rediscovery must not publish an empty error snapshot
        // before the next inventory sample replaces it.
        assert!(
            tokio::time::timeout(Duration::from_secs(1), updates.recv())
                .await
                .is_err()
        );

        assert!(!registry.request_container_refresh("conn"));
        tokio::time::advance(Duration::from_secs(14)).await;
        tokio::time::timeout(Duration::from_secs(1), updates.recv())
            .await
            .unwrap()
            .unwrap();
        let stale = registry.container_snapshot("conn").unwrap();
        assert!(matches!(stale.status, ContainerStatus::Error { .. }));
        assert_eq!(stale.error.as_deref(), Some("channel closed"));
        assert_eq!(stale.sampled_at_ms, snapshot.sampled_at_ms);
        assert_eq!(stale.engines, snapshot.engines);

        assert!(!registry.request_container_refresh("conn"));
        tokio::time::advance(Duration::from_secs(30)).await;
        tokio::time::timeout(Duration::from_secs(1), updates.recv())
            .await
            .unwrap()
            .unwrap();
        let recovered = registry.container_snapshot("conn").unwrap();
        assert_eq!(recovered.status, ContainerStatus::Available);
        assert_eq!(recovered.error, None);
        assert_eq!(recovered.engines[0].containers[0].name, "web");

        assert!(registry.request_container_refresh("conn"));
        tokio::time::timeout(Duration::from_secs(1), updates.recv())
            .await
            .unwrap()
            .unwrap();
        let empty = registry.container_snapshot("conn").unwrap();
        assert!(matches!(empty.status, ContainerStatus::Unavailable { .. }));
        assert!(empty.engines.is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn reusable_discovery_limit_retries_then_parks_until_reprobe() {
        let registry = ProfilerRegistry::new();
        assert!(registry.start("conn"));
        let opens = Arc::new(AtomicUsize::new(0));
        let closes = Arc::new(AtomicUsize::new(0));
        let worker = inventory_worker(&registry);
        let sampler = sampler_fixture(&opens, &closes, None, Script::ReusableLimit);
        let task = start_container_sampling_on(
            "conn".into(),
            sampler,
            "Linux".into(),
            15,
            registry.clone(),
            None,
            worker,
            0,
        );

        tokio::time::sleep(Duration::from_secs(1)).await;
        assert_eq!(opens.load(Ordering::SeqCst), 1);
        assert_eq!(closes.load(Ordering::SeqCst), 0);
        assert!(matches!(
            registry
                .container_snapshot("conn")
                .map(|snapshot| snapshot.status),
            Some(ContainerStatus::Error { .. })
        ));

        tokio::time::sleep(Duration::from_secs(600)).await;
        assert_eq!(closes.load(Ordering::SeqCst), 1);
        assert_eq!(opens.load(Ordering::SeqCst), 1);
        assert!(!registry.request_container_refresh("conn"));
        assert!(registry.request_reprobe("conn", SamplingTarget::Containers));
        tokio::task::yield_now().await;
        assert_eq!(opens.load(Ordering::SeqCst), 2);
        drop(task);
    }
}
