// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::{collections::HashMap, fmt, time::Duration};

use serde_json::Value;

use crate::{
    error::PluginError,
    event::PluginEvent,
    message::{PluginOutboundMessage, PluginRegistration, PluginRuntimeLogLevel},
    runtime_state::{PluginRuntimeHealth, PluginRuntimeLifecycleState},
    sensitive::PluginHostCallSensitivity,
};

const DEFAULT_RUNTIME_MAX_ERROR_COUNT: u32 = 3;

#[derive(Clone, Debug)]
pub struct PluginRuntimeSupervisorState {
    plugin_id: String,
    state: PluginRuntimeLifecycleState,
    lifecycle_timeout: Duration,
    max_error_count: u32,
    error_count: u32,
    last_error: Option<PluginError>,
    registrations: HashMap<String, PluginRegistration>,
    log_count: usize,
}

impl PluginRuntimeSupervisorState {
    pub fn new(plugin_id: impl Into<String>, lifecycle_timeout: Duration) -> Self {
        Self {
            plugin_id: plugin_id.into(),
            state: PluginRuntimeLifecycleState::Inactive,
            lifecycle_timeout,
            max_error_count: DEFAULT_RUNTIME_MAX_ERROR_COUNT,
            error_count: 0,
            last_error: None,
            registrations: HashMap::new(),
            log_count: 0,
        }
    }

    pub fn state(&self) -> PluginRuntimeLifecycleState {
        self.state
    }

    pub fn lifecycle_timeout(&self) -> Duration {
        self.lifecycle_timeout
    }

    pub fn health(&self) -> PluginRuntimeHealth {
        PluginRuntimeHealth {
            state: self.state,
            healthy: matches!(self.state, PluginRuntimeLifecycleState::Active),
            error_count: self.error_count,
        }
    }

    pub fn start_activation(&mut self) {
        self.state = PluginRuntimeLifecycleState::Activating;
    }

    pub fn mark_active(&mut self) {
        self.state = PluginRuntimeLifecycleState::Active;
        self.error_count = 0;
        self.last_error = None;
    }

    pub fn start_deactivation(&mut self) {
        self.state = PluginRuntimeLifecycleState::Deactivating;
    }

    pub fn kill(&mut self) {
        self.state = PluginRuntimeLifecycleState::Killed;
        self.dispose_all_registrations();
    }

    pub fn record_registration(&mut self, registration: PluginRegistration) -> Result<(), String> {
        self.validate_registration(&registration)?;
        self.registrations
            .insert(registration.registration_id.clone(), registration);
        Ok(())
    }

    pub fn validate_registration(&self, registration: &PluginRegistration) -> Result<(), String> {
        if registration.plugin_id != self.plugin_id {
            return Err(format!(
                "Registration \"{}\" belongs to plugin \"{}\", expected \"{}\"",
                registration.registration_id, registration.plugin_id, self.plugin_id
            ));
        }
        Ok(())
    }

    pub fn dispose_all_registrations(&mut self) -> usize {
        let count = self.registrations.len();
        self.registrations.clear();
        count
    }

    pub fn dispose_registration(&mut self, registration_id: &str) -> bool {
        self.registrations.remove(registration_id).is_some()
    }

    pub fn dispose_connection_views(&mut self, instance_id: &str) {
        self.registrations.retain(|_, registration| {
            registration.kind != crate::PluginRegistrationKind::Tab
                || registration
                    .metadata
                    .get("connectionId")
                    .and_then(Value::as_str)
                    != Some(instance_id)
        });
    }

    pub fn registration_count(&self) -> usize {
        self.registrations.len()
    }

    pub fn record_log(&mut self, _level: PluginRuntimeLogLevel, _message: impl Into<String>) {
        // The delivery owns the diagnostic. Retaining plugin text here would grow for the
        // entire lifetime of the instance even though health only needs a total.
        self.log_count = self.log_count.saturating_add(1);
    }

    pub fn log_count(&self) -> usize {
        self.log_count
    }

