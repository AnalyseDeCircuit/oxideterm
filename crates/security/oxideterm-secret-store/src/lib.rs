#[cfg(not(target_os = "macos"))]
use anyhow::Context;
use anyhow::Result;
#[cfg(not(target_os = "macos"))]
use keyring::Entry;
#[cfg(target_os = "windows")]
use uuid::Uuid;
use zeroize::{Zeroize, Zeroizing};

#[cfg(target_os = "windows")]
// Windows stores passwords as UTF-16 in a 2,560-byte credential blob.
// A 1 KiB UTF-8 chunk remains below that limit for every Unicode scalar.
const WINDOWS_SECRET_CHUNK_BYTES: usize = 1_024;
#[cfg(target_os = "windows")]
const WINDOWS_CHUNK_SERVICE_SUFFIX: &str = ".oxideterm-secret-chunks-v1";
#[cfg(target_os = "windows")]
const WINDOWS_CHUNK_MANIFEST_VERSION: &str = "v1";

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
mod macos_auth;
pub mod vault;

fn read_keyring_password(entry: keyring::Entry) -> keyring::Result<Zeroizing<String>> {
    entry
        .get_password()
        .map(Zeroizing::new)
        .map_err(|mut error| {
            // BadEncoding owns the rejected credential bytes and derives Debug.
            if let keyring::Error::BadEncoding(bytes) = &mut error {
                bytes.zeroize();
            }
            error
        })
}

#[cfg(target_os = "macos")]
pub use macos_auth::{
    authenticate_device_owner, authenticate_device_owner_with_progress, require_device_owner,
};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum LegacyReadMode {
    Standard,
    Text,
    Multiline,
}

/// Non-secret inventory item. Account names must not enter diagnostics.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
pub struct LegacyVaultTarget {
    service: String,
    account: String,
    mode: LegacyReadMode,
}

impl LegacyVaultTarget {
    pub fn new(service: &str, account: String, mode: LegacyReadMode) -> Self {
        Self {
            service: service.into(),
            account,
            mode,
        }
    }

    pub fn migrate(self) -> Result<bool, vault::VaultError> {
        NativeSecretStore::new(self.service).migrate_legacy_to_vault(&self.account, self.mode)
    }
}

/// Uses the installed vault once configured, otherwise the platform credential manager.
#[derive(Clone, Debug)]
pub struct NativeSecretStore {
    service: String,
    bypass_vault: bool,
}

impl NativeSecretStore {
    pub fn new(service: impl Into<String>) -> Self {
        Self {
            service: service.into(),
            bypass_vault: false,
        }
    }

    /// Always uses the platform credential manager, including while the vault is locked.
    pub fn os_only(service: impl Into<String>) -> Self {
        Self {
            service: service.into(),
            bypass_vault: true,
        }
    }

    pub fn store(&self, account: &str, secret: &str) -> Result<()> {
        if self.bypass_vault {
            return self.store_os_raw(account, secret);
        }
        let writer = vault::WRITER.lock();
        let mut core = vault::MANAGER.read().clone();
        if !core.initialized() {
            drop(core);
            drop(writer);
            return self.store_os_raw(account, secret);
        }
        let result = core.update_secret(&self.service, account, Some(secret));
        vault::publish_core(&vault::MANAGER, core);
        Ok(result?)
    }

    fn store_os_raw(&self, account: &str, secret: &str) -> Result<()> {
        #[cfg(target_os = "macos")]
        {
            macos::store(&self.service, account, secret)
        }

        #[cfg(target_os = "windows")]
        {
            self.store_windows(account, secret)
        }

        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        self.entry(account)?
            .set_password(secret)
            .context("failed to store secret in the OS credential manager")
    }

    pub fn get(&self, account: &str) -> Result<Option<Zeroizing<String>>> {
        self.read_with(&vault::MANAGER, account, || self.get_legacy_or_raw(account))
    }

    fn get_legacy_or_raw(&self, account: &str) -> Result<Option<Zeroizing<String>>> {
        #[cfg(target_os = "macos")]
        if !self.bypass_vault && vault::is_initialized() {
            return macos::get_preserving_text(&self.service, account, false);
        }
        self.get_os_raw(account)
    }

