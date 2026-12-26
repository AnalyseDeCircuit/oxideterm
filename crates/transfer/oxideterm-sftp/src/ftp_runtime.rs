// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    BackgroundTransferDirection, BackgroundTransferKind, BackgroundTransferSnapshot,
    BackgroundTransferState, BrowserTransferEvent, ChmodTarget, LocalDownloadDisposition,
    PermissionModeDraft, PreviewContent, RemoteSftpListing, SftpFileEntry, SftpFileType,
    SftpPreviewSaveResult, SftpSession, SftpTransferManager, TransferDirection, TransferProtocol,
    TransferStrategy, parse_octal_permissions,
};
use oxideterm_ftp::{ConnectOptions, FtpSession};
use std::{
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio_util::sync::CancellationToken;

pub struct FtpRuntime {
    pub options: Arc<ConnectOptions>,
    pub cancel: CancellationToken,
    browse_stale: std::sync::atomic::AtomicBool,
    browse: tokio::sync::Mutex<Option<FtpSession>>,
    connection_error: Box<dyn Fn(&oxideterm_ftp::Error) -> String + Send + Sync>,
}

impl FtpRuntime {
    pub fn transfer_protocol(&self) -> TransferProtocol {
        if self.options.security == oxideterm_ftp::Security::ExplicitTls {
            TransferProtocol::Ftps
        } else {
            TransferProtocol::Ftp
        }
    }

    pub fn endpoint_audit_context(
        &self,
        mut context: oxideterm_audit::AuditContext,
    ) -> oxideterm_audit::AuditContext {
        context.protocol = Some(
            if self.transfer_protocol() == TransferProtocol::Ftps {
                "ftps"
            } else {
                "ftp"
            }
            .into(),
        );
        context.target = Some(oxideterm_audit::redact(&format!(
            "{}@{}:{}",
            self.options.username, self.options.host, self.options.port
        )));
        context
    }
    pub async fn preview(&self, path: &str, offset: u64) -> Result<PreviewContent, String> {
        let mut session = self.transfer().await?;
        let limit = 10 * 1024 * 1024;
        let mut bytes = match session.read(path, limit, &self.cancel).await {
            Ok(bytes) => zeroize::Zeroizing::new(bytes),
            Err(oxideterm_ftp::Error::TooLarge) => {
                return Ok(PreviewContent::TooLarge {
                    size: limit as u64 + 1,
                    max_size: limit as u64,
                    recommend_download: true,
                });
            }
            Err(error) => return Err(error.to_string()),
        };
        let extension = Path::new(path)
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if matches!(
            extension.as_str(),
            "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp"
        ) {
            return Ok(PreviewContent::ImageBytes {
                data: std::mem::take(&mut *bytes),
                mime_type: format!(
                    "image/{}",
                    if extension == "jpg" {
                        "jpeg"
                    } else {
                        &extension
                    }
                ),
            });
        }
        if oxideterm_preview::is_likely_text_content(&bytes) {
            let (data, encoding, confidence, has_bom) =
                oxideterm_preview::detect_and_decode(&bytes);
            return Ok(PreviewContent::Text {
                data,
                version: None,
                mime_type: Some("text/plain".into()),
                language: oxideterm_preview::extension_to_language(&extension),
                encoding,
                confidence,
                has_bom,
            });
        }
        let start = usize::try_from(offset)
            .unwrap_or(usize::MAX)
            .min(bytes.len());
        let end = (start + 64 * 1024).min(bytes.len());
        Ok(PreviewContent::BinaryPage {
            total_size: bytes.len() as u64,
            bytes: Arc::new(bytes),
            offset: start as u64,
            chunk_size: (end - start) as u64,
            modified: None,
        })
    }

    pub async fn save(
        &self,
        path: &str,
        bytes: &[u8],
        encoding: &str,
    ) -> Result<SftpPreviewSaveResult, String> {
        let mut session = self.transfer().await?;
        let result = session.write(path, bytes, &self.cancel).await;
        if result.is_err() {
            self.cleanup_upload(&mut session).await;
        }
        result.map_err(|error| error.to_string())?;
        Ok(SftpPreviewSaveResult {
            version: None,
            mtime: None,
            size: Some(bytes.len() as u64),
            encoding_used: encoding.to_owned(),
            atomic_write: false,
        })
    }
    pub fn adopt(
        options: ConnectOptions,
        session: FtpSession,
        connection_error: impl Fn(&oxideterm_ftp::Error) -> String + Send + Sync + 'static,
    ) -> Self {
        Self {
            connection_error: Box::new(connection_error),
            options: Arc::new(options),
            cancel: CancellationToken::new(),
            browse_stale: Default::default(),
            browse: tokio::sync::Mutex::new(Some(session)),
        }
    }

    // Leave in-flight transfers alone. Never replay a mutation on a new socket.
    pub fn invalidate_browse_socket(&self) {
        self.browse_stale
            .store(true, std::sync::atomic::Ordering::Release);
    }

    async fn browsing(&self) -> Result<tokio::sync::MappedMutexGuard<'_, FtpSession>, String> {
        let mut slot = self.browse.lock().await;
        if self
            .browse_stale
            .swap(false, std::sync::atomic::Ordering::AcqRel)
        {
            slot.take();
        }
        if !slot.as_ref().is_some_and(FtpSession::is_reusable) {
            *slot = Some(
                FtpSession::connect(&self.options, &self.cancel)
                    .await
                    .map_err(|error| (self.connection_error)(&error))?,
            );
        }
        Ok(tokio::sync::MutexGuard::map(slot, |slot| {
            slot.as_mut().expect("connected FTP session")
        }))
    }

    pub async fn transfer(&self) -> Result<FtpSession, String> {
        FtpSession::connect(&self.options, &self.cancel)
            .await
            .map_err(|error| (self.connection_error)(&error))
    }

    async fn cleanup_upload(&self, session: &mut FtpSession) {
        let Some(path) = session.take_pending_upload() else {
            return;
        };
        // A cancelled transfer socket may have an unread final reply. Cleanup
        // owns a separate, bounded connection and touches only its staging file.
        let _ = tokio::time::timeout(Duration::from_secs(5), async {
            let cancel = CancellationToken::new();
            let mut cleanup = FtpSession::connect(&self.options, &cancel).await?;
            cleanup.delete(&path, false, &cancel).await
        })
        .await;
    }

    pub async fn listing(&self, path: &str) -> Result<RemoteSftpListing, String> {
        let mut session = self.browsing().await?;
        let path = if path.is_empty() {
            session.home().to_owned()
        } else {
            path.to_owned()
        };
        let entries = session
            .list(&path, &self.cancel)
            .await
            .map_err(|error| error.to_string())?;
        let files = entries
            .into_iter()
            .map(|entry| {
                let is_dir = entry.kind == oxideterm_ftp::EntryKind::Directory;
                SftpFileEntry {
                    path: format!("{}/{}", path.trim_end_matches('/'), entry.name),
                    name: entry.name,
                    file_type: if is_dir {
                        SftpFileType::Directory
                    } else {
                        SftpFileType::File
                    },
                    size: entry.size.unwrap_or(0),
                    size_known: entry.size.is_some(),
                    modified: entry
                        .modified
                        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
                        .map(|duration| duration.as_secs() as i64),
                    permissions: entry.permissions.map(|mode| format!("{mode:04o}")),
                    owner: None,
                    group: None,
                    is_symlink: entry.kind == oxideterm_ftp::EntryKind::Symlink,
                    symlink_target: None,
                }
            })
            .collect();
        Ok(RemoteSftpListing {
            cwd: path,
            files: std::sync::Arc::new(files),
        })
    }
}

