use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
};

use aes::cipher::{BlockDecryptMut, KeyIvInit, block_padding::Pkcs7};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde::Deserialize;
use sha3::{Digest, Sha3_512};
use zeroize::Zeroizing;

use super::{
    ConnectionImportError, ConnectionImportErrorInfo, ConnectionImportSource,
    DEFAULT_IMPORTED_GROUP, ImportedConnectionAuthType, ImportedConnectionDraft,
    ImportedConnectionProtocol, dedupe, deserialize_optional_port, draft_id, export::invalid,
    group_from_segments, parse_windterm_target, xterminal::Credential,
};
use crate::SecretString;

const SOURCE: ConnectionImportSource = ConnectionImportSource::WindTerm;
const MAX_FILE_BYTES: u64 = 16 * 1024 * 1024;
const NOTICE_MASTER_PASSWORD_REQUIRED: &str = "windterm_master_password_required";
const NOTICE_MASTER_PASSWORD_INVALID: &str = "windterm_master_password_invalid";
const NOTICE_PROFILE_CONFIG_MISSING: &str = "windterm_profile_config_missing";
const NOTICE_PASSWORDS_DECRYPT_FAILED: &str = "windterm_passwords_decrypt_failed";
const NOTICE_PASSWORDS_PARTIAL_FAILED: &str = "windterm_passwords_partial_failed";

#[derive(Default)]
pub(super) struct CollectOutcome {
    pub(super) master_password_required: bool,
    pub(super) saved_passwords_matched: usize,
    pub(super) notices: Vec<String>,
}

#[derive(Deserialize)]
struct Profile {
    #[serde(rename = "application.fingerprint")]
    fingerprint: String,
    #[serde(rename = "application.masterPassword", default)]
    master_password: bool,
}

#[derive(Deserialize)]
struct Session {
    #[serde(rename = "session.protocol")]
    protocol: String,
    #[serde(rename = "session.target")]
    target: String,
    #[serde(
        rename = "session.port",
        default,
        deserialize_with = "deserialize_optional_port"
    )]
    port: Option<u16>,
    #[serde(rename = "session.label")]
    label: Option<String>,
    #[serde(rename = "session.group")]
    group: Option<String>,
    #[serde(rename = "session.description")]
    description: Option<String>,
    #[serde(rename = "session.comment")]
    comment: Option<String>,
    #[serde(rename = "session.autoLogin")]
    auto_login: Option<Zeroizing<String>>,
    ssh: Option<Ssh>,
}

#[derive(Default, Deserialize)]
struct Ssh {
    #[serde(rename = "identityFilePath")]
    path: Option<String>,
    #[serde(rename = "identityFilePath.windows")]
    windows: Option<String>,
    #[serde(rename = "identityFilePath.macos")]
    macos: Option<String>,
    #[serde(rename = "identityFilePath.linux")]
    linux: Option<String>,
}

#[derive(Default, Deserialize)]
struct Login {
    #[serde(rename = "session.user")]
    user: Option<String>,
    #[serde(rename = "Password")]
    password: Option<Zeroizing<String>>,
    #[serde(rename = "PasswordEnabled")]
    password_enabled: Option<bool>,
    #[serde(rename = "Public Key")]
    key: Option<PublicKey>,
}

#[derive(Default, Deserialize)]
struct PublicKey {
    #[serde(rename = "windows.path")]
    windows_path: Option<String>,
    #[serde(rename = "windows.pass")]
    windows_pass: Option<Zeroizing<String>>,
    #[serde(rename = "macos.path")]
    macos_path: Option<String>,
    #[serde(rename = "macos.pass")]
    macos_pass: Option<Zeroizing<String>>,
    #[serde(rename = "linux.path")]
    linux_path: Option<String>,
    #[serde(rename = "linux.pass")]
    linux_pass: Option<Zeroizing<String>>,
    path: Option<String>,
    pass: Option<Zeroizing<String>>,
}

