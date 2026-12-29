use std::{collections::BTreeSet, fmt, fs, path::PathBuf};

use parking_lot::RwLock;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::handles::ClientRef;

#[derive(
    Debug, Clone, Copy, Hash, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum ToolGroup {
    Basic,
    ConnectionDirectory,
    ConnectionRead,
    ConnectionManage,
    CredentialManage,
    NodeSession,
    TerminalSession,
    TerminalObserve,
    TerminalInput,
    RecordingControl,
    RecordingContent,
    DesktopSession,
    DesktopObserve,
    DesktopInput,
    DesktopClipboard,
    CommandObserve,
    CommandExecute,
    AuditRead,
    ArtifactTransfer,
    HostToolsObserve,
    HostToolsOperate,
    QuickCommandRead,
    QuickCommandContentRead,
    QuickCommandManage,
    QuickCommandExecute,
    AddonRead,
    AddonManage,
    ForwardRead,
    ForwardManage,
    FileRead,
    FileWrite,
    WorkspaceRead,
    WorkspaceEdit,
    CloudSync,
}

impl ToolGroup {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Basic => "basic",
            Self::ConnectionDirectory => "connection_directory",
            Self::ConnectionRead => "connection_read",
            Self::ConnectionManage => "connection_manage",
            Self::CredentialManage => "credential_manage",
            Self::NodeSession => "node_session",
            Self::TerminalSession => "terminal_session",
            Self::TerminalObserve => "terminal_observe",
            Self::TerminalInput => "terminal_input",
            Self::RecordingControl => "recording_control",
            Self::RecordingContent => "recording_content",
            Self::DesktopSession => "desktop_session",
            Self::DesktopObserve => "desktop_observe",
            Self::DesktopInput => "desktop_input",
            Self::DesktopClipboard => "desktop_clipboard",
            Self::CommandObserve => "command_observe",
            Self::CommandExecute => "command_execute",
            Self::AuditRead => "audit_read",
            Self::ArtifactTransfer => "artifact_transfer",
            Self::HostToolsObserve => "host_tools_observe",
            Self::HostToolsOperate => "host_tools_operate",
            Self::QuickCommandRead => "quick_command_read",
            Self::QuickCommandContentRead => "quick_command_content_read",
            Self::QuickCommandManage => "quick_command_manage",
            Self::QuickCommandExecute => "quick_command_execute",
            Self::AddonRead => "addon_read",
            Self::AddonManage => "addon_manage",
            Self::ForwardRead => "forward_read",
            Self::ForwardManage => "forward_manage",
            Self::FileRead => "file_read",
            Self::FileWrite => "file_write",
            Self::WorkspaceRead => "workspace_read",
            Self::WorkspaceEdit => "workspace_edit",
            Self::CloudSync => "cloud_sync",
        }
    }

    pub const fn selectable() -> &'static [Self] {
        &[
            Self::ConnectionDirectory,
            Self::ConnectionRead,
            Self::ConnectionManage,
            Self::CredentialManage,
            Self::NodeSession,
            Self::TerminalSession,
            Self::TerminalObserve,
            Self::TerminalInput,
            Self::RecordingControl,
            Self::RecordingContent,
            Self::DesktopSession,
            Self::DesktopObserve,
            Self::DesktopInput,
            Self::DesktopClipboard,
            Self::CommandObserve,
            Self::CommandExecute,
            Self::AuditRead,
            Self::ArtifactTransfer,
            Self::HostToolsObserve,
            Self::HostToolsOperate,
            Self::QuickCommandRead,
            Self::QuickCommandContentRead,
            Self::QuickCommandManage,
            Self::QuickCommandExecute,
            Self::AddonRead,
            Self::AddonManage,
            Self::ForwardRead,
            Self::ForwardManage,
            Self::FileRead,
            Self::FileWrite,
            Self::WorkspaceRead,
            Self::WorkspaceEdit,
            Self::CloudSync,
        ]
    }
}

