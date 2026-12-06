// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use blake2::{
    Blake2bMac,
    digest::{KeyInit, Mac, consts::U32},
};
use poly1305::Poly1305;
use salsa20::{
    XSalsa20,
    cipher::{KeyIvInit, StreamCipher},
};
use std::{fmt, io};
use subtle::ConstantTimeEq;
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

use crate::proto::malformed;

pub const CLIENT_SERVER_NONCE_MSB: u8 = 0;
pub const SERVER_CLIENT_NONCE_MSB: u8 = 1;
pub const AUTH_CHALLENGE_BYTES: usize = 32;
pub const EPOCH_SALT_BYTES: usize = 32;
pub(crate) const TAG_BYTES: usize = 16;

#[derive(ZeroizeOnDrop)]
pub struct EtCrypto {
    base_key: Zeroizing<[u8; 32]>,
    key: Zeroizing<[u8; 32]>,
    nonce: [u8; 24],
    nonce_msb: u8,
}

impl fmt::Debug for EtCrypto {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("EtCrypto([REDACTED])")
    }
}

impl EtCrypto {
    pub fn new(key: &[u8; 32], nonce_msb: u8) -> Self {
        Self {
            base_key: Zeroizing::new(*key),
            key: Zeroizing::new(*key),
            nonce: initial_nonce(nonce_msb),
            nonce_msb,
        }
    }

    pub fn rekey(&mut self, salt: &[u8; EPOCH_SALT_BYTES]) {
        self.key.zeroize();
        self.key = keyed_hash(&self.base_key, salt);
        self.nonce = initial_nonce(self.nonce_msb);
    }

    pub fn encrypt(&mut self, plaintext: &[u8]) -> Vec<u8> {
        increment_nonce(&mut self.nonce);
        let (mut cipher, auth) = self.secretbox(&self.nonce);
        let mut ciphertext = Zeroizing::new(Vec::with_capacity(TAG_BYTES + plaintext.len()));
        ciphertext.resize(TAG_BYTES, 0);
        ciphertext.extend_from_slice(plaintext);
        cipher.apply_keystream(&mut ciphertext[TAG_BYTES..]);
        let tag = auth.compute_unpadded(&ciphertext[TAG_BYTES..]);
        ciphertext[..TAG_BYTES].copy_from_slice(&tag);
        std::mem::take(&mut *ciphertext)
    }

    pub fn decrypt(&mut self, ciphertext: &[u8]) -> io::Result<Zeroizing<Vec<u8>>> {
        let (tag, body) = ciphertext
            .split_at_checked(TAG_BYTES)
            .ok_or_else(malformed)?;
        let mut nonce = self.nonce;
        increment_nonce(&mut nonce);
        let (mut cipher, auth) = self.secretbox(&nonce);
        if !bool::from(auth.compute_unpadded(body).as_slice().ct_eq(tag)) {
            return Err(malformed());
        }
        let mut plaintext = Zeroizing::new(body.to_vec());
        cipher.apply_keystream(&mut plaintext);
        self.nonce = nonce;
        Ok(plaintext)
    }

    fn secretbox(&self, nonce: &[u8; 24]) -> (XSalsa20, Poly1305) {
        let mut cipher = XSalsa20::new((&*self.key).into(), nonce.into());
        // NaCl uses bytes 0..32 for Poly1305, then encrypts starting at byte 32.
        let mut one_time_key = Zeroizing::new([0u8; 32]);
        cipher.apply_keystream(&mut *one_time_key);
        let auth = Poly1305::new((&*one_time_key).into());
        (cipher, auth)
    }
}

fn initial_nonce(msb: u8) -> [u8; 24] {
    let mut nonce = [0u8; 24];
    nonce[23] = msb;
    nonce
}

fn increment_nonce(nonce: &mut [u8; 24]) {
    for byte in nonce {
        *byte = byte.wrapping_add(1);
        if *byte != 0 {
            break;
        }
    }
}

fn keyed_hash(key: &[u8; 32], message: &[u8]) -> Zeroizing<[u8; 32]> {
    let mut hash =
        <Blake2bMac<U32> as KeyInit>::new_from_slice(key).expect("valid BLAKE2b key length");
    Mac::update(&mut hash, message);
    let mut output = Mac::finalize(hash).into_bytes();
    let mut result = Zeroizing::new([0; 32]);
    result.copy_from_slice(&output);
    output.as_mut_slice().zeroize();
    result
}

pub fn connection_proof(
    key: &[u8; 32],
    client_id: &str,
    version: i32,
    challenge: &[u8; AUTH_CHALLENGE_BYTES],
    reset_intent: bool,
) -> Zeroizing<[u8; 32]> {
    let mut message = Zeroizing::new(Vec::with_capacity(128 + client_id.len()));
    use std::io::Write as _;
    write!(
        message,
        "EternalTerminal connect auth v2\0{version}\0{}\0{client_id}\0{}\0",
        client_id.len(),
        challenge.len()
    )
    .expect("writing to a vector");
    message.extend_from_slice(challenge);
    message.extend_from_slice(if reset_intent { b"\x001" } else { b"\x000" });
    keyed_hash(key, &message)
}

