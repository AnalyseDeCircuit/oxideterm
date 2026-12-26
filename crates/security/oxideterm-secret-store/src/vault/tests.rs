use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    fs,
};

use super::*;
use crate::NativeSecretStore;
use tempfile::tempdir;

#[derive(Default)]
struct MemoryKeychain {
    keys: RefCell<BTreeMap<String, Key>>,
    unavailable: Cell<bool>,
    bad_readback: Cell<bool>,
}

impl OsKekStore for MemoryKeychain {
    fn put(&self, id: &str, key: &Key) -> Result<()> {
        if self.unavailable.get() {
            return Err(VaultError::OsKeychainUnavailable);
        }
        self.keys.borrow_mut().insert(id.into(), key.clone());
        Ok(())
    }
    fn get(&self, id: &str) -> Result<Key> {
        if self.unavailable.get() {
            return Err(VaultError::OsKeychainUnavailable);
        }
        if self.bad_readback.get() {
            return Ok(Key::default());
        }
        self.keys
            .borrow()
            .get(id)
            .cloned()
            .ok_or(VaultError::OsKeychainUnavailable)
    }
    fn delete(&self, id: &str) {
        self.keys.borrow_mut().remove(id);
    }
}

#[test]
fn os_slot_reopens_private_vault_without_replacing_an_unavailable_key() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("profile/vault.enc");
    let mut core = VaultCore::new(MemoryKeychain::default());
    assert_eq!(
        core.initialize(path.clone(), false).unwrap(),
        VaultBootstrapStatus::Ready
    );
    let initial_nonce = storage::read(&path).unwrap().payload_nonce;
    let (account, secret) = ("fixture-account", "fixture-private-value");
    core.update_secret("ssh", account, Some(secret)).unwrap();
    let stored = fs::read_to_string(&path).unwrap();
    core.update_secret("ssh", account, Some(secret)).unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), stored);
    assert_ne!(storage::read(&path).unwrap().payload_nonce, initial_nonce);
    assert!(!stored.contains(account) && !stored.contains(secret));
    let debug = format!("{:?}", core.session().unwrap());
    assert!(debug.contains("<redacted>") && !debug.contains(account) && !debug.contains(secret));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(
            fs::metadata(path.parent().unwrap())
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o700
        );
    }
    core.lock();
    let error = core.lookup("ssh", account).unwrap_err();
    assert_eq!(error.to_string(), "local credential vault is locked");
    core.os.unavailable.set(true);
    assert_eq!(
        core.initialize(path.clone(), true).unwrap(),
        VaultBootstrapStatus::OsKeychainUnavailable
    );
    assert!(matches!(
        core.create(Some("unused")),
        Err(VaultError::AlreadyExists)
    ));
    assert_eq!(fs::read_to_string(&path).unwrap(), stored);
    core.os.unavailable.set(false);
    let reopened = core.retry_os_unlock().unwrap();
    assert_eq!(reopened.unlock_mode, Some(VaultUnlockMode::OsManagedOnly));
    assert!(!reopened.legacy_os_fallback);
    let mut stale = core.clone();
    core.update_secret("ssh", "other", Some("newer")).unwrap();
    assert!(matches!(
        stale.update_secret("ssh", account, Some(secret)),
        Err(VaultError::ConcurrentChange)
    ));
    assert_eq!(
        core.lookup("ssh", account).unwrap().map(|s| s.as_str()),
        Some(secret)
    );
}

