impl SftpSession {
    fn audit_operation(&self, action: &str, detail: &str) -> oxideterm_audit::AuditOperation {
        oxideterm_audit::AuditOperation::in_request(
            self.audit.as_ref(),
            oxideterm_audit::AuditCategory::File,
            action,
            Some(detail),
        )
    }

    pub async fn new<O>(connection: O, session_id: String) -> Result<Self, SftpError>
    where
        O: SftpChannelOpener,
    {
        let transfer_windows = connection.transfer_windows();
        let audit = connection.audit_context().map(|context| context.consumer());
        info!("Opening SFTP subsystem for session {session_id}");
        // Store an erased channel factory so directory transfers can open
        // short-lived sibling SFTP channels without changing the public opener API.
        let channel_factory: SftpChannelFactory = Arc::new(move || {
            let connection = connection.clone();
            Box::pin(async move { connection.open_sftp_channel().await })
        });
        let request_timeout = SFTP_REQUEST_TIMEOUT;
        let sftp = open_russh_sftp_session(&channel_factory, request_timeout).await?;
        let cwd = match tokio::time::timeout(request_timeout, sftp.canonicalize(".")).await {
            Ok(Ok(cwd)) => cwd,
            Ok(Err(SftpErrorInner::Timeout)) | Err(_) => {
                return Err(sftp_timeout_error("canonicalize", "."));
            }
            Ok(Err(error)) => return Err(SftpError::ProtocolError(error.to_string())),
        };
        info!("SFTP subsystem opened for session {session_id}");
        Ok(Self {
            audit,
            sftp: Arc::new(sftp),
            channel_factory,
            transfer_windows,
            _connection_owner: None,
            single_channel_transport: false,
            session_id,
            home: cwd.clone(),
            cwd,
            request_timeout,
        })
    }

    pub(crate) fn from_elevated(
        connection: impl crate::SftpExecChannelOpener,
        session_id: String,
        sftp: RusshSftpSession,
        cwd: String,
        target_user: &str,
    ) -> Self {
        let audit = connection.audit_context().map(|context| {
            let mut audit = context.consumer();
            audit.protocol = Some("sftp-sudo".into());
            audit.remote_account = Some(Zeroizing::new(match audit.remote_account.as_ref() {
                Some(account) => format!("{} (sudo:{target_user})", account.as_str()),
                None => format!("sudo:{target_user}"),
            }));
            audit
        });
        Self {
            audit,
            sftp: Arc::new(sftp),
            transfer_windows: Default::default(),
            channel_factory: Arc::new(|| {
                Box::pin(async {
                    Err(SftpError::ChannelError(
                        "Elevated SFTP sessions do not open sibling channels".into(),
                    ))
                })
            }),
            _connection_owner: Some(Arc::new(connection)),
            single_channel_transport: true,
            session_id,
            home: cwd.clone(),
            cwd,
            request_timeout: SFTP_REQUEST_TIMEOUT,
        }
    }

    pub fn with_resolved_node_audit(
        mut self,
        resolved: Option<&oxideterm_audit::AuditContext>,
    ) -> Self {
        if let (Some(owner), Some(resolved)) = (&self.audit, resolved) {
            let mut context = owner.with_request(resolved);
            // The router resolved the logical node; the SFTP channel still owns its physical endpoint and transport.
            context.session_id = resolved.session_id.clone();
            context.node_id = resolved.node_id.clone();
            self.audit = Some(context);
        }
        self
    }

    pub fn with_connection_owner(mut self, owner: Arc<dyn Send + Sync>) -> Self {
        // Short-lived dedicated transports must survive until the SFTP channel
        // and every sibling channel opened by this session have been dropped.
        self._connection_owner = Some(match self._connection_owner.take() {
            Some(channel_owner) => Arc::new((channel_owner, owner)),
            None => owner,
        });
        self
    }

    /// Shares the multiplexed protocol channel, with independent cwd and audit context.
    pub fn share(&self) -> Self {
        Self {
            audit: self.audit.clone(),
            sftp: self.sftp.clone(),
            transfer_windows: self.transfer_windows.clone(),
            channel_factory: self.channel_factory.clone(),
            _connection_owner: self._connection_owner.clone(),
            single_channel_transport: self.single_channel_transport,
            session_id: self.session_id.clone(),
            home: self.home.clone(),
            cwd: self.cwd.clone(),
            request_timeout: self.request_timeout,
        }
    }

