struct DirectorySftpPool {
    sessions: Vec<Arc<RusshSftpSession>>,
}

impl DirectorySftpPool {
    fn new(primary: Arc<RusshSftpSession>) -> Self {
        Self {
            sessions: vec![primary],
        }
    }

    fn push_auxiliary(&mut self, session: RusshSftpSession) {
        self.sessions.push(Arc::new(session));
    }

    fn session_for_worker(&self, worker_index: usize) -> Arc<RusshSftpSession> {
        self.sessions[worker_index % self.sessions.len()].clone()
    }

    async fn close_auxiliary_sessions(&self) {
        // The first entry is the long-lived browser session; only close the
        // temporary channels opened for this directory transfer.
        for session in self.sessions.iter().skip(1) {
            let _ = session.close().await;
        }
    }
}

fn validate_download_resume_progress(
    progress: &StoredTransferProgress,
    transfer_id: &str,
    remote_path: &str,
    local_path: &str,
    total_bytes: u64,
) -> Result<(), SftpError> {
    let matches_transfer = progress.transfer_id == transfer_id
        && progress.transfer_type == TransferType::Download
        && progress.protocol == TransferProtocol::Sftp
        && progress.strategy == TransferStrategy::File
        && progress.source_path == std::path::Path::new(remote_path)
        && progress.destination_path == std::path::Path::new(local_path)
        && progress.total_bytes == total_bytes
        && progress.is_incomplete();
    if matches_transfer {
        Ok(())
    } else {
        Err(SftpError::TransferError(
            "Persisted download progress does not match the requested resume".to_string(),
        ))
    }
}

async fn open_local_download_file(
    local_path: &str,
    disposition: LocalDownloadDisposition,
) -> Result<tokio::fs::File, SftpError> {
    match disposition {
        LocalDownloadDisposition::CreateNew => tokio::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(local_path)
            .await
            .map_err(SftpError::IoError),
        LocalDownloadDisposition::ReplaceExisting => {
            if let Ok(metadata) = tokio::fs::symlink_metadata(local_path).await
                && metadata.file_type().is_symlink()
            {
                return Err(SftpError::InvalidPath(
                    "Refusing to follow a symbolic link while replacing a download target"
                        .to_string(),
                ));
            }
            tokio::fs::File::create(local_path)
                .await
                .map_err(SftpError::IoError)
        }
        LocalDownloadDisposition::ResumeVerified => tokio::fs::OpenOptions::new()
            .write(true)
            .open(local_path)
            .await
            .map_err(SftpError::IoError),
    }
}

fn finish_sftp_file_transfer_audit(
    audit: oxideterm_audit::AuditOperation,
    result: &Result<u64, SftpError>,
) {
    let outcome = match result {
        Ok(_) => oxideterm_audit::AuditOutcome::Succeeded,
        Err(SftpError::TransferCancelled) => oxideterm_audit::AuditOutcome::Cancelled,
        Err(SftpError::TransferShutdown | SftpError::TransferInterrupted(_)) => {
            oxideterm_audit::AuditOutcome::Interrupted
        }
        Err(_) => oxideterm_audit::AuditOutcome::Failed,
    };
    audit.finish(
        outcome,
        oxideterm_audit::AuditEvidence::Protocol,
        None,
        result.as_ref().ok().copied(),
    );
}

impl SftpSession {
    pub async fn download_file(
        &self,
        remote_path: &str,
        local_path: &str,
        transfer_id: &str,
        progress_tx: Option<tokio::sync::mpsc::Sender<TransferProgress>>,
        transfer_manager: Option<Arc<SftpTransferManager>>,
    ) -> Result<u64, SftpError> {
        let audit = self.audit_operation(
            "file_transfer",
            &format!("download: {remote_path} → {local_path}"),
        );
        let _control = transfer_manager
            .as_ref()
            .map(|manager| manager.register(transfer_id));
        let _guard = SftpTransferGuard::new(transfer_manager.as_ref(), transfer_id);
        let span = tracing::info_span!(
            "sftp_transfer",
            session_id = %self.session_id,
            direction = "download",
            transfer_id
        );
        let result = {
            use tracing::Instrument as _;
            Box::pin(
                async {
                    tracing::debug!(remote_path, "starting SFTP file download");
                    let info = self.stat(remote_path).await?;
                    self.download_file_inner(
                        info,
                        local_path,
                        transfer_id,
                        &progress_tx,
                        &transfer_manager,
                    )
                    .await
                }
                .instrument(span.clone()),
            )
            .await
        };
        {
            let _entered = span.enter();
            match &result {
                Ok(bytes) => tracing::info!(bytes, "completed SFTP file download"),
                Err(error) => tracing::warn!(error = %error, "SFTP file download failed"),
            }
        }
        finish_sftp_file_transfer_audit(audit, &result);
        result
    }

    /// The caller owns cancellation and audits the final installation of the staged file.
    pub async fn download_into_staging(
        &self,
        remote_path: &str,
        local_path: &str,
        transfer_id: &str,
        progress_tx: Option<tokio::sync::mpsc::Sender<TransferProgress>>,
        transfer_manager: Option<Arc<SftpTransferManager>>,
    ) -> Result<u64, SftpError> {
        let info = self.stat(remote_path).await?;
        if info.file_type != FileType::File {
            return Err(SftpError::InvalidPath(info.path));
        }
        self.download_file_inner(
            info,
            local_path,
            transfer_id,
            &progress_tx,
            &transfer_manager,
        )
        .await
    }

    /// Keep the destination intact until the pipeline and its cancellation check finish.
    pub async fn upload_staged_file(
        &self,
        local: &str,
        remote: &str,
        id: &str,
        overwrite: bool,
        progress: tokio::sync::mpsc::Sender<TransferProgress>,
        manager: Arc<SftpTransferManager>,
    ) -> Result<u64, SftpError> {
        let metadata = tokio::fs::metadata(local).await?;
        if !metadata.is_file() {
            return Err(SftpError::InvalidPath(local.to_owned()));
        }
        let local_file = tokio::fs::File::open(local).await?;
        let target = self.resolve_new_file_path(remote).await?;
        let (parent, _) = target
            .rsplit_once('/')
            .ok_or_else(|| SftpError::InvalidPath(target.clone()))?;
        let suffix = uuid::Uuid::new_v4().simple().to_string();
        let stage = format!("{parent}/.oxideterm-{suffix}.tmp");
        let file = self
            .sftp
            .open_with_flags_and_attributes(
                &*stage,
                OpenFlags::CREATE | OpenFlags::EXCLUDE | OpenFlags::WRITE,
                FileAttributes {
                    permissions: Some(0o600),
                    ..FileAttributes::empty()
                },
            )
            .await
            .map_err(|error| self.map_sftp_error(error, &stage))?;
        let result = async {
            let manager = Some(manager);
            let count = self
                .upload_open_files(
                    local_file,
                    file,
                    &UploadFileJob {
                        local_path: local.to_owned(),
                        remote_path: target.clone(),
                        total_bytes: metadata.len(),
                    },
                    id,
                    &Some(progress),
                    &manager,
                    None,
                )
                .await?;
            let staged = self
                .sftp
                .symlink_metadata(&stage)
                .await
                .map_err(|error| self.map_sftp_error(error, &stage))?;
            if !staged.is_regular() || staged.size != Some(count) || count != metadata.len() {
                return Err(SftpError::WriteError("Incomplete upload".into()));
            }
            let existing = match self.sftp.symlink_metadata(&target).await {
                Ok(attrs) if overwrite && attrs.is_regular() => Some(attrs),
                Ok(_) => return Err(SftpError::Conflict(target.clone())),
                Err(SftpErrorInner::Status(status))
                    if !overwrite
                        && status.status_code == russh_sftp::protocol::StatusCode::NoSuchFile =>
                {
                    None
                }
                Err(error) => return Err(self.map_sftp_error(error, &target)),
            };
            if let Some(attrs) = existing {
                let change_owner = attrs.uid.zip(attrs.gid).is_some()
                    && (attrs.uid, attrs.gid) != (staged.uid, staged.gid);
                if change_owner {
                    self.sftp
                        .set_metadata(
                            &*stage,
                            FileAttributes {
                                uid: attrs.uid,
                                gid: attrs.gid,
                                ..FileAttributes::empty()
                            },
                        )
                        .await
                        .map_err(|error| self.map_sftp_error(error, &stage))?;
                }
                // A successful chown can clear setuid/setgid on the staged file.
                if attrs.permissions.is_some()
                    && (change_owner || attrs.permissions != staged.permissions)
                {
                    self.sftp
                        .set_metadata(
                            &*stage,
                            FileAttributes {
                                permissions: attrs.permissions,
                                ..FileAttributes::empty()
                            },
                        )
                        .await
                        .map_err(|error| self.map_sftp_error(error, &stage))?;
                }
                check_transfer_control(&manager, id).await?;
                if self
                    .sftp
                    .posix_rename(&stage, &target)
                    .await
                    .map_err(|error| self.map_sftp_error(error, &target))?
                {
                    return Ok(count);
                }
                let backup = format!("{parent}/.oxideterm-{suffix}.bak");
                self.replace_file_with_backup(&stage, &target, &backup)
                    .await?;
            } else {
                check_transfer_control(&manager, id).await?;
                self.sftp
                    .rename(&stage, &target)
                    .await
                    .map_err(|error| self.map_sftp_error(error, &target))?;
            }
            Ok(count)
        }
        .await;
        if result.is_err()
            && let Err(error) = self.sftp.remove_file(&stage).await
        {
            warn!("Failed to remove staged SFTP file: {error}");
        }
        result
    }