pub enum MutationSession {
    Sftp(SftpSession),
    Ftp {
        session: tokio::sync::Mutex<FtpSession>,
        cancel: CancellationToken,
    },
    Container {
        runtime: Arc<crate::ContainerRuntime>,
    },
}

impl MutationSession {
    fn chmod_session(&self) -> Result<&SftpSession, String> {
        match self {
            Self::Sftp(session) => Ok(session),
            Self::Ftp { .. } | Self::Container { .. } => {
                Err("Changing permissions is only supported on SFTP connections.".to_string())
            }
        }
    }

    pub async fn chmod(&self, path: &str, mode: u32) -> Result<(), String> {
        self.chmod_session()?
            .chmod(path, mode)
            .await
            .map_err(|e| e.to_string())
    }

    pub async fn chmod_batch(
        &self,
        targets: &[ChmodTarget],
        draft: PermissionModeDraft,
    ) -> Result<usize, String> {
        let session = self.chmod_session()?;
        let mut succeeded = 0;
        let mut failures = Vec::new();
        for target in targets {
            let path = &target.path;
            let result = async {
                let mode = match draft.resolve_for_file(target.current_mode) {
                    Ok(mode) => mode,
                    Err(_) => {
                        let info = session.stat(path).await.map_err(|e| e.to_string())?;
                        draft.resolve_for_file(parse_octal_permissions(&info.permissions))?
                    }
                };
                session.chmod(path, mode).await.map_err(|e| e.to_string())
            }
            .await;
            match result {
                Ok(()) => succeeded += 1,
                Err(error) => {
                    failures.push(format!("{}: {error}", crate::display_remote_path(path)))
                }
            }
        }
        if failures.is_empty() {
            Ok(succeeded)
        } else {
            Err(format!(
                "chmod: {succeeded} succeeded, {} failed:\n{}",
                failures.len(),
                failures.join("\n")
            ))
        }
    }

