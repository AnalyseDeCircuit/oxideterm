// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Preview models and native media backends shared by SFTP and the local file manager.
//!
//! The crate owns preview classification, asset lifetime, and backend-facing
//! state. Feature UIs keep file-manager/SFTP business state outside this crate.

mod asset;
mod audio;
#[cfg(not(target_family = "wasm"))]
pub mod plugin;
mod renderer;
mod session;
mod text;
mod types;
mod video;

pub use asset::{PreviewAssetOwner, PreviewAssetOwnership};
#[cfg(not(target_family = "wasm"))]
pub use audio::RodioAudioPreviewBackend;
pub use audio::{
    AudioPreviewBackend, AudioPreviewCommand, AudioPreviewSnapshot, AudioPreviewState,
    UnsupportedAudioPreviewBackend,
};
pub use renderer::PreviewRenderer;
pub use session::PreviewLoadError as PreviewError;
pub use session::{
    PreviewAction, PreviewLoadError, PreviewLoadOptions, PreviewSession, PreviewSessionState,
    PreviewSource,
};
pub use text::{
    TextLineEnding, detect_and_decode, detect_and_decode_with_hint, detect_text_line_ending,
    encode_preview_bytes, encode_to_encoding, extension_to_language, generate_hex_dump,
    is_likely_text_content, normalize_text_line_endings, restore_text_line_endings,
};
pub use types::{
    PreviewAssetKind, PreviewContent, PreviewKind, classify_preview_path, classify_preview_type,
    font_family_name_from_bytes, font_mime_type, guess_mime_type, inspection_mime_type,
    is_font_extension, is_renderable_font_extension, normalize_preview_font_bytes,
};
pub use video::{
    PlatformVideoBackend, PlatformVideoSnapshot, PlatformVideoState,
    UnsupportedPlatformVideoBackend, VideoPreviewCommand,
};
