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

fn digest_blocks<D: Digest>(password: &[u8], salt: &[u8], out: &mut [u8]) {
    let mut previous = sha2::digest::Output::<D>::default();
    for (index, chunk) in out.chunks_mut(previous.len()).enumerate() {
        let mut hash = D::new();
        // EVP chains the full previous block; plain hashes only consume the first block.
        if index != 0 {
            hash.update(&previous);
        }
        hash.update(password);
        hash.update(salt);
        hash.finalize_into(&mut previous);
        chunk.copy_from_slice(&previous[..chunk.len()]);
    }
    previous.as_mut_slice().zeroize();
}

fn derive(
    kdf: &RecipeKdf,
    password: &[u8],
    salt: &[u8],
    key_size: usize,
    size: usize,
) -> Result<Bytes, Error> {
    let fits = |len| len == key_size || len == size;
    use RecipeKdf::*;
    let mut key = Zeroizing::new(vec![0; size]);
    let limited = || invalid("Unsupported key length or KDF cost");
    match *kdf {
        Argon2i {
            memory_kib,
            iterations,
            parallelism,
            key_len,
        }
        | Argon2d {
            memory_kib,
            iterations,
            parallelism,
            key_len,
        }
        | Argon2id {
            memory_kib,
            iterations,
            parallelism,
            key_len,
        } if fits(key_len) && memory_kib <= 262_144 && iterations <= 16 && parallelism <= 8 => {
            let params = argon2::Params::new(memory_kib, iterations, parallelism, Some(size))
                .map_err(|_| limited())?;
            let algorithm = match kdf {
                Argon2i { .. } => argon2::Algorithm::Argon2i,
                Argon2d { .. } => argon2::Algorithm::Argon2d,
                _ => argon2::Algorithm::Argon2id,
            };
            argon2::Argon2::new(algorithm, argon2::Version::V0x13, params)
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
        } if fits(key_len) && (1..=2_000_000).contains(&iterations) => {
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
        } if fits(key_len)
            && log_n <= 18
            && (1..=32).contains(&r)
            && (1..=16).contains(&p)
            && (128u64 << log_n) * u64::from(r) * u64::from(p) <= 256 * 1024 * 1024 =>
        {
            let params = scrypt::Params::new(log_n, r, p).map_err(|_| limited())?;
            scrypt::scrypt(password, salt, &params, &mut key).map_err(|_| failure())?;
        }
        HkdfSha256 { ref info, key_len } if fits(key_len) => {
            hkdf::Hkdf::<sha2::Sha256>::new(Some(salt), password)
                .expand(info.as_bytes(), &mut key)
                .map_err(|_| failure())?
        }
        Blake2b { key_len } if fits(key_len) => {
            use blake2::digest::{Update, VariableOutput};
            let mut hash = blake2::Blake2bVar::new(size).map_err(|_| failure())?;
            hash.update(password);
            hash.update(salt);
            hash.finalize_variable(&mut key).map_err(|_| failure())?;
        }
        Sha256 if size <= 32 => digest_blocks::<sha2::Sha256>(password, salt, &mut key),
        Sha512 if size <= 64 => digest_blocks::<sha2::Sha512>(password, salt, &mut key),
        Md5 if size == 16 => digest_blocks::<md5::Md5>(password, salt, &mut key),
        EvpBytesToKeyMd5 { key_len } if fits(key_len) => {
            digest_blocks::<md5::Md5>(password, salt, &mut key)
        }
        EvpBytesToKeySha256 { key_len } if fits(key_len) => {
            digest_blocks::<sha2::Sha256>(password, salt, &mut key)
        }
        RawUtf8 if size == key_size && password.len() == size => key.copy_from_slice(password),
        _ => return Err(limited()),
    }
    Ok(key)
}

pub fn execute_decrypt_recipe(
    prepared: &AiImportPreparedPayload,
    recipe: &DecryptRecipe,
    passphrase: &Zeroizing<String>,
) -> Result<Bytes, Error> {
    let json = std::cell::OnceCell::new();
    Decryptor::new(recipe, passphrase).decrypt(&prepared.raw_bytes, |path| {
        let doc = json.get_or_init(|| {
            serde_json::from_slice(&prepared.raw_bytes)
                .ok()
                .map(mapping::Document)
        });
        mapping::at(&doc.as_ref()?.0, path)?.as_str()
    })
}

