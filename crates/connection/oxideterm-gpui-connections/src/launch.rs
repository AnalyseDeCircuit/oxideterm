// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::{future::Future, pin::Pin, result::Result as StdResult, sync::Arc};

use oxideterm_connections::{
    ConnectionTerminalOptions, MoshIpFamily as SavedMoshIpFamily, MoshPredictionMode,
    MoshUdpPortSelection as SavedMoshUdpPortSelection, SshChannelStrategy,
};
use oxideterm_ssh::{
    ConnectionConsumer, HostKeyStatus, KeyboardInteractivePromptRequest,
    KeyboardInteractiveResponses, NodeId, SshConfig, SshPromptError, SshPromptHandler,
    UpstreamProxyConfig,
};
use oxideterm_workspace::delivery::ActiveDeliverySender;
use tokio::sync::oneshot;

use crate::NewConnectionForm;

#[derive(Clone, Debug, Eq, PartialEq, Default)]
pub struct SshTerminalConnectionOptions {
    pub preflight_attempt_id: Option<String>,
    pub origin: crate::form_state::TerminalLaunchOrigin,
    pub terminal: ConnectionTerminalOptions,
    pub dedicated_new_terminal_connection: bool,
    /// One-shot/per-connection intent to open SFTP alongside the first terminal.
    pub sftp_on_connect_policy: oxideterm_connections::ConnectionSftpOnConnectPolicy,
    pub ssh_tools: oxideterm_connections::ConnectionSshTools,
    pub ssh_channel_strategy: SshChannelStrategy,
}

impl SshTerminalConnectionOptions {
    pub fn from_form(form: &NewConnectionForm) -> Self {
        // Keep the SSH session ownership policy separate from terminal protocol overrides.
        Self {
            preflight_attempt_id: None,
            origin: form.terminal_origin,
            terminal: form.terminal.clone(),
            dedicated_new_terminal_connection: form.dedicated_new_terminal_connection,
            sftp_on_connect_policy: form.sftp_on_connect_policy,
            ssh_tools: form.ssh_tools,
            ssh_channel_strategy: form.ssh_channel_strategy,
        }
    }