    async fn replace_file_with_backup(
        &self,
        stage: &str,
        target: &str,
        backup: &str,
    ) -> Result<(), SftpError> {
        self.sftp
            .rename(target, backup)
            .await
            .map_err(|error| self.map_sftp_error(error, target))?;
        // Check the entry actually moved: another client can replace the destination
        // with a directory between the initial check and the v3 rename.
        let install = async {
            let original = self
                .sftp
                .symlink_metadata(backup)
                .await
                .map_err(|error| self.map_sftp_error(error, backup))?;
            if !original.is_regular() {
                return Err(SftpError::Conflict(target.to_owned()));
            }
            self.sftp
                .rename(stage, target)
                .await
                .map_err(|error| self.map_sftp_error(error, target))
        }
        .await;
        if let Err(error) = install {
            if let Err(rollback) = self.sftp.rename(backup, target).await {
                return Err(SftpError::WriteError(format!(
                    "{error}; restore failed: {rollback}. Original remains at {backup}"
                )));
            }
            return Err(error);
        }
        if let Err(error) = self.sftp.remove_file(backup).await {
            warn!("Failed to remove SFTP backup after installing the upload: {error}");
        }
        Ok(())
    }

    pub async fn upload_file(
        &self,
        local_path: &str,
        remote_path: &str,
        transfer_id: &str,
        progress_tx: Option<tokio::sync::mpsc::Sender<TransferProgress>>,
        transfer_manager: Option<Arc<SftpTransferManager>>,
    ) -> Result<u64, SftpError> {
        let audit = self.audit_operation(
            "file_transfer",
            &format!("upload: {local_path} → {remote_path}"),
        );
        let span = tracing::info_span!(
            "sftp_transfer",
            session_id = %self.session_id,
            direction = "upload",
            transfer_id
        );
        let result = {
            use tracing::Instrument as _;
            Box::pin(
                async {
                    tracing::debug!(remote_path, "starting SFTP file upload");
                    let _control = transfer_manager
                        .as_ref()
                        .map(|manager| manager.register(transfer_id));
                    let _guard = SftpTransferGuard::new(transfer_manager.as_ref(), transfer_id);
                    let metadata = tokio::fs::metadata(local_path)
                        .await
                        .map_err(SftpError::IoError)?;
                    let canonical_remote = self.resolve_new_file_path(remote_path).await?;
                    self.upload_file_inner(
                        &UploadFileJob {
                            local_path: local_path.to_string(),
                            remote_path: canonical_remote,
                            total_bytes: metadata.len(),
                        },
                        transfer_id,
                        &progress_tx,
                        &transfer_manager,
                    )
                    .await?;
                    Ok(metadata.len())
                }
                .instrument(span.clone()),
            )
            .await
        };
        {
            let _entered = span.enter();
            match &result {
                Ok(bytes) => tracing::info!(bytes, "completed SFTP file upload"),
                Err(error) => tracing::warn!(error = %error, "SFTP file upload failed"),
            }
        }
        finish_sftp_file_transfer_audit(audit, &result);
        result
    }

    pub async fn download_with_resume(
        &self,
        remote_path: &str,
        local_path: &str,
        disposition: LocalDownloadDisposition,
        progress_store: Arc<dyn ProgressStore>,
        progress_tx: Option<tokio::sync::mpsc::Sender<TransferProgress>>,
        transfer_manager: Option<Arc<SftpTransferManager>>,
        transfer_id: Option<String>,
    ) -> Result<u64, SftpError> {
        let audit = self.audit_operation(
            "file_transfer",
            &format!("download: {remote_path} → {local_path}"),
        );
        let result = async {
            let transfer_id = transfer_id.unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
            let _control = transfer_manager
                .as_ref()
                .map(|manager| manager.register(&transfer_id));
            let _guard = SftpTransferGuard::new(transfer_manager.as_ref(), transfer_id.clone());
            let canonical_remote = self.resolve_path(remote_path).await?;
            let remote_info = self.stat(&canonical_remote).await?;
            let total_bytes = remote_info.size;
            let stored = progress_store.load(&transfer_id).await?;
            let offset = if disposition == LocalDownloadDisposition::ResumeVerified {
                let progress = stored.as_ref().ok_or_else(|| {
                    SftpError::TransferError(
                        "Download resume requires a matching persisted transfer".to_string(),
                    )
                })?;
                validate_download_resume_progress(
                    progress,
                    &transfer_id,
                    &canonical_remote,
                    local_path,
                    total_bytes,
                )?;
                let metadata = tokio::fs::symlink_metadata(local_path)
                    .await
                    .map_err(SftpError::IoError)?;
                if !metadata.file_type().is_file() || metadata.file_type().is_symlink() {
                    return Err(SftpError::InvalidPath(
                        "Download resume target is not a regular file".to_string(),
                    ));
                }
                if metadata.len() > total_bytes {
                    return Err(SftpError::TransferError(
                        "Download resume target exceeds the remote file size".to_string(),
                    ));
                }
                metadata.len()
            } else {
                if stored.is_some() {
                    return Err(SftpError::TransferError(
                        "Fresh download unexpectedly reused an existing transfer identifier"
                            .to_string(),
                    ));
                }
                0
            };

            let mut stored_progress = stored.unwrap_or_else(|| {
                StoredTransferProgress::new(
                    transfer_id.clone(),
                    TransferType::Download,
                    PathBuf::from(&canonical_remote),
                    PathBuf::from(local_path),
                    total_bytes,
                    self.session_id.clone(),
                )
            });
            stored_progress.session_id.clone_from(&self.session_id);
            stored_progress.mark_active();
            stored_progress.transferred_bytes = offset;

            let result = self
                .download_file_resume_inner(
                    &DownloadFileJob {
                        remote_path: canonical_remote.clone(),
                        local_path: local_path.to_string(),
                        total_bytes,
                    },
                    &transfer_id,
                    offset,
                    disposition,
                    &progress_tx,
                    &transfer_manager,
                    progress_store.clone(),
                    stored_progress,
                )
                .await;

            match result {
                Ok(transferred) => {
                    progress_store.delete(&transfer_id).await?;
                    Ok(transferred)
                }
                Err(SftpError::TransferCancelled) => {
                    progress_store.delete(&transfer_id).await?;
                    Err(SftpError::TransferCancelled)
                }
                Err(error) => {
                    tracing::warn!(
                        session_id = %self.session_id,
                        transfer_id = %transfer_id,
                        error = %error,
                        "SFTP resumable download failed"
                    );
                    if let Ok(Some(mut progress)) = progress_store.load(&transfer_id).await {
                        progress.mark_failed(error.to_string());
                        let _ = progress_store.save(&progress).await;
                    }
                    Err(error)
                }
            }
        }
        .await;
        finish_sftp_file_transfer_audit(audit, &result);
        result
    }

