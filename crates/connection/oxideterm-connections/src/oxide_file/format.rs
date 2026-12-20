use std::{
    fmt,
    io::{Cursor, Read},
};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::store::LegacyPrivilegeCredentialKind;
use crate::{
    ConnectionOptions, PrivilegePromptType, PrivilegeResponseMode, SavedUpstreamProxyProtocol,
};

use super::OxideFileError;

pub const MAGIC: &[u8; 5] = b"OXIDE";
pub const VERSION: u32 = 1;
pub const SALT_LEN: usize = 32;
pub const NONCE_LEN: usize = 12;
pub const TAG_LEN: usize = 16;

pub mod kdf_flags {
    pub const KDF_V1: u32 = 0x0001;
    pub const KDF_V2: u32 = 0x0002;
    pub const KDF_VERSION_MASK: u32 = 0x00FF;
    pub const CURRENT_KDF: u32 = KDF_V1;
}

#[derive(Debug, Clone, Eq, PartialEq)]
pub struct FileHeader {
    pub magic: [u8; 5],
    pub version: u32,
    pub flags: u32,
    pub metadata_length: u32,
    pub encrypted_data_length: u32,
}

impl FileHeader {
    pub fn new(metadata_length: u32, encrypted_data_length: u32) -> Self {
        Self {
            magic: *MAGIC,
            version: VERSION,
            flags: kdf_flags::CURRENT_KDF,
            metadata_length,
            encrypted_data_length,
        }
    }

    pub fn kdf_version(&self) -> u32 {
        self.flags & kdf_flags::KDF_VERSION_MASK
    }

    pub fn to_bytes(&self) -> [u8; 21] {
        let mut bytes = [0u8; 21];
        bytes[0..5].copy_from_slice(&self.magic);
        bytes[5..9].copy_from_slice(&self.version.to_le_bytes());
        bytes[9..13].copy_from_slice(&self.flags.to_le_bytes());
        bytes[13..17].copy_from_slice(&self.metadata_length.to_le_bytes());
        bytes[17..21].copy_from_slice(&self.encrypted_data_length.to_le_bytes());
        bytes
    }

