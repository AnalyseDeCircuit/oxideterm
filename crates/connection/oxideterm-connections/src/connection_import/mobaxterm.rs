use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::Path,
};

use aes::{
    Aes256,
    cipher::{BlockEncrypt, KeyInit, generic_array::GenericArray},
};
use base64::{
    Engine as _,
    alphabet::STANDARD as STANDARD_ALPHABET,
    engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig},
};
use sha2::{Digest, Sha512};
use zeroize::{Zeroize, Zeroizing};

use crate::SecretString;

use super::{
    ConnectionImportError, ConnectionImportErrorInfo, ConnectionImportSource,
    DEFAULT_IMPORTED_GROUP, ImportedConnectionAuthType, ImportedConnectionDraft,
    ImportedConnectionProtocol, dedupe, draft_id, group_from_segments, read_sensitive_text_file,
    unquote, xterminal,
};

const SOURCE: ConnectionImportSource = ConnectionImportSource::MobaXterm;
const WEAK_KEY_TEMPLATE: &[u8; 16] = b"0d5e9n1348/U2+67";
const WEAK_KEY_ALPHABET: &[u8] =
    b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz+/";

pub(super) const NOTICE_MASTER_PASSWORD_REQUIRED: &str = "mobaxterm_master_password_required";
pub(super) const NOTICE_MASTER_PASSWORD_INVALID: &str = "mobaxterm_master_password_invalid";
pub(super) const NOTICE_PASSWORDS_IN_REGISTRY: &str = "mobaxterm_passwords_in_registry";
pub(super) const NOTICE_PASSWORDS_DECRYPT_FAILED: &str = "mobaxterm_passwords_decrypt_failed";
pub(super) const NOTICE_PASSWORDS_UNMATCHED: &str = "mobaxterm_passwords_unmatched";
pub(super) const NOTICE_PASSWORDS_PARTIAL_FAILED: &str = "mobaxterm_passwords_partial_failed";

struct RawCredentialEntry {
    username: String,
    ciphertext: Zeroizing<String>,
}

struct MobaSections {
    bookmarks: Vec<(String, BTreeMap<String, String>)>,
    passwords: BTreeMap<String, Zeroizing<String>>,
    credentials: BTreeMap<String, RawCredentialEntry>,
    session_p: Option<Zeroizing<String>>,
    sys_username: Option<String>,
    sys_hostname: Option<String>,
    passwords_in_registry: bool,
    has_sesspass: bool,
}

#[derive(Default)]
pub(super) struct MobaCollectOutcome {
    pub(super) master_password_required: bool,
    pub(super) saved_passwords_matched: usize,
    pub(super) notices: Vec<String>,
}

struct ParsedDraft {
    draft: ImportedConnectionDraft,
    credential_ref: Option<String>,
}

struct ParsedPasswordKey<'a> {
    protocol: Option<String>,
    username: Option<&'a str>,
    hostname: Option<&'a str>,
}

pub(super) fn collect(
    paths: &[String],
    selected_ids: Option<&HashSet<String>>,
    master_password: Option<&SecretString>,
    drafts: &mut Vec<ImportedConnectionDraft>,
    errors: &mut Vec<ConnectionImportErrorInfo>,
    credentials: &mut HashMap<String, xterminal::Credential>,
) -> MobaCollectOutcome {
    let mut outcome = MobaCollectOutcome::default();
    let master_password = master_password.filter(|value| !value.is_empty());

    for path in paths {
        let file_path = Path::new(path);
        if file_path.is_dir() {
            errors.push(ConnectionImportErrorInfo {
                source_path: path.clone(),
                message: ConnectionImportError::InvalidPath(path.clone()).to_string(),
            });
            continue;
        }
        match collect_file(
            file_path,
            selected_ids,
            master_password,
            drafts,
            credentials,
            &mut outcome,
        ) {
            Ok(()) => {}
            Err(error) => errors.push(ConnectionImportErrorInfo {
                source_path: path.clone(),
                message: error.to_string(),
            }),
        }
    }

    outcome.notices = dedupe(outcome.notices);
    outcome
}