#[test]
fn failed_keychain_readback_allows_password_setup_and_locked_routing_fails_closed() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("vault.enc");
    let manager = RwLock::new(VaultCore::new(MemoryKeychain::default()));
    let native = NativeSecretStore::new("ssh");
    let mut core = manager.write();
    core.os.bad_readback.set(true);
    assert_eq!(
        core.initialize(path.clone(), true).unwrap(),
        VaultBootstrapStatus::NeedsPasswordSetup
    );
    assert!(!path.exists() && core.os.keys.borrow().is_empty());
    assert!(matches!(
        core.create(Some("")),
        Err(VaultError::EmptyPassword)
    ));
    let created = core.create(Some("fixture-password")).unwrap();
    assert_eq!(created.unlock_mode, Some(VaultUnlockMode::PasswordOnly));
    core.update_secret("ssh", "one", Some("exact\ntext\n"))
        .unwrap();
    core.update_secret("ssh", "two", Some("discard")).unwrap();
    core.update_secret("ssh", "two", None).unwrap();
    core.lock();
    drop(core);
    let error = native
        .read_with(&manager, "one", || panic!("locked vault accessed the OS"))
        .unwrap_err();
    assert_eq!(error.to_string(), "local credential vault is locked");
    let raw = NativeSecretStore::os_only("portable")
        .read_with(&manager, "one", || {
            Ok(Some(Zeroizing::new("os token".into())))
        })
        .unwrap();
    assert_eq!(raw.as_ref().map(|v| v.as_str()), Some("os token"));
    let mut core = manager.write();
    assert_eq!(
        core.initialize(path, false).unwrap(),
        VaultBootstrapStatus::Locked
    );
    let error = core.unlock_with_password("wrong-fixture").unwrap_err();
    assert!(matches!(error, VaultError::InvalidPassword));
    assert!(!format!("{error:?}: {error}").contains("wrong-fixture"));
    assert_eq!(
        core.unlock_with_password("fixture-password")
            .unwrap()
            .secret_count,
        1
    );
    assert_eq!(
        core.lookup("ssh", "one").unwrap().map(|s| s.as_str()),
        Some("exact\ntext\n")
    );
    assert!(core.lookup("ssh", "two").unwrap().is_none());
}

#[test]
fn slot_changes_keep_a_verified_unlock_method_and_the_original_secrets() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("vault.enc");
    let mut core = VaultCore::new(MemoryKeychain::default());
    core.initialize(path.clone(), false).unwrap();
    core.update_secret("api", "account", Some("original"))
        .unwrap();
    assert!(matches!(
        core.set_os_auto_unlock(false),
        Err(VaultError::InvalidOperation(_))
    ));
    assert_eq!(
        core.enable_master_password("first", false)
            .unwrap()
            .unlock_mode,
        Some(VaultUnlockMode::PasswordOnly)
    );
    assert!(core.os.keys.borrow().is_empty());
    let password_only = fs::read(&path).unwrap();
    core.os.unavailable.set(true);
    assert!(matches!(
        core.remove_master_password(),
        Err(VaultError::OsKeychainUnavailable)
    ));
    assert_eq!(fs::read(&path).unwrap(), password_only);
    core.os.unavailable.set(false);
    assert_eq!(
        core.set_os_auto_unlock(true).unwrap().unlock_mode,
        Some(VaultUnlockMode::PasswordWithOsAutoUnlock)
    );
    core.lock();
    assert_eq!(core.retry_os_unlock().unwrap().secret_count, 1);
    core.os.unavailable.set(true);
    assert_eq!(
        core.initialize(path.clone(), false).unwrap(),
        VaultBootstrapStatus::Locked
    );
    core.unlock_with_password("first").unwrap();
    assert!(matches!(
        core.change_master_password("wrong", "second"),
        Err(VaultError::InvalidPassword)
    ));
    core.change_master_password("first", "second").unwrap();
    core.lock();
    assert!(matches!(
        core.unlock_with_password("first"),
        Err(VaultError::InvalidPassword)
    ));
    core.unlock_with_password("second").unwrap();
    assert!(matches!(
        core.remove_master_password(),
        Err(VaultError::OsKeychainUnavailable)
    ));
    core.os.unavailable.set(false);
    assert_eq!(
        core.remove_master_password().unwrap().unlock_mode,
        Some(VaultUnlockMode::OsManagedOnly)
    );
    assert_eq!(
        core.initialize(path, false).unwrap(),
        VaultBootstrapStatus::Ready
    );
    assert_eq!(
        core.lookup("api", "account").unwrap().map(|s| s.as_str()),
        Some("original")
    );
}

