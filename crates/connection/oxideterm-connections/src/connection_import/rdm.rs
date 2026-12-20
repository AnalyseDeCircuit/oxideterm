// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::{
    collections::{HashMap, HashSet},
    path::Path,
};

use serde_json::{Map, Value};

use crate::SecretString;

use super::{
    ConnectionImportError, ConnectionImportErrorInfo, ConnectionImportSource,
    DEFAULT_IMPORTED_GROUP, ImportedConnectionAuthType, ImportedConnectionDraft,
    ImportedConnectionProtocol, dedupe, draft_id, group_from_segments, pick_json_string,
    pick_json_u16, read_sensitive_text_file, xterminal,
};

const SOURCE: ConnectionImportSource = ConnectionImportSource::RemoteDesktopManager;

pub(super) fn collect(
    paths: &[String],
    selected_ids: Option<&HashSet<String>>,
    drafts: &mut Vec<ImportedConnectionDraft>,
    errors: &mut Vec<ConnectionImportErrorInfo>,
    credentials: &mut HashMap<String, xterminal::Credential>,
) {
    for raw_path in paths {
        let path = Path::new(raw_path);
        if path.is_dir() {
            errors.push(ConnectionImportErrorInfo {
                source_path: raw_path.clone(),
                message: ConnectionImportError::InvalidPath(raw_path.clone()).to_string(),
            });
            continue;
        }
        let content = match read_sensitive_text_file(path) {
            Ok(content) => content,
            Err(error) => {
                errors.push(ConnectionImportErrorInfo {
                    source_path: raw_path.clone(),
                    message: error.to_string(),
                });
                continue;
            }
        };
        let value: Value = match serde_json::from_str(&content) {
            Ok(value) => value,
            Err(error) => {
                errors.push(ConnectionImportErrorInfo {
                    source_path: raw_path.clone(),
                    message: format!("Invalid Remote Desktop Manager JSON: {error}"),
                });
                continue;
            }
        };
        let mut inherited_group = Vec::new();
        collect_value(
            path,
            &value,
            &mut inherited_group,
            selected_ids,
            drafts,
            credentials,
        );
    }
}

fn collect_value(
    path: &Path,
    value: &Value,
    inherited_group: &mut Vec<String>,
    selected_ids: Option<&HashSet<String>>,
    drafts: &mut Vec<ImportedConnectionDraft>,
    credentials: &mut HashMap<String, xterminal::Credential>,
) {
    match value {
        Value::Array(items) => {
            for item in items {
                collect_value(
                    path,
                    item,
                    inherited_group,
                    selected_ids,
                    drafts,
                    credentials,
                );
            }
        }
        Value::Object(map) => {
            let conn_type = connection_type_label(map);
            let is_group = conn_type
                .as_deref()
                .is_some_and(|kind| kind.eq_ignore_ascii_case("group") || kind == "25");

            let explicit_group = pick_json_string(map, &["Group", "group", "GroupDetails"]);
            let pushed_group = if is_group {
                pick_json_string(map, &["Name", "name"]).map(|name| {
                    inherited_group.push(name);
                    1usize
                })
            } else {
                None
            };

            if !is_group {
                if let Some((draft, credential)) = parse_connection(
                    path,
                    map,
                    conn_type.as_deref(),
                    inherited_group,
                    explicit_group.as_deref(),
                ) {
                    let keep_secret =
                        selected_ids.is_none_or(|selected| selected.contains(&draft.id));
                    if keep_secret && let Some(cred) = credential {
                        credentials.insert(draft.id.clone(), cred);
                    }
                    drafts.push(draft);
                }
            }

            for child_key in [
                "Connections",
                "connections",
                "SubConnections",
                "subConnections",
            ] {
                if let Some(children) = map.get(child_key) {
                    collect_value(
                        path,
                        children,
                        inherited_group,
                        selected_ids,
                        drafts,
                        credentials,
                    );
                }
            }

            if pushed_group.is_some() {
                inherited_group.pop();
            }
        }
        _ => {}
    }
}

