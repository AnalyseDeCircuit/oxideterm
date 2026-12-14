use super::*;
use mapping::Document;
use serde_json::Value;

const ROOT_FIELDS: &[&str] = &["connections", "schema", "format", "version"];

pub fn parse_clipboard_ai_import(
    raw: &str,
    existing_names: &HashSet<String>,
    include_passwords: bool,
) -> Result<AiImportLocalResult, ConnectionImportError> {
    parse_clipboard_ai_import_detailed(raw, existing_names, include_passwords)
        .map_err(|err| export::invalid(Path::new("import"), &err.to_string()))
}

pub fn parse_clipboard_ai_import_detailed(
    raw: &str,
    existing_names: &HashSet<String>,
    include_passwords: bool,
) -> Result<AiImportLocalResult, ClipboardAiImportError> {
    use ClipboardAiImportError::*;
    if raw.len() > LIMIT {
        return Err(ExceedsSizeLimit);
    }
    let input = raw.trim().trim_start_matches('\u{feff}').trim_start();
    let preview = |doc: Document| {
        let entries = match &doc.0 {
            Value::Array(items) => items,
            Value::Object(map) if map.keys().all(|k| ROOT_FIELDS.contains(&k.as_str())) => map
                .get("connections")
                .and_then(Value::as_array)
                .ok_or(InvalidRootShape)?,
            _ => return Err(InvalidRootShape),
        };
        if entries.is_empty() {
            return Err(EmptyConnections);
        }
        Ok(preview_entries(entries, existing_names, include_passwords))
    };
    if let Ok(value) = serde_json::from_str(input) {
        return preview(Document(value));
    }

    let mut candidate = None;
    let mut malformed = false;
    let mut csv = None;
    let mut rest = input;
    while let Some((_, after)) = rest.split_once("```")
        && let Some((block, tail)) = after.split_once("```")
    {
        rest = tail;
        let (tag, body) = block
            .split_once('\n')
            .filter(|(line, _)| line.trim().chars().all(|c| c.is_ascii_alphanumeric()))
            .unwrap_or(("", block));
        let body = body.trim();
        match serde_json::from_str(body) {
            Ok(value) => consider(&mut candidate, Document(value), true)?,
            Err(_) if tag.trim().eq_ignore_ascii_case("json") => malformed = true,
            Err(_) if has_csv_header(body) && !body.starts_with(['{', '[']) => {
                csv.get_or_insert(body);
            }
            Err(_) => {}
        }
    }
    if let Some(doc) = candidate {
        return preview(doc);
    }

    rest = input;
    while let Some(idx) = rest.find(['{', '[']) {
        let start = &rest[idx..];
        let mut stream = serde_json::Deserializer::from_str(start).into_iter::<Value>();
        if let Some(Ok(value)) = stream.next() {
            // A parsed envelope owns its nested arrays, including tags and connections.
            rest = &start[stream.byte_offset()..];
            consider(&mut candidate, Document(value), false)?;
        } else {
            // A truncated envelope may still contain a complete inner array.
            if let Some(body) = start.strip_prefix('{')
                && let Some(key) = body.trim_start().strip_prefix('"')
                && let Some((key, _)) = key.split_once('"')
                && ROOT_FIELDS.contains(&key)
                && start.contains("\"connections\"")
            {
                return Err(MalformedJson);
            }
            rest = &start[1..];
        }
    }
    if let Some(doc) = candidate {
        return preview(doc);
    }
    if malformed
        || input.starts_with(['{', '['])
        || (input.contains("\"connections\"") && input.contains(['{', '[']))
    {
        return Err(MalformedJson);
    }
    let csv = csv.unwrap_or(input);
    if !has_csv_header(csv) {
        return Err(NotConnectionDocument);
    }
    let mut result = csv_result(csv, existing_names, include_passwords).map_err(|_| InvalidCsv)?;
    result.resolved_via = AiImportResolutionMode::LocalFastPath;
    Ok(result)
}

fn has_csv_header(input: &str) -> bool {
    input.lines().next().is_some_and(|line| line.contains(','))
}

fn consider(
    candidate: &mut Option<Document>,
    doc: Document,
    fenced: bool,
) -> Result<(), ClipboardAiImportError> {
    let plausible = doc.0.get("connections").is_some()
        || doc.0.as_array().is_some_and(|items| {
            (fenced && items.is_empty()) || items.iter().any(Value::is_object)
        });
    if plausible && candidate.replace(doc).is_some() {
        return Err(ClipboardAiImportError::MultipleJsonDocuments);
    }
    Ok(())
}

