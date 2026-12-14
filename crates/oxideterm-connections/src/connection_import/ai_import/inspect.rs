use super::*;
use regex::Regex;
use serde_json::Value;
use std::sync::LazyLock;

static SECRET: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)(?:password|passwd|passphrase|\bpass|pwd|secret|token|api[-_ ]?key|private[-_ ]?key|credential|authorization|cookie|auth[-_ ]?token)["']?\s*(?:[:=>]|is\b|\s+)\s*.*(?:\r?\n[ \t]+[^\r\n]*)*"#).unwrap()
});
static PEM: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?is)-----BEGIN [^-]*PRIVATE KEY-----.*?(?:-----END [^-]*PRIVATE KEY-----|\z)")
        .unwrap()
});
static API_TOKEN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\b(?:sk-|ghp_|gho_|github_pat_)[A-Za-z0-9_-]{12,}").unwrap());
static LOGIN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)(?:\S+@\S+|(?:host(?:name)?|ip|user(?:name)?|login)["']?\s*[:=]\s*.*|(?:ssh|ftp|sftp|rdp|https?)://\S+|(?:sk-|ghp_)[A-Za-z0-9_-]{12,})"#).unwrap()
});

pub(super) fn contains_secret(s: &str) -> bool {
    SECRET.is_match(s)
}

pub fn redact_untrusted_text(raw: &str, max_chars: usize) -> String {
    let stripped = PEM.replace_all(raw, "[redacted]");
    let stripped = SECRET.replace_all(&stripped, "[redacted]");
    LOGIN
        .replace_all(&stripped, "[redacted]")
        .chars()
        .take(max_chars)
        .collect()
}

pub(super) fn text(bytes: &[u8]) -> Option<&str> {
    std::str::from_utf8(bytes)
        .ok()
        .filter(|s| !s.contains('\0'))
        .map(|s| s.trim_start_matches('\u{feff}'))
}

fn json_entries(raw: &str) -> Option<Vec<AiDirectImportEntry>> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Envelope {
        connections: Vec<AiDirectImportEntry>,
    }
    let input = raw.trim();
    let start = input.find(['[', '{'])?;
    let input = &input[start..];
    let end = input.rfind(if input.starts_with('[') { ']' } else { '}' })?;
    let input = &input[..=end];
    if input.starts_with('[') {
        serde_json::from_str(input).ok()
    } else {
        serde_json::from_str::<Envelope>(input)
            .ok()
            .map(|v| v.connections)
    }
}

fn csv_result(
    input: &str,
    names: &HashSet<String>,
    include: bool,
) -> Result<AiImportLocalResult, Error> {
    let doc = mapping::parse(input, MappingFormat::Csv)?;
    let headers = doc
        .0
        .get(0)
        .and_then(Value::as_object)
        .ok_or_else(|| invalid("Missing CSV rows"))?;
    let find = |aliases: &[&str]| {
        headers
            .keys()
            .find(|k| aliases.contains(&normalize_key(k).as_str()))
            .cloned()
    };
    let fields = MappingFields {
        host: find(&["host", "hostname", "address", "ip"]),
        name: find(&["name", "title", "label"]),
        username: find(&["username", "user"]),
        protocol: find(&["protocol", "type"]),
        group: find(&["group", "folder"]),
        port: find(&["port"]),
        domain: find(&["domain"]),
        initial_remote_path: find(&["initialremotepath", "remotepath", "path"]),
        key_path: find(&["keypath"]),
        tags: find(&["tags"]),
        note: find(&["note", "notes"]),
        password: find(&["password", "passwd", "pass", "pwd"]),
    };
    mapping::map(
        &doc.0,
        &MappingRecipe {
            format: MappingFormat::Csv,
            records_path: None,
            group_tree: None,
            group_lookup: None,
            fields,
            password_decrypt: None,
            default_protocol: None,
            protocol_map: Default::default(),
        },
        include,
        None,
        names,
    )
}

