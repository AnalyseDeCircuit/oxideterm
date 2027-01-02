// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use oxideterm_preview::{PreviewAssetKind, PreviewAssetOwner, inspection_mime_type};
use oxideterm_sftp::{TransferDirection, create_secure_edit_dir, sanitize_external_edit_filename};
use std::path::Path;
use zeroize::Zeroizing;

pub const SQLITE_SNAPSHOT_REQUIRED_KEY: &str = "file_preview.sqlite_snapshot_required";
const SQLITE_HEADER_MAGIC: &[u8] = b"SQLite format 3\0";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IdePreviewTarget {
    /// Rendered inline inside the IDE tab as an image.
    Image,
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

#[derive(Debug)]
pub enum IdePreviewPrepare {
    /// File should continue through the normal IDE text editor path.
    OpenAsText,
    /// Inline preview inside the IDE tab (image or plugin document viewer).
    Inline {
        target: IdePreviewTarget,
        asset: PreviewAssetOwner,
        size_bytes: u64,
    },
    /// Verified read-only SQLite snapshot ready for the built-in SQLite workbench.
    SqliteSnapshot {
        snapshot_dir: IdeSqliteSnapshotDir,
        local_path: PathBuf,
        file_name: String,
        size_bytes: u64,
    },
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
        IdePreviewTarget::PluginDocument | IdePreviewTarget::Sqlite => PreviewAssetKind::Document,
    };
    Ok(PreviewAssetOwner::owned_temp(
        local_path, mime_type, asset_kind,
    ))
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
        let Some(classification) = classify_ide_preview(path, &prefix, extra_plugin_mime) else {
            return Ok(IdePreviewPrepare::OpenAsText);
        };
        if !force_preview && !classification.auto_preview {
            return Ok(IdePreviewPrepare::OpenAsText);
        }

        if main_size > max_preview_size {
            return Err(IdeFileError::new(
                IdeFileErrorKind::TooLarge,
                format!("File is too large to preview ({main_size} > {max_preview_size})"),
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
                        if done > max_preview_size || total > max_preview_size {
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
        if let Err(err) = self
            .transfer_file(
                location,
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

        // Strip private keys from downloaded PEM certificate files before exposing to plugins.
        if classification.mime_type == "application/pkix-cert"
            && crate::text::check_text_prefix(&prefix, None).is_ok()
        {
            let raw =
                Zeroizing::new(tokio::fs::read(&local_path).await.map_err(|error| {
                    IdeFileError::new(IdeFileErrorKind::Other, error.to_string())
                })?);
            let Some(certs_only) = extract_pem_certificates_only(&raw) else {
                let _ = tokio::fs::remove_file(&local_path).await;
                return Err(IdeFileError::new(
                    IdeFileErrorKind::Unsupported,
                    "No public certificate blocks found in PEM file",
                ));
            };
            if let Err(error) = tokio::fs::write(&local_path, certs_only.as_slice()).await {
                let _ = tokio::fs::remove_file(&local_path).await;
                return Err(IdeFileError::new(
                    IdeFileErrorKind::Other,
                    error.to_string(),
                ));
            }
            enforce_private_file_permissions(&local_path)?;
        }

        let asset_kind = match classification.target {
            IdePreviewTarget::Image => PreviewAssetKind::Image,
            IdePreviewTarget::PluginDocument | IdePreviewTarget::Sqlite => {
                PreviewAssetKind::Document
            }
        };
        let asset =
            PreviewAssetOwner::owned_temp(local_path.clone(), classification.mime_type, asset_kind);
        let downloaded_len = tokio::fs::metadata(&local_path)
            .await
            .map_err(|error| IdeFileError::new(IdeFileErrorKind::Other, error.to_string()))?
            .len();
        if downloaded_len > max_preview_size {
            drop(asset);
            return Err(IdeFileError::new(
                IdeFileErrorKind::TooLarge,
                format!("File is too large to preview ({downloaded_len} > {max_preview_size})"),
            ));
        }

        Ok(IdePreviewPrepare::Inline {
            target: classification.target,
            asset,
            size_bytes: downloaded_len,
        })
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
    }

    #[test]
    fn fast_path_skips_ordinary_text_and_editable_preview_files() {
        assert!(!path_prefers_auto_preview("/src/lib.rs", None));
        assert!(!path_prefers_auto_preview("/etc/ssl/cert.pem", None));
        assert!(!path_prefers_auto_preview("/assets/logo.svg", None));
        assert!(!path_prefers_auto_preview("/usr/bin/mytool", None));

        assert!(path_prefers_auto_preview("/docs/spec.pdf", None));
        assert!(path_prefers_auto_preview("/assets/shot.png", None));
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
}
