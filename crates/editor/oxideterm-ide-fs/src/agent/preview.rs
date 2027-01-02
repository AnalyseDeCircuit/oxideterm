// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use oxideterm_local_files::{LocalArchiveEntry, LocalArchiveInfo, list_local_archive_contents};
use oxideterm_preview::{
    PreviewAssetKind, PreviewAssetOwner, extension_to_language, font_mime_type,
    inspection_mime_type, is_renderable_font_extension, normalize_preview_font_bytes,
};
use oxideterm_sftp::{TransferDirection, create_secure_edit_dir, sanitize_external_edit_filename};
use std::path::Path;
use zeroize::Zeroizing;

pub const SQLITE_SNAPSHOT_REQUIRED_KEY: &str = "file_preview.sqlite_snapshot_required";
pub const IDE_TEXT_STREAM_PAGE_BYTES: usize = 128 * 1024;
const SQLITE_HEADER_MAGIC: &[u8] = b"SQLite format 3\0";
const MAX_FONT_PREVIEW_BYTES: u64 = 64 * 1024 * 1024;
const MAX_TAR_PREVIEW_ENTRIES: usize = 100_000;
const MAX_TAR_PREVIEW_NAME_BYTES: usize = 16 * 1024 * 1024;
const MAX_TAR_EXTENDED_RECORD_BYTES: usize = 64 * 1024;
const MAX_TAR_DECOMPRESSED_BYTES: u64 = 512 * 1024 * 1024;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct IdeStreamIdentity {
    pub canonical_path: String,
    pub size: u64,
    pub version: Option<String>,
}

#[derive(Clone)]
pub struct IdeFileRangeChunk {
    pub bytes: Zeroizing<Vec<u8>>,
    pub total_size: u64,
    pub eof: bool,
    pub identity: IdeStreamIdentity,
}

impl std::fmt::Debug for IdeFileRangeChunk {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IdeFileRangeChunk")
            .field("bytes_len", &self.bytes.len())
            .field("total_size", &self.total_size)
            .field("eof", &self.eof)
            .field("identity", &self.identity)
            .finish()
    }
}

struct TempFileGuard(Option<PathBuf>);

impl TempFileGuard {
    fn new(path: PathBuf) -> Self {
        Self(Some(path))
    }

