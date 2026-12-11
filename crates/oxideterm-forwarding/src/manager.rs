// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::{
    collections::HashMap,
    net::TcpListener as StdTcpListener,
    sync::mpsc::Sender,
    sync::{Arc, Mutex, Weak},
    time::Duration,
};

use dashmap::DashMap;
use oxideterm_ssh::{ConnectionConsumer, SshConnectionHandle, SshConnectionRegistry};

use crate::{
    ForwardEvent, ForwardEventDeliverySender, ForwardRule, ForwardRuleSnapshot, ForwardStats,
    ForwardStatus, ForwardType, ForwardUpdate, ForwardingError, PortDetectionSnapshot,
    PortDetectionTracker,
    detection::{
        PORT_SCAN_MAX_OUTPUT_SIZE, PORT_SCAN_TIMEOUT_SECS, REMOTE_OS_PROBE_TIMEOUT_SECS,
        REMOTE_OS_PROBE_UNIX, REMOTE_OS_PROBE_WINDOWS, RemotePortScanPlatform,
    },
    dynamic::DynamicForward,
    local::LocalForward,
    remote::RemoteForward,
};

pub struct ForwardingManager {
    session_id: String,
    ssh_connection: Mutex<SshConnectionHandle>,
    ssh_registry: Option<SshConnectionRegistry>,
    event_tx: Option<ForwardEventDeliverySender>,
    local_forwards: DashMap<String, LocalForward>,
    remote_forwards: DashMap<String, RemoteForward>,
    dynamic_forwards: DashMap<String, DynamicForward>,
    stopped_forwards: DashMap<String, ForwardRule>,
    closing_rules: Mutex<HashMap<String, Weak<tokio::sync::Mutex<()>>>>,
    suspension: tokio::sync::Mutex<()>,
    port_detection: Mutex<PortDetectionTracker>,
    port_scan_platform: Mutex<Option<RemotePortScanPlatform>>,
}

pub(crate) struct ForwardingStopBatch {
    local_forwards: Vec<LocalForward>,
    dynamic_forwards: Vec<DynamicForward>,
    remote_forwards: Vec<RemoteForward>,
    audit_context: Option<oxideterm_audit::AuditContext>,
}

impl ForwardingStopBatch {
    pub(crate) async fn stop(self) {
        for forward in self.local_forwards {
            let rule = forward.rule();
            let audit = oxideterm_audit::AuditOperation::in_context(
                self.audit_context.as_ref(),
                oxideterm_audit::AuditCategory::Forward,
                "stop_forward",
                Some(&rule.id),
            );
            let _ = forward.stop().await;
            audit.finish(
                oxideterm_audit::AuditOutcome::Succeeded,
                oxideterm_audit::AuditEvidence::Lifecycle,
                None,
                None,
            );
        }
        for forward in self.dynamic_forwards {
            let rule = forward.rule();
            let audit = oxideterm_audit::AuditOperation::in_context(
                self.audit_context.as_ref(),
                oxideterm_audit::AuditCategory::Forward,
                "stop_forward",
                Some(&rule.id),
            );
            let _ = forward.stop().await;
            audit.finish(
                oxideterm_audit::AuditOutcome::Succeeded,
                oxideterm_audit::AuditEvidence::Lifecycle,
                None,
                None,
            );
        }
        for forward in self.remote_forwards {
            let rule = forward.rule();
            let audit = oxideterm_audit::AuditOperation::in_context(
                self.audit_context.as_ref(),
                oxideterm_audit::AuditCategory::Forward,
                "stop_forward",
                Some(&rule.id),
            );
            let _ = forward.stop_best_effort().await;
            audit.finish(
                oxideterm_audit::AuditOutcome::Unknown,
                oxideterm_audit::AuditEvidence::Lifecycle,
                None,
                None,
            );
        }
    }
}

impl ForwardingManager {
    pub fn new(session_id: impl Into<String>, ssh_connection: SshConnectionHandle) -> Self {
        Self::new_with_event_sender(session_id, ssh_connection, None)
    }

    pub fn new_with_event_sender(
        session_id: impl Into<String>,
        ssh_connection: SshConnectionHandle,
        event_tx: Option<Sender<ForwardEvent>>,
    ) -> Self {
        Self::new_with_event_delivery(
            session_id,
            ssh_connection,
            event_tx.map(ForwardEventDeliverySender::new),
        )
    }

    pub fn new_with_event_delivery(
        session_id: impl Into<String>,
        ssh_connection: SshConnectionHandle,
        event_tx: Option<ForwardEventDeliverySender>,
    ) -> Self {
        Self::with_ssh_registry(session_id.into(), ssh_connection, event_tx, None)
    }

