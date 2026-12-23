// Copyright (C) 2026 jaime.su
// SPDX-License-Identifier: GPL-3.0-only

//! Engine-agnostic container inventory shapes shared by the desktop sampler and
//! the GPUI panel. These types stay outside the tokio-backed sampler so a wasm
//! build can render and deserialize the same contract without compiling tasks.

use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::container::{Container, ContainerInstance, ContainerStatus};

/// Debounce cadence offered by the panel. The first value is also the minimum.
pub const CONTAINER_SAMPLING_INTERVALS: [u64; 4] = [5, 15, 30, 60];
pub const DEFAULT_CONTAINER_SAMPLING_INTERVAL_SECS: u64 = 15;

/// Latest inventory of one engine.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContainerEngineSnapshot {
    pub instance: ContainerInstance,
    pub status: ContainerStatus,
    #[serde(default)]
    pub containers: Vec<Container>,
}

/// Latest inventory across every reachable engine on one connection.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContainerSamplingSnapshot {
    /// Local panel diagnostic, never part of the plugin or AI inventory.
    #[serde(skip)]
    pub docker_issue: Option<super::DockerIssue>,
    pub sampled_at_ms: u64,
    pub status: ContainerStatus,
    #[serde(default)]
    pub engines: Vec<ContainerEngineSnapshot>,
    /// Discovery-level failure, e.g. when the Git Bash bridge or the profiler
    /// shell itself is unavailable. Engine detail lives in `engines[].status`.
    #[serde(default)]
    pub error: Option<String>,
}

impl ContainerSamplingSnapshot {
    /// Remote diagnostics are untrusted, including messages nested in individual engines.
    pub fn into_redacted_json(mut self) -> serde_json::Value {
        fn redact_status(status: &mut ContainerStatus) {
            match status {
                ContainerStatus::Unavailable { detail: Some(text) }
                | ContainerStatus::Error { message: text } => *text = "<redacted>".into(),
                _ => {}
            }
        }

        redact_status(&mut self.status);
        for engine in &mut self.engines {
            redact_status(&mut engine.status);
        }
        self.error = self.error.map(|_| "<redacted>".into());
        serde_json::to_value(self).unwrap_or_default()
    }

    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn unavailable(sampled_at_ms: u64, status: ContainerStatus) -> Self {
        Self {
            docker_issue: None,
            sampled_at_ms,
            status: status.clone(),
            engines: Vec::new(),
            error: match status {
                ContainerStatus::Unavailable { detail } => detail,
                ContainerStatus::Error { message } => Some(message),
                ContainerStatus::Unknown | ContainerStatus::Available => None,
            },
        }
    }
}

/// Snap to the nearest offered cadence so a persisted or hand-edited value can
/// never leave the sampler on an interval the panel cannot represent.
pub fn clamp_interval_secs(interval_secs: u64) -> u64 {
    CONTAINER_SAMPLING_INTERVALS
        .iter()
        .copied()
        .min_by_key(|value| value.abs_diff(interval_secs))
        .unwrap_or(DEFAULT_CONTAINER_SAMPLING_INTERVAL_SECS)
}

pub fn clamp_interval(interval_secs: u64) -> Duration {
    Duration::from_secs(clamp_interval_secs(interval_secs))
}