    fn take(&mut self) -> Option<PathBuf> {
        self.0.take()
    }
}

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        if let Some(path) = self.0.take() {
            let _ = std::fs::remove_file(path);
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IdePreviewTarget {
    /// Rendered inline inside the IDE tab as an image.
    Image,
    /// Rendered inline inside the IDE tab as a font specimen.
    Font,
    /// Rendered inline inside the IDE tab as a read-only archive directory tree.
    Archive,
    /// Rendered inline inside the IDE tab via `PluginFilePreview`.
    PluginDocument,
    /// Opened read-only in the built-in SQLite workbench via a verified snapshot.
    Sqlite,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct IdePreviewClassification {
    pub target: IdePreviewTarget,
    pub mime_type: String,
    /// True when clicking the file in IDE should open directly in preview/workbench.
    /// False when the file is text-editable (e.g. ASCII PEM, SVG) so IDE defaults to
    /// the text editor and offers an explicit preview toggle.
    pub auto_preview: bool,
}

#[derive(Debug)]
struct IdeSqliteSnapshotDirInner(StdMutex<Option<PathBuf>>);

impl Drop for IdeSqliteSnapshotDirInner {
    fn drop(&mut self) {
        if let Some(path) = self
            .0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take()
        {
            let _ = std::fs::remove_dir_all(path);
        }
    }
}

/// Owns a verified SQLite snapshot directory across async/event handoffs so early
/// cancellation, generation changes, or closed surfaces never leak temp directories.
#[derive(Clone, Debug)]
pub struct IdeSqliteSnapshotDir(Arc<IdeSqliteSnapshotDirInner>);

impl IdeSqliteSnapshotDir {
    pub(crate) fn new(path: PathBuf) -> Self {
        Self(Arc::new(IdeSqliteSnapshotDirInner(StdMutex::new(Some(
            path,
        )))))
    }

    /// Transfers directory ownership to the SQLite workbench's `SnapshotDir`.
    pub fn take(&self) -> Option<PathBuf> {
        self.0
            .0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take()
    }
}

impl PartialEq for IdeSqliteSnapshotDir {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for IdeSqliteSnapshotDir {}

pub enum IdePreviewPrepare {
    /// File should continue through the normal IDE text editor path.
    OpenAsText,
    /// Inline preview inside the IDE tab (image or plugin document viewer).
    Inline {
        target: IdePreviewTarget,
        asset: PreviewAssetOwner,
        size_bytes: u64,
    },
    /// Inline font specimen preview normalized into SFNT bytes off the UI thread.
    Font {
        mime_type: String,
        bytes: Vec<u8>,
        size_bytes: u64,
    },
    /// Inline read-only archive entry listing parsed off the UI thread.
    Archive {
        mime_type: String,
        info: Arc<LocalArchiveInfo>,
        has_entry_compressed: bool,
        is_compressed_archive: bool,
        size_bytes: u64,
    },
    /// Chunked read-only streaming preview for oversized UTF-8 text/log files.
    TextStream {
        mime_type: String,
        language: String,
        total_size: u64,
        first_chunk: IdeFileRangeChunk,
    },
    /// Verified read-only SQLite snapshot ready for the built-in SQLite workbench.
    SqliteSnapshot {
        snapshot_dir: IdeSqliteSnapshotDir,
        local_path: PathBuf,
        file_name: String,
        size_bytes: u64,
    },
}

impl std::fmt::Debug for IdePreviewPrepare {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::OpenAsText => f.write_str("IdePreviewPrepare::OpenAsText"),
            Self::Inline {
                target, size_bytes, ..
            } => f
                .debug_struct("IdePreviewPrepare::Inline")
                .field("target", target)
                .field("size_bytes", size_bytes)
                .finish(),
            Self::Font {
                mime_type,
                bytes,
                size_bytes,
            } => f
                .debug_struct("IdePreviewPrepare::Font")
                .field("mime_type", mime_type)
                .field("bytes_len", &bytes.len())
                .field("size_bytes", size_bytes)
                .finish(),
            Self::Archive {
                mime_type,
                info,
                has_entry_compressed,
                is_compressed_archive,
                size_bytes,
            } => f
                .debug_struct("IdePreviewPrepare::Archive")
                .field("mime_type", mime_type)
                .field("entry_count", &info.entries.len())
                .field("has_entry_compressed", has_entry_compressed)
                .field("is_compressed_archive", is_compressed_archive)
                .field("size_bytes", size_bytes)
                .finish(),
            Self::TextStream {
                mime_type,
                language,
                total_size,
                first_chunk,
            } => f
                .debug_struct("IdePreviewPrepare::TextStream")
                .field("mime_type", mime_type)
                .field("language", language)
                .field("total_size", total_size)
                .field("first_chunk", first_chunk)
                .finish(),
            Self::SqliteSnapshot {
                file_name,
                size_bytes,
                ..
            } => f
                .debug_struct("IdePreviewPrepare::SqliteSnapshot")
                .field("file_name", file_name)
                .field("size_bytes", size_bytes)
                .finish(),
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct OptionalPathStat {
    pub canonical_path: String,
    pub is_dir: bool,
    pub size: Option<u64>,
    pub mtime: Option<u64>,
}

fn normalized_extension(path: &str) -> String {
    Path::new(path)
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum IdeArchiveKind {
    Zip,
    Tar,
    TarGzip,
    TarZstd,
}

impl IdeArchiveKind {
    fn mime_type(self) -> &'static str {
        match self {
            Self::Zip => "application/zip",
            Self::Tar => "application/x-tar",
            Self::TarGzip => "application/gzip",
            Self::TarZstd => "application/zstd",
        }
    }
}

fn detect_archive_kind_by_path(path: &str) -> Option<IdeArchiveKind> {
    let lower = Path::new(path)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(path)
        .to_ascii_lowercase();
    if lower.ends_with(".tar.gz") || lower.ends_with(".tgz") {
        Some(IdeArchiveKind::TarGzip)
    } else if lower.ends_with(".tar.zst") || lower.ends_with(".tzst") {
        Some(IdeArchiveKind::TarZstd)
    } else if lower.ends_with(".tar") {
        Some(IdeArchiveKind::Tar)
    } else if lower.ends_with(".zip") {
        Some(IdeArchiveKind::Zip)
    } else {
        None
    }
}

fn detect_archive_kind(path: &str, header: &[u8]) -> Option<IdeArchiveKind> {
    if let Some(kind) = detect_archive_kind_by_path(path) {
        return Some(kind);
    }
    let ext = normalized_extension(path);
    if header.len() >= 263 && &header[257..262] == b"ustar" {
        return Some(IdeArchiveKind::Tar);
    }
    if ext.is_empty() && header.starts_with(b"PK\x03\x04") {
        return Some(IdeArchiveKind::Zip);
    }
    None
}

fn unix_secs_to_utc_fields(secs: u64) -> Option<[u16; 6]> {
    if secs == 0 {
        return None;
    }
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let hour = (rem / 3_600) as u16;
    let minute = ((rem % 3_600) / 60) as u16;
    let second = (rem % 60) as u16;
    // Howard Hinnant's civil_from_days algorithm (proleptic Gregorian calendar).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u16;
    let month = (if mp < 10 { mp + 3 } else { mp - 9 }) as u16;
    let year = (y + i64::from(month <= 2)).clamp(0, i64::from(u16::MAX)) as u16;
    Some([year, month, day, hour, minute, second])
}

struct BoundedTarReader<'a, R> {
    inner: R,
    read_bytes: u64,
    max_bytes: u64,
    cancel: Option<&'a watch::Receiver<bool>>,
}

impl<'a, R: std::io::Read> BoundedTarReader<'a, R> {
    fn new(inner: R, max_bytes: u64, cancel: Option<&'a watch::Receiver<bool>>) -> Self {
        Self {
            inner,
            read_bytes: 0,
            max_bytes,
            cancel,
        }
    }

    fn read_exact_checked(&mut self, mut buf: &mut [u8]) -> Result<bool, IdeFileError> {
        let mut read_any = false;
        while !buf.is_empty() {
            if let Some(cancel) = self.cancel
                && (*cancel.borrow() || cancel.has_changed().is_err())
            {
                return Err(IdeFileError::new(
                    IdeFileErrorKind::Cancelled,
                    "Preview cancelled",
                ));
            }
            let remaining = self.max_bytes.saturating_sub(self.read_bytes);
            if remaining == 0 {
                return Err(IdeFileError::new(
                    IdeFileErrorKind::TooLarge,
                    "Archive preview decompressed size limit exceeded",
                ));
            }
            let limit = (buf.len() as u64).min(remaining) as usize;
            let n = self
                .inner
                .read(&mut buf[..limit])
                .map_err(|error| IdeFileError::new(IdeFileErrorKind::Other, error.to_string()))?;
            if n == 0 {
                if !read_any {
                    return Ok(false);
                }
                return Err(IdeFileError::new(
                    IdeFileErrorKind::Other,
                    "Unexpected end of archive",
                ));
            }
            read_any = true;
            self.read_bytes = self.read_bytes.saturating_add(n as u64);
            buf = &mut buf[n..];
        }
        Ok(true)
    }

    fn skip_bytes(&mut self, mut count: u64) -> Result<(), IdeFileError> {
        let mut scratch = [0u8; 16 * 1024];
        while count > 0 {
            let chunk = count.min(scratch.len() as u64) as usize;
            if !self.read_exact_checked(&mut scratch[..chunk])? {
                return Err(IdeFileError::new(
                    IdeFileErrorKind::Other,
                    "Unexpected end of archive",
                ));
            }
            count -= chunk as u64;
        }
        Ok(())
    }
}

fn parse_pax_overrides(data: &[u8]) -> (Option<String>, Option<u64>) {
    let mut path_override = None;
    let mut size_override = None;
    let mut cursor = data;
    while !cursor.is_empty() {
        let Some(space_idx) = cursor.iter().position(|&b| b == b' ') else {
            break;
        };
        let Ok(len_str) = std::str::from_utf8(&cursor[..space_idx]) else {
            break;
        };
        let Ok(rec_len) = len_str.parse::<usize>() else {
            break;
        };
        if rec_len <= space_idx + 1 || rec_len > cursor.len() {
            break;
        }
        let record = &cursor[space_idx + 1..rec_len];
        let record = record.strip_suffix(b"\n").unwrap_or(record);
        if let Some(eq_idx) = record.iter().position(|&b| b == b'=') {
            let key = &record[..eq_idx];
            let val = &record[eq_idx + 1..];
            if key == b"path" {
                path_override = Some(String::from_utf8_lossy(val).into_owned());
            } else if key == b"size"
                && let Ok(val_str) = std::str::from_utf8(val)
                && let Ok(parsed) = val_str.parse::<u64>()
            {
                size_override = Some(parsed);
            }
        }
        cursor = &cursor[rec_len..];
    }
    (path_override, size_override)
}

fn list_tar_stream_contents(
    reader: impl std::io::Read,
    archive_file_size: u64,
    is_compressed: bool,
    cancel: Option<&watch::Receiver<bool>>,
) -> Result<LocalArchiveInfo, IdeFileError> {
    let mut stream = BoundedTarReader::new(reader, MAX_TAR_DECOMPRESSED_BYTES, cancel);
    let mut entries = Vec::new();
    let mut remaining_name_bytes = MAX_TAR_PREVIEW_NAME_BYTES;
    let mut total_files = 0u64;
    let mut total_dirs = 0u64;
    let mut total_size = 0u64;
    let mut block = [0u8; 512];
    let mut next_long_name: Option<String> = None;
    let mut next_pax_path: Option<String> = None;
    let mut next_pax_size: Option<u64> = None;

    while stream.read_exact_checked(&mut block)? {
        if block.iter().all(|&b| b == 0) {
            break;
        }
        let mut header = tar::Header::new_old();
        header.as_mut_bytes().copy_from_slice(&block);
        let entry_type = header.entry_type();
        let raw_size = header.entry_size().map_err(|error| {
            IdeFileError::new(
                IdeFileErrorKind::Other,
                format!("Invalid TAR header: {error}"),
            )
        })?;
        let padded_size = raw_size.checked_add(511).map(|n| n & !511).ok_or_else(|| {
            IdeFileError::new(IdeFileErrorKind::TooLarge, "Invalid TAR entry size")
        })?;

        // Enforce an explicit cap on PAX / GNU extended metadata before allocating.
        if entry_type.is_gnu_longname()
            || entry_type.is_pax_local_extensions()
            || entry_type.is_pax_global_extensions()
            || entry_type.is_gnu_longlink()
        {
            if raw_size > MAX_TAR_EXTENDED_RECORD_BYTES as u64 {
                return Err(IdeFileError::new(
                    IdeFileErrorKind::TooLarge,
                    "Archive metadata record exceeds preview limit",
                ));
            }
            let record_len = raw_size as usize;
            let mut data = vec![0u8; record_len];
            if record_len > 0 && !stream.read_exact_checked(&mut data)? {
                return Err(IdeFileError::new(
                    IdeFileErrorKind::Other,
                    "Unexpected end of archive metadata",
                ));
            }
            let pad = padded_size - raw_size;
            if pad > 0 {
                stream.skip_bytes(pad)?;
            }
            if entry_type.is_gnu_longname() {
                while data.last() == Some(&0) {
                    data.pop();
                }
                next_long_name = Some(String::from_utf8_lossy(&data).into_owned());
            } else if entry_type.is_pax_local_extensions() {
                let (pax_path, pax_size) = parse_pax_overrides(&data);
                if pax_path.is_some() {
                    next_pax_path = pax_path;
                }
                if pax_size.is_some() {
                    next_pax_size = pax_size;
                }
            }
            continue;
        }

        // Reject GNU sparse entries whose extra header blocks are not bounded for preview.
        if entry_type.is_gnu_sparse() {
            return Err(IdeFileError::new(
                IdeFileErrorKind::Unsupported,
                "Sparse TAR archives are not supported for inline preview",
            ));
        }

        if entries.len() >= MAX_TAR_PREVIEW_ENTRIES {
            return Err(IdeFileError::new(
                IdeFileErrorKind::TooLarge,
                "Archive preview entry limit exceeded",
            ));
        }

        let raw_path = next_pax_path
            .take()
            .or_else(|| next_long_name.take())
            .unwrap_or_else(|| String::from_utf8_lossy(header.path_bytes().as_ref()).into_owned());
        let resolved_size = next_pax_size.take().unwrap_or(raw_size);

        remaining_name_bytes = remaining_name_bytes
            .checked_sub(raw_path.len())
            .ok_or_else(|| {
                IdeFileError::new(
                    IdeFileErrorKind::TooLarge,
                    "Archive preview name limit exceeded",
                )
            })?;

        let is_dir = entry_type.is_dir() || raw_path.ends_with('/');
        let size = if is_dir { 0 } else { resolved_size };
        if is_dir {
            total_dirs += 1;
        } else {
            total_files += 1;
            total_size = total_size.saturating_add(size);
        }
        let trimmed = raw_path.trim_end_matches('/');
        let display_name = trimmed
            .rsplit('/')
            .next()
            .filter(|name| !name.is_empty())
            .unwrap_or(raw_path.as_str())
            .to_string();
        let modified = header.mtime().ok().and_then(unix_secs_to_utc_fields);
        entries.push(LocalArchiveEntry {
            name: display_name,
            path: raw_path,
            is_dir,
            size,
            compressed_size: 0,
            modified,
        });

        let payload_skip = resolved_size
            .checked_add(511)
            .map(|n| n & !511)
            .ok_or_else(|| {
                IdeFileError::new(IdeFileErrorKind::TooLarge, "Invalid TAR entry size")
            })?;
        if payload_skip > 0 {
            stream.skip_bytes(payload_skip)?;
        }
    }

    Ok(LocalArchiveInfo {
        entries,
        total_files,
        total_dirs,
        total_size,
        compressed_size: if is_compressed { archive_file_size } else { 0 },
    })
}

/// Lists archive entries for IDE preview with strict entry, path, metadata, and decompression bounds.
pub fn list_ide_archive_contents(
    local_path: &Path,
    archive_file_name: &str,
    archive_file_size: u64,
) -> Result<LocalArchiveInfo, IdeFileError> {
    list_ide_archive_contents_cancellable(local_path, archive_file_name, archive_file_size, None)
}

fn list_ide_archive_contents_cancellable(
    local_path: &Path,
    archive_file_name: &str,
    archive_file_size: u64,
    cancel: Option<&watch::Receiver<bool>>,
) -> Result<LocalArchiveInfo, IdeFileError> {
    let mut header = [0u8; 512];
    let header_len = {
        use std::io::Read;
        let mut probe = std::fs::File::open(local_path)
            .map_err(|error| IdeFileError::new(IdeFileErrorKind::Other, error.to_string()))?;
        probe
            .read(&mut header)
            .map_err(|error| IdeFileError::new(IdeFileErrorKind::Other, error.to_string()))?
    };
    let kind = detect_archive_kind(archive_file_name, &header[..header_len]).ok_or_else(|| {
        IdeFileError::new(
            IdeFileErrorKind::Unsupported,
            "Unsupported archive format for preview",
        )
    })?;
    match kind {
        IdeArchiveKind::Zip => {
            let path_str = local_path.to_str().ok_or_else(|| {
                IdeFileError::new(IdeFileErrorKind::Other, "Invalid archive path")
            })?;
            list_local_archive_contents(path_str)
                .map_err(|error| IdeFileError::new(IdeFileErrorKind::Other, error))
        }
        IdeArchiveKind::Tar => {
            let file = std::fs::File::open(local_path)
                .map_err(|error| IdeFileError::new(IdeFileErrorKind::Other, error.to_string()))?;
            list_tar_stream_contents(file, archive_file_size, false, cancel)
        }
        IdeArchiveKind::TarGzip => {
            let file = std::fs::File::open(local_path)
                .map_err(|error| IdeFileError::new(IdeFileErrorKind::Other, error.to_string()))?;
            let decoder = flate2::read::MultiGzDecoder::new(file);
            list_tar_stream_contents(decoder, archive_file_size, true, cancel)
        }
        IdeArchiveKind::TarZstd => {
            let file = std::fs::File::open(local_path)
                .map_err(|error| IdeFileError::new(IdeFileErrorKind::Other, error.to_string()))?;
            let decoder = zstd::stream::read::Decoder::new(file)
                .map_err(|error| IdeFileError::new(IdeFileErrorKind::Other, error.to_string()))?;
            list_tar_stream_contents(decoder, archive_file_size, true, cancel)
        }
    }
}

fn is_text_like_mime(mime: &str) -> bool {
    mime.starts_with("text/")
        || matches!(
            mime,
            "image/svg+xml"
                | "application/json"
                | "application/xml"
                | "application/javascript"
                | "application/toml"
                | "application/yaml"
                | "application/x-yaml"
        )
}

fn detect_raster_image_mime(ext: &str, header: &[u8]) -> Option<&'static str> {
    if header.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some("image/png");
    }
    if header.starts_with(&[0xff, 0xd8, 0xff]) {
        return Some("image/jpeg");
    }
    if header.starts_with(b"GIF87a") || header.starts_with(b"GIF89a") {
        return Some("image/gif");
    }
    if header.len() >= 12 && &header[..4] == b"RIFF" && &header[8..12] == b"WEBP" {
        return Some("image/webp");
    }
    if header.starts_with(b"BM") && matches!(ext, "bmp" | "dib" | "") {
        return Some("image/bmp");
    }
    match ext {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "gif" => Some("image/gif"),
        "webp" => Some("image/webp"),
        "bmp" | "dib" => Some("image/bmp"),
        "ico" => Some("image/x-icon"),
        "tif" | "tiff" => Some("image/tiff"),
        _ => None,
    }
}

/// Extracts only public certificate PEM blocks so private key blocks in mixed or
/// key-only PEM files are never written to temp preview files or sent to plugins.
pub fn extract_pem_certificates_only(bytes: &[u8]) -> Option<Zeroizing<Vec<u8>>> {
    let text = std::str::from_utf8(bytes).ok()?;
    const ALLOWED_LABELS: &[&str] = &[
        "CERTIFICATE",
        "TRUSTED CERTIFICATE",
        "X509 CERTIFICATE",
        "CERTIFICATE REQUEST",
        "NEW CERTIFICATE REQUEST",
        "PKCS7",
        "X509 CRL",
    ];
    let mut out = Zeroizing::new(Vec::new());
    let mut capturing_end: Option<String> = None;

    for line in text.split_inclusive('\n') {
        let trimmed = line.trim();
        if let Some(expected_end) = &capturing_end {
            // Reject nested BEGIN markers, mismatched END markers, or private-key lines inside a block.
            if trimmed.contains("PRIVATE KEY")
                || trimmed.starts_with("-----BEGIN ")
                || (trimmed.starts_with("-----END ") && trimmed != expected_end)
            {
                return None;
            }
            out.extend_from_slice(line.as_bytes());
            if trimmed == expected_end {
                if !line.ends_with('\n') {
                    out.push(b'\n');
                }
                capturing_end = None;
            }
        } else if let Some(rest) = trimmed.strip_prefix("-----BEGIN ")
            && let Some(label) = rest.strip_suffix("-----")
            && ALLOWED_LABELS.contains(&label)
        {
            out.extend_from_slice(line.as_bytes());
            if !line.ends_with('\n') {
                out.push(b'\n');
            }
            capturing_end = Some(format!("-----END {label}-----"));
        }
    }

    // Reject unclosed blocks or files containing no public certificate blocks.
    if capturing_end.is_some() || out.is_empty() {
        return None;
    }
    Some(out)
}

/// Fast path to decide whether opening `path` in IDE should skip text-editor loading
/// and go directly through preview preparation without an extra roundtrip for ordinary code.
pub fn path_prefers_auto_preview(path: &str, extra_plugin_mime: Option<&str>) -> bool {
    let ext = normalized_extension(path);
    if is_renderable_font_extension(&ext) || detect_archive_kind_by_path(path).is_some() {
        return true;
    }
    if matches!(
        ext.as_str(),
        "sqlite"
            | "sqlite3"
            | "db"
            | "db3"
            | "pdf"
            | "der"
            | "exe"
            | "dll"
            | "elf"
            | "so"
            | "dylib"
            | "macho"
            | "bin"
            | "o"
            | "png"
            | "jpg"
            | "jpeg"
            | "gif"
            | "webp"
            | "bmp"
            | "dib"
            | "ico"
            | "tif"
            | "tiff"
    ) {
        return true;
    }
    extra_plugin_mime.is_some_and(|mime| !is_text_like_mime(mime))
}

/// Returns true when a text-editable file can be toggled into preview mode in the IDE tab bar.
pub fn path_supports_toggle_preview(path: &str, extra_plugin_mime: Option<&str>) -> bool {
    let ext = normalized_extension(path);
    matches!(ext.as_str(), "pem" | "crt" | "cer" | "svg") || extra_plugin_mime.is_some()
}

/// Classifies an IDE file path and optional prefix bytes into a preview target.
pub fn classify_ide_preview(
    path: &str,
    header: &[u8],
    extra_plugin_mime: Option<&str>,
) -> Option<IdePreviewClassification> {
    let ext = normalized_extension(path);

    let is_sqlite = matches!(ext.as_str(), "sqlite" | "sqlite3")
        || (matches!(ext.as_str(), "db" | "db3") && header.starts_with(SQLITE_HEADER_MAGIC))
        || (ext.is_empty() && header.starts_with(SQLITE_HEADER_MAGIC));
    if is_sqlite {
        return Some(IdePreviewClassification {
            target: IdePreviewTarget::Sqlite,
            mime_type: "application/vnd.sqlite3".into(),
            auto_preview: true,
        });
    }

    if ext == "pdf" || header.starts_with(b"%PDF-") {
        return Some(IdePreviewClassification {
            target: IdePreviewTarget::PluginDocument,
            mime_type: "application/pdf".into(),
            auto_preview: true,
        });
    }

    if let Some(mime) = inspection_mime_type(&ext, header) {
        if mime == "application/pkix-cert" {
            let is_binary_der =
                ext == "der" || crate::text::check_text_prefix(header, None).is_err();
            if !is_binary_der {
                // Reject obvious key-only PEM headers early so private keys stay out of preview.
                if let Ok(text) = std::str::from_utf8(header)
                    && text.contains("PRIVATE KEY-----")
                    && !text.contains("CERTIFICATE-----")
                    && !text.contains("CERTIFICATE REQUEST-----")
                    && !text.contains("PKCS7-----")
                    && !text.contains("X509 CRL-----")
                {
                    return None;
                }
            }
            return Some(IdePreviewClassification {
                target: IdePreviewTarget::PluginDocument,
                mime_type: mime.into(),
                auto_preview: is_binary_der,
            });
        }
        return Some(IdePreviewClassification {
            target: IdePreviewTarget::PluginDocument,
            mime_type: mime.into(),
            auto_preview: true,
        });
    }

    if let Some(mime) = detect_raster_image_mime(&ext, header) {
        return Some(IdePreviewClassification {
            target: IdePreviewTarget::Image,
            mime_type: mime.into(),
            auto_preview: true,
        });
    }

    if ext == "svg" {
        return Some(IdePreviewClassification {
            target: IdePreviewTarget::Image,
            mime_type: "image/svg+xml".into(),
            auto_preview: false,
        });
    }

    if is_renderable_font_extension(&ext) {
        return Some(IdePreviewClassification {
            target: IdePreviewTarget::Font,
            mime_type: font_mime_type(&ext, "application/octet-stream"),
            auto_preview: true,
        });
    }

    if let Some(archive_kind) = detect_archive_kind(path, header) {
        return Some(IdePreviewClassification {
            target: IdePreviewTarget::Archive,
            mime_type: archive_kind.mime_type().into(),
            auto_preview: true,
        });
    }

    if let Some(mime) = extra_plugin_mime {
        return Some(IdePreviewClassification {
            target: IdePreviewTarget::PluginDocument,
            mime_type: mime.to_string(),
            auto_preview: !is_text_like_mime(mime),
        });
    }

    None
}

fn sanitize_preview_extension(path: &str) -> String {
    let raw = Path::new(path)
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or("bin");
    let cleaned: String = raw
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric())
        .take(16)
        .collect();
    if cleaned.is_empty() {
        "bin".into()
    } else {
        cleaned.to_ascii_lowercase()
    }
}

