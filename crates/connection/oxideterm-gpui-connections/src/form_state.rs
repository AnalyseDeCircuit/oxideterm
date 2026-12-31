use crate::form_model;
#[cfg(not(target_family = "wasm"))]
use oxideterm_connections::{
    MoshProfile, MoshUdpPortSelection, RemoteDesktopProfile, SavedAuth, SavedConnection,
    SavedEtProfile, SavedEtTunnel, SavedEtTunnelEndpoint, SavedProxyHop, SerialProfile,
    TelnetProfile,
};
use std::fmt;

use crate::form_model::{
    AuthType, ConnectionInfo, ConnectionTerminalOptions, ConnectionX11ForwardingOptions,
    DEFAULT_SSH_CONNECT_TIMEOUT_SECONDS, DEFAULT_SSH_KEEP_ALIVE_COUNT_MAX,
    DEFAULT_SSH_KEEP_ALIVE_INTERVAL_SECONDS, MoshIpFamily, MoshPredictionMode,
    SavedUpstreamProxyProtocol, SshAlgorithmPreferences, SshChannelStrategy,
    StandaloneSftpTransferMode, TransportUsernameTransition, transport_port_replacement,
    transport_username_transition,
};
pub use crate::form_model::{
    ConnectionTransport as NewConnectionTransport, ET_DEFAULT_PORT_TEXT, ET_DEFAULT_SSH_PORT_TEXT,
    EtIpFamily, RDP_DEFAULT_PORT_TEXT, SSH_DEFAULT_PORT_TEXT, TELNET_DEFAULT_PORT_TEXT,
    VNC_DEFAULT_PORT_TEXT,
};

pub fn remote_desktop_protocol_for_transport(
    transport: NewConnectionTransport,
) -> Option<RemoteDesktopProtocol> {
    match transport {
        NewConnectionTransport::Rdp => Some(RemoteDesktopProtocol::Rdp),
        NewConnectionTransport::Vnc => Some(RemoteDesktopProtocol::Vnc),
        NewConnectionTransport::Spice => Some(RemoteDesktopProtocol::Spice),
        _ => None,
    }
}

