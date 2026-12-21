// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use tokio::{
    runtime::Handle,
    sync::{Notify, mpsc, oneshot},
    task::JoinHandle,
    time::Instant,
};

use crate::{ResourceSampleShell, ResourceSampler, shell_init_command};

use super::provider::gpu_os_supported;
use super::{
    DEFAULT_GPU_SAMPLING_INTERVAL_SECS, GPU_CHANNEL_OPEN_TIMEOUT, GPU_END_MARKER,
    GPU_MAX_OUTPUT_SIZE, GPU_SAMPLE_TIMEOUT, GpuSnapshot, GpuSnapshotStatus, GpuUpdate,
    build_gpu_sample_command, clamp_gpu_interval_secs, parse_gpu_snapshot,
};

const GPU_MAX_CONSECUTIVE_FAILURES: u32 = 3;

/// Owns one page-scoped GPU sampler and its cancellation path.
pub struct GpuSamplingTask {
    interval_secs: u64,
    connection_id: String,
    stop_tx: Option<oneshot::Sender<()>>,
    background_throttled: Arc<AtomicBool>,
    cadence_wake: Arc<Notify>,
    // Retain the worker handle for exactly as long as the page owns sampling.
    _task: JoinHandle<()>,
}

impl GpuSamplingTask {
    pub fn connection_id(&self) -> &str {
        &self.connection_id
    }

    pub fn interval_secs(&self) -> u64 {
        self.interval_secs
    }

    pub fn is_finished(&self) -> bool {
        self._task.is_finished()
    }

    pub fn set_background_throttled(&self, throttled: bool) {
        let previous = self.background_throttled.swap(throttled, Ordering::AcqRel);
        if previous && !throttled {
            self.cadence_wake.notify_waiters();
        }
    }

    pub fn stop(mut self) {
        self.request_stop();
    }

    fn request_stop(&mut self) {
        if let Some(stop_tx) = self.stop_tx.take() {
            let _ = stop_tx.send(());
        }
    }
}

impl Drop for GpuSamplingTask {
    fn drop(&mut self) {
        // The worker owns the shell channel. Dropping the page owner requests
        // bounded cleanup without touching the shared SSH connection.
        self.request_stop();
    }
}

pub fn start_gpu_sampling_on(
    connection_id: String,
    sampler: Arc<dyn ResourceSampler>,
    os_type: String,
    update_tx: mpsc::UnboundedSender<GpuUpdate>,
    runtime: Handle,
) -> GpuSamplingTask {
    start_gpu_sampling_on_with_interval(
        connection_id,
        sampler,
        os_type,
        DEFAULT_GPU_SAMPLING_INTERVAL_SECS,
        update_tx,
        runtime,
    )
}

pub fn start_gpu_sampling_on_with_interval(
    connection_id: String,
    sampler: Arc<dyn ResourceSampler>,
    os_type: String,
    interval_secs: u64,
    update_tx: mpsc::UnboundedSender<GpuUpdate>,
    runtime: Handle,
) -> GpuSamplingTask {
    let interval_secs = clamp_gpu_interval_secs(interval_secs);
    let (stop_tx, stop_rx) = oneshot::channel();
    let background_throttled = Arc::new(AtomicBool::new(false));
    let cadence_wake = Arc::new(Notify::new());
    let task_connection_id = connection_id.clone();
    let task_throttled = background_throttled.clone();
    let task_cadence_wake = cadence_wake.clone();
    let task = runtime.spawn(async move {
        sample_loop(
            task_connection_id,
            interval_secs,
            sampler,
            os_type,
            update_tx,
            stop_rx,
            task_throttled,
            task_cadence_wake,
        )
        .await;
    });
    GpuSamplingTask {
        interval_secs,
        connection_id,
        stop_tx: Some(stop_tx),
        background_throttled,
        cadence_wake,
        _task: task,
    }
}