pub(super) fn collect(
    paths: &[String],
    selected_ids: Option<&HashSet<String>>,
    master_password: Option<&SecretString>,
    drafts: &mut Vec<ImportedConnectionDraft>,
    errors: &mut Vec<ConnectionImportErrorInfo>,
    out_credentials: &mut HashMap<String, Credential>,
) -> CollectOutcome {
    let mut outcome = CollectOutcome::default();
    let master_password = master_password.filter(|pw| !pw.is_empty());
    let explicit = paths.iter().map(Path::new).find(|p| is_config(p));
    let mut seen = HashSet::new();
    for path in paths.iter().map(Path::new).filter(|p| !is_config(p)) {
        let files = match session_files(path) {
            Ok(files) => files,
            Err(error) => {
                errors.push(ConnectionImportErrorInfo {
                    source_path: path.display().to_string(),
                    message: error.to_string(),
                });
                continue;
            }
        };
        for file in files {
            if !seen.insert(file.clone()) {
                continue;
            }
            if let Err(error) = collect_file(
                &file,
                explicit,
                master_password,
                selected_ids,
                drafts,
                out_credentials,
                &mut outcome,
            ) {
                errors.push(ConnectionImportErrorInfo {
                    source_path: file.display().to_string(),
                    message: error.to_string(),
                });
            }
        }
    }
    outcome.notices = dedupe(outcome.notices);
    outcome
}

fn is_config(path: &Path) -> bool {
    path.file_name()
        .is_some_and(|name| name.eq_ignore_ascii_case("user.config"))
}

fn session_files(path: &Path) -> Result<Vec<PathBuf>, ConnectionImportError> {
    if !path.is_dir() {
        return Ok(vec![path.to_owned()]);
    }
    // Limit discovery to WindTerm's profile layout, not arbitrary JSON below the chosen directory.
    let mut files = vec![
        path.join("user.sessions"),
        path.join("terminal/user.sessions"),
    ];
    let profiles = path.join("profiles");
    if profiles.is_dir() {
        let read_error = |error: std::io::Error| ConnectionImportError::Read {
            path: profiles.display().to_string(),
            message: error.to_string(),
        };
        for entry in fs::read_dir(&profiles).map_err(read_error)? {
            files.push(
                entry
                    .map_err(read_error)?
                    .path()
                    .join("terminal/user.sessions"),
            );
        }
    }
    files.retain(|file| file.is_file());
    files.sort();
    if files.is_empty() {
        return Err(ConnectionImportError::InvalidPath(
            path.display().to_string(),
        ));
    }
    Ok(files)
}

fn config_path(file: &Path, explicit: Option<&Path>) -> Option<PathBuf> {
    let dir = file.parent()?;
    let local = dir.join("user.config");
    if local.is_file() {
        return Some(local);
    }
    if dir
        .file_name()
        .is_some_and(|name| name.eq_ignore_ascii_case("terminal"))
        && let Some(parent) = dir.parent()
    {
        let config = parent.join("user.config");
        if config.is_file() {
            return Some(config);
        }
    }
    explicit.map(Path::to_owned)
}

fn read_jsonc(path: &Path) -> Result<Zeroizing<Vec<u8>>, ConnectionImportError> {
    use std::io::Read as _;

    let read_error = |error: std::io::Error| ConnectionImportError::Read {
        path: path.display().to_string(),
        message: error.to_string(),
    };
    let file = fs::File::open(path).map_err(read_error)?;
    let mut bytes = Zeroizing::new(Vec::new());
    file.take(MAX_FILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(read_error)?;
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err(invalid(path, "WindTerm file exceeds size limit"));
    }
    // Blank comments in place so quoted URLs, escaped quotes and plaintext logins stay intact.
    if bytes.starts_with(b"\xef\xbb\xbf") {
        bytes[..3].fill(b' ');
    }
    let mut quoted = false;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' if quoted => i += 2,
            b'"' => {
                quoted = !quoted;
                i += 1;
            }
            b'/' if !quoted && bytes.get(i + 1) == Some(&b'/') => {
                let start = i;
                while i < bytes.len() && !matches!(bytes[i], b'\n' | b'\r') {
                    i += 1;
                }
                bytes[start..i].fill(b' ');
            }
            b'/' if !quoted && bytes.get(i + 1) == Some(&b'*') => {
                let end = bytes[i + 2..]
                    .windows(2)
                    .position(|w| w == b"*/")
                    .ok_or_else(|| invalid(path, "Unterminated WindTerm comment"))?;
                bytes[i..i + end + 4].fill(b' ');
                i += end + 4;
            }
            _ => i += 1,
        }
    }
    Ok(bytes)
}