    pub fn resolves_open_sftp_on_connect(&self, global_default: bool) -> bool {
        self.ssh_tools.sftp && self.sftp_on_connect_policy.resolve(global_default)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SshConnectionIntent {
    Test,
    TestStandaloneSftp,
    Connect(SshTerminalConnectionOptions),
    ConnectTemporary,
    ConnectSaved {
        preflight_attempt_id: Option<String>,
        origin: crate::form_state::TerminalLaunchOrigin,
        id: String,
        auth_save_target: Option<super::saved_auth::SavedAuthSaveTarget>,
        open_sftp_on_connect: bool,
    },
    DrillDown {
        parent_id: NodeId,
        saved_prefix_count: usize,
        saved_connection_id: Option<String>,
        terminal_options: SshTerminalConnectionOptions,
    },
    Mosh(MoshConnectionOptions),
    Et(EtConnectionOptions),
    StandaloneSftp {
        owner: Arc<Option<u64>>,
        saved_profile_id: Option<String>,
        initial_remote_path: Option<String>,
        pair_launch_token: Option<String>,
    },
    StandaloneSftpSecondary {
        owner: Arc<Option<u64>>,
        pair_launch_token: String,
    },
}

impl SshConnectionIntent {
    /// Discovery jump hosts belong to the selected target's transport. The workspace
    /// exposes only the target node; each hop still has its own host-key challenge.
    pub(crate) fn uses_embedded_route(&self, config: &SshConfig) -> bool {
        config
            .proxy_chain
            .as_ref()
            .is_some_and(|chain| !chain.is_empty())
            && (config.discovery_origin.is_some()
                || matches!(
                    self,
                    Self::StandaloneSftp { .. }
                        | Self::StandaloneSftpSecondary { .. }
                        | Self::TestStandaloneSftp
                        | Self::Et(_)
                ))
    }

    pub fn standalone_sftp_pair_launch_token(&self) -> Option<&str> {
        match self {
            Self::StandaloneSftp {
                pair_launch_token: Some(token),
                ..
            }
            | Self::StandaloneSftpSecondary {
                pair_launch_token: token,
                ..
            } => Some(token),
            _ => None,
        }
    }
}

/// Owns both secret-bearing endpoint configs only until host-key checks finish.
pub struct PendingStandaloneSftpPairLaunch {
    pub saved_profile_id: String,
    pub title: String,
    pub primary_initial_remote_path: Option<String>,
    pub secondary_initial_remote_path: Option<String>,
    pub primary_config: Option<SshConfig>,
    pub secondary_config: Option<SshConfig>,
}

/// Non-secret Mosh launch settings travel through SSH host-key preflight.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MoshConnectionOptions {
    pub origin: crate::form_state::TerminalLaunchOrigin,
    pub saved_profile_id: Option<String>,
    pub server_executable: String,
    pub default_project_directory: Option<String>,
    pub udp_host_override: Option<String>,
    pub udp_port: SavedMoshUdpPortSelection,
    pub ip_family: SavedMoshIpFamily,
    pub prediction: MoshPredictionMode,
    pub locale: Option<String>,
    pub terminal: ConnectionTerminalOptions,
    // Correlates an asynchronous verified Mosh launch without exposing a GPUI identity.
    pub public_mcp_open_token: Option<String>,
    // Reconnect binds the new terminal surface to an existing logical connection record.
    pub runtime_connection_attempt_id: Option<String>,
}

impl MoshConnectionOptions {
    pub fn into_verified_terminal(self, ssh: SshConfig) -> VerifiedMoshTerminal {
        let mut bootstrap = oxideterm_mosh::MoshBootstrapConfig::new("pending", ssh);
        bootstrap.server_executable = self.server_executable;
        bootstrap.default_project_directory = self.default_project_directory;
        bootstrap.udp_host_override = self.udp_host_override;
        bootstrap.udp_port = match self.udp_port {
            SavedMoshUdpPortSelection::Automatic => oxideterm_mosh::MoshUdpPortSelection::Automatic,
            SavedMoshUdpPortSelection::Fixed { port } => {
                oxideterm_mosh::MoshUdpPortSelection::Fixed(port)
            }
            SavedMoshUdpPortSelection::Range { start, end } => {
                oxideterm_mosh::MoshUdpPortSelection::Range { start, end }
            }
        };
        bootstrap.ip_family = match self.ip_family {
            SavedMoshIpFamily::Auto => oxideterm_mosh::MoshIpFamily::Auto,
            SavedMoshIpFamily::Ipv4 => oxideterm_mosh::MoshIpFamily::Ipv4,
            SavedMoshIpFamily::Ipv6 => oxideterm_mosh::MoshIpFamily::Ipv6,
        };
        bootstrap.locale_assignments = self
            .locale
            .filter(|locale| !locale.trim().is_empty())
            .map(|locale| vec![("LANG".to_string(), locale)])
            .unwrap_or_default();
        let prediction = match self.prediction {
            MoshPredictionMode::Adaptive => oxideterm_terminal::MoshPredictionDisplay::Adaptive,
            MoshPredictionMode::Always => oxideterm_terminal::MoshPredictionDisplay::Always,
            MoshPredictionMode::Never => oxideterm_terminal::MoshPredictionDisplay::Never,
        };
        VerifiedMoshTerminal {
            bootstrap,
            prediction,
            terminal: self.terminal,
            saved_profile_id: self.saved_profile_id,
        }
    }
}

pub struct VerifiedMoshTerminal {
    pub bootstrap: oxideterm_mosh::MoshBootstrapConfig,
    pub prediction: oxideterm_terminal::MoshPredictionDisplay,
    pub terminal: ConnectionTerminalOptions,
    pub saved_profile_id: Option<String>,
}

/// ET's SSH jumphost is a separate bootstrap endpoint, not the target's ProxyJump.
#[derive(Clone, Eq, PartialEq)]
pub struct EtJumphostConnectionOptions {
    pub et_port: u16,
    pub ssh: SshConfig,
    pub server_executable: String,
    pub server_fifo: Option<String>,
    pub(crate) checking_host_key: bool,
}

impl EtJumphostConnectionOptions {
    pub fn new(
        et_port: u16,
        ssh: SshConfig,
        server_executable: String,
        server_fifo: Option<String>,
    ) -> Self {
        Self {
            et_port,
            ssh,
            server_executable,
            server_fifo,
            checking_host_key: false,
        }
    }
}

impl std::fmt::Debug for EtJumphostConnectionOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The runtime SSH config owns zeroizing auth drafts. Do not include it in intent logs.
        f.debug_struct("EtJumphostConnectionOptions")
            .field("et_port", &self.et_port)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Eq, PartialEq)]
