// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Protocol-neutral remote desktop domain primitives.
//!
//! This crate deliberately avoids GPUI, SSH handles, and concrete RDP/VNC
//! protocol dependencies. UI crates own presentation, helper binaries own the
//! protocol engines, and this crate owns the shared wire/model boundary.

mod certificate_store;
mod codec;
mod fake;
mod frame_queue;
pub mod graphics;
mod helper_process;
mod helper_protocol;
mod keyboard;
mod model;
mod provider;
mod rdp_file;
pub use rdp_file::RdpFile;
mod spice_vv;
pub use spice_vv::SpiceVvFile;
mod request_writer;
mod secret;
mod video;
pub use video::{
    VideoCodec, VideoDecodeBackend, VideoDecodePreference, VideoDecodeState, VideoDecodeStatus,
};
mod worker;

pub use certificate_store::{
    REMOTE_DESKTOP_CERTIFICATE_STORE_FILE, RemoteDesktopCertificateStore, certificate_endpoint_key,
};
pub use codec::{
    RemoteDesktopJsonLineError, decode_event_line, decode_request_line, encode_event_line,
    encode_request_line, read_event_line, read_request_line, write_event_line, write_request_line,
};
pub use fake::{RemoteDesktopFakeBackend, run_fake_backend_stdio};
pub use frame_queue::{
    RemoteDesktopFrameDeliveryDecision, RemoteDesktopFrameDeliverySlot, RemoteDesktopFrameQueue,
    RemoteDesktopFrameQueuePush, is_remote_desktop_frame_event,
};
pub use helper_process::{ResolvedRemoteDesktopHelper, resolve_remote_desktop_helper_command};
pub use helper_protocol::{
    RemoteDesktopClipboardData, RemoteDesktopClipboardFormat, RemoteDesktopErrorCategory,
    RemoteDesktopHelperEvent, RemoteDesktopHelperRequest, RemoteDesktopKey, RemoteDesktopKeyState,
    RemoteDesktopLockKeys, RemoteDesktopMouseButton, RemoteDesktopMouseButtonState,
    RemoteDesktopPointerMode, RemoteDesktopServerCertificate, RemoteDesktopServerIdentityKind,
    RemoteDesktopSpiceUsbDevice, RemoteDesktopWheelDelta, VncPerformance,
};
pub use keyboard::{
    RemoteDesktopKeyMappingRule, RemoteDesktopKeyboardSettings, RemoteDesktopLocalShortcut,
    RemoteDesktopModifierPreset, find_matching_key_mapping, remote_desktop_code_keycap,
    resolve_modifier_preset, should_clear_key_text,
};
pub use model::{
    NegotiatedCapabilities, NegotiatedCapabilityStatus, REMOTE_DESKTOP_COMMON_RESOLUTIONS,
    REMOTE_DESKTOP_MAX_FRAME_UPDATE_BATCH_REGIONS, RemoteDesktopAudioOptions,
    RemoteDesktopClipboardOptions, RemoteDesktopConnectionProfile, RemoteDesktopCursorShape,
    RemoteDesktopDisplayOptions, RemoteDesktopEndpoint, RemoteDesktopFileConflictPolicy,
    RemoteDesktopFileTransferFailureKind, RemoteDesktopFrame, RemoteDesktopFrameCompression,
    RemoteDesktopFrameFormat, RemoteDesktopFrameUpdate, RemoteDesktopFrameUpdateBatch,
    RemoteDesktopKeyboardOptions, RemoteDesktopMonitor, RemoteDesktopMonitorLayout,
    RemoteDesktopMonitorOrientation, RemoteDesktopProtocol, RemoteDesktopProxyAuth,
    RemoteDesktopRdpNetworkProfile, RemoteDesktopRdpOptions, RemoteDesktopRect,
    RemoteDesktopRemoteFileEntry, RemoteDesktopRemoteFileKind, RemoteDesktopSessionId,
    RemoteDesktopSessionOptions, RemoteDesktopSessionStatus, RemoteDesktopSize,
    RemoteDesktopSocksProxy, RemoteDesktopSpiceCompression, RemoteDesktopSpiceOptions,
    RemoteDesktopSpiceVideoCodec, RemoteDesktopVncCompression, RemoteDesktopVncImageQuality,
    RemoteDesktopVncOptions, RemoteDesktopVncSecurityPolicy, RemoteDesktopVncSessionMode, VncDepth,
    VncRoute,
};
pub use provider::{
    REMOTE_DESKTOP_PLUGIN_PROTOCOL_VERSION, RemoteDesktopProviderCapabilities,
    RemoteDesktopProviderEntry, RemoteDesktopProviderError, RemoteDesktopProviderManifest,
    RemoteDesktopProviderRegistry, RemoteDesktopProviderUi, builtin_preview_provider_manifest,
    builtin_preview_provider_registry, builtin_provider_manifest, builtin_provider_registry,
};
pub use secret::RemoteDesktopSecret;
pub use worker::{
    RemoteDesktopWorkerConfig, RemoteDesktopWorkerDelivery, RemoteDesktopWorkerId, connect_request,
    effective_session_options, initial_connect_request, remote_desktop_provider_uses_fake_backend,
    run_remote_desktop_worker, run_remote_desktop_worker_with_wake,
};