    pub fn is_closed(&self) -> bool {
        self.sftp.is_closed()
    }

    /// Prevents directory batching from opening sibling SSH channels.
    pub fn with_single_channel_transport(mut self) -> Self {
        self.single_channel_transport = true;
        self
    }

    async fn open_sibling_sftp(&self) -> Result<RusshSftpSession, SftpError> {
        open_russh_sftp_session(&self.channel_factory, self.request_timeout).await
    }

    pub fn cwd(&self) -> &str {
        &self.cwd
    }

    /// Returns the SFTP server's initial directory even after the file manager changes cwd.
    pub fn home(&self) -> &str {
        &self.home
    }

    pub fn set_cwd(&mut self, path: String) {
        self.cwd = path;
    }

    pub async fn canonicalize(&self, path: &str) -> Result<String, SftpError> {
        self.resolve_path(path).await
    }

    pub async fn list_dir(
        &self,
        path: &str,
        filter: Option<ListFilter>,
    ) -> Result<Vec<FileInfo>, SftpError> {
        self.list_dir_with_cwd(path, filter)
            .await
            .map(|(_, files)| files)
    }

    pub async fn list_dir_with_cwd(
        &self,
        path: &str,
        filter: Option<ListFilter>,
    ) -> Result<(String, Vec<FileInfo>), SftpError> {
        let sort = filter.as_ref().map(|f| f.sort).unwrap_or_default();
        let (cwd, mut entries) = self.list_dir_while(path, filter, &|| true).await?;
        sort_entries(&mut entries, sort);
        Ok((cwd, entries))
    }

    /// The IDE sorts after mapping file kinds so Agent and SFTP rows share one order.
    pub async fn list_dir_unsorted(&self, path: &str) -> Result<Vec<FileInfo>, SftpError> {
        self.list_dir_while(path, None, &|| true)
            .await
            .map(|(_, entries)| entries)
    }

    // Return server order. Browser callers sort by lossless path components,
    // whereas the general API above orders FileInfo display names.
    pub(crate) async fn list_dir_while(
        &self,
        path: &str,
        filter: Option<ListFilter>,
        current: &(dyn Fn() -> bool + Sync),
    ) -> Result<(String, Vec<FileInfo>), SftpError> {
        self.list_dir_with_preview(path, filter, current, None)
            .await
    }

    pub(crate) async fn list_dir_with_preview(
        &self,
        path: &str,
        filter: Option<ListFilter>,
        current: &(dyn Fn() -> bool + Sync),
        preview: Option<&crate::browser_io::ListingPreview<'_>>,
    ) -> Result<(String, Vec<FileInfo>), SftpError> {
        let canonical_path = self.resolve_path(path).await?;
        let entries = self
            .list_dir_resolved(&canonical_path, filter, current, preview)
            .await?;
        Ok((canonical_path, entries))
    }