    pub(crate) fn with_ssh_registry(
        session_id: String,
        ssh_connection: SshConnectionHandle,
        event_tx: Option<ForwardEventDeliverySender>,
        ssh_registry: Option<SshConnectionRegistry>,
    ) -> Self {
        Self {
            session_id,
            ssh_registry,
            ssh_connection: Mutex::new(ssh_connection),
            event_tx,
            local_forwards: DashMap::new(),
            remote_forwards: DashMap::new(),
            dynamic_forwards: DashMap::new(),
            stopped_forwards: DashMap::new(),
            closing_rules: Mutex::default(),
            suspension: tokio::sync::Mutex::default(),
            port_detection: Mutex::new(PortDetectionTracker::default()),
            port_scan_platform: Mutex::new(None),
        }
    }

    pub fn session_id(&self) -> &str {
        &self.session_id
    }

    fn audit_rule_operation(&self, action: &str, detail: &str) -> oxideterm_audit::AuditOperation {
        let context = self
            .current_ssh_connection()
            .audit_context()
            .or_else(oxideterm_audit::AuditContext::current_request)
            .or_else(oxideterm_audit::AuditContext::current);
        oxideterm_audit::AuditOperation::in_request(
            context.as_ref(),
            oxideterm_audit::AuditCategory::Forward,
            action,
            Some(detail),
        )
    }

    fn automatic_audit_context(&self) -> Option<oxideterm_audit::AuditContext> {
        let mut context = self
            .current_ssh_connection()
            .audit_context()
            .or_else(oxideterm_audit::AuditContext::current_request)
            .or_else(oxideterm_audit::AuditContext::current)?
            .for_request();
        if oxideterm_audit::AuditContext::current_request().is_none() {
            context.source = oxideterm_audit::AuditSource::System;
        }
        Some(context)
    }

    pub async fn create_forward(&self, rule: ForwardRule) -> Result<ForwardRule, ForwardingError> {
        self.start_forward(rule, "create_forward", false).await
    }

    async fn start_forward(
        &self,
        mut rule: ForwardRule,
        action: &str,
        automatic: bool,
    ) -> Result<ForwardRule, ForwardingError> {
        let mut context = self
            .current_ssh_connection()
            .audit_context()
            .or_else(oxideterm_audit::AuditContext::current_request)
            .or_else(oxideterm_audit::AuditContext::current)
            .map(|context| context.for_request());
        if automatic {
            if let Some(context) = &mut context {
                context.source = oxideterm_audit::AuditSource::System;
            }
        }
        let detail = format!(
            "rule={} type={:?} bind={}:{} target={}:{}{}",
            rule.id,
            rule.forward_type,
            rule.bind_address,
            rule.bind_port,
            rule.target_host,
            rule.target_port,
            if automatic { " source=reconnect" } else { "" }
        );
        let audit = oxideterm_audit::AuditOperation::in_context(
            context.as_ref(),
            oxideterm_audit::AuditCategory::Forward,
            action,
            Some(&detail),
        );
        let span = tracing::info_span!(
            "port_forward",
            session_id = %self.session_id,
            rule_id = %rule.id,
            forward_type = ?rule.forward_type,
            bind = %format!("{}:{}", rule.bind_address, rule.bind_port),
            target = %format!("{}:{}", rule.target_host, rule.target_port),
            automatic
        );
        let audit_result = {
            use tracing::Instrument as _;
            Box::pin(
                async {
                    rule.normalize_hosts_for_runtime();
                    if self.has_rule(&rule.id) {
                        return Err(ForwardingError::AlreadyExists(rule.id));
                    }

                    let connection = self.current_ssh_connection();
                    // A listener owns its transport through startup, rollback and stop.
                    // The cached manager and its stopped rules do not pin the physical connection.
                    let lease = self
                        .ssh_registry
                        .as_ref()
                        .map(|registry| {
                            registry
                                .lease_consumer(
                                    connection.connection_id(),
                                    ConnectionConsumer::PortForward(format!(
                                        "{}:{}",
                                        self.session_id, rule.id
                                    )),
                                )
                                .ok_or_else(|| {
                                    ForwardingError::ConnectionFailed(
                                        "Forwarding connection or rule is no longer available"
                                            .into(),
                                    )
                                })
                        })
                        .transpose()?;
                    let result = match rule.forward_type {
                        ForwardType::Local => LocalForward::start(rule, connection, lease)
                            .await
                            .map(|forward| {
                                let active_rule = forward.rule();
                                self.local_forwards.insert(active_rule.id.clone(), forward);
                                active_rule
                            }),
                        ForwardType::Dynamic => DynamicForward::start(rule, connection, lease)
                            .await
                            .map(|forward| {
                                let active_rule = forward.rule();
                                self.dynamic_forwards
                                    .insert(active_rule.id.clone(), forward);
                                active_rule
                            }),
                        ForwardType::Remote => RemoteForward::start(rule, connection, lease)
                            .await
                            .map(|forward| {
                                let active_rule = forward.rule();
                                self.remote_forwards.insert(active_rule.id.clone(), forward);
                                active_rule
                            }),
                    };

                    match &result {
                        Ok(active_rule) => {
                            tracing::info!(
                                session_id = %self.session_id,
                                rule_id = %active_rule.id,
                                forward_type = ?active_rule.forward_type,
                                bind_port = active_rule.bind_port,
                                target_port = active_rule.target_port,
                                automatic,
                                "Started port forward"
                            );
                            self.emit_status_changed(
                                &active_rule.id,
                                active_rule.status.clone(),
                                None,
                            );
                        }
                        Err(error) => {
                            tracing::warn!(
                                session_id = %self.session_id,
                                action,
                                automatic,
                                error = %error,
                                "Failed to start port forward"
                            );
                        }
                    }
                    result
                }
                .instrument(span),
            )
            .await
        };
        audit.result(&audit_result);
        audit_result
    }