fn collect_file(
    path: &Path,
    selected_ids: Option<&HashSet<String>>,
    master_password: Option<&SecretString>,
    out_drafts: &mut Vec<ImportedConnectionDraft>,
    out_credentials: &mut HashMap<String, xterminal::Credential>,
    outcome: &mut MobaCollectOutcome,
) -> Result<(), ConnectionImportError> {
    let content = read_sensitive_text_file(path)?;
    let sections = parse_moba_sections(&content);
    drop(content);

    let mut parsed_drafts = Vec::new();
    for (section_name, entries) in &sections.bookmarks {
        let group = entries
            .get("SubRep")
            .and_then(|value| group_from_segments(value.split('\\')));
        let mut group_warnings = Vec::new();
        let mut group_unsupported_fields = Vec::new();
        if entries.contains_key("ImgNum") {
            group_warnings.push("MobaXterm icon number was not imported".to_string());
            group_unsupported_fields.push("ImgNum".to_string());
        }

        for (name, value) in entries {
            if name == "SubRep" || name == "ImgNum" {
                continue;
            }
            if let Some(mut item) = parse_mobaxterm_entry(
                path,
                section_name,
                name,
                value,
                &sections.credentials,
                group.clone(),
                group_warnings.clone(),
                group_unsupported_fields.clone(),
            ) {
                item.draft.id = draft_id(&item.draft);
                parsed_drafts.push(item);
            }
        }
    }

    if parsed_drafts.is_empty() {
        return Err(ConnectionImportError::Parse {
            path: path.display().to_string(),
            message: "No SSH bookmarks found in MobaXterm export".to_string(),
        });
    }

    attach_passwords(
        &mut parsed_drafts,
        &sections,
        selected_ids,
        master_password,
        out_credentials,
        outcome,
    );

    out_drafts.extend(parsed_drafts.into_iter().map(|item| item.draft));
    Ok(())
}

fn parse_moba_sections(content: &str) -> MobaSections {
    let mut bookmarks: Vec<(String, BTreeMap<String, String>)> = Vec::new();
    let mut bookmark_indices: HashMap<String, usize> = HashMap::new();
    let mut passwords: BTreeMap<String, Zeroizing<String>> = BTreeMap::new();
    let mut credentials: BTreeMap<String, RawCredentialEntry> = BTreeMap::new();
    let mut session_p: Option<Zeroizing<String>> = None;
    let mut sys_username: Option<String> = None;
    let mut sys_hostname: Option<String> = None;
    let mut passwords_in_registry = false;
    let mut has_sesspass = false;
    let mut current_section = String::new();

    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
            continue;
        }
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            current_section = trimmed[1..trimmed.len() - 1].trim().to_string();
            if current_section.starts_with("Bookmarks")
                && !bookmark_indices.contains_key(&current_section)
            {
                let index = bookmarks.len();
                bookmark_indices.insert(current_section.clone(), index);
                bookmarks.push((current_section.clone(), BTreeMap::new()));
            }
            continue;
        }
        let Some((raw_key, raw_value)) = trimmed.split_once('=') else {
            continue;
        };
        let key = raw_key.trim();
        let value = raw_value.trim();

        if current_section.starts_with("Bookmarks") {
            if let Some(&index) = bookmark_indices.get(&current_section) {
                bookmarks[index].1.insert(key.to_string(), unquote(value));
            }
        } else if current_section.eq_ignore_ascii_case("Misc") {
            let unquoted = unquote(value);
            if key.eq_ignore_ascii_case("SessionP") && !unquoted.is_empty() {
                session_p = Some(Zeroizing::new(unquoted));
            } else if key.eq_ignore_ascii_case("MPSetAccount") && !unquoted.is_empty() {
                sys_username = Some(unquoted);
            } else if key.eq_ignore_ascii_case("MPSetComputer") && !unquoted.is_empty() {
                sys_hostname = Some(unquoted);
            } else if key.eq_ignore_ascii_case("PasswordsInRegistry") {
                passwords_in_registry = matches!(unquoted.as_str(), "1" | "true" | "TRUE");
            }
        } else if current_section.eq_ignore_ascii_case("Sesspass") {
            if !key.is_empty() && !value.is_empty() {
                has_sesspass = true;
                if sys_username.is_none()
                    && sys_hostname.is_none()
                    && let Some((account, computer)) = key.split_once('@')
                    && !account.is_empty()
                    && !computer.is_empty()
                {
                    sys_username = Some(account.to_string());
                    sys_hostname = Some(computer.to_string());
                }
            }
        } else if current_section.eq_ignore_ascii_case("Passwords") {
            if !key.is_empty() && !value.is_empty() {
                passwords.insert(key.to_string(), Zeroizing::new(unquote(value)));
            }
        } else if current_section.eq_ignore_ascii_case("Credentials")
            && !key.is_empty()
            && let Some((username, ciphertext)) = unquote(value).split_once(':')
            && !ciphertext.is_empty()
        {
            credentials.insert(
                key.to_string(),
                RawCredentialEntry {
                    username: username.trim().to_string(),
                    ciphertext: Zeroizing::new(ciphertext.trim().to_string()),
                },
            );
        }
    }

    MobaSections {
        bookmarks,
        passwords,
        credentials,
        session_p,
        sys_username,
        sys_hostname,
        passwords_in_registry,
        has_sesspass,
    }
}

