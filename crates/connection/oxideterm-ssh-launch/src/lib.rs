// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Connection launch requests shared by the native CLI and GPUI app.
//!
//! This crate intentionally stays small: it owns only the safe, explicit
//! native launch boundary, not a transport or session runtime.

use std::fmt;

use percent_encoding::percent_decode_str;
use serde::{Deserialize, Serialize};
use url::Host;
use zeroize::Zeroizing;

pub mod config;
mod jms;
mod local;
mod xshell;
pub use local::{LocalTerminalLaunch, MAX_LOCAL_LAUNCH_BYTES};
#[cfg(not(target_family = "wasm"))]
pub use xshell::file_url_to_xshell_path;
pub use xshell::{is_xshell_launch_path, parse_xshell_session_content, parse_xshell_session_file};

/// Default port used by temporary SSH launch targets.
pub const DEFAULT_SSH_PORT: u16 = 22;
pub const DEFAULT_TELNET_PORT: u16 = 23;
pub const DEFAULT_MOSH_SSH_PORT: u16 = 22;
pub const DEFAULT_ET_SSH_PORT: u16 = DEFAULT_SSH_PORT;
pub const DEFAULT_ET_PORT: u16 = 2022;
pub const DEFAULT_RDP_PORT: u16 = 3389;
pub const DEFAULT_VNC_PORT: u16 = 5900;
pub const DEFAULT_SPICE_PORT: u16 = 5900;

/// URI schemes accepted by native startup and operating-system deep links.
pub const SUPPORTED_CONNECTION_URI_SCHEMES: [&str; 8] =
    ["ssh", "telnet", "mosh", "et", "rdp", "vnc", "spice", "jms"];

/// A native application launch request carried by an owner-only handoff.
#[derive(Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum NativeConnectionLaunch {
    Local(LocalTerminalLaunch),
    SavedConnection(SavedConnectionLaunch),
    Ssh(TemporarySshLaunch),
    Telnet(TemporaryTelnetLaunch),
    Mosh(TemporaryMoshLaunch),
    Et(TemporaryEtLaunch),
    RemoteDesktop(TemporaryRemoteDesktopLaunch),
}

/// Owner-only CLI handoff metadata; external URI launches never supply an audit parent.
#[derive(Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NativeConnectionHandoff {
    pub launch: NativeConnectionLaunch,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audit_parent_id: Option<String>,
}

impl From<NativeConnectionLaunch> for NativeConnectionHandoff {
    fn from(launch: NativeConnectionLaunch) -> Self {
        Self {
            launch,
            audit_parent_id: None,
        }
    }
}

/// Selects a saved SSH profile without copying its connection properties or secrets.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct SavedConnectionLaunch {
    pub saved_connection_id: String,
}

#[derive(Eq, PartialEq, Serialize, Deserialize)]
pub struct TemporarySshLaunch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub username: String,
    pub host: String,
    pub port: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password: Option<Zeroizing<String>>,
}

/// Check the original input so trimming cannot hide a control character
/// or turn an oversized label into a valid one.
pub fn normalize_ssh_display_name(raw: &str) -> Option<String> {
    const MAX_NAME_BYTES: usize = 512;
    if raw.len() > MAX_NAME_BYTES || raw.chars().any(char::is_control) {
        return None;
    }
    let name = raw.trim();
    (!name.is_empty()).then(|| name.to_owned())
}

impl TemporarySshLaunch {
    pub fn title(&self) -> String {
        self.name
            .as_deref()
            .and_then(normalize_ssh_display_name)
            .unwrap_or_else(|| format!("{}@{}", self.username, self.host))
    }
}

#[test]
fn ssh_display_name_survives_handoff_without_changing_destination() {
    let legacy = r#"{"username":"alice","host":"gateway.invalid","port":2222}"#;
    let mut launch: TemporarySshLaunch = serde_json::from_str(legacy).unwrap();
    assert_eq!(launch.title(), "alice@gateway.invalid");
    for invalid in ["", "  ", "a\nb", "\nprod", "prod\r", "\tprod"] {
        launch.name = Some(invalid.into());
        assert_eq!(launch.title(), "alice@gateway.invalid");
    }
    let limit = format!("{}ab", "界".repeat(170));
    launch.name = Some(limit.clone());
    assert_eq!(launch.title(), limit);
    launch.name = Some(format!("{limit} "));
    assert_eq!(launch.title(), "alice@gateway.invalid");
    launch.name = Some("界".repeat(171));
    assert_eq!(launch.title(), "alice@gateway.invalid");
    launch.name = Some("  root@192.0.2.1  ".into());
    let wire = serde_json::to_vec(&launch).unwrap();
    let received: TemporarySshLaunch = serde_json::from_slice(&wire).unwrap();
    assert_eq!(received.title(), "root@192.0.2.1");
    assert_eq!(received.host, "gateway.invalid");
    assert_eq!(received.username, "alice");
    assert_eq!(received.port, 2222);
}

