use std::path::PathBuf;

use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use russh::keys::PublicKeyBase64;
use russh::keys::ssh_key::private::{Ed25519Keypair, KeypairData};
use zeroize::Zeroizing;

use crate::ssh_paths::default_ssh_dir;

const OPENSSH_PRIVATE_KEY_HEADER: &str = "-----BEGIN OPENSSH PRIVATE KEY-----";
const OPENSSH_PRIVATE_KEY_FOOTER: &str = "-----END OPENSSH PRIVATE KEY-----";
const OPENSSH_KEY_MAGIC: &[u8] = b"openssh-key-v1\0";
const OPENSSH_BLOCK_SIZE: usize = 8;
const OPENSSH_PADDING: [u8; OPENSSH_BLOCK_SIZE] = [1, 2, 3, 4, 5, 6, 7, 8];
const ED25519_KEY_TYPE: &[u8] = b"ssh-ed25519";
const ED25519_PUBLIC_KEY_LEN: usize = 32;
const ED25519_PRIVATE_KEY_LEN: usize = 64;

struct OpenSshReader<'a> {
    bytes: &'a [u8],
    offset: usize,
}

impl<'a> OpenSshReader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, offset: 0 }
    }

    fn read_bytes(&mut self, len: usize) -> Option<&'a [u8]> {
        let end = self.offset.checked_add(len)?;
        let bytes = self.bytes.get(self.offset..end)?;
        self.offset = end;
        Some(bytes)
    }

    fn read_u32(&mut self) -> Option<u32> {
        Some(u32::from_be_bytes(self.read_bytes(4)?.try_into().ok()?))
    }

    fn read_string(&mut self) -> Option<&'a [u8]> {
        let len = usize::try_from(self.read_u32()?).ok()?;
        self.read_bytes(len)
    }

    fn remaining(&self) -> &'a [u8] {
        self.bytes.get(self.offset..).unwrap_or_default()
    }

    fn is_finished(&self) -> bool {
        self.offset == self.bytes.len()
    }
}

fn openssh_private_key_body(private_key: &str) -> Option<Zeroizing<String>> {
    let (preamble, trailing) = private_key.split_once(OPENSSH_PRIVATE_KEY_FOOTER)?;
    // A second key block or stray text after the footer would otherwise be
    // dropped silently while the leading block was accepted.
    if !trailing.trim().is_empty() {
        return None;
    }

    let mut lines = preamble
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty());
    if lines.next()? != OPENSSH_PRIVATE_KEY_HEADER {
        return None;
    }

    // Pre-size the secret buffer so accumulating the body does not reallocate
    // and leave unwiped heap copies behind.
    let mut body = Zeroizing::new(String::with_capacity(preamble.len()));
    for line in lines {
        if line == OPENSSH_PRIVATE_KEY_HEADER {
            return None;
        }
        body.push_str(line);
    }
    (!body.is_empty()).then_some(body)
}

fn parse_ed25519_public_key(blob: &[u8]) -> Option<&[u8]> {
    let mut reader = OpenSshReader::new(blob);
    if reader.read_string()? != ED25519_KEY_TYPE {
        return None;
    }
    let key = reader.read_string()?;
    (key.len() == ED25519_PUBLIC_KEY_LEN && reader.is_finished()).then_some(key)
}

