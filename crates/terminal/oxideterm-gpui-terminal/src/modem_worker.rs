// Copyright (C) 2026 OxideTerm contributors.
// SPDX-License-Identifier: GPL-3.0-only

use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use oxideterm_modem_transfer::kermit::KermitTransferMode;
use oxideterm_modem_transfer::kermit::{
    KermitConfig, KermitFileHeader, KermitReceiveTarget, KermitSendStreamEntry, receive_kermit,
    receive_kermit_detected, send_kermit_stream_with_report,
};
use oxideterm_modem_transfer::xymodem_transfer::{
    XmodemBlockMode, YmodemSendStreamEntry, receive_xmodem, receive_ymodem, send_xmodem,
    send_ymodem_stream,
};
use oxideterm_modem_transfer::zmodem_transfer::{
    ZmodemSendStreamEntry, receive_zmodem, send_zmodem_stream_with_report,
};
use oxideterm_modem_transfer::{
    DetectedModemProtocol, ModemError, ModemTransfer, ModemTransferDirection, ModemTransferError,
};
use oxideterm_terminal::TerminalModemTransferRequest;
use sha2::{Digest, Sha256};

mod kermit_files;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum KermitConflict {
    #[default]
    Rename,
    Skip,
    Replace,
}

#[derive(Clone, Default)]
pub(crate) struct KermitOptions {
    pub config: KermitConfig,
    pub conflict: KermitConflict,
}

impl KermitOptions {
    pub(crate) fn from_settings(settings: &oxideterm_settings::KermitTransferSettings) -> Self {
        use oxideterm_modem_transfer::kermit::KermitCharset;

        let mut config = KermitConfig::default();
        match settings.mode {
            oxideterm_settings::KermitTransferMode::Binary => {
                config.charset = KermitCharset::Transparent;
                config.mode = KermitTransferMode::Binary;
            }
            oxideterm_settings::KermitTransferMode::TextUtf8 => {
                config.charset = KermitCharset::Utf8;
                config.mode = KermitTransferMode::Text;
            }
            oxideterm_settings::KermitTransferMode::TextLatin1 => {
                config.charset = KermitCharset::Latin1;
                config.mode = KermitTransferMode::Text;
            }
        }
        config.recursive = settings.recursive;
        config.request_resume =
            settings.request_resume && config.mode == KermitTransferMode::Binary;
        config.streaming = settings.streaming;
        let conflict = match settings.conflict {
            oxideterm_settings::KermitConflictAction::Rename => KermitConflict::Rename,
            oxideterm_settings::KermitConflictAction::Skip => KermitConflict::Skip,
            oxideterm_settings::KermitConflictAction::Replace => KermitConflict::Replace,
        };
        Self { config, conflict }
    }
}

#[derive(Clone)]
pub(crate) enum ModemPromptSelection {
    UploadFiles(Vec<PathBuf>),
    DownloadRoot(PathBuf),
    Cancelled,
}

pub(crate) struct ModemWorkerJob {
    pub auto_detected: bool,
    pub kermit: KermitOptions,
    pub transfer: ModemTransfer,
    pub request: TerminalModemTransferRequest,
    pub selection: ModemPromptSelection,
    pub xmodem_block_size: oxideterm_settings::XmodemBlockSize,
    pub audit: Option<oxideterm_audit::AuditOperation>,
    pub connection_lost: Arc<std::sync::atomic::AtomicBool>,
    pub payload_bytes: Arc<std::sync::atomic::AtomicU64>,
    pub completed_files: Option<u64>,
}