    pub async fn upload_with_resume(
        &self,
        local_path: &str,
        remote_path: &str,
        progress_store: Arc<dyn ProgressStore>,
        progress_tx: Option<tokio::sync::mpsc::Sender<TransferProgress>>,
        transfer_manager: Option<Arc<SftpTransferManager>>,
        transfer_id: Option<String>,
    ) -> Result<u64, SftpError> {
        let audit = self.audit_operation(
            "file_transfer",
            &format!("upload: {local_path} → {remote_path}"),
        );
        let result = async {
            let transfer_id = transfer_id.unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
            let _control = transfer_manager
                .as_ref()
                .map(|manager| manager.register(&transfer_id));
            let _guard = SftpTransferGuard::new(transfer_manager.as_ref(), transfer_id.clone());
            let canonical_remote = self.resolve_new_file_path(remote_path).await?;
            let temp_remote = format!("{canonical_remote}.oxide-part");
            let metadata = tokio::fs::metadata(local_path)
                .await
                .map_err(SftpError::IoError)?;
            let total_bytes = metadata.len();

            let stored = progress_store.load(&transfer_id).await?;
            if let Some(progress) = &stored
                && !(progress.transfer_id == transfer_id
                    && progress.transfer_type == TransferType::Upload
                    && progress.protocol == TransferProtocol::Sftp
                    && progress.strategy == TransferStrategy::File
                    && progress.source_path == std::path::Path::new(local_path)
                    && progress.destination_path == std::path::Path::new(&canonical_remote)
                    && progress.total_bytes == total_bytes
                    && progress.is_incomplete())
            {
                return Err(SftpError::TransferError(
                    "Persisted upload progress does not match the requested resume".into(),
                ));
            }
            // Never adopt an orphan or follow a link at the staging path.
            let existing = match self
                .run_metadata_rpc(
                    "lstat",
                    &temp_remote,
                    self.sftp.symlink_metadata(&temp_remote),
                )
                .await
            {
                Ok(attrs)
                    if stored.is_some()
                        && attrs.is_regular()
                        && attrs.size.is_some_and(|n| n <= total_bytes) =>
                {
                    attrs.size
                }
                Ok(_) => return Err(SftpError::Conflict(temp_remote)),
                Err(SftpError::FileNotFound(_)) => None,
                Err(error) => return Err(error),
            };
            let offset = existing.unwrap_or_default();

            let mut stored_progress = StoredTransferProgress::new(
                transfer_id.clone(),
                TransferType::Upload,
                PathBuf::from(local_path),
                PathBuf::from(&canonical_remote),
                total_bytes,
                self.session_id.clone(),
            );
            stored_progress.transferred_bytes = offset;

            let mut stage_opened = false;
            let result = self
                .upload_file_resume_inner(
                    &UploadFileJob {
                        local_path: local_path.to_string(),
                        remote_path: temp_remote.clone(),
                        total_bytes,
                    },
                    &transfer_id,
                    offset,
                    existing.is_some(),
                    &mut stage_opened,
                    &progress_tx,
                    &transfer_manager,
                    progress_store.clone(),
                    stored_progress,
                )
                .await;

            match result {
                Ok(transferred) => {
                    progress_store.delete(&transfer_id).await?;
                    Ok(transferred)
                }
                Err(error)
                    if existing.is_none()
                        && !stage_opened
                        && should_retry_upload_without_temporary_file(
                            &error,
                            &temp_remote,
                            offset,
                        ) =>
                {
                    progress_store.delete(&transfer_id).await?;

                    // Some virtual SFTP gateways allow the requested destination
                    // but reject resumable sibling files. Limit the compatibility
                    // fallback to transfers that have not written any bytes.
                    self.upload_file_inner(
                        &UploadFileJob {
                            local_path: local_path.to_string(),
                            remote_path: canonical_remote,
                            total_bytes,
                        },
                        &transfer_id,
                        &progress_tx,
                        &transfer_manager,
                    )
                    .await?;
                    Ok(total_bytes)
                }
                Err(SftpError::TransferCancelled) => {
                    let _ = self.delete(&temp_remote).await;
                    progress_store.delete(&transfer_id).await?;
                    Err(SftpError::TransferCancelled)
                }
                Err(error) => {
                    tracing::warn!(
                        session_id = %self.session_id,
                        transfer_id = %transfer_id,
                        error = %error,
                        "SFTP resumable upload failed"
                    );
                    if let Ok(Some(mut progress)) = progress_store.load(&transfer_id).await {
                        progress.mark_failed(error.to_string());
                        let _ = progress_store.save(&progress).await;
                    }
                    Err(error)
                }
            }
        }
        .await;
        finish_sftp_file_transfer_audit(audit, &result);
        result
    }

    pub async fn download_dir(
        &self,
        remote_path: &str,
        local_path: &str,
        transfer_id: &str,
        progress_tx: Option<tokio::sync::mpsc::Sender<TransferProgress>>,
        transfer_manager: Option<Arc<SftpTransferManager>>,
    ) -> Result<u64, SftpError> {
        let _control = transfer_manager
            .as_ref()
            .map(|manager| manager.register(transfer_id));
        let _guard = SftpTransferGuard::new(transfer_manager.as_ref(), transfer_id);
        let canonical_remote = self.resolve_path(remote_path).await?;
        tokio::fs::create_dir_all(local_path)
            .await
            .map_err(SftpError::IoError)?;
        let plan = self.directory_transfer_plan(&transfer_manager);
        let (job_tx, job_rx) = directory_job_channel(plan);
        let pool = Arc::new(self.open_directory_pool(plan.channel_count).await);
        let rate_limiter = Arc::new(DirectoryRateLimiter::new());
        let result = tokio::try_join!(
            self.produce_download_jobs(
                &canonical_remote,
                local_path,
                plan,
                transfer_id,
                &transfer_manager,
                job_tx,
            ),
            self.run_download_jobs(
                job_rx,
                plan,
                pool.clone(),
                rate_limiter,
                transfer_id,
                &progress_tx,
                &transfer_manager,
            )
        )
        .map(|(_, completed)| completed);
        pool.close_auxiliary_sessions().await;
        result
    }

    /// Profiles regular files without opening their contents; symlinks are
    /// excluded so archive and recursive directory transfers select identically.
    pub async fn profile_remote_directory(
        &self,
        remote_path: &str,
        transfer_id: &str,
        transfer_manager: &Option<Arc<SftpTransferManager>>,
    ) -> Result<TarDirectoryProfile, SftpError> {
        const MAX_DEPTH: u32 = 64;
        let canonical_remote = self.resolve_path(remote_path).await?;
        let mut profile = TarDirectoryProfile::default();
        let requested_parallelism = transfer_manager
            .as_ref()
            .map(|manager| manager.directory_parallelism())
            .unwrap_or(crate::DEFAULT_SFTP_DIRECTORY_PARALLELISM);
        let scan_parallelism = plan_directory_transfer(
            requested_parallelism,
            self.sftp.advertised_open_handle_limit(),
        )
        .worker_count;
        let mut pending = VecDeque::from([(canonical_remote, 0)]);
        let mut scans = stream::FuturesUnordered::new();

        loop {
            while scans.len() < scan_parallelism
                && let Some((remote_dir, depth)) = pending.pop_front()
            {
                scans.push(async move {
                    check_transfer_control(transfer_manager, transfer_id).await?;
                    if depth >= MAX_DEPTH {
                        return Err(SftpError::TransferError(format!(
                            "directory profile recursion depth {MAX_DEPTH} reached at {remote_dir}"
                        )));
                    }
                    let entries = self.list_tree_entries_resolved(&remote_dir).await?;
                    Ok::<_, SftpError>((depth, entries))
                });
            }

            let Some(scan) = scans.next().await else {
                break;
            };
            let (depth, entries) = scan?;
            for entry in entries {
                match entry.file_type {
                    FileType::Directory if !entry.is_symlink => {
                        pending.push_back((entry.path, depth + 1));
                    }
                    FileType::File => profile.record_file(Path::new(&entry.name), entry.size),
                    FileType::Directory | FileType::Symlink | FileType::Unknown => {}
                }
            }
        }
        Ok(profile)
    }