impl fmt::Debug for TemporarySshLaunch {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("TemporarySshLaunch")
            .field("username", &self.username)
            .field("host", &self.host)
            .field("port", &self.port)
            .field(
                "password",
                &self.password.as_ref().map(|_| "[redacted secret]"),
            )
            .finish()
    }
}

#[derive(Eq, PartialEq, Serialize, Deserialize)]
pub struct TemporaryTelnetLaunch {
    pub host: String,
    pub port: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username: Option<Zeroizing<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password: Option<Zeroizing<String>>,
}

impl TemporaryTelnetLaunch {
    pub fn title(&self) -> String {
        format!("Telnet {}:{}", self.host, self.port)
    }
}

impl fmt::Debug for TemporaryTelnetLaunch {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("TemporaryTelnetLaunch")
            .field("host", &self.host)
            .field("port", &self.port)
            .field(
                "username",
                &self.username.as_ref().map(|_| "[redacted userinfo]"),
            )
            .field(
                "password",
                &self.password.as_ref().map(|_| "[redacted secret]"),
            )
            .finish()
    }
}

#[derive(Eq, PartialEq, Serialize, Deserialize)]
pub struct TemporaryMoshLaunch {
    pub username: String,
    pub host: String,
    pub ssh_port: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password: Option<Zeroizing<String>>,
}

impl TemporaryMoshLaunch {
    pub fn title(&self) -> String {
        format!("{}@{}", self.username, self.host)
    }
}

impl fmt::Debug for TemporaryMoshLaunch {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("TemporaryMoshLaunch")
            .field("username", &self.username)
            .field("host", &self.host)
            .field("ssh_port", &self.ssh_port)
            .field(
                "password",
                &self.password.as_ref().map(|_| "[redacted secret]"),
            )
            .finish()
    }
}

#[derive(Eq, PartialEq, Serialize, Deserialize)]
pub struct TemporaryEtLaunch {
    pub username: String,
    pub host: String,
    pub ssh_port: u16,
    pub et_port: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub jumphost: Option<TemporaryEtJumphost>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password: Option<Zeroizing<String>>,
}

impl TemporaryEtLaunch {
    pub fn title(&self) -> String {
        format!("{}@{}", self.username, self.host)
    }
}

impl fmt::Debug for TemporaryEtLaunch {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("TemporaryEtLaunch")
            .field("username", &self.username)
            .field("host", &self.host)
            .field("ssh_port", &self.ssh_port)
            .field("et_port", &self.et_port)
            .field("jumphost", &self.jumphost)
            .field(
                "password",
                &self.password.as_ref().map(|_| "[redacted secret]"),
            )
            .finish()
    }
}

#[derive(Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct TemporaryEtJumphost {
    pub username: String,
    pub host: String,
    pub ssh_port: u16,
    pub et_port: u16,
}

/// Selects the existing native remote-desktop runtime without coupling this
/// process-boundary crate to its GPUI or protocol implementation.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RemoteDesktopLaunchProtocol {
    Rdp,
    Vnc,
    Spice,
}

impl RemoteDesktopLaunchProtocol {
    pub const fn scheme(self) -> &'static str {
        match self {
            Self::Rdp => "rdp",
            Self::Vnc => "vnc",
            Self::Spice => "spice",
        }
    }

    pub const fn default_port(self) -> u16 {
        match self {
            Self::Rdp => DEFAULT_RDP_PORT,
            Self::Vnc => DEFAULT_VNC_PORT,
            Self::Spice => DEFAULT_SPICE_PORT,
        }
    }
}

#[derive(Eq, PartialEq, Serialize, Deserialize)]
pub struct TemporaryRemoteDesktopLaunch {
    pub protocol: RemoteDesktopLaunchProtocol,
    pub host: String,
    pub port: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub domain: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password: Option<Zeroizing<String>>,
}

impl fmt::Debug for TemporaryRemoteDesktopLaunch {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("TemporaryRemoteDesktopLaunch")
            .field("protocol", &self.protocol)
            .field("host", &self.host)
            .field("port", &self.port)
            .field(
                "username",
                &self.username.as_ref().map(|_| "[redacted userinfo]"),
            )
            .field(
                "domain",
                &self.domain.as_ref().map(|_| "[redacted userinfo]"),
            )
            .field(
                "password",
                &self.password.as_ref().map(|_| "[redacted secret]"),
            )
            .finish()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ParseConnectionUriError {
    Empty,
    Invalid,
    UnsupportedScheme,
    MissingHost,
    MissingUsername,
    UnsupportedComponents,
    InvalidUserInfo,
}

impl fmt::Display for ParseConnectionUriError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => formatter.write_str("connection URI is empty"),
            Self::Invalid => formatter.write_str("connection URI is invalid"),
            Self::UnsupportedScheme => formatter.write_str("connection URI scheme is unsupported"),
            Self::MissingHost => formatter.write_str("connection URI is missing a host"),
            Self::MissingUsername => formatter.write_str("connection URI is missing a username"),
            Self::UnsupportedComponents => formatter
                .write_str("connection URI contains unsupported path, query, or fragment data"),
            Self::InvalidUserInfo => {
                formatter.write_str("connection URI user information is invalid")
            }
        }
    }
}

