use crate::AuditError;
use base64::{Engine, engine::general_purpose::STANDARD};
use oxideterm_portable_runtime::{is_portable_mode, keystore};
use oxideterm_secret_store::NativeSecretStore;
use rand::{RngCore, rngs::OsRng};
use zeroize::Zeroizing;

const SERVICE: &str = "com.oxideterm.audit";

/// The caller serializes first-key creation with the database write transaction.
pub trait AuditKeyProvider {
    fn load(&self, id: &str) -> Result<Zeroizing<Vec<u8>>, AuditError>;
    fn create(&self, id: &str) -> Result<Zeroizing<Vec<u8>>, AuditError>;
}

pub struct PlatformAuditKeyProvider;

impl PlatformAuditKeyProvider {
    /// Inspect only the key ID; opening an AuditStore here would itself require the key.
    pub fn legacy_vault_target(
        path: &std::path::Path,
    ) -> Result<Option<oxideterm_secret_store::LegacyVaultTarget>, AuditError> {
        use rusqlite::{Connection, OpenFlags, OptionalExtension};
        if !path.try_exists().map_err(|_| AuditError::Storage)? {
            return Ok(None);
        }
        let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|_| AuditError::Storage)?;
        let id = db
            .query_row("SELECT key_id FROM audit_meta", [], |row| {
                row.get::<_, String>(0)
            })
            .optional()
            .map_err(|_| AuditError::Storage)?;
        Ok(id.map(|id| {
            oxideterm_secret_store::LegacyVaultTarget::new(
                SERVICE,
                id,
                oxideterm_secret_store::LegacyReadMode::Standard,
            )
        }))
    }
}

impl AuditKeyProvider for PlatformAuditKeyProvider {
    fn load(&self, id: &str) -> Result<Zeroizing<Vec<u8>>, AuditError> {
        let encoded = if is_portable_mode().map_err(|_| AuditError::KeyUnavailable)? {
            keystore::get_secret(SERVICE, id).map_err(|_| AuditError::KeyUnavailable)?
        } else {
            NativeSecretStore::new(SERVICE)
                .get(id)
                .map_err(|_| AuditError::KeyUnavailable)?
                .ok_or(AuditError::KeyUnavailable)?
        };
        let bytes = Zeroizing::new(
            STANDARD
                .decode(encoded.as_bytes())
                .map_err(|_| AuditError::KeyUnavailable)?,
        );
        if bytes.len() != 32 {
            return Err(AuditError::KeyUnavailable);
        }
        Ok(bytes)
    }

    fn create(&self, id: &str) -> Result<Zeroizing<Vec<u8>>, AuditError> {
        let mut key = Zeroizing::new(vec![0; 32]);
        OsRng
            .try_fill_bytes(&mut key)
            .map_err(|_| AuditError::KeyUnavailable)?;
        let encoded = Zeroizing::new(STANDARD.encode(&*key));
        if is_portable_mode().map_err(|_| AuditError::KeyUnavailable)? {
            keystore::store_secret(SERVICE, id, &encoded)
                .map_err(|_| AuditError::KeyUnavailable)?;
        } else {
            NativeSecretStore::new(SERVICE)
                .store(id, &encoded)
                .map_err(|_| AuditError::KeyUnavailable)?;
        }
        Ok(key)
    }
}
