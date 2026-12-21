// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::{
    collections::{HashMap, VecDeque},
    fmt,
    future::Future,
    path::{Path, PathBuf},
    pin::Pin,
    sync::Arc,
    time::Instant,
};

use futures_util::stream::{self, StreamExt, TryStreamExt};
use russh_sftp::{
    client::{
        SftpSession as RusshSftpSession,
        error::Error as SftpErrorInner,
        fs::{PipelinedDownloaderSnapshot, PipelinedUploaderSnapshot},
    },
    protocol::{FileAttributes, OpenFlags},
};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};
use tracing::{debug, info, warn};
use zeroize::Zeroizing;

use super::{
    error::SftpError,
    path_utils::{
        is_absolute_remote_path, join_local_path, join_remote_path, validate_remote_entry_name,
    },
    types::{
        AdaptiveChunkSizer, AssetFileKind, FileInfo, FileType, ListFilter,
        LocalDownloadDisposition, PreviewContent, RemoteRelayDisposition, SortOrder,
        TransferDirection, TransferProgress, TransferState, constants, detect_and_decode,
        extension_to_language, font_mime_type, generate_hex_dump, is_font_extension,
        is_likely_text_content, is_office_extension, is_text_extension,
    },
};
use crate::transfer_manager::TransferIo;
use crate::{
    ProgressStore, RemoteRelayProgressContext, SftpTransferGuard, SftpTransferManager,
    StoredRemoteRelayProgress, StoredTransferProgress, TarDirectoryProfile, TransferProtocol,
    TransferStrategy, TransferType,
};

const SFTP_DOWNLOAD_MAX_REQUESTS: usize = 64;
const SFTP_UPLOAD_MAX_REQUESTS: usize = 64;
// Keep enough single-file SFTP data in flight for high-RTT links while still
// bounding per-transfer memory. Many servers cap SFTP packets near 256 KiB, so
// 64 requests need roughly 16 MiB to avoid an artificial byte-window bottleneck.
pub(crate) const SFTP_SINGLE_FILE_MAX_INFLIGHT_BYTES: usize = 16 * 1024 * 1024;
const SFTP_PROGRESS_PERSIST_INTERVAL: std::time::Duration = std::time::Duration::from_secs(1);
// Explicit RPC timeout for SFTP channel open, subsystem setup, and metadata queries
// so half-open SSH links fail promptly instead of waiting for transport keepalive.
const SFTP_REQUEST_TIMEOUT_SECS: u64 = 15;
pub(crate) const SFTP_REQUEST_TIMEOUT: std::time::Duration =
    std::time::Duration::from_secs(SFTP_REQUEST_TIMEOUT_SECS);

/// Owned by the physical connection, never keyed by host or logical session ID.
#[derive(Clone, Default)]
pub struct SftpTransferWindows {
    download: Arc<russh_sftp::client::fs::SftpWindowHistory>,
    upload: Arc<russh_sftp::client::fs::SftpWindowHistory>,
}

pub trait SftpChannelOpener: Clone + Send + Sync + 'static {
    fn transfer_windows(&self) -> SftpTransferWindows {
        SftpTransferWindows::default()
    }

    fn audit_context(&self) -> Option<oxideterm_audit::AuditContext> {
        None
    }
    fn open_sftp_channel(
        &self,
    ) -> impl Future<Output = Result<russh::Channel<russh::client::Msg>, SftpError>> + Send;
}

type BoxedSftpChannelFuture =
    Pin<Box<dyn Future<Output = Result<russh::Channel<russh::client::Msg>, SftpError>> + Send>>;
type SftpChannelFactory = Arc<dyn Fn() -> BoxedSftpChannelFuture + Send + Sync>;

pub struct WriteContentResult {
    pub atomic_write: bool,
    pub backup_path: Option<String>,
    pub version: String,
}

/// Fingerprint of the bytes read by an editor, before decoding or newline conversion.
pub fn content_version(bytes: &[u8]) -> String {
    format!("sftp-sha256:{:x}", Sha256::digest(bytes))
}

pub struct SftpSession {
    audit: Option<oxideterm_audit::AuditContext>,
    sftp: Arc<RusshSftpSession>,
    channel_factory: SftpChannelFactory,
    transfer_windows: SftpTransferWindows,
    _connection_owner: Option<Arc<dyn Send + Sync>>,
    single_channel_transport: bool,
    session_id: String,
    home: String,
    cwd: String,
    request_timeout: std::time::Duration,
}

#[derive(Clone)]
struct DownloadFileJob {
    remote_path: String,
    local_path: String,
    total_bytes: u64,
}

#[derive(Clone)]
struct UploadFileJob {
    local_path: String,
    remote_path: String,
    total_bytes: u64,
}

// Local metadata is collected before remote jobs are queued so directory scans
// can overlap filesystem latency without moving it into every transfer worker.
struct LocalUploadEntry {
    name: String,
    path: PathBuf,
    metadata: std::fs::Metadata,
}

// Recursive operations keep only protocol metadata needed for scheduling. The
// richer browser projection would add sorting and symlink-target round trips.
#[derive(Debug)]
struct RemoteTreeEntry {
    name: String,
    path: String,
    file_type: FileType,
    size: u64,
    is_symlink: bool,
}

impl fmt::Debug for SftpSession {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SftpSession")
            .field("session_id", &self.session_id)
            .field("home", &self.home)
            .field("cwd", &self.cwd)
            .finish_non_exhaustive()
    }
}

include!("session/basic.rs");
include!("session/console.rs");
include!("session/clipboard_image.rs");
include!("session/preview.rs");
include!("session/file_ops.rs");
include!("session/directory_scheduler.rs");
include!("session/transfers.rs");
include!("session/relay.rs");
include!("session/preview_helpers.rs");
include!("session/helpers.rs");

#[cfg(test)]
#[path = "session/save_tests.rs"]
mod save_tests;
