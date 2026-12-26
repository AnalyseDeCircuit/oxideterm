use argon2::{Algorithm, Argon2, Block, Params, Version};
use base64::{Engine, engine::general_purpose::STANDARD};
use chacha20poly1305::{ChaCha20Poly1305, KeyInit, aead::AeadInPlace};
use rand::{RngCore, rngs::OsRng};
use zeroize::Zeroizing;

use super::{
    VaultError,
    format::{Envelope, Header, OsManagedSlot, PasswordSlot, Payload, VERSION, decode},
};

pub(super) type Key = Zeroizing<[u8; 32]>;

pub(super) fn random_key() -> Result<Key, VaultError> {
    let mut key = Key::default();
    OsRng
        .try_fill_bytes(&mut key[..])
        .map_err(|_| VaultError::Crypto)?;
    Ok(key)
}

fn seal(key: &Key, aad: &[u8], bytes: &mut Vec<u8>) -> Result<String, VaultError> {
    let mut nonce = [0u8; 12];
    OsRng
        .try_fill_bytes(&mut nonce)
        .map_err(|_| VaultError::Crypto)?;
    ChaCha20Poly1305::new((&**key).into())
        .encrypt_in_place((&nonce).into(), aad, bytes)
        .map_err(|_| VaultError::Crypto)?;
    Ok(STANDARD.encode(nonce))
}

fn open(
    key: &Key,
    aad: &[u8],
    nonce: &str,
    mut bytes: Zeroizing<Vec<u8>>,
    auth_error: VaultError,
) -> Result<Zeroizing<Vec<u8>>, VaultError> {
    let nonce = decode::<12>(nonce)?;
    ChaCha20Poly1305::new((&**key).into())
        .decrypt_in_place((&nonce).into(), aad, &mut *bytes)
        .map_err(|_| auth_error)?;
    Ok(bytes)
}

pub(super) fn wrap_key(dek: &Key, kek: &Key, id: &str) -> Result<OsManagedSlot, VaultError> {
    let mut bytes = Zeroizing::new(dek.to_vec());
    let nonce = seal(kek, id.as_bytes(), &mut bytes)?;
    Ok(OsManagedSlot {
        nonce,
        wrapped_dek: STANDARD.encode(&*bytes),
    })
}

pub(super) fn unwrap_key(
    slot: &OsManagedSlot,
    kek: &Key,
    id: &str,
    auth_error: VaultError,
) -> Result<Key, VaultError> {
    let bytes = open(
        kek,
        id.as_bytes(),
        &slot.nonce,
        Zeroizing::new(
            STANDARD
                .decode(&slot.wrapped_dek)
                .map_err(|_| VaultError::Corrupted)?,
        ),
        auth_error,
    )?;
    let mut dek = Key::default();
    if bytes.len() != dek.len() {
        return Err(VaultError::Corrupted);
    }
    dek.copy_from_slice(&bytes);
    Ok(dek)
}

fn password_key(password: &str, salt: &[u8; 32]) -> Result<Key, VaultError> {
    let params = Params::new(262_144, 4, 4, Some(32)).map_err(|_| VaultError::Crypto)?;
    let mut memory = Zeroizing::new(vec![Block::default(); params.block_count()]);
    let mut key = Key::default();
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into_with_memory(password.as_bytes(), salt, &mut key[..], &mut *memory)
        .map_err(|_| VaultError::Crypto)?;
    Ok(key)
}

pub(super) fn password_slot(
    password: &str,
    dek: &Key,
    id: &str,
) -> Result<PasswordSlot, VaultError> {
    if password.is_empty() {
        return Err(VaultError::EmptyPassword);
    }
    let salt = random_key()?;
    let kek = password_key(password, &salt)?;
    Ok(PasswordSlot {
        kdf_version: VERSION,
        salt: STANDARD.encode(&*salt),
        wrapped: wrap_key(dek, &kek, id)?,
    })
}

pub(super) fn password_dek(
    password: &str,
    slot: &PasswordSlot,
    id: &str,
) -> Result<Key, VaultError> {
    let kek = password_key(password, &decode(&slot.salt)?)?;
    unwrap_key(&slot.wrapped, &kek, id, VaultError::InvalidPassword)
}

pub(super) fn encrypt(
    header: Header,
    dek: &Key,
    payload: &Payload,
) -> Result<Envelope, VaultError> {
    header.slots.mode()?;
    // Reserve once: Vec growth during serialization would leave an unwiped copy
    // in the allocator. Five bytes covers any MessagePack map or string prefix.
    let capacity = 15
        + payload
            .secrets
            .iter()
            .map(|(service, accounts)| {
                service.len()
                    + 10
                    + accounts
                        .iter()
                        .map(|(account, secret)| account.len() + secret.len() + 10)
                        .sum::<usize>()
            })
            .sum::<usize>()
        + payload
            .legacy_tombstones
            .iter()
            .map(|(service, accounts)| {
                service.len()
                    + 10
                    + accounts
                        .iter()
                        .map(|account| account.len() + 5)
                        .sum::<usize>()
            })
            .sum::<usize>();
    let mut bytes = Zeroizing::new(Vec::with_capacity(capacity + 16));
    rmp_serde::encode::write(&mut *bytes, payload).map_err(|_| VaultError::Crypto)?;
    let payload_nonce = seal(dek, &serde_json::to_vec(&header)?, &mut bytes)?;
    Ok(Envelope {
        header,
        payload_nonce,
        payload_ciphertext: std::mem::take(&mut *bytes),
    })
}

pub(super) fn decrypt(env: &Envelope, dek: &Key) -> Result<Payload, VaultError> {
    let bytes = open(
        dek,
        &serde_json::to_vec(&env.header)?,
        &env.payload_nonce,
        Zeroizing::new(env.payload_ciphertext.clone()),
        VaultError::Corrupted,
    )?;
    rmp_serde::from_slice(&bytes).map_err(|_| VaultError::Corrupted)
}