    pub async fn create_forward_with_health_check(
        &self,
        mut rule: ForwardRule,
        check_health: bool,
    ) -> Result<ForwardRule, ForwardingError> {
        rule.normalize_hosts_for_runtime();
        if check_health && rule.forward_type != ForwardType::Dynamic {
            let unreachable_message = match rule.forward_type {
                ForwardType::Local => {
                    build_unreachable_port_error(&rule.target_host, rule.target_port)
                }
                ForwardType::Remote => {
                    build_unreachable_local_port_error(&rule.target_host, rule.target_port)
                }
                ForwardType::Dynamic => unreachable!(),
            };
            let health = match rule.forward_type {
                ForwardType::Local => {
                    self.check_port_available(&rule.target_host, rule.target_port, 3000)
                        .await
                }
                ForwardType::Remote => {
                    check_local_port_available(&rule.target_host, rule.target_port, 3000).await
                }
                ForwardType::Dynamic => unreachable!(),
            };
            match health {
                Ok(true) => {}
                Ok(false) => {
                    self.audit_forward_precheck_failure(&rule);
                    return Err(ForwardingError::InvalidRule(unreachable_message));
                }
                Err(error) => {
                    self.audit_forward_precheck_failure(&rule);
                    let message = build_health_check_error_message(&error.to_string());
                    return Err(match rule.forward_type {
                        ForwardType::Local => ForwardingError::Ssh(message),
                        ForwardType::Remote => ForwardingError::ConnectionFailed(message),
                        ForwardType::Dynamic => unreachable!(),
                    });
                }
            }
        }

        self.create_forward(rule).await
    }

    fn audit_forward_precheck_failure(&self, rule: &ForwardRule) {
        let audit = self.audit_rule_operation(
            "create_forward",
            &format!("rule={} health_check=failed", rule.id),
        );
        audit.finish(
            oxideterm_audit::AuditOutcome::Failed,
            oxideterm_audit::AuditEvidence::Protocol,
            None,
            None,
        );
    }

    // A listener is absent from the maps while cancellation is awaiting its acknowledgement.
    async fn lock_rule_close(&self, id: &str) -> tokio::sync::OwnedMutexGuard<()> {
        let lock = {
            let mut locks = self.closing_rules.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(lock) = locks.get(id).and_then(Weak::upgrade) {
                lock
            } else {
                locks.retain(|_, lock| lock.strong_count() > 0);
                let lock = Arc::new(tokio::sync::Mutex::new(()));
                locks.insert(id.to_owned(), Arc::downgrade(&lock));
                lock
            }
        };
        lock.lock_owned().await
    }

    pub async fn close_forward_if_present(
        &self,
        id: &str,
        delete: bool,
    ) -> Result<(), ForwardingError> {
        let _guard = self.lock_rule_close(id).await;
        if !self.has_rule(id) {
            return Ok(());
        }
        let result = if delete {
            self.delete_forward_locked(id).await
        } else {
            self.stop_forward_locked(id).await.map(|_| ())
        };
        match result {
            Err(ForwardingError::NotFound(_)) => Ok(()),
            result => result,
        }
    }

    pub async fn stop_forward(&self, rule_id: &str) -> Result<ForwardRule, ForwardingError> {
        let _guard = self.lock_rule_close(rule_id).await;
        self.stop_forward_locked(rule_id).await
    }

    async fn stop_forward_locked(&self, rule_id: &str) -> Result<ForwardRule, ForwardingError> {
        let audit = self.audit_rule_operation("stop_forward", rule_id);
        let audit_result = async {
            if let Some((_, forward)) = self.local_forwards.remove(rule_id) {
                let stopped = forward.stop().await;
                self.stopped_forwards
                    .insert(stopped.id.clone(), stopped.clone());
                self.emit_status_changed(&stopped.id, stopped.status.clone(), None);
                return Ok(stopped);
            }
            if let Some((_, forward)) = self.dynamic_forwards.remove(rule_id) {
                let stopped = forward.stop().await;
                self.stopped_forwards
                    .insert(stopped.id.clone(), stopped.clone());
                self.emit_status_changed(&stopped.id, stopped.status.clone(), None);
                return Ok(stopped);
            }
            if let Some((_, forward)) = self.remote_forwards.remove(rule_id) {
                if let Err(error) = forward.cancel_on_server().await {
                    self.remote_forwards.insert(rule_id.to_string(), forward);
                    return Err(error);
                }
                let stopped = forward.finish_stop().await;
                self.stopped_forwards
                    .insert(stopped.id.clone(), stopped.clone());
                self.emit_status_changed(&stopped.id, stopped.status.clone(), None);
                return Ok(stopped);
            }
            if let Some(mut rule) = self.stopped_forwards.get_mut(rule_id) {
                rule.status = ForwardStatus::Stopped;
                let stopped = rule.clone();
                drop(rule);
                self.emit_status_changed(rule_id, ForwardStatus::Stopped, None);
                return Ok(stopped);
            }
            Err(ForwardingError::NotFound(rule_id.to_string()))
        }
        .await;
        audit.result(&audit_result);
        audit_result
    }