pub struct EtConnectionOptions {
    pub origin: crate::form_state::TerminalLaunchOrigin,
    pub saved_profile_id: Option<String>,
    pub et_port: u16,
    pub et_host_override: Option<String>,
    pub server_executable: String,
    pub server_fifo: Option<String>,
    pub ip_family: oxideterm_connections::EtIpFamily,
    pub disconnect_timeout_secs: Option<u32>,
    pub jumphost: Option<EtJumphostConnectionOptions>,
    pub tunnels: Vec<oxideterm_et::EtTunnelSpec>,
    pub reverse_tunnels: Vec<oxideterm_et::EtTunnelSpec>,
    pub post_connect_command: Option<String>,
    pub default_project_directory: Option<String>,
    pub terminal: ConnectionTerminalOptions,
    pub public_mcp_open_token: Option<String>,
    pub runtime_connection_attempt_id: Option<String>,
}

impl std::fmt::Debug for EtConnectionOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EtConnectionOptions")
            .field("saved_profile_id", &self.saved_profile_id)
            .field("et_port", &self.et_port)
            .field("jumphost", &self.jumphost)
            .field("ip_family", &self.ip_family)
            .finish_non_exhaustive()
    }
}

impl EtConnectionOptions {
    pub fn into_verified_terminal(self, ssh: SshConfig) -> VerifiedEtTerminal {
        let mut bootstrap = oxideterm_et::EtBootstrapConfig::new("pending", ssh);
        if let Some(term) =
            oxideterm_connections::normalize_terminal_type(self.terminal.term_type.as_deref())
        {
            bootstrap.term = term;
        }
        bootstrap.et_port = self.et_port;
        bootstrap.et_host_override = self.et_host_override;
        bootstrap.server_executable = self.server_executable;
        bootstrap.server_fifo = self.server_fifo;
        bootstrap.ip_family = match self.ip_family {
            oxideterm_connections::EtIpFamily::Auto => oxideterm_et::EtIpFamily::Auto,
            oxideterm_connections::EtIpFamily::Ipv4 => oxideterm_et::EtIpFamily::Ipv4,
            oxideterm_connections::EtIpFamily::Ipv6 => oxideterm_et::EtIpFamily::Ipv6,
        };
        bootstrap.jumphost = self
            .jumphost
            .map(|jump| oxideterm_et::EtJumphostBootstrapConfig {
                host: jump.ssh.host.clone(),
                et_port: jump.et_port,
                ssh: jump.ssh,
                server_executable: jump.server_executable,
                server_fifo: jump.server_fifo,
            });
        VerifiedEtTerminal {
            bootstrap,
            disconnect_timeout_secs: self.disconnect_timeout_secs,
            tunnels: self.tunnels,
            reverse_tunnels: self.reverse_tunnels,
            post_connect_command: self.post_connect_command,
            default_project_directory: self.default_project_directory,
            terminal: self.terminal,
            saved_profile_id: self.saved_profile_id,
            public_mcp_open_token: self.public_mcp_open_token,
            runtime_connection_attempt_id: self.runtime_connection_attempt_id,
        }
    }
}

pub struct VerifiedEtTerminal {
    pub bootstrap: oxideterm_et::EtBootstrapConfig,
    pub disconnect_timeout_secs: Option<u32>,
    pub tunnels: Vec<oxideterm_et::EtTunnelSpec>,
    pub reverse_tunnels: Vec<oxideterm_et::EtTunnelSpec>,
    pub post_connect_command: Option<String>,
    pub default_project_directory: Option<String>,
    pub terminal: ConnectionTerminalOptions,
    pub saved_profile_id: Option<String>,
    pub public_mcp_open_token: Option<String>,
    pub runtime_connection_attempt_id: Option<String>,
}