pub fn parse_clipboard_ai_import(
    raw: &str,
    existing_names: &HashSet<String>,
    include_passwords: bool,
) -> Result<AiImportLocalResult, Error> {
    if raw.len() > LIMIT {
        return Err(invalid("Import exceeds size limit"));
    }
    let raw = raw.trim().trim_start_matches('\u{feff}');
    let input = raw
        .split_once("```")
        .and_then(|(_, s)| s.split_once("```"))
        .map(|(s, _)| {
            s.strip_prefix("json")
                .or_else(|| s.strip_prefix("csv"))
                .unwrap_or(s)
                .trim()
        })
        .unwrap_or(raw);
    if let Some(entries) = json_entries(input) {
        let mut result = preview_direct_ai_entries(entries, existing_names, include_passwords);
        result.resolved_via = AiImportResolutionMode::ClipboardJson;
        return Ok(result);
    }
    if input.lines().next().is_some_and(|line| line.contains(',')) {
        let mut result = csv_result(input, existing_names, include_passwords)?;
        result.resolved_via = AiImportResolutionMode::LocalFastPath;
        return Ok(result);
    }
    Err(invalid("Expected connection JSON or CSV"))
}

pub(super) fn zip_text(bytes: &[u8], pass: Option<&str>) -> Result<Option<Vec<Bytes>>, Error> {
    let bad = || invalid("Cannot open ZIP: check archive and password");
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|_| bad())?;
    if zip.len() > 1024 {
        return Err(invalid("Too many archive members"));
    }
    let mut remaining = LIMIT;
    let mut files = Vec::new();
    for index in 0..zip.len() {
        let raw = zip.by_index_raw(index).map_err(|_| bad())?;
        if raw.is_dir() {
            continue;
        }
        let encrypted = raw.encrypted();
        if raw.size() > remaining as u64 {
            return Err(invalid("ZIP exceeds size limit"));
        }
        drop(raw);
        let member = if encrypted {
            let Some(pass) = pass.filter(|s| !s.is_empty()) else {
                return Ok(None);
            };
            zip.by_index_decrypt(index, pass.as_bytes())
        } else {
            zip.by_index(index)
        }
        .map_err(|_| bad())?;
        let file = bounded(member, remaining).map_err(|_| bad())?;
        remaining -= file.len();
        if text(&file).is_some_and(|s| !s.trim().is_empty()) {
            files.push(file)
        }
    }
    if files.is_empty() {
        return Err(invalid("No text files in ZIP"));
    }
    Ok(Some(files))
}