    async fn list_dir_resolved(
        &self,
        canonical_path: &str,
        filter: Option<ListFilter>,
        current: &(dyn Fn() -> bool + Sync),
        preview: Option<&crate::browser_io::ListingPreview<'_>>,
    ) -> Result<Vec<FileInfo>, SftpError> {
        debug!("Listing SFTP directory: {canonical_path}");
        let read_dir = self
            .run_directory_list_rpc(
                "readdir",
                canonical_path,
                self.sftp.read_dir_while(canonical_path, current),
            )
            .await;
        if !current() {
            return Err(SftpError::TransferCancelled);
        }
        let read_dir = read_dir?;
        let mut entries = Vec::new();
        let mut has_links = false;

        for entry in read_dir {
            let name = entry.file_name();
            if name == "." || name == ".." {
                continue;
            }
            // SFTP names are single components; rejecting separators keeps recursive
            // downloads contained beneath their selected local destination.
            validate_remote_entry_name(&name)?;
            if filter.as_ref().is_some_and(|f| !f.show_hidden) && name.starts_with('.') {
                continue;
            }

            let full_path = join_remote_path(canonical_path, &name);
            let metadata = entry.metadata();
            let entry_file_type = file_type_from_attrs(&metadata);
            has_links |= entry_file_type == FileType::Symlink;
            entries.push(FileInfo {
                name: crate::display_remote_path(&name).into_owned(),
                path: full_path,
                file_type: entry_file_type,
                size: metadata.size.unwrap_or(0),
                modified: metadata.mtime.map(|mtime| mtime as i64).unwrap_or(0),
                permissions: crate::format_octal_permissions(metadata.permissions)
                    .unwrap_or_default(),
                owner: metadata.uid.map(|uid| uid.to_string()),
                group: metadata.gid.map(|gid| gid.to_string()),
                is_symlink: entry_file_type == FileType::Symlink,
                symlink_target: None,
            });
        }

        if let Some(pattern) = filter.as_ref().and_then(|filter| filter.pattern.as_ref())
            && let Ok(glob_pattern) = glob::Pattern::new(pattern)
        {
            entries.retain(|entry| glob_pattern.matches(&entry.name));
        }

        if has_links {
            // READLINK and STAT are independent. Resolve at most eight RPCs
            // at once, in place, so completion order cannot change list order.
            const CONCURRENT_LINKS: usize = 4;
            if !current() {
                return Err(SftpError::TransferCancelled);
            }
            let priority = preview
                .map(|publish| publish(canonical_path, &entries))
                .unwrap_or_default();
            // For long listings expose the leading link targets as one more provisional
            // snapshot. Never resort the authoritative vector or publish per RPC.
            for leading in [true, false] {
                if leading && priority.is_empty() {
                    continue;
                }
                let mut resolving = stream::FuturesUnordered::new();
                for entry in &mut entries {
                    if !entry.is_symlink
                        || (!priority.is_empty() && priority.contains(&entry.path) != leading)
                    {
                        continue;
                    }
                    if !current() {
                        return Err(SftpError::TransferCancelled);
                    }
                    resolving.push(async move {
                        let (target, metadata) = tokio::join!(
                            tokio::time::timeout(
                                self.request_timeout,
                                self.sftp.read_link(&entry.path)
                            ),
                            tokio::time::timeout(
                                self.request_timeout,
                                self.sftp.metadata(&entry.path)
                            ),
                        );
                        entry.symlink_target = target.ok().and_then(Result::ok);
                        entry.file_type = classify_list_entry_file_type(
                            FileType::Symlink,
                            metadata
                                .ok()
                                .and_then(Result::ok)
                                .map(|attrs| file_type_from_attrs(&attrs)),
                        );
                    });
                    if resolving.len() == CONCURRENT_LINKS {
                        resolving.next().await;
                    }
                }
                while resolving.next().await.is_some() {}
                drop(resolving);
                if leading
                    && let Some(publish) = preview
                    && current()
                {
                    publish(canonical_path, &entries);
                }
            }
        }

        Ok(entries)
    }

    async fn list_tree_entries_resolved(
        &self,
        canonical_path: &str,
    ) -> Result<Vec<RemoteTreeEntry>, SftpError> {
        let read_dir = self
            .run_directory_list_rpc(
                "readdir",
                canonical_path,
                self.sftp.read_dir(canonical_path),
            )
            .await?;
        let mut entries = Vec::new();

        for entry in read_dir {
            let name = entry.file_name();
            if name == "." || name == ".." {
                continue;
            }
            // Recursive operations need wire metadata only. Avoid canonicalizing,
            // sorting, and resolving symlink targets on their latency-sensitive path.
            validate_remote_entry_name(&name)?;
            let metadata = entry.metadata();
            let file_type = file_type_from_attrs(&metadata);
            entries.push(RemoteTreeEntry {
                path: join_remote_path(canonical_path, &name),
                name,
                file_type,
                size: metadata.size.unwrap_or(0),
                is_symlink: file_type == FileType::Symlink,
            });
        }

        Ok(entries)
    }

    pub async fn stat(&self, path: &str) -> Result<FileInfo, SftpError> {
        let canonical_path = self.resolve_path(path).await?;
        let metadata = self
            .run_metadata_rpc("stat", &canonical_path, self.sftp.metadata(&canonical_path))
            .await?;
        self.file_info(canonical_path, metadata).await
    }