fn preview_entries(
    entries: &[Value],
    names: &HashSet<String>,
    include_passwords: bool,
) -> AiImportLocalResult {
    let mut result = mapping::empty(AiImportResolutionMode::ClipboardJson);
    for (index, entry) in entries.iter().enumerate() {
        match parse_entry(entry) {
            Ok((draft, password)) => {
                let password = if password.is_empty() {
                    None
                } else if include_passwords {
                    Some(Zeroizing::new(password.to_owned()))
                } else {
                    result.omitted_passwords += 1;
                    None
                };
                result.push(draft, password, names);
            }
            Err(reason) => result.preview.errors.push(ConnectionImportErrorInfo {
                source_path: "import".into(),
                message: format!("Entry #{}: {reason}", index + 1),
            }),
        }
    }
    result
}

type Fields<'a> = HashMap<&'a str, &'a Value>;

fn safe(value: &str, password: &str) -> bool {
    mapping::safe(value)
        && !inspect::API_TOKEN.is_match(value)
        && (password.is_empty() || !value.contains(password))
}

// Borrow values from the zeroizing document so aliases never duplicate secrets.
fn fields<'a>(entry: &'a Value, parent_password: Option<&str>) -> Result<Fields<'a>, String> {
    let hop = parent_password.is_some();
    let object = entry.as_object().ok_or(if hop {
        "Expected a proxy hop object"
    } else {
        "Expected a connection object"
    })?;
    let mut fields = HashMap::new();
    let mut unknown = Vec::new();
    for (key, value) in object {
        let key = match key.as_str() {
            "host" | "hostname" | "address" | "ip" => "host",
            "username" | "user" | "login" => "username",
            "key_path" | "identity_file" | "private_key_path" => "key_path",
            "cert_path" | "certificate_path" => "cert_path",
            "auth_type" | "auth" => "auth_type",
            "port" => "port",
            "agent_forwarding" if hop => "agent_forwarding",
            "name" | "label" | "title" if !hop => "name",
            "group" | "folder" | "category" if !hop => "group",
            "note" | "notes" | "description" | "comment" if !hop => "note",
            "initial_remote_path" | "remote_path" | "remote_dir" if !hop => "initial_remote_path",
            "password" | "passwd" | "pass" | "pwd" if !hop => "password",
            "proxy_chain" | "jump_hosts" if !hop => "proxy_chain",
            k @ ("domain" | "protocol" | "tags") if !hop => k,
            other => {
                unknown.push(other);
                continue;
            }
        };
        if fields.insert(key, value).is_some() {
            return Err(format!("conflicting fields for {key}"));
        }
    }
    if !unknown.is_empty() {
        let password = parent_password.unwrap_or(string(&fields, "password")?);
        for key in &mut unknown {
            if !safe(key, password) || key.contains(char::is_control) {
                *key = "<redacted>";
            }
        }
        unknown.sort_unstable();
        return Err(format!("unsupported field(s): {}", unknown.join(", ")));
    }
    Ok(fields)
}

fn string<'a>(fields: &Fields<'a>, key: &str) -> Result<&'a str, String> {
    match fields.get(key).copied() {
        None | Some(Value::Null) => Ok(""),
        Some(Value::String(value)) => Ok(value.as_str()),
        _ => Err(format!("Expected a string for {key}")),
    }
}

fn host<'a>(fields: &Fields<'a>) -> Result<&'a str, String> {
    let host = string(fields, "host")?.trim();
    if host.is_empty() {
        return Err("Missing host".into());
    }
    if host.contains("://") || host.contains('@') {
        return Err("Host must not include a URI scheme or login".into());
    }
    Ok(host)
}

fn auth_type(
    fields: &Fields,
    default: ImportedConnectionAuthType,
) -> Result<ImportedConnectionAuthType, String> {
    use ImportedConnectionAuthType::*;
    let auth = match fields.get("auth_type").copied() {
        None | Some(Value::Null) => return Ok(default),
        Some(Value::String(s)) if s.trim().is_empty() => return Ok(default),
        Some(Value::String(s)) => s.as_str(),
        _ => return Err("Unsupported auth_type".into()),
    };
    match auth.trim().to_ascii_lowercase().as_str() {
        "password" => Ok(Password),
        "key" | "private_key" | "publickey" => Ok(Key),
        "certificate" | "cert" => Ok(Certificate),
        "agent" | "ssh_agent" => Ok(Agent),
        _ => Err("Unsupported auth_type".into()),
    }
}