fn check_private_preview_root(root: &Path) -> Result<(), IdeFileError> {
    let metadata = std::fs::symlink_metadata(root)
        .map_err(|error| IdeFileError::new(IdeFileErrorKind::Other, error.to_string()))?;
    if !metadata.is_dir() {
        return Err(IdeFileError::new(
            IdeFileErrorKind::Other,
            "Preview temp root is not a directory",
        ));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let owner = tempfile::tempfile()
            .and_then(|f| f.metadata())
            .map_err(|error| IdeFileError::new(IdeFileErrorKind::Other, error.to_string()))?
            .uid();
        if metadata.uid() != owner || metadata.mode() & 0o077 != 0 {
            return Err(IdeFileError::new(
                IdeFileErrorKind::PermissionDenied,
                "Preview temp directory has unsafe ownership or permissions",
            ));
        }
    }
    Ok(())
}

fn ensure_ide_preview_temp_dir() -> Result<PathBuf, IdeFileError> {
    let dir = std::env::temp_dir().join("oxideterm-ide-preview");
    let mut builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    match builder.create(&dir) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            check_private_preview_root(&dir)?;
        }
        Err(error) => {
            return Err(IdeFileError::new(
                IdeFileErrorKind::Other,
                error.to_string(),
            ));
        }
    }
    Ok(dir)
}

