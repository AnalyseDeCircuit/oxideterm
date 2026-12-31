use crate::{SecretString, keychain::ConnectionKeychain};

pub const CONFIG_VERSION: u32 = 1;
pub const CONNECTION_TOMBSTONE_RETENTION_DAYS: i64 = 30;
pub const LOCAL_SHELL_PRIVILEGE_CONNECTION_ID: &str = "local-shell:default";
pub const SSH_COMMON_PRIVILEGE_SCOPE_ID: &str = "ssh:common";
pub const GLOBAL_UPSTREAM_PROXY_PASSWORD_KEYCHAIN_ID: &str = "oxide_global_upstream_proxy_password";

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuthType {
    Shared,
    Password,
    Key,
    ManagedKey,
    Certificate,
    KeyboardInteractive,
    Agent,
}

impl AuthType {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Shared => "shared",
            Self::Password => "password",
            Self::Key => "key",
            Self::ManagedKey => "managed_key",
            Self::Certificate => "certificate",
            Self::KeyboardInteractive => "keyboard_interactive",
            Self::Agent => "agent",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SavedAuth {
    Shared {
        credential_id: String,
    },
    Password {
        #[serde(default, skip_serializing_if = "is_false")]
        empty_password: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        keychain_id: Option<String>,
        #[serde(default, rename = "password", skip_serializing)]
        plaintext_password: Option<SecretString>,
    },
    Key {
        key_path: String,
        #[serde(default)]
        has_passphrase: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        passphrase_keychain_id: Option<String>,
        #[serde(default, rename = "passphrase", skip_serializing)]
        plaintext_passphrase: Option<SecretString>,
    },
    Certificate {
        key_path: String,
        cert_path: String,
        #[serde(default)]
        has_passphrase: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        passphrase_keychain_id: Option<String>,
        #[serde(default, rename = "passphrase", skip_serializing)]
        plaintext_passphrase: Option<SecretString>,
    },
    ManagedKey {
        key_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        passphrase_keychain_id: Option<String>,
        #[serde(default, rename = "passphrase", skip_serializing)]
        plaintext_passphrase: Option<SecretString>,
    },
    // Keyboard-interactive carries no persisted secret; prompts are collected during connect.
    KeyboardInteractive,
    Agent,
    KerberosPreferred {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        server_identity: Option<String>,
        #[serde(default, skip_serializing_if = "is_false")]
        delegate_credentials: bool,
        fallback: Box<SavedAuth>,
    },
}

impl SavedAuth {
    pub(super) fn has_secret_draft(&self) -> bool {
        match self.conventional_fallback() {
            Self::Password {
                plaintext_password, ..
            } => plaintext_password.is_some(),
            Self::Key {
                plaintext_passphrase,
                ..
            }
            | Self::Certificate {
                plaintext_passphrase,
                ..
            }
            | Self::ManagedKey {
                plaintext_passphrase,
                ..
            } => plaintext_passphrase.is_some(),
            _ => false,
        }
    }
    pub fn uses_empty_password(&self) -> bool {
        matches!(
            self.conventional_fallback(),
            Self::Password {
                empty_password: true,
                ..
            }
        )
    }

    pub fn auth_type(&self) -> AuthType {
        match self {
            Self::Shared { .. } => AuthType::Shared,
            Self::Password { .. } => AuthType::Password,
            Self::Key { .. } => AuthType::Key,
            Self::ManagedKey { .. } => AuthType::ManagedKey,
            Self::Certificate { .. } => AuthType::Certificate,
            Self::KeyboardInteractive => AuthType::KeyboardInteractive,
            Self::Agent => AuthType::Agent,
            Self::KerberosPreferred { fallback, .. } => fallback.auth_type(),
        }
    }

    pub fn key_path(&self) -> Option<&str> {
        match self {
            Self::Key { key_path, .. } | Self::Certificate { key_path, .. } => Some(key_path),
            Self::KerberosPreferred { fallback, .. } => fallback.key_path(),
            _ => None,
        }
    }

    pub fn cert_path(&self) -> Option<&str> {
        match self {
            Self::Certificate { cert_path, .. } => Some(cert_path),
            Self::KerberosPreferred { fallback, .. } => fallback.cert_path(),
            _ => None,
        }
    }

    pub fn managed_key_id(&self) -> Option<&str> {
        match self {
            Self::ManagedKey { key_id, .. } => Some(key_id),
            Self::KerberosPreferred { fallback, .. } => fallback.managed_key_id(),
            _ => None,
        }
    }

    pub fn shared_credential_id(&self) -> Option<&str> {
        if let Self::Shared { credential_id } = self.conventional_fallback() {
            Some(credential_id)
        } else {
            None
        }
    }

    pub fn gssapi_options(&self) -> Option<(Option<&str>, bool)> {
        match self {
            Self::KerberosPreferred {
                server_identity,
                delegate_credentials,
                ..
            } => Some((server_identity.as_deref(), *delegate_credentials)),
            _ => None,
        }
    }

    pub fn conventional_fallback(&self) -> &SavedAuth {
        match self {
            Self::KerberosPreferred { fallback, .. } => fallback.conventional_fallback(),
            _ => self,
        }
    }

