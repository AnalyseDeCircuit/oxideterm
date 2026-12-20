// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::{collections::HashMap, path::Path};

use serde_yaml::{Mapping, Value};

use super::{
    ConnectionImportError, ConnectionImportSource, DEFAULT_IMPORTED_GROUP,
    ImportedConnectionAuthType, ImportedConnectionDraft, ImportedConnectionProtocol,
    ImportedProxyHopDraft, dedupe, draft_id, group_from_segments, read_sensitive_text_file,
};

const SOURCE: ConnectionImportSource = ConnectionImportSource::Tabby;

pub(super) fn parse_path(
    path: &Path,
) -> Result<Vec<ImportedConnectionDraft>, ConnectionImportError> {
    if path.is_dir() {
        return Err(ConnectionImportError::InvalidPath(
            path.display().to_string(),
        ));
    }
    let content = read_sensitive_text_file(path)?;
    parse_content(&content, path)
}

pub(super) fn parse_content(
    content: &str,
    path: &Path,
) -> Result<Vec<ImportedConnectionDraft>, ConnectionImportError> {
    let root: Value =
        serde_yaml::from_str(content).map_err(|error| ConnectionImportError::Parse {
            path: path.display().to_string(),
            message: format!("Invalid Tabby config: {error}"),
        })?;
    let Some(root_map) = root.as_mapping() else {
        return Err(ConnectionImportError::Parse {
            path: path.display().to_string(),
            message: "Tabby config root must be a YAML/JSON object".to_string(),
        });
    };

    let has_vault = mapping_get(root_map, "vault").is_some_and(|v| !v.is_null());
    let group_names = parse_group_names(mapping_get(root_map, "groups"));
    let Some(profiles) = mapping_get(root_map, "profiles").and_then(Value::as_sequence) else {
        return Ok(Vec::new());
    };

    // Index SSH profiles by id first so jumpHost references resolve into proxy hops.
    let mut ssh_by_id: HashMap<String, TabbySshEntry> = HashMap::new();
    let mut ordered_entries = Vec::new();
    for item in profiles {
        let Some(map) = item.as_mapping() else {
            continue;
        };
        let Some(kind) = mapping_str(map, "type") else {
            continue;
        };
        if !kind.eq_ignore_ascii_case("ssh") {
            continue;
        }
        if let Some(entry) = parse_ssh_profile(map, &group_names, has_vault) {
            if let Some(id) = entry.id.as_ref() {
                ssh_by_id.insert(id.clone(), entry.clone());
            }
            ordered_entries.push(entry);
        }
    }

    let mut drafts = Vec::with_capacity(ordered_entries.len());
    for entry in ordered_entries {
        let mut warnings = entry.warnings;
        let mut unsupported_fields = entry.unsupported_fields;
        let mut proxy_chain = Vec::new();

        if let Some(jump_id) = entry.jump_host_id.as_deref() {
            let mut visited = Vec::new();
            if let Some(id) = entry.id.as_deref() {
                visited.push(id.to_string());
            }
            resolve_jump_chain(
                jump_id,
                &ssh_by_id,
                &mut visited,
                &mut proxy_chain,
                &mut warnings,
                &mut unsupported_fields,
            );
        }

        let mut draft = ImportedConnectionDraft {
            id: String::new(),
            source: SOURCE,
            source_path: path.display().to_string(),
            name: entry.name,
            group: entry
                .group
                .or_else(|| Some(DEFAULT_IMPORTED_GROUP.to_string())),
            protocol: ImportedConnectionProtocol::Ssh,
            host: entry.host,
            port: entry.port,
            username: entry.username,
            domain: None,
            initial_remote_path: None,
            auth_type: entry.auth_type,
            key_path: entry.key_path,
            cert_path: None,
            proxy_chain,
            tags: vec![SOURCE.tag().to_string()],
            warnings: dedupe(warnings),
            unsupported_fields: dedupe(unsupported_fields),
            duplicate: false,
            importable: true,
            note: None,
            has_password: false,
            has_saved_password: false,
        };
        draft.id = draft_id(&draft);
        drafts.push(draft);
    }

    Ok(drafts)
}

#[derive(Clone)]
struct TabbySshEntry {
    id: Option<String>,
    name: String,
    group: Option<String>,
    host: String,
    port: u16,
    username: String,
    auth_type: ImportedConnectionAuthType,
    key_path: Option<String>,
    agent_forwarding: bool,
    jump_host_id: Option<String>,
    warnings: Vec<String>,
    unsupported_fields: Vec<String>,
}

fn parse_group_names(value: Option<&Value>) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let Some(items) = value.and_then(Value::as_sequence) else {
        return map;
    };
    for item in items {
        let Some(entry) = item.as_mapping() else {
            continue;
        };
        if let (Some(id), Some(name)) = (mapping_str(entry, "id"), mapping_str(entry, "name")) {
            map.insert(id, name);
        }
    }
    map
}