    pub fn from_bytes(data: &[u8]) -> Result<Self, OxideFileError> {
        if data.len() < 21 {
            return Err(OxideFileError::InvalidFormat("Header too short".into()));
        }

        let mut magic = [0u8; 5];
        magic.copy_from_slice(&data[0..5]);
        if &magic != MAGIC {
            return Err(OxideFileError::InvalidMagic);
        }

        let version = u32::from_le_bytes(
            data[5..9]
                .try_into()
                .map_err(|_| OxideFileError::InvalidFormat("Failed to read version".into()))?,
        );
        if version != VERSION {
            return Err(OxideFileError::UnsupportedVersion(version));
        }

        Ok(Self {
            magic,
            version,
            flags: u32::from_le_bytes(
                data[9..13]
                    .try_into()
                    .map_err(|_| OxideFileError::InvalidFormat("Failed to read flags".into()))?,
            ),
            metadata_length: u32::from_le_bytes(data[13..17].try_into().map_err(|_| {
                OxideFileError::InvalidFormat("Failed to read metadata length".into())
            })?),
            encrypted_data_length: u32::from_le_bytes(data[17..21].try_into().map_err(|_| {
                OxideFileError::InvalidFormat("Failed to read encrypted data length".into())
            })?),
        })
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct OxideMetadata {
    pub exported_at: DateTime<Utc>,
    pub exported_by: String,
    pub description: Option<String>,
    pub num_connections: usize,
    pub connection_names: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub has_app_settings: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub has_quick_commands: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quick_commands_count: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quick_command_categories_count: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub serial_profiles_count: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub container_profiles_count: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub telnet_profiles_count: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mosh_profiles_count: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub et_profiles_count: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub standalone_sftp_profiles_count: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote_desktop_profiles_count: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ble_profiles_count: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plugin_settings_count: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub portable_secret_count: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub managed_key_count: Option<usize>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct EncryptedPayload {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ssh_login_credentials: Vec<EncryptedSshLoginCredential>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub plugin_profiles: Vec<crate::PluginConnectionProfile>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub totp_credentials: Vec<crate::totp::TotpCredential>,
    pub version: u32,
    pub connections: Vec<EncryptedConnection>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app_settings_json: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quick_commands_json: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub serial_profiles_json: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub container_profiles_json: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub telnet_profiles_json: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mosh_profiles_json: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub et_profiles: Vec<crate::SavedEtProfile>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub et_tombstones: Vec<crate::DeletedConnectionTombstone>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub standalone_sftp_profiles_json: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote_desktop_profiles_json: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ble_profiles_json: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub plugin_settings: Vec<EncryptedPluginSetting>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub portable_secrets: Vec<EncryptedPortableSecret>,
    pub checksum: String,
}

impl fmt::Debug for EncryptedPayload {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Debug output is often copied into bug reports; keep encrypted import
        // DTOs structural and avoid dumping user/plugin payloads.
        f.debug_struct("EncryptedPayload")
            .field("plugin_profiles_len", &self.plugin_profiles.len())
            .field("version", &self.version)
            .field("connections_len", &self.connections.len())
            .field("has_app_settings_json", &self.app_settings_json.is_some())
            .field(
                "has_quick_commands_json",
                &self.quick_commands_json.is_some(),
            )
            .field(
                "has_serial_profiles_json",
                &self.serial_profiles_json.is_some(),
            )
            .field(
                "has_telnet_profiles_json",
                &self.telnet_profiles_json.is_some(),
            )
            .field("has_mosh_profiles_json", &self.mosh_profiles_json.is_some())
            .field("et_profiles_count", &self.et_profiles.len())
            .field(
                "has_standalone_sftp_profiles_json",
                &self.standalone_sftp_profiles_json.is_some(),
            )
            .field(
                "has_remote_desktop_profiles_json",
                &self.remote_desktop_profiles_json.is_some(),
            )
            .field("plugin_settings_len", &self.plugin_settings.len())
            .field("portable_secrets_len", &self.portable_secrets.len())
            .field("checksum", &self.checksum)
            .finish()
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EncryptedPluginSetting {
    pub storage_key: String,
    pub serialized_value: String,
}

impl fmt::Debug for EncryptedPluginSetting {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EncryptedPluginSetting")
            .field("storage_key", &self.storage_key)
            .field("serialized_value", &"<redacted>")
            .finish()
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EncryptedPortableSecret {
    pub kind: String,
    pub id: String,
    pub secret: Zeroizing<String>,
}

impl fmt::Debug for EncryptedPortableSecret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EncryptedPortableSecret")
            .field("kind", &self.kind)
            .field("id", &self.id)
            .field("secret", &"<redacted>")
            .finish()
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct EncryptedConnection {
    /// Stable relation key used only inside the encrypted archive.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_connection_id: Option<String>,
    pub name: String,
    pub group: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub auth: EncryptedAuth,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon_background_color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    pub tags: Vec<String>,
    pub options: ConnectionOptions,
    #[serde(
        default,
        skip_serializing_if = "EncryptedUpstreamProxyPolicy::is_use_global"
    )]
    pub upstream_proxy: EncryptedUpstreamProxyPolicy,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub proxy_chain: Vec<EncryptedProxyHop>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub forwards: Vec<EncryptedForward>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub privilege_credentials: Vec<EncryptedPrivilegeCredential>,
}

impl fmt::Debug for EncryptedConnection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EncryptedConnection")
            .field(
                "has_source_connection_id",
                &self.source_connection_id.is_some(),
            )
            .field("name", &self.name)
            .field("group", &self.group)
            // Notes are free-form and may contain operationally sensitive context.
            .field("has_notes", &self.notes.is_some())
            .field("host", &self.host)
            .field("port", &self.port)
            .field("username", &self.username)
            .field("auth", &self.auth)
            .field("color", &self.color)
            .field("tags", &self.tags)
            .field("options", &self.options)
            .field("upstream_proxy", &self.upstream_proxy)
            .field("proxy_chain_len", &self.proxy_chain.len())
            .field("forwards_len", &self.forwards.len())
            .field(
                "privilege_credentials_len",
                &self.privilege_credentials.len(),
            )
            .finish()
    }
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EncryptedPrivilegeCredential {
    pub id: String,
    pub connection_id: String,
    pub label: String,
    pub prompt_type: PrivilegePromptType,
    pub response_mode: PrivilegeResponseMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username_hint: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub prompt_patterns: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub host_patterns: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub second_factor_patterns: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub second_factor_user_hint: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub totp_credential_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secret: Option<Zeroizing<String>>,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_true")]
    pub require_click_to_send: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// Archives written before the prompt/response split stored a single `kind`.
/// Keep that shape readable so an older `.oxide` file still imports.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EncryptedPrivilegeCredentialWire {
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
    host_patterns: Vec<String>,
    #[serde(default)]
    second_factor_patterns: Vec<String>,
    #[serde(default)]
    second_factor_user_hint: Option<String>,
    #[serde(default)]
    totp_credential_id: Option<String>,
    #[serde(default)]
    secret: Option<Zeroizing<String>>,
    #[serde(default = "default_true")]
    enabled: bool,
    #[serde(default = "default_true")]
    require_click_to_send: bool,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

impl<'de> Deserialize<'de> for EncryptedPrivilegeCredential {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        use serde::de::Error as _;

        let wire = EncryptedPrivilegeCredentialWire::deserialize(deserializer)?;
        let legacy = wire.kind.map(LegacyPrivilegeCredentialKind::into_parts);
        let prompt_type = wire
            .prompt_type
            .or_else(|| legacy.map(|(prompt_type, _)| prompt_type))
            .ok_or_else(|| D::Error::missing_field("promptType"))?;
        // A credential that already identifies its prompt but predates the
        // split answered with a password only.
        let response_mode = wire
            .response_mode
            .or_else(|| legacy.map(|(_, response_mode)| response_mode))
            .unwrap_or_default();
        Ok(Self {
            id: wire.id,
            connection_id: wire.connection_id,
            label: wire.label,
            prompt_type,
            response_mode,
            username_hint: wire.username_hint,
            prompt_patterns: wire.prompt_patterns,
            host_patterns: wire.host_patterns,
            second_factor_patterns: wire.second_factor_patterns,
            second_factor_user_hint: wire.second_factor_user_hint,
            totp_credential_id: wire.totp_credential_id,
            secret: wire.secret,
            enabled: wire.enabled,
            require_click_to_send: wire.require_click_to_send,
            created_at: wire.created_at,
            updated_at: wire.updated_at,
        })
    }
}

impl fmt::Debug for EncryptedPrivilegeCredential {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EncryptedPrivilegeCredential")
            .field("id", &self.id)
            .field("connection_id", &self.connection_id)
            .field("label", &self.label)
            .field("prompt_type", &self.prompt_type)
            .field("response_mode", &self.response_mode)
            .field("username_hint", &self.username_hint)
            .field("prompt_patterns", &self.prompt_patterns)
            .field("host_patterns", &self.host_patterns)
            .field("second_factor_patterns", &self.second_factor_patterns)
            .field("second_factor_user_hint", &self.second_factor_user_hint)
            .field("totp_credential_id", &self.totp_credential_id)
            .field("secret", &self.secret.as_ref().map(|_| "<redacted>"))
            .field("enabled", &self.enabled)
            .field("require_click_to_send", &self.require_click_to_send)
            .field("created_at", &self.created_at)
            .field("updated_at", &self.updated_at)
            .finish()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "mode", rename_all = "snake_case")]
#[derive(Default)]
pub enum EncryptedUpstreamProxyPolicy {
    #[default]
    UseGlobal,
    Direct,
    Custom {
        proxy: EncryptedUpstreamProxyConfig,
    },
}

impl EncryptedUpstreamProxyPolicy {
    pub fn is_use_global(&self) -> bool {
        matches!(self, Self::UseGlobal)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct EncryptedUpstreamProxyConfig {
    pub protocol: SavedUpstreamProxyProtocol,
    pub host: String,
    pub port: u16,
    #[serde(default)]
    pub auth: EncryptedUpstreamProxyAuth,
    #[serde(default = "default_upstream_proxy_remote_dns")]
    pub remote_dns: bool,
    #[serde(default)]
    pub no_proxy: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "snake_case")]
#[derive(Default)]
pub enum EncryptedUpstreamProxyAuth {
    #[default]
    None,
    Password {
        username: String,
    },
}

fn default_upstream_proxy_remote_dns() -> bool {
    true
}

fn default_true() -> bool {
    true
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct OxideTunnelProfile {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    #[serde(default)]
    pub connect_on_startup: bool,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct EncryptedForward {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub forward_type: String,
    pub bind_address: String,
    pub bind_port: u16,
    pub target_host: String,
    pub target_port: u16,
    pub description: Option<String>,
    pub auto_start: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tunnel: Option<OxideTunnelProfile>,
}

impl fmt::Debug for EncryptedForward {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EncryptedForward")
            .field("id", &self.id)
            .field("forward_type", &self.forward_type)
            .field("bind_address", &self.bind_address)
            .field("bind_port", &self.bind_port)
            .field("target_host", &self.target_host)
            .field("target_port", &self.target_port)
            .field("description", &self.description)
            .field("auto_start", &self.auto_start)
            .finish()
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct EncryptedProxyHop {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub totp_credential_id: Option<String>,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub auth: EncryptedAuth,
}

impl fmt::Debug for EncryptedProxyHop {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EncryptedProxyHop")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("username", &self.username)
            .field("auth", &self.auth)
            .finish()
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EncryptedManagedKeyMetadata {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub certificate: Option<String>,
    pub key_id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fingerprint: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub public_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requires_passphrase: Option<bool>,
}

impl fmt::Debug for EncryptedManagedKeyMetadata {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EncryptedManagedKeyMetadata")
            .field("key_id", &self.key_id)
            .field("name", &self.name)
            .field("fingerprint", &self.fingerprint)
            .field("origin", &self.origin)
            .field("requires_passphrase", &self.requires_passphrase)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct EncryptedSshLoginCredential {
    pub id: String,
    pub name: String,
    pub revision: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub expects_secret: bool,
    pub auth: EncryptedAuth,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identity_agent: Option<String>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum EncryptedAuth {
    ManagedKeyReference {
        fingerprint: Option<String>,
        certificate: Option<String>,
    },
    Shared {
        credential_id: String,
    },
    Password {
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        empty_password: bool,
        password: Zeroizing<String>,
    },
    Key {
        key_path: String,
        passphrase: Option<Zeroizing<String>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        embedded_key: Option<Zeroizing<String>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        managed_key: Option<EncryptedManagedKeyMetadata>,
    },
    Certificate {
        key_path: String,
        cert_path: String,
        passphrase: Option<Zeroizing<String>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        embedded_key: Option<Zeroizing<String>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        embedded_cert: Option<Zeroizing<String>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        managed_key: Option<EncryptedManagedKeyMetadata>,
    },
    KeyboardInteractive,
    Agent,
    KerberosPreferred {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        server_identity: Option<String>,
        #[serde(default)]
        delegate_credentials: bool,
        fallback: Box<EncryptedAuth>,
    },
}

impl fmt::Debug for EncryptedAuth {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Auth material may be decrypted in memory during .oxide import/export,
        // so Debug must describe shape only and never include secret values.
        match self {
            Self::ManagedKeyReference { .. } => f.write_str("ManagedKeyReference"),
            Self::Shared { .. } => f.write_str("Shared"),
            Self::Password { .. } => f
                .debug_struct("Password")
                .field("password", &"<redacted>")
                .finish(),
            Self::Key {
                key_path,
                passphrase,
                embedded_key,
                managed_key,
            } => f
                .debug_struct("Key")
                .field("key_path", key_path)
                .field("passphrase", &passphrase.as_ref().map(|_| "<redacted>"))
                .field("embedded_key", &embedded_key.as_ref().map(|_| "<redacted>"))
                .field("managed_key", managed_key)
                .finish(),
            Self::Certificate {
                key_path,
                cert_path,
                passphrase,
                embedded_key,
                embedded_cert,
                managed_key,
            } => f
                .debug_struct("Certificate")
                .field("key_path", key_path)
                .field("cert_path", cert_path)
                .field("passphrase", &passphrase.as_ref().map(|_| "<redacted>"))
                .field("embedded_key", &embedded_key.as_ref().map(|_| "<redacted>"))
                .field(
                    "embedded_cert",
                    &embedded_cert.as_ref().map(|_| "<redacted>"),
                )
                .field("managed_key", managed_key)
                .finish(),
            Self::KeyboardInteractive => f.write_str("KeyboardInteractive"),
            Self::Agent => f.write_str("Agent"),
            Self::KerberosPreferred {
                server_identity,
                delegate_credentials,
                fallback,
            } => f
                .debug_struct("KerberosPreferred")
                .field("server_identity_configured", &server_identity.is_some())
                .field("delegate_credentials", delegate_credentials)
                .field("fallback", fallback)
                .finish(),
        }
    }
}

#[derive(Debug)]
pub struct OxideFile {
    pub metadata: Option<OxideMetadata>,
    pub(super) archive: Option<Vec<u8>>,
    pub salt: [u8; SALT_LEN],
    pub nonce: [u8; NONCE_LEN],
    pub encrypted_data: Vec<u8>,
    pub tag: [u8; TAG_LEN],
    pub kdf_version: u32,
}

impl OxideFile {
    pub fn to_bytes(&self) -> Result<Vec<u8>, OxideFileError> {
        if let Some(bytes) = &self.archive {
            return Ok(bytes.clone());
        }
        let metadata_json = serde_json::to_vec(&self.metadata)?;
        let header = FileHeader::new(metadata_json.len() as u32, self.encrypted_data.len() as u32);

        let mut bytes = Vec::with_capacity(
            21 + SALT_LEN + NONCE_LEN + metadata_json.len() + self.encrypted_data.len() + TAG_LEN,
        );
        bytes.extend_from_slice(&header.to_bytes());
        bytes.extend_from_slice(&self.salt);
        bytes.extend_from_slice(&self.nonce);
        bytes.extend_from_slice(&metadata_json);
        bytes.extend_from_slice(&self.encrypted_data);
        bytes.extend_from_slice(&self.tag);
        Ok(bytes)
    }

    pub fn from_bytes(data: &[u8]) -> Result<Self, OxideFileError> {
        if data.get(5..9) == Some(2u32.to_le_bytes().as_slice()) {
            let flags = super::container::validate_container(data)?;
            if flags & !kdf_flags::KDF_VERSION_MASK != 0 {
                return Err(OxideFileError::InvalidFormat(
                    "Expected a password-encrypted archive".into(),
                ));
            }
            return Ok(Self {
                metadata: None,
                archive: Some(data.to_vec()),
                salt: data[21..21 + SALT_LEN]
                    .try_into()
                    .map_err(|_| OxideFileError::CryptoError)?,
                nonce: data[21 + SALT_LEN..21 + SALT_LEN + NONCE_LEN]
                    .try_into()
                    .map_err(|_| OxideFileError::CryptoError)?,
                encrypted_data: Vec::new(),
                tag: [0; TAG_LEN],
                kdf_version: flags & kdf_flags::KDF_VERSION_MASK,
            });
        }
        let mut cursor = Cursor::new(data);
        let mut header_bytes = [0u8; 21];
        cursor
            .read_exact(&mut header_bytes)
            .map_err(|_| OxideFileError::InvalidFormat("Failed to read header".into()))?;
        let header = FileHeader::from_bytes(&header_bytes)?;

        let expected_len = 21usize
            .saturating_add(SALT_LEN)
            .saturating_add(NONCE_LEN)
            .saturating_add(header.metadata_length as usize)
            .saturating_add(header.encrypted_data_length as usize)
            .saturating_add(TAG_LEN);
        if data.len() < expected_len {
            return Err(OxideFileError::InvalidFormat(
                "File is shorter than header lengths".into(),
            ));
        }

        let mut salt = [0u8; SALT_LEN];
        cursor
            .read_exact(&mut salt)
            .map_err(|_| OxideFileError::InvalidFormat("Failed to read salt".into()))?;
        let mut nonce = [0u8; NONCE_LEN];
        cursor
            .read_exact(&mut nonce)
            .map_err(|_| OxideFileError::InvalidFormat("Failed to read nonce".into()))?;

        let mut metadata_bytes = vec![0u8; header.metadata_length as usize];
        cursor
            .read_exact(&mut metadata_bytes)
            .map_err(|_| OxideFileError::InvalidFormat("Failed to read metadata".into()))?;
        let metadata = serde_json::from_slice(&metadata_bytes)?;

        let mut encrypted_data = vec![0u8; header.encrypted_data_length as usize];
        cursor
            .read_exact(&mut encrypted_data)
            .map_err(|_| OxideFileError::InvalidFormat("Failed to read encrypted data".into()))?;
        let mut tag = [0u8; TAG_LEN];
        cursor
            .read_exact(&mut tag)
            .map_err(|_| OxideFileError::InvalidFormat("Failed to read tag".into()))?;

        Ok(Self {
            metadata: Some(metadata),
            archive: None,
            salt,
            nonce,
            encrypted_data,
            tag,
            kdf_version: header.kdf_version(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_key_auth_deserializes_without_managed_metadata() {
        let json = r#"{
            "type": "key",
            "key_path": "~/.ssh/id_ed25519",
            "passphrase": null,
            "embedded_key": null
        }"#;

        let auth: EncryptedAuth = serde_json::from_str(json).unwrap();

        match auth {
            EncryptedAuth::Key {
                key_path,
                managed_key,
                ..
            } => {
                assert_eq!(key_path, "~/.ssh/id_ed25519");
                assert!(managed_key.is_none());
            }
            other => panic!("unexpected auth: {other:?}"),
        }
    }

    #[test]
    fn managed_key_metadata_keeps_key_auth_shape() {
        let auth = EncryptedAuth::Key {
            key_path: "managed-SHA256-test.key".to_string(),
            passphrase: None,
            embedded_key: Some(Zeroizing::new("base64-private-key".to_string())),
            managed_key: Some(EncryptedManagedKeyMetadata {
                certificate: None,
                key_id: "managed-key-1".to_string(),
                name: "Imported managed key".to_string(),
                fingerprint: Some("SHA256:test".to_string()),
                public_key: Some("ssh-ed25519 AAAA".to_string()),
                origin: Some("oxide_import".to_string()),
                requires_passphrase: Some(false),
            }),
        };

        let value = serde_json::to_value(auth).unwrap();

        assert_eq!(value["type"], "key");
        assert_eq!(value["managed_key"]["keyId"], "managed-key-1");
        assert_eq!(value["managed_key"]["fingerprint"], "SHA256:test");
        assert!(value.get("embedded_key").is_some());
    }
}
