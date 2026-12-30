// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum RemoteDesktopVncSecurityPolicy {
    /// Rejects sessions unless transport encryption and peer identity are verified.
    #[default]
    RequireVerifiedEncryption,
    /// Allows encrypted VeNCrypt sessions whose anonymous TLS certificate is not an identity.
    AllowUnverifiedEncryption,
    /// Allows classic VNC security when the user accepts its weaker guarantees.
    AllowLegacy,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum RemoteDesktopVncSessionMode {
    #[default]
    Shared,
    Exclusive,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum RemoteDesktopVncImageQuality {
    Performance,
    #[default]
    Balanced,
    BestQuality,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum RemoteDesktopVncCompression {
    Low,
    #[default]
    Balanced,
    High,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum VncRoute {
    #[default]
    Direct,
    Repeater,
    Reverse,
}
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum VncDepth {
    #[default]
    Full,
    Rgb565,
    Rgb332,
}
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteDesktopVncOptions {
    #[serde(default)]
    pub route: VncRoute,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub route_address: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub repeater_id: String,
    #[serde(default)]
    pub depth: VncDepth,
    #[serde(default)]
    pub security_policy: RemoteDesktopVncSecurityPolicy,
    #[serde(default)]
    pub session_mode: RemoteDesktopVncSessionMode,
    #[serde(default)]
    pub image_quality: RemoteDesktopVncImageQuality,
    #[serde(default)]
    pub compression: RemoteDesktopVncCompression,
    /// Disables the RFB Extended Clipboard pseudo-encoding so legacy servers
    /// such as x11vnc + libvncserver 0.9.14 receive plain ClientCutText.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub disable_extended_clipboard: bool,
}

/// Describes the capabilities reported by a server after protocol negotiation.
///
/// RFB extensions are often discovered by observation instead of an exhaustive
/// server declaration, so absence must remain distinct from explicit rejection.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum NegotiatedCapabilityStatus {
    #[default]
    Unknown,
    Supported,
    Unsupported,
}

impl NegotiatedCapabilityStatus {
    pub const fn is_supported(self) -> bool {
        matches!(self, Self::Supported)
    }
}

/// Describes the cumulative capability evidence reported by a server session.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NegotiatedCapabilities {
    #[serde(default)]
    pub security_methods: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selected_security_method: Option<String>,
    #[serde(default)]
    pub encrypted: NegotiatedCapabilityStatus,
    #[serde(default)]
    pub peer_identity_verified: NegotiatedCapabilityStatus,
    #[serde(default)]
    pub resize: NegotiatedCapabilityStatus,
    #[serde(default)]
    pub multi_monitor: NegotiatedCapabilityStatus,
    #[serde(default)]
    pub extended_clipboard: NegotiatedCapabilityStatus,
    #[serde(default)]
    pub extended_clipboard_formats: Vec<String>,
    #[serde(default)]
    pub tight: NegotiatedCapabilityStatus,
    #[serde(default)]
    pub jpeg: NegotiatedCapabilityStatus,
    #[serde(default)]
    pub continuous_updates: NegotiatedCapabilityStatus,
    #[serde(default)]
    pub fence: NegotiatedCapabilityStatus,
    #[serde(default)]
    pub last_rect: NegotiatedCapabilityStatus,
    #[serde(default)]
    pub h264: NegotiatedCapabilityStatus,
    #[serde(default)]
    pub qemu_audio: NegotiatedCapabilityStatus,
    #[serde(default)]
    pub vendor_files: NegotiatedCapabilityStatus,
    #[serde(default)]
    pub vendor_file_list: NegotiatedCapabilityStatus,
    #[serde(default)]
    pub vendor_file_download: NegotiatedCapabilityStatus,
    #[serde(default)]
    pub vendor_file_upload: NegotiatedCapabilityStatus,
    #[serde(default)]
    pub vendor_directory_upload: NegotiatedCapabilityStatus,
    #[serde(default)]
    pub extended_key_events: NegotiatedCapabilityStatus,
    #[serde(default)]
    pub extended_mouse_buttons: NegotiatedCapabilityStatus,
    #[serde(default)]
    pub spice_webdav: NegotiatedCapabilityStatus,
    #[serde(default)]
    pub spice_usb_cdrom: NegotiatedCapabilityStatus,
    #[serde(default)]
    pub spice_usb_redirection: NegotiatedCapabilityStatus,
    #[serde(default)]
    pub spice_file_upload: NegotiatedCapabilityStatus,
    #[serde(default)]
    pub lock_key_sync: NegotiatedCapabilityStatus,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum RemoteDesktopFileConflictPolicy {
    Overwrite,
    Skip,
    // Keep both files rather than destroying or omitting a selected file.
    #[default]
    Rename,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum RemoteDesktopRemoteFileKind {
    File,
    Directory,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteDesktopRemoteFileEntry {
    pub name: String,
    pub path: String,
    pub kind: RemoteDesktopRemoteFileKind,
    pub size: Option<u64>,
    pub modified_seconds: Option<u64>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum RemoteDesktopFileTransferFailureKind {
    Remote,
    Local,
    Protocol,
    Canceled,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteDesktopClipboardOptions {
    pub text: bool,
    pub images: bool,
    pub files: bool,
}

impl Default for RemoteDesktopClipboardOptions {
    fn default() -> Self {
        Self {
            // Text and image clipboard redirection preserve the existing RDP behavior.
            text: true,
            images: true,
            files: false,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteDesktopAudioOptions {
    pub playback: bool,
    pub capture: bool,
}

impl Default for RemoteDesktopAudioOptions {
    fn default() -> Self {
        Self {
            playback: true,
            // Microphone access must always be an explicit user choice.
            capture: false,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteDesktopDisplayOptions {
    pub use_all_monitors: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_resolution: Option<RemoteDesktopSize>,
}

impl RemoteDesktopDisplayOptions {
    pub fn effective_default_resolution(
        &self,
        _protocol: RemoteDesktopProtocol,
    ) -> Option<RemoteDesktopSize> {
        if self.use_all_monitors {
            return None;
        }
        self.default_resolution
            .map(|s| RemoteDesktopSize::clamped(s.width, s.height))
    }
}

/// RDP network and visual quality policy persisted with a connection profile.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum RemoteDesktopRdpNetworkProfile {
    /// Lets the RDP peer negotiate the effective network characteristics.
    #[default]
    Automatic,
    /// Preserves all supported visual effects on a local network.
    Lan,
    /// Retains text quality while reducing expensive desktop effects.
    Broadband,
    /// Disables nonessential visual effects for constrained links.
    LowBandwidth,
}

/// RDP-specific controls persisted with a connection profile.
#[derive(Clone, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteDesktopRdpOptions {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub alternate_shell: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub work_dir: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub negotiate_kerberos: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub redirect_printer: bool,
    #[serde(default)]
    pub network_profile: RemoteDesktopRdpNetworkProfile,
    /// Disables the EGFX dynamic channel so the server falls back to bitmap updates.
    #[serde(default)]
    pub disable_graphics_pipeline: bool,
}

impl std::fmt::Debug for RemoteDesktopRdpOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // A launch command can contain arguments that do not belong in diagnostics.
        f.debug_struct("RemoteDesktopRdpOptions")
            .field("has_start_program", &!self.alternate_shell.is_empty())
            .field("has_work_dir", &!self.work_dir.is_empty())
            .field("negotiate_kerberos", &self.negotiate_kerberos)
            .field("redirect_printer", &self.redirect_printer)
            .field("network_profile", &self.network_profile)
            .field("disable_graphics_pipeline", &self.disable_graphics_pipeline)
            .finish()
    }
}

/// Preferred SPICE image compression algorithm.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum RemoteDesktopSpiceCompression {
    #[default]
    Auto,
    Off,
    Glz,
    Lz,
    Quic,
    Lz4,
}

/// Preferred SPICE video streaming codec.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum RemoteDesktopSpiceVideoCodec {
    #[default]
    Auto,
    Mjpeg,
    Vp8,
    H264,
    Vp9,
}

/// SPICE-specific connection and runtime preferences persisted with a profile.
#[derive(Clone, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteDesktopSpiceOptions {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tls_port: Option<u16>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub host_subject: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub ca_cert_pem: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub tls_ciphers: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub proxy: String,
    #[serde(default)]
    pub image_compression: RemoteDesktopSpiceCompression,
    #[serde(default)]
    pub video_codec: RemoteDesktopSpiceVideoCodec,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub disable_wallpaper: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub disable_font_smooth: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub disable_animation: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub usb_redirection: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub smartcard: bool,
}

impl std::fmt::Debug for RemoteDesktopSpiceOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RemoteDesktopSpiceOptions")
            .field("tls_port", &self.tls_port)
            .field("has_host_subject", &!self.host_subject.is_empty())
            .field("has_ca_cert", &!self.ca_cert_pem.is_empty())
            .field("has_tls_ciphers", &!self.tls_ciphers.is_empty())
            .field("has_proxy", &!self.proxy.is_empty())
            .field("image_compression", &self.image_compression)
            .field("video_codec", &self.video_codec)
            .field("disable_wallpaper", &self.disable_wallpaper)
            .field("disable_font_smooth", &self.disable_font_smooth)
            .field("disable_animation", &self.disable_animation)
            .field("usb_redirection", &self.usb_redirection)
            .field("smartcard", &self.smartcard)
            .finish()
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteDesktopKeyboardOptions {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modifier_preset: Option<crate::RemoteDesktopModifierPreset>,
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteDesktopSessionOptions {
    /// None inherits the application default. During startup Some also
    /// opts into decoder status messages from a compatible helper.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub video_decode: Option<crate::VideoDecodePreference>,
    #[serde(default)]
    pub clipboard: RemoteDesktopClipboardOptions,
    #[serde(default)]
    pub audio: RemoteDesktopAudioOptions,
    #[serde(default)]
    pub display: RemoteDesktopDisplayOptions,
    #[serde(default)]
    pub keyboard: RemoteDesktopKeyboardOptions,
    #[serde(default)]
    pub rdp: RemoteDesktopRdpOptions,
    #[serde(default)]
    pub vnc: RemoteDesktopVncOptions,
    #[serde(default)]
    pub spice: RemoteDesktopSpiceOptions,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum RemoteDesktopMonitorOrientation {
    Landscape,
    Portrait,
    LandscapeFlipped,
    PortraitFlipped,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteDesktopMonitor {
    pub stable_id: String,
    pub left: i32,
    pub top: i32,
    pub width: u32,
    pub height: u32,
    pub primary: bool,
    pub desktop_scale_factor: u32,
    pub device_scale_factor: u32,
    pub physical_width_mm: Option<u32>,
    pub physical_height_mm: Option<u32>,
    pub orientation: RemoteDesktopMonitorOrientation,
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteDesktopMonitorLayout {
    #[serde(default)]
    pub monitors: Vec<RemoteDesktopMonitor>,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum RemoteDesktopProtocol {
    #[default]
    Rdp,
    Vnc,
    Spice,
}

impl RemoteDesktopProtocol {
    /// Maps a quick-connect URI scheme to a supported protocol.
    pub fn from_scheme(scheme: &str) -> Option<Self> {
        match scheme.to_ascii_lowercase().as_str() {
            "rdp" => Some(Self::Rdp),
            "vnc" => Some(Self::Vnc),
            "spice" => Some(Self::Spice),
            _ => None,
        }
    }

    pub const fn provider_id(self) -> &'static str {
        match self {
            Self::Rdp => "rdp",
            Self::Vnc => "vnc",
            Self::Spice => "spice",
        }
    }

    pub const fn default_port(self) -> u16 {
        match self {
            Self::Rdp => 3389,
            Self::Vnc => 5900,
            Self::Spice => 5900,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteDesktopEndpoint {
    pub host: String,
    pub port: u16,
}

impl RemoteDesktopEndpoint {
    pub fn new(host: impl Into<String>, port: u16) -> Self {
        Self {
            host: host.into(),
            port,
        }
    }

    pub fn for_protocol(host: impl Into<String>, protocol: RemoteDesktopProtocol) -> Self {
        Self::new(host, protocol.default_port())
    }

    /// Parses a host authority without accepting paths, credentials, or fragments.
    pub fn parse_authority(authority: &str, default_port: u16) -> Option<Self> {
        if authority.is_empty()
            || authority.chars().any(|ch| {
                ch.is_whitespace() || ch.is_control() || matches!(ch, '/' | '?' | '#' | '@')
            })
        {
            return None;
        }

        let (host, port) = if let Some(rest) = authority.strip_prefix('[') {
            let end = rest.find(']')?;
            let host = &rest[..end];
            let suffix = &rest[end + 1..];
            let port = if suffix.is_empty() {
                default_port
            } else {
                suffix.strip_prefix(':')?.parse::<u16>().ok()?
            };
            (host, port)
        } else if authority.matches(':').count() > 1 {
            // An unbracketed IPv6 address cannot carry an unambiguous port.
            (authority, default_port)
        } else if let Some((host, port)) = authority.rsplit_once(':') {
            (host, port.parse::<u16>().ok()?)
        } else {
            (authority, default_port)
        };
        if host.is_empty() || port == 0 {
            return None;
        }
        Some(Self::new(host, port))
    }

    /// Formats a host and port with brackets where IPv6 requires them.
    pub fn format_authority(&self) -> String {
        let host = if self.host.contains(':') && !self.host.starts_with('[') {
            // Brackets preserve an IPv6 host/port boundary when rendered as a URI.
            format!("[{}]", self.host)
        } else {
            self.host.clone()
        };
        format!("{host}:{}", self.port)
    }
}

#[derive(Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteDesktopSocksProxy {
    pub host: String,
    pub port: u16,
    pub remote_dns: bool,
    pub no_proxy: String,
    pub auth: Option<RemoteDesktopProxyAuth>,
}

#[derive(Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct RemoteDesktopProxyAuth {
    pub username: String,
    pub password: crate::RemoteDesktopSecret,
}

impl RemoteDesktopSocksProxy {
    pub fn duplicate_for_connect(&self) -> Self {
        Self {
            host: self.host.clone(),
            port: self.port,
            remote_dns: self.remote_dns,
            no_proxy: self.no_proxy.clone(),
            auth: self.auth.as_ref().map(|auth| RemoteDesktopProxyAuth {
                username: auth.username.clone(),
                password: auth.password.duplicate_for_reauthentication(),
            }),
        }
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteDesktopConnectionProfile {
    pub id: String,
    pub label: String,
    pub protocol: RemoteDesktopProtocol,
    pub endpoint: RemoteDesktopEndpoint,
    /// Optional loopback tunnel endpoint; the public endpoint remains the server identity.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transport_endpoint: Option<RemoteDesktopEndpoint>,
    /// Runtime-only proxy credentials belong to the session, never to profile exports.
    #[serde(skip)]
    pub socks_proxy: Option<std::sync::Arc<RemoteDesktopSocksProxy>>,
    /// Local picker grant for this tab; a restored or imported profile must never grant access.
    #[serde(skip)]
    pub shared_folder: Option<std::path::PathBuf>,
    /// Explicit per-session write grant for `shared_folder`; defaults to read-only.
    #[serde(skip)]
    pub shared_folder_writable: bool,
    pub username: Option<String>,
    pub domain: Option<String>,
    pub credential_ref: Option<String>,
    pub read_only: bool,
    #[serde(default)]
    pub session_options: RemoteDesktopSessionOptions,
    /// Local gate that must succeed before the provider opens this desktop.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pre_connect_command: Option<String>,
}

impl RemoteDesktopConnectionProfile {
    /// Builds an ephemeral connection profile from an RDP or VNC URI.
    pub fn parse_quick_connect(query: &str) -> Option<Self> {
        let (scheme, authority) = query.split_once("://")?;
        let protocol = RemoteDesktopProtocol::from_scheme(scheme)?;
        let endpoint = RemoteDesktopEndpoint::parse_authority(authority, protocol.default_port())?;
        let label = format!(
            "{}://{}",
            protocol.provider_id(),
            endpoint.format_authority()
        );

        Some(Self {
            id: format!(
                "quick-{}-{}-{}",
                protocol.provider_id(),
                endpoint.host,
                endpoint.port
            ),
            label,
            protocol,
            endpoint,
            transport_endpoint: None,
            socks_proxy: None,
            shared_folder: None,
            shared_folder_writable: false,
            username: None,
            domain: None,
            credential_ref: None,
            read_only: false,
            session_options: RemoteDesktopSessionOptions::default(),
            pre_connect_command: None,
        })
    }

    /// Formats the canonical quick-connect URI shown by UI adapters.
    pub fn quick_connect_target(&self) -> String {
        format!(
            "{}://{}",
            self.protocol.provider_id(),
            self.endpoint.format_authority()
        )
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteDesktopSize {
    pub width: u32,
    pub height: u32,
}

pub const REMOTE_DESKTOP_COMMON_RESOLUTIONS: [RemoteDesktopSize; 5] = [
    RemoteDesktopSize {
        width: 1280,
        height: 720,
    },
    RemoteDesktopSize {
        width: 1366,
        height: 768,
    },
    RemoteDesktopSize {
        width: 1920,
        height: 1080,
    },
    RemoteDesktopSize {
        width: 2560,
        height: 1440,
    },
    RemoteDesktopSize {
        width: 3840,
        height: 2160,
    },
];

impl RemoteDesktopSize {
    pub const MIN_WIDTH: u32 = 200;
    pub const MIN_HEIGHT: u32 = 120;
    pub const MAX_DIMENSION: u32 = 8192;

    pub fn clamped(width: u32, height: u32) -> Self {
        Self {
            width: width.clamp(Self::MIN_WIDTH, Self::MAX_DIMENSION),
            height: height.clamp(Self::MIN_HEIGHT, Self::MAX_DIMENSION),
        }
    }
}

#[derive(Clone, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(transparent)]
pub struct RemoteDesktopSessionId(String);

impl RemoteDesktopSessionId {
    pub fn new() -> Self {
        Self(uuid::Uuid::new_v4().to_string())
    }

    pub fn from_string(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Default for RemoteDesktopSessionId {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod quick_connect_tests {
    use super::*;

    #[test]
    fn runtime_proxy_secret_is_redacted_and_excluded_from_profile_exports() {
        let mut profile =
            RemoteDesktopConnectionProfile::parse_quick_connect("rdp://desktop.test").unwrap();
        profile.socks_proxy = Some(std::sync::Arc::new(RemoteDesktopSocksProxy {
            host: "proxy.test".into(),
            port: 1080,
            remote_dns: true,
            no_proxy: String::new(),
            auth: Some(RemoteDesktopProxyAuth {
                username: "proxy-user".into(),
                password: "proxy-secret".into(),
            }),
        }));
        assert!(!format!("{profile:?}").contains("proxy-secret"));
        let encoded = serde_json::to_string(&profile).unwrap();
        assert!(!encoded.contains("proxy-secret"));
        assert!(!encoded.contains("socksProxy"));
        let restored: RemoteDesktopConnectionProfile = serde_json::from_str(&encoded).unwrap();
        assert!(restored.socks_proxy.is_none());
        assert_eq!(restored.endpoint, profile.endpoint);
    }

    #[test]
    fn quick_connect_resolves_supported_authorities_and_rejects_unsafe_forms() {
        for (query, expected) in [
            (
                "vnc://example.com",
                Some((
                    RemoteDesktopProtocol::Vnc,
                    "example.com",
                    5900,
                    "vnc://example.com:5900",
                )),
            ),
            (
                "rdp://example.com",
                Some((
                    RemoteDesktopProtocol::Rdp,
                    "example.com",
                    3389,
                    "rdp://example.com:3389",
                )),
            ),
            (
                "vnc://example.com:5901",
                Some((
                    RemoteDesktopProtocol::Vnc,
                    "example.com",
                    5901,
                    "vnc://example.com:5901",
                )),
            ),
            (
                "vnc://[::1]:5902",
                Some((RemoteDesktopProtocol::Vnc, "::1", 5902, "vnc://[::1]:5902")),
            ),
            (
                "spice://vm.test",
                Some((
                    RemoteDesktopProtocol::Spice,
                    "vm.test",
                    5900,
                    "spice://vm.test:5900",
                )),
            ),
            ("vnc://example.com/screen", None),
            ("vnc://user@example.com", None),
            ("vnc://example.com:0", None),
            ("vnc://example.com:not-a-port", None),
            ("vnc://example .com", None),
            ("ssh://example.com", None),
        ] {
            let profile = RemoteDesktopConnectionProfile::parse_quick_connect(query);
            match expected {
                Some((protocol, host, port, target)) => {
                    let profile = profile.expect(query);
                    assert_eq!(profile.protocol, protocol);
                    assert_eq!(profile.endpoint, RemoteDesktopEndpoint::new(host, port));
                    assert_eq!(profile.label, target);
                    assert_eq!(profile.quick_connect_target(), target);
                }
                None => assert!(profile.is_none(), "{query}"),
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum RemoteDesktopSessionStatus {
    Idle,
    Connecting,
    Connected,
    Reconnecting,
    Disconnected,
    Failed,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum RemoteDesktopFrameFormat {
    Rgba8,
    Bgra8,
}

impl RemoteDesktopFrameFormat {
    pub const fn bytes_per_pixel(self) -> usize {
        match self {
            Self::Rgba8 | Self::Bgra8 => 4,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteDesktopRect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl RemoteDesktopRect {
    pub const fn new(x: u32, y: u32, width: u32, height: u32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub fn expected_len(self, format: RemoteDesktopFrameFormat) -> Option<usize> {
        usize::try_from(self.width)
            .ok()?
            .checked_mul(usize::try_from(self.height).ok()?)?
            .checked_mul(format.bytes_per_pixel())
    }

    pub fn fits_in(self, size: RemoteDesktopSize) -> bool {
        let Some(right) = self.x.checked_add(self.width) else {
            return false;
        };
        let Some(bottom) = self.y.checked_add(self.height) else {
            return false;
        };
        self.width > 0
            && self.height > 0
            && self.x < size.width
            && self.y < size.height
            && right <= size.width
            && bottom <= size.height
    }

    pub fn union(self, other: Self) -> Option<Self> {
        let right = self
            .x
            .checked_add(self.width)?
            .max(other.x.checked_add(other.width)?);
        let bottom = self
            .y
            .checked_add(self.height)?
            .max(other.y.checked_add(other.height)?);
        let x = self.x.min(other.x);
        let y = self.y.min(other.y);
        Some(Self {
            x,
            y,
            width: right.checked_sub(x)?,
            height: bottom.checked_sub(y)?,
        })
    }

    fn intersection(self, other: Self) -> Option<Self> {
        let x = self.x.max(other.x);
        let y = self.y.max(other.y);
        let right = self
            .x
            .checked_add(self.width)?
            .min(other.x.checked_add(other.width)?);
        let bottom = self
            .y
            .checked_add(self.height)?
            .min(other.y.checked_add(other.height)?);
        if right <= x || bottom <= y {
            return None;
        }
        Some(Self {
            x,
            y,
            width: right.checked_sub(x)?,
            height: bottom.checked_sub(y)?,
        })
    }

    fn area(self) -> Option<u64> {
        u64::from(self.width).checked_mul(u64::from(self.height))
    }

    fn union_is_fully_covered_by(self, other: Self) -> bool {
        let Some(union) = self.union(other) else {
            return false;
        };
        let Some(union_area) = union.area() else {
            return false;
        };
        let Some(self_area) = self.area() else {
            return false;
        };
        let Some(other_area) = other.area() else {
            return false;
        };
        let overlap_area = self
            .intersection(other)
            .and_then(Self::area)
            .unwrap_or_default();
        let Some(covered_area) = self_area
            .checked_add(other_area)
            .and_then(|area| area.checked_sub(overlap_area))
        else {
            return false;
        };
        union_area == covered_area
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum RemoteDesktopFrameCompression {
    #[default]
    None,
}

pub const REMOTE_DESKTOP_MAX_FRAME_UPDATE_BATCH_REGIONS: usize = 256;

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteDesktopFrame {
    /// Local-only ticket. Never serialize a native resource into a v1 event.
    #[cfg(any(target_os = "macos", target_os = "linux", windows))]
    #[serde(skip)]
    pub native: Option<crate::graphics::NativeFrame>,
    pub size: RemoteDesktopSize,
    pub format: RemoteDesktopFrameFormat,
    #[serde(default)]
    pub graphics_epoch: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trace_id: Option<u64>,
    #[serde(with = "base64_frame_bytes")]
    pub bytes: Vec<u8>,
}

impl RemoteDesktopFrame {
    pub fn new(size: RemoteDesktopSize, format: RemoteDesktopFrameFormat, bytes: Vec<u8>) -> Self {
        Self {
            #[cfg(any(target_os = "macos", target_os = "linux", windows))]
            native: None,
            size,
            format,
            graphics_epoch: 0,
            trace_id: None,
            bytes,
        }
    }

    pub fn with_graphics_epoch(mut self, graphics_epoch: u64) -> Self {
        self.graphics_epoch = graphics_epoch;
        self
    }

    pub fn with_trace_id(mut self, trace_id: u64) -> Self {
        self.trace_id = Some(trace_id);
        self
    }

    pub fn expected_len(size: RemoteDesktopSize) -> Option<usize> {
        let pixels = usize::try_from(size.width)
            .ok()?
            .checked_mul(usize::try_from(size.height).ok()?)?;
        pixels.checked_mul(RemoteDesktopFrameFormat::Rgba8.bytes_per_pixel())
    }

    pub fn is_complete(&self) -> bool {
        Self::expected_len(self.size).is_some_and(|expected| expected == self.bytes.len())
    }

    /// Native tickets are valid local bases, never inline codec payloads.
    pub fn is_presentable(&self) -> bool {
        #[cfg(any(target_os = "macos", target_os = "linux", windows))]
        if let Some(native) = &self.native {
            return self.bytes.is_empty()
                && self.format == RemoteDesktopFrameFormat::Bgra8
                && native.size() == self.size;
        }
        self.is_complete()
    }

    pub fn apply_update(&mut self, update: &RemoteDesktopFrameUpdate) -> bool {
        if !self.can_apply_update(update) {
            return false;
        }

        if let Some(draw) = update.draw {
            return draw.apply(&mut self.bytes, self.size, update.rect);
        }
        copy_rect_bytes(
            &mut self.bytes,
            self.size.width,
            update.rect,
            &update.bytes,
            update.rect.width,
            self.format.bytes_per_pixel(),
        )
    }

    fn can_apply_update(&self, update: &RemoteDesktopFrameUpdate) -> bool {
        self.graphics_epoch == update.graphics_epoch
            && self.size == update.size
            && self.format == update.format
            && update.compression == RemoteDesktopFrameCompression::None
            && self.is_complete()
            && update.is_complete()
            && update.rect.fits_in(update.size)
    }

    pub fn apply_update_batch(&mut self, batch: &RemoteDesktopFrameUpdateBatch) -> bool {
        // Validate every region before mutating the backing frame so a malformed
        // batch can never leave the receiver with a partially applied frame.
        if !batch.is_complete()
            || batch
                .updates
                .iter()
                .any(|update| !self.can_apply_update(update))
        {
            return false;
        }
        batch.updates.iter().all(|update| self.apply_update(update))
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteDesktopFrameUpdate {
    pub size: RemoteDesktopSize,
    pub rect: RemoteDesktopRect,
    pub format: RemoteDesktopFrameFormat,
    #[serde(default)]
    pub graphics_epoch: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trace_id: Option<u64>,
    #[serde(default)]
    pub compression: RemoteDesktopFrameCompression,
    /// Local operation; only the negotiated graphics stream may carry commands.
    #[serde(skip)]
    pub draw: Option<crate::graphics::Draw>,
    #[serde(with = "base64_frame_bytes")]
    pub bytes: Vec<u8>,
}

impl RemoteDesktopFrameUpdate {
    /// A standalone, uncompressed desktop-sized update can also establish a new base.
    pub fn into_full_frame(self) -> Option<RemoteDesktopFrame> {
        if self.draw.is_some()
            || self.compression != RemoteDesktopFrameCompression::None
            || self.rect != RemoteDesktopRect::new(0, 0, self.size.width, self.size.height)
            || !self.is_complete()
        {
            return None;
        }
        Some(RemoteDesktopFrame {
            #[cfg(any(target_os = "macos", target_os = "linux", windows))]
            native: None,
            size: self.size,
            format: self.format,
            graphics_epoch: self.graphics_epoch,
            trace_id: self.trace_id,
            bytes: self.bytes,
        })
    }

    pub fn new(
        size: RemoteDesktopSize,
        rect: RemoteDesktopRect,
        format: RemoteDesktopFrameFormat,
        bytes: Vec<u8>,
    ) -> Self {
        Self {
            size,
            rect,
            format,
            graphics_epoch: 0,
            trace_id: None,
            compression: RemoteDesktopFrameCompression::None,
            draw: None,
            bytes,
        }
    }

    pub fn with_graphics_epoch(mut self, graphics_epoch: u64) -> Self {
        self.graphics_epoch = graphics_epoch;
        self
    }

    pub fn with_trace_id(mut self, trace_id: u64) -> Self {
        self.trace_id = Some(trace_id);
        self
    }

    pub fn expected_len(&self) -> Option<usize> {
        self.rect.expected_len(self.format)
    }

    pub fn is_complete(&self) -> bool {
        if let Some(draw) = self.draw {
            return self.bytes.is_empty()
                && self.format == RemoteDesktopFrameFormat::Bgra8
                && self.compression == RemoteDesktopFrameCompression::None
                && draw.valid(self.size, self.rect);
        }
        self.expected_len()
            .is_some_and(|expected| expected == self.bytes.len())
            && self.rect.fits_in(self.size)
    }

    pub fn merge(&mut self, incoming: &Self) -> bool {
        if self.draw.is_some()
            || incoming.draw.is_some()
            || self.graphics_epoch != incoming.graphics_epoch
            || self.size != incoming.size
            || self.format != incoming.format
            || self.compression != RemoteDesktopFrameCompression::None
            || incoming.compression != RemoteDesktopFrameCompression::None
            || !self.is_complete()
            || !incoming.is_complete()
        {
            return false;
        }
        if !self.rect.union_is_fully_covered_by(incoming.rect) {
            return false;
        }
        let Some(union) = self.rect.union(incoming.rect) else {
            return false;
        };
        let Some(len) = union.expected_len(self.format) else {
            return false;
        };
        let pixel_size = self.format.bytes_per_pixel();
        if union == self.rect
            || (union.x == self.rect.x && union.y == self.rect.y && union.width == self.rect.width)
        {
            // The existing rows already have the final stride. Only the
            // uncovered suffix (if any) needs storage.
            if union != self.rect {
                let offset =
                    (incoming.rect.y - union.y) as usize * union.width as usize * pixel_size;
                self.bytes.truncate(offset);
                self.bytes.extend_from_slice(&incoming.bytes);
                debug_assert_eq!(self.bytes.len(), len);
            } else {
                let local = RemoteDesktopRect::new(
                    incoming.rect.x - union.x,
                    incoming.rect.y - union.y,
                    incoming.rect.width,
                    incoming.rect.height,
                );
                if !copy_rect_bytes(
                    &mut self.bytes,
                    union.width,
                    local,
                    &incoming.bytes,
                    incoming.rect.width,
                    pixel_size,
                ) {
                    return false;
                }
            }
            self.rect = union;
            self.trace_id = incoming.trace_id.or(self.trace_id);
            return true;
        }
        let mut bytes = vec![0; len];
        if !copy_rect_bytes(
            &mut bytes,
            union.width,
            RemoteDesktopRect::new(
                self.rect.x - union.x,
                self.rect.y - union.y,
                self.rect.width,
                self.rect.height,
            ),
            &self.bytes,
            self.rect.width,
            pixel_size,
        ) {
            return false;
        }
        if !copy_rect_bytes(
            &mut bytes,
            union.width,
            RemoteDesktopRect::new(
                incoming.rect.x - union.x,
                incoming.rect.y - union.y,
                incoming.rect.width,
                incoming.rect.height,
            ),
            &incoming.bytes,
            incoming.rect.width,
            pixel_size,
        ) {
            return false;
        }
        self.rect = union;
        self.trace_id = incoming.trace_id.or(self.trace_id);
        self.bytes = bytes;
        true
    }

    // A failed merge leaves both buffers available for ordered delivery.
    pub(crate) fn merge_owned(&mut self, incoming: &mut Self) -> bool {
        if self.draw.is_some()
            || incoming.draw.is_some()
            || self.size != incoming.size
            || self.format != incoming.format
            || self.graphics_epoch != incoming.graphics_epoch
            || self.compression != RemoteDesktopFrameCompression::None
            || incoming.compression != RemoteDesktopFrameCompression::None
            || !self.is_complete()
            || !incoming.is_complete()
        {
            return false;
        }
        let Some(union) = self.rect.union(incoming.rect) else {
            return false;
        };
        if union == incoming.rect {
            incoming.trace_id = incoming.trace_id.or(self.trace_id);
            std::mem::swap(self, incoming);
            return true;
        }
        // Avoid repeatedly repacking a growing surface when its row stride
        // or origin changes. Independent regions can be uploaded together.
        if union != self.rect
            && (union.width != self.rect.width || union.y != self.rect.y)
            && self.bytes.len() > incoming.bytes.len()
        {
            return false;
        }
        self.merge(incoming)
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteDesktopFrameUpdateBatch {
    pub updates: Vec<RemoteDesktopFrameUpdate>,
}

impl RemoteDesktopFrameUpdateBatch {
    pub fn new(updates: Vec<RemoteDesktopFrameUpdate>) -> Self {
        Self { updates }
    }

    pub fn is_complete(&self) -> bool {
        let Some(first) = self.updates.first() else {
            return false;
        };
        first.is_complete()
            && self.updates.iter().skip(1).all(|update| {
                update.is_complete()
                    && update.size == first.size
                    && update.format == first.format
                    && update.graphics_epoch == first.graphics_epoch
                    && update.compression == first.compression
            })
    }

    pub fn graphics_epoch(&self) -> Option<u64> {
        self.is_complete().then(|| self.updates[0].graphics_epoch)
    }

    pub fn byte_len(&self) -> usize {
        self.updates
            .iter()
            .map(|update| update.bytes.len())
            .fold(0_usize, usize::saturating_add)
    }

    pub fn merge(&mut self, incoming: Self, max_regions: usize) -> Result<(), Self> {
        let raw_region_count = self.updates.len().saturating_add(incoming.updates.len());
        if !self.is_complete()
            || !incoming.is_complete()
            || raw_region_count > max_regions
            || self.updates[0].size != incoming.updates[0].size
            || self.updates[0].format != incoming.updates[0].format
            || self.updates[0].graphics_epoch != incoming.updates[0].graphics_epoch
            || self.updates[0].compression != incoming.updates[0].compression
        {
            return Err(incoming);
        }

        if self
            .updates
            .iter()
            .chain(&incoming.updates)
            .any(|u| u.draw.is_some())
        {
            self.updates.extend(incoming.updates);
            return Ok(());
        }
        'next: for mut incoming_update in incoming.updates {
            for existing_update in self.updates.iter_mut().rev() {
                if existing_update.merge_owned(&mut incoming_update) {
                    continue 'next;
                }
                // Moving an incoming write across an overlapping, unmerged
                // region would let the earlier pixels win.
                if existing_update
                    .rect
                    .intersection(incoming_update.rect)
                    .is_some()
                {
                    break;
                }
            }
            self.updates.push(incoming_update);
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteDesktopCursorShape {
    pub size: RemoteDesktopSize,
    pub hotspot_x: u32,
    pub hotspot_y: u32,
    pub format: RemoteDesktopFrameFormat,
    #[serde(with = "base64_frame_bytes")]
    pub bytes: Vec<u8>,
}

impl RemoteDesktopCursorShape {
    pub fn new(
        size: RemoteDesktopSize,
        hotspot_x: u32,
        hotspot_y: u32,
        format: RemoteDesktopFrameFormat,
        bytes: Vec<u8>,
    ) -> Self {
        Self {
            size,
            hotspot_x,
            hotspot_y,
            format,
            bytes,
        }
    }

    pub fn expected_len(&self) -> Option<usize> {
        RemoteDesktopFrame::expected_len(self.size)
    }

    pub fn is_complete(&self) -> bool {
        self.expected_len()
            .is_some_and(|expected| expected == self.bytes.len())
            && self.hotspot_x < self.size.width
            && self.hotspot_y < self.size.height
    }
}

fn copy_rect_bytes(
    dst: &mut [u8],
    dst_width: u32,
    dst_rect: RemoteDesktopRect,
    src: &[u8],
    src_width: u32,
    pixel_size: usize,
) -> bool {
    let Ok(dst_width) = usize::try_from(dst_width) else {
        return false;
    };
    let Ok(dst_x) = usize::try_from(dst_rect.x) else {
        return false;
    };
    let Ok(dst_y) = usize::try_from(dst_rect.y) else {
        return false;
    };
    let Ok(rect_width) = usize::try_from(dst_rect.width) else {
        return false;
    };
    let Ok(rect_height) = usize::try_from(dst_rect.height) else {
        return false;
    };
    let Ok(src_width) = usize::try_from(src_width) else {
        return false;
    };
    let Some(dst_stride) = dst_width.checked_mul(pixel_size) else {
        return false;
    };
    let Some(src_stride) = src_width.checked_mul(pixel_size) else {
        return false;
    };
    let Some(row_len) = rect_width.checked_mul(pixel_size) else {
        return false;
    };

    for row in 0..rect_height {
        let Some(dst_offset) = dst_y
            .checked_add(row)
            .and_then(|y| y.checked_mul(dst_stride))
            .and_then(|offset| offset.checked_add(dst_x.checked_mul(pixel_size)?))
        else {
            return false;
        };
        let Some(src_offset) = row.checked_mul(src_stride) else {
            return false;
        };
        let Some(dst_end) = dst_offset.checked_add(row_len) else {
            return false;
        };
        let Some(src_end) = src_offset.checked_add(row_len) else {
            return false;
        };
        let Some(dst_row) = dst.get_mut(dst_offset..dst_end) else {
            return false;
        };
        let Some(src_row) = src.get(src_offset..src_end) else {
            return false;
        };
        dst_row.copy_from_slice(src_row);
    }
    true
}

mod base64_frame_bytes {
    use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error as _};

    use super::BASE64_STANDARD;
    use base64::Engine as _;

    pub fn serialize<S>(bytes: &Vec<u8>, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        // Frame payloads are large, so the JSON helper protocol uses base64
        // instead of expanding every byte into a decimal array element.
        BASE64_STANDARD.encode(bytes).serialize(serializer)
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<Vec<u8>, D::Error>
    where
        D: Deserializer<'de>,
    {
        let encoded = String::deserialize(deserializer)?;
        BASE64_STANDARD
            .decode(encoded)
            .map_err(|error| D::Error::custom(error.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn older_session_options_receive_safe_vnc_defaults() {
        let options: RemoteDesktopSessionOptions = serde_json::from_str(
            r#"{"clipboard":{"text":true,"images":false,"files":false},"audio":{"playback":false,"capture":false},"display":{"useAllMonitors":false}}"#,
        )
        .unwrap();

        assert_eq!(
            options.vnc.security_policy,
            RemoteDesktopVncSecurityPolicy::RequireVerifiedEncryption
        );
        assert_eq!(
            options.vnc.session_mode,
            RemoteDesktopVncSessionMode::Shared
        );
        assert!(!options.rdp.disable_graphics_pipeline);
        assert!(!options.vnc.disable_extended_clipboard);

        let mut custom = RemoteDesktopSessionOptions::default();
        custom.vnc.disable_extended_clipboard = true;
        let encoded = serde_json::to_string(&custom).unwrap();
        assert!(encoded.contains("\"disableExtendedClipboard\":true"));
        let decoded: RemoteDesktopSessionOptions = serde_json::from_str(&encoded).unwrap();
        assert!(decoded.vnc.disable_extended_clipboard);
    }

    #[test]
    fn frame_json_uses_base64_bytes() {
        let frame = RemoteDesktopFrame::new(
            RemoteDesktopSize {
                width: 1,
                height: 1,
            },
            RemoteDesktopFrameFormat::Rgba8,
            vec![1, 2, 3, 4],
        );

        let encoded = serde_json::to_string(&frame).unwrap();
        let decoded: RemoteDesktopFrame = serde_json::from_str(&encoded).unwrap();

        assert!(encoded.contains("\"bytes\":\"AQIDBA==\""));
        assert!(!encoded.contains("[1,2,3,4]"));
        assert_eq!(decoded, frame);
    }

    #[test]
    fn frame_update_patches_backing_frame_rows() {
        let size = RemoteDesktopSize {
            width: 3,
            height: 2,
        };
        let mut frame = RemoteDesktopFrame::new(size, RemoteDesktopFrameFormat::Rgba8, vec![0; 24]);
        let update = RemoteDesktopFrameUpdate::new(
            size,
            RemoteDesktopRect::new(1, 0, 2, 2),
            RemoteDesktopFrameFormat::Rgba8,
            vec![
                1, 1, 1, 1, 2, 2, 2, 2, //
                3, 3, 3, 3, 4, 4, 4, 4,
            ],
        );

        assert!(frame.apply_update(&update));

        assert_eq!(
            frame.bytes,
            vec![
                0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, //
                0, 0, 0, 0, 3, 3, 3, 3, 4, 4, 4, 4,
            ]
        );
    }

    #[test]
    fn invalid_frame_update_batch_does_not_partially_mutate_backing_frame() {
        let size = RemoteDesktopSize {
            width: 2,
            height: 1,
        };
        let original = vec![0; 8];
        let mut frame =
            RemoteDesktopFrame::new(size, RemoteDesktopFrameFormat::Rgba8, original.clone());
        let batch = RemoteDesktopFrameUpdateBatch::new(vec![
            RemoteDesktopFrameUpdate::new(
                size,
                RemoteDesktopRect::new(0, 0, 1, 1),
                RemoteDesktopFrameFormat::Rgba8,
                vec![1, 2, 3, 4],
            ),
            RemoteDesktopFrameUpdate::new(
                size,
                RemoteDesktopRect::new(1, 0, 1, 1),
                RemoteDesktopFrameFormat::Rgba8,
                vec![5, 6, 7],
            ),
        ]);

        assert!(!frame.apply_update_batch(&batch));
        assert_eq!(frame.bytes, original);
    }

    #[test]
    fn frame_update_batch_applies_sparse_regions_without_union_pixels() {
        let size = RemoteDesktopSize {
            width: 3,
            height: 1,
        };
        let mut frame = RemoteDesktopFrame::new(size, RemoteDesktopFrameFormat::Rgba8, vec![0; 12]);
        let batch = RemoteDesktopFrameUpdateBatch::new(vec![
            RemoteDesktopFrameUpdate::new(
                size,
                RemoteDesktopRect::new(0, 0, 1, 1),
                RemoteDesktopFrameFormat::Rgba8,
                vec![1, 1, 1, 0xff],
            ),
            RemoteDesktopFrameUpdate::new(
                size,
                RemoteDesktopRect::new(2, 0, 1, 1),
                RemoteDesktopFrameFormat::Rgba8,
                vec![2, 2, 2, 0xff],
            ),
        ]);

        assert!(frame.apply_update_batch(&batch));
        assert_eq!(frame.bytes, vec![1, 1, 1, 0xff, 0, 0, 0, 0, 2, 2, 2, 0xff]);
    }

    #[test]
    fn frame_update_batches_merge_without_losing_newer_overlapping_pixels() {
        let size = RemoteDesktopSize {
            width: 3,
            height: 1,
        };
        let mut queued = RemoteDesktopFrameUpdateBatch::new(vec![RemoteDesktopFrameUpdate::new(
            size,
            RemoteDesktopRect::new(0, 0, 1, 1),
            RemoteDesktopFrameFormat::Rgba8,
            vec![1, 1, 1, 0xff],
        )]);
        let incoming = RemoteDesktopFrameUpdateBatch::new(vec![
            RemoteDesktopFrameUpdate::new(
                size,
                RemoteDesktopRect::new(0, 0, 1, 1),
                RemoteDesktopFrameFormat::Rgba8,
                vec![2, 2, 2, 0xff],
            ),
            RemoteDesktopFrameUpdate::new(
                size,
                RemoteDesktopRect::new(2, 0, 1, 1),
                RemoteDesktopFrameFormat::Rgba8,
                vec![3, 3, 3, 0xff],
            ),
        ]);

        queued.merge(incoming, 16).unwrap();

        assert_eq!(queued.updates.len(), 2);
        assert_eq!(queued.updates[0].rect, RemoteDesktopRect::new(0, 0, 1, 1));
        assert_eq!(queued.updates[0].bytes, vec![2, 2, 2, 0xff]);
        assert_eq!(queued.updates[1].rect, RemoteDesktopRect::new(2, 0, 1, 1));

        let size = RemoteDesktopSize {
            width: 2,
            height: 2,
        };
        let region = |rect, color| {
            RemoteDesktopFrameUpdate::new(
                size,
                rect,
                RemoteDesktopFrameFormat::Bgra8,
                vec![color; 8],
            )
        };
        let row = RemoteDesktopRect::new(0, 0, 2, 1);
        let mut crossed = RemoteDesktopFrameUpdateBatch::new(vec![
            region(row, 1),
            region(RemoteDesktopRect::new(1, 0, 1, 2), 2),
        ]);
        crossed
            .merge(RemoteDesktopFrameUpdateBatch::new(vec![region(row, 3)]), 16)
            .unwrap();
        let mut frame = RemoteDesktopFrame::new(size, RemoteDesktopFrameFormat::Bgra8, vec![0; 16]);
        assert!(frame.apply_update_batch(&crossed));
        assert_eq!(
            frame.bytes,
            [3, 3, 3, 3, 3, 3, 3, 3, 0, 0, 0, 0, 2, 2, 2, 2]
        );
    }

    #[test]
    fn frame_updates_merge_only_when_the_union_has_no_missing_pixels() {
        let size = RemoteDesktopSize {
            width: 4,
            height: 2,
        };
        for (incoming_x, expected) in [
            (
                1,
                Some((
                    RemoteDesktopRect::new(0, 0, 2, 1),
                    vec![1, 1, 1, 1, 2, 2, 2, 2],
                )),
            ),
            (2, None),
        ] {
            let mut update = RemoteDesktopFrameUpdate::new(
                size,
                RemoteDesktopRect::new(0, 0, 1, 1),
                RemoteDesktopFrameFormat::Rgba8,
                vec![1, 1, 1, 1],
            );
            let original = update.clone();
            let incoming = RemoteDesktopFrameUpdate::new(
                size,
                RemoteDesktopRect::new(incoming_x, 0, 1, 1),
                RemoteDesktopFrameFormat::Rgba8,
                vec![2, 2, 2, 2],
            );
            assert_eq!(
                update.merge(&incoming),
                expected.is_some(),
                "x={incoming_x}"
            );
            match expected {
                Some((rect, bytes)) => {
                    assert_eq!(update.rect, rect);
                    assert_eq!(update.bytes, bytes);
                }
                None => assert_eq!(update, original),
            }
        }
    }

    #[test]
    fn cursor_shape_requires_complete_bytes_and_valid_hotspot() {
        let size = RemoteDesktopSize {
            width: 2,
            height: 1,
        };
        let complete =
            RemoteDesktopCursorShape::new(size, 1, 0, RemoteDesktopFrameFormat::Rgba8, vec![0; 8]);
        let short =
            RemoteDesktopCursorShape::new(size, 1, 0, RemoteDesktopFrameFormat::Rgba8, vec![0; 4]);
        let bad_hotspot =
            RemoteDesktopCursorShape::new(size, 2, 0, RemoteDesktopFrameFormat::Rgba8, vec![0; 8]);

        assert!(complete.is_complete());
        assert!(!short.is_complete());
        assert!(!bad_hotspot.is_complete());
    }
}