    async fn file_info(
        &self,
        canonical_path: String,
        metadata: FileAttributes,
    ) -> Result<FileInfo, SftpError> {
        let name = Path::new(&canonical_path)
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_default();
        let file_type = file_type_from_attrs(&metadata);
        let symlink_target = if file_type == FileType::Symlink {
            tokio::time::timeout(self.request_timeout, self.sftp.read_link(&canonical_path))
                .await
                .ok()
                .and_then(Result::ok)
        } else {
            None
        };
        Ok(FileInfo {
            name: crate::display_remote_path(&name).into_owned(),
            path: canonical_path,
            file_type,
            size: metadata.size.unwrap_or(0),
            modified: metadata.mtime.map(|mtime| mtime as i64).unwrap_or(0),
            permissions: crate::format_octal_permissions(metadata.permissions).unwrap_or_default(),
            owner: metadata.uid.map(|uid| uid.to_string()),
            group: metadata.gid.map(|gid| gid.to_string()),
            is_symlink: file_type == FileType::Symlink,
            symlink_target,
        })
    }

    pub async fn read_file_bytes(&self, path: &str) -> Result<Vec<u8>, SftpError> {
        let canonical_path = self.resolve_path(path).await?;
        let metadata = self
            .run_metadata_rpc("stat", &canonical_path, self.sftp.metadata(&canonical_path))
            .await?;
        if metadata.is_dir() {
            return Err(SftpError::DirectoryNotFound(canonical_path));
        }
        self.read_file_limited(
            &canonical_path,
            metadata.size.unwrap_or(0).try_into().unwrap_or(usize::MAX),
        )
        .await
    }

    /// Reads one bounded range without allocating for the complete remote file.
    pub async fn read_file_range(
        &self,
        path: &str,
        offset: u64,
        maximum_bytes: usize,
    ) -> Result<(String, u64, Zeroizing<Vec<u8>>), SftpError> {
        let canonical_path = self.resolve_path(path).await?;
        let metadata = self
            .run_metadata_rpc("stat", &canonical_path, self.sftp.metadata(&canonical_path))
            .await?;
        if metadata.is_dir() {
            return Err(SftpError::DirectoryNotFound(canonical_path));
        }
        let total_size = metadata.size.unwrap_or(0);
        if offset > total_size {
            return Err(SftpError::InvalidPath(format!(
                "offset exceeds remote file size: {canonical_path}"
            )));
        }
        let read_limit =
            (total_size - offset).min(u64::try_from(maximum_bytes).unwrap_or(u64::MAX));
        let mut file = self
            .sftp
            .open(&canonical_path)
            .await
            .map_err(|error| self.map_sftp_error(error, &canonical_path))?;
        if offset > 0 {
            file.seek(std::io::SeekFrom::Start(offset))
                .await
                .map_err(SftpError::IoError)?;
        }
        let mut bytes = Zeroizing::new(Vec::with_capacity(
            usize::try_from(read_limit).unwrap_or(maximum_bytes),
        ));
        file.take(read_limit)
            .read_to_end(&mut bytes)
            .await
            .map_err(SftpError::IoError)?;
        Ok((canonical_path, total_size, bytes))
    }

    /// Resolves an existing path or a new file beneath its canonical parent.
    pub async fn canonicalize_write_target(&self, path: &str) -> Result<String, SftpError> {
        match self.resolve_path(path).await {
            Ok(path) => Ok(path),
            Err(_) => self.resolve_new_file_path(path).await,
        }
    }

    pub async fn write_content(
        &self,
        path: &str,
        content: &[u8],
    ) -> Result<WriteContentResult, SftpError> {
        self.write_content_checked(path, content, None).await
    }

    /// Replaces a user configuration file without following-path or metadata loss.
    pub async fn replace_config_content(
        &self,
        path: &str,
        content: &[u8],
    ) -> Result<WriteContentResult, SftpError> {
        self.write_content_inner(path, content, None, true).await
    }

    /// Checks the bytes last read by an editor after staging, before replacing the target.
    pub async fn write_content_checked(
        &self,
        path: &str,
        content: &[u8],
        expected_version: Option<&str>,
    ) -> Result<WriteContentResult, SftpError> {
        self.write_content_inner(path, content, expected_version, false)
            .await
    }