fn xshell_ed25519_private_prefix<'a>(
    private_section: &'a [u8],
    outer_public_key: &[u8],
    outer_public_blob: &[u8],
) -> Option<&'a [u8]> {
    let mut reader = OpenSshReader::new(private_section);
    let checkint = reader.read_u32()?;
    if checkint != reader.read_u32()? {
        return None;
    }
    if reader.read_string()? != ED25519_KEY_TYPE || reader.read_string()? != outer_public_key {
        return None;
    }

    let private_key = reader.read_string()?;
    if private_key.len() != ED25519_PRIVATE_KEY_LEN {
        return None;
    }
    let (seed, embedded_public_key) = private_key.split_at(ED25519_PUBLIC_KEY_LEN);
    // Keep the extracted seed zeroized as well; the plain array would otherwise
    // remain on the stack until this function returns.
    let seed = Zeroizing::new(<[u8; ED25519_PUBLIC_KEY_LEN]>::try_from(seed).ok()?);
    let derived =
        russh::keys::PrivateKey::new(KeypairData::Ed25519(Ed25519Keypair::from_seed(&seed)), "")
            .ok()?;
    // A modified seed would otherwise be rewritten while still carrying the old
    // public key, so the embedded and outer keys must both match the key derived
    // from the seed.
    if embedded_public_key != outer_public_key
        || derived.public_key().public_key_bytes().as_slice() != outer_public_blob
    {
        return None;
    }

    let prefix_end = reader.offset;
    // Xshell omits the mandatory empty comment string and writes one padding
    // byte directly after the private key. Require that exact remainder so a
    // different corruption cannot be rewritten as if it were this bug.
    if reader.remaining() != [OPENSSH_PADDING[0]].as_slice() {
        return None;
    }
    Some(&private_section[..prefix_end])
}

pub(crate) struct RepairedXshellEd25519PrivateKey {
    pub(crate) private_key: russh::keys::PrivateKey,
    pub(crate) openssh_text: Zeroizing<String>,
}