    pub async fn upload_dir(
        &self,
        local_path: &str,
        remote_path: &str,
        transfer_id: &str,
        progress_tx: Option<tokio::sync::mpsc::Sender<TransferProgress>>,
        transfer_manager: Option<Arc<SftpTransferManager>>,
    ) -> Result<u64, SftpError> {
        let _control = transfer_manager
            .as_ref()
            .map(|manager| manager.register(transfer_id));
        let _guard = SftpTransferGuard::new(transfer_manager.as_ref(), transfer_id);
        let canonical_remote = if is_absolute_remote_path(remote_path) {
            remote_path.to_string()
        } else {
            join_remote_path(&self.cwd, remote_path)
        };
        let plan = self.directory_transfer_plan(&transfer_manager);
        let (job_tx, job_rx) = directory_job_channel(plan);
        let pool = Arc::new(self.open_directory_pool(plan.channel_count).await);
        let rate_limiter = Arc::new(DirectoryRateLimiter::new());
        let result = tokio::try_join!(
            self.produce_upload_jobs(
                local_path,
                &canonical_remote,
                plan,
                transfer_id,
                &transfer_manager,
                job_tx,
            ),
            self.run_upload_jobs(
                job_rx,
                plan,
                pool.clone(),
                rate_limiter,
                transfer_id,
                &progress_tx,
                &transfer_manager,
            )
        )
        .map(|(_, completed)| completed);
        pool.close_auxiliary_sessions().await;
        result
    }

    fn directory_transfer_plan(
        &self,
        transfer_manager: &Option<Arc<SftpTransferManager>>,
    ) -> DirectoryTransferPlan {
        let requested_parallelism = transfer_manager
            .as_ref()
            .map(|manager| manager.directory_parallelism())
            .unwrap_or(crate::DEFAULT_SFTP_DIRECTORY_PARALLELISM);
        plan_directory_transfer(
            requested_parallelism,
            self.sftp.advertised_open_handle_limit(),
        )
    }

    async fn produce_download_jobs(
        &self,
        remote_path: &str,
        local_path: &str,
        plan: DirectoryTransferPlan,
        transfer_id: &str,
        transfer_manager: &Option<Arc<SftpTransferManager>>,
        job_tx: tokio::sync::mpsc::Sender<DownloadFileJob>,
    ) -> Result<(), SftpError> {
        const MAX_DEPTH: u32 = 64;
        let mut pending =
            VecDeque::from([(remote_path.to_string(), local_path.to_string(), 0, false)]);
        let mut scans = stream::FuturesUnordered::new();

        loop {
            while scans.len() < plan.worker_count
                && let Some((remote_dir, local_dir, current_depth, create_local_dir)) =
                    pending.pop_front()
            {
                scans.push(async move {
                    check_transfer_control(transfer_manager, transfer_id).await?;
                    if current_depth >= MAX_DEPTH {
                        return Err(SftpError::TransferError(format!(
                            "download recursion depth {MAX_DEPTH} reached at {remote_dir}"
                        )));
                    }
                    if create_local_dir {
                        // Parent scans enqueue children only after their own local
                        // directory exists, while sibling creation remains concurrent.
                        tokio::fs::create_dir_all(&local_dir)
                            .await
                            .map_err(SftpError::IoError)?;
                    }
                    let entries = self.list_tree_entries_resolved(&remote_dir).await?;
                    Ok::<_, SftpError>((local_dir, current_depth, entries))
                });
            }

            let Some(scan) = scans.next().await else {
                break;
            };
            let (local_dir, current_depth, entries) = scan?;
            for entry in entries {
                let local_entry =
                    join_local_path(&local_dir, &crate::local_download_name(&entry.name));
                match entry.file_type {
                    FileType::Directory if !entry.is_symlink => {
                        pending.push_back((entry.path, local_entry, current_depth + 1, true));
                    }
                    FileType::File => {
                        // A bounded send lets workers start immediately while keeping
                        // large directory trees from accumulating in memory.
                        job_tx
                            .send(DownloadFileJob {
                                remote_path: entry.path,
                                local_path: local_entry,
                                total_bytes: entry.size,
                            })
                            .await
                            .map_err(|_| SftpError::TransferCancelled)?;
                    }
                    FileType::Directory | FileType::Symlink | FileType::Unknown => {
                        // Recursive transfers never follow links or guess the type
                        // of entries whose server metadata is incomplete.
                        debug!("Skipping unsupported entry during SFTP download");
                    }
                }
            }
        }
        Ok(())
    }

    async fn produce_upload_jobs(
        &self,
        local_path: &str,
        remote_path: &str,
        plan: DirectoryTransferPlan,
        transfer_id: &str,
        transfer_manager: &Option<Arc<SftpTransferManager>>,
        job_tx: tokio::sync::mpsc::Sender<UploadFileJob>,
    ) -> Result<(), SftpError> {
        const MAX_DEPTH: u32 = 64;
        let mut pending = VecDeque::from([(PathBuf::from(local_path), remote_path.to_string(), 0)]);
        let mut scans = stream::FuturesUnordered::new();

        loop {
            while scans.len() < plan.worker_count
                && let Some((local_dir, remote_dir, current_depth)) = pending.pop_front()
            {
                scans.push(async move {
                    check_transfer_control(transfer_manager, transfer_id).await?;
                    if current_depth >= MAX_DEPTH {
                        return Err(SftpError::TransferError(format!(
                            "upload recursion depth {MAX_DEPTH} reached at {}",
                            local_dir.display()
                        )));
                    }
                    // A child directory is scheduled only after its parent scan
                    // completes, preserving remote creation dependencies.
                    let _ = self.mkdir(&remote_dir).await;
                    let mut read_dir = tokio::fs::read_dir(&local_dir)
                        .await
                        .map_err(SftpError::IoError)?;
                    let mut entries = Vec::new();
                    while let Some(entry) =
                        read_dir.next_entry().await.map_err(SftpError::IoError)?
                    {
                        entries.push(entry);
                    }
                    let entries = stream::iter(entries)
                        .map(|entry| async move {
                            let path = entry.path();
                            match tokio::fs::symlink_metadata(&path).await {
                                Ok(metadata) => Some(LocalUploadEntry {
                                    name: entry.file_name().to_string_lossy().to_string(),
                                    path,
                                    metadata,
                                }),
                                Err(error) => {
                                    warn!("Skipping inaccessible local entry {:?}: {error}", path);
                                    None
                                }
                            }
                        })
                        .buffer_unordered(plan.worker_count)
                        .filter_map(|entry| async move { entry })
                        .collect::<Vec<_>>()
                        .await;
                    Ok::<_, SftpError>((remote_dir, current_depth, entries))
                });
            }

            let Some(scan) = scans.next().await else {
                break;
            };
            let (remote_dir, current_depth, entries) = scan?;
            for entry in entries {
                let remote_entry = join_remote_path(&remote_dir, &entry.name);
                let local_entry = entry.path;
                let metadata = entry.metadata;
                if metadata.file_type().is_symlink() {
                    warn!(
                        "Skipping local symlink during SFTP upload: {:?}",
                        local_entry
                    );
                    continue;
                }
                if metadata.is_dir() {
                    pending.push_back((local_entry, remote_entry, current_depth + 1));
                } else if metadata.is_file() {
                    job_tx
                        .send(UploadFileJob {
                            local_path: local_entry.to_string_lossy().to_string(),
                            remote_path: remote_entry,
                            total_bytes: metadata.len(),
                        })
                        .await
                        .map_err(|_| SftpError::TransferCancelled)?;
                } else {
                    warn!(
                        "Skipping special local entry during SFTP upload: {:?}",
                        local_entry
                    );
                }
            }
        }
        Ok(())
    }