    pub async fn restart_forward(&self, rule_id: &str) -> Result<ForwardRule, ForwardingError> {
        let Some((_, mut rule)) = self.stopped_forwards.remove(rule_id) else {
            let audit = self.audit_rule_operation("restart_forward", rule_id);
            let result = Err(ForwardingError::NotFound(rule_id.to_string()));
            audit.result(&result);
            return result;
        };
        rule.status = ForwardStatus::Starting;

        match self
            .start_forward(rule.clone(), "restart_forward", false)
            .await
        {
            Ok(active) => Ok(active),
            Err(error) => {
                let mut restored = rule;
                restored.status = ForwardStatus::Stopped;
                self.stopped_forwards.insert(restored.id.clone(), restored);
                Err(error)
            }
        }
    }

    pub async fn delete_forward(&self, rule_id: &str) -> Result<(), ForwardingError> {
        let _guard = self.lock_rule_close(rule_id).await;
        self.delete_forward_locked(rule_id).await
    }

    async fn delete_forward_locked(&self, rule_id: &str) -> Result<(), ForwardingError> {
        let audit = self.audit_rule_operation("delete_forward", rule_id);
        let audit_result = async {
            if let Some((_, forward)) = self.local_forwards.remove(rule_id) {
                let stopped = forward.stop().await;
                self.emit_status_changed(&stopped.id, stopped.status, None);
                return Ok(());
            }
            if let Some((_, forward)) = self.dynamic_forwards.remove(rule_id) {
                let stopped = forward.stop().await;
                self.emit_status_changed(&stopped.id, stopped.status, None);
                return Ok(());
            }
            if let Some((_, forward)) = self.remote_forwards.remove(rule_id) {
                if let Err(error) = forward.cancel_on_server().await {
                    self.remote_forwards.insert(rule_id.to_string(), forward);
                    return Err(error);
                }
                let stopped = forward.finish_stop().await;
                self.emit_status_changed(&stopped.id, stopped.status, None);
                return Ok(());
            }
            self.stopped_forwards
                .remove(rule_id)
                .map(|_| ())
                .ok_or_else(|| ForwardingError::NotFound(rule_id.to_string()))
        }
        .await;
        audit.result(&audit_result);
        audit_result
    }

    pub fn update_stopped_forward(
        &self,
        rule_id: &str,
        update: ForwardUpdate,
    ) -> Result<ForwardRule, ForwardingError> {
        let audit = self.audit_rule_operation("update_stopped_forward", rule_id);
        let audit_result = (|| {
            if self.local_forwards.contains_key(rule_id)
                || self.dynamic_forwards.contains_key(rule_id)
                || self.remote_forwards.contains_key(rule_id)
            {
                return Err(ForwardingError::ActiveRuleCannotBeEdited(
                    rule_id.to_string(),
                ));
            }

            let Some(mut rule) = self.stopped_forwards.get_mut(rule_id) else {
                return Err(ForwardingError::NotFound(rule_id.to_string()));
            };
            rule.apply_update(update);
            rule.status = ForwardStatus::Stopped;
            let updated = rule.clone();
            drop(rule);
            self.emit_status_changed(&updated.id, updated.status.clone(), None);
            Ok(updated)
        })();
        audit.result(&audit_result);
        audit_result
    }

    pub fn update_forward(
        &self,
        rule_id: &str,
        update: ForwardUpdate,
    ) -> Result<ForwardRule, ForwardingError> {
        // Tauri exposes this as update_forward/node_update_forward, but the
        // backend contract is still stopped-only. Keep the public name aligned
        // with Tauri while retaining the explicit native helper for call sites
        // that need to document the stopped-rule constraint.
        self.update_stopped_forward(rule_id, update)
    }

    /// A failed listener restart may have yielded to another edit, start, or deletion.
    pub fn revert_stopped_update(&self, updated: &ForwardRule, original: &ForwardRule) -> bool {
        let Some(mut current) = self.stopped_forwards.get_mut(&updated.id) else {
            return false;
        };
        if *current != *updated {
            return false;
        }
        *current = original.clone();
        current.status = ForwardStatus::Stopped;
        drop(current);
        self.emit_status_changed(&updated.id, ForwardStatus::Stopped, None);
        true
    }

    pub fn active_forward_count(&self) -> usize {
        self.local_forwards.len() + self.remote_forwards.len() + self.dynamic_forwards.len()
    }