impl std::error::Error for ParseConnectionUriError {}

pub fn parse_connection_uri(
    raw_uri: &str,
    default_username: Option<&str>,
) -> Result<NativeConnectionLaunch, ParseConnectionUriError> {
    let raw_uri = raw_uri.trim();
    if raw_uri.is_empty() {
        return Err(ParseConnectionUriError::Empty);
    }
    if raw_uri
        .chars()
        .any(|character| character.is_whitespace() || character.is_control())
    {
        return Err(ParseConnectionUriError::Invalid);
    }
    let (scheme, remainder) = raw_uri
        .split_once("://")
        .ok_or(ParseConnectionUriError::Invalid)?;
    if scheme.eq_ignore_ascii_case("et") {
        return parse_et_launch(remainder, default_username).map(NativeConnectionLaunch::Et);
    }
    if scheme.eq_ignore_ascii_case("jms") {
        return jms::parse_jms_uri(remainder, default_username);
    }
    let ParsedUriAuthority {
        username,
        password,
        host,
        port: explicit_port,
    } = parse_uri_authority(remainder.strip_suffix('/').unwrap_or(remainder))?;

    match scheme.to_ascii_lowercase().as_str() {
        "ssh" => {
            let username = connection_username(username, default_username)?;
            Ok(NativeConnectionLaunch::Ssh(TemporarySshLaunch {
                name: None,
                username,
                host,
                port: explicit_port.unwrap_or(DEFAULT_SSH_PORT),
                password,
            }))
        }
        "telnet" => {
            if password.is_some() && username.is_empty() {
                return Err(ParseConnectionUriError::MissingUsername);
            }
            Ok(NativeConnectionLaunch::Telnet(TemporaryTelnetLaunch {
                host,
                port: explicit_port.unwrap_or(DEFAULT_TELNET_PORT),
                username: (!username.is_empty()).then(|| Zeroizing::new(username)),
                password,
            }))
        }
        "mosh" => {
            let username = connection_username(username, default_username)?;
            Ok(NativeConnectionLaunch::Mosh(TemporaryMoshLaunch {
                username,
                host,
                ssh_port: explicit_port.unwrap_or(DEFAULT_MOSH_SSH_PORT),
                password,
            }))
        }
        "rdp" => parse_remote_desktop_launch(
            RemoteDesktopLaunchProtocol::Rdp,
            username,
            password,
            host,
            explicit_port,
        ),
        "vnc" => parse_remote_desktop_launch(
            RemoteDesktopLaunchProtocol::Vnc,
            username,
            password,
            host,
            explicit_port,
        ),
        "spice" => parse_remote_desktop_launch(
            RemoteDesktopLaunchProtocol::Spice,
            username,
            password,
            host,
            explicit_port,
        ),
        _ => Err(ParseConnectionUriError::UnsupportedScheme),
    }
}

struct ParsedUriAuthority {
    username: String,
    password: Option<Zeroizing<String>>,
    host: String,
    port: Option<u16>,
}

fn parse_uri_authority(authority: &str) -> Result<ParsedUriAuthority, ParseConnectionUriError> {
    if authority.is_empty()
        || authority
            .chars()
            .any(|character| matches!(character, '/' | '?' | '#'))
    {
        return Err(ParseConnectionUriError::UnsupportedComponents);
    }
    let (raw_user_info, host_authority) = match authority.rsplit_once('@') {
        Some((user_info, host_authority)) if !user_info.contains('@') => {
            (Some(user_info), host_authority)
        }
        Some(_) => return Err(ParseConnectionUriError::InvalidUserInfo),
        None => (None, authority),
    };
    let (raw_username, raw_password) = raw_user_info
        .map(|user_info| {
            user_info
                .split_once(':')
                .map_or((user_info, None), |(username, password)| {
                    (username, Some(password))
                })
        })
        .unwrap_or(("", None));
    let username = decode_user_info(raw_username)?;
    let password = raw_password.map(decode_secret_user_info).transpose()?;
    let (host, port) = parse_uri_host_authority(host_authority)?;
    Ok(ParsedUriAuthority {
        username,
        password,
        host,
        port,
    })
}