    async fn run_download_jobs(
        &self,
        job_rx: tokio::sync::mpsc::Receiver<DownloadFileJob>,
        plan: DirectoryTransferPlan,
        pool: Arc<DirectorySftpPool>,
        rate_limiter: Arc<DirectoryRateLimiter>,
        transfer_id: &str,
        progress_tx: &Option<tokio::sync::mpsc::Sender<TransferProgress>>,
        transfer_manager: &Option<Arc<SftpTransferManager>>,
    ) -> Result<u64, SftpError> {
        let bulk_lane = Arc::new(tokio::sync::Semaphore::new(plan.bulk_lane_workers));
        let audit_context = transfer_manager
            .as_ref()
            .and_then(|manager| manager.audit_context_for_transfer(transfer_id))
            .or_else(|| self.audit.clone());
        stream::unfold(job_rx, |mut receiver| async move {
            receiver.recv().await.map(|job| (job, receiver))
        })
        .enumerate()
        .map(|(worker_index, job)| {
            let pool = pool.clone();
            let bulk_lane = bulk_lane.clone();
            let rate_limiter = rate_limiter.clone();
            let audit_context = audit_context.clone();
            async move {
                let audit = oxideterm_audit::AuditOperation::in_context(
                    audit_context.as_ref(),
                    oxideterm_audit::AuditCategory::File,
                    "file_transfer",
                    Some(&format!(
                        "download: {} → {}",
                        job.remote_path, job.local_path
                    )),
                );
                let _bulk_permit = match plan.classify_size(job.total_bytes) {
                    DirectoryJobClass::Compact => None,
                    DirectoryJobClass::Bulk => Some(
                        bulk_lane
                            .acquire()
                            .await
                            .map_err(|error| SftpError::TransferError(error.to_string()))?,
                    ),
                };
                let sftp = pool.session_for_worker(worker_index);
                let result = self
                    .download_file_inner_with_sftp(
                        sftp,
                        &job,
                        transfer_id,
                        progress_tx,
                        transfer_manager,
                        Some(rate_limiter.as_ref()),
                    )
                    .await
                    .map(|_| job.total_bytes);
                finish_sftp_file_transfer_audit(audit, &result);
                result?;
                Ok::<u64, SftpError>(1)
            }
        })
        .buffer_unordered(plan.worker_count)
        .try_fold(0, |sum, count| async move { Ok(sum + count) })
        .await
    }

    async fn run_upload_jobs(
        &self,
        job_rx: tokio::sync::mpsc::Receiver<UploadFileJob>,
        plan: DirectoryTransferPlan,
        pool: Arc<DirectorySftpPool>,
        rate_limiter: Arc<DirectoryRateLimiter>,
        transfer_id: &str,
        progress_tx: &Option<tokio::sync::mpsc::Sender<TransferProgress>>,
        transfer_manager: &Option<Arc<SftpTransferManager>>,
    ) -> Result<u64, SftpError> {
        let bulk_lane = Arc::new(tokio::sync::Semaphore::new(plan.bulk_lane_workers));
        let audit_context = transfer_manager
            .as_ref()
            .and_then(|manager| manager.audit_context_for_transfer(transfer_id))
            .or_else(|| self.audit.clone());
        stream::unfold(job_rx, |mut receiver| async move {
            receiver.recv().await.map(|job| (job, receiver))
        })
        .enumerate()
        .map(|(worker_index, job)| {
            let pool = pool.clone();
            let bulk_lane = bulk_lane.clone();
            let rate_limiter = rate_limiter.clone();
            let audit_context = audit_context.clone();
            async move {
                let audit = oxideterm_audit::AuditOperation::in_context(
                    audit_context.as_ref(),
                    oxideterm_audit::AuditCategory::File,
                    "file_transfer",
                    Some(&format!("upload: {} → {}", job.local_path, job.remote_path)),
                );
                let _bulk_permit = match plan.classify_size(job.total_bytes) {
                    DirectoryJobClass::Compact => None,
                    DirectoryJobClass::Bulk => Some(
                        bulk_lane
                            .acquire()
                            .await
                            .map_err(|error| SftpError::TransferError(error.to_string()))?,
                    ),
                };
                let sftp = pool.session_for_worker(worker_index);
                let result = self
                    .upload_file_inner_with_sftp(
                        sftp,
                        &job,
                        transfer_id,
                        progress_tx,
                        transfer_manager,
                        Some(rate_limiter.as_ref()),
                    )
                    .await
                    .map(|_| job.total_bytes);
                finish_sftp_file_transfer_audit(audit, &result);
                result?;
                Ok::<u64, SftpError>(1)
            }
        })
        .buffer_unordered(plan.worker_count)
        .try_fold(0, |sum, count| async move { Ok(sum + count) })
        .await
    }

    async fn open_directory_pool(&self, channel_count: usize) -> DirectorySftpPool {
        let mut pool = DirectorySftpPool::new(self.sftp.clone());
        let auxiliary_count =
            directory_auxiliary_channel_count(channel_count, self.single_channel_transport);
        // Auxiliary sessions are owned by this directory batch. Opening them
        // concurrently shortens startup without tying them to any file future.
        let mut openings = stream::iter(0..auxiliary_count)
            .map(|_| self.open_sibling_sftp())
            .buffer_unordered(auxiliary_count.max(1));
        while let Some(result) = openings.next().await {
            match result {
                Ok(session) => pool.push_auxiliary(session),
                Err(error) => {
                    warn!("Failed to open auxiliary SFTP channel for directory transfer: {error}");
                }
            }
        }
        pool
    }

    async fn download_file_inner(
        &self,
        info: FileInfo,
        local_path: &str,
        transfer_id: &str,
        progress_tx: &Option<tokio::sync::mpsc::Sender<TransferProgress>>,
        transfer_manager: &Option<Arc<SftpTransferManager>>,
    ) -> Result<u64, SftpError> {
        self.download_file_inner_with_sftp(
            self.sftp.clone(),
            &DownloadFileJob {
                remote_path: info.path,
                local_path: local_path.to_string(),
                total_bytes: info.size,
            },
            transfer_id,
            progress_tx,
            transfer_manager,
            None,
        )
        .await?;
        Ok(info.size)
    }