    pub fn with_kerberos_preferred(
        fallback: SavedAuth,
        server_identity: Option<String>,
        delegate_credentials: bool,
    ) -> Self {
        Self::KerberosPreferred {
            server_identity,
            delegate_credentials,
            fallback: Box::new(match fallback {
                Self::KerberosPreferred { fallback, .. } => *fallback,
                fallback => fallback,
            }),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConnectionTerminalEncoding {
    #[serde(rename = "utf-8")]
    Utf8,
    Gbk,
    Gb18030,
    Big5,
    ShiftJis,
    #[serde(rename = "euc-jp")]
    EucJp,
    #[serde(rename = "euc-kr")]
    EucKr,
    #[serde(rename = "windows-1252")]
    Windows1252,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ConnectionTerminalBackspaceSequence {
    Delete,
    ControlH,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ConnectionTerminalDeleteSequence {
    Csi3Tilde,
    Delete,
    ControlH,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ConnectionTerminalSessionLogPolicy {
    #[default]
    Inherit,
    Automatic,
    // Manual keeps the terminal action available without starting a log on connect.
    Manual,
    Disabled,
}

impl ConnectionTerminalSessionLogPolicy {
    fn is_inherit(&self) -> bool {
        *self == Self::Inherit
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ConnectionTerminalBellPolicy {
    #[default]
    Inherit,
    Silent,
    TabHighlight,
    SoftFlash,
    EdgeGlow,
    CursorPulse,
    HeaderStrip,
}

impl ConnectionTerminalBellPolicy {
    fn is_inherit(&self) -> bool {
        *self == Self::Inherit
    }
}

pub const DEFAULT_TERMINAL_TYPE: &str = "xterm-256color";

/// Validates an out-of-band TERM name sent during SSH, Telnet, Local, Container, or ET setup.
pub fn is_valid_terminal_type(term: &str) -> bool {
    !term.is_empty()
        && term.len() <= 128
        && term
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"+._-".contains(&b))
}

/// Trims and validates a TERM name, returning None for empty or invalid values.
pub fn normalize_terminal_type(raw: Option<&str>) -> Option<String> {
    let trimmed = raw?.trim();
    is_valid_terminal_type(trimmed).then(|| trimmed.to_owned())
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ConnectionTerminalEmulationMode {
    Xterm,
    Vt320,
    Vt220,
    Vt100,
    Vt52,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionTerminalOptions {
    /// Out-of-band TERM name requested when starting SSH, Local, Telnet, Container, or ET sessions.
    /// For SSH profiles, the canonical serialized field remains `ConnectionOptions::term_type`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub term_type: Option<String>,
    /// Local DEC/xterm emulation profile applied to the terminal state machine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emulation_mode: Option<ConnectionTerminalEmulationMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub encoding: Option<ConnectionTerminalEncoding>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backspace_sequence: Option<ConnectionTerminalBackspaceSequence>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delete_sequence: Option<ConnectionTerminalDeleteSequence>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub semantic_scheme: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub highlight_rule_set: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "ConnectionTerminalSessionLogPolicy::is_inherit"
    )]
    pub session_log_policy: ConnectionTerminalSessionLogPolicy,
    #[serde(
        default,
        skip_serializing_if = "ConnectionTerminalBellPolicy::is_inherit"
    )]
    pub bell_policy: ConnectionTerminalBellPolicy,
}

impl ConnectionOptions {
    pub fn ssh_terminal(&self) -> ConnectionTerminalOptions {
        let mut terminal = self.terminal.clone();
        if terminal.term_type.is_none() {
            terminal.term_type.clone_from(&self.term_type);
        }
        terminal
    }
}

impl ConnectionTerminalOptions {
    pub fn inherits_application_defaults(&self) -> bool {
        self.term_type
            .as_deref()
            .is_none_or(|value| value.trim().is_empty())
            && self.emulation_mode.is_none()
            && self.encoding.is_none()
            && self.backspace_sequence.is_none()
            && self.delete_sequence.is_none()
            && self.semantic_scheme.is_none()
            && self.highlight_rule_set.is_none()
            && self.session_log_policy == ConnectionTerminalSessionLogPolicy::Inherit
            && self.bell_policy == ConnectionTerminalBellPolicy::Inherit
    }

    pub fn normalize(&mut self) {
        self.term_type = normalize_terminal_type(self.term_type.as_deref());
    }
}

pub const DEFAULT_X11_UNTRUSTED_TIMEOUT_SECONDS: u32 = 20 * 60;
pub const DEFAULT_SSH_CONNECT_TIMEOUT_SECONDS: u64 = 30;
pub const DEFAULT_SSH_KEEP_ALIVE_INTERVAL_SECONDS: u32 = 30;
pub const DEFAULT_SSH_KEEP_ALIVE_COUNT_MAX: u32 = 3;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConnectionX11ForwardingMode {
    #[default]
    Untrusted,
    Trusted,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ConnectionX11ForwardingOptions {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub mode: ConnectionX11ForwardingMode,
    #[serde(default = "default_x11_untrusted_timeout_seconds")]
    pub untrusted_timeout_seconds: u32,
}

impl ConnectionX11ForwardingOptions {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

impl Default for ConnectionX11ForwardingOptions {
    fn default() -> Self {
        Self {
            enabled: false,
            mode: ConnectionX11ForwardingMode::Untrusted,
            untrusted_timeout_seconds: DEFAULT_X11_UNTRUSTED_TIMEOUT_SECONDS,
        }
    }
}

fn default_x11_untrusted_timeout_seconds() -> u32 {
    DEFAULT_X11_UNTRUSTED_TIMEOUT_SECONDS
}

pub const MAX_SSH_ALGORITHMS_PER_CATEGORY: usize = 64;
pub const MAX_SSH_ALGORITHM_NAME_BYTES: usize = 128;

/// Ordered SSH algorithm overrides for one endpoint.
///
/// Empty categories inherit the effective OxideTerm preset. Non-empty categories
/// replace that preset category in negotiation order.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct SshAlgorithmPreferences {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kex: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub host_key: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cipher: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mac: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub compression: Vec<String>,
}

impl SshAlgorithmPreferences {
    pub fn is_default(&self) -> bool {
        self.kex.is_empty()
            && self.host_key.is_empty()
            && self.cipher.is_empty()
            && self.mac.is_empty()
            && self.compression.is_empty()
    }

    pub fn validate(&self) -> Result<()> {
        for (category, algorithms) in [
            ("KEX", self.kex.as_slice()),
            ("host key", self.host_key.as_slice()),
            ("cipher", self.cipher.as_slice()),
            ("MAC", self.mac.as_slice()),
            ("compression", self.compression.as_slice()),
        ] {
            if algorithms.len() > MAX_SSH_ALGORITHMS_PER_CATEGORY {
                bail!("Too many SSH {category} algorithms");
            }
            let mut unique = std::collections::HashSet::with_capacity(algorithms.len());
            for algorithm in algorithms {
                if algorithm.is_empty()
                    || algorithm.len() > MAX_SSH_ALGORITHM_NAME_BYTES
                    || algorithm
                        .bytes()
                        .any(|byte| byte == b',' || byte.is_ascii_whitespace())
                {
                    bail!("Invalid SSH {category} algorithm name");
                }
                if !unique.insert(algorithm) {
                    bail!("Duplicate SSH {category} algorithm");
                }
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ConnectionSshTools {
    #[serde(default = "default_true", skip_serializing_if = "is_true")]
    pub sftp: bool,
    #[serde(default = "default_true", skip_serializing_if = "is_true")]
    pub ide: bool,
    #[serde(default = "default_true", skip_serializing_if = "is_true")]
    pub port_forwarding: bool,
    #[serde(default = "default_true", skip_serializing_if = "is_true")]
    pub drill_down: bool,
    #[serde(default = "default_true", skip_serializing_if = "is_true")]
    pub host_tools: bool,
}

impl Default for ConnectionSshTools {
    fn default() -> Self {
        Self {
            sftp: true,
            ide: true,
            port_forwarding: true,
            drill_down: true,
            host_tools: true,
        }
    }
}

impl ConnectionSshTools {
    /// Keep the user's choices intact when switching back to a multiplexed connection.
    pub fn for_channel_strategy(mut self, strategy: SshChannelStrategy) -> Self {
        if strategy.requires_dedicated_consumers() {
            self.ide = false;
            self.port_forwarding = false;
            self.host_tools = false;
        }
        self
    }

    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub fn disabled_count(&self) -> usize {
        [
            self.sftp,
            self.ide,
            self.port_forwarding,
            self.drill_down,
            self.host_tools,
        ]
        .into_iter()
        .filter(|enabled| !enabled)
        .count()
    }
}

#[derive(Clone, Default, PartialEq, Eq)]
pub struct LoginActions {
    pub enabled: bool,
    pub timeout_secs: u64,
    pub steps: Vec<LoginStep>,
}

#[derive(Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct LoginStep {
    pub expect: String,
    pub regex: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous: Option<oxideterm_terminal_triggers::PreviousMatch>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub template: bool,
    pub text: String,
    pub credential_id: Option<String>,
    pub enter: bool,
}

// Older readers must see a disabled, empty plan, even when only one step needs new semantics.
impl Serialize for LoginActions {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let guarded = self
            .steps
            .iter()
            .any(|step| step.template || step.previous.is_some());
        let mut wire = serializer.serialize_struct("LoginActions", if guarded { 4 } else { 3 })?;
        wire.serialize_field("enabled", &(self.enabled && !guarded))?;
        wire.serialize_field("timeout_secs", &self.timeout_secs)?;
        wire.serialize_field(
            "steps",
            if guarded {
                &[] as &[LoginStep]
            } else {
                &self.steps
            },
        )?;
        if guarded {
            wire.serialize_field("guarded", &(self.enabled, &self.steps))?;
        }
        wire.end()
    }
}

impl<'de> Deserialize<'de> for LoginActions {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct Wire {
            enabled: bool,
            timeout_secs: u64,
            steps: Vec<LoginStep>,
            guarded: Option<(bool, Vec<LoginStep>)>,
        }
        let wire = Wire::deserialize(deserializer)?;
        let (enabled, steps) = wire.guarded.unwrap_or((wire.enabled, wire.steps));
        Ok(Self {
            enabled,
            timeout_secs: wire.timeout_secs,
            steps,
        })
    }
}

impl std::fmt::Debug for LoginActions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LoginActions")
            .field("enabled", &self.enabled)
            .field("steps", &self.steps.len())
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ConnectionOptions {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ssh_config_auth: Option<Box<crate::SshImportPolicy>>,
    /// Local only: an imported or synchronized profile cannot authorize terminal input.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub login_actions: Option<LoginActions>,
    #[serde(default, skip_serializing_if = "ConnectionSshTools::is_default")]
    pub ssh_tools: ConnectionSshTools,
    #[serde(
        default,
        skip_serializing_if = "oxideterm_settings::HostToolOverrides::is_empty"
    )]
    pub host_tool_overrides: oxideterm_settings::HostToolOverrides,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub totp_credential_id: Option<String>,
    /// Overrides the SSH TCP and protocol-handshake timeout for this host.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connect_timeout_seconds: Option<u64>,
    #[serde(default)]
    pub keep_alive_interval: u32,
    /// Overrides the maximum missed keepalive probes before disconnecting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keep_alive_count_max: Option<u32>,
    #[serde(default)]
    pub compression: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub jump_host: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub term_type: Option<String>,
    #[serde(default)]
    pub agent_forwarding: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identity_agent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_forwarding_socket: Option<String>,
    #[serde(default)]
    pub legacy_ssh_compatibility: bool,
    #[serde(default)]
    pub ssh_algorithms: SshAlgorithmPreferences,
    /// Some SSH servers require a new authentication exchange for every terminal.
    #[serde(default, skip_serializing_if = "is_false")]
    pub dedicated_new_terminal_connection: bool,
    /// Open SFTP alongside the terminal when this connection is opened.
    #[serde(default, skip_serializing_if = "is_false")]
    pub open_sftp_on_connect: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub disable_sftp_on_connect: bool,
    /// Single-channel appliances require every concurrent consumer to use its own transport.
    #[serde(default, skip_serializing_if = "SshChannelStrategy::is_default")]
    pub ssh_channel_strategy: SshChannelStrategy,
    /// X11 stores only portable policy; local display and cookies are resolved per shell.
    #[serde(
        default,
        skip_serializing_if = "ConnectionX11ForwardingOptions::is_default"
    )]
    pub x11_forwarding: ConnectionX11ForwardingOptions,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub post_connect_command: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_project_directory: Option<String>,
    /// Local command that must succeed before this profile opens a transport.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pre_connect_command: Option<String>,
    /// Suppresses the hidden post-connect OS, shell, and home environment probe.
    #[serde(default, skip_serializing_if = "is_false")]
    pub disable_remote_env_detection: bool,
    /// Terminal protocol behavior is host-specific; absent values inherit the
    /// application defaults so existing saved connections remain compatible.
    #[serde(
        default,
        skip_serializing_if = "ConnectionTerminalOptions::inherits_application_defaults"
    )]
    pub terminal: ConnectionTerminalOptions,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SshChannelStrategy {
    #[default]
    Multiplexed,
    DedicatedPerConsumer,
}

impl SshChannelStrategy {
    pub fn is_default(value: &Self) -> bool {
        matches!(value, Self::Multiplexed)
    }

    pub fn requires_dedicated_consumers(self) -> bool {
        matches!(self, Self::DedicatedPerConsumer)
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ConnectionSftpOnConnectPolicy {
    #[default]
    Inherit,
    Enabled,
    Disabled,
}

impl ConnectionSftpOnConnectPolicy {
    pub fn from_flags(open: bool, disable: bool) -> Self {
        if open {
            Self::Enabled
        } else if disable {
            Self::Disabled
        } else {
            Self::Inherit
        }
    }

    pub fn resolve(self, global_default: bool) -> bool {
        match self {
            Self::Inherit => global_default,
            Self::Enabled => true,
            Self::Disabled => false,
        }
    }
}

impl ConnectionOptions {
    pub fn available_ssh_tools(&self) -> ConnectionSshTools {
        self.ssh_tools
            .for_channel_strategy(self.ssh_channel_strategy)
    }

    pub fn sftp_on_connect_policy(&self) -> ConnectionSftpOnConnectPolicy {
        ConnectionSftpOnConnectPolicy::from_flags(
            self.open_sftp_on_connect,
            self.disable_sftp_on_connect,
        )
    }

    pub fn set_sftp_on_connect_policy(&mut self, policy: ConnectionSftpOnConnectPolicy) {
        self.open_sftp_on_connect = policy == ConnectionSftpOnConnectPolicy::Enabled;
        self.disable_sftp_on_connect = policy == ConnectionSftpOnConnectPolicy::Disabled;
    }

    pub fn resolves_open_sftp_on_connect(&self, global_default: bool) -> bool {
        self.ssh_tools.sftp && self.sftp_on_connect_policy().resolve(global_default)
    }

    pub fn effective_connect_timeout_seconds(&self) -> u64 {
        self.connect_timeout_seconds
            .filter(|seconds| *seconds > 0)
            .unwrap_or(DEFAULT_SSH_CONNECT_TIMEOUT_SECONDS)
    }

    pub fn effective_keep_alive_interval_seconds(&self) -> u32 {
        if self.keep_alive_interval > 0 {
            self.keep_alive_interval
        } else {
            DEFAULT_SSH_KEEP_ALIVE_INTERVAL_SECONDS
        }
    }

    pub fn effective_keep_alive_count_max(&self) -> u32 {
        self.keep_alive_count_max
            .filter(|count| *count > 0)
            .unwrap_or(DEFAULT_SSH_KEEP_ALIVE_COUNT_MAX)
    }

    /// Resolves effective SSH algorithm preferences, translating the legacy
    /// `compression` flag into a delayed-compression offer only when the
    /// explicit compression algorithm list is unset.
    pub fn effective_ssh_algorithms(&self) -> SshAlgorithmPreferences {
        let mut algorithms = self.ssh_algorithms.clone();
        if algorithms.compression.is_empty() && self.compression {
            algorithms.compression = vec![
                "zlib@openssh.com".to_string(),
                "zlib".to_string(),
                "none".to_string(),
            ];
        }
        algorithms
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SavedProxyHop {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub saved_connection_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub totp_credential_id: Option<String>,
    pub host: String,
    #[serde(default = "default_port")]
    pub port: u16,
    pub username: String,
    pub auth: SavedAuth,
    #[serde(default)]
    pub agent_forwarding: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identity_agent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_forwarding_socket: Option<String>,
    #[serde(default)]
    pub legacy_ssh_compatibility: bool,
    #[serde(default)]
    pub ssh_algorithms: SshAlgorithmPreferences,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SavedUpstreamProxyProtocol {
    Socks5,
    HttpConnect,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
#[derive(Default)]
pub enum SavedUpstreamProxyAuth {
    #[default]
    None,
    Password {
        username: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        keychain_id: Option<String>,
        #[serde(default, rename = "password", skip_serializing)]
        plaintext_password: Option<SecretString>,
    },
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedUpstreamProxyConfig {
    pub protocol: SavedUpstreamProxyProtocol,
    pub host: String,
    pub port: u16,
    #[serde(default)]
    pub auth: SavedUpstreamProxyAuth,
    #[serde(default = "default_proxy_remote_dns")]
    pub remote_dns: bool,
    #[serde(default)]
    pub no_proxy: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
#[derive(Default)]
pub enum SavedUpstreamProxyPolicy {
    #[default]
    UseGlobal,
    Direct,
    Custom {
        proxy: SavedUpstreamProxyConfig,
    },
}

impl SavedUpstreamProxyPolicy {
    pub fn is_use_global(&self) -> bool {
        matches!(self, Self::UseGlobal)
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct SavedProxyCommand {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keychain_id: Option<String>,
    #[serde(skip)]
    pub plaintext_command: Option<SecretString>,
}

impl fmt::Debug for SavedProxyCommand {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SavedProxyCommand")
            .field("keychain_id", &self.keychain_id)
            .field(
                "plaintext_command",
                &self.plaintext_command.as_ref().map(|_| "[redacted secret]"),
            )
            .finish()
    }
}

/// Classifies the terminal prompt this credential answers. The response mode
/// is independent: a sudo prompt may demand a password, a password and a
/// separate verification code, or both values in one response.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PrivilegePromptType {
    Sudo,
    Su,
    Custom,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PrivilegeResponseMode {
    /// Send the stored secret and press Enter.
    #[default]
    PasswordOnly,
    /// Send the stored secret, then answer a second prompt with a TOTP code.
    PasswordThenTotp,
    /// Append the current TOTP code to the stored secret in one response.
    PasswordWithTotp,
}

impl PrivilegeResponseMode {
    /// Both TOTP modes need a bound verification-code credential.
    pub fn uses_totp(self) -> bool {
        !matches!(self, Self::PasswordOnly)
    }

    /// Only the separate-input flow observes a second terminal prompt.
    pub fn waits_for_totp(self) -> bool {
        matches!(self, Self::PasswordThenTotp)
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct SavedPrivilegeCredential {
    pub id: String,
    pub connection_id: String,
    pub label: String,
    pub prompt_type: PrivilegePromptType,
    pub response_mode: PrivilegeResponseMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username_hint: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub prompt_patterns: Vec<String>,
    /// SSH-common credentials can target a host group without becoming a
    /// connection-specific credential. Empty means every SSH host.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub host_patterns: Vec<String>,
    /// Text fragments that identify the second prompt in a two-stage
    /// authentication credential.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub second_factor_patterns: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub second_factor_user_hint: Option<String>,
    /// Optional second-factor seed used after a successful password prompt.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub totp_credential_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keychain_id: Option<String>,
    #[serde(default, skip)]
    pub plaintext_secret: Option<SecretString>,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_true")]
    pub require_click_to_send: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// Pre-split credential shape. Existing installations may still carry it in
/// `connections.json`, so reading the old kind must not prevent startup.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum LegacyPrivilegeCredentialKind {
    SudoPassword,
    SuPassword,
    CustomPrompt,
    #[serde(alias = "two_stage_authentication")]
    TwoStageSeparateInput,
    TwoStageCombinedInput,
}

impl LegacyPrivilegeCredentialKind {
    pub(crate) fn into_parts(self) -> (PrivilegePromptType, PrivilegeResponseMode) {
        match self {
            Self::SudoPassword => (
                PrivilegePromptType::Sudo,
                PrivilegeResponseMode::PasswordOnly,
            ),
            Self::SuPassword => (PrivilegePromptType::Su, PrivilegeResponseMode::PasswordOnly),
            // Old two-stage credentials carried only prompt fragments, so
            // Custom preserves their original first-stage matching behavior.
            Self::CustomPrompt => (
                PrivilegePromptType::Custom,
                PrivilegeResponseMode::PasswordOnly,
            ),
            Self::TwoStageSeparateInput => (
                PrivilegePromptType::Custom,
                PrivilegeResponseMode::PasswordThenTotp,
            ),
            Self::TwoStageCombinedInput => (
                PrivilegePromptType::Custom,
                PrivilegeResponseMode::PasswordWithTotp,
            ),
        }
    }
}

#[derive(Deserialize)]
struct SavedPrivilegeCredentialWire {
    id: String,
    connection_id: String,
    label: String,
    #[serde(default)]
    prompt_type: Option<PrivilegePromptType>,
    #[serde(default)]
    response_mode: Option<PrivilegeResponseMode>,
    #[serde(default)]
    kind: Option<LegacyPrivilegeCredentialKind>,
    #[serde(default)]
    username_hint: Option<String>,
    #[serde(default)]
    prompt_patterns: Vec<String>,
    #[serde(default)]
    host_patterns: Option<Vec<String>>,
    #[serde(default)]
    second_factor_patterns: Vec<String>,
    #[serde(default)]
    second_factor_user_hint: Option<String>,
    #[serde(default)]
    totp_credential_id: Option<String>,
    #[serde(default)]
    keychain_id: Option<String>,
    #[serde(default = "default_true")]
    enabled: bool,
    #[serde(default = "default_true")]
    require_click_to_send: bool,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

impl<'de> Deserialize<'de> for SavedPrivilegeCredential {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        use serde::de::Error as _;

        let wire = SavedPrivilegeCredentialWire::deserialize(deserializer)?;
        let legacy = wire.kind.map(LegacyPrivilegeCredentialKind::into_parts);
        let prompt_type = wire
            .prompt_type
            .or_else(|| legacy.map(|(prompt_type, _)| prompt_type))
            .ok_or_else(|| D::Error::missing_field("prompt_type"))?;
        // A credential that already identifies its prompt but predates the
        // split answered with a password only.
        let response_mode = wire
            .response_mode
            .or_else(|| legacy.map(|(_, response_mode)| response_mode))
            .unwrap_or_default();
        // Configurations written before host patterns existed applied every
        // shared credential to every SSH host. Materialize that as `*` so a
        // sync round-trip does not downgrade automatic fill to click-only.
        let host_patterns = wire.host_patterns.unwrap_or_else(|| {
            if wire.connection_id == SSH_COMMON_PRIVILEGE_SCOPE_ID {
                vec!["*".to_string()]
            } else {
                Vec::new()
            }
        });
        Ok(Self {
            id: wire.id,
            connection_id: wire.connection_id,
            label: wire.label,
            prompt_type,
            response_mode,
            username_hint: wire.username_hint,
            prompt_patterns: wire.prompt_patterns,
            host_patterns,
            second_factor_patterns: wire.second_factor_patterns,
            second_factor_user_hint: wire.second_factor_user_hint,
            totp_credential_id: wire.totp_credential_id,
            keychain_id: wire.keychain_id,
            plaintext_secret: None,
            enabled: wire.enabled,
            require_click_to_send: wire.require_click_to_send,
            created_at: wire.created_at,
            updated_at: wire.updated_at,
        })
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProxyHopInfo {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub saved_connection_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shared_credential_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub totp_credential_id: Option<String>,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub auth_type: AuthType,
    #[serde(default, skip_serializing_if = "is_false")]
    pub empty_password: bool,
    pub key_path: Option<String>,
    pub cert_path: Option<String>,
    pub managed_key_id: Option<String>,
    pub managed_key_name: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub gssapi_authentication: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gssapi_server_identity: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub gssapi_delegate_credentials: bool,
    pub agent_forwarding: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identity_agent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_forwarding_socket: Option<String>,
    pub legacy_ssh_compatibility: bool,
    #[serde(default)]
    pub ssh_algorithms: SshAlgorithmPreferences,
}

impl From<&SavedProxyHop> for ProxyHopInfo {
    fn from(hop: &SavedProxyHop) -> Self {
        Self {
            saved_connection_id: hop.saved_connection_id.clone(),
            totp_credential_id: hop.totp_credential_id.clone(),
            host: hop.host.clone(),
            port: hop.port,
            username: hop.username.clone(),
            shared_credential_id: hop.auth.shared_credential_id().map(str::to_owned),
            auth_type: hop.auth.auth_type(),
            empty_password: hop.auth.uses_empty_password(),
            key_path: hop.auth.key_path().map(ToOwned::to_owned),
            cert_path: hop.auth.cert_path().map(ToOwned::to_owned),
            managed_key_id: hop.auth.managed_key_id().map(ToOwned::to_owned),
            managed_key_name: None,
            gssapi_authentication: hop.auth.gssapi_options().is_some(),
            gssapi_server_identity: hop
                .auth
                .gssapi_options()
                .and_then(|(identity, _)| identity.map(ToOwned::to_owned)),
            gssapi_delegate_credentials: hop
                .auth
                .gssapi_options()
                .is_some_and(|(_, delegate)| delegate),
            agent_forwarding: hop.agent_forwarding,
            identity_agent: hop.identity_agent.clone(),
            agent_forwarding_socket: hop.agent_forwarding_socket.clone(),
            legacy_ssh_compatibility: hop.legacy_ssh_compatibility,
            ssh_algorithms: hop.ssh_algorithms.clone(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SavedConnection {
    pub id: String,
    #[serde(default = "default_config_version")]
    pub version: u32,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// Free-form user metadata. UI copy warns against storing credentials here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    pub host: String,
    #[serde(default = "default_port")]
    pub port: u16,
    pub username: String,
    pub auth: SavedAuth,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub proxy_chain: Vec<SavedProxyHop>,
    #[serde(
        default,
        skip_serializing_if = "SavedUpstreamProxyPolicy::is_use_global"
    )]
    pub upstream_proxy: SavedUpstreamProxyPolicy,
    /// Manual ProxyCommand text stays in the protected store; metadata keeps only its reference.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxy_command: Option<SavedProxyCommand>,
    #[serde(default)]
    pub options: ConnectionOptions,
    pub created_at: DateTime<Utc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_used_at: Option<DateTime<Utc>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<DateTime<Utc>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon_background_color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub post_connect_command: Option<String>,
    /// Privilege helper metadata is persisted with the connection, but the
    /// secret value lives only in the dedicated keychain namespace.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub privilege_credentials: Vec<SavedPrivilegeCredential>,
}

fn default_port() -> u16 {
    22
}

fn default_true() -> bool {
    true
}

fn default_proxy_remote_dns() -> bool {
    true
}

fn default_config_version() -> u32 {
    CONFIG_VERSION
}

fn default_ssh_connect_timeout_seconds() -> u64 {
    DEFAULT_SSH_CONNECT_TIMEOUT_SECONDS
}

fn is_default_ssh_connect_timeout_seconds(value: &u64) -> bool {
    *value == DEFAULT_SSH_CONNECT_TIMEOUT_SECONDS
}

impl SavedConnection {
    pub fn profile_revision(&self) -> DateTime<Utc> {
        self.updated_at.unwrap_or(self.created_at)
    }

    pub fn touch(&mut self) {
        let now = Utc::now();
        self.last_used_at = Some(now);
        self.updated_at = Some(now);
    }

    pub fn post_connect_command(&self) -> Option<&str> {
        self.post_connect_command
            .as_deref()
            .or(self.options.post_connect_command.as_deref())
    }

    pub fn default_project_directory(&self) -> Option<&str> {
        self.options.default_project_directory.as_deref()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ConnectionInfo {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shared_credential_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub totp_credential_id: Option<String>,
    pub id: String,
    pub name: String,
    pub group: Option<String>,
    /// Free-form user metadata. It is intentionally excluded from connection search.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub auth_type: AuthType,
    #[serde(default, skip_serializing_if = "is_false")]
    pub empty_password: bool,
    pub key_path: Option<String>,
    pub cert_path: Option<String>,
    pub managed_key_id: Option<String>,
    pub managed_key_name: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub gssapi_authentication: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gssapi_server_identity: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub gssapi_delegate_credentials: bool,
    pub proxy_chain: Vec<ProxyHopInfo>,
    pub upstream_proxy: SavedUpstreamProxyPolicy,
    pub created_at: String,
    pub last_used_at: Option<String>,
    pub color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon_background_color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    pub tags: Vec<String>,
    pub agent_forwarding: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identity_agent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_forwarding_socket: Option<String>,
    pub legacy_ssh_compatibility: bool,
    #[serde(default)]
    pub ssh_algorithms: SshAlgorithmPreferences,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub post_connect_command: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_project_directory: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pre_connect_command: Option<String>,
}

impl ConnectionInfo {
    pub fn matches_search_query(&self, query: &str) -> bool {
        let port = self.port.to_string();
        crate::pinyin::matches_search_fields(
            self.display_search_fields().chain([
                self.host.as_str(),
                port.as_str(),
                self.username.as_str(),
            ]),
            query,
        )
    }

    fn display_search_fields(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.name.as_str())
            .chain(self.group.as_deref())
            .chain(self.tags.iter().map(String::as_str))
    }

    pub fn search_text(&self) -> String {
        let mut text = self.raw_search_text();
        crate::pinyin::append_pinyin_search_channels(&mut text, self.display_search_fields());
        text
    }

    /// Catalog rows keep their own index separate from literal matches.
    pub fn raw_search_text(&self) -> String {
        format!(
            "{}\n{}\n{}\n{}\n{}\n{}",
            self.name,
            self.host,
            self.port,
            self.username,
            self.group.as_deref().unwrap_or_default(),
            self.tags.join(" ")
        )
    }
}

#[derive(Clone)]
pub struct SavePrivilegeCredentialRequest {
    pub connection_id: String,
    pub credential_id: Option<String>,
    pub label: String,
    pub prompt_type: PrivilegePromptType,
    pub response_mode: PrivilegeResponseMode,
    pub username_hint: Option<String>,
    pub prompt_patterns: Vec<String>,
    pub host_patterns: Vec<String>,
    pub second_factor_patterns: Vec<String>,
    pub second_factor_user_hint: Option<String>,
    pub totp_credential_id: Option<String>,
    /// UI drafts become SecretString at the store boundary. The value is stored
    /// in keychain and never serialized into SavedConnection.
    pub secret: Option<SecretString>,
    pub enabled: bool,
    pub require_click_to_send: bool,
}

impl fmt::Debug for SavePrivilegeCredentialRequest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        // This request crosses the UI-to-store secret boundary. Keep Debug
        // useful for metadata while never depending on SecretString internals
        // to redact the cleartext privilege credential.
        formatter
            .debug_struct("SavePrivilegeCredentialRequest")
            .field("connection_id", &self.connection_id)
            .field("credential_id", &self.credential_id)
            .field("label", &self.label)
            .field("prompt_type", &self.prompt_type)
            .field("response_mode", &self.response_mode)
            .field("username_hint", &self.username_hint)
            .field("prompt_patterns", &self.prompt_patterns)
            .field("host_patterns", &self.host_patterns)
            .field("second_factor_patterns", &self.second_factor_patterns)
            .field("second_factor_user_hint", &self.second_factor_user_hint)
            .field("totp_credential_id", &self.totp_credential_id)
            .field("secret", &self.secret.as_ref().map(|_| "[redacted secret]"))
            .field("enabled", &self.enabled)
            .field("require_click_to_send", &self.require_click_to_send)
            .finish()
    }
}

impl From<&SavedConnection> for ConnectionInfo {
    fn from(conn: &SavedConnection) -> Self {
        Self {
            totp_credential_id: conn.options.totp_credential_id.clone(),
            id: conn.id.clone(),
            name: conn.name.clone(),
            group: conn.group.clone(),
            notes: conn.notes.clone(),
            host: conn.host.clone(),
            port: conn.port,
            username: conn.username.clone(),
            shared_credential_id: conn.auth.shared_credential_id().map(str::to_owned),
            auth_type: conn.auth.auth_type(),
            empty_password: conn.auth.uses_empty_password(),
            key_path: conn.auth.key_path().map(ToOwned::to_owned),
            cert_path: conn.auth.cert_path().map(ToOwned::to_owned),
            managed_key_id: conn.auth.managed_key_id().map(ToOwned::to_owned),
            managed_key_name: None,
            gssapi_authentication: conn.auth.gssapi_options().is_some(),
            gssapi_server_identity: conn
                .auth
                .gssapi_options()
                .and_then(|(identity, _)| identity.map(ToOwned::to_owned)),
            gssapi_delegate_credentials: conn
                .auth
                .gssapi_options()
                .is_some_and(|(_, delegate)| delegate),
            proxy_chain: conn.proxy_chain.iter().map(ProxyHopInfo::from).collect(),
            upstream_proxy: conn.upstream_proxy.clone(),
            created_at: conn.created_at.to_rfc3339(),
            last_used_at: conn.last_used_at.map(|time| time.to_rfc3339()),
            color: conn.color.clone(),
            icon_background_color: conn.icon_background_color.clone(),
            icon: conn.icon.clone(),
            tags: conn.tags.clone(),
            agent_forwarding: conn.options.agent_forwarding,
            identity_agent: conn.options.identity_agent.clone(),
            agent_forwarding_socket: conn.options.agent_forwarding_socket.clone(),
            legacy_ssh_compatibility: conn.options.legacy_ssh_compatibility,
            ssh_algorithms: conn.options.ssh_algorithms.clone(),
            post_connect_command: conn.post_connect_command().map(ToOwned::to_owned),
            default_project_directory: conn.default_project_directory().map(ToOwned::to_owned),
            pre_connect_command: conn.options.pre_connect_command.clone(),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SerialParity {
    None,
    Odd,
    Even,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SerialFlowControl {
    None,
    Software,
    Hardware,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SerialLineEnding {
    Lf,
    #[serde(rename = "crlf")]
    CrLf,
    Cr,
    #[default]
    None,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SerialSendMode {
    #[default]
    Text,
    Hex,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SerialDisplayMode {
    #[default]
    Text,
    Hex,
    Mixed,
}

/// A reusable launch configuration, independent of any running PTY.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct LocalTerminalProfile {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon_background_color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shell_id: Option<String>,
    /// Optional custom executable path or command name; overrides `shell_id` when set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub executable: Option<String>,
    /// Optional startup arguments passed directly as argv without a shell wrapper.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    /// Local command that must succeed before the PTY starts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pre_connect_command: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "ConnectionTerminalOptions::inherits_application_defaults"
    )]
    pub terminal: ConnectionTerminalOptions,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_used_at: Option<DateTime<Utc>>,
}

#[derive(Clone, Debug, Default)]
pub struct SaveLocalTerminalProfileRequest {
    pub id: Option<String>,
    pub name: String,
    pub group: Option<String>,
    pub icon: Option<String>,
    pub color: Option<String>,
    pub icon_background_color: Option<String>,
    pub shell_id: Option<String>,
    pub executable: Option<String>,
    pub args: Vec<String>,
    pub cwd: Option<String>,
    pub pre_connect_command: Option<String>,
    pub terminal: ConnectionTerminalOptions,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct SerialProfile {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// Free-form user metadata. UI copy warns against storing credentials here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon_background_color: Option<String>,
    pub port_path: String,
    pub baud_rate: u32,
    pub data_bits: u8,
    pub stop_bits: u8,
    pub parity: SerialParity,
    pub flow_control: SerialFlowControl,
    #[serde(default)]
    pub input_line_ending: SerialLineEnding,
    #[serde(default)]
    pub output_line_ending: SerialLineEnding,
    #[serde(
        default,
        skip_serializing_if = "ConnectionTerminalOptions::inherits_application_defaults"
    )]
    pub terminal: ConnectionTerminalOptions,
    /// Local command that must succeed before this profile opens its transport.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pre_connect_command: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub connect_on_open: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_used_at: Option<DateTime<Utc>>,
}

#[derive(Clone, Debug, Default)]
pub struct SaveSerialProfileRequest {
    pub id: Option<String>,
    pub name: String,
    pub group: Option<String>,
    pub notes: Option<String>,
    pub icon: Option<String>,
    pub color: Option<String>,
    pub icon_background_color: Option<String>,
    pub port_path: String,
    pub baud_rate: Option<u32>,
    pub data_bits: Option<u8>,
    pub stop_bits: Option<u8>,
    pub parity: Option<SerialParity>,
    pub flow_control: Option<SerialFlowControl>,
    pub input_line_ending: Option<SerialLineEnding>,
    pub output_line_ending: Option<SerialLineEnding>,
    pub terminal: ConnectionTerminalOptions,
    pub pre_connect_command: Option<String>,
    pub connect_on_open: Option<bool>,
}

fn default_sqlite_read_only() -> bool {
    true
}

/// Persisted local SQLite database connection profile.
///
/// Carries no credentials; access is governed by local filesystem permissions.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct SqliteProfile {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    pub path: String,
    #[serde(default = "default_sqlite_read_only")]
    pub read_only: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon_background_color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_used_at: Option<DateTime<Utc>>,
}

impl SqliteProfile {
    pub fn new(name: impl Into<String>, path: impl Into<String>, read_only: bool) -> Self {
        let now = Utc::now();
        Self {
            id: Uuid::new_v4().to_string(),
            name: name.into(),
            group: None,
            path: path.into(),
            read_only,
            icon: None,
            color: None,
            icon_background_color: None,
            notes: None,
            tags: Vec::new(),
            created_at: now,
            updated_at: now,
            last_used_at: None,
        }
    }

    pub fn validate(&self) -> Result<()> {
        if self.name.trim().is_empty() {
            bail!("SQLite connection name cannot be empty");
        }
        if self.path.trim().is_empty() {
            bail!("SQLite database path cannot be empty");
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SaveSqliteProfileRequest {
    pub id: Option<String>,
    pub name: String,
    pub group: Option<String>,
    pub path: String,
    pub read_only: bool,
    pub icon: Option<String>,
    pub color: Option<String>,
    pub icon_background_color: Option<String>,
    pub notes: Option<String>,
    pub tags: Vec<String>,
}

/// Persisted container launch profile. Addresses the container by name (plus
/// namespace for kube) instead of the volatile container id, so a recreated
/// container keeps its profile working; the opener resolves the current id.
/// Carries no credentials: engine access is granted by the local socket or
/// kubeconfig, never by stored secrets.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ContainerProfile {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// Free-form user metadata. UI copy warns against storing credentials here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon_background_color: Option<String>,
    pub engine: oxideterm_docker::EngineTarget,
    /// Primary match key on open: Docker container name or kube pod name.
    pub container_name: String,
    /// Kube only: namespace the pod lives in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub namespace: Option<String>,
    /// Kube only: target container inside a multi-container pod.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pod_container: Option<String>,
    /// Docker/Podman only: optional exec user (`-u`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<String>,
    /// Docker/Podman only: optional exec working directory (`-w`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub working_dir: Option<String>,
    pub launch: oxideterm_docker::ContainerLaunchMode,
    #[serde(
        default,
        skip_serializing_if = "ConnectionTerminalOptions::inherits_application_defaults"
    )]
    pub terminal: ConnectionTerminalOptions,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_used_at: Option<DateTime<Utc>>,
}

impl ContainerProfile {
    pub fn new(
        name: impl Into<String>,
        engine: oxideterm_docker::EngineTarget,
        container_name: impl Into<String>,
        namespace: Option<String>,
        pod_container: Option<String>,
        launch: oxideterm_docker::ContainerLaunchMode,
    ) -> Self {
        let now = Utc::now();
        Self {
            id: Uuid::new_v4().to_string(),
            name: name.into(),
            group: None,
            notes: None,
            icon: None,
            color: None,
            icon_background_color: None,
            engine,
            container_name: container_name.into(),
            namespace,
            pod_container,
            user: None,
            working_dir: None,
            launch,
            terminal: ConnectionTerminalOptions::default(),
            created_at: now,
            updated_at: now,
            last_used_at: None,
        }
    }

    pub fn validate(&self) -> Result<()> {
        if self.id.trim().is_empty() {
            bail!("Container profile id is required");
        }
        if self.name.trim().is_empty() {
            bail!("Container profile name is required");
        }
        if self.container_name.trim().is_empty() {
            bail!("Container profile container name is required");
        }
        if matches!(self.engine, oxideterm_docker::EngineTarget::Kube { .. })
            && self
                .namespace
                .as_deref()
                .is_none_or(|namespace| namespace.trim().is_empty())
        {
            bail!("Kube container profile requires a namespace");
        }
        Ok(())
    }
}

// No Default: engine target and launch mode are mandatory user choices.
#[derive(Clone, Debug)]
pub struct SaveContainerProfileRequest {
    pub id: Option<String>,
    pub name: String,
    pub group: Option<String>,
    pub notes: Option<String>,
    pub icon: Option<String>,
    pub color: Option<String>,
    pub icon_background_color: Option<String>,
    pub engine: oxideterm_docker::EngineTarget,
    pub container_name: String,
    pub namespace: Option<String>,
    pub pod_container: Option<String>,
    pub user: Option<String>,
    pub working_dir: Option<String>,
    pub launch: oxideterm_docker::ContainerLaunchMode,
    pub terminal: ConnectionTerminalOptions,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct BleProfile {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// Free-form user metadata. UI copy warns against storing credentials here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon_background_color: Option<String>,
    /// Adapter controller MAC the caller prefers when multiple Bluetooth
    /// adapters are present. macOS (CoreBluetooth) does not expose a MAC,
    /// so leave this as `None` there; the resolver falls back to the first
    /// available adapter when the preference is absent or unmatched.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adapter_mac: Option<String>,
    /// Peripheral MAC used as the primary match key when the device uses a
    /// public/static address. Leave as `None` for devices that use
    /// resolvable private addresses (RPA): RPA addresses rotate every ~15
    /// minutes, so the resolver falls back to matching by device name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_mac: Option<String>,
    /// Peripheral advertisement name used as the fallback match key when
    /// `device_mac` is absent (macOS, RPA devices) or when the MAC match
    /// fails on the current scan.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_name: Option<String>,
    /// Platform-local peripheral identifier that allows connecting without a
    /// discovery window. On macOS this is the CoreBluetooth identifier UUID
    /// (the only stable identity CoreBluetooth exposes); other platforms
    /// resolve from `device_mac` and leave this as `None`. The value is not
    /// portable across platforms, so sync consumers must treat it as
    /// host-local metadata.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub platform_identifier: Option<String>,
    /// GATT service UUID the terminal protocol (e.g. Nordic UART Service)
    /// runs over. Must be present as a canonical 8-4-4-4-12 hex UUID string.
    pub service_uuid: String,
    #[serde(
        default,
        skip_serializing_if = "ConnectionTerminalOptions::inherits_application_defaults"
    )]
    pub terminal: ConnectionTerminalOptions,
    /// Per-connection runtime options for byte-stream handling (send mode,
    /// display mode, line endings, local echo). Default values mirror the
    /// session's runtime defaults so old profiles deserialize cleanly.
    #[serde(default)]
    pub input_line_ending: SerialLineEnding,
    #[serde(default)]
    pub output_line_ending: SerialLineEnding,
    #[serde(default)]
    pub send_mode: SerialSendMode,
    #[serde(default)]
    pub display_mode: SerialDisplayMode,
    #[serde(default, skip_serializing_if = "is_false")]
    pub local_echo: bool,
    /// Preferred ATT MTU negotiated after connect; `None` keeps the platform
    /// default negotiation. Values outside the BLE spec range are clamped at
    /// the transport boundary.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mtu: Option<u16>,
    /// Prefer the `write-without-response` characteristic for terminal
    /// output; `false` uses the acknowledged WRITE characteristic when the
    /// device exposes one. Defaults to `true` so profiles saved before this
    /// field existed keep the lower-latency behavior.
    #[serde(default = "default_true", skip_serializing_if = "is_true")]
    pub write_without_response: bool,
    /// Local command that must succeed before this profile opens its transport.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pre_connect_command: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub connect_on_open: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_used_at: Option<DateTime<Utc>>,
}

#[derive(Clone, Debug, Default)]
pub struct SaveBleProfileRequest {
    pub id: Option<String>,
    pub name: String,
    pub group: Option<String>,
    pub notes: Option<String>,
    pub icon: Option<String>,
    pub color: Option<String>,
    pub icon_background_color: Option<String>,
    pub adapter_mac: Option<String>,
    pub device_mac: Option<String>,
    pub device_name: Option<String>,
    /// Platform-local peripheral identifier written on macOS; `None` on
    /// platforms that resolve from `device_mac` instead.
    pub platform_identifier: Option<String>,
    pub service_uuid: String,
    pub terminal: ConnectionTerminalOptions,
    pub input_line_ending: Option<SerialLineEnding>,
    pub output_line_ending: Option<SerialLineEnding>,
    pub send_mode: Option<SerialSendMode>,
    pub display_mode: Option<SerialDisplayMode>,
    pub local_echo: Option<bool>,
    /// `None` leaves the stored value untouched; `Some(Some(mtu))` stores a
    /// preferred MTU.
    pub mtu: Option<Option<u16>>,
    pub write_without_response: Option<bool>,
    pub pre_connect_command: Option<String>,
    pub connect_on_open: Option<bool>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct TelnetProfile {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// Free-form user metadata. UI copy warns against storing credentials here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon_background_color: Option<String>,
    pub host: String,
    pub port: u16,
    #[serde(default)]
    pub input_line_ending: SerialLineEnding,
    #[serde(default)]
    pub output_line_ending: SerialLineEnding,
    #[serde(default = "default_telnet_upstream_proxy")]
    pub upstream_proxy: SavedUpstreamProxyPolicy,
    #[serde(
        default,
        skip_serializing_if = "ConnectionTerminalOptions::inherits_application_defaults"
    )]
    pub terminal: ConnectionTerminalOptions,
    /// Local command that must succeed before this profile opens its transport.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pre_connect_command: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub connect_on_open: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_used_at: Option<DateTime<Utc>>,
}

#[derive(Clone, Debug, Default)]
pub struct SaveTelnetProfileRequest {
    pub id: Option<String>,
    pub name: String,
    pub group: Option<String>,
    pub notes: Option<String>,
    pub icon: Option<String>,
    pub color: Option<String>,
    pub icon_background_color: Option<String>,
    pub host: String,
    pub port: u16,
    pub input_line_ending: Option<SerialLineEnding>,
    pub output_line_ending: Option<SerialLineEnding>,
    pub upstream_proxy: Option<SavedUpstreamProxyPolicy>,
    pub terminal: ConnectionTerminalOptions,
    pub pre_connect_command: Option<String>,
    pub connect_on_open: Option<bool>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MoshIpFamily {
    #[default]
    Auto,
    Ipv4,
    Ipv6,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EtIpFamily {
    #[default]
    Auto,
    Ipv4,
    Ipv6,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum MoshUdpPortSelection {
    #[default]
    Automatic,
    Fixed {
        port: u16,
    },
    Range {
        start: u16,
        end: u16,
    },
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MoshPredictionMode {
    #[default]
    Adaptive,
    Always,
    Never,
}

pub const BLE_ATT_MTU_MIN: u16 = 23;
pub const BLE_ATT_MTU_MAX: u16 = 517;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MoshProfile {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// Free-form user metadata. UI copy warns against storing credentials here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon_background_color: Option<String>,
    pub host: String,
    #[serde(default = "default_port")]
    pub ssh_port: u16,
    pub username: String,
    pub auth: SavedAuth,
    /// The SSH bootstrap may traverse jump hosts; the Mosh UDP session remains direct.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub proxy_chain: Vec<SavedProxyHop>,
    #[serde(default = "default_mosh_server_executable")]
    pub server_executable: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub udp_host_override: Option<String>,
    #[serde(default)]
    pub udp_port: MoshUdpPortSelection,
    #[serde(default)]
    pub ip_family: MoshIpFamily,
    #[serde(default)]
    pub prediction: MoshPredictionMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locale: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identity_agent: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub legacy_ssh_compatibility: bool,
    #[serde(default)]
    pub ssh_algorithms: SshAlgorithmPreferences,
    #[serde(
        default,
        skip_serializing_if = "ConnectionTerminalOptions::inherits_application_defaults"
    )]
    pub terminal: ConnectionTerminalOptions,
    /// Local command that must succeed before the SSH bootstrap starts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pre_connect_command: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_project_directory: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_used_at: Option<DateTime<Utc>>,
}

fn default_mosh_server_executable() -> String {
    "mosh-server".to_string()
}

#[derive(Clone, Debug)]
pub struct SaveMoshProfileRequest {
    pub id: Option<String>,
    pub name: String,
    pub group: Option<String>,
    pub notes: Option<String>,
    pub icon: Option<String>,
    pub color: Option<String>,
    pub icon_background_color: Option<String>,
    pub host: String,
    pub ssh_port: u16,
    pub username: String,
    pub auth: SavedAuth,
    pub proxy_chain: Vec<SavedProxyHop>,
    pub server_executable: String,
    pub udp_host_override: Option<String>,
    pub udp_port: MoshUdpPortSelection,
    pub ip_family: MoshIpFamily,
    pub prediction: MoshPredictionMode,
    pub locale: Option<String>,
    pub identity_agent: Option<String>,
    pub legacy_ssh_compatibility: bool,
    pub ssh_algorithms: SshAlgorithmPreferences,
    pub terminal: ConnectionTerminalOptions,
    pub pre_connect_command: Option<String>,
    pub default_project_directory: Option<String>,
}

/// Carries a newly saved Mosh auth secret directly into one bootstrap attempt.
pub struct SavedMoshProfileRuntimeSecrets {
    pub auth: Option<SecretString>,
    pub proxy_chain: Vec<Option<SecretString>>,
}

impl fmt::Debug for SavedMoshProfileRuntimeSecrets {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SavedMoshProfileRuntimeSecrets")
            .field("auth", &self.auth.as_ref().map(|_| "[redacted secret]"))
            .field(
                "proxy_chain",
                &self
                    .proxy_chain
                    .iter()
                    .map(|secret| secret.as_ref().map(|_| "[redacted secret]"))
                    .collect::<Vec<_>>(),
            )
            .finish()
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SavedEtTunnelEndpoint {
    Tcp { host: Option<String>, port: u16 },
    Unix { path: String },
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct SavedEtTunnel {
    pub id: String,
    pub source: SavedEtTunnelEndpoint,
    pub destination: SavedEtTunnelEndpoint,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub environment_variable: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SavedEtJumphost {
    pub host: String,
    #[serde(default = "default_port")]
    pub ssh_port: u16,
    #[serde(default = "default_et_port")]
    pub et_port: u16,
    pub username: String,
    pub auth: SavedAuth,
    #[serde(default = "default_et_server_executable")]
    pub server_executable: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server_fifo: Option<String>,
}

fn default_et_port() -> u16 {
    crate::ET_DEFAULT_PORT
}

#[derive(Clone, Serialize, Deserialize)]
pub struct SavedEtProfile {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// Free-form user metadata. UI copy warns against storing credentials here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon_background_color: Option<String>,
    pub host: String,
    #[serde(default = "default_port")]
    pub ssh_port: u16,
    pub username: String,
    pub auth: SavedAuth,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub proxy_chain: Vec<SavedProxyHop>,
    #[serde(default = "default_et_port")]
    pub et_port: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub et_host_override: Option<String>,
    #[serde(default = "default_et_server_executable")]
    pub server_executable: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server_fifo: Option<String>,
    #[serde(default)]
    pub ip_family: EtIpFamily,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disconnect_timeout_secs: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub jumphost: Option<SavedEtJumphost>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tunnels: Vec<SavedEtTunnel>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reverse_tunnels: Vec<SavedEtTunnel>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identity_agent: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub legacy_ssh_compatibility: bool,
    #[serde(default)]
    pub ssh_algorithms: SshAlgorithmPreferences,
    #[serde(
        default,
        skip_serializing_if = "ConnectionTerminalOptions::inherits_application_defaults"
    )]
    pub terminal: ConnectionTerminalOptions,
    /// Local command that must succeed before the SSH bootstrap starts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pre_connect_command: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub post_connect_command: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_project_directory: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_used_at: Option<DateTime<Utc>>,
}

fn default_et_server_executable() -> String {
    "etterminal".to_string()
}

#[derive(Clone)]
pub struct SaveEtProfileRequest {
    pub id: Option<String>,
    pub name: String,
    pub group: Option<String>,
    pub notes: Option<String>,
    pub icon: Option<String>,
    pub color: Option<String>,
    pub icon_background_color: Option<String>,
    pub host: String,
    pub ssh_port: u16,
    pub username: String,
    pub auth: SavedAuth,
    pub proxy_chain: Vec<SavedProxyHop>,
    pub et_port: u16,
    pub et_host_override: Option<String>,
    pub server_executable: String,
    pub server_fifo: Option<String>,
    pub ip_family: EtIpFamily,
    pub disconnect_timeout_secs: Option<u32>,
    pub jumphost: Option<SavedEtJumphost>,
    pub tunnels: Vec<SavedEtTunnel>,
    pub reverse_tunnels: Vec<SavedEtTunnel>,
    pub identity_agent: Option<String>,
    pub legacy_ssh_compatibility: bool,
    pub ssh_algorithms: SshAlgorithmPreferences,
    pub terminal: ConnectionTerminalOptions,
    pub pre_connect_command: Option<String>,
    pub post_connect_command: Option<String>,
    pub default_project_directory: Option<String>,
}

/// Carries ET authentication secrets directly into one bootstrap attempt.
pub struct SavedEtProfileRuntimeSecrets {
    pub auth: Option<SecretString>,
    pub proxy_chain: Vec<Option<SecretString>>,
    pub jumphost_auth: Option<SecretString>,
}

impl fmt::Debug for SavedEtProfileRuntimeSecrets {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SavedEtProfileRuntimeSecrets")
            .field("auth", &self.auth.as_ref().map(|_| "[redacted secret]"))
            .field(
                "proxy_chain",
                &self
                    .proxy_chain
                    .iter()
                    .map(|secret| secret.as_ref().map(|_| "[redacted secret]"))
                    .collect::<Vec<_>>(),
            )
            .field(
                "jumphost_auth",
                &self.jumphost_auth.as_ref().map(|_| "[redacted secret]"),
            )
            .finish()
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StandaloneSftpTransferMode {
    #[default]
    LocalRemote,
    RemoteRemote,
}

impl StandaloneSftpTransferMode {
    fn is_local_remote(value: &Self) -> bool {
        *value == Self::LocalRemote
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct StandaloneSftpEndpoint {
    pub host: String,
    #[serde(default = "default_port")]
    pub port: u16,
    pub username: String,
    pub auth: SavedAuth,
    #[serde(
        default = "default_ssh_connect_timeout_seconds",
        skip_serializing_if = "is_default_ssh_connect_timeout_seconds"
    )]
    pub connect_timeout_seconds: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub proxy_chain: Vec<SavedProxyHop>,
    #[serde(
        default,
        skip_serializing_if = "SavedUpstreamProxyPolicy::is_use_global"
    )]
    pub upstream_proxy: SavedUpstreamProxyPolicy,
    /// Manual ProxyCommand text stays in protected storage; metadata keeps only its reference.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxy_command: Option<SavedProxyCommand>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identity_agent: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub legacy_ssh_compatibility: bool,
    #[serde(default)]
    pub ssh_algorithms: SshAlgorithmPreferences,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub initial_remote_path: Option<String>,
}

impl fmt::Debug for StandaloneSftpEndpoint {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Endpoint metadata may temporarily own plaintext credentials before keychain handoff.
        formatter
            .debug_struct("StandaloneSftpEndpoint")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("username", &self.username)
            .field("auth_type", &self.auth.auth_type())
            .field("connect_timeout_seconds", &self.connect_timeout_seconds)
            .field("proxy_chain_len", &self.proxy_chain.len())
            .field("has_upstream_proxy", &!self.upstream_proxy.is_use_global())
            .field("has_proxy_command", &self.proxy_command.is_some())
            .field("identity_agent", &self.identity_agent)
            .field("legacy_ssh_compatibility", &self.legacy_ssh_compatibility)
            .field("initial_remote_path", &self.initial_remote_path)
            .finish()
    }
}

impl StandaloneSftpEndpoint {
    pub fn new(
        host: impl Into<String>,
        port: u16,
        username: impl Into<String>,
        auth: SavedAuth,
    ) -> Self {
        Self {
            host: host.into(),
            port,
            username: username.into(),
            auth,
            connect_timeout_seconds: DEFAULT_SSH_CONNECT_TIMEOUT_SECONDS,
            proxy_chain: Vec::new(),
            upstream_proxy: SavedUpstreamProxyPolicy::UseGlobal,
            proxy_command: None,
            identity_agent: None,
            legacy_ssh_compatibility: false,
            ssh_algorithms: SshAlgorithmPreferences::default(),
            initial_remote_path: None,
        }
    }

    pub fn validate(&self) -> Result<()> {
        if self.host.trim().is_empty() {
            bail!("Standalone SFTP secondary host is required");
        }
        if self.port == 0 {
            bail!("Standalone SFTP secondary port must be greater than zero");
        }
        if self.username.trim().is_empty() {
            bail!("Standalone SFTP secondary username is required");
        }
        if self.connect_timeout_seconds == 0 {
            bail!("Standalone SFTP secondary connect timeout must be greater than zero");
        }
        self.ssh_algorithms.validate()?;
        for hop in &self.proxy_chain {
            hop.ssh_algorithms.validate()?;
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StandaloneSftpProfile {
    pub id: String,
    #[serde(default = "default_config_version")]
    pub version: u32,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// Free-form user metadata. UI copy warns against storing credentials here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon_background_color: Option<String>,
    pub host: String,
    #[serde(default = "default_port")]
    pub port: u16,
    pub username: String,
    pub auth: SavedAuth,
    #[serde(
        default = "default_ssh_connect_timeout_seconds",
        skip_serializing_if = "is_default_ssh_connect_timeout_seconds"
    )]
    pub connect_timeout_seconds: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub proxy_chain: Vec<SavedProxyHop>,
    #[serde(
        default,
        skip_serializing_if = "SavedUpstreamProxyPolicy::is_use_global"
    )]
    pub upstream_proxy: SavedUpstreamProxyPolicy,
    /// Manual ProxyCommand text stays in protected storage; metadata keeps only its reference.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxy_command: Option<SavedProxyCommand>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identity_agent: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub legacy_ssh_compatibility: bool,
    #[serde(default)]
    pub ssh_algorithms: SshAlgorithmPreferences,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub initial_remote_path: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "StandaloneSftpTransferMode::is_local_remote"
    )]
    pub transfer_mode: StandaloneSftpTransferMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secondary_endpoint: Option<StandaloneSftpEndpoint>,
    /// Local command that must succeed before the first endpoint dials.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pre_connect_command: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_used_at: Option<DateTime<Utc>>,
}

pub struct SaveStandaloneSftpProfileRequest {
    pub id: Option<String>,
    pub name: String,
    pub group: Option<String>,
    pub notes: Option<String>,
    pub icon: Option<String>,
    pub color: Option<String>,
    pub icon_background_color: Option<String>,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub auth: SavedAuth,
    pub connect_timeout_seconds: u64,
    pub proxy_chain: Vec<SavedProxyHop>,
    pub upstream_proxy: SavedUpstreamProxyPolicy,
    pub proxy_command: Option<SavedProxyCommand>,
    pub identity_agent: Option<String>,
    pub legacy_ssh_compatibility: bool,
    pub ssh_algorithms: SshAlgorithmPreferences,
    pub initial_remote_path: Option<String>,
    pub transfer_mode: StandaloneSftpTransferMode,
    pub secondary_endpoint: Option<StandaloneSftpEndpoint>,
    pub pre_connect_command: Option<String>,
}

impl fmt::Debug for SaveStandaloneSftpProfileRequest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Requests may own temporary credentials before the store moves them into keychain.
        formatter
            .debug_struct("SaveStandaloneSftpProfileRequest")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("group", &self.group)
            .field("has_notes", &self.notes.is_some())
            .field("host", &self.host)
            .field("port", &self.port)
            .field("username", &self.username)
            .field("auth_type", &self.auth.auth_type())
            .field("connect_timeout_seconds", &self.connect_timeout_seconds)
            .field("proxy_chain_len", &self.proxy_chain.len())
            .field("upstream_proxy", &self.upstream_proxy)
            .field("has_proxy_command", &self.proxy_command.is_some())
            .field("identity_agent", &self.identity_agent)
            .field("legacy_ssh_compatibility", &self.legacy_ssh_compatibility)
            .field("initial_remote_path", &self.initial_remote_path)
            .field("transfer_mode", &self.transfer_mode)
            .field("secondary_endpoint", &self.secondary_endpoint)
            .finish()
    }
}

/// Owns protected values for one endpoint during a standalone SFTP connection attempt.
pub struct SavedStandaloneSftpEndpointRuntimeSecrets {
    pub auth: Option<SecretString>,
    pub proxy_chain: Vec<Option<SecretString>>,
    pub upstream_proxy: Option<SecretString>,
    pub proxy_command: Option<SecretString>,
}

impl fmt::Debug for SavedStandaloneSftpEndpointRuntimeSecrets {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SavedStandaloneSftpEndpointRuntimeSecrets")
            .field("auth", &self.auth.as_ref().map(|_| "[redacted secret]"))
            .field(
                "proxy_chain",
                &self
                    .proxy_chain
                    .iter()
                    .map(|secret| secret.as_ref().map(|_| "[redacted secret]"))
                    .collect::<Vec<_>>(),
            )
            .field(
                "upstream_proxy",
                &self.upstream_proxy.as_ref().map(|_| "[redacted secret]"),
            )
            .field(
                "proxy_command",
                &self.proxy_command.as_ref().map(|_| "[redacted secret]"),
            )
            .finish()
    }
}

/// Owns protected values only for the lifetime of one standalone SFTP connection attempt.
pub struct SavedStandaloneSftpProfileRuntimeSecrets {
    pub auth: Option<SecretString>,
    pub proxy_chain: Vec<Option<SecretString>>,
    pub upstream_proxy: Option<SecretString>,
    pub proxy_command: Option<SecretString>,
    pub secondary_endpoint: Option<SavedStandaloneSftpEndpointRuntimeSecrets>,
}

impl fmt::Debug for SavedStandaloneSftpProfileRuntimeSecrets {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SavedStandaloneSftpProfileRuntimeSecrets")
            .field("auth", &self.auth.as_ref().map(|_| "[redacted secret]"))
            .field(
                "proxy_chain",
                &self
                    .proxy_chain
                    .iter()
                    .map(|secret| secret.as_ref().map(|_| "[redacted secret]"))
                    .collect::<Vec<_>>(),
            )
            .field(
                "upstream_proxy",
                &self.upstream_proxy.as_ref().map(|_| "[redacted secret]"),
            )
            .field(
                "proxy_command",
                &self.proxy_command.as_ref().map(|_| "[redacted secret]"),
            )
            .field("secondary_endpoint", &self.secondary_endpoint)
            .finish()
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct RemoteDesktopProfile {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// Free-form user metadata. UI copy warns against storing credentials here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon_background_color: Option<String>,
    pub protocol: RemoteDesktopProtocol,
    pub host: String,
    pub port: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub domain: Option<String>,
    /// Saved SSH connection used to reach this endpoint through a local tunnel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ssh_gateway_connection_id: Option<String>,
    #[serde(default = "default_remote_desktop_proxy")]
    pub upstream_proxy: SavedUpstreamProxyPolicy,
    /// Stable protected-store reference; the credential value is never serialized here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credential_ref: Option<String>,
    /// An explicit empty password travels with the profile even when credential sync is disabled.
    #[serde(default, skip_serializing_if = "is_false")]
    pub empty_password: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub read_only: bool,
    #[serde(default)]
    pub session_options: RemoteDesktopSessionOptions,
    /// Local command that must succeed before the provider opens the desktop.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pre_connect_command: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_used_at: Option<DateTime<Utc>>,
}

#[derive(Clone, Debug, Default)]
pub struct SaveRemoteDesktopProfileRequest {
    pub id: Option<String>,
    pub name: String,
    pub group: Option<String>,
    pub notes: Option<String>,
    pub icon: Option<String>,
    pub color: Option<String>,
    pub icon_background_color: Option<String>,
    pub protocol: RemoteDesktopProtocol,
    pub host: String,
    pub port: u16,
    pub username: Option<String>,
    pub domain: Option<String>,
    pub ssh_gateway_connection_id: Option<String>,
    pub upstream_proxy: Option<SavedUpstreamProxyPolicy>,
    /// An explicit reference is primarily used by trusted import and sync paths.
    pub credential_ref: Option<String>,
    /// The store moves this secret into the protected credential backend.
    pub credential: Option<SecretString>,
    /// Explicitly removes the device-local protected credential while updating the profile.
    pub clear_credential: bool,
    pub read_only: bool,
    pub session_options: RemoteDesktopSessionOptions,
    pub pre_connect_command: Option<String>,
}

impl SerialProfile {
    pub fn new(name: impl Into<String>, port_path: impl Into<String>) -> Self {
        let now = Utc::now();
        Self {
            id: Uuid::new_v4().to_string(),
            name: name.into(),
            group: None,
            notes: None,
            icon: None,
            color: None,
            icon_background_color: None,
            port_path: port_path.into(),
            baud_rate: 115_200,
            data_bits: 8,
            stop_bits: 1,
            parity: SerialParity::None,
            flow_control: SerialFlowControl::None,
            input_line_ending: SerialLineEnding::None,
            output_line_ending: SerialLineEnding::None,
            terminal: ConnectionTerminalOptions::default(),
            pre_connect_command: None,
            connect_on_open: false,
            created_at: now,
            updated_at: now,
            last_used_at: None,
        }
    }

    pub fn validate(&self) -> Result<()> {
        if self.id.trim().is_empty() {
            bail!("Serial profile id is required");
        }
        if self.name.trim().is_empty() {
            bail!("Serial profile name is required");
        }
        if self.port_path.trim().is_empty() {
            bail!("Serial port path is required");
        }
        if self.baud_rate == 0 {
            bail!("Serial baud rate must be greater than zero");
        }
        if !(5..=8).contains(&self.data_bits) {
            bail!("Serial data bits must be between 5 and 8");
        }
        if !matches!(self.stop_bits, 1 | 2) {
            bail!("Serial stop bits must be 1 or 2");
        }
        Ok(())
    }
}

impl BleProfile {
    pub fn new(name: impl Into<String>, service_uuid: impl Into<String>) -> Self {
        let now = Utc::now();
        Self {
            id: Uuid::new_v4().to_string(),
            name: name.into(),
            group: None,
            notes: None,
            icon: None,
            color: None,
            icon_background_color: None,
            adapter_mac: None,
            device_mac: None,
            device_name: None,
            platform_identifier: None,
            service_uuid: service_uuid.into(),
            terminal: ConnectionTerminalOptions::default(),
            input_line_ending: SerialLineEnding::default(),
            output_line_ending: SerialLineEnding::default(),
            send_mode: SerialSendMode::default(),
            display_mode: SerialDisplayMode::default(),
            local_echo: false,
            mtu: None,
            write_without_response: true,
            pre_connect_command: None,
            connect_on_open: false,
            created_at: now,
            updated_at: now,
            last_used_at: None,
        }
    }

    pub fn validate(&self) -> Result<()> {
        if self.id.trim().is_empty() {
            bail!("BLE profile id is required");
        }
        if self.name.trim().is_empty() {
            bail!("BLE profile name is required");
        }
        let uuid_str = self.service_uuid.trim();
        if uuid_str.is_empty() {
            bail!("BLE service UUID is required");
        }
        if uuid::Uuid::parse_str(uuid_str).is_err() {
            bail!("BLE service UUID must be a valid UUID");
        }
        Ok(())
    }
}

pub fn default_telnet_upstream_proxy() -> SavedUpstreamProxyPolicy {
    SavedUpstreamProxyPolicy::Direct
}

impl TelnetProfile {
    pub fn new(name: impl Into<String>, host: impl Into<String>, port: u16) -> Self {
        let now = Utc::now();
        Self {
            id: Uuid::new_v4().to_string(),
            name: name.into(),
            group: None,
            notes: None,
            icon: None,
            color: None,
            icon_background_color: None,
            host: host.into(),
            port,
            input_line_ending: SerialLineEnding::None,
            output_line_ending: SerialLineEnding::None,
            upstream_proxy: SavedUpstreamProxyPolicy::Direct,
            terminal: ConnectionTerminalOptions::default(),
            pre_connect_command: None,
            connect_on_open: false,
            created_at: now,
            updated_at: now,
            last_used_at: None,
        }
    }

    pub fn validate(&self) -> Result<()> {
        if self.id.trim().is_empty() {
            bail!("Telnet profile id is required");
        }
        if self.name.trim().is_empty() {
            bail!("Telnet profile name is required");
        }
        if self.host.trim().is_empty() {
            bail!("Telnet host is required");
        }
        if let SavedUpstreamProxyPolicy::Custom { proxy } = &self.upstream_proxy
            && (proxy.host.trim().is_empty() || proxy.port == 0)
        {
            bail!("Telnet upstream proxy requires a host and a nonzero port");
        }
        Ok(())
    }
}

impl MoshProfile {
    pub fn ssh_auths(&self) -> impl Iterator<Item = &SavedAuth> {
        std::iter::once(&self.auth).chain(self.proxy_chain.iter().map(|p| &p.auth))
    }
    pub(crate) fn ssh_auths_mut(&mut self) -> impl Iterator<Item = &mut SavedAuth> {
        std::iter::once(&mut self.auth).chain(self.proxy_chain.iter_mut().map(|p| &mut p.auth))
    }

    pub fn new(
        name: impl Into<String>,
        host: impl Into<String>,
        ssh_port: u16,
        username: impl Into<String>,
        auth: SavedAuth,
    ) -> Self {
        let now = Utc::now();
        Self {
            id: Uuid::new_v4().to_string(),
            name: name.into(),
            group: None,
            notes: None,
            icon: None,
            color: None,
            icon_background_color: None,
            host: host.into(),
            ssh_port,
            username: username.into(),
            auth,
            proxy_chain: Vec::new(),
            server_executable: default_mosh_server_executable(),
            udp_host_override: None,
            udp_port: MoshUdpPortSelection::Automatic,
            ip_family: MoshIpFamily::Auto,
            prediction: MoshPredictionMode::Adaptive,
            locale: None,
            identity_agent: None,
            legacy_ssh_compatibility: false,
            ssh_algorithms: SshAlgorithmPreferences::default(),
            terminal: ConnectionTerminalOptions::default(),
            pre_connect_command: None,
            default_project_directory: None,
            created_at: now,
            updated_at: now,
            last_used_at: None,
        }
    }

    pub fn validate(&self) -> Result<()> {
        if self.id.trim().is_empty() {
            bail!("Mosh profile id is required");
        }
        if self.name.trim().is_empty() {
            bail!("Mosh profile name is required");
        }
        if self.host.trim().is_empty() {
            bail!("Mosh host is required");
        }
        if self.ssh_port == 0 {
            bail!("Mosh SSH port must be greater than zero");
        }
        if self.username.trim().is_empty() {
            bail!("Mosh username is required");
        }
        if self.server_executable.trim().is_empty() {
            bail!("Mosh server executable is required");
        }
        match self.udp_port {
            MoshUdpPortSelection::Automatic => {}
            MoshUdpPortSelection::Fixed { port: 0 }
            | MoshUdpPortSelection::Range { start: 0, .. }
            | MoshUdpPortSelection::Range { end: 0, .. } => {
                bail!("Mosh UDP port must be greater than zero")
            }
            MoshUdpPortSelection::Range { start, end } if start > end => {
                bail!("Mosh UDP port range is reversed")
            }
            MoshUdpPortSelection::Fixed { .. } | MoshUdpPortSelection::Range { .. } => {}
        }
        if self
            .locale
            .as_deref()
            .is_some_and(|locale| locale.trim().is_empty() || locale.contains(['\0', '\r', '\n']))
        {
            bail!("Mosh locale is invalid");
        }
        self.ssh_algorithms.validate()?;
        for hop in &self.proxy_chain {
            hop.ssh_algorithms.validate()?;
        }
        Ok(())
    }
}

impl fmt::Debug for SavedEtProfile {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SavedEtProfile")
            .field("id", &self.id)
            .field("ssh_port", &self.ssh_port)
            .field("et_port", &self.et_port)
            .field("has_jumphost", &self.jumphost.is_some())
            .finish_non_exhaustive()
    }
}

impl SavedEtProfile {
    fn et_credential_auth_mut(&mut self, slot: &CredentialSlot) -> Result<&mut SavedAuth> {
        match *slot {
            CredentialSlot::Primary => Ok(&mut self.auth),
            CredentialSlot::Hop(index) => self
                .proxy_chain
                .get_mut(index)
                .map(|hop| &mut hop.auth)
                .context("ET proxy hop credential slot not found"),
            CredentialSlot::Jumphost => self
                .jumphost
                .as_mut()
                .map(|jump| &mut jump.auth)
                .context("ET jumphost credential slot not found"),
            _ => bail!("Invalid ET credential slot"),
        }
    }

    pub fn new(
        name: impl Into<String>,
        host: impl Into<String>,
        ssh_port: u16,
        username: impl Into<String>,
        auth: SavedAuth,
    ) -> Self {
        let now = Utc::now();
        Self {
            id: Uuid::new_v4().to_string(),
            name: name.into(),
            group: None,
            notes: None,
            icon: None,
            color: None,
            icon_background_color: None,
            host: host.into(),
            ssh_port,
            username: username.into(),
            auth,
            proxy_chain: Vec::new(),
            et_port: default_et_port(),
            et_host_override: None,
            server_executable: default_et_server_executable(),
            server_fifo: None,
            ip_family: EtIpFamily::Auto,
            disconnect_timeout_secs: None,
            jumphost: None,
            tunnels: Vec::new(),
            reverse_tunnels: Vec::new(),
            identity_agent: None,
            legacy_ssh_compatibility: false,
            ssh_algorithms: SshAlgorithmPreferences::default(),
            terminal: ConnectionTerminalOptions::default(),
            pre_connect_command: None,
            post_connect_command: None,
            default_project_directory: None,
            created_at: now,
            updated_at: now,
            last_used_at: None,
        }
    }

    pub fn validate(&self) -> Result<()> {
        if self.id.trim().is_empty() {
            bail!("ET profile id is required");
        }
        if self.name.trim().is_empty() {
            bail!("ET profile name is required");
        }
        if self.host.trim().is_empty() {
            bail!("ET host is required");
        }
        if self.ssh_port == 0 {
            bail!("ET SSH port must be greater than zero");
        }
        if self.username.trim().is_empty() {
            bail!("ET username is required");
        }
        if self.server_executable.trim().is_empty() {
            bail!("ET server executable is required");
        }
        if self.et_port == 0 {
            bail!("ET port must be greater than zero");
        }
        if let Some(jump) = &self.jumphost {
            if jump.host.trim().is_empty()
                || jump.username.trim().is_empty()
                || jump.ssh_port == 0
                || jump.et_port == 0
                || jump.server_executable.trim().is_empty()
            {
                bail!("Invalid ET jumphost");
            }
        }
        let mut ids = std::collections::HashSet::new();
        for tunnel in self.tunnels.iter().chain(&self.reverse_tunnels) {
            if tunnel.id.trim().is_empty() || !ids.insert(&tunnel.id) {
                bail!("ET tunnel IDs must be nonempty and unique");
            }
        }
        self.ssh_algorithms.validate()?;
        for hop in &self.proxy_chain {
            hop.ssh_algorithms.validate()?;
        }
        Ok(())
    }
}

impl StandaloneSftpProfile {
    pub fn ssh_auths(&self) -> impl Iterator<Item = &SavedAuth> {
        std::iter::once(&self.auth)
            .chain(self.proxy_chain.iter().map(|p| &p.auth))
            .chain(
                self.secondary_endpoint
                    .iter()
                    .filter(|_| self.transfer_mode == StandaloneSftpTransferMode::RemoteRemote)
                    .flat_map(|p| {
                        std::iter::once(&p.auth).chain(p.proxy_chain.iter().map(|h| &h.auth))
                    }),
            )
    }
    pub(crate) fn ssh_auths_mut(&mut self) -> impl Iterator<Item = &mut SavedAuth> {
        let remote_remote = self.transfer_mode == StandaloneSftpTransferMode::RemoteRemote;
        std::iter::once(&mut self.auth)
            .chain(self.proxy_chain.iter_mut().map(|p| &mut p.auth))
            .chain(
                self.secondary_endpoint
                    .iter_mut()
                    .filter(move |_| remote_remote)
                    .flat_map(|p| {
                        std::iter::once(&mut p.auth)
                            .chain(p.proxy_chain.iter_mut().map(|h| &mut h.auth))
                    }),
            )
    }

    pub fn new(
        name: impl Into<String>,
        host: impl Into<String>,
        port: u16,
        username: impl Into<String>,
        auth: SavedAuth,
    ) -> Self {
        let now = Utc::now();
        Self {
            id: Uuid::new_v4().to_string(),
            version: CONFIG_VERSION,
            name: name.into(),
            group: None,
            notes: None,
            icon: None,
            color: None,
            icon_background_color: None,
            host: host.into(),
            port,
            username: username.into(),
            auth,
            connect_timeout_seconds: DEFAULT_SSH_CONNECT_TIMEOUT_SECONDS,
            proxy_chain: Vec::new(),
            upstream_proxy: SavedUpstreamProxyPolicy::UseGlobal,
            proxy_command: None,
            identity_agent: None,
            legacy_ssh_compatibility: false,
            ssh_algorithms: SshAlgorithmPreferences::default(),
            initial_remote_path: None,
            transfer_mode: StandaloneSftpTransferMode::LocalRemote,
            secondary_endpoint: None,
            pre_connect_command: None,
            created_at: now,
            updated_at: now,
            last_used_at: None,
        }
    }

    pub fn validate(&self) -> Result<()> {
        if self.id.trim().is_empty() {
            bail!("Standalone SFTP profile id is required");
        }
        if self.name.trim().is_empty() {
            bail!("Standalone SFTP profile name is required");
        }
        if self.host.trim().is_empty() {
            bail!("Standalone SFTP host is required");
        }
        if self.port == 0 {
            bail!("Standalone SFTP port must be greater than zero");
        }
        if self.connect_timeout_seconds == 0 {
            bail!("Standalone SFTP connect timeout must be greater than zero");
        }
        if self.username.trim().is_empty() {
            bail!("Standalone SFTP username is required");
        }
        self.ssh_algorithms.validate()?;
        for hop in &self.proxy_chain {
            hop.ssh_algorithms.validate()?;
        }
        if self.transfer_mode == StandaloneSftpTransferMode::RemoteRemote {
            self.secondary_endpoint
                .as_ref()
                .ok_or_else(|| anyhow::anyhow!("Standalone SFTP secondary endpoint is required"))?
                .validate()?;
        }
        Ok(())
    }
}

fn default_remote_desktop_proxy() -> SavedUpstreamProxyPolicy {
    SavedUpstreamProxyPolicy::Direct
}

impl RemoteDesktopProfile {
    pub fn has_configured_password(&self) -> bool {
        self.empty_password || self.credential_ref.is_some()
    }

    pub fn new(
        name: impl Into<String>,
        protocol: RemoteDesktopProtocol,
        host: impl Into<String>,
        port: u16,
    ) -> Self {
        let now = Utc::now();
        Self {
            id: Uuid::new_v4().to_string(),
            name: name.into(),
            group: None,
            notes: None,
            icon: None,
            color: None,
            icon_background_color: None,
            protocol,
            host: host.into(),
            port,
            username: None,
            domain: None,
            ssh_gateway_connection_id: None,
            upstream_proxy: SavedUpstreamProxyPolicy::Direct,
            credential_ref: None,
            empty_password: false,
            read_only: false,
            session_options: RemoteDesktopSessionOptions::default(),
            pre_connect_command: None,
            created_at: now,
            updated_at: now,
            last_used_at: None,
        }
    }

    pub fn validate(&self) -> Result<()> {
        if !matches!(
            self.protocol,
            RemoteDesktopProtocol::Rdp | RemoteDesktopProtocol::Vnc
        ) && !matches!(self.upstream_proxy, SavedUpstreamProxyPolicy::Direct)
        {
            bail!("Upstream proxy is supported only for RDP and VNC profiles");
        }
        if let SavedUpstreamProxyPolicy::Custom { proxy } = &self.upstream_proxy {
            if proxy.protocol != SavedUpstreamProxyProtocol::Socks5 {
                bail!("Remote desktop supports SOCKS5 proxies only");
            }
            non_empty(proxy.host.trim(), "Upstream proxy host")?;
            if proxy.port == 0 {
                bail!("Upstream proxy port must be greater than zero");
            }
        }

        if self.id.trim().is_empty() {
            bail!("Remote desktop profile id is required");
        }
        if self.name.trim().is_empty() {
            bail!("Remote desktop profile name is required");
        }
        if self.host.trim().is_empty() {
            bail!("Remote desktop host is required");
        }
        if self.port == 0 {
            bail!("Remote desktop port must be greater than zero");
        }
        if self
            .ssh_gateway_connection_id
            .as_deref()
            .is_some_and(|connection_id| connection_id.trim().is_empty())
        {
            bail!("Remote desktop SSH gateway connection id cannot be empty");
        }
        if self
            .credential_ref
            .as_deref()
            .is_some_and(|reference| reference.trim().is_empty())
        {
            bail!("Remote desktop credential reference cannot be empty");
        }
        Ok(())
    }
}

fn is_false(value: &bool) -> bool {
    !*value
}

fn is_true(value: &bool) -> bool {
    *value
}

#[derive(Clone, Debug)]
pub struct SaveConnectionRequest<Sftp = bool> {
    pub totp_credential_id: Option<String>,
    pub id: Option<String>,
    pub name: String,
    pub group: Option<String>,
    pub notes: Option<String>,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub auth: SavedAuth,
    pub proxy_chain: Vec<SavedProxyHop>,
    pub upstream_proxy: SavedUpstreamProxyPolicy,
    pub proxy_command: Option<SavedProxyCommand>,
    pub color: Option<String>,
    pub icon_background_color: Option<String>,
    pub icon: Option<String>,
    pub tags: Vec<String>,
    pub connect_timeout_seconds: u64,
    pub keep_alive_interval_seconds: u32,
    pub keep_alive_count_max: u32,
    pub agent_forwarding: bool,
    pub identity_agent: Option<String>,
    pub agent_forwarding_socket: Option<String>,
    pub legacy_ssh_compatibility: bool,
    pub ssh_algorithms: SshAlgorithmPreferences,
    pub dedicated_new_terminal_connection: bool,
    pub open_sftp_on_connect: Sftp,
    pub ssh_channel_strategy: SshChannelStrategy,
    pub x11_forwarding: ConnectionX11ForwardingOptions,
    pub post_connect_command: Option<String>,
    pub default_project_directory: Option<String>,
    pub pre_connect_command: Option<String>,
    pub disable_remote_env_detection: bool,
    pub terminal: ConnectionTerminalOptions,
}

pub type SaveConnectionWithSftpPolicy =
    SaveConnectionRequest<SshToolPreferences<ConnectionSftpOnConnectPolicy>>;

/// Carries explicit SSH tool preferences without changing legacy request literals.
#[derive(Clone, Debug)]
pub struct SshToolPreferences<Sftp> {
    pub ssh_config_auth: Option<Box<crate::SshImportPolicy>>,
    pub sftp_on_connect: Sftp,
    pub ssh_tools: ConnectionSshTools,
}

/// Legacy editors only know the enable flag; editing another field must preserve Never.
pub trait SftpOnConnectUpdate {
    fn ssh_config_auth(&self) -> Option<&crate::SshImportPolicy> {
        None
    }
    fn ssh_tools(&self) -> Option<ConnectionSshTools> {
        None
    }

    fn policy_on_save(
        self,
        existing: ConnectionSftpOnConnectPolicy,
    ) -> ConnectionSftpOnConnectPolicy;
}

impl SftpOnConnectUpdate for bool {
    fn policy_on_save(
        self,
        existing: ConnectionSftpOnConnectPolicy,
    ) -> ConnectionSftpOnConnectPolicy {
        ConnectionSftpOnConnectPolicy::from_flags(
            self,
            existing == ConnectionSftpOnConnectPolicy::Disabled,
        )
    }
}

impl SftpOnConnectUpdate for ConnectionSftpOnConnectPolicy {
    fn policy_on_save(self, _existing: Self) -> Self {
        self
    }
}

impl<Sftp: SftpOnConnectUpdate> SftpOnConnectUpdate for SshToolPreferences<Sftp> {
    fn ssh_config_auth(&self) -> Option<&crate::SshImportPolicy> {
        self.ssh_config_auth.as_deref()
    }
    fn ssh_tools(&self) -> Option<ConnectionSshTools> {
        Some(self.ssh_tools)
    }

    fn policy_on_save(
        self,
        existing: ConnectionSftpOnConnectPolicy,
    ) -> ConnectionSftpOnConnectPolicy {
        self.sftp_on_connect.policy_on_save(existing)
    }
}

/// Returns the original plaintext allocations after persistence for one runtime handoff.
///
/// The saved record never owns these values. Dropping this bundle zeroizes every secret.
pub struct SavedConnectionRuntimeSecrets {
    pub auth: Option<SecretString>,
    pub proxy_chain: Vec<Option<SecretString>>,
    pub upstream_proxy: Option<SecretString>,
    pub proxy_command: Option<SecretString>,
}

/// Identifies one typed secret-bearing slot without exposing its protected-store key.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConnectionCredentialSlot {
    Primary,
    ProxyHop { index: usize },
    UpstreamProxy,
}

impl fmt::Debug for SavedConnectionRuntimeSecrets {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SavedConnectionRuntimeSecrets")
            .field("auth", &self.auth.as_ref().map(|_| "[redacted secret]"))
            .field(
                "proxy_chain",
                &self
                    .proxy_chain
                    .iter()
                    .map(|secret| secret.as_ref().map(|_| "[redacted secret]"))
                    .collect::<Vec<_>>(),
            )
            .field(
                "upstream_proxy",
                &self.upstream_proxy.as_ref().map(|_| "[redacted secret]"),
            )
            .field(
                "proxy_command",
                &self.proxy_command.as_ref().map(|_| "[redacted secret]"),
            )
            .finish()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ConnectionStoreData {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ssh_login_credentials: Vec<SshLoginCredential>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub ssh_identity_generations: std::collections::BTreeMap<String, Uuid>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub plugin_tombstones: Vec<DeletedConnectionTombstone>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub plugin_profiles: Vec<PluginConnectionProfile>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub totp_credentials: Vec<crate::totp::TotpCredential>,
    #[serde(default = "default_config_version")]
    pub version: u32,
    #[serde(default)]
    pub connections: Vec<SavedConnection>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cleared_credentials: Vec<CredentialTarget>,
    #[serde(default)]
    pub global_proxy_credential_revision: String,
    #[serde(default)]
    pub global_proxy_credential_cleared: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub synced_global_proxy_reference: Option<String>,
    #[serde(default)]
    pub groups: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recent: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub connection_tombstones: Vec<DeletedConnectionTombstone>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub managed_ssh_keys: Vec<ManagedSshKey>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub serial_profiles: Vec<SerialProfile>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub serial_tombstones: Vec<DeletedConnectionTombstone>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub container_profiles: Vec<ContainerProfile>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub container_tombstones: Vec<DeletedConnectionTombstone>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ble_profiles: Vec<BleProfile>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ble_tombstones: Vec<DeletedConnectionTombstone>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub local_terminal_profiles: Vec<LocalTerminalProfile>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub local_terminal_tombstones: Vec<DeletedConnectionTombstone>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub telnet_profiles: Vec<TelnetProfile>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub telnet_tombstones: Vec<DeletedConnectionTombstone>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ftp_profiles: Vec<FtpProfile>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ftp_tombstones: Vec<DeletedConnectionTombstone>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mosh_profiles: Vec<MoshProfile>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mosh_tombstones: Vec<DeletedConnectionTombstone>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub et_profiles: Vec<SavedEtProfile>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub et_tombstones: Vec<DeletedConnectionTombstone>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub standalone_sftp_profiles: Vec<StandaloneSftpProfile>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub standalone_sftp_tombstones: Vec<DeletedConnectionTombstone>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub remote_desktop_profiles: Vec<RemoteDesktopProfile>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub remote_desktop_tombstones: Vec<DeletedConnectionTombstone>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sqlite_profiles: Vec<SqliteProfile>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sqlite_tombstones: Vec<DeletedConnectionTombstone>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub local_privilege_credentials: Vec<SavedPrivilegeCredential>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ssh_common_privilege_credentials: Vec<SavedPrivilegeCredential>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pending_keychain_cleanup: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pending_privilege_keychain_cleanup: Vec<String>,
}

impl Default for ConnectionStoreData {
    fn default() -> Self {
        Self {
            ssh_login_credentials: Vec::new(),
            plugin_tombstones: Vec::new(),
            ssh_identity_generations: Default::default(),
            plugin_profiles: Vec::new(),
            totp_credentials: Vec::new(),
            version: CONFIG_VERSION,
            connections: Vec::new(),
            cleared_credentials: Vec::new(),
            global_proxy_credential_revision: String::new(),
            global_proxy_credential_cleared: false,
            synced_global_proxy_reference: None,
            groups: Vec::new(),
            recent: Vec::new(),
            connection_tombstones: Vec::new(),
            managed_ssh_keys: Vec::new(),
            serial_profiles: Vec::new(),
            serial_tombstones: Vec::new(),
            container_profiles: Vec::new(),
            container_tombstones: Vec::new(),
            ble_profiles: Vec::new(),
            ble_tombstones: Vec::new(),
            local_terminal_profiles: Vec::new(),
            local_terminal_tombstones: Vec::new(),
            telnet_profiles: Vec::new(),
            telnet_tombstones: Vec::new(),
            ftp_profiles: Vec::new(),
            ftp_tombstones: Vec::new(),
            mosh_profiles: Vec::new(),
            et_profiles: Vec::new(),
            mosh_tombstones: Vec::new(),
            et_tombstones: Vec::new(),
            standalone_sftp_profiles: Vec::new(),
            standalone_sftp_tombstones: Vec::new(),
            remote_desktop_profiles: Vec::new(),
            remote_desktop_tombstones: Vec::new(),
            sqlite_profiles: Vec::new(),
            sqlite_tombstones: Vec::new(),
            local_privilege_credentials: Vec::new(),
            ssh_common_privilege_credentials: Vec::new(),
            pending_keychain_cleanup: Vec::new(),
            pending_privilege_keychain_cleanup: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SerialProfilesSyncSnapshot {
    pub revision: String,
    pub exported_at: String,
    #[serde(default)]
    pub records: Vec<SerialProfile>,
    #[serde(default)]
    pub tombstones: Vec<DeletedConnectionTombstone>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContainerProfilesSyncSnapshot {
    pub revision: String,
    pub exported_at: String,
    #[serde(default)]
    pub records: Vec<ContainerProfile>,
    #[serde(default)]
    pub tombstones: Vec<DeletedConnectionTombstone>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BleProfilesSyncSnapshot {
    pub revision: String,
    pub exported_at: String,
    #[serde(default)]
    pub records: Vec<BleProfile>,
    #[serde(default)]
    pub tombstones: Vec<DeletedConnectionTombstone>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TelnetProfilesSyncSnapshot {
    pub revision: String,
    pub exported_at: String,
    #[serde(default)]
    pub records: Vec<TelnetProfile>,
    #[serde(default)]
    pub tombstones: Vec<DeletedConnectionTombstone>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MoshProfilesSyncSnapshot {
    pub revision: String,
    pub exported_at: String,
    #[serde(default)]
    pub records: Vec<MoshProfile>,
    #[serde(default)]
    pub tombstones: Vec<DeletedConnectionTombstone>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EtProfilesSyncSnapshot {
    pub revision: String,
    pub exported_at: String,
    #[serde(default)]
    pub records: Vec<SavedEtProfile>,
    #[serde(default)]
    pub tombstones: Vec<DeletedConnectionTombstone>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StandaloneSftpProfilesSyncSnapshot {
    pub revision: String,
    pub exported_at: String,
    #[serde(default)]
    pub records: Vec<StandaloneSftpProfile>,
    #[serde(default)]
    pub tombstones: Vec<DeletedConnectionTombstone>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ftp: Option<FtpProfilesSyncSnapshot>,
}

impl StandaloneSftpProfilesSyncSnapshot {
    pub fn record_count(&self) -> usize {
        self.records.len() + self.ftp.as_ref().map_or(0, |ftp| ftp.records.len())
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteDesktopProfilesSyncSnapshot {
    pub revision: String,
    pub exported_at: String,
    #[serde(default)]
    pub records: Vec<RemoteDesktopProfile>,
    #[serde(default)]
    pub tombstones: Vec<DeletedConnectionTombstone>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ManagedSshKeyOrigin {
    ImportedFile,
    PastedText,
    OxideImport,
    Generated,
}

#[derive(Copy, Clone, Debug, Eq, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SshKeyGenerationAlgorithm {
    #[default]
    Ed25519,
    EcdsaP256,
    Rsa4096,
}

pub struct GenerateManagedSshKeyRequest {
    pub name: Option<String>,
    pub algorithm: SshKeyGenerationAlgorithm,
    pub comment: Option<String>,
    pub passphrase: Option<SecretString>,
}

pub struct GeneratedSshKeyMaterial {
    pub private_key: SecretString,
    pub public_key: String,
    pub fingerprint: String,
    pub algorithm: SshKeyGenerationAlgorithm,
    pub requires_passphrase: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ManagedSshKey {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub certificate: Option<String>,
    pub id: String,
    /// Managed secret ID containing the private key material.
    pub secret_id: String,
    pub name: String,
    pub fingerprint: String,
    pub public_key: String,
    pub requires_passphrase: bool,
    pub origin: ManagedSshKeyOrigin,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Clone, Debug)]
pub(crate) struct ImportedManagedSshKey {
    pub key: ManagedSshKey,
    pub secret: SecretString,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct DeletedConnectionTombstone {
    pub id: String,
    pub deleted_at: DateTime<Utc>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedConnectionSyncRecord {
    pub id: String,
    pub revision: String,
    pub updated_at: String,
    pub deleted: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub payload: Option<ConnectionInfo>,
    /// Full connection options were added after the initial sync format. Keep
    /// this optional so existing cloud snapshots remain readable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub options: Option<ConnectionOptions>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedConnectionsSyncSnapshot {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ssh_login_credentials: Vec<SshLoginCredential>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub plugin_profiles: Vec<PluginConnectionProfile>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub plugin_tombstones: Vec<DeletedConnectionTombstone>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub totp_credentials: Vec<crate::totp::TotpCredential>,
    pub revision: String,
    pub exported_at: String,
    pub records: Vec<SavedConnectionSyncRecord>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub local_terminal_profiles: Vec<LocalTerminalProfile>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub local_terminal_tombstones: Vec<DeletedConnectionTombstone>,
}

impl SavedConnectionsSyncSnapshot {
    pub fn record_count(&self) -> usize {
        self.records.len()
            + self.local_terminal_profiles.len()
            + self.local_terminal_tombstones.len()
            + self.plugin_profiles.len()
            + self.plugin_tombstones.len()
    }

    pub fn record_ids(&self) -> impl Iterator<Item = &str> {
        self.records
            .iter()
            .map(|r| r.id.as_str())
            .chain(self.plugin_profiles.iter().map(|p| p.id.as_str()))
            .chain(self.plugin_tombstones.iter().map(|p| p.id.as_str()))
            .chain(self.local_terminal_profiles.iter().map(|p| p.id.as_str()))
            .chain(self.local_terminal_tombstones.iter().map(|p| p.id.as_str()))
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApplySavedConnectionsSyncSnapshotResult {
    pub applied: usize,
    pub skipped: usize,
    pub conflicts: usize,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct ApplySavedConnectionsSyncOutcome {
    pub result: ApplySavedConnectionsSyncSnapshotResult,
    pub deleted_connection_ids: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalSyncMetadata {
    pub saved_connections_revision: String,
    pub saved_connections_updated_at: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SavedConnectionsConflictStrategy {
    Skip,
    Replace,
    Merge,
}

impl SavedConnectionsConflictStrategy {
    pub fn parse(value: Option<&str>) -> Result<Self> {
        match value.unwrap_or("skip") {
            "skip" => Ok(Self::Skip),
            "replace" => Ok(Self::Replace),
            "merge" => Ok(Self::Merge),
            other => bail!("Unsupported saved connection conflict strategy: {other}"),
        }
    }

    fn preserves_local_auth(self) -> bool {
        matches!(self, Self::Merge)
    }
}

// A queued usage write holds a stable catalog. Only a concurrent edit needs
// a separate copy, and the on-disk schema remains ConnectionStoreData.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(transparent)]
struct StoreSnapshot(std::sync::Arc<ConnectionStoreData>);

impl std::ops::Deref for StoreSnapshot {
    type Target = ConnectionStoreData;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl std::ops::DerefMut for StoreSnapshot {
    fn deref_mut(&mut self) -> &mut Self::Target {
        std::sync::Arc::make_mut(&mut self.0)
    }
}

#[derive(Clone, Debug)]
pub struct ConnectionStore {
    revision: write_coordination::StoreRevision,
    staged_edits: Option<batch_edit::StagedSecrets>,
    path: PathBuf,
    data: StoreSnapshot,
    storage_format: ConnectionStoreStorageFormat,
    keychain: ConnectionKeychain,
    managed_keychain: ConnectionKeychain,
    privilege_keychain: ConnectionKeychain,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ManagedSshKeyInfo {
    pub id: String,
    pub name: String,
    pub fingerprint: String,
    pub public_key: String,
    pub requires_passphrase: bool,
    pub origin: ManagedSshKeyOrigin,
    pub created_at: String,
    pub updated_at: String,
}

impl From<&ManagedSshKey> for ManagedSshKeyInfo {
    fn from(key: &ManagedSshKey) -> Self {
        Self {
            id: key.id.clone(),
            name: key.name.clone(),
            fingerprint: key.fingerprint.clone(),
            public_key: key.public_key.clone(),
            requires_passphrase: key.requires_passphrase,
            origin: key.origin.clone(),
            created_at: key.created_at.to_rfc3339(),
            updated_at: key.updated_at.to_rfc3339(),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ManagedSshKeyUsageItem {
    pub connection_id: String,
    pub connection_name: String,
    pub location: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ManagedSshKeyUsage {
    pub key_id: String,
    pub count: usize,
    pub items: Vec<ManagedSshKeyUsageItem>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ManagedSshKeyDeleteResult {
    pub deleted: bool,
    pub key_id: String,
    pub usage: ManagedSshKeyUsage,
}

#[derive(Debug)]
struct StagedImportedConnection {
    id: String,
    touched_keychain_ids: Vec<String>,
    touched_privilege_keychain_ids: Vec<String>,
    stale_old_keychain_ids: Vec<String>,
    stale_old_privilege_keychain_ids: Vec<String>,
}