    pub fn list_forwards(&self) -> Vec<ForwardRule> {
        let mut rules = Vec::new();
        rules.extend(self.local_forwards.iter().map(|entry| entry.rule()));
        rules.extend(self.remote_forwards.iter().map(|entry| entry.rule()));
        rules.extend(self.dynamic_forwards.iter().map(|entry| entry.rule()));
        rules.extend(self.stopped_forwards.iter().map(|entry| entry.clone()));
        rules.sort_by(|left, right| left.id.cmp(&right.id));
        rules
    }

    /// Collects active and stopped forwards together with live byte/connection counters
    /// without triggering event delivery side effects.
    pub fn list_forward_snapshots(&self) -> Vec<ForwardRuleSnapshot> {
        let connection_id = self.ssh_connection_handle().connection_id().to_owned();
        let mut snapshots = Vec::new();
        snapshots.extend(self.local_forwards.iter().map(|entry| ForwardRuleSnapshot {
            session_id: self.session_id.clone(),
            connection_id: connection_id.clone(),
            rule: entry.rule(),
            stats: entry.stats(),
        }));
        snapshots.extend(
            self.remote_forwards
                .iter()
                .map(|entry| ForwardRuleSnapshot {
                    session_id: self.session_id.clone(),
                    connection_id: connection_id.clone(),
                    rule: entry.rule(),
                    stats: entry.stats(),
                }),
        );
        snapshots.extend(
            self.dynamic_forwards
                .iter()
                .map(|entry| ForwardRuleSnapshot {
                    session_id: self.session_id.clone(),
                    connection_id: connection_id.clone(),
                    rule: entry.rule(),
                    stats: entry.stats(),
                }),
        );
        snapshots.extend(
            self.stopped_forwards
                .iter()
                .map(|entry| ForwardRuleSnapshot {
                    session_id: self.session_id.clone(),
                    connection_id: connection_id.clone(),
                    rule: entry.clone(),
                    stats: ForwardStats::default(),
                }),
        );
        snapshots.sort_by(|left, right| {
            left.rule
                .bind_port
                .cmp(&right.rule.bind_port)
                .then_with(|| left.rule.id.cmp(&right.rule.id))
        });
        snapshots
    }

    pub fn get_stats(&self, rule_id: &str) -> Result<ForwardStats, ForwardingError> {
        if let Some(forward) = self.local_forwards.get(rule_id) {
            let stats = forward.stats();
            self.emit_stats_updated(rule_id, stats.clone());
            return Ok(stats);
        }
        if let Some(forward) = self.dynamic_forwards.get(rule_id) {
            let stats = forward.stats();
            self.emit_stats_updated(rule_id, stats.clone());
            return Ok(stats);
        }
        if let Some(forward) = self.remote_forwards.get(rule_id) {
            let stats = forward.stats();
            self.emit_stats_updated(rule_id, stats.clone());
            return Ok(stats);
        }
        if self.stopped_forwards.contains_key(rule_id) {
            let stats = ForwardStats::default();
            self.emit_stats_updated(rule_id, stats.clone());
            return Ok(stats);
        }
        Err(ForwardingError::NotFound(rule_id.to_string()))
    }

    pub async fn check_port_available(
        &self,
        host: &str,
        port: u16,
        timeout_ms: u64,
    ) -> Result<bool, ForwardingError> {
        if host.trim().is_empty() || port == 0 {
            return Err(ForwardingError::InvalidRule(
                "target host and port are required".to_string(),
            ));
        }

        let connection = self.current_ssh_connection();
        let check = connection.open_direct_tcpip(host, port, "127.0.0.1", 0);
        match tokio::time::timeout(Duration::from_millis(timeout_ms), check).await {
            Ok(Ok(_stream)) => Ok(true),
            Ok(Err(error)) => {
                let message = error.to_string().to_lowercase();
                if message.contains("connection refused")
                    || message.contains("connect failed")
                    || message.contains("connectfailed")
                    || message.contains("refused")
                    || message.contains("failed to open channel")
                {
                    Ok(false)
                } else {
                    Err(ForwardingError::Ssh(error.to_string()))
                }
            }
            Err(_) => Err(ForwardingError::Ssh(format!(
                "Timeout checking port {host}:{port} ({timeout_ms}ms)"
            ))),
        }
    }

    pub async fn forward_jupyter(
        &self,
        local_port: u16,
        remote_port: u16,
    ) -> Result<ForwardRule, ForwardingError> {
        let mut rule = ForwardRule::local("127.0.0.1", local_port, "localhost", remote_port);
        rule.description = format!("Jupyter Notebook ({remote_port})");
        self.create_forward(rule).await
    }

    pub async fn forward_tensorboard(
        &self,
        local_port: u16,
        remote_port: u16,
    ) -> Result<ForwardRule, ForwardingError> {
        let mut rule = ForwardRule::local("127.0.0.1", local_port, "localhost", remote_port);
        rule.description = format!("TensorBoard ({remote_port})");
        self.create_forward(rule).await
    }