async fn sample_loop(
    connection_id: String,
    interval_secs: u64,
    sampler: Arc<dyn ResourceSampler>,
    os_type: String,
    update_tx: mpsc::UnboundedSender<GpuUpdate>,
    mut stop_rx: oneshot::Receiver<()>,
    background_throttled: Arc<AtomicBool>,
    cadence_wake: Arc<Notify>,
) {
    if !gpu_os_supported(&os_type) {
        emit_snapshot(
            &update_tx,
            &connection_id,
            GpuSnapshot {
                timestamp_ms: now_ms(),
                status: GpuSnapshotStatus::Unsupported,
                devices: Vec::new(),
                processes: Vec::new(),
            },
        );
        return;
    }

    let mut shell: Option<Box<dyn ResourceSampleShell>> = None;
    let command = build_gpu_sample_command(&os_type);
    let interval = Duration::from_secs(interval_secs);
    let mut consecutive_failures = 0_u32;
    let mut last_started: Option<Instant> = None;

    'sampling: loop {
        if let Some(started) = last_started {
            loop {
                let base = if background_throttled.load(Ordering::Acquire) {
                    interval.saturating_mul(3)
                } else {
                    interval
                };
                let delay = if consecutive_failures == 0 {
                    base
                } else {
                    crate::profiler::retry_delay(base, consecutive_failures)
                };
                tokio::select! {
                    biased;
                    _ = &mut stop_rx => break 'sampling,
                    _ = cadence_wake.notified() => continue,
                    _ = tokio::time::sleep_until(started + delay) => break,
                }
            }
        }
        last_started = Some(Instant::now());
        // Opening a replacement channel is part of the same retry budget as reading it.
        let attempt = async {
            if shell.is_none() {
                shell = Some(open_gpu_shell(sampler.as_ref(), &os_type).await?);
            }
            shell
                .as_mut()
                .unwrap()
                .sample_until(
                    &command,
                    GPU_END_MARKER,
                    GPU_SAMPLE_TIMEOUT,
                    GPU_MAX_OUTPUT_SIZE,
                )
                .await
                .map_err(|error| error.to_string())
        };
        let sampled = tokio::select! {
            biased;
            _ = &mut stop_rx => break,
            result = attempt => result,
        };
        match sampled {
            Ok(output) => {
                let snapshot = parse_gpu_snapshot(&output, now_ms());
                let failed = matches!(snapshot.status, GpuSnapshotStatus::Error(_));
                let complete = matches!(
                    snapshot.status,
                    GpuSnapshotStatus::Unavailable | GpuSnapshotStatus::NoDevices
                );
                emit_snapshot(&update_tx, &connection_id, snapshot);
                if complete {
                    break;
                }
                if !failed {
                    consecutive_failures = 0;
                    continue;
                }
            }
            Err(error) => emit_error(&update_tx, &connection_id, &error),
        }
        consecutive_failures += 1;
        if consecutive_failures >= GPU_MAX_CONSECUTIVE_FAILURES {
            break;
        }
        if let Some(mut failed) = shell.take() {
            let _ = tokio::time::timeout(GPU_SAMPLE_TIMEOUT, failed.close()).await;
        }
        last_started = Some(Instant::now());
    }
    if let Some(mut shell) = shell {
        let _ = tokio::time::timeout(GPU_SAMPLE_TIMEOUT, shell.close()).await;
    }
}

async fn open_gpu_shell(
    sampler: &dyn ResourceSampler,
    os_type: &str,
) -> Result<Box<dyn ResourceSampleShell>, String> {
    // ResourceSampler is backed by the registry-owned node connection. This
    // opens only a managed shell channel and never creates a second transport.
    sampler
        .open_shell(shell_init_command(os_type), GPU_CHANNEL_OPEN_TIMEOUT)
        .await
}

fn emit_error(update_tx: &mpsc::UnboundedSender<GpuUpdate>, connection_id: &str, error: &str) {
    let message = error
        .chars()
        .filter(|character| !character.is_control())
        .take(240)
        .collect::<String>();
    emit_snapshot(
        update_tx,
        connection_id,
        GpuSnapshot {
            timestamp_ms: now_ms(),
            status: GpuSnapshotStatus::Error(message),
            devices: Vec::new(),
            processes: Vec::new(),
        },
    );
}