    pub fn record_error(&mut self, error: PluginError) {
        self.error_count = self.error_count.saturating_add(1);
        self.last_error = Some(error);
        // Repeatedly failing plugins are isolated at the supervisor boundary so
        // every runtime backend shares the same user-visible safety behavior.
        if self.error_count >= self.max_error_count {
            self.state = PluginRuntimeLifecycleState::AutoDisabled;
            self.dispose_all_registrations();
        } else {
            self.state = PluginRuntimeLifecycleState::Error;
        }
    }

    pub fn handle_outbound_message(
        &mut self,
        mut message: PluginOutboundMessage,
    ) -> Result<PluginOutboundEffect, PluginError> {
        if message.host_call_sensitivity().is_sensitive() {
            message.zeroize_sensitive_host_call_args();
            return Err(PluginError::protocol(
                "sensitive_host_call_requires_direct_owner",
                "Sensitive host calls cannot enter the generic outbound effect path",
            ));
        }
        match message {
            PluginOutboundMessage::RegisterContribution { registration } => {
                self.record_registration(registration)
                    .map_err(|error| PluginError::protocol("invalid_registration", error))?;
                Ok(PluginOutboundEffect::RegistrationChanged)
            }
            PluginOutboundMessage::DisposeContribution { registration_id } => {
                self.dispose_registration(&registration_id);
                Ok(PluginOutboundEffect::RegistrationChanged)
            }
            PluginOutboundMessage::Log { level, message } => {
                self.record_log(level, message);
                Ok(PluginOutboundEffect::None)
            }
            PluginOutboundMessage::RuntimeReady => {
                self.mark_active();
                Ok(PluginOutboundEffect::LifecycleChanged)
            }
            PluginOutboundMessage::RuntimeError { error } => {
                self.record_error(error);
                Ok(PluginOutboundEffect::LifecycleChanged)
            }
            PluginOutboundMessage::ReportProgress {
                registration_id,
                value,
            } => Ok(PluginOutboundEffect::Progress {
                registration_id,
                value,
            }),
            PluginOutboundMessage::EmitEvent { event } => Ok(PluginOutboundEffect::Event(event)),
            PluginOutboundMessage::CallHostApi {
                request_id,
                namespace,
                method,
                args,
            } => Ok(PluginOutboundEffect::HostCall {
                request_id,
                namespace,
                method,
                args,
            }),
        }
    }
}

#[derive(PartialEq)]
pub enum PluginOutboundEffect {
    None,
    RegistrationChanged,
    LifecycleChanged,
    Progress {
        registration_id: String,
        value: Value,
    },
    Event(PluginEvent),
    HostCall {
        request_id: String,
        namespace: String,
        method: String,
        args: std::sync::Arc<Value>,
    },
}

