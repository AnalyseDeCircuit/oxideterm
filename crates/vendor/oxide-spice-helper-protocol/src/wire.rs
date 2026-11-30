//! Bounded stdio protocol for an application-owned OxideSpice helper process.

use std::fmt;
use std::io::{BufRead, Read, Write};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use zeroize::{Zeroize, Zeroizing};

use crate::{HelperHello, HelperHelloAck, HelperMetadata};

const MAX_JSON_LINE_BYTES: usize = 1024 * 1024;
const MAX_BINARY_PAYLOAD_BYTES: usize = 256 * 1024 * 1024;

/// A transient serialized secret that clears its allocation when ownership ends.
#[derive(Deserialize, Serialize)]
#[serde(transparent)]
pub struct HelperSecret(String);

impl HelperSecret {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    pub fn expose(&self) -> &str {
        &self.0
    }

    pub fn into_inner(mut self) -> String {
        std::mem::take(&mut self.0)
    }
}

impl fmt::Debug for HelperSecret {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("HelperSecret([REDACTED])")
    }
}

impl Drop for HelperSecret {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum HelperEndpoint {
    UnixScanout {
        path: PathBuf,
        receiver: PathBuf,
    },
    ChannelPorts {
        host: String,
        port: u16,
        tls_port: u16,
        secure_channels: Vec<HelperSecureChannel>,
    },
    HttpConnect {
        proxy_host: String,
        proxy_port: u16,
        target: HelperSecret,
        tls_port: u16,
        #[serde(default)]
        https: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        username: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        password: Option<HelperSecret>,
    },
    Tcp {
        host: String,
        port: u16,
    },
    Unix {
        path: PathBuf,
    },
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum HelperTransportSecurity {
    SystemTls {
        server_name: String,
        host_subject: Option<String>,
    },
    TlsSubject {
        host_subject: String,
        #[serde(with = "compact_bytes::base64_bytes_list")]
        root_certificates_der: Vec<Vec<u8>>,
    },
    Plain,
    Tls {
        server_name: String,
        #[serde(with = "compact_bytes::base64_bytes_list")]
        root_certificates_der: Vec<Vec<u8>>,
    },
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum HelperSasl {
    Gssapi {
        hostname: String,
        #[serde(default = "default_sasl_service")]
        service: String,
    },
    Password {
        hostname: String,
        #[serde(default = "default_sasl_service")]
        service: String,
        authentication_id: String,
        authorization_id: Option<String>,
        password: HelperSecret,
        #[serde(default)]
        allow_gssapi: bool,
    },
}

fn default_sasl_service() -> String {
    "spice".to_owned()
}

/// SPICE channel names used by the mixed TCP/TLS endpoint.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum HelperSecureChannel {
    Main,
    Display,
    Inputs,
    Cursor,
    Playback,
    Record,
    Tunnel,
    Smartcard,
    Usbredir,
    Port,
    Webdav,
}
impl From<HelperSecureChannel> for oxide_spice_protocol::ChannelType {
    fn from(value: HelperSecureChannel) -> Self {
        match value {
            HelperSecureChannel::Main => Self::Main,
            HelperSecureChannel::Display => Self::Display,
            HelperSecureChannel::Inputs => Self::Inputs,
            HelperSecureChannel::Cursor => Self::Cursor,
            HelperSecureChannel::Playback => Self::Playback,
            HelperSecureChannel::Record => Self::Record,
            HelperSecureChannel::Tunnel => Self::Tunnel,
            HelperSecureChannel::Smartcard => Self::Smartcard,
            HelperSecureChannel::Usbredir => Self::UsbRedirection,
            HelperSecureChannel::Port => Self::Port,
            HelperSecureChannel::Webdav => Self::WebDav,
        }
    }
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HelperMigrationTarget {
    pub endpoint: HelperEndpoint,
    pub transport_security: HelperTransportSecurity,
    pub ticket: HelperSecret,
}

/// Keep subscriptions copyable while serializing the policy as channel names.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(from = "Vec<HelperSecureChannel>", into = "Vec<HelperSecureChannel>")]
pub struct DisabledChannels(u16);
impl From<Vec<HelperSecureChannel>> for DisabledChannels {
    fn from(channels: Vec<HelperSecureChannel>) -> Self {
        Self(
            channels
                .into_iter()
                .fold(0, |bits, c| bits | (1u16 << (c as u8))),
        )
    }
}
impl From<DisabledChannels> for Vec<HelperSecureChannel> {
    fn from(mask: DisabledChannels) -> Self {
        use HelperSecureChannel::*;
        [
            Main, Display, Inputs, Cursor, Playback, Record, Tunnel, Smartcard, Usbredir, Port,
            Webdav,
        ]
        .into_iter()
        .filter(|&c| mask.0 & (1u16 << (c as u8)) != 0)
        .collect()
    }
}
impl DisabledChannels {
    fn is_empty(&self) -> bool {
        self.0 == 0
    }
}

/// Optional channel families the host will consume on this connection.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct HelperChannelSubscriptions {
    #[serde(skip_serializing_if = "DisabledChannels::is_empty")]
    pub disabled: DisabledChannels,
    pub playback: bool,
    pub record: bool,
    pub usbredir: bool,
    pub smartcard: bool,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HelperConnectOptions {
    pub endpoint: HelperEndpoint,
    pub ticket: HelperSecret,
    #[serde(default = "plain_transport_security")]
    pub transport_security: HelperTransportSecurity,
    pub sasl: Option<HelperSasl>,
    #[serde(default)]
    pub subscriptions: HelperChannelSubscriptions,
    #[serde(default)]
    pub request_migration_tickets: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_clipboard_bytes: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tls_ciphers: Option<String>,
}

/// Guest desktop visual-effect and color-depth settings (`VD_AGENT_DISPLAY_CONFIG`).
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HelperDisplayConfig {
    #[serde(default)]
    pub disable_wallpaper: bool,
    #[serde(default)]
    pub disable_font_smooth: bool,
    #[serde(default)]
    pub disable_animation: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color_depth: Option<u32>,
}

/// Preferred SPICE image compression mode sent on Display channels.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum HelperImageCompression {
    Off,
    AutoGlz,
    AutoLz,
    Quic,
    Glz,
    Lz,
    Lz4,
}

impl From<HelperImageCompression> for oxide_spice_protocol::ImageCompression {
    fn from(value: HelperImageCompression) -> Self {
        match value {
            HelperImageCompression::Off => Self::Off,
            HelperImageCompression::AutoGlz => Self::AutoGlz,
            HelperImageCompression::AutoLz => Self::AutoLz,
            HelperImageCompression::Quic => Self::Quic,
            HelperImageCompression::Glz => Self::Glz,
            HelperImageCompression::Lz => Self::Lz,
            HelperImageCompression::Lz4 => Self::Lz4,
        }
    }
}

/// Preferred SPICE video codec sent in priority order on Display channels.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum HelperVideoCodec {
    Mjpeg,
    Vp8,
    H264,
    Vp9,
    H265,
}

impl From<HelperVideoCodec> for oxide_spice_protocol::VideoCodec {
    fn from(value: HelperVideoCodec) -> Self {
        match value {
            HelperVideoCodec::Mjpeg => Self::Mjpeg,
            HelperVideoCodec::Vp8 => Self::Vp8,
            HelperVideoCodec::H264 => Self::H264,
            HelperVideoCodec::Vp9 => Self::Vp9,
            HelperVideoCodec::H265 => Self::H265,
        }
    }
}

fn plain_transport_security() -> HelperTransportSecurity {
    HelperTransportSecurity::Plain
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HelperUsbDeviceIdentity {
    pub bus_number: u8,
    pub device_address: u8,
    pub vendor_id: u16,
    pub product_id: u16,
}

/// Runtime availability of a native device service on the current host.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(
    tag = "state",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum HelperNativeBackendStatus {
    Available,
    Unavailable { reason: String },
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HelperRect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum HelperPixelFormat {
    Rgba8,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum HelperAudioDataMode {
    Raw,
    Celt051,
    Opus,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum HelperPlaybackStateKind {
    AwaitingMode,
    Stopped,
    Started,
    Closed,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum HelperRecordStateKind {
    Stopped,
    StartRequested,
    Recording,
    Closed,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum HelperPortStateKind {
    AwaitingInit,
    Ready,
    Closed,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum HelperButtonState {
    Pressed,
    Released,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum HelperMouseButton {
    Left,
    Middle,
    Right,
    WheelUp,
    WheelDown,
    Side,
    Extra,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum HelperMouseMode {
    Server,
    Client,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum HelperKeyState {
    Pressed,
    Released,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum HelperClipboardSelection {
    Clipboard,
    Primary,
    Secondary,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum HelperClipboardFormat {
    Utf8Text,
    ImagePng,
    ImageBmp,
    ImageTiff,
    ImageJpeg,
    FileList,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HelperMonitor {
    pub width: u32,
    pub height: u32,
    pub depth: u32,
    pub x: i32,
    pub y: i32,
    pub width_mm: Option<u16>,
    pub height_mm: Option<u16>,
}

#[derive(Deserialize, Serialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum HelperRequest {
    GlDrawDone {
        frame_id: u64,
    },
    MigrationTicket {
        request_id: u64,
        target: Option<HelperMigrationTarget>,
    },
    Hello {
        hello: HelperHello,
    },
    Connect {
        options: HelperConnectOptions,
    },
    PointerPosition {
        x: u32,
        y: u32,
        buttons: u16,
        display_id: u8,
    },
    PointerMotion {
        dx: i32,
        dy: i32,
        buttons: u16,
    },
    MouseButton {
        button: HelperMouseButton,
        state: HelperButtonState,
        buttons: u16,
    },
    KeyCode {
        code: u32,
        state: HelperKeyState,
    },
    Scancodes {
        #[serde(with = "compact_bytes::hex_bytes")]
        bytes: Vec<u8>,
    },
    Modifiers {
        bits: u16,
    },
    ClipboardOffer {
        selection: HelperClipboardSelection,
        formats: Vec<HelperClipboardFormat>,
    },
    ClipboardRelease {
        selection: HelperClipboardSelection,
    },
    ClipboardRequest {
        selection: HelperClipboardSelection,
        format: HelperClipboardFormat,
    },
    ClipboardProvide {
        request_id: u64,
        data: Vec<u8>,
    },
    FileTransferStart {
        transfer_id: u64,
        file_name: String,
        size: u64,
    },
    FileTransferData {
        transfer_id: u64,
        data: Vec<u8>,
    },
    FileTransferFinish {
        transfer_id: u64,
    },
    FileTransferCancel {
        transfer_id: u64,
    },
    PortWrite {
        channel_id: u8,
        data: Vec<u8>,
    },
    PortBreak {
        channel_id: u8,
    },
    MonitorLayout {
        monitors: Vec<HelperMonitor>,
    },
    SyncAgentAudioVolume {
        is_playback: bool,
        muted: bool,
        volumes: Vec<u16>,
    },
    RecordBegin {
        channel_id: u8,
    },
    RecordData {
        channel_id: u8,
        timestamp_ms: u32,
        pcm_s16le: Vec<u8>,
    },
    WatchNativeDevices {
        auto_redirect_filter: Option<String>,
    },
    ListNativeDevices,
    StartWebDav {
        channel_id: u8,
        root: PathBuf,
        read_only: bool,
    },
    StopUsbRedirection {
        channel_id: u8,
    },
    StartUsbRedirection {
        channel_id: u8,
        device: HelperUsbDeviceIdentity,
    },
    StartVirtualCdrom {
        channel_id: u8,
        path: PathBuf,
    },
    StopVirtualCdrom {
        channel_id: u8,
    },
    SetDisplayConfig {
        config: HelperDisplayConfig,
    },
    SetDisplayQuality {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        image_compression: Option<HelperImageCompression>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        video_codecs: Option<Vec<HelperVideoCodec>>,
    },
    SetMaxClipboardBytes {
        bytes: usize,
    },
    StartSoftwareSmartcard {
        channel_id: u8,
        database: PathBuf,
        certificates: [String; 3],
    },
    StartSmartcardRedirection {
        channel_id: u8,
        display_name: String,
    },
    Close,
}

impl fmt::Debug for HelperRequest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MigrationTicket { request_id, .. } => formatter
                .debug_struct("MigrationTicket")
                .field("request_id", request_id)
                .finish_non_exhaustive(),
            Self::Hello { hello } => formatter.debug_tuple("Hello").field(hello).finish(),
            Self::Connect { options } => formatter
                .debug_struct("Connect")
                .field("endpoint", &options.endpoint)
                .field("transport_security", &options.transport_security)
                .field("ticket", &options.ticket)
                .field("sasl", &options.sasl)
                .finish(),
            Self::ClipboardProvide { request_id, data } => formatter
                .debug_struct("ClipboardProvide")
                .field("request_id", request_id)
                .field("data", &format_args!("<{} bytes>", data.len()))
                .finish(),
            Self::FileTransferStart {
                transfer_id,
                file_name,
                size,
            } => formatter
                .debug_struct("FileTransferStart")
                .field("transfer_id", transfer_id)
                .field("file_name", file_name)
                .field("size", size)
                .finish(),
            Self::FileTransferData { transfer_id, data } => formatter
                .debug_struct("FileTransferData")
                .field("transfer_id", transfer_id)
                .field("data", &format_args!("<{} bytes>", data.len()))
                .finish(),
            Self::FileTransferFinish { transfer_id } => formatter
                .debug_struct("FileTransferFinish")
                .field("transfer_id", transfer_id)
                .finish(),
            Self::FileTransferCancel { transfer_id } => formatter
                .debug_struct("FileTransferCancel")
                .field("transfer_id", transfer_id)
                .finish(),
            Self::PortWrite { channel_id, data } => formatter
                .debug_struct("PortWrite")
                .field("channel_id", channel_id)
                .field("data", &format_args!("<{} bytes>", data.len()))
                .finish(),
            Self::PortBreak { channel_id } => formatter
                .debug_struct("PortBreak")
                .field("channel_id", channel_id)
                .finish(),
            Self::RecordData {
                channel_id,
                timestamp_ms,
                pcm_s16le,
            } => formatter
                .debug_struct("RecordData")
                .field("channel_id", channel_id)
                .field("timestamp_ms", timestamp_ms)
                .field("pcm_s16le", &format_args!("<{} bytes>", pcm_s16le.len()))
                .finish(),
            Self::PointerPosition { .. } => formatter.write_str("PointerPosition"),
            Self::PointerMotion { .. } => formatter.write_str("PointerMotion"),
            Self::MouseButton { .. } => formatter.write_str("MouseButton"),
            Self::KeyCode { .. } => formatter.write_str("KeyCode"),
            Self::Scancodes { bytes } => formatter
                .debug_tuple("Scancodes")
                .field(&format_args!("<{} bytes>", bytes.len()))
                .finish(),
            Self::Modifiers { .. } => formatter.write_str("Modifiers"),
            Self::ClipboardOffer { .. } => formatter.write_str("ClipboardOffer"),
            Self::ClipboardRelease { .. } => formatter.write_str("ClipboardRelease"),
            Self::ClipboardRequest { .. } => formatter.write_str("ClipboardRequest"),
            Self::MonitorLayout { monitors } => formatter
                .debug_struct("MonitorLayout")
                .field("monitor_count", &monitors.len())
                .finish(),
            Self::SyncAgentAudioVolume {
                is_playback,
                muted,
                volumes,
            } => formatter
                .debug_struct("SyncAgentAudioVolume")
                .field("is_playback", is_playback)
                .field("muted", muted)
                .field("channel_count", &volumes.len())
                .finish(),
            Self::RecordBegin { channel_id } => formatter
                .debug_struct("RecordBegin")
                .field("channel_id", channel_id)
                .finish(),
            Self::WatchNativeDevices { .. } => formatter.write_str("WatchNativeDevices"),
            Self::GlDrawDone { frame_id } => {
                formatter.debug_tuple("GlDrawDone").field(frame_id).finish()
            }
            Self::ListNativeDevices => formatter.write_str("ListNativeDevices"),
            Self::StartWebDav {
                channel_id,
                root,
                read_only,
            } => formatter
                .debug_struct("StartWebDav")
                .field("channel_id", channel_id)
                .field("root", root)
                .field("read_only", read_only)
                .finish(),
            Self::StopUsbRedirection { channel_id } => formatter
                .debug_tuple("StopUsbRedirection")
                .field(channel_id)
                .finish(),
            Self::StartVirtualCdrom { channel_id, path } => formatter
                .debug_struct("StartVirtualCdrom")
                .field("channel_id", channel_id)
                .field("path", path)
                .finish(),
            Self::StopVirtualCdrom { channel_id } => formatter
                .debug_tuple("StopVirtualCdrom")
                .field(channel_id)
                .finish(),
            Self::SetDisplayConfig { config } => formatter
                .debug_tuple("SetDisplayConfig")
                .field(config)
                .finish(),
            Self::SetDisplayQuality {
                image_compression,
                video_codecs,
            } => formatter
                .debug_struct("SetDisplayQuality")
                .field("image_compression", image_compression)
                .field("video_codecs", video_codecs)
                .finish(),
            Self::SetMaxClipboardBytes { bytes } => formatter
                .debug_tuple("SetMaxClipboardBytes")
                .field(bytes)
                .finish(),
            Self::StartUsbRedirection { channel_id, device } => formatter
                .debug_struct("StartUsbRedirection")
                .field("channel_id", channel_id)
                .field("device", device)
                .finish(),
            Self::StartSoftwareSmartcard { channel_id, .. } => formatter
                .debug_struct("StartSoftwareSmartcard")
                .field("channel_id", channel_id)
                .finish_non_exhaustive(),
            Self::StartSmartcardRedirection {
                channel_id,
                display_name,
            } => formatter
                .debug_struct("StartSmartcardRedirection")
                .field("channel_id", channel_id)
                .field("display_name", display_name)
                .finish(),
            Self::Close => formatter.write_str("Close"),
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum HelperStatus {
    Connecting,
    Connected,
    Closing,
    Disconnected,
    Failed,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum HelperErrorCategory {
    Configuration,
    Network,
    Tls,
    Authentication,
    Protocol,
    Negotiation,
    Unsupported,
    ResourceLimit,
    RemoteDisconnect,
    Cancelled,
    Internal,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HelperChannelCapabilities {
    pub inputs: bool,
    pub raw_scancodes: bool,
    pub cursor: bool,
    pub agent: bool,
    pub playback_channel_ids: Vec<u8>,
    pub record_channel_ids: Vec<u8>,
    pub port_channel_ids: Vec<u8>,
    pub usbredir_channel_ids: Vec<u8>,
    pub smartcard_channel_ids: Vec<u8>,
    pub webdav_channel_ids: Vec<u8>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HelperTopologyMonitor {
    pub id: u32,
    pub surface_id: u32,
    pub width: u32,
    pub height: u32,
    pub x: u32,
    pub y: u32,
    pub flags: u32,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum HelperAgentStateKind {
    Disconnected,
    Negotiating,
    Ready,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum HelperFileTransferState {
    WaitingForGuest,
    Sending,
    AwaitingCompletion,
    Completed,
    Cancelled,
    Failed,
    AgentDisconnected,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum HelperFileTransferFailure {
    RemoteError {
        error_domain: Option<u8>,
        error_code: Option<u32>,
    },
    NotEnoughSpace {
        available_bytes: Option<u64>,
    },
    SessionLocked,
    AgentNotConnected,
    Disabled,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HelperAgentFeatures {
    pub clipboard_by_demand: bool,
    pub clipboard_selection: bool,
    pub clipboard_grab_serial: bool,
    pub monitor_config: bool,
    pub sparse_monitors: bool,
    pub monitor_positions: bool,
    pub monitor_physical_size: bool,
    pub file_transfer_disabled: bool,
    pub file_transfer_detailed_errors: bool,
    pub audio_volume_sync: bool,
    pub graphics_device_info: bool,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HelperGraphicsDevice {
    pub channel_id: u32,
    pub monitor_id: u32,
    pub device_display_id: u32,
    pub device_address: String,
}

#[derive(Deserialize, Serialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum HelperEvent {
    MigrationTicketRequired {
        request_id: u64,
        host: String,
        port: u16,
        tls_port: u16,
        host_subject: Option<String>,
    },
    HelloAck {
        acknowledgement: HelperHelloAck,
    },
    Status {
        status: HelperStatus,
        message: Option<String>,
    },
    Connected {
        session_id: u32,
        capabilities: HelperChannelCapabilities,
    },
    ServerIdentity {
        name: Option<String>,
        uuid: Option<[u8; 16]>,
    },
    MouseMode {
        mode: HelperMouseMode,
    },
    KeyboardModifiers {
        bits: u16,
    },
    Topology {
        connection_generation: u64,
        graphics_epoch: u64,
        display_channel_id: u8,
        maximum_allowed: u16,
        monitors: Vec<HelperTopologyMonitor>,
    },
    Frame {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        multimedia_time: Option<u32>,
        connection_generation: u64,
        graphics_epoch: u64,
        display_channel_id: u8,
        surface_id: u32,
        surface_width: u32,
        surface_height: u32,
        rect: HelperRect,
        full_refresh: bool,
        format: HelperPixelFormat,
        pixels: Vec<u8>,
    },
    Cursor {
        connection_generation: u64,
        cursor_epoch: u64,
        channel_id: u8,
        x: i32,
        y: i32,
        visible: bool,
        width: u16,
        height: u16,
        hot_spot_x: u16,
        hot_spot_y: u16,
        shape_id: Option<u64>,
        rgba: Vec<u8>,
    },
    ClipboardOffer {
        selection: HelperClipboardSelection,
        revision: u64,
        formats: Vec<HelperClipboardFormat>,
    },
    ClipboardRequest {
        request_id: u64,
        selection: HelperClipboardSelection,
        format: HelperClipboardFormat,
    },
    ClipboardData {
        selection: HelperClipboardSelection,
        format: HelperClipboardFormat,
        data: Vec<u8>,
    },
    PlaybackData {
        channel_id: u8,
        stream_generation: u64,
        sequence: u64,
        timestamp_ms: u32,
        channels: u32,
        sample_rate_hz: u32,
        discontinuity: bool,
        pcm_s16le: Vec<u8>,
    },
    PlaybackState {
        connection_generation: u64,
        channel_id: u8,
        stream_generation: Option<u64>,
        state: HelperPlaybackStateKind,
        mode_timestamp_ms: Option<u32>,
        start_timestamp_ms: Option<u32>,
        channels: Option<u32>,
        sample_rate_hz: Option<u32>,
    },
    PlaybackSettings {
        channel_id: u8,
        volumes: Vec<u16>,
        muted: bool,
        latency_ms: Option<u32>,
    },
    RecordState {
        connection_generation: u64,
        channel_id: u8,
        stream_generation: u64,
        state: HelperRecordStateKind,
        start_timestamp_ms: Option<u32>,
        mode: Option<HelperAudioDataMode>,
        channels: Option<u32>,
        sample_rate_hz: Option<u32>,
    },
    RecordSettings {
        channel_id: u8,
        volumes: Vec<u16>,
        muted: bool,
    },
    PortState {
        connection_generation: u64,
        channel_id: u8,
        state: HelperPortStateKind,
        name: Option<String>,
        opened: bool,
    },
    PortData {
        channel_id: u8,
        discontinuity: bool,
        data: Vec<u8>,
    },
    PortBreak {
        channel_id: u8,
    },
    NativeDevices {
        usb_devices: Vec<HelperUsbDeviceIdentity>,
        usb_status: HelperNativeBackendStatus,
        smartcard_readers: Vec<String>,
        smartcard_status: HelperNativeBackendStatus,
    },
    AgentState {
        connection_generation: u64,
        agent_generation: u64,
        state: HelperAgentStateKind,
        reason: Option<u32>,
        features: Option<HelperAgentFeatures>,
    },
    AgentAudioVolume {
        connection_generation: u64,
        agent_generation: u64,
        is_playback: bool,
        muted: bool,
        volumes: Vec<u16>,
    },
    AgentAudioVolumeReset,
    AgentGraphicsDevices {
        connection_generation: u64,
        agent_generation: u64,
        displays: Vec<HelperGraphicsDevice>,
    },
    AgentGraphicsDevicesReset,
    FileTransferState {
        transfer_id: u64,
        state: HelperFileTransferState,
        accepted_bytes: u64,
        failure: Option<HelperFileTransferFailure>,
    },
    Error {
        category: HelperErrorCategory,
        message: String,
    },
}

#[derive(Deserialize, Serialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
enum BinaryRequestHeader {
    #[serde(rename = "clipboardProvideBinary")]
    ClipboardProvide { request_id: u64, payload_len: usize },
    #[serde(rename = "recordDataBinary")]
    RecordData {
        channel_id: u8,
        timestamp_ms: u32,
        payload_len: usize,
    },
    #[serde(rename = "fileTransferDataBinary")]
    FileTransferData {
        transfer_id: u64,
        payload_len: usize,
    },
    #[serde(rename = "portWriteBinary")]
    PortWrite { channel_id: u8, payload_len: usize },
}

#[derive(Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
enum InitialRequest {
    Hello { hello: HelperHello },
}

#[derive(Deserialize, Serialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
enum BinaryEventHeader {
    #[serde(rename = "frameBinary")]
    Frame {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        multimedia_time: Option<u32>,
        connection_generation: u64,
        graphics_epoch: u64,
        display_channel_id: u8,
        surface_id: u32,
        surface_width: u32,
        surface_height: u32,
        rect: HelperRect,
        full_refresh: bool,
        format: HelperPixelFormat,
        payload_len: usize,
    },
    #[serde(rename = "cursorBinary")]
    Cursor {
        connection_generation: u64,
        cursor_epoch: u64,
        channel_id: u8,
        x: i32,
        y: i32,
        visible: bool,
        width: u16,
        height: u16,
        hot_spot_x: u16,
        hot_spot_y: u16,
        shape_id: Option<u64>,
        payload_len: usize,
    },
    #[serde(rename = "clipboardDataBinary")]
    ClipboardData {
        selection: HelperClipboardSelection,
        format: HelperClipboardFormat,
        payload_len: usize,
    },
    #[serde(rename = "playbackDataBinary")]
    PlaybackData {
        channel_id: u8,
        stream_generation: u64,
        sequence: u64,
        timestamp_ms: u32,
        channels: u32,
        sample_rate_hz: u32,
        discontinuity: bool,
        payload_len: usize,
    },
    #[serde(rename = "portDataBinary")]
    PortData {
        channel_id: u8,
        discontinuity: bool,
        payload_len: usize,
    },
}

#[derive(Debug, thiserror::Error)]
pub enum HelperIpcError {
    #[error("helper IPC I/O failed: {0}")]
    Io(#[from] std::io::Error),
    #[error("helper IPC JSON failed: {0}")]
    Json(#[from] serde_json::Error),
    #[error("helper IPC line exceeds {MAX_JSON_LINE_BYTES} bytes")]
    LineTooLarge,
    #[error("helper IPC line is not UTF-8")]
    InvalidUtf8,
    #[error("the first helper IPC request must be Hello")]
    ExpectedHello,
    #[error("helper IPC binary payload exceeds {MAX_BINARY_PAYLOAD_BYTES} bytes")]
    BinaryPayloadTooLarge,
    #[error("helper IPC binary payload does not match its metadata")]
    InvalidBinaryPayload,
    #[error("Agent file-transfer chunk exceeds the SPICE chunk bound")]
    FileTransferChunkTooLarge,
    #[error("Port payload exceeds the SPICE payload bound")]
    PortPayloadTooLarge,
}

/// Reads only the credential-free Hello shape used before the version gate opens.
pub fn read_initial_hello(
    reader: &mut impl BufRead,
) -> Result<Option<HelperHello>, HelperIpcError> {
    let Some(line) = read_bounded_line(reader)? else {
        return Ok(None);
    };
    let request =
        serde_json::from_str::<InitialRequest>(&line).map_err(|_| HelperIpcError::ExpectedHello)?;
    Ok(Some(match request {
        InitialRequest::Hello { hello } => hello,
    }))
}

/// Peeks at the leading `"type"` discriminator emitted by canonical JSON writers
/// so control and binary lines are deserialized in a single pass. Returns `None`
/// for non-canonical key orderings or leading whitespace, which fall back cleanly.
fn fast_is_binary_type(line: &str) -> Option<bool> {
    let rest = line.strip_prefix("{\"type\":\"")?;
    let end = rest.find('"')?;
    Some(rest[..end].ends_with("Binary"))
}

pub fn read_request(reader: &mut impl BufRead) -> Result<Option<HelperRequest>, HelperIpcError> {
    let Some(line) = read_bounded_line_secret(reader)? else {
        return Ok(None);
    };
    let binary_header = match fast_is_binary_type(&line) {
        Some(true) => Some(serde_json::from_str::<BinaryRequestHeader>(&line)?),
        Some(false) => None,
        None => serde_json::from_str::<BinaryRequestHeader>(&line).ok(),
    };
    if let Some(header) = binary_header {
        let payload_len = match header {
            BinaryRequestHeader::ClipboardProvide { payload_len, .. }
            | BinaryRequestHeader::RecordData { payload_len, .. }
            | BinaryRequestHeader::FileTransferData { payload_len, .. }
            | BinaryRequestHeader::PortWrite { payload_len, .. } => payload_len,
        };
        if matches!(header, BinaryRequestHeader::FileTransferData { .. })
            && payload_len > oxide_spice_protocol::MAX_AGENT_FILE_CHUNK_BYTES
        {
            return Err(HelperIpcError::FileTransferChunkTooLarge);
        }
        if matches!(header, BinaryRequestHeader::PortWrite { .. })
            && payload_len > oxide_spice_protocol::MAX_PORT_DATA_BYTES
        {
            return Err(HelperIpcError::PortPayloadTooLarge);
        }
        let payload = read_payload(reader, payload_len)?;
        return Ok(Some(match header {
            BinaryRequestHeader::ClipboardProvide { request_id, .. } => {
                HelperRequest::ClipboardProvide {
                    request_id,
                    data: payload,
                }
            }
            BinaryRequestHeader::RecordData {
                channel_id,
                timestamp_ms,
                ..
            } => HelperRequest::RecordData {
                channel_id,
                timestamp_ms,
                pcm_s16le: payload,
            },
            BinaryRequestHeader::FileTransferData { transfer_id, .. } => {
                HelperRequest::FileTransferData {
                    transfer_id,
                    data: payload,
                }
            }
            BinaryRequestHeader::PortWrite { channel_id, .. } => HelperRequest::PortWrite {
                channel_id,
                data: payload,
            },
        }));
    }
    Ok(Some(serde_json::from_str(&line)?))
}

/// The default writer remains byte-compatible with v0.1.4.
pub fn write_request(
    writer: &mut impl Write,
    request: &HelperRequest,
) -> Result<(), HelperIpcError> {
    write_request_with_encoding(writer, request, crate::WireEncoding::Legacy)
}
pub fn write_request_with_encoding(
    writer: &mut impl Write,
    request: &HelperRequest,
    encoding: crate::WireEncoding,
) -> Result<(), HelperIpcError> {
    match request {
        HelperRequest::ClipboardProvide { request_id, data } => write_binary(
            writer,
            &BinaryRequestHeader::ClipboardProvide {
                request_id: *request_id,
                payload_len: data.len(),
            },
            data,
        ),
        HelperRequest::RecordData {
            channel_id,
            timestamp_ms,
            pcm_s16le,
        } => write_binary(
            writer,
            &BinaryRequestHeader::RecordData {
                channel_id: *channel_id,
                timestamp_ms: *timestamp_ms,
                payload_len: pcm_s16le.len(),
            },
            pcm_s16le,
        ),
        HelperRequest::FileTransferData { transfer_id, data } => {
            if data.len() > oxide_spice_protocol::MAX_AGENT_FILE_CHUNK_BYTES {
                return Err(HelperIpcError::FileTransferChunkTooLarge);
            }
            write_binary(
                writer,
                &BinaryRequestHeader::FileTransferData {
                    transfer_id: *transfer_id,
                    payload_len: data.len(),
                },
                data,
            )
        }
        HelperRequest::PortWrite { channel_id, data } => {
            if data.len() > oxide_spice_protocol::MAX_PORT_DATA_BYTES {
                return Err(HelperIpcError::PortPayloadTooLarge);
            }
            write_binary(
                writer,
                &BinaryRequestHeader::PortWrite {
                    channel_id: *channel_id,
                    payload_len: data.len(),
                },
                data,
            )
        }
        HelperRequest::Connect { .. } | HelperRequest::MigrationTicket { .. } => {
            write_secret_json_line(writer, request, encoding)
        }
        HelperRequest::Scancodes { .. } if encoding == crate::WireEncoding::Compact => {
            write_encoded_line(writer, &mut compact_bytes::encode(request, encoding)?)
        }
        _ => write_json_line(writer, request),
    }
}

pub fn write_event(writer: &mut impl Write, event: &HelperEvent) -> Result<(), HelperIpcError> {
    match event {
        HelperEvent::Frame {
            multimedia_time,
            connection_generation,
            graphics_epoch,
            display_channel_id,
            surface_id,
            surface_width,
            surface_height,
            rect,
            full_refresh,
            format,
            pixels,
        } => write_binary(
            writer,
            &BinaryEventHeader::Frame {
                multimedia_time: *multimedia_time,
                connection_generation: *connection_generation,
                graphics_epoch: *graphics_epoch,
                display_channel_id: *display_channel_id,
                surface_id: *surface_id,
                surface_width: *surface_width,
                surface_height: *surface_height,
                rect: *rect,
                full_refresh: *full_refresh,
                format: *format,
                payload_len: pixels.len(),
            },
            pixels,
        ),
        HelperEvent::Cursor {
            connection_generation,
            cursor_epoch,
            channel_id,
            x,
            y,
            visible,
            width,
            height,
            hot_spot_x,
            hot_spot_y,
            shape_id,
            rgba,
        } if !rgba.is_empty() => write_binary(
            writer,
            &BinaryEventHeader::Cursor {
                connection_generation: *connection_generation,
                cursor_epoch: *cursor_epoch,
                channel_id: *channel_id,
                x: *x,
                y: *y,
                visible: *visible,
                width: *width,
                height: *height,
                hot_spot_x: *hot_spot_x,
                hot_spot_y: *hot_spot_y,
                shape_id: *shape_id,
                payload_len: rgba.len(),
            },
            rgba,
        ),
        HelperEvent::ClipboardData {
            selection,
            format,
            data,
        } => write_binary(
            writer,
            &BinaryEventHeader::ClipboardData {
                selection: *selection,
                format: *format,
                payload_len: data.len(),
            },
            data,
        ),
        HelperEvent::PlaybackData {
            channel_id,
            stream_generation,
            sequence,
            timestamp_ms,
            channels,
            sample_rate_hz,
            discontinuity,
            pcm_s16le,
        } => write_binary(
            writer,
            &BinaryEventHeader::PlaybackData {
                channel_id: *channel_id,
                stream_generation: *stream_generation,
                sequence: *sequence,
                timestamp_ms: *timestamp_ms,
                channels: *channels,
                sample_rate_hz: *sample_rate_hz,
                discontinuity: *discontinuity,
                payload_len: pcm_s16le.len(),
            },
            pcm_s16le,
        ),
        HelperEvent::PortData {
            channel_id,
            discontinuity,
            data,
        } => write_binary(
            writer,
            &BinaryEventHeader::PortData {
                channel_id: *channel_id,
                discontinuity: *discontinuity,
                payload_len: data.len(),
            },
            data,
        ),
        _ => write_json_line(writer, event),
    }
}

pub fn read_event(reader: &mut impl BufRead) -> Result<Option<HelperEvent>, HelperIpcError> {
    let Some(line) = read_bounded_line(reader)? else {
        return Ok(None);
    };
    let header = match fast_is_binary_type(&line) {
        Some(true) => serde_json::from_str::<BinaryEventHeader>(&line)?,
        Some(false) => return Ok(Some(serde_json::from_str(&line)?)),
        None => match serde_json::from_str::<BinaryEventHeader>(&line) {
            Ok(header) => header,
            Err(_) => return Ok(Some(serde_json::from_str(&line)?)),
        },
    };
    let payload_len = match &header {
        BinaryEventHeader::Frame { payload_len, .. }
        | BinaryEventHeader::Cursor { payload_len, .. }
        | BinaryEventHeader::ClipboardData { payload_len, .. }
        | BinaryEventHeader::PlaybackData { payload_len, .. }
        | BinaryEventHeader::PortData { payload_len, .. } => *payload_len,
    };
    let payload = read_payload(reader, payload_len)?;
    Ok(Some(match header {
        BinaryEventHeader::Frame {
            multimedia_time,
            connection_generation,
            graphics_epoch,
            display_channel_id,
            surface_id,
            surface_width,
            surface_height,
            rect,
            full_refresh,
            format,
            ..
        } => {
            let expected = checked_rgba_bytes(rect.width, rect.height)?;
            if payload.len() != expected {
                return Err(HelperIpcError::InvalidBinaryPayload);
            }
            HelperEvent::Frame {
                multimedia_time,
                connection_generation,
                graphics_epoch,
                display_channel_id,
                surface_id,
                surface_width,
                surface_height,
                rect,
                full_refresh,
                format,
                pixels: payload,
            }
        }
        BinaryEventHeader::Cursor {
            connection_generation,
            cursor_epoch,
            channel_id,
            x,
            y,
            visible,
            width,
            height,
            hot_spot_x,
            hot_spot_y,
            shape_id,
            ..
        } => {
            let expected = checked_rgba_bytes(u32::from(width), u32::from(height))?;
            if payload.len() != expected {
                return Err(HelperIpcError::InvalidBinaryPayload);
            }
            HelperEvent::Cursor {
                connection_generation,
                cursor_epoch,
                channel_id,
                x,
                y,
                visible,
                width,
                height,
                hot_spot_x,
                hot_spot_y,
                shape_id,
                rgba: payload,
            }
        }
        BinaryEventHeader::ClipboardData {
            selection, format, ..
        } => HelperEvent::ClipboardData {
            selection,
            format,
            data: payload,
        },
        BinaryEventHeader::PlaybackData {
            channel_id,
            stream_generation,
            sequence,
            timestamp_ms,
            channels,
            sample_rate_hz,
            discontinuity,
            ..
        } => {
            let frame_bytes = usize::try_from(channels)
                .ok()
                .and_then(|channels| channels.checked_mul(2))
                .filter(|frame_bytes| *frame_bytes != 0)
                .ok_or(HelperIpcError::InvalidBinaryPayload)?;
            if !payload.len().is_multiple_of(frame_bytes) {
                return Err(HelperIpcError::InvalidBinaryPayload);
            }
            HelperEvent::PlaybackData {
                channel_id,
                stream_generation,
                sequence,
                timestamp_ms,
                channels,
                sample_rate_hz,
                discontinuity,
                pcm_s16le: payload,
            }
        }
        BinaryEventHeader::PortData {
            channel_id,
            discontinuity,
            ..
        } => {
            if payload.len() > oxide_spice_protocol::MAX_PORT_DATA_BYTES {
                return Err(HelperIpcError::PortPayloadTooLarge);
            }
            HelperEvent::PortData {
                channel_id,
                discontinuity,
                data: payload,
            }
        }
    }))
}

/// Writes one newline-terminated helper metadata document.
pub fn write_metadata(
    writer: &mut impl Write,
    metadata: &HelperMetadata,
) -> Result<(), HelperIpcError> {
    write_json_line(writer, metadata)
}

/// Reads one bounded helper metadata document.
pub fn read_metadata(reader: &mut impl BufRead) -> Result<Option<HelperMetadata>, HelperIpcError> {
    let Some(line) = read_bounded_line(reader)? else {
        return Ok(None);
    };
    Ok(Some(serde_json::from_str(&line)?))
}

fn read_bounded_line(reader: &mut impl BufRead) -> Result<Option<String>, HelperIpcError> {
    let mut bytes = Vec::new();
    loop {
        let available = reader.fill_buf()?;
        if available.is_empty() {
            if bytes.is_empty() {
                return Ok(None);
            }
            break;
        }
        let consumed = available
            .iter()
            .position(|byte| *byte == b'\n')
            .map_or(available.len(), |index| index + 1);
        if bytes.len().saturating_add(consumed) > MAX_JSON_LINE_BYTES {
            return Err(HelperIpcError::LineTooLarge);
        }
        bytes.extend_from_slice(&available[..consumed]);
        let complete = available.get(consumed.wrapping_sub(1)) == Some(&b'\n');
        reader.consume(consumed);
        if complete {
            break;
        }
    }
    while matches!(bytes.last(), Some(b'\r' | b'\n')) {
        bytes.pop();
    }
    String::from_utf8(bytes)
        .map(Some)
        .map_err(|_| HelperIpcError::InvalidUtf8)
}

fn read_bounded_line_secret(
    reader: &mut impl BufRead,
) -> Result<Option<Zeroizing<String>>, HelperIpcError> {
    let mut bytes = Zeroizing::new(Vec::new());
    loop {
        let available = reader.fill_buf()?;
        if available.is_empty() {
            if bytes.is_empty() {
                return Ok(None);
            }
            break;
        }
        let consumed = available
            .iter()
            .position(|byte| *byte == b'\n')
            .map_or(available.len(), |index| index + 1);
        if bytes.len().saturating_add(consumed) > MAX_JSON_LINE_BYTES {
            return Err(HelperIpcError::LineTooLarge);
        }
        bytes.extend_from_slice(&available[..consumed]);
        let complete = available.get(consumed.wrapping_sub(1)) == Some(&b'\n');
        reader.consume(consumed);
        if complete {
            break;
        }
    }
    while matches!(bytes.last(), Some(b'\r' | b'\n')) {
        bytes.pop();
    }
    String::from_utf8(std::mem::take(&mut *bytes))
        .map(|line| Some(Zeroizing::new(line)))
        .map_err(|_| HelperIpcError::InvalidUtf8)
}

fn read_payload(reader: &mut impl Read, payload_len: usize) -> Result<Vec<u8>, HelperIpcError> {
    validate_payload_len(payload_len)?;
    let mut payload = vec![0; payload_len];
    reader.read_exact(&mut payload)?;
    Ok(payload)
}

fn write_json_line(writer: &mut impl Write, value: &impl Serialize) -> Result<(), HelperIpcError> {
    write_encoded_line(writer, &mut serde_json::to_vec(value)?)
}
fn write_encoded_line(writer: &mut impl Write, line: &mut Vec<u8>) -> Result<(), HelperIpcError> {
    if line.len() >= MAX_JSON_LINE_BYTES {
        return Err(HelperIpcError::LineTooLarge);
    }
    line.push(b'\n');
    writer.write_all(line)?;
    writer.flush()?;
    Ok(())
}

fn write_secret_json_line(
    writer: &mut impl Write,
    value: &impl Serialize,
    encoding: crate::WireEncoding,
) -> Result<(), HelperIpcError> {
    write_encoded_line(
        writer,
        &mut Zeroizing::new(compact_bytes::encode(value, encoding)?),
    )
}

fn write_binary(
    writer: &mut impl Write,
    header: &impl Serialize,
    payload: &[u8],
) -> Result<(), HelperIpcError> {
    validate_payload_len(payload.len())?;
    let mut line = serde_json::to_vec(header)?;
    if line.len() >= MAX_JSON_LINE_BYTES {
        return Err(HelperIpcError::LineTooLarge);
    }
    line.push(b'\n');
    writer.write_all(&line)?;
    writer.write_all(payload)?;
    writer.flush()?;
    Ok(())
}

mod compact_bytes {
    use crate::WireEncoding;
    use serde::Serialize;
    use std::cell::Cell;
    thread_local! { static ENCODING:Cell<WireEncoding>=const {Cell::new(WireEncoding::Legacy)}; }
    // Serde field adapters do not receive session state. Scope it to encoding a built-in
    // request into memory; the caller's writer runs after the previous mode is restored.
    pub(super) fn encode(
        value: &impl Serialize,
        mode: WireEncoding,
    ) -> serde_json::Result<Vec<u8>> {
        ENCODING.with(|cell| {
            struct Restore<'a>(&'a Cell<WireEncoding>, WireEncoding);
            impl Drop for Restore<'_> {
                fn drop(&mut self) {
                    self.0.set(self.1);
                }
            }
            let _restore = Restore(cell, cell.replace(mode));
            serde_json::to_vec(value)
        })
    }
    use serde::de::{self, SeqAccess, Visitor};
    use serde::{Deserializer, Serializer};
    use std::fmt;

    pub mod hex_bytes {
        use super::*;

        pub fn serialize<S: Serializer>(bytes: &[u8], serializer: S) -> Result<S::Ok, S::Error> {
            if ENCODING.get() == WireEncoding::Legacy {
                return bytes.serialize(serializer);
            }
            const HEX: &[u8; 16] = b"0123456789abcdef";
            let mut encoded = String::with_capacity(bytes.len() * 2);
            for &b in bytes {
                encoded.push(HEX[(b >> 4) as usize] as char);
                encoded.push(HEX[(b & 0x0f) as usize] as char);
            }
            serializer.serialize_str(&encoded)
        }

        pub fn deserialize<'de, D: Deserializer<'de>>(
            deserializer: D,
        ) -> Result<Vec<u8>, D::Error> {
            struct HexOrSeq;

            impl<'de> Visitor<'de> for HexOrSeq {
                type Value = Vec<u8>;

                fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                    formatter.write_str("a hex string or byte array")
                }

                fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
                    if !v.len().is_multiple_of(2) {
                        return Err(E::custom("odd-length hex byte string"));
                    }
                    let mut out = Vec::with_capacity(v.len() / 2);
                    for pair in v.as_bytes().chunks_exact(2) {
                        let hi =
                            decode_nibble(pair[0]).ok_or_else(|| E::custom("invalid hex digit"))?;
                        let lo =
                            decode_nibble(pair[1]).ok_or_else(|| E::custom("invalid hex digit"))?;
                        out.push((hi << 4) | lo);
                    }
                    Ok(out)
                }

                fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                    let mut out = Vec::new();
                    while let Some(b) = seq.next_element::<u8>()? {
                        out.push(b);
                    }
                    Ok(out)
                }
            }

            deserializer.deserialize_any(HexOrSeq)
        }

        fn decode_nibble(byte: u8) -> Option<u8> {
            match byte {
                b'0'..=b'9' => Some(byte - b'0'),
                b'a'..=b'f' => Some(byte - b'a' + 10),
                b'A'..=b'F' => Some(byte - b'A' + 10),
                _ => None,
            }
        }
    }

    pub mod base64_bytes_list {
        use super::*;
        use serde::ser::SerializeSeq;

        pub fn serialize<S: Serializer>(
            items: &[Vec<u8>],
            serializer: S,
        ) -> Result<S::Ok, S::Error> {
            if ENCODING.get() == WireEncoding::Legacy {
                return items.serialize(serializer);
            }
            let mut seq = serializer.serialize_seq(Some(items.len()))?;
            for item in items {
                seq.serialize_element(&encode_base64(item))?;
            }
            seq.end()
        }

        pub fn deserialize<'de, D: Deserializer<'de>>(
            deserializer: D,
        ) -> Result<Vec<Vec<u8>>, D::Error> {
            struct Base64OrBytes(Vec<u8>);

            impl<'de> serde::Deserialize<'de> for Base64OrBytes {
                fn deserialize<D2: Deserializer<'de>>(d: D2) -> Result<Self, D2::Error> {
                    struct ItemVisitor;

                    impl<'de> Visitor<'de> for ItemVisitor {
                        type Value = Base64OrBytes;

                        fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                            formatter.write_str("a base64 string or byte array")
                        }

                        fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
                            decode_base64(v).map(Base64OrBytes).map_err(E::custom)
                        }

                        fn visit_seq<A: SeqAccess<'de>>(
                            self,
                            mut seq: A,
                        ) -> Result<Self::Value, A::Error> {
                            let mut out = Vec::new();
                            while let Some(b) = seq.next_element::<u8>()? {
                                out.push(b);
                            }
                            Ok(Base64OrBytes(out))
                        }
                    }

                    d.deserialize_any(ItemVisitor)
                }
            }

            let items = <Vec<Base64OrBytes> as serde::Deserialize>::deserialize(deserializer)?;
            Ok(items.into_iter().map(|item| item.0).collect())
        }

        fn encode_base64(input: &[u8]) -> String {
            const TABLE: &[u8; 64] =
                b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
            let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
            for chunk in input.chunks(3) {
                let b0 = u32::from(chunk[0]);
                let b1 = if chunk.len() > 1 {
                    u32::from(chunk[1])
                } else {
                    0
                };
                let b2 = if chunk.len() > 2 {
                    u32::from(chunk[2])
                } else {
                    0
                };
                let triple = (b0 << 16) | (b1 << 8) | b2;
                out.push(TABLE[((triple >> 18) & 0x3f) as usize] as char);
                out.push(TABLE[((triple >> 12) & 0x3f) as usize] as char);
                if chunk.len() > 1 {
                    out.push(TABLE[((triple >> 6) & 0x3f) as usize] as char);
                } else {
                    out.push('=');
                }
                if chunk.len() > 2 {
                    out.push(TABLE[(triple & 0x3f) as usize] as char);
                } else {
                    out.push('=');
                }
            }
            out
        }

        fn decode_base64(input: &str) -> Result<Vec<u8>, &'static str> {
            let bytes = input.as_bytes();
            if !bytes.len().is_multiple_of(4) {
                return Err("invalid base64 length");
            }
            let mut out = Vec::with_capacity((bytes.len() / 4) * 3);
            for (chunk_idx, chunk) in bytes.chunks_exact(4).enumerate() {
                let is_last = (chunk_idx + 1) * 4 == bytes.len();
                let a = decode_b64_char(chunk[0]).ok_or("invalid base64 digit")?;
                let b = decode_b64_char(chunk[1]).ok_or("invalid base64 digit")?;
                let pad_c = chunk[2] == b'=';
                let pad_d = chunk[3] == b'=';
                if (pad_c || pad_d) && !is_last {
                    return Err("unexpected base64 padding");
                }
                if pad_c && !pad_d {
                    return Err("malformed base64 padding");
                }
                let c = if pad_c {
                    0
                } else {
                    decode_b64_char(chunk[2]).ok_or("invalid base64 digit")?
                };
                let d = if pad_d {
                    0
                } else {
                    decode_b64_char(chunk[3]).ok_or("invalid base64 digit")?
                };
                out.push((a << 2) | (b >> 4));
                if !pad_c {
                    out.push((b << 4) | (c >> 2));
                }
                if !pad_d {
                    out.push((c << 6) | d);
                }
            }
            Ok(out)
        }

        fn decode_b64_char(b: u8) -> Option<u8> {
            match b {
                b'A'..=b'Z' => Some(b - b'A'),
                b'a'..=b'z' => Some(b - b'a' + 26),
                b'0'..=b'9' => Some(b - b'0' + 52),
                b'+' => Some(62),
                b'/' => Some(63),
                _ => None,
            }
        }
    }
}

fn validate_payload_len(payload_len: usize) -> Result<(), HelperIpcError> {
    if payload_len > MAX_BINARY_PAYLOAD_BYTES {
        Err(HelperIpcError::BinaryPayloadTooLarge)
    } else {
        Ok(())
    }
}

fn checked_rgba_bytes(width: u32, height: u32) -> Result<usize, HelperIpcError> {
    usize::try_from(width)
        .ok()
        .and_then(|width| width.checked_mul(usize::try_from(height).ok()?))
        .and_then(|pixels| pixels.checked_mul(4))
        .ok_or(HelperIpcError::InvalidBinaryPayload)
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    #[test]
    fn binary_clipboard_request_round_trips_without_json_expansion() {
        let request = HelperRequest::ClipboardProvide {
            request_id: 7,
            data: vec![0, 1, 2, 255],
        };
        let mut wire = Vec::new();
        write_request(&mut wire, &request).expect("encode binary request");
        assert!(!wire.windows(9).any(|window| window == b"[0,1,2,2"));
        let decoded = read_request(&mut Cursor::new(wire))
            .expect("decode binary request")
            .expect("request exists");
        let HelperRequest::ClipboardProvide { request_id, data } = decoded else {
            panic!("unexpected request type");
        };
        assert_eq!(request_id, 7);
        assert_eq!(data, [0, 1, 2, 255]);
    }

    #[test]
    fn connect_debug_redacts_ticket_and_sasl_password() {
        let request = HelperRequest::Connect {
            options: HelperConnectOptions {
                endpoint: HelperEndpoint::Tcp {
                    host: "example.test".to_owned(),
                    port: 5900,
                },
                ticket: HelperSecret::new("ticket-secret"),
                request_migration_tickets: false,
                subscriptions: Default::default(),
                max_clipboard_bytes: None,
                tls_ciphers: None,
                transport_security: HelperTransportSecurity::Plain,
                sasl: Some(HelperSasl::Password {
                    hostname: "example.test".to_owned(),
                    service: "spice".to_owned(),
                    authentication_id: "user".to_owned(),
                    authorization_id: None,
                    password: HelperSecret::new("sasl-secret"),
                    allow_gssapi: false,
                }),
            },
        };
        let debug = format!("{request:?}");
        assert!(!debug.contains("ticket-secret"));
        assert!(!debug.contains("sasl-secret"));
    }

    #[test]
    fn binary_frame_event_round_trips_with_exact_region_size() {
        let event = HelperEvent::Frame {
            multimedia_time: Some(42),
            connection_generation: 1,
            graphics_epoch: 2,
            display_channel_id: 0,
            surface_id: 7,
            surface_width: 4,
            surface_height: 3,
            rect: HelperRect {
                x: 1,
                y: 1,
                width: 2,
                height: 1,
            },
            full_refresh: false,
            format: HelperPixelFormat::Rgba8,
            pixels: vec![1, 2, 3, 4, 5, 6, 7, 8],
        };
        let mut wire = Vec::new();
        write_event(&mut wire, &event).expect("encode frame event");
        let decoded = read_event(&mut Cursor::new(wire))
            .expect("decode frame event")
            .expect("event exists");
        let HelperEvent::Frame {
            rect,
            pixels,
            multimedia_time,
            ..
        } = decoded
        else {
            panic!("unexpected event type");
        };
        assert_eq!(rect.width, 2);
        assert_eq!(multimedia_time, Some(42));
        assert_eq!(pixels, [1, 2, 3, 4, 5, 6, 7, 8]);
    }

    #[test]
    fn file_transfer_binary_chunk_enforces_protocol_bound() {
        let request = HelperRequest::FileTransferData {
            transfer_id: 9,
            data: vec![0; oxide_spice_protocol::MAX_AGENT_FILE_CHUNK_BYTES + 1],
        };
        let error = write_request(&mut Vec::new(), &request).expect_err("reject oversized chunk");
        assert!(matches!(error, HelperIpcError::FileTransferChunkTooLarge));
    }

    #[test]
    fn scancodes_and_tls_roots_serialize_compactly_and_accept_legacy_arrays() {
        let scancodes = HelperRequest::Scancodes {
            bytes: vec![0xe0, 0x48, 0xe0, 0xc8],
        };
        let mut wire = Vec::new();
        write_request(&mut wire, &scancodes).unwrap();
        assert_eq!(
            wire,
            br#"{"type":"scancodes","bytes":[224,72,224,200]}
"#
        );
        wire.clear();
        write_request_with_encoding(&mut wire, &scancodes, crate::WireEncoding::Compact).unwrap();
        let text = std::str::from_utf8(&wire).expect("utf-8 json");
        assert!(text.contains("\"bytes\":\"e048e0c8\""), "got {text}");
        let decoded = read_request(&mut Cursor::new(wire))
            .expect("decode compact scancodes")
            .expect("request exists");
        assert!(matches!(
            decoded,
            HelperRequest::Scancodes { bytes } if bytes == [0xe0, 0x48, 0xe0, 0xc8]
        ));

        // Legacy integer arrays remain accepted on deserialize.
        let legacy = b"{\"type\":\"scancodes\",\"bytes\":[224,72]}\n";
        let decoded = read_request(&mut Cursor::new(legacy))
            .expect("decode legacy scancodes")
            .expect("request exists");
        assert!(matches!(
            decoded,
            HelperRequest::Scancodes { bytes } if bytes == [0xe0, 0x48]
        ));

        let tls = HelperTransportSecurity::Tls {
            server_name: "vm.example".to_owned(),
            root_certificates_der: vec![vec![0x30, 0x82, 0x01, 0x0a]],
        };
        assert!(
            serde_json::to_string(&tls)
                .unwrap()
                .contains("[[48,130,1,10]]")
        );
        let json =
            String::from_utf8(compact_bytes::encode(&tls, crate::WireEncoding::Compact).unwrap())
                .unwrap();
        assert!(json.contains("\"MIIBCg==\""), "got {json}");
        let roundtrip: HelperTransportSecurity =
            serde_json::from_str(&json).expect("decode compact tls");
        assert!(matches!(
            roundtrip,
            HelperTransportSecurity::Tls { root_certificates_der, .. }
                if root_certificates_der == vec![vec![0x30, 0x82, 0x01, 0x0a]]
        ));
        let legacy_tls: HelperTransportSecurity = serde_json::from_str(
            "{\"type\":\"tls\",\"serverName\":\"vm.example\",\"rootCertificatesDer\":[[48,130,1,10]]}",
        )
        .expect("decode legacy tls");
        assert!(matches!(
            legacy_tls,
            HelperTransportSecurity::Tls { root_certificates_der, .. }
                if root_certificates_der == vec![vec![0x30, 0x82, 0x01, 0x0a]]
        ));
    }

    #[test]
    fn reordered_binary_header_keys_still_decode_via_fallback() {
        let mut wire =
            br#"{"payloadLen":4,"requestId":11,"type":"clipboardProvideBinary"}"#.to_vec();
        wire.push(b'\n');
        wire.extend_from_slice(&[9, 8, 7, 6]);
        let decoded = read_request(&mut Cursor::new(wire))
            .expect("decode reordered binary request")
            .expect("request exists");
        assert!(matches!(
            decoded,
            HelperRequest::ClipboardProvide { request_id: 11, data } if data == [9, 8, 7, 6]
        ));
    }
}
