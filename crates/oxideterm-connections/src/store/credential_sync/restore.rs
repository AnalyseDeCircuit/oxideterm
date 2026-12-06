use super::*;

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct ProfileCredentialRestoreSummary {
    pub restored: usize,
    pub cleared: usize,
    pub skipped: usize,
}

/// New slots are staged separately; old slots remain usable until metadata commits.
#[derive(Debug, Serialize, Deserialize)]
#[must_use]
pub struct PreparedProfileCredentials {
    created: Vec<String>,
    stale: Vec<String>,
    pub summary: ProfileCredentialRestoreSummary,
}

impl PreparedProfileCredentials {
    pub fn pending_cleanup_count(&self) -> usize {
        self.stale.len()
    }
}

pub fn is_profile_credential(secret: &EncryptedPortableSecret) -> bool {
    matches!(
        secret.kind.as_str(),
        PROFILE_CREDENTIAL_KIND | CLEARED_PROFILE_CREDENTIAL_KIND
    )
}

fn set_auth_reference(auth: &mut SavedAuth, reference: Option<String>) -> Result<()> {
    if auth.uses_empty_password() {
        return Ok(());
    }
    match auth {
        SavedAuth::Password {
            keychain_id,
            plaintext_password,
            ..
        } => {
            *keychain_id = reference;
            *plaintext_password = None;
        }
        SavedAuth::Key {
            passphrase_keychain_id,
            plaintext_passphrase,
            has_passphrase,
            ..
        }
        | SavedAuth::Certificate {
            passphrase_keychain_id,
            plaintext_passphrase,
            has_passphrase,
            ..
        } => {
            *has_passphrase = reference.is_some();
            *passphrase_keychain_id = reference;
            *plaintext_passphrase = None;
        }
        SavedAuth::ManagedKey {
            passphrase_keychain_id,
            plaintext_passphrase,
            ..
        } => {
            *passphrase_keychain_id = reference;
            *plaintext_passphrase = None;
        }
        SavedAuth::KerberosPreferred { fallback, .. } => {
            return set_auth_reference(fallback, reference);
        }
        _ => bail!("Credential does not match the selected authentication method"),
    }
    Ok(())
}

fn set_proxy_reference(
    proxy: &mut SavedUpstreamProxyConfig,
    reference: Option<String>,
) -> Result<()> {
    let SavedUpstreamProxyAuth::Password {
        keychain_id,
        plaintext_password,
        ..
    } = &mut proxy.auth
    else {
        bail!("Proxy does not use password authentication");
    };
    *keychain_id = reference;
    *plaintext_password = None;
    Ok(())
}

fn set_policy_reference(
    policy: &mut SavedUpstreamProxyPolicy,
    reference: Option<String>,
) -> Result<()> {
    let SavedUpstreamProxyPolicy::Custom { proxy } = policy else {
        bail!("Proxy credential target is unavailable");
    };
    set_proxy_reference(proxy, reference)
}

