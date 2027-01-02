// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::path::Path;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PreviewAssetKind {
    Image,
    Video,
    Audio,
    Office,
    Font,
    Document,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewKind {
    Text,
    Image,
    Hex,
    Audio,
    Video,
    Office,
    Font,
    Document,
    TooLarge,
    Unsupported,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum PreviewContent {
    Text {
        data: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        version: Option<String>,
        mime_type: Option<String>,
        language: Option<String>,
        encoding: String,
        #[serde(default)]
        confidence: f32,
        #[serde(default)]
        has_bom: bool,
    },
    /// In-process payloads never pass through the serialized plugin API.
    #[serde(skip)]
    ImageBytes {
        data: Vec<u8>,
        mime_type: String,
    },
    #[serde(skip)]
    BinaryPage {
        bytes: std::sync::Arc<zeroize::Zeroizing<Vec<u8>>>,
        total_size: u64,
        offset: u64,
        chunk_size: u64,
        modified: Option<u32>,
    },
    Image {
        data: String,
        mime_type: String,
    },
    AssetFile {
        path: String,
        mime_type: String,
        kind: PreviewAssetKind,
    },
    Hex {
        data: String,
        total_size: u64,
        offset: u64,
        chunk_size: u64,
        has_more: bool,
    },
    TooLarge {
        size: u64,
        max_size: u64,
        recommend_download: bool,
    },
    Unsupported {
        mime_type: String,
        reason: String,
    },
}

impl PreviewContent {
    pub fn kind(&self) -> PreviewKind {
        match self {
            Self::Text { .. } => PreviewKind::Text,
            Self::Image { .. } | Self::ImageBytes { .. } => PreviewKind::Image,
            Self::AssetFile { kind, .. } => match kind {
                PreviewAssetKind::Image => PreviewKind::Image,
                PreviewAssetKind::Video => PreviewKind::Video,
                PreviewAssetKind::Audio => PreviewKind::Audio,
                PreviewAssetKind::Office => PreviewKind::Office,
                PreviewAssetKind::Font => PreviewKind::Font,
                PreviewAssetKind::Document => PreviewKind::Document,
            },
            Self::Hex { .. } | Self::BinaryPage { .. } => PreviewKind::Hex,
            Self::TooLarge { .. } => PreviewKind::TooLarge,
            Self::Unsupported { .. } => PreviewKind::Unsupported,
        }
    }

    pub fn asset_path(&self) -> Option<&str> {
        match self {
            Self::AssetFile { path, .. } => Some(path),
            _ => None,
        }
    }
}

pub fn guess_mime_type(path: impl AsRef<Path>) -> String {
    mime_guess::from_path(path)
        .first_or_octet_stream()
        .essence_str()
        .to_string()
}

pub fn classify_preview_path(path: impl AsRef<Path>) -> PreviewKind {
    let path = path.as_ref();
    let mime = mime_guess::from_path(path).first_or_octet_stream();
    let mime = mime.essence_str();
    let ext = path
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    classify_preview_type(&ext, mime)
}

pub fn classify_preview_type(extension: &str, mime_type: &str) -> PreviewKind {
    if inspection_mime_type(extension, &[]).is_some() {
        return PreviewKind::Document;
    }
    if matches!(extension, "pdf" | "sqlite" | "sqlite3" | "db" | "db3")
        || matches!(
            mime_type,
            "application/pdf" | "application/vnd.sqlite3" | "application/x-sqlite3"
        )
    {
        return PreviewKind::Document;
    }
    if is_office_extension(extension) {
        return PreviewKind::Office;
    }
    if is_font_extension(extension) || mime_type.starts_with("font/") {
        return PreviewKind::Font;
    }
    if mime_type.starts_with("image/") {
        return PreviewKind::Image;
    }
    if mime_type.starts_with("audio/") {
        return PreviewKind::Audio;
    }
    if mime_type.starts_with("video/") {
        return PreviewKind::Video;
    }
    if mime_type.starts_with("text/")
        || matches!(
            mime_type,
            "application/json"
                | "application/xml"
                | "application/javascript"
                | "application/toml"
                | "application/yaml"
        )
    {
        return PreviewKind::Text;
    }
    PreviewKind::Hex
}

/// Inspection routes precede text preview so mixed certificate/key PEM files stay opaque to the host.
pub fn inspection_mime_type(extension: &str, header: &[u8]) -> Option<&'static str> {
    if matches!(extension, "pem" | "der" | "crt" | "cer") || header.starts_with(b"-----BEGIN ") {
        return Some("application/pkix-cert");
    }
    if matches!(
        extension,
        "exe" | "dll" | "elf" | "so" | "dylib" | "macho" | "bin" | "o"
    ) || header.starts_with(b"\x7fELF")
        || header.starts_with(b"MZ")
        || header.get(..4).is_some_and(|magic| {
            matches!(
                magic,
                [0xfe, 0xed, 0xfa, 0xce]
                    | [0xce, 0xfa, 0xed, 0xfe]
                    | [0xfe, 0xed, 0xfa, 0xcf]
                    | [0xcf, 0xfa, 0xed, 0xfe]
                    | [0xca, 0xfe, 0xba, 0xbe]
                    | [0xca, 0xfe, 0xba, 0xbf]
            )
        })
    {
        return Some("application/x-oxideterm-binary");
    }
    None
}