    async fn download_file_inner_with_sftp(
        &self,
        sftp: Arc<RusshSftpSession>,
        job: &DownloadFileJob,
        transfer_id: &str,
        progress_tx: &Option<tokio::sync::mpsc::Sender<TransferProgress>>,
        transfer_manager: &Option<Arc<SftpTransferManager>>,
        directory_rate_limiter: Option<&DirectoryRateLimiter>,
    ) -> Result<(), SftpError> {
        let remote_file = sftp
            .open(&job.remote_path)
            .await
            .map_err(|error| self.map_sftp_error(error, &job.remote_path))?;
        if let Some(parent) = Path::new(&job.local_path).parent() {
            tokio::fs::create_dir_all(parent)
                .await
                .map_err(SftpError::IoError)?;
        }
        // Recursive and direct downloads must never overwrite an existing local entry.
        let mut local_file =
            open_local_download_file(&job.local_path, LocalDownloadDisposition::CreateNew).await?;
        let mut remote_reader = remote_file
            .into_pipelined_downloader_for_range(
                0,
                Some(job.total_bytes),
                AdaptiveChunkSizer::MAX_CHUNK,
                SFTP_DOWNLOAD_MAX_REQUESTS,
                SFTP_SINGLE_FILE_MAX_INFLIGHT_BYTES,
            )
            .with_window_history(&self.transfer_windows.download);
        let started = Instant::now();
        let mut transferred = 0u64;
        let mut last_progress = Instant::now();
        let mut diagnostics = LocalSftpDiagnostics::new();
        let mut io = TransferIo::new(transfer_manager.as_deref(), transfer_id);
        loop {
            io.checkpoint().await?;
            let shared_throttle_sleep = if let Some(rate_limiter) = directory_rate_limiter {
                let remaining = job.total_bytes.saturating_sub(transferred);
                let reserved_bytes = usize::try_from(remaining)
                    .unwrap_or(usize::MAX)
                    .min(remote_reader.target_chunk_len());
                if reserved_bytes == 0 {
                    std::time::Duration::ZERO
                } else {
                    // Reserve the batch budget before issuing more reads so each
                    // pipelined file cannot create its own full-speed burst.
                    rate_limiter
                        .throttle(&mut io, reserved_bytes, transfer_manager)
                        .await?
                }
            } else {
                std::time::Duration::ZERO
            };
            let Some(chunk) = io
                .wait(remote_reader.next_chunk())
                .await?
                .map_err(|error| self.map_sftp_error(error, &job.remote_path))?
            else {
                break;
            };
            let read = chunk.data.len();
            if chunk.offset != transferred {
                // Pipelined reads are emitted in order, but keep the local
                // offset defensive if a future recovery path emits a gap.
                let seek_started = Instant::now();
                local_file
                    .seek(std::io::SeekFrom::Start(chunk.offset))
                    .await
                    .map_err(SftpError::IoError)?;
                diagnostics.record_local_seek(seek_started.elapsed());
            }
            let write_started = Instant::now();
            local_file
                .write_all(&chunk.data)
                .await
                .map_err(SftpError::IoError)?;
            diagnostics.record_local_write(read, write_started.elapsed());
            transferred = chunk.offset.saturating_add(read as u64);
            let throttle_sleep = if directory_rate_limiter.is_some() {
                shared_throttle_sleep
            } else {
                throttle_transfer(&mut io, transferred, started, transfer_manager).await?
            };
            diagnostics.record_throttle_sleep(throttle_sleep);
            if diagnostics.should_log() {
                emit_local_sftp_diagnostics(format_download_diagnostics(
                    transferred,
                    job.total_bytes,
                    remote_reader.diagnostic_snapshot(),
                    &diagnostics,
                ));
            }
            if last_progress.elapsed().as_millis() >= 200 {
                send_transfer_progress(
                    progress_tx,
                    transfer_id,
                    &job.remote_path,
                    &job.local_path,
                    TransferDirection::Download,
                    job.total_bytes,
                    transferred,
                    started,
                    TransferState::InProgress,
                    None,
                )
                .await;
                last_progress = Instant::now();
            }
        }
        io.wait(remote_reader.shutdown())
            .await?
            .map_err(|error| self.map_sftp_error(error, &job.remote_path))?;
        local_file.flush().await.map_err(SftpError::IoError)?;
        send_transfer_progress(
            progress_tx,
            transfer_id,
            &job.remote_path,
            &job.local_path,
            TransferDirection::Download,
            job.total_bytes,
            transferred,
            started,
            TransferState::Completed,
            None,
        )
        .await;
        Ok(())
    }

    async fn upload_file_inner(
        &self,
        job: &UploadFileJob,
        transfer_id: &str,
        progress_tx: &Option<tokio::sync::mpsc::Sender<TransferProgress>>,
        transfer_manager: &Option<Arc<SftpTransferManager>>,
    ) -> Result<(), SftpError> {
        self.upload_file_inner_with_sftp(
            self.sftp.clone(),
            job,
            transfer_id,
            progress_tx,
            transfer_manager,
            None,
        )
        .await
    }

    async fn upload_file_inner_with_sftp(
        &self,
        sftp: Arc<RusshSftpSession>,
        job: &UploadFileJob,
        transfer_id: &str,
        progress_tx: &Option<tokio::sync::mpsc::Sender<TransferProgress>>,
        transfer_manager: &Option<Arc<SftpTransferManager>>,
        directory_rate_limiter: Option<&DirectoryRateLimiter>,
    ) -> Result<(), SftpError> {
        let local_file = tokio::fs::File::open(&job.local_path)
            .await
            .map_err(SftpError::IoError)?;
        let remote_file = sftp
            .open_with_flags(
                &job.remote_path,
                OpenFlags::CREATE | OpenFlags::TRUNCATE | OpenFlags::WRITE,
            )
            .await
            .map_err(|error| self.map_sftp_error(error, &job.remote_path))?;
        self.upload_open_files(
            local_file,
            remote_file,
            job,
            transfer_id,
            progress_tx,
            transfer_manager,
            directory_rate_limiter,
        )
        .await
        .map(|_| ())
    }

    async fn upload_open_files(
        &self,
        mut local_file: tokio::fs::File,
        remote_file: russh_sftp::client::fs::File,
        job: &UploadFileJob,
        transfer_id: &str,
        progress_tx: &Option<tokio::sync::mpsc::Sender<TransferProgress>>,
        transfer_manager: &Option<Arc<SftpTransferManager>>,
        directory_rate_limiter: Option<&DirectoryRateLimiter>,
    ) -> Result<u64, SftpError> {
        let mut remote_writer = remote_file
            .into_pipelined_uploader(
                0,
                AdaptiveChunkSizer::MAX_CHUNK,
                SFTP_UPLOAD_MAX_REQUESTS,
                SFTP_SINGLE_FILE_MAX_INFLIGHT_BYTES,
            )
            .with_window_history(&self.transfer_windows.upload);
        let mut buffer =
            vec![0u8; upload_buffer_len(job.total_bytes, 0, remote_writer.max_write_len())];
        let started = Instant::now();
        let mut transferred = 0u64;
        let mut last_progress = Instant::now();
        let mut diagnostics = LocalSftpDiagnostics::new();
        let mut io = TransferIo::new(transfer_manager.as_deref(), transfer_id);
        loop {
            io.checkpoint().await?;
            let chunk_size = remote_writer.target_chunk_len().min(buffer.len());
            let read_started = Instant::now();
            let read = local_file
                .read(&mut buffer[..chunk_size])
                .await
                .map_err(SftpError::IoError)?;
            diagnostics.record_local_read(read, read_started.elapsed());
            if read == 0 {
                break;
            }
            let shared_throttle_sleep = if let Some(rate_limiter) = directory_rate_limiter {
                // Upload workers reserve the shared batch budget before queuing
                // bytes so parallel files cannot each consume the full limit.
                rate_limiter
                    .throttle(&mut io, read, transfer_manager)
                    .await?
            } else {
                std::time::Duration::ZERO
            };
            let scheduled = io
                .wait(remote_writer.write_all_chunk(&buffer[..read]))
                .await?
                .map_err(|error| self.map_sftp_error(error, &job.remote_path))?;
            transferred = transferred.saturating_add(scheduled as u64);
            let throttle_sleep = if directory_rate_limiter.is_some() {
                shared_throttle_sleep
            } else {
                throttle_transfer(&mut io, transferred, started, transfer_manager).await?
            };
            diagnostics.record_throttle_sleep(throttle_sleep);
            if diagnostics.should_log() {
                emit_local_sftp_diagnostics(format_upload_diagnostics(
                    transferred,
                    job.total_bytes,
                    remote_writer.diagnostic_snapshot(),
                    &diagnostics,
                ));
            }
            if last_progress.elapsed().as_millis() >= 200 {
                send_transfer_progress(
                    progress_tx,
                    transfer_id,
                    &job.remote_path,
                    &job.local_path,
                    TransferDirection::Upload,
                    job.total_bytes,
                    transferred,
                    started,
                    TransferState::InProgress,
                    None,
                )
                .await;
                last_progress = Instant::now();
            }
        }
        io.wait(remote_writer.shutdown())
            .await?
            .map_err(|error| self.map_sftp_error(error, &job.remote_path))?;
        send_transfer_progress(
            progress_tx,
            transfer_id,
            &job.remote_path,
            &job.local_path,
            TransferDirection::Upload,
            job.total_bytes,
            transferred,
            started,
            TransferState::Completed,
            None,
        )
        .await;
        Ok(transferred)
    }