fn summary(v: &Value, depth: usize, budget: &mut usize) -> String {
    if depth >= 12 || *budget == 0 {
        return "...".into();
    }
    *budget -= 1;
    match v {
        Value::Object(m) => {
            let mut parts = Vec::new();
            // A map keyed by host aliases has record keys, not field names.
            let records = !m.is_empty()
                && m.values().all(Value::is_object)
                && m.values().all(|item| {
                    item.as_object().is_some_and(|o| {
                        o.keys().any(|k| {
                            matches!(
                                normalize_key(k).as_str(),
                                "host"
                                    | "ip"
                                    | "hostname"
                                    | "address"
                                    | "addr"
                                    | "user"
                                    | "username"
                                    | "password"
                            )
                        })
                    })
                });
            for (k, v) in m.iter().take(if records { 2 } else { 64 }) {
                if *budget == 0 {
                    break;
                }
                let key = if !records
                    && k.len() <= 48
                    && k.starts_with(|c: char| c.is_ascii_alphabetic() || "@#_".contains(c))
                    && k.chars()
                        .all(|c| c.is_ascii_alphanumeric() || "@#_-".contains(c))
                {
                    k
                } else {
                    "<field>"
                };
                // Only expose recognized algorithm identifiers, never arbitrary labels or key material.
                let shape = match (key, v.as_str()) {
                    ("cipher" | "kdf" | "algorithm", Some(name))
                        if matches!(
                            name,
                            "aes256_gcm"
                                | "aes128_gcm"
                                | "aes256_cbc"
                                | "aes128_cbc"
                                | "aes256_ctr"
                                | "chacha20_poly1305"
                                | "argon2id"
                                | "pbkdf2_sha256"
                                | "pbkdf2_sha1"
                                | "pbkdf2_sha512"
                                | "scrypt"
                                | "hkdf_sha256"
                                | "sha256"
                                | "sha512"
                                | "blake2b"
                                | "raw_utf8"
                        ) =>
                    {
                        name.to_owned()
                    }
                    _ => summary(v, depth + 1, budget),
                };
                parts.push(format!("{key}:{shape}"));
            }
            if records {
                format!("map({}){{{}}}", m.len(), parts.join(","))
            } else {
                format!("{{{}}}", parts.join(","))
            }
        }
        Value::Array(a) => format!(
            "array({})[{}]",
            a.len(),
            a.iter()
                .take(2)
                .map(|v| summary(v, depth + 1, budget))
                .collect::<Vec<_>>()
                .join(",")
        ),
        Value::String(s)
            if s.len() >= 8 && s.len() % 2 == 0 && s.bytes().all(|b| b.is_ascii_hexdigit()) =>
        {
            format!("<hex:{} bytes>", s.len() / 2)
        }
        Value::String(s)
            if s.len() >= 8
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"+/=_-".contains(&b)) =>
        {
            format!("<base64:{} bytes>", s.trim_end_matches('=').len() * 3 / 4)
        }
        Value::String(_) => "<string>".into(),
        Value::Number(_) => "<number>".into(),
        Value::Bool(_) => "<boolean>".into(),
        Value::Null => "null".into(),
    }
}

fn has_yaml_record_structure(value: &Value) -> bool {
    match value {
        // Treat sequences as structured YAML only when items are record objects,
        // not bulleted plain-text lines like "- prod 10.0.1.5 root".
        Value::Array(items) => items.iter().any(Value::is_object),
        Value::Object(map) => {
            let explicit_envelope = map.contains_key("ciphertext")
                && map.contains_key("kdf")
                && map.contains_key("cipher");
            explicit_envelope
                || map.values().any(|v| match v {
                    Value::Object(_) => true,
                    Value::Array(items) => items.iter().any(Value::is_object),
                    _ => false,
                })
        }
        _ => false,
    }
}

fn structure(s: &str) -> Option<(&'static str, String, bool)> {
    use MappingFormat::*;
    let s = s.trim();
    let mut formats = Vec::new();
    if s.starts_with(['{', '[']) {
        formats.push((Json, "json"))
    }
    if s.starts_with('<') {
        formats.push((Xml, "xml"))
    }
    if !s.starts_with(['{', '<'])
        && s.lines().any(|line| {
            line.split_once('=')
                .is_some_and(|(key, _)| !key.trim().contains(char::is_whitespace))
        })
    {
        formats.push((Ini, "ini"))
    }
    if s.lines().next()?.contains(',') && s.contains('\n') {
        formats.push((Csv, "csv"))
    }
    if s.contains(':') || s.starts_with('-') {
        formats.push((Yaml, "yaml"))
    }
    for (format, label) in formats {
        if let Ok(doc) = mapping::parse(s, format)
            && (doc.0.is_object() || doc.0.is_array())
        {
            if matches!(format, Yaml) && !has_yaml_record_structure(&doc.0) {
                continue;
            }
            // Require explicit encryption metadata rather than inferring it from opaque content.
            let encrypted = doc.0.get("ciphertext").is_some()
                && doc.0.get("kdf").is_some()
                && doc.0.get("cipher").is_some();
            return Some((label, summary(&doc.0, 0, &mut 300), encrypted));
        }
    }
    None
}