fn parse_hop(value: &Value, password: &str) -> Result<ImportedProxyHopDraft, String> {
    use ImportedConnectionAuthType::*;
    let fields = fields(value, Some(password))?;
    let host = host(&fields)?;
    let username = string(&fields, "username")?;
    let key = string(&fields, "key_path")?;
    let cert = string(&fields, "cert_path")?;
    if ![host, username, key, cert]
        .into_iter()
        .all(|s| safe(s, password))
        || key.contains(['\r', '\n'])
        || cert.contains(['\r', '\n'])
    {
        return Err("Unsafe connection metadata".into());
    }
    let port = match fields.get("port").copied() {
        None | Some(Value::Null) => ImportedConnectionProtocol::Ssh.default_port(),
        Some(Value::String(s)) if s.trim().is_empty() => {
            ImportedConnectionProtocol::Ssh.default_port()
        }
        Some(Value::Number(n)) => n
            .as_u64()
            .and_then(|n| u16::try_from(n).ok())
            .ok_or("Invalid port")?,
        Some(Value::String(s)) if s.trim().bytes().all(|b| b.is_ascii_digit()) => {
            s.trim().parse().map_err(|_| "Invalid port")?
        }
        _ => return Err("Invalid port".into()),
    };
    if port == 0 {
        return Err("Invalid port".into());
    }
    let agent_forwarding = match fields.get("agent_forwarding").copied() {
        None | Some(Value::Null) => false,
        Some(v) => v
            .as_bool()
            .ok_or("Expected a boolean for agent_forwarding")?,
    };
    let key = key.trim();
    let cert = cert.trim();
    let default = if !key.is_empty() {
        Key
    } else if !cert.is_empty() {
        Certificate
    } else {
        Password
    };
    Ok(ImportedProxyHopDraft {
        host: host.to_owned(),
        port,
        username: username.trim().to_owned(),
        auth_type: auth_type(&fields, default)?,
        key_path: (!key.is_empty()).then(|| key.to_owned()),
        cert_path: (!cert.is_empty()).then(|| cert.to_owned()),
        agent_forwarding,
    })
}

fn parse_entry(entry: &Value) -> Result<(ImportedConnectionDraft, &str), String> {
    use ImportedConnectionProtocol::*;
    let fields = fields(entry, None)?;
    let string = |key: &str| string(&fields, key);
    let password = string("password")?;
    let safe = |s: &str| safe(s, password);
    let host = host(&fields)?;
    let protocol = string("protocol").map_err(|_| "Unsupported protocol")?;
    let protocol = match protocol.trim().to_ascii_lowercase().as_str() {
        "" | "ssh" | "ssh2" | "openssh" => Ssh,
        "sftp" => Sftp,
        "ftp" => Ftp,
        "ftps" | "ftp-tls" | "ftpes" | "ftp_tls" => Ftps,
        "rdp" | "mstsc" => Rdp,
        "vnc" | "rfb" => Vnc,
        _ => return Err("Unsupported protocol".into()),
    };
    let port = match fields.get("port") {
        None | Some(Value::Null) => String::new(),
        Some(Value::Number(n)) if n.is_u64() => n.to_string(),
        Some(Value::String(s)) if s.trim().bytes().all(|b| b.is_ascii_digit()) => {
            s.trim().to_owned()
        }
        _ => return Err("Invalid port".into()),
    };
    let note = string("note")?.trim();
    let cert = string("cert_path")?;
    let site = export::Site {
        host,
        port: &port,
        name: string("name")?,
        user: string("username")?,
        group: string("group")?,
        domain: string("domain")?,
        remote: string("initial_remote_path")?,
        key: string("key_path")?,
        ..Default::default()
    };
    let metadata = [
        host,
        site.name,
        site.user,
        site.group,
        site.domain,
        site.remote,
        site.key,
        cert,
        note,
    ];
    if !metadata.into_iter().all(safe)
        || site.key.contains(['\r', '\n'])
        || cert.contains(['\r', '\n'])
    {
        return Err("Unsafe connection metadata".into());
    }
    let tags: Vec<_> = match fields.get("tags") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::String(s)) => s.split([',', ';', '|']).collect(),
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| item.as_str().ok_or("Expected strings in tags"))
            .collect::<Result<_, _>>()?,
        _ => return Err("Expected a string or string array for tags".into()),
    };
    if !tags.iter().all(|tag| safe(tag)) {
        return Err("Unsafe tags".into());
    }
    let mut draft = site
        .draft(SOURCE, Path::new("import"), protocol)
        .map_err(|_| "Invalid host or username")?;
    if draft.port == 0 {
        return Err("Invalid port".into());
    }
    let cert = cert.trim();
    if !cert.is_empty() {
        draft.cert_path = Some(cert.to_owned());
        draft.auth_type = ImportedConnectionAuthType::Certificate;
    }
    draft.auth_type = auth_type(&fields, draft.auth_type)?;
    if let Some(chain) = fields.get("proxy_chain").copied()
        && !chain.is_null()
    {
        let hops = chain
            .as_array()
            .ok_or("Expected an array for proxy_chain")?;
        if protocol != Ssh && !hops.is_empty() {
            return Err("proxy_chain is only supported for ssh".into());
        }
        draft.proxy_chain = hops
            .iter()
            .map(|hop| parse_hop(hop, password))
            .collect::<Result<_, _>>()?;
    }
    draft.note = (!note.is_empty()).then(|| note.to_owned());
    draft.tags = dedupe(
        tags.into_iter()
            .map(str::trim)
            .filter(|tag| !tag.is_empty())
            .map(str::to_owned)
            .collect(),
    );
    Ok((draft, password))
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