/// Xshell exports unencrypted OpenSSH Ed25519 private keys without the mandatory
/// empty comment string. The key material is intact, but OpenSSH and `ssh-key`
/// reject the file because the private section ends after a single padding byte.
/// Rebuild only that exact structure and verify the result before returning it.
/// Callers receive the already validated key so the normalized text is not
/// decoded a second time during managed-key import.
pub(crate) fn repair_xshell_openssh_ed25519_private_key(
    private_key: &str,
) -> Option<RepairedXshellEd25519PrivateKey> {
    let body = openssh_private_key_body(private_key)?;
    let mut decoded = Zeroizing::new(Vec::with_capacity(body.len() / 4 * 3));
    BASE64.decode_vec(body.as_bytes(), &mut decoded).ok()?;
    let raw = decoded.as_slice();

    let mut reader = OpenSshReader::new(raw);
    if reader.read_bytes(OPENSSH_KEY_MAGIC.len())? != OPENSSH_KEY_MAGIC
        || reader.read_string()? != b"none".as_slice()
        || reader.read_string()? != b"none".as_slice()
        || !reader.read_string()?.is_empty()
        || reader.read_u32()? != 1
    {
        return None;
    }

    let outer_public_blob = reader.read_string()?;
    let outer_public_key = parse_ed25519_public_key(outer_public_blob)?;
    let private_length_offset = reader.offset;
    let private_length = usize::try_from(reader.read_u32()?).ok()?;
    let private_section = reader.read_bytes(private_length)?;
    if !reader.is_finished() {
        return None;
    }

    let private_prefix =
        xshell_ed25519_private_prefix(private_section, outer_public_key, outer_public_blob)?;
    let mut repaired_private = Zeroizing::new(Vec::with_capacity(
        private_prefix.len() + 4 + OPENSSH_BLOCK_SIZE,
    ));
    repaired_private.extend_from_slice(private_prefix);
    repaired_private.extend_from_slice(&[0; 4]);
    let padding_len = OPENSSH_BLOCK_SIZE - (repaired_private.len() % OPENSSH_BLOCK_SIZE);
    repaired_private.extend_from_slice(&OPENSSH_PADDING[..padding_len]);

    let mut repaired_raw = Zeroizing::new(Vec::with_capacity(
        raw.len() - private_section.len() + repaired_private.len(),
    ));
    repaired_raw.extend_from_slice(&raw[..private_length_offset]);
    repaired_raw.extend_from_slice(&u32::try_from(repaired_private.len()).ok()?.to_be_bytes());
    repaired_raw.extend_from_slice(&repaired_private);

    let mut encoded = Zeroizing::new(vec![0; repaired_raw.len().div_ceil(3) * 4]);
    let encoded_len = BASE64
        .encode_slice(repaired_raw.as_slice(), &mut encoded[..])
        .ok()?;
    encoded.truncate(encoded_len);

    let mut repaired = Zeroizing::new(String::with_capacity(
        OPENSSH_PRIVATE_KEY_HEADER.len()
            + 1
            + encoded.len()
            + encoded.len().div_ceil(70)
            + OPENSSH_PRIVATE_KEY_FOOTER.len()
            + 1,
    ));
    repaired.push_str(OPENSSH_PRIVATE_KEY_HEADER);
    repaired.push('\n');
    for line in encoded.chunks(70) {
        repaired.push_str(std::str::from_utf8(line).ok()?);
        repaired.push('\n');
    }
    repaired.push_str(OPENSSH_PRIVATE_KEY_FOOTER);
    repaired.push('\n');

    // Do not publish a best-effort rewrite: the repaired text must decode and
    // preserve the same public key before it can replace the stored secret.
    let decoded = russh::keys::decode_secret_key(repaired.as_str(), None).ok()?;
    (decoded.algorithm() == russh::keys::Algorithm::Ed25519
        && decoded.public_key().public_key_bytes().as_slice() == outer_public_blob)
        .then_some(RepairedXshellEd25519PrivateKey {
            private_key: decoded,
            openssh_text: repaired,
        })
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SshKeyInfo {
    pub name: String,
    pub path: String,
    pub key_type: String,
    pub has_passphrase: bool,
}

pub fn list_available_ssh_keys() -> Vec<SshKeyInfo> {
    default_private_key_paths_in_ssh_dir(default_ssh_dir())
        .into_iter()
        .filter_map(|path| {
            let status = default_private_key_status(&path, None)?;
            let name = path.file_name()?.to_str()?;
            Some(SshKeyInfo {
                name: name.to_string(),
                path: path.to_string_lossy().into_owned(),
                key_type: ssh_key_type_from_name(name).to_string(),
                has_passphrase: status == DefaultPrivateKeyStatus::RequiresPassphrase,
            })
        })
        .collect()
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum DefaultPrivateKeyStatus {
    Loadable,
    RequiresPassphrase,
}

pub(crate) fn default_private_key_paths_in_ssh_dir(ssh: PathBuf) -> Vec<PathBuf> {
    let preferred_names = ["id_ed25519", "id_ecdsa", "id_rsa"];
    let mut paths = preferred_names
        .iter()
        .map(|name| ssh.join(name))
        .collect::<Vec<_>>();

    let Ok(entries) = std::fs::read_dir(&ssh) else {
        return paths;
    };
    let mut discovered = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| default_key_candidate_name(path).is_some())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_none_or(|name| !preferred_names.contains(&name))
        })
        .collect::<Vec<_>>();
    discovered.sort_by(|left, right| {
        left.file_name()
            .unwrap_or_default()
            .cmp(right.file_name().unwrap_or_default())
    });
    paths.extend(discovered);
    paths
}

pub(crate) fn default_private_key_status(
    path: &PathBuf,
    passphrase: Option<&str>,
) -> Option<DefaultPrivateKeyStatus> {
    if !path.exists() || default_key_candidate_name(path).is_none() {
        return None;
    }
    let key_data = Zeroizing::new(std::fs::read_to_string(path).ok()?);
    if private_key_text_looks_unsupported_direct_key(&key_data) {
        return None;
    }
    match russh::keys::decode_secret_key(&key_data, passphrase) {
        Ok(_) => Some(DefaultPrivateKeyStatus::Loadable),
        Err(error) if private_key_error_is_passphrase_related(&error) => {
            Some(DefaultPrivateKeyStatus::RequiresPassphrase)
        }
        Err(_) => None,
    }
}