    pub async fn mkdir(&self, path: &str) -> Result<(), String> {
        match self {
            Self::Sftp(session) => session.mkdir(path).await.map_err(|e| e.to_string()),
            Self::Ftp { session, cancel } => session
                .lock()
                .await
                .mkdir(path, cancel)
                .await
                .map_err(|e| e.to_string()),
            Self::Container { runtime } => runtime.mkdir(path).await,
        }
    }
    pub async fn rename(&self, from: &str, to: &str) -> Result<(), String> {
        match self {
            Self::Sftp(session) => session.rename(from, to).await.map_err(|e| e.to_string()),
            Self::Ftp { session, cancel } => session
                .lock()
                .await
                .rename(from, to, cancel)
                .await
                .map_err(|e| e.to_string()),
            Self::Container { runtime } => runtime.rename(from, to).await,
        }
    }
    pub async fn delete_recursive(&self, path: &str) -> Result<u64, String> {
        match self {
            Self::Sftp(session) => session
                .delete_recursive(path)
                .await
                .map_err(|e| e.to_string()),
            Self::Ftp { session, cancel } => session
                .lock()
                .await
                .delete_recursive(path, cancel)
                .await
                .map_err(|e| e.to_string()),
            Self::Container { runtime } => runtime.delete_recursive(path).await,
        }
    }
}

impl Drop for FtpRuntime {
    fn drop(&mut self) {
        // Transfers retain the runtime independently from the visible tab.
        self.cancel.cancel();
    }
}

pub struct FtpTransferRequest<'a> {
    pub transfer_id: &'a str,
    pub direction: TransferDirection,
    pub directory: bool,
    pub local: &'a str,
    pub remote: &'a str,
    pub disposition: LocalDownloadDisposition,
    pub owner: &'a str,
    pub audit_context: Option<&'a oxideterm_audit::AuditContext>,
}

