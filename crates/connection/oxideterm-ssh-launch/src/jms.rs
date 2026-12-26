// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use base64::Engine as _;
use percent_encoding::percent_decode_str;
use serde_json::{Map, Value};
use zeroize::Zeroizing;

use crate::{
    DEFAULT_RDP_PORT, DEFAULT_SSH_PORT, DEFAULT_TELNET_PORT, DEFAULT_VNC_PORT,
    NativeConnectionLaunch, ParseConnectionUriError, RemoteDesktopLaunchProtocol,
    TemporaryRemoteDesktopLaunch, TemporarySshLaunch, TemporaryTelnetLaunch, normalize_uri_host,
};

pub(crate) fn parse_jms_uri(
    remainder: &str,
    default_username: Option<&str>,
) -> Result<NativeConnectionLaunch, ParseConnectionUriError> {
    let encoded_payload = extract_jms_base64_payload(remainder)?;
    let decoded_bytes = decode_jms_base64(&encoded_payload)?;
    let decoded_text = Zeroizing::new(
        String::from_utf8(decoded_bytes.to_vec()).map_err(|_| ParseConnectionUriError::Invalid)?,
    );
    parse_jms_json(&decoded_text, default_username)
}

fn extract_jms_base64_payload(
    remainder: &str,
) -> Result<Zeroizing<String>, ParseConnectionUriError> {
    let trimmed = remainder.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return Err(ParseConnectionUriError::Invalid);
    }

    // JumpServer emits either `jms://<base64>` or `jms://<action>?data=<base64>`.
    if let Some((_, query)) = trimmed.split_once('?') {
        for pair in query.split('&') {
            if let Some((key, value)) = pair.split_once('=')
                && (key.eq_ignore_ascii_case("data") || key.eq_ignore_ascii_case("token"))
                && !value.trim().is_empty()
            {
                let decoded = percent_decode_str(value.trim())
                    .decode_utf8()
                    .map_err(|_| ParseConnectionUriError::Invalid)?;
                return Ok(Zeroizing::new(decoded.into_owned()));
            }
        }
        return Err(ParseConnectionUriError::Invalid);
    }

    let decoded = percent_decode_str(trimmed)
        .decode_utf8()
        .map_err(|_| ParseConnectionUriError::Invalid)?;
    Ok(Zeroizing::new(decoded.into_owned()))
}

fn decode_jms_base64(encoded: &str) -> Result<Zeroizing<Vec<u8>>, ParseConnectionUriError> {
    let compact: Zeroizing<String> = Zeroizing::new(
        encoded
            .chars()
            .filter(|ch| !ch.is_ascii_whitespace())
            .collect(),
    );
    if compact.is_empty() {
        return Err(ParseConnectionUriError::Invalid);
    }

    let engines = [
        &base64::engine::general_purpose::STANDARD,
        &base64::engine::general_purpose::STANDARD_NO_PAD,
        &base64::engine::general_purpose::URL_SAFE,
        &base64::engine::general_purpose::URL_SAFE_NO_PAD,
    ];
    for engine in engines {
        if let Ok(bytes) = engine.decode(compact.as_bytes()) {
            return Ok(Zeroizing::new(bytes));
        }
    }
    Err(ParseConnectionUriError::Invalid)
}

