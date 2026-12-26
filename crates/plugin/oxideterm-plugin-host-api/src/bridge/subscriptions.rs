// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Turn workspace samples into per-registration payloads without holding a UI entity borrow.
use super::snapshots::native_plugin_event_log_entry_snapshot;
use crate::{
    ai::native_plugin_ai_new_message_events,
    ide::{native_plugin_ide_active_file_path, native_plugin_ide_file_map},
    profiler::{
        native_plugin_profiler_changed_metric_entries, native_plugin_profiler_timestamp_map,
        native_plugin_subscription_allows_node,
    },
    readonly::native_plugin_session_state_map,
    transfers::{native_plugin_transfer_state_map, native_plugin_transfer_values_by_state},
};
use oxideterm_notification_center::EventLogEntry;
use oxideterm_plugin_registry::{
    NATIVE_PLUGIN_AI_MESSAGE_EVENT, NATIVE_PLUGIN_EVENT_LOG_ENTRY_EVENT,
    NATIVE_PLUGIN_FORWARD_SAVED_FORWARDS_CHANGED_EVENT,
    NATIVE_PLUGIN_IDE_ACTIVE_FILE_CHANGED_EVENT, NATIVE_PLUGIN_IDE_FILE_CLOSE_EVENT,
    NATIVE_PLUGIN_IDE_FILE_OPEN_EVENT, NATIVE_PLUGIN_PROFILER_METRICS_EVENT,
    NATIVE_PLUGIN_SESSION_NODE_STATE_CHANGED_EVENT, NATIVE_PLUGIN_SESSION_TREE_CHANGED_EVENT,
    NATIVE_PLUGIN_TRANSFER_COMPLETE_EVENT, NATIVE_PLUGIN_TRANSFER_ERROR_EVENT,
    NATIVE_PLUGIN_TRANSFER_PROGRESS_EVENT, NATIVE_PLUGIN_UI_LAYOUT_CHANGED_EVENT,
    NativePluginRegistry,
};
use oxideterm_sftp::BackgroundTransferState;
use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum PluginSubscriptionSample {
    Layout,
    Sessions,
    SavedForwards,
    Transfers,
    Profiler,
    Ide,
    Ai,
    EventLog,
}

impl PluginSubscriptionSample {
    fn events(self) -> &'static [&'static str] {
        match self {
            Self::Layout => &[NATIVE_PLUGIN_UI_LAYOUT_CHANGED_EVENT],
            Self::Sessions => &[
                NATIVE_PLUGIN_SESSION_TREE_CHANGED_EVENT,
                NATIVE_PLUGIN_SESSION_NODE_STATE_CHANGED_EVENT,
            ],
            Self::SavedForwards => &[NATIVE_PLUGIN_FORWARD_SAVED_FORWARDS_CHANGED_EVENT],
            Self::Transfers => &[
                NATIVE_PLUGIN_TRANSFER_PROGRESS_EVENT,
                NATIVE_PLUGIN_TRANSFER_COMPLETE_EVENT,
                NATIVE_PLUGIN_TRANSFER_ERROR_EVENT,
            ],
            Self::Profiler => &[NATIVE_PLUGIN_PROFILER_METRICS_EVENT],
            Self::Ide => &[
                NATIVE_PLUGIN_IDE_FILE_OPEN_EVENT,
                NATIVE_PLUGIN_IDE_FILE_CLOSE_EVENT,
                NATIVE_PLUGIN_IDE_ACTIVE_FILE_CHANGED_EVENT,
            ],
            Self::Ai => &[NATIVE_PLUGIN_AI_MESSAGE_EVENT],
            Self::EventLog => &[NATIVE_PLUGIN_EVENT_LOG_ENTRY_EVENT],
        }
    }

    pub fn requested(registry: &NativePluginRegistry) -> Vec<Self> {
        [
            Self::Layout,
            Self::Sessions,
            Self::SavedForwards,
            Self::Transfers,
            Self::Profiler,
            Self::Ide,
            Self::Ai,
            Self::EventLog,
        ]
        .into_iter()
        .filter(|kind| {
            kind.events()
                .iter()
                .any(|event| has_subscribers(registry, event))
        })
        .collect()
    }
}

