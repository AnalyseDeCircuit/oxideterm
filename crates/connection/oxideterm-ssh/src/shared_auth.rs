use std::path::PathBuf;

use oxideterm_connections::{
    ConnectionStore, LoginProfileKind, MoshProfile, SavedAuth, SavedConnection, SavedSshIdentity,
    SecretString, SshLoginCredential, StandaloneSftpProfile,
};
use serde::Serialize;

use crate::{AuthMethod, SshConfig, SshTransportError};

/// Only trusted local selections can attach a catalog to a runtime handshake.
#[derive(Clone, PartialEq, Eq, Serialize)]
pub struct SharedLoginAuth {
    credential_id: String,
    pub(crate) revision: String,
    #[serde(skip)]
    store_path: PathBuf,
    #[serde(skip)]
    identity_agent: Option<String>,
    #[serde(skip)]
    saved_route: Option<(LoginProfileKind, String, Option<SavedSshIdentity>)>,
}

impl SharedLoginAuth {
    pub fn from_store(store: &ConnectionStore, id: &str) -> Option<Self> {
        let credential = store.ssh_login_credential(id)?;
        credential.validate().ok()?;
        Some(Self {
            credential_id: id.to_owned(),
            revision: credential.revision.clone(),
            identity_agent: credential.identity_agent.clone(),
            store_path: store.path().to_owned(),
            saved_route: None,
        })
    }

    pub fn credential_id(&self) -> &str {
        &self.credential_id
    }

    pub fn matches_saved_auth(&self, store: &ConnectionStore, saved: &SavedAuth) -> bool {
        saved.shared_credential_id() == Some(self.credential_id())
            && self.is_current_in(store)
            && self.saved_route.as_ref().is_none_or(|(kind, id, route)| {
                route.is_some() && store.saved_login_route_identity(*kind, id) == *route
            })
    }

    pub fn is_current_in(&self, store: &ConnectionStore) -> bool {
        store
            .ssh_login_credential(self.credential_id())
            .is_some_and(|c| c.revision == self.revision)
    }

    fn unavailable() -> SshTransportError {
        SshTransportError::AuthenticationFailed("SSH login credential unavailable".into())
    }

    fn latest(&self) -> Result<(ConnectionStore, SshLoginCredential), SshTransportError> {
        let store =
            ConnectionStore::load_read_only(&self.store_path).map_err(|_| Self::unavailable())?;
        let credential = self.checked_credential(&store)?.clone();
        Ok((store, credential))
    }

    fn checked_credential<'a>(
        &self,
        store: &'a ConnectionStore,
    ) -> Result<&'a SshLoginCredential, SshTransportError> {
        if store.path() != self.store_path
            || self
                .saved_route
                .as_ref()
                .is_some_and(|(kind, owner, expected)| {
                    expected.is_none()
                        || store.saved_login_route_identity(*kind, owner) != *expected
                })
        {
            return Err(SshTransportError::AuthenticationFailed(
                "SSH login credential binding changed before authentication".into(),
            ));
        }
        let credential = store
            .ssh_login_credential(&self.credential_id)
            .ok_or_else(Self::unavailable)?;
        credential.validate().map_err(|_| Self::unavailable())?;
        Ok(credential)
    }

    fn resolve(&self) -> Result<AuthMethod, SshTransportError> {
        let (store, credential) = self.latest()?;
        if credential.revision != self.revision || credential.identity_agent != self.identity_agent
        {
            // Pool admission and the handshake must describe the same SSH identity.
            return Err(SshTransportError::AuthenticationFailed(
                "SSH login credential changed before authentication".into(),
            ));
        }
        let auth = credential.auth;
        let passphrase = || {
            store
                .get_saved_auth_passphrase(&auth)
                .map(|secret| secret.map(SecretString::into_zeroizing))
                .map_err(|_| Self::unavailable())
        };
        Ok(match &auth {
            SavedAuth::Password {
                empty_password: true,
                ..
            } => AuthMethod::password(""),
            SavedAuth::Password {
                keychain_id: None, ..
            } => AuthMethod::password_prompt(),
            SavedAuth::Password { .. } => AuthMethod::password_secret(
                store
                    .get_saved_auth_password_optional(&auth)
                    .map_err(|_| Self::unavailable())?
                    .ok_or_else(Self::unavailable)?
                    .into_zeroizing(),
            ),
            SavedAuth::Key { key_path, .. } => {
                AuthMethod::key_secret(key_path.clone(), passphrase()?)
            }
            SavedAuth::ManagedKey { key_id, .. } => {
                AuthMethod::managed_key_secret(key_id.clone(), passphrase()?)
            }
            SavedAuth::Certificate {
                key_path,
                cert_path,
                ..
            } => AuthMethod::certificate_secret(key_path.clone(), cert_path.clone(), passphrase()?),
            SavedAuth::Agent => AuthMethod::Agent,
            SavedAuth::KeyboardInteractive => AuthMethod::KeyboardInteractive,
            SavedAuth::KerberosPreferred { .. } | SavedAuth::Shared { .. } => {
                return Err(Self::unavailable());
            }
        })
    }

    pub(crate) async fn resolve_for_handshake(&self) -> Result<AuthMethod, SshTransportError> {
        let binding = self.clone();
        tokio::task::spawn_blocking(move || binding.resolve())
            .await
            .map_err(|_| Self::unavailable())?
    }
}