pub enum SshConnectionWorkerResult {
    Preflight {
        config: SshConfig,
        upstream_proxy: Option<UpstreamProxyConfig>,
        title: String,
        intent: SshConnectionIntent,
        host: String,
        port: u16,
        checked_hop: Option<usize>,
        status: HostKeyStatus,
    },
    SessionTreePreflight {
        context: crate::entity::ProxyConnectPreflightContext,
        status: HostKeyStatus,
    },
    Test {
        result: StdResult<(), String>,
    },
    StandaloneSftpConnected {
        owner: Arc<Option<u64>>,
        registry: oxideterm_ssh::SshConnectionRegistry,
        endpoint_id: String,
        saved_profile_id: Option<String>,
        title: String,
        initial_remote_path: Option<String>,
        consumer: ConnectionConsumer,
        result: StdResult<oxideterm_ssh::SshConnectionHandle, String>,
    },
    StandaloneSftpPairConnected {
        owner: Arc<Option<u64>>,
        registry: oxideterm_ssh::SshConnectionRegistry,
        saved_profile_id: String,
        title: String,
        primary_endpoint_id: String,
        secondary_endpoint_id: String,
        primary_initial_remote_path: Option<String>,
        secondary_initial_remote_path: Option<String>,
        primary_consumer: ConnectionConsumer,
        secondary_consumer: ConnectionConsumer,
        result: StdResult<
            (
                oxideterm_ssh::SshConnectionHandle,
                oxideterm_ssh::SshConnectionHandle,
            ),
            String,
        >,
    },
    KeyboardInteractivePrompt {
        discovery_instance: Option<String>,
        request: KeyboardInteractivePromptRequest,
        response_tx: oneshot::Sender<Result<KeyboardInteractiveResponses, SshPromptError>>,
    },
    SecurityKeyProvider {
        response_tx: oneshot::Sender<Result<Arc<oxideterm_ssh::SecurityKeyProvider>, String>>,
    },
    SecurityKeyPrompt {
        discovery_instance: Option<String>,
        flow_id: String,
        touch: bool,
        retry: bool,
        response_tx: oneshot::Sender<Result<KeyboardInteractiveResponses, SshPromptError>>,
    },
    SecurityKeyError {
        error: oxideterm_ssh::SecurityKeyError,
        response_tx: oneshot::Sender<String>,
    },
    PasswordPrompt {
        discovery_instance: Option<String>,
        node_id: Option<NodeId>,
        prompt: oxideterm_ssh::SshPasswordPrompt,
        response_tx: oneshot::Sender<Result<oxideterm_ssh::SshPasswordResponse, SshPromptError>>,
    },
    PasswordAuthenticated {
        target: super::saved_auth::SavedPasswordTarget,
        password: zeroize::Zeroizing<String>,
    },
    PromptedPasswordUnconfirmed,
}

/// One receipt per opted-in transport attempt. A pooled transport never authenticates
/// the credentials from the new form, so its receipt remains empty.
#[derive(Clone, Debug, Default)]
pub struct AuthReceipt(Arc<std::sync::OnceLock<bool>>);

impl AuthReceipt {
    pub fn same_attempt(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    pub fn confirmed(&self) -> bool {
        self.0.get() == Some(&true)
    }
}

#[derive(Clone)]
pub struct NativeSshPromptHandler {
    tx: ActiveDeliverySender<SshConnectionWorkerResult>,
    node_id: Option<NodeId>,
    receipt: Option<AuthReceipt>,
    discovery: Option<(String, Arc<dyn oxideterm_discovery::DiscoveryOpenObserver>)>,
}

impl NativeSshPromptHandler {
    pub fn new(tx: ActiveDeliverySender<SshConnectionWorkerResult>) -> Self {
        Self {
            tx,
            node_id: None,
            receipt: None,
            discovery: None,
        }
    }

    pub fn for_node(mut self, node_id: NodeId) -> Self {
        self.node_id = Some(node_id);
        self
    }

    pub fn for_discovery_open(
        mut self,
        origin: Option<&oxideterm_discovery::DiscoveryOrigin>,
    ) -> Self {
        self.discovery =
            origin.and_then(|origin| Some((origin.instance_id.clone(), origin.open_observer()?)));
        self
    }

    fn discovery_instance(&self) -> Option<String> {
        self.discovery.as_ref().map(|(id, _)| id.clone())
    }

    async fn reserve_prompt(&self) -> Result<tokio::sync::MutexGuard<'static, ()>, SshPromptError> {
        if let Some((_, observer)) = &self.discovery {
            NATIVE_SSH_PROMPT.try_lock().map_err(|_| {
                observer.prompt_busy();
                SshPromptError::Cancelled
            })
        } else {
            Ok(NATIVE_SSH_PROMPT.lock().await)
        }
    }

