use super::*;
use anyhow::ensure;

#[derive(Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct SshLoginCredential {
    pub id: String,
    pub name: String,
    pub revision: String,
    /// Travels with the revision even on devices that only receive its metadata.
    #[serde(default, skip_serializing_if = "is_false")]
    pub expects_secret: bool,
    pub auth: SavedAuth,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identity_agent: Option<String>,
}

impl std::fmt::Debug for SshLoginCredential {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SshLoginCredential")
            .field("id", &self.id)
            .field("auth_type", &self.auth.auth_type())
            .field("identity_agent_configured", &self.identity_agent.is_some())
            .finish_non_exhaustive()
    }
}

impl SshLoginCredential {
    pub(crate) fn expects_protected_material(&self) -> bool {
        self.expects_secret
            || self.auth.has_secret_draft()
            || !collect_keychain_ids_for_auth(&self.auth).is_empty()
    }

    pub fn validate(&self) -> Result<()> {
        ensure!(
            !self.id.trim().is_empty()
                && !self.revision.trim().is_empty()
                && !self.name.trim().is_empty(),
            "Invalid SSH login credential"
        );
        ensure!(
            self.identity_agent.is_none() || matches!(self.auth, SavedAuth::Agent),
            "An SSH agent endpoint requires agent authentication"
        );
        match &self.auth {
            SavedAuth::Shared { .. } | SavedAuth::KerberosPreferred { .. } => {
                bail!("SSH login credentials cannot own target policies or other login credentials")
            }
            SavedAuth::Key { key_path, .. } => {
                ensure!(!key_path.trim().is_empty(), "Missing SSH private key path")
            }
            SavedAuth::Certificate {
                key_path,
                cert_path,
                ..
            } => ensure!(
                !key_path.trim().is_empty() && !cert_path.trim().is_empty(),
                "Missing SSH certificate or key path"
            ),
            SavedAuth::ManagedKey { key_id, .. } => {
                ensure!(!key_id.trim().is_empty(), "Missing managed SSH key")
            }
            _ => {}
        }
        Ok(())
    }
}

impl ConnectionStore {
    pub fn ssh_login_credentials(&self) -> &[SshLoginCredential] {
        &self.data.ssh_login_credentials
    }

    pub fn ssh_login_credential(&self, id: &str) -> Option<&SshLoginCredential> {
        self.ssh_login_credentials().iter().find(|c| c.id == id)
    }