#[allow(clippy::too_many_arguments)]
fn parse_mobaxterm_entry(
    path: &Path,
    section_name: &str,
    name: &str,
    value: &str,
    credentials: &BTreeMap<String, RawCredentialEntry>,
    group: Option<String>,
    warnings: Vec<String>,
    unsupported_fields: Vec<String>,
) -> Option<ParsedDraft> {
    let body = value.trim().strip_prefix('#')?;
    let (type_marker, rest) = body.split_once('%')?;
    if !type_marker.starts_with("109") {
        return None;
    }
    let fields = rest.split('%').collect::<Vec<_>>();
    if fields.len() < 3 {
        return None;
    }
    let host = fields[0].trim();
    if host.is_empty() {
        return None;
    }
    let port = fields[1].trim().parse::<u16>().unwrap_or(22);
    let raw_username = fields.get(2).map(|value| value.trim()).unwrap_or("");
    let (username, credential_ref) = resolve_bookmark_username(raw_username, credentials);

    Some(ParsedDraft {
        draft: ImportedConnectionDraft {
            id: String::new(),
            source: SOURCE,
            source_path: format!("{}:{section_name}/{name}", path.display()),
            name: name.to_string(),
            group: group.or_else(|| Some(DEFAULT_IMPORTED_GROUP.to_string())),
            protocol: ImportedConnectionProtocol::Ssh,
            host: host.to_string(),
            port,
            username,
            domain: None,
            initial_remote_path: None,
            auth_type: ImportedConnectionAuthType::Password,
            key_path: None,
            cert_path: None,
            proxy_chain: Vec::new(),
            tags: vec![SOURCE.tag().to_string()],
            warnings: dedupe(warnings),
            unsupported_fields: dedupe(unsupported_fields),
            duplicate: false,
            importable: true,
            note: None,
            has_password: false,
            has_saved_password: false,
        },
        credential_ref,
    })
}

fn resolve_bookmark_username(
    raw_username: &str,
    credentials: &BTreeMap<String, RawCredentialEntry>,
) -> (String, Option<String>) {
    if let Some(cred_name) = raw_username
        .strip_prefix('[')
        .and_then(|value| value.strip_suffix(']'))
        && let Some(entry) = credentials.get(cred_name)
    {
        let resolved = if entry.username.is_empty() {
            "root".to_string()
        } else {
            entry.username.clone()
        };
        return (resolved, Some(cred_name.to_string()));
    }
    if raw_username.is_empty() {
        ("root".to_string(), None)
    } else {
        (raw_username.to_string(), None)
    }
}

fn attach_passwords(
    parsed_drafts: &mut [ParsedDraft],
    sections: &MobaSections,
    selected_ids: Option<&HashSet<String>>,
    master_password: Option<&SecretString>,
    out_credentials: &mut HashMap<String, xterminal::Credential>,
    outcome: &mut MobaCollectOutcome,
) {
    let has_ciphertext = !sections.passwords.is_empty() || !sections.credentials.is_empty();
    if sections.passwords_in_registry && !has_ciphertext {
        outcome
            .notices
            .push(NOTICE_PASSWORDS_IN_REGISTRY.to_string());
        return;
    }
    if !has_ciphertext {
        return;
    }
    if master_password.is_none() && sections.has_sesspass {
        outcome.master_password_required = true;
        outcome
            .notices
            .push(NOTICE_MASTER_PASSWORD_REQUIRED.to_string());
        return;
    }

    let fallback_sys_user = sections
        .sys_username
        .clone()
        .or_else(|| Some(whoami::username()).filter(|value| !value.is_empty()));
    let fallback_sys_host = sections.sys_hostname.clone().or_else(|| {
        whoami::fallible::hostname()
            .ok()
            .filter(|value| !value.is_empty())
    });

    let mut decrypted_passwords: HashMap<String, SecretString> = HashMap::new();
    let mut decrypted_credentials_by_name: HashMap<String, SecretString> = HashMap::new();
    let mut decrypted_credentials_by_user: HashMap<String, Vec<SecretString>> = HashMap::new();
    let mut failed = 0usize;

    for (key, ciphertext) in &sections.passwords {
        let parsed = parse_password_key(key);
        let decrypted = decrypt_stored_secret(
            ciphertext.as_str(),
            master_password,
            sections.session_p.as_deref().map(String::as_str),
            fallback_sys_user.as_deref(),
            fallback_sys_host.as_deref(),
            parsed.username,
            parsed.hostname,
        );
        if let Some(secret) = decrypted {
            decrypted_passwords.insert(key.clone(), secret);
        } else {
            failed += 1;
        }
    }

    for (name, entry) in &sections.credentials {
        let decrypted = decrypt_stored_secret(
            entry.ciphertext.as_str(),
            master_password,
            sections.session_p.as_deref().map(String::as_str),
            None,
            None,
            None,
            None,
        );
        if let Some(secret) = decrypted {
            decrypted_credentials_by_name.insert(name.clone(), secret.clone());
            if !entry.username.is_empty() {
                decrypted_credentials_by_user
                    .entry(entry.username.clone())
                    .or_default()
                    .push(secret);
            }
        } else {
            failed += 1;
        }
    }

    if master_password.is_some() && failed > 0 {
        outcome
            .notices
            .push(NOTICE_MASTER_PASSWORD_INVALID.to_string());
        return;
    }
    if failed > 0 && decrypted_passwords.is_empty() && decrypted_credentials_by_name.is_empty() {
        outcome
            .notices
            .push(NOTICE_PASSWORDS_DECRYPT_FAILED.to_string());
        return;
    }
    if failed > 0 {
        outcome
            .notices
            .push(NOTICE_PASSWORDS_PARTIAL_FAILED.to_string());
    }

    let mut matched = 0usize;
    for item in parsed_drafts {
        let password = lookup_ssh_password(
            &item.draft,
            item.credential_ref.as_deref(),
            &decrypted_passwords,
            &decrypted_credentials_by_name,
            &decrypted_credentials_by_user,
        );
        let Some(password) = password else {
            continue;
        };
        item.draft.has_saved_password = true;
        matched += 1;
        // Preview never retains plaintext secrets; only selected rows at apply time do.
        if selected_ids.is_some_and(|ids| ids.contains(&item.draft.id)) {
            out_credentials.insert(
                item.draft.id.clone(),
                xterminal::Credential::Password(password),
            );
        }
    }

    outcome.saved_passwords_matched += matched;
    if matched == 0 {
        outcome.notices.push(NOTICE_PASSWORDS_UNMATCHED.to_string());
    }
}