    /// Use when treating a lookup failure as absence would replace an existing key or inventory.
    pub fn get_strict(&self, account: &str) -> Result<Option<Zeroizing<String>>> {
        if self.bypass_vault {
            return self.get_os_raw(account);
        }
        vault::read_through(
            &vault::MANAGER,
            &self.service,
            account,
            vault::ReadPurpose::GetStrict,
            || self.get_legacy_or_raw(account),
        )
        .map(|(value, _)| value)
    }

    fn read_with<K: vault::OsKekStore>(
        &self,
        manager: &parking_lot::RwLock<vault::VaultCore<K>>,
        account: &str,
        raw: impl FnOnce() -> Result<Option<Zeroizing<String>>>,
    ) -> Result<Option<Zeroizing<String>>> {
        if self.bypass_vault {
            return raw();
        }
        vault::read_through(
            manager,
            &self.service,
            account,
            vault::ReadPurpose::Get,
            raw,
        )
        .map(|(value, _)| value)
    }

    pub fn migrate_legacy_to_vault(
        &self,
        account: &str,
        mode: LegacyReadMode,
    ) -> Result<bool, vault::VaultError> {
        vault::read_through(
            &vault::MANAGER,
            &self.service,
            account,
            vault::ReadPurpose::Migrate,
            || match mode {
                LegacyReadMode::Standard => self.get_os_raw(account),
                LegacyReadMode::Text => self.get_preserving_text_os_raw(account),
                LegacyReadMode::Multiline => self.get_preserving_multiline_os_raw(account),
            },
        )
        .map(|(_, migrated)| migrated)
        .map_err(|err| {
            err.downcast()
                .unwrap_or(vault::VaultError::OsKeychainUnavailable)
        })
    }

    fn get_os_raw(&self, account: &str) -> Result<Option<Zeroizing<String>>> {
        #[cfg(target_os = "macos")]
        {
            macos::get(&self.service, account)
        }

        #[cfg(target_os = "windows")]
        {
            self.get_windows(account)
        }

        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        match read_keyring_password(self.entry(account)?) {
            Ok(secret) => Ok(Some(secret)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(error) => {
                Err(error).context("failed to load secret from the OS credential manager")
            }
        }
    }

    /// Loads text while recovering legacy macOS CLI representations when necessary.
    ///
    /// On macOS, an ambiguous legacy value can require one native Keychain read before it is
    /// migrated to the versioned representation. Callers should use this only after completing
    /// any operation-scoped authentication required by their domain.
    pub fn get_preserving_text(&self, account: &str) -> Result<Option<Zeroizing<String>>> {
        self.read_with(&vault::MANAGER, account, || {
            self.get_preserving_text_os_raw(account)
        })
    }

    fn get_preserving_text_os_raw(&self, account: &str) -> Result<Option<Zeroizing<String>>> {
        #[cfg(target_os = "macos")]
        {
            macos::get_preserving_text(
                &self.service,
                account,
                self.bypass_vault || !vault::is_initialized(),
            )
        }

        #[cfg(not(target_os = "macos"))]
        self.get_os_raw(account)
    }

    /// Loads a secret through the macOS backend that preserves multiline content exactly.
    ///
    /// This mode can request application-specific Keychain authorization, so only domains
    /// whose secret format permits newlines should select it.
    pub fn get_preserving_multiline(&self, account: &str) -> Result<Option<Zeroizing<String>>> {
        self.read_with(&vault::MANAGER, account, || {
            self.get_preserving_multiline_os_raw(account)
        })
    }

    fn get_preserving_multiline_os_raw(&self, account: &str) -> Result<Option<Zeroizing<String>>> {
        #[cfg(target_os = "macos")]
        {
            macos::get_preserving_multiline(
                &self.service,
                account,
                self.bypass_vault || !vault::is_initialized(),
            )
        }

        #[cfg(not(target_os = "macos"))]
        self.get_os_raw(account)
    }

    pub fn delete(&self, account: &str) -> Result<()> {
        if self.bypass_vault {
            return self.delete_os_raw(account);
        }
        vault::delete_through(&vault::MANAGER, &self.service, account, || {
            self.delete_os_raw(account)
        })
    }

    fn delete_os_raw(&self, account: &str) -> Result<()> {
        #[cfg(target_os = "macos")]
        {
            macos::delete(&self.service, account)
        }

        #[cfg(target_os = "windows")]
        {
            self.delete_windows(account)
        }

        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        match self.entry(account)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(error) => {
                Err(error).context("failed to delete secret from the OS credential manager")
            }
        }
    }