fn update_reference(
    data: &mut ConnectionStoreData,
    target: &CredentialTarget,
    reference: Option<String>,
    global: &mut Option<SavedUpstreamProxyConfig>,
) -> Result<()> {
    match &target.owner {
        CredentialOwner::PluginConnection(id) => {
            let profile = data
                .plugin_profiles
                .iter_mut()
                .find(|p| &p.id == id)
                .context("Plugin connection is unavailable")?;
            let CredentialSlot::PluginField(field) = &target.slot else {
                bail!("Invalid plugin credential slot");
            };
            let slot = profile
                .credential_refs
                .get_mut(field)
                .context("Plugin credential field is unavailable")?;
            *slot = reference;
        }
        CredentialOwner::SshLogin(id) => {
            anyhow::ensure!(
                target.slot == CredentialSlot::Primary,
                "Invalid SSH login credential slot"
            );
            let item = data
                .ssh_login_credentials
                .iter_mut()
                .find(|p| &p.id == id && p.revision == target.identity)
                .context("SSH login credential revision is unavailable")?;
            set_auth_reference(&mut item.auth, reference)?;
        }
        CredentialOwner::Totp(id) => {
            let credential = data
                .totp_credentials
                .iter_mut()
                .find(|p| &p.id == id)
                .context("TOTP credential is unavailable")?;
            credential.secret_reference = reference.unwrap_or_default();
        }
        CredentialOwner::Connection(id) => {
            let p = data
                .connections
                .iter_mut()
                .find(|p| &p.id == id)
                .context("Connection is unavailable")?;
            match target.slot {
                CredentialSlot::Primary => set_auth_reference(&mut p.auth, reference)?,
                CredentialSlot::Hop(i) => set_auth_reference(
                    &mut p
                        .proxy_chain
                        .get_mut(i)
                        .context("SSH hop is unavailable")?
                        .auth,
                    reference,
                )?,
                CredentialSlot::UpstreamProxy => {
                    set_policy_reference(&mut p.upstream_proxy, reference)?
                }
                _ => bail!("Invalid SSH credential slot"),
            }
        }
        CredentialOwner::Mosh(id) => {
            let p = data
                .mosh_profiles
                .iter_mut()
                .find(|p| &p.id == id)
                .context("Mosh profile is unavailable")?;
            let auth = match target.slot {
                CredentialSlot::Primary => &mut p.auth,
                CredentialSlot::Hop(i) => {
                    &mut p
                        .proxy_chain
                        .get_mut(i)
                        .context("Mosh hop is unavailable")?
                        .auth
                }
                _ => bail!("Invalid Mosh credential slot"),
            };
            set_auth_reference(auth, reference)?;
        }
        CredentialOwner::Et(id) => {
            let p = data
                .et_profiles
                .iter_mut()
                .find(|p| &p.id == id)
                .context("ET profile is unavailable")?;
            set_auth_reference(p.et_credential_auth_mut(&target.slot)?, reference)?;
        }
        CredentialOwner::StandaloneSftp(id) => {
            let p = data
                .standalone_sftp_profiles
                .iter_mut()
                .find(|p| &p.id == id)
                .context("SFTP profile is unavailable")?;
            match target.slot {
                CredentialSlot::Primary => set_auth_reference(&mut p.auth, reference)?,
                CredentialSlot::Hop(i) => set_auth_reference(
                    &mut p
                        .proxy_chain
                        .get_mut(i)
                        .context("SFTP hop is unavailable")?
                        .auth,
                    reference,
                )?,
                CredentialSlot::UpstreamProxy => {
                    set_policy_reference(&mut p.upstream_proxy, reference)?
                }
                ref slot => {
                    let endpoint = p
                        .secondary_endpoint
                        .as_mut()
                        .context("Secondary SFTP endpoint is unavailable")?;
                    match slot {
                        CredentialSlot::SecondaryPrimary => {
                            set_auth_reference(&mut endpoint.auth, reference)?
                        }
                        CredentialSlot::SecondaryHop(i) => set_auth_reference(
                            &mut endpoint
                                .proxy_chain
                                .get_mut(*i)
                                .context("Secondary SFTP hop is unavailable")?
                                .auth,
                            reference,
                        )?,
                        CredentialSlot::SecondaryProxy => {
                            set_policy_reference(&mut endpoint.upstream_proxy, reference)?
                        }
                        _ => bail!("Invalid SFTP credential slot"),
                    }
                }
            }
        }
        CredentialOwner::RemoteDesktop(id) => {
            let profile = data
                .remote_desktop_profiles
                .iter_mut()
                .find(|p| &p.id == id)
                .context("Remote desktop profile is unavailable")?;
            match target.slot {
                CredentialSlot::Primary => profile.credential_ref = reference,
                CredentialSlot::UpstreamProxy => {
                    set_policy_reference(&mut profile.upstream_proxy, reference)?
                }
                _ => bail!("Invalid remote desktop credential slot"),
            }
        }
        CredentialOwner::Telnet(id) => {
            let profile = data
                .telnet_profiles
                .iter_mut()
                .find(|p| &p.id == id)
                .context("Telnet profile is unavailable")?;
            match target.slot {
                CredentialSlot::UpstreamProxy => {
                    set_policy_reference(&mut profile.upstream_proxy, reference)?
                }
                _ => bail!("Invalid Telnet credential slot"),
            }
        }
        CredentialOwner::Ftp(id) => {
            let profile = data
                .ftp_profiles
                .iter_mut()
                .find(|p| &p.id == id)
                .context("FTP profile is unavailable")?;
            match target.slot {
                CredentialSlot::Primary => profile.password_keychain_id = reference,
                CredentialSlot::UpstreamProxy => {
                    set_policy_reference(&mut profile.upstream_proxy, reference)?
                }
                _ => bail!("Invalid FTP credential slot"),
            }
        }
        CredentialOwner::GlobalProxy => {
            data.synced_global_proxy_reference = reference.clone();
            data.global_proxy_credential_cleared = reference.is_none();
            set_proxy_reference(
                global.as_mut().context("Global proxy is unavailable")?,
                reference,
            )?;
        }
    }
    Ok(())
}

impl ConnectionStore {
    pub fn prepare_profile_credentials(
        &mut self,
        secrets: &[EncryptedPortableSecret],
        selection: &CredentialSyncSelection,
        global_proxy: &mut Option<SavedUpstreamProxyConfig>,
    ) -> Result<PreparedProfileCredentials> {
        self.prepare_profile_credentials_with_journal(secrets, selection, global_proxy, |_| Ok(()))
    }

