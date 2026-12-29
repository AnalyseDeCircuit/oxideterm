use super::*;
use crate::oxide_file::EncryptedPortableSecret;
use std::collections::BTreeSet;

mod collect;
mod restore;
pub use restore::{
    PreparedProfileCredentials, ProfileCredentialRestoreSummary, is_profile_credential,
};
#[cfg(test)]
mod tests;

pub const PROFILE_CREDENTIAL_KIND: &str = "profile_credential";
pub const CLEARED_PROFILE_CREDENTIAL_KIND: &str = "cleared_profile_credential";

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(tag = "type", content = "id", rename_all = "snake_case")]
pub enum CredentialOwner {
    PluginConnection(String),
    Totp(String),
    SshLogin(String),
    Connection(String),
    StandaloneSftp(String),
    Mosh(String),
    Et(String),
    RemoteDesktop(String),
    Telnet(String),
    Ftp(String),
    GlobalProxy,
}

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CredentialSlot {
    PluginField(String),
    Primary,
    Hop(usize),
    UpstreamProxy,
    SecondaryPrimary,
    SecondaryHop(usize),
    SecondaryProxy,
    Jumphost,
}

/// Portable identity excludes device-local references and all secret values.
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
pub struct CredentialTarget {
    pub owner: CredentialOwner,
    pub slot: CredentialSlot,
    pub identity: String,
}

#[derive(Clone, Debug, Default)]
pub struct CredentialSyncSelection {
    pub plugin_connection_ids: BTreeSet<String>,
    pub ssh_login_ids: BTreeSet<String>,
    pub totp_ids: BTreeSet<String>,
    pub connection_ids: BTreeSet<String>,
    pub sftp_ids: BTreeSet<String>,
    pub mosh_ids: BTreeSet<String>,
    pub et_ids: BTreeSet<String>,
    pub remote_desktop_ids: BTreeSet<String>,
    pub telnet_ids: BTreeSet<String>,
    pub ftp_ids: BTreeSet<String>,
    pub global_proxy: bool,
}

impl CredentialSyncSelection {
    pub fn contains(&self, owner: &CredentialOwner) -> bool {
        match owner {
            CredentialOwner::PluginConnection(id) => self.plugin_connection_ids.contains(id),
            CredentialOwner::Totp(id) => self.totp_ids.contains(id),
            CredentialOwner::SshLogin(id) => self.ssh_login_ids.contains(id),
            CredentialOwner::Connection(id) => self.connection_ids.contains(id),
            CredentialOwner::StandaloneSftp(id) => self.sftp_ids.contains(id),
            CredentialOwner::Mosh(id) => self.mosh_ids.contains(id),
            CredentialOwner::Et(id) => self.et_ids.contains(id),
            CredentialOwner::RemoteDesktop(id) => self.remote_desktop_ids.contains(id),
            CredentialOwner::Telnet(id) => self.telnet_ids.contains(id),
            CredentialOwner::Ftp(id) => self.ftp_ids.contains(id),
            CredentialOwner::GlobalProxy => self.global_proxy,
        }
    }
}

struct CredentialBinding<'a> {
    target: CredentialTarget,
    reference: Option<&'a str>,
    plaintext: Option<&'a SecretString>,
}

impl ConnectionStore {
    pub(super) fn credential_reference_ids(&self) -> std::collections::HashSet<String> {
        self.credential_bindings(None)
            .into_iter()
            .filter_map(|binding| binding.reference.map(str::to_owned))
            .collect()
    }

    fn credential_selected(
        &self,
        selection: &CredentialSyncSelection,
        owner: &CredentialOwner,
    ) -> bool {
        match owner {
            CredentialOwner::SshLogin(id) => {
                selection.ssh_login_ids.contains(id)
                    || self.data.mosh_profiles.iter().any(|p| {
                        selection.mosh_ids.contains(&p.id)
                            && p.ssh_auths()
                                .any(|a| a.shared_credential_id() == Some(id.as_str()))
                    })
                    || self.data.standalone_sftp_profiles.iter().any(|p| {
                        selection.sftp_ids.contains(&p.id)
                            && p.ssh_auths()
                                .any(|a| a.shared_credential_id() == Some(id.as_str()))
                    })
                    || self.data.connections.iter().any(|p| {
                        selection.connection_ids.contains(&p.id)
                            && (p.auth.shared_credential_id() == Some(id.as_str())
                                || p.proxy_chain
                                    .iter()
                                    .any(|h| h.auth.shared_credential_id() == Some(id.as_str())))
                    })
            }
            CredentialOwner::Totp(id) => {
                selection.totp_ids.contains(id) || self.totp_selected(id, selection)
            }
            _ => selection.contains(owner),
        }
    }