impl AuthMethod {
    pub fn shared_login_credential(&self) -> Option<&SharedLoginAuth> {
        match self {
            Self::Shared(binding) => Some(binding),
            Self::KerberosPreferred { fallback, .. } => fallback.shared_login_credential(),
            _ => None,
        }
    }

    pub(crate) fn login_agent_endpoint<'a>(&'a self, inline: Option<&'a str>) -> Option<&'a str> {
        // Clearing a shared Agent endpoint restores auto-detection for all its consumers.
        self.shared_login_credential()
            .map_or(inline, |binding| binding.identity_agent.as_deref())
    }

    pub(crate) fn shared_login_credential_mut(&mut self) -> Option<&mut SharedLoginAuth> {
        match self {
            Self::Shared(binding) => Some(binding),
            Self::KerberosPreferred { fallback, .. } => fallback.shared_login_credential_mut(),
            _ => None,
        }
    }
}

impl SshConfig {
    pub fn discovery_login_matches_source(&self) -> bool {
        self.discovery_origin.as_ref().is_none_or(|origin| {
            let credential = match &self.auth {
                AuthMethod::Shared(binding) => Some(binding.credential_id()),
                _ if self.auth.shared_login_credential().is_some() => return false,
                _ => None,
            };
            origin.permits_ssh_login(credential, &self.host, self.port, &self.username)
                && !self
                    .proxy_chain
                    .iter()
                    .flatten()
                    .any(|hop| hop.auth.shared_login_credential().is_some())
        })
    }

    pub fn uses_shared_login_credential(&self) -> bool {
        self.auth.shared_login_credential().is_some()
            || self
                .proxy_chain
                .iter()
                .flatten()
                .any(|hop| hop.auth.shared_login_credential().is_some())
    }

    pub fn bind_shared_login_route(self, store: &ConnectionStore, owner: &SavedConnection) -> Self {
        self.bind_login_owner(LoginProfileKind::Ssh, &owner.id, || {
            store.ssh_route_identity_for(owner)
        })
    }

    pub fn bind_mosh_login_route(self, owner: &MoshProfile) -> Self {
        self.bind_login_owner(LoginProfileKind::Mosh, &owner.id, || {
            SavedSshIdentity::mosh_route(owner)
        })
    }

    pub fn bind_standalone_sftp_login_route(
        self,
        owner: &StandaloneSftpProfile,
        secondary: bool,
    ) -> Self {
        let kind = if secondary {
            LoginProfileKind::SecondarySftp
        } else {
            LoginProfileKind::Sftp
        };
        self.bind_login_owner(kind, &owner.id, || {
            SavedSshIdentity::sftp_route(owner, secondary)
        })
    }

    fn bind_login_owner(
        mut self,
        kind: LoginProfileKind,
        id: &str,
        identity: impl FnOnce() -> Option<SavedSshIdentity>,
    ) -> Self {
        if self.uses_shared_login_credential() {
            let signature = identity();
            for auth in std::iter::once(&mut self.auth).chain(
                self.proxy_chain
                    .iter_mut()
                    .flatten()
                    .map(|hop| &mut hop.auth),
            ) {
                if let Some(binding) = auth.shared_login_credential_mut() {
                    binding.saved_route = Some((kind, id.to_owned(), signature));
                }
            }
        }
        self
    }

    /// Fresh transports may originate from a long-lived node or a dedicated consumer's snapshot.
    pub fn refresh_shared_login_from(
        &mut self,
        store: &ConnectionStore,
    ) -> Result<(), SshTransportError> {
        for auth in std::iter::once(&mut self.auth).chain(
            self.proxy_chain
                .iter_mut()
                .flatten()
                .map(|hop| &mut hop.auth),
        ) {
            if let Some(binding) = auth.shared_login_credential_mut() {
                let credential = binding.checked_credential(store)?;
                binding.revision.clone_from(&credential.revision);
                binding
                    .identity_agent
                    .clone_from(&credential.identity_agent);
            }
        }
        Ok(())
    }

    pub fn refresh_shared_login_revisions(&mut self) -> Result<(), SshTransportError> {
        let Some(binding) = self.auth.shared_login_credential().or_else(|| {
            self.proxy_chain
                .iter()
                .flatten()
                .find_map(|h| h.auth.shared_login_credential())
        }) else {
            return Ok(());
        };
        let store = ConnectionStore::load_read_only(&binding.store_path)
            .map_err(|_| SharedLoginAuth::unavailable())?;
        self.refresh_shared_login_from(&store)
    }