#[derive(Debug, Clone, Copy, Default, Hash, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClientApprovalMode {
    #[default]
    Standard,
    Unattended,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ClientProjection {
    pub client_ref: ClientRef,
    pub label: String,
    pub enabled: bool,
    pub approval_mode: ClientApprovalMode,
    pub include_user_terminals: bool,
    pub tool_groups: BTreeSet<ToolGroup>,
}

#[derive(Clone)]
struct ClientRecord {
    projection: ClientProjection,
    credential_digest: [u8; 32],
}

struct ClientRegistryState {
    clients: Vec<ClientRecord>,
}

pub struct ClientRegistry {
    state: RwLock<ClientRegistryState>,
    persistence_path: Option<PathBuf>,
}

pub struct ClientCredential(Zeroizing<String>);

impl ClientCredential {
    fn generate() -> Self {
        Self(Zeroizing::new(format!(
            "{}{}",
            Uuid::new_v4().simple(),
            Uuid::new_v4().simple()
        )))
    }

    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for ClientCredential {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("ClientCredential([REDACTED])")
    }
}

pub struct RegisteredClient {
    pub projection: ClientProjection,
    pub credential: ClientCredential,
}

#[derive(Debug, thiserror::Error)]
pub enum ClientRegistryError {
    #[error("the client does not exist")]
    NotFound,
    #[error("the MCP client name is invalid or already in use")]
    InvalidLabel,
    #[error("failed to read the MCP client registry: {0}")]
    Read(#[source] std::io::Error),
    #[error("failed to decode the MCP client registry: {0}")]
    Decode(#[source] serde_json::Error),
    #[error("unsupported MCP client registry version {0}")]
    UnsupportedVersion(u32),
    #[error("the MCP client registry contains an invalid credential digest")]
    InvalidDigest,
    #[error("failed to encode the MCP client registry: {0}")]
    Encode(#[source] serde_json::Error),
    #[error("failed to save the MCP client registry: {0}")]
    Write(#[source] std::io::Error),
}

#[derive(Debug, Serialize, Deserialize)]
struct PersistedClientRegistry {
    version: u32,
    clients: Vec<PersistedClientRecord>,
}

#[derive(Debug, Serialize, Deserialize)]
struct PersistedClientRecord {
    client_ref: ClientRef,
    label: String,
    enabled: bool,
    #[serde(default)]
    approval_mode: ClientApprovalMode,
    #[serde(default)]
    include_user_terminals: bool,
    tool_groups: BTreeSet<ToolGroup>,
    credential_digest: String,
}

impl Default for ClientRegistry {
    fn default() -> Self {
        Self {
            state: RwLock::new(ClientRegistryState {
                clients: Vec::new(),
            }),
            persistence_path: None,
        }
    }
}

impl ClientRegistry {
    /// Opens local authorization metadata that is intentionally separate from settings and sync.
    pub fn open(path: impl Into<PathBuf>) -> Result<Self, ClientRegistryError> {
        let path = path.into();
        let clients = if path.exists() {
            let bytes = fs::read(&path).map_err(ClientRegistryError::Read)?;
            let persisted: PersistedClientRegistry =
                serde_json::from_slice(&bytes).map_err(ClientRegistryError::Decode)?;
            if !matches!(persisted.version, 1 | 2) {
                return Err(ClientRegistryError::UnsupportedVersion(persisted.version));
            }
            persisted
                .clients
                .into_iter()
                .map(|record| {
                    let mut tool_groups = record.tool_groups;
                    tool_groups.insert(ToolGroup::Basic);
                    Ok(ClientRecord {
                        projection: ClientProjection {
                            client_ref: record.client_ref,
                            label: record.label,
                            enabled: record.enabled,
                            approval_mode: record.approval_mode,
                            include_user_terminals: record.include_user_terminals,
                            tool_groups,
                        },
                        credential_digest: decode_digest(&record.credential_digest)?,
                    })
                })
                .collect::<Result<Vec<_>, ClientRegistryError>>()?
        } else {
            Vec::new()
        };
        Ok(Self {
            state: RwLock::new(ClientRegistryState { clients }),
            persistence_path: Some(path),
        })
    }

    pub fn register(
        &self,
        label: impl Into<String>,
        approval_mode: ClientApprovalMode,
        include_user_terminals: bool,
        tool_groups: impl IntoIterator<Item = ToolGroup>,
    ) -> Result<RegisteredClient, ClientRegistryError> {
        let mut tool_groups = tool_groups.into_iter().collect::<BTreeSet<_>>();
        tool_groups.insert(ToolGroup::Basic);
        let projection = ClientProjection {
            client_ref: ClientRef::new(),
            label: label.into(),
            enabled: true,
            approval_mode,
            include_user_terminals,
            tool_groups,
        };
        self.insert_client(&mut self.state.write(), projection)
    }

    pub fn copy_permissions(
        &self,
        source: &ClientRef,
        label: String,
    ) -> Result<RegisteredClient, ClientRegistryError> {
        let mut state = self.state.write();
        if !Self::label_available(&label, state.clients.iter().map(|r| &r.projection), None) {
            return Err(ClientRegistryError::InvalidLabel);
        }
        let original = &state
            .clients
            .iter()
            .find(|record| &record.projection.client_ref == source)
            .ok_or(ClientRegistryError::NotFound)?
            .projection;
        // Copy policy only. A disabled source must never produce a live credential.
        let projection = ClientProjection {
            client_ref: ClientRef::new(),
            label: label.trim().to_owned(),
            enabled: original.enabled,
            approval_mode: original.approval_mode,
            include_user_terminals: original.include_user_terminals,
            tool_groups: original.tool_groups.clone(),
        };
        self.insert_client(&mut state, projection)
    }

    pub fn label_available<'a>(
        label: &str,
        mut clients: impl Iterator<Item = &'a ClientProjection>,
        except: Option<&ClientRef>,
    ) -> bool {
        let label = label.trim();
        if label.is_empty()
            || label.chars().count() > 64
            || label.chars().any(|c| {
                c.is_control() || matches!(c, '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
            })
        {
            return false;
        }
        let key = label.to_lowercase();
        !clients.any(|client| {
            Some(&client.client_ref) != except && client.label.trim().to_lowercase() == key
        })
    }

    pub fn rename(&self, client: &ClientRef, label: String) -> Result<(), ClientRegistryError> {
        let mut state = self.state.write();
        let index = state
            .clients
            .iter()
            .position(|r| &r.projection.client_ref == client)
            .ok_or(ClientRegistryError::NotFound)?;
        if !Self::label_available(
            &label,
            state.clients.iter().map(|r| &r.projection),
            Some(client),
        ) {
            return Err(ClientRegistryError::InvalidLabel);
        }
        let previous = std::mem::replace(
            &mut state.clients[index].projection.label,
            label.trim().to_owned(),
        );
        if let Err(error) = self.persist(&state) {
            state.clients[index].projection.label = previous;
            return Err(error);
        }
        Ok(())
    }

    fn insert_client(
        &self,
        state: &mut ClientRegistryState,
        projection: ClientProjection,
    ) -> Result<RegisteredClient, ClientRegistryError> {
        let credential = ClientCredential::generate();
        state.clients.push(ClientRecord {
            projection: projection.clone(),
            credential_digest: credential_digest(credential.expose()),
        });
        if let Err(error) = self.persist(state) {
            state.clients.pop();
            return Err(error);
        }
        Ok(RegisteredClient {
            projection,
            credential,
        })
    }

    pub fn authenticate_bearer(&self, authorization: &str) -> Option<ClientProjection> {
        let token = authorization.strip_prefix("Bearer ")?;
        let candidate = credential_digest(token);
        self.state
            .read()
            .clients
            .iter()
            .find(|record| {
                record.projection.enabled && bool::from(record.credential_digest.ct_eq(&candidate))
            })
            .map(|record| record.projection.clone())
    }

    pub fn get(&self, client_ref: &ClientRef) -> Option<ClientProjection> {
        self.state
            .read()
            .clients
            .iter()
            .find(|record| &record.projection.client_ref == client_ref)
            .map(|record| record.projection.clone())
    }

    pub fn list(&self) -> Vec<ClientProjection> {
        self.state
            .read()
            .clients
            .iter()
            .map(|record| record.projection.clone())
            .collect()
    }

    pub fn set_groups(
        &self,
        client_ref: &ClientRef,
        tool_groups: impl IntoIterator<Item = ToolGroup>,
    ) -> Result<(), ClientRegistryError> {
        let mut state = self.state.write();
        let record = state
            .clients
            .iter_mut()
            .find(|record| &record.projection.client_ref == client_ref)
            .ok_or(ClientRegistryError::NotFound)?;
        let previous = record.projection.tool_groups.clone();
        let mut tool_groups = tool_groups.into_iter().collect::<BTreeSet<_>>();
        tool_groups.insert(ToolGroup::Basic);
        record.projection.tool_groups = tool_groups;
        if let Err(error) = self.persist(&state) {
            let record = state
                .clients
                .iter_mut()
                .find(|record| &record.projection.client_ref == client_ref)
                .expect("client was found before persistence");
            record.projection.tool_groups = previous;
            return Err(error);
        }
        Ok(())
    }

    pub fn set_approval_mode(
        &self,
        client_ref: &ClientRef,
        approval_mode: ClientApprovalMode,
    ) -> Result<(), ClientRegistryError> {
        let mut state = self.state.write();
        let record = state
            .clients
            .iter_mut()
            .find(|record| &record.projection.client_ref == client_ref)
            .ok_or(ClientRegistryError::NotFound)?;
        let previous = record.projection.approval_mode;
        record.projection.approval_mode = approval_mode;
        if let Err(error) = self.persist(&state) {
            let record = state
                .clients
                .iter_mut()
                .find(|record| &record.projection.client_ref == client_ref)
                .expect("client was found before persistence");
            record.projection.approval_mode = previous;
            return Err(error);
        }
        Ok(())
    }

    pub fn set_include_user_terminals(
        &self,
        client_ref: &ClientRef,
        include: bool,
    ) -> Result<(), ClientRegistryError> {
        let mut state = self.state.write();
        let index = state
            .clients
            .iter()
            .position(|record| &record.projection.client_ref == client_ref)
            .ok_or(ClientRegistryError::NotFound)?;
        let previous = state.clients[index].projection.include_user_terminals;
        state.clients[index].projection.include_user_terminals = include;
        if let Err(error) = self.persist(&state) {
            state.clients[index].projection.include_user_terminals = previous;
            return Err(error);
        }
        Ok(())
    }

    pub fn set_enabled(
        &self,
        client_ref: &ClientRef,
        enabled: bool,
    ) -> Result<(), ClientRegistryError> {
        let mut state = self.state.write();
        let record = state
            .clients
            .iter_mut()
            .find(|record| &record.projection.client_ref == client_ref)
            .ok_or(ClientRegistryError::NotFound)?;
        let previous = record.projection.enabled;
        record.projection.enabled = enabled;
        if let Err(error) = self.persist(&state) {
            let record = state
                .clients
                .iter_mut()
                .find(|record| &record.projection.client_ref == client_ref)
                .expect("client was found before persistence");
            record.projection.enabled = previous;
            return Err(error);
        }
        Ok(())
    }

    pub fn remove(&self, client_ref: &ClientRef) -> Result<(), ClientRegistryError> {
        let mut state = self.state.write();
        let Some(index) = state
            .clients
            .iter()
            .position(|record| &record.projection.client_ref == client_ref)
        else {
            return Err(ClientRegistryError::NotFound);
        };
        let removed = state.clients.remove(index);
        if let Err(error) = self.persist(&state) {
            state.clients.insert(index, removed);
            return Err(error);
        }
        Ok(())
    }

    pub fn rotate_credential(
        &self,
        client_ref: &ClientRef,
    ) -> Result<ClientCredential, ClientRegistryError> {
        let credential = ClientCredential::generate();
        let credential_digest = credential_digest(credential.expose());

        let mut state = self.state.write();
        let record = state
            .clients
            .iter_mut()
            .find(|record| &record.projection.client_ref == client_ref)
            .ok_or(ClientRegistryError::NotFound)?;
        let previous = record.credential_digest;
        record.credential_digest = credential_digest;
        if let Err(error) = self.persist(&state) {
            let record = state
                .clients
                .iter_mut()
                .find(|record| &record.projection.client_ref == client_ref)
                .expect("client was found before persistence");
            record.credential_digest = previous;
            return Err(error);
        }
        Ok(credential)
    }

    fn persist(&self, state: &ClientRegistryState) -> Result<(), ClientRegistryError> {
        let Some(path) = &self.persistence_path else {
            return Ok(());
        };
        let persisted = PersistedClientRegistry {
            version: 2,
            clients: state
                .clients
                .iter()
                .map(|record| PersistedClientRecord {
                    client_ref: record.projection.client_ref.clone(),
                    label: record.projection.label.clone(),
                    enabled: record.projection.enabled,
                    approval_mode: record.projection.approval_mode,
                    include_user_terminals: record.projection.include_user_terminals,
                    tool_groups: record.projection.tool_groups.clone(),
                    credential_digest: encode_digest(&record.credential_digest),
                })
                .collect(),
        };
        let bytes = serde_json::to_vec_pretty(&persisted).map_err(ClientRegistryError::Encode)?;
        oxideterm_atomic_file::durable_write(path, &bytes).map_err(ClientRegistryError::Write)
    }
}

fn credential_digest(token: &str) -> [u8; 32] {
    Sha256::digest(token.as_bytes()).into()
}

fn encode_digest(digest: &[u8; 32]) -> String {
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn decode_digest(value: &str) -> Result<[u8; 32], ClientRegistryError> {
    if value.len() != 64 {
        return Err(ClientRegistryError::InvalidDigest);
    }
    let mut digest = [0_u8; 32];
    for (index, byte) in digest.iter_mut().enumerate() {
        let offset = index * 2;
        *byte = u8::from_str_radix(&value[offset..offset + 2], 16)
            .map_err(|_| ClientRegistryError::InvalidDigest)?;
    }
    Ok(digest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn persisted_client_registry_authenticates_without_storing_cleartext_credential() {
        let registry_path = std::env::temp_dir().join(format!(
            "oxideterm-public-mcp-clients-{}.json",
            Uuid::new_v4().simple()
        ));
        let registry = ClientRegistry::open(&registry_path).expect("open empty registry");
        let registered = registry
            .register(
                "integration client",
                ClientApprovalMode::Unattended,
                true,
                [ToolGroup::TerminalObserve, ToolGroup::TerminalInput],
            )
            .expect("register client");
        let credential = Zeroizing::new(registered.credential.expose().to_owned());
        let persisted = fs::read(&registry_path).expect("read persisted registry");
        let persisted_json: serde_json::Value =
            serde_json::from_slice(&persisted).expect("decode persisted registry");
        assert_eq!(persisted_json["version"], 2);
        assert!(
            !persisted
                .windows(credential.len())
                .any(|window| window == credential.as_bytes())
        );

        let reopened = ClientRegistry::open(&registry_path).expect("reopen persisted registry");
        let authorization = Zeroizing::new(format!("Bearer {}", credential.as_str()));
        let authenticated = reopened
            .authenticate_bearer(&authorization)
            .expect("authenticate persisted digest");
        assert_eq!(authenticated.client_ref, registered.projection.client_ref);
        assert!(authenticated.include_user_terminals);

        reopened
            .set_include_user_terminals(&authenticated.client_ref, false)
            .expect("narrow terminal scope");
        let narrowed = ClientRegistry::open(&registry_path)
            .unwrap()
            .authenticate_bearer(&authorization)
            .unwrap();
        assert!(!narrowed.include_user_terminals);
        assert_eq!(narrowed.tool_groups, authenticated.tool_groups);

        let source = &authenticated.client_ref;
        reopened.rename(source, "  Claude Code  ".into()).unwrap();
        let copy = reopened.copy_permissions(source, "Codex".into()).unwrap();
        let other = &copy.projection.client_ref;
        assert_ne!(source, other);
        assert!(matches!(
            reopened.rename(other, "claude code".into()),
            Err(ClientRegistryError::InvalidLabel)
        ));
        let other_auth = Zeroizing::new(format!("Bearer {}", copy.credential.expose()));
        let saved = ClientRegistry::open(&registry_path).unwrap();
        let original = saved.authenticate_bearer(&authorization).unwrap();
        assert_eq!(&original.client_ref, source);
        assert_eq!(original.label, "Claude Code");
        let copied = saved.authenticate_bearer(&other_auth).unwrap();
        assert_eq!(&copied.client_ref, other);
        assert_eq!(copied.label, "Codex");
        assert_eq!(copied.approval_mode, ClientApprovalMode::Unattended);
        assert_eq!(copied.tool_groups, original.tool_groups);
        assert!(!copied.include_user_terminals);
        let next = saved.rotate_credential(source).unwrap();
        let next_auth = Zeroizing::new(format!("Bearer {}", next.expose()));
        let saved = ClientRegistry::open(&registry_path).unwrap();
        assert!(saved.authenticate_bearer(&authorization).is_none());
        assert_eq!(saved.authenticate_bearer(&next_auth), Some(original));
        assert_eq!(saved.authenticate_bearer(&other_auth), Some(copied));
        saved.set_enabled(other, false).unwrap();
        let disabled = saved.copy_permissions(other, "Cursor".into()).unwrap();
        let disabled_auth = Zeroizing::new(format!("Bearer {}", disabled.credential.expose()));
        assert!(saved.authenticate_bearer(&disabled_auth).is_none());
        let bytes = fs::read(&registry_path).unwrap();
        for secret in [
            copy.credential.expose(),
            next.expose(),
            disabled.credential.expose(),
        ] {
            assert!(
                !bytes
                    .windows(secret.len())
                    .any(|chunk| chunk == secret.as_bytes())
            );
        }

        let mut previous_format = persisted_json;
        previous_format["clients"][0]
            .as_object_mut()
            .unwrap()
            .remove("include_user_terminals");
        fs::write(
            &registry_path,
            serde_json::to_vec(&previous_format).unwrap(),
        )
        .unwrap();
        let upgraded = ClientRegistry::open(&registry_path)
            .unwrap()
            .authenticate_bearer(&authorization)
            .unwrap();
        assert!(!upgraded.include_user_terminals);
        assert_eq!(upgraded.approval_mode, ClientApprovalMode::Unattended);
        assert!(upgraded.tool_groups.contains(&ToolGroup::TerminalInput));

        let legacy_client_ref = ClientRef::new();
        let legacy_token = Zeroizing::new("legacy-high-entropy-test-token".to_owned());
        let legacy_registry = serde_json::json!({
            "version": 1,
            "clients": [{
                "client_ref": legacy_client_ref,
                "label": "legacy client",
                "enabled": true,
                "tool_groups": ["basic"],
                "credential_digest": encode_digest(&credential_digest(&legacy_token)),
            }],
        });
        fs::write(
            &registry_path,
            serde_json::to_vec_pretty(&legacy_registry).expect("encode legacy registry"),
        )
        .expect("write legacy registry");
        let migrated = ClientRegistry::open(&registry_path).expect("open legacy registry");
        let legacy_projection = migrated
            .get(&legacy_client_ref)
            .expect("load legacy client");
        assert_eq!(
            legacy_projection.approval_mode,
            ClientApprovalMode::Standard
        );
        migrated
            .set_enabled(&legacy_client_ref, false)
            .expect("persist migrated registry");
        let migrated_json: serde_json::Value =
            serde_json::from_slice(&fs::read(&registry_path).expect("read migrated registry"))
                .expect("decode migrated registry");
        assert_eq!(migrated_json["version"], 2);

        let _ = fs::remove_file(registry_path);
    }
}