#[test]
fn legacy_reads_migrate_exact_text_and_respect_delete_and_opt_out() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("vault.enc");
    let manager = RwLock::new(VaultCore::new(MemoryKeychain::default()));
    let native = NativeSecretStore::new("keys");
    let legacy = RefCell::new(Some(Zeroizing::new("legacy\nkey\n".to_owned())));
    let read = || Ok(legacy.borrow().clone());
    // Before configuration the same public-store route serves raw OS data.
    assert_eq!(
        native
            .read_with(&manager, "a", read)
            .unwrap()
            .as_ref()
            .map(|s| s.as_str()),
        Some("legacy\nkey\n")
    );
    manager.write().initialize(path.clone(), true).unwrap();
    assert!(
        exists_through(&manager, "keys", "a", false, || Ok(legacy
            .borrow()
            .is_some()))
        .unwrap()
    );
    assert_eq!(
        native
            .read_with(&manager, "a", read)
            .unwrap()
            .as_ref()
            .map(|s| s.as_str()),
        Some("legacy\nkey\n")
    );
    assert!(legacy.borrow().is_some());
    manager.write().initialize(path.clone(), false).unwrap();
    assert_eq!(
        native
            .read_with(&manager, "a", || panic!("expected migrated vault value"))
            .unwrap()
            .as_ref()
            .map(|s| s.as_str()),
        Some("legacy\nkey\n")
    );
    assert!(
        native
            .read_with(&manager, "b", || anyhow::bail!("offline"))
            .unwrap()
            .is_none()
    );
    assert!(!exists_through(&manager, "keys", "b", false, || anyhow::bail!("offline")).unwrap());
    let migrate = |id: &str, raw| {
        read_through(&manager, "keys", id, ReadPurpose::Migrate, raw).map(|(_, migrated)| migrated)
    };
    let no_lookup =
        || -> anyhow::Result<Option<Zeroizing<String>>> { panic!("unexpected OS lookup") };
    assert!(!migrate("a", no_lookup as fn() -> _).unwrap());
    assert!(matches!(
        migrate("b", || anyhow::bail!("offline"))
            .unwrap_err()
            .downcast_ref::<VaultError>(),
        Some(VaultError::OsKeychainUnavailable)
    ));
    assert!(manager.read().legacy_enabled());
    assert!(!migrate("absent", || Ok(None)).unwrap());
    assert!(migrate("b", || Ok(Some(Zeroizing::new("other".into())))).unwrap());
    delete_through(&manager, "keys", "a", || anyhow::bail!("offline")).unwrap();
    for reopened in [false, true] {
        if reopened {
            manager.write().lock();
            manager.write().initialize(path.clone(), true).unwrap();
        }
        assert!(
            native
                .read_with(&manager, "a", no_lookup)
                .unwrap()
                .is_none()
        );
        assert!(
            !exists_through(&manager, "keys", "a", false, || panic!(
                "deleted account inspected"
            ))
            .unwrap()
        );
        assert!(!migrate("a", no_lookup).unwrap());
        assert!(!migrate("b", no_lookup).unwrap());
    }
    manager
        .write()
        .update_secret("keys", "a", Some("replacement"))
        .unwrap();
    manager.write().initialize(path.clone(), true).unwrap();
    assert!(
        !manager
            .read()
            .session()
            .unwrap()
            .payload
            .tombstoned("keys", "a")
    );
    assert_eq!(
        native
            .read_with(&manager, "a", no_lookup)
            .unwrap()
            .unwrap()
            .as_str(),
        "replacement"
    );
    // A deletion while an OS read is pending wins even when that read returns a value.
    assert!(
        native
            .read_with(&manager, "unused", || {
                manager
                    .try_write()
                    .expect("keychain callback held the manager lock")
                    .update_secret("keys", "unused", None)?;
                read()
            })
            .unwrap()
            .is_none()
    );
    manager.write().disable_legacy_os_fallback().unwrap();
    manager.write().initialize(path, true).unwrap();
    assert!(
        manager
            .read()
            .session()
            .unwrap()
            .payload
            .legacy_tombstones
            .is_empty()
    );
    assert!(
        native
            .read_with(&manager, "unused", || panic!("fallback was disabled"))
            .unwrap()
            .is_none()
    );
}