    async fn write_content_inner(
        &self,
        path: &str,
        content: &[u8],
        expected_version: Option<&str>,
        config_replacement: bool,
    ) -> Result<WriteContentResult, SftpError> {
        let audit = self.audit_operation("file_save", path);
        let audit_result = async {
            let canonical_path = match self.resolve_path(path).await {
                Ok(path) => path,
                Err(_) => self.resolve_new_file_path(path).await?,
            };
            let metadata = match tokio::time::timeout(
                self.request_timeout,
                self.sftp.metadata(&canonical_path),
            )
            .await
            {
                Ok(Ok(metadata)) => Some(metadata),
                Ok(Err(SftpErrorInner::Status(status)))
                    if status.status_code == russh_sftp::protocol::StatusCode::NoSuchFile =>
                {
                    None
                }
                Ok(Err(SftpErrorInner::Timeout)) | Err(_) => {
                    return Err(sftp_timeout_error("stat", &canonical_path));
                }
                Ok(Err(error)) => return Err(self.map_sftp_error(error, &canonical_path)),
            };
            let suffix = uuid::Uuid::new_v4().simple().to_string();
            let swap_path = format!("{canonical_path}.oxideterm-{suffix}.tmp");
            let backup_path = format!("{canonical_path}.oxideterm-{suffix}.bak");

            self.write_swap(&swap_path, content).await?;
            if config_replacement {
                let written = Zeroizing::new(self.read_file_limited(&swap_path, content.len().saturating_add(1)).await?);
                if written.as_slice() != content {
                    let _ = self.sftp.remove_file(&swap_path).await;
                    return Err(SftpError::WriteError(format!(
                        "Remote configuration verification failed for {canonical_path}"
                    )));
                }
            }
            if let Some(metadata) = metadata.as_ref()
                && let Err(error) = self
                    .preserve_staged_metadata(&swap_path, &canonical_path, metadata, config_replacement)
                    .await
            {
                let _ = self.sftp.remove_file(&swap_path).await;
                return Err(error);
            }
            if let Some(expected) = expected_version {
                let current = self.file_content_version(&canonical_path).await;
                if current.as_deref().ok() != Some(expected) {
                    let _ = self.sftp.remove_file(&swap_path).await;
                    return match current {
                        Err(error) if !matches!(error, SftpError::FileNotFound(_)) => Err(error),
                        _ => Err(SftpError::Conflict(canonical_path)),
                    };
                }
            }
            match self.sftp.posix_rename(&swap_path, &canonical_path).await {
                Ok(true) => return Ok(WriteContentResult {
                    atomic_write: true,
                    backup_path: None,
                    version: content_version(content),
                }),
                Ok(false) => {},
                Err(error) => {
                    let _ = self.sftp.remove_file(&swap_path).await;
                    return Err(self.map_sftp_error(error, &canonical_path));
                }
            }
            if metadata.is_some() {
                if let Err(error) = self.sftp.rename(&canonical_path, &backup_path).await {
                    let _ = self.sftp.remove_file(&swap_path).await;
                    return Err(self.map_sftp_error(error, &canonical_path));
                }
            }

            if let Err(error) = self.sftp.rename(&swap_path, &canonical_path).await {
                let rollback_error = if metadata.is_some() {
                    self.sftp
                        .rename(&backup_path, &canonical_path)
                        .await
                        .err()
                } else {
                    None
                };
                let _ = self.sftp.remove_file(&swap_path).await;
                if let Some(rollback_error) = rollback_error {
                    return Err(SftpError::WriteError(format!(
                        "Failed to replace {canonical_path}: {error}; rollback failed: {rollback_error}. The original file remains at {backup_path}"
                    )));
                }
                return Err(SftpError::WriteError(format!(
                    "Failed to replace {canonical_path}: {error}"
                )));
            }
            // A v3 rename cannot atomically replace an existing target. Retain
            // the original under a unique name even after a successful fallback.
            Ok(WriteContentResult {
                atomic_write: false,
                backup_path: metadata.is_some().then_some(backup_path),
                version: content_version(content),
            })
        }
        .await;
        audit.result(&audit_result);
        audit_result
    }

    pub async fn file_content_version(&self, path: &str) -> Result<String, SftpError> {
        let mut file = self
            .sftp
            .open(path)
            .await
            .map_err(|error| self.map_sftp_error(error, path))?;
        let mut buffer = Zeroizing::new(vec![0; constants::STREAMING_PREVIEW_CHUNK_SIZE]);
        let mut digest = Sha256::new();
        loop {
            let length = file.read(&mut buffer).await.map_err(SftpError::IoError)?;
            if length == 0 {
                break;
            }
            digest.update(&buffer[..length]);
        }
        Ok(format!("sftp-sha256:{:x}", digest.finalize()))
    }