    pub fn ssh_login_credential_usage(&self, id: &str) -> Vec<SshLoginEndpoint<'_>> {
        self.ssh_login_endpoints()
            .filter(|e| e.auth.shared_credential_id() == Some(id))
            .collect()
    }

    pub fn save_ssh_login_credential(
        &mut self,
        original: Option<&SshLoginCredential>,
        name: &str,
        mut auth: SavedAuth,
        identity_agent: Option<String>,
    ) -> Result<SshLoginCredential> {
        let gate = self.revision.gate.clone();
        let generation = gate.lock();
        self.refresh_for_write(generation.get())?;
        let id = original.map(|c| c.id.as_str());
        let previous = id
            .map(|id| {
                self.ssh_login_credential(id)
                    .cloned()
                    .context("SSH login credential unavailable")
            })
            .transpose()?;
        ensure!(
            previous.as_ref() == original,
            "SSH login credential changed during editing"
        );
        let name = name.trim();
        let mut credential = SshLoginCredential {
            id: id
                .map(str::to_owned)
                .unwrap_or_else(|| Uuid::new_v4().to_string()),
            name: name.into(),
            revision: Uuid::new_v4().to_string(),
            auth,
            expects_secret: false,
            identity_agent: normalize_optional_text(identity_agent),
        };
        credential.validate()?;
        if let Some(key_id) = credential.auth.managed_key_id() {
            ensure!(
                self.data.managed_ssh_keys.iter().any(|k| k.id == key_id),
                "Managed SSH key unavailable"
            );
        }
        let prior_refs = previous
            .as_ref()
            .map(|c| collect_keychain_ids_for_auth(&c.auth))
            .unwrap_or_default();
        ensure!(
            collect_keychain_ids_for_auth(&credential.auth)
                .iter()
                .all(|r| prior_refs.contains(r)),
            "SSH login credential cannot adopt another owner's secret"
        );
        auth = credential.auth;
        let replacement = auth.has_secret_draft();
        if replacement {
            // Stage a fresh protected item so a failed catalog write cannot alter a live password.
            match &mut auth {
                SavedAuth::Password { keychain_id, .. } => *keychain_id = None,
                SavedAuth::Key {
                    passphrase_keychain_id,
                    ..
                }
                | SavedAuth::Certificate {
                    passphrase_keychain_id,
                    ..
                }
                | SavedAuth::ManagedKey {
                    passphrase_keychain_id,
                    ..
                } => *passphrase_keychain_id = None,
                _ => {}
            }
        }
        credential.auth = self.materialize_auth(auth, None)?;
        let new_refs = collect_keychain_ids_for_auth(&credential.auth);
        credential.expects_secret = !new_refs.is_empty();
        if let Some(old) = &previous
            && !replacement
            && old.auth == credential.auth
            && old.identity_agent == credential.identity_agent
        {
            credential.revision.clone_from(&old.revision);
            credential.expects_secret |= old.expects_secret;
        }
        let index = self
            .data
            .ssh_login_credentials
            .iter()
            .position(|c| c.id == credential.id)
            .unwrap_or(self.data.ssh_login_credentials.len());
        if previous.is_some() {
            self.data.ssh_login_credentials[index] = credential.clone();
        } else {
            self.data.ssh_login_credentials.push(credential.clone());
        }
        let cleanup_len = self.data.pending_keychain_cleanup.len();
        self.data
            .pending_keychain_cleanup
            .extend(prior_refs.iter().filter(|r| !new_refs.contains(r)).cloned());
        if let Err(error) = self.save() {
            self.data.pending_keychain_cleanup.truncate(cleanup_len);
            if let Some(previous) = previous {
                self.data.ssh_login_credentials[index] = previous;
            } else {
                self.data.ssh_login_credentials.remove(index);
            }
            for r in new_refs.iter().filter(|r| !prior_refs.contains(r)) {
                self.keychain.delete(r)?;
            }
            return Err(error);
        }
        if self.data.pending_keychain_cleanup.len() > cleanup_len {
            // The committed catalog already records the cleanup intent for restart.
            self.cleanup_queued_keychain_entries();
        }
        Ok(credential)
    }

    pub fn delete_ssh_login_credential(&mut self, id: &str, expected_revision: &str) -> Result<()> {
        let gate = self.revision.gate.clone();
        let generation = gate.lock();
        self.refresh_for_write(generation.get())?;
        ensure!(
            self.ssh_login_credential_usage(id).is_empty(),
            "SSH login credential in use"
        );
        let index = self
            .data
            .ssh_login_credentials
            .iter()
            .position(|c| c.id == id && c.revision == expected_revision)
            .context("SSH login credential changed")?;
        let removed = self.data.ssh_login_credentials.remove(index);
        let cleanup_len = self.data.pending_keychain_cleanup.len();
        self.data
            .pending_keychain_cleanup
            .extend(collect_keychain_ids_for_auth(&removed.auth));
        if let Err(error) = self.save() {
            self.data.pending_keychain_cleanup.truncate(cleanup_len);
            self.data.ssh_login_credentials.insert(index, removed);
            return Err(error);
        }
        self.cleanup_queued_keychain_entries();
        Ok(())
    }

    pub fn promote_ssh_login_credential(
        &mut self,
        kind: LoginProfileKind,
        connection_id: &str,
        slot: ConnectionCredentialSlot,
        expected_identity: SavedSshIdentity,
        name: &str,
    ) -> Result<SshLoginCredential> {
        let gate = self.revision.gate.clone();
        let generation = gate.lock();
        self.refresh_for_write(generation.get())?;
        ensure!(
            self.login_promotion_identity(kind, connection_id) == Some(expected_identity),
            "SSH endpoint changed during editing"
        );
        let endpoint = self
            .ssh_login_endpoints()
            .find(|e| e.kind == kind && e.id == connection_id && e.slot == slot)
            .context("SSH endpoint unavailable")?;
        let credential = SshLoginCredential {
            id: Uuid::new_v4().to_string(),
            name: name.trim().to_owned(),
            revision: Uuid::new_v4().to_string(),
            auth: endpoint.auth.conventional_fallback().clone(),
            expects_secret: !collect_keychain_ids_for_auth(endpoint.auth).is_empty(),
            identity_agent: endpoint
                .identity_agent
                .filter(|_| matches!(endpoint.auth.conventional_fallback(), SavedAuth::Agent))
                .map(str::to_owned),
        };
        credential.validate()?;
        // Transfer the reference in one catalog commit without reading the protected material.
        let binding = SavedAuth::Shared {
            credential_id: credential.id.clone(),
        };
        let replacement = if let Some((service, delegate)) = endpoint.auth.gssapi_options() {
            SavedAuth::with_kerberos_preferred(binding, service.map(str::to_owned), delegate)
        } else {
            binding
        };
        let (original, stamp) =
            self.replace_login_auth(kind, connection_id, slot, replacement, Some(Utc::now()))?;
        self.data.ssh_login_credentials.push(credential.clone());
        if let Err(error) = self.save() {
            self.data.ssh_login_credentials.pop();
            self.replace_login_auth(kind, connection_id, slot, original, stamp)?;
            return Err(error);
        }
        Ok(credential)
    }
}