pub(crate) enum ModemWorkerEvent {
    Progress(ModemWorkerProgress),
    Completed,
    Cancelled,
    Failed(ModemFailure),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ModemFailure {
    Timeout,
    Protocol,
    FileIo,
    FileTooLarge,
    BufferOverflow,
    RemoteSkipped,
    WorkerStopped,
}

#[derive(Clone, Debug)]
pub(crate) struct ModemWorkerProgress {
    pub file_name: Option<String>,
    pub transferred_bytes: u64,
    pub total_bytes: Option<u64>,
}

pub(crate) fn run_modem_worker_job(
    mut job: ModemWorkerJob,
    event_tx: async_channel::Sender<ModemWorkerEvent>,
) {
    let mut wire_completed = false;
    let result = run_modem_worker_job_inner(&mut job, &event_tx, &mut wire_completed);
    if let Some(mut audit) = job.audit.take() {
        let actual_protocol = match (job.request.protocol, &job.selection) {
            (
                DetectedModemProtocol::XymodemNegotiation,
                ModemPromptSelection::UploadFiles(paths),
            ) if paths.len() == 1 => "xmodem",
            (
                DetectedModemProtocol::XymodemNegotiation,
                ModemPromptSelection::UploadFiles(paths),
            ) if !paths.is_empty() => "ymodem",
            (DetectedModemProtocol::XymodemNegotiation, _) => "unknown",
            (DetectedModemProtocol::Xmodem, _) => "xmodem",
            (DetectedModemProtocol::Ymodem, _) => "ymodem",
            (DetectedModemProtocol::Zmodem, _) => "zmodem",
            (DetectedModemProtocol::Kermit, _) => "kermit",
        };
        let selection = match &job.selection {
            ModemPromptSelection::UploadFiles(paths) => format!(
                "local={}; selected={}",
                paths
                    .first()
                    .map(|path| path.display().to_string())
                    .unwrap_or_else(|| "unavailable".into()),
                paths.len()
            ),
            ModemPromptSelection::DownloadRoot(root) => format!("local_root={}", root.display()),
            ModemPromptSelection::Cancelled => "selection=cancelled".to_string(),
        };
        audit.summary(&format!("protocol={actual_protocol}; detected={:?}; direction={:?}; {selection}; completed_files={}", job.request.protocol, job.request.direction, job.completed_files.map_or_else(|| "unknown".to_owned(), |count| count.to_string())));
        let bytes = job.payload_bytes.load(std::sync::atomic::Ordering::Relaxed);
        let outcome = if job
            .connection_lost
            .load(std::sync::atomic::Ordering::Acquire)
        {
            oxideterm_audit::AuditOutcome::Interrupted
        } else {
            match &result {
                Ok(()) => oxideterm_audit::AuditOutcome::Succeeded,
                Err(ModemWorkerError::Cancelled) => oxideterm_audit::AuditOutcome::Cancelled,
                Err(_) if bytes > 0 || job.completed_files.is_some_and(|count| count > 0) => {
                    oxideterm_audit::AuditOutcome::Partial
                }
                Err(_) => oxideterm_audit::AuditOutcome::Failed,
            }
        };
        audit.finish(
            outcome,
            oxideterm_audit::AuditEvidence::Protocol,
            None,
            Some(bytes),
        );
    }
    if result.is_err() && !wire_completed {
        // After the final exchange, abort bytes would go to the remote shell.
        job.transfer.stop();
    }
    let event = match result {
        Ok(()) => ModemWorkerEvent::Completed,
        Err(ModemWorkerError::Cancelled) => ModemWorkerEvent::Cancelled,
        Err(ModemWorkerError::Failed(message)) => ModemWorkerEvent::Failed(message),
    };
    let _ = event_tx.try_send(event);
}

enum ModemWorkerError {
    Cancelled,
    Failed(ModemFailure),
}

fn run_modem_worker_job_inner(
    job: &mut ModemWorkerJob,
    event_tx: &async_channel::Sender<ModemWorkerEvent>,
    wire_completed: &mut bool,
) -> Result<(), ModemWorkerError> {
    let direction = job.request.direction;
    let selection = job.selection.clone();
    match (direction, selection) {
        (_, ModemPromptSelection::Cancelled) => Err(ModemWorkerError::Cancelled),
        (ModemTransferDirection::Download, ModemPromptSelection::DownloadRoot(root)) => {
            run_download(job, &root, event_tx, wire_completed)
        }
        (ModemTransferDirection::Upload, ModemPromptSelection::UploadFiles(paths)) => {
            run_upload(job, &paths, event_tx, wire_completed)
        }
        _ => Err(ModemWorkerError::Failed(ModemFailure::FileIo)),
    }
}

fn run_download(
    job: &mut ModemWorkerJob,
    root: &Path,
    event_tx: &async_channel::Sender<ModemWorkerEvent>,
    wire_completed: &mut bool,
) -> Result<(), ModemWorkerError> {
    std::fs::create_dir_all(root).map_err(failed)?;
    let downloads = DownloadBatch {
        transfer: Some(job.transfer.clone()),
        ..Default::default()
    };
    match job.request.protocol {
        DetectedModemProtocol::Xmodem => {
            let (file, file_name) = downloads
                .create_writer(root, "xmodem.bin", false, None)
                .map_err(worker_error)?;
            let mut writer = ProgressWriter::new(
                file,
                Some(file_name),
                None,
                event_tx.clone(),
                job.payload_bytes.clone(),
            );
            receive_xmodem(&mut job.transfer, &mut writer, true).map_err(worker_error)?;
            drop(writer);
        }
        DetectedModemProtocol::Ymodem => {
            receive_ymodem(&mut job.transfer, |header| {
                let total = header.file_size;
                let (file, file_name) =
                    downloads.create_writer(root, &header.file_name, false, None)?;
                Ok(ProgressWriter::new(
                    file,
                    Some(file_name),
                    total,
                    event_tx.clone(),
                    job.payload_bytes.clone(),
                ))
            })
            .map_err(worker_error)?;
        }
        DetectedModemProtocol::Zmodem => {
            let open_writer =
                |header: &oxideterm_modem_transfer::zmodem_transfer::ZmodemFileHeader| {
                    let total = header.file_size;
                    let (file, file_name) =
                        downloads.create_writer(root, &header.file_name, header.overwrite, None)?;
                    Ok(ProgressWriter::new(
                        file,
                        Some(file_name),
                        total,
                        event_tx.clone(),
                        job.payload_bytes.clone(),
                    ))
                };
            if job.auto_detected {
                oxideterm_modem_transfer::receive_zmodem_detected(&mut job.transfer, open_writer)
            } else {
                receive_zmodem(&mut job.transfer, open_writer)
            }
            .map_err(worker_error)?;
        }
        DetectedModemProtocol::Kermit => {
            let mut names = std::collections::HashSet::new();
            let mut indexed = 0;
            let open_target = |header: &KermitFileHeader| {
                let parent = kermit_files::download_parent(root, &header.file_name)?;
                let conflict = job.kermit.conflict;
                if conflict == KermitConflict::Skip {
                    // Only successful EOFs enter the batch; a discarded file does not
                    // reserve its name. Index full relative names once, not basenames.
                    {
                        let pending = downloads.pending.lock();
                        names.extend(
                            pending[indexed..]
                                .iter()
                                .map(|file| file.requested_name.clone()),
                        );
                        indexed = pending.len();
                    }
                    if names.contains(&header.file_name)
                        || parent
                            .join(safe_download_file_name(&header.file_name)?)
                            .try_exists()?
                    {
                        return Ok(KermitReceiveTarget::Skip);
                    }
                }
                let (file, file_name) = downloads.create_writer(
                    &parent,
                    &header.file_name,
                    conflict == KermitConflict::Replace,
                    Some(header),
                )?;
                let offset = file.current_len.unwrap_or(0);
                let writer = ProgressWriter::new_at_offset(
                    file,
                    Some(file_name),
                    header.file_size,
                    event_tx.clone(),
                    job.payload_bytes.clone(),
                    offset,
                );
                Ok(if offset > 0 {
                    KermitReceiveTarget::Resume { writer, offset }
                } else {
                    KermitReceiveTarget::Write(writer)
                })
            };
            let config = &job.kermit.config;
            if job.auto_detected {
                receive_kermit_detected(&mut job.transfer, config, open_target)
            } else {
                receive_kermit(&mut job.transfer, config, open_target)
            }
            .map_err(worker_error)?;
            job.completed_files = Some(0);
        }
        DetectedModemProtocol::XymodemNegotiation => {
            return Err(ModemWorkerError::Failed(ModemFailure::Protocol));
        }
    }
    *wire_completed = true;
    downloads
        .commit(root, &mut job.completed_files)
        .map_err(worker_error)?;
    Ok(())
}

fn run_upload(
    job: &mut ModemWorkerJob,
    paths: &[PathBuf],
    event_tx: &async_channel::Sender<ModemWorkerEvent>,
    wire_completed: &mut bool,
) -> Result<(), ModemWorkerError> {
    if paths.is_empty() {
        return Err(ModemWorkerError::Cancelled);
    }

    let block_mode = match job.xmodem_block_size {
        oxideterm_settings::XmodemBlockSize::Bytes128 => XmodemBlockMode::Bytes128,
        oxideterm_settings::XmodemBlockSize::Bytes1024 => XmodemBlockMode::Bytes1024,
    };

    match job.request.protocol {
        DetectedModemProtocol::Xmodem => {
            let path = &paths[0];
            let file = File::open(path).map_err(failed)?;
            let file_size = file.metadata().map_err(failed)?.len();
            let file_name = Some(local_file_name(path)?);
            let mut file = ProgressReader::new(
                file,
                file_name,
                file_size,
                event_tx.clone(),
                job.payload_bytes.clone(),
            );
            send_xmodem(&mut job.transfer, &mut file, block_mode).map_err(worker_error)?;
            job.completed_files = Some(1);
        }
        DetectedModemProtocol::XymodemNegotiation if paths.len() == 1 => {
            // Bare C/NAK negotiation does not identify XMODEM vs YMODEM; a
            // single selected file is the least surprising XMODEM fallback.
            let path = &paths[0];
            let file = File::open(path).map_err(failed)?;
            let file_size = file.metadata().map_err(failed)?.len();
            let file_name = Some(local_file_name(path)?);
            let mut file = ProgressReader::new(
                file,
                file_name,
                file_size,
                event_tx.clone(),
                job.payload_bytes.clone(),
            );
            send_xmodem(&mut job.transfer, &mut file, block_mode).map_err(worker_error)?;
            job.completed_files = Some(1);
        }
        DetectedModemProtocol::XymodemNegotiation | DetectedModemProtocol::Ymodem => {
            let mut entries = open_ymodem_entries(paths, event_tx, job.payload_bytes.clone())?;
            send_ymodem_stream(&mut job.transfer, &mut entries).map_err(worker_error)?;
            job.completed_files = Some(paths.len() as u64);
        }
        DetectedModemProtocol::Zmodem => {
            let mut entries = open_zmodem_entries(paths, event_tx, job.payload_bytes.clone())?;
            let report = send_zmodem_stream_with_report(&mut job.transfer, &mut entries)
                .map_err(worker_error)?;
            job.completed_files = Some(report.completed_files);
            *wire_completed = true;
            if !report.skipped_files.is_empty() {
                return Err(ModemWorkerError::Failed(ModemFailure::RemoteSkipped));
            }
            return Ok(());
        }
        DetectedModemProtocol::Kermit => {
            let (config, paths) = if job.request.profile
                == oxideterm_modem_transfer::ModemTransferProfile::UbootLoadb
            {
                let mut loadb = KermitConfig::basic_uboot();
                loadb.baud_rate = job.kermit.config.baud_rate;
                (loadb, &paths[..1])
            } else {
                (job.kermit.config.clone(), paths)
            };
            let mut entries = kermit_files::upload_entries(job, paths, &config, event_tx)?;
            let report = send_kermit_stream_with_report(&mut job.transfer, &mut entries, &config)
                .map_err(worker_error)?;
            job.completed_files = Some(report.completed_files);
            *wire_completed = true;
            if !report.skipped_files.is_empty() {
                return Err(ModemWorkerError::Failed(ModemFailure::RemoteSkipped));
            }
            return Ok(());
        }
    }
    *wire_completed = true;
    Ok(())
}

fn open_ymodem_entries(
    paths: &[PathBuf],
    event_tx: &async_channel::Sender<ModemWorkerEvent>,
    payload_bytes: Arc<std::sync::atomic::AtomicU64>,
) -> Result<Vec<YmodemSendStreamEntry<ProgressReader<File>>>, ModemWorkerError> {
    paths
        .iter()
        .map(|path| {
            let file = File::open(path).map_err(failed)?;
            let file_size = file.metadata().map_err(failed)?.len();
            let file_name = local_file_name(path)?;
            let reader = ProgressReader::new(
                file,
                Some(file_name.clone()),
                file_size,
                event_tx.clone(),
                payload_bytes.clone(),
            );
            Ok(YmodemSendStreamEntry {
                file_name,
                file_size,
                reader,
            })
        })
        .collect()
}

fn open_zmodem_entries(
    paths: &[PathBuf],
    event_tx: &async_channel::Sender<ModemWorkerEvent>,
    payload_bytes: Arc<std::sync::atomic::AtomicU64>,
) -> Result<Vec<ZmodemSendStreamEntry<ProgressReader<File>>>, ModemWorkerError> {
    paths
        .iter()
        .map(|path| {
            let file = File::open(path).map_err(failed)?;
            let file_size = file.metadata().map_err(failed)?.len();
            let file_name = local_file_name(path)?;
            let reader = ProgressReader::new(
                file,
                Some(file_name.clone()),
                file_size,
                event_tx.clone(),
                payload_bytes.clone(),
            );
            Ok(ZmodemSendStreamEntry {
                file_name,
                file_size,
                reader,
            })
        })
        .collect()
}

fn local_file_name(path: &Path) -> Result<String, ModemWorkerError> {
    path.file_name()
        .filter(|name| !name.is_empty())
        // The filesystem path remains lossless; only the protocol metadata is
        // converted because classic modem filename fields are byte strings.
        .map(|name| name.to_string_lossy().into_owned())
        .ok_or(ModemWorkerError::Failed(ModemFailure::FileIo))
}

fn parse_kermit_mtime_utc(raw: &str) -> Option<SystemTime> {
    let expanded;
    let timestamp = match raw.len() {
        17 => raw,
        15 => {
            let century = if raw.get(..2)?.parse::<u8>().ok()? >= 70 {
                "19"
            } else {
                "20"
            };
            expanded = format!("{century}{raw}");
            &expanded
        }
        _ => return None,
    };
    let time = chrono::NaiveDateTime::parse_from_str(timestamp, "%Y%m%d %H:%M:%S").ok()?;
    Some(time.and_utc().into())
}

#[derive(Clone, Default)]
struct DownloadBatch {
    transfer: Option<ModemTransfer>,
    pending: Arc<parking_lot::Mutex<Vec<PendingDownload>>>,
}

struct PendingDownload {
    temporary_file: tempfile::TempPath,
    #[cfg(unix)]
    mode_on_commit: Option<(u64, u64, u32)>,
    requested_name: String,
    overwrite: bool,
}

struct ResumableDownloadWriter {
    file: File,
    mtime: Option<SystemTime>,
    integrity: Option<(String, Sha256)>,
    download: Option<PendingDownload>,
    stage_on_drop: bool,
    // Only deterministic partial files survive an interrupted transfer.
    current_len: Option<u64>,
    pending: Arc<parking_lot::Mutex<Vec<PendingDownload>>>,
}

impl DownloadBatch {
    fn create_writer(
        &self,
        root: &Path,
        remote_name: &str,
        overwrite: bool,
        kermit: Option<&KermitFileHeader>,
    ) -> Result<(ResumableDownloadWriter, String), ModemTransferError> {
        let requested_name = safe_download_file_name(remote_name)?;
        // An endpoint, name, length or timestamp cannot identify firmware. A
        // peer without a content identifier always receives offset zero.
        let identity = kermit
            .filter(|h| h.can_resume && h.mode == KermitTransferMode::Binary)
            .and_then(|h| h.identity.as_deref())
            .filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()));
        let partial = match (identity, kermit.and_then(|h| h.file_size)) {
            (Some(id), Some(expected)) => {
                let path = root.join(format!(".oxideterm-{id}.part"));
                Self::open_partial(&path, expected)?
            }
            _ => None,
        };
        let (mut temporary_file, current_len) = match partial {
            Some((file, len)) => (file, Some(len)),
            None => (
                tempfile::Builder::new()
                    .prefix(".oxideterm-modem-")
                    .suffix(".part")
                    .tempfile_in(root)?,
                None,
            ),
        };
        let integrity = if let Some(id) = identity {
            let mut hash = Sha256::new();
            if let Some(len) = current_len.filter(|&n| n > 0) {
                let file = temporary_file.as_file_mut();
                file.rewind()?;
                let mut buf = [0u8; 32768];
                let mut remaining = len;
                while remaining > 0 {
                    if self
                        .transfer
                        .as_ref()
                        .is_some_and(ModemTransfer::is_stopped)
                    {
                        // The already locked prefix is unchanged; keep it for the next attempt.
                        temporary_file.disable_cleanup(true);
                        return Err(ModemTransferError::Cancelled);
                    }
                    let n = remaining.min(buf.len() as u64) as usize;
                    file.read_exact(&mut buf[..n])?;
                    hash.update(&buf[..n]);
                    remaining -= n as u64;
                }
            }
            Some((id.to_ascii_lowercase(), hash))
        } else {
            None
        };
        let (file, temporary_file) = temporary_file.into_parts();
        #[cfg(unix)]
        let mode_on_commit = if let Some(mode) = kermit.and_then(|h| h.permissions) {
            use std::os::unix::fs::MetadataExt;
            let meta = file.metadata()?;
            Some((meta.dev(), meta.ino(), mode & 0o644))
        } else {
            None
        };
        let download = PendingDownload {
            temporary_file,
            #[cfg(unix)]
            mode_on_commit,
            requested_name: kermit.map_or_else(|| requested_name.clone(), |h| h.file_name.clone()),
            overwrite,
        };
        Ok((
            ResumableDownloadWriter {
                file,
                mtime: kermit
                    .and_then(|h| h.mtime_utc.as_deref())
                    .and_then(parse_kermit_mtime_utc),
                integrity,
                download: Some(download),
                // Only Kermit distinguishes accepted and discarded EOF by flushing.
                stage_on_drop: kermit.is_none(),
                current_len,
                pending: self.pending.clone(),
            },
            requested_name,
        ))
    }

    fn open_partial(
        path: &Path,
        expected: u64,
    ) -> std::io::Result<Option<(tempfile::NamedTempFile, u64)>> {
        let mut options = OpenOptions::new();
        options.write(true);
        let (mut file, created) = match std::fs::symlink_metadata(path) {
            Ok(metadata) => {
                if !metadata.is_file() {
                    return Ok(None);
                }
                #[cfg(windows)]
                {
                    use std::os::windows::fs::OpenOptionsExt;
                    options.custom_flags(0x00200000); // FILE_FLAG_OPEN_REPARSE_POINT
                }
                let file = options.read(true).open(path)?;
                let opened = file.metadata()?;
                if !opened.is_file() {
                    return Ok(None);
                }
                #[cfg(unix)]
                {
                    use std::os::unix::fs::MetadataExt;
                    // Verify identity before truncating, including on a path swap.
                    if opened.nlink() != 1
                        || (opened.dev(), opened.ino()) != (metadata.dev(), metadata.ino())
                    {
                        return Ok(None);
                    }
                }
                (file, false)
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::OpenOptionsExt;
                    options.mode(0o600);
                }
                (options.create_new(true).open(path)?, true)
            }
            Err(error) => return Err(error),
        };
        // Another pane or an earlier file in this batch can still own this prefix.
        if let Err(error) = file.try_lock() {
            if created && !matches!(error, std::fs::TryLockError::WouldBlock) {
                drop(file);
                std::fs::remove_file(path)?;
            }
            return match error {
                std::fs::TryLockError::WouldBlock => Ok(None),
                std::fs::TryLockError::Error(e) if e.kind() == std::io::ErrorKind::Unsupported => {
                    Ok(None)
                }
                std::fs::TryLockError::Error(e) => Err(e),
            };
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            // A concurrent batch may have staged the prefix between open and lock.
            let locked = file.metadata()?;
            if !std::fs::symlink_metadata(path)
                .is_ok_and(|current| (current.dev(), current.ino()) == (locked.dev(), locked.ino()))
            {
                return Ok(None);
            }
        }
        let len = file.metadata()?.len();
        let offset = if len > 0 && len < expected {
            file.seek(SeekFrom::Start(len))?
        } else {
            if len > 0 {
                file.set_len(0)?;
            }
            0
        };
        let path = tempfile::TempPath::try_from_path(path)?;
        Ok(Some((
            tempfile::NamedTempFile::from_parts(file, path),
            offset,
        )))
    }

    fn commit(&self, root: &Path, completed: &mut Option<u64>) -> Result<(), ModemTransferError> {
        let pending = std::mem::take(&mut *self.pending.lock());
        for pending_download in pending {
            persist_download(root, pending_download)?;
            *completed = Some(completed.unwrap_or(0).saturating_add(1));
        }
        Ok(())
    }
}