    pub async fn forward_vscode(
        &self,
        local_port: u16,
        remote_port: u16,
    ) -> Result<ForwardRule, ForwardingError> {
        let mut rule = ForwardRule::local("127.0.0.1", local_port, "localhost", remote_port);
        rule.description = format!("VS Code Server ({remote_port})");
        self.create_forward(rule).await
    }

    pub async fn scan_remote_ports(&self) -> Result<PortDetectionSnapshot, ForwardingError> {
        let platform = self.detect_remote_port_scan_platform().await;
        // Clone the handle before awaiting so reconnect can replace it while a probe is running.
        let ssh_connection = self.current_ssh_connection();
        let output = ssh_connection
            .run_command(
                platform.scan_command(),
                Duration::from_secs(PORT_SCAN_TIMEOUT_SECS),
                PORT_SCAN_MAX_OUTPUT_SIZE,
            )
            .await?;
        if !output.contains("===END===") {
            return Err(ForwardingError::Ssh(
                "remote port scan output was truncated".to_string(),
            ));
        }
        let ports = crate::detection::parse_listening_ports(&output, platform);
        Ok(self
            .port_detection
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .apply_scan(ports))
    }

    pub fn detected_ports(&self) -> PortDetectionSnapshot {
        self.port_detection
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .snapshot()
    }

    pub fn ignore_detected_port(&self, port: u16) {
        self.port_detection
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .ignore_port(port);
    }

    async fn detect_remote_port_scan_platform(&self) -> RemotePortScanPlatform {
        if let Some(platform) = *self
            .port_scan_platform
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
        {
            return platform;
        }

        // The Windows fallback acquires the same connection slot, so no guard may cross this await.
        let ssh_connection = self.current_ssh_connection();
        let platform = match ssh_connection
            .run_command(
                REMOTE_OS_PROBE_UNIX,
                Duration::from_secs(REMOTE_OS_PROBE_TIMEOUT_SECS),
                PORT_SCAN_MAX_OUTPUT_SIZE,
            )
            .await
        {
            Ok(output) => {
                let platform = crate::detection::classify_remote_platform(&output);
                if platform == RemotePortScanPlatform::Unknown {
                    self.detect_windows_port_scan_platform().await
                } else {
                    platform
                }
            }
            Err(_) => self.detect_windows_port_scan_platform().await,
        };

        *self
            .port_scan_platform
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(platform);
        platform
    }

    async fn detect_windows_port_scan_platform(&self) -> RemotePortScanPlatform {
        // Keep the connection mutex out of the remote command lifetime.
        let ssh_connection = self.current_ssh_connection();
        match ssh_connection
            .run_command(
                REMOTE_OS_PROBE_WINDOWS,
                Duration::from_secs(REMOTE_OS_PROBE_TIMEOUT_SECS),
                PORT_SCAN_MAX_OUTPUT_SIZE,
            )
            .await
        {
            Ok(output) => {
                let platform = crate::detection::classify_remote_platform(&output);
                if platform == RemotePortScanPlatform::Windows {
                    RemotePortScanPlatform::Windows
                } else {
                    RemotePortScanPlatform::Unknown
                }
            }
            Err(_) => RemotePortScanPlatform::Unknown,
        }
    }

    pub(crate) fn begin_stop_all(&self) -> ForwardingStopBatch {
        // Tauri `stop_all` drains active handles without preserving them in
        // `stopped_forwards`; only explicit per-rule stop keeps a restartable
        // stopped row. Keep native's bulk stop destructive in the same way.
        let local_ids: Vec<_> = self
            .local_forwards
            .iter()
            .map(|entry| entry.key().clone())
            .collect();
        let local_forwards: Vec<_> = local_ids
            .into_iter()
            .filter_map(|rule_id| {
                self.local_forwards
                    .remove(&rule_id)
                    .map(|(_, forward)| forward)
            })
            .collect();
        let dynamic_ids: Vec<_> = self
            .dynamic_forwards
            .iter()
            .map(|entry| entry.key().clone())
            .collect();
        let dynamic_forwards: Vec<_> = dynamic_ids
            .into_iter()
            .filter_map(|rule_id| {
                self.dynamic_forwards
                    .remove(&rule_id)
                    .map(|(_, forward)| forward)
            })
            .collect();
        let remote_ids: Vec<_> = self
            .remote_forwards
            .iter()
            .map(|entry| entry.key().clone())
            .collect();
        let remote_forwards: Vec<_> = remote_ids
            .into_iter()
            .filter_map(|rule_id| {
                self.remote_forwards
                    .remove(&rule_id)
                    .map(|(_, forward)| forward)
            })
            .collect();

        ForwardingStopBatch {
            local_forwards,
            dynamic_forwards,
            remote_forwards,
            audit_context: self.automatic_audit_context(),
        }
    }

    pub async fn stop_all(&self) {
        self.begin_stop_all().stop().await;
    }

    pub async fn suspend_all_and_save_rules(&self) -> Vec<ForwardRule> {
        self.suspend_connection_forwards(None).await
    }