fn parse_jms_json(
    json_text: &str,
    default_username: Option<&str>,
) -> Result<NativeConnectionLaunch, ParseConnectionUriError> {
    let root: Value =
        serde_json::from_str(json_text).map_err(|_| ParseConnectionUriError::Invalid)?;
    let map = root.as_object().ok_or(ParseConnectionUriError::Invalid)?;
    let config_obj = map.get("config").and_then(Value::as_object);
    let config_str = map.get("config").and_then(Value::as_str);
    let token_obj = map.get("token").and_then(Value::as_object);
    let endpoint_obj = map
        .get("endpoint")
        .and_then(Value::as_object)
        .or_else(|| config_obj.and_then(|cfg| cfg.get("endpoint").and_then(Value::as_object)));

    let protocol = pick_str(map, &["protocol", "type"])
        .or_else(|| config_obj.and_then(|cfg| pick_str(cfg, &["protocol", "type"])))
        .map(|s| s.to_ascii_lowercase());

    // JumpServer RDP links often embed a standard `.rdp` text block inside `config`.
    let rdp_fields = config_str
        .filter(|text| text.contains("full address:"))
        .map(parse_rdp_config_text);
    // JumpServer SSH/Telnet links may embed a CLI invocation in `command` or `config`.
    let cli_target = pick_str(map, &["command"])
        .or_else(|| config_obj.and_then(|cfg| pick_str(cfg, &["command"])))
        .or_else(|| {
            config_str
                .filter(|text| !text.contains("full address:"))
                .map(ToOwned::to_owned)
        })
        .and_then(|cmd| parse_cli_target(&cmd));

    let effective_protocol = protocol
        .or_else(|| rdp_fields.as_ref().map(|_| "rdp".to_string()))
        .or_else(|| cli_target.as_ref().map(|t| t.protocol.clone()))
        .unwrap_or_else(|| "ssh".to_string());

    let raw_endpoint = pick_str(map, &["endpoint", "host", "address", "ip"])
        .or_else(|| {
            config_obj.and_then(|cfg| pick_str(cfg, &["endpoint", "host", "address", "ip"]))
        })
        .or_else(|| endpoint_obj.and_then(|ep| pick_str(ep, &["host", "address", "ip"])))
        .or_else(|| rdp_fields.as_ref().and_then(|rdp| rdp.host.clone()))
        .or_else(|| cli_target.as_ref().map(|t| t.host.clone()));

    let (raw_host, endpoint_port) = match raw_endpoint {
        Some(raw) => split_endpoint_host_port(&raw),
        None => return Err(ParseConnectionUriError::MissingHost),
    };
    let host = normalize_uri_host(&raw_host)?;

    let explicit_port = pick_u16(map, &["port"])
        .or_else(|| config_obj.and_then(|cfg| pick_u16(cfg, &["port"])))
        .or_else(|| endpoint_obj.and_then(|ep| pick_u16(ep, &["port"])))
        .or_else(|| rdp_fields.as_ref().and_then(|rdp| rdp.port))
        .or_else(|| cli_target.as_ref().and_then(|t| t.port))
        .or(endpoint_port);

    let raw_username = pick_str(map, &["username", "user"])
        .or_else(|| config_obj.and_then(|cfg| pick_str(cfg, &["username", "user"])))
        .or_else(|| token_obj.and_then(|tok| pick_str(tok, &["id", "username"])))
        .or_else(|| rdp_fields.as_ref().and_then(|rdp| rdp.username.clone()))
        .or_else(|| cli_target.as_ref().and_then(|t| t.username.clone()));

    let raw_domain = pick_str(map, &["domain"])
        .or_else(|| config_obj.and_then(|cfg| pick_str(cfg, &["domain"])))
        .or_else(|| rdp_fields.as_ref().and_then(|rdp| rdp.domain.clone()));

    let password = pick_secret(map, &["password", "value"])
        .or_else(|| config_obj.and_then(|cfg| pick_secret(cfg, &["password", "value"])))
        .or_else(|| token_obj.and_then(|tok| pick_secret(tok, &["value", "secret", "password"])))
        .or_else(|| {
            // Legacy JumpServer payloads may store the ephemeral secret in a top-level string `token`.
            map.get("token")
                .and_then(Value::as_str)
                .filter(|value| !value.is_empty())
                .map(|value| Zeroizing::new(value.to_string()))
        });

    match effective_protocol.as_str() {
        "ssh" | "sftp" => {
            let username = raw_username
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
                password,
            }))
        }
        "telnet" => Ok(NativeConnectionLaunch::Telnet(TemporaryTelnetLaunch {
            host,
            port: explicit_port.unwrap_or(DEFAULT_TELNET_PORT),
            username: raw_username.map(Zeroizing::new),
            password,
        })),
        "rdp" => {
            let (username, domain) = split_optional_domain(raw_username, raw_domain);
            Ok(NativeConnectionLaunch::RemoteDesktop(
                TemporaryRemoteDesktopLaunch {
                    protocol: RemoteDesktopLaunchProtocol::Rdp,
                    host,
                    port: explicit_port.unwrap_or(DEFAULT_RDP_PORT),
                    username,
                    domain,
                    password,
                },
            ))
        }
        "vnc" => Ok(NativeConnectionLaunch::RemoteDesktop(
            TemporaryRemoteDesktopLaunch {
                protocol: RemoteDesktopLaunchProtocol::Vnc,
                host,
                port: explicit_port.unwrap_or(DEFAULT_VNC_PORT),
                username: raw_username,
                domain: None,
                password,
            },
        )),
        _ => Err(ParseConnectionUriError::UnsupportedScheme),
    }
}

struct RdpConfigFields {
    host: Option<String>,
    port: Option<u16>,
    username: Option<String>,
    domain: Option<String>,
}