fn lookup_ssh_password(
    draft: &ImportedConnectionDraft,
    credential_ref: Option<&str>,
    passwords: &HashMap<String, SecretString>,
    credentials_by_name: &HashMap<String, SecretString>,
    credentials_by_user: &HashMap<String, Vec<SecretString>>,
) -> Option<SecretString> {
    if let Some(cred_name) = credential_ref
        && let Some(secret) = credentials_by_name.get(cred_name)
    {
        return Some(secret.clone());
    }

    let username = draft.username.trim();
    let host = draft.host.trim();
    let port = draft.port;

    if !username.is_empty() {
        for candidate in [
            format!("{username}@{host}"),
            format!("ssh{port}:{username}@{host}"),
            format!("ssh:{username}@{host}"),
        ] {
            if let Some(secret) = passwords.get(&candidate) {
                return Some(secret.clone());
            }
        }
    }

    for (key, secret) in passwords {
        let parsed = parse_password_key(key);
        if parsed
            .protocol
            .as_deref()
            .is_some_and(|protocol| protocol != "ssh")
        {
            continue;
        }
        if !parsed
            .hostname
            .is_some_and(|candidate| candidate.eq_ignore_ascii_case(host))
        {
            continue;
        }
        if !username.is_empty() && parsed.username == Some(username) {
            return Some(secret.clone());
        }
    }

    if !username.is_empty()
        && let Some(matches) = credentials_by_user.get(username)
        && matches.len() == 1
    {
        return Some(matches[0].clone());
    }

    None
}

fn parse_password_key(raw: &str) -> ParsedPasswordKey<'_> {
    let (protocol, remainder) = match raw.split_once(':') {
        Some((prefix, rest)) if !prefix.is_empty() => {
            let split = prefix
                .bytes()
                .position(|byte| !byte.is_ascii_alphabetic())
                .unwrap_or(prefix.len());
            let proto = &prefix[..split];
            let port_part = &prefix[split..];
            if !proto.is_empty() && port_part.bytes().all(|byte| byte.is_ascii_digit()) {
                (Some(proto.to_ascii_lowercase()), rest)
            } else {
                (None, raw)
            }
        }
        _ => (None, raw),
    };

    if let Some(at) = remainder.rfind('@') {
        if at == 0 && remainder.len() > 1 {
            return ParsedPasswordKey {
                protocol,
                username: None,
                hostname: Some(&remainder[1..]),
            };
        }
        if at > 0 && at + 1 < remainder.len() {
            return ParsedPasswordKey {
                protocol,
                username: Some(&remainder[..at]),
                hostname: Some(&remainder[at + 1..]),
            };
        }
    } else if protocol.is_some() && !remainder.is_empty() {
        return ParsedPasswordKey {
            protocol,
            username: None,
            hostname: Some(remainder),
        };
    }

    ParsedPasswordKey {
        protocol: None,
        username: None,
        hostname: None,
    }
}

