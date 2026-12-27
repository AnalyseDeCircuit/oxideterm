// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use crate::{SavedAuth, SavedProxyHop};
use serde::{Deserialize, Serialize};

/// Files stay ordered. An explicit "none" suppresses implicit files, not an agent.
#[derive(Clone, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SshIdentities {
    pub files: Vec<String>,
    pub certificates: Vec<String>,
    pub identities_only: bool,
    pub agent_only: bool,
    pub manual: bool,
}

impl std::fmt::Debug for SshIdentities {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SshIdentities")
            .field("files", &self.files.len())
            .field("certificates", &self.certificates.len())
            .field("identities_only", &self.identities_only)
            .field("agent_only", &self.agent_only)
            .field("manual", &self.manual)
            .finish()
    }
}

impl SshIdentities {
    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.files
            .iter()
            .map(String::as_str)
            .filter(|s| !s.eq_ignore_ascii_case("none"))
    }
    pub fn certs(&self) -> impl Iterator<Item = &str> {
        self.certificates
            .iter()
            .map(String::as_str)
            .filter(|s| !s.eq_ignore_ascii_case("none"))
    }
    pub fn configured(&self) -> bool {
        self.agent_only
            || self.identities_only
            || !self.files.is_empty()
            || !self.certificates.is_empty()
    }
    pub fn manual_override(&mut self) {
        *self = Self {
            manual: true,
            ..Default::default()
        };
    }
}

/// A hop's identity must never follow a positional index after a route edit.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct HopIdentities {
    pub host: String,
    pub port: u16,
    pub username: String,
    pub identities: SshIdentities,
}
impl HopIdentities {
    pub fn matches(&self, host: &str, port: u16, user: &str) -> bool {
        self.host == host && self.port == port && self.username == user
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct SshImportPolicy {
    #[serde(default)]
    pub use_agent: bool,
    pub alias: String,
    pub target: SshIdentities,
    pub hops: Vec<HopIdentities>,
}

impl crate::SavedConnection {
    /// Pre-policy imports used Key even for public selectors. Do not rewrite a saved
    /// record or infer anything about manually configured private keys.
    pub fn ssh_import_policy(&self) -> Option<std::borrow::Cow<'_, SshImportPolicy>> {
        if let Some(policy) = self.options.ssh_config_auth.as_deref() {
            return Some(std::borrow::Cow::Borrowed(policy));
        }
        if !self.tags.iter().any(|tag| tag == crate::SSH_CONFIG_TAG) {
            return None;
        }
        fn legacy(auth: &SavedAuth) -> Option<SshIdentities> {
            match auth.conventional_fallback() {
                SavedAuth::Key {
                    key_path,
                    passphrase_keychain_id: None,
                    plaintext_passphrase: None,
                    has_passphrase: false,
                } if key_path.to_ascii_lowercase().ends_with(".pub") => Some(SshIdentities {
                    files: vec![key_path.clone()],
                    ..Default::default()
                }),
                _ => None,
            }
        }
        let target = legacy(&self.auth);
        if target.is_none() && !self.proxy_chain.iter().any(|h| legacy(&h.auth).is_some()) {
            return None;
        }
        Some(std::borrow::Cow::Owned(SshImportPolicy {
            alias: self.name.clone(),
            target: target.unwrap_or_default(),
            use_agent: false,
            hops: self
                .proxy_chain
                .iter()
                .map(|h| HopIdentities {
                    host: h.host.clone(),
                    port: h.port,
                    username: h.username.clone(),
                    identities: legacy(&h.auth).unwrap_or_default(),
                })
                .collect(),
        }))
    }
}

impl SshImportPolicy {
    pub fn hop(&self, index: usize, host: &str, port: u16, user: &str) -> Option<&SshIdentities> {
        self.hops
            .get(index)
            .filter(|p| p.matches(host, port, user))
            .map(|p| &p.identities)
    }

    pub(crate) fn edited(
        &mut self,
        old: &crate::SavedConnection,
        auth: &SavedAuth,
        endpoint: Option<&str>,
        hops: &[SavedProxyHop],
    ) {
        if !crate::ssh_config_sync::auth_source_matches(&old.auth, auth) {
            self.target.manual_override();
        } else if old.options.identity_agent.as_deref() != endpoint {
            self.target.manual = true;
        }
        for (i, policy) in self.hops.iter_mut().enumerate() {
            if let Some((before, after)) = old.proxy_chain.get(i).zip(hops.get(i))
                && policy.matches(&after.host, after.port, &after.username)
                && crate::ssh_config_sync::auth_source_matches(&before.auth, &after.auth)
            {
                if before.identity_agent != after.identity_agent {
                    policy.identities.manual = true;
                }
            } else {
                policy.identities.manual_override();
            }
        }
    }
}