impl fmt::Debug for PluginOutboundEffect {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::None => formatter.write_str("None"),
            Self::RegistrationChanged => formatter.write_str("RegistrationChanged"),
            Self::LifecycleChanged => formatter.write_str("LifecycleChanged"),
            Self::Progress {
                registration_id,
                value,
            } => formatter
                .debug_struct("Progress")
                .field("registration_id", registration_id)
                .field("value", value)
                .finish(),
            Self::Event(event) => formatter.debug_tuple("Event").field(event).finish(),
            Self::HostCall {
                request_id,
                namespace,
                method,
                args,
            } => {
                let mut debug = formatter.debug_struct("HostCall");
                debug
                    .field("request_id", request_id)
                    .field("namespace", namespace)
                    .field("method", method);
                if PluginHostCallSensitivity::classify(namespace, method).is_sensitive() {
                    debug.field("args", &"<redacted>");
                } else {
                    debug.field("args", args);
                }
                debug.finish()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PluginRegistrationKind;

    #[test]
    fn closing_a_connection_removes_only_its_scoped_views() {
        let mut supervisor = PluginRuntimeSupervisorState::new("provider", Duration::from_secs(5));
        for (id, metadata) in [
            ("one", serde_json::json!({"connectionId":"first"})),
            ("two", serde_json::json!({"connectionId":"second"})),
            ("global", serde_json::json!({"tabId":"overview"})),
        ] {
            supervisor
                .record_registration(PluginRegistration {
                    registration_id: id.into(),
                    plugin_id: "provider".into(),
                    kind: PluginRegistrationKind::Tab,
                    metadata,
                })
                .unwrap();
        }
        supervisor.dispose_connection_views("first");
        supervisor.dispose_connection_views("first");
        let mut remaining = supervisor
            .registrations
            .keys()
            .map(String::as_str)
            .collect::<Vec<_>>();
        remaining.sort();
        assert_eq!(remaining, ["global", "two"]);
    }

    #[test]
    fn supervisor_auto_disables_and_cleans_registrations_after_repeated_errors() {
        let mut supervisor =
            PluginRuntimeSupervisorState::new("com.example.runtime", Duration::from_secs(5));
        supervisor.mark_active();
        supervisor
            .record_registration(PluginRegistration {
                registration_id: "command-1".to_string(),
                plugin_id: "com.example.runtime".to_string(),
                kind: PluginRegistrationKind::Command,
                metadata: serde_json::json!({ "command": "demo.run" }),
            })
            .unwrap();
        supervisor.record_error(PluginError::runtime("crash", "first"));
        supervisor.record_error(PluginError::runtime("crash", "second"));
        assert_eq!(supervisor.state(), PluginRuntimeLifecycleState::Error);
        assert_eq!(supervisor.registration_count(), 1);
        supervisor.record_error(PluginError::runtime("crash", "third"));
        assert_eq!(
            supervisor.state(),
            PluginRuntimeLifecycleState::AutoDisabled
        );
        assert_eq!(supervisor.registration_count(), 0);
    }

    #[test]
    fn supervisor_applies_register_dispose_log_and_error_outbound_messages() {
        let mut supervisor =
            PluginRuntimeSupervisorState::new("com.example.runtime", Duration::from_secs(5));
        let registration = PluginRegistration {
            registration_id: "status-1".to_string(),
            plugin_id: "com.example.runtime".to_string(),
            kind: PluginRegistrationKind::StatusBar,
            metadata: serde_json::json!({ "text": "ready" }),
        };
        assert_eq!(
            supervisor
                .handle_outbound_message(PluginOutboundMessage::RegisterContribution {
                    registration: registration.clone()
                })
                .unwrap(),
            PluginOutboundEffect::RegistrationChanged
        );
        assert_eq!(supervisor.registration_count(), 1);
        assert_eq!(
            supervisor
                .handle_outbound_message(PluginOutboundMessage::Log {
                    level: PluginRuntimeLogLevel::Info,
                    message: "registered".to_string()
                })
                .unwrap(),
            PluginOutboundEffect::None
        );
        assert_eq!(supervisor.log_count(), 1);
        assert_eq!(
            supervisor
                .handle_outbound_message(PluginOutboundMessage::DisposeContribution {
                    registration_id: registration.registration_id
                })
                .unwrap(),
            PluginOutboundEffect::RegistrationChanged
        );
        assert_eq!(supervisor.registration_count(), 0);
        supervisor
            .handle_outbound_message(PluginOutboundMessage::RuntimeError {
                error: PluginError::runtime("crash", "failed"),
            })
            .unwrap();
        assert_eq!(supervisor.state(), PluginRuntimeLifecycleState::Error);
    }

    #[test]
    fn supervisor_rejects_foreign_registration_from_outbound_message() {
        for kind in [
            PluginRegistrationKind::StatusBar,
            PluginRegistrationKind::Command,
        ] {
            let mut supervisor =
                PluginRuntimeSupervisorState::new("com.example.runtime", Duration::from_secs(5));
            let error = supervisor
                .handle_outbound_message(PluginOutboundMessage::RegisterContribution {
                    registration: PluginRegistration {
                        registration_id: "foreign-1".to_string(),
                        plugin_id: "com.example.other".to_string(),
                        kind,
                        metadata: Value::Null,
                    },
                })
                .unwrap_err();
            assert_eq!(error.code, "invalid_registration", "{kind:?}");
            assert_eq!(supervisor.registration_count(), 0, "{kind:?}");
        }
    }
}
