// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::{collections::BTreeMap, fs, path::Path};

use encoding_rs::Encoding;
use zeroize::Zeroizing;
#[cfg(not(target_family = "wasm"))]
use {std::path::PathBuf, url::Url};

use crate::{
    DEFAULT_RDP_PORT, DEFAULT_SSH_PORT, DEFAULT_TELNET_PORT, NativeConnectionLaunch,
    ParseConnectionUriError, RemoteDesktopLaunchProtocol, TemporaryRemoteDesktopLaunch,
    TemporarySshLaunch, TemporaryTelnetLaunch, normalize_uri_host,
};

/// Returns true if `path` has an Xshell session extension (`.xsh` or `.xrdp`).
pub fn is_xshell_launch_path(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("xsh") || ext.eq_ignore_ascii_case("xrdp"))
}

#[cfg(not(target_family = "wasm"))]
/// Converts a `file://` URL pointing to a `.xsh` / `.xrdp` session file into a local path.
pub fn file_url_to_xshell_path(raw_url: &str) -> Option<PathBuf> {
    let url = Url::parse(raw_url.trim()).ok()?;
    if url.scheme() != "file" {
        return None;
    }
    let path = url.to_file_path().ok()?;
    is_xshell_launch_path(&path).then_some(path)
}

/// Reads and parses a `.xsh` or `.xrdp` session file into a temporary native launch request.
pub fn parse_xshell_session_file(
    path: &Path,
    default_username: Option<&str>,
) -> Result<NativeConnectionLaunch, String> {
    let bytes = Zeroizing::new(
        fs::read(path).map_err(|error| format!("failed to read {}: {error}", path.display()))?,
    );
    let content = Zeroizing::new(decode_session_bytes(&bytes));
    let is_xrdp = path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("xrdp"));
    parse_xshell_session_content(&content, is_xrdp, default_username)
        .map_err(|error| error.to_string())
}

pub fn parse_xshell_session_content(
    content: &str,
    is_xrdp: bool,
    default_username: Option<&str>,
) -> Result<NativeConnectionLaunch, ParseConnectionUriError> {
    let mut fields = BTreeMap::new();
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty()
            || trimmed.starts_with('#')
            || trimmed.starts_with(';')
            || (trimmed.starts_with('[') && trimmed.ends_with(']'))
        {
            continue;
        }
        let Some((raw_key, raw_value)) = trimmed.split_once('=') else {
            continue;
        };
        let key: String = raw_key
            .chars()
            .filter(|ch| ch.is_ascii_alphanumeric())
            .flat_map(char::to_lowercase)
            .collect();
        // Never retain encrypted or raw secret keys from `.xsh` files in plain maps.
        if key.contains("password") || key.contains("passphrase") || key.contains("secret") {
            continue;
        }
        let value = raw_value.trim().trim_matches('"').to_string();
        if !value.is_empty() {
            fields.entry(key).or_insert(value);
        }
    }

    let raw_host = fields
        .get("host")
        .or_else(|| fields.get("hostname"))
        .or_else(|| fields.get("address"))
        .ok_or(ParseConnectionUriError::MissingHost)?;
    let host = normalize_uri_host(raw_host)?;
    let explicit_port = fields
        .get("port")
        .and_then(|raw| raw.parse::<u16>().ok())
        .filter(|p| *p > 0);
    let username = fields
        .get("username")
        .or_else(|| fields.get("user"))
        .cloned();
    let domain = fields.get("domain").cloned();

    let protocol = fields
        .get("protocol")
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_else(|| {
            if is_xrdp {
                "rdp".to_string()
            } else {
                "ssh".to_string()
            }
        });

    match protocol.as_str() {
        "ssh" => {
            let username = username
                .or_else(|| {
                    default_username
                        .map(str::trim)
                        .filter(|u| !u.is_empty())
                        .map(ToOwned::to_owned)
                })
                .ok_or(ParseConnectionUriError::MissingUsername)?;
            Ok(NativeConnectionLaunch::Ssh(TemporarySshLaunch {
                name: None,
                username,
                host,
                port: explicit_port.unwrap_or(DEFAULT_SSH_PORT),
                password: None,
            }))
        }
        "telnet" => Ok(NativeConnectionLaunch::Telnet(TemporaryTelnetLaunch {
            host,
            port: explicit_port.unwrap_or(DEFAULT_TELNET_PORT),
            username: username.map(Zeroizing::new),
            password: None,
        })),
        "rdp" => {
            let (username, domain) = match (username, domain) {
                (Some(user), Some(dom)) => (Some(user), Some(dom)),
                (Some(user), None) => {
                    if let Some((dom, name)) = user.split_once('\\')
                        && !dom.is_empty()
                        && !name.is_empty()
                    {
                        (Some(name.to_string()), Some(dom.to_string()))
                    } else {
                        (Some(user), None)
                    }
                }
                (None, dom) => (None, dom),
            };
            Ok(NativeConnectionLaunch::RemoteDesktop(
                TemporaryRemoteDesktopLaunch {
                    protocol: RemoteDesktopLaunchProtocol::Rdp,
                    host,
                    port: explicit_port.unwrap_or(DEFAULT_RDP_PORT),
                    username,
                    domain,
                    password: None,
                },
            ))
        }
        _ => Err(ParseConnectionUriError::UnsupportedScheme),
    }
}

fn decode_session_bytes(bytes: &[u8]) -> String {
    if let Some((encoding, bom_len)) = Encoding::for_bom(bytes) {
        let (decoded, _, _) = encoding.decode(&bytes[bom_len..]);
        return decoded.into_owned();
    }
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_string(),
        Err(_) => {
            let (decoded, _, _) = encoding_rs::GBK.decode(bytes);
            decoded.into_owned()
        }
    }
}
