use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    sync::Arc,
};

use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use uuid::Uuid;
use zeroize::Zeroizing;

use super::{VaultError, VaultUnlockMode};

pub(super) type Secret = Arc<Zeroizing<String>>;
pub(super) type Secrets = BTreeMap<String, Arc<BTreeMap<String, Secret>>>;

#[derive(Clone, Default, Serialize, Deserialize)]
pub(super) struct Payload {
    pub secrets: Secrets,
    #[serde(default)]
    pub legacy_tombstones: BTreeMap<String, BTreeSet<String>>,
}

impl fmt::Debug for Payload {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Payload").finish_non_exhaustive()
    }
}

impl Payload {
    pub fn tombstoned(&self, service: &str, account: &str) -> bool {
        self.legacy_tombstones
            .get(service)
            .is_some_and(|accounts| accounts.contains(account))
    }

    pub fn set_tombstone(&mut self, service: &str, account: &str, deleted: bool) {
        if deleted {
            self.legacy_tombstones
                .entry(service.into())
                .or_default()
                .insert(account.into());
        } else if let Some(accounts) = self.legacy_tombstones.get_mut(service) {
            accounts.remove(account);
            if accounts.is_empty() {
                self.legacy_tombstones.remove(service);
            }
        }
    }
}
pub(super) const VERSION: u32 = 1;
const FORMAT: &str = "oxideterm.vault";

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct OsManagedSlot {
    pub nonce: String,
    pub wrapped_dek: String,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct PasswordSlot {
    pub kdf_version: u32,
    pub salt: String,
    #[serde(flatten)]
    pub wrapped: OsManagedSlot,
}

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub(super) struct VaultSlots {
    pub os_managed: Option<OsManagedSlot>,
    pub password: Option<PasswordSlot>,
}

impl VaultSlots {
    pub fn mode(&self) -> Result<VaultUnlockMode, VaultError> {
        match (self.os_managed.is_some(), self.password.is_some()) {
            (true, true) => Ok(VaultUnlockMode::PasswordWithOsAutoUnlock),
            (true, false) => Ok(VaultUnlockMode::OsManagedOnly),
            (false, true) => Ok(VaultUnlockMode::PasswordOnly),
            (false, false) => Err(VaultError::Corrupted),
        }
    }
}

// The typed header is also the payload's associated data. In particular, editing
// the cleartext fallback flag must not re-enable access to legacy credentials.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct Header {
    format: String,
    version: u32,
    pub vault_id: String,
    pub legacy_os_fallback: bool,
    pub slots: VaultSlots,
}

impl Header {
    pub fn new(legacy_os_fallback: bool) -> Self {
        Self {
            format: FORMAT.into(),
            version: VERSION,
            vault_id: Uuid::new_v4().to_string(),
            legacy_os_fallback,
            slots: VaultSlots::default(),
        }
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct Envelope {
    #[serde(flatten)]
    pub header: Header,
    pub payload_nonce: String,
    #[serde(with = "ciphertext")]
    pub payload_ciphertext: Vec<u8>,
}

pub(super) fn decode<const N: usize>(text: &str) -> Result<[u8; N], VaultError> {
    let mut bytes = [0; N];
    match STANDARD.decode_slice(text, &mut bytes) {
        Ok(len) if len == N => Ok(bytes),
        _ => Err(VaultError::Corrupted),
    }
}

// The on-disk field remains a Base64 string. Keep the validated bytes for
// unlock, and let JSON stream the encoded representation during publication.
mod ciphertext {
    use super::*;
    pub fn serialize<S: serde::Serializer>(bytes: &[u8], serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(&base64::display::Base64Display::new(bytes, &STANDARD))
    }
    pub fn deserialize<'de, D: serde::Deserializer<'de>>(de: D) -> Result<Vec<u8>, D::Error> {
        #[derive(Deserialize)]
        struct Encoded<'a>(#[serde(borrow)] std::borrow::Cow<'a, str>);
        let Encoded(encoded) = Encoded::deserialize(de)?;
        STANDARD
            .decode(encoded.as_bytes())
            .map_err(serde::de::Error::custom)
    }
}
impl Envelope {
    pub fn validate(&self) -> Result<(), VaultError> {
        let header = &self.header;
        if header.format != FORMAT {
            return Err(VaultError::Corrupted);
        }
        if header.version != VERSION {
            return Err(VaultError::UnsupportedVersion(header.version));
        }
        if !Uuid::parse_str(&header.vault_id).is_ok_and(|id| id.get_version_num() == 4) {
            return Err(VaultError::Corrupted);
        }
        header.slots.mode()?;
        if let Some(slot) = &header.slots.password {
            if slot.kdf_version != VERSION {
                return Err(VaultError::UnsupportedVersion(slot.kdf_version));
            }
            decode::<32>(&slot.salt)?;
        }
        for slot in header
            .slots
            .os_managed
            .iter()
            .chain(header.slots.password.iter().map(|p| &p.wrapped))
        {
            decode::<12>(&slot.nonce)?;
            decode::<48>(&slot.wrapped_dek)?;
        }
        decode::<12>(&self.payload_nonce)?;
        if self.payload_ciphertext.len() < 16 {
            return Err(VaultError::Corrupted);
        }
        Ok(())
    }
}