/// Shared geometry keeps textarea rendering and IME hit testing aligned.
pub const CONNECTION_NOTES_LINE_HEIGHT: f32 = 20.0;
pub const CONNECTION_NOTES_MIN_HEIGHT: f32 = 84.0;
pub const CONNECTION_NOTES_VERTICAL_PADDING: f32 = 8.0;
use oxideterm_remote_desktop::{
    RemoteDesktopProtocol, RemoteDesktopProviderCapabilities, RemoteDesktopSessionOptions,
    RemoteDesktopVncCompression, RemoteDesktopVncImageQuality, RemoteDesktopVncOptions,
    RemoteDesktopVncSecurityPolicy, RemoteDesktopVncSessionMode,
};
use zeroize::Zeroize;
#[cfg(not(target_family = "wasm"))]
pub type FormSecret = String;
#[cfg(target_family = "wasm")]
pub type FormSecret = zeroize::Zeroizing<String>;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SshAuthTab {
    Password,
    DefaultKey,
    SshKey,
    ManagedKey,
    Certificate,
    Agent,
    TwoFactor,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SshAuthFamily {
    Password,
    Key,
    Agent,
    TwoFactor,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SshKeyAuthSource {
    DefaultKey,
    SshKey,
    ManagedKey,
    Certificate,
}

pub fn auth_family_from_tab(tab: SshAuthTab) -> SshAuthFamily {
    match tab {
        SshAuthTab::Password => SshAuthFamily::Password,
        SshAuthTab::DefaultKey
        | SshAuthTab::SshKey
        | SshAuthTab::ManagedKey
        | SshAuthTab::Certificate => SshAuthFamily::Key,
        SshAuthTab::Agent => SshAuthFamily::Agent,
        SshAuthTab::TwoFactor => SshAuthFamily::TwoFactor,
    }
}

pub fn key_source_from_tab(tab: SshAuthTab) -> Option<SshKeyAuthSource> {
    match tab {
        SshAuthTab::DefaultKey => Some(SshKeyAuthSource::DefaultKey),
        SshAuthTab::SshKey => Some(SshKeyAuthSource::SshKey),
        SshAuthTab::ManagedKey => Some(SshKeyAuthSource::ManagedKey),
        SshAuthTab::Certificate => Some(SshKeyAuthSource::Certificate),
        SshAuthTab::Password | SshAuthTab::Agent | SshAuthTab::TwoFactor => None,
    }
}

pub fn auth_tab_from_key_source(source: SshKeyAuthSource) -> SshAuthTab {
    match source {
        SshKeyAuthSource::DefaultKey => SshAuthTab::DefaultKey,
        SshKeyAuthSource::SshKey => SshAuthTab::SshKey,
        SshKeyAuthSource::ManagedKey => SshAuthTab::ManagedKey,
        SshKeyAuthSource::Certificate => SshAuthTab::Certificate,
    }
}

pub fn default_auth_tab_for_family(family: SshAuthFamily) -> SshAuthTab {
    match family {
        SshAuthFamily::Password => SshAuthTab::Password,
        // The grouped Key entry opens the file-key form first. Other key
        // sources are explicit choices inside the secondary selector.
        SshAuthFamily::Key => SshAuthTab::SshKey,
        SshAuthFamily::Agent => SshAuthTab::Agent,
        SshAuthFamily::TwoFactor => SshAuthTab::TwoFactor,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SavedConnectionPromptAction {
    Connect,
    Tunnel,
    Test,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NewConnectionSubmitAction {
    Connect,
    Save,
    SaveAndConnect,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NewConnectionFormMode {
    NewConnection,
    SavedConnectionPrompt,
    EditProperties,
    DuplicateTemplate,
}

impl NewConnectionFormMode {
    pub fn submits_saved_connection_properties(self) -> bool {
        matches!(self, Self::EditProperties | Self::DuplicateTemplate)
    }
}

pub fn new_connection_form_mode(
    editing_saved_connection_id: Option<&str>,
    duplicating_saved_connection_id: Option<&str>,
    prompt_action: Option<SavedConnectionPromptAction>,
) -> NewConnectionFormMode {
    if prompt_action.is_some() {
        NewConnectionFormMode::SavedConnectionPrompt
    } else if duplicating_saved_connection_id.is_some() {
        NewConnectionFormMode::DuplicateTemplate
    } else if editing_saved_connection_id.is_some() {
        NewConnectionFormMode::EditProperties
    } else {
        NewConnectionFormMode::NewConnection
    }
}

pub fn connection_icon_field_visible(
    mode: NewConnectionFormMode,
    drill_down_mode: bool,
    transport: NewConnectionTransport,
) -> bool {
    // Only persisted session assets expose custom icons in this shared form.
    mode != NewConnectionFormMode::SavedConnectionPrompt
        && !drill_down_mode
        && form_model::transport_is_persistable(transport)
}

pub use crate::NewConnectionSelect;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NewConnectionUpstreamProxyPolicy {
    UseGlobal,
    Direct,
    Custom,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NewConnectionUpstreamProxyAuth {
    None,
    Password,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ConnectionRouteTarget {
    #[default]
    Primary,
    StandaloneSftpSecondary,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum NewConnectionField {
    Name,
    LocalExecutable,
    LocalArgs,
    LocalCwd,
    SqlitePath,
    Host,
    Port,
    Username,
    RdpDomain,
    RdpAlternateShell,
    RdpWorkDir,
    VncRouteAddress,
    VncRepeaterId,
    SpiceTlsPort,
    SpiceHostSubject,
    SpiceTlsCiphers,
    SpiceProxy,
    Password,
    KeyPath,
    ManagedKeyId,
    CertPath,
    Passphrase,
    GssapiServerIdentity,
    IdentityAgent,
    Group,
    Notes,
    InitialRemotePath,
    ConnectTimeoutSeconds,
    KeepAliveIntervalSeconds,
    KeepAliveCountMax,
    StandaloneSftpSecondaryHost,
    StandaloneSftpSecondaryPort,
    StandaloneSftpSecondaryUsername,
    StandaloneSftpSecondaryPassword,
    StandaloneSftpSecondaryKeyPath,
    StandaloneSftpSecondaryManagedKeyId,
    StandaloneSftpSecondaryCertPath,
    StandaloneSftpSecondaryPassphrase,
    StandaloneSftpSecondaryGssapiServerIdentity,
    StandaloneSftpSecondaryIdentityAgent,
    StandaloneSftpSecondaryInitialRemotePath,
    StandaloneSftpSecondaryConnectTimeoutSeconds,
    StandaloneSftpSecondaryProxyCommand,
    StandaloneSftpSecondaryUpstreamProxyHost,
    StandaloneSftpSecondaryUpstreamProxyPort,
    StandaloneSftpSecondaryUpstreamProxyNoProxy,
    StandaloneSftpSecondaryUpstreamProxyUsername,
    StandaloneSftpSecondaryUpstreamProxyPassword,
    SshTerm,
    PostConnectCommand,
    #[cfg(not(target_family = "wasm"))]
    LoginExpect,
    #[cfg(not(target_family = "wasm"))]
    LoginPreviousPattern,
    #[cfg(not(target_family = "wasm"))]
    LoginPreviousLines,
    #[cfg(not(target_family = "wasm"))]
    LoginText,
    #[cfg(not(target_family = "wasm"))]
    LoginTimeout,
    DefaultProjectDirectory,
    PreConnectCommand,
    ProxyCommand,
    Color,
    IconBackgroundColor,
    JumpHost,
    JumpPort,
    JumpUsername,
    JumpPassword,
    JumpKeyPath,
    JumpManagedKeyId,
    JumpCertPath,
    JumpPassphrase,
    JumpGssapiServerIdentity,
    JumpIdentityAgent,
    UpstreamProxyHost,
    UpstreamProxyPort,
    UpstreamProxyNoProxy,
    UpstreamProxyUsername,
    UpstreamProxyPassword,
    SerialPortPath,
    SerialBaudRate,
    SerialProfileName,
    TelnetProfileName,
    ContainerShell,
    ContainerCommand,
    ContainerDebugImage,
    ContainerUser,
    ContainerWorkdir,
    BleProfileName,
    BleMtu,
    MoshServerExecutable,
    MoshUdpHost,
    MoshUdpPort,
    MoshLocale,
    EtPort,
    EtHostOverride,
    EtServerExecutable,
    EtServerFifo,
    EtDisconnectTimeout,
    EtTunnels,
    EtReverseTunnels,
    EtJumphostHost,
    EtJumphostSshPort,
    EtJumphostEtPort,
    EtJumphostUsername,
    EtJumphostPassword,
    EtJumphostKeyPath,
    EtJumphostKeyPassphrase,
    EtJumphostServerExecutable,
    EtJumphostServerFifo,
    TunnelTargetHost,
    TunnelTargetPort,
}

impl NewConnectionField {
    /// Identifies fields whose plaintext must stay out of the platform text and clipboard APIs.
    pub fn is_secret(self) -> bool {
        use NewConnectionField::*;
        matches!(
            self,
            Password
                | Passphrase
                | JumpPassword
                | JumpPassphrase
                | EtJumphostPassword
                | EtJumphostKeyPassphrase
                | UpstreamProxyPassword
                | StandaloneSftpSecondaryPassword
                | StandaloneSftpSecondaryPassphrase
                | StandaloneSftpSecondaryUpstreamProxyPassword
        )
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RemoteDesktopSessionFeature {
    ClipboardText,
    ClipboardImages,
    ClipboardFiles,
    AudioPlayback,
    AudioCapture,
    MultiMonitor,
    DisableRdpGraphicsPipeline,
    DisableVncExtendedClipboard,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RemoteDesktopVncPreference {
    Route(oxideterm_remote_desktop::VncRoute),
    Depth(oxideterm_remote_desktop::VncDepth),
    Security(RemoteDesktopVncSecurityPolicy),
    SessionMode(RemoteDesktopVncSessionMode),
    ImageQuality(RemoteDesktopVncImageQuality),
    Compression(RemoteDesktopVncCompression),
}

/// Reads one VNC preference for segmented-control rendering.
pub fn remote_desktop_vnc_preference_selected(
    options: &RemoteDesktopVncOptions,
    preference: RemoteDesktopVncPreference,
) -> bool {
    match preference {
        RemoteDesktopVncPreference::Route(v) => options.route == v,
        RemoteDesktopVncPreference::Depth(v) => options.depth == v,
        RemoteDesktopVncPreference::Security(value) => options.security_policy == value,
        RemoteDesktopVncPreference::SessionMode(value) => options.session_mode == value,
        RemoteDesktopVncPreference::ImageQuality(value) => options.image_quality == value,
        RemoteDesktopVncPreference::Compression(value) => options.compression == value,
    }
}

/// Applies only the VNC preference represented by the selected segment.
pub fn apply_remote_desktop_vnc_preference(
    options: &mut RemoteDesktopVncOptions,
    preference: RemoteDesktopVncPreference,
) {
    match preference {
        RemoteDesktopVncPreference::Route(v) => options.route = v,
        RemoteDesktopVncPreference::Depth(v) => options.depth = v,
        RemoteDesktopVncPreference::Security(value) => options.security_policy = value,
        RemoteDesktopVncPreference::SessionMode(value) => options.session_mode = value,
        RemoteDesktopVncPreference::ImageQuality(value) => options.image_quality = value,
        RemoteDesktopVncPreference::Compression(value) => options.compression = value,
    }
}

/// Keeps provider support separate from the user's per-session selection.
pub fn remote_desktop_feature_supported(
    capabilities: &RemoteDesktopProviderCapabilities,
    feature: RemoteDesktopSessionFeature,
) -> bool {
    match feature {
        RemoteDesktopSessionFeature::ClipboardText => capabilities.clipboard_text,
        RemoteDesktopSessionFeature::ClipboardImages => capabilities.clipboard_data,
        RemoteDesktopSessionFeature::ClipboardFiles => capabilities.clipboard_files,
        RemoteDesktopSessionFeature::AudioPlayback => capabilities.audio_playback,
        RemoteDesktopSessionFeature::AudioCapture => capabilities.audio_capture,
        RemoteDesktopSessionFeature::MultiMonitor => capabilities.multi_monitor,
        // Compatibility controls are client policy rather than provider capabilities.
        RemoteDesktopSessionFeature::DisableRdpGraphicsPipeline
        | RemoteDesktopSessionFeature::DisableVncExtendedClipboard => true,
    }
}

/// Reads one feature without duplicating the nested options layout in the view.
pub fn remote_desktop_feature_selected(
    options: &RemoteDesktopSessionOptions,
    feature: RemoteDesktopSessionFeature,
) -> bool {
    match feature {
        RemoteDesktopSessionFeature::ClipboardText => options.clipboard.text,
        RemoteDesktopSessionFeature::ClipboardImages => options.clipboard.images,
        RemoteDesktopSessionFeature::ClipboardFiles => options.clipboard.files,
        RemoteDesktopSessionFeature::AudioPlayback => options.audio.playback,
        RemoteDesktopSessionFeature::AudioCapture => options.audio.capture,
        RemoteDesktopSessionFeature::MultiMonitor => options.display.use_all_monitors,
        RemoteDesktopSessionFeature::DisableRdpGraphicsPipeline => {
            options.rdp.disable_graphics_pipeline
        }
        RemoteDesktopSessionFeature::DisableVncExtendedClipboard => {
            options.vnc.disable_extended_clipboard
        }
    }
}

/// Mutates only the option represented by the clicked feature row.
pub fn toggle_remote_desktop_feature(
    options: &mut RemoteDesktopSessionOptions,
    feature: RemoteDesktopSessionFeature,
) {
    let selected = remote_desktop_feature_selected(options, feature);
    match feature {
        RemoteDesktopSessionFeature::ClipboardText => options.clipboard.text = !selected,
        RemoteDesktopSessionFeature::ClipboardImages => options.clipboard.images = !selected,
        RemoteDesktopSessionFeature::ClipboardFiles => options.clipboard.files = !selected,
        RemoteDesktopSessionFeature::AudioPlayback => options.audio.playback = !selected,
        RemoteDesktopSessionFeature::AudioCapture => options.audio.capture = !selected,
        RemoteDesktopSessionFeature::MultiMonitor => {
            options.display.use_all_monitors = !selected;
        }
        RemoteDesktopSessionFeature::DisableRdpGraphicsPipeline => {
            options.rdp.disable_graphics_pipeline = !selected;
        }
        RemoteDesktopSessionFeature::DisableVncExtendedClipboard => {
            options.vnc.disable_extended_clipboard = !selected;
        }
    }
}

#[derive(Clone, PartialEq)]
pub struct NewConnectionProxyHop {
    pub shared_credential_id: Option<String>,
    pub(crate) login_credential_awaits_endpoint: bool,
    pub totp_credential_id: Option<String>,
    pub totp_picker_expanded: bool,
    pub saved_connection_id: String,
    pub persisted_proxy_hop_index: Option<usize>,
    pub host: String,
    pub port: String,
    pub username: String,
    pub auth_tab: SshAuthTab,
    pub password: FormSecret,
    pub empty_password: bool,
    pub key_path: String,
    pub managed_key_id: String,
    pub cert_path: String,
    pub passphrase: FormSecret,
    pub gssapi_enabled: bool,
    pub gssapi_server_identity: String,
    pub gssapi_delegate_credentials: bool,
    pub agent_forwarding: bool,
    pub identity_agent: String,
    pub agent_forwarding_socket: Option<String>,
    pub legacy_ssh_compatibility: bool,
    pub ssh_algorithms: SshAlgorithmPreferences,
}

impl fmt::Debug for NewConnectionProxyHop {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("NewConnectionProxyHop")
            .field("saved_connection_id", &self.saved_connection_id)
            .field("persisted_proxy_hop_index", &self.persisted_proxy_hop_index)
            .field("host", &self.host)
            .field("port", &self.port)
            .field("username", &self.username)
            .field("auth_tab", &self.auth_tab)
            .field("password", &"[redacted secret]")
            .field("key_path", &self.key_path)
            .field("managed_key_id", &self.managed_key_id)
            .field("cert_path", &self.cert_path)
            .field("passphrase", &"[redacted secret]")
            .field("gssapi_enabled", &self.gssapi_enabled)
            .field(
                "gssapi_server_identity_configured",
                &!self.gssapi_server_identity.trim().is_empty(),
            )
            .field(
                "gssapi_delegate_credentials",
                &self.gssapi_delegate_credentials,
            )
            .field("agent_forwarding", &self.agent_forwarding)
            .field(
                "identity_agent_configured",
                &identity_agent_selector(&self.identity_agent).is_some(),
            )
            .field(
                "agent_forwarding_socket_configured",
                &self.agent_forwarding_socket.is_some(),
            )
            .field("legacy_ssh_compatibility", &self.legacy_ssh_compatibility)
            .finish()
    }
}

impl NewConnectionProxyHop {
    pub fn new() -> Self {
        Self {
            shared_credential_id: None,
            login_credential_awaits_endpoint: false,
            totp_credential_id: None,
            totp_picker_expanded: false,
            saved_connection_id: String::new(),
            persisted_proxy_hop_index: None,
            host: String::new(),
            port: SSH_DEFAULT_PORT_TEXT.to_string(),
            username: String::new(),
            auth_tab: SshAuthTab::SshKey,
            password: FormSecret::default(),
            empty_password: false,
            key_path: String::new(),
            managed_key_id: String::new(),
            cert_path: String::new(),
            passphrase: FormSecret::default(),
            gssapi_enabled: false,
            gssapi_server_identity: String::new(),
            gssapi_delegate_credentials: false,
            agent_forwarding: false,
            identity_agent: String::new(),
            agent_forwarding_socket: None,
            legacy_ssh_compatibility: false,
            ssh_algorithms: form_model::SshAlgorithmPreferences::default(),
        }
    }

    #[cfg(not(target_family = "wasm"))]
    pub fn from_saved(persisted_proxy_hop_index: usize, hop: &SavedProxyHop) -> Self {
        // Reopen only route metadata; protected credentials stay in their current owner.
        Self {
            shared_credential_id: hop.auth.shared_credential_id().map(str::to_owned),
            login_credential_awaits_endpoint: false,
            totp_credential_id: hop.totp_credential_id.clone(),
            totp_picker_expanded: false,
            saved_connection_id: hop.saved_connection_id.clone().unwrap_or_default(),
            persisted_proxy_hop_index: Some(persisted_proxy_hop_index),
            host: hop.host.clone(),
            port: hop.port.to_string(),
            username: hop.username.clone(),
            auth_tab: ssh_auth_tab_from_saved_auth(&hop.auth),
            password: FormSecret::default(),
            empty_password: hop.auth.uses_empty_password(),
            key_path: hop.auth.key_path().unwrap_or_default().to_string(),
            managed_key_id: hop.auth.managed_key_id().unwrap_or_default().to_string(),
            cert_path: hop.auth.cert_path().unwrap_or_default().to_string(),
            passphrase: FormSecret::default(),
            gssapi_enabled: hop.auth.gssapi_options().is_some(),
            gssapi_server_identity: hop
                .auth
                .gssapi_options()
                .and_then(|(identity, _)| identity.map(ToOwned::to_owned))
                .unwrap_or_default(),
            gssapi_delegate_credentials: hop
                .auth
                .gssapi_options()
                .is_some_and(|(_, delegate)| delegate),
            agent_forwarding: hop.agent_forwarding,
            identity_agent: hop.identity_agent.clone().unwrap_or_default(),
            agent_forwarding_socket: hop.agent_forwarding_socket.clone(),
            legacy_ssh_compatibility: hop.legacy_ssh_compatibility,
            ssh_algorithms: hop.ssh_algorithms.clone(),
        }
    }

    pub(crate) fn source_connection_id(&self) -> Option<String> {
        let id = self.saved_connection_id.trim();
        (!id.is_empty()).then(|| id.to_owned())
    }

    // A persisted hop owns its credentials independently of its display name source.
    pub(crate) fn selected_auth_source(&self) -> Option<&str> {
        (self.persisted_proxy_hop_index.is_none() && !self.saved_connection_id.is_empty())
            .then_some(self.saved_connection_id.as_str())
    }

    pub fn complete(&self) -> bool {
        !self.host.trim().is_empty() && !self.username.trim().is_empty()
    }

    pub fn select_login_credential(&mut self, id: Option<String>) {
        if self.shared_credential_id == id {
            return;
        }
        // A credential selected before an endpoint is filled remains selected during initial typing.
        self.login_credential_awaits_endpoint = id.is_some()
            && (self.host.trim().is_empty()
                || self.username.trim().is_empty()
                || self.port.trim().parse::<u16>().is_err());
        self.shared_credential_id = id;
        self.key_path.clear();
        self.cert_path.clear();
        self.managed_key_id.clear();
        self.zeroize_secret_drafts();
        self.empty_password = false;
        self.auth_tab = SshAuthTab::Password;
        // A manual choice replaces both the selected host's credentials and the prior hop owner.
        self.saved_connection_id.clear();
        self.persisted_proxy_hop_index = None;
    }

    pub fn has_explicit_secret_draft(&self) -> bool {
        match self.auth_tab {
            SshAuthTab::Password => self.empty_password || !self.password.is_empty(),
            SshAuthTab::DefaultKey
            | SshAuthTab::SshKey
            | SshAuthTab::ManagedKey
            | SshAuthTab::Certificate => !self.passphrase.is_empty(),
            SshAuthTab::Agent | SshAuthTab::TwoFactor => false,
        }
    }

    #[cfg(not(target_family = "wasm"))]
    pub fn matches_saved_connection(&self, connection: &SavedConnection) -> bool {
        // A saved secret is reusable only while every authentication endpoint field still
        // matches the selected connection, preventing credentials from reaching an edited host.
        self.saved_connection_id == connection.id
            && self.shared_credential_id.as_deref() == connection.auth.shared_credential_id()
            && self.totp_credential_id == connection.options.totp_credential_id
            && self.host.trim() == connection.host
            && self.port.trim().parse::<u16>().ok() == Some(connection.port)
            && self.username.trim() == connection.username
            && self.auth_tab == ssh_auth_tab_from_saved_auth(&connection.auth)
            && self.empty_password == connection.auth.uses_empty_password()
            && self.key_path.trim() == connection.auth.key_path().unwrap_or_default()
            && self.cert_path.trim() == connection.auth.cert_path().unwrap_or_default()
            && self.managed_key_id.trim() == connection.auth.managed_key_id().unwrap_or_default()
            && self.gssapi_server_identity.trim()
                == connection
                    .auth
                    .gssapi_options()
                    .and_then(|(identity, _)| identity)
                    .unwrap_or_default()
            && self.gssapi_delegate_credentials
                == connection
                    .auth
                    .gssapi_options()
                    .is_some_and(|(_, delegate)| delegate)
    }

    fn zeroize_secret_drafts(&mut self) {
        self.password.zeroize();
        self.passphrase.zeroize();
    }

    pub fn apply_saved_connection(&mut self, connection: &ConnectionInfo) {
        self.login_credential_awaits_endpoint = false;
        self.shared_credential_id = connection.shared_credential_id.clone();
        self.totp_credential_id = connection.totp_credential_id.clone();
        self.saved_connection_id = connection.id.clone();
        self.empty_password = connection.empty_password;
        self.persisted_proxy_hop_index = None;
        self.host = connection.host.clone();
        self.port = connection.port.to_string();
        self.username = connection.username.clone();
        self.auth_tab = match connection.auth_type {
            AuthType::Shared | AuthType::Password => SshAuthTab::Password,
            AuthType::Key
                if connection
                    .key_path
                    .as_deref()
                    .unwrap_or_default()
                    .is_empty() =>
            {
                SshAuthTab::DefaultKey
            }
            AuthType::Key => SshAuthTab::SshKey,
            AuthType::ManagedKey => SshAuthTab::ManagedKey,
            AuthType::Certificate => SshAuthTab::Certificate,
            AuthType::KeyboardInteractive => SshAuthTab::TwoFactor,
            AuthType::Agent => SshAuthTab::Agent,
        };
        // ConnectionInfo is metadata-only. Keep keychain-backed passwords and
        // passphrases out of the form when reusing a saved connection as a hop.
        self.password.zeroize();
        self.passphrase.zeroize();
        self.key_path = connection.key_path.clone().unwrap_or_default();
        self.cert_path = connection.cert_path.clone().unwrap_or_default();
        self.managed_key_id = connection.managed_key_id.clone().unwrap_or_default();
        self.gssapi_enabled = connection.gssapi_authentication;
        self.gssapi_server_identity = connection
            .gssapi_server_identity
            .clone()
            .unwrap_or_default();
        self.gssapi_delegate_credentials = connection.gssapi_delegate_credentials;
        self.agent_forwarding = connection.agent_forwarding;
        self.identity_agent = connection.identity_agent.clone().unwrap_or_default();
        self.agent_forwarding_socket = connection.agent_forwarding_socket.clone();
        self.legacy_ssh_compatibility = connection.legacy_ssh_compatibility;
        self.ssh_algorithms = connection.ssh_algorithms.clone();
    }
}

#[cfg(not(target_family = "wasm"))]
pub fn ssh_auth_tab_from_saved_auth(auth: &SavedAuth) -> SshAuthTab {
    match auth.conventional_fallback() {
        SavedAuth::Shared { .. } | SavedAuth::Password { .. } => SshAuthTab::Password,
        SavedAuth::Key { key_path, .. } if key_path.is_empty() => SshAuthTab::DefaultKey,
        SavedAuth::Key { .. } => SshAuthTab::SshKey,
        SavedAuth::ManagedKey { .. } => SshAuthTab::ManagedKey,
        SavedAuth::Certificate { .. } => SshAuthTab::Certificate,
        SavedAuth::KeyboardInteractive => SshAuthTab::TwoFactor,
        SavedAuth::Agent => SshAuthTab::Agent,
        SavedAuth::KerberosPreferred { .. } => unreachable!("fallback authentication is flattened"),
    }
}

impl Drop for NewConnectionProxyHop {
    fn drop(&mut self) {
        // Proxy credentials remain in one form owner and are scrubbed on removal.
        self.zeroize_secret_drafts();
    }
}

pub struct StandaloneSftpSecondaryForm {
    pub shared_credential_id: Option<String>,
    pub(crate) login_credential_awaits_endpoint: bool,
    pub host: String,
    pub port: String,
    pub username: String,
    pub auth_tab: SshAuthTab,
    pub password: FormSecret,
    pub empty_password: bool,
    pub password_keychain_id: Option<String>,
    pub password_visible: bool,
    pub key_path: String,
    pub managed_key_id: String,
    pub cert_path: String,
    pub passphrase: FormSecret,
    pub gssapi_enabled: bool,
    pub gssapi_server_identity: String,
    pub gssapi_delegate_credentials: bool,
    pub passphrase_visible: bool,
    pub save_password: bool,
    pub identity_agent: String,
    pub agent_available: Option<bool>,
    pub legacy_ssh_compatibility: bool,
    pub ssh_algorithms: SshAlgorithmPreferences,
    pub connect_timeout_seconds: u64,
    /// Preserves transient invalid input while the numeric value fails closed at zero.
    pub connect_timeout_seconds_text: String,
    pub initial_remote_path: String,
    pub proxy_hops: Vec<NewConnectionProxyHop>,
    pub proxy_chain_expanded: bool,
    pub proxy_command_enabled: bool,
    pub proxy_command: FormSecret,
    pub proxy_command_keychain_id: Option<String>,
    pub upstream_proxy_policy: NewConnectionUpstreamProxyPolicy,
    pub upstream_proxy_protocol: SavedUpstreamProxyProtocol,
    pub upstream_proxy_host: String,
    pub upstream_proxy_port: String,
    pub upstream_proxy_auth: NewConnectionUpstreamProxyAuth,
    pub upstream_proxy_username: String,
    pub upstream_proxy_password: FormSecret,
    pub upstream_proxy_password_keychain_id: Option<String>,
    pub upstream_proxy_remote_dns: bool,
    pub upstream_proxy_no_proxy: String,
}

impl Default for StandaloneSftpSecondaryForm {
    fn default() -> Self {
        Self {
            shared_credential_id: None,
            login_credential_awaits_endpoint: false,
            host: String::new(),
            port: SSH_DEFAULT_PORT_TEXT.to_string(),
            username: "root".to_string(),
            auth_tab: SshAuthTab::Password,
            password: FormSecret::default(),
            empty_password: false,
            password_keychain_id: None,
            password_visible: false,
            key_path: String::new(),
            managed_key_id: String::new(),
            cert_path: String::new(),
            passphrase: FormSecret::default(),
            gssapi_enabled: false,
            gssapi_server_identity: String::new(),
            gssapi_delegate_credentials: false,
            passphrase_visible: false,
            save_password: false,
            identity_agent: String::new(),
            agent_available: None,
            legacy_ssh_compatibility: false,
            ssh_algorithms: form_model::SshAlgorithmPreferences::default(),
            connect_timeout_seconds: DEFAULT_SSH_CONNECT_TIMEOUT_SECONDS,
            connect_timeout_seconds_text: DEFAULT_SSH_CONNECT_TIMEOUT_SECONDS.to_string(),
            initial_remote_path: String::new(),
            proxy_hops: Vec::new(),
            proxy_chain_expanded: false,
            proxy_command_enabled: false,
            proxy_command: FormSecret::default(),
            proxy_command_keychain_id: None,
            upstream_proxy_policy: NewConnectionUpstreamProxyPolicy::UseGlobal,
            upstream_proxy_protocol: SavedUpstreamProxyProtocol::Socks5,
            upstream_proxy_host: "127.0.0.1".to_string(),
            upstream_proxy_port: "1080".to_string(),
            upstream_proxy_auth: NewConnectionUpstreamProxyAuth::None,
            upstream_proxy_username: String::new(),
            upstream_proxy_password: FormSecret::default(),
            upstream_proxy_password_keychain_id: None,
            upstream_proxy_remote_dns: true,
            upstream_proxy_no_proxy: String::new(),
        }
    }
}

impl fmt::Debug for StandaloneSftpSecondaryForm {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("StandaloneSftpSecondaryForm")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("username", &self.username)
            .field("auth_tab", &self.auth_tab)
            .field("password", &"[redacted secret]")
            .field("password_keychain_id", &self.password_keychain_id)
            .field("key_path", &self.key_path)
            .field("managed_key_id", &self.managed_key_id)
            .field("cert_path", &self.cert_path)
            .field("passphrase", &"[redacted secret]")
            .field("gssapi_enabled", &self.gssapi_enabled)
            .field(
                "gssapi_server_identity_configured",
                &!self.gssapi_server_identity.trim().is_empty(),
            )
            .field(
                "gssapi_delegate_credentials",
                &self.gssapi_delegate_credentials,
            )
            .field("save_password", &self.save_password)
            .field(
                "identity_agent_configured",
                &identity_agent_selector(&self.identity_agent).is_some(),
            )
            .field("legacy_ssh_compatibility", &self.legacy_ssh_compatibility)
            .field("connect_timeout_seconds", &self.connect_timeout_seconds)
            .field("initial_remote_path", &self.initial_remote_path)
            .field("proxy_hops", &self.proxy_hops)
            .field("proxy_chain_expanded", &self.proxy_chain_expanded)
            .field("proxy_command_enabled", &self.proxy_command_enabled)
            .field("proxy_command", &"[redacted secret]")
            .field("proxy_command_keychain_id", &self.proxy_command_keychain_id)
            .field("upstream_proxy_policy", &self.upstream_proxy_policy)
            .field("upstream_proxy_protocol", &self.upstream_proxy_protocol)
            .field("upstream_proxy_host", &self.upstream_proxy_host)
            .field("upstream_proxy_port", &self.upstream_proxy_port)
            .field("upstream_proxy_auth", &self.upstream_proxy_auth)
            .field("upstream_proxy_username", &self.upstream_proxy_username)
            .field("upstream_proxy_password", &"[redacted secret]")
            .field(
                "upstream_proxy_password_keychain_id",
                &self.upstream_proxy_password_keychain_id,
            )
            .field("upstream_proxy_remote_dns", &self.upstream_proxy_remote_dns)
            .field("upstream_proxy_no_proxy", &self.upstream_proxy_no_proxy)
            .finish()
    }
}

impl StandaloneSftpSecondaryForm {
    pub fn select_login_credential(&mut self, id: Option<String>) {
        if id == self.shared_credential_id {
            return;
        }
        self.login_credential_awaits_endpoint = id.is_some()
            && (self.host.trim().is_empty()
                || self.username.trim().is_empty()
                || self.port.trim().parse::<u16>().is_err());
        self.shared_credential_id = id;
        self.auth_tab = SshAuthTab::Password;
        self.password.zeroize();
        self.passphrase.zeroize();
        self.key_path.clear();
        self.cert_path.clear();
        self.managed_key_id.clear();
        self.empty_password = false;
        self.password_keychain_id = None;
        self.save_password = false;
        self.password_visible = false;
        self.passphrase_visible = false;
    }

    fn zeroize_secret_drafts(&mut self) {
        self.password.zeroize();
        self.passphrase.zeroize();
        self.proxy_command.zeroize();
        self.upstream_proxy_password.zeroize();
        for hop in &mut self.proxy_hops {
            hop.zeroize_secret_drafts();
        }
    }
}

impl Drop for StandaloneSftpSecondaryForm {
    fn drop(&mut self) {
        // The second endpoint owns its drafts independently and scrubs them on form teardown.
        self.zeroize_secret_drafts();
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConnectionFormDrawer {
    Route,
    SshSecurity,
    SshAlgorithms,
    Terminal,
    LoginActions,
    Notes,
    MoshOptions,
    EtOptions,
    RemoteFeatures,
    VncPreferences,
    SerialParameters,
    BleTransportOptions,
    FtpOptions,
    StandaloneSftpPrimary,
    StandaloneSftpSecondary,
}

/// An asynchronous launch retains the initiator even after its UI or plugin request returns.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TerminalLaunchOrigin {
    Manual,
    /// Only the originating sidebar may react to a deferred manual launch.
    Sidebar(u64),
    #[default]
    Other,
}

pub struct NewConnectionForm {
    #[cfg(not(target_family = "wasm"))]
    pub batch_edit: Option<Box<crate::batch_edit::BatchEdit>>,
    pub terminal_origin: TerminalLaunchOrigin,
    #[cfg(not(target_family = "wasm"))]
    pub discovery_origin: Option<oxideterm_discovery::DiscoveryOrigin>,
    #[cfg(not(target_family = "wasm"))]
    pub saved_identity: Option<oxideterm_connections::SavedSshIdentity>,
    #[cfg(not(target_family = "wasm"))]
    pub(crate) ssh_config_auth: Option<Box<oxideterm_connections::SshImportPolicy>>,
    #[cfg(not(target_family = "wasm"))]
    pub(crate) host_tool_source_node: Option<oxideterm_ssh::NodeId>,
    pub tunnel_startup: bool,
    pub tunnel_target_host: String,
    pub tunnel_target_port: String,
    pub shared_credential_id: Option<String>,
    pub(crate) login_credential_awaits_endpoint: bool,
    pub totp_credential_id: Option<String>,
    // Reauthentication submits into the existing logical session, never a second sidebar row.
    pub standalone_connection_id: Option<String>,
    pub transport: NewConnectionTransport,
    pub local_profile_id: Option<String>,
    pub local_executable: String,
    pub local_args: String,
    pub local_cwd: String,
    pub sqlite_profile_id: Option<String>,
    pub sqlite_path: String,
    pub sqlite_read_only: bool,
    /// Selects a discovered shell without retaining environment credentials.
    pub local_shell_id: Option<String>,
    pub name: String,
    pub host: String,
    pub port: String,
    pub username: String,
    pub auth_tab: SshAuthTab,
    pub gssapi_enabled: bool,
    pub gssapi_server_identity: String,
    pub gssapi_delegate_credentials: bool,
    pub gssapi_credentials_available: Option<bool>,
    pub gssapi_credentials_check_pending: bool,
    pub password: FormSecret,
    pub empty_password: bool,
    pub remote_desktop_read_only: bool,
    pub remote_desktop_session_options: RemoteDesktopSessionOptions,
    /// Identifies an existing RDP/VNC asset without overloading SSH edit state.
    pub remote_desktop_profile_id: Option<String>,
    pub rdp_domain: String,
    pub rdp_shared_folder: Option<std::path::PathBuf>,
    pub rdp_shared_folder_writable: bool,
    pub spice_tls_port_text: String,
    /// References saved SSH metadata only; credentials remain in the protected store.
    pub remote_desktop_ssh_gateway_connection_id: Option<String>,
    /// Identifies an existing Mosh asset without creating an SSH node edit owner.
    pub mosh_profile_id: Option<String>,
    pub et_profile_id: Option<String>,
    /// Identifies an existing serial asset without changing a live serial session.
    pub serial_profile_id: Option<String>,
    /// Identifies an existing Telnet asset without changing a live Telnet session.
    pub telnet_profile_id: Option<String>,
    pub telnet_input_line_ending: form_model::SerialLineEnding,
    pub telnet_output_line_ending: form_model::SerialLineEnding,
    /// Keeps the custom TERM text field open when the user chooses "Custom..." or edits a non-preset value.
    pub terminal_term_custom: bool,
    pub ftp_profile_id: Option<String>,
    pub ftp_tls: bool,
    pub ftp_passive_mode: form_model::FtpPassiveMode,
    pub ftp_login_prompt: bool,
    #[cfg(not(target_family = "wasm"))]
    pub ftp_attempt: Option<(uuid::Uuid, tokio_util::sync::CancellationToken)>,
    /// Identifies an independent SFTP asset without creating a NodeRouter node.
    pub standalone_sftp_profile_id: Option<String>,
    /// Controls whether the dual-pane SFTP surface has one or two authenticated remotes.
    pub standalone_sftp_transfer_mode: StandaloneSftpTransferMode,
    /// Owns the second endpoint only while editing a remote-to-remote profile.
    pub standalone_sftp_secondary: StandaloneSftpSecondaryForm,
    pub saved_password_keychain_id: Option<String>,
    pub password_loaded: bool,
    // A revealed value is presentation state until the user edits it.
    pub password_from_store: bool,
    pub password_load_id: Option<u64>,
    pub password_load_error: Option<SavedPasswordLoadError>,
    pub password_visible: bool,
    pub key_path: String,
    pub managed_key_id: String,
    pub cert_path: String,
    pub passphrase: FormSecret,
    pub passphrase_visible: bool,
    pub save_password: bool,
    pub group: String,
    pub notes: String,
    pub sftp_initial_remote_path: String,
    pub post_connect_command: String,
    #[cfg(not(target_family = "wasm"))]
    pub login_editor: crate::login_actions::LoginEditor,
    pub default_project_directory: String,
    pub pre_connect_command: String,
    pub proxy_command_enabled: bool,
    pub proxy_command: FormSecret,
    pub proxy_command_keychain_id: Option<String>,
    pub color: String,
    pub icon_background_color: String,
    pub icon: String,
    pub icon_picker_expanded: bool,
    // None uses the default expanded state; user toggles remain transient UI state.
    pub basic_section_expanded: Option<bool>,
    pub authentication_section_expanded: Option<bool>,
    pub route_section_expanded: Option<bool>,
    pub standalone_sftp_secondary_route_section_expanded: Option<bool>,
    pub ssh_options_section_expanded: Option<bool>,
    pub terminal_section_expanded: Option<bool>,
    pub appearance_section_expanded: Option<bool>,
    pub remote_gateway_section_expanded: Option<bool>,
    pub vnc_preferences_section_expanded: Option<bool>,
    pub remote_features_section_expanded: Option<bool>,
    pub serial_parameters_section_expanded: Option<bool>,
    pub mosh_options_section_expanded: Option<bool>,
    pub sftp_options_section_expanded: Option<bool>,
    pub local_shell_section_expanded: Option<bool>,
    /// Keeps the uncommon transport group out of the primary list until requested.
    pub advanced_connections_expanded: bool,
    /// Single-open in-place capability drawer shown below the composer chip rail.
    pub active_drawer: Option<ConnectionFormDrawer>,
    /// Floating categorized protocol picker opened from the header transport pill.
    pub transport_picker_open: bool,
    /// Floating icon and accent color picker opened from the header session avatar.
    pub appearance_popover_open: bool,
    /// Expands the optional TOTP selector inside the authentication card on demand.
    pub totp_picker_expanded: bool,
    pub tags: Vec<String>,
    pub proxy_hops: Vec<NewConnectionProxyHop>,
    pub proxy_chain_expanded: bool,
    pub jump_server_form: Option<NewConnectionProxyHop>,
    /// Identifies a hop temporarily moved into the editor so cancel can restore it in place.
    pub jump_server_edit_index: Option<usize>,
    /// Selects which independently owned endpoint receives the pending jump host.
    pub jump_server_target: ConnectionRouteTarget,
    pub upstream_proxy_policy: NewConnectionUpstreamProxyPolicy,
    pub upstream_proxy_protocol: SavedUpstreamProxyProtocol,
    pub upstream_proxy_host: String,
    pub upstream_proxy_port: String,
    pub upstream_proxy_auth: NewConnectionUpstreamProxyAuth,
    pub upstream_proxy_username: String,
    pub upstream_proxy_password: FormSecret,
    pub upstream_proxy_password_keychain_id: Option<String>,
    pub upstream_proxy_remote_dns: bool,
    pub upstream_proxy_no_proxy: String,
    pub agent_forwarding: bool,
    pub identity_agent: String,
    pub agent_forwarding_socket: Option<String>,
    pub legacy_ssh_compatibility: bool,
    pub ssh_algorithms: SshAlgorithmPreferences,
    pub ssh_algorithm_selected: Option<String>,
    pub ssh_algorithm_menu: Option<(String, gpui::Point<gpui::Pixels>)>,
    pub ssh_algorithm_editor_category: form_model::SshAlgorithmCategory,
    pub connect_timeout_seconds: u64,
    /// Preserves transient invalid input while the numeric value fails closed at zero.
    pub connect_timeout_seconds_text: String,
    pub keep_alive_interval_seconds: u32,
    pub keep_alive_interval_seconds_text: String,
    pub keep_alive_count_max: u32,
    pub keep_alive_count_max_text: String,
    pub dedicated_new_terminal_connection: bool,
    pub remote_env_detection: bool,
    pub sftp_on_connect_policy: form_model::ConnectionSftpOnConnectPolicy,
    pub ssh_tools: form_model::ConnectionSshTools,
    pub ssh_channel_strategy: SshChannelStrategy,
    pub x11_forwarding: ConnectionX11ForwardingOptions,
    pub macos_xquartz_status: Option<form_model::MacOsXQuartzStatus>,
    pub macos_xquartz_check_pending: bool,
    pub macos_xquartz_brew_copied: bool,
    pub windows_x11_status: Option<form_model::WindowsX11Status>,
    pub windows_x11_check_pending: bool,
    pub terminal: ConnectionTerminalOptions,
    pub agent_available: Option<bool>,
    pub save_connection: bool,
    pub field_focused: bool,
    pub focused_field: NewConnectionField,
    pub selected_field: Option<NewConnectionField>,
    pub error: Option<String>,
    // Success styling remains bound to the exact feedback message that produced it.
    pub success_feedback_message: Option<String>,
    pub pending: bool,
    pub serial_ports: Vec<form_model::SerialPortInfo>,
    pub serial_ports_loading: bool,
    pub(crate) serial_scan: Option<std::sync::Arc<()>>,
    #[cfg(not(target_family = "wasm"))]
    pub serial_open: Option<uuid::Uuid>,
    pub serial_port_path: String,
    pub serial_baud_rate: String,
    pub serial_data_bits: u8,
    pub serial_stop_bits: u8,
    pub serial_parity: form_model::SerialParity,
    pub serial_flow_control: form_model::SerialFlowControl,
    pub serial_profile_name: String,
    pub ble: BleFormState,
    pub container: ContainerFormState,
    pub telnet_profile_name: String,
    pub mosh_server_executable: String,
    pub mosh_udp_host: String,
    pub mosh_udp_port: String,
    pub mosh_locale: String,
    pub mosh_ip_family: MoshIpFamily,
    pub mosh_prediction: MoshPredictionMode,
    pub et_port: String,
    pub et_host_override: String,
    pub et_server_executable: String,
    pub et_server_fifo: String,
    pub et_disconnect_timeout_secs: String,
    pub et_tunnels: String,
    pub et_reverse_tunnels: String,
    pub et_jumphost_host: String,
    pub et_jumphost_ssh_port: String,
    pub et_jumphost_et_port: String,
    pub et_jumphost_username: String,
    pub et_jumphost_password: String,
    pub et_jumphost_key_path: String,
    pub et_jumphost_key_passphrase: String,
    pub et_jumphost_server_executable: String,
    pub et_jumphost_server_fifo: String,
    pub et_ip_family: EtIpFamily,
    pub et_jumphost_enabled: bool,
    pub et_jumphost_auth_tab: SshAuthTab,
    pub et_jumphost_saved_password_keychain_id: Option<String>,
}

/// Discovered GATT service summary surfaced by browser Web Bluetooth.
#[cfg(target_family = "wasm")]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WebBleServiceSummary {
    pub uuid: uuid::Uuid,
    pub label: String,
    pub has_write: bool,
    pub has_write_without_response: bool,
    pub has_notify: bool,
}

/// BLE-specific draft and discovery view state of the new-connection form.
/// Grouped so the shared form draft keeps other transports' fields flat while
/// the BLE surface stays in one resettable unit; nothing here is persisted —
/// saving still materializes a `BleProfile` into the connection store.
#[cfg_attr(target_family = "wasm", derive(Debug))]
pub struct BleFormState {
    #[cfg(not(target_family = "wasm"))]
    pub instance_id: uuid::Uuid,
    #[cfg(not(target_family = "wasm"))]
    pub open_cancel: Option<tokio_util::sync::DropGuard>,
    #[cfg(not(target_family = "wasm"))]
    pub(crate) discovery_cancel: Option<tokio_util::sync::DropGuard>,
    #[cfg(not(target_family = "wasm"))]
    pub(crate) scan_gate: std::sync::Arc<tokio::sync::Mutex<()>>,
    pub discovery_section_expanded: Option<bool>,
    pub profile_name: String,
    // Set only when the form edits an existing BLE profile; the save request
    // reuses the stored device identity when no live scan selection is made.
    pub profile_id: Option<String>,
    #[cfg(not(target_family = "wasm"))]
    pub adapters: std::sync::Arc<Vec<oxideterm_ble::BleAdapterInfo>>,
    pub adapters_loading: bool,
    pub selected_adapter_index: usize,
    #[cfg(not(target_family = "wasm"))]
    pub devices: std::sync::Arc<Vec<oxideterm_ble::BleDeviceInfo>>,
    #[cfg(target_family = "wasm")]
    pub web_device_id: Option<String>,
    #[cfg(target_family = "wasm")]
    pub web_device_name: Option<String>,
    #[cfg(target_family = "wasm")]
    pub web_services: Vec<WebBleServiceSummary>,
    pub scanning: bool,
    pub scan_started: bool,
    // Holds the adapter that produced `devices` so inspection and the
    // terminal session resolve peripherals against the same BlueZ object
    // (Linux) or peripheral cache (macOS/Windows); the scan it owns stays
    // running until the terminal link is up or the form is dismissed.
    #[cfg(not(target_family = "wasm"))]
    pub adapter_guard: Option<oxideterm_ble::BleAdapterGuard>,
    // Monotonic token: in-flight discovery writes back only when the generation
    // still matches, so stale adapter or scan results never reach the form.
    pub scan_generation: u64,
    #[cfg(not(target_family = "wasm"))]
    pub selected_device_id: Option<oxideterm_ble::BlePeripheralId>,
    #[cfg(not(target_family = "wasm"))]
    pub device_details: Option<std::sync::Arc<oxideterm_ble::BleDeviceDetails>>,
    #[cfg(not(target_family = "wasm"))]
    pub(crate) service_captions: std::sync::Arc<Vec<(String, String)>>,
    pub inspecting: bool,
    // Inspection failure is scoped to the selected device's expanded row, not
    // the whole form, so switching devices drops it instead of leaking across rows.
    pub inspect_error: Option<String>,
    // The service selected inside the expanded details table; drives whether the
    // open button can start a read/write (notify + write) channel.
    pub selected_service_uuid: Option<uuid::Uuid>,
    // Byte-stream transport options. Shared with SerialRuntimeOptions so the
    // terminal panel and the saved-profile store consume the same shape.
    pub input_line_ending: form_model::SerialLineEnding,
    pub output_line_ending: form_model::SerialLineEnding,
    pub send_mode: form_model::SerialSendMode,
    pub display_mode: form_model::SerialDisplayMode,
    pub local_echo: bool,
    /// Draft text for the optional ATT MTU override; parsed at submit time.
    pub mtu: String,
    /// Prefer the write-without-response characteristic. Only editable while
    /// the selected service exposes one; the enabled state is derived from the
    /// inspected device details at render time, not stored here.
    pub write_without_response: bool,
    pub transport_section_expanded: Option<bool>,
}

impl Default for BleFormState {
    fn default() -> Self {
        Self {
            #[cfg(not(target_family = "wasm"))]
            instance_id: uuid::Uuid::new_v4(),
            #[cfg(not(target_family = "wasm"))]
            open_cancel: None,
            #[cfg(not(target_family = "wasm"))]
            discovery_cancel: None,
            #[cfg(not(target_family = "wasm"))]
            scan_gate: Default::default(),
            #[cfg(not(target_family = "wasm"))]
            service_captions: Default::default(),
            discovery_section_expanded: None,
            profile_name: String::new(),
            profile_id: None,
            #[cfg(not(target_family = "wasm"))]
            adapters: Default::default(),
            adapters_loading: false,
            selected_adapter_index: 0,
            #[cfg(not(target_family = "wasm"))]
            devices: Default::default(),
            #[cfg(target_family = "wasm")]
            web_device_id: None,
            #[cfg(target_family = "wasm")]
            web_device_name: None,
            #[cfg(target_family = "wasm")]
            web_services: Vec::new(),
            scanning: false,
            scan_started: false,
            #[cfg(not(target_family = "wasm"))]
            adapter_guard: None,
            scan_generation: 0,
            #[cfg(not(target_family = "wasm"))]
            selected_device_id: None,
            #[cfg(not(target_family = "wasm"))]
            device_details: None,
            inspecting: false,
            inspect_error: None,
            selected_service_uuid: None,
            input_line_ending: form_model::SerialLineEnding::default(),
            output_line_ending: form_model::SerialLineEnding::default(),
            send_mode: form_model::SerialSendMode::default(),
            display_mode: form_model::SerialDisplayMode::default(),
            local_echo: false,
            mtu: String::new(),
            write_without_response: true,
            transport_section_expanded: None,
        }
    }
}

#[cfg(not(target_family = "wasm"))]
impl BleFormState {
    pub(crate) fn clear_inspection(&mut self) {
        self.scan_generation += 1;
        self.discovery_cancel = None;
        self.inspecting = false;
        self.device_details = None;
        self.service_captions = Default::default();
        self.inspect_error = None;
        self.selected_service_uuid = None;
    }

    pub(crate) fn clear_discovery(&mut self) {
        self.clear_inspection();
        self.adapters_loading = false;
        self.scanning = false;
        self.scan_started = false;
        self.devices = Default::default();
        self.adapter_guard = None;
        self.selected_device_id = None;
    }
}

#[cfg(not(target_family = "wasm"))]
impl fmt::Debug for BleFormState {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("BleFormState")
            .field(
                "discovery_section_expanded",
                &self.discovery_section_expanded,
            )
            .field("adapters", &self.adapters)
            .field("adapters_loading", &self.adapters_loading)
            .field("selected_adapter_index", &self.selected_adapter_index)
            .field("devices", &self.devices)
            .field("scanning", &self.scanning)
            .field("scan_started", &self.scan_started)
            .field("adapter_guard", &self.adapter_guard.is_some())
            .field("scan_generation", &self.scan_generation)
            .field("selected_device", &self.selected_device_id.is_some())
            .field(
                "device_details_services",
                &self
                    .device_details
                    .as_ref()
                    .map(|details| details.services.len()),
            )
            .field("inspecting", &self.inspecting)
            .field("inspect_error", &self.inspect_error.is_some())
            .field(
                "selected_service_uuid",
                &self.selected_service_uuid.is_some(),
            )
            .finish()
    }
}

/// Form-side mirror of the backend launch modes; converted to the
/// persistable `oxideterm_docker::ContainerLaunchMode` at submit time.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ContainerFormLaunchMode {
    #[default]
    Shell,
    Command,
    Attach,
    Logs,
    Files,
    Debug,
}

/// Container-exec draft state of the new-connection form. The listing state
/// here is transient: saved profiles address containers by name, so volatile
/// ids are re-resolved against the engine at open time.
pub struct ContainerFormState {
    #[cfg(not(target_family = "wasm"))]
    pub(crate) jobs: ContainerReads,
    #[cfg(not(target_family = "wasm"))]
    pub(crate) running_rows: std::sync::Arc<[usize]>,
    /// Monotonic token: in-flight engine or container listings write back only
    /// while the generation still matches, so stale results never reach a
    /// switched engine or a replaced form.
    pub generation: u64,
    /// Discovery-only token. Engine replies guard on this instead of the
    /// shared generation so a container list reload during discovery cannot
    /// drop the reply and leave `engines_loading` set forever.
    pub engines_generation: u64,
    #[cfg(not(target_family = "wasm"))]
    pub engines: std::sync::Arc<[oxideterm_docker::EngineInfo]>,
    pub engines_loading: bool,
    pub selected_engine_index: Option<usize>,
    /// Kube only: active namespace used for pod listing (`""` = `"default"`,
    /// `KUBE_ALL_NAMESPACES` = all namespaces).
    pub kube_namespace: String,
    pub kube_namespaces: Vec<String>,
    pub kube_namespaces_loading: bool,
    pub kube_namespaces_generation: u64,
    #[cfg(not(target_family = "wasm"))]
    pub containers: std::sync::Arc<[oxideterm_docker::ContainerEntry]>,
    pub containers_loading: bool,
    pub selected_container_index: Option<usize>,
    /// Kube only: container inside the selected multi-container pod the
    /// launch targets. Reset whenever the selected pod changes.
    pub pod_container: Option<String>,
    /// Empty draft defers to the backend's POSIX shell candidate fallback.
    pub shell: String,
    /// Docker/Podman only: optional exec user (`-u`).
    pub exec_user: String,
    /// Docker/Podman only: optional exec working directory (`-w`).
    pub exec_workdir: String,
    pub starting_container: bool,
    pub launch_mode: ContainerFormLaunchMode,
    /// Command line for the Command launch mode; run through the container
    /// shell so quoting behaves like an interactive session.
    pub custom_command: String,
    /// Kubernetes only: image used for the ephemeral debug container (`""` defaults to busybox).
    pub debug_image: String,
    /// Feature parameters (mounts/ports/networks) of the selected container,
    /// refreshed asynchronously with its own generation guard.
    #[cfg(not(target_family = "wasm"))]
    pub details: Option<std::sync::Arc<oxideterm_docker::ContainerDetails>>,
    pub details_loading: bool,
    pub details_generation: u64,
    /// When set, the inline container table hides entries that are not in the
    /// running state; filtering is view-only and keeps list indexes stable.
    pub running_only: bool,
    /// Catalog profile being edited. Profiles address containers by name, so
    /// they persist safely across container recreation; opening still resolves
    /// the current container id at launch time.
    pub profile_id: Option<String>,
    /// Edit backfill: engine target to re-select once discovery returns.
    #[cfg(not(target_family = "wasm"))]
    pub pending_engine: Option<oxideterm_docker::EngineTarget>,
    /// Edit backfill: container/pod name to pre-select once the list returns.
    pub pending_container_name: Option<String>,
    /// Edit backfill: pod container to pre-select once the pod returns.
    pub pending_pod_container: Option<String>,
}

impl Default for ContainerFormState {
    fn default() -> Self {
        Self {
            generation: 0,
            engines_generation: 0,
            #[cfg(not(target_family = "wasm"))]
            jobs: Default::default(),
            #[cfg(not(target_family = "wasm"))]
            running_rows: Default::default(),
            #[cfg(not(target_family = "wasm"))]
            engines: Default::default(),
            engines_loading: false,
            selected_engine_index: None,
            kube_namespace: String::new(),
            kube_namespaces: Vec::new(),
            kube_namespaces_loading: false,
            kube_namespaces_generation: 0,
            #[cfg(not(target_family = "wasm"))]
            containers: Default::default(),
            containers_loading: false,
            selected_container_index: None,
            pod_container: None,
            shell: String::new(),
            exec_user: String::new(),
            exec_workdir: String::new(),
            starting_container: false,
            launch_mode: ContainerFormLaunchMode::Shell,
            custom_command: String::new(),
            debug_image: String::new(),
            #[cfg(not(target_family = "wasm"))]
            details: None,
            details_loading: false,
            details_generation: 0,
            running_only: false,
            profile_id: None,
            #[cfg(not(target_family = "wasm"))]
            pending_engine: None,
            pending_container_name: None,
            pending_pod_container: None,
        }
    }
}

#[cfg(not(target_family = "wasm"))]
#[derive(Default)]
pub(crate) struct ContainerReads {
    // Generations are local to the form, but its view outlives individual drafts.
    pub owner: std::rc::Rc<()>,
    pub engines: Option<gpui::Task<()>>,
    pub listing: Option<gpui::Task<()>>,
    pub namespaces: Option<gpui::Task<()>>,
    pub details: Option<gpui::Task<()>>,
    pub round: Option<oxideterm_docker::list::ListingRound>,
    pub start: Option<std::rc::Rc<()>>,
}

#[cfg(not(target_family = "wasm"))]
impl ContainerFormState {
    pub(crate) fn install_rows(&mut self, entries: Vec<oxideterm_docker::ContainerEntry>) {
        self.running_rows = entries
            .iter()
            .enumerate()
            .filter_map(|(i, e)| e.state.eq_ignore_ascii_case("running").then_some(i))
            .collect();
        self.containers = entries.into();
    }

    pub(crate) fn invalidate_details(&mut self) {
        self.jobs.details = None;
        self.details_generation += 1;
        self.details = None;
        self.details_loading = false;
    }

    pub(crate) fn refresh_rows(&mut self, entries: Vec<oxideterm_docker::ContainerEntry>) -> bool {
        let old = self
            .selected_container_index
            .and_then(|i| self.containers.get(i));
        let selected = old.and_then(|old| {
            entries.iter().position(|entry| {
                entry.id == old.id
                    && entry.engine.kind == old.engine.kind
                    && entry.namespace == old.namespace
                    && entry.engine.kube_context == old.engine.kube_context
                    && entry.engine.socket_path == old.engine.socket_path
                    && self
                        .pod_container
                        .as_deref()
                        .is_none_or(|p| entry.contains_pod_container(p))
            })
        });
        let pin = selected
            .and_then(|i| entries[i].normalize_pod_container(self.pod_container.as_deref()));
        let changed = selected.is_none_or(|i| {
            old.is_none_or(|previous| {
                previous.pod_uid != entries[i].pod_uid
                    || (previous.engine.kind == oxideterm_docker::EngineKind::Kube
                        && previous.pod_uid.is_none())
            })
        }) || pin != self.pod_container;
        if changed {
            self.invalidate_details();
            self.jobs.start = None;
            self.starting_container = false;
        }
        self.selected_container_index = selected;
        self.pod_container = pin;
        self.install_rows(entries);
        selected.is_some() && !self.details_loading && self.details.is_none()
    }

    pub(crate) fn reset_listing(&mut self, entries: Vec<oxideterm_docker::ContainerEntry>) {
        let name = self.pending_container_name.take();
        let pin = self.pending_pod_container.take();
        self.selected_container_index = if self.profile_id.is_some() {
            entries.iter().position(|entry| {
                Some(&entry.name) == name.as_ref()
                    && (entry.engine.kind != oxideterm_docker::EngineKind::Kube
                        || self.kube_namespace.is_empty()
                        || entry.namespace.as_deref() == Some(self.kube_namespace.as_str()))
                    && pin
                        .as_deref()
                        .is_none_or(|p| entry.contains_pod_container(p))
            })
        } else {
            (entries.len() == 1).then_some(0)
        };
        self.pod_container = self
            .selected_container_index
            .and_then(|i| entries[i].normalize_pod_container(pin.as_deref()));
        self.details = None;
        self.install_rows(entries);
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
#[test]
fn container_profile_edit_never_adopts_an_unrelated_only_row() {
    use oxideterm_docker::{ContainerEntry, EngineInfo, EngineKind};
    let entry = ContainerEntry {
        id: "new-id".into(),
        name: "other".into(),
        image: String::new(),
        state: "Running".into(),
        namespace: None,
        containers: Vec::new(),
        engine: EngineInfo {
            kind: EngineKind::Docker,
            label: "Docker".into(),
            socket_path: Some("/test.sock".into()),
            kube_context: None,
            kube_context_namespace: None,
        }
        .into(),
        pod_uid: None,
    };
    let mut form = ContainerFormState::default();
    form.reset_listing(vec![entry.clone()]);
    assert_eq!(form.selected_container_index, Some(0));
    form.profile_id = Some("saved".into());
    form.pending_container_name = Some("original".into());
    form.reset_listing(vec![entry.clone()]);
    assert_eq!(form.selected_container_index, None);

    let mut pod = entry;
    let engine = std::sync::Arc::make_mut(&mut pod.engine);
    engine.kind = EngineKind::Kube;
    engine.socket_path = None;
    engine.kube_context = Some("cluster".into());
    pod.namespace = Some("prod".into());
    pod.pod_uid = Some("original".into());
    let mut other = pod.clone();
    other.namespace = Some("dev".into());
    form.kube_namespace = "prod".into();
    form.pending_container_name = Some(pod.name.clone());
    form.reset_listing(vec![other.clone(), pod.clone()]);
    assert_eq!(form.selected_container_index, Some(1));
    form.details_loading = true;
    assert!(!form.refresh_rows(vec![pod.clone(), other.clone()]));
    assert_eq!(form.selected_container_index, Some(0));
    pod.pod_uid = Some("recreated".into());
    assert!(form.refresh_rows(vec![other, pod]));
    assert_eq!(form.selected_container_index, Some(1));
    assert!(!form.details_loading);
}

impl fmt::Debug for ContainerFormState {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut state = formatter.debug_struct("ContainerFormState");
        #[cfg(not(target_family = "wasm"))]
        state
            .field("engines", &self.engines)
            .field("containers", &self.containers)
            .field("pending_engine", &self.pending_engine.is_some())
            .field("details", &self.details.is_some());
        state
            .field("generation", &self.generation)
            .field("engines_generation", &self.engines_generation)
            .field("engines_loading", &self.engines_loading)
            .field("selected_engine_index", &self.selected_engine_index)
            .field("containers_loading", &self.containers_loading)
            .field("selected_container_index", &self.selected_container_index)
            .field("pod_container", &self.pod_container)
            .field("shell", &self.shell)
            .field("launch_mode", &self.launch_mode)
            .field("has_custom_command", &!self.custom_command.is_empty())
            .field("profile_id", &self.profile_id)
            .field(
                "pending_container_name",
                &self.pending_container_name.is_some(),
            )
            .field("details_loading", &self.details_loading)
            .field("details_generation", &self.details_generation)
            .field("running_only", &self.running_only)
            .finish()
    }
}

impl fmt::Debug for NewConnectionForm {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("NewConnectionForm")
            .field("transport", &self.transport)
            .field("local_shell_id", &self.local_shell_id)
            .field("local_executable", &self.local_executable)
            .field("local_args", &self.local_args)
            .field("name", &self.name)
            .field("host", &self.host)
            .field("port", &self.port)
            .field("username", &self.username)
            .field("auth_tab", &self.auth_tab)
            .field("gssapi_enabled", &self.gssapi_enabled)
            .field(
                "gssapi_credentials_available",
                &self.gssapi_credentials_available,
            )
            .field("password", &"[redacted secret]")
            .field(
                "remote_desktop_session_options",
                &self.remote_desktop_session_options,
            )
            .field("remote_desktop_profile_id", &self.remote_desktop_profile_id)
            .field(
                "remote_desktop_ssh_gateway_connection_id",
                &self.remote_desktop_ssh_gateway_connection_id,
            )
            .field("mosh_profile_id", &self.mosh_profile_id)
            .field("et_profile_id", &self.et_profile_id)
            .field("et_jumphost_enabled", &self.et_jumphost_enabled)
            .field("serial_profile_id", &self.serial_profile_id)
            .field("telnet_profile_id", &self.telnet_profile_id)
            .field(
                "standalone_sftp_profile_id",
                &self.standalone_sftp_profile_id,
            )
            .field(
                "standalone_sftp_transfer_mode",
                &self.standalone_sftp_transfer_mode,
            )
            .field("standalone_sftp_secondary", &self.standalone_sftp_secondary)
            .field(
                "saved_password_keychain_id",
                &self.saved_password_keychain_id,
            )
            .field("password_loaded", &self.password_loaded)
            .field("password_visible", &self.password_visible)
            .field("key_path", &self.key_path)
            .field("managed_key_id", &self.managed_key_id)
            .field("cert_path", &self.cert_path)
            .field("passphrase", &"[redacted secret]")
            .field("passphrase_visible", &self.passphrase_visible)
            .field("save_password", &self.save_password)
            .field("group", &self.group)
            // Notes are user-authored free text and may contain sensitive context.
            .field("notes_present", &!self.notes.is_empty())
            .field("sftp_initial_remote_path", &self.sftp_initial_remote_path)
            .field("post_connect_command", &self.post_connect_command)
            .field("default_project_directory", &self.default_project_directory)
            .field(
                "pre_connect_command_configured",
                &!self.pre_connect_command.is_empty(),
            )
            .field("proxy_command_enabled", &self.proxy_command_enabled)
            .field("proxy_command", &"[redacted secret]")
            .field("proxy_command_keychain_id", &self.proxy_command_keychain_id)
            .field("color", &self.color)
            .field("icon_background_color", &self.icon_background_color)
            .field("icon", &self.icon)
            .field("icon_picker_expanded", &self.icon_picker_expanded)
            .field("basic_section_expanded", &self.basic_section_expanded)
            .field(
                "authentication_section_expanded",
                &self.authentication_section_expanded,
            )
            .field("route_section_expanded", &self.route_section_expanded)
            .field(
                "ssh_options_section_expanded",
                &self.ssh_options_section_expanded,
            )
            .field("terminal_section_expanded", &self.terminal_section_expanded)
            .field(
                "appearance_section_expanded",
                &self.appearance_section_expanded,
            )
            .field(
                "remote_gateway_section_expanded",
                &self.remote_gateway_section_expanded,
            )
            .field(
                "vnc_preferences_section_expanded",
                &self.vnc_preferences_section_expanded,
            )
            .field(
                "remote_features_section_expanded",
                &self.remote_features_section_expanded,
            )
            .field(
                "serial_parameters_section_expanded",
                &self.serial_parameters_section_expanded,
            )
            .field(
                "mosh_options_section_expanded",
                &self.mosh_options_section_expanded,
            )
            .field(
                "sftp_options_section_expanded",
                &self.sftp_options_section_expanded,
            )
            .field(
                "local_shell_section_expanded",
                &self.local_shell_section_expanded,
            )
            .field(
                "advanced_connections_expanded",
                &self.advanced_connections_expanded,
            )
            .field("tags", &self.tags)
            .field("proxy_hops", &self.proxy_hops)
            .field("proxy_chain_expanded", &self.proxy_chain_expanded)
            .field("jump_server_form", &self.jump_server_form)
            .field("jump_server_edit_index", &self.jump_server_edit_index)
            .field("upstream_proxy_policy", &self.upstream_proxy_policy)
            .field("upstream_proxy_protocol", &self.upstream_proxy_protocol)
            .field("upstream_proxy_host", &self.upstream_proxy_host)
            .field("upstream_proxy_port", &self.upstream_proxy_port)
            .field("upstream_proxy_auth", &self.upstream_proxy_auth)
            .field("upstream_proxy_username", &self.upstream_proxy_username)
            .field("upstream_proxy_password", &"[redacted secret]")
            .field(
                "upstream_proxy_password_keychain_id",
                &self.upstream_proxy_password_keychain_id,
            )
            .field("upstream_proxy_remote_dns", &self.upstream_proxy_remote_dns)
            .field("upstream_proxy_no_proxy", &self.upstream_proxy_no_proxy)
            .field("agent_forwarding", &self.agent_forwarding)
            .field(
                "identity_agent_configured",
                &identity_agent_selector(&self.identity_agent).is_some(),
            )
            .field(
                "agent_forwarding_socket_configured",
                &self.agent_forwarding_socket.is_some(),
            )
            .field("legacy_ssh_compatibility", &self.legacy_ssh_compatibility)
            .field("connect_timeout_seconds", &self.connect_timeout_seconds)
            .field(
                "dedicated_new_terminal_connection",
                &self.dedicated_new_terminal_connection,
            )
            .field("remote_env_detection", &self.remote_env_detection)
            .field("ssh_channel_strategy", &self.ssh_channel_strategy)
            .field("x11_forwarding", &self.x11_forwarding)
            .field("macos_xquartz_status", &self.macos_xquartz_status)
            .field("windows_x11_status", &self.windows_x11_status)
            .field("terminal", &self.terminal)
            .field("agent_available", &self.agent_available)
            .field("save_connection", &self.save_connection)
            .field("field_focused", &self.field_focused)
            .field("focused_field", &self.focused_field)
            .field("selected_field", &self.selected_field)
            .field("error", &self.error)
            .field("pending", &self.pending)
            .field("serial_ports", &self.serial_ports)
            .field("serial_ports_loading", &self.serial_ports_loading)
            .field("serial_port_path", &self.serial_port_path)
            .field("serial_baud_rate", &self.serial_baud_rate)
            .field("serial_data_bits", &self.serial_data_bits)
            .field("serial_stop_bits", &self.serial_stop_bits)
            .field("serial_parity", &self.serial_parity)
            .field("serial_flow_control", &self.serial_flow_control)
            .field("serial_profile_name", &self.serial_profile_name)
            .field("container", &self.container)
            .field("ble", &self.ble)
            .field("telnet_profile_name", &self.telnet_profile_name)
            .field("mosh_server_executable", &self.mosh_server_executable)
            .field("mosh_udp_host", &self.mosh_udp_host)
            .field("mosh_udp_port", &self.mosh_udp_port)
            .field("mosh_locale", &self.mosh_locale)
            .field("mosh_ip_family", &self.mosh_ip_family)
            .field("mosh_prediction", &self.mosh_prediction)
            .finish()
    }
}

impl Default for NewConnectionForm {
    fn default() -> Self {
        Self {
            #[cfg(not(target_family = "wasm"))]
            batch_edit: None,
            terminal_origin: TerminalLaunchOrigin::Manual,
            tunnel_startup: false,
            tunnel_target_host: String::new(),
            tunnel_target_port: String::new(),
            shared_credential_id: None,
            login_credential_awaits_endpoint: false,
            totp_credential_id: None,
            standalone_connection_id: None,
            transport: NewConnectionTransport::Ssh,
            local_shell_id: None,
            local_profile_id: None,
            local_executable: String::new(),
            local_args: String::new(),
            local_cwd: String::new(),
            sqlite_profile_id: None,
            sqlite_path: String::new(),
            sqlite_read_only: true,
            name: String::new(),
            host: String::new(),
            port: SSH_DEFAULT_PORT_TEXT.to_string(),
            username: "root".to_string(),
            auth_tab: SshAuthTab::Password,
            gssapi_enabled: false,
            gssapi_server_identity: String::new(),
            gssapi_delegate_credentials: false,
            gssapi_credentials_available: None,
            gssapi_credentials_check_pending: false,
            password: FormSecret::default(),
            empty_password: false,
            remote_desktop_read_only: false,
            remote_desktop_session_options: RemoteDesktopSessionOptions::default(),
            remote_desktop_profile_id: None,
            rdp_domain: String::new(),
            rdp_shared_folder: None,
            rdp_shared_folder_writable: false,
            spice_tls_port_text: String::new(),
            remote_desktop_ssh_gateway_connection_id: None,
            mosh_profile_id: None,
            et_profile_id: None,
            serial_profile_id: None,
            telnet_profile_id: None,
            telnet_input_line_ending: Default::default(),
            telnet_output_line_ending: Default::default(),
            terminal_term_custom: false,
            ftp_profile_id: None,
            ftp_tls: true,
            ftp_passive_mode: Default::default(),
            ftp_login_prompt: false,
            #[cfg(not(target_family = "wasm"))]
            ftp_attempt: None,
            standalone_sftp_profile_id: None,
            standalone_sftp_transfer_mode: StandaloneSftpTransferMode::LocalRemote,
            standalone_sftp_secondary: StandaloneSftpSecondaryForm::default(),
            saved_password_keychain_id: None,
            password_loaded: true,
            password_from_store: false,
            password_load_id: None,
            password_load_error: None,
            password_visible: false,
            key_path: String::new(),
            managed_key_id: String::new(),
            cert_path: String::new(),
            passphrase: FormSecret::default(),
            passphrase_visible: false,
            save_password: false,
            group: String::new(),
            notes: String::new(),
            sftp_initial_remote_path: String::new(),
            post_connect_command: String::new(),
            #[cfg(not(target_family = "wasm"))]
            login_editor: Default::default(),
            default_project_directory: String::new(),
            pre_connect_command: String::new(),
            proxy_command_enabled: false,
            proxy_command: FormSecret::default(),
            proxy_command_keychain_id: None,
            color: String::new(),
            icon_background_color: String::new(),
            icon: String::new(),
            icon_picker_expanded: false,
            basic_section_expanded: None,
            authentication_section_expanded: None,
            route_section_expanded: None,
            standalone_sftp_secondary_route_section_expanded: None,
            ssh_options_section_expanded: None,
            terminal_section_expanded: None,
            appearance_section_expanded: None,
            remote_gateway_section_expanded: None,
            vnc_preferences_section_expanded: None,
            remote_features_section_expanded: None,
            serial_parameters_section_expanded: None,
            mosh_options_section_expanded: None,
            sftp_options_section_expanded: None,
            local_shell_section_expanded: None,
            advanced_connections_expanded: false,
            active_drawer: None,
            transport_picker_open: false,
            appearance_popover_open: false,
            totp_picker_expanded: false,
            tags: Vec::new(),
            proxy_hops: Vec::new(),
            proxy_chain_expanded: false,
            jump_server_form: None,
            jump_server_edit_index: None,
            jump_server_target: ConnectionRouteTarget::Primary,
            upstream_proxy_policy: NewConnectionUpstreamProxyPolicy::UseGlobal,
            upstream_proxy_protocol: SavedUpstreamProxyProtocol::Socks5,
            upstream_proxy_host: "127.0.0.1".to_string(),
            upstream_proxy_port: "1080".to_string(),
            upstream_proxy_auth: NewConnectionUpstreamProxyAuth::None,
            upstream_proxy_username: String::new(),
            upstream_proxy_password: FormSecret::default(),
            upstream_proxy_password_keychain_id: None,
            upstream_proxy_remote_dns: true,
            upstream_proxy_no_proxy: String::new(),
            agent_forwarding: false,
            identity_agent: String::new(),
            agent_forwarding_socket: None,
            legacy_ssh_compatibility: false,
            ssh_algorithms: form_model::SshAlgorithmPreferences::default(),
            ssh_algorithm_selected: None,
            ssh_algorithm_menu: None,
            ssh_algorithm_editor_category: form_model::SshAlgorithmCategory::Kex,
            connect_timeout_seconds: DEFAULT_SSH_CONNECT_TIMEOUT_SECONDS,
            connect_timeout_seconds_text: DEFAULT_SSH_CONNECT_TIMEOUT_SECONDS.to_string(),
            keep_alive_interval_seconds: DEFAULT_SSH_KEEP_ALIVE_INTERVAL_SECONDS,
            keep_alive_interval_seconds_text: DEFAULT_SSH_KEEP_ALIVE_INTERVAL_SECONDS.to_string(),
            keep_alive_count_max: DEFAULT_SSH_KEEP_ALIVE_COUNT_MAX,
            keep_alive_count_max_text: DEFAULT_SSH_KEEP_ALIVE_COUNT_MAX.to_string(),
            dedicated_new_terminal_connection: false,
            remote_env_detection: true,
            sftp_on_connect_policy: Default::default(),
            ssh_tools: Default::default(),
            ssh_channel_strategy: SshChannelStrategy::default(),
            x11_forwarding: ConnectionX11ForwardingOptions::default(),
            macos_xquartz_status: None,
            macos_xquartz_check_pending: false,
            macos_xquartz_brew_copied: false,
            windows_x11_status: None,
            windows_x11_check_pending: false,
            terminal: ConnectionTerminalOptions::default(),
            agent_available: None,
            save_connection: false,
            #[cfg(not(target_family = "wasm"))]
            discovery_origin: None,
            #[cfg(not(target_family = "wasm"))]
            saved_identity: None,
            #[cfg(not(target_family = "wasm"))]
            ssh_config_auth: None,
            #[cfg(not(target_family = "wasm"))]
            host_tool_source_node: None,
            field_focused: true,
            focused_field: NewConnectionField::Name,
            selected_field: None,
            error: None,
            success_feedback_message: None,
            pending: false,
            serial_ports: Vec::new(),
            serial_ports_loading: false,
            serial_scan: None,
            #[cfg(not(target_family = "wasm"))]
            serial_open: None,
            serial_port_path: String::new(),
            serial_baud_rate: "115200".to_string(),
            serial_data_bits: 8,
            serial_stop_bits: 1,
            serial_parity: form_model::SerialParity::None,
            serial_flow_control: form_model::SerialFlowControl::None,
            serial_profile_name: String::new(),
            ble: BleFormState::default(),
            container: ContainerFormState::default(),
            telnet_profile_name: String::new(),
            mosh_server_executable: "mosh-server".to_string(),
            mosh_udp_host: String::new(),
            mosh_udp_port: String::new(),
            mosh_locale: String::new(),
            mosh_ip_family: MoshIpFamily::Auto,
            mosh_prediction: MoshPredictionMode::Adaptive,
            et_port: ET_DEFAULT_PORT_TEXT.to_string(),
            et_host_override: String::new(),
            et_server_executable: form_model::ET_DEFAULT_SERVER_EXECUTABLE.to_string(),
            et_server_fifo: String::new(),
            et_disconnect_timeout_secs: String::new(),
            et_tunnels: String::new(),
            et_reverse_tunnels: String::new(),
            et_jumphost_host: String::new(),
            et_jumphost_ssh_port: ET_DEFAULT_SSH_PORT_TEXT.to_string(),
            et_jumphost_et_port: ET_DEFAULT_PORT_TEXT.to_string(),
            et_jumphost_username: String::new(),
            et_jumphost_password: String::new(),
            et_jumphost_key_path: String::new(),
            et_jumphost_key_passphrase: String::new(),
            et_jumphost_server_executable: form_model::ET_DEFAULT_SERVER_EXECUTABLE.to_string(),
            et_jumphost_server_fifo: String::new(),
            et_ip_family: EtIpFamily::Auto,
            et_jumphost_enabled: false,
            et_jumphost_auth_tab: SshAuthTab::Agent,
            et_jumphost_saved_password_keychain_id: None,
        }
    }
}

pub(crate) fn is_container_transport(transport: NewConnectionTransport) -> bool {
    match transport {
        #[cfg(not(target_family = "wasm"))]
        NewConnectionTransport::Container => true,
        _ => false,
    }
}

impl NewConnectionForm {
    pub(crate) fn toggle_ssh_channel_strategy(&mut self) {
        if self.ssh_channel_strategy.requires_dedicated_consumers() {
            self.ssh_channel_strategy = SshChannelStrategy::Multiplexed;
            return;
        }
        self.ssh_channel_strategy = SshChannelStrategy::DedicatedPerConsumer;
        // A batch applies this policy to each merged row. Keep independent
        // forwarding edits intact in the draft so undoing the strategy is lossless.
        #[cfg(not(target_family = "wasm"))]
        if self.batch_edit.is_some() {
            return;
        }
        self.agent_forwarding = false;
        self.x11_forwarding.enabled = false;
    }

    pub(crate) fn apply_serial_ports(&mut self, ports: Vec<form_model::SerialPortInfo>) {
        // An empty batch field can stand for several different saved devices.
        #[cfg(not(target_family = "wasm"))]
        let choose_default = self.batch_edit.is_none();
        #[cfg(target_family = "wasm")]
        let choose_default = true;
        if choose_default
            && self.serial_port_path.trim().is_empty()
            && let Some(port) = ports.first()
        {
            self.serial_port_path.clone_from(&port.port_path);
        }
        self.serial_ports = ports;
    }

    pub(crate) fn normalized_project_directory(&self) -> Option<String> {
        let path = self.default_project_directory.trim();
        (!path.is_empty()).then(|| path.to_owned())
    }

    pub fn select_login_credential(&mut self, id: Option<String>) {
        if self.shared_credential_id == id {
            return;
        }
        // A credential selected before an endpoint is filled remains selected during initial typing.
        self.login_credential_awaits_endpoint = id.is_some()
            && (self.host.trim().is_empty()
                || self.username.trim().is_empty()
                || self.port.trim().parse::<u16>().is_err());
        self.shared_credential_id = id;
        self.key_path.clear();
        self.cert_path.clear();
        self.managed_key_id.clear();
        self.auth_tab = SshAuthTab::Password;
        self.password.zeroize();
        self.passphrase.zeroize();
        self.empty_password = false;
        self.saved_password_keychain_id = None;
        self.save_password = false;
        self.password_from_store = false;
        self.password_loaded = true;
        self.password_visible = false;
        self.passphrase_visible = false;
    }

    pub(crate) fn confirm_login_credential_endpoints(&mut self) {
        self.login_credential_awaits_endpoint = false;
        for hop in &mut self.proxy_hops {
            hop.login_credential_awaits_endpoint = false;
        }
    }

    pub fn unbind_credential_before_endpoint_edit(&mut self, field: NewConnectionField) {
        // Batch drafts only express intent. Re-evaluate binding ownership on
        // the merged endpoint, never on an intermediate empty input buffer.
        #[cfg(not(target_family = "wasm"))]
        if self.batch_edit.is_some()
            && !matches!(
                field,
                NewConnectionField::JumpHost
                    | NewConnectionField::JumpPort
                    | NewConnectionField::JumpUsername
            )
        {
            return;
        }
        // A bound secret must not follow an edited endpoint without a new selection.
        match field {
            NewConnectionField::Host | NewConnectionField::Port | NewConnectionField::Username
                if !self.login_credential_awaits_endpoint
                    && self.shared_credential_id.is_some() =>
            {
                self.select_login_credential(None)
            }
            NewConnectionField::JumpHost
            | NewConnectionField::JumpPort
            | NewConnectionField::JumpUsername => {
                if let Some(hop) = &mut self.jump_server_form {
                    hop.saved_connection_id.clear();
                    if !hop.login_credential_awaits_endpoint && hop.shared_credential_id.is_some() {
                        hop.select_login_credential(None);
                    }
                }
            }
            NewConnectionField::StandaloneSftpSecondaryHost
            | NewConnectionField::StandaloneSftpSecondaryPort
            | NewConnectionField::StandaloneSftpSecondaryUsername
                if self
                    .standalone_sftp_secondary
                    .shared_credential_id
                    .is_some()
                    && !self
                        .standalone_sftp_secondary
                        .login_credential_awaits_endpoint =>
            {
                self.standalone_sftp_secondary.select_login_credential(None)
            }
            _ => {}
        }
    }

    pub fn feedback_is_success(&self) -> bool {
        self.error
            .as_ref()
            .is_some_and(|message| self.success_feedback_message.as_ref() == Some(message))
    }

    pub fn set_standalone_sftp_transfer_mode(&mut self, mode: StandaloneSftpTransferMode) {
        if mode == StandaloneSftpTransferMode::LocalRemote
            && self.standalone_sftp_transfer_mode == StandaloneSftpTransferMode::RemoteRemote
        {
            // Hidden second-endpoint credentials must not outlive the selected topology.
            self.standalone_sftp_secondary.zeroize_secret_drafts();
            if self.active_drawer == Some(ConnectionFormDrawer::StandaloneSftpSecondary) {
                self.active_drawer = None;
            }
        }
        self.standalone_sftp_transfer_mode = mode;
    }

    fn zeroize_secret_drafts(&mut self) {
        self.password.zeroize();
        self.passphrase.zeroize();
        self.upstream_proxy_password.zeroize();
        self.proxy_command.zeroize();
        self.et_jumphost_password.zeroize();
        self.et_jumphost_key_passphrase.zeroize();
    }
}

impl Drop for NewConnectionForm {
    fn drop(&mut self) {
        #[cfg(not(target_family = "wasm"))]
        if let Some((_, cancel)) = &self.ftp_attempt {
            cancel.cancel();
        }
        // GPUI inputs require plain String drafts, so scrub them at owner teardown.
        self.zeroize_secret_drafts();
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SavedPasswordLoadError {
    NotFound,
    Locked,
    Unavailable,
}

impl SavedPasswordLoadError {
    pub fn message_key(self) -> &'static str {
        match self {
            Self::NotFound => "sessionManager.edit_properties.password_not_found",
            Self::Locked => "sessionManager.edit_properties.password_store_locked",
            Self::Unavailable => "sessionManager.edit_properties.password_load_failed",
        }
    }
}

mod editing;
mod navigation;
mod profiles;

pub use editing::*;
pub use navigation::*;
pub use profiles::*;

#[cfg(all(test, not(target_family = "wasm")))]
mod tests;
