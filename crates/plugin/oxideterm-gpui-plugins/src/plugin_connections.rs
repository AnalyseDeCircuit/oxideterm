// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::{plugin_host, plugin_runtime};
use crate::plugin_entity::PluginWorkspaceEntity;
use oxideterm_connections::PluginConnectionProfile;
use oxideterm_connections::{ConnectionStore, SecretString};
use oxideterm_gpui_terminal::SharedTerminalSession;
use oxideterm_ssh::{ConnectionConsumerLease, NodeId};
use oxideterm_workspace::TabId;
use std::collections::BTreeMap;
use std::{collections::HashMap, sync::Arc};
mod form;
mod runtime;
pub use runtime::{ConnectionLaunch, PendingOpen};
#[cfg(test)]
mod tests;

pub const PLUGIN_CONNECTION_ALLOWED_STATUSES: &[&str] = &[
    "connecting",
    "authenticating",
    "connected",
    "reconnecting",
    "degraded",
    "disconnected",
    "failed",
    "unavailable",
];

pub fn canonical_plugin_connection_status(status: &str) -> Option<&'static str> {
    PLUGIN_CONNECTION_ALLOWED_STATUSES
        .iter()
        .copied()
        .find(|allowed| *allowed == status)
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PluginConnectionStateUpdate {
    pub status: Option<&'static str>,
    pub summary: Option<Option<String>>,
    pub error: Option<Option<String>>,
    pub busy: Option<bool>,
    pub has_unsaved_changes: Option<bool>,
    pub parent_node_id: Option<Option<NodeId>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ParentNodeChange {
    Unchanged,
    Changed(Option<NodeId>),
}

fn sanitize_optional_display_text(value: &serde_json::Value) -> Option<Option<String>> {
    if value.is_null() {
        return Some(None);
    }
    let text = value.as_str()?;
    let cleaned: String = text
        .chars()
        .map(|ch| if ch.is_control() { ' ' } else { ch })
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        Some(None)
    } else {
        Some(Some(trimmed.chars().take(200).collect()))
    }
}

impl PluginConnectionStateUpdate {
    pub fn from_json(args: &serde_json::Value) -> Option<(String, Self)> {
        let object = args.as_object()?;
        let instance_id = object
            .get("instanceId")
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|id| !id.is_empty())?
            .to_string();
        let mut update = Self::default();
        if let Some(status_value) = object.get("status") {
            let status = status_value
                .as_str()
                .and_then(canonical_plugin_connection_status)?;
            update.status = Some(status);
        }
        if let Some(summary_value) = object.get("summary") {
            update.summary = Some(sanitize_optional_display_text(summary_value)?);
        }
        if let Some(error_value) = object.get("error") {
            update.error = Some(sanitize_optional_display_text(error_value)?);
        }
        if let Some(busy_value) = object.get("busy") {
            update.busy = Some(busy_value.as_bool()?);
        }
        if let Some(unsaved_value) = object.get("hasUnsavedChanges") {
            update.has_unsaved_changes = Some(unsaved_value.as_bool()?);
        }
        if let Some(parent_value) = object.get("parentNodeId") {
            if parent_value.is_null() {
                update.parent_node_id = Some(None);
            } else {
                let raw = parent_value.as_str()?.trim();
                update.parent_node_id = if raw.is_empty() {
                    Some(None)
                } else {
                    Some(Some(NodeId::new(raw.to_string())))
                };
            }
        }
        Some((instance_id, update))
    }
}

#[derive(Default)]
pub struct PluginConnections {
    pub form: Option<PluginConnectionForm>,
    pub sessions: HashMap<String, PluginConnectionSession>,
}

#[derive(Clone)]
pub struct PluginConnectionForm {
    pub batch: Option<Arc<PluginBatch>>,
    pub failed_target: Option<String>,
    pub profile: PluginConnectionProfile,
    pub definition: Option<plugin_host::NativePluginConnectionDef>,
    pub error: bool,
}

pub struct PluginBatch {
    pub originals: Vec<PluginConnectionProfile>,
    pub mixed: std::collections::BTreeSet<String>,
}

