// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Retry limits outlive the visible page, but a sampler's right to publish does not.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, Weak},
    time::Duration,
};
use tokio::{sync::Notify, time::Instant};

use crate::{
    container::ContainerEngine,
    profiler::{ProfilerRegistry, RESOURCE_MAX_CONSECUTIVE_FAILURES, lock, retry_delay},
};

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum SamplingTarget {
    Monitor,
    Processes,
    Gpu,
    Containers,
    MonitorGpu,
    MonitorDocker,
    Engine(ContainerEngine),
}

impl SamplingTarget {
    fn primary(self) -> Self {
        match self {
            Self::MonitorGpu | Self::MonitorDocker => Self::Monitor,
            Self::Engine(_) => Self::Containers,
            _ => self,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SamplingStatus {
    pub failures: u32,
    pub retry_after: Duration,
    pub stopped: bool,
    pub in_flight: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    Success,
    Temporary,
    Unavailable,
}

impl Outcome {
    pub(crate) fn error(message: &str) -> Self {
        let message = message.to_ascii_lowercase();
        if [
            "permission denied",
            "access denied",
            "access is denied",
            "not permitted",
            "not authorized",
            "unauthorized",
            "cli not found",
            "command not found",
        ]
        .iter()
        .any(|needle| message.contains(needle))
        {
            Self::Unavailable
        } else {
            Self::Temporary
        }
    }
}

#[derive(Debug, Default)]
struct Read {
    failures: u32,
    retry_at: Option<Instant>,
    stopped: bool,
    pending: bool,
    started: Option<(Instant, Duration)>,
    owner: Weak<Notify>,
    monitor_demand: Weak<MonitorDemand>,
}

/// A visible terminal may request faster basic readings from the sidebar worker.
/// Its last reader returning the lease restores the page's original interval.
#[derive(Debug)]
pub struct MonitorDemand {
    wake: Weak<Notify>,
    interval: Duration,
}

impl Drop for MonitorDemand {
    fn drop(&mut self) {
        if let Some(wake) = self.wake.upgrade() {
            wake.notify_one();
        }
    }
}

impl Read {
    fn owned_by(&self, wake: &Arc<Notify>) -> bool {
        self.owner.ptr_eq(&Arc::downgrade(wake))
    }

    fn status(&self) -> SamplingStatus {
        SamplingStatus {
            failures: self.failures,
            retry_after: self.retry_at.map_or(Duration::ZERO, |at| {
                at.saturating_duration_since(Instant::now())
            }),
            stopped: self.stopped,
            in_flight: self.started.is_some() || self.pending,
        }
    }

    fn eligible(&self) -> bool {
        (!self.stopped || self.pending)
            && self.started.is_none()
            && self.retry_at.is_none_or(|at| at <= Instant::now())
    }

    fn finish(&mut self, outcome: Outcome, anchor: Instant, interval: Duration) {
        self.started = None;
        self.pending = false;
        self.retry_at = None;
        if outcome == Outcome::Success {
            self.failures = 0;
            self.stopped = false;
        } else {
            // A failed explicit reprobe never buys another automatic attempt.
            self.failures = (self.failures + 1).min(RESOURCE_MAX_CONSECUTIVE_FAILURES);
            self.stopped |= outcome == Outcome::Unavailable
                || self.failures >= RESOURCE_MAX_CONSECUTIVE_FAILURES;
            if !self.stopped {
                self.retry_at = Some(anchor + retry_delay(interval, self.failures));
            }
        }
    }
}

type Reads = Arc<Mutex<HashMap<SamplingTarget, Read>>>;

#[derive(Clone, Debug, Default)]
pub struct SamplingSessions(Arc<Mutex<HashMap<String, Reads>>>);

impl SamplingSessions {
    pub fn profiler_registry(&self) -> ProfilerRegistry {
        ProfilerRegistry::with_sessions(self.clone())
    }

    pub fn forget(&self, id: &str) {
        if let Some(reads) = lock(&self.0).remove(id) {
            lock(&reads).clear();
        }
    }

    pub(crate) fn attach(
        &self,
        id: &str,
        target: SamplingTarget,
        wake: &Arc<Notify>,
    ) -> SamplingWorker {
        let reads = lock(&self.0).entry(id.to_owned()).or_default().clone();
        {
            let mut state = lock(&reads);
            let read = state.entry(target).or_default();
            read.owner = Arc::downgrade(wake);
            read.monitor_demand = Weak::new();
            read.started = None;
            // A stopped GPU task exits. Its replacement consumes the one requested probe.
            read.pending &= target == SamplingTarget::Gpu && read.stopped;
        }
        SamplingWorker {
            reads,
            target,
            wake: wake.clone(),
        }
    }

    pub(crate) fn detach(&self, id: &str, wake: &Arc<Notify>) {
        let reads = lock(&self.0).get(id).cloned();
        if let Some(reads) = reads {
            let mut state = lock(&reads);
            if let Some((&primary, read)) = state.iter_mut().find(|(_, read)| read.owned_by(wake)) {
                read.owner = Weak::new();
                read.started = None;
                for (target, item) in state.iter_mut() {
                    if target.primary() == primary {
                        item.pending = false;
                    }
                }
            }
        }
    }
}

impl ProfilerRegistry {
    pub fn stopped_container_engines(&self, id: &str) -> Vec<ContainerEngine> {
        let Some(reads) = lock(&self.sampling.0).get(id).cloned() else {
            return Vec::new();
        };
        lock(&reads)
            .iter()
            .filter_map(|(target, read)| match target {
                SamplingTarget::Engine(engine) if read.stopped => Some(*engine),
                _ => None,
            })
            .collect()
    }
    pub fn sampling_status(&self, id: &str, target: SamplingTarget) -> SamplingStatus {
        let Some(reads) = lock(&self.sampling.0).get(id).cloned() else {
            return SamplingStatus::default();
        };
        let reads = lock(&reads);
        let mut status = reads.get(&target).map(Read::status).unwrap_or_default();
        if target == SamplingTarget::Containers && !status.stopped {
            // Even with a healthy channel, the page can be waiting on every remaining engine.
            let wait = engine_wait(&reads);
            if wait != Duration::MAX {
                status.retry_after = status.retry_after.max(wait);
            }
        }
        status
    }

    pub fn forget_sampling_session(&self, id: &str) {
        self.sampling.forget(id);
    }

    pub fn share_monitor_interval(
        &self,
        id: &str,
        seconds: u64,
        demand: &mut Option<Arc<MonitorDemand>>,
    ) {
        let Some(reads) = lock(&self.sampling.0).get(id).cloned() else {
            return;
        };
        let mut reads = lock(&reads);
        let Some(read) = reads.get_mut(&SamplingTarget::Monitor) else {
            return;
        };
        let interval = crate::profiler::clamp_monitor_interval(seconds);
        if demand
            .as_ref()
            .is_some_and(|current| current.interval == interval && current.wake.ptr_eq(&read.owner))
        {
            return;
        }
        let Some(wake) = read.owner.upgrade() else {
            return;
        };
        let request = Arc::new(MonitorDemand {
            wake: read.owner.clone(),
            interval,
        });
        read.monitor_demand = Arc::downgrade(&request);
        *demand = Some(request);
        wake.notify_one();
    }

    pub fn owns_monitor(&self, id: &str) -> bool {
        let Some(wake) = self.monitor_wake(id) else {
            return false;
        };
        let reads = lock(&self.sampling.0).get(id).cloned();
        reads.is_some_and(|reads| {
            lock(&reads)
                .get(&SamplingTarget::Monitor)
                .is_some_and(|read| read.owned_by(&wake))
        })
    }

    pub fn interrupt_monitor(&self, id: &str) {
        self.interrupt(id, true);
    }

    pub fn interrupt_sampling(&self, id: &str) {
        self.interrupt(id, false);
    }

    fn interrupt(&self, id: &str, monitor_only: bool) {
        let monitor = self.monitor_wake(id);
        let reads = lock(&self.sampling.0).get(id).cloned();
        if let Some(reads) = reads {
            let mut reads = lock(&reads);
            // The page may still be retiring its old transport after the terminal
            // has attached a replacement to this connection's retry session.
            let owns_monitor = monitor.is_some_and(|wake| {
                reads
                    .get(&SamplingTarget::Monitor)
                    .is_some_and(|read| read.owned_by(&wake))
            });
            for (target, read) in reads.iter_mut() {
                let monitor = target.primary() == SamplingTarget::Monitor;
                if (monitor && !owns_monitor) || (!monitor && monitor_only) {
                    continue;
                }
                if let Some((started, interval)) = read.started {
                    let anchor = if *target == SamplingTarget::Containers {
                        Instant::now()
                    } else {
                        started
                    };
                    let factor = if self.background_throttled() { 3 } else { 1 };
                    read.finish(Outcome::Temporary, anchor, interval * factor);
                    read.owner = Weak::new();
                }
                read.pending = false;
            }
        }
    }

    pub fn request_refresh(&self, id: &str) -> bool {
        // A terminal can monitor a connection while the sidebar shows processes.
        self.refresh_target(id)
            .is_some_and(|target| self.request_sample(id, &[target], false))
    }

    pub fn request_container_refresh(&self, id: &str) -> bool {
        self.request_sample(id, &[SamplingTarget::Containers], false)
    }

    pub fn request_gpu_refresh(&self, id: &str) -> bool {
        self.request_sample(id, &[SamplingTarget::Gpu], false)
    }

    pub fn request_reprobe(&self, id: &str, target: SamplingTarget) -> bool {
        self.request_reprobes(id, &[target])
    }

    /// Reserve all selected sections before waking their shared command.
    pub fn request_reprobes(&self, id: &str, targets: &[SamplingTarget]) -> bool {
        self.request_sample(id, targets, true)
    }

    fn request_sample(&self, id: &str, targets: &[SamplingTarget], reprobe: bool) -> bool {
        let Some(reads) = lock(&self.sampling.0).get(id).cloned() else {
            return false;
        };
        let mut state = lock(&reads);
        let Some(primary) = targets.first().map(|target| target.primary()) else {
            return false;
        };
        let Some(read) = state.get(&primary) else {
            return false;
        };
        let Some(wake) = read.owner.upgrade() else {
            return false;
        };
        if read.started.is_some()
            || read.pending
            || !read.status().retry_after.is_zero()
            || (read.stopped && !targets.contains(&primary))
            || (!reprobe && primary == SamplingTarget::Containers && !engine_wait(&state).is_zero())
        {
            return false;
        }
        let mut accepted = false;
        for target in targets {
            if target.primary() == primary
                && let Some(item) = state.get_mut(target)
                && item.stopped == reprobe
                && !item.pending
            {
                item.pending = true;
                accepted = true;
            }
        }
        if !accepted {
            return false;
        }
        if primary == SamplingTarget::Containers && state[&primary].stopped {
            for (key, item) in state.iter_mut() {
                if matches!(key, SamplingTarget::Engine(_)) && item.stopped {
                    item.pending = true;
                }
            }
        }
        let owner = state.get_mut(&primary).unwrap();
        owner.pending = true;
        if primary == SamplingTarget::Gpu && reprobe {
            // The page replaces a completed GPU task. Only its successor
            // may consume the explicit probe, even if the old task is still retiring.
            owner.owner = Weak::new();
        } else {
            wake.notify_one();
        }
        true
    }
}

fn engine_wait(reads: &HashMap<SamplingTarget, Read>) -> Duration {
    ContainerEngine::ALL
        .into_iter()
        .map(|engine| {
            let Some(read) = reads.get(&SamplingTarget::Engine(engine)) else {
                return Duration::ZERO;
            };
            if read.stopped && !read.pending {
                Duration::MAX
            } else {
                read.status().retry_after
            }
        })
        .min()
        .unwrap_or_default()
}

/// The wake handle doubles as a generation token. A replaced worker cannot
/// consume the replacement's refresh or change its retry deadline.
pub(crate) struct SamplingWorker {
    reads: Reads,
    target: SamplingTarget,
    pub(crate) wake: Arc<Notify>,
}

impl SamplingWorker {
    pub(crate) fn system_interval(&self, normal: Duration) -> Duration {
        lock(&self.reads)
            .get(&self.target)
            .and_then(|read| read.monitor_demand.upgrade())
            .map_or(normal, |demand| normal.min(demand.interval))
    }

    fn owns(&self, read: &Read) -> bool {
        read.owned_by(&self.wake)
    }

    pub(crate) fn wait(&self, normal: Duration) -> Duration {
        let reads = lock(&self.reads);
        let Some(read) = reads.get(&self.target).filter(|r| self.owns(r)) else {
            return Duration::MAX;
        };
        if read.pending {
            Duration::ZERO
        } else if read.stopped {
            Duration::MAX
        } else if let Some(deadline) = read.retry_at {
            deadline.saturating_duration_since(Instant::now())
        } else {
            normal
        }
    }

    pub(crate) fn begin(&self, interval: Duration) -> Option<bool> {
        let mut reads = lock(&self.reads);
        let read = reads.get_mut(&self.target)?;
        if !self.owns(read) || !read.eligible() {
            return None;
        }
        read.started = Some((Instant::now(), interval));
        Some(std::mem::take(&mut read.pending))
    }

    pub(crate) fn eligible(&self, target: SamplingTarget) -> bool {
        lock(&self.reads).get(&target).is_none_or(Read::eligible)
    }

    pub(crate) fn engine_wait(&self) -> Duration {
        engine_wait(&lock(&self.reads))
    }

    pub(crate) fn failed(&self, target: SamplingTarget) -> bool {
        lock(&self.reads)
            .get(&target)
            .is_some_and(|read| read.failures > 0)
    }

    pub(crate) fn child_result(
        &self,
        target: SamplingTarget,
        outcome: Outcome,
        interval: Duration,
    ) {
        let mut reads = lock(&self.reads);
        if let Some((started, _)) = reads
            .get(&self.target)
            .filter(|r| self.owns(r))
            .and_then(|r| r.started)
        {
            let anchor = if self.target == SamplingTarget::Containers {
                Instant::now()
            } else {
                started
            };
            reads
                .entry(target)
                .or_default()
                .finish(outcome, anchor, interval);
        }
    }

    pub(crate) fn finish(&self, outcome: Outcome, interval: Duration) -> Option<bool> {
        let mut reads = lock(&self.reads);
        let read = reads.get_mut(&self.target).filter(|r| self.owns(r))?;
        let (started, _) = read.started?;
        let anchor = if self.target == SamplingTarget::Containers {
            Instant::now()
        } else {
            started
        };
        read.finish(outcome, anchor, interval);
        let stopped = read.stopped;
        for (target, item) in reads.iter_mut() {
            if target.primary() == self.target {
                item.pending = false;
            }
        }
        Some(stopped)
    }
}