fn emit_snapshot(
    update_tx: &mpsc::UnboundedSender<GpuUpdate>,
    connection_id: &str,
    snapshot: GpuSnapshot,
) {
    let _ = update_tx.send(GpuUpdate {
        connection_id: connection_id.to_string(),
        snapshot,
    });
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    use super::*;
    use crate::ResourceSamplerFuture;

    struct TestSampler {
        close_count: Arc<AtomicUsize>,
        sample_count: Arc<AtomicUsize>,
        output: String,
    }

    impl ResourceSampler for TestSampler {
        fn open_shell<'a>(
            &'a self,
            _init_command: &'a str,
            _timeout: Duration,
        ) -> ResourceSamplerFuture<'a, Result<Box<dyn ResourceSampleShell>, String>> {
            let close_count = self.close_count.clone();
            let sample_count = self.sample_count.clone();
            let output = self.output.clone();
            Box::pin(async move {
                Ok(Box::new(TestShell {
                    close_count,
                    sample_count,
                    output,
                }) as Box<dyn ResourceSampleShell>)
            })
        }
    }

    struct TestShell {
        close_count: Arc<AtomicUsize>,
        sample_count: Arc<AtomicUsize>,
        output: String,
    }

    impl ResourceSampleShell for TestShell {
        fn sample_until<'a>(
            &'a mut self,
            _command: &'a str,
            _end_marker: &'a str,
            _timeout: Duration,
            _max_output_size: usize,
        ) -> ResourceSamplerFuture<'a, Result<String, crate::ResourceSampleError>> {
            Box::pin(async move {
                self.sample_count.fetch_add(1, Ordering::SeqCst);
                if self.output.is_empty() {
                    return Err(crate::ResourceSampleError::Failed("closed".into()));
                }
                Ok(self.output.clone())
            })
        }

        fn close<'a>(&'a mut self) -> ResourceSamplerFuture<'a, Result<(), String>> {
            Box::pin(async move {
                self.close_count.fetch_add(1, Ordering::SeqCst);
                Ok(())
            })
        }
    }

    #[tokio::test(start_paused = true)]
    async fn repeated_read_errors_close_three_channels_and_stop() {
        let closes = Arc::new(AtomicUsize::new(0));
        let (tx, mut rx) = mpsc::unbounded_channel();
        let task = start_gpu_sampling_on_with_interval(
            "gpu".into(),
            Arc::new(TestSampler {
                close_count: closes.clone(),
                sample_count: Default::default(),
                output: String::new(),
            }),
            "Linux".into(),
            10,
            tx,
            Handle::current(),
        );
        let start = tokio::time::Instant::now();
        for second in [0, 10, 30] {
            let update = rx.recv().await.unwrap();
            assert_eq!(
                update.snapshot.status,
                GpuSnapshotStatus::Error("closed".into())
            );
            assert_eq!(start.elapsed(), Duration::from_secs(second));
        }
        assert!(rx.recv().await.is_none());
        assert!(task.is_finished());
        assert_eq!(closes.load(Ordering::SeqCst), 3);
    }

    #[tokio::test]
    async fn stopping_page_task_closes_only_its_shell() {
        let close_count = Arc::new(AtomicUsize::new(0));
        let sample_count = Arc::new(AtomicUsize::new(0));
        let sampler: Arc<dyn ResourceSampler> = Arc::new(TestSampler {
            close_count: close_count.clone(),
            sample_count,
            output: available_gpu_output(),
        });
        let (update_tx, mut update_rx) = mpsc::unbounded_channel();
        let task = start_gpu_sampling_on_with_interval(
            "connection-a".into(),
            sampler,
            "Linux".into(),
            8,
            update_tx,
            Handle::current(),
        );
        assert_eq!(task.interval_secs(), 10);

        let update = tokio::time::timeout(Duration::from_secs(1), update_rx.recv())
            .await
            .expect("GPU sampler should publish promptly")
            .expect("GPU sampler channel should remain open");
        assert_eq!(update.connection_id, "connection-a");

        task.stop();
        tokio::time::timeout(Duration::from_secs(1), async {
            while close_count.load(Ordering::SeqCst) == 0 {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("GPU sampler should close its shell after cancellation");
        assert_eq!(close_count.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn stable_capability_absence_stops_after_one_probe() {
        let cases = [
            (
                "===NVIDIA_STATUS===\nunavailable\n===GPU_NPU_SAMPLE_END===",
                GpuSnapshotStatus::Unavailable,
            ),
            (
                concat!(
                    "===NVIDIA_STATUS===\nunavailable\n",
                    "===AMD_STATUS===\nunavailable\n",
                    "===ASCEND_STATUS===\navailable\n",
                    "===ASCEND_DATA===\nNo devices found\n",
                    "===ASCEND_QUERY_EXIT===\n0\n",
                    "===GPU_NPU_SAMPLE_END==="
                ),
                GpuSnapshotStatus::NoDevices,
            ),
        ];

        for (output, expected_status) in cases {
            let close_count = Arc::new(AtomicUsize::new(0));
            let sample_count = Arc::new(AtomicUsize::new(0));
            let sampler: Arc<dyn ResourceSampler> = Arc::new(TestSampler {
                close_count: close_count.clone(),
                sample_count: sample_count.clone(),
                output: output.into(),
            });
            let (update_tx, mut update_rx) = mpsc::unbounded_channel();
            let task = start_gpu_sampling_on(
                "connection-a".into(),
                sampler,
                "Linux".into(),
                update_tx,
                Handle::current(),
            );

            let update = tokio::time::timeout(Duration::from_secs(1), update_rx.recv())
                .await
                .expect("GPU capability probe should publish promptly")
                .expect("GPU capability probe should publish one snapshot");
            assert_eq!(update.snapshot.status, expected_status);
            tokio::time::timeout(Duration::from_secs(1), async {
                while !task.is_finished() {
                    tokio::task::yield_now().await;
                }
            })
            .await
            .expect("stable capability absence should finish its sampling task");

            assert_eq!(sample_count.load(Ordering::SeqCst), 1);
            assert_eq!(close_count.load(Ordering::SeqCst), 1);
        }
    }

    fn available_gpu_output() -> String {
        concat!(
            "===NVIDIA_STATUS===\navailable\n",
            "===NVIDIA_GPUS===\n",
            "0, GPU-a, 00000000:01:00.0, NVIDIA L40S, 555.42, P0, 10, 2, 512, 46068, 41, 50, 350, N/A\n",
            "===NVIDIA_GPU_QUERY_EXIT===\n0\n",
            "===NVIDIA_PROCESSES===\n",
            "===NVIDIA_GPU_END==="
        )
        .to_string()
    }
}