    /// Record each new slot durably before touching the protected store so a
    /// later process can remove creations interrupted by a crash.
    pub fn prepare_profile_credentials_with_journal(
        &mut self,
        secrets: &[EncryptedPortableSecret],
        selection: &CredentialSyncSelection,
        global_proxy: &mut Option<SavedUpstreamProxyConfig>,
        mut record_creation: impl FnMut(&str) -> Result<()>,
    ) -> Result<PreparedProfileCredentials> {
        let available = self
            .credential_bindings(global_proxy.as_ref())
            .into_iter()
            .map(|binding| (binding.target, binding.reference.map(str::to_string)))
            .collect::<std::collections::BTreeMap<_, _>>();
        let mut seen = BTreeSet::new();
        let mut selected = Vec::new();
        let mut prepared = PreparedProfileCredentials {
            created: Vec::new(),
            stale: Vec::new(),
            summary: ProfileCredentialRestoreSummary::default(),
        };
        for secret in secrets
            .iter()
            .filter(|secret| is_profile_credential(secret))
        {
            let target: CredentialTarget = serde_json::from_str(&secret.id)
                .map_err(|_| anyhow::anyhow!("Invalid portable credential target"))?;
            if !seen.insert(target.clone()) {
                bail!("Duplicate portable credential target");
            }
            if !self.credential_selected(selection, &target.owner)
                || !available.contains_key(&target)
            {
                prepared.summary.skipped += 1;
                continue;
            }
            // Configuration takes precedence over an older password in a separate secret bundle.
            if secret.kind != CLEARED_PROFILE_CREDENTIAL_KIND
                && target.slot == CredentialSlot::Primary
                && let CredentialOwner::RemoteDesktop(id) = &target.owner
                && self
                    .get_remote_desktop_profile(id)
                    .is_some_and(|profile| profile.empty_password)
            {
                prepared.summary.skipped += 1;
                continue;
            }
            if secret.kind == CLEARED_PROFILE_CREDENTIAL_KIND && !secret.secret.is_empty() {
                bail!("Credential deletion must not contain a value");
            }
            if let CredentialOwner::Totp(_) = &target.owner {
                if target.slot != CredentialSlot::Primary {
                    bail!("Invalid TOTP credential slot");
                }
            }
            selected.push((target, secret));
        }
        let mut next_data = self.data.clone();
        let mut next_global = global_proxy.clone();
        let result = (|| -> Result<()> {
            for (target, secret) in selected {
                let clear = secret.kind == CLEARED_PROFILE_CREDENTIAL_KIND;
                let reference = if clear {
                    None
                } else {
                    // Never overwrite a slot referenced by the pre-import store.
                    let prefix = if target.owner == CredentialOwner::GlobalProxy {
                        "oxide_global_proxy"
                    } else {
                        "oxide_sync_credential"
                    };
                    let reference = format!("{prefix}_{}", Uuid::new_v4());
                    let value = if let CredentialOwner::Totp(id) = &target.owner {
                        let credential = self
                            .data
                            .totp_credentials
                            .iter()
                            .find(|p| &p.id == id)
                            .context("TOTP credential is unavailable")?;
                        let generator = crate::totp::TotpGenerator::parse(
                            &secret.secret,
                            credential.parameters,
                        )?;
                        if generator.parameters() != credential.parameters {
                            bail!("TOTP secret parameters do not match its metadata");
                        }
                        SecretString::from(generator.encoded_secret())
                    } else {
                        SecretString::from(secret.secret.as_str())
                    };
                    record_creation(&reference)?;
                    self.keychain.store(&reference, &value)?;
                    prepared.created.push(reference.clone());
                    Some(reference)
                };
                if let Some(old) = available
                    .get(&target)
                    .and_then(|reference| reference.clone())
                {
                    prepared.stale.push(old);
                }
                update_reference(&mut next_data, &target, reference, &mut next_global)?;
                if let CredentialOwner::Connection(id) = &target.owner {
                    next_data.rotate_ssh_identity(id);
                }
                next_data
                    .cleared_credentials
                    .retain(|entry| entry != &target);
                if clear {
                    next_data.cleared_credentials.push(target);
                    prepared.summary.cleared += 1;
                } else {
                    prepared.summary.restored += 1;
                }
            }
            Ok(())
        })();
        if let Err(error) = result {
            self.rollback_profile_credentials(prepared)?;
            return Err(error);
        }
        self.data = next_data;
        *global_proxy = next_global;
        Ok(prepared)
    }

    pub fn rollback_profile_credentials(&self, prepared: PreparedProfileCredentials) -> Result<()> {
        self.remove_staged_profile_credential_slots(&prepared.created)
    }

    pub fn remove_staged_profile_credential_slots(&self, references: &[String]) -> Result<()> {
        let mut failed = false;
        for reference in references {
            if !reference.starts_with("oxide_sync_credential_")
                && !reference.starts_with("oxide_global_proxy_")
            {
                bail!("Invalid staged credential slot");
            }
            failed |= self.keychain.delete(reference).is_err();
        }
        if failed {
            bail!("Failed to remove staged credential slots");
        }
        Ok(())
    }

    pub fn commit_profile_credentials(
        &mut self,
        prepared: &mut PreparedProfileCredentials,
    ) -> Result<()> {
        let active = self.credential_reference_ids();
        for reference in &prepared.stale {
            // Retain a shared slot if another profile still owns it.
            if !active.contains(reference) {
                self.delete_or_queue_connection_keychain_entry(reference.clone())?;
            }
        }
        if !self.data.pending_keychain_cleanup.is_empty() {
            self.save()?;
        }
        prepared.stale.clear();
        Ok(())
    }
}