impl Write for ResumableDownloadWriter {
    fn write(&mut self, buffer: &[u8]) -> std::io::Result<usize> {
        let written = self.file.write(buffer)?;
        if let Some((_, hash)) = &mut self.integrity {
            hash.update(&buffer[..written]);
        }
        if let Some(len) = &mut self.current_len {
            *len += written as u64;
        }
        Ok(written)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.file.flush()?;
        if let Some((expected, hash)) = self.integrity.take()
            && format!("{:x}", hash.finalize()) != expected
        {
            // A modified prefix or changed source must never be published or reused.
            self.current_len = None;
            return Err(std::io::ErrorKind::InvalidData.into());
        }
        if self.current_len.is_some() {
            // Move the verified file out of the shared resume namespace while the
            // original handle is still locked. Never release a reusable .part in place.
            let download = self.download.as_mut().expect("transactional download file");
            let parent = download
                .temporary_file
                .parent()
                .ok_or(std::io::ErrorKind::InvalidInput)?;
            let reserved = tempfile::Builder::new()
                .prefix(".oxideterm-modem-")
                .suffix(".part")
                .tempfile_in(parent)?
                .into_temp_path();
            let partial = std::mem::replace(&mut download.temporary_file, reserved);
            if let Err(error) = partial.persist(&download.temporary_file) {
                download.temporary_file = error.path;
                return Err(error.error);
            }
            self.current_len = None;
        }
        if let Some(mtime) = self.mtime {
            let _ = self.file.set_modified(mtime);
        }
        self.stage_on_drop = true;
        Ok(())
    }
}

