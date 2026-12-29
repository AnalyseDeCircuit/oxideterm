// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::{plugin_host, plugin_runtime};
use crate::plugin_entity::PluginWorkspaceEntity;
use oxideterm_connections::PluginConnectionProfile;
use oxideterm_connections::{ConnectionStore, SecretString};
use oxideterm_gpui_terminal::SharedTerminalSession;
use oxideterm_workspace::TabId;
use std::collections::BTreeMap;
use std::{collections::HashMap, sync::Arc};
mod form;
mod runtime;
pub use runtime::{ConnectionLaunch, PendingOpen};
#[cfg(test)]
mod tests;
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
    pub terminal: Option<SharedTerminalSession>,
    pub tab: TabId,
}

impl PluginConnectionSession {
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
    pub fn profile_for_instance(&self, instance: &str) -> Option<&str> {
        self.sessions
            .get(instance)
            .map(|session| session.profile_id.as_str())
    }

    pub fn instance_for_page(&self, tab: TabId) -> Option<&str> {
        self.sessions
            .iter()
            .find(|(_, session)| session.tab == tab && session.terminal.is_none())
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

    pub fn stop_plugin(&mut self, plugin_id: &str) {
        for session in self
            .sessions
            .values_mut()
            .filter(|session| session.plugin_id == plugin_id)
        {
            session.cancel.cancel();
            session.status = "unavailable";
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
            if !matches!(session.status, "connecting" | "connected") || session.terminal.is_some() {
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