enum ProfileKey {
    MissingConfig,
    NeedsPassword,
    Ready {
        material: Zeroizing<[u8; 48]>,
        protected: bool,
    },
}

impl ProfileKey {
    fn load(file: &Path, explicit: Option<&Path>, password: Option<&SecretString>) -> Self {
        let profile = config_path(file, explicit)
            .and_then(|path| read_jsonc(&path).ok())
            .and_then(|bytes| serde_json::from_slice::<Profile>(&bytes).ok())
            .filter(|p| !p.fingerprint.trim().is_empty());
        let Some(profile) = profile else {
            return Self::MissingConfig;
        };
        let password = if profile.master_password {
            let Some(password) = password else {
                return Self::NeedsPassword;
            };
            password.expose_secret().as_bytes()
        } else {
            b""
        };
        Self::Ready {
            material: derive_material(password, profile.fingerprint.as_bytes()),
            protected: profile.master_password,
        }
    }
}

fn collect_file(
    path: &Path,
    explicit: Option<&Path>,
    master_password: Option<&SecretString>,
    selected_ids: Option<&HashSet<String>>,
    drafts: &mut Vec<ImportedConnectionDraft>,
    out_credentials: &mut HashMap<String, Credential>,
    outcome: &mut CollectOutcome,
) -> Result<(), ConnectionImportError> {
    let content = read_jsonc(path)?;
    // Borrow each entry from the wiped source; never put autoLogin into an owned JSON tree.
    let sessions: Vec<&serde_json::value::RawValue> = serde_json::from_slice(&content)
        .map_err(|_| invalid(path, "Invalid WindTerm sessions JSON"))?;
    let mut occurrences = HashMap::new();
    let mut profile = None;
    let mut succeeded = 0;
    let mut failed = 0;
    for raw in sessions {
        let Ok(session) = serde_json::from_str::<Session>(raw.get()) else {
            continue;
        };
        if !session.protocol.eq_ignore_ascii_case("ssh") {
            continue;
        }
        let (host, username) = parse_windterm_target(&session.target);
        if host.is_empty() {
            continue;
        }
        let value = session
            .auto_login
            .as_deref()
            .map(|s| s.trim())
            .unwrap_or_default();
        let login = if value.is_empty() {
            None
        } else if value.starts_with('{')
            && let Ok(login) = serde_json::from_str(value)
        {
            Some(login)
        } else {
            // Derive once per file and only for encrypted SSH logins. Plaintext never proves a key.
            match profile.get_or_insert_with(|| ProfileKey::load(path, explicit, master_password)) {
                ProfileKey::Ready { material, .. } => {
                    let login = decrypt_login(value, material);
                    if login.is_some() {
                        succeeded += 1;
                    } else {
                        failed += 1;
                    }
                    login
                }
                _ => None,
            }
        };
        let (mut draft, credential) =
            session.draft(path, host, username, login.unwrap_or_default());
        let count = occurrences.entry(draft.id.clone()).or_insert(0usize);
        if *count > 0 {
            draft.id.push_str(&format!(":{count}"));
        }
        *count += 1;
        if let Some(credential) = credential {
            outcome.saved_passwords_matched += 1;
            if selected_ids.is_some_and(|ids| ids.contains(&draft.id)) {
                out_credentials.insert(draft.id.clone(), credential);
            }
        }
        drafts.push(draft);
    }
    if occurrences.is_empty() {
        return Err(invalid(path, "No SSH sessions found in WindTerm export"));
    }
    let notice = match profile {
        Some(ProfileKey::MissingConfig) => NOTICE_PROFILE_CONFIG_MISSING,
        Some(ProfileKey::NeedsPassword) => {
            outcome.master_password_required = true;
            NOTICE_MASTER_PASSWORD_REQUIRED
        }
        Some(ProfileKey::Ready { protected, .. }) if failed > 0 => {
            if succeeded > 0 {
                NOTICE_PASSWORDS_PARTIAL_FAILED
            } else if protected {
                NOTICE_MASTER_PASSWORD_INVALID
            } else {
                NOTICE_PASSWORDS_DECRYPT_FAILED
            }
        }
        _ => return Ok(()),
    };
    outcome.notices.push(notice.to_owned());
    Ok(())
}