fn parse_et_launch(
    remainder: &str,
    default_username: Option<&str>,
) -> Result<TemporaryEtLaunch, ParseConnectionUriError> {
    if remainder.contains('#') {
        return Err(ParseConnectionUriError::UnsupportedComponents);
    }
    let (authority, query) = remainder
        .split_once('?')
        .map_or((remainder, None), |(authority, query)| {
            (authority, Some(query))
        });
    let target = parse_uri_authority(authority.strip_suffix('/').unwrap_or(authority))?;
    let username = et_uri_username(target.username, target.password, default_username)?;
    let mut ssh_port = target.port;
    let mut et_port = None;
    let mut jumphost = None;
    let mut jport = None;
    if let Some(query) = query {
        for item in query.split('&') {
            let (key, value) = item
                .split_once('=')
                .ok_or(ParseConnectionUriError::Invalid)?;
            match key {
                "ssh_port" if ssh_port.is_none() => ssh_port = Some(parse_et_query_port(value)?),
                "et_port" if et_port.is_none() => et_port = Some(parse_et_query_port(value)?),
                "jumphost" if jumphost.is_none() => {
                    jumphost = Some(parse_uri_authority(value)?);
                }
                "jport" if jport.is_none() => jport = Some(parse_et_query_port(value)?),
                _ => return Err(ParseConnectionUriError::UnsupportedComponents),
            }
        }
    }
    let jumphost = match (jumphost, jport) {
        (None, None) => None,
        (None, Some(_)) => return Err(ParseConnectionUriError::Invalid),
        (Some(jump), jport) => {
            if jump.port.is_some() && jport.is_some() {
                return Err(ParseConnectionUriError::Invalid);
            }
            Some(TemporaryEtJumphost {
                username: et_uri_username(jump.username, jump.password, Some(&username))?,
                host: jump.host,
                ssh_port: DEFAULT_ET_SSH_PORT,
                et_port: jump.port.or(jport).unwrap_or(DEFAULT_ET_PORT),
            })
        }
    };
    Ok(TemporaryEtLaunch {
        username,
        host: target.host,
        ssh_port: ssh_port.unwrap_or(DEFAULT_ET_SSH_PORT),
        et_port: et_port.unwrap_or(DEFAULT_ET_PORT),
        jumphost,
        password: None,
    })
}

fn et_uri_username(
    username: String,
    password: Option<Zeroizing<String>>,
    default_username: Option<&str>,
) -> Result<String, ParseConnectionUriError> {
    // Credentials can travel in the owner-only handoff, but not in an ET deep link.
    if password.is_some() || username.contains(':') {
        return Err(ParseConnectionUriError::InvalidUserInfo);
    }
    connection_username(username, default_username)
}

fn parse_et_query_port(port: &str) -> Result<u16, ParseConnectionUriError> {
    if !port.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(ParseConnectionUriError::Invalid);
    }
    parse_uri_port(port)
}

fn parse_remote_desktop_launch(
    protocol: RemoteDesktopLaunchProtocol,
    username: String,
    password: Option<Zeroizing<String>>,
    host: String,
    explicit_port: Option<u16>,
) -> Result<NativeConnectionLaunch, ParseConnectionUriError> {
    if protocol == RemoteDesktopLaunchProtocol::Rdp && password.is_some() && username.is_empty() {
        return Err(ParseConnectionUriError::MissingUsername);
    }
    let (username, domain) = split_remote_desktop_identity(protocol, username);
    Ok(NativeConnectionLaunch::RemoteDesktop(
        TemporaryRemoteDesktopLaunch {
            protocol,
            host,
            port: explicit_port.unwrap_or_else(|| protocol.default_port()),
            username,
            domain,
            password,
        },
    ))
}

fn split_remote_desktop_identity(
    protocol: RemoteDesktopLaunchProtocol,
    username: String,
) -> (Option<String>, Option<String>) {
    if username.is_empty() {
        return (None, None);
    }
    if protocol == RemoteDesktopLaunchProtocol::Rdp
        && let Some((domain, username)) = username.split_once('\\')
        && !domain.is_empty()
        && !username.is_empty()
    {
        return (Some(username.to_string()), Some(domain.to_string()));
    }
    (Some(username), None)
}

fn parse_uri_host_authority(
    authority: &str,
) -> Result<(String, Option<u16>), ParseConnectionUriError> {
    if authority.is_empty() {
        return Err(ParseConnectionUriError::MissingHost);
    }
    if let Some(bracketed) = authority.strip_prefix('[') {
        let bracket_end = bracketed
            .find(']')
            .ok_or(ParseConnectionUriError::Invalid)?;
        let host = &bracketed[..bracket_end];
        let suffix = &bracketed[bracket_end + 1..];
        let address = host
            .parse::<std::net::Ipv6Addr>()
            .map_err(|_| ParseConnectionUriError::Invalid)?;
        let port = parse_uri_port_suffix(suffix)?;
        return Ok((address.to_string(), port));
    }
    if authority.contains('[') || authority.contains(']') || authority.matches(':').count() > 1 {
        return Err(ParseConnectionUriError::Invalid);
    }
    let (host, port) = match authority.rsplit_once(':') {
        Some((host, port)) => (host, Some(parse_uri_port(port)?)),
        None => (authority, None),
    };
    let host = normalize_uri_host(host)?;
    Ok((host, port))
}