    pub async fn suspend_connection_forwards(&self, connection: Option<&str>) -> Vec<ForwardRule> {
        let _draining = self.suspension.lock().await;
        let mut suspended = Vec::new();
        let mut audit_context = self.automatic_audit_context();
        if let Some(context) = &mut audit_context {
            context.source = oxideterm_audit::AuditSource::System;
        }
        // Release DashMap iterator guards before removing rules from the same shard.
        let local_ids: Vec<_> = self
            .local_forwards
            .iter()
            .map(|entry| entry.key().clone())
            .collect();
        let local_forwards: Vec<_> = local_ids
            .into_iter()
            .filter_map(|id| {
                self.local_forwards
                    .remove_if(&id, |_, f| {
                        connection.is_none_or(|id| f.connection_id() == id)
                    })
                    .map(|(_, forward)| forward)
            })
            .collect();
        let dynamic_ids: Vec<_> = self
            .dynamic_forwards
            .iter()
            .map(|entry| entry.key().clone())
            .collect();
        let dynamic_forwards: Vec<_> = dynamic_ids
            .into_iter()
            .filter_map(|id| {
                self.dynamic_forwards
                    .remove_if(&id, |_, f| {
                        connection.is_none_or(|id| f.connection_id() == id)
                    })
                    .map(|(_, forward)| forward)
            })
            .collect();
        let remote_ids: Vec<_> = self
            .remote_forwards
            .iter()
            .map(|entry| entry.key().clone())
            .collect();
        let remote_forwards: Vec<_> = remote_ids
            .into_iter()
            .filter_map(|id| {
                self.remote_forwards
                    .remove_if(&id, |_, f| {
                        connection.is_none_or(|id| f.connection_id() == id)
                    })
                    .map(|(_, forward)| forward)
            })
            .collect();

        for forward in local_forwards {
            let audit = oxideterm_audit::AuditOperation::in_context(
                audit_context.as_ref(),
                oxideterm_audit::AuditCategory::Forward,
                "suspend_forward",
                Some(&forward.rule().id),
            );
            let rule = forward.stop().await;
            audit.finish(
                oxideterm_audit::AuditOutcome::Interrupted,
                oxideterm_audit::AuditEvidence::Lifecycle,
                None,
                None,
            );
            self.record_suspended_rule(rule, connection, &mut suspended);
        }
        for forward in dynamic_forwards {
            let audit = oxideterm_audit::AuditOperation::in_context(
                audit_context.as_ref(),
                oxideterm_audit::AuditCategory::Forward,
                "suspend_forward",
                Some(&forward.rule().id),
            );
            let rule = forward.stop().await;
            audit.finish(
                oxideterm_audit::AuditOutcome::Interrupted,
                oxideterm_audit::AuditEvidence::Lifecycle,
                None,
                None,
            );
            self.record_suspended_rule(rule, connection, &mut suspended);
        }
        for forward in remote_forwards {
            let audit = oxideterm_audit::AuditOperation::in_context(
                audit_context.as_ref(),
                oxideterm_audit::AuditCategory::Forward,
                "suspend_forward",
                Some(&forward.rule().id),
            );
            let rule = forward.stop_best_effort().await;
            audit.finish(
                oxideterm_audit::AuditOutcome::Partial,
                oxideterm_audit::AuditEvidence::Lifecycle,
                None,
                None,
            );
            self.record_suspended_rule(rule, connection, &mut suspended);
        }
        suspended
    }

    fn record_suspended_rule(
        &self,
        mut rule: ForwardRule,
        expected: Option<&str>,
        suspended: &mut Vec<ForwardRule>,
    ) {
        // Rebinding may finish while an old listener is draining.
        let bound = self
            .ssh_connection
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if expected.is_some_and(|id| bound.connection_id() != id) {
            return;
        }
        rule.status = ForwardStatus::Suspended;
        self.stopped_forwards.insert(rule.id.clone(), rule.clone());
        drop(bound);
        self.emit_status_changed(
            &rule.id,
            ForwardStatus::Suspended,
            Some("SSH connection lost".into()),
        );
        suspended.push(rule);
    }

    pub fn suspension_in_progress(&self) -> bool {
        self.suspension.try_lock().is_err()
    }

    pub fn list_stopped_forwards(&self) -> Vec<ForwardRule> {
        let mut rules: Vec<ForwardRule> = self
            .stopped_forwards
            .iter()
            .map(|entry| entry.clone())
            .collect();
        rules.sort_by(|left, right| left.id.cmp(&right.id));
        rules
    }

    pub async fn restore_saved_forwards(
        &self,
        ssh_connection: SshConnectionHandle,
    ) -> Vec<Result<ForwardRule, ForwardingError>> {
        self.restore_allowed_forwards(ssh_connection, |_| true)
            .await
    }