    async fn download_file_resume_inner(
        &self,
        job: &DownloadFileJob,
        transfer_id: &str,
        offset: u64,
        disposition: LocalDownloadDisposition,
        progress_tx: &Option<tokio::sync::mpsc::Sender<TransferProgress>>,
        transfer_manager: &Option<Arc<SftpTransferManager>>,
        progress_store: Arc<dyn ProgressStore>,
        mut stored_progress: StoredTransferProgress,
    ) -> Result<u64, SftpError> {
        let remote_file = self
            .sftp
            .open(&job.remote_path)
            .await
            .map_err(|error| self.map_sftp_error(error, &job.remote_path))?;
        if let Some(parent) = Path::new(&job.local_path).parent() {
            tokio::fs::create_dir_all(parent)
                .await
                .map_err(SftpError::IoError)?;
        }
        let mut local_file = open_local_download_file(&job.local_path, disposition).await?;
        if offset > 0 {
            local_file
                .seek(std::io::SeekFrom::Start(offset))
                .await
                .map_err(SftpError::IoError)?;
        }
        // Persist only after the destination was safely opened. A create-new collision
        // must not leave a resumable record pointing at somebody else's file.
        progress_store.save(&stored_progress).await?;
        let mut remote_reader = remote_file
            .into_pipelined_downloader_for_range(
                offset,
                Some(job.total_bytes),
                AdaptiveChunkSizer::MAX_CHUNK,
                SFTP_DOWNLOAD_MAX_REQUESTS,
                SFTP_SINGLE_FILE_MAX_INFLIGHT_BYTES,
            )
            .with_window_history(&self.transfer_windows.download);
        let started = Instant::now();
        let mut transferred = offset;
        let mut last_progress = Instant::now();
        let mut last_persist = Instant::now();
        let mut diagnostics = LocalSftpDiagnostics::new();
        let mut io = TransferIo::new(transfer_manager.as_deref(), transfer_id);
        loop {
            io.checkpoint().await?;
            let Some(chunk) = io
                .wait(remote_reader.next_chunk())
                .await?
                .map_err(|error| self.map_sftp_error(error, &job.remote_path))?
            else {
                break;
            };
            let read = chunk.data.len();
            if chunk.offset != transferred {
                // Preserve local-file correctness if a future recovery path
                // emits a non-contiguous offset during a resumed transfer.
                let seek_started = Instant::now();
                local_file
                    .seek(std::io::SeekFrom::Start(chunk.offset))
                    .await
                    .map_err(SftpError::IoError)?;
                diagnostics.record_local_seek(seek_started.elapsed());
            }
            let write_started = Instant::now();
            local_file
                .write_all(&chunk.data)
                .await
                .map_err(SftpError::IoError)?;
            diagnostics.record_local_write(read, write_started.elapsed());
            transferred = chunk.offset.saturating_add(read as u64);
            let throttle_sleep = throttle_transfer(
                &mut io,
                transferred.saturating_sub(offset),
                started,
                transfer_manager,
            )
            .await?;
            diagnostics.record_throttle_sleep(throttle_sleep);
            if diagnostics.should_log() {
                emit_local_sftp_diagnostics(format_download_diagnostics(
                    transferred,
                    job.total_bytes,
                    remote_reader.diagnostic_snapshot(),
                    &diagnostics,
                ));
            }
            if last_progress.elapsed().as_millis() >= 200 {
                stored_progress.update_progress(transferred);
                if last_persist.elapsed() >= SFTP_PROGRESS_PERSIST_INTERVAL {
                    // Persist resume state less often than UI progress so storage I/O
                    // cannot become part of the bulk transfer hot path.
                    progress_store.save(&stored_progress).await?;
                    last_persist = Instant::now();
                }
                send_transfer_progress(
                    progress_tx,
                    transfer_id,
                    &job.remote_path,
                    &job.local_path,
                    TransferDirection::Download,
                    job.total_bytes,
                    transferred,
                    started,
                    TransferState::InProgress,
                    None,
                )
                .await;
                last_progress = Instant::now();
            }
        }
        io.wait(remote_reader.shutdown())
            .await?
            .map_err(|error| self.map_sftp_error(error, &job.remote_path))?;
        local_file.flush().await.map_err(SftpError::IoError)?;
        stored_progress.mark_completed();
        progress_store.save(&stored_progress).await?;
        send_transfer_progress(
            progress_tx,
            transfer_id,
            &job.remote_path,
            &job.local_path,
            TransferDirection::Download,
            job.total_bytes,
            transferred,
            started,
            TransferState::Completed,
            None,
        )
        .await;
        Ok(transferred)
    }

    async fn upload_file_resume_inner(
        &self,
        job: &UploadFileJob,
        transfer_id: &str,
        offset: u64,
        existing: bool,
        stage_opened: &mut bool,
        progress_tx: &Option<tokio::sync::mpsc::Sender<TransferProgress>>,
        transfer_manager: &Option<Arc<SftpTransferManager>>,
        progress_store: Arc<dyn ProgressStore>,
        mut stored_progress: StoredTransferProgress,
    ) -> Result<u64, SftpError> {
        let mut local_file = tokio::fs::File::open(&job.local_path)
            .await
            .map_err(SftpError::IoError)?;
        if offset > 0 {
            local_file
                .seek(std::io::SeekFrom::Start(offset))
                .await
                .map_err(SftpError::IoError)?;
        }
        let remote_file = if existing {
            self.sftp
                .open_with_flags(&job.remote_path, OpenFlags::WRITE)
                .await
                .map_err(|error| self.map_sftp_error(error, &job.remote_path))?
        } else {
            self.sftp
                .open_with_flags(
                    &job.remote_path,
                    OpenFlags::CREATE | OpenFlags::EXCLUDE | OpenFlags::WRITE,
                )
                .await
                .map_err(|error| self.map_sftp_error(error, &job.remote_path))?
        };
        *stage_opened = true;
        progress_store.save(&stored_progress).await?;
        let mut remote_writer = remote_file
            .into_pipelined_uploader(
                offset,
                AdaptiveChunkSizer::MAX_CHUNK,
                SFTP_UPLOAD_MAX_REQUESTS,
                SFTP_SINGLE_FILE_MAX_INFLIGHT_BYTES,
            )
            .with_window_history(&self.transfer_windows.upload);
        let mut buffer =
            vec![0u8; upload_buffer_len(job.total_bytes, offset, remote_writer.max_write_len())];
        let started = Instant::now();
        let mut transferred = offset;
        let mut last_progress = Instant::now();
        let mut last_persist = Instant::now();
        let mut diagnostics = LocalSftpDiagnostics::new();
        let mut io = TransferIo::new(transfer_manager.as_deref(), transfer_id);
        loop {
            io.checkpoint().await?;
            let chunk_size = remote_writer.target_chunk_len().min(buffer.len());
            let read_started = Instant::now();
            let read = local_file
                .read(&mut buffer[..chunk_size])
                .await
                .map_err(SftpError::IoError)?;
            diagnostics.record_local_read(read, read_started.elapsed());
            if read == 0 {
                break;
            }
            let scheduled = io
                .wait(remote_writer.write_all_chunk(&buffer[..read]))
                .await?
                .map_err(|error| self.map_sftp_error(error, &job.remote_path))?;
            transferred = transferred.saturating_add(scheduled as u64);
            let throttle_sleep = throttle_transfer(
                &mut io,
                transferred.saturating_sub(offset),
                started,
                transfer_manager,
            )
            .await?;
            diagnostics.record_throttle_sleep(throttle_sleep);
            if diagnostics.should_log() {
                emit_local_sftp_diagnostics(format_upload_diagnostics(
                    transferred,
                    job.total_bytes,
                    remote_writer.diagnostic_snapshot(),
                    &diagnostics,
                ));
            }
            if last_progress.elapsed().as_millis() >= 200 {
                stored_progress.update_progress(transferred);
                if last_persist.elapsed() >= SFTP_PROGRESS_PERSIST_INTERVAL {
                    // Persist resume state less often than UI progress so storage I/O
                    // cannot become part of the bulk transfer hot path.
                    progress_store.save(&stored_progress).await?;
                    last_persist = Instant::now();
                }
                send_transfer_progress(
                    progress_tx,
                    transfer_id,
                    &job.remote_path,
                    &job.local_path,
                    TransferDirection::Upload,
                    job.total_bytes,
                    transferred,
                    started,
                    TransferState::InProgress,
                    None,
                )
                .await;
                last_progress = Instant::now();
            }
        }
        io.wait(remote_writer.shutdown())
            .await?
            .map_err(|error| self.map_sftp_error(error, &job.remote_path))?;
        let staged = self
            .run_metadata_rpc(
                "lstat",
                &job.remote_path,
                self.sftp.symlink_metadata(&job.remote_path),
            )
            .await?;
        if transferred != job.total_bytes
            || !staged.is_regular()
            || staged.size != Some(transferred)
        {
            return Err(SftpError::WriteError("Incomplete upload".into()));
        }
        io.checkpoint().await?;
        let target = stored_progress
            .destination_path
            .to_str()
            .ok_or_else(|| SftpError::InvalidPath("Invalid upload destination".into()))?;
        self.replace_remote_file(&job.remote_path, target).await?;
        send_transfer_progress(
            progress_tx,
            transfer_id,
            &job.remote_path,
            &job.local_path,
            TransferDirection::Upload,
            job.total_bytes,
            transferred,
            started,
            TransferState::Completed,
            None,
        )
        .await;
        Ok(transferred)
    }