pub(crate) fn normalize_uri_host(raw: &str) -> Result<String, ParseConnectionUriError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(ParseConnectionUriError::MissingHost);
    }
    if let Some(ipv6) = trimmed.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        return match Host::parse(&format!("[{ipv6}]"))
            .map_err(|_| ParseConnectionUriError::Invalid)?
        {
            Host::Ipv6(address) => Ok(address.to_string()),
            _ => Err(ParseConnectionUriError::Invalid),
        };
    }
    if trimmed.contains(':') {
        return match Host::parse(&format!("[{trimmed}]"))
            .map_err(|_| ParseConnectionUriError::Invalid)?
        {
            Host::Ipv6(address) => Ok(address.to_string()),
            _ => Err(ParseConnectionUriError::Invalid),
        };
    }
    match Host::parse(trimmed).map_err(|_| ParseConnectionUriError::Invalid)? {
        Host::Domain(host) if !host.is_empty() => Ok(host),
        Host::Ipv4(host) => Ok(host.to_string()),
        Host::Ipv6(host) => Ok(host.to_string()),
        Host::Domain(_) => Err(ParseConnectionUriError::MissingHost),
    }
}

fn parse_uri_port_suffix(suffix: &str) -> Result<Option<u16>, ParseConnectionUriError> {
    if suffix.is_empty() {
        return Ok(None);
    }
    let port = suffix
        .strip_prefix(':')
        .ok_or(ParseConnectionUriError::Invalid)?;
    parse_uri_port(port).map(Some)
}

fn parse_uri_port(port: &str) -> Result<u16, ParseConnectionUriError> {
    let port = port
        .parse::<u16>()
        .ok()
        .filter(|port| *port > 0)
        .ok_or(ParseConnectionUriError::Invalid)?;
    Ok(port)
}

fn decode_user_info(value: &str) -> Result<String, ParseConnectionUriError> {
    if !has_valid_percent_encoding(value) {
        return Err(ParseConnectionUriError::InvalidUserInfo);
    }
    let decoded = percent_decode_str(value)
        .decode_utf8()
        .map_err(|_| ParseConnectionUriError::InvalidUserInfo)?;
    if decoded.chars().any(char::is_control) {
        return Err(ParseConnectionUriError::InvalidUserInfo);
    }
    Ok(decoded.into_owned())
}

fn decode_secret_user_info(value: &str) -> Result<Zeroizing<String>, ParseConnectionUriError> {
    if !has_valid_percent_encoding(value) {
        return Err(ParseConnectionUriError::InvalidUserInfo);
    }
    let decoded_bytes = Zeroizing::new(percent_decode_str(value).collect::<Vec<_>>());
    let decoded = std::str::from_utf8(&decoded_bytes)
        .map_err(|_| ParseConnectionUriError::InvalidUserInfo)?;
    let decoded = Zeroizing::new(decoded.to_string());
    if decoded.chars().any(char::is_control) {
        return Err(ParseConnectionUriError::InvalidUserInfo);
    }
    Ok(decoded)
}

fn has_valid_percent_encoding(value: &str) -> bool {
    let bytes = value.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] != b'%' {
            index += 1;
            continue;
        }
        if index + 2 >= bytes.len()
            || !bytes[index + 1].is_ascii_hexdigit()
            || !bytes[index + 2].is_ascii_hexdigit()
        {
            return false;
        }
        index += 3;
    }
    true
}

fn connection_username(
    parsed_username: String,
    default_username: Option<&str>,
) -> Result<String, ParseConnectionUriError> {
    let username = if parsed_username.is_empty() {
        default_username.unwrap_or_default().trim().to_string()
    } else {
        parsed_username
    };
    if username.is_empty() {
        return Err(ParseConnectionUriError::MissingUsername);
    }
    Ok(username)
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ParseSshTargetError {
    Empty,
    MissingHost,
    MissingUsername,
    UnsupportedUri,
}

impl fmt::Display for ParseSshTargetError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => formatter.write_str("SSH target is empty"),
            Self::MissingHost => formatter.write_str("SSH target is missing a host"),
            Self::MissingUsername => formatter.write_str("SSH target is missing a username"),
            Self::UnsupportedUri => formatter.write_str("SSH target must be user@host, not a URI"),
        }
    }
}

impl std::error::Error for ParseSshTargetError {}

pub fn parse_user_host_target(
    target: &str,
    default_username: Option<&str>,
) -> Result<(String, String), ParseSshTargetError> {
    let target = target.trim();
    if target.is_empty() {
        return Err(ParseSshTargetError::Empty);
    }
    if target.contains("://") {
        return Err(ParseSshTargetError::UnsupportedUri);
    }

    let (username, host) = if let Some((username, host)) = target.rsplit_once('@') {
        if username.trim().is_empty() {
            return Err(ParseSshTargetError::MissingUsername);
        }
        (username.trim(), host.trim())
    } else {
        (default_username.unwrap_or("").trim(), target)
    };

    if username.is_empty() {
        return Err(ParseSshTargetError::MissingUsername);
    }
    if host.is_empty() {
        return Err(ParseSshTargetError::MissingHost);
    }

    Ok((username.to_string(), host.to_string()))
}

