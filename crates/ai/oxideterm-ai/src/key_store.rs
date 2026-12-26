use std::{
    collections::HashMap,
    sync::{Arc, Condvar, LazyLock, Mutex},
};

use anyhow::{Context, Result, anyhow};
use oxideterm_portable_runtime::keystore::{self as portable_keystore, PortableKeystoreError};
use oxideterm_secret_store::{LegacyReadMode, LegacyVaultTarget, NativeSecretStore};
use parking_lot::RwLock;
use zeroize::Zeroizing;

const AI_KEYCHAIN_SERVICE: &str = "com.oxideterm.ai";
const SYNC_INVENTORY_ACCOUNT: &str = "oxideterm-sync-secret-inventory";
static SYNC_INVENTORY_LOCK: Mutex<()> = Mutex::new(());
#[cfg(target_os = "macos")]
const AI_KEYCHAIN_AUTHENTICATION_REASON: &str = "OxideTerm needs to access your AI API key";

#[derive(Clone)]
pub struct AiProviderKeyStore {
    service: String,
    cache: Arc<RwLock<HashMap<String, CachedProviderKey>>>,
    in_flight_reads: Arc<Mutex<HashMap<String, Arc<ProviderKeyReadSlot>>>>,
}

enum CachedProviderKey {
    Vault,
    External(Zeroizing<String>),
}

impl Default for AiProviderKeyStore {
    fn default() -> Self {
        Self::new()
    }
}