fn decrypt_stored_secret(
    ciphertext: &str,
    master_password: Option<&SecretString>,
    session_p: Option<&str>,
    sys_username: Option<&str>,
    sys_hostname: Option<&str>,
    conn_username: Option<&str>,
    conn_hostname: Option<&str>,
) -> Option<SecretString> {
    let ciphertext = ciphertext.trim();
    if ciphertext.is_empty() {
        return None;
    }

    if let Some(master_password) = master_password {
        let decrypted = decrypt_with_master_password(ciphertext, master_password)?;
        return decode_moba_plaintext(&decrypted);
    }

    if let (Some(sys_user), Some(sys_host), Some(conn_user), Some(conn_host)) =
        (sys_username, sys_hostname, conn_username, conn_hostname)
    {
        let key = craft_connection_key(sys_user, sys_host, conn_user, conn_host);
        if let Some(decrypted) = decrypt_weak_cipher(ciphertext, &key)
            && let Some(secret) = decode_moba_plaintext(&decrypted)
        {
            return Some(secret);
        }
    }

    if let Some(session_p) = session_p {
        let key = craft_session_p_key(session_p);
        if let Some(decrypted) = decrypt_weak_cipher(ciphertext, &key) {
            return decode_moba_plaintext(&decrypted);
        }
    }

    None
}

fn decrypt_with_master_password(
    ciphertext: &str,
    master_password: &SecretString,
) -> Option<Zeroizing<Vec<u8>>> {
    let mut digest = Sha512::digest(master_password.expose_secret().as_bytes());
    let mut key = Zeroizing::new([0u8; 32]);
    key.copy_from_slice(&digest[..32]);
    digest.as_mut_slice().zeroize();

    if ciphertext.starts_with("_@") && ciphertext.len() >= 20 {
        let iv_bytes = &ciphertext.as_bytes()[2..18];
        let mut iv = Zeroizing::new([0u8; 16]);
        iv.copy_from_slice(iv_bytes);
        let decoded = decode_moba_base64(ciphertext, true)?;
        if decoded.len() <= 15 {
            return None;
        }
        return Some(aes256_cfb8_decrypt(&key, &iv, &decoded[15..]));
    }

    let decoded = decode_moba_base64(ciphertext, false)?;
    if decoded.is_empty() {
        return None;
    }
    let iv = aes256_encrypt_zero_block(&key);
    Some(aes256_cfb8_decrypt(&key, &iv, &decoded))
}

fn aes256_encrypt_zero_block(key: &[u8; 32]) -> Zeroizing<[u8; 16]> {
    let cipher = Aes256::new(key.into());
    let mut block = GenericArray::from([0u8; 16]);
    cipher.encrypt_block(&mut block);
    let mut iv = Zeroizing::new([0u8; 16]);
    iv.copy_from_slice(&block);
    block.as_mut_slice().zeroize();
    iv
}

fn aes256_cfb8_decrypt(key: &[u8; 32], iv: &[u8; 16], ciphertext: &[u8]) -> Zeroizing<Vec<u8>> {
    let cipher = Aes256::new(key.into());
    let mut feedback = Zeroizing::new(*iv);
    let mut plaintext = Zeroizing::new(Vec::with_capacity(ciphertext.len()));
    let mut block = GenericArray::from([0u8; 16]);

    for &ct_byte in ciphertext {
        block.copy_from_slice(feedback.as_slice());
        cipher.encrypt_block(&mut block);
        plaintext.push(ct_byte ^ block[0]);
        feedback.copy_within(1..16, 0);
        feedback[15] = ct_byte;
    }
    block.as_mut_slice().zeroize();
    plaintext
}

fn decode_moba_base64(input: &str, alt_chars: bool) -> Option<Zeroizing<Vec<u8>>> {
    const LENIENT_BASE64: GeneralPurpose = GeneralPurpose::new(
        &STANDARD_ALPHABET,
        GeneralPurposeConfig::new()
            .with_decode_padding_mode(DecodePaddingMode::Indifferent)
            .with_decode_allow_trailing_bits(true),
    );
    let mut normalized = Zeroizing::new(String::with_capacity(input.len() + 4));
    for ch in input.chars() {
        if ch.is_ascii_whitespace() {
            continue;
        }
        let mapped = if alt_chars {
            match ch {
                '@' => '+',
                '_' => '/',
                other => other,
            }
        } else {
            ch
        };
        normalized.push(mapped);
    }
    if normalized.is_empty() {
        return None;
    }
    LENIENT_BASE64
        .decode(normalized.as_bytes())
        .ok()
        .map(Zeroizing::new)
}

fn repeat_to_len(input: &str, min_len: usize) -> Zeroizing<Vec<u8>> {
    let bytes = input.as_bytes();
    let mut out = Zeroizing::new(bytes.to_vec());
    if out.is_empty() {
        return out;
    }
    while out.len() < min_len {
        let current_len = out.len();
        out.extend_from_within(..current_len);
    }
    out
}