/// Parses a strict `user@host[:port]` target for quick-connect surfaces.
pub fn parse_explicit_user_host_port_target(target: &str) -> Option<(String, String, u16)> {
    if target.is_empty()
        || target.contains("://")
        || target
            .chars()
            .any(|ch| ch.is_whitespace() || ch.is_control())
    {
        return None;
    }
    let (username, authority) = target.split_once('@')?;
    if username.is_empty() || authority.is_empty() || authority.contains('@') {
        return None;
    }

    let (host, port) = parse_host_port_authority(authority)?;
    Some((username.to_string(), host, port))
}

/// Parses a pasted SSH URI or an explicit user@host target without mixing credentials into its display name.
pub fn parse_quick_ssh_launch(target: &str) -> Option<TemporarySshLaunch> {
    let launch = if target.starts_with("ssh://") {
        parse_connection_uri(target, None).ok()?
    } else if target
        .split_once('@')
        .is_some_and(|(user_info, _)| user_info.contains(':'))
    {
        // Accept pasted user:password@host without putting the password in the username.
        let uri = Zeroizing::new(format!("ssh://{target}"));
        parse_connection_uri(&uri, None).ok()?
    } else {
        let (username, host, port) = parse_explicit_user_host_port_target(target)?;
        return Some(TemporarySshLaunch {
            name: None,
            username,
            host,
            port,
            password: None,
        });
    };
    match launch {
        NativeConnectionLaunch::Ssh(ssh) => Some(ssh),
        _ => None,
    }
}

/// Formats a parsed target while preserving an unambiguous IPv6 authority.
pub fn format_user_host_port_target(username: &str, host: &str, port: u16) -> String {
    let host = if host.contains(':') && !host.starts_with('[') {
        // Brackets keep IPv6 hosts distinct from the explicit SSH port.
        format!("[{host}]")
    } else {
        host.to_string()
    };
    format!("{username}@{host}:{port}")
}