impl AiProviderKeyStore {
    pub fn new() -> Self {
        Self {
            service: AI_KEYCHAIN_SERVICE.to_string(),
            cache: Arc::new(RwLock::new(HashMap::new())),
            in_flight_reads: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    // Proxy credentials are local to this installation and are never API key sync accounts.
    pub(crate) fn proxy_store() -> Self {
        Self {
            service: "com.oxideterm.ai.proxy".into(),
            ..Self::new()
        }
    }

    pub(crate) fn headers_store() -> &'static Self {
        static STORE: LazyLock<AiProviderKeyStore> = LazyLock::new(|| AiProviderKeyStore {
            service: "com.oxideterm.ai.headers".into(),
            ..AiProviderKeyStore::new()
        });
        &STORE
    }

    pub(crate) fn store_local_secret(&self, id: &str, secret: Zeroizing<String>) -> Result<()> {
        Self::validate_sync_account(id)?;
        self.store_provider_key_to_os(id, &secret)?;
        self.remember_key(id, || secret);
        Ok(())
    }

    pub(crate) fn get_local_secret(&self, id: &str) -> Result<Option<Zeroizing<String>>> {
        self.get_provider_key_with_progress(id, &|_| {})
    }

    pub(crate) fn delete_local_secret(&self, id: &str) -> Result<()> {
        Self::validate_sync_account(id)?;
        self.delete_from_os(id)?;
        self.cache.write().remove(id);
        Ok(())
    }

    pub fn store_provider_key(&self, provider_id: &str, api_key: Zeroizing<String>) -> Result<()> {
        if api_key.is_empty() {
            self.delete_provider_key(provider_id)?;
            return Ok(());
        }

        // UI drafts cross into the backend as Zeroizing<String>; the OS keychain
        // receives the secret, and the session cache mirrors Tauri's post-save
        // cache so the next chat send does not immediately re-authenticate.
        self.store_local_secret(provider_id, api_key)?;
        self.record_sync_account(provider_id, false)?;
        Ok(())
    }

    pub fn get_provider_key(&self, provider_id: &str) -> Result<Option<Zeroizing<String>>> {
        self.get_provider_key_with_progress(provider_id, &|_| {})
    }

    pub fn get_provider_key_with_progress(
        &self,
        provider_id: &str,
        on_waiting: &dyn Fn(bool),
    ) -> Result<Option<Zeroizing<String>>> {
        Self::validate_sync_account(provider_id)?;
        if let Some(cached) = self.cached_key(provider_id) {
            return cached;
        }

        match self.begin_provider_key_read(provider_id) {
            ProviderKeyReadTicket::Owner { provider_id, slot } => {
                // A coalesced waiter must not observe another request's authentication.
                let result = self.load_provider_key_from_os(&provider_id, on_waiting);
                if let Ok(Some(secret)) = result.as_ref() {
                    self.remember_key(&provider_id, || secret.clone());
                }
                let shared_result = share_provider_key_read_result(&result);
                slot.finish(shared_result);
                self.finish_provider_key_read(&provider_id);
                result
            }
            ProviderKeyReadTicket::Waiter { slot } => match slot.wait() {
                Ok(secret) => Ok(secret),
                Err(error) => Err(anyhow!(error)),
            },
        }
    }

    pub fn get_provider_keys(
        &self,
        provider_ids: &[String],
    ) -> Result<Vec<(String, Zeroizing<String>)>> {
        self.get_provider_keys_with_progress(provider_ids, &|_| {})
    }

    pub fn get_provider_keys_with_progress(
        &self,
        provider_ids: &[String],
        on_waiting: &dyn Fn(bool),
    ) -> Result<Vec<(String, Zeroizing<String>)>> {
        for provider_id in provider_ids {
            Self::validate_sync_account(provider_id)?;
        }
        let mut secrets = Vec::new();
        let mut missing = Vec::new();
        for provider_id in provider_ids {
            if let Some(cached) = self.cached_key(provider_id) {
                if let Some(value) = cached? {
                    secrets.push((provider_id.clone(), value));
                }
            } else {
                missing.push(provider_id.clone());
            }
        }

        if missing.is_empty() {
            return Ok(secrets);
        }

        if portable_keychain_enabled()? {
            for provider_id in missing {
                if let Some(secret) =
                    self.get_provider_key_with_progress(&provider_id, on_waiting)?
                {
                    secrets.push((provider_id, secret));
                }
            }
            return Ok(secrets);
        }

        #[cfg(target_os = "macos")]
        {
            // OS auto-unlock still needs an explicit prompt; password-only unlock does not.
            if !oxideterm_secret_store::vault::is_password_only_unlocked() {
                oxideterm_secret_store::authenticate_device_owner_with_progress(
                    AI_KEYCHAIN_AUTHENTICATION_REASON,
                    on_waiting,
                )
                .context("failed to authenticate AI provider key export")?;
            }
            for provider_id in missing {
                if let Some(secret) = self.load_provider_key_from_native(&provider_id)? {
                    self.remember_key(&provider_id, || secret.clone());
                    secrets.push((provider_id, secret));
                }
            }
            return Ok(secrets);
        }

        #[cfg(not(target_os = "macos"))]
        {
            for provider_id in missing {
                if let Some(secret) =
                    self.get_provider_key_with_progress(&provider_id, on_waiting)?
                {
                    secrets.push((provider_id, secret));
                }
            }
            Ok(secrets)
        }
    }

    fn begin_provider_key_read(&self, provider_id: &str) -> ProviderKeyReadTicket {
        let mut reads = self
            .in_flight_reads
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if let Some(slot) = reads.get(provider_id) {
            return ProviderKeyReadTicket::Waiter { slot: slot.clone() };
        }

        let slot = Arc::new(ProviderKeyReadSlot::default());
        reads.insert(provider_id.to_string(), slot.clone());
        ProviderKeyReadTicket::Owner {
            provider_id: provider_id.to_string(),
            slot,
        }
    }

    fn finish_provider_key_read(&self, provider_id: &str) {
        self.in_flight_reads
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .remove(provider_id);
    }

    pub fn has_provider_key(&self, provider_id: &str) -> bool {
        if !oxideterm_secret_store::vault::is_initialized()
            && self.cache.read().contains_key(provider_id)
        {
            return true;
        }
        match portable_keychain_enabled() {
            Ok(true) => {
                return portable_keystore::secret_exists(&self.service, &self.account(provider_id))
                    .unwrap_or(false);
            }
            Ok(false) => {}
            Err(_) => return false,
        }
        NativeSecretStore::new(&self.service)
            .exists(&self.account(provider_id))
            .unwrap_or(false)
    }

    pub fn delete_provider_key(&self, provider_id: &str) -> Result<()> {
        self.delete_local_secret(provider_id)?;
        self.record_sync_account(provider_id, true)
    }

    pub(crate) fn delete_from_os(&self, provider_id: &str) -> Result<()> {
        if portable_keychain_enabled()? {
            portable_keystore::delete_secret(&self.service, &self.account(provider_id))
                .with_context(|| {
                    format!(
                        "failed to delete AI provider key from portable keystore for {provider_id}"
                    )
                })?;
        } else {
            NativeSecretStore::new(&self.service)
                .delete(&self.account(provider_id))
                .with_context(|| format!("failed to delete AI provider key for {provider_id}"))?;
        }
        Ok(())
    }

    pub(crate) fn load_provider_key_from_os(
        &self,
        provider_id: &str,
        _on_waiting: &dyn Fn(bool),
    ) -> Result<Option<Zeroizing<String>>> {
        if portable_keychain_enabled()? {
            return self.load_provider_key_from_portable(provider_id);
        }

        #[cfg(target_os = "macos")]
        if !oxideterm_secret_store::vault::is_password_only_unlocked() {
            oxideterm_secret_store::authenticate_device_owner_with_progress(
                AI_KEYCHAIN_AUTHENTICATION_REASON,
                _on_waiting,
            )
            .with_context(|| {
                format!("failed to authenticate AI provider key access for {provider_id}")
            })?;
        }

        self.load_provider_key_from_native(provider_id)
    }

    fn load_provider_key_from_native(
        &self,
        provider_id: &str,
    ) -> Result<Option<Zeroizing<String>>> {
        NativeSecretStore::new(&self.service)
            .get(&self.account(provider_id))
            .with_context(|| format!("failed to load AI provider key for {provider_id}"))
    }

    fn load_provider_key_from_portable(
        &self,
        provider_id: &str,
    ) -> Result<Option<Zeroizing<String>>> {
        // Portable mode must not touch the host OS keychain. Secrets live in
        // the unlocked portable vault so a copied app directory remains usable.
        match portable_keystore::get_secret(&self.service, &self.account(provider_id)) {
            Ok(secret) => Ok(Some(secret)),
            Err(PortableKeystoreError::NotFound(_)) => Ok(None),
            Err(error) => Err(error).with_context(|| {
                format!("failed to load AI provider key from portable keystore for {provider_id}")
            }),
        }
    }

    pub(crate) fn store_provider_key_to_os(&self, provider_id: &str, api_key: &str) -> Result<()> {
        if portable_keychain_enabled()? {
            return portable_keystore::store_secret(
                &self.service,
                &self.account(provider_id),
                api_key,
            )
            .with_context(|| {
                format!("failed to save AI provider key to portable keystore for {provider_id}")
            });
        }

        NativeSecretStore::new(&self.service)
            .store(&self.account(provider_id), api_key)
            .with_context(|| format!("failed to save AI provider key for {provider_id}"))
    }

    fn account(&self, provider_id: &str) -> String {
        format!("{}@{}", whoami::username(), provider_id)
    }

    pub fn legacy_vault_target(&self, id: &str) -> LegacyVaultTarget {
        LegacyVaultTarget::new(&self.service, self.account(id), LegacyReadMode::Text)
    }

    /// Stage the protected inventory in the same publication as its live entries.
    pub fn legacy_inventory_targets(
        &self,
        migration: &mut oxideterm_secret_store::vault::LegacyMigration,
    ) -> Result<Vec<LegacyVaultTarget>> {
        let accounts = if portable_keychain_enabled()? {
            self.sync_accounts()?
        } else {
            let raw = migration.inventory(self.legacy_vault_target(SYNC_INVENTORY_ACCOUNT))?;
            Self::parse_inventory(raw)?
        };
        Ok(accounts
            .into_iter()
            .filter(|(_, removed)| !removed)
            .map(|(id, _)| self.legacy_vault_target(&id))
            .collect())
    }

    /// Account names and explicit removals are tracked separately from values.
    /// Plugins have arbitrary key names, so their owners need this inventory for export.
    pub fn sync_accounts(&self) -> Result<std::collections::BTreeMap<String, bool>> {
        let raw = if portable_keychain_enabled()? {
            self.load_provider_key_from_portable(SYNC_INVENTORY_ACCOUNT)?
        } else {
            NativeSecretStore::new(&self.service)
                .get_strict(&self.account(SYNC_INVENTORY_ACCOUNT))?
        };
        Self::parse_inventory(raw)
    }

    fn parse_inventory(
        raw: Option<Zeroizing<String>>,
    ) -> Result<std::collections::BTreeMap<String, bool>> {
        raw.map(|raw| {
            serde_json::from_str(raw.as_str())
                .map_err(|_| anyhow!("Invalid protected secret inventory"))
        })
        .transpose()
        .map(|accounts| accounts.unwrap_or_default())
    }

    pub fn clear_cache(&self) {
        self.cache.write().clear();
        Self::headers_store().cache.write().clear();
        crate::provider_proxy::clear_pools();
    }

    fn remember_key(&self, id: &str, value: impl FnOnce() -> Zeroizing<String>) {
        // Cache authorization, not another copy that can outlive a vault deletion or lock.
        let key = if oxideterm_secret_store::vault::is_initialized() {
            CachedProviderKey::Vault
        } else {
            CachedProviderKey::External(value())
        };
        self.cache.write().insert(id.to_owned(), key);
    }

    fn cached_key(&self, id: &str) -> Option<Result<Option<Zeroizing<String>>>> {
        let cache = self.cache.read();
        match cache.get(id)? {
            CachedProviderKey::External(value)
                if !oxideterm_secret_store::vault::is_initialized() =>
            {
                Some(Ok(Some(value.clone())))
            }
            _ => Some(
                oxideterm_secret_store::vault::get_secret(&self.service, &self.account(id))
                    .map_err(Into::into),
            ),
        }
    }

    pub fn register_sync_account(&self, provider_id: &str) -> Result<()> {
        self.record_sync_account(provider_id, false)
    }

    pub fn validate_sync_account(provider_id: &str) -> Result<()> {
        if provider_id.is_empty() || provider_id == SYNC_INVENTORY_ACCOUNT {
            return Err(anyhow!("Reserved or empty secret account"));
        }
        Ok(())
    }

    pub fn restore_sync_accounts(
        &self,
        previous: &std::collections::BTreeMap<String, Option<bool>>,
    ) -> Result<()> {
        let _lock = SYNC_INVENTORY_LOCK
            .lock()
            .map_err(|_| anyhow!("Secret inventory is unavailable"))?;
        let mut accounts = self.sync_accounts()?;
        for (id, removed) in previous {
            if let Some(removed) = removed {
                accounts.insert(id.clone(), *removed);
            } else {
                accounts.remove(id);
            }
        }
        let encoded = Zeroizing::new(serde_json::to_string(&accounts)?);
        self.store_provider_key_to_os(SYNC_INVENTORY_ACCOUNT, &encoded)
    }

    fn record_sync_account(&self, provider_id: &str, removed: bool) -> Result<()> {
        Self::validate_sync_account(provider_id)?;
        let _lock = SYNC_INVENTORY_LOCK
            .lock()
            .map_err(|_| anyhow!("Secret inventory is unavailable"))?;
        let mut accounts = self.sync_accounts()?;
        if accounts.get(provider_id) == Some(&removed) {
            return Ok(());
        }
        accounts.insert(provider_id.to_string(), removed);
        let encoded = Zeroizing::new(serde_json::to_string(&accounts)?);
        self.store_provider_key_to_os(SYNC_INVENTORY_ACCOUNT, &encoded)
    }
}

type ProviderKeyReadResult = std::result::Result<Option<Zeroizing<String>>, String>;

enum ProviderKeyReadTicket {
    Owner {
        provider_id: String,
        slot: Arc<ProviderKeyReadSlot>,
    },
    Waiter {
        slot: Arc<ProviderKeyReadSlot>,
    },
}

#[derive(Default)]
struct ProviderKeyReadSlot {
    result: Mutex<Option<ProviderKeyReadResult>>,
    cvar: Condvar,
}

impl ProviderKeyReadSlot {
    fn finish(&self, result: ProviderKeyReadResult) {
        let mut slot = self
            .result
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        *slot = Some(result);
        self.cvar.notify_all();
    }