fn default_key_candidate_name(path: &PathBuf) -> Option<&str> {
    let name = path.file_name()?.to_str()?;
    if name.starts_with("id_") && !name.ends_with(".pub") && !name.ends_with("-cert.pub") {
        Some(name)
    } else {
        None
    }
}

fn private_key_text_looks_unsupported_direct_key(private_key: &str) -> bool {
    private_key.contains("-----BEGIN DSA PRIVATE KEY-----") || private_key.contains("ssh-dss")
}

pub(crate) fn private_key_error_is_passphrase_related(error: &russh::keys::Error) -> bool {
    let normalized = error.to_string().to_ascii_lowercase();
    normalized.contains("decrypt")
        || normalized.contains("password")
        || normalized.contains("passphrase")
        || normalized.contains("encrypted")
        || normalized.contains("bcrypt")
        || normalized.contains("kdf")
        || normalized.contains("crypto")
        || normalized.contains("cryptographic")
}

fn ssh_key_type_from_name(name: &str) -> &'static str {
    if name.contains("ed25519") && name.ends_with("_sk") {
        "ED25519-SK"
    } else if name.contains("ecdsa") && name.ends_with("_sk") {
        "ECDSA-SK"
    } else if name.contains("ed25519") {
        "ED25519"
    } else if name.contains("ecdsa") {
        "ECDSA"
    } else if name.contains("rsa") {
        "RSA"
    } else if name.contains("dsa") {
        "DSA"
    } else {
        "Unknown"
    }
}

#[cfg(test)]
pub(crate) struct XshellEd25519KeyFixture {
    pub valid: String,
    pub malformed: String,
    pub malformed_raw: Vec<u8>,
    pub public_key: Vec<u8>,
}

#[cfg(test)]
fn fixture_read_u32(bytes: &[u8], offset: &mut usize) -> u32 {
    let value = u32::from_be_bytes(
        bytes[*offset..*offset + 4]
            .try_into()
            .expect("fixture integer"),
    );
    *offset += 4;
    value
}

#[cfg(test)]
fn fixture_read_string<'a>(bytes: &'a [u8], offset: &mut usize) -> &'a [u8] {
    let len = usize::try_from(fixture_read_u32(bytes, offset)).expect("fixture string length");
    let value = &bytes[*offset..*offset + len];
    *offset += len;
    value
}

#[cfg(test)]
fn fixture_encode_openssh_private_key(raw: &[u8]) -> String {
    let encoded = BASE64.encode(raw);
    let mut text = String::new();
    text.push_str(OPENSSH_PRIVATE_KEY_HEADER);
    text.push('\n');
    for line in encoded.as_bytes().chunks(70) {
        text.push_str(std::str::from_utf8(line).expect("fixture base64"));
        text.push('\n');
    }
    text.push_str(OPENSSH_PRIVATE_KEY_FOOTER);
    text.push('\n');
    text
}