fn enforce_private_file_permissions(path: &Path) -> Result<(), IdeFileError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
            .map_err(|error| IdeFileError::new(IdeFileErrorKind::Other, error.to_string()))?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

/// Materializes an in-memory buffer into a verified private `0o700`/`0o600` temp asset
/// for inline IDE preview. For PEM certificate previews, strips any private key blocks
/// before writing to disk.
pub fn write_ide_preview_temp_asset(
    path: &str,
    bytes: &[u8],
    mime_type: String,
    target: IdePreviewTarget,
) -> Result<PreviewAssetOwner, IdeFileError> {
    let sanitized_pem = if mime_type == "application/pkix-cert"
        && crate::text::check_text_prefix(bytes, None).is_ok()
    {
        let Some(certs_only) = extract_pem_certificates_only(bytes) else {
            return Err(IdeFileError::new(
                IdeFileErrorKind::Unsupported,
                "No public certificate blocks found in PEM file",
            ));
        };
        Some(certs_only)
    } else {
        None
    };
    let payload: &[u8] = sanitized_pem.as_deref().map(Vec::as_slice).unwrap_or(bytes);

    let preview_dir = ensure_ide_preview_temp_dir()?;
    let ext = sanitize_preview_extension(path);
    let local_path = preview_dir.join(format!("preview-{}.{ext}", uuid::Uuid::new_v4().simple()));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options
        .open(&local_path)
        .map_err(|error| IdeFileError::new(IdeFileErrorKind::Other, error.to_string()))?;
    use std::io::Write;
    if let Err(error) = file.write_all(payload).and_then(|()| file.flush()) {
        let _ = std::fs::remove_file(&local_path);
        return Err(IdeFileError::new(
            IdeFileErrorKind::Other,
            error.to_string(),
        ));
    }
    let asset_kind = match target {
        IdePreviewTarget::Image => PreviewAssetKind::Image,
        IdePreviewTarget::Font => PreviewAssetKind::Font,
        IdePreviewTarget::Archive | IdePreviewTarget::PluginDocument | IdePreviewTarget::Sqlite => {
            PreviewAssetKind::Document
        }
    };
    Ok(PreviewAssetOwner::owned_temp(
        local_path, mime_type, asset_kind,
    ))
}