    pub fn exists(&self, account: &str) -> Result<bool> {
        if self.bypass_vault {
            return self.exists_os_raw(account);
        }
        vault::exists_through(&vault::MANAGER, &self.service, account, false, || {
            self.exists_os_raw(account)
        })
    }

    pub fn exists_strict(&self, account: &str) -> Result<bool> {
        if self.bypass_vault {
            return self.exists_os_raw(account);
        }
        vault::exists_through(&vault::MANAGER, &self.service, account, true, || {
            self.exists_os_raw(account)
        })
    }

    fn exists_os_raw(&self, account: &str) -> Result<bool> {
        #[cfg(target_os = "macos")]
        {
            macos::exists(&self.service, account)
        }

        #[cfg(target_os = "windows")]
        {
            match self.windows_chunk_manifest_state(account)? {
                WindowsChunkManifestState::Valid(_) => Ok(true),
                WindowsChunkManifestState::Missing => self.windows_direct_secret_exists(account),
                WindowsChunkManifestState::Invalid => {
                    if self.windows_direct_secret_exists(account)? {
                        Ok(true)
                    } else {
                        anyhow::bail!("invalid secret metadata in the OS credential manager")
                    }
                }
            }
        }

        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        Ok(self.get_os_raw(account)?.is_some())
    }

    #[cfg(target_os = "windows")]
    fn windows_direct_secret_exists(&self, account: &str) -> Result<bool> {
        let entry = self.entry(account)?;
        if let Some(credential) = entry
            .get_credential()
            .downcast_ref::<keyring::windows::WinCredential>()
        {
            // Windows Credential Manager supports a metadata-only lookup.
            return match credential.get_credential() {
                Ok(_) => Ok(true),
                Err(keyring::Error::NoEntry) => Ok(false),
                Err(error) => Err(error).context("failed to inspect the OS credential manager"),
            };
        }
        Ok(self.get_windows_direct(account)?.is_some())
    }

