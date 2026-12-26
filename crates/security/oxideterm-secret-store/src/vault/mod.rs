//! Installed credential vault. The configured path remains active while locked;
//! only an unconfigured (or explicitly OS-only) store may bypass the vault.
mod crypto;
mod format;
mod storage;
#[cfg(test)]
mod tests;

use std::{
    fmt,
    path::{Path, PathBuf},
    sync::{Arc, LazyLock},
};

use base64::{Engine, engine::general_purpose::STANDARD};
use parking_lot::RwLock;
use zeroize::Zeroizing;

use crypto::Key;
use format::{Envelope, Header, OsManagedSlot, Payload, Secret, Secrets};
use storage::WriteGuard;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VaultBootstrapStatus {
    Ready,
    NeedsPasswordSetup,
    Locked,
    OsKeychainUnavailable,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VaultUnlockMode {
    OsManagedOnly,
    PasswordOnly,
    PasswordWithOsAutoUnlock,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VaultStatusSnapshot {
    pub initialized: bool,
    pub unlocked: bool,
    pub path: Option<PathBuf>,
    pub bootstrap_status: VaultBootstrapStatus,
    pub unlock_mode: Option<VaultUnlockMode>,
    pub has_os_managed_slot: bool,
    pub has_password_slot: bool,
    pub legacy_os_fallback: bool,
    pub secret_count: usize,
}

#[derive(Debug, thiserror::Error)]
pub enum VaultError {
    #[error("local credential vault is not initialized")]
    NotInitialized,
    #[error("local credential vault is missing")]
    Missing,
    #[error("local credential vault already exists")]
    AlreadyExists,
    #[error("local credential vault is locked")]
    Locked,
    #[error("master password cannot be empty")]
    EmptyPassword,
    #[error("invalid master password")]
    InvalidPassword,
    #[error("OS keychain is unavailable")]
    OsKeychainUnavailable,
    #[error("local credential vault is corrupted")]
    Corrupted,
    #[error("unsupported vault version: {0}")]
    UnsupportedVersion(u32),
    #[error("vault cryptography failed")]
    Crypto,
    #[error("vault I/O failed: {0}")]
    Io(#[from] std::io::Error),
    #[error("vault serialization failed")]
    Json(#[from] serde_json::Error),
    #[error("{0}")]
    InvalidOperation(&'static str),
    #[error("vault changed on disk; reopen it before writing")]
    ConcurrentChange,
}

type Result<T> = std::result::Result<T, VaultError>;
pub(super) trait OsKekStore {
    fn put(&self, id: &str, key: &Key) -> Result<()>;
    fn get(&self, id: &str) -> Result<Key>;
    fn delete(&self, id: &str);
}

#[derive(Clone)]
pub(super) struct SystemKeychain;

impl SystemKeychain {
    fn entry(id: &str) -> Result<keyring::Entry> {
        // This key protects every service. Use the native keychain directly,
        // never the legacy macOS CLI's all-applications ACL or its argv.
        keyring::Entry::new(
            "com.oxideterm.vault",
            &format!("{}@{id}", whoami::username()),
        )
        .map_err(|_| VaultError::OsKeychainUnavailable)
    }
}

impl OsKekStore for SystemKeychain {
    fn put(&self, id: &str, key: &Key) -> Result<()> {
        let encoded = Zeroizing::new(STANDARD.encode(&**key));
        Self::entry(id)?
            .set_password(&encoded)
            .map_err(|_| VaultError::OsKeychainUnavailable)
    }
    fn get(&self, id: &str) -> Result<Key> {
        let encoded = crate::read_keyring_password(Self::entry(id)?)
            .map_err(|_| VaultError::OsKeychainUnavailable)?;
        let mut key = Key::default();
        if STANDARD.decode_slice(encoded.as_bytes(), &mut key[..]) != Ok(key.len()) {
            return Err(VaultError::OsKeychainUnavailable);
        }
        Ok(key)
    }
    fn delete(&self, id: &str) {
        if let Ok(entry) = Self::entry(id) {
            let _ = entry.delete_credential();
        }
    }
}

#[derive(Clone)]
struct Session {
    dek: Arc<Key>,
    payload: Payload,
}

impl fmt::Debug for Session {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Session")
            .field("payload", &self.payload)
            .field("dek", &"<redacted>")
            .finish_non_exhaustive()
    }
}

pub(super) struct VaultCore<K> {
    os: Arc<K>,
    path: Option<PathBuf>,
    legacy_hint: bool,
    envelope: Option<Arc<Envelope>>,
    session: Option<Arc<Session>>,
    password_verified: bool,
    bootstrap: VaultBootstrapStatus,
}

impl<K> Clone for VaultCore<K> {
    fn clone(&self) -> Self {
        Self {
            os: self.os.clone(),
            path: self.path.clone(),
            legacy_hint: self.legacy_hint,
            envelope: self.envelope.clone(),
            session: self.session.clone(),
            password_verified: self.password_verified,
            bootstrap: self.bootstrap,
        }
    }
}

impl<K: OsKekStore> VaultCore<K> {
    fn new(os: K) -> Self {
        Self {
            os: Arc::new(os),
            path: None,
            legacy_hint: false,
            envelope: None,
            session: None,
            password_verified: false,
            bootstrap: VaultBootstrapStatus::Locked,
        }
    }

    fn path(&self) -> Result<&Path> {
        self.path.as_deref().ok_or(VaultError::NotInitialized)
    }

    fn envelope(&self) -> Result<&Envelope> {
        self.path()?;
        self.envelope.as_deref().ok_or(VaultError::Missing)
    }

    pub(super) fn initialized(&self) -> bool {
        self.path.is_some()
    }

    fn session(&self) -> Result<&Session> {
        self.path()?;
        self.session.as_deref().ok_or(VaultError::Locked)
    }

    // Writers edit a private snapshot; unchanged accounts share zeroizing values.
    fn session_mut(&mut self) -> Result<&mut Session> {
        let session = self.session.as_mut().ok_or(VaultError::Locked)?;
        Ok(Arc::make_mut(session))
    }

    fn snapshot(&self) -> VaultStatusSnapshot {
        let header = self.envelope.as_ref().map(|env| &env.header);
        VaultStatusSnapshot {
            initialized: self.initialized(),
            unlocked: self.session.is_some(),
            path: self.path.clone(),
            bootstrap_status: self.bootstrap,
            unlock_mode: header.and_then(|h| h.slots.mode().ok()),
            has_os_managed_slot: header.is_some_and(|h| h.slots.os_managed.is_some()),
            has_password_slot: header.is_some_and(|h| h.slots.password.is_some()),
            legacy_os_fallback: header.map_or(self.legacy_hint, |h| h.legacy_os_fallback),
            secret_count: self.session.as_ref().map_or(0, |s| {
                s.payload
                    .secrets
                    .values()
                    .map(|accounts| accounts.len())
                    .sum()
            }),
        }
    }

    fn lock(&mut self) {
        self.session = None;
        if self.envelope.is_some() && self.bootstrap == VaultBootstrapStatus::Ready {
            self.bootstrap = VaultBootstrapStatus::Locked;
        }
    }

    fn initialize(&mut self, path: PathBuf, legacy: bool) -> Result<VaultBootstrapStatus> {
        self.path = Some(path);
        self.legacy_hint = legacy;
        self.session = None;
        self.envelope = None;
        self.bootstrap = VaultBootstrapStatus::Locked;
        let env = match storage::read(self.path()?) {
            Ok(env) => env,
            Err(VaultError::Missing) => match self.create(None) {
                Ok(_) => return Ok(VaultBootstrapStatus::Ready),
                Err(VaultError::OsKeychainUnavailable) => {
                    self.bootstrap = VaultBootstrapStatus::NeedsPasswordSetup;
                    return Ok(self.bootstrap);
                }
                // A second process may have initialized this vault first.
                Err(VaultError::AlreadyExists) => storage::read(self.path()?)?,
                Err(e) => return Err(e),
            },
            Err(e) => return Err(e),
        };
        let has_os = env.header.slots.os_managed.is_some();
        self.envelope = Some(Arc::new(env));
        if has_os {
            match self.unlock_os_envelope() {
                Ok(_) | Err(VaultError::OsKeychainUnavailable) => (),
                Err(e) => return Err(e),
            }
        }
        Ok(self.bootstrap)
    }

    fn provision_os(&self, id: &str, dek: &Key) -> Result<OsManagedSlot> {
        let kek = crypto::random_key()?;
        let slot = crypto::wrap_key(dek, &kek, id)?;
        if self.os.put(id, &kek).is_err() || !self.os.get(id).is_ok_and(|stored| stored == kek) {
            self.os.delete(id);
            return Err(VaultError::OsKeychainUnavailable);
        }
        Ok(slot)
    }

    fn create(&mut self, password: Option<&str>) -> Result<VaultStatusSnapshot> {
        let guard = WriteGuard::acquire(self.path()?, None)?;
        let session = Session {
            dek: Arc::new(crypto::random_key()?),
            payload: Payload::default(),
        };
        let mut header = Header::new(self.legacy_hint);
        if let Some(password) = password {
            header.slots.password = Some(crypto::password_slot(
                password,
                &session.dek,
                &header.vault_id,
            )?);
        } else {
            header.slots.os_managed = Some(self.provision_os(&header.vault_id, &session.dek)?);
        }
        let id = header.vault_id.clone();
        let saved = self.persist(&guard, header, &session);
        let (env, published) = match saved {
            Err(e) => {
                if password.is_none() {
                    self.os.delete(&id);
                }
                return Err(e);
            }
            Ok(saved) => saved,
        };
        self.envelope = Some(Arc::new(env));
        self.session = Some(Arc::new(session));
        self.password_verified = password.is_some();
        self.bootstrap = VaultBootstrapStatus::Ready;
        published.into_result()?;
        Ok(self.snapshot())
    }

    fn persist(
        &self,
        guard: &WriteGuard,
        header: Header,
        session: &Session,
    ) -> Result<(Envelope, storage::Published)> {
        let env = crypto::encrypt(header, &session.dek, &session.payload)?;
        let published = storage::write(guard, self.path()?, &env)?;
        Ok((env, published))
    }

    fn unlock(&mut self, dek: Key, password_verified: bool) -> Result<VaultStatusSnapshot> {
        let payload = crypto::decrypt(self.envelope()?, &dek)?;
        self.session = Some(Arc::new(Session {
            dek: Arc::new(dek),
            payload,
        }));
        self.password_verified = password_verified;
        self.bootstrap = VaultBootstrapStatus::Ready;
        Ok(self.snapshot())
    }

    fn unlock_with_password(&mut self, password: &str) -> Result<VaultStatusSnapshot> {
        self.reload_for_unlock()?;
        let header = &self.envelope()?.header;
        let slot = header
            .slots
            .password
            .as_ref()
            .ok_or(VaultError::InvalidOperation("vault has no master password"))?;
        self.unlock(
            crypto::password_dek(password, slot, &header.vault_id)?,
            true,
        )
    }

    fn os_dek(&self, header: &Header) -> Result<Key> {
        let slot = header
            .slots
            .os_managed
            .as_ref()
            .ok_or(VaultError::InvalidOperation("vault has no OS key slot"))?;
        crypto::unwrap_key(
            slot,
            &self.os.get(&header.vault_id)?,
            &header.vault_id,
            VaultError::OsKeychainUnavailable,
        )
    }

    fn retry_os_unlock(&mut self) -> Result<VaultStatusSnapshot> {
        self.reload_for_unlock()?;
        self.unlock_os_envelope()
    }

    fn reload_for_unlock(&mut self) -> Result<()> {
        // Slot revocation by another process also applies to this locked session.
        let result = storage::read(self.path()?);
        if !matches!((&result, self.envelope.as_deref()), (Ok(new), Some(old)) if new == old) {
            self.lock();
        }
        self.envelope = None;
        self.envelope = Some(Arc::new(result?));
        Ok(())
    }

    fn unlock_os_envelope(&mut self) -> Result<VaultStatusSnapshot> {
        let header = &self.envelope()?.header;
        match self.os_dek(header) {
            Ok(dek) => self.unlock(dek, false),
            Err(e) => {
                if self.session.is_none() && header.slots.password.is_none() {
                    self.bootstrap = VaultBootstrapStatus::OsKeychainUnavailable;
                }
                Err(e)
            }
        }
    }

    fn edit_header(
        &mut self,
        edit: impl FnOnce(&Self, &mut Header, &Key) -> Result<()>,
    ) -> Result<VaultStatusSnapshot> {
        let session = self.session()?;
        let env = self.envelope()?;
        let guard = WriteGuard::acquire(self.path()?, Some(env))?;
        let mut header = env.header.clone();
        edit(self, &mut header, &session.dek)?;
        let had_os = env.header.slots.os_managed.is_some();
        let has_os = header.slots.os_managed.is_some();
        let id = header.vault_id.clone();
        match self.persist(&guard, header, session) {
            Ok((env, published)) => {
                self.envelope = Some(Arc::new(env));
                published.into_result()?;
                if had_os && !has_os {
                    self.os.delete(&id);
                }
                Ok(self.snapshot())
            }
            Err(e) => {
                if !had_os && has_os {
                    self.os.delete(&id);
                }
                Err(e)
            }
        }
    }

    fn enable_master_password(
        &mut self,
        password: &str,
        keep_os_auto_unlock: bool,
    ) -> Result<VaultStatusSnapshot> {
        let snapshot = self.edit_header(|_, h, dek| {
            if h.slots.password.is_some() {
                return Err(VaultError::InvalidOperation(
                    "use change_master_password to replace an existing password",
                ));
            }
            h.slots.password = Some(crypto::password_slot(password, dek, &h.vault_id)?);
            if !keep_os_auto_unlock {
                h.slots.os_managed = None;
            }
            Ok(())
        })?;
        self.password_verified = true;
        Ok(snapshot)
    }

    fn change_master_password(&mut self, current: &str, new: &str) -> Result<VaultStatusSnapshot> {
        let snapshot = self.edit_header(|_, h, dek| {
            if new.is_empty() {
                return Err(VaultError::EmptyPassword);
            }
            let slot = h
                .slots
                .password
                .as_ref()
                .ok_or(VaultError::InvalidOperation("vault has no master password"))?;
            if crypto::password_dek(current, slot, &h.vault_id)? != *dek {
                return Err(VaultError::InvalidPassword);
            }
            h.slots.password = Some(crypto::password_slot(new, dek, &h.vault_id)?);
            Ok(())
        })?;
        self.password_verified = true;
        Ok(snapshot)
    }

    fn set_os_auto_unlock(&mut self, enabled: bool) -> Result<VaultStatusSnapshot> {
        self.session()?;
        if self.envelope()?.header.slots.os_managed.is_some() == enabled {
            return Ok(self.snapshot());
        }
        self.edit_header(|core, h, dek| {
            h.slots.os_managed = if enabled {
                Some(core.provision_os(&h.vault_id, dek)?)
            } else if h.slots.password.is_some() {
                None
            } else {
                return Err(VaultError::InvalidOperation(
                    "set a master password before removing OS auto-unlock",
                ));
            };
            Ok(())
        })
    }

    fn remove_master_password(&mut self) -> Result<VaultStatusSnapshot> {
        self.edit_header(|core, h, dek| {
            if h.slots.password.is_none() {
                return Err(VaultError::InvalidOperation("vault has no master password"));
            }
            if h.slots.os_managed.is_none() {
                h.slots.os_managed = Some(core.provision_os(&h.vault_id, dek)?);
            } else if core.os_dek(h)? != *dek {
                return Err(VaultError::OsKeychainUnavailable);
            }
            h.slots.password = None;
            Ok(())
        })
    }

    fn disable_legacy_os_fallback(&mut self) -> Result<VaultStatusSnapshot> {
        let mut header = self.envelope()?.header.clone();
        let guard = WriteGuard::acquire(self.path()?, self.envelope.as_deref())?;
        header.legacy_os_fallback = false;
        let session = self.session_mut()?;
        let tombstones = std::mem::take(&mut session.payload.legacy_tombstones);
        match self.persist(&guard, header, self.session()?) {
            Ok((env, published)) => {
                self.envelope = Some(Arc::new(env));
                published.into_result()?;
                Ok(self.snapshot())
            }
            Err(error) => {
                self.session_mut()?.payload.legacy_tombstones = tombstones;
                Err(error)
            }
        }
    }

    fn legacy_enabled(&self) -> bool {
        self.session.is_some()
            && self
                .envelope
                .as_ref()
                .is_some_and(|env| env.header.legacy_os_fallback)
    }

    fn lookup(&self, service: &str, account: &str) -> Result<Option<&Zeroizing<String>>> {
        let payload = &self.session()?.payload;
        if payload.tombstoned(service, account) {
            return Ok(None);
        }
        Ok(payload
            .secrets
            .get(service)
            .and_then(|accounts| accounts.get(account))
            .map(Arc::as_ref))
    }

    pub(super) fn update_secret(
        &mut self,
        service: &str,
        account: &str,
        value: Option<&str>,
    ) -> Result<()> {
        let existing = self.lookup(service, account)?;
        let tombstone = value.is_none() && self.legacy_enabled();
        let previous_tombstone = self.session()?.payload.tombstoned(service, account);
        let guard = WriteGuard::acquire(self.path()?, self.envelope.as_deref())?;
        if existing.map(|v| v.as_str()) == value && tombstone == previous_tombstone {
            return Ok(());
        }
        let header = self.envelope()?.header.clone();
        let session = self.session_mut()?;
        // Move just the replaced value out for rollback, not a copy of the keyring.
        let previous = replace_secret(
            &mut session.payload.secrets,
            service,
            account,
            value.map(|s| Arc::new(Zeroizing::new(s.to_owned()))),
        );
        session.payload.set_tombstone(service, account, tombstone);
        let result = crypto::encrypt(header, &session.dek, &session.payload)
            .and_then(|env| Ok((storage::write(&guard, self.path()?, &env)?, env)));
        match result {
            Ok((published, env)) => {
                self.envelope = Some(Arc::new(env));
                published.into_result()?;
                Ok(())
            }
            Err(e) => {
                let payload = &mut self.session_mut()?.payload;
                payload.set_tombstone(service, account, previous_tombstone);
                replace_secret(&mut payload.secrets, service, account, previous);
                Err(e)
            }
        }
    }

    fn legacy_source(&self, service: &str, account: &str) -> Result<Option<&str>> {
        let payload = &self.session()?.payload;
        Ok(
            (self.legacy_enabled() && !payload.tombstoned(service, account)).then(|| {
                self.envelope
                    .as_ref()
                    .expect("unlocked envelope")
                    .header
                    .vault_id
                    .as_str()
            }),
        )
    }
}

// The OS may wait for user interaction. Recheck both the destination and the
// vault identity after the lookup so a concurrent edit, lock or deletion wins.
#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum ReadPurpose {
    Get,
    GetStrict,
    Migrate,
}

pub(super) fn read_through<K: OsKekStore>(
    manager: &RwLock<VaultCore<K>>,
    service: &str,
    account: &str,
    purpose: ReadPurpose,
    raw: impl FnOnce() -> anyhow::Result<Option<Zeroizing<String>>>,
) -> anyhow::Result<(Option<Zeroizing<String>>, bool)> {
    let source = {
        let core = manager.read();
        if purpose != ReadPurpose::Migrate && !core.initialized() {
            drop(core);
            return Ok((raw()?, false));
        }
        if let Some(value) = core.lookup(service, account)? {
            return Ok((
                (purpose != ReadPurpose::Migrate).then(|| value.clone()),
                false,
            ));
        }
        let Some(id) = core.legacy_source(service, account)? else {
            return Ok((None, false));
        };
        id.to_owned()
    };
    let legacy_value = match raw() {
        Ok(value) => value,
        Err(_) if purpose == ReadPurpose::Get => None,
        Err(_) => return Err(VaultError::OsKeychainUnavailable.into()),
    };
    // A miss can race a concurrent insert but never needs the writer gate.
    let Some(value) = legacy_value else {
        let core = manager.read();
        if core.envelope()?.header.vault_id != source {
            return Err(VaultError::ConcurrentChange.into());
        }
        let value = core.lookup(service, account)?;
        return Ok((
            if purpose == ReadPurpose::Migrate {
                None
            } else {
                value.cloned()
            },
            false,
        ));
    };
    let _writer = WRITER.lock();
    let mut core = manager.read().clone();
    if core.envelope()?.header.vault_id != source {
        return Err(VaultError::ConcurrentChange.into());
    }
    if let Some(value) = core.lookup(service, account)? {
        return Ok((
            (purpose != ReadPurpose::Migrate).then(|| value.clone()),
            false,
        ));
    }
    if core.legacy_source(service, account)?.is_none() {
        return Ok((None, false));
    }
    let result = core.update_secret(service, account, Some(&value));
    publish_core(manager, core);
    result?;
    Ok(((purpose != ReadPurpose::Migrate).then_some(value), true))
}

pub(super) fn delete_through<K: OsKekStore>(
    manager: &RwLock<VaultCore<K>>,
    service: &str,
    account: &str,
    raw: impl FnOnce() -> anyhow::Result<()>,
) -> anyhow::Result<()> {
    let writer = WRITER.lock();
    let mut core = manager.read().clone();
    if !core.initialized() {
        drop(core);
        drop(writer);
        return raw();
    }
    let result = core.update_secret(service, account, None);
    let cleanup = core.legacy_enabled();
    publish_core(manager, core);
    result?;
    drop(writer);
    if cleanup {
        let _ = raw();
    }
    Ok(())
}

pub(super) fn exists_through<K: OsKekStore>(
    manager: &RwLock<VaultCore<K>>,
    service: &str,
    account: &str,
    strict: bool,
    raw: impl FnOnce() -> anyhow::Result<bool>,
) -> anyhow::Result<bool> {
    let core = manager.read();
    if !core.initialized() {
        drop(core);
        return raw();
    }
    if core.lookup(service, account)?.is_some() {
        return Ok(true);
    }
    let Some(source) = core.legacy_source(service, account)?.map(str::to_owned) else {
        return Ok(false);
    };
    drop(core);
    let found = raw();
    let core = manager.read();
    if core.lookup(service, account)?.is_some() {
        return Ok(true);
    }
    if core.legacy_source(service, account)? != Some(source.as_str()) {
        return Ok(false);
    }
    if strict {
        found.map_err(|_| VaultError::OsKeychainUnavailable.into())
    } else {
        Ok(found.unwrap_or(false))
    }
}
fn replace_secret(
    secrets: &mut Secrets,
    service: &str,
    account: &str,
    value: Option<Secret>,
) -> Option<Secret> {
    if let Some(value) = value {
        let accounts = secrets.entry(service.to_owned()).or_default();
        return Arc::make_mut(accounts).insert(account.to_owned(), value);
    }
    let accounts = Arc::make_mut(secrets.get_mut(service)?);
    let old = accounts.remove(account);
    if accounts.is_empty() {
        secrets.remove(service);
    }
    old
}

// Collect OS reads without holding the writer gate or retaining an unlocked
// session. A replaced envelope invalidates the entire inventory.
pub struct LegacyMigration {
    source: Arc<Envelope>,
    pending: Vec<(String, String, Secret)>,
}
impl LegacyMigration {
    pub fn begin() -> Result<Self> {
        Self::from_core(&MANAGER.read())
    }
    fn from_core<K: OsKekStore>(core: &VaultCore<K>) -> Result<Self> {
        core.session()?;
        let source = core.envelope.clone().ok_or(VaultError::Missing)?;
        Ok(Self {
            source,
            pending: Vec::new(),
        })
    }
    fn check<K: OsKekStore>(&self, core: &VaultCore<K>) -> Result<()> {
        core.session()?;
        if !core
            .envelope
            .as_ref()
            .is_some_and(|e| Arc::ptr_eq(e, &self.source))
        {
            return Err(VaultError::ConcurrentChange);
        }
        Ok(())
    }
    fn stage<K: OsKekStore>(
        &mut self,
        manager: &RwLock<VaultCore<K>>,
        target: crate::LegacyVaultTarget,
        raw: impl FnOnce(&str, &str, crate::LegacyReadMode) -> anyhow::Result<Option<Zeroizing<String>>>,
    ) -> Result<Option<Secret>> {
        let crate::LegacyVaultTarget {
            service,
            account,
            mode,
        } = target;
        {
            let core = manager.read();
            self.check(&core)?;
            let payload = &core.session()?.payload;
            if payload.tombstoned(&service, &account) {
                return Ok(None);
            }
            if let Some(found) = payload.secrets.get(&service).and_then(|m| m.get(&account)) {
                return Ok(Some(found.clone()));
            }
            if !core.legacy_enabled() {
                return Ok(None);
            }
        }
        let value = raw(&service, &account, mode)
            .map_err(|_| VaultError::OsKeychainUnavailable)?
            .map(Arc::new);
        if let Some(secret) = &value {
            self.pending.push((service, account, secret.clone()));
        }
        Ok(value)
    }
    fn collect(&mut self, target: crate::LegacyVaultTarget) -> Result<Option<Secret>> {
        self.stage(&MANAGER, target, |service, account, mode| {
            let store = crate::NativeSecretStore::new(service);
            match mode {
                crate::LegacyReadMode::Standard => store.get_os_raw(account),
                crate::LegacyReadMode::Text => store.get_preserving_text_os_raw(account),
                crate::LegacyReadMode::Multiline => store.get_preserving_multiline_os_raw(account),
            }
        })
    }
    pub fn inventory(
        &mut self,
        target: crate::LegacyVaultTarget,
    ) -> Result<Option<Zeroizing<String>>> {
        Ok(self.collect(target)?.map(|s| (*s).clone()))
    }
    pub fn finish(
        mut self,
        mut targets: Vec<crate::LegacyVaultTarget>,
    ) -> Result<VaultStatusSnapshot> {
        targets.sort_unstable();
        targets.dedup();
        for target in targets {
            self.collect(target)?;
        }
        self.commit(&MANAGER)
    }
    fn commit<K: OsKekStore>(self, manager: &RwLock<VaultCore<K>>) -> Result<VaultStatusSnapshot> {
        let _writer = WRITER.lock();
        let mut next = manager.read().clone();
        self.check(&next)?;
        if !next.legacy_enabled() {
            return Ok(next.snapshot());
        }
        let session = next.session_mut()?;
        for (service, account, value) in self.pending {
            let accounts = session.payload.secrets.entry(service).or_default();
            Arc::make_mut(accounts).entry(account).or_insert(value);
        }
        let result = next.disable_legacy_os_fallback();
        // A failed directory sync after rename still published the new envelope.
        if !next.legacy_enabled() {
            publish_core(manager, next);
        }
        result
    }
}

type VaultManager = VaultCore<SystemKeychain>;
pub(super) static MANAGER: LazyLock<RwLock<VaultManager>> =
    LazyLock::new(|| RwLock::new(VaultCore::new(SystemKeychain)));

// Writers always take this gate before MANAGER. OS prompts and password KDFs
// operate on an administrative snapshot, leaving status and cached reads available.
pub(super) static WRITER: parking_lot::Mutex<()> = parking_lot::Mutex::new(());

pub(super) fn publish_core<K>(manager: &RwLock<VaultCore<K>>, next: VaultCore<K>) {
    // Drop the old buffers only after releasing the publication lock.
    let old = std::mem::replace(&mut *manager.write(), next);
    drop(old);
}
fn administer<T>(work: impl FnOnce(&mut VaultManager) -> Result<T>) -> Result<T> {
    let _writer = WRITER.lock();
    let mut core = MANAGER.read().clone();
    let result = work(&mut core);
    publish_core(&MANAGER, core);
    result
}

pub fn initialize_for_settings(settings_path: &Path) -> Result<VaultBootstrapStatus> {
    let data_dir = settings_path.parent().unwrap_or(Path::new("."));
    let path = data_dir.join("security").join("vault.enc");
    let mut legacy = false;
    if !path.try_exists()? {
        legacy = settings_path.try_exists()?;
        for name in [
            "connections.json",
            "connections.db",
            "connections.enc",
            "audit.sqlite3",
            "cloud_sync.json",
        ] {
            legacy = legacy || data_dir.join(name).try_exists()?;
        }
    }
    initialize_default_vault(path, legacy)
}

pub fn initialize_default_vault(
    path: PathBuf,
    legacy_os_fallback: bool,
) -> Result<VaultBootstrapStatus> {
    let _writer = WRITER.lock();
    let mut core = VaultCore::new(SystemKeychain);
    core.path = Some(path.clone());
    publish_core(&MANAGER, core.clone());
    let result = core.initialize(path, legacy_os_fallback);
    publish_core(&MANAGER, core);
    result
}
pub fn create_password_vault(password: &str) -> Result<VaultStatusSnapshot> {
    administer(|core| core.create(Some(password)))
}
pub fn unlock_with_password(password: &str) -> Result<VaultStatusSnapshot> {
    administer(|core| core.unlock_with_password(password))
}
pub fn retry_os_unlock() -> Result<VaultStatusSnapshot> {
    administer(VaultManager::retry_os_unlock)
}
pub fn lock() {
    let _writer = WRITER.lock();
    let mut next = MANAGER.read().clone();
    next.lock();
    publish_core(&MANAGER, next);
}
pub fn enable_master_password(
    password: &str,
    keep_os_auto_unlock: bool,
) -> Result<VaultStatusSnapshot> {
    administer(|core| core.enable_master_password(password, keep_os_auto_unlock))
}
pub fn change_master_password(
    current_password: &str,
    new_password: &str,
) -> Result<VaultStatusSnapshot> {
    administer(|core| core.change_master_password(current_password, new_password))
}
pub fn set_os_auto_unlock(enabled: bool) -> Result<VaultStatusSnapshot> {
    administer(|core| core.set_os_auto_unlock(enabled))
}
pub fn remove_master_password() -> Result<VaultStatusSnapshot> {
    administer(VaultManager::remove_master_password)
}
pub fn disable_legacy_os_fallback() -> Result<VaultStatusSnapshot> {
    administer(VaultManager::disable_legacy_os_fallback)
}
pub fn status_snapshot() -> VaultStatusSnapshot {
    MANAGER.read().snapshot()
}
pub fn is_initialized() -> bool {
    MANAGER.read().initialized()
}
pub fn is_unlocked() -> bool {
    MANAGER.read().session.is_some()
}
pub fn is_password_only_unlocked() -> bool {
    let core = MANAGER.read();
    // Removing the OS slot does not authenticate an already OS-unlocked session.
    core.password_verified
        && core.session.is_some()
        && core.envelope.as_ref().is_some_and(|e| {
            e.header.slots.os_managed.is_none() && e.header.slots.password.is_some()
        })
}
pub fn legacy_os_fallback_enabled() -> bool {
    MANAGER.read().legacy_enabled()
}
pub fn get_secret(service: &str, account: &str) -> Result<Option<Zeroizing<String>>> {
    Ok(MANAGER.read().lookup(service, account)?.cloned())
}
pub fn store_secret(service: &str, account: &str, secret: &str) -> Result<()> {
    administer(|core| core.update_secret(service, account, Some(secret)))
}
pub fn delete_secret(service: &str, account: &str) -> Result<()> {
    administer(|core| core.update_secret(service, account, None))
}
pub fn secret_exists(service: &str, account: &str) -> Result<bool> {
    Ok(MANAGER.read().lookup(service, account)?.is_some())
}