pub async fn run_ftp_transfer(
    runtime: &FtpRuntime,
    manager: &Arc<SftpTransferManager>,
    request: FtpTransferRequest<'_>,
    emit: impl Fn(BrowserTransferEvent) + Send + Sync,
) -> Result<(), String> {
    let FtpTransferRequest {
        transfer_id,
        direction,
        directory,
        local,
        remote,
        disposition,
        owner,
        audit_context: request_audit,
    } = request;
    let emit = &emit;
    let protocol = runtime.transfer_protocol();
    emit(BrowserTransferEvent::ProtocolResolved(protocol));
    let control = manager
        .get_control(transfer_id)
        .ok_or_else(|| "FTP transfer is no longer registered".to_owned())?;
    let token = runtime.cancel.child_token();
    let mut cancellation = control.subscribe_cancellation();
    let mut background = BackgroundTransferSnapshot::new(
        transfer_id.to_owned(),
        owner.to_owned(),
        Path::new(remote)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(remote)
            .to_owned(),
        local.to_owned(),
        remote.to_owned(),
        if direction == TransferDirection::Upload {
            BackgroundTransferDirection::Upload
        } else {
            BackgroundTransferDirection::Download
        },
        if directory {
            BackgroundTransferKind::Directory
        } else {
            BackgroundTransferKind::File
        },
        if directory {
            TransferStrategy::DirectoryRecursive
        } else {
            TransferStrategy::File
        },
        0,
        0,
    );
    background.protocol = protocol;
    let transfer_audit = request_audit
        .cloned()
        .map(|context| runtime.endpoint_audit_context(context));
    manager.register_background_transfer(background, transfer_audit.as_ref());
    let started = Instant::now();
    manager.mark_background_transfer_active(transfer_id);
    let last_delivery = parking_lot::Mutex::new((started, None));
    let last_delivery = &last_delivery;
    let progress = |progress: oxideterm_ftp::TransferProgress| async move {
        last_delivery.lock().1 = Some(progress);
        manager
            .check_control(transfer_id)
            .await
            .map_err(|_| oxideterm_ftp::Error::Cancelled)?;
        let limit = manager.speed_limit_bps();
        if limit > 0 {
            let expected = Duration::from_nanos(
                (u128::from(progress.completed) * 1_000_000_000 / limit as u128)
                    .min(u128::from(u64::MAX)) as u64,
            );
            if let Some(wait) = expected.checked_sub(started.elapsed()) {
                tokio::time::sleep(wait).await;
            }
        }
        let due = {
            let mut last = last_delivery.lock();
            if last.0.elapsed() >= Duration::from_millis(50) {
                last.0 = Instant::now();
                true
            } else {
                false
            }
        };
        if due && progress.total != Some(progress.completed) {
            let speed =
                (progress.completed as f64 / started.elapsed().as_secs_f64().max(0.001)) as u64;
            manager.update_background_transfer_progress(
                transfer_id,
                progress.completed,
                progress.total.unwrap_or(0),
                speed,
            );
            emit(BrowserTransferEvent::Progress {
                transferred: progress.completed,
                total: progress.total.unwrap_or(0),
                speed,
            });
        }
        Ok(())
    };
    let mut session = None;
    let result = {
        let operation = async {
            if direction == TransferDirection::Download
                && !directory
                && disposition == LocalDownloadDisposition::CreateNew
                && tokio::fs::try_exists(local).await?
            {
                return Err(oxideterm_ftp::Error::Io(std::io::Error::from(
                    std::io::ErrorKind::AlreadyExists,
                )));
            }
            if disposition == LocalDownloadDisposition::ResumeVerified {
                return Err(oxideterm_ftp::Error::InvalidInput);
            }
            session = Some(
                FtpSession::connect(&runtime.options, &token)
                    .await?
                    .with_audit_request(manager.audit_context_for_transfer(transfer_id).as_ref()),
            );
            let session = session.as_mut().expect("connected FTP transfer");
            match (direction, directory) {
                (TransferDirection::Upload, false) => {
                    session
                        .upload(Path::new(local), remote, &token, progress)
                        .await
                }
                (TransferDirection::Download, false) => {
                    session
                        .download(
                            remote,
                            Path::new(local),
                            disposition != LocalDownloadDisposition::CreateNew,
                            &token,
                            progress,
                        )
                        .await
                }
                (TransferDirection::Upload, true) => {
                    session
                        .upload_directory(Path::new(local), remote, &token, progress)
                        .await
                }
                (TransferDirection::Download, true) => {
                    session
                        .download_directory(remote, Path::new(local), &token, progress)
                        .await
                }
            }
        };
        tokio::pin!(operation);
        let interrupted = async {
            loop {
                if *cancellation.borrow_and_update() {
                    return;
                }
                if cancellation.changed().await.is_err() {
                    return;
                }
            }
        };
        tokio::select! {
            result=&mut operation=>result,
            _=interrupted=>{token.cancel();operation.await},
        }
    };
    if result.is_err() {
        // A failed or cancelled transfer must still account for the final partial chunk.
        let last = last_delivery.lock().1;
        if let Some(progress) = last {
            manager.update_background_transfer_progress(
                transfer_id,
                progress.completed,
                progress.total.unwrap_or(0),
                0,
            );
        }
        if let Some(session) = &mut session {
            runtime.cleanup_upload(session).await;
        }
    }
    // Preserve cancellation and file-operation errors; only a new control connection
    // uses the same diagnostic as the connection dialog.
    let (state, error) = match &result {
        Ok(bytes) => {
            manager.update_background_transfer_progress(transfer_id, *bytes, *bytes, 0);
            emit(BrowserTransferEvent::Progress {
                transferred: *bytes,
                total: *bytes,
                speed: 0,
            });
            (BackgroundTransferState::Completed, None)
        }
        Err(oxideterm_ftp::Error::Cancelled) => (BackgroundTransferState::Cancelled, None),
        Err(error @ (oxideterm_ftp::Error::Connection { .. } | oxideterm_ftp::Error::Tls)) => (
            BackgroundTransferState::Error,
            Some((runtime.connection_error)(error)),
        ),
        Err(error) => (BackgroundTransferState::Error, Some(error.to_string())),
    };
    manager.finish_background_transfer(transfer_id, state, error.clone(), None);
    result
        .map(|_| ())
        .map_err(|cause| error.unwrap_or_else(|| cause.to_string()))
}