fn nonempty(value: &str) -> bool {
    !value.trim().is_empty()
}

impl Session {
    fn draft(
        self,
        path: &Path,
        host: String,
        username: String,
        login: Login,
    ) -> (ImportedConnectionDraft, Option<Credential>) {
        let password = login
            .password
            .filter(|pw| login.password_enabled != Some(false) && !pw.is_empty());
        let (key_path, credential) = if let Some(password) = password {
            (None, Some(Credential::Password(password.into())))
        } else if let Some((path, pass)) = login
            .key
            .unwrap_or_default()
            .resolve(self.ssh.unwrap_or_default())
        {
            // Exported paths are references, never permission to read or copy a private key.
            let credential = pass.map(|pass| Credential::Key {
                path: path.clone(),
                selected_file: None,
                passphrase: Some(pass.into()),
            });
            (Some(path), credential)
        } else {
            (None, None)
        };
        let mut draft = ImportedConnectionDraft {
            id: String::new(),
            source: SOURCE,
            source_path: path.display().to_string(),
            name: self
                .label
                .filter(|s| nonempty(s))
                .unwrap_or_else(|| host.clone()),
            group: self
                .group
                .and_then(|s| group_from_segments(s.split('>')))
                .or_else(|| Some(DEFAULT_IMPORTED_GROUP.to_owned())),
            protocol: ImportedConnectionProtocol::Ssh,
            host,
            port: self.port.unwrap_or(22),
            username: login.user.filter(|s| nonempty(s)).unwrap_or(username),
            domain: None,
            initial_remote_path: None,
            auth_type: if key_path.is_some() {
                ImportedConnectionAuthType::Key
            } else {
                ImportedConnectionAuthType::Password
            },
            key_path,
            cert_path: None,
            proxy_chain: Vec::new(),
            tags: vec![SOURCE.tag().to_owned()],
            warnings: Vec::new(),
            unsupported_fields: Vec::new(),
            duplicate: false,
            importable: true,
            has_password: credential.is_some(),
            has_saved_password: credential.is_some(),
            note: self
                .description
                .filter(|s| nonempty(s))
                .or_else(|| self.comment.filter(|s| nonempty(s))),
        };
        draft.id = draft_id(&draft);
        (draft, credential)
    }
}

impl PublicKey {
    fn resolve(self, ssh: Ssh) -> Option<(String, Option<Zeroizing<String>>)> {
        // Prefer a passphrase paired with the chosen path, including an ssh path fallback.
        let mut entries = [
            (self.windows_path, self.windows_pass, ssh.windows),
            (self.macos_path, self.macos_pass, ssh.macos),
            (self.linux_path, self.linux_pass, ssh.linux),
            (self.path, self.pass, ssh.path),
        ];
        if cfg!(target_os = "macos") {
            entries.swap(0, 1);
        } else if !cfg!(windows) {
            entries.swap(0, 2);
        }
        let find_path = |path: &Option<String>| path.as_deref().is_some_and(nonempty);
        let index = entries
            .iter()
            .position(|(path, _, _)| find_path(path))
            .or_else(|| entries.iter().position(|(_, _, path)| find_path(path)))?;
        let (path, pass, fallback) = &mut entries[index];
        let path = path
            .take()
            .filter(|s| nonempty(s))
            .or_else(|| fallback.take())?;
        let pass = pass.take().filter(|s| !s.is_empty()).or_else(|| {
            entries
                .into_iter()
                .filter_map(|(_, pass, _)| pass)
                .find(|s| !s.is_empty())
        });
        Some((expand_home(path), pass))
    }
}

fn expand_home(path: String) -> String {
    if !path.starts_with("~/") && !path.contains("$(HomeDir)") && !path.contains("${HomeDir}") {
        return path;
    }
    let Some(home) = dirs::home_dir() else {
        return path;
    };
    let home = home.to_string_lossy();
    let path = path
        .replace("$(HomeDir)", &home)
        .replace("${HomeDir}", &home);
    if let Some(rest) = path.strip_prefix("~/") {
        format!("{home}/{rest}")
    } else {
        path
    }
}