    pub fn with_auth_receipt(mut self, receipt: Option<AuthReceipt>) -> Self {
        self.receipt = receipt;
        self
    }
}

impl SshPromptHandler for NativeSshPromptHandler {
    fn security_key_provider(
        &self,
    ) -> Pin<
        Box<
            dyn Future<Output = Result<Arc<oxideterm_ssh::SecurityKeyProvider>, String>>
                + Send
                + '_,
        >,
    > {
        Box::pin(async move {
            let (response_tx, response_rx) = oneshot::channel();
            self.tx
                .send(SshConnectionWorkerResult::SecurityKeyProvider { response_tx })
                .map_err(|_| "Security-key UI is unavailable".to_string())?;
            response_rx
                .await
                .map_err(|_| "Security-key UI was closed".to_string())?
        })
    }

    fn security_key_interaction(&self) -> Option<Arc<dyn oxideterm_ssh::SecurityKeyInteraction>> {
        Some(Arc::new(NativeSecurityKeyInteraction {
            handler: self.clone(),
            flow_id: uuid::Uuid::new_v4().to_string(),
        }))
    }
    fn prompted_password_unconfirmed(&self) {
        if self.receipt.is_none() {
            let _ = self
                .tx
                .send(SshConnectionWorkerResult::PromptedPasswordUnconfirmed);
        }
    }

    fn authentication_completed(&self, configured_credentials_confirmed: bool) {
        if let Some(receipt) = &self.receipt {
            let _ = receipt.0.set(configured_credentials_confirmed);
        }
    }

    fn password(
        &self,
        prompt: oxideterm_ssh::SshPasswordPrompt,
    ) -> Pin<
        Box<
            dyn Future<Output = Result<oxideterm_ssh::SshPasswordResponse, SshPromptError>>
                + Send
                + '_,
        >,
    > {
        Box::pin(async move {
            let _guard = if self.discovery.is_some() {
                Some(self.reserve_prompt().await?)
            } else {
                None
            };
            let (response_tx, response_rx) = oneshot::channel();
            self.tx
                .send(SshConnectionWorkerResult::PasswordPrompt {
                    discovery_instance: self.discovery_instance(),
                    node_id: self.node_id.clone(),
                    prompt,
                    response_tx,
                })
                .map_err(|_| {
                    SshPromptError::Failed("native SSH prompt UI is unavailable".into())
                })?;
            response_rx
                .await
                .map_err(|_| SshPromptError::Failed("native SSH prompt UI was closed".into()))?
        })
    }

    fn keyboard_interactive(
        &self,
        request: KeyboardInteractivePromptRequest,
    ) -> Pin<
        Box<dyn Future<Output = Result<KeyboardInteractiveResponses, SshPromptError>> + Send + '_>,
    > {
        Box::pin(async move {
            let _prompt_guard = self.reserve_prompt().await?;
            let (response_tx, response_rx) = oneshot::channel();
            self.tx
                .send(SshConnectionWorkerResult::KeyboardInteractivePrompt {
                    discovery_instance: self.discovery_instance(),
                    request,
                    response_tx,
                })
                .map_err(|_| {
                    SshPromptError::Failed("native SSH prompt UI is unavailable".into())
                })?;
            response_rx
                .await
                .map_err(|_| SshPromptError::Failed("native SSH prompt UI was closed".into()))?
        })
    }
}

static NATIVE_SSH_PROMPT: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

struct NativeSecurityKeyInteraction {
    handler: NativeSshPromptHandler,
    flow_id: String,
}

impl NativeSecurityKeyInteraction {
    async fn prompt(
        &self,
        touch: bool,
        retry: bool,
    ) -> Result<KeyboardInteractiveResponses, oxideterm_ssh::SecurityKeyError> {
        let _guard = self
            .handler
            .reserve_prompt()
            .await
            .map_err(|_| oxideterm_ssh::SecurityKeyError::Cancelled)?;
        let (response_tx, response_rx) = oneshot::channel();
        self.handler
            .tx
            .send(SshConnectionWorkerResult::SecurityKeyPrompt {
                discovery_instance: self.handler.discovery_instance(),
                flow_id: self.flow_id.clone(),
                touch,
                retry,
                response_tx,
            })
            .map_err(|_| oxideterm_ssh::SecurityKeyError::Unavailable)?;
        response_rx
            .await
            .map_err(|_| oxideterm_ssh::SecurityKeyError::Cancelled)?
            .map_err(|error| match error {
                SshPromptError::Timeout => oxideterm_ssh::SecurityKeyError::Timeout,
                _ => oxideterm_ssh::SecurityKeyError::Cancelled,
            })
    }
}

