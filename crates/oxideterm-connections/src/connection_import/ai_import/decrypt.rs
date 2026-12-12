use super::*;
use aes::cipher::{BlockDecryptMut, KeyIvInit, StreamCipher, block_padding::Pkcs7};
use base64::{Engine, engine::general_purpose as b64};
use zeroize::Zeroize;

fn failure() -> Error {
    invalid("Decryption failed: check the passphrase and recipe")
}

fn decode(s: &str, encoding: RecipeEncoding) -> Result<Bytes, Error> {
    if s.len() > LIMIT {
        return Err(failure());
    }
    match encoding {
        RecipeEncoding::Utf8 | RecipeEncoding::Raw => Ok(Zeroizing::new(s.as_bytes().to_vec())),
        RecipeEncoding::Base64 | RecipeEncoding::Base64Url => {
            let engine = if matches!(encoding, RecipeEncoding::Base64) {
                b64::STANDARD_NO_PAD
            } else {
                b64::URL_SAFE_NO_PAD
            };
            let mut out = Bytes::default();
            engine
                .decode_vec(s.trim_end_matches('='), &mut out)
                .map_err(|_| failure())?;
            Ok(out)
        }
        RecipeEncoding::Hex => {
            if !s.is_ascii() || !s.len().is_multiple_of(2) {
                return Err(failure());
            }
            let mut out = Zeroizing::new(Vec::with_capacity(s.len() / 2));
            for i in (0..s.len()).step_by(2) {
                out.push(u8::from_str_radix(&s[i..i + 2], 16).map_err(|_| failure())?);
            }
            Ok(out)
        }
    }
}

fn derive(kdf: &RecipeKdf, password: &[u8], salt: &[u8], size: usize) -> Result<Bytes, Error> {
    use RecipeKdf::*;
    let mut key = Zeroizing::new(vec![0; size]);
    let limited = || invalid("Unsupported key length or KDF cost");
    match *kdf {
        Argon2id {
            memory_kib,
            iterations,
            parallelism,
            key_len,
        } if key_len == size && memory_kib <= 262_144 && iterations <= 16 && parallelism <= 8 => {
            let params = argon2::Params::new(memory_kib, iterations, parallelism, Some(size))
                .map_err(|_| limited())?;
            argon2::Argon2::new(argon2::Algorithm::Argon2id, argon2::Version::V0x13, params)
                .hash_password_into(password, salt, &mut key)
                .map_err(|_| failure())?;
        }
        Pbkdf2Sha256 {
            iterations,
            key_len,
        }
        | Pbkdf2Sha1 {
            iterations,
            key_len,
        }
        | Pbkdf2Sha512 {
            iterations,
            key_len,
        } if key_len == size && (1..=2_000_000).contains(&iterations) => {
            use pbkdf2::pbkdf2_hmac;
            match kdf {
                Pbkdf2Sha1 { .. } => {
                    pbkdf2_hmac::<sha1::Sha1>(password, salt, iterations, &mut key)
                }
                Pbkdf2Sha256 { .. } => {
                    pbkdf2_hmac::<sha2::Sha256>(password, salt, iterations, &mut key)
                }
                _ => pbkdf2_hmac::<sha2::Sha512>(password, salt, iterations, &mut key),
            }
        }
        Scrypt {
            log_n,
            r,
            p,
            key_len,
        } if key_len == size
            && log_n <= 18
            && (1..=32).contains(&r)
            && (1..=16).contains(&p)
            && (128u64 << log_n) * u64::from(r) * u64::from(p) <= 256 * 1024 * 1024 =>
        {
            let params = scrypt::Params::new(log_n, r, p).map_err(|_| limited())?;
            scrypt::scrypt(password, salt, &params, &mut key).map_err(|_| failure())?;
        }
        HkdfSha256 { ref info, key_len } if key_len == size => {
            hkdf::Hkdf::<sha2::Sha256>::new(Some(salt), password)
                .expand(info.as_bytes(), &mut key)
                .map_err(|_| failure())?
        }
        Blake2b { key_len } if key_len == size => {
            use blake2::digest::{Update, VariableOutput};
            let mut hash = blake2::Blake2bVar::new(size).map_err(|_| failure())?;
            hash.update(password);
            hash.finalize_variable(&mut key).map_err(|_| failure())?;
        }
        Sha256 => {
            let mut digest = sha2::Sha256::digest(password);
            key.copy_from_slice(&digest[..size]);
            digest.as_mut_slice().zeroize();
        }
        Sha512 => {
            let mut digest = sha2::Sha512::digest(password);
            key.copy_from_slice(&digest[..size]);
            digest.as_mut_slice().zeroize();
        }
        RawUtf8 if password.len() == size => key.copy_from_slice(password),
        _ => return Err(limited()),
    }
    Ok(key)
}