pub struct PluginConnectionSession {
    pub plugin_id: String,
    pub profile_id: String,
    pub title: String,
    pub definition: Option<plugin_host::NativePluginConnectionDef>,
    pub schema: Option<plugin_host::NativePluginDeclarativeUiSchema>,
    pub(super) localized_schema: std::cell::RefCell<
        Option<(
            oxideterm_i18n::Locale,
            Arc<plugin_host::NativePluginDeclarativeUiSchema>,
        )>,
    >,
    pub started: bool,
    pub cancel: tokio_util::sync::CancellationToken,
    pub status: &'static str,
    pub summary: Option<String>,
    pub error_message: Option<String>,
    pub busy: bool,
    pub has_unsaved_changes: bool,
    pub parent_node_id: Option<NodeId>,
    pub ssh_lease: Option<ConnectionConsumerLease>,
    pub terminal: Option<SharedTerminalSession>,
    pub tab: Option<TabId>,
}

impl PluginConnectionSession {
    pub fn is_live(&self) -> bool {
        matches!(
            self.status,
            "connecting" | "authenticating" | "connected" | "reconnecting" | "degraded"
        )
    }

    pub fn is_connecting_like(&self) -> bool {
        matches!(
            self.status,
            "connecting" | "authenticating" | "reconnecting"
        )
    }

    pub fn supports_reconnect(&self) -> bool {
        self.definition
            .as_ref()
            .is_none_or(|def| def.supports_reconnect)
    }

    pub fn keep_alive_in_sidebar(&self) -> bool {
        self.definition
            .as_ref()
            .is_none_or(|def| def.keep_alive_in_sidebar)
    }

    pub fn badge(&self) -> Option<&str> {
        self.definition
            .as_ref()
            .and_then(|def| def.badge.as_deref())
            .map(str::trim)
            .filter(|badge| !badge.is_empty())
    }

    pub fn icon_name(&self) -> &str {
        self.definition
            .as_ref()
            .map_or("puzzle", |def| def.icon.as_str())
    }

    pub(super) fn set_schema(&mut self, schema: plugin_host::NativePluginDeclarativeUiSchema) {
        self.schema = Some(schema);
        self.localized_schema.borrow_mut().take();
    }

    pub(super) fn clear_schema(&mut self) {
        self.schema = None;
        self.localized_schema.borrow_mut().take();
    }

    /// Returns a cached localized schema for `locale` so steady-state GPUI
    /// render frames share one `Arc` instead of cloning and re-localizing.
    pub fn localized_schema(
        &self,
        locale: oxideterm_i18n::Locale,
    ) -> Option<Arc<plugin_host::NativePluginDeclarativeUiSchema>> {
        if let Some((cached_locale, cached)) = self.localized_schema.borrow().as_ref()
            && *cached_locale == locale
        {
            return Some(Arc::clone(cached));
        }
        let mut localized = self.schema.clone()?;
        crate::plugin_ui::localize_native_plugin_schema(&mut localized, locale);
        let cached = Arc::new(localized);
        *self.localized_schema.borrow_mut() = Some((locale, Arc::clone(&cached)));
        Some(cached)
    }
}

impl PluginConnections {
    pub fn session(&self, instance: &str) -> Option<&PluginConnectionSession> {
        self.sessions.get(instance)
    }

    pub fn mark_started(&mut self, instance: &str) -> bool {
        let Some(session) = self.sessions.get_mut(instance) else {
            return false;
        };
        if session.started || session.cancel.is_cancelled() {
            return false;
        }
        session.started = true;
        true
    }

    pub fn profile_for_instance(&self, instance: &str) -> Option<&str> {
        self.sessions
            .get(instance)
            .map(|session| session.profile_id.as_str())
    }

    pub fn instance_for_page(&self, tab: TabId) -> Option<&str> {
        self.sessions
            .iter()
            .find(|(_, session)| session.tab == Some(tab) && session.terminal.is_none())
            .map(|(instance, _)| instance.as_str())
    }

    pub fn instance_for_terminal(&self, terminal: &SharedTerminalSession) -> Option<&str> {
        // Terminal tab IDs change during split/merge; the owned session remains stable.
        self.sessions
            .iter()
            .find(|(_, session)| {
                session
                    .terminal
                    .as_ref()
                    .is_some_and(|owned| Arc::ptr_eq(owned, terminal))
            })
            .map(|(instance, _)| instance.as_str())
    }

    pub fn has_unsaved_or_busy_sessions(&self) -> bool {
        self.sessions
            .values()
            .any(|session| session.is_live() && (session.busy || session.has_unsaved_changes))
    }

