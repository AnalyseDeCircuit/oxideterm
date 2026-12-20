// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

#[derive(Debug, Clone)]
pub struct BoundedDirEntry {
    pub name: String,
    pub is_dir: bool,
    pub is_symlink: bool,
}

#[derive(Debug, Default)]
pub struct BoundedDirListing {
    pub entries: Vec<BoundedDirEntry>,
    /// True when the limit was reached before observing EOF.
    pub truncated: bool,
}

pub struct PureSftpTransfer<'a> {
    pub direction: TransferDirection,
    pub directory: bool,
    pub local_path: &'a str,
    pub remote_path: &'a str,
    pub transfer_id: &'a str,
    pub manager: Arc<SftpTransferManager>,
    pub cancellation: tokio_util::sync::CancellationToken,
}

impl SftpSession {
    pub async fn list_dir_names_bounded(
        &self,
        path: &str,
        max_entries: usize,
    ) -> Result<BoundedDirListing, SftpError> {
        let mut listing = BoundedDirListing::default();
        if max_entries == 0 {
            listing.truncated = true;
            return Ok(listing);
        }
        // The high-level read_dir drains to EOF. A scoped subsystem lets us
        // stop at a packet boundary and releases the handle even on cancellation.
        if self.single_channel_transport {
            return Err(SftpError::ChannelOpenRejected(
                "Bounded listing requires a second SFTP channel".into(),
            ));
        }
        let dir = self.resolve_path(path).await?;
        let channel = tokio::time::timeout(self.request_timeout, (self.channel_factory)())
            .await
            .map_err(|_| sftp_timeout_error("channel open", &dir))??;
        tokio::time::timeout(self.request_timeout, channel.request_subsystem(true, "sftp"))
            .await
            .map_err(|_| sftp_timeout_error("subsystem request", &dir))?
            .map_err(|e| SftpError::SubsystemNotAvailable(e.to_string()))?;
        let config = russh_sftp::client::Config {
            request_timeout_secs: self.request_timeout.as_secs().max(1),
            ..Default::default()
        };
        let raw = russh_sftp::client::RawSftpSession::new_with_config(
            channel.into_stream(),
            config,
        );
        self.list_dir_names_bounded_raw(&raw, &dir, max_entries)
            .await
    }

