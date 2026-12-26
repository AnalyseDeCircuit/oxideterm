use std::{collections::HashMap, fmt, sync::Arc};

use oxideterm_backend_classification::{BackendErrorClass, classify_normalized_message};

use crate::NodeId;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConnectionTraceStage {
    Queued,
    Preparing,
    OpeningTransport,
    SshHandshake,
    HostKey,
    Authentication,
    KerberosCredentials,
    GssapiExchange,
    FallbackAuthentication,
    Pty,
    ShellReady,
    Ready,
    // BLE profiles resolve through scan/match/verify stages instead of an SSH
    // handshake; the UI reuses the same progress card vocabulary.
    BleOpeningAdapter,
    /// Cache-based connect without a discovery window; scan stages only run
    /// when this fast path misses.
    BleDirectConnect,
    BleScanning,
    BleMatching,
    BleVerifyingService,
    BleReady,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConnectionTraceStatus {
    Running,
    Ready,
    Failed,
    Cancelled,
}

/// Progress safe to pass to non-interactive clients; no endpoint or worker error text.
#[derive(Clone, Copy, Debug)]
pub struct ConnectionChainProgress {
    pub hop: usize,
    pub stage: ConnectionTraceStage,
    pub status: ConnectionTraceStatus,
}

impl ConnectionChainProgress {
    pub fn queued(hop: usize) -> Self {
        Self {
            hop,
            stage: ConnectionTraceStage::Queued,
            status: ConnectionTraceStatus::Running,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConnectionTraceMode {
    Connect,
    Reconnect,
}

#[derive(Clone)]
pub struct ConnectionProgressReporter {
    // The transport publishes typed stages without retaining UI or connection owners.
    report: Arc<dyn Fn(ConnectionTraceStage) + Send + Sync>,
    auth: Arc<std::sync::OnceLock<crate::diagnostic::AuthenticationFacts>>,
}

impl ConnectionProgressReporter {
    pub fn new(report: impl Fn(ConnectionTraceStage) + Send + Sync + 'static) -> Self {
        Self {
            report: Arc::new(report),
            auth: Arc::default(),
        }
    }

    pub(crate) fn authentication_failed(&self, facts: crate::diagnostic::AuthenticationFacts) {
        let _ = self.auth.set(facts);
    }

    pub fn diagnose(&self, error: &crate::SshTransportError) -> crate::SshFailureDiagnostic {
        crate::SshFailureDiagnostic::transport(error, self.auth.get())
    }

    pub fn report(&self, stage: ConnectionTraceStage) {
        (self.report)(stage);
    }
}

impl fmt::Debug for ConnectionProgressReporter {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ConnectionProgressReporter")
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Debug)]
pub struct ConnectionTraceEvent {
    pub diagnostic: Option<Arc<crate::SshFailureDiagnostic>>,
    pub attempt_id: String,
    pub node_id: NodeId,
    pub stage: ConnectionTraceStage,
    pub status: ConnectionTraceStatus,
    pub progress: f32,
    pub elapsed_ms: u64,
    pub detail: Option<String>,
    pub label: Option<String>,
    pub endpoint: Option<String>,
    pub step_index: Option<u32>,
    pub total_steps: Option<u32>,
    pub mode: ConnectionTraceMode,
}

#[derive(Clone, Debug)]
pub struct ConnectionTracePlan {
    pub attempt_id: String,
    pub mode: ConnectionTraceMode,
    pub node_ids: Vec<NodeId>,
}

#[derive(Clone, Debug)]
struct ConnectionTraceNodeContext {
    diagnostic: Option<Arc<crate::SshFailureDiagnostic>>,
    attempt_id: String,
    label: Option<String>,
    endpoint: Option<String>,
    step_index: Option<u32>,
    total_steps: Option<u32>,
    mode: ConnectionTraceMode,
    last_stage: ConnectionTraceStage,
}

#[derive(Default)]
pub struct ConnectionTraceState {
    attempt_sequence: u64,
    nodes: HashMap<NodeId, ConnectionTraceNodeContext>,
}

impl ConnectionTraceState {
    pub fn begin(
        &mut self,
        node_id: NodeId,
        label: Option<String>,
        endpoint: Option<String>,
        plan: Option<&ConnectionTracePlan>,
    ) {
        let (attempt_id, mode, step_index, total_steps) = plan
            .and_then(|plan| {
                let step = plan
                    .node_ids
                    .iter()
                    .position(|candidate| candidate == &node_id)?;
                Some((
                    plan.attempt_id.clone(),
                    plan.mode,
                    (step + 1) as u32,
                    plan.node_ids.len() as u32,
                ))
            })
            .unwrap_or_else(|| (self.next_attempt_id(), ConnectionTraceMode::Connect, 1, 1));
        self.nodes.insert(
            node_id,
            ConnectionTraceNodeContext {
                diagnostic: None,
                attempt_id,
                label,
                endpoint,
                step_index: Some(step_index),
                total_steps: Some(total_steps),
                mode,
                last_stage: ConnectionTraceStage::Queued,
            },
        );
    }

    pub fn attach_failure(&mut self, node: &NodeId, diagnostic: Arc<crate::SshFailureDiagnostic>) {
        if let Some(context) = self.nodes.get_mut(node) {
            context.diagnostic = Some(diagnostic);
        }
    }

    pub fn set_route_position(&mut self, node: &NodeId, index: u32, total: u32) {
        if let Some(context) = self.nodes.get_mut(node) {
            context.step_index = Some(index);
            context.total_steps = Some(total);
        }
    }

    pub fn event(
        &mut self,
        node_id: &NodeId,
        stage: ConnectionTraceStage,
        status: ConnectionTraceStatus,
        progress: f32,
        detail: Option<String>,
    ) -> Option<ConnectionTraceEvent> {
        let context = self.nodes.get_mut(node_id)?;
        let diagnostic = if status == ConnectionTraceStatus::Failed {
            Some(context.diagnostic.take().unwrap_or_else(|| {
                Arc::new(crate::SshFailureDiagnostic::from_detail(
                    detail.as_deref().unwrap_or_default(),
                    stage,
                ))
            }))
        } else {
            None
        };
        let stage = diagnostic
            .as_ref()
            .map_or(stage, |failure| failure.stage(stage));
        context.last_stage = stage;
        Some(ConnectionTraceEvent {
            diagnostic,
            attempt_id: context.attempt_id.clone(),
            node_id: node_id.clone(),
            stage,
            status,
            progress,
            elapsed_ms: 0,
            detail,
            label: context.label.clone(),
            endpoint: context.endpoint.clone(),
            step_index: context.step_index,
            total_steps: context.total_steps,
            mode: context.mode,
        })
    }

    pub fn contains(&self, node_id: &NodeId) -> bool {
        self.nodes.contains_key(node_id)
    }

    /// A reused transport may already have a trace belonging to another open.
    pub fn has_attempt(&self, attempt_id: &str) -> bool {
        self.nodes
            .values()
            .any(|context| context.attempt_id == attempt_id)
    }

    pub fn current_stage(&self, node_id: &NodeId) -> Option<ConnectionTraceStage> {
        self.nodes.get(node_id).map(|context| context.last_stage)
    }

    pub fn finish(&mut self, node_id: &NodeId) {
        self.nodes.remove(node_id);
    }

    pub fn next_attempt_id(&mut self) -> String {
        self.attempt_sequence = self.attempt_sequence.wrapping_add(1);
        format!("native-connection-{}", self.attempt_sequence)
    }
}

pub fn connection_trace_failure_stage(error: Option<&str>) -> ConnectionTraceStage {
    let Some(error) = error else {
        return ConnectionTraceStage::Authentication;
    };
    let error = error.to_ascii_lowercase();

    if error.contains("node not found")
        || error.contains("already connecting")
        || error.contains("already connected")
    {
        return ConnectionTraceStage::Preparing;
    }
    if error.contains("algorithm negotiation failed") {
        return ConnectionTraceStage::SshHandshake;
    }

    match classify_normalized_message(&error) {
        BackendErrorClass::Disconnected
        | BackendErrorClass::PortInUse
        | BackendErrorClass::Timeout => ConnectionTraceStage::OpeningTransport,
        BackendErrorClass::HostKey => ConnectionTraceStage::HostKey,
        BackendErrorClass::Auth
        | BackendErrorClass::Cancelled
        | BackendErrorClass::PermissionDenied
        | BackendErrorClass::Unsupported
        | BackendErrorClass::Conflict
        | BackendErrorClass::NotFound
        | BackendErrorClass::Other => ConnectionTraceStage::Authentication,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SshAlgorithmDiagnosticKind {
    KeyExchange,
    HostKey,
    Cipher,
    Mac,
    Compression,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SshAlgorithmNegotiationDiagnostic {
    pub kind: SshAlgorithmDiagnosticKind,
    pub client_algorithms: Vec<String>,
    pub server_algorithms: Vec<String>,
}

pub fn parse_algorithm_negotiation_error(error: &str) -> Option<SshAlgorithmNegotiationDiagnostic> {
    // Transport errors currently cross the app boundary as text, so decode only
    // the transport's stable display shape until deliveries become structured.
    let prefix = "SSH algorithm negotiation failed: no common ";
    let after_prefix = error.split_once(prefix)?.1;
    let (kind_text, after_kind) = after_prefix.split_once(" algorithm. Client offered: ")?;
    let kind = match kind_text {
        "key exchange" => SshAlgorithmDiagnosticKind::KeyExchange,
        "host key" => SshAlgorithmDiagnosticKind::HostKey,
        "cipher" => SshAlgorithmDiagnosticKind::Cipher,
        "MAC" => SshAlgorithmDiagnosticKind::Mac,
        "compression" => SshAlgorithmDiagnosticKind::Compression,
        _ => return None,
    };
    let (client_text, server_text) = after_kind.split_once("; server offered: ")?;
    Some(SshAlgorithmNegotiationDiagnostic {
        kind,
        client_algorithms: parse_debug_algorithm_list(client_text),
        server_algorithms: parse_debug_algorithm_list(server_text),
    })
}

fn parse_debug_algorithm_list(list: &str) -> Vec<String> {
    let mut algorithms = Vec::new();
    let mut current = String::new();
    let mut in_string = false;
    let mut escaping = false;
    for character in list.chars() {
        if in_string {
            if escaping {
                current.push(character);
                escaping = false;
            } else if character == '\\' {
                escaping = true;
            } else if character == '"' {
                algorithms.push(std::mem::take(&mut current));
                in_string = false;
            } else {
                current.push(character);
            }
        } else if character == '"' {
            in_string = true;
        }
    }
    algorithms
}

pub fn server_only_offers_ssh_rsa(algorithms: &[String]) -> bool {
    !algorithms.is_empty()
        && algorithms
            .iter()
            .all(|algorithm| algorithm == "ssh-rsa" || algorithm == "ssh-rsa-cert-v01@openssh.com")
}

pub fn server_offers_legacy_cipher(algorithms: &[String]) -> bool {
    algorithms.iter().any(|algorithm| {
        algorithm != "sm4-cbc"
            && (algorithm.contains("-cbc")
                || algorithm.contains("3des")
                || algorithm.contains("arcfour"))
    })
}

pub fn server_offers_guomi_algorithms(algorithms: &[String]) -> bool {
    algorithms.iter().any(|algorithm| {
        matches!(
            algorithm.as_str(),
            "sm2-sm3" | "sm2" | "sm4-ctr" | "sm4-cbc" | "hmac-sm3" | "hmac-sm3-etm@openssh.com"
        )
    })
}

pub(crate) fn guomi_negotiation_hint(server_algorithms: &[String]) -> &'static str {
    if server_offers_guomi_algorithms(server_algorithms) {
        ". The server offers Guomi algorithms. Select the matching algorithms in this connection's SSH algorithm preferences; Legacy Mode does not enable Guomi."
    } else {
        ""
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_algorithm_negotiation_lists_from_transport_error() {
        let diagnostic = parse_algorithm_negotiation_error(
            "SSH algorithm negotiation failed: no common key exchange algorithm. Client offered: [\"curve25519-sha256\", \"diffie-hellman-group14-sha256\"]; server offered: [\"diffie-hellman-group1-sha1\"]",
        )
        .expect("algorithm diagnostic should parse");

        assert_eq!(diagnostic.kind, SshAlgorithmDiagnosticKind::KeyExchange);
        assert_eq!(
            diagnostic.client_algorithms,
            ["curve25519-sha256", "diffie-hellman-group14-sha256"]
        );
        assert_eq!(diagnostic.server_algorithms, ["diffie-hellman-group1-sha1"]);
    }
}