    async fn preserve_staged_metadata(
        &self,
        swap_path: &str,
        canonical_path: &str,
        metadata: &FileAttributes,
        config_replacement: bool,
    ) -> Result<(), SftpError> {
        use russh_sftp::protocol::StatusCode;

        // Apply ownership before permissions because POSIX chown can clear
        // setuid/setgid bits on the staged file.
        if metadata.uid.zip(metadata.gid).is_some() {
            let ownership = FileAttributes {
                uid: metadata.uid,
                gid: metadata.gid,
                ..FileAttributes::empty()
            };
            match tokio::time::timeout(
                self.request_timeout,
                self.sftp.set_metadata(swap_path, ownership),
            )
            .await
            {
                Ok(Ok(())) => {}
                Ok(Err(SftpErrorInner::Timeout)) | Err(_) => {
                    return Err(sftp_timeout_error("setstat", canonical_path));
                }
                Ok(Err(SftpErrorInner::Status(status)))
                    if !config_replacement
                        && matches!(
                            status.status_code,
                            StatusCode::OpUnsupported | StatusCode::PermissionDenied
                        ) =>
                {
                    // Non-root users editing another owner's writable file or
                    // servers without chown support degrade to permissions only.
                    debug!(
                        "Skipping uid/gid preservation for {canonical_path}: {}",
                        status.status_code
                    );
                }
                Ok(Err(error)) => {
                    return Err(SftpError::WriteError(format!(
                        "Failed to preserve metadata for {canonical_path}: {error}"
                    )));
                }
            }
        }

        if metadata.permissions.is_some() {
            let permissions = FileAttributes {
                permissions: metadata.permissions,
                ..FileAttributes::empty()
            };
            match tokio::time::timeout(
                self.request_timeout,
                self.sftp.set_metadata(swap_path, permissions),
            )
            .await
            {
                Ok(Ok(())) => {}
                Ok(Err(SftpErrorInner::Timeout)) | Err(_) => {
                    return Err(sftp_timeout_error("setstat", canonical_path));
                }
                Ok(Err(SftpErrorInner::Status(status)))
                    if !config_replacement && status.status_code == StatusCode::OpUnsupported => {}
                Ok(Err(error)) => {
                    return Err(SftpError::WriteError(format!(
                        "Failed to preserve metadata for {canonical_path}: {error}"
                    )));
                }
            }
        }
        Ok(())
    }
}

async fn open_russh_sftp_session(
    channel_factory: &SftpChannelFactory,
    timeout: std::time::Duration,
) -> Result<RusshSftpSession, SftpError> {
    let channel = tokio::time::timeout(timeout, channel_factory())
        .await
        .map_err(|_| sftp_timeout_error("channel open", "sftp"))??;
    tokio::time::timeout(timeout, channel.request_subsystem(true, "sftp"))
        .await
        .map_err(|_| sftp_timeout_error("subsystem request", "sftp"))?
        .map_err(|error| {
            SftpError::SubsystemNotAvailable(format!("Failed to request SFTP subsystem: {error}"))
        })?;
    let (reader, writer) = channel.into_stream().into_split();
    let config = russh_sftp::client::Config {
        request_timeout_secs: timeout.as_secs().max(1),
        // The live SFTP session owns this shared budget from queue admission
        // through acknowledgement, matching the existing upload in-flight cap.
        max_outbound_inflight_bytes: SFTP_SINGLE_FILE_MAX_INFLIGHT_BYTES,
        ..Default::default()
    };
    match tokio::time::timeout(
        timeout,
        RusshSftpSession::new_owned_with_config(reader, RusshOwnedSftpWriter(writer), config),
    )
    .await
    {
        Ok(Ok(session)) => Ok(session),
        Ok(Err(SftpErrorInner::Timeout)) | Err(_) => {
            Err(sftp_timeout_error("session init", "sftp"))
        }
        Ok(Err(error)) => Err(SftpError::SubsystemNotAvailable(error.to_string())),
    }
}

struct RusshOwnedSftpWriter(russh::ChannelStreamWriter<russh::client::Msg>);

impl russh_sftp::client::OwnedSftpWriter for RusshOwnedSftpWriter {
    async fn write_owned(&mut self, data: bytes::Bytes) -> std::io::Result<()> {
        self.0.write_bytes(data).await
    }

    async fn shutdown(&mut self) -> std::io::Result<()> {
        self.0.shutdown().await
    }
}
