// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::{collections::BTreeMap, path::Path};

use percent_encoding::percent_decode_str;

use super::{
    ConnectionImportError, ConnectionImportSource, DEFAULT_IMPORTED_GROUP,
    ImportedConnectionAuthType, ImportedConnectionDraft, ImportedConnectionProtocol, dedupe,
    draft_id, group_from_segments, looks_like_secret_key, normalize_key, parse_plain_setting,
    read_sensitive_text_file,
};

const SOURCE: ConnectionImportSource = ConnectionImportSource::WinScp;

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
    let mut drafts = Vec::new();
    let mut current_session: Option<String> = None;
    let mut current_fields: BTreeMap<String, String> = BTreeMap::new();
    let mut current_warnings: Vec<String> = Vec::new();
    let mut current_unsupported: Vec<String> = Vec::new();

    let flush = |session: Option<String>,
                 fields: &mut BTreeMap<String, String>,
                 warnings: &mut Vec<String>,
                 unsupported: &mut Vec<String>,
                 drafts: &mut Vec<ImportedConnectionDraft>| {
        let Some(raw_session) = session else {
            fields.clear();
            warnings.clear();
            unsupported.clear();
            return;
        };
        if let Some(draft) = build_draft(
            path,
            &raw_session,
            std::mem::take(fields),
            std::mem::take(warnings),
            std::mem::take(unsupported),
        ) {
            drafts.push(draft);
        }
    };

    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            flush(
                current_session.take(),
                &mut current_fields,
                &mut current_warnings,
                &mut current_unsupported,
                &mut drafts,
            );
            let section = &trimmed[1..trimmed.len() - 1];
            if let Some(rest) = section
                .strip_prefix("Sessions\\")
                .or_else(|| section.strip_prefix("sessions\\"))
            {
                if !rest.eq_ignore_ascii_case("Default%20Settings")
                    && !rest.eq_ignore_ascii_case("Default Settings")
                {
                    current_session = Some(rest.to_string());
                }
            }
            continue;
        }
        if current_session.is_none() {
            continue;
        }
        let Some((key, value)) = parse_plain_setting(trimmed) else {
            continue;
        };
        let normalized = normalize_key(&key);
        if looks_like_secret_key(&normalized) {
            if !value.trim().is_empty() {
                current_warnings.push("Password was not imported".to_string());
                current_unsupported.push(key);
            }
            continue;
        }
        if matches!(
            normalized.as_str(),
            "tunnel" | "tunnelhostname" | "proxyhost" | "proxymethod"
        ) {
            if !value.trim().is_empty() && value.trim() != "0" {
                current_warnings.push("Proxy/jump setting was not imported".to_string());
                current_unsupported.push(key);
            }
            continue;
        }
        current_fields.insert(normalized, value);
    }

    flush(
        current_session.take(),
        &mut current_fields,
        &mut current_warnings,
        &mut current_unsupported,
        &mut drafts,
    );

    Ok(drafts)
}

fn build_draft(
    path: &Path,
    raw_session: &str,
    fields: BTreeMap<String, String>,
    mut warnings: Vec<String>,
    unsupported_fields: Vec<String>,
) -> Option<ImportedConnectionDraft> {
    // WinSCP FSProtocol: 0=SCP, 1=SFTP (old), 5=SFTP (default), 6=SCP; 2/3/4/7=FTP/WebDAV/S3.
    if let Some(protocol) = fields.get("fsprotocol").map(String::as_str) {
        if !matches!(protocol.trim(), "0" | "1" | "5" | "6") {
            return None;
        }
    }

    let host = fields
        .get("hostname")
        .map(|value| decode_winscp_value(value))
        .filter(|value| !value.trim().is_empty())?;
    let username = fields
        .get("username")
        .map(|value| decode_winscp_value(value))
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(whoami::username);
    let port = match fields.get("portnumber").map(String::as_str) {
        Some(raw) => match raw.trim().parse::<u16>() {
            Ok(port) if port > 0 => port,
            _ => {
                warnings.push("Invalid port; defaulted to 22".to_string());
                22
            }
        },
        None => 22,
    };
    let key_path = fields
        .get("publickeyfile")
        .map(|value| decode_winscp_value(value))
        .filter(|value| !value.trim().is_empty());
    let try_agent = fields
        .get("tryagent")
        .is_some_and(|value| value.trim() == "1");
    let auth_type = if key_path.is_some() {
        ImportedConnectionAuthType::Key
    } else if try_agent && !warnings.iter().any(|w| w.contains("Password")) {
        ImportedConnectionAuthType::Agent
    } else {
        ImportedConnectionAuthType::Password
    };

    // WinSCP encodes folder paths inside the section name using '/' separators.
    let decoded_parts: Vec<String> = raw_session
        .split('/')
        .map(decode_winscp_value)
        .map(|segment| segment.trim().to_string())
        .filter(|segment| !segment.is_empty())
        .collect();
    let (group, name) = match decoded_parts.split_last() {
        Some((leaf, parents)) => (
            group_from_segments(parents.iter().map(String::as_str)),
            leaf.clone(),
        ),
        None => (None, host.clone()),
    };

    let mut draft = ImportedConnectionDraft {
        id: String::new(),
        source: SOURCE,
        source_path: path.display().to_string(),
        name,
        group: group.or_else(|| Some(DEFAULT_IMPORTED_GROUP.to_string())),
        protocol: ImportedConnectionProtocol::Ssh,
        host,
        port,
        username,
        domain: None,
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
        has_password: false,
        has_saved_password: false,
    };
    draft.id = draft_id(&draft);
    Some(draft)
}

fn decode_winscp_value(raw: &str) -> String {
    percent_decode_str(raw).decode_utf8_lossy().into_owned()
}