    #[cfg(target_os = "windows")]
    fn get_windows_direct(&self, account: &str) -> Result<Option<Zeroizing<String>>> {
        match read_keyring_password(self.entry(account)?) {
            Ok(secret) => Ok(Some(secret)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(error) => {
                Err(error).context("failed to load secret from the OS credential manager")
            }
        }
    }

    #[cfg(not(target_os = "macos"))]
    fn entry(&self, account: &str) -> Result<Entry> {
        Entry::new(&self.service, account).context("failed to open an OS credential manager entry")
    }

    #[cfg(target_os = "windows")]
    fn store_windows(&self, account: &str, secret: &str) -> Result<()> {
        match self.entry(account)?.set_password(secret) {
            Ok(()) => {
                self.delete_windows_chunks(account)?;
                Ok(())
            }
            Err(keyring::Error::TooLong(field, _))
                if field == "password encoded as UTF-16" || field == "secret" =>
            {
                self.store_windows_chunks(account, secret)
            }
            Err(error) => Err(error).context("failed to store secret in the OS credential manager"),
        }
    }

    #[cfg(target_os = "windows")]
    fn get_windows(&self, account: &str) -> Result<Option<Zeroizing<String>>> {
        let manifest = match self.windows_chunk_manifest_state(account)? {
            WindowsChunkManifestState::Missing => return self.get_windows_direct(account),
            WindowsChunkManifestState::Valid(manifest) => manifest,
            WindowsChunkManifestState::Invalid => {
                // A malformed manifest cannot identify usable chunks. Preserve
                // a valid direct credential instead of letting metadata poison it.
                if let Some(secret) = self.get_windows_direct(account)? {
                    return Ok(Some(secret));
                }
                anyhow::bail!("invalid secret metadata in the OS credential manager");
            }
        };

        let capacity = manifest
            .chunk_count
            .checked_mul(WINDOWS_SECRET_CHUNK_BYTES)
            .context("invalid secret size")?;
        let mut secret = Zeroizing::new(String::new());
        // The manifest is external input. Grow beyond the initial window only for chunks actually read.
        secret
            .try_reserve_exact(capacity.min(64 * WINDOWS_SECRET_CHUNK_BYTES))
            .context("unable to allocate secret buffer")?;
        for index in 0..manifest.chunk_count {
            let chunk_account = windows_chunk_account(account, &manifest.generation, index);
            let chunk = match read_keyring_password(self.windows_chunk_entry(&chunk_account)?) {
                Ok(chunk) => chunk,
                Err(keyring::Error::NoEntry) => {
                    anyhow::bail!("stored secret is incomplete in the OS credential manager")
                }
                Err(error) => {
                    return Err(error)
                        .context("failed to load a secret chunk from the OS credential manager");
                }
            };
            if chunk.len() > WINDOWS_SECRET_CHUNK_BYTES {
                anyhow::bail!("invalid stored chunk size");
            }
            if secret.capacity() - secret.len() < chunk.len() {
                let mut larger = Zeroizing::new(String::new());
                larger
                    .try_reserve_exact(secret.capacity().saturating_mul(2).min(capacity))
                    .context("unable to grow secret buffer")?;
                larger.push_str(&secret);
                secret = larger;
            }
            secret.push_str(&chunk);
        }
        Ok(Some(secret))
    }

    #[cfg(target_os = "windows")]
    fn delete_windows(&self, account: &str) -> Result<()> {
        self.delete_windows_chunks(account)?;
        delete_entry_if_present(self.entry(account)?)
            .context("failed to delete secret from the OS credential manager")
    }

    #[cfg(target_os = "windows")]
    fn store_windows_chunks(&self, account: &str, secret: &str) -> Result<()> {
        let previous_manifest = match self.windows_chunk_manifest_state(account)? {
            WindowsChunkManifestState::Valid(manifest) => Some(manifest),
            WindowsChunkManifestState::Missing | WindowsChunkManifestState::Invalid => None,
        };
        let generation = Uuid::new_v4().simple().to_string();
        let mut count = 0;
        let result = (|| -> Result<()> {
            for chunk in windows_secret_chunks(secret) {
                let id = windows_chunk_account(account, &generation, count);
                let entry = self.windows_chunk_entry(&id)?;
                count += 1;
                entry
                    .set_password(chunk)
                    .context("failed to store a secret chunk in the OS credential manager")?;
            }
            let manifest = WindowsChunkManifest {
                generation: generation.clone(),
                chunk_count: count,
            };
            self.windows_chunk_entry(account)?
                .set_password(&manifest.encode())
                .context("failed to store secret metadata in the OS credential manager")
        })();
        if let Err(error) = result {
            self.delete_windows_chunk_generation(account, &generation, count)
                .context("failed to clean up an unpublished credential generation")?;
            return Err(error);
        }

        // The manifest is committed last, so readers never observe a partial
        // generation. Old chunks are removed only after the new value is live.
        delete_entry_if_present(self.entry(account)?)
            .context("failed to replace the previous OS credential manager secret")?;
        if let Some(previous) = previous_manifest {
            self.delete_windows_chunk_generation(
                account,
                &previous.generation,
                previous.chunk_count,
            )?;
        }
        Ok(())
    }

    #[cfg(target_os = "windows")]
    fn delete_windows_chunks(&self, account: &str) -> Result<()> {
        let manifest = match self.windows_chunk_manifest_state(account)? {
            WindowsChunkManifestState::Missing => return Ok(()),
            WindowsChunkManifestState::Valid(manifest) => Some(manifest),
            WindowsChunkManifestState::Invalid => None,
        };
        // Remove the manifest even when it is malformed so a bad OxideTerm-only
        // metadata entry cannot permanently block replacement or deletion.
        delete_entry_if_present(self.windows_chunk_entry(account)?)
            .context("failed to delete secret metadata from the OS credential manager")?;
        if let Some(manifest) = manifest {
            self.delete_windows_chunk_generation(
                account,
                &manifest.generation,
                manifest.chunk_count,
            )?;
        }
        Ok(())
    }

    #[cfg(target_os = "windows")]
    fn delete_windows_chunk_generation(
        &self,
        account: &str,
        generation: &str,
        chunk_count: usize,
    ) -> Result<()> {
        let mut first_error = None;
        for index in 0..chunk_count {
            let chunk_account = windows_chunk_account(account, generation, index);
            if let Err(error) = self
                .windows_chunk_entry(&chunk_account)
                .and_then(delete_entry_if_present)
                && first_error.is_none()
            {
                first_error = Some(error);
            }
        }
        if let Some(error) = first_error {
            return Err(error)
                .context("failed to delete a secret chunk from the OS credential manager");
        }
        Ok(())
    }

    #[cfg(target_os = "windows")]
    fn windows_chunk_manifest_state(&self, account: &str) -> Result<WindowsChunkManifestState> {
        match read_keyring_password(self.windows_chunk_entry(account)?) {
            Ok(value) => Ok(match WindowsChunkManifest::decode(value.as_str()) {
                Ok(manifest) => WindowsChunkManifestState::Valid(manifest),
                Err(_) => WindowsChunkManifestState::Invalid,
            }),
            Err(keyring::Error::NoEntry) => Ok(WindowsChunkManifestState::Missing),
            Err(error) => {
                Err(error).context("failed to load secret metadata from the OS credential manager")
            }
        }
    }

    #[cfg(target_os = "windows")]
    fn windows_chunk_entry(&self, account: &str) -> Result<Entry> {
        let service = format!("{}{WINDOWS_CHUNK_SERVICE_SUFFIX}", self.service);
        Entry::new(&service, account)
            .context("failed to open a secret chunk in the OS credential manager")
    }
}

#[cfg(target_os = "windows")]
#[derive(Debug)]
enum WindowsChunkManifestState {
    Missing,
    Valid(WindowsChunkManifest),
    Invalid,
}

#[cfg(target_os = "windows")]
#[derive(Clone, Debug)]
struct WindowsChunkManifest {
    generation: String,
    chunk_count: usize,
}

#[cfg(target_os = "windows")]
impl WindowsChunkManifest {
    fn encode(&self) -> String {
        format!(
            "{WINDOWS_CHUNK_MANIFEST_VERSION}:{}:{}",
            self.generation, self.chunk_count
        )
    }