    pub fn profile_credential_count(
        &self,
        selection: &CredentialSyncSelection,
        global_proxy: Option<&SavedUpstreamProxyConfig>,
    ) -> usize {
        self.credential_bindings(global_proxy)
            .iter()
            .filter(|binding| {
                if matches!(
                    binding.target.owner,
                    CredentialOwner::Connection(_) | CredentialOwner::SshLogin(_)
                ) && binding.target.slot != CredentialSlot::UpstreamProxy
                {
                    return false;
                }
                self.credential_selected(selection, &binding.target.owner)
                    && (binding.reference.is_some()
                        || binding.plaintext.is_some()
                        || self.data.cleared_credentials.contains(&binding.target)
                        || (binding.target.owner == CredentialOwner::GlobalProxy
                            && self.data.global_proxy_credential_cleared))
            })
            .count()
    }

    /// Metadata-only revision: never publish a password digest that could be guessed offline.
    pub fn profile_credentials_revision(&self) -> Result<String> {
        sha256_hex(&(
            self.data
                .plugin_profiles
                .iter()
                .map(|p| (&p.id, p.updated_at))
                .collect::<Vec<_>>(),
            &self.data.plugin_tombstones,
            self.data
                .connections
                .iter()
                .map(|p| (&p.id, p.updated_at))
                .collect::<Vec<_>>(),
            self.data
                .standalone_sftp_profiles
                .iter()
                .map(|p| (&p.id, p.updated_at))
                .collect::<Vec<_>>(),
            self.data
                .mosh_profiles
                .iter()
                .map(|p| (&p.id, p.updated_at))
                .collect::<Vec<_>>(),
            self.data
                .et_profiles
                .iter()
                .map(|p| (&p.id, p.updated_at))
                .collect::<Vec<_>>(),
            self.data
                .remote_desktop_profiles
                .iter()
                .map(|p| (&p.id, p.updated_at))
                .collect::<Vec<_>>(),
            &self.data.cleared_credentials,
            self.data
                .telnet_profiles
                .iter()
                .map(|p| (&p.id, p.updated_at))
                .collect::<Vec<_>>(),
            &self.data.global_proxy_credential_revision,
            self.data
                .ftp_profiles
                .iter()
                .map(|p| (&p.id, p.updated_at))
                .collect::<Vec<_>>(),
            &self.data.ftp_tombstones,
            (
                &self.data.totp_credentials,
                self.data
                    .ssh_login_credentials
                    .iter()
                    .map(|p| (&p.id, &p.revision))
                    .collect::<Vec<_>>(),
            ),
        ))
    }

    pub(super) fn stored_credential_targets(
        &self,
        owner: &CredentialOwner,
    ) -> Vec<CredentialTarget> {
        self.credential_bindings(None)
            .into_iter()
            .filter(|binding| {
                &binding.target.owner == owner
                    && (binding.reference.is_some() || binding.plaintext.is_some())
            })
            .map(|binding| binding.target)
            .collect()
    }

    pub(super) fn record_cleared_credentials(&mut self, previous: Vec<CredentialTarget>) {
        let current = self
            .credential_bindings(None)
            .into_iter()
            .map(|binding| {
                (
                    binding.target,
                    binding.reference.is_some() || binding.plaintext.is_some(),
                )
            })
            .collect::<std::collections::BTreeMap<_, _>>();
        self.data.cleared_credentials.retain(|target| {
            matches!(target.owner, CredentialOwner::GlobalProxy)
                || current.get(target) == Some(&false)
        });
        for target in previous {
            // A change to Agent removes the binding itself, not just its secret.
            // A replacement in the same credential slot still has a live binding.
            if current.get(&target) != Some(&true)
                && let Some(stage) = self.staged_edits.as_mut()
            {
                stage.removed_credential = true;
            }
            if current.get(&target) == Some(&false)
                && !self.data.cleared_credentials.contains(&target)
            {
                self.data.cleared_credentials.push(target);
            }
        }
    }
}
