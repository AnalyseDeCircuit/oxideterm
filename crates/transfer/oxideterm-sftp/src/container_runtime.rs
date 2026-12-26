// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::path::Path;
use std::sync::Arc;

use oxideterm_docker::{
    ContainerConnectionConfig, ContainerError, ContainerFileKind, delete_container_path,
    files::download_with_progress, files::upload_with_progress, list_container_dir,
    mkdir_container_dir, read_container_file, rename_container_path, write_container_file,
};
use tokio_util::sync::CancellationToken;

use crate::{
    BackgroundTransferDirection, BackgroundTransferKind, BackgroundTransferSnapshot,
    BackgroundTransferState, BrowserTransferEvent, LocalDownloadDisposition, PreviewContent,
    RemoteSftpListing, SftpFileEntry, SftpFileType, SftpPreviewSaveResult, SftpTransferManager,
    TransferDirection, TransferProtocol, TransferStrategy,
};

const CONTAINER_PREVIEW_LIMIT_BYTES: usize = 10 * 1024 * 1024;

pub struct ContainerRuntime {
    pub config: ContainerConnectionConfig,
    pub cancel: CancellationToken,
}

impl ContainerRuntime {
    pub fn new(config: ContainerConnectionConfig) -> Self {
        Self {
            config,
            cancel: CancellationToken::new(),
        }
    }

    pub fn transfer_protocol(&self) -> TransferProtocol {
        TransferProtocol::Container
    }

    pub fn endpoint_audit_context(
        &self,
        mut context: oxideterm_audit::AuditContext,
    ) -> oxideterm_audit::AuditContext {
        context.protocol = Some("container".into());
        context.target = Some(oxideterm_audit::redact(&self.config.label));
        context
    }

    pub async fn listing(&self, path: &str) -> Result<RemoteSftpListing, String> {
        let listing = list_container_dir(&self.config, path)
            .await
            .map_err(|error| error.to_string())?;
        let files = listing
            .entries
            .into_iter()
            .map(|entry| {
                let is_dir = entry.kind == ContainerFileKind::Directory;
                let is_symlink = entry.kind == ContainerFileKind::Symlink;
                SftpFileEntry {
                    path: entry.path,
                    name: entry.name,
                    file_type: if is_dir {
                        SftpFileType::Directory
                    } else {
                        SftpFileType::File
                    },
                    size: entry.size,
                    size_known: !is_dir,
                    modified: None,
                    permissions: entry.permissions,
                    owner: None,
                    group: None,
                    is_symlink,
                    symlink_target: None,
                }
            })
            .collect();
        Ok(RemoteSftpListing {
            cwd: listing.cwd,
            files: std::sync::Arc::new(files),
        })
    }