#[test]
fn legacy_batch_publishes_only_after_all_reads_and_rejects_stale_inventory() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("vault.enc");
    let manager = RwLock::new(VaultCore::new(MemoryKeychain::default()));
    manager.write().initialize(path.clone(), true).unwrap();
    let target = |account: &str| {
        crate::LegacyVaultTarget::new("keys", account.into(), crate::LegacyReadMode::Text)
    };
    let start = || {
        let mut batch = LegacyMigration::from_core(&manager.read()).unwrap();
        batch
            .stage(&manager, target("inventory"), |_, _, _| {
                Ok(Some(Zeroizing::new("first".into())))
            })
            .unwrap();
        batch
    };

    let before = fs::read(&path).unwrap();
    let mut failed = start();
    assert!(matches!(
        failed.stage(&manager, target("first"), |_, _, _| anyhow::bail!(
            "read failed"
        )),
        Err(VaultError::OsKeychainUnavailable)
    ));
    drop(failed);
    assert_eq!(fs::read(&path).unwrap(), before);
    assert!(
        manager
            .read()
            .lookup("keys", "inventory")
            .unwrap()
            .is_none()
    );
    assert!(manager.read().legacy_enabled());

    let stale = start();
    manager
        .write()
        .update_secret("keys", "other", Some("current"))
        .unwrap();
    assert!(matches!(
        stale.commit(&manager),
        Err(VaultError::ConcurrentChange)
    ));
    assert!(manager.read().legacy_enabled());

    let mut batch = start();
    batch
        .stage(&manager, target("first"), |_, _, _| {
            Ok(Some(Zeroizing::new("line\n".into())))
        })
        .unwrap();
    batch.commit(&manager).unwrap();
    let mut core = manager.write();
    core.initialize(path, true).unwrap();
    assert!(!core.legacy_enabled());
    for (account, expected) in [
        ("inventory", "first"),
        ("first", "line\n"),
        ("other", "current"),
    ] {
        assert_eq!(
            core.lookup("keys", account).unwrap().map(|v| v.as_str()),
            Some(expected)
        );
    }
}

#[test]
fn corrupted_or_slotless_envelopes_never_bootstrap_a_replacement() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("vault.enc");
    let mut core = VaultCore::new(MemoryKeychain::default());
    core.initialize(path.clone(), false).unwrap();
    let original: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    let mut slotless = original.clone();
    slotless["slots"]["os_managed"] = serde_json::Value::Null;
    let mut tampered = original.clone();
    tampered["legacy_os_fallback"] = true.into();
    let mut bad_nonce = original;
    bad_nonce["slots"]["os_managed"]["nonce"] = "short".into();
    for bytes in [
        b"not JSON".to_vec(),
        serde_json::to_vec(&slotless).unwrap(),
        serde_json::to_vec(&tampered).unwrap(),
        serde_json::to_vec(&bad_nonce).unwrap(),
    ] {
        fs::write(&path, &bytes).unwrap();
        assert!(matches!(
            core.initialize(path.clone(), false),
            Err(VaultError::Corrupted)
        ));
        assert!(matches!(
            core.lookup("svc", "account"),
            Err(VaultError::Locked)
        ));
        assert_eq!(fs::read(&path).unwrap(), bytes);
    }
}
