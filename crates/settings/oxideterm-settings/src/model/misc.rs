#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalTerminalSettings {
    pub default_shell_id: Option<String>,
    pub recent_shell_ids: Vec<String>,
    pub default_cwd: Option<String>,
    pub git_bash_path: Option<String>,
    // Executable locations belong to this device and are excluded from portable settings.
    #[serde(default)]
    pub shell_paths: std::collections::BTreeMap<String, String>,
    pub load_shell_profile: bool,
    pub oh_my_posh_enabled: bool,
    pub oh_my_posh_theme: Option<String>,
    pub custom_env_vars: Map<String, Value>,
    // Shell-specific selections inherit the application Scheme when absent.
    #[serde(default)]
    pub semantic_scheme_by_shell: std::collections::BTreeMap<String, String>,
    #[serde(flatten)]
    pub extra: ExtraFields,
}

impl Default for LocalTerminalSettings {
    fn default() -> Self {
        Self {
            default_shell_id: None,
            recent_shell_ids: Vec::new(),
            default_cwd: None,
            git_bash_path: None,
            shell_paths: std::collections::BTreeMap::new(),
            load_shell_profile: true,
            oh_my_posh_enabled: false,
            oh_my_posh_theme: None,
            custom_env_vars: Map::new(),
            semantic_scheme_by_shell: std::collections::BTreeMap::new(),
            extra: ExtraFields::new(),
        }
    }
}