fn is_office_extension(extension: &str) -> bool {
    matches!(
        extension,
        "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "odt" | "ods" | "odp" | "rtf"
    )
}

pub fn is_font_extension(extension: &str) -> bool {
    matches!(extension, "ttf" | "otf" | "woff" | "woff2" | "eot")
}

/// Returns true for font containers that can be normalized and shaped directly in-app.
pub fn is_renderable_font_extension(extension: &str) -> bool {
    matches!(extension, "ttf" | "otf" | "woff")
}

pub fn font_mime_type(extension: &str, fallback: &str) -> String {
    match extension {
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "eot" => "application/vnd.ms-fontobject",
        _ => fallback,
    }
    .to_string()
}

const MAX_UNPACKED_WOFF_BYTES: usize = 64 * 1024 * 1024;
const MAX_WOFF_TABLES: usize = 256;

/// Unpacks WOFF 1.0 (`wOFF`) containers into standard SFNT bytes so `ttf-parser`
/// and `swash` can parse and shape them; raw SFNT bytes are returned unchanged.
pub fn normalize_preview_font_bytes(bytes: Vec<u8>) -> Option<Vec<u8>> {
    if bytes.starts_with(b"wOFF") {
        unpack_woff1(&bytes)
    } else {
        Some(bytes)
    }
}

fn unpack_woff1(bytes: &[u8]) -> Option<Vec<u8>> {
    use std::io::Read;

    if bytes.len() < 44 {
        return None;
    }
    let flavor = u32::from_be_bytes(bytes[4..8].try_into().ok()?);
    let num_tables = u16::from_be_bytes(bytes[12..14].try_into().ok()?) as usize;
    let reserved = u16::from_be_bytes(bytes[14..16].try_into().ok()?);
    let total_sfnt_size = u32::from_be_bytes(bytes[16..20].try_into().ok()?) as usize;
    if reserved != 0
        || num_tables == 0
        || num_tables > MAX_WOFF_TABLES
        || total_sfnt_size > MAX_UNPACKED_WOFF_BYTES
    {
        return None;
    }
    let dir_end = 44usize.checked_add(num_tables.checked_mul(20)?)?;
    if dir_end > bytes.len() {
        return None;
    }

    // Validate every directory record and calculate exact SFNT output size before allocating.
    let sfnt_header_len = 12usize.checked_add(num_tables.checked_mul(16)?)?;
    let mut exact_sfnt_len = sfnt_header_len;
    for i in 0..num_tables {
        let entry = &bytes[44 + i * 20..44 + (i + 1) * 20];
        let offset = u32::from_be_bytes(entry[4..8].try_into().ok()?) as usize;
        let comp_len = u32::from_be_bytes(entry[8..12].try_into().ok()?) as usize;
        let orig_len = u32::from_be_bytes(entry[12..16].try_into().ok()?) as usize;
        let src_end = offset.checked_add(comp_len)?;
        if src_end > bytes.len() || comp_len > orig_len {
            return None;
        }
        let pad = (4 - (orig_len % 4)) % 4;
        exact_sfnt_len = exact_sfnt_len.checked_add(orig_len)?.checked_add(pad)?;
        if exact_sfnt_len > MAX_UNPACKED_WOFF_BYTES {
            return None;
        }
    }

    let mut out = Vec::with_capacity(exact_sfnt_len);
    let entry_selector = (usize::BITS - 1 - num_tables.leading_zeros()) as u16;
    let max_pow2 = 1u16.checked_shl(u32::from(entry_selector))?;
    let search_range = max_pow2.checked_mul(16)?;
    let range_shift = (num_tables as u16)
        .checked_mul(16)?
        .checked_sub(search_range)?;

    out.extend_from_slice(&flavor.to_be_bytes());
    out.extend_from_slice(&(num_tables as u16).to_be_bytes());
    out.extend_from_slice(&search_range.to_be_bytes());
    out.extend_from_slice(&entry_selector.to_be_bytes());
    out.extend_from_slice(&range_shift.to_be_bytes());
    out.resize(sfnt_header_len, 0);

    for i in 0..num_tables {
        let entry = &bytes[44 + i * 20..44 + (i + 1) * 20];
        let tag = &entry[0..4];
        let offset = u32::from_be_bytes(entry[4..8].try_into().ok()?) as usize;
        let comp_len = u32::from_be_bytes(entry[8..12].try_into().ok()?) as usize;
        let orig_len = u32::from_be_bytes(entry[12..16].try_into().ok()?) as usize;
        let orig_checksum = &entry[16..20];
        let table_offset = out.len();
        let src = &bytes[offset..offset + comp_len];
        if comp_len == orig_len {
            out.extend_from_slice(src);
        } else {
            // Decode directly into the pre-sized SFNT buffer to avoid a duplicate peak allocation.
            let mut decoder = flate2::read::ZlibDecoder::new(src).take((orig_len as u64) + 1);
            decoder.read_to_end(&mut out).ok()?;
            if out.len().saturating_sub(table_offset) != orig_len {
                return None;
            }
        }
        while !out.len().is_multiple_of(4) {
            out.push(0);
        }

        let record = &mut out[12 + i * 16..12 + (i + 1) * 16];
        record[0..4].copy_from_slice(tag);
        record[4..8].copy_from_slice(orig_checksum);
        record[8..12].copy_from_slice(&(table_offset as u32).to_be_bytes());
        record[12..16].copy_from_slice(&(orig_len as u32).to_be_bytes());
    }

    Some(out)
}