#[cfg(test)]
pub(crate) fn xshell_ed25519_key_fixture() -> XshellEd25519KeyFixture {
    let mut rng = rand10::rand_core::UnwrapErr(rand10::rngs::SysRng);
    let key = russh::keys::PrivateKey::random(&mut rng, russh::keys::Algorithm::Ed25519)
        .expect("fixture key");
    let public_key = key.public_key().public_key_bytes();
    let valid = key
        .to_openssh(russh::keys::ssh_key::LineEnding::LF)
        .expect("fixture openssh key")
        .to_string();
    let body = valid
        .lines()
        .filter(|line| !line.starts_with("-----"))
        .collect::<String>();
    let raw = BASE64.decode(body).expect("fixture base64 body");

    let mut offset = OPENSSH_KEY_MAGIC.len();
    assert_eq!(&raw[..offset], OPENSSH_KEY_MAGIC);
    assert_eq!(
        fixture_read_string(&raw, &mut offset),
        b"none".as_slice(),
        "fixture key must be unencrypted"
    );
    assert_eq!(
        fixture_read_string(&raw, &mut offset),
        b"none".as_slice(),
        "fixture key must not use a KDF"
    );
    assert!(fixture_read_string(&raw, &mut offset).is_empty());
    assert_eq!(fixture_read_u32(&raw, &mut offset), 1);
    let outer_public_blob = fixture_read_string(&raw, &mut offset);
    let mut public_offset = 0;
    assert_eq!(
        fixture_read_string(outer_public_blob, &mut public_offset),
        ED25519_KEY_TYPE
    );
    let outer_public_key = fixture_read_string(outer_public_blob, &mut public_offset);
    assert_eq!(public_offset, outer_public_blob.len());
    let private_length_offset = offset;
    let private_length = usize::try_from(fixture_read_u32(&raw, &mut offset))
        .expect("fixture private section length");
    let private_section = &raw[offset..offset + private_length];
    assert_eq!(offset + private_length, raw.len());

    let mut private_offset = 0;
    let checkint = fixture_read_u32(private_section, &mut private_offset);
    assert_eq!(
        checkint,
        fixture_read_u32(private_section, &mut private_offset)
    );
    assert_eq!(
        fixture_read_string(private_section, &mut private_offset),
        ED25519_KEY_TYPE
    );
    assert_eq!(
        fixture_read_string(private_section, &mut private_offset),
        outer_public_key
    );
    assert_eq!(
        fixture_read_string(private_section, &mut private_offset).len(),
        ED25519_PRIVATE_KEY_LEN
    );
    assert_eq!(
        fixture_read_u32(private_section, &mut private_offset),
        0,
        "fixture comment must be empty"
    );
    let padding_len = OPENSSH_BLOCK_SIZE - (private_offset % OPENSSH_BLOCK_SIZE);
    assert_eq!(
        &private_section[private_offset..],
        &OPENSSH_PADDING[..padding_len]
    );

    // Xshell exports the same key without the four-byte empty comment field.
    let mut malformed_private = private_section[..private_offset - 4].to_vec();
    let padding_len = OPENSSH_BLOCK_SIZE - (malformed_private.len() % OPENSSH_BLOCK_SIZE);
    malformed_private.extend_from_slice(&OPENSSH_PADDING[..padding_len]);
    let mut malformed_raw = raw[..private_length_offset].to_vec();
    malformed_raw.extend_from_slice(
        &u32::try_from(malformed_private.len())
            .expect("malformed private section length")
            .to_be_bytes(),
    );
    malformed_raw.extend_from_slice(&malformed_private);

    XshellEd25519KeyFixture {
        valid,
        malformed: fixture_encode_openssh_private_key(&malformed_raw),
        malformed_raw,
        public_key,
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use rand10::{rand_core::UnwrapErr, rngs::SysRng};
    use russh::keys::{Algorithm, PrivateKey, PublicKeyBase64, ssh_key::LineEnding};

    use super::{
        DefaultPrivateKeyStatus, ED25519_KEY_TYPE, ED25519_PRIVATE_KEY_LEN, ED25519_PUBLIC_KEY_LEN,
        OPENSSH_KEY_MAGIC, OPENSSH_PADDING, XshellEd25519KeyFixture, default_private_key_status,
        fixture_encode_openssh_private_key, fixture_read_string, fixture_read_u32,
        repair_xshell_openssh_ed25519_private_key, xshell_ed25519_key_fixture,
    };

    /// Byte offsets of the fields this test suite corrupts in a malformed
    /// Xshell export. Parsing the fixture here keeps the mutations independent
    /// of hand-maintained magic numbers.
    struct XshellRawLayout {
        outer_public: usize,
        private_length_offset: usize,
        first_checkint: usize,
        second_checkint: usize,
        embedded_public: usize,
        private_key: usize,
        padding: usize,
    }

    fn xshell_raw_layout(raw: &[u8]) -> XshellRawLayout {
        let mut offset = OPENSSH_KEY_MAGIC.len();
        fixture_read_string(raw, &mut offset); // cipher
        fixture_read_string(raw, &mut offset); // KDF
        fixture_read_string(raw, &mut offset); // KDF options
        fixture_read_u32(raw, &mut offset); // key count
        let outer_blob = fixture_read_string(raw, &mut offset);
        let outer_public = {
            let mut blob_offset = 0;
            assert_eq!(
                fixture_read_string(outer_blob, &mut blob_offset),
                ED25519_KEY_TYPE
            );
            let key = fixture_read_string(outer_blob, &mut blob_offset);
            assert_eq!(blob_offset, outer_blob.len());
            key.as_ptr() as usize - raw.as_ptr() as usize
        };

        let private_length_offset = offset;
        let private_length =
            usize::try_from(fixture_read_u32(raw, &mut offset)).expect("private length");
        let private_section = offset;
        let first_checkint = private_section;
        let second_checkint = private_section + 4;
        let mut inner = private_section;
        fixture_read_u32(raw, &mut inner);
        fixture_read_u32(raw, &mut inner);
        fixture_read_string(raw, &mut inner);
        inner += 4;
        let embedded_public = inner;
        inner += ED25519_PUBLIC_KEY_LEN;
        inner += 4;
        let private_key = inner;
        inner += ED25519_PRIVATE_KEY_LEN;
        let padding = inner;
        assert_eq!(padding + 1, private_section + private_length);
        assert_eq!(&raw[padding..padding + 1], &[OPENSSH_PADDING[0]]);

        XshellRawLayout {
            outer_public,
            private_length_offset,
            first_checkint,
            second_checkint,
            embedded_public,
            private_key,
            padding,
        }
    }

    fn malformed_with(
        fixture: &XshellEd25519KeyFixture,
        mutate: impl FnOnce(&mut [u8], &XshellRawLayout),
    ) -> String {
        let mut raw = fixture.malformed_raw.clone();
        let layout = xshell_raw_layout(&raw);
        mutate(&mut raw, &layout);
        fixture_encode_openssh_private_key(&raw)
    }

    fn repaired_public_key(private_key: &str) -> Vec<u8> {
        repair_xshell_openssh_ed25519_private_key(private_key)
            .expect("Xshell Ed25519 export should be repairable")
            .private_key
            .public_key()
            .public_key_bytes()
    }

    fn unique_temp_dir(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "oxideterm-conn-ssh-keys-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    fn write_test_key(path: &PathBuf, passphrase: Option<&str>) {
        let mut rng = UnwrapErr(SysRng);
        let key = PrivateKey::random(&mut rng, Algorithm::Ed25519).unwrap();
        let key = match passphrase {
            Some(passphrase) => key.encrypt(&mut rng, passphrase).unwrap(),
            None => key,
        };
        key.write_openssh_file(path, LineEnding::LF).unwrap();
    }

    #[test]
    fn default_private_key_status_distinguishes_loadable_promptable_and_invalid() {
        let home = unique_temp_dir("status");
        let loadable = home.join("id_work");
        let encrypted = home.join("id_secret");
        let invalid = home.join("id_invalid");
        let hardware = home.join("id_ed25519_sk");
        write_test_key(&loadable, None);
        write_test_key(&encrypted, Some("secret-pass"));
        std::fs::write(&invalid, "not a private key").unwrap();
        let pair = russh::keys::ssh_key::private::Ed25519Keypair::from_seed(&[42; 32]);
        let public = russh::keys::ssh_key::public::SkEd25519::new(pair.public, "ssh:fixture");
        let sk = russh::keys::ssh_key::private::SkEd25519::new(public, 1, vec![1, 2, 3]).unwrap();
        let key = PrivateKey::new(
            russh::keys::ssh_key::private::KeypairData::SkEd25519(sk),
            "fixture",
        )
        .unwrap();
        key.write_openssh_file(&hardware, LineEnding::LF).unwrap();

        assert_eq!(
            default_private_key_status(&loadable, None),
            Some(DefaultPrivateKeyStatus::Loadable)
        );
        assert_eq!(
            default_private_key_status(&encrypted, None),
            Some(DefaultPrivateKeyStatus::RequiresPassphrase)
        );
        assert_eq!(default_private_key_status(&invalid, None), None);
        assert_eq!(
            default_private_key_status(&hardware, None),
            Some(DefaultPrivateKeyStatus::Loadable)
        );
        assert_eq!(super::ssh_key_type_from_name("id_ed25519_sk"), "ED25519-SK");
        let _ = std::fs::remove_dir_all(home);
    }

    #[test]
    fn repairs_xshell_ed25519_private_key_missing_comment_field() {
        let fixture = xshell_ed25519_key_fixture();
        assert!(russh::keys::decode_secret_key(&fixture.valid, None).is_ok());
        assert!(
            russh::keys::decode_secret_key(&fixture.malformed, None).is_err(),
            "fixture must reproduce the Xshell parse failure"
        );

        let repaired = repair_xshell_openssh_ed25519_private_key(&fixture.malformed)
            .expect("Xshell Ed25519 export should be repairable");
        assert_eq!(repaired.private_key.algorithm(), Algorithm::Ed25519);
        assert_eq!(
            repaired.private_key.public_key().public_key_bytes(),
            fixture.public_key
        );
        let reparsed = russh::keys::decode_secret_key(repaired.openssh_text.as_str(), None)
            .expect("repaired Xshell Ed25519 key should parse");
        assert_eq!(reparsed.public_key().public_key_bytes(), fixture.public_key);
        assert!(
            repair_xshell_openssh_ed25519_private_key(&fixture.valid).is_none(),
            "well-formed keys must not be rewritten"
        );
    }

    #[test]
    fn repairs_xshell_ed25519_export_with_lf_and_crlf_line_endings() {
        let fixture = xshell_ed25519_key_fixture();
        let crlf = fixture.malformed.replace('\n', "\r\n");

        for (name, text) in [("LF", fixture.malformed.as_str()), ("CRLF", crlf.as_str())] {
            let repaired = repair_xshell_openssh_ed25519_private_key(text)
                .unwrap_or_else(|| panic!("{name} export should be repairable"));
            assert_eq!(
                repaired.private_key.public_key().public_key_bytes(),
                fixture.public_key,
                "{name}"
            );
            let reparsed = russh::keys::decode_secret_key(repaired.openssh_text.as_str(), None)
                .unwrap_or_else(|_| panic!("{name} repaired text should parse"));
            assert_eq!(
                reparsed.public_key().public_key_bytes(),
                fixture.public_key,
                "{name}"
            );
        }
    }

    #[test]
    fn rejects_xshell_repair_with_content_after_pem_footer() {
        let fixture = xshell_ed25519_key_fixture();

        let trailing_text = format!("{}trailing text\n", fixture.malformed);
        assert!(repair_xshell_openssh_ed25519_private_key(&trailing_text).is_none());

        let second_block = format!("{}{}", fixture.malformed, fixture.malformed);
        assert!(repair_xshell_openssh_ed25519_private_key(&second_block).is_none());

        let whitespace_only = format!("{}\n \n", fixture.malformed);
        assert_eq!(
            repaired_public_key(&whitespace_only),
            fixture.public_key,
            "trailing whitespace must not invalidate the key"
        );
    }

    #[test]
    fn rejects_xshell_repair_with_trailing_binary_bytes() {
        let fixture = xshell_ed25519_key_fixture();
        let mut raw = fixture.malformed_raw.clone();
        raw.extend_from_slice(&[0xde, 0xad]);

        let text = fixture_encode_openssh_private_key(&raw);
        assert!(repair_xshell_openssh_ed25519_private_key(&text).is_none());
    }

    #[test]
    fn rejects_xshell_repair_when_checkints_or_public_keys_do_not_match() {
        let fixture = xshell_ed25519_key_fixture();

        let mismatched_checkints = malformed_with(&fixture, |raw, layout| {
            let first = u32::from_be_bytes(
                raw[layout.first_checkint..layout.first_checkint + 4]
                    .try_into()
                    .expect("first checkint"),
            );
            raw[layout.second_checkint..layout.second_checkint + 4]
                .copy_from_slice(&first.wrapping_add(1).to_be_bytes());
        });
        assert!(repair_xshell_openssh_ed25519_private_key(&mismatched_checkints).is_none());

        let mismatched_inner_public = malformed_with(&fixture, |raw, layout| {
            raw[layout.embedded_public] ^= 0x01;
        });
        assert!(repair_xshell_openssh_ed25519_private_key(&mismatched_inner_public).is_none());

        // The second half of the 64-byte private blob must also match the outer
        // key; corrupting it exercises the embedded-key comparison directly.
        let mismatched_embedded_public = malformed_with(&fixture, |raw, layout| {
            raw[layout.private_key + ED25519_PUBLIC_KEY_LEN] ^= 0x01;
        });
        assert!(repair_xshell_openssh_ed25519_private_key(&mismatched_embedded_public).is_none());

        let mismatched_outer_public = malformed_with(&fixture, |raw, layout| {
            raw[layout.outer_public] ^= 0x01;
        });
        assert!(repair_xshell_openssh_ed25519_private_key(&mismatched_outer_public).is_none());
    }

    #[test]
    fn rejects_xshell_repair_when_seed_no_longer_matches_public_key() {
        let fixture = xshell_ed25519_key_fixture();
        let modified_seed = malformed_with(&fixture, |raw, layout| {
            raw[layout.private_key] ^= 0x01;
        });

        assert!(repair_xshell_openssh_ed25519_private_key(&modified_seed).is_none());
    }

    #[test]
    fn rejects_xshell_repair_with_invalid_padding_or_lengths() {
        let fixture = xshell_ed25519_key_fixture();

        let invalid_padding = malformed_with(&fixture, |raw, layout| {
            raw[layout.padding] = 0x08;
        });
        assert!(repair_xshell_openssh_ed25519_private_key(&invalid_padding).is_none());

        let overflowing_length = malformed_with(&fixture, |raw, layout| {
            raw[layout.private_length_offset..layout.private_length_offset + 4]
                .copy_from_slice(&u32::MAX.to_be_bytes());
        });
        assert!(repair_xshell_openssh_ed25519_private_key(&overflowing_length).is_none());

        let truncated_private_key = malformed_with(&fixture, |raw, layout| {
            let length_offset = layout.private_key - 4;
            raw[length_offset..layout.private_key].copy_from_slice(&63u32.to_be_bytes());
        });
        assert!(repair_xshell_openssh_ed25519_private_key(&truncated_private_key).is_none());
    }

    #[test]
    fn rejects_xshell_repair_for_encrypted_and_non_ed25519_keys() {
        let mut rng = UnwrapErr(SysRng);
        let encrypted = PrivateKey::random(&mut rng, Algorithm::Ed25519)
            .expect("fixture key")
            .encrypt(&mut rng, "secret-pass")
            .expect("fixture encryption")
            .to_openssh(LineEnding::LF)
            .expect("fixture encrypted openssh key")
            .to_string();
        assert!(repair_xshell_openssh_ed25519_private_key(&encrypted).is_none());

        let ecdsa = PrivateKey::random(
            &mut rng,
            Algorithm::Ecdsa {
                curve: russh::keys::ssh_key::EcdsaCurve::NistP256,
            },
        )
        .expect("fixture ECDSA key")
        .to_openssh(LineEnding::LF)
        .expect("fixture ECDSA openssh key")
        .to_string();
        assert!(repair_xshell_openssh_ed25519_private_key(&ecdsa).is_none());
    }
}
