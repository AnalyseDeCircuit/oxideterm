// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use base64::Engine as _;
use minisign_verify::{Error as MinisignError, PublicKey, Signature};
use sha2::{Digest, Sha256};
use tokio::io::AsyncReadExt as _;

use crate::NativeUpdateError;

pub const OXIDETERM_UPDATER_PUBKEY: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IDM2RTE5RDY5OTJCNTdFQkIKUldTN2ZyV1NhWjNoTnJFZ3p6T2s0WEtNaTVTWUhpUW1LdnRjTlpEaGZsTTAzaTJOSll1bVhPem4K";

const VERIFY_STREAM_BUFFER_BYTES: usize = 64 * 1024;

/// Streams the downloaded package through Minisign and SHA-256 verification so
/// multi-hundred-megabyte installers do not allocate a full in-memory copy.
/// Falls back to full-buffer verification only for legacy non-prehashed signatures.
pub async fn verify_minisign_signature_and_sha256_file(
    path: &Path,
    expected_size: Option<u64>,
    release_signature: &str,
    cancel: &Arc<AtomicBool>,
) -> Result<(u64, String), NativeUpdateError> {
    let (public_key, signature) = decode_key_and_signature(release_signature)?;

    match public_key.verify_stream(&signature) {
        Ok(mut verifier) => {
            let mut file = tokio::fs::File::open(path).await.map_err(|error| {
                NativeUpdateError::State(format!("open downloaded package failed: {error}"))
            })?;
            let mut buffer = vec![0u8; VERIFY_STREAM_BUFFER_BYTES];
            let mut hasher = Sha256::new();
            let mut total_read = 0u64;

            loop {
                if cancel.load(Ordering::Relaxed) {
                    return Err(NativeUpdateError::General(
                        "Update download cancelled".to_string(),
                    ));
                }
                let read = file.read(&mut buffer).await.map_err(|error| {
                    NativeUpdateError::State(format!("read downloaded package failed: {error}"))
                })?;
                if read == 0 {
                    break;
                }
                let chunk = &buffer[..read];
                total_read = total_read.saturating_add(read as u64);
                hasher.update(chunk);
                verifier.update(chunk);
            }

            if let Some(expected) = expected_size
                && total_read != expected
            {
                return Err(NativeUpdateError::Integrity(format!(
                    "size mismatch: got {total_read}, expected {expected}"
                )));
            }

            verifier.finalize().map_err(|error| {
                NativeUpdateError::Integrity(format!("signature verification failed: {error}"))
            })?;
            Ok((total_read, format!("{:x}", hasher.finalize())))
        }
        Err(MinisignError::UnsupportedLegacyMode) => {
            let package_bytes = tokio::fs::read(path).await.map_err(|error| {
                NativeUpdateError::State(format!("read downloaded package failed: {error}"))
            })?;
            if let Some(expected) = expected_size
                && package_bytes.len() as u64 != expected
            {
                return Err(NativeUpdateError::Integrity(format!(
                    "size mismatch: got {}, expected {expected}",
                    package_bytes.len()
                )));
            }
            public_key
                .verify(&package_bytes, &signature, true)
                .map_err(|error| {
                    NativeUpdateError::Integrity(format!("signature verification failed: {error}"))
                })?;
            let mut hasher = Sha256::new();
            hasher.update(&package_bytes);
            Ok((
                package_bytes.len() as u64,
                format!("{:x}", hasher.finalize()),
            ))
        }
        Err(error) => Err(NativeUpdateError::Integrity(format!(
            "signature verification failed: {error}"
        ))),
    }
}

fn decode_key_and_signature(
    release_signature: &str,
) -> Result<(PublicKey, Signature), NativeUpdateError> {
    let pub_key_decoded = base64_to_string(OXIDETERM_UPDATER_PUBKEY)?;
    let public_key = PublicKey::decode(&pub_key_decoded).map_err(|error| {
        NativeUpdateError::Integrity(format!("decode public key failed: {error}"))
    })?;
    let signature_decoded = base64_to_string(release_signature)?;
    let signature = Signature::decode(&signature_decoded).map_err(|error| {
        NativeUpdateError::Integrity(format!("decode release signature failed: {error}"))
    })?;
    Ok((public_key, signature))
}

fn base64_to_string(value: &str) -> Result<String, NativeUpdateError> {
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(value)
        .map_err(|error| NativeUpdateError::Integrity(format!("base64 decode failed: {error}")))?;
    std::str::from_utf8(&decoded)
        .map(str::to_string)
        .map_err(|_| NativeUpdateError::Integrity("invalid utf8 in signature".to_string()))
}