    pub async fn restore_allowed_forwards(
        &self,
        ssh_connection: SshConnectionHandle,
        allows: impl Fn(&ForwardRule) -> bool,
    ) -> Vec<Result<ForwardRule, ForwardingError>> {
        // Wait until the previous transport has released its ports and published its suspended rules.
        let draining = self.suspension.lock().await;
        self.replace_ssh_connection(ssh_connection);
        let rules = self.list_stopped_forwards();
        drop(draining);
        let mut restored = Vec::with_capacity(rules.len());

        for rule in rules {
            if !allows(&rule) {
                continue;
            }
            // A racing restore or manual stop can claim the rule after the snapshot.
            let Some((_, mut restarting)) =
                self.stopped_forwards.remove_if(&rule.id, |_, current| {
                    current.status == ForwardStatus::Suspended
                })
            else {
                continue;
            };
            restarting.status = ForwardStatus::Starting;
            let result = self
                .start_forward(restarting.clone(), "restore_forward", true)
                .await;
            if result.is_err() {
                let mut suspended = restarting;
                suspended.status = ForwardStatus::Suspended;
                self.stopped_forwards
                    .insert(suspended.id.clone(), suspended);
            }
            if let Ok(started) = &result
                && !allows(started)
            {
                if let Err(error) = self.stop_forward(&started.id).await {
                    restored.push(Err(error));
                }
                continue;
            }
            restored.push(result);
        }
        restored
    }

    pub fn replace_ssh_connection(&self, ssh_connection: SshConnectionHandle) {
        *self
            .ssh_connection
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = ssh_connection;
        *self
            .port_scan_platform
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
    }

    pub fn local_bind_port_available(bind_address: &str, bind_port: u16) -> bool {
        StdTcpListener::bind((bind_address, bind_port)).is_ok()
    }

    pub fn has_rule(&self, rule_id: &str) -> bool {
        self.local_forwards.contains_key(rule_id)
            || self.dynamic_forwards.contains_key(rule_id)
            || self.remote_forwards.contains_key(rule_id)
            || self.stopped_forwards.contains_key(rule_id)
    }

    fn current_ssh_connection(&self) -> SshConnectionHandle {
        self.ssh_connection
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    pub fn ssh_connection_handle(&self) -> SshConnectionHandle {
        self.current_ssh_connection()
    }

    fn emit_status_changed(&self, forward_id: &str, status: ForwardStatus, error: Option<String>) {
        self.emit(ForwardEvent::StatusChanged {
            forward_id: forward_id.to_string(),
            session_id: self.session_id.clone(),
            status,
            error,
        });
    }

    fn emit_stats_updated(&self, forward_id: &str, stats: ForwardStats) {
        self.emit(ForwardEvent::StatsUpdated {
            forward_id: forward_id.to_string(),
            session_id: self.session_id.clone(),
            stats,
        });
    }

    fn emit(&self, event: ForwardEvent) {
        if let Some(tx) = &self.event_tx {
            let _ = tx.send(event);
        }
    }
}

impl std::fmt::Debug for ForwardingManager {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ForwardingManager")
            .field("session_id", &self.session_id)
            .field("local_forwards", &self.local_forwards.len())
            .field("remote_forwards", &self.remote_forwards.len())
            .field("dynamic_forwards", &self.dynamic_forwards.len())
            .field("stopped_forwards", &self.stopped_forwards.len())
            .finish()
    }
}

fn build_unreachable_port_error(target_host: &str, target_port: u16) -> String {
    format!(
        "Target port {}:{} is not reachable. Please ensure the service is running on the remote server.\n\nTroubleshooting:\n• Check if service is running: ss -tlnp | grep {}\n• Verify the port number is correct\n• Try connecting manually: nc -zv {} {}",
        target_host, target_port, target_port, target_host, target_port
    )
}

fn build_health_check_error_message(error: &str) -> String {
    format!(
        "Failed to check port availability: {}\n\nYou can skip this check with the 'Skip port availability check' option.",
        error
    )
}

fn build_unreachable_local_port_error(target_host: &str, target_port: u16) -> String {
    format!(
        "Local target port {target_host}:{target_port} is not reachable. Please ensure the service is running on this computer."
    )
}

async fn check_local_port_available(
    host: &str,
    port: u16,
    timeout_ms: u64,
) -> Result<bool, ForwardingError> {
    let connect = tokio::net::TcpStream::connect((host, port));
    match tokio::time::timeout(Duration::from_millis(timeout_ms), connect).await {
        Ok(Ok(_stream)) => Ok(true),
        Ok(Err(error)) if error.kind() == std::io::ErrorKind::ConnectionRefused => Ok(false),
        Ok(Err(error)) => Err(ForwardingError::Io(error)),
        Err(_) => Err(ForwardingError::ConnectionFailed(format!(
            "Timeout checking local port {host}:{port} ({timeout_ms}ms)"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn local_health_check_observes_the_client_side_listener() {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let port = listener.local_addr().unwrap().port();

        assert!(
            check_local_port_available("127.0.0.1", port, 1_000)
                .await
                .unwrap()
        );
        drop(listener);
        assert!(
            !check_local_port_available("127.0.0.1", port, 1_000)
                .await
                .unwrap()
        );
    }
}