fn is_free_text_keyword(word: &str) -> bool {
    let lower = word.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "host"
            | "hostname"
            | "ip"
            | "addr"
            | "address"
            | "name"
            | "alias"
            | "user"
            | "username"
            | "login"
            | "server"
            | "group"
            | "folder"
            | "domain"
            | "port"
            | "path"
            | "protocol"
            | "ftp"
            | "ftps"
            | "rdp"
            | "vnc"
            | "ssh"
            | "sftp"
            | "as"
            | "at"
            | "on"
            | "in"
            | "-"
            | "*"
            | "[redacted]"
    ) || matches!(
        word,
        "主机" | "地址" | "用户名" | "用户" | "端口" | "分组" | "名称" | "协议" | "路径" | "域"
    )
}

fn alloc_alias(value: &str, aliases: &mut HashMap<String, Zeroizing<String>>) -> String {
    let id = format!("ref{}", aliases.len());
    aliases.insert(id.clone(), Zeroizing::new(value.to_owned()));
    id
}

fn mask_host_and_port(token: &str, aliases: &mut HashMap<String, Zeroizing<String>>) -> String {
    // Handle bracketed IPv6 with port like [::1]:2222.
    if let Some(rest) = token.strip_prefix('[')
        && let Some((host, after)) = rest.split_once(']')
    {
        let host_ref = alloc_alias(host, aliases);
        if let Some(port_str) = after.strip_prefix(':')
            && port_str.parse::<u16>().is_ok()
        {
            return format!("[{host_ref}]:{port_str}");
        }
        return format!("[{host_ref}]{after}");
    }
    // Split host:port only when there is a single colon (do not split bare IPv6).
    if let Some((host, port_str)) = token.rsplit_once(':')
        && !host.is_empty()
        && !host.contains(':')
        && port_str.parse::<u16>().is_ok()
    {
        let host_ref = alloc_alias(host, aliases);
        return format!("{host_ref}:{port_str}");
    }
    alloc_alias(token, aliases)
}

fn mask_word(word: &str, aliases: &mut HashMap<String, Zeroizing<String>>) -> String {
    if is_free_text_keyword(word) || word.parse::<u16>().is_ok() {
        return word.to_string();
    }
    // Preserve trailing colon on labels such as "prod-web:" or "IP:" or "用户名:".
    if let Some(stem) = word.strip_suffix(':')
        && !stem.is_empty()
        && !stem.contains(':')
        && !stem.contains('@')
    {
        if is_free_text_keyword(stem) {
            return word.to_string();
        }
        let stem_ref = alloc_alias(stem, aliases);
        return format!("{stem_ref}:");
    }
    // Handle URI forms like ssh://user[:pass]@host:port/path.
    let lower = word.to_ascii_lowercase();
    for scheme in ["ssh://", "sftp://", "ftp://", "ftps://", "rdp://", "vnc://"] {
        if lower.starts_with(scheme) {
            let rest = &word[scheme.len()..];
            let (authority, path_opt) = match rest.find('/') {
                Some(idx) => (&rest[..idx], Some(&rest[idx..])),
                None => (rest, None),
            };
            let masked_authority = if let Some((userinfo, hostpart)) = authority.rsplit_once('@') {
                let masked_user = if let Some((user, _inline_pw)) = userinfo.split_once(':') {
                    // Never stage inline URI passwords in aliases.
                    let user_ref = alloc_alias(user, aliases);
                    format!("{user_ref}:[redacted]")
                } else if !userinfo.is_empty() {
                    alloc_alias(userinfo, aliases)
                } else {
                    String::new()
                };
                format!("{masked_user}@{}", mask_host_and_port(hostpart, aliases))
            } else {
                mask_host_and_port(authority, aliases)
            };
            return match path_opt {
                Some(path) if path.len() > 1 => {
                    let path_ref = alloc_alias(path, aliases);
                    format!("{scheme}{masked_authority} path: {path_ref}")
                }
                _ => format!("{scheme}{masked_authority}"),
            };
        }
    }
    // Handle user@host or user@host:port (never strip login endpoints in free text).
    if let Some((user, hostpart)) = word.rsplit_once('@')
        && !user.is_empty()
        && !hostpart.is_empty()
    {
        let user_part = if let Some((u, _inline_pw)) = user.split_once(':') {
            format!("{}:[redacted]", alloc_alias(u, aliases))
        } else {
            alloc_alias(user, aliases)
        };
        return format!("{user_part}@{}", mask_host_and_port(hostpart, aliases));
    }
    mask_host_and_port(word, aliases)
}