fn craft_weak_key(key_space: [&[u8]; 4]) -> Zeroizing<[u8; 16]> {
    let mut key = Zeroizing::new(*WEAK_KEY_TEMPLATE);
    for i in 0..key.len() {
        let source = key_space[(i + 1) % key_space.len()];
        let Some(&byte) = source.get(i) else {
            continue;
        };
        if !key.contains(&byte) && WEAK_KEY_ALPHABET.contains(&byte) {
            key[i] = byte;
        }
    }
    key
}

fn craft_session_p_key(session_p: &str) -> Zeroizing<[u8; 16]> {
    let repeated = repeat_to_len(session_p, 20);
    let upper = Zeroizing::new(repeated.to_ascii_uppercase());
    let lower = Zeroizing::new(repeated.to_ascii_lowercase());
    craft_weak_key([
        upper.as_slice(),
        upper.as_slice(),
        lower.as_slice(),
        lower.as_slice(),
    ])
}

fn craft_connection_key(
    sys_username: &str,
    sys_hostname: &str,
    conn_username: &str,
    conn_hostname: &str,
) -> Zeroizing<[u8; 16]> {
    let mut sys = Zeroizing::new(String::with_capacity(
        sys_username.len() + sys_hostname.len(),
    ));
    sys.push_str(sys_username);
    sys.push_str(sys_hostname);
    let mut conn = Zeroizing::new(String::with_capacity(
        conn_username.len() + conn_hostname.len(),
    ));
    conn.push_str(conn_username);
    conn.push_str(conn_hostname);
    let s1 = repeat_to_len(&sys, 20);
    let s2 = repeat_to_len(&conn, 20);
    let s1_upper = Zeroizing::new(s1.to_ascii_uppercase());
    let s2_upper = Zeroizing::new(s2.to_ascii_uppercase());
    let s1_lower = Zeroizing::new(s1.to_ascii_lowercase());
    let s2_lower = Zeroizing::new(s2.to_ascii_lowercase());
    craft_weak_key([
        s1_upper.as_slice(),
        s2_upper.as_slice(),
        s1_lower.as_slice(),
        s2_lower.as_slice(),
    ])
}

fn decrypt_weak_cipher(ciphertext: &str, key: &[u8; 16]) -> Option<Zeroizing<Vec<u8>>> {
    let filtered = ciphertext
        .as_bytes()
        .iter()
        .copied()
        .filter(|byte| key.contains(byte))
        .collect::<Vec<_>>();
    if filtered.is_empty() || filtered.len() % 2 != 0 {
        return None;
    }
    let mut working = Zeroizing::new(*key);
    let mut plaintext = Zeroizing::new(Vec::with_capacity(filtered.len() / 2));
    for pair in filtered.chunks_exact(2) {
        let low = working.iter().position(|&b| b == pair[0])?;
        working.rotate_right(1);
        let high = working.iter().position(|&b| b == pair[1])?;
        working.rotate_right(1);
        plaintext.push(((high as u8) << 4) | (low as u8));
    }
    Some(plaintext)
}