    pub fn update_state(
        &mut self,
        plugin_id: &str,
        instance_id: &str,
        update: PluginConnectionStateUpdate,
    ) -> Option<ParentNodeChange> {
        let session = self.sessions.get_mut(instance_id)?;
        if session.plugin_id != plugin_id {
            return None;
        }
        if let Some(status) = update.status {
            session.status = status;
            if status == "connected" && update.error.is_none() {
                session.error_message = None;
            }
            if !session.is_live() {
                session.busy = false;
                session.has_unsaved_changes = false;
                session.ssh_lease = None;
            }
        }
        if let Some(summary) = update.summary {
            session.summary = summary;
        }
        if let Some(error) = update.error {
            session.error_message = error;
        }
        if let Some(busy) = update.busy {
            session.busy = session.is_live() && busy;
        }
        if let Some(has_unsaved_changes) = update.has_unsaved_changes {
            session.has_unsaved_changes = session.is_live() && has_unsaved_changes;
        }
        let mut parent_change = ParentNodeChange::Unchanged;
        if let Some(next_parent) = update.parent_node_id
            && session.parent_node_id != next_parent
        {
            session.parent_node_id = next_parent.clone();
            session.ssh_lease = None;
            parent_change = ParentNodeChange::Changed(next_parent);
        }
        Some(parent_change)
    }

    pub fn set_ssh_lease(&mut self, instance: &str, lease: Option<ConnectionConsumerLease>) {
        if let Some(session) = self.sessions.get_mut(instance) {
            session.ssh_lease = lease;
        }
    }

    pub fn detach_tab(&mut self, instance: &str) -> bool {
        let Some(session) = self.sessions.get_mut(instance) else {
            return false;
        };
        session.tab.take().is_some()
    }

    pub fn attach_tab(&mut self, instance: &str, tab: TabId) -> bool {
        let Some(session) = self.sessions.get_mut(instance) else {
            return false;
        };
        session.tab = Some(tab);
        true
    }

    pub fn on_ssh_node_disconnected(&mut self, node_id: &NodeId) -> Vec<String> {
        let mut affected = Vec::new();
        for (instance, session) in &mut self.sessions {
            if session.parent_node_id.as_ref() != Some(node_id) {
                continue;
            }
            session.ssh_lease = None;
            if session.is_live() {
                session.cancel.cancel();
                session.status = "disconnected";
                session.busy = false;
                session.has_unsaved_changes = false;
                if let Some(terminal) = session.terminal.take() {
                    terminal.lock().shutdown();
                }
                affected.push(instance.clone());
            }
        }
        affected
    }

    pub fn stop_plugin(&mut self, plugin_id: &str) {
        for session in self
            .sessions
            .values_mut()
            .filter(|session| session.plugin_id == plugin_id)
        {
            session.cancel.cancel();
            session.status = "unavailable";
            session.busy = false;
            session.has_unsaved_changes = false;
            session.ssh_lease = None;
            session.clear_schema();
            if let Some(terminal) = &session.terminal {
                terminal.lock().shutdown();
            }
        }
    }
}

impl Drop for PluginConnectionSession {
    fn drop(&mut self) {
        self.cancel.cancel();
        self.ssh_lease = None;
        if let Some(terminal) = self.terminal.take() {
            terminal.lock().shutdown();
        }
    }
}

impl PluginConnections {
    pub fn apply_message(
        &mut self,
        plugin: &str,
        message: &plugin_runtime::PluginOutboundMessage,
    ) -> Option<Result<(), String>> {
        let plugin_runtime::PluginOutboundMessage::RegisterContribution { registration } = message
        else {
            return None;
        };
        let instance = registration.metadata.get("connectionId")?.as_str();
        Some((|| {
            let instance = instance.ok_or("Invalid connection identity")?;
            if registration.plugin_id != plugin
                || registration.kind != plugin_runtime::PluginRegistrationKind::Tab
            {
                return Err("Invalid connection view owner".into());
            }
            // Late pushes cannot recreate a consumer after closure.
            let Some(session) = self.sessions.get_mut(instance) else {
                return Ok(());
            };
            if session.plugin_id != plugin {
                return Err("Invalid connection view owner".into());
            }
            if !session.is_live() || session.terminal.is_some() {
                return Ok(());
            }
            let schema = serde::Deserialize::deserialize(&registration.metadata["schema"])
                .map_err(|_| "Invalid connection view")?;
            plugin_host::validate_native_plugin_declarative_ui_schema(&schema)?;
            session.set_schema(schema);
            Ok(())
        })())
    }
}