impl oxideterm_ssh::SecurityKeyInteraction for NativeSecurityKeyInteraction {
    fn pin(
        &self,
        retry: bool,
    ) -> Pin<
        Box<
            dyn Future<Output = Result<zeroize::Zeroizing<String>, oxideterm_ssh::SecurityKeyError>>
                + Send
                + '_,
        >,
    > {
        Box::pin(async move {
            let mut answers = self.prompt(false, retry).await?;
            if answers.len() != 1 {
                return Err(oxideterm_ssh::SecurityKeyError::InvalidRequest);
            }
            Ok(zeroize::Zeroizing::new(std::mem::take(&mut answers[0])))
        })
    }
    fn touch(
        &self,
    ) -> Pin<Box<dyn Future<Output = Result<(), oxideterm_ssh::SecurityKeyError>> + Send + '_>>
    {
        Box::pin(async move { self.prompt(true, false).await.map(|_| ()) })
    }
    fn error_message(
        &self,
        error: oxideterm_ssh::SecurityKeyError,
    ) -> Pin<Box<dyn Future<Output = String> + Send + '_>> {
        Box::pin(async move {
            let (response_tx, response_rx) = oneshot::channel();
            if self
                .handler
                .tx
                .send(SshConnectionWorkerResult::SecurityKeyError { error, response_tx })
                .is_err()
            {
                return error.to_string();
            }
            response_rx.await.unwrap_or_else(|_| error.to_string())
        })
    }
}

#[cfg(test)]
mod discovery_prompt_tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    #[tokio::test]
    async fn public_mcp_discovery_auth_rejects_busy_prompt_without_disturbing_its_owner() {
        struct Observer(AtomicBool);
        impl oxideterm_discovery::DiscoveryOpenObserver for Observer {
            fn abandoned(&self) {}
            fn prompt_busy(&self) {
                self.0.store(true, Ordering::Release);
            }
        }
        let observer = Arc::new(Observer(AtomicBool::new(false)));
        let (tx, rx) = ActiveDeliverySender::channel();
        let manual = NativeSshPromptHandler::new(tx.clone());
        let origin = oxideterm_discovery::DiscoveryOrigin::new(
            "inventory".into(),
            "target".into(),
            uuid::Uuid::new_v4(),
        )
        .with_open_request(Arc::new(()), Some(observer.clone()));
        let discovered = NativeSshPromptHandler::new(tx).for_discovery_open(Some(&origin));
        let request = |id: &str| KeyboardInteractivePromptRequest {
            flow_id: id.into(),
            name: String::new(),
            instructions: String::new(),
            prompts: Vec::new(),
            chained: false,
        };
        let mut pending = manual.keyboard_interactive(request("existing"));
        tokio::select! {
            biased;
            _ = &mut pending => panic!("the existing challenge ended without an answer"),
            _ = std::future::ready(()) => {},
        }
        let SshConnectionWorkerResult::KeyboardInteractivePrompt {
            response_tx,
            request: original,
            ..
        } = rx.try_recv().unwrap()
        else {
            panic!("expected a keyboard-interactive challenge")
        };
        assert_eq!(original.flow_id, "existing");
        let result = tokio::time::timeout(
            std::time::Duration::from_secs(1),
            discovered.keyboard_interactive(request("discovery")),
        )
        .await
        .expect("the discovery challenge queued");
        assert!(matches!(result, Err(SshPromptError::Cancelled)));
        assert!(observer.0.load(Ordering::Acquire));
        assert!(matches!(
            rx.try_recv(),
            Err(std::sync::mpsc::TryRecvError::Empty)
        ));
        response_tx
            .send(Ok(KeyboardInteractiveResponses::new(vec!["answer".into()])))
            .unwrap();
        assert_eq!(pending.await.unwrap().as_slice(), ["answer"]);
    }
}