fn parse_host_port_authority(authority: &str) -> Option<(String, u16)> {
    if authority.chars().any(|ch| matches!(ch, '/' | '?' | '#')) {
        return None;
    }

    let (host, port) = if let Some(rest) = authority.strip_prefix('[') {
        let end = rest.find(']')?;
        let host = &rest[..end];
        let suffix = &rest[end + 1..];
        let port = if suffix.is_empty() {
            DEFAULT_SSH_PORT
        } else {
            suffix.strip_prefix(':')?.parse::<u16>().ok()?
        };
        (host, port)
    } else if authority.matches(':').count() > 1 {
        // Unbracketed IPv6 is accepted only with the default port.
        (authority, DEFAULT_SSH_PORT)
    } else if let Some((host, port)) = authority.rsplit_once(':') {
        (host, port.parse::<u16>().ok()?)
    } else {
        (authority, DEFAULT_SSH_PORT)
    };
    if host.is_empty() || port == 0 {
        return None;
    }
    Some((host.to_string(), port))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_host_targets_resolve_usernames_and_reject_uris() {
        for (target, default_username, expected) in [
            (
                "alice@example.com",
                None,
                Ok(("alice".into(), "example.com".into())),
            ),
            (
                "example.com",
                Some("alice"),
                Ok(("alice".into(), "example.com".into())),
            ),
            (
                "ssh://alice@example.com",
                None,
                Err(ParseSshTargetError::UnsupportedUri),
            ),
        ] {
            assert_eq!(
                parse_user_host_target(target, default_username),
                expected,
                "{target}"
            );
        }
    }

    #[test]
    fn explicit_targets_preserve_authority_and_reject_unsafe_forms() {
        for (target, expected) in [
            ("root@example.com", Some(("root", "example.com", 22))),
            ("root@example.com:2200", Some(("root", "example.com", 2200))),
            ("root@[::1]:2200", Some(("root", "::1", 2200))),
            ("example.com", None),
            ("root@", None),
            ("@example.com", None),
            ("root@example.com:0", None),
            ("root@example.com:invalid", None),
            ("root@example .com", None),
            ("root@example.com/path", None),
            ("ssh://root@example.com", None),
        ] {
            assert_eq!(
                parse_explicit_user_host_port_target(target),
                expected.map(|(user, host, port)| (user.into(), host.into(), port)),
                "{target}"
            );
        }
        assert_eq!(
            format_user_host_port_target("root", "::1", 2200),
            "root@[::1]:2200"
        );
        for target in [
            "ssh://root:pass%40word@[::1]:2200",
            "root:pass%40word@[::1]:2200",
        ] {
            let launch = parse_quick_ssh_launch(target).unwrap();
            assert_eq!(
                format_user_host_port_target(&launch.username, &launch.host, launch.port),
                "root@[::1]:2200"
            );
            assert_eq!(
                launch.password.as_ref().map(|s| s.as_str()),
                Some("pass@word")
            );
        }
    }

    #[test]
    fn connection_uri_parses_protocol_defaults_credentials_and_ipv6() {
        let ssh = parse_connection_uri("ssh://alice:p%40ss@[2001:db8::10]:2200", None).unwrap();
        assert!(matches!(
            ssh,
            NativeConnectionLaunch::Ssh(TemporarySshLaunch {
                name: None,
                username,
                host,
                port: 2200,
                password: Some(password),
            }) if username == "alice" && host == "2001:db8::10" && password.as_str() == "p@ss"
        ));

        let telnet = parse_connection_uri("telnet://router.example.com", None).unwrap();
        assert!(matches!(
            telnet,
            NativeConnectionLaunch::Telnet(TemporaryTelnetLaunch {
                port: DEFAULT_TELNET_PORT,
                username: None,
                password: None,
                ..
            })
        ));

        let mosh = parse_connection_uri("mosh://server.example.com", Some("local-user")).unwrap();
        assert!(matches!(
            mosh,
            NativeConnectionLaunch::Mosh(TemporaryMoshLaunch {
                username,
                ssh_port: DEFAULT_MOSH_SSH_PORT,
                ..
            }) if username == "local-user"
        ));

        let rdp =
            parse_connection_uri("rdp://CORP%5Calice:p%40ss@desktop.example.com", None).unwrap();
        assert!(matches!(
            rdp,
            NativeConnectionLaunch::RemoteDesktop(TemporaryRemoteDesktopLaunch {
                protocol: RemoteDesktopLaunchProtocol::Rdp,
                host,
                port: DEFAULT_RDP_PORT,
                username: Some(username),
                domain: Some(domain),
                password: Some(password),
            }) if host == "desktop.example.com"
                && username == "alice"
                && domain == "CORP"
                && password.as_str() == "p@ss"
        ));

        let spice = parse_connection_uri("spice://vm.test", None).unwrap();
        assert!(
            matches!(spice, NativeConnectionLaunch::RemoteDesktop(TemporaryRemoteDesktopLaunch {
            protocol: RemoteDesktopLaunchProtocol::Spice, host, port: 5900, ..
        }) if host == "vm.test")
        );
        let vnc = parse_connection_uri("vnc://:screen-secret@[::1]:5901", None).unwrap();
        assert!(matches!(
            vnc,
            NativeConnectionLaunch::RemoteDesktop(TemporaryRemoteDesktopLaunch {
                protocol: RemoteDesktopLaunchProtocol::Vnc,
                host,
                port: 5901,
                username: None,
                domain: None,
                password: Some(password),
            }) if host == "::1" && password.as_str() == "screen-secret"
        ));
    }

    #[test]
    fn connection_uri_rejects_unhandled_or_ambiguous_components() {
        for uri in [
            "https://example.com",
            "ssh://",
            "ssh://example.com/path",
            "ssh://example.com?command=id",
            "ssh://example.com:0",
            "ssh://user:bad%ZZpassword@example.com",
            "telnet://:password@example.com",
            "rdp://:password@example.com",
        ] {
            assert!(parse_connection_uri(uri, None).is_err(), "accepted {uri}");
        }
    }

    #[test]
    fn native_launch_wire_preserves_identity_and_redacts_credential_debug() {
        let temporary: NativeConnectionLaunch = serde_json::from_value(serde_json::json!({
            "kind": "ssh",
            "username": "alice",
            "host": "example.com",
            "port": 22,
            "password": "wire-secret"
        }))
        .unwrap();
        assert!(!format!("{temporary:?}").contains("wire-secret"));
        assert!(matches!(
            temporary,
            NativeConnectionLaunch::Ssh(TemporarySshLaunch {
                name: None,
                username,
                host,
                port: 22,
                password: Some(password),
            }) if username == "alice" && host == "example.com" && password.as_str() == "wire-secret"
        ));

        let remote_desktop: NativeConnectionLaunch = serde_json::from_value(serde_json::json!({
            "kind": "remote_desktop",
            "protocol": "rdp",
            "host": "desktop.example.com",
            "port": 3389,
            "username": "alice",
            "domain": "CORP",
            "password": "remote-secret"
        }))
        .unwrap();
        assert!(!format!("{remote_desktop:?}").contains("remote-secret"));
        assert!(matches!(
            remote_desktop,
            NativeConnectionLaunch::RemoteDesktop(TemporaryRemoteDesktopLaunch {
                protocol: RemoteDesktopLaunchProtocol::Rdp,
                host,
                port: 3389,
                username: Some(username),
                domain: Some(domain),
                password: Some(password),
            }) if host == "desktop.example.com"
                && username == "alice"
                && domain == "CORP"
                && password.as_str() == "remote-secret"
        ));

        let saved: NativeConnectionLaunch = serde_json::from_value(serde_json::json!({
            "kind": "saved_connection",
            "saved_connection_id": "connection-1"
        }))
        .unwrap();
        assert_eq!(
            saved,
            NativeConnectionLaunch::SavedConnection(SavedConnectionLaunch {
                saved_connection_id: "connection-1".to_string(),
            })
        );
    }

    #[test]
    fn parses_jms_uris_for_ssh_rdp_and_cli_command_payloads() {
        use base64::Engine as _;

        // Standard base64 JumpServer SSH payload with nested token object.
        let ssh_json = serde_json::json!({
            "protocol": "ssh",
            "endpoint": "koko.example.com:2222",
            "token": { "id": "JMS-123", "value": "jms-ephemeral-secret" }
        })
        .to_string();
        let ssh_uri = format!(
            "jms://{}",
            base64::engine::general_purpose::STANDARD.encode(ssh_json)
        );
        let parsed = parse_connection_uri(&ssh_uri, Some("fallback")).unwrap();
        assert!(!format!("{parsed:?}").contains("jms-ephemeral-secret"));
        assert!(matches!(
            parsed,
            NativeConnectionLaunch::Ssh(TemporarySshLaunch {
                name: None,
                username,
                host,
                port: 2222,
                password: Some(password),
            }) if username == "JMS-123"
                && host == "koko.example.com"
                && password.as_str() == "jms-ephemeral-secret"
        ));

        // URL-safe `?data=` JumpServer RDP payload carrying an embedded `.rdp` text config.
        let rdp_json = serde_json::json!({
            "protocol": "rdp",
            "config": "full address:s:lion.example.com:3390\nusername:s:CORP\\alice\n",
            "value": "rdp-token-secret"
        })
        .to_string();
        let rdp_uri = format!(
            "jms://open?data={}",
            base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(rdp_json)
        );
        let parsed_rdp = parse_connection_uri(&rdp_uri, None).unwrap();
        assert!(matches!(
            parsed_rdp,
            NativeConnectionLaunch::RemoteDesktop(TemporaryRemoteDesktopLaunch {
                protocol: RemoteDesktopLaunchProtocol::Rdp,
                host,
                port: 3390,
                username: Some(user),
                domain: Some(domain),
                password: Some(password),
            }) if host == "lion.example.com"
                && user == "alice"
                && domain == "CORP"
                && password.as_str() == "rdp-token-secret"
        ));

        // Command-based SSH payload.
        let cmd_json = serde_json::json!({
            "command": "ssh -p 2202 ops@bastion.example.com"
        })
        .to_string();
        let cmd_uri = format!(
            "jms://{}",
            base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(cmd_json)
        );
        let parsed_cmd = parse_connection_uri(&cmd_uri, None).unwrap();
        assert!(matches!(
            parsed_cmd,
            NativeConnectionLaunch::Ssh(TemporarySshLaunch {
                name: None,
                username,
                host,
                port: 2202,
                password: None,
            }) if username == "ops" && host == "bastion.example.com"
        ));

        // Unsupported database protocol and malformed base64 are rejected.
        let db_json = serde_json::json!({ "protocol": "mysql", "host": "db.local", "port": 3306 })
            .to_string();
        let db_uri = format!(
            "jms://{}",
            base64::engine::general_purpose::STANDARD.encode(db_json)
        );
        assert_eq!(
            parse_connection_uri(&db_uri, None).unwrap_err(),
            ParseConnectionUriError::UnsupportedScheme
        );
        assert_eq!(
            parse_connection_uri("jms://!!!not-base64!!!", None).unwrap_err(),
            ParseConnectionUriError::Invalid
        );
    }

    #[test]
    fn parses_xshell_session_files_for_ssh_telnet_and_rdp() {
        let ssh = parse_xshell_session_content(
            "[CONNECTION]\nProtocol=SSH\nHost=prod.example.com\nPort=2222\n[CONNECTION:AUTHENTICATION]\nUserName=alice\nPassword=encrypted-value\n",
            false,
            Some("fallback"),
        )
        .unwrap();
        assert!(matches!(
            ssh,
            NativeConnectionLaunch::Ssh(TemporarySshLaunch {
                name: None,
                username,
                host,
                port: 2222,
                password: None,
            }) if username == "alice" && host == "prod.example.com"
        ));

        let rdp = parse_xshell_session_content(
            "[CONNECTION]\nProtocol=RDP\nHost=win.example.com\nPort=3389\nUserName=CORP\\bob\n",
            false,
            None,
        )
        .unwrap();
        assert!(matches!(
            rdp,
            NativeConnectionLaunch::RemoteDesktop(TemporaryRemoteDesktopLaunch {
                protocol: RemoteDesktopLaunchProtocol::Rdp,
                host,
                port: 3389,
                username: Some(user),
                domain: Some(domain),
                password: None,
            }) if host == "win.example.com" && user == "bob" && domain == "CORP"
        ));

        let telnet = parse_xshell_session_content(
            "[CONNECTION]\nProtocol=TELNET\nHost=switch.local\nPort=23\n",
            false,
            None,
        )
        .unwrap();
        assert!(matches!(
            telnet,
            NativeConnectionLaunch::Telnet(TemporaryTelnetLaunch {
                host,
                port: 23,
                username: None,
                password: None,
            }) if host == "switch.local"
        ));

        #[cfg(not(target_family = "wasm"))]
        assert_eq!(
            file_url_to_xshell_path("file:///tmp/prod.xsh"),
            Some(std::path::PathBuf::from("/tmp/prod.xsh"))
        );
        #[cfg(not(target_family = "wasm"))]
        assert_eq!(file_url_to_xshell_path("file:///tmp/notes.txt"), None);
    }
}