    fn wait(&self) -> ProviderKeyReadResult {
        let mut result = self
            .result
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        loop {
            if let Some(result) = result.as_ref() {
                return clone_provider_key_read_result(result);
            }
            result = self
                .cvar
                .wait(result)
                .unwrap_or_else(|error| error.into_inner());
        }
    }
}

fn share_provider_key_read_result(
    result: &Result<Option<Zeroizing<String>>>,
) -> ProviderKeyReadResult {
    result
        .as_ref()
        .map(|secret| {
            secret
                .as_ref()
                .map(|secret| Zeroizing::new(secret.to_string()))
        })
        .map_err(|error| error.to_string())
}

fn clone_provider_key_read_result(result: &ProviderKeyReadResult) -> ProviderKeyReadResult {
    result
        .as_ref()
        .map(|secret| {
            secret
                .as_ref()
                .map(|secret| Zeroizing::new(secret.to_string()))
        })
        .map_err(Clone::clone)
}

fn portable_keychain_enabled() -> Result<bool> {
    oxideterm_portable_runtime::is_portable_mode()
        .context("failed to determine OxideTerm portable mode")
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };
    use std::thread;
    use std::time::Duration;

    use super::*;

    pub(crate) fn cached_provider_store(id: &str) -> AiProviderKeyStore {
        let store = AiProviderKeyStore::new();
        store.remember_key(id, || Zeroizing::new("synthetic-key".into()));
        store
    }