    async fn list_dir_names_bounded_raw(
        &self,
        raw: &russh_sftp::client::RawSftpSession,
        dir: &str,
        max_entries: usize,
    ) -> Result<BoundedDirListing, SftpError> {
        use russh_sftp::protocol::StatusCode;
        let mut listing = BoundedDirListing::default();
        let timeout = self.request_timeout;
        let map = |error| self.map_sftp_error(error, dir);
        let init_result = tokio::time::timeout(timeout, raw.init()).await;
        match init_result {
            Ok(Ok(_)) => {}
            Ok(Err(SftpErrorInner::Timeout)) | Err(_) => {
                let _ = raw.close_session();
                return Err(sftp_timeout_error("raw init", dir));
            }
            Ok(Err(error)) => return Err(map(error)),
        }
        let handle = match tokio::time::timeout(timeout, raw.opendir(dir)).await {
            Ok(Ok(opened)) => opened.handle,
            Ok(Err(SftpErrorInner::Timeout)) | Err(_) => {
                let _ = raw.close_session();
                return Err(sftp_timeout_error("opendir", dir));
            }
            Ok(Err(error)) => return Err(map(error)),
        };
        'read: loop {
            match tokio::time::timeout(timeout, raw.readdir(handle.as_str())).await {
                Ok(Ok(batch)) => {
                    if batch.files.is_empty() {
                        break;
                    }
                    for file in batch.files {
                        if matches!(file.filename.as_str(), "." | "..") {
                            continue;
                        }
                        validate_remote_entry_name(&file.filename)?;
                        listing.entries.push(BoundedDirEntry {
                            name: file.filename,
                            is_dir: file.attrs.is_dir(),
                            is_symlink: file.attrs.is_symlink(),
                        });
                        if listing.entries.len() == max_entries {
                            listing.truncated = true;
                            break 'read;
                        }
                    }
                }
                Ok(Err(SftpErrorInner::Status(s))) if s.status_code == StatusCode::Eof => break,
                Ok(Err(SftpErrorInner::Timeout)) | Err(_) => {
                    let _ = raw.close_session();
                    return Err(sftp_timeout_error("readdir", dir));
                }
                Ok(Err(e)) => return Err(map(e)),
            }
        }
        match tokio::time::timeout(timeout, raw.close(handle)).await {
            Ok(Ok(_)) => Ok(listing),
            Ok(Err(SftpErrorInner::Timeout)) | Err(_) => {
                let _ = raw.close_session();
                Err(sftp_timeout_error("close", dir))
            }
            Ok(Err(error)) => Err(map(error)),
        }
    }

    pub async fn leaf_path(&self, path: &str) -> Result<String, SftpError> {
        let path = path.trim_end_matches('/');
        validate_remote_entry_name(path.rsplit('/').next().unwrap_or_default())
            .map_err(|_| SftpError::InvalidPath(path.into()))?;
        self.resolve_new_file_path(path).await
    }

    pub async fn symlink_stat(&self, path: &str) -> Result<FileInfo, SftpError> {
        let stripped = path.trim_end_matches('/');
        let full = if matches!(stripped.rsplit('/').next(), Some("" | "." | "..")) {
            self.resolve_path(path).await?
        } else {
            self.leaf_path(path).await?
        };
        let attrs = self
            .run_metadata_rpc("lstat", &full, self.sftp.symlink_metadata(&full))
            .await?;
        self.file_info(full, attrs).await
    }

    pub async fn remove_file_no_follow(&self, path: &str) -> Result<(), SftpError> {
        self.remove_leaf(path, false).await
    }

    pub async fn remove_dir_no_follow(&self, path: &str) -> Result<(), SftpError> {
        self.remove_leaf(path, true).await
    }

    async fn remove_leaf(&self, path: &str, directory: bool) -> Result<(), SftpError> {
        let audit = self.audit_operation("file_delete", path);
        let result = async {
            let full = self.leaf_path(path).await?;
            let map = |e| self.map_sftp_error(e, &full);
            let attrs = self
                .run_metadata_rpc("lstat", &full, self.sftp.symlink_metadata(&full))
                .await?;
            if directory != (attrs.is_dir() && !attrs.is_symlink()) {
                return Err(SftpError::InvalidPath(format!(
                    "{path}: expected {}",
                    if directory {
                        "directory"
                    } else {
                        "file or symlink"
                    }
                )));
            }
            if directory {
                self.sftp.remove_dir(&full).await
            } else {
                self.sftp.remove_file(&full).await
            }
            .map_err(map)
        }
        .await;
        audit.result(&result);
        result
    }

    pub async fn rename_no_follow(&self, from: &str, to: &str) -> Result<(), SftpError> {
        let audit = self.audit_operation("file_rename", &format!("{from} → {to}"));
        let result = async {
            let source = self.leaf_path(from).await?;
            let dest = self.leaf_path(to).await?;
            self.sftp
                .rename(source, dest)
                .await
                .map_err(|e| self.map_sftp_error(e, from))
        }
        .await;
        audit.result(&result);
        result
    }

    pub async fn chmod(&self, path: &str, mode: u32) -> Result<(), SftpError> {
        let audit = self.audit_operation("file_chmod", path);
        let result = async {
            if mode > 0o7777 {
                return Err(SftpError::InvalidPath("Invalid permissions".into()));
            }
            let full = self.resolve_path(path).await?;
            let mut attrs = FileAttributes::empty();
            attrs.permissions = Some(mode);
            self.run_metadata_rpc("setstat", path, self.sftp.set_metadata(full, attrs))
                .await
        }
        .await;
        audit.result(&result);
        result
    }

    /// Stay below the SSH transfer strategy selector, including for directories.
    pub async fn transfer_sftp_only(
        &self,
        request: PureSftpTransfer<'_>,
        mut progress: impl FnMut(TransferProgress) + Send,
    ) -> Result<u64, SftpError> {
        let PureSftpTransfer {
            direction,
            directory,
            local_path,
            remote_path,
            transfer_id,
            manager,
            cancellation,
        } = request;
        let control = manager.register(transfer_id);
        let _guard = SftpTransferGuard::new(Some(&manager), transfer_id);
        let mut cancelled = control.subscribe_cancellation();
        if control.is_cancelled() {
            return Err(SftpError::TransferCancelled);
        }
        let (tx, mut rx) = tokio::sync::mpsc::channel(32);
        let work = async {
            let _permit = manager.acquire_permit().await;
            let args = Some(manager.clone());
            let tx = Some(tx);
            match (direction, directory) {
                (TransferDirection::Download, true) => {
                    self.download_dir(remote_path, local_path, transfer_id, tx, args)
                        .await
                }
                (TransferDirection::Download, false) => {
                    self.download_file(remote_path, local_path, transfer_id, tx, args)
                        .await
                }
                (TransferDirection::Upload, true) => {
                    self.upload_dir(local_path, remote_path, transfer_id, tx, args)
                        .await
                }
                (TransferDirection::Upload, false) => {
                    self.upload_file(local_path, remote_path, transfer_id, tx, args)
                        .await
                }
            }
        };
        tokio::pin!(work);
        loop {
            tokio::select! {
                biased;
                _ = cancellation.cancelled() => {
                    manager.cancel(transfer_id);
                    return Err(SftpError::TransferCancelled);
                }
                _ = cancelled.changed() => return Err(SftpError::TransferCancelled),
                result = &mut work => {
                    while let Ok(update) = rx.try_recv() {progress(update);}
                    return result;
                }
                Some(update) = rx.recv() => progress(update),
            }
        }
    }
}
