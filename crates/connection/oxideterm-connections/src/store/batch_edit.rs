use super::*;
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProfileEdit {
    Unchanged,
    Saved,
    DirectorySyncFailed,
}

/// Only fresh slots are staged. Replacing a live key in place would make a
/// failure in a later profile visible even if the catalog write rolled back.
#[derive(Clone, Default)]
pub(super) struct StagedSecrets {
    writes: Arc<Mutex<Vec<(String, SecretString)>>>,
    pub(super) removed_credential: bool,
}

impl fmt::Debug for StagedSecrets {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("StagedSecrets(REDACTED)")
    }
}

impl StagedSecrets {
    pub(super) fn push(&self, id: String, value: &SecretString) -> Result<()> {
        self.writes
            .lock()
            .map_err(|_| anyhow::anyhow!("Profile edit interrupted"))?
            .push((id, value.clone()));
        Ok(())
    }
}

impl ConnectionStore {
    /// Reports actual credential loss after staging, without exposing vault identifiers.
    pub fn staged_profile_removed_credential(&self) -> bool {
        self.staged_edits
            .as_ref()
            .is_some_and(|stage| stage.removed_credential)
    }

    /// Use only saved-profile edits here. The callback must not launch a
    /// connection or publish UI effects. Returning false discards the draft.
    pub fn edit_profiles(
        &mut self,
        edit: impl FnOnce(&mut ConnectionStore) -> Result<bool>,
    ) -> Result<ProfileEdit> {
        anyhow::ensure!(self.staged_edits.is_none(), "Nested profile edit");
        let gate = self.revision.gate.clone();
        let generation = gate.lock();
        self.refresh_for_write(generation.get())?;
        let mut candidate = self.clone();
        candidate.staged_edits = Some(StagedSecrets::default());
        if !edit(&mut candidate)? {
            return Ok(ProfileEdit::Unchanged);
        }
        let staged = candidate.staged_edits.take().expect("active profile edit");
        let writes = staged
            .writes
            .lock()
            .map_err(|_| anyhow::anyhow!("Profile edit interrupted"))?;
        let mut attempted = 0;
        let publication = (|| {
            for (id, secret) in writes.iter() {
                // A vault write can publish the fresh slot before reporting a sync error.
                attempted += 1;
                self.keychain.store(id, secret)?;
            }
            candidate.publish_catalog()
        })();
        let published = match publication {
            Ok(published) => published,
            Err(error) => {
                for (id, _) in &writes[..attempted] {
                    if self.keychain.delete(id).is_err() {
                        self.data.pending_keychain_cleanup.push(id.clone());
                    }
                }
                if !self.data.pending_keychain_cleanup.is_empty() {
                    self.save().context("Failed to queue credential cleanup")?;
                }
                return Err(error);
            }
        };
        drop(writes);
        drop(staged);
        self.data = candidate.data;
        self.revision.observe(candidate.revision.observed());
        // The new catalog is visible. Keep both sets of credentials until the
        // directory entry is durable, leaving cleanup queued in the new catalog.
        if let Err(error) = published.into_result() {
            tracing::warn!(%error, "Connection store published but directory sync failed; credential cleanup deferred");
            return Ok(ProfileEdit::DirectorySyncFailed);
        }
        if self.retry_persisted_keychain_cleanup().is_err() {
            tracing::warn!("Profile credential cleanup deferred");
        }
        Ok(ProfileEdit::Saved)
    }

    pub fn clear_legacy_jump_host(&mut self, id: &str) -> Result<()> {
        anyhow::ensure!(
            self.staged_edits.is_some(),
            "Expected a staged profile edit"
        );
        let saved = self
            .data
            .connections
            .iter_mut()
            .find(|p| p.id == id)
            .context("Missing connection")?;
        saved.options.jump_host = None;
        Ok(())
    }

    pub(super) fn write_profile_secret(
        &self,
        id: String,
        secret: &SecretString,
        fresh: impl FnOnce() -> String,
    ) -> Result<String> {
        if let Some(batch) = &self.staged_edits {
            let id = fresh();
            batch.push(id.clone(), secret)?;
            Ok(id)
        } else {
            self.keychain.store(&id, secret)?;
            Ok(id)
        }
    }

    pub(super) fn retire_profile_secret(&mut self, id: &str) {
        if self.staged_edits.is_some() {
            self.data.pending_keychain_cleanup.push(id.to_owned());
        } else {
            let _ = self.keychain.delete(id);
        }
    }
}