fn is_pem_secret_or_cert_candidate(path: &str, header: &[u8]) -> bool {
    let ext = normalized_extension(path);
    if matches!(ext.as_str(), "pem" | "key" | "crt" | "cer" | "p12" | "pfx") {
        return true;
    }
    if let Ok(text) = std::str::from_utf8(header) {
        return text.contains("-----BEGIN ")
            && (text.contains("PRIVATE KEY-----") || text.contains("CERTIFICATE-----"));
    }
    false
}

/// Checks whether a prefix can be safely decoded by the UTF-8 chunked stream previewer.
/// Rejects UTF-16/UTF-32 BOMs, embedded NUL bytes, and non-UTF-8 binary encodings.
fn is_utf8_streamable_prefix(prefix: &[u8]) -> bool {
    if prefix.is_empty() {
        return true;
    }
    if prefix.starts_with(&[0xFF, 0xFE])
        || prefix.starts_with(&[0xFE, 0xFF])
        || prefix.starts_with(&[0x00, 0x00, 0xFE, 0xFF])
    {
        return false;
    }
    if memchr::memchr(0, prefix).is_some() {
        return false;
    }
    if crate::text::check_text_prefix(prefix, None).is_err() {
        return false;
    }
    match std::str::from_utf8(prefix) {
        Ok(_) => true,
        Err(err) => err.error_len().is_none(),
    }
}

impl NodeAgentIdeFileSystem {
    pub async fn read_file_prefix(
        &self,
        node_id: &str,
        path: &str,
    ) -> Result<Zeroizing<Vec<u8>>, IdeFileError> {
        let node = NodeId::new(node_id.to_owned());
        self.ensure_ide_session_for_node(&node).await?;
        if let Some(session) = self.agent_session(&node).await? {
            return session
                .read_file_prefix(path)
                .await
                .map_err(ide_error_from_agent_error);
        }
        self.sftp.read_file_prefix(node_id, path).await
    }