fn parse_rdp_config_text(text: &str) -> RdpConfigFields {
    let mut fields = RdpConfigFields {
        host: None,
        port: None,
        username: None,
        domain: None,
    };
    for line in text.lines() {
        let trimmed = line.trim();
        let mut parts = trimmed.splitn(3, ':');
        let Some(key) = parts.next() else { continue };
        let Some(_kind) = parts.next() else { continue };
        let Some(value) = parts.next() else { continue };
        let value = value.trim();
        if value.is_empty() {
            continue;
        }
        match key.trim().to_ascii_lowercase().as_str() {
            "full address" => {
                let (host, port) = split_endpoint_host_port(value);
                fields.host = Some(host);
                if port.is_some() {
                    fields.port = port;
                }
            }
            "server port" => {
                if let Some(hex) = value
                    .strip_prefix("0x")
                    .or_else(|| value.strip_prefix("0X"))
                {
                    fields.port = u16::from_str_radix(hex, 16).ok().filter(|p| *p > 0);
                } else {
                    fields.port = value.parse::<u16>().ok().filter(|p| *p > 0);
                }
            }
            "username" => fields.username = Some(value.to_string()),
            "domain" => fields.domain = Some(value.to_string()),
            _ => {}
        }
    }
    fields
}

struct CliTarget {
    protocol: String,
    host: String,
    port: Option<u16>,
    username: Option<String>,
}

fn parse_cli_target(command: &str) -> Option<CliTarget> {
    let tokens: Vec<&str> = command.split_whitespace().collect();
    let first = tokens.first()?.to_ascii_lowercase();
    let protocol = match first.as_str() {
        "ssh" | "sftp" => "ssh",
        "telnet" => "telnet",
        _ => return None,
    };
    let mut port = None;
    let mut username = None;
    let mut positional = Vec::new();
    let mut idx = 1usize;
    while idx < tokens.len() {
        let token = tokens[idx];
        match token {
            "-p" | "-P" => {
                if let Some(val) = tokens.get(idx + 1) {
                    port = val.parse::<u16>().ok().filter(|p| *p > 0);
                }
                idx += 2;
            }
            "-l" => {
                if let Some(val) = tokens.get(idx + 1) {
                    username = Some((*val).to_string());
                }
                idx += 2;
            }
            _ if token.starts_with('-') => {
                idx += 1;
            }
            _ => {
                positional.push(token);
                idx += 1;
            }
        }
    }
    let target = positional.first()?;
    if protocol == "telnet" {
        if port.is_none()
            && let Some(raw_port) = positional.get(1)
        {
            port = raw_port.parse::<u16>().ok().filter(|p| *p > 0);
        }
        return Some(CliTarget {
            protocol: "telnet".to_string(),
            host: (*target).to_string(),
            port,
            username,
        });
    }
    let (host, embedded_user) = match target.rsplit_once('@') {
        Some((user, host)) if !user.is_empty() && !host.is_empty() => {
            (host.to_string(), Some(user.to_string()))
        }
        _ => ((*target).to_string(), None),
    };
    Some(CliTarget {
        protocol: "ssh".to_string(),
        host,
        port,
        username: username.or(embedded_user),
    })
}

fn split_endpoint_host_port(raw: &str) -> (String, Option<u16>) {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix('[')
        && let Some((host, suffix)) = rest.split_once(']')
    {
        let port = suffix
            .strip_prefix(':')
            .and_then(|p| p.parse::<u16>().ok())
            .filter(|p| *p > 0);
        return (host.to_string(), port);
    }
    if trimmed.matches(':').count() == 1
        && let Some((host, port_str)) = trimmed.rsplit_once(':')
        && let Ok(port) = port_str.parse::<u16>()
        && port > 0
    {
        return (host.trim().to_string(), Some(port));
    }
    (trimmed.to_string(), None)
}

fn split_optional_domain(
    username: Option<String>,
    domain: Option<String>,
) -> (Option<String>, Option<String>) {
    match (username, domain) {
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
    }
}

fn pick_str(map: &Map<String, Value>, keys: &[&str]) -> Option<String> {
    keys.iter().find_map(|key| {
        map.get(*key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(ToOwned::to_owned)
    })
}

fn pick_secret(map: &Map<String, Value>, keys: &[&str]) -> Option<Zeroizing<String>> {
    keys.iter().find_map(|key| {
        map.get(*key)
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
            .map(|value| Zeroizing::new(value.to_string()))
    })
}

fn pick_u16(map: &Map<String, Value>, keys: &[&str]) -> Option<u16> {
    keys.iter().find_map(|key| match map.get(*key)? {
        Value::Number(num) => num
            .as_u64()
            .and_then(|v| u16::try_from(v).ok())
            .filter(|p| *p > 0),
        Value::String(raw) => raw.trim().parse::<u16>().ok().filter(|p| *p > 0),
        _ => None,
    })
}
