// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::{PluginSubscriptionSample, PluginWorkspaceEntity};
use gpui::Context;
use oxideterm_plugin_host_api::bridge::subscriptions::{SampleChange, has_subscribers};
use oxideterm_plugin_host_api::transfers::native_plugin_has_active_transfer;
use serde_json::Value;
use std::time::Duration;

// Runtime subscription sampling is independent from Plugin Manager visibility.
const NATIVE_PLUGIN_TRANSFER_PROGRESS_INTERVAL: Duration = Duration::from_millis(500);
const NATIVE_PLUGIN_PROFILER_METRICS_INTERVAL: Duration = Duration::from_secs(1);

impl PluginWorkspaceEntity {
    fn schedule_sample(
        &mut self,
        kind: PluginSubscriptionSample,
        delay: Duration,
        cx: &mut Context<Self>,
    ) {
        // Re-read live state at the deadline instead of retaining a potentially stale payload.
        self.sample_timers.entry(kind).or_insert_with(|| {
            let timer = cx.background_executor().timer(delay);
            cx.spawn(async move |entity, cx| {
                timer.await;
                let _ = entity.update(cx, |entity, _| {
                    entity.sample_timers.remove(&kind);
                    entity.request_subscription_samples(&[kind]);
                });
            })
        });
    }

    pub fn record_sample(
        &mut self,
        kind: PluginSubscriptionSample,
        next: Value,
        cx: &mut Context<Self>,
    ) -> Option<SampleChange> {
        let now = cx.background_executor().now();
        if kind == PluginSubscriptionSample::Profiler {
            // A throttled sample must not replace the last delivered baseline.
            if self.subscription_snapshots.get(&kind)? == &next {
                return None;
            }
            if !self.runtime_profiler_metrics_due(NATIVE_PLUGIN_PROFILER_METRICS_INTERVAL, now) {
                let deadline =
                    self.runtime_profiler_last_emitted? + NATIVE_PLUGIN_PROFILER_METRICS_INTERVAL;
                self.schedule_sample(kind, deadline.saturating_duration_since(now), cx);
                return None;
            }
            self.sample_timers.remove(&kind);
        }
        let (previous, next) = self.update_subscription_snapshot(kind, next);
        let mut progress_due = false;
        if kind == PluginSubscriptionSample::Transfers
            && has_subscribers(
                self.registry(),
                oxideterm_plugin_registry::NATIVE_PLUGIN_TRANSFER_PROGRESS_EVENT,
            )
        {
            // The transfer manager notifies state changes, not byte progress.
            if native_plugin_has_active_transfer(&next) {
                progress_due =
                    self.transfer_progress_due(NATIVE_PLUGIN_TRANSFER_PROGRESS_INTERVAL, now);
                if progress_due {
                    self.sample_timers.remove(&kind);
                }
                let deadline =
                    self.transfer_progress_last_emitted? + NATIVE_PLUGIN_TRANSFER_PROGRESS_INTERVAL;
                self.schedule_sample(kind, deadline.saturating_duration_since(now), cx);
            } else {
                self.sample_timers.remove(&kind);
            }
        }
        if previous.is_none() && !progress_due {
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