    /// Reads a bounded byte range from the active IDE backend (Agent/Shell-to-IDE or SFTP/local)
    /// and optionally validates that the remote file identity has not changed since preview began.
    pub async fn read_file_range(
        &self,
        location: IdeLocation,
        offset: u64,
        max_bytes: usize,
        expected_identity: Option<&IdeStreamIdentity>,
        cancel: watch::Receiver<bool>,
    ) -> Result<IdeFileRangeChunk, IdeFileError> {
        let max_bytes = max_bytes.clamp(1, 1024 * 1024);
        if *cancel.borrow() || cancel.has_changed().is_err() {
            return Err(IdeFileError::new(
                IdeFileErrorKind::Cancelled,
                "Preview cancelled",
            ));
        }
        let chunk = match location {
            IdeLocation::Remote { node_id, path } => {
                let node = NodeId::new(node_id.clone());
                self.ensure_ide_session_for_node(&node).await?;
                if let Some(session) = self.agent_session(&node).await? {
                    session
                        .read_file_range_chunk(&path, offset, max_bytes, &cancel)
                        .await?
                } else {
                    self.sftp
                        .read_file_range(&node_id, &path, offset, max_bytes)
                        .await?
                }
            }
            IdeLocation::Local { path } => {
                use tokio::io::{AsyncReadExt, AsyncSeekExt};
                let mut file = tokio::fs::File::open(&path).await.map_err(|error| {
                    IdeFileError::new(IdeFileErrorKind::Other, error.to_string())
                })?;
                let meta = file.metadata().await.map_err(|error| {
                    IdeFileError::new(IdeFileErrorKind::Other, error.to_string())
                })?;
                let total_size = meta.len();
                let version = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_nanos().to_string());
                if offset > total_size {
                    return Err(IdeFileError::new(
                        IdeFileErrorKind::Conflict,
                        "Local file changed during preview",
                    ));
                }
                file.seek(std::io::SeekFrom::Start(offset))
                    .await
                    .map_err(|error| {
                        IdeFileError::new(IdeFileErrorKind::Other, error.to_string())
                    })?;
                let read_len = total_size.saturating_sub(offset).min(max_bytes as u64);
                let mut bytes = Zeroizing::new(Vec::with_capacity(read_len as usize));
                file.take(read_len)
                    .read_to_end(&mut bytes)
                    .await
                    .map_err(|error| {
                        IdeFileError::new(IdeFileErrorKind::Other, error.to_string())
                    })?;
                let eof =
                    bytes.is_empty() || offset.saturating_add(bytes.len() as u64) >= total_size;
                IdeFileRangeChunk {
                    bytes,
                    total_size,
                    eof,
                    identity: IdeStreamIdentity {
                        canonical_path: path.to_string_lossy().into_owned(),
                        size: total_size,
                        version,
                    },
                }
            }
        };
        if let Some(expected) = expected_identity
            && &chunk.identity != expected
        {
            return Err(IdeFileError::new(
                IdeFileErrorKind::Conflict,
                "Remote file changed during preview",
            ));
        }
        Ok(chunk)
    }

    async fn stat_optional_path(
        &self,
        node: &NodeId,
        path: &str,
    ) -> Result<Option<OptionalPathStat>, IdeFileError> {
        if let Some(session) = self.agent_session(node).await? {
            let stat = session
                .stat(path)
                .await
                .map_err(ide_error_from_agent_error)?;
            return Ok(stat.exists.then(|| OptionalPathStat {
                canonical_path: path.to_owned(),
                is_dir: stat.file_type.as_deref() == Some("directory"),
                size: stat.size,
                mtime: stat.mtime,
            }));
        }
        self.sftp.stat_optional_path(node, path).await
    }

    async fn sqlite_snapshot_ready(
        &self,
        node: &NodeId,
        canonical_path: &str,
    ) -> Result<bool, IdeFileError> {
        for suffix in ["-wal", "-journal"] {
            let sidecar = format!("{canonical_path}{suffix}");
            match self.stat_optional_path(node, &sidecar).await? {
                // Fail closed when sidecar size is unknown (`None`) or non-zero.
                Some(stat) if stat.size != Some(0) => return Ok(false),
                Some(_) | None => {}
            }
        }
        Ok(true)
    }

    /// Inspects and downloads a remote file for inline IDE preview or read-only SQLite inspection
    /// across all IDE access modes (Remote Agent, SSH commands, Shell-to-IDE, and SFTP).
    pub async fn prepare_preview(
        &self,
        location: IdeLocation,
        max_preview_size: u64,
        force_preview: bool,
        extra_plugin_mime: Option<String>,
        cancel: watch::Receiver<bool>,
        progress: watch::Sender<(u64, u64)>,
    ) -> Result<IdePreviewPrepare, IdeFileError> {
        let (node, path) = remote_location(&location)?;
        let audit_context = self.file_audit_context(&node);
        let audit = oxideterm_audit::AuditOperation::in_context(
            audit_context.as_ref(),
            oxideterm_audit::AuditCategory::File,
            "file_preview",
            Some(&path),
        );
        let result = self
            .prepare_preview_inner(
                location,
                &node,
                &path,
                max_preview_size.max(1),
                force_preview,
                extra_plugin_mime.as_deref(),
                cancel,
                progress,
            )
            .await;
        use oxideterm_audit::{AuditEvidence, AuditOutcome};
        let outcome = match &result {
            Ok(_) => AuditOutcome::Succeeded,
            Err(error) if error.kind == IdeFileErrorKind::Cancelled => AuditOutcome::Cancelled,
            Err(error) if error.kind == IdeFileErrorKind::Disconnected => AuditOutcome::Interrupted,
            Err(_) => AuditOutcome::Failed,
        };
        audit.finish(outcome, AuditEvidence::Protocol, None, None);
        result
    }

    #[allow(clippy::too_many_arguments)]
    async fn prepare_preview_inner(
        &self,
        location: IdeLocation,
        node: &NodeId,
        path: &str,
        max_preview_size: u64,
        force_preview: bool,
        extra_plugin_mime: Option<&str>,
        cancel: watch::Receiver<bool>,
        progress: watch::Sender<(u64, u64)>,
    ) -> Result<IdePreviewPrepare, IdeFileError> {
        if *cancel.borrow() || cancel.has_changed().is_err() {
            return Err(IdeFileError::new(
                IdeFileErrorKind::Cancelled,
                "Preview cancelled",
            ));
        }
        self.ensure_ide_session_for_node(node).await?;
        let Some(main_stat) = self.stat_optional_path(node, path).await? else {
            return Err(IdeFileError::new(
                IdeFileErrorKind::NotFound,
                path.to_string(),
            ));
        };
        if main_stat.is_dir {
            return Err(IdeFileError::new(
                IdeFileErrorKind::Unsupported,
                "Is a directory",
            ));
        }

        let Some(main_size) = main_stat.size else {
            return Err(IdeFileError::new(
                IdeFileErrorKind::Unsupported,
                "Unable to determine remote file size",
            ));
        };

        let prefix = if main_size == 0 {
            Zeroizing::new(Vec::new())
        } else {
            self.read_file_prefix(&node.0, path).await?
        };
        let classification = classify_ide_preview(path, &prefix, extra_plugin_mime);
        let should_inline_preview = classification
            .as_ref()
            .is_some_and(|c| force_preview || c.auto_preview);
        if !should_inline_preview {
            // Fall back to chunked read-only streaming for oversized UTF-8 text/log files,
            // never streaming private-key/PEM candidates into ordinary preview page buffers.
            if main_size > oxideterm_ide_core::MAX_EDITABLE_FILE_SIZE
                && !is_pem_secret_or_cert_candidate(path, &prefix)
                && is_utf8_streamable_prefix(&prefix)
            {
                let first_chunk = self
                    .read_file_range(location, 0, IDE_TEXT_STREAM_PAGE_BYTES, None, cancel)
                    .await?;
                let ext = normalized_extension(path);
                let language = extension_to_language(&ext).unwrap_or_else(|| "text".into());
                return Ok(IdePreviewPrepare::TextStream {
                    mime_type: "text/plain".into(),
                    language,
                    total_size: first_chunk.total_size,
                    first_chunk,
                });
            }
            return Ok(IdePreviewPrepare::OpenAsText);
        }
        let classification = classification.expect("checked classification");

        let effective_max_size = if classification.target == IdePreviewTarget::Font {
            max_preview_size.min(MAX_FONT_PREVIEW_BYTES)
        } else {
            max_preview_size
        };
        if main_size > effective_max_size {
            return Err(IdeFileError::new(
                IdeFileErrorKind::TooLarge,
                format!("File is too large to preview ({main_size} > {effective_max_size})"),
            ));
        }

        // Watch progress and cancel transfer immediately if a growing remote file exceeds `max_preview_size`.
        let (bounded_cancel_tx, bounded_cancel_rx) = watch::channel(false);
        let (inner_progress_tx, mut inner_progress_rx) = watch::channel((0u64, 0u64));
        let mut outer_cancel = cancel;
        let size_exceeded = Arc::new(AtomicBool::new(false));
        let size_exceeded_watch = Arc::clone(&size_exceeded);
        let outer_progress = progress;
        let cancel_forwarder = tokio::spawn(async move {
            loop {
                tokio::select! {
                    changed = outer_cancel.changed() => {
                        if changed.is_err() || *outer_cancel.borrow() {
                            bounded_cancel_tx.send_replace(true);
                            break;
                        }
                    }
                    prog = inner_progress_rx.changed() => {
                        if prog.is_err() {
                            break;
                        }
                        let (done, total) = *inner_progress_rx.borrow_and_update();
                        outer_progress.send_replace((done, total));
                        if done > effective_max_size || total > effective_max_size {
                            size_exceeded_watch.store(true, Ordering::Release);
                            bounded_cancel_tx.send_replace(true);
                            break;
                        }
                    }
                }
            }
        });

        struct AbortOnDrop(JoinHandle<()>);
        impl Drop for AbortOnDrop {
            fn drop(&mut self) {
                self.0.abort();
            }
        }
        let _forwarder_guard = AbortOnDrop(cancel_forwarder);

        if classification.target == IdePreviewTarget::Sqlite {
            let Some(main_mtime) = main_stat.mtime else {
                return Err(IdeFileError::new(
                    IdeFileErrorKind::Unsupported,
                    SQLITE_SNAPSHOT_REQUIRED_KEY,
                ));
            };
            let canonical_path = main_stat.canonical_path.clone();
            let canonical_location = IdeLocation::remote(node.0.clone(), canonical_path.clone());
            if !self.sqlite_snapshot_ready(node, &canonical_path).await? {
                return Err(IdeFileError::new(
                    IdeFileErrorKind::Unsupported,
                    SQLITE_SNAPSHOT_REQUIRED_KEY,
                ));
            }
            let file_name = Path::new(path)
                .file_name()
                .and_then(|name| name.to_str())
                .filter(|name| !name.is_empty())
                .unwrap_or("database.sqlite")
                .to_string();
            let safe_name = sanitize_external_edit_filename(&file_name);
            let session_tag = format!("ide-sqlite-{}", uuid::Uuid::new_v4());
            let temp_dir = create_secure_edit_dir(&session_tag)
                .map_err(|error| IdeFileError::new(IdeFileErrorKind::Other, error.to_string()))?;
            let snapshot_dir = IdeSqliteSnapshotDir::new(temp_dir.clone());
            let local_path = temp_dir.join(&safe_name);

            if let Err(err) = self
                .transfer_file(
                    canonical_location,
                    local_path.clone(),
                    TransferDirection::Download,
                    false,
                    bounded_cancel_rx,
                    inner_progress_tx,
                )
                .await
            {
                if size_exceeded.load(Ordering::Acquire) {
                    return Err(IdeFileError::new(
                        IdeFileErrorKind::TooLarge,
                        format!("File is too large to preview (> {max_preview_size})"),
                    ));
                }
                return Err(err);
            }
            enforce_private_file_permissions(&local_path)?;

            let downloaded_len = tokio::fs::metadata(&local_path)
                .await
                .map_err(|error| IdeFileError::new(IdeFileErrorKind::Other, error.to_string()))?
                .len();
            if downloaded_len > max_preview_size {
                return Err(IdeFileError::new(
                    IdeFileErrorKind::TooLarge,
                    format!("File is too large to preview ({downloaded_len} > {max_preview_size})"),
                ));
            }
            let after_stat = self.stat_optional_path(node, &canonical_path).await?;
            let consistent = self.sqlite_snapshot_ready(node, &canonical_path).await?
                && after_stat.is_some_and(|after| {
                    after.canonical_path == canonical_path
                        && after.size == Some(main_size)
                        && after.mtime == Some(main_mtime)
                })
                && downloaded_len == main_size;
            if !consistent {
                return Err(IdeFileError::new(
                    IdeFileErrorKind::Unsupported,
                    SQLITE_SNAPSHOT_REQUIRED_KEY,
                ));
            }

            return Ok(IdePreviewPrepare::SqliteSnapshot {
                snapshot_dir,
                local_path,
                file_name,
                size_bytes: downloaded_len,
            });
        }

        let preview_dir = ensure_ide_preview_temp_dir()?;
        let ext = sanitize_preview_extension(path);
        let local_path =
            preview_dir.join(format!("preview-{}.{ext}", uuid::Uuid::new_v4().simple()));
        let mut temp_guard = TempFileGuard::new(local_path.clone());
        if let Err(err) = self
            .transfer_file(
                location,
                local_path.clone(),
                TransferDirection::Download,
                false,
                bounded_cancel_rx.clone(),
                inner_progress_tx,
            )
            .await
        {
            if size_exceeded.load(Ordering::Acquire) {
                return Err(IdeFileError::new(
                    IdeFileErrorKind::TooLarge,
                    format!("File is too large to preview (> {effective_max_size})"),
                ));
            }
            return Err(err);
        }
        enforce_private_file_permissions(&local_path)?;

        // Validate final downloaded size before any full-file read (including PEM, font, or archive).
        let downloaded_len = tokio::fs::metadata(&local_path)
            .await
            .map_err(|error| IdeFileError::new(IdeFileErrorKind::Other, error.to_string()))?
            .len();
        if downloaded_len > effective_max_size {
            return Err(IdeFileError::new(
                IdeFileErrorKind::TooLarge,
                format!("File is too large to preview ({downloaded_len} > {effective_max_size})"),
            ));
        }

        // Strip private keys from downloaded PEM certificate files before exposing to plugins.
        if classification.mime_type == "application/pkix-cert"
            && crate::text::check_text_prefix(&prefix, None).is_ok()
        {
            let raw =
                Zeroizing::new(tokio::fs::read(&local_path).await.map_err(|error| {
                    IdeFileError::new(IdeFileErrorKind::Other, error.to_string())
                })?);
            let Some(certs_only) = extract_pem_certificates_only(&raw) else {
                return Err(IdeFileError::new(
                    IdeFileErrorKind::Unsupported,
                    "No public certificate blocks found in PEM file",
                ));
            };
            tokio::fs::write(&local_path, certs_only.as_slice())
                .await
                .map_err(|error| IdeFileError::new(IdeFileErrorKind::Other, error.to_string()))?;
            enforce_private_file_permissions(&local_path)?;
        }

        match classification.target {
            IdePreviewTarget::Font => {
                let raw = tokio::fs::read(&local_path).await.map_err(|error| {
                    IdeFileError::new(IdeFileErrorKind::Other, error.to_string())
                })?;
                drop(temp_guard);
                // Normalize WOFF 1.0 containers off the UI thread before delivering SFNT bytes.
                let bytes = tokio::task::spawn_blocking(move || normalize_preview_font_bytes(raw))
                    .await
                    .map_err(|error| IdeFileError::new(IdeFileErrorKind::Other, error.to_string()))?
                    .ok_or_else(|| {
                        IdeFileError::new(
                            IdeFileErrorKind::Unsupported,
                            "Unsupported or invalid font container",
                        )
                    })?;
                Ok(IdePreviewPrepare::Font {
                    mime_type: classification.mime_type,
                    bytes,
                    size_bytes: downloaded_len,
                })
            }
            IdePreviewTarget::Archive => {
                let archive_guard = temp_guard;
                let archive_name = path.to_owned();
                let archive_cancel = bounded_cancel_rx;
                let info = tokio::task::spawn_blocking(move || {
                    let guard = archive_guard;
                    let archive_path = guard.0.as_ref().expect("temp file guard holds path");
                    list_ide_archive_contents_cancellable(
                        archive_path,
                        &archive_name,
                        downloaded_len,
                        Some(&archive_cancel),
                    )
                })
                .await
                .map_err(|error| IdeFileError::new(IdeFileErrorKind::Other, error.to_string()))??;
                let has_entry_compressed =
                    info.entries.iter().any(|entry| entry.compressed_size > 0);
                let is_compressed_archive = info.compressed_size > 0;
                Ok(IdePreviewPrepare::Archive {
                    mime_type: classification.mime_type,
                    info: Arc::new(info),
                    has_entry_compressed,
                    is_compressed_archive,
                    size_bytes: downloaded_len,
                })
            }
            IdePreviewTarget::Image
            | IdePreviewTarget::PluginDocument
            | IdePreviewTarget::Sqlite => {
                let asset_kind = match classification.target {
                    IdePreviewTarget::Image => PreviewAssetKind::Image,
                    IdePreviewTarget::PluginDocument | IdePreviewTarget::Sqlite => {
                        PreviewAssetKind::Document
                    }
                    IdePreviewTarget::Font | IdePreviewTarget::Archive => unreachable!(),
                };
                let owned_path = temp_guard.take().expect("temp file guard holds path");
                let asset =
                    PreviewAssetOwner::owned_temp(owned_path, classification.mime_type, asset_kind);
                Ok(IdePreviewPrepare::Inline {
                    target: classification.target,
                    asset,
                    size_bytes: downloaded_len,
                })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_binary_preview_targets_and_auto_preview_defaults() {
        let cases: &[(
            &str,
            &[u8],
            Option<&str>,
            Option<(IdePreviewTarget, &str, bool)>,
        )] = &[
            (
                "/app/data.sqlite",
                b"SQLite format 3\0rest",
                None,
                Some((IdePreviewTarget::Sqlite, "application/vnd.sqlite3", true)),
            ),
            (
                "/app/cache.db",
                b"SQLite format 3\0rest",
                None,
                Some((IdePreviewTarget::Sqlite, "application/vnd.sqlite3", true)),
            ),
            ("/app/plain.db", b"not sqlite text", None, None),
            (
                "/docs/manual.pdf",
                b"%PDF-1.7\n",
                None,
                Some((IdePreviewTarget::PluginDocument, "application/pdf", true)),
            ),
            (
                "/usr/bin/mytool",
                b"\x7fELF\x02\x01\x01\x00",
                None,
                Some((
                    IdePreviewTarget::PluginDocument,
                    "application/x-oxideterm-binary",
                    true,
                )),
            ),
            (
                "/etc/ssl/server.pem",
                b"-----BEGIN CERTIFICATE-----\nMII...",
                None,
                Some((
                    IdePreviewTarget::PluginDocument,
                    "application/pkix-cert",
                    false,
                )),
            ),
            (
                "/etc/ssl/private.pem",
                b"-----BEGIN PRIVATE KEY-----\nMII...",
                None,
                None,
            ),
            (
                "/etc/ssl/server.der",
                b"\x30\x82\x01\x00",
                None,
                Some((
                    IdePreviewTarget::PluginDocument,
                    "application/pkix-cert",
                    true,
                )),
            ),
            (
                "/assets/logo.png",
                b"\x89PNG\r\n\x1a\n",
                None,
                Some((IdePreviewTarget::Image, "image/png", true)),
            ),
            (
                "/assets/icon.svg",
                b"<svg xmlns=\"http://www.w3.org/2000/svg\"></svg>",
                None,
                Some((IdePreviewTarget::Image, "image/svg+xml", false)),
            ),
            (
                "/assets/fonts/Inter.woff",
                b"wOFF\x00\x01\x00\x00",
                None,
                Some((IdePreviewTarget::Font, "font/woff", true)),
            ),
            (
                "/assets/fonts/JetBrainsMono.ttf",
                b"\x00\x01\x00\x00",
                None,
                Some((IdePreviewTarget::Font, "font/ttf", true)),
            ),
            (
                "/dist/release.tar.gz",
                b"\x1f\x8b\x08\x00",
                None,
                Some((IdePreviewTarget::Archive, "application/gzip", true)),
            ),
            (
                "/dist/bundle.zip",
                b"PK\x03\x04",
                None,
                Some((IdePreviewTarget::Archive, "application/zip", true)),
            ),
            (
                "/data/report.parquet",
                b"PAR1",
                Some("application/vnd.apache.parquet"),
                Some((
                    IdePreviewTarget::PluginDocument,
                    "application/vnd.apache.parquet",
                    true,
                )),
            ),
            ("/src/main.rs", b"fn main() {}\n", None, None),
        ];

        for &(path, header, extra_mime, expected) in cases {
            let actual = classify_ide_preview(path, header, extra_mime)
                .map(|c| (c.target, c.mime_type, c.auto_preview));
            let expected = expected.map(|(t, m, a)| (t, m.to_string(), a));
            assert_eq!(actual, expected, "path={path}");
        }
    }

    #[test]
    fn pem_certificate_extractor_strips_private_keys_and_rejects_key_only_files() {
        let mixed = concat!(
            "-----BEGIN PRIVATE KEY-----\n",
            "SUPER_SECRET_KEY_MATERIAL\n",
            "-----END PRIVATE KEY-----\n",
            "-----BEGIN CERTIFICATE-----\n",
            "PUBLIC_CERT_BODY\n",
            "-----END CERTIFICATE-----\n",
        );
        let extracted = extract_pem_certificates_only(mixed.as_bytes()).unwrap();
        let text = std::str::from_utf8(&extracted).unwrap();
        assert!(text.contains("PUBLIC_CERT_BODY"));
        assert!(!text.contains("SUPER_SECRET_KEY_MATERIAL"));
        assert!(!text.contains("PRIVATE KEY"));

        let key_only =
            "-----BEGIN OPENSSH PRIVATE KEY-----\nSECRET\n-----END OPENSSH PRIVATE KEY-----\n";
        assert!(extract_pem_certificates_only(key_only.as_bytes()).is_none());

        // Nested private-key block inside a certificate wrapper must be rejected.
        let nested = concat!(
            "-----BEGIN CERTIFICATE-----\n",
            "-----BEGIN PRIVATE KEY-----\n",
            "SECRET\n",
            "-----END PRIVATE KEY-----\n",
            "-----END CERTIFICATE-----\n",
        );
        assert!(extract_pem_certificates_only(nested.as_bytes()).is_none());
        assert!(is_pem_secret_or_cert_candidate(
            "/etc/ssl/server.pem",
            b"-----BEGIN PRIVATE KEY-----\n"
        ));
        assert!(!is_utf8_streamable_prefix(&[0xFF, 0xFE, b'h', 0x00]));
        assert!(is_utf8_streamable_prefix("hello 世界".as_bytes()));
    }

    #[test]
    fn fast_path_skips_ordinary_text_and_editable_preview_files() {
        assert!(!path_prefers_auto_preview("/src/lib.rs", None));
        assert!(!path_prefers_auto_preview("/etc/ssl/cert.pem", None));
        assert!(!path_prefers_auto_preview("/assets/logo.svg", None));
        assert!(!path_prefers_auto_preview("/usr/bin/mytool", None));

        assert!(path_prefers_auto_preview("/docs/spec.pdf", None));
        assert!(path_prefers_auto_preview("/assets/shot.png", None));
        assert!(path_prefers_auto_preview("/assets/Inter.ttf", None));
        assert!(!path_prefers_auto_preview("/assets/Inter.woff2", None));
        assert!(path_prefers_auto_preview("/dist/app.tar.gz", None));
        assert!(path_prefers_auto_preview("/dist/app.zip", None));
        assert!(path_prefers_auto_preview("/data/app.sqlite3", None));
        assert!(path_prefers_auto_preview("/lib/foo.so", None));
        assert!(path_prefers_auto_preview(
            "/data/custom.binfmt",
            Some("application/x-custom")
        ));
        assert!(!path_prefers_auto_preview(
            "/docs/diagram.mmd",
            Some("text/x-mermaid")
        ));

        assert!(path_supports_toggle_preview("/etc/ssl/cert.pem", None));
        assert!(path_supports_toggle_preview("/assets/logo.svg", None));
        assert!(path_supports_toggle_preview(
            "/docs/diagram.mmd",
            Some("text/x-mermaid")
        ));
        assert!(!path_supports_toggle_preview("/src/lib.rs", None));
    }

    #[test]
    fn lists_tar_gz_archive_entries_with_counts_and_sizes() {
        let dir = tempfile::tempdir().unwrap();
        let archive_path = dir.path().join("release.tar.gz");
        {
            let file = std::fs::File::create(&archive_path).unwrap();
            let encoder = flate2::write::GzEncoder::new(file, flate2::Compression::fast());
            let mut builder = tar::Builder::new(encoder);

            let mut dir_header = tar::Header::new_gnu();
            dir_header.set_entry_type(tar::EntryType::Directory);
            dir_header.set_size(0);
            dir_header.set_mtime(1_700_000_000);
            dir_header.set_cksum();
            builder
                .append_data(&mut dir_header, "pkg/", std::io::empty())
                .unwrap();

            let payload = b"hello archive preview\n";
            let mut file_header = tar::Header::new_gnu();
            file_header.set_entry_type(tar::EntryType::Regular);
            file_header.set_size(payload.len() as u64);
            file_header.set_mtime(1_700_000_000);
            file_header.set_cksum();
            builder
                .append_data(&mut file_header, "pkg/README.md", &payload[..])
                .unwrap();
            builder.into_inner().unwrap().finish().unwrap();
        }
        let disk_len = std::fs::metadata(&archive_path).unwrap().len();
        let info = list_ide_archive_contents(&archive_path, "release.tar.gz", disk_len).unwrap();
        assert_eq!(info.total_dirs, 1);
        assert_eq!(info.total_files, 1);
        assert_eq!(info.total_size, 22);
        assert_eq!(info.compressed_size, disk_len);
        assert_eq!(info.entries.len(), 2);
        assert!(info.entries[0].is_dir);
        assert_eq!(info.entries[1].name, "README.md");
        assert_eq!(info.entries[1].path, "pkg/README.md");
        assert!(info.entries[1].modified.is_some());
    }
}