impl Drop for ResumableDownloadWriter {
    fn drop(&mut self) {
        let Some(mut download) = self.download.take() else {
            return;
        };
        if self.current_len.is_some_and(|len| len > 0) {
            download.temporary_file.disable_cleanup(true);
        }
        if self.stage_on_drop {
            self.pending.lock().push(download);
        }
    }
}

fn persist_download(root: &Path, mut pending: PendingDownload) -> Result<(), ModemTransferError> {
    let parent = kermit_files::download_parent(root, &pending.requested_name)?;
    let root = parent.as_path();
    pending.requested_name = safe_download_file_name(&pending.requested_name)?;
    #[cfg(unix)]
    if let Some((device, inode, mode)) = pending.mode_on_commit {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        // Staging stays private until the batch succeeds. Apply the masked mode
        // only to the original regular file, not a replacement or another link.
        let original = |meta: &std::fs::Metadata| {
            meta.is_file() && meta.nlink() == 1 && (meta.dev(), meta.ino()) == (device, inode)
        };
        if !original(&std::fs::symlink_metadata(&pending.temporary_file)?) {
            pending.temporary_file.disable_cleanup(true);
            return Err(std::io::Error::from(std::io::ErrorKind::InvalidData).into());
        }
        let file = File::open(&pending.temporary_file)?;
        if !original(&file.metadata()?) {
            pending.temporary_file.disable_cleanup(true);
            return Err(std::io::Error::from(std::io::ErrorKind::InvalidData).into());
        }
        file.set_permissions(std::fs::Permissions::from_mode(mode))?;
    }
    if pending.overwrite {
        // Replace only after the batch succeeds, without deleting the old file first.
        pending
            .temporary_file
            .persist(root.join(&pending.requested_name))
            .map_err(|error| ModemTransferError::Io(error.error))?;
        return Ok(());
    }
    for index in 0..10_000 {
        let candidate_name = if index == 0 {
            pending.requested_name.clone()
        } else {
            duplicate_download_name(&pending.requested_name, index)
        };
        let candidate = root.join(candidate_name);
        match pending.temporary_file.persist_noclobber(&candidate) {
            Ok(()) => return Ok(()),
            Err(error) if error.error.kind() == std::io::ErrorKind::AlreadyExists => {
                pending.temporary_file = error.path;
            }
            Err(error)
                if matches!(
                    error.error.kind(),
                    std::io::ErrorKind::Unsupported | std::io::ErrorKind::PermissionDenied
                ) =>
            {
                // Some volumes support neither exclusive rename nor hard links.
                // Reserve the name exclusively before replacing our own empty file.
                pending.temporary_file = error.path;
                match File::create_new(&candidate) {
                    Ok(reservation) => {
                        drop(reservation);
                        if let Err(error) = pending.temporary_file.persist(&candidate) {
                            let _ = std::fs::remove_file(&candidate);
                            return Err(error.error.into());
                        }
                        return Ok(());
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                    Err(error) => return Err(error.into()),
                }
            }
            Err(error) => return Err(ModemTransferError::Io(error.error)),
        }
    }

    Err(ModemTransferError::Io(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        "too many duplicate modem download names",
    )))
}

fn safe_download_file_name(remote_name: &str) -> Result<String, ModemTransferError> {
    // Remote file names are untrusted protocol data, so downloads stay under the chosen folder.
    let file_name = Path::new(remote_name)
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty())
        .ok_or(ModemTransferError::Protocol(ModemError::InvalidFileName))?;
    Ok(file_name.to_string())
}

fn duplicate_download_name(file_name: &str, index: usize) -> String {
    let path = Path::new(file_name);
    match (
        path.file_stem().and_then(|stem| stem.to_str()),
        path.extension().and_then(|extension| extension.to_str()),
    ) {
        (Some(stem), Some(extension)) if !stem.is_empty() && !extension.is_empty() => {
            format!("{stem} ({index}).{extension}")
        }
        _ => format!("{file_name} ({index})"),
    }
}

fn failed(_error: std::io::Error) -> ModemWorkerError {
    // File errors may contain paths; only a safe category crosses into UI notices.
    ModemWorkerError::Failed(ModemFailure::FileIo)
}

fn worker_error(error: ModemTransferError) -> ModemWorkerError {
    match error {
        ModemTransferError::Cancelled => ModemWorkerError::Cancelled,
        ModemTransferError::Timeout => ModemWorkerError::Failed(ModemFailure::Timeout),
        ModemTransferError::Io(_) => ModemWorkerError::Failed(ModemFailure::FileIo),
        ModemTransferError::UnsupportedFileSize(_) => {
            ModemWorkerError::Failed(ModemFailure::FileTooLarge)
        }
        ModemTransferError::InputBufferOverflow(_) => {
            ModemWorkerError::Failed(ModemFailure::BufferOverflow)
        }
        ModemTransferError::Protocol(_)
        | ModemTransferError::UnexpectedByte(_)
        | ModemTransferError::UnexpectedFrame => ModemWorkerError::Failed(ModemFailure::Protocol),
    }
}

pub(crate) fn format_modem_bytes(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = KIB * 1024.0;
    const GIB: f64 = MIB * 1024.0;
    let bytes_f = bytes as f64;
    if bytes_f >= GIB {
        format!("{:.1} GiB", bytes_f / GIB)
    } else if bytes_f >= MIB {
        format!("{:.1} MiB", bytes_f / MIB)
    } else if bytes_f >= KIB {
        format!("{:.1} KiB", bytes_f / KIB)
    } else {
        format!("{bytes} B")
    }
}

struct ProgressReader<R> {
    inner: R,
    file_name: Option<String>,
    transferred_bytes: u64,
    total_bytes: u64,
    event_tx: async_channel::Sender<ModemWorkerEvent>,
    last_emit: Instant,
    payload_bytes: Arc<std::sync::atomic::AtomicU64>,
}

impl<R> ProgressReader<R> {
    fn new(
        inner: R,
        file_name: Option<String>,
        total_bytes: u64,
        event_tx: async_channel::Sender<ModemWorkerEvent>,
        payload_bytes: Arc<std::sync::atomic::AtomicU64>,
    ) -> Self {
        Self {
            inner,
            file_name,
            transferred_bytes: 0,
            total_bytes,
            event_tx,
            last_emit: Instant::now() - Duration::from_secs(1),
            payload_bytes,
        }
    }

    fn emit_progress(&mut self, force: bool) {
        if !force && self.last_emit.elapsed() < Duration::from_millis(200) {
            return;
        }
        self.last_emit = Instant::now();
        let _ = self
            .event_tx
            .try_send(ModemWorkerEvent::Progress(ModemWorkerProgress {
                file_name: self.file_name.clone(),
                transferred_bytes: self.transferred_bytes,
                total_bytes: Some(self.total_bytes),
            }));
    }
}

impl<R: Read> Read for ProgressReader<R> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let read = self.inner.read(buffer)?;
        self.transferred_bytes = self.transferred_bytes.saturating_add(read as u64);
        self.payload_bytes
            .fetch_add(read as u64, std::sync::atomic::Ordering::Relaxed);
        self.emit_progress(read == 0 || self.transferred_bytes >= self.total_bytes);
        Ok(read)
    }
}