fn decrypt_login(value: &str, material: &[u8; 48]) -> Option<Login> {
    // In-place decryption keeps both ciphertext and plaintext in one wiped allocation,
    // including on invalid padding, UTF-8 or JSON.
    let mut buffer = Zeroizing::new(Vec::new());
    STANDARD.decode_vec(value, &mut buffer).ok()?;
    let (key, iv) = material.split_at(32);
    let plaintext = cbc::Decryptor::<aes::Aes256>::new_from_slices(key, iv)
        .ok()?
        .decrypt_padded_mut::<Pkcs7>(&mut buffer)
        .ok()?;
    let json = std::str::from_utf8(plaintext).ok()?.trim();
    if !json.starts_with('{') {
        return None;
    }
    serde_json::from_str(json).ok()
}

fn derive_material(password: &[u8], salt: &[u8]) -> Zeroizing<[u8; 48]> {
    // RFC 2104 uses SHA3-512's 72-byte rate, not the 64-byte digest size.
    let mut key = Zeroizing::new([0u8; 72]);
    if password.len() > key.len() {
        let mut digest = Zeroizing::new([0u8; 64]);
        Sha3_512::new_with_prefix(password).finalize_into((&mut *digest).into());
        key[..64].copy_from_slice(&*digest);
    } else {
        key[..password.len()].copy_from_slice(password);
    }
    let mut ipad = Zeroizing::new([0x36u8; 72]);
    let mut opad = Zeroizing::new([0x5cu8; 72]);
    for i in 0..key.len() {
        ipad[i] ^= key[i];
        opad[i] ^= key[i];
    }
    // Pre-absorb the pads once. The sha3 zeroize feature wipes cloned hash states on drop.
    let inner = Sha3_512::new_with_prefix(&*ipad);
    let outer = Sha3_512::new_with_prefix(&*opad);
    let hmac = |input: Sha3_512, out: &mut [u8; 64]| {
        let mut digest = Zeroizing::new([0u8; 64]);
        input.finalize_into((&mut *digest).into());
        outer
            .clone()
            .chain_update(&*digest)
            .finalize_into(out.into());
    };

    // RFC 2898: the key and IV fit in block 1, so no second block is needed.
    let mut u = Zeroizing::new([0u8; 64]);
    hmac(
        inner
            .clone()
            .chain_update(salt)
            .chain_update(1u32.to_be_bytes()),
        &mut u,
    );
    let mut t = u.clone();
    for _ in 1..100_000 {
        hmac(inner.clone().chain_update(&*u), &mut u);
        for (byte, next) in t.iter_mut().zip(u.iter()) {
            *byte ^= next;
        }
    }
    let mut material = Zeroizing::new([0u8; 48]);
    material.copy_from_slice(&t[..48]);
    material
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        ConnectionImportApplyRequest, ConnectionImportDuplicateStrategy, ConnectionStore,
        apply_connection_import, preview_connection_import_with_password,
    };

    const MASTER: &str = "wind-master-2026";
    const FINGERPRINT: &str = "fp-0123456789abcdef";

    #[test]
    fn pbkdf2_sha3_512_matches_independent_key_and_iv_vectors() {
        // Python hashlib.pbkdf2_hmac("sha3_512", password, fingerprint, 100000, 48).
        for (password, expected) in [
            (
                MASTER,
                "5caf9011d612ae151cfd61c181b05f9863830f1d0d90a99228c265e162c63b47f91e0da8a0a26b74d38e02e655d9f812",
            ),
            (
                "",
                "581c1957629a9bd2fade002b0cd0f30d59d24c072456cafa53b9d75fceaea731b5cc61ba4bffffc890b04d6b9f880ff1",
            ),
        ] {
            let actual = derive_material(password.as_bytes(), FINGERPRINT.as_bytes());
            assert!(actual.iter().enumerate().all(|(i, byte)| {
                *byte == u8::from_str_radix(&expected[2 * i..2 * i + 2], 16).unwrap()
            }));
        }
    }

    #[test]
    fn protected_profile_keeps_hosts_locked_and_applies_secrets_only_to_the_store() {
        let dir = tempfile::tempdir().unwrap();
        let profile = dir.path().join("profiles/default.v10");
        let terminal = profile.join("terminal");
        fs::create_dir_all(&terminal).unwrap();
        fs::write(
            profile.join("user.config"),
            concat!(
                "\u{feff}{ // profile\n",
                r#""application.fingerprint":"fp-0123456789abcdef", /* protected */ "application.masterPassword":true}"#,
            ),
        ).unwrap();
        // Synthetic logins encrypted by OpenSSL AES-256-CBC with the Python vector above.
        fs::write(
            terminal.join("user.sessions"),
            r#"[
              {"session.protocol":"ssh","session.target":"old@edge.example",
               "session.autoLogin":"OdJkDUH4i1c5Vr21on+kup+jUCwwiPV8dU441GA5lXJYKfYgOnH2tpPVOnrBiIVvx7Dgw+60mkRXvG0e3cE+xw=="},
              {"session.protocol":"SSH","session.target":"ops@key.example",
               "session.autoLogin":"2vHHk9i+e8NBHcvIIM4UXz+Wo1vekv1cUyrtpyJzGXvb+dTmWIFDVJhhStwSKXBnmlpcwVdNCvnQGUiJ9ElkamXXgF1KIikq8O9hewyT/LV/l2LBlH9aXOuhSDA1yidSTZTQdtERIV8BkmmvOh9IP/s6ZaGktfjBA3JajusoF38="}
            ]"#,
        ).unwrap();

        let paths = vec![profile.display().to_string()];
        let wrong = SecretString::new("incorrect");
        let right = SecretString::new(MASTER);
        let preview = |password| {
            preview_connection_import_with_password(SOURCE, &paths, &HashSet::new(), password)
                .unwrap()
        };
        let locked = preview(None);
        let invalid = preview(Some(&wrong));
        assert!(locked.master_password_required);
        assert_eq!(locked.notices, [NOTICE_MASTER_PASSWORD_REQUIRED]);
        assert_eq!(invalid.notices, [NOTICE_MASTER_PASSWORD_INVALID]);
        let unlocked = preview(Some(&right));
        let secrets = [
            MASTER,
            "synthetic-wind-pw",
            "synthetic-wind-key",
            "unused-password",
        ];
        for result in [&locked, &invalid, &unlocked] {
            assert_eq!(result.importable, 2);
            let json = serde_json::to_string(result).unwrap();
            let debug = format!("{result:?}");
            for secret in secrets {
                assert!(!json.contains(secret) && !debug.contains(secret));
            }
        }
        for result in [&locked, &invalid] {
            assert_eq!(result.saved_passwords_matched, 0);
            assert_eq!(result.drafts[0].username, "old");
            assert!(
                result
                    .drafts
                    .iter()
                    .all(|d| !d.has_password && !d.has_saved_password)
            );
        }
        assert_eq!(unlocked.saved_passwords_matched, 2);
        assert!(unlocked.notices.is_empty());
        assert!(
            unlocked
                .drafts
                .iter()
                .all(|d| d.has_password && d.has_saved_password)
        );
        assert_eq!(unlocked.drafts[0].username, "deploy");
        assert_eq!(
            unlocked.drafts[0].auth_type,
            ImportedConnectionAuthType::Password
        );
        assert_eq!(
            unlocked.drafts[1].auth_type,
            ImportedConnectionAuthType::Key
        );
        let key_path = format!("{}/.ssh/wind", dirs::home_dir().unwrap().display());
        assert_eq!(unlocked.drafts[1].key_path.as_ref(), Some(&key_path));

        let catalog = dir.path().join("connections.json");
        let mut store = ConnectionStore::load(catalog.clone()).unwrap();
        let request = ConnectionImportApplyRequest {
            source: SOURCE,
            paths,
            selected_draft_ids: unlocked.drafts.iter().map(|d| d.id.clone()).collect(),
            duplicate_strategy: ConnectionImportDuplicateStrategy::Skip,
            target_group: None,
            master_password: Some(right),
        };
        let result = apply_connection_import(&mut store, request).unwrap();
        assert_eq!(result.imported, 2);
        let edge = store
            .connections()
            .iter()
            .find(|c| c.host == "edge.example")
            .unwrap();
        let key = store
            .connections()
            .iter()
            .find(|c| c.host == "key.example")
            .unwrap();
        assert!(store.get_connection_password(&edge.id).unwrap() == "synthetic-wind-pw");
        assert!(store.get_connection_passphrase(&key.id).unwrap().unwrap() == "synthetic-wind-key");
        let persisted = fs::read_to_string(catalog).unwrap();
        for secret in secrets {
            assert!(!persisted.contains(secret));
        }
    }

    #[test]
    fn unprotected_profile_ignores_stray_password_and_counts_only_decrypted_logins() {
        let dir = tempfile::tempdir().unwrap();
        let terminal = dir.path().join("profiles/default.v10/terminal");
        fs::create_dir_all(&terminal).unwrap();
        fs::write(
            terminal.join("user.config"),
            r#"{"application.fingerprint":"fp-0123456789abcdef","application.masterPassword":false}"#,
        ).unwrap();
        fs::write(
            terminal.join("user.sessions"),
            r#"[
              {"session.protocol":"ssh","session.target":"backup.example",
               "session.autoLogin":"uUeB28bh9cITfkGTXHVQQpx1T3upCi2ZehS0yVQ6YlpbbkfZv0BQA1oufBEq9fgNBbDkYyhEwm21IU6bcYU4Xw=="},
              {"session.protocol":"ssh","session.target":"broken.example","session.autoLogin":"bad!"}
            ]"#,
        ).unwrap();
        let preview = preview_connection_import_with_password(
            SOURCE,
            &[dir.path().display().to_string()],
            &HashSet::new(),
            Some(&SecretString::new("stray")),
        )
        .unwrap();
        assert_eq!(preview.importable, 2);
        assert_eq!(preview.notices, [NOTICE_PASSWORDS_PARTIAL_FAILED]);
        assert_eq!(preview.saved_passwords_matched, 1);
        assert_eq!(preview.drafts[0].username, "backup");
        assert!(preview.drafts[0].has_saved_password);
        assert!(!preview.drafts[1].has_saved_password);
        assert!(
            !serde_json::to_string(&preview)
                .unwrap()
                .contains("synthetic-zero-pw")
        );
    }

    #[test]
    fn missing_config_preserves_hosts_and_plaintext_logins_with_distinct_selection_ids() {
        use super::super::collect_connection_import;

        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("user.sessions");
        fs::write(
            &file,
            concat!(
                "\u{feff}",
                r#"[ // only one of these logins needs the missing config
              {"session.protocol":"SSH","session.target":"locked.example",
               "ssh":{"identityFilePath":"fallback.key"},"session.autoLogin":"AQIDBA=="},
              {"session.protocol":"SSH","session.target":"same.example",
               "session.autoLogin":"{\"Password\":\"first-login\"}"},
              /* separate bookmark */
              {"session.protocol":"ssh","session.target":"same.example",
               "session.comment":"https://example.org/a/*b*/",
               "session.autoLogin":"{\"Password\":\"second//login\"}"}
            ]"#
            ),
        )
        .unwrap();
        let paths = vec![file.display().to_string()];
        let (preview, credentials) =
            collect_connection_import(SOURCE, &paths, &HashSet::new(), None, None).unwrap();
        assert!(credentials.is_empty());
        assert_eq!(preview.notices, [NOTICE_PROFILE_CONFIG_MISSING]);
        assert_eq!(preview.importable, 3);
        assert_eq!(preview.saved_passwords_matched, 2);
        let drafts = &preview.drafts;
        assert_eq!(drafts[0].host, "locked.example");
        assert!(!drafts[0].has_password);
        assert_eq!(drafts[0].key_path.as_deref(), Some("fallback.key"));
        assert_eq!(
            drafts[2].note.as_deref(),
            Some("https://example.org/a/*b*/")
        );
        assert_eq!(drafts[2].id, format!("{}:1", drafts[1].id));
        let json = serde_json::to_string(&preview).unwrap();
        assert!(!json.contains("first-login") && !json.contains("second//login"));
        let selected = HashSet::from([drafts[2].id.clone()]);
        let (_, mut credentials) =
            collect_connection_import(SOURCE, &paths, &HashSet::new(), Some(&selected), None)
                .unwrap();
        assert_eq!(credentials.len(), 1);
        assert!(
            credentials
                .remove(&drafts[2].id)
                .unwrap()
                .into_password()
                .unwrap()
                == "second//login"
        );
    }
}