fn decode_moba_plaintext(bytes: &[u8]) -> Option<SecretString> {
    if bytes.is_empty() {
        return None;
    }
    let slice = match bytes.iter().position(|&byte| byte == 0) {
        Some(0) => return None,
        Some(nul) => {
            // AES-CFB is unauthenticated; only trailing NUL padding is valid.
            if bytes[nul..].iter().any(|&byte| byte != 0) {
                return None;
            }
            &bytes[..nul]
        }
        None => bytes,
    };
    if slice.is_empty() {
        return None;
    }
    if slice
        .iter()
        .any(|&byte| (byte < 0x20 && byte != b'\t') || byte == 0x7f)
    {
        return None;
    }
    let text = std::str::from_utf8(slice).ok()?;
    Some(SecretString::new(text))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        ConnectionImportApplyRequest, ConnectionImportDuplicateStrategy, ConnectionStore,
        apply_connection_import, preview_connection_import_with_password,
    };

    fn aes256_cfb8_encrypt(key: &[u8; 32], iv: &[u8; 16], plaintext: &[u8]) -> Vec<u8> {
        let cipher = Aes256::new(key.into());
        let mut feedback = *iv;
        let mut ciphertext = Vec::with_capacity(plaintext.len());
        for &pt_byte in plaintext {
            let mut block = GenericArray::from(feedback);
            cipher.encrypt_block(&mut block);
            let ct_byte = pt_byte ^ block[0];
            ciphertext.push(ct_byte);
            feedback.copy_within(1..16, 0);
            feedback[15] = ct_byte;
        }
        ciphertext
    }

    fn encrypt_alt_master_password(
        master_password: &str,
        iv: &[u8; 16],
        plaintext: &str,
    ) -> String {
        let digest = Sha512::digest(master_password.as_bytes());
        let mut key = [0u8; 32];
        key.copy_from_slice(&digest[..32]);
        let body = aes256_cfb8_encrypt(&key, iv, plaintext.as_bytes());
        let encoded_body = base64::engine::general_purpose::STANDARD
            .encode(&body)
            .replace('+', "@")
            .replace('/', "_");
        // First 20 base64 characters ("_@" + 16-byte IV + 2 padding chars) decode to 15 bytes.
        format!("_@{}AA{encoded_body}", std::str::from_utf8(iv).unwrap())
    }

    #[test]
    fn decrypts_mobaxterm_known_vectors_with_and_without_master_password() {
        let master = SecretString::new("12345678");
        assert_eq!(
            decrypt_stored_secret("0XROpGmLAYVx", Some(&master), None, None, None, None, None)
                .expect("standard master-password credential")
                .expose_secret(),
            "HyperSine"
        );
        assert_eq!(
            decrypt_stored_secret(
                "1du11XKQBOxud/FWh4ouWA==",
                Some(&master),
                None,
                None,
                None,
                None,
                None,
            )
            .expect("standard master-password ssh password")
            .expose_secret(),
            "Lw3+cZ2s.w@U@f]U"
        );

        let alt_ciphertext =
            encrypt_alt_master_password("12345678", b"AbCdEfGhIjKlMnOp", "alt-secret-42!");
        assert_eq!(
            decrypt_stored_secret(&alt_ciphertext, Some(&master), None, None, None, None, None)
                .expect("alt-base64 master-password secret")
                .expose_secret(),
            "alt-secret-42!"
        );

        assert_eq!(
            decrypt_stored_secret(
                "bSj4VWbHezNH3tTY9Nil2RzJX57p7/S6KqMw8VsiT/WH+I8p03pqnInAu",
                None,
                Some("165821882556840"),
                None,
                None,
                None,
                None,
            )
            .expect("SessionP weak credential")
            .expose_secret(),
            "HyperSine"
        );
        assert_eq!(
            decrypt_stored_secret(
                "F0+wuBvbe9qPW6ypiOeYHTHhKdShRc/nXaM1Ky1jeTfw46TzQoSesX9buGm0WW36yP4lhH70ZCHZpEo4wLJhIl1",
                None,
                None,
                Some("DoubleSine"),
                Some("ShadowSurface"),
                Some("root"),
                Some("45.32.110.171"),
            )
            .expect("connection weak password")
            .expose_secret(),
            "Lw3+cZ2s.w@U@f]U"
        );
    }

    #[test]
    fn mobaconf_with_master_password_imports_secrets_without_leaking_to_preview_or_disk() {
        let dir = tempfile::tempdir().unwrap();
        let conf = dir.path().join("export.mobaconf");
        let catalog = dir.path().join("connections.json");
        std::fs::write(
            &conf,
            concat!(
                "[Misc]\n",
                "SessionP=165821882556840\n",
                "[Sesspass]\n",
                "DoubleSine@ShadowSurface=AQAAstub\n",
                "[Bookmarks]\n",
                "SubRep=Prod\\Edge\n",
                "Edge A=#109#0%45.32.110.171%22%root%\n",
                "Edge B=#109#0%example.com%2222%[prod-cred]%\n",
                "[Passwords]\n",
                "ssh22:root@45.32.110.171=1du11XKQBOxud/FWh4ouWA==\n",
                "[Credentials]\n",
                "prod-cred=deploy:0XROpGmLAYVx\n",
            ),
        )
        .unwrap();

        let paths = vec![conf.display().to_string()];
        let missing_pw =
            preview_connection_import_with_password(SOURCE, &paths, &HashSet::new(), None).unwrap();
        assert!(missing_pw.master_password_required);
        assert_eq!(missing_pw.saved_passwords_matched, 0);
        assert!(
            missing_pw
                .notices
                .contains(&NOTICE_MASTER_PASSWORD_REQUIRED.to_string())
        );

        let wrong = SecretString::new("wrong-master");
        let wrong_pw =
            preview_connection_import_with_password(SOURCE, &paths, &HashSet::new(), Some(&wrong))
                .unwrap();
        assert_eq!(wrong_pw.saved_passwords_matched, 0);
        assert!(
            wrong_pw
                .notices
                .contains(&NOTICE_MASTER_PASSWORD_INVALID.to_string())
        );

        let right = SecretString::new("12345678");
        let preview =
            preview_connection_import_with_password(SOURCE, &paths, &HashSet::new(), Some(&right))
                .unwrap();
        assert_eq!(preview.drafts.len(), 2);
        assert_eq!(preview.saved_passwords_matched, 2);
        assert!(preview.drafts.iter().all(|draft| draft.has_saved_password));
        assert_eq!(preview.drafts[1].username, "deploy");
        let debug = format!("{preview:?}");
        let json = serde_json::to_string(&preview).unwrap();
        for leaked in ["Lw3+cZ2s.w@U@f]U", "HyperSine", "12345678"] {
            assert!(!debug.contains(leaked));
            assert!(!json.contains(leaked));
        }

        let mut store = ConnectionStore::load(catalog.clone()).unwrap();
        let request = ConnectionImportApplyRequest {
            source: SOURCE,
            paths,
            selected_draft_ids: preview.drafts.iter().map(|d| d.id.clone()).collect(),
            duplicate_strategy: ConnectionImportDuplicateStrategy::Skip,
            target_group: None,
            master_password: Some(right),
        };
        assert!(!format!("{request:?}").contains("12345678"));

        let result = apply_connection_import(&mut store, request).unwrap();
        assert_eq!(result.imported, 2);
        let edge_a = store
            .connections()
            .iter()
            .find(|c| c.name == "Edge A")
            .unwrap();
        let edge_b = store
            .connections()
            .iter()
            .find(|c| c.name == "Edge B")
            .unwrap();
        assert_eq!(
            store.get_connection_password(&edge_a.id).unwrap(),
            "Lw3+cZ2s.w@U@f]U"
        );
        assert_eq!(
            store.get_connection_password(&edge_b.id).unwrap(),
            "HyperSine"
        );
        let persisted = std::fs::read_to_string(catalog).unwrap();
        assert!(!persisted.contains("Lw3+cZ2s.w@U@f]U"));
        assert!(!persisted.contains("HyperSine"));
    }

    #[test]
    fn mobaconf_without_master_password_and_registry_only_notice() {
        let dir = tempfile::tempdir().unwrap();
        let conf = dir.path().join("portable.mobaconf");
        let catalog = dir.path().join("connections.json");
        std::fs::write(
            &conf,
            concat!(
                "[Misc]\n",
                "SessionP=165821882556840\n",
                "MPSetAccount=DoubleSine\n",
                "MPSetComputer=ShadowSurface\n",
                "[Bookmarks]\n",
                "Node 1=#109#0%45.32.110.171%22%root%\n",
                "Node 2=#109#0%example.com%22%[shared]%\n",
                "[Passwords]\n",
                "ssh22:root@45.32.110.171=F0+wuBvbe9qPW6ypiOeYHTHhKdShRc/nXaM1Ky1jeTfw46TzQoSesX9buGm0WW36yP4lhH70ZCHZpEo4wLJhIl1\n",
                "[Credentials]\n",
                "shared=ops:bSj4VWbHezNH3tTY9Nil2RzJX57p7/S6KqMw8VsiT/WH+I8p03pqnInAu\n",
            ),
        )
        .unwrap();

        let paths = vec![conf.display().to_string()];
        let preview =
            preview_connection_import_with_password(SOURCE, &paths, &HashSet::new(), None).unwrap();
        assert!(!preview.master_password_required);
        assert_eq!(preview.saved_passwords_matched, 2);

        let mut store = ConnectionStore::load(catalog).unwrap();
        apply_connection_import(
            &mut store,
            ConnectionImportApplyRequest {
                source: SOURCE,
                paths,
                selected_draft_ids: preview.drafts.iter().map(|d| d.id.clone()).collect(),
                duplicate_strategy: ConnectionImportDuplicateStrategy::Skip,
                target_group: None,
                master_password: None,
            },
        )
        .unwrap();
        let node_1 = store
            .connections()
            .iter()
            .find(|c| c.name == "Node 1")
            .unwrap();
        let node_2 = store
            .connections()
            .iter()
            .find(|c| c.name == "Node 2")
            .unwrap();
        assert_eq!(
            store.get_connection_password(&node_1.id).unwrap(),
            "Lw3+cZ2s.w@U@f]U"
        );
        assert_eq!(
            store.get_connection_password(&node_2.id).unwrap(),
            "HyperSine"
        );

        let registry_only = dir.path().join("registry.mobaconf");
        std::fs::write(
            &registry_only,
            concat!(
                "[Misc]\n",
                "PasswordsInRegistry=1\n",
                "[Bookmarks]\n",
                "Node R=#109#0%10.0.0.1%22%admin%\n",
            ),
        )
        .unwrap();
        let registry_preview = preview_connection_import_with_password(
            SOURCE,
            &[registry_only.display().to_string()],
            &HashSet::new(),
            None,
        )
        .unwrap();
        assert_eq!(registry_preview.saved_passwords_matched, 0);
        assert!(
            registry_preview
                .notices
                .contains(&NOTICE_PASSWORDS_IN_REGISTRY.to_string())
        );
    }
}
