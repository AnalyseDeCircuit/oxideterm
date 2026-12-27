use anyhow::{Result, ensure};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use super::{ConnectionStore, ConnectionStoreData, SavedConnection};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SavedSshIdentity([u8; 32]);

impl SavedSshIdentity {
    fn from_fields(fields: &impl serde::Serialize) -> Option<Self> {
        let mut digest = Sha256::new();
        serde_json::to_writer(&mut digest, fields).ok()?;
        Some(Self(digest.finalize().into()))
    }

    pub(super) fn at_edit_time(self, stamp: chrono::DateTime<chrono::Utc>) -> Option<Self> {
        Self::from_fields(&(self.0, stamp))
    }

    pub fn mosh_route(p: &super::MoshProfile) -> Option<Self> {
        Self::from_fields(&(
            &p.id,
            p.created_at,
            &p.host,
            p.ssh_port,
            &p.username,
            &p.auth,
            &p.proxy_chain,
            &p.identity_agent,
        ))
    }

    pub fn sftp_route(p: &super::StandaloneSftpProfile, secondary: bool) -> Option<Self> {
        if secondary {
            let e = p.secondary_endpoint.as_ref()?;
            Self::from_fields(&(
                &p.id,
                p.created_at,
                p.transfer_mode,
                secondary,
                &e.host,
                e.port,
                &e.username,
                &e.auth,
                &e.proxy_chain,
                &e.upstream_proxy,
                (&e.proxy_command, e.proxy_command.as_ref().map(|_| &p.name)),
                &e.identity_agent,
            ))
        } else {
            Self::from_fields(&(
                &p.id,
                p.created_at,
                secondary,
                &p.host,
                p.port,
                &p.username,
                &p.auth,
                &p.proxy_chain,
                &p.upstream_proxy,
                (&p.proxy_command, p.proxy_command.as_ref().map(|_| &p.name)),
                &p.identity_agent,
            ))
        }
    }
}

impl ConnectionStoreData {
    // A credential replacement can change identity without changing its keychain reference.
    pub(super) fn rotate_ssh_identity(&mut self, id: &str) {
        self.ssh_identity_generations
            .insert(id.to_owned(), Uuid::new_v4());
    }
}

impl ConnectionStore {
    /// A usage touch is not a change in transport or credential policy.
    pub fn ftp_open_identity(
        &self,
        id: &str,
        global_proxy: impl serde::Serialize,
    ) -> Option<SavedSshIdentity> {
        let p = self.get_ftp_profile(id)?;
        SavedSshIdentity::from_fields(&(
            &p.id,
            p.created_at,
            &p.host,
            p.port,
            &p.username,
            p.security,
            p.passive_mode,
            p.connect_timeout_seconds,
            &p.upstream_proxy,
            &p.password_keychain_id,
            &self.data.global_proxy_credential_revision,
            global_proxy,
        ))
    }

    pub fn terminal_open_identity(
        &self,
        connection: &SavedConnection,
        global_policy: impl serde::Serialize,
    ) -> Option<SavedSshIdentity> {
        let route = self.ssh_identity(connection, true)?;
        let options = &connection.options;
        SavedSshIdentity::from_fields(&(
            route.0,
            options.effective_ssh_algorithms(),
            options.legacy_ssh_compatibility,
            options.ssh_channel_strategy,
            options.agent_forwarding,
            &options.agent_forwarding_socket,
            &options.x11_forwarding,
            &options.pre_connect_command,
            &self.data.global_proxy_credential_revision,
            global_policy,
        ))
    }

    pub fn saved_ssh_identity(&self, id: &str) -> Option<SavedSshIdentity> {
        self.ssh_identity(self.get(id)?, true)
    }

    /// Bound transports may follow a credential rotation only while the original saved route exists.
    pub fn saved_ssh_route_identity(&self, id: &str) -> Option<SavedSshIdentity> {
        self.ssh_identity(self.get(id)?, false)
    }

    pub fn ssh_route_identity_for(&self, connection: &SavedConnection) -> Option<SavedSshIdentity> {
        self.ssh_identity(connection, false)
    }

    fn ssh_identity(
        &self,
        connection: &SavedConnection,
        include_shared_revisions: bool,
    ) -> Option<SavedSshIdentity> {
        let mut digest = Sha256::new();
        // An embedded route takes precedence over a referenced jump host.
        let jump = connection
            .options
            .jump_host
            .as_deref()
            .filter(|_| connection.proxy_chain.is_empty())
            .and_then(|id| self.get(id));
        for record in std::iter::once(connection).chain(jump) {
            serde_json::to_writer(
                &mut digest,
                &(
                    &record.id,
                    record.created_at,
                    &record.host,
                    record.port,
                    &record.username,
                    &record.auth,
                    &record.options.identity_agent,
                    &record.options.totp_credential_id,
                    &record.proxy_chain,
                    (
                        &record.proxy_command,
                        record.proxy_command.as_ref().map(|_| &record.name),
                    ),
                    &record.upstream_proxy,
                    &record.options.jump_host,
                    self.data.ssh_identity_generations.get(&record.id),
                ),
            )
            .ok()?;
            if let Some(policy) = &record.options.ssh_config_auth {
                serde_json::to_writer(&mut digest, policy).ok()?;
            }
            if include_shared_revisions {
                for credential_id in std::iter::once(&record.auth)
                    .chain(record.proxy_chain.iter().map(|hop| &hop.auth))
                    .filter_map(|auth| auth.shared_credential_id())
                {
                    serde_json::to_writer(
                        &mut digest,
                        &self
                            .ssh_login_credential(credential_id)
                            .map(|c| &c.revision),
                    )
                    .ok()?;
                }
            }
        }
        Some(SavedSshIdentity(digest.finalize().into()))
    }

    pub fn upsert_confirmed_profile_edit(
        &mut self,
        request: super::SaveConnectionRequest<impl super::SftpOnConnectUpdate>,
        expected: Option<SavedSshIdentity>,
    ) -> Result<super::ConnectionInfo> {
        self.upsert_profile_with_login_actions(request, expected, None)
    }

    pub fn upsert_profile_with_login_actions(
        &mut self,
        request: super::SaveConnectionRequest<impl super::SftpOnConnectUpdate>,
        expected: Option<SavedSshIdentity>,
        login_edit: Option<super::LoginActions>,
    ) -> Result<super::ConnectionInfo> {
        let gate = self.revision.gate.clone();
        let generation = gate.lock();
        self.refresh_for_write(generation.get())?;
        if let Some(expected) = expected {
            ensure!(
                request
                    .id
                    .as_deref()
                    .and_then(|id| self.saved_ssh_identity(id))
                    == Some(expected),
                "Connection identity changed during editing"
            );
        }
        self.upsert_ssh(request, Default::default(), login_edit)
            .map(|(saved, _)| saved)
    }

    pub fn with_confirmed_ssh_identity<T>(
        &mut self,
        id: &str,
        identity: SavedSshIdentity,
        write: impl FnOnce(&mut Self) -> Result<T>,
    ) -> Result<T> {
        let gate = self.revision.gate.clone();
        let generation = gate.lock();
        self.refresh_for_write(generation.get())?;
        ensure!(
            self.saved_ssh_identity(id) == Some(identity),
            "Connection identity changed before credential confirmation"
        );
        write(self)
    }
}