// Keep endpoint and login tokens on this device. Only opaque references can be returned by the model.
fn masked(s: &str, aliases: &mut HashMap<String, Zeroizing<String>>) -> String {
    static WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[^\s,;|=]+").unwrap());
    // Strip secrets/private keys/tokens only; keep host/user tokens so they can be alias-masked.
    let stripped = PEM.replace_all(s, "[redacted]");
    let stripped = SECRET.replace_all(&stripped, "[redacted]");
    let stripped = API_TOKEN.replace_all(&stripped, "[redacted]");
    let clean = Zeroizing::new(stripped.chars().take(16000).collect::<String>());
    WORD.replace_all(&clean, |caps: &regex::Captures<'_>| {
        mask_word(&caps[0], aliases)
    })
    .into_owned()
}

impl AiImportPreparedPayload {
    pub fn resolve_direct_entries(
        &self,
        mut entries: Vec<AiDirectImportEntry>,
    ) -> Result<Vec<AiDirectImportEntry>, Error> {
        if self.skeleton.redacted_free_text.is_none() {
            return Err(invalid("Structured data requires a mapping"));
        }
        for e in &mut entries {
            e.password = None;
            for field in [
                Some(&mut e.host),
                e.username.as_mut(),
                e.group.as_mut(),
                e.name.as_mut(),
                e.domain.as_mut(),
                e.initial_remote_path.as_mut(),
            ]
            .into_iter()
            .flatten()
            {
                let value = self
                    .aliases
                    .get(field)
                    .ok_or_else(|| invalid("Unrecognized text reference"))?;
                field.clone_from(value);
            }
        }
        Ok(entries)
    }
}

fn inspect_one(
    file_name: &str,
    bytes: Bytes,
    include: bool,
    names: &HashSet<String>,
    decrypted: bool,
    has_passphrase: bool,
) -> Result<AiImportInspection, Error> {
    let raw = text(&bytes);
    if let Some(s) = raw
        && let Ok(mut result) = parse_clipboard_ai_import(s, names, include)
    {
        result.resolved_via = if decrypted {
            AiImportResolutionMode::LocalDecryptedAndMapped
        } else {
            AiImportResolutionMode::LocalFastPath
        };
        return Ok(AiImportInspection::Direct(result));
    }
    let mut aliases = HashMap::new();
    let mut free = None;
    let (kind, description, encrypted) = match raw {
        None => ("binary", String::new(), false),
        Some(s) => structure(s).unwrap_or_else(|| {
            free = Some(masked(s, &mut aliases));
            ("text", String::new(), false)
        }),
    };
    if encrypted && !has_passphrase && !decrypted {
        return Ok(AiImportInspection::NeedsPassword {
            file_name: file_name.to_owned(),
        });
    }
    let extension = Path::new(file_name)
        .extension()
        .and_then(|s| s.to_str())
        .filter(|s| s.len() <= 12 && s.bytes().all(|b| b.is_ascii_alphanumeric()))
        .map(str::to_ascii_lowercase);
    // Expose only a fixed 16-byte header prefix for binary format identification
    // (covers ASCII signatures like "SQLite format 3\0", "Salted__", "7z", KDBX)
    // while never encoding text files or decrypted payloads.
    let magic_hex = if raw.is_none() && !decrypted {
        bytes.iter().take(16).map(|b| format!("{b:02x}")).collect()
    } else {
        String::new()
    };
    let skeleton = ImportSkeleton {
        file_name: extension
            .as_ref()
            .map_or_else(|| "input".into(), |e| format!("input.{e}")),
        extension,
        byte_len: bytes.len(),
        is_binary: raw.is_none(),
        magic_hex,
        detected_container: kind.into(),
        structure_summary: description,
        redacted_free_text: free,
    };
    Ok(AiImportInspection::NeedsAi(AiImportPreparedPayload {
        skeleton,
        raw_bytes: bytes,
        file_name: file_name.into(),
        include_passwords: include,
        aliases,
    }))
}