pub fn has_subscribers(registry: &NativePluginRegistry, event: &str) -> bool {
    registry
        .contributions()
        .runtime_event_subscriptions
        .iter()
        .any(|entry| entry.event == event)
}

pub fn event_log_since<'a>(
    entries: impl Iterator<Item = &'a EventLogEntry>,
    last_seen: u64,
) -> Vec<Value> {
    entries
        .filter(|entry| entry.id > last_seen)
        .map(native_plugin_event_log_entry_snapshot)
        .collect()
}

pub struct SampleChange {
    pub kind: PluginSubscriptionSample,
    pub previous: Option<Value>,
    pub next: Value,
    pub progress_due: bool,
}

pub struct Subscriptions<'a, F> {
    registry: &'a NativePluginRegistry,
    send: F,
}

impl<'a, F: FnMut(String, &str, Value)> Subscriptions<'a, F> {
    pub fn new(registry: &'a NativePluginRegistry, send: F) -> Self {
        Self { registry, send }
    }

    pub fn emit_to(&mut self, name: &str, plugin: Option<&str>, payload: Value) {
        self.deliver(name, plugin, None, payload);
    }

    fn emit(&mut self, name: &str, payload: Value) {
        self.deliver(name, None, None, payload);
    }

    fn deliver(
        &mut self,
        name: &str,
        plugin: Option<&str>,
        node: Option<&str>,
        mut payload: Value,
    ) {
        let mut recipients = self
            .registry
            .contributions()
            .runtime_event_subscriptions
            .iter()
            .filter(|subscription| {
                subscription.event == name
                    && plugin.is_none_or(|id| subscription.plugin_id == id)
                    && node.is_none_or(|id| {
                        native_plugin_subscription_allows_node(subscription.filter.as_ref(), id)
                    })
            })
            .peekable();
        while let Some(subscription) = recipients.next() {
            let mut event_payload = if recipients.peek().is_some() {
                payload.clone()
            } else {
                payload.take()
            };
            if let Value::Object(fields) = &mut event_payload {
                fields.insert(
                    "registrationId".into(),
                    Value::String(subscription.registration_id.clone()),
                );
            }
            (self.send)(subscription.plugin_id.clone(), name, event_payload);
        }
    }

    pub fn changes(&mut self, change: SampleChange) {
        use PluginSubscriptionSample::*;
        let SampleChange {
            kind,
            previous,
            next,
            progress_due,
        } = change;
        // Progress is periodic even when the transfer state did not change.
        if kind == Transfers && progress_due {
            for transfer in
                native_plugin_transfer_values_by_state(&next, BackgroundTransferState::Active, None)
            {
                self.emit(NATIVE_PLUGIN_TRANSFER_PROGRESS_EVENT, transfer.clone());
            }
        }
        let Some(previous) = previous else {
            return;
        };
        match kind {
            Layout => self.emit(NATIVE_PLUGIN_UI_LAYOUT_CHANGED_EVENT, next),
            Sessions => self.sessions(previous, next),
            SavedForwards => self.emit(NATIVE_PLUGIN_FORWARD_SAVED_FORWARDS_CHANGED_EVENT, next),
            Transfers => self.transfers(previous, next),
            Profiler => self.metrics(previous, next),
            Ide => self.ide(previous, next),
            Ai => {
                for event in native_plugin_ai_new_message_events(next, &previous) {
                    // AI message events intentionally omit message content; plugins can
                    // explicitly request sanitized history through ctx.ai.getMessages.
                    self.emit(NATIVE_PLUGIN_AI_MESSAGE_EVENT, event);
                }
            }
            EventLog => {}
        }
    }