impl LocalTerminalSettings {
    pub fn semantic_scheme_for_shell(&self, shell_id: &str) -> Option<&str> {
        self.semantic_scheme_by_shell
            .get(shell_id)
            .map(String::as_str)
    }
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SftpDefaultEditor {
    #[default]
    BuiltIn,
    SystemDefault,
    Custom {
        id: String,
    },
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SftpExternalEditConflictAction {
    #[default]
    Ask,
    Overwrite,
    KeepLocal,
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SftpExternalEditor {
    pub id: String,
    pub name: String,
    pub executable: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub extensions: Vec<String>,
}

pub fn normalize_sftp_editor_extension(ext: &str) -> Option<String> {
    let ext = ext.trim().trim_start_matches('.');
    if ext.is_empty() || ext.contains(['/', '\\']) || ext.contains(char::is_whitespace) {
        return None;
    }
    Some(ext.to_lowercase())
}

pub fn parse_sftp_editor_extensions(raw: &str) -> Vec<String> {
    let mut extensions = Vec::new();
    for ext in raw
        .split(|c: char| c == ',' || c == ';' || c.is_whitespace())
        .filter_map(normalize_sftp_editor_extension)
    {
        if !extensions.contains(&ext) {
            extensions.push(ext);
        }
    }
    extensions
}

impl SftpExternalEditor {
    pub fn matches_filename(&self, filename: &str) -> bool {
        let filename = filename.to_lowercase();
        self.extensions
            .iter()
            .filter_map(|ext| normalize_sftp_editor_extension(ext))
            .any(|ext| {
                filename
                    .strip_suffix(&ext)
                    .is_some_and(|stem| stem.ends_with('.'))
            })
    }
}

fn default_true() -> bool {
    true
}

pub const DEFAULT_SFTP_PREVIEW_MAX_SIZE_MB: i64 = 10;
pub const DEFAULT_LOCAL_PREVIEW_MAX_SIZE_MB: i64 = 10;
pub const MIN_PREVIEW_MAX_SIZE_MB: i64 = 1;
pub const MAX_PREVIEW_MAX_SIZE_MB: i64 = 512;

fn default_sftp_preview_max_size_mb() -> i64 {
    DEFAULT_SFTP_PREVIEW_MAX_SIZE_MB
}

fn default_local_preview_max_size_mb() -> i64 {
    DEFAULT_LOCAL_PREVIEW_MAX_SIZE_MB
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SftpSettings {
    #[serde(default)]
    pub default_editor: SftpDefaultEditor,
    #[serde(default)]
    pub external_editors: Vec<SftpExternalEditor>,
    #[serde(default = "default_true")]
    pub external_edit_auto_upload: bool,
    #[serde(default)]
    pub external_edit_conflict_action: SftpExternalEditConflictAction,
    #[serde(default)]
    pub auto_open_on_connect: bool,
    #[serde(default)]
    pub follow_terminal_directory: bool,
    // Keep the interactive SFTP console opt-in so connection trees stay compact by default.
    #[serde(default)]
    pub console_enabled: bool,
    // The default keeps existing installations neutral until the user chooses a surface.
    #[serde(default)]
    pub presentation: SftpPresentationPreference,
    // The sidebar keeps flat/tree as a user preference; tabs always stay flat.
    #[serde(default)]
    pub sidebar_view_mode: SftpSidebarViewMode,
    #[serde(default)]
    pub sort_field: SftpSortFieldPreference,
    #[serde(default)]
    pub sort_direction: SftpSortDirectionPreference,
    #[serde(default)]
    pub sort_case_sensitive: bool,
    // Preserve the user's embedded sidebar split without exposing transient
    // drag state in settings.
    #[serde(default = "default_sftp_sidebar_session_fraction")]
    pub sidebar_session_fraction: f32,
    #[serde(default)]
    pub transfer_protocol: FileTransferProtocolPreference,
    pub max_concurrent_transfers: i64,
    pub directory_parallelism: i64,
    #[serde(default = "default_sftp_preview_max_size_mb")]
    pub preview_max_size_mb: i64,
    #[serde(default = "default_local_preview_max_size_mb")]
    pub local_preview_max_size_mb: i64,
    pub speed_limit_enabled: bool,
    #[serde(rename = "speedLimitKBps", alias = "speedLimitKbps")]
    pub speed_limit_kbps: i64,
    pub conflict_action: ConflictAction,
    #[serde(flatten)]
    pub extra: ExtraFields,
}

impl Default for SftpSettings {
    fn default() -> Self {
        Self {
            default_editor: SftpDefaultEditor::BuiltIn,
            external_editors: Vec::new(),
            external_edit_auto_upload: true,
            external_edit_conflict_action: SftpExternalEditConflictAction::Ask,
            auto_open_on_connect: false,
            follow_terminal_directory: false,
            console_enabled: false,
            presentation: SftpPresentationPreference::Ask,
            sidebar_view_mode: SftpSidebarViewMode::Flat,
            sort_field: SftpSortFieldPreference::Name,
            sort_direction: SftpSortDirectionPreference::Asc,
            sort_case_sensitive: false,
            sidebar_session_fraction: default_sftp_sidebar_session_fraction(),
            transfer_protocol: FileTransferProtocolPreference::Auto,
            max_concurrent_transfers: 3,
            directory_parallelism: 4,
            preview_max_size_mb: DEFAULT_SFTP_PREVIEW_MAX_SIZE_MB,
            local_preview_max_size_mb: DEFAULT_LOCAL_PREVIEW_MAX_SIZE_MB,
            speed_limit_enabled: false,
            speed_limit_kbps: 0,
            conflict_action: ConflictAction::Ask,
            extra: ExtraFields::new(),
        }
    }
}

impl SftpSettings {
    pub fn sftp_preview_max_bytes(&self) -> u64 {
        (self
            .preview_max_size_mb
            .clamp(MIN_PREVIEW_MAX_SIZE_MB, MAX_PREVIEW_MAX_SIZE_MB) as u64)
            * 1024
            * 1024
    }

    pub fn local_preview_max_bytes(&self) -> u64 {
        (self
            .local_preview_max_size_mb
            .clamp(MIN_PREVIEW_MAX_SIZE_MB, MAX_PREVIEW_MAX_SIZE_MB) as u64)
            * 1024
            * 1024
    }

    pub fn find_external_editor(&self, id: &str) -> Option<&SftpExternalEditor> {
        self.external_editors.iter().find(|editor| editor.id == id)
    }

    pub fn resolve_editor_for_filename(&self, filename: &str) -> SftpDefaultEditor {
        if let Some(editor) = self
            .external_editors
            .iter()
            .find(|e| e.matches_filename(filename))
        {
            return SftpDefaultEditor::Custom {
                id: editor.id.clone(),
            };
        }
        match &self.default_editor {
            SftpDefaultEditor::Custom { id } if self.find_external_editor(id).is_none() => {
                SftpDefaultEditor::BuiltIn
            }
            editor => editor.clone(),
        }
    }
}

fn default_sftp_sidebar_session_fraction() -> f32 {
    0.4
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SftpPresentationPreference {
    #[default]
    Ask,
    Tab,
    Sidebar,
}

/// Remote list presentation for the embedded sidebar browser.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SftpSidebarViewMode {
    #[default]
    Flat,
    Tree,
}

/// Preferred sort column for SFTP file lists.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SftpSortFieldPreference {
    #[default]
    Name,
    Size,
    Modified,
}

/// Preferred sort direction for SFTP file lists.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SftpSortDirectionPreference {
    #[default]
    Asc,
    Desc,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FileTransferProtocolPreference {
    #[default]
    Auto,
    Sftp,
    Scp,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IdeSettings {
    pub font_family: Option<FontFamily>,
    #[serde(default)]
    pub custom_font_family: String,
    pub cjk_font_family: Option<String>,
    pub font_weight: Option<i64>,
    pub auto_save: bool,
    pub font_size: Option<i64>,
    pub line_height: Option<f64>,
    pub agent_mode: IdeAgentMode,
    pub word_wrap: bool,
    #[serde(flatten)]
    pub extra: ExtraFields,
}

impl Default for IdeSettings {
    fn default() -> Self {
        Self {
            font_family: None,
            custom_font_family: String::new(),
            cjk_font_family: None,
            font_weight: None,
            auto_save: false,
            font_size: None,
            line_height: None,
            agent_mode: IdeAgentMode::Ask,
            word_wrap: false,
            extra: ExtraFields::new(),
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReconnectSettings {
    pub enabled: bool,
    pub max_attempts: i64,
    pub base_delay_ms: i64,
    pub max_delay_ms: i64,
    #[serde(flatten)]
    pub extra: ExtraFields,
}

impl Default for ReconnectSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            max_attempts: 5,
            base_delay_ms: 1000,
            max_delay_ms: 15_000,
            extra: ExtraFields::new(),
        }
    }
}

pub const NO_TIMEOUT_SECS: i64 = -1;

pub fn configured_timeout(seconds: i64) -> Option<std::time::Duration> {
    u64::try_from(seconds)
        .ok()
        .map(std::time::Duration::from_secs)
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionPoolSettings {
    pub idle_timeout_secs: i64,
    #[serde(flatten)]
    pub extra: ExtraFields,
}

impl ConnectionPoolSettings {
    pub const DISCONNECT_IMMEDIATELY_SECS: i64 = -1;

    pub fn idle_timeout(&self) -> Option<std::time::Duration> {
        match self.idle_timeout_secs {
            Self::DISCONNECT_IMMEDIATELY_SECS => Some(std::time::Duration::ZERO),
            seconds if seconds > 0 => configured_timeout(seconds),
            // Released settings use zero for "never", including exported snapshots.
            _ => None,
        }
    }
}

impl Default for ConnectionPoolSettings {
    fn default() -> Self {
        Self {
            idle_timeout_secs: 1800,
            extra: ExtraFields::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SettingsUpstreamProxyProtocol {
    Socks5,
    HttpConnect,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
#[derive(Default)]
pub enum SettingsUpstreamProxyAuth {
    #[default]
    None,
    Password {
        username: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        keychain_id: Option<String>,
    },
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsUpstreamProxyConfig {
    pub protocol: SettingsUpstreamProxyProtocol,
    pub host: String,
    pub port: u16,
    #[serde(default)]
    pub auth: SettingsUpstreamProxyAuth,
    #[serde(default = "default_proxy_remote_dns")]
    pub remote_dns: bool,
    #[serde(default)]
    pub no_proxy: String,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum SettingsApplicationProxyMode {
    #[default]
    System,
    Direct,
    Shared,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkSettings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upstream_proxy: Option<SettingsUpstreamProxyConfig>,
    #[serde(default)]
    pub upstream_proxy_disclaimer_accepted: bool,
    #[serde(default)]
    pub application_proxy_mode: SettingsApplicationProxyMode,
    #[serde(flatten)]
    pub extra: ExtraFields,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NetworkSettingsCompat {
    #[serde(default)]
    upstream_proxy: Option<SettingsUpstreamProxyConfig>,
    #[serde(default)]
    upstream_proxy_disclaimer_accepted: bool,
    #[serde(default)]
    application_proxy_mode: Option<SettingsApplicationProxyMode>,
    #[serde(default)]
    application_proxy_enabled: Option<bool>,
    #[serde(flatten)]
    extra: ExtraFields,
}

impl<'de> Deserialize<'de> for NetworkSettings {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let legacy = NetworkSettingsCompat::deserialize(deserializer)?;
        // Older settings stored only whether the shared proxy handled app traffic.
        let application_proxy_mode = legacy.application_proxy_mode.unwrap_or_else(|| {
            if legacy.application_proxy_enabled.unwrap_or(false) {
                SettingsApplicationProxyMode::Shared
            } else {
                SettingsApplicationProxyMode::System
            }
        });
        Ok(Self {
            upstream_proxy: legacy.upstream_proxy,
            upstream_proxy_disclaimer_accepted: legacy.upstream_proxy_disclaimer_accepted,
            application_proxy_mode,
            extra: legacy.extra,
        })
    }
}

fn default_proxy_remote_dns() -> bool {
    true
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExperimentalSettings {
    pub virtual_session_proxy: bool,
    pub gpu_canvas: bool,
    #[serde(flatten)]
    pub extra: ExtraFields,
}

impl Default for ExperimentalSettings {
    fn default() -> Self {
        Self {
            virtual_session_proxy: false,
            gpu_canvas: false,
            extra: ExtraFields::new(),
        }
    }
}

pub use oxideterm_remote_desktop::{
    RemoteDesktopKeyMappingRule, RemoteDesktopKeyboardSettings, RemoteDesktopLocalShortcut,
    RemoteDesktopModifierPreset, VideoDecodePreference, remote_desktop_code_keycap,
};

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeybindingSettings {
    pub overrides: Map<String, Value>,
    #[serde(default)]
    pub priority: ShortcutPriority,
    #[serde(default)]
    pub terminal_actions: std::collections::BTreeSet<String>,
    #[serde(default)]
    pub remote_desktop: RemoteDesktopKeyboardSettings,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ShortcutPriority {
    #[default]
    Application,
    Terminal,
    Custom,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NewConnectionSettings {
    pub save_connection: bool,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SshConfigSettings {
    #[serde(default)]
    pub use_ssh_agent: bool,
    pub auto_load_hosts: bool,
    #[serde(default)]
    pub auto_sync_hosts: bool,
    #[serde(default)]
    pub allow_proxy_command: bool,
}

impl Default for SshConfigSettings {
    fn default() -> Self {
        Self {
            auto_load_hosts: true,
            use_ssh_agent: false,
            auto_sync_hosts: false,
            allow_proxy_command: false,
        }
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DiscoverySshAuth {
    #[default]
    Password,
    DefaultKey,
    KeyFile(String),
    Certificate {
        key_path: String,
        cert_path: String,
    },
    ManagedKey(String),
    Agent,
    TwoFactor,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DiscoverySshPreferences {
    pub auth: DiscoverySshAuth,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shared_credential_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub passphrase_revision: Option<uuid::Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub identity_agent: Option<String>,
    pub totp_credential_id: Option<String>,
    pub skip_connection_form: bool,
}

pub const DISCOVERY_SSH_PASSPHRASE_FIELD: &str = "ssh-passphrase";

impl DiscoverySshPreferences {
    pub fn passphrase_account(&self, source: &str) -> Option<String> {
        Some(Self::revision_account(
            source,
            self.active_passphrase_revision()?,
        ))
    }

    pub(crate) fn revision_account(source: &str, revision: uuid::Uuid) -> String {
        format!("discovery-ssh:{}:{source}:{revision}", source.len())
    }

    pub(crate) fn active_passphrase_revision(&self) -> Option<uuid::Uuid> {
        if self.shared_credential_id.is_some() {
            return None;
        }
        match self.auth {
            DiscoverySshAuth::DefaultKey
            | DiscoverySshAuth::KeyFile(_)
            | DiscoverySshAuth::ManagedKey(_)
            | DiscoverySshAuth::Certificate { .. } => self.passphrase_revision,
            _ => None,
        }
    }

    fn is_default(&self) -> bool {
        self == &Self::default()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DiscoverySource {
    pub id: String,
    pub plugin_id: Option<String>,
    pub provider_id: String,
    pub name: String,
    pub enabled: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub removal_pending: bool,
    // Rebuild keychain accounts from this source's ID; never persist a raw account to delete.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub retired_secret_revisions: Vec<(String, uuid::Uuid)>,
    pub refresh_minutes: Option<std::num::NonZeroU32>,
    // Manual refresh can retain the user's interval without arming a timer.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_refresh_minutes: Option<std::num::NonZeroU32>,
    // Device-local copy of the last complete catalog; it never enters cloud sync or .oxide exports.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub persist_catalog: bool,
    pub config: Value,
    #[serde(skip_serializing_if = "DiscoverySshPreferences::is_default")]
    pub ssh_preferences: DiscoverySshPreferences,
}

impl DiscoverySource {
    pub fn apply_ssh_policy(
        &mut self,
        provider: &oxideterm_plugin_manifest::discovery::NativePluginDiscoveryProviderDef,
    ) {
        use oxideterm_plugin_manifest::discovery::DiscoveryLaunchKind;
        if !provider.launch_kinds.contains(&DiscoveryLaunchKind::Ssh) {
            self.ssh_preferences = Default::default();
        }
    }
}

impl Default for DiscoverySource {
    fn default() -> Self {
        Self {
            id: String::new(),
            plugin_id: None,
            provider_id: String::new(),
            name: String::new(),
            enabled: true,
            removal_pending: false,
            retired_secret_revisions: Vec::new(),
            refresh_minutes: None,
            last_refresh_minutes: None,
            persist_catalog: false,
            config: Value::Object(Map::new()),
            ssh_preferences: Default::default(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum DiagnosticsLogLevel {
    Off,
    #[default]
    Standard,
    Debug,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticsSettings {
    #[serde(default)]
    pub log_level: DiagnosticsLogLevel,
    // Kept in sync with `log_level == Debug` for compatibility with older
    // persisted configs and snapshots reading `diagnostics.debugLogging`.
    #[serde(default)]
    pub debug_logging: bool,
}

impl DiagnosticsSettings {
    pub fn set_log_level(&mut self, level: DiagnosticsLogLevel) {
        self.log_level = level;
        self.debug_logging = level == DiagnosticsLogLevel::Debug;
    }
}

impl<'de> Deserialize<'de> for DiagnosticsSettings {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct RawDiagnosticsSettings {
            #[serde(default)]
            log_level: Option<DiagnosticsLogLevel>,
            #[serde(default)]
            debug_logging: bool,
        }

        let raw = RawDiagnosticsSettings::deserialize(deserializer)?;
        let log_level = raw.log_level.unwrap_or(if raw.debug_logging {
            DiagnosticsLogLevel::Debug
        } else {
            DiagnosticsLogLevel::Standard
        });
        Ok(Self {
            log_level,
            debug_logging: log_level == DiagnosticsLogLevel::Debug,
        })
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostToolsSettings {
    #[serde(default = "default_host_tool_enabled")]
    pub monitor_enabled: bool,
    #[serde(default)]
    pub quick_monitor_enabled: bool,
    #[serde(default = "default_host_tool_enabled")]
    pub gpu_enabled: bool,
    #[serde(default = "default_host_tool_enabled")]
    pub processes_enabled: bool,
    #[serde(default = "default_host_tool_enabled")]
    pub services_enabled: bool,
    #[serde(default = "default_host_tool_enabled")]
    pub logs_enabled: bool,
    #[serde(default = "default_host_tool_enabled")]
    pub tmux_enabled: bool,
    #[serde(default = "default_host_tool_enabled")]
    pub docker_enabled: bool,
    /// Cadence of the unified container inventory sampler. The panel offers
    /// 5/15/30/60 seconds; loading snaps any other persisted value.
    #[serde(
        default = "default_container_sampling_interval_secs",
        deserialize_with = "deserialize_container_sampling_interval_secs"
    )]
    pub container_sampling_interval_secs: u64,
    #[serde(
        default = "default_monitor_sampling_interval_secs",
        deserialize_with = "deserialize_monitor_sampling_interval_secs"
    )]
    pub monitor_sampling_interval_secs: u64,
    #[serde(
        default = "default_monitor_sampling_interval_secs",
        deserialize_with = "deserialize_monitor_sampling_interval_secs"
    )]
    pub processes_sampling_interval_secs: u64,
    #[serde(
        default,
        deserialize_with = "deserialize_snapshot_sampling_interval_secs"
    )]
    pub services_sampling_interval_secs: u64,
    #[serde(
        default,
        deserialize_with = "deserialize_snapshot_sampling_interval_secs"
    )]
    pub logs_sampling_interval_secs: u64,
    #[serde(
        default,
        deserialize_with = "deserialize_snapshot_sampling_interval_secs"
    )]
    pub ports_sampling_interval_secs: u64,
    #[serde(
        default,
        deserialize_with = "deserialize_snapshot_sampling_interval_secs"
    )]
    pub filesystems_sampling_interval_secs: u64,
    #[serde(
        default = "default_gpu_sampling_interval_secs",
        deserialize_with = "deserialize_gpu_sampling_interval_secs"
    )]
    pub gpu_sampling_interval_secs: u64,
    #[serde(default = "default_host_tool_enabled")]
    pub redis_enabled: bool,
    #[serde(default = "default_host_tool_enabled")]
    pub ports_enabled: bool,
    #[serde(default = "default_host_tool_enabled")]
    pub schedules_enabled: bool,
    #[serde(default = "default_host_tool_enabled")]
    pub filesystems_enabled: bool,
    #[serde(default = "default_host_tool_enabled")]
    pub packages_enabled: bool,
    #[serde(flatten)]
    pub extra: ExtraFields,
}

impl Default for HostToolsSettings {
    fn default() -> Self {
        Self {
            // Existing installations keep their current behavior until the user opts out.
            monitor_enabled: true,
            quick_monitor_enabled: false,
            gpu_enabled: true,
            processes_enabled: true,
            services_enabled: true,
            logs_enabled: true,
            tmux_enabled: true,
            docker_enabled: true,
            container_sampling_interval_secs: default_container_sampling_interval_secs(),
            monitor_sampling_interval_secs: default_monitor_sampling_interval_secs(),
            processes_sampling_interval_secs: default_monitor_sampling_interval_secs(),
            services_sampling_interval_secs: 0,
            logs_sampling_interval_secs: 0,
            ports_sampling_interval_secs: 0,
            filesystems_sampling_interval_secs: 0,
            gpu_sampling_interval_secs: default_gpu_sampling_interval_secs(),
            redis_enabled: true,
            ports_enabled: true,
            schedules_enabled: true,
            filesystems_enabled: true,
            packages_enabled: true,
            extra: ExtraFields::new(),
        }
    }
}

fn default_host_tool_enabled() -> bool {
    true
}

pub const MONITOR_SAMPLING_INTERVAL_PRESETS: [u64; 6] = [2, 5, 10, 15, 30, 60];
pub const GPU_SAMPLING_INTERVAL_PRESETS: [u64; 6] = [1, 2, 5, 10, 15, 30];
pub const CONTAINER_SAMPLING_INTERVAL_PRESETS: [u64; 4] = [5, 15, 30, 60];
/// Zero keeps snapshot tools manual-only until polling is explicitly enabled.
pub const SNAPSHOT_SAMPLING_INTERVAL_PRESETS: [u64; 6] = [0, 5, 10, 15, 30, 60];

fn default_monitor_sampling_interval_secs() -> u64 {
    10
}

pub fn clamp_monitor_sampling_interval_secs(secs: u64) -> u64 {
    MONITOR_SAMPLING_INTERVAL_PRESETS
        .into_iter()
        .min_by_key(|value| value.abs_diff(secs))
        .expect("sampling presets are non-empty")
}

fn deserialize_monitor_sampling_interval_secs<'de, D>(deserializer: D) -> Result<u64, D::Error>
where
    D: serde::Deserializer<'de>,
{
    u64::deserialize(deserializer).map(clamp_monitor_sampling_interval_secs)
}

fn default_gpu_sampling_interval_secs() -> u64 {
    2
}

pub fn clamp_gpu_sampling_interval_secs(secs: u64) -> u64 {
    GPU_SAMPLING_INTERVAL_PRESETS
        .into_iter()
        .min_by_key(|value| value.abs_diff(secs))
        .expect("sampling presets are non-empty")
}

fn deserialize_gpu_sampling_interval_secs<'de, D>(deserializer: D) -> Result<u64, D::Error>
where
    D: serde::Deserializer<'de>,
{
    u64::deserialize(deserializer).map(clamp_gpu_sampling_interval_secs)
}

fn default_container_sampling_interval_secs() -> u64 {
    15
}

pub fn clamp_container_sampling_interval_secs(secs: u64) -> u64 {
    CONTAINER_SAMPLING_INTERVAL_PRESETS
        .into_iter()
        .min_by_key(|value| value.abs_diff(secs))
        .expect("sampling presets are non-empty")
}

fn deserialize_container_sampling_interval_secs<'de, D>(deserializer: D) -> Result<u64, D::Error>
where
    D: serde::Deserializer<'de>,
{
    u64::deserialize(deserializer).map(clamp_container_sampling_interval_secs)
}

pub fn clamp_snapshot_sampling_interval_secs(secs: u64) -> u64 {
    SNAPSHOT_SAMPLING_INTERVAL_PRESETS
        .into_iter()
        .min_by_key(|value| value.abs_diff(secs))
        .expect("sampling presets are non-empty")
}

fn deserialize_snapshot_sampling_interval_secs<'de, D>(deserializer: D) -> Result<u64, D::Error>
where
    D: serde::Deserializer<'de>,
{
    u64::deserialize(deserializer).map(clamp_snapshot_sampling_interval_secs)
}

/// Device-local placement for the main application window.
///
/// `.oxide` export and cloud sync use explicit allowlists that intentionally
/// omit this state because monitor coordinates are not portable across devices.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowUiState {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub left_group_percent: Option<f32>,
    #[serde(default)]
    pub knowledge_editor: KnowledgeEditorUiState,
    #[serde(default)]
    pub normal_bounds: Option<WindowGeometry>,
    #[serde(default)]
    pub maximized: bool,
    #[serde(default)]
    pub fullscreen: bool,
    #[serde(flatten)]
    pub extra: ExtraFields,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum KnowledgeEditorMode {
    #[default]
    Source,
    Preview,
    Split,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct KnowledgeEditorUiState {
    pub mode: KnowledgeEditorMode,
    pub source_ratio: f32,
}

impl Default for KnowledgeEditorUiState {
    fn default() -> Self {
        Self {
            mode: KnowledgeEditorMode::Source,
            source_ratio: 0.5,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowGeometry {
    pub x: i64,
    pub y: i64,
    pub width: i64,
    pub height: i64,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PrivacySettings {
    /// Excludes OxideTerm windows from OS screen capture and screen sharing
    /// (`NSWindowSharingType::None` on macOS, `WDA_EXCLUDEFROMCAPTURE` on Windows).
    /// Intentionally independent of Privacy Mode so users can still record
    /// tutorials with text masking when desired.
    #[serde(default)]
    pub screen_capture_protection: bool,
    /// Applies a hover-to-peek frosted blur curtain over inactive split panes
    /// and unfocused tab groups while Privacy Mode is active.
    #[serde(default = "default_privacy_blur_inactive_panes")]
    pub blur_inactive_panes: bool,
    /// Masks detected tokens, JWTs, URI passwords, and secret assignments in
    /// visible terminal rows at render time while Privacy Mode is active.
    #[serde(default = "default_privacy_redact_terminal_secrets")]
    pub redact_terminal_secrets: bool,
    /// Also masks IPv4/IPv6 addresses, domains, and emails in visible terminal
    /// rows at render time while Privacy Mode is active.
    #[serde(default)]
    pub redact_terminal_endpoints: bool,
    /// Masks all connection/host names (including custom aliases) in the
    /// Dashboard and Welcome views while Privacy Mode is active.
    #[serde(default)]
    pub mask_dashboard_names: bool,
    /// Masks all filenames and breadcrumb paths in SFTP panes while Privacy
    /// Mode is active.
    #[serde(default)]
    pub mask_sftp_files: bool,
    /// Masks all filenames and breadcrumb paths in the Local File Manager while
    /// Privacy Mode is active.
    #[serde(default)]
    pub mask_local_files: bool,
}

fn default_privacy_blur_inactive_panes() -> bool {
    true
}

fn default_privacy_redact_terminal_secrets() -> bool {
    true
}

impl Default for PrivacySettings {
    fn default() -> Self {
        Self {
            screen_capture_protection: false,
            blur_inactive_panes: default_privacy_blur_inactive_panes(),
            redact_terminal_secrets: default_privacy_redact_terminal_secrets(),
            redact_terminal_endpoints: false,
            mask_dashboard_names: false,
            mask_sftp_files: false,
            mask_local_files: false,
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PersistedSettings {
    pub version: u32,
    pub general: GeneralSettings,
    pub terminal: TerminalSettings,
    pub buffer: BufferSettings,
    pub appearance: AppearanceSettings,
    pub connection_defaults: ConnectionDefaults,
    #[serde(rename = "treeUI")]
    pub tree_ui: TreeUiState,
    #[serde(rename = "sidebarUI")]
    pub sidebar_ui: SidebarUiState,
    #[serde(rename = "windowUI", default)]
    pub window_ui: WindowUiState,
    #[serde(default)]
    pub settings_navigation: SettingsNavigationSettings,
    pub ai: AiSettings,
    pub local_terminal: LocalTerminalSettings,
    pub sftp: SftpSettings,
    pub ide: IdeSettings,
    pub reconnect: ReconnectSettings,
    pub connection_pool: ConnectionPoolSettings,
    #[serde(default)]
    pub network: NetworkSettings,
    pub experimental: ExperimentalSettings,
    // Legal acceptance is independent from whether the optional welcome flow is complete.
    #[serde(default)]
    pub onboarding_disclaimer_accepted: bool,
    pub onboarding_completed: bool,
    // One-time notice for completed legacy profiles that predate the Modern UI style.
    // Fresh installs default to `true`; legacy files missing `uiStyle` flip this to `false` during normalization.
    #[serde(default)]
    pub modern_ui_prompt_dismissed: bool,
    #[serde(default)]
    pub command_palette_mru: Vec<String>,
    #[serde(default)]
    pub plugin_marketplace_sort: PluginMarketplaceSort,
    #[serde(default)]
    pub keybindings: KeybindingSettings,
    #[serde(default)]
    pub custom_themes: Map<String, Value>,
    #[serde(default)]
    pub agent_roles: Option<Value>,
    #[serde(default)]
    pub new_connection: NewConnectionSettings,
    #[serde(default)]
    pub ssh_config: SshConfigSettings,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub discovery_sources: Vec<DiscoverySource>,
    #[serde(default)]
    pub diagnostics: DiagnosticsSettings,
    #[serde(default)]
    pub host_tools: HostToolsSettings,
    #[serde(default)]
    pub privacy: PrivacySettings,
    // Device-only preferences must stay outside the synchronised hostTools defaults.
    #[serde(default, skip_serializing_if = "crate::HostToolOverrides::is_empty")]
    pub local_host_tools: crate::HostToolOverrides,
    #[serde(flatten)]
    pub extra: ExtraFields,
}

impl Default for PersistedSettings {
    fn default() -> Self {
        Self {
            version: SETTINGS_SCHEMA_VERSION,
            general: GeneralSettings::default(),
            terminal: TerminalSettings::default(),
            buffer: BufferSettings::default(),
            appearance: AppearanceSettings::default(),
            connection_defaults: ConnectionDefaults::default(),
            tree_ui: TreeUiState::default(),
            sidebar_ui: SidebarUiState::default(),
            window_ui: WindowUiState::default(),
            settings_navigation: SettingsNavigationSettings::default(),
            ai: AiSettings::default(),
            local_terminal: LocalTerminalSettings::default(),
            sftp: SftpSettings::default(),
            ide: IdeSettings::default(),
            reconnect: ReconnectSettings::default(),
            connection_pool: ConnectionPoolSettings::default(),
            network: NetworkSettings::default(),
            experimental: ExperimentalSettings::default(),
            onboarding_disclaimer_accepted: false,
            onboarding_completed: false,
            modern_ui_prompt_dismissed: true,
            command_palette_mru: Vec::new(),
            plugin_marketplace_sort: PluginMarketplaceSort::Name,
            keybindings: KeybindingSettings::default(),
            custom_themes: Map::new(),
            agent_roles: None,
            new_connection: NewConnectionSettings::default(),
            ssh_config: SshConfigSettings::default(),
            discovery_sources: Vec::new(),
            diagnostics: DiagnosticsSettings::default(),
            host_tools: HostToolsSettings::default(),
            privacy: PrivacySettings::default(),
            local_host_tools: crate::HostToolOverrides::default(),
            extra: ExtraFields::new(),
        }
    }
}

impl PersistedSettings {
    pub fn record_command_palette_use(&mut self, command_id: &str) {
        const MAX_COMMAND_PALETTE_MRU_ENTRIES: usize = 20;

        if self
            .command_palette_mru
            .first()
            .is_some_and(|id| id == command_id)
            && self.command_palette_mru.len() <= MAX_COMMAND_PALETTE_MRU_ENTRIES
            && !self.command_palette_mru[1..]
                .iter()
                .any(|id| id == command_id)
        {
            return;
        }
        self.command_palette_mru
            .retain(|candidate| candidate != command_id);
        self.command_palette_mru.insert(0, command_id.to_owned());
        self.command_palette_mru
            .truncate(MAX_COMMAND_PALETTE_MRU_ENTRIES);
    }

    pub fn to_value(&self) -> Value {
        serde_json::to_value(self).expect("settings should serialize")
    }
}

#[cfg(test)]
mod misc_tests {
    use super::{HostToolsSettings, PersistedSettings, SettingsApplicationProxyMode};
    use crate::{DEFAULT_WINDOW_OPACITY, UpdateProxyMode, UpdateSource};

    #[test]
    fn sftp_editor_extension_priority_and_missing_default() {
        use super::{
            SftpDefaultEditor::*, SftpSettings, normalize_sftp_editor_extension,
            parse_sftp_editor_extensions,
        };

        let extensions = parse_sftp_editor_extensions(" .RS, tar.GZ;rs .md bad/path bad\\path .");
        assert_eq!(extensions, ["rs", "tar.gz", "md"]);
        assert_eq!(normalize_sftp_editor_extension("two words"), None);
        let mut settings: SftpSettings = serde_json::from_value(serde_json::json!({
            "maxConcurrentTransfers": 3, "directoryParallelism": 4,
            "speedLimitEnabled": false, "speedLimitKBps": 0, "conflictAction": "ask",
            "externalEditors": [
                {"id":"first", "name":"A", "executable":"a", "extensions":extensions},
                {"id":"second", "name":"B", "executable":"b", "extensions":[".GZ"]}
            ]
        }))
        .unwrap();
        assert!(settings.external_edit_auto_upload);
        assert_eq!(settings.default_editor, BuiltIn);
        settings.default_editor = Custom {
            id: "second".into(),
        };
        for name in ["main.Rs", "release.TAR.gz"] {
            assert_eq!(
                settings.resolve_editor_for_filename(name),
                Custom { id: "first".into() }
            );
        }
        assert_eq!(
            settings.resolve_editor_for_filename("colors"),
            settings.default_editor
        );
        settings.external_editors.pop();
        assert_eq!(settings.resolve_editor_for_filename("plain.gz"), BuiltIn);
    }

    #[test]
    fn command_palette_mru_deduplicates_promotes_and_bounds_entries() {
        let mut settings = PersistedSettings::default();
        settings.command_palette_mru = (0..20).map(|index| format!("command-{index}")).collect();

        settings.record_command_palette_use("command-10");
        assert_eq!(settings.command_palette_mru[0], "command-10");
        assert_eq!(settings.command_palette_mru.len(), 20);
        assert_eq!(
            settings
                .command_palette_mru
                .iter()
                .filter(|command| command.as_str() == "command-10")
                .count(),
            1
        );

        settings.record_command_palette_use("new-command");
        assert_eq!(settings.command_palette_mru[0], "new-command");
        assert_eq!(settings.command_palette_mru.len(), 20);
    }

    #[test]
    fn persisted_settings_round_trip_and_missing_field_defaults() {
        let mut settings = PersistedSettings::default();
        assert_eq!(settings.window_ui.left_group_percent, None);
        settings.window_ui.left_group_percent = Some(37.5);
        settings.settings_navigation.groups = vec![
            vec!["terminal".to_string(), "general".to_string()],
            vec!["appearance".to_string()],
        ];
        settings.onboarding_disclaimer_accepted = true;

        let serialized = settings.to_value();
        let restored: PersistedSettings =
            serde_json::from_value(serialized.clone()).expect("settings should deserialize");
        assert_eq!(serialized["settingsNavigation"]["groups"][0][0], "terminal");
        assert_eq!(restored.settings_navigation, settings.settings_navigation);
        assert_eq!(serialized["windowUI"]["leftGroupPercent"], 37.5);
        assert_eq!(restored.window_ui.left_group_percent, Some(37.5));
        assert_eq!(serialized["onboardingDisclaimerAccepted"], true);
        assert!(restored.onboarding_disclaimer_accepted);
        assert!(!restored.onboarding_completed);

        let mut sparse = PersistedSettings::default().to_value();
        sparse["windowUI"] = serde_json::json!({"maximized": true});
        let root = sparse.as_object_mut().unwrap();
        root.remove("onboardingDisclaimerAccepted");
        root.remove("sshConfig");
        sparse["appearance"]
            .as_object_mut()
            .unwrap()
            .remove("showWindowTitlebar");
        sparse["general"]
            .as_object_mut()
            .unwrap()
            .remove("wrapTabSwitching");
        sparse["general"]
            .as_object_mut()
            .unwrap()
            .remove("updateSource");
        sparse["general"]
            .as_object_mut()
            .unwrap()
            .remove("update_proxy");

        let defaulted: PersistedSettings = serde_json::from_value(sparse).unwrap();
        assert!(defaulted.window_ui.maximized);
        assert_eq!(defaulted.window_ui.left_group_percent, None);
        assert!(!defaulted.onboarding_disclaimer_accepted);
        assert!(defaulted.general.wrap_tab_switching);
        assert_eq!(defaulted.general.update_source, UpdateSource::Auto);
        assert_eq!(
            defaulted.general.update_proxy.mode,
            UpdateProxyMode::Application
        );
        assert!(defaulted.appearance.show_window_titlebar);
        assert!(!defaulted.appearance.use_system_titlebar);
        assert_eq!(defaulted.appearance.window_opacity, DEFAULT_WINDOW_OPACITY);
        assert!(defaulted.ssh_config.auto_load_hosts);
        assert!(!defaulted.ssh_config.auto_sync_hosts);
        assert!(!defaulted.ssh_config.allow_proxy_command);

        // Explicit legacy selections must remain honored instead of being overwritten by defaults.
        let mut explicit = PersistedSettings::default().to_value();
        explicit["general"]["updateSource"] = serde_json::json!("github");
        explicit["general"]["update_proxy"]["mode"] = serde_json::json!("direct");
        let preserved: PersistedSettings = serde_json::from_value(explicit).unwrap();
        assert_eq!(preserved.general.update_source, UpdateSource::Github);
        assert_eq!(preserved.general.update_proxy.mode, UpdateProxyMode::Direct);
    }

    #[test]
    fn host_tools_sampling_defaults_and_persisted_presets() {
        for settings in [
            HostToolsSettings::default(),
            serde_json::from_str("{}").unwrap(),
        ] {
            assert_eq!(settings.monitor_sampling_interval_secs, 10);
            assert_eq!(settings.gpu_sampling_interval_secs, 2);
            assert_eq!(settings.processes_sampling_interval_secs, 10);
            assert_eq!(settings.services_sampling_interval_secs, 0);
            assert_eq!(settings.logs_sampling_interval_secs, 0);
            assert_eq!(settings.ports_sampling_interval_secs, 0);
            assert_eq!(settings.filesystems_sampling_interval_secs, 0);
        }
        for (input, monitor, gpu, snapshot) in [
            (0, 2, 1, 0),
            (3, 2, 2, 5),
            (4, 5, 5, 5),
            (12, 10, 10, 10),
            (999, 60, 30, 60),
        ] {
            let settings: HostToolsSettings = serde_json::from_value(serde_json::json!({
                "monitorSamplingIntervalSecs": input,
                "gpuSamplingIntervalSecs": input,
                "processesSamplingIntervalSecs": input,
                "servicesSamplingIntervalSecs": input,
                "logsSamplingIntervalSecs": input,
                "portsSamplingIntervalSecs": input,
                "filesystemsSamplingIntervalSecs": input,
            }))
            .unwrap();
            assert_eq!(settings.monitor_sampling_interval_secs, monitor, "{input}");
            assert_eq!(settings.gpu_sampling_interval_secs, gpu, "{input}");
            assert_eq!(
                settings.processes_sampling_interval_secs, monitor,
                "{input}"
            );
            assert_eq!(
                settings.services_sampling_interval_secs, snapshot,
                "{input}"
            );
            assert_eq!(settings.logs_sampling_interval_secs, snapshot, "{input}");
            assert_eq!(settings.ports_sampling_interval_secs, snapshot, "{input}");
            assert_eq!(
                settings.filesystems_sampling_interval_secs, snapshot,
                "{input}"
            );
        }
    }

    #[test]
    fn host_tool_defaults_respect_explicit_flags_and_keep_quick_monitor_opt_in() {
        for monitor_enabled in [None, Some(false)] {
            let mut value = PersistedSettings::default().to_value();
            value.as_object_mut().unwrap().remove("hostTools");
            if let Some(enabled) = monitor_enabled {
                value["hostTools"] = serde_json::json!({"monitorEnabled": enabled});
            }
            let restored: PersistedSettings = serde_json::from_value(value).unwrap();
            let tools = restored.host_tools;
            assert_eq!(tools.monitor_enabled, monitor_enabled.unwrap_or(true));
            assert!(!tools.quick_monitor_enabled);
            assert_eq!(
                [
                    tools.gpu_enabled,
                    tools.processes_enabled,
                    tools.services_enabled,
                    tools.logs_enabled,
                    tools.tmux_enabled,
                    tools.docker_enabled,
                    tools.ports_enabled,
                    tools.schedules_enabled,
                    tools.filesystems_enabled,
                    tools.packages_enabled,
                ],
                [true; 10]
            );
        }
        let mut defaults: HostToolsSettings =
            serde_json::from_str(r#"{"quickMonitorEnabled":true,"monitorEnabled":false}"#).unwrap();
        assert!(defaults.quick_monitor_enabled);
        let overrides: crate::HostToolOverrides = serde_json::from_str(
            r#"{"quick_monitor":{"enabled":false},"monitor":{"interval_secs":5}}"#,
        )
        .unwrap();
        overrides.apply_to(&mut defaults);
        assert!(!defaults.quick_monitor_enabled);
        assert!(!defaults.monitor_enabled);
        assert_eq!(defaults.monitor_sampling_interval_secs, 5);
    }

    #[test]
    fn application_proxy_mode_migrates_legacy_flag_and_omits_it_on_save() {
        let mut legacy = PersistedSettings::default().to_value();
        let network = legacy["network"]
            .as_object_mut()
            .expect("network settings should be an object");
        network.remove("applicationProxyMode");
        network.insert("applicationProxyEnabled".to_string(), true.into());

        let restored: PersistedSettings =
            serde_json::from_value(legacy).expect("legacy settings should deserialize");
        assert_eq!(
            restored.network.application_proxy_mode,
            SettingsApplicationProxyMode::Shared
        );

        let mut settings = PersistedSettings::default();
        settings.network.application_proxy_mode = SettingsApplicationProxyMode::Direct;
        let serialized = settings.to_value();
        assert_eq!(serialized["network"]["applicationProxyMode"], "direct");
        assert!(
            serialized["network"]
                .get("applicationProxyEnabled")
                .is_none()
        );
    }
}