#[derive(PartialEq, Eq)]
struct Salt(Bytes);

impl std::hash::Hash for Salt {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.0.as_slice().hash(state);
    }
}

// Salt alone identifies a derivation only within one recipe and passphrase.
pub(super) struct Decryptor<'a> {
    recipe: &'a DecryptRecipe,
    passphrase: &'a Zeroizing<String>,
    keys: HashMap<Salt, Bytes>,
}

impl<'a> Decryptor<'a> {
    pub(super) fn new(recipe: &'a DecryptRecipe, passphrase: &'a Zeroizing<String>) -> Self {
        Self {
            recipe,
            passphrase,
            keys: HashMap::new(),
        }
    }

    pub(super) fn decrypt<'v>(
        &mut self,
        input: &[u8],
        lookup: impl Fn(&str) -> Option<&'v str>,
    ) -> Result<Bytes, Error> {
        use RecipeCipher::*;
        let recipe = self.recipe;
        let key_size = match recipe.cipher {
            Aes128Gcm | Aes128Cbc | Aes128Ctr | Aes128Ecb => 16,
            Aes192Cbc | Aes192Ctr | Aes192Ecb => 24,
            _ => 32,
        };
        let (iv_len, aead) = match recipe.cipher {
            Aes128Gcm | Aes256Gcm | ChaCha20Poly1305 => (12, true),
            XChaCha20Poly1305 => (24, true),
            Aes128Ecb | Aes192Ecb | Aes256Ecb => (0, false),
            _ => (16, false),
        };
        if recipe.nonce.is_some() != (iv_len != 0)
            || (!aead && (recipe.tag.is_some() || recipe.aad.is_some()))
        {
            return Err(failure());
        }
        let decoded;
        let bytes = if let Some(enc) = recipe.input_encoding {
            decoded = decode(
                std::str::from_utf8(input).map_err(|_| failure())?.trim(),
                enc,
            )?;
            decoded.as_slice()
        } else {
            input
        };
        let read = |src: &RecipeValueSource| -> Result<Bytes, Error> {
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
                    decode(lookup(path).ok_or_else(failure)?, *encoding)
                }
                RecipeValueSource::Literal { value, encoding } => decode(value, *encoding),
                RecipeValueSource::DerivedIv => Err(failure()),
            }
        };
        let explicit = match &recipe.nonce {
            Some(RecipeValueSource::DerivedIv) | None => None,
            Some(src) => {
                let iv = read(src)?;
                if iv.len() != iv_len {
                    return Err(failure());
                }
                Some(iv)
            }
        };
        let mut data = read(&recipe.ciphertext)?;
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
            .map(read)
            .transpose()?
            .unwrap_or_default();
        let salt = recipe
            .salt
            .as_ref()
            .map(read)
            .transpose()?
            .unwrap_or_default();
        let size = if explicit.is_some() {
            key_size
        } else {
            key_size + iv_len
        };
        let material = match self.keys.entry(Salt(salt)) {
            std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
            std::collections::hash_map::Entry::Vacant(e) => {
                let key = derive(
                    &recipe.kdf,
                    self.passphrase.as_bytes(),
                    &e.key().0,
                    key_size,
                    size,
                )?;
                e.insert(key)
            }
        };
        let (key, derived_iv) = material.split_at(key_size);
        let nonce = explicit.as_ref().map_or(derived_iv, |iv| iv.as_slice());
        decrypt_in_place(recipe.cipher, key, nonce, &aad, &mut data)?;
        decompress(data, recipe.decompression)
    }
}

