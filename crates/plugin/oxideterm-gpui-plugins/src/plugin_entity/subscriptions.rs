// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::{PluginSubscriptionSample, PluginWorkspaceEntity};
use oxideterm_plugin_host_api::bridge::subscriptions::{SampleChange, has_subscribers};
use serde_json::Value;
use std::time::Duration;

// Runtime subscription sampling is independent from Plugin Manager visibility.
const NATIVE_PLUGIN_TRANSFER_PROGRESS_INTERVAL: Duration = Duration::from_millis(500);
const NATIVE_PLUGIN_PROFILER_METRICS_INTERVAL: Duration = Duration::from_secs(1);

impl PluginWorkspaceEntity {
    pub fn record_sample(
        &mut self,
        kind: PluginSubscriptionSample,
        next: Value,
    ) -> Option<SampleChange> {
        let (previous, next) = self.update_subscription_snapshot(kind, next);
        let progress_due = kind == PluginSubscriptionSample::Transfers
            && has_subscribers(
                self.registry(),
                oxideterm_plugin_registry::NATIVE_PLUGIN_TRANSFER_PROGRESS_EVENT,
            )
            && self.transfer_progress_due(NATIVE_PLUGIN_TRANSFER_PROGRESS_INTERVAL);
        if previous.is_none() && !progress_due {
            return None;
        }
        if kind == PluginSubscriptionSample::Profiler
            && !self.runtime_profiler_metrics_due(NATIVE_PLUGIN_PROFILER_METRICS_INTERVAL)
        {
            return None;
        }
        Some(SampleChange {
            kind,
            previous,
            next,
            progress_due,
        })
    }
}