pub fn execute_decrypt_recipe(
    prepared: &AiImportPreparedPayload,
    recipe: &DecryptRecipe,
    passphrase: &Zeroizing<String>,
) -> Result<Bytes, Error> {
    use RecipeCipher::*;
    let bytes = &prepared.raw_bytes;
    let mut json = None;
    let mut read = |src: &RecipeValueSource| -> Result<Bytes, Error> {
        match src {
            RecipeValueSource::BinarySlice { offset, len } => {
                let start = if *offset < 0 {
                    bytes
                        .len()
                        .checked_add_signed(*offset)
                        .ok_or_else(failure)?
                } else {
                    *offset as usize
                };
                let end = match len {
                    Some(len) => start.checked_add(*len).ok_or_else(failure)?,
                    None => bytes.len(),
                };
                Ok(Zeroizing::new(
                    bytes.get(start..end).ok_or_else(failure)?.to_vec(),
                ))
            }
            RecipeValueSource::JsonPath { path, encoding } => {
                if json.is_none() {
                    json = Some(mapping::Document(
                        serde_json::from_slice(bytes).map_err(|_| failure())?,
                    ));
                }
                let v =
                    mapping::at(&json.as_ref().ok_or_else(failure)?.0, path).ok_or_else(failure)?;
                decode(v.as_str().ok_or_else(failure)?, *encoding)
            }
            RecipeValueSource::Literal { value, encoding } => decode(value, *encoding),
        }
    };
    let nonce = read(&recipe.nonce)?;
    let mut data = read(&recipe.ciphertext)?;
    let aead = matches!(recipe.cipher, Aes128Gcm | Aes256Gcm | ChaCha20Poly1305);
    if nonce.len() != if aead { 12 } else { 16 }
        || (!aead && (recipe.tag.is_some() || recipe.aad.is_some()))
    {
        return Err(failure());
    }
    if let Some(tag) = &recipe.tag {
        let tag = read(tag)?;
        if tag.len() != 16 {
            return Err(failure());
        }
        data.extend_from_slice(&tag);
    }
    let aad = recipe
        .aad
        .as_ref()
        .map(&mut read)
        .transpose()?
        .unwrap_or_default();
    let salt = recipe
        .salt
        .as_ref()
        .map(read)
        .transpose()?
        .unwrap_or_default();
    let size = if matches!(recipe.cipher, Aes128Cbc | Aes128Gcm) {
        16
    } else {
        32
    };
    let key = derive(&recipe.kdf, passphrase.as_bytes(), &salt, size)?;
    match recipe.cipher {
        Aes128Gcm | Aes256Gcm => {
            use aes_gcm::aead::{AeadInOut, KeyInit};
            let iv = <&aes_gcm::Nonce<aes_gcm::aead::consts::U12>>::try_from(nonce.as_slice())
                .map_err(|_| failure())?;
            if matches!(recipe.cipher, Aes128Gcm) {
                aes_gcm::Aes128Gcm::new_from_slice(&key)
                    .map_err(|_| failure())?
                    .decrypt_in_place(iv, &aad, &mut *data)
            } else {
                aes_gcm::Aes256Gcm::new_from_slice(&key)
                    .map_err(|_| failure())?
                    .decrypt_in_place(iv, &aad, &mut *data)
            }
            .map_err(|_| failure())?;
        }
        ChaCha20Poly1305 => {
            use chacha20poly1305::{
                ChaCha20Poly1305 as Cipher, Nonce,
                aead::{AeadInPlace, KeyInit},
            };
            Cipher::new_from_slice(&key)
                .map_err(|_| failure())?
                .decrypt_in_place(Nonce::from_slice(&nonce), &aad, &mut *data)
                .map_err(|_| failure())?;
        }
        Aes128Cbc | Aes256Cbc => {
            let len = if matches!(recipe.cipher, Aes128Cbc) {
                cbc::Decryptor::<aes::Aes128>::new_from_slices(&key, &nonce)
                    .map_err(|_| failure())?
                    .decrypt_padded_mut::<Pkcs7>(&mut data)
            } else {
                cbc::Decryptor::<aes::Aes256>::new_from_slices(&key, &nonce)
                    .map_err(|_| failure())?
                    .decrypt_padded_mut::<Pkcs7>(&mut data)
            }
            .map_err(|_| failure())?
            .len();
            data.truncate(len);
        }
        Aes256Ctr => ctr::Ctr128BE::<aes::Aes256>::new_from_slices(&key, &nonce)
            .map_err(|_| failure())?
            .try_apply_keystream(&mut data)
            .map_err(|_| failure())?,
    }
    drop(key);
    decompress(data, recipe.decompression)
}