    fn decode(value: &str) -> Result<Self> {
        let mut fields = value.split(':');
        let version = fields.next();
        let generation = fields.next();
        let chunk_count = fields.next();
        if version != Some(WINDOWS_CHUNK_MANIFEST_VERSION) || fields.next().is_some() {
            anyhow::bail!("invalid secret metadata in the OS credential manager");
        }
        let generation = generation
            .and_then(|value| Uuid::parse_str(value).ok())
            .map(|value| value.simple().to_string())
            .ok_or_else(|| anyhow::anyhow!("invalid secret metadata generation"))?;
        let chunk_count = chunk_count
            .and_then(|value| value.parse::<usize>().ok())
            .filter(|count| *count > 0)
            .ok_or_else(|| anyhow::anyhow!("invalid secret metadata chunk count"))?;
        Ok(Self {
            generation,
            chunk_count,
        })
    }
}

#[cfg(target_os = "windows")]
fn windows_secret_chunks(mut secret: &str) -> impl Iterator<Item = &str> {
    std::iter::from_fn(move || {
        if secret.is_empty() {
            return None;
        }
        let (chunk, rest) = secret.split_at(secret.floor_char_boundary(WINDOWS_SECRET_CHUNK_BYTES));
        secret = rest;
        Some(chunk)
    })
}

#[cfg(target_os = "windows")]
fn windows_chunk_account(account: &str, generation: &str, index: usize) -> String {
    format!("{account}:{generation}:{index}")
}

#[cfg(target_os = "windows")]
fn delete_entry_if_present(entry: Entry) -> Result<()> {
    match entry.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(error) => Err(error.into()),
    }
}