pub fn verify_reset_decision_proof(
    proof: &[u8],
    key: &[u8; 32],
    client_id: &str,
    version: i32,
    challenge: &[u8; AUTH_CHALLENGE_BYTES],
    status: i32,
    reset_required: bool,
    salt: &[u8],
) -> bool {
    if proof.len() != 32 || salt.len() != if reset_required { EPOCH_SALT_BYTES } else { 0 } {
        return false;
    }
    let mut message = Zeroizing::new(Vec::with_capacity(160 + client_id.len()));
    use std::io::Write as _;
    write!(
        message,
        "EternalTerminal reset decision v3\0{version}\0{client_id}\0{}\0",
        challenge.len()
    )
    .expect("writing to a vector");
    message.extend_from_slice(challenge);
    write!(
        message,
        "\0{status}\0{}\0{}\0",
        u8::from(reset_required),
        salt.len()
    )
    .expect("writing to a vector");
    message.extend_from_slice(salt);
    bool::from(keyed_hash(key, &message).as_slice().ct_eq(proof))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secretbox_matches_libsodium_and_rejects_without_consuming_nonce() {
        let key = b"0123456789abcdefghijklmnopqrstuv";
        let plaintext = b"hello ET v6\x00\xff";
        let ciphertext = [
            0x01, 0xe6, 0x3b, 0x74, 0x38, 0x67, 0xaa, 0xf2, 0x3e, 0xbf, 0x14, 0xce, 0xc3, 0x38,
            0xe5, 0xac, 0x37, 0xc9, 0xf7, 0x9b, 0x20, 0x3b, 0xd3, 0x57, 0xe5, 0x22, 0x8d, 0x60,
            0x01,
        ];
        let mut sender = EtCrypto::new(key, CLIENT_SERVER_NONCE_MSB);
        let mut receiver = EtCrypto::new(key, CLIENT_SERVER_NONCE_MSB);
        assert_eq!(sender.encrypt(plaintext), ciphertext);
        let mut invalid = ciphertext;
        invalid[23] ^= 1;
        assert_eq!(
            receiver.decrypt(&invalid).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        assert_eq!(receiver.decrypt(&ciphertext).unwrap().as_slice(), plaintext);

        let mut reverse = EtCrypto::new(key, SERVER_CLIENT_NONCE_MSB);
        reverse.encrypt(b"prior epoch");
        reverse.rekey(&std::array::from_fn(|i| 32 + i as u8));
        assert_eq!(
            reverse.encrypt(plaintext),
            [
                0xf6, 0xf1, 0xf7, 0xb0, 0x65, 0xaf, 0xfc, 0x39, 0xdc, 0xda, 0x54, 0xa3, 0x2e, 0xd1,
                0x3a, 0xa4, 0xe7, 0x9c, 0x7f, 0x39, 0x2f, 0x66, 0x6a, 0x7f, 0xbf, 0xfa, 0x23, 0x3e,
                0x2d
            ]
        );
    }

    #[test]
    fn connection_proofs_bind_challenge_status_and_reset_salt() {
        // Expected digests were generated independently with keyed BLAKE2b-256.
        let key = b"0123456789abcdefghijklmnopqrstuv";
        let id = "EtClient12345678";
        let challenge = std::array::from_fn(|i| i as u8);
        let mut salt = std::array::from_fn::<_, 32, _>(|i| 32 + i as u8);
        assert_eq!(
            *connection_proof(key, id, 6, &challenge, false),
            [
                0xb5, 0xd5, 0x6c, 0xdd, 0xba, 0xdf, 0x00, 0xd7, 0xd0, 0xc9, 0xc1, 0xcd, 0x14, 0xea,
                0xc3, 0x3e, 0xa8, 0x7a, 0xed, 0x05, 0xed, 0x10, 0x17, 0xec, 0x6c, 0x41, 0x7f, 0x0e,
                0x1e, 0x0c, 0xa6, 0x55
            ]
        );
        let proof = [
            0x6d, 0x9b, 0xd8, 0x07, 0x29, 0xca, 0xbe, 0x93, 0x6d, 0x5e, 0x92, 0x8d, 0xf7, 0x27,
            0x31, 0x11, 0xe4, 0x45, 0x3e, 0xdd, 0x01, 0x22, 0xea, 0x1a, 0x46, 0x4a, 0xe9, 0x65,
            0x55, 0x05, 0xaf, 0x07,
        ];
        assert!(verify_reset_decision_proof(
            &proof, key, id, 6, &challenge, 2, true, &salt
        ));
        assert!(!verify_reset_decision_proof(
            &proof, key, id, 6, &challenge, 1, true, &salt
        ));
        salt[31] ^= 1;
        assert!(!verify_reset_decision_proof(
            &proof, key, id, 6, &challenge, 2, true, &salt
        ));
    }
}