fn parse_connection(
    path: &Path,
    map: &Map<String, Value>,
    conn_type: Option<&str>,
    inherited_group: &[String],
    explicit_group: Option<&str>,
) -> Option<(ImportedConnectionDraft, Option<xterminal::Credential>)> {
    let protocol = match conn_type?.to_ascii_lowercase().as_str() {
        "sshshell" | "ssh" | "putty" | "11" | "78" | "81" => ImportedConnectionProtocol::Ssh,
        "rdpconfigured" | "rdp" | "1" => ImportedConnectionProtocol::Rdp,
        "vnc" | "10" => ImportedConnectionProtocol::Vnc,
        _ => return None,
    };

    let terminal = map.get("Terminal").and_then(Value::as_object);
    let rdp_section = map.get("RDP").and_then(Value::as_object);
    let vnc_section = map.get("VNC").and_then(Value::as_object);
    let credentials_section = map.get("Credentials").and_then(Value::as_object);

    let raw_host = pick_json_string(map, &["Host", "host", "Url", "url", "HostName", "hostName"])
        .or_else(|| terminal.and_then(|t| pick_json_string(t, &["Host", "host"])))
        .or_else(|| rdp_section.and_then(|r| pick_json_string(r, &["Host", "host", "Server"])))
        .or_else(|| vnc_section.and_then(|v| pick_json_string(v, &["Host", "host"])))?;

    let (host, embedded_port) = split_host_and_port(&raw_host);
    let default_port = protocol.default_port();
    let port = pick_json_u16(map, &["HostPort", "Port", "port"])
        .or_else(|| terminal.and_then(|t| pick_json_u16(t, &["HostPort", "Port", "port"])))
        .or_else(|| rdp_section.and_then(|r| pick_json_u16(r, &["Port", "port"])))
        .or_else(|| vnc_section.and_then(|v| pick_json_u16(v, &["Port", "port"])))
        .or(embedded_port)
        .filter(|port| *port > 0)
        .unwrap_or(default_port);

    let raw_username = pick_json_string(map, &["UserName", "Username", "username", "User"])
        .or_else(|| {
            credentials_section
                .and_then(|c| pick_json_string(c, &["UserName", "Username", "username"]))
        })
        .or_else(|| terminal.and_then(|t| pick_json_string(t, &["UserName", "Username"])));
    let raw_domain = pick_json_string(map, &["Domain", "domain"])
        .or_else(|| credentials_section.and_then(|c| pick_json_string(c, &["Domain", "domain"])));

    let (username, domain) = match (raw_username, raw_domain) {
        (Some(user), Some(domain)) => (user, Some(domain)),
        (Some(user), None) if protocol == ImportedConnectionProtocol::Rdp => {
            if let Some((dom, name)) = user.split_once('\\')
                && !dom.is_empty()
                && !name.is_empty()
            {
                (name.to_string(), Some(dom.to_string()))
            } else {
                (user, None)
            }
        }
        (Some(user), None) => (user, None),
        (None, domain) => {
            let fallback = if protocol == ImportedConnectionProtocol::Ssh {
                whoami::username()
            } else {
                String::new()
            };
            (fallback, domain)
        }
    };

    let name = pick_json_string(map, &["Name", "name"]).unwrap_or_else(|| host.clone());
    let key_path = pick_json_string(map, &["PrivateKeyPath", "PrivateKeyFileName", "KeyPath"])
        .or_else(|| {
            credentials_section.and_then(|c| {
                pick_json_string(c, &["PrivateKeyPath", "PrivateKeyFileName", "KeyPath"])
            })
        })
        .or_else(|| {
            terminal.and_then(|t| pick_json_string(t, &["PrivateKeyPath", "PrivateKeyFileName"]))
        });

    let mut warnings = Vec::new();
    let mut unsupported_fields = Vec::new();
    let mut credential: Option<xterminal::Credential> = None;

    // RDM JSON exports include plaintext `Password` only when the user explicitly
    // exported credentials unencrypted; `SafePassword` is encrypted and cannot be decrypted here.
    let plain_password = extract_plaintext_password(map)
        .or_else(|| credentials_section.and_then(extract_plaintext_password));
    let has_encrypted_password = has_non_empty_field(map, "SafePassword")
        || credentials_section.is_some_and(|c| has_non_empty_field(c, "SafePassword"));

    if let Some(secret) = plain_password {
        credential = Some(xterminal::Credential::Password(secret));
    } else if has_encrypted_password {
        warnings.push("Password was not imported".to_string());
        unsupported_fields.push("SafePassword".to_string());
    }

    let auth_type = if key_path.is_some() && protocol == ImportedConnectionProtocol::Ssh {
        ImportedConnectionAuthType::Key
    } else {
        ImportedConnectionAuthType::Password
    };

    let group = if let Some(explicit) = explicit_group {
        group_from_segments(explicit.split(['\\', '/']))
    } else {
        group_from_segments(inherited_group.iter().map(String::as_str))
    };

    let has_saved_password = credential.is_some();
    let mut draft = ImportedConnectionDraft {
        id: String::new(),
        source: SOURCE,
        source_path: path.display().to_string(),
        name,
        group: group.or_else(|| Some(DEFAULT_IMPORTED_GROUP.to_string())),
        protocol,
        host,
        port,
        username,
        domain,
        initial_remote_path: None,
        auth_type,
        key_path,
        cert_path: None,
        proxy_chain: Vec::new(),
        tags: vec![SOURCE.tag().to_string()],
        warnings: dedupe(warnings),
        unsupported_fields: dedupe(unsupported_fields),
        duplicate: false,
        importable: true,
        note: None,
        has_password: has_saved_password,
        has_saved_password,
    };
    draft.id = draft_id(&draft);
    Some((draft, credential))
}

fn connection_type_label(map: &Map<String, Value>) -> Option<String> {
    let value = map
        .get("ConnectionType")
        .or_else(|| map.get("connectionType"))?;
    match value {
        Value::String(s) if !s.trim().is_empty() => Some(s.trim().to_string()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn extract_plaintext_password(map: &Map<String, Value>) -> Option<SecretString> {
    let raw = map
        .get("Password")
        .or_else(|| map.get("password"))
        .and_then(Value::as_str)?;
    if raw.is_empty() {
        return None;
    }
    Some(SecretString::from(raw.to_string()))
}

fn has_non_empty_field(map: &Map<String, Value>, key: &str) -> bool {
    map.get(key)
        .and_then(Value::as_str)
        .is_some_and(|value| !value.trim().is_empty())
}

fn split_host_and_port(raw: &str) -> (String, Option<u16>) {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix('[')
        && let Some((host, suffix)) = rest.split_once(']')
    {
        let port = suffix.strip_prefix(':').and_then(|p| p.parse::<u16>().ok());
        return (host.to_string(), port);
    }
    if trimmed.matches(':').count() == 1
        && let Some((host, port_str)) = trimmed.rsplit_once(':')
        && let Ok(port) = port_str.parse::<u16>()
    {
        return (host.trim().to_string(), Some(port));
    }
    (trimmed.to_string(), None)
}