    #[test]
    fn provider_key_reads_are_singleflight_per_provider() {
        let store = AiProviderKeyStore::new();
        let first_read = store.begin_provider_key_read("provider-1");
        let ProviderKeyReadTicket::Owner { provider_id, slot } = first_read else {
            panic!("first reader owns provider");
        };
        let started = Arc::new(AtomicBool::new(false));
        let acquired = Arc::new(AtomicBool::new(false));

        let waiter_store = store.clone();
        let waiter_started = started.clone();
        let waiter_acquired = acquired.clone();
        let waiter = thread::spawn(move || {
            waiter_started.store(true, Ordering::SeqCst);
            let ProviderKeyReadTicket::Waiter { slot } =
                waiter_store.begin_provider_key_read("provider-1")
            else {
                panic!("second reader should share first read");
            };
            assert_eq!(slot.wait().unwrap(), None);
            waiter_acquired.store(true, Ordering::SeqCst);
        });

        while !started.load(Ordering::SeqCst) {
            thread::yield_now();
        }
        thread::sleep(Duration::from_millis(25));
        assert!(!acquired.load(Ordering::SeqCst));

        slot.finish(Ok(None));
        store.finish_provider_key_read(&provider_id);
        waiter.join().expect("waiter thread");
        assert!(acquired.load(Ordering::SeqCst));
    }
}