fn inspect_files(
    files: Vec<(String, Bytes)>,
    pass: Option<&str>,
    include: bool,
    names: &HashSet<String>,
    decrypted: bool,
) -> Result<AiImportInspection, Error> {
    let mut merged: Option<AiImportLocalResult> = None;
    let mut pending = None;
    let mut remaining = LIMIT;
    for (name, bytes) in files {
        let zip = bytes.starts_with(b"PK\x03\x04");
        let members = if zip {
            let Some(members) = zip_text(&bytes, pass)? else {
                return Ok(AiImportInspection::NeedsPassword { file_name: name });
            };
            members
        } else {
            vec![bytes]
        };
        for bytes in members {
            remaining = remaining
                .checked_sub(bytes.len())
                .ok_or_else(|| invalid("Import exceeds size limit"))?;
            match inspect_one(
                &name,
                bytes,
                include,
                names,
                decrypted || zip && pass.is_some(),
                pass.is_some_and(|p| !p.is_empty()),
            )? {
                AiImportInspection::Direct(mut result) => {
                    if let Some(total) = &mut merged {
                        for draft in result.preview.drafts {
                            let password = result.staged_passwords.0.remove(&draft.id);
                            total.push(draft, password, names);
                        }
                        total.preview.errors.extend(result.preview.errors);
                    } else {
                        merged = Some(result)
                    }
                }
                other => {
                    if pending.is_some() {
                        return Err(invalid("Inspect unfamiliar files individually"));
                    }
                    pending = Some(other);
                }
            }
        }
    }
    match (merged, pending) {
        (Some(r), None) => Ok(AiImportInspection::Direct(r)),
        (None, Some(p)) => Ok(p),
        _ => Err(invalid("Inspect unfamiliar files individually")),
    }
}

pub fn inspect_ai_import_input(
    input: &AiImportInput,
    existing_names: &HashSet<String>,
) -> Result<AiImportInspection, Error> {
    let mut files = Vec::new();
    let mut remaining = LIMIT;
    if let Some(s) = input.pasted_text.as_ref().filter(|s| !s.trim().is_empty()) {
        remaining = remaining
            .checked_sub(s.len())
            .ok_or_else(|| invalid("Import exceeds size limit"))?;
        files.push(("clipboard".into(), Zeroizing::new(s.as_bytes().to_vec())));
    }
    for path in &input.paths {
        if !path.is_file() {
            return Err(invalid("Expected a regular import file"));
        }
        let bytes = bounded(
            fs::File::open(path).map_err(|_| invalid("Cannot open import file"))?,
            remaining,
        )?;
        remaining -= bytes.len();
        files.push((
            path.file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            bytes,
        ));
    }
    if files.is_empty() {
        return Err(Error::EmptyPaths);
    }
    inspect_files(
        files,
        input.passphrase.as_ref().map(|p| p.as_str()),
        input.include_passwords,
        existing_names,
        false,
    )
}

pub fn inspect_decrypted_bytes(
    file_name: &str,
    bytes: &[u8],
    include_passwords: bool,
    existing_names: &HashSet<String>,
) -> Result<AiImportInspection, Error> {
    if bytes.len() > LIMIT {
        return Err(invalid("Import exceeds size limit"));
    }
    inspect_files(
        vec![(file_name.into(), Zeroizing::new(bytes.to_vec()))],
        None,
        include_passwords,
        existing_names,
        true,
    )
}