pub fn font_family_name_from_bytes(bytes: &[u8]) -> Option<String> {
    use ttf_parser::name_id;

    let unpacked;
    let sfnt = if bytes.starts_with(b"wOFF") {
        unpacked = unpack_woff1(bytes)?;
        unpacked.as_slice()
    } else {
        bytes
    };

    let face = ttf_parser::Face::parse(sfnt, 0).ok()?;
    let names = face.names();

    [
        name_id::TYPOGRAPHIC_FAMILY,
        name_id::FAMILY,
        name_id::FULL_NAME,
    ]
    .into_iter()
    .find_map(|name_id| {
        names
            .into_iter()
            .filter(|name| name.name_id == name_id)
            .find_map(|name| {
                let text = name.to_string()?;
                let trimmed = text.trim();
                (!trimmed.is_empty()).then(|| trimmed.to_string())
            })
    })
}

#[cfg(test)]
mod font_tests {
    use super::{font_family_name_from_bytes, normalize_preview_font_bytes};
    use flate2::{Compression, write::ZlibEncoder};
    use std::io::Write;

    fn pack_sfnt_to_woff1(sfnt: &[u8]) -> Vec<u8> {
        let flavor = &sfnt[0..4];
        let num_tables = u16::from_be_bytes(sfnt[4..6].try_into().unwrap()) as usize;
        let mut dir = Vec::new();
        let mut body = Vec::new();
        let body_start = 44 + num_tables * 20;
        for i in 0..num_tables {
            let rec = &sfnt[12 + i * 16..12 + (i + 1) * 16];
            let tag = &rec[0..4];
            let checksum = &rec[4..8];
            let offset = u32::from_be_bytes(rec[8..12].try_into().unwrap()) as usize;
            let orig_len = u32::from_be_bytes(rec[12..16].try_into().unwrap()) as usize;
            let raw = &sfnt[offset..offset + orig_len];
            let mut enc = ZlibEncoder::new(Vec::new(), Compression::fast());
            enc.write_all(raw).unwrap();
            let compressed = enc.finish().unwrap();
            let stored = if compressed.len() < raw.len() {
                compressed
            } else {
                raw.to_vec()
            };
            let table_offset = (body_start + body.len()) as u32;
            dir.extend_from_slice(tag);
            dir.extend_from_slice(&table_offset.to_be_bytes());
            dir.extend_from_slice(&(stored.len() as u32).to_be_bytes());
            dir.extend_from_slice(&(orig_len as u32).to_be_bytes());
            dir.extend_from_slice(checksum);
            body.extend_from_slice(&stored);
            while !body.len().is_multiple_of(4) {
                body.push(0);
            }
        }
        let total_len = (44 + dir.len() + body.len()) as u32;
        let mut woff = Vec::with_capacity(total_len as usize);
        woff.extend_from_slice(b"wOFF");
        woff.extend_from_slice(flavor);
        woff.extend_from_slice(&total_len.to_be_bytes());
        woff.extend_from_slice(&(num_tables as u16).to_be_bytes());
        woff.extend_from_slice(&0u16.to_be_bytes());
        woff.extend_from_slice(&(sfnt.len() as u32).to_be_bytes());
        woff.resize(44, 0);
        woff.extend_from_slice(&dir);
        woff.extend_from_slice(&body);
        woff
    }

    #[test]
    fn woff1_unpacks_to_parseable_sfnt_and_rejects_corrupt_headers() {
        let sfnt = include_bytes!("../../../../assets/fonts/ibm-plex-sans/IBMPlexSans-Regular.ttf");
        let woff = pack_sfnt_to_woff1(sfnt);
        assert!(woff.starts_with(b"wOFF"));
        let family = font_family_name_from_bytes(&woff).expect("woff family should parse");
        assert!(family.contains("IBM Plex Sans"), "family={family}");

        let unpacked = normalize_preview_font_bytes(woff).expect("woff should unpack");
        assert_eq!(&unpacked[0..4], &sfnt[0..4]);
        assert!(ttf_parser::Face::parse(&unpacked, 0).is_ok());

        assert!(normalize_preview_font_bytes(b"wOFFshort".to_vec()).is_none());
    }
}