fn decompress(data: Bytes, mode: RecipeDecompression) -> Result<Bytes, Error> {
    use flate2::read::{DeflateDecoder, GzDecoder, ZlibDecoder};
    match mode {
        RecipeDecompression::None => Ok(data),
        RecipeDecompression::Gzip => bounded(GzDecoder::new(&data[..]), LIMIT),
        RecipeDecompression::Zlib => bounded(ZlibDecoder::new(&data[..]), LIMIT),
        RecipeDecompression::RawDeflate => bounded(DeflateDecoder::new(&data[..]), LIMIT),
        RecipeDecompression::ZipFirstText => inspect::zip_text(&data, None)?
            .and_then(|files| files.into_iter().next())
            .ok_or_else(failure),
        RecipeDecompression::TarGzFirstText => {
            let tar = bounded(GzDecoder::new(&data[..]), LIMIT)?;
            let mut archive = tar::Archive::new(&tar[..]);
            for entry in archive.entries().map_err(|_| failure())? {
                let entry = entry.map_err(|_| failure())?;
                if entry.header().entry_type().is_file() {
                    let bytes = bounded(entry, LIMIT)?;
                    if inspect::text(&bytes).is_some() {
                        return Ok(bytes);
                    }
                }
            }
            Err(failure())
        }
        RecipeDecompression::MsgPackToJson => {
            let mut de = rmp_serde::Deserializer::from_read_ref(&data[..]);
            de.set_max_depth(96);
            let doc =
                mapping::Document(serde_json::Value::deserialize(&mut de).map_err(|_| failure())?);
            struct LimitedJson(Bytes);
            impl std::io::Write for LimitedJson {
                fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                    if bytes.len() > LIMIT - self.0.len() {
                        return Err(std::io::ErrorKind::FileTooLarge.into());
                    }
                    self.0.extend_from_slice(bytes);
                    Ok(bytes.len())
                }
                fn flush(&mut self) -> std::io::Result<()> {
                    Ok(())
                }
            }
            let mut out = LimitedJson(Bytes::default());
            serde_json::to_writer(&mut out, &doc.0).map_err(|_| failure())?;
            Ok(out.0)
        }
    }
}