    /// Verify the admitted pool identity on a blocking thread before a live
    /// transport can be reused. New handshakes still resolve credentials afresh.
    pub async fn validate_shared_admission(&self) -> Result<(), SshTransportError> {
        let bindings = std::iter::once(&self.auth)
            .chain(self.proxy_chain.iter().flatten().map(|hop| &hop.auth))
            .filter_map(|a| a.shared_login_credential().cloned())
            .collect::<Vec<_>>();
        if bindings.is_empty() {
            return Ok(());
        }
        tokio::task::spawn_blocking(move || {
            let store = ConnectionStore::load_read_only(&bindings[0].store_path)
                .map_err(|_| SharedLoginAuth::unavailable())?;
            for binding in bindings {
                let current = binding.checked_credential(&store)?;
                if current.revision != binding.revision
                    || current.identity_agent != binding.identity_agent
                {
                    return Err(SharedLoginAuth::unavailable());
                }
            }
            Ok(())
        })
        .await
        .map_err(|_| SharedLoginAuth::unavailable())?
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_login_rotation_reauthenticates_without_reusing_old_identity_or_retargeting() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("connections.json");
        let mut catalog = serde_json::json!({
            "ssh_login_credentials": [{
                "id": "operators", "name": "Operators", "revision": "one", "identity_agent": "$TEAM_AGENT",
                "auth": { "type": "agent" }
            }],
            "connections": [{
                "id": "prod", "name": "Production", "host": "original.example", "username": "alice",
                "created_at": "2026-01-01T00:00:00Z",
                "auth": { "type": "shared", "credential_id": "operators" }
            }]
        });
        let mut sftp =
            StandaloneSftpProfile::new("File pair", "left.example", 22, "alice", SavedAuth::Agent);
        sftp.id = "prod".into();
        sftp.transfer_mode = oxideterm_connections::StandaloneSftpTransferMode::RemoteRemote;
        sftp.secondary_endpoint = Some(oxideterm_connections::StandaloneSftpEndpoint::new(
            "right.example",
            22,
            "alice",
            SavedAuth::Shared {
                credential_id: "operators".into(),
            },
        ));
        catalog["standalone_sftp_profiles"] = serde_json::json!([sftp]);
        let write = |catalog: &serde_json::Value| {
            std::fs::write(&path, serde_json::to_vec(catalog).unwrap()).unwrap()
        };
        write(&catalog);
        let store = ConnectionStore::load_read_only(&path).unwrap();
        let binding = SharedLoginAuth::from_store(&store, "operators").unwrap();
        let mut config = SshConfig {
            auth: AuthMethod::Shared(binding),
            identity_agent: Some("$OLD_INLINE_AGENT".into()),
            ..SshConfig::default()
        }
        .bind_shared_login_route(&store, store.get("prod").unwrap());
        let old = config.auth.shared_login_credential().unwrap().clone();
        let old_key = config.connection_key();
        assert_eq!(old.resolve().unwrap(), AuthMethod::Agent);
        assert_eq!(
            config
                .auth
                .login_agent_endpoint(config.identity_agent.as_deref()),
            Some("$TEAM_AGENT")
        );
        // Removing the shared selector restores auto-detection even with an old inline endpoint.
        catalog["ssh_login_credentials"][0]["revision"] = "auto".into();
        catalog["ssh_login_credentials"][0]
            .as_object_mut()
            .unwrap()
            .remove("identity_agent");
        write(&catalog);
        config.refresh_shared_login_revisions().unwrap();
        assert_eq!(
            config
                .auth
                .login_agent_endpoint(config.identity_agent.as_deref()),
            None
        );

        catalog["ssh_login_credentials"][0]["revision"] = "two".into();
        catalog["ssh_login_credentials"][0]["auth"] =
            serde_json::json!({ "type": "keyboard_interactive" });
        write(&catalog);
        assert!(old.resolve().is_err());
        config.refresh_shared_login_revisions().unwrap();
        assert_ne!(config.connection_key(), old_key);
        assert_eq!(
            config
                .auth
                .shared_login_credential()
                .unwrap()
                .resolve()
                .unwrap(),
            AuthMethod::KeyboardInteractive
        );

        let current = ConnectionStore::load_read_only(&path).unwrap();
        let mut right = SshConfig {
            auth: AuthMethod::Shared(SharedLoginAuth::from_store(&current, "operators").unwrap()),
            ..SshConfig::default()
        }
        .bind_standalone_sftp_login_route(
            current.get_standalone_sftp_profile("prod").unwrap(),
            true,
        );
        catalog["connections"][0]["host"] = "replacement.example".into();
        write(&catalog);
        assert!(config.refresh_shared_login_revisions().is_err());
        // The SSH record with the same ID and the other transfer endpoint do not own this login.
        catalog["standalone_sftp_profiles"][0]["host"] = "left-replaced.example".into();
        write(&catalog);
        right.refresh_shared_login_revisions().unwrap();
        assert_eq!(
            right
                .auth
                .shared_login_credential()
                .unwrap()
                .resolve()
                .unwrap(),
            AuthMethod::KeyboardInteractive
        );
        catalog["standalone_sftp_profiles"][0]["secondary_endpoint"]["host"] =
            "changed.example".into();
        write(&catalog);
        assert!(
            right
                .auth
                .shared_login_credential()
                .unwrap()
                .resolve()
                .is_err()
        );
        assert!(
            config
                .auth
                .shared_login_credential()
                .unwrap()
                .resolve()
                .is_err()
        );
    }
}