    fn sessions(&mut self, previous_tree: Value, tree: Value) {
        if !has_subscribers(
            self.registry,
            NATIVE_PLUGIN_SESSION_NODE_STATE_CHANGED_EVENT,
        ) {
            self.emit(NATIVE_PLUGIN_SESSION_TREE_CHANGED_EVENT, tree);
            return;
        }
        let previous_states = native_plugin_session_state_map(&previous_tree);
        let next_states = native_plugin_session_state_map(&tree);
        self.emit(NATIVE_PLUGIN_SESSION_TREE_CHANGED_EVENT, tree);
        let mut node_ids = previous_states
            .keys()
            .chain(next_states.keys())
            .cloned()
            .collect::<Vec<_>>();
        node_ids.sort();
        node_ids.dedup();
        for node_id in node_ids {
            let previous = previous_states.get(&node_id).map(String::as_str);
            let next = next_states
                .get(&node_id)
                .map(String::as_str)
                .unwrap_or("idle");
            if previous != Some(next) {
                self.emit(
                    NATIVE_PLUGIN_SESSION_NODE_STATE_CHANGED_EVENT,
                    json!({
                        "nodeId": node_id,
                        "state": next,
                    }),
                );
            }
        }
    }

    fn transfers(&mut self, previous: Value, transfers: Value) {
        let mut previous_states = None;
        for (name, state) in [
            (
                NATIVE_PLUGIN_TRANSFER_COMPLETE_EVENT,
                BackgroundTransferState::Completed,
            ),
            (
                NATIVE_PLUGIN_TRANSFER_ERROR_EVENT,
                BackgroundTransferState::Error,
            ),
        ] {
            if has_subscribers(self.registry, name) {
                let states = previous_states
                    .get_or_insert_with(|| native_plugin_transfer_state_map(&previous));
                for transfer in
                    native_plugin_transfer_values_by_state(&transfers, state, Some(states))
                {
                    self.emit(name, transfer.clone());
                }
            }
        }
    }

    fn metrics(&mut self, previous_metrics: Value, metrics: Value) {
        let previous_timestamps = native_plugin_profiler_timestamp_map(&previous_metrics);
        let next_timestamps = native_plugin_profiler_timestamp_map(&metrics);
        for entry in native_plugin_profiler_changed_metric_entries(
            &metrics,
            &previous_timestamps,
            &next_timestamps,
        ) {
            let node_id = entry
                .get("nodeId")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            let Some(metric_payload) = entry.get("metrics").cloned() else {
                continue;
            };
            self.deliver(
                NATIVE_PLUGIN_PROFILER_METRICS_EVENT,
                None,
                Some(&node_id),
                metric_payload,
            );
        }
    }

    fn ide(&mut self, previous: Value, next: Value) {
        let previous_files = native_plugin_ide_file_map(&previous);
        let next_files = native_plugin_ide_file_map(&next);
        let previous_active = native_plugin_ide_active_file_path(&previous);
        let next_active = native_plugin_ide_active_file_path(&next);

        for (path, file) in &next_files {
            if !previous_files.contains_key(path) {
                self.emit(NATIVE_PLUGIN_IDE_FILE_OPEN_EVENT, file.clone());
            }
        }
        for path in previous_files.keys() {
            if !next_files.contains_key(path) {
                self.emit(NATIVE_PLUGIN_IDE_FILE_CLOSE_EVENT, json!(path));
            }
        }
        if previous_active != next_active {
            // Tauri's active-file subscription receives the active file snapshot
            // or null after activeTabId changes. Native compares the same path
            // projection from the host-owned IDE surface.
            self.emit(
                NATIVE_PLUGIN_IDE_ACTIVE_FILE_CHANGED_EVENT,
                next.get("activeFile").cloned().unwrap_or(Value::Null),
            );
        }
    }
}