impl<R: Seek> Seek for ProgressReader<R> {
    fn seek(&mut self, position: SeekFrom) -> std::io::Result<u64> {
        let offset = self.inner.seek(position)?;
        self.transferred_bytes = offset;
        self.emit_progress(true);
        Ok(offset)
    }
}

struct ProgressWriter<W> {
    inner: W,
    file_name: Option<String>,
    transferred_bytes: u64,
    total_bytes: Option<u64>,
    event_tx: async_channel::Sender<ModemWorkerEvent>,
    last_emit: Instant,
    payload_bytes: Arc<std::sync::atomic::AtomicU64>,
}

impl<W> ProgressWriter<W> {
    fn new(
        inner: W,
        file_name: Option<String>,
        total_bytes: Option<u64>,
        event_tx: async_channel::Sender<ModemWorkerEvent>,
        payload_bytes: Arc<std::sync::atomic::AtomicU64>,
    ) -> Self {
        Self::new_at_offset(inner, file_name, total_bytes, event_tx, payload_bytes, 0)
    }

    fn new_at_offset(
        inner: W,
        file_name: Option<String>,
        total_bytes: Option<u64>,
        event_tx: async_channel::Sender<ModemWorkerEvent>,
        payload_bytes: Arc<std::sync::atomic::AtomicU64>,
        transferred_bytes: u64,
    ) -> Self {
        Self {
            inner,
            file_name,
            transferred_bytes,
            total_bytes,
            event_tx,
            last_emit: Instant::now() - Duration::from_secs(1),
            payload_bytes,
        }
    }

    fn emit_progress(&mut self, force: bool) {
        if !force && self.last_emit.elapsed() < Duration::from_millis(200) {
            return;
        }
        self.last_emit = Instant::now();
        let _ = self
            .event_tx
            .try_send(ModemWorkerEvent::Progress(ModemWorkerProgress {
                file_name: self.file_name.clone(),
                transferred_bytes: self.transferred_bytes,
                total_bytes: self.total_bytes,
            }));
    }
}

impl<W: Write> Write for ProgressWriter<W> {
    fn write(&mut self, buffer: &[u8]) -> std::io::Result<usize> {
        let written = self.inner.write(buffer)?;
        self.transferred_bytes = self.transferred_bytes.saturating_add(written as u64);
        self.payload_bytes
            .fetch_add(written as u64, std::sync::atomic::Ordering::Relaxed);
        self.emit_progress(
            self.total_bytes
                .is_some_and(|total| self.transferred_bytes >= total),
        );
        Ok(written)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TestKeys;

    impl oxideterm_audit::AuditKeyProvider for TestKeys {
        fn load(
            &self,
            _: &str,
        ) -> Result<zeroize::Zeroizing<Vec<u8>>, oxideterm_audit::AuditError> {
            Ok(zeroize::Zeroizing::new(vec![11; 32]))
        }

        fn create(
            &self,
            id: &str,
        ) -> Result<zeroize::Zeroizing<Vec<u8>>, oxideterm_audit::AuditError> {
            self.load(id)
        }
    }

    #[test]
    fn manual_and_detected_xmodem_uploads_use_selected_block_size() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("firmware.bin");
        std::fs::write(&path, b"firmware").unwrap();
        for protocol in [
            DetectedModemProtocol::Xmodem,
            DetectedModemProtocol::XymodemNegotiation,
        ] {
            for (xmodem_block_size, bytes, marker) in [
                (oxideterm_settings::XmodemBlockSize::default(), 128, 0x01),
                (oxideterm_settings::XmodemBlockSize::Bytes1024, 1024, 0x02),
            ] {
                // CRC request, data acknowledgement, then end-of-transfer acknowledgement.
                let transfer = ModemTransfer::new(&[0x43, 0x06, 0x06]);
                let (sender, receiver) = async_channel::unbounded();
                run_modem_worker_job(
                    ModemWorkerJob {
                        kermit: Default::default(),
                        auto_detected: protocol == DetectedModemProtocol::XymodemNegotiation,
                        transfer: transfer.clone(),
                        request: TerminalModemTransferRequest::new(
                            protocol,
                            ModemTransferDirection::Upload,
                        ),
                        selection: ModemPromptSelection::UploadFiles(vec![path.clone()]),
                        xmodem_block_size,
                        audit: None,
                        connection_lost: Arc::new(std::sync::atomic::AtomicBool::new(false)),
                        payload_bytes: Arc::new(std::sync::atomic::AtomicU64::new(0)),
                        completed_files: None,
                    },
                    sender,
                );
                assert!(matches!(
                    std::iter::from_fn(|| receiver.recv_blocking().ok())
                        .last()
                        .unwrap(),
                    ModemWorkerEvent::Completed
                ));
                let frame = transfer.take_server_write().unwrap();
                assert_eq!(
                    &frame[..3],
                    &[marker, 1, 254],
                    "{protocol:?}, {xmodem_block_size:?}"
                );
                assert_eq!(frame.len(), 3 + bytes + 2);
                assert_eq!(&frame[3..11], b"firmware");
                assert!(frame[11..3 + bytes].iter().all(|byte| *byte == 0x1a));
                assert_eq!(transfer.take_server_write().unwrap(), vec![0x04]);
            }
        }
    }

    #[test]
    fn modem_worker_distinguishes_cancel_from_connection_loss() {
        use oxideterm_audit::{
            AuditCategory, AuditContext, AuditOutcome, AuditQuery, AuditService, AuditSource,
            AuditStore,
        };

        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("audit.db");
        oxideterm_audit::AuditStore::open(&path, &TestKeys)
            .unwrap()
            .set_policy(oxideterm_audit::AuditPolicy {
                enabled: true,
                ..Default::default()
            })
            .unwrap();
        let service = AuditService::with_key_provider(path.clone(), TestKeys).unwrap();
        for (source, connection_lost) in [(AuditSource::User, false), (AuditSource::System, true)] {
            let context = AuditContext::new(service.client(), source);
            let audit = context.operation(
                AuditCategory::File,
                "file_transfer",
                Some("protocol=xmodem"),
            );
            let (sender, receiver) = async_channel::unbounded();
            run_modem_worker_job(
                ModemWorkerJob {
                    kermit: Default::default(),
                    auto_detected: false,
                    transfer: ModemTransfer::new(&[]),
                    request: TerminalModemTransferRequest::new(
                        DetectedModemProtocol::Xmodem,
                        ModemTransferDirection::Upload,
                    ),
                    selection: ModemPromptSelection::Cancelled,
                    xmodem_block_size: Default::default(),
                    audit: Some(audit),
                    connection_lost: Arc::new(std::sync::atomic::AtomicBool::new(connection_lost)),
                    payload_bytes: Arc::new(std::sync::atomic::AtomicU64::new(0)),
                    completed_files: None,
                },
                sender,
            );
            assert!(matches!(
                receiver.recv_blocking().unwrap(),
                ModemWorkerEvent::Cancelled
            ));
        }
        drop(service);
        let records = AuditStore::open(&path, &TestKeys)
            .unwrap()
            .query(&AuditQuery {
                category: Some(AuditCategory::File),
                limit: 16,
                ..Default::default()
            })
            .unwrap()
            .records;
        let outcomes = records
            .iter()
            .filter_map(|record| record.details.operation.as_ref())
            .filter(|operation| operation.phase == Some(oxideterm_audit::AuditPhase::Result))
            .map(|operation| (operation.source, operation.outcome, operation.bytes))
            .collect::<Vec<_>>();
        assert!(outcomes.contains(&(AuditSource::User, AuditOutcome::Cancelled, Some(0))));
        assert!(outcomes.contains(&(AuditSource::System, AuditOutcome::Interrupted, Some(0))));
    }

    #[test]
    fn modem_payload_counter_tracks_bytes_processed_by_file_io() {
        let (sender, _receiver) = async_channel::unbounded();
        let bytes = Arc::new(std::sync::atomic::AtomicU64::new(0));
        let mut reader = ProgressReader::new(
            std::io::Cursor::new(b"hello".to_vec()),
            Some("hello.txt".into()),
            5,
            sender.clone(),
            bytes.clone(),
        );
        let mut buffer = [0; 3];
        assert_eq!(reader.read(&mut buffer).unwrap(), 3);
        assert_eq!(reader.read(&mut buffer).unwrap(), 2);
        let mut writer = ProgressWriter::new(
            Vec::new(),
            Some("reply.txt".into()),
            Some(4),
            sender,
            bytes.clone(),
        );
        writer.write_all(b"data").unwrap();
        assert_eq!(bytes.load(std::sync::atomic::Ordering::Relaxed), 9);
    }

