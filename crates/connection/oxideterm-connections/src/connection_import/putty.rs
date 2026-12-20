// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::{collections::BTreeMap, path::Path};

use percent_encoding::percent_decode_str;

use super::{
    ConnectionImportError, ConnectionImportSource, DEFAULT_IMPORTED_GROUP,
    ImportedConnectionAuthType, ImportedConnectionDraft, ImportedConnectionProtocol, dedupe,
    draft_id, normalize_key, parse_plain_setting, read_text_file, visit_files,
};

const SOURCE: ConnectionImportSource = ConnectionImportSource::Putty;

pub(super) fn parse_path(
    path: &Path,
) -> Result<Vec<ImportedConnectionDraft>, ConnectionImportError> {
    if path.is_dir() {
        let mut drafts = Vec::new();
        visit_files(path, &mut |file| {
            let file_name = file
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            if is_default_settings_name(&file_name) || file_name.starts_with('.') {
                return Ok(());
            }
            if file
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("reg"))
            {
                let content = read_text_file(file)?;
                drafts.extend(parse_reg_content(&content, file));
            } else {
                let content = read_text_file(file)?;
                if let Some(draft) = parse_session_file_content(&content, file, &file_name) {
                    drafts.push(draft);
                }
            }
            Ok(())
        })?;
        return Ok(drafts);
    }

    let content = read_text_file(path)?;
    if path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("reg"))
        || looks_like_reg_export(&content)
    {
        return Ok(parse_reg_content(&content, path));
    }

    let file_name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    Ok(parse_session_file_content(&content, path, &file_name)
        .into_iter()
        .collect())
}

fn looks_like_reg_export(content: &str) -> bool {
    let first_non_empty = content
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("");
    first_non_empty.starts_with("Windows Registry Editor")
        || first_non_empty.eq_ignore_ascii_case("REGEDIT4")
        || content.contains("\\PuTTY\\Sessions\\")
}

pub(super) fn parse_reg_content(content: &str, path: &Path) -> Vec<ImportedConnectionDraft> {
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
        let Some(raw_name) = session else {
            fields.clear();
            warnings.clear();
            unsupported.clear();
            return;
        };
        if let Some(draft) = build_draft(
            path,
            &raw_name,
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
            if let Some(session_name) = extract_putty_reg_session_name(section)
                && !is_default_settings_name(session_name)
            {
                current_session = Some(session_name.to_string());
            }
            continue;
        }
        if current_session.is_none() {
            continue;
        }
        let Some((key, value)) = parse_reg_value_line(trimmed) else {
            continue;
        };
        let normalized = normalize_key(&key);
        if matches!(
            normalized.as_str(),
            "proxymethod" | "proxyhost" | "proxyport" | "proxytelnetcommand"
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

    drafts
}

fn parse_session_file_content(
    content: &str,
    path: &Path,
    raw_name: &str,
) -> Option<ImportedConnectionDraft> {
    let mut fields = BTreeMap::new();
    let mut warnings = Vec::new();
    let mut unsupported = Vec::new();

    for line in content.lines() {
        let Some((key, value)) = parse_plain_setting(line) else {
            continue;
        };
        let normalized = normalize_key(&key);
        if matches!(
            normalized.as_str(),
            "proxymethod" | "proxyhost" | "proxyport" | "proxytelnetcommand"
        ) {
            if !value.trim().is_empty() && value.trim() != "0" {
                warnings.push("Proxy/jump setting was not imported".to_string());
                unsupported.push(key);
            }
            continue;
        }
        fields.insert(normalized, value);
    }

    build_draft(path, raw_name, fields, warnings, unsupported)
}

fn build_draft(
    path: &Path,
    raw_session_name: &str,
    fields: BTreeMap<String, String>,
    mut warnings: Vec<String>,
    unsupported_fields: Vec<String>,
) -> Option<ImportedConnectionDraft> {
    if let Some(protocol) = fields.get("protocol").map(String::as_str) {
        if !protocol.trim().is_empty() && !protocol.trim().eq_ignore_ascii_case("ssh") {
            return None;
        }
    }

    let raw_host = fields
        .get("hostname")
        .map(String::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())?;
    let (host, embedded_user) = match raw_host.rsplit_once('@') {
        Some((user, host)) if !user.trim().is_empty() && !host.trim().is_empty() => {
            (host.trim().to_string(), Some(user.trim().to_string()))
        }
        _ => (raw_host.to_string(), None),
    };

    let username = fields
        .get("username")
        .map(String::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned)
        .or(embedded_user)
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
        .map(String::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned);
    let try_agent = fields
        .get("tryagent")
        .is_some_and(|value| value.trim() == "1");
    let auth_type = if key_path.is_some() {
        ImportedConnectionAuthType::Key
    } else if try_agent {
        ImportedConnectionAuthType::Agent
    } else {
        ImportedConnectionAuthType::Password
    };

    // Preserve literal dots in PuTTY session filenames by decoding the full name
    // instead of stripping an extension.
    let name = decode_putty_name(raw_session_name);
    let name = if name.trim().is_empty() {
        host.clone()
    } else {
        name
    };

    let mut draft = ImportedConnectionDraft {
        id: String::new(),
        source: SOURCE,
        source_path: path.display().to_string(),
        name,
        group: Some(DEFAULT_IMPORTED_GROUP.to_string()),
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

fn extract_putty_reg_session_name(section: &str) -> Option<&str> {
    let lower = section.to_ascii_lowercase();
    let marker = "\\putty\\sessions\\";
    let index = lower.find(marker)?;
    let rest = &section[index + marker.len()..];
    if rest.is_empty() || rest.contains('\\') {
        return None;
    }
    Some(rest)
}

fn parse_reg_value_line(line: &str) -> Option<(String, String)> {
    let rest = line.strip_prefix('"')?;
    let (raw_key, after_key) = rest.split_once("\"=")?;
    let key = unescape_reg_string(raw_key);
    let after_key = after_key.trim();
    if let Some(hex) = after_key
        .strip_prefix("dword:")
        .or_else(|| after_key.strip_prefix("DWORD:"))
    {
        let value = u32::from_str_radix(hex.trim(), 16).ok()?;
        return Some((key, value.to_string()));
    }
    if let Some(inner) = after_key
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
    {
        return Some((key, unescape_reg_string(inner)));
    }
    None
}

fn unescape_reg_string(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some('\\') => out.push('\\'),
                Some('"') => out.push('"'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(ch);
        }
    }
    out
}

fn decode_putty_name(raw: &str) -> String {
    percent_decode_str(raw).decode_utf8_lossy().into_owned()
}

fn is_default_settings_name(name: &str) -> bool {
    let decoded = decode_putty_name(name);
    decoded.eq_ignore_ascii_case("Default Settings")
}