    async fn replace_remote_file(
        &self,
        source_path: &str,
        target_path: &str,
    ) -> Result<(), SftpError> {
        if self
            .sftp
            .posix_rename(source_path, target_path)
            .await
            .map_err(|error| self.map_sftp_error(error, target_path))?
        {
            return Ok(());
        }
        match self
            .run_metadata_rpc(
                "lstat",
                target_path,
                self.sftp.symlink_metadata(target_path),
            )
            .await
        {
            Ok(attrs) if attrs.is_regular() => {
                let backup = format!("{target_path}.{}.bak", uuid::Uuid::new_v4().simple());
                self.replace_file_with_backup(source_path, target_path, &backup)
                    .await
            }
            Ok(_) => Err(SftpError::Conflict(target_path.to_owned())),
            Err(SftpError::FileNotFound(_)) => self
                .sftp
                .rename(source_path, target_path)
                .await
                .map_err(|error| self.map_sftp_error(error, target_path)),
            Err(error) => Err(error),
        }
    }
}

fn should_retry_upload_without_temporary_file(
    error: &SftpError,
    temporary_remote_path: &str,
    transferred_bytes: u64,
) -> bool {
    transferred_bytes == 0
        && matches!(
            error,
            SftpError::PermissionDenied(path) if path == temporary_remote_path
        )
}

fn directory_auxiliary_channel_count(
    channel_count: usize,
    single_channel_transport: bool,
) -> usize {
    if single_channel_transport {
        0
    } else {
        channel_count.saturating_sub(1)
    }
}

fn upload_buffer_len(total_bytes: u64, offset: u64, max_write_len: usize) -> usize {
    // Size for the negotiated ceiling, not the smaller initial adaptive target.
    let cap = max_write_len.clamp(1, AdaptiveChunkSizer::MAX_CHUNK);
    total_bytes.saturating_sub(offset).clamp(1, cap as u64) as usize
}

#[cfg(test)]
mod transfer_safety_tests {
    use super::*;

    #[test]
    fn single_channel_directory_transfers_never_open_sibling_channels() {
        assert_eq!(directory_auxiliary_channel_count(8, true), 0);
        assert_eq!(directory_auxiliary_channel_count(8, false), 7);
    }

    fn resumable_download() -> StoredTransferProgress {
        let mut progress = StoredTransferProgress::new(
            "transfer-1".to_string(),
            TransferType::Download,
            PathBuf::from("/remote/file.txt"),
            PathBuf::from("/local/file.txt"),
            42,
            "session-1".to_string(),
        );
        progress.mark_failed("network interruption".to_string());
        progress
    }

    #[tokio::test]
    async fn create_new_download_preserves_an_existing_local_file() {
        let directory = tempfile::tempdir().unwrap();
        let destination = directory.path().join("existing.txt");
        std::fs::write(&destination, b"local work").unwrap();

        let error = open_local_download_file(
            &destination.to_string_lossy(),
            LocalDownloadDisposition::CreateNew,
        )
        .await
        .unwrap_err();

        assert!(matches!(error, SftpError::IoError(_)));
        assert_eq!(std::fs::read(destination).unwrap(), b"local work");
    }

    #[tokio::test]
    async fn explicit_replace_is_the_only_fresh_mode_that_truncates_a_local_file() {
        let directory = tempfile::tempdir().unwrap();
        let destination = directory.path().join("existing.txt");
        std::fs::write(&destination, b"local work").unwrap();

        let file = open_local_download_file(
            &destination.to_string_lossy(),
            LocalDownloadDisposition::ReplaceExisting,
        )
        .await
        .unwrap();
        drop(file);

        assert!(std::fs::read(destination).unwrap().is_empty());
    }

    #[test]
    fn resume_requires_the_exact_incomplete_download() {
        let mut progress = resumable_download();

        assert!(
            validate_download_resume_progress(
                &progress,
                "transfer-1",
                "/remote/file.txt",
                "/local/file.txt",
                42,
            )
            .is_ok()
        );
        assert!(
            validate_download_resume_progress(
                &progress,
                "transfer-1",
                "/remote/file.txt",
                "/local/unrelated.txt",
                42,
            )
            .is_err()
        );
        progress.mark_completed();

        assert!(
            validate_download_resume_progress(
                &progress,
                "transfer-1",
                "/remote/file.txt",
                "/local/file.txt",
                42,
            )
            .is_err()
        );
    }

    #[test]
    fn direct_upload_retry_requires_an_empty_denied_temporary_file() {
        let temporary_path = "/virtual/host/file.txt.oxide-part";
        let error = SftpError::PermissionDenied(temporary_path.to_string());

        assert!(should_retry_upload_without_temporary_file(
            &error,
            temporary_path,
            0
        ));
        assert!(!should_retry_upload_without_temporary_file(
            &error,
            temporary_path,
            1
        ));
        let error = SftpError::PermissionDenied("/virtual/host/file.txt".to_string());

        assert!(!should_retry_upload_without_temporary_file(
            &error,
            "/virtual/host/file.txt.oxide-part",
            0
        ));
    }

    #[test]
    fn upload_buffer_respects_remaining_bytes_and_allocation_bounds() {
        assert_eq!(upload_buffer_len(4_000_000, 128, 32_768), 32_768);
        for (total, completed, expected) in [
            (4 * 1024, 0, 4 * 1024),
            (8 * 1024, 6 * 1024, 2 * 1024),
            (0, 0, 1),
            (4 * 1024, 4 * 1024, 1),
            (4 * 1024, 8 * 1024, 1),
            (
                AdaptiveChunkSizer::MAX_CHUNK as u64 + 1,
                0,
                AdaptiveChunkSizer::MAX_CHUNK,
            ),
        ] {
            assert_eq!(
                upload_buffer_len(total, completed, usize::MAX),
                expected,
                "{total}/{completed}"
            );
        }
    }
}