    #[test]
    fn abandoned_download_batch_removes_partial_files() {
        let root = tempfile::tempdir().unwrap();
        let downloads = DownloadBatch::default();
        let (mut writer, _) = downloads
            .create_writer(root.path(), "partial.bin", false, None)
            .unwrap();
        writer.write_all(b"incomplete").unwrap();
        drop(writer);
        drop(downloads);

        assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 0);
    }

    #[test]
    fn zmodem_download_honors_overwrite_only_after_success() {
        use oxideterm_modem_transfer::zmodem::{ZFrameType, encode_hex_header};

        // ZFILE's ZF1 byte is index 2: default, protect, rename, and clobber.
        for (management, cancelled) in [(0, false), (7, false), (8, false), (4, false), (4, true)] {
            let root = tempfile::tempdir().unwrap();
            std::fs::write(root.path().join("report.txt"), b"existing").unwrap();
            let mut input = encode_hex_header(ZFrameType::ZFile, [0, 0, management, 1], true);
            // Fixed data frames use independently calculated CRC-16/XMODEM checksums.
            input.extend_from_slice(b"report.txt\x0010\x18k0m");
            input.extend(encode_hex_header(ZFrameType::ZData, [0; 4], true));
            input.extend_from_slice(b"downloaded\x18h\xaa\x88");
            if cancelled {
                input.extend(encode_hex_header(ZFrameType::ZAbort, [0; 4], false));
            } else {
                input.extend(encode_hex_header(ZFrameType::ZEof, [10, 0, 0, 0], true));
                input.extend(encode_hex_header(ZFrameType::ZFin, [0; 4], false));
                input.extend_from_slice(b"OO");
            }
            let (sender, receiver) = async_channel::unbounded();
            run_modem_worker_job(
                ModemWorkerJob {
                    kermit: Default::default(),
                    auto_detected: false,
                    transfer: ModemTransfer::new(&input),
                    request: TerminalModemTransferRequest::new(
                        DetectedModemProtocol::Zmodem,
                        ModemTransferDirection::Download,
                    ),
                    selection: ModemPromptSelection::DownloadRoot(root.path().into()),
                    xmodem_block_size: Default::default(),
                    audit: None,
                    connection_lost: Arc::new(std::sync::atomic::AtomicBool::new(false)),
                    payload_bytes: Arc::new(std::sync::atomic::AtomicU64::new(0)),
                    completed_files: None,
                },
                sender,
            );
            let last_event = std::iter::from_fn(|| receiver.recv_blocking().ok())
                .last()
                .unwrap();
            if cancelled {
                assert!(matches!(last_event, ModemWorkerEvent::Cancelled));
            } else {
                assert!(matches!(last_event, ModemWorkerEvent::Completed));
            }
            let mut files: Vec<_> = std::fs::read_dir(root.path())
                .unwrap()
                .map(|entry| {
                    let entry = entry.unwrap();
                    (
                        entry.file_name().to_string_lossy().into_owned(),
                        std::fs::read(entry.path()).unwrap(),
                    )
                })
                .collect();
            files.sort();
            let expected = if cancelled {
                vec![("report.txt".to_string(), b"existing".to_vec())]
            } else if management == 4 {
                vec![("report.txt".to_string(), b"downloaded".to_vec())]
            } else {
                vec![
                    ("report (1).txt".to_string(), b"downloaded".to_vec()),
                    ("report.txt".to_string(), b"existing".to_vec()),
                ]
            };
            assert_eq!(
                files, expected,
                "management={management}, cancelled={cancelled}"
            );
        }
    }

    fn kermit_job(transfer: ModemTransfer, selection: ModemPromptSelection) -> ModemWorkerJob {
        let direction = match &selection {
            ModemPromptSelection::UploadFiles(_) => ModemTransferDirection::Upload,
            ModemPromptSelection::DownloadRoot(_) => ModemTransferDirection::Download,
            ModemPromptSelection::Cancelled => unreachable!(),
        };
        ModemWorkerJob {
            kermit: Default::default(),
            auto_detected: false,
            transfer,
            request: TerminalModemTransferRequest::new(DetectedModemProtocol::Kermit, direction),
            selection,
            xmodem_block_size: Default::default(),
            audit: None,
            connection_lost: Default::default(),
            payload_bytes: Default::default(),
            completed_files: None,
        }
    }

    #[test]
    fn kermit_workers_commit_batch_and_report_progress_and_completed_files() {
        use oxideterm_audit::{
            AuditCategory, AuditContext, AuditPhase, AuditPolicy, AuditQuery, AuditService,
            AuditSource, AuditStore,
        };

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("downloads");
        let files: [(&str, &[u8]); 2] = [
            ("first.bin", b"\x00\xff#~\r\n"),
            ("second.txt", b"second file"),
        ];
        let paths = files
            .iter()
            .map(|(name, bytes)| {
                let path = dir.path().join(name);
                std::fs::write(&path, bytes).unwrap();
                path
            })
            .collect();
        let db = dir.path().join("audit.db");
        AuditStore::open(&db, &TestKeys)
            .unwrap()
            .set_policy(AuditPolicy {
                enabled: true,
                ..Default::default()
            })
            .unwrap();
        let service = AuditService::with_key_provider(db.clone(), TestKeys).unwrap();
        let context = AuditContext::new(service.client(), AuditSource::User);
        enum Signal {
            Write,
            Finished,
        }
        let (wake, ready) = std::sync::mpsc::channel();
        let endpoint = || {
            let wake = wake.clone();
            ModemTransfer::new_with_wake(
                &[],
                Some(Arc::new(move || {
                    let _ = wake.send(Signal::Write);
                })),
            )
        };
        let upload = endpoint();
        let download = endpoint();
        let send = kermit_job(upload.clone(), ModemPromptSelection::UploadFiles(paths));
        let mut receive = kermit_job(
            download.clone(),
            ModemPromptSelection::DownloadRoot(root.clone()),
        );
        receive.auto_detected = true;
        let workers = [send, receive].map(|mut job| {
            job.audit = Some(context.operation(AuditCategory::File, "file_transfer", None));
            let (tx, rx) = async_channel::unbounded();
            let wake = wake.clone();
            let handle = std::thread::spawn(move || {
                run_modem_worker_job(job, tx);
                let _ = wake.send(Signal::Finished);
            });
            (handle, rx)
        });
        let mut finished = 0;
        let mut saw_break = false;
        while finished < workers.len() {
            match ready.recv_timeout(Duration::from_secs(10)) {
                Ok(Signal::Finished) => {
                    finished += 1;
                    continue;
                }
                Ok(Signal::Write) => {}
                Err(_) => {
                    upload.stop();
                    download.stop();
                    panic!("Kermit workers stalled");
                }
            }
            for (source, peer) in [(&upload, &download), (&download, &upload)] {
                while let Some(packet) = source.take_server_write() {
                    // The receiver must not publish either file before the batch break.
                    if packet.get(3) == Some(&b'B') {
                        saw_break = true;
                        for (name, _) in files {
                            assert!(!root.join(name).exists());
                        }
                    }
                    peer.push_remote_output(&packet);
                    source.complete_server_write(packet.len());
                }
            }
        }
        assert!(saw_break);
        for (handle, rx) in workers {
            handle.join().unwrap();
            let events: Vec<_> = std::iter::from_fn(|| rx.recv_blocking().ok()).collect();
            assert!(matches!(events.last(), Some(ModemWorkerEvent::Completed)));
            for (name, bytes) in files {
                assert!(events.iter().any(|event| matches!(
                    event, ModemWorkerEvent::Progress(p)
                        if p.file_name.as_deref() == Some(name)
                            && p.transferred_bytes == bytes.len() as u64
                            && p.total_bytes == Some(bytes.len() as u64)
                )));
            }
        }
        for (name, bytes) in files {
            assert_eq!(std::fs::read(root.join(name)).unwrap(), bytes);
        }
        drop(context);
        drop(service);
        let records = AuditStore::open(&db, &TestKeys)
            .unwrap()
            .query(&AuditQuery {
                category: Some(AuditCategory::File),
                limit: 16,
                ..Default::default()
            })
            .unwrap()
            .records;
        for direction in ["direction=Upload", "direction=Download"] {
            assert!(records.iter().any(|record| {
                record
                    .details
                    .operation
                    .as_ref()
                    .is_some_and(|op| op.phase == Some(AuditPhase::Result))
                    && record.details.detail.as_ref().is_some_and(|detail| {
                        detail.starts_with("protocol=kermit;")
                            && detail.contains(direction)
                            && detail.ends_with("completed_files=2")
                    })
            }));
        }
    }

    #[test]
    fn kermit_recursive_receive_keeps_conflicts_inside_the_chosen_parent() {
        let wire = b"\x01) S~% @-#R\r\x01(!Fsub/x\"\r\x01&\"Dnew9\r\x01##ZB\r\x01#$B+\r";
        for conflict in [
            KermitConflict::Rename,
            KermitConflict::Skip,
            KermitConflict::Replace,
        ] {
            let dir = tempfile::tempdir().unwrap();
            let parent = dir.path().join("sub");
            std::fs::create_dir(&parent).unwrap();
            std::fs::write(parent.join("x"), b"old").unwrap();
            let mut job = kermit_job(
                ModemTransfer::new(wire),
                ModemPromptSelection::DownloadRoot(dir.path().into()),
            );
            job.kermit.config.recursive = true;
            job.kermit.conflict = conflict;
            let (tx, rx) = async_channel::unbounded();
            run_modem_worker_job(job, tx);
            assert!(matches!(
                std::iter::from_fn(|| rx.recv_blocking().ok()).last(),
                Some(ModemWorkerEvent::Completed)
            ));
            let expected = if conflict == KermitConflict::Replace {
                b"new"
            } else {
                b"old"
            };
            assert_eq!(std::fs::read(parent.join("x")).unwrap(), expected);
            if conflict == KermitConflict::Rename {
                assert_eq!(std::fs::read(parent.join("x (1)")).unwrap(), b"new");
            } else {
                assert_eq!(std::fs::read_dir(&parent).unwrap().count(), 1);
            }
        }
    }

    #[test]
    fn interrupted_kermit_download_resumes_suffix_and_restores_utc_mtime() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let selection = ModemPromptSelection::DownloadRoot(root.into());
        use oxideterm_modem_transfer::kermit::{
            CR, KermitCheckType,
            KermitPacketType::*,
            packet::{KermitPacket, encode_packet},
        };
        let identity = format!("{:x}", Sha256::digest(b"defghi"));
        let attrs = format!("!!1\"!B1!60dOX1:{identity}+!R");
        let mut input = Vec::new();
        for (seq, (packet_type, data)) in [
            (SendInit, b"~% @-#Y1~>$~~".as_slice()),
            (FileHeader, b"x"),
            (Attributes, attrs.as_bytes()),
            (Data, b"def"),
            (Error, b""),
        ]
        .into_iter()
        .enumerate()
        {
            input.extend(
                encode_packet(
                    &KermitPacket {
                        seq: seq as u8,
                        packet_type,
                        data: data.to_vec(),
                    },
                    KermitCheckType::Type1,
                    CR,
                    0,
                    0,
                    false,
                )
                .unwrap(),
            );
        }
        let interrupted = ModemTransfer::new(&input);
        let (tx, rx) = async_channel::unbounded();
        run_modem_worker_job(kermit_job(interrupted, selection.clone()), tx);
        assert!(matches!(
            std::iter::from_fn(|| rx.recv_blocking().ok()).last(),
            Some(ModemWorkerEvent::Cancelled)
        ));
        let partial = root.join(format!(".oxideterm-{identity}.part"));
        assert_eq!(std::fs::read(&partial).unwrap(), b"def");
        assert!(!root.join("x").exists());

        let (wake, ready) = std::sync::mpsc::channel();
        let endpoint = || {
            let wake = wake.clone();
            ModemTransfer::new_with_wake(
                &[],
                Some(Arc::new(move || {
                    let _ = wake.send(false);
                })),
            )
        };
        let upload = endpoint();
        let download = endpoint();
        let job = kermit_job(download.clone(), selection);
        let (tx, rx) = async_channel::unbounded();
        let worker = std::thread::spawn(move || {
            run_modem_worker_job(job, tx);
            let _ = wake.send(true);
        });
        let mut peer = upload.clone();
        let sender = std::thread::spawn(move || {
            let config = KermitConfig {
                request_resume: true,
                ..Default::default()
            };
            let entry = KermitSendStreamEntry {
                file_name: "x".into(),
                identity: Some(identity),
                permissions: None,
                file_size: 6,
                mtime_utc: Some("20000101 00:00:00".into()),
                mode: config.mode,
                reader: std::io::Cursor::new(b"defghi"),
            };
            send_kermit_stream_with_report(&mut peer, &mut [entry], &config)
        });
        loop {
            let finished = ready
                .recv_timeout(Duration::from_secs(10))
                .unwrap_or_else(|_| {
                    upload.stop();
                    download.stop();
                    panic!("Kermit resume stalled");
                });
            for (source, target) in [(&upload, &download), (&download, &upload)] {
                while let Some(packet) = source.take_server_write() {
                    target.push_remote_output(&packet);
                    source.complete_server_write(packet.len());
                }
            }
            if finished {
                break;
            }
        }
        worker.join().unwrap();
        assert!(matches!(
            std::iter::from_fn(|| rx.recv_blocking().ok()).last(),
            Some(ModemWorkerEvent::Completed)
        ));
        assert_eq!(sender.join().unwrap().unwrap().bytes_sent, 3);
        let final_path = root.join("x");
        assert_eq!(std::fs::read(&final_path).unwrap(), b"defghi");
        assert!(!partial.exists());
        let modified = final_path.metadata().unwrap().modified().unwrap();
        let expected = SystemTime::UNIX_EPOCH + Duration::from_secs(946_684_800);
        let tolerance = Duration::from_secs(2);
        assert!((expected - tolerance..=expected + tolerance).contains(&modified));
    }

    #[test]
    fn kermit_resend_restarts_without_identity_and_never_commits_a_corrupt_prefix() {
        let dir = tempfile::tempdir().unwrap();
        let legacy = dir.path().join(".x.oxideterm.part");
        std::fs::write(&legacy, b"bad").unwrap();
        let wire = b"\x010 S~% @-#Y1~>$~~=\r\x01$!Fx#\r\x01/\"A!!1\"!B1!6+!RR\r\x01)#DdefghiZ\r\x01#$ZC\r\x01#%B,\r";
        let job = kermit_job(
            ModemTransfer::new(wire),
            ModemPromptSelection::DownloadRoot(dir.path().into()),
        );
        let (tx, rx) = async_channel::unbounded();
        run_modem_worker_job(job, tx);
        assert!(matches!(
            std::iter::from_fn(|| rx.recv_blocking().ok()).last(),
            Some(ModemWorkerEvent::Completed)
        ));
        assert_eq!(std::fs::read(dir.path().join("x")).unwrap(), b"defghi");
        assert_eq!(std::fs::read(legacy).unwrap(), b"bad");

        let identity = format!("{:x}", Sha256::digest(b"defghi"));
        let partial = dir.path().join(format!(".oxideterm-{identity}.part"));
        std::fs::write(&partial, b"bad").unwrap();
        let header = KermitFileHeader {
            file_name: "x".into(),
            file_size: Some(6),
            identity: Some(identity),
            mode: KermitTransferMode::Binary,
            can_resume: true,
            resume_offset: 0,
            permissions: None,
            mtime_utc: None,
        };
        let batch = DownloadBatch::default();
        let (mut writer, _) = batch
            .create_writer(dir.path(), "x", true, Some(&header))
            .unwrap();
        writer.write_all(b"ghi").unwrap();
        assert_eq!(
            writer.flush().unwrap_err().kind(),
            std::io::ErrorKind::InvalidData
        );
        drop(writer);
        batch.commit(dir.path(), &mut None).unwrap();
        assert_eq!(std::fs::read(dir.path().join("x")).unwrap(), b"defghi");
        assert!(!partial.exists());

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let header = KermitFileHeader {
                permissions: Some(0o777),
                ..header
            };
            let (mut writer, _) = batch
                .create_writer(dir.path(), "x", true, Some(&header))
                .unwrap();
            writer.write_all(b"defghi").unwrap();
            writer.flush().unwrap();
            drop(writer);
            let staged = batch.pending.lock()[0].temporary_file.to_path_buf();
            assert_eq!(staged.metadata().unwrap().permissions().mode() & 0o077, 0);
            batch.commit(dir.path(), &mut None).unwrap();
            assert_eq!(
                dir.path()
                    .join("x")
                    .metadata()
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777,
                0o644
            );
        }
    }

    #[test]
    fn kermit_loadb_keeps_type_one_and_single_image_with_long_or_short_peer() {
        use oxideterm_modem_transfer::kermit::{
            KermitCheckType, KermitPacketType::*, negotiation::KermitInitParams,
            packet::decode_packet,
        };

        let dir = tempfile::tempdir().unwrap();
        let first = dir.path().join("boot.bin");
        let second = dir.path().join("other.bin");
        let image = [b'a'; 182];
        std::fs::write(&first, image).unwrap();
        std::fs::write(&second, b"excluded").unwrap();
        // Extra ACKs let an erroneous second upload finish instead of timing out.
        for (init, long) in [
            (b"\x01) Y~% @-#X\r".as_slice(), false),
            (b"\x010 Y~! @-#N1N\" ~~#\r".as_slice(), true),
        ] {
            let transfer = ModemTransfer::new(&[init,b"\x01#!Y?\r\x01#\"Y@\r\x01##YA\r\x01#$YB\r\x01#%YC\r\x01#&YD\r\x01#'YE\r\x01#(YF\r\x01#)YG\r"].concat());
            let mut job = kermit_job(
                transfer.clone(),
                ModemPromptSelection::UploadFiles(vec![first.clone(), second.clone()]),
            );
            job.request = TerminalModemTransferRequest::uboot_loadb();
            let (tx, rx) = async_channel::unbounded();
            run_modem_worker_job(job, tx);
            assert!(matches!(
                std::iter::from_fn(|| rx.recv_blocking().ok()).last(),
                Some(ModemWorkerEvent::Completed)
            ));
            let packets: Vec<_> = std::iter::from_fn(|| transfer.take_server_write())
                .map(|raw| {
                    if raw[3] == b'D' {
                        assert_eq!(raw[1] == b' ', long);
                    }
                    decode_packet(&raw, KermitCheckType::Type1).unwrap()
                })
                .collect();
            let kinds: Vec<_> = packets.iter().map(|p| p.packet_type).collect();
            if long {
                assert_eq!(kinds, [SendInit, FileHeader, Data, Eof, Break]);
            } else {
                assert_eq!(kinds, [SendInit, FileHeader, Data, Data, Eof, Break]);
            }
            // A basic peer could force short frames even if the worker offered extensions.
            let offer = KermitInitParams::decode(&packets[0].data).unwrap();
            assert_eq!((offer.chkt, offer.capas), (KermitCheckType::Type1, 2));
            assert_eq!(packets[1].data, b"boot.bin");
            assert_eq!(
                packets
                    .iter()
                    .filter(|p| p.packet_type == Data)
                    .flat_map(|p| p.data.iter().copied())
                    .collect::<Vec<_>>(),
                image
            );
        }
    }

    #[test]
    fn kermit_discard_does_not_persist_partial_file_or_rename_its_replacement() {
        use oxideterm_modem_transfer::kermit::{
            CR, KermitCheckType,
            KermitPacketType::*,
            negotiation::KermitInitParams,
            packet::{KermitPacket, encode_packet},
        };

        let init = KermitInitParams::from_config(&KermitConfig::basic_uboot())
            .encode()
            .unwrap();
        let mut input = Vec::new();
        for (seq, (packet_type, data)) in [
            (SendInit, init.as_slice()),
            (FileHeader, b"report.txt"),
            (Data, b"partial"),
            (Eof, b"D"),
            (FileHeader, b"report.txt"),
            (Data, b"complete"),
            (Eof, b""),
            (Break, b""),
        ]
        .into_iter()
        .enumerate()
        {
            let packet = KermitPacket {
                seq: seq as u8,
                packet_type,
                data: data.to_vec(),
            };
            input.extend(encode_packet(&packet, KermitCheckType::Type1, CR, 0, 0, false).unwrap());
        }
        let root = tempfile::tempdir().unwrap();
        let job = kermit_job(
            ModemTransfer::new(&input),
            ModemPromptSelection::DownloadRoot(root.path().into()),
        );
        let (tx, rx) = async_channel::unbounded();
        run_modem_worker_job(job, tx);
        assert!(matches!(
            std::iter::from_fn(|| rx.recv_blocking().ok()).last(),
            Some(ModemWorkerEvent::Completed)
        ));
        assert_eq!(
            std::fs::read(root.path().join("report.txt")).unwrap(),
            b"complete"
        );
        assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 1);
    }

    #[test]
    fn remote_paths_are_reduced_to_safe_file_names() {
        assert_eq!(
            safe_download_file_name("../../report.txt").unwrap(),
            "report.txt"
        );
        assert!(safe_download_file_name("..").is_err());
        assert!(safe_download_file_name("/").is_err());
    }

    #[test]
    fn detected_zmodem_download_replies_once_to_opening_request() {
        use oxideterm_modem_transfer::zmodem::{ZFrameType, encode_hex_header};

        let dir = tempfile::tempdir().unwrap();
        let mut input = encode_hex_header(ZFrameType::ZrqInit, [0; 4], true);
        input.extend(encode_hex_header(ZFrameType::ZFin, [0; 4], false));
        input.extend_from_slice(b"OO");
        let transfer = ModemTransfer::new(&input);
        let (sender, receiver) = async_channel::unbounded();
        run_modem_worker_job(
            ModemWorkerJob {
                kermit: Default::default(),
                auto_detected: true,
                transfer: transfer.clone(),
                request: TerminalModemTransferRequest::new(
                    DetectedModemProtocol::Zmodem,
                    ModemTransferDirection::Download,
                ),
                selection: ModemPromptSelection::DownloadRoot(dir.path().into()),
                xmodem_block_size: Default::default(),
                audit: None,
                connection_lost: Default::default(),
                payload_bytes: Default::default(),
                completed_files: None,
            },
            sender,
        );
        assert!(matches!(
            receiver.recv_blocking().unwrap(),
            ModemWorkerEvent::Completed
        ));
        let replies: Vec<_> = std::iter::from_fn(|| transfer.take_server_write()).collect();
        assert_eq!(
            replies,
            [
                encode_hex_header(ZFrameType::ZrInit, [0, 0x20, 0, 0x63], true),
                encode_hex_header(ZFrameType::ZFin, [0; 4], false),
            ]
        );
    }

    #[test]
    fn zmodem_upload_remote_skip_emits_remote_skipped_failure_instead_of_completed() {
        use oxideterm_modem_transfer::zmodem::{ZFrameType, encode_hex_header};
        let dir = tempfile::tempdir().unwrap();
        let file_path = dir.path().join("nginx.conf");
        std::fs::write(&file_path, b"worker_processes auto;\n").unwrap();
        let mut peer_input = encode_hex_header(ZFrameType::ZrInit, [0, 0, 0, 0x23], true);
        peer_input.extend(encode_hex_header(ZFrameType::ZSkip, [0; 4], false));
        peer_input.extend(encode_hex_header(ZFrameType::ZFin, [0; 4], false));

        let cancel = [[0x18; 8], [0x08; 8]].concat();
        let transfer = ModemTransfer::new_with_wake_and_cancel(&peer_input, None, &cancel);
        let (sender, receiver) = async_channel::unbounded();
        run_modem_worker_job(
            ModemWorkerJob {
                kermit: Default::default(),
                auto_detected: false,
                transfer: transfer.clone(),
                request: TerminalModemTransferRequest::new(
                    DetectedModemProtocol::Zmodem,
                    ModemTransferDirection::Upload,
                ),
                selection: ModemPromptSelection::UploadFiles(vec![file_path]),
                xmodem_block_size: Default::default(),
                audit: None,
                connection_lost: Arc::new(std::sync::atomic::AtomicBool::new(false)),
                payload_bytes: Arc::new(std::sync::atomic::AtomicU64::new(0)),
                completed_files: None,
            },
            sender,
        );

        let events: Vec<_> = std::iter::from_fn(|| receiver.recv_blocking().ok()).collect();
        assert!(
            matches!(
                events.last(),
                Some(ModemWorkerEvent::Failed(ModemFailure::RemoteSkipped))
            ),
            "remote ZSkip must not report Completed"
        );
        let wire: Vec<_> = std::iter::from_fn(|| transfer.take_server_write())
            .flatten()
            .collect();
        assert!(wire.ends_with(b"OO"));
        assert!(!wire.ends_with(&cancel));
    }
}