    pub async fn preview(&self, path: &str, offset: u64) -> Result<PreviewContent, String> {
        let mut bytes =
            match read_container_file(&self.config, path, CONTAINER_PREVIEW_LIMIT_BYTES).await {
                Ok(bytes) => zeroize::Zeroizing::new(bytes),
                Err(ContainerError::FileTooLarge) => {
                    return Ok(PreviewContent::TooLarge {
                        size: CONTAINER_PREVIEW_LIMIT_BYTES as u64 + 1,
                        max_size: CONTAINER_PREVIEW_LIMIT_BYTES as u64,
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
        write_container_file(&self.config, path, bytes)
            .await
            .map_err(|error| error.to_string())?;
        Ok(SftpPreviewSaveResult {
            version: None,
            mtime: None,
            size: Some(bytes.len() as u64),
            encoding_used: encoding.to_owned(),
            atomic_write: false,
        })
    }

    pub async fn mkdir(&self, path: &str) -> Result<(), String> {
        mkdir_container_dir(&self.config, path)
            .await
            .map_err(|error| error.to_string())
    }

    pub async fn rename(&self, from: &str, to: &str) -> Result<(), String> {
        rename_container_path(&self.config, from, to)
            .await
            .map_err(|error| error.to_string())
    }

    pub async fn delete_recursive(&self, path: &str) -> Result<u64, String> {
        delete_container_path(&self.config, path)
            .await
            .map_err(|error| error.to_string())
    }
}

impl Drop for ContainerRuntime {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

pub struct ContainerTransferRequest<'a> {
    pub transfer_id: &'a str,
    pub direction: TransferDirection,
    pub directory: bool,
    pub local: &'a str,
    pub remote: &'a str,
    pub disposition: LocalDownloadDisposition,
    pub owner: &'a str,
    pub audit_context: Option<&'a oxideterm_audit::AuditContext>,
}

pub async fn run_container_transfer(
    runtime: &ContainerRuntime,
    manager: &Arc<SftpTransferManager>,
    request: ContainerTransferRequest<'_>,
    emit: impl Fn(BrowserTransferEvent) + Send + Sync,
) -> Result<(), String> {
    let ContainerTransferRequest {
        transfer_id,
        direction,
        directory,
        local,
        remote,
        disposition,
        owner,
        audit_context: request_audit,
    } = request;

    let protocol = runtime.transfer_protocol();
    emit(BrowserTransferEvent::ProtocolResolved(protocol));
    let control = manager
        .get_control(transfer_id)
        .ok_or_else(|| "Container transfer is no longer registered".to_owned())?;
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
            TransferStrategy::DirectoryTar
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

    let progress = Arc::new(std::sync::atomic::AtomicU64::new(0));
    let operation = async {
        if direction == TransferDirection::Download
            && !directory
            && disposition == LocalDownloadDisposition::CreateNew
            && tokio::fs::try_exists(local)
                .await
                .map_err(|error| error.to_string())?
        {
            return Err("Destination file already exists".to_string());
        }
        if disposition == LocalDownloadDisposition::ResumeVerified {
            return Err("Container transfers do not support partial resume".to_string());
        }
        match direction {
            TransferDirection::Download => download_with_progress(
                &runtime.config,
                remote,
                Path::new(local),
                directory,
                disposition == LocalDownloadDisposition::CreateNew,
                progress.clone(),
            )
            .await
            .map_err(|error| error.to_string()),
            TransferDirection::Upload => upload_with_progress(
                &runtime.config,
                Path::new(local),
                remote,
                directory,
                progress.clone(),
            )
            .await
            .map_err(|error| error.to_string()),
        }
    };

    let interrupted = async {
        loop {
            if *cancellation.borrow_and_update() || runtime.cancel.is_cancelled() {
                return;
            }
            tokio::select! {
                changed = cancellation.changed() => {
                    if changed.is_err() {
                        return;
                    }
                }
                _ = runtime.cancel.cancelled() => return,
            }
        }
    };

    let mut timer = tokio::time::interval(std::time::Duration::from_millis(150));
    timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut last = (0u64, std::time::Instant::now());
    tokio::pin!(operation, interrupted);
    let result: Result<Option<u64>, String> = loop {
        tokio::select! {
            biased;
            _=&mut interrupted=>break Ok(None),
            res=&mut operation=>break res.map(Some),
            _=timer.tick()=>{
                let transferred=progress.load(std::sync::atomic::Ordering::Relaxed);
                if transferred>last.0{
                    let speed=((transferred-last.0) as f64/last.1.elapsed().as_secs_f64().max(0.001)) as u64;
                    last=(transferred,std::time::Instant::now());
                    manager.update_background_transfer_progress(transfer_id,transferred,0,speed);
                    emit(BrowserTransferEvent::Progress{transferred,total:0,speed});
                }
            }
        }
    };
    match result {
        Ok(Some(bytes)) => {
            manager.update_background_transfer_progress(transfer_id, bytes, bytes, 0);
            emit(BrowserTransferEvent::Progress {
                transferred: bytes,
                total: bytes,
                speed: 0,
            });
            manager.finish_background_transfer(
                transfer_id,
                BackgroundTransferState::Completed,
                None,
                None,
            );
            Ok(())
        }
        Ok(None) => {
            manager.finish_background_transfer(
                transfer_id,
                BackgroundTransferState::Cancelled,
                None,
                None,
            );
            Err("Transfer cancelled".to_string())
        }
        Err(error) => {
            manager.finish_background_transfer(
                transfer_id,
                BackgroundTransferState::Error,
                Some(error.clone()),
                None,
            );
            Err(error)
        }
    }
}