fn parse_ssh_profile(
    map: &Mapping,
    group_names: &HashMap<String, String>,
    has_vault: bool,
) -> Option<TabbySshEntry> {
    let options = mapping_get(map, "options").and_then(Value::as_mapping)?;
    let host = mapping_str(options, "host")?;
    let port = mapping_u16(options, "port").unwrap_or(22);
    let username = mapping_str(options, "user").unwrap_or_else(whoami::username);
    let name = mapping_str(map, "name").unwrap_or_else(|| host.clone());
    let id = mapping_str(map, "id");

    let group = mapping_str(map, "group").and_then(|raw_group| {
        let resolved = group_names
            .get(&raw_group)
            .map(String::as_str)
            .unwrap_or(&raw_group);
        group_from_segments(resolved.split(['/', '\\']))
    });

    let mut warnings = Vec::new();
    let mut unsupported_fields = Vec::new();

    if mapping_get(options, "password").is_some_and(|v| !v.is_null()) {
        warnings.push("Password was not imported".to_string());
        unsupported_fields.push("options.password".to_string());
    } else if has_vault
        && mapping_str(options, "auth").is_some_and(|auth| auth.eq_ignore_ascii_case("password"))
    {
        warnings.push("Tabby vault secrets were not imported".to_string());
    }

    if mapping_str(options, "proxyCommand").is_some() {
        warnings.push("Proxy/jump setting was not imported".to_string());
        unsupported_fields.push("options.proxyCommand".to_string());
    }
    if mapping_str(options, "socksProxyHost").is_some()
        || mapping_str(options, "httpProxyHost").is_some()
    {
        warnings.push("Proxy/jump setting was not imported".to_string());
        unsupported_fields.push("options.proxy".to_string());
    }

    let key_path = mapping_get(options, "privateKeys")
        .and_then(Value::as_sequence)
        .and_then(|keys| keys.iter().find_map(value_non_empty_str))
        .or_else(|| mapping_str(options, "privateKey"));

    let auth_raw = mapping_str(options, "auth");
    let auth_type = match auth_raw.as_deref().map(str::to_ascii_lowercase).as_deref() {
        Some("agent") => ImportedConnectionAuthType::Agent,
        Some("publickey") if key_path.is_some() => ImportedConnectionAuthType::Key,
        Some("publickey") => ImportedConnectionAuthType::Agent,
        _ if key_path.is_some() => ImportedConnectionAuthType::Key,
        _ => ImportedConnectionAuthType::Password,
    };

    let agent_forwarding = mapping_get(options, "agentForward")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let jump_host_id = mapping_str(options, "jumpHost");

    Some(TabbySshEntry {
        id,
        name,
        group,
        host,
        port,
        username,
        auth_type,
        key_path,
        agent_forwarding,
        jump_host_id,
        warnings,
        unsupported_fields,
    })
}

fn resolve_jump_chain(
    jump_id: &str,
    ssh_by_id: &HashMap<String, TabbySshEntry>,
    visited: &mut Vec<String>,
    proxy_chain: &mut Vec<ImportedProxyHopDraft>,
    warnings: &mut Vec<String>,
    unsupported_fields: &mut Vec<String>,
) {
    if visited.iter().any(|seen| seen == jump_id) {
        warnings.push("Cyclic jumpHost reference skipped".to_string());
        return;
    }
    let Some(jump) = ssh_by_id.get(jump_id) else {
        warnings.push("Proxy/jump setting was not imported".to_string());
        unsupported_fields.push("options.jumpHost".to_string());
        return;
    };
    visited.push(jump_id.to_string());
    if let Some(parent_jump) = jump.jump_host_id.as_deref() {
        resolve_jump_chain(
            parent_jump,
            ssh_by_id,
            visited,
            proxy_chain,
            warnings,
            unsupported_fields,
        );
    }
    proxy_chain.push(ImportedProxyHopDraft {
        host: jump.host.clone(),
        port: jump.port,
        username: jump.username.clone(),
        auth_type: jump.auth_type,
        key_path: jump.key_path.clone(),
        cert_path: None,
        agent_forwarding: jump.agent_forwarding,
    });
}

fn mapping_get<'a>(map: &'a Mapping, key: &str) -> Option<&'a Value> {
    map.get(Value::String(key.to_string()))
}

fn value_non_empty_str(value: &Value) -> Option<String> {
    value
        .as_str()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned)
}

fn mapping_str(map: &Mapping, key: &str) -> Option<String> {
    mapping_get(map, key).and_then(value_non_empty_str)
}

fn mapping_u16(map: &Mapping, key: &str) -> Option<u16> {
    let value = mapping_get(map, key)?;
    if let Some(number) = value.as_u64() {
        return u16::try_from(number).ok();
    }
    value
        .as_str()
        .and_then(|raw| raw.trim().parse::<u16>().ok())
}