fn decrypt_in_place(
    cipher: RecipeCipher,
    key: &[u8],
    nonce: &[u8],
    aad: &[u8],
    data: &mut Vec<u8>,
) -> Result<(), Error> {
    use RecipeCipher::*;
    match cipher {
        Aes128Gcm | Aes256Gcm => {
            use aes_gcm::aead::{AeadInOut, KeyInit};
            let iv = <&aes_gcm::Nonce<aes_gcm::aead::consts::U12>>::try_from(nonce)
                .map_err(|_| failure())?;
            if matches!(cipher, Aes128Gcm) {
                aes_gcm::Aes128Gcm::new_from_slice(key)
                    .map_err(|_| failure())?
                    .decrypt_in_place(iv, aad, data)
            } else {
                aes_gcm::Aes256Gcm::new_from_slice(key)
                    .map_err(|_| failure())?
                    .decrypt_in_place(iv, aad, data)
            }
            .map_err(|_| failure())?;
        }
        ChaCha20Poly1305 | XChaCha20Poly1305 => {
            use chacha20poly1305::{
                self as chacha,
                aead::{AeadInPlace, KeyInit},
            };
            if matches!(cipher, XChaCha20Poly1305) {
                chacha::XChaCha20Poly1305::new_from_slice(key)
                    .map_err(|_| failure())?
                    .decrypt_in_place(chacha::XNonce::from_slice(nonce), aad, data)
            } else {
                chacha::ChaCha20Poly1305::new_from_slice(key)
                    .map_err(|_| failure())?
                    .decrypt_in_place(chacha::Nonce::from_slice(nonce), aad, data)
            }
            .map_err(|_| failure())?;
        }
        Aes128Cbc | Aes192Cbc | Aes256Cbc => {
            let len = match cipher {
                Aes128Cbc => cbc::Decryptor::<aes::Aes128>::new_from_slices(key, nonce)
                    .map_err(|_| failure())?
                    .decrypt_padded_mut::<Pkcs7>(data),
                Aes192Cbc => cbc::Decryptor::<aes::Aes192>::new_from_slices(key, nonce)
                    .map_err(|_| failure())?
                    .decrypt_padded_mut::<Pkcs7>(data),
                _ => cbc::Decryptor::<aes::Aes256>::new_from_slices(key, nonce)
                    .map_err(|_| failure())?
                    .decrypt_padded_mut::<Pkcs7>(data),
            }
            .map_err(|_| failure())?
            .len();
            data.truncate(len);
        }
        Aes128Ctr => ctr::Ctr128BE::<aes::Aes128>::new_from_slices(key, nonce)
            .map_err(|_| failure())?
            .try_apply_keystream(data)
            .map_err(|_| failure())?,
        Aes128Ecb => decrypt_ecb::<aes::Aes128>(key, data)?,
        Aes192Ctr => ctr::Ctr128BE::<aes::Aes192>::new_from_slices(key, nonce)
            .map_err(|_| failure())?
            .try_apply_keystream(data)
            .map_err(|_| failure())?,
        Aes192Ecb => decrypt_ecb::<aes::Aes192>(key, data)?,
        Aes256Ctr => ctr::Ctr128BE::<aes::Aes256>::new_from_slices(key, nonce)
            .map_err(|_| failure())?
            .try_apply_keystream(data)
            .map_err(|_| failure())?,
        Aes256Ecb => decrypt_ecb::<aes::Aes256>(key, data)?,
    }
    Ok(())
}

fn decrypt_ecb<C>(key: &[u8], data: &mut Vec<u8>) -> Result<(), Error>
where
    C: aes::cipher::BlockDecrypt<BlockSize = aes::cipher::consts::U16> + aes::cipher::KeyInit,
{
    if data.is_empty() || !data.len().is_multiple_of(16) {
        return Err(failure());
    }
    let cipher = C::new_from_slice(key).map_err(|_| failure())?;
    for block in data.chunks_exact_mut(16) {
        cipher.decrypt_block(aes::cipher::Block::<C>::from_mut_slice(block));
    }
    // Inspect the entire final block regardless of the claimed padding length.
    let pad = data[data.len() - 1];
    let mut invalid = u8::from(pad.wrapping_sub(1) >= 16);
    for (i, byte) in data.iter().rev().take(16).enumerate() {
        let mask = 0u8.wrapping_sub(u8::from((i as u8) < pad));
        invalid |= mask & (*byte ^ pad);
    }
    if invalid != 0 {
        return Err(failure());
    }
    let len = data.len() - usize::from(pad);
    data.truncate(len);
    Ok(())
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
