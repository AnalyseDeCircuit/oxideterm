use crate::text::decode_file;
use oxideterm_ide_core::{SearchPaths, TextFileFormat};
impl NodeAgentIdeFileSystem {
    pub fn new(router: NodeRouter, mode: NodeAgentMode) -> Self {
        Self {
            binding: None,
            access: RemoteAccess::Automatic,
            scope: None,
            sftp: NodeSftpIdeFileSystem::new(router.clone()),
            router,
            registry: Arc::default(),
            ide_sessions: Arc::default(),
            owner_id: NEXT_IDE_OWNER_ID.fetch_add(1, Ordering::Relaxed),
            mode,
            agent_statuses: Arc::default(),
            latest_agent_status: Arc::default(),
            watch_subscriptions: Arc::default(),
            watch_lifecycle_locks: Arc::default(),
            deploy_lock: Arc::new(Mutex::new(())),
        }
    }

    /// Pickers observe the foreground route without attaching another consumer.
    pub fn ide_connection(&self, node: &str) -> Option<SshConnectionHandle> {
        let node = NodeId::new(node);
        if !self.router.available_node_ssh_tools(&node)?.ide {
            return None;
        }
        let handle = self.router.resolve_connection_now(&node).ok()?.handle;
        handle.allows_additional_channels().then_some(handle)
    }

    /// Creates a stable client scope that shares backend connections while
    /// owning independent node sessions and watch subscriptions.
    pub fn scoped_owner(&self) -> Self {
        let owner_id = NEXT_IDE_OWNER_ID.fetch_add(1, Ordering::Relaxed);
        Self {
            binding: self.binding.clone(),
            access: self.access,
            scope: self.scope.as_ref().map(|scope| scope.scoped(owner_id)),
            router: self.router.clone(),
            sftp: self.sftp.clone(),
            registry: self.registry.clone(),
            ide_sessions: self.ide_sessions.clone(),
            owner_id,
            mode: self.mode,
            agent_statuses: self.agent_statuses.clone(),
            latest_agent_status: self.latest_agent_status.clone(),
            watch_subscriptions: self.watch_subscriptions.clone(),
            watch_lifecycle_locks: self.watch_lifecycle_locks.clone(),
            deploy_lock: self.deploy_lock.clone(),
        }
    }

    pub fn set_mode(&mut self, mode: NodeAgentMode) {
        if self.access != RemoteAccess::Automatic { return; }
        self.mode = mode;
        if mode == NodeAgentMode::Disabled {
            self.agent_statuses.clear();
            self.latest_agent_status.clear();
        }
    }

    pub fn status(&self) -> AgentStatus {
        self.status_for_node(None)
    }

    pub fn status_for_node(&self, node_id: Option<&str>) -> AgentStatus {
        if let Some(binding) = &self.binding {
            return binding.session.status();
        }
        let Some(node_id) = node_id else {
            return AgentStatus::SftpFallback;
        };
        let Some(key) = self.latest_agent_status.get(node_id) else {
            return AgentStatus::SftpFallback;
        };
        self.agent_statuses
            .get(key.value())
            .map(|status| status.value().clone())
            .unwrap_or(AgentStatus::SftpFallback)
    }

    pub async fn deploy_agent_for_node(&self, node_id: impl Into<String>) -> AgentStatus {
        if let Some(binding) = &self.binding {
            return binding.session.status();
        }
        let node_id = NodeId::new(node_id.into());
        let _ = self.ensure_ide_session_for_node(&node_id).await;
        self.ensure_agent(&node_id).await
    }

    pub async fn refresh_agent_status(&self, node_id: impl Into<String>) -> AgentStatus {
        if let Some(binding) = &self.binding {
            return binding.session.status();
        }
        let node_id = NodeId::new(node_id.into());
        if self.mode == NodeAgentMode::Disabled {
            self.set_status_for_node(&node_id, None, AgentStatus::SftpFallback);
            return AgentStatus::SftpFallback;
        }

        let _ = self.ensure_ide_session_for_node(&node_id).await;
        let status = match self.probe_agent_status(&node_id).await {
            Ok(status) => status,
            Err(error) => AgentStatus::Failed {
                reason: error.to_string(),
            },
        };
        self.set_status_for_node(&node_id, None, status.clone());
        status
    }

    pub async fn remove_agent_for_node(
        &self,
        node_id: impl Into<String>,
    ) -> Result<(), IdeFileError> {
        if self.binding.is_some() {
            return Err(IdeFileError::new(
                IdeFileErrorKind::Unsupported,
                "Backend does not support agent installation management",
            ));
        }
        let node_id = NodeId::new(node_id.into());
        let _guard = self.deploy_lock.lock().await;
        self.ensure_ide_session_for_node(&node_id).await?;
        let resolved = self
            .acquire_ide_connection(&node_id)
            .await
            .map_err(crate::node_sftp::map_route_error)?;
        self.registry.remove(&resolved.connection_id).await;
        let remote_path = remote_agent_remove_path(&resolved.handle)
            .await
            .map_err(ide_error_from_agent_error)?;
        resolved
            .handle
            .run_command(
                &format!("rm -f -- {}", shell_path_arg(&remote_path)),
                Duration::from_secs(15),
                2048,
            )
            .await
            .map_err(|error| ide_error_from_agent_message(error.to_string()))?;
        self.set_status_for_node(&node_id, Some(&resolved.connection_id), AgentStatus::SftpFallback);
        Ok(())
    }

    pub async fn node_agent_read_file(
        &self,
        node_id: impl Into<String>,
        path: impl Into<String>,
    ) -> Result<ReadFileResult, NodeAgentRpcError> {
        let node_id = NodeId::new(node_id.into());
        let path = path.into();
        let session = self.node_agent_rpc_session(&node_id).await?;
        session
            .read_file(&path)
            .await
            .map_err(node_agent_rpc_error_from_agent)
    }

    pub async fn node_agent_write_file(
        &self,
        node_id: impl Into<String>,
        path: impl Into<String>,
        content: impl Into<String>,
        expect_hash: Option<&str>,
    ) -> Result<WriteFileResult, NodeAgentRpcError> {
        let node_id = NodeId::new(node_id.into());
        let path = path.into();
        let content = content.into();
        let session = self.node_agent_rpc_session(&node_id).await?;
        session
            .write_file(&path, &content, expect_hash)
            .await
            .map_err(node_agent_rpc_error_from_agent)
    }

    pub async fn node_agent_symbol_index(
        &self,
        node_id: impl Into<String>,
        path: impl Into<String>,
        max_files: Option<u32>,
    ) -> Result<SymbolIndexResult, NodeAgentRpcError> {
        let node_id = NodeId::new(node_id.into());
        let path = path.into();
        let session = self.node_agent_rpc_session(&node_id).await?;
        session
            .symbol_index(&path, max_files)
            .await
            .map_err(node_agent_rpc_error_from_agent)
    }

    pub async fn node_agent_symbol_complete(
        &self,
        node_id: impl Into<String>,
        path: impl Into<String>,
        prefix: impl Into<String>,
        limit: Option<u32>,
    ) -> Result<Vec<SymbolInfo>, NodeAgentRpcError> {
        let node_id = NodeId::new(node_id.into());
        let path = path.into();
        let prefix = prefix.into();
        let session = self.node_agent_rpc_session(&node_id).await?;
        session
            .symbol_complete(&path, &prefix, limit)
            .await
            .map_err(node_agent_rpc_error_from_agent)
    }

    pub async fn node_agent_symbol_definitions(
        &self,
        node_id: impl Into<String>,
        path: impl Into<String>,
        name: impl Into<String>,
    ) -> Result<Vec<SymbolInfo>, NodeAgentRpcError> {
        let node_id = NodeId::new(node_id.into());
        let path = path.into();
        let name = name.into();
        let session = self.node_agent_rpc_session(&node_id).await?;
        session
            .symbol_definitions(&path, &name)
            .await
            .map_err(node_agent_rpc_error_from_agent)
    }

    pub async fn open_project(
        &self,
        node_id: impl Into<String>,
        path: impl Into<String>,
    ) -> Result<IdeProjectInfo, IdeFileError> {
        let node_id = node_id.into();
        let path = path.into();

        let context = oxideterm_audit::AuditContext::current_request()
            .and_then(|_| self.file_audit_context(&NodeId::new(node_id.clone())));
        let audit = oxideterm_audit::AuditOperation::in_context(
            context.as_ref(),
            oxideterm_audit::AuditCategory::File,
            "project_open",
            Some(&path),
        );
        let result = async {
            if self.binding.is_some() {
                let session = self.bound_session(&node_id).await?;
                return serde_json::from_value(
                    session
                        .transport
                        .call("fs/project", serde_json::json!({"path": path}))
                        .await
                        .map_err(ide_error_from_agent_error)?,
                )
                .map_err(|_| IdeFileError::new(IdeFileErrorKind::Other, "Invalid project response"));
            }
        self.ensure_ide_session_for_node(&NodeId::new(node_id.clone()))
            .await?;
        if self.access != RemoteAccess::Sftp && self.mode == NodeAgentMode::Enabled {
            let _ = self.ensure_agent(&NodeId::new(node_id.clone())).await;
        } else {
            self.set_status_for_node(&NodeId::new(node_id.clone()), None, AgentStatus::SftpFallback);
        }
        self.sftp.open_project(node_id, path).await
        }.await;
        audit.result(&result);
        result
    }

    pub async fn check_file(
        &self,
        node_id: impl Into<String>,
        path: impl Into<String>,
    ) -> Result<oxideterm_ide_core::IdeFileCheck, IdeFileError> {
        let node_id = node_id.into();
        let path = path.into();
        if self.binding.is_some() {
            let stat = self.rpc_stat(&node_id, &path).await?;
            let size = stat.size.unwrap_or(0);
            return Ok(if stat.file_type.as_deref() == Some("directory") {
                oxideterm_ide_core::IdeFileCheck::NotEditable {
                    reason: "Is a directory".into(),
                }
            } else if size > oxideterm_ide_core::MAX_EDITABLE_FILE_SIZE {
                oxideterm_ide_core::IdeFileCheck::TooLarge {
                    size,
                    limit: oxideterm_ide_core::MAX_EDITABLE_FILE_SIZE,
                }
            } else {
                oxideterm_ide_core::IdeFileCheck::Editable {
                    size,
                    mtime: stat.mtime.unwrap_or(0),
                }
            });
        }
        self.ensure_ide_session_for_node(&NodeId::new(node_id.clone())).await?;
        self.sftp.check_file(node_id, path).await
    }

    pub async fn batch_stat(
        &self,
        node_id: impl Into<String>,
        paths: Vec<String>,
    ) -> Result<Vec<Option<IdePathStat>>, IdeFileError> {
        let node_id = node_id.into();
        self.ensure_ide_session_for_node(&NodeId::new(node_id.clone()))
            .await?;
        if self.binding.is_some() {
            let session = self.bound_session(&node_id).await?;
            let mut result = Vec::new();
            for path in paths {
                let stat = session
                    .stat(&path)
                    .await
                    .map_err(ide_error_from_agent_error)?;
                result.push(if stat.exists {
                    Some(IdePathStat {
                        is_dir: stat.file_type.as_deref() == Some("directory"),
                        size: stat.size.unwrap_or(0),
                        mtime: stat.mtime.unwrap_or(0),
                    })
                } else {
                    None
                });
            }
            return Ok(result);
        }
        self.sftp.batch_stat(node_id, paths).await
    }

    pub async fn watch_directory(
        &self,
        node_id: impl Into<String>,
        path: impl Into<String>,
        ignore: Vec<String>,
    ) -> Result<Option<IdeWatchSubscription>, IdeFileError> {
        if !self.supports_watching() {
            return Ok(None);
        }
        if self.mode == NodeAgentMode::Disabled {
            return Ok(None);
        }
        let node_id = NodeId::new(node_id.into());
        let path = path.into();
        let watch_key = IdeWatchKey::new(node_id.0.clone(), normalize_agent_watch_path(&path));
        let lifecycle_lock = self.watch_lifecycle_lock(&watch_key);
        let _lifecycle_guard = lifecycle_lock.lock().await;
        let owned_watch_key = self.owned_watch_key(watch_key.clone());
        let ide_session = self.ide_session_for_node(&node_id);
        let resolved = ide_session
            .acquire_connection()
            .await
            .map_err(crate::node_sftp::map_route_error)?;
        let Some(session) = self.registry.get(&resolved.connection_id) else {
            return Ok(None);
        };
        if !session.is_alive() {
            self.registry.remove_without_shutdown(&resolved.connection_id);
            self.set_status_for_node(
                &node_id,
                Some(&resolved.connection_id),
                AgentStatus::SftpFallback,
            );
            return Ok(None);
        }

        if let Some(shared) = self
            .watch_subscriptions
            .iter()
            .find(|entry| {
                entry.key().watch == watch_key
                    && entry.value().connection_id == resolved.connection_id
            })
            .map(|entry| entry.value().clone())
        {
            let previous = self
                .watch_subscriptions
                .insert(owned_watch_key, shared.clone());
            if let Some(previous) = previous
                && !Arc::ptr_eq(&previous, &shared)
                && !self
                    .watch_subscriptions
                    .iter()
                    .any(|entry| Arc::ptr_eq(entry.value(), &previous))
            {
                previous.shutdown().await;
            }
            return Ok(Some(IdeWatchSubscription {
                rx: shared.events_tx.subscribe(),
            }));
        }

        session
            .watch_start(&path, ignore)
            .await
            .map_err(ide_error_from_agent_error)?;
        let session_key = self.session_key(&node_id.0);
        let Some(current_session) = self.ide_sessions.get(&session_key) else {
            // The surface can be released while watch/start is in flight.
            // Compensate remotely, but never publish a dispatcher for the
            // invalidated session or acquire a replacement connection.
            let _ = session.watch_stop(&path).await;
            return Ok(None);
        };
        if !Arc::ptr_eq(current_session.value(), &ide_session) {
            drop(current_session);
            let _ = session.watch_stop(&path).await;
            return Ok(None);
        }
        let shared = Arc::new(IdeWatchShared::new(resolved.connection_id.clone()));
        shared.start_dispatcher(watch_key, session.subscribe_watch_events());
        let previous = self
            .watch_subscriptions
            .insert(owned_watch_key, shared.clone());
        // Keep the session map read guard through publication. A concurrent
        // release removes the session afterward and then cancels this watch.
        drop(current_session);
        if let Some(previous) = previous
            && !self
                .watch_subscriptions
                .iter()
                .any(|entry| Arc::ptr_eq(entry.value(), &previous))
        {
            previous.shutdown().await;
        }
        Ok(Some(IdeWatchSubscription {
            rx: shared.events_tx.subscribe(),
        }))
    }

    pub async fn stop_watch_directory(
        &self,
        node_id: impl Into<String>,
        path: impl Into<String>,
    ) -> Result<(), IdeFileError> {
        let node_id = node_id.into();
        let path = path.into();
        let watch_key = IdeWatchKey::new(&node_id, normalize_agent_watch_path(&path));
        let lifecycle_lock = self.watch_lifecycle_lock(&watch_key);
        let _lifecycle_guard = lifecycle_lock.lock().await;
        let owned_watch_key = self.owned_watch_key(watch_key.clone());
        let Some((_, shared)) = self.watch_subscriptions.remove(&owned_watch_key) else {
            return Ok(());
        };
        let shared_by_other_owner = self
            .watch_subscriptions
            .iter()
            .any(|entry| Arc::ptr_eq(entry.value(), &shared));
        if shared_by_other_owner {
            return Ok(());
        }
        shared.shutdown().await;
        // Tauri's IDE cleanup invalidates an existing agent/watch owner; it
        // never opens a fresh node route just to unsubscribe. Keep this path
        // cleanup-only so closing a tab or disconnecting a subtree cannot
        // revive an IDE consumer after the user intentionally tore it down.
        let Some(session) = self.registry.get(&shared.connection_id) else {
            return Ok(());
        };
        session
            .watch_stop(&path)
            .await
            .map_err(ide_error_from_agent_error)
    }

    pub async fn delete_item(
        &self,
        node_id: impl Into<String>,
        path: impl Into<String>,
        recursive: bool,
    ) -> Result<(), IdeFileError> {
        let node_id = node_id.into();
        let path = path.into();
        let node_id_ref = NodeId::new(node_id.clone());
        self.ensure_ide_session_for_node(&node_id_ref).await?;
        if let Some(session) = self.agent_session(&node_id_ref).await? {
            match session.remove_item(&path, recursive).await {
                Ok(()) => return Ok(()),
                Err(error)
                    if self.binding.is_none() && should_fallback_from_agent_fs_management(&error) =>
                {
                    warn!(
                        "[ide-agent] delete via agent failed ({}), falling back to SFTP",
                        agent_error_log_label(&error)
                    );
                    self.set_status_for_node(&node_id_ref, None, AgentStatus::SftpFallback);
                }
                Err(error) => return Err(ide_error_from_agent_error(error)),
            }
        }
        self.sftp.delete_item(node_id, path, recursive).await
    }

    pub async fn create_file(
        &self,
        node_id: impl Into<String>,
        path: impl Into<String>,
    ) -> Result<SavedFileVersion, IdeFileError> {
        let node_id = node_id.into();
        let path = path.into();
        if self.binding.is_some() {
            let session = self.bound_session(&node_id).await?;
            let value = session.transport.call(
                "fs/createFile",
                serde_json::json!({"path": path, "content": "", "encoding": "base64"}),
            ).await.map_err(ide_error_from_agent_error)?;
            let result = serde_json::from_value(value)
                .map_err(|_| IdeFileError::new(IdeFileErrorKind::Other, "Invalid create response"))?;
            return Ok(version_from_agent_write(&result));
        }
        self.sftp.create_file(node_id, path).await
    }

    pub async fn create_folder(
        &self,
        node_id: impl Into<String>,
        path: impl Into<String>,
    ) -> Result<(), IdeFileError> {
        let node_id = node_id.into();
        let path = path.into();
        let node_id_ref = NodeId::new(node_id.clone());
        self.ensure_ide_session_for_node(&node_id_ref).await?;
        if let Some(session) = self.agent_session(&node_id_ref).await? {
            match session.create_folder(&path).await {
                Ok(()) => return Ok(()),
                Err(error)
                    if self.binding.is_none() && should_fallback_from_agent_fs_management(&error) =>
                {
                    warn!(
                        "[ide-agent] mkdir via agent failed ({}), falling back to SFTP",
                        agent_error_log_label(&error)
                    );
                    self.set_status_for_node(&node_id_ref, None, AgentStatus::SftpFallback);
                }
                Err(error) => return Err(ide_error_from_agent_error(error)),
            }
        }
        self.sftp.create_folder(node_id, path).await
    }

    pub async fn rename_item(
        &self,
        node_id: impl Into<String>,
        old_path: impl Into<String>,
        new_path: impl Into<String>,
    ) -> Result<(), IdeFileError> {
        let node_id = node_id.into();
        let old_path = old_path.into();
        let new_path = new_path.into();
        let node_id_ref = NodeId::new(node_id.clone());
        self.ensure_ide_session_for_node(&node_id_ref).await?;
        if let Some(session) = self.agent_session(&node_id_ref).await? {
            match session.rename_item(&old_path, &new_path).await {
                Ok(()) => return Ok(()),
                Err(error)
                    if self.binding.is_none() && should_fallback_from_agent_fs_management(&error) =>
                {
                    warn!(
                        "[ide-agent] rename via agent failed ({}), falling back to SFTP",
                        agent_error_log_label(&error)
                    );
                    self.set_status_for_node(&node_id_ref, None, AgentStatus::SftpFallback);
                }
                Err(error) => return Err(ide_error_from_agent_error(error)),
            }
        }
        self.sftp.rename_item(node_id, old_path, new_path).await
    }

    pub async fn copy_item(
        &self,
        node_id: impl Into<String>,
        source_path: impl Into<String>,
        target_path: impl Into<String>,
    ) -> Result<(), IdeFileError> {
        let node_id = node_id.into();
        let source_path = source_path.into();
        let target_path = target_path.into();
        let node_id_ref = NodeId::new(node_id.clone());
        self.ensure_ide_session_for_node(&node_id_ref).await?;
        if let Some(session) = self.agent_session(&node_id_ref).await? {
            match session.copy_item(&source_path, &target_path).await {
                Ok(()) => return Ok(()),
                Err(error)
                    if self.binding.is_none() && should_fallback_from_agent_fs_management(&error) =>
                {
                    warn!(
                        "[ide-agent] copy via agent failed ({}), falling back to SFTP",
                        agent_error_log_label(&error)
                    );
                    self.set_status_for_node(&node_id_ref, None, AgentStatus::SftpFallback);
                }
                Err(error) => return Err(ide_error_from_agent_error(error)),
            }
        }
        self.sftp.copy_item(node_id, source_path, target_path).await
    }

    pub async fn grep_project(
        &self,
        node_id: impl Into<String>,
        pattern: impl Into<String>,
        root_path: impl Into<String>,
        case_sensitive: bool,
        max_results: u32,
    ) -> Result<Vec<IdeSearchMatch>, IdeFileError> {
        let pattern = pattern.into();
        let root_path = root_path.into();
        self.search_project(
            node_id,
            IdeSearchQuery {
                pattern,
                root_path,
                case_sensitive,
                regex: false,
                include_globs: oxideterm_ide_core::tauri_project_search_include_globs(),
                exclude_globs: Vec::new(),
                include_hidden: false,
                max_results,
                stale_token: 0,
            },
        )
        .await
    }

    pub async fn search_project(
        &self,
        node_id: impl Into<String>,
        query: IdeSearchQuery,
    ) -> Result<Vec<IdeSearchMatch>, IdeFileError> {
        let node_id = NodeId::new(node_id.into());

        let context = oxideterm_audit::AuditContext::current_request()
            .and_then(|_| self.file_audit_context(&node_id));
        let mut audit = oxideterm_audit::AuditOperation::in_context(
            context.as_ref(),
            oxideterm_audit::AuditCategory::File,
            "file_search",
            Some(&format!("root={}; max_results={}", query.root_path, query.max_results)),
        );
        let paths = SearchPaths::new(&query)?;
        let mut result = async {
        self.ensure_ide_session_for_node(&node_id).await?;
        if let Some(session) = self.agent_session(&node_id).await? {
            match session
                .grep(
                    &if query.regex { query.pattern.clone() } else { regex::escape(&query.pattern) },
                    &query.root_path,
                    query.case_sensitive,
                    query.max_results,
                    query.include_hidden,
                    &paths,
                )
                .await
            {
                Ok(matches) => {
                    let matcher = query.text_matcher()?;
                    return Ok(matches.into_iter().filter_map(|hit| {
                        let found = matcher.find_at(&hit.text, hit.column.saturating_sub(1) as usize)?;
                        Some(IdeSearchMatch::from_line(&hit.path, hit.line, &hit.text, found.range()))
                    }).collect());
                }
                Err(error) => self.handle_file_rpc_error(&node_id, error, "grep via agent failed; falling back to exec grep")?,
            }
        }

        if self.access == RemoteAccess::Sftp {
            return self.search_sftp(&node_id, &query, &paths).await;
        }
        self.grep_project_via_exec(&node_id, &query)
            .await
        }.await;
        if let Ok(matches) = &mut result {
            matches.retain(|hit| paths.allows(&hit.path));
            audit.summary(&format!("root={}; matches={}", query.root_path, matches.len()));
        }
        audit.result(&result);
        result
    }

    async fn grep_project_via_exec(
        &self,
        node_id: &NodeId,
        query: &IdeSearchQuery,
    ) -> Result<Vec<IdeSearchMatch>, IdeFileError> {
        if query.pattern.len() > 8192 {
            return Err(IdeFileError::new(
                IdeFileErrorKind::Unsupported,
                "Search query too long",
            ));
        }
        if query.regex {
            return Err(IdeFileError::new(
                IdeFileErrorKind::Unsupported,
                "Regex project search requires the remote agent",
            ));
        }
        let resolved = self
            .acquire_ide_connection(node_id)
            .await
            .map_err(crate::node_sftp::map_route_error)?;
        let case_flag = if query.case_sensitive { "" } else { "-i" };
        let include_patterns = grep_include_patterns(&query.include_globs);
        let command = format!(
            "cd {} && grep -rnIF --exclude-dir=.git {case_flag} {} --color=never -e '{}' -- . 2>/dev/null | head -{}",
            shell_cd_arg(&query.root_path),
            include_patterns,
            shell_single_quote(&query.pattern),
            query.max_results
        );
        let output = resolved
            .handle
            .run_command(&command, Duration::from_secs(30), 256 * 1024)
            .await
            .map_err(|error| ide_error_from_agent_message(error.to_string()))?;
        Ok(parse_grep_output(&output, &query.text_matcher()?))
    }

    pub fn release_ide_session_for_node(&self, node_id: &str) {
        if let Some(binding) = &self.binding {
            if binding.id != node_id { return; }
            if binding.owner_id == self.owner_id && binding.owns_transport {
                binding.session.transport.alive.store(false, Ordering::Release);
                let _ = binding.session.transport.shutdown_tx.try_send(());
            }
            if binding.terminal { return; }
        }
        // Each IDE surface releases only the node consumer that it owns.
        if let Some((_, session)) = self.ide_sessions.remove(&self.session_key(node_id)) {
            session.close();
        }
        // Remove dispatchers after invalidating the session. In-flight
        // watch/start publication holds a session-map guard, so this ordering
        // guarantees the final cancellation observes any late insertion.
        self.cancel_watch_dispatchers_for_node(node_id);
    }

    pub fn close_all_ide_sessions(&self) {
        if let Some(binding) = &self.binding {
            self.release_ide_session_for_node(&binding.id);
            return;
        }
        if let Some(scope) = &self.scope {
            self.release_ide_session_for_node(scope.node_id());
            return;
        }
        // Full teardown belongs to the shared file-system owner, not one surface.
        // DashMap iteration holds shard read locks, so finish collecting keys
        // before remove acquires write locks for the same shards.
        let session_keys = self
            .ide_sessions
            .iter()
            .map(|entry| entry.key().clone())
            .collect::<Vec<_>>();
        let sessions = session_keys
            .into_iter()
            .filter_map(|session_key| {
                self.ide_sessions
                    .remove(&session_key)
                    .map(|(_, session)| session)
            })
            .collect::<Vec<_>>();
        for session in sessions {
            session.close();
        }
        self.cancel_all_watch_dispatchers();
    }

    pub fn release_ide_consumer(&self, node_id: &str) {
        self.release_ide_session_for_node(node_id);
    }

    pub fn release_all_ide_consumers(&self) {
        self.close_all_ide_sessions();
    }

    fn cancel_watch_dispatchers_for_node(&self, node_id: &str) {
        let watch_keys = self
            .watch_subscriptions
            .iter()
            .filter(|entry| {
                entry.key().owner_id == self.owner_id && entry.key().watch.node_id == node_id
            })
            .map(|entry| entry.key().clone())
            .collect::<Vec<_>>();
        for watch_key in watch_keys {
            if let Some((_, shared)) = self.watch_subscriptions.remove(&watch_key) {
                let shared_by_other_owner = self
                    .watch_subscriptions
                    .iter()
                    .any(|entry| Arc::ptr_eq(entry.value(), &shared));
                if !shared_by_other_owner {
                    shared.cancel_now();
                }
            }
        }
    }

    fn cancel_all_watch_dispatchers(&self) {
        let watch_keys = self
            .watch_subscriptions
            .iter()
            .map(|entry| entry.key().clone())
            .collect::<Vec<_>>();
        for watch_key in watch_keys {
            if let Some((_, shared)) = self.watch_subscriptions.remove(&watch_key) {
                shared.cancel_now();
            }
        }
    }

    fn session_key(&self, node_id: &str) -> IdeSessionKey {
        IdeSessionKey {
            owner_id: self.owner_id,
            node_id: node_id.to_string(),
        }
    }

    fn owned_watch_key(&self, watch: IdeWatchKey) -> IdeOwnedWatchKey {
        IdeOwnedWatchKey {
            owner_id: self.owner_id,
            watch,
        }
    }

    fn watch_lifecycle_lock(&self, watch_key: &IdeWatchKey) -> Arc<Mutex<()>> {
        self.watch_lifecycle_locks
            .entry(watch_key.clone())
            .or_insert_with(|| Arc::new(Mutex::new(())))
            .clone()
    }

    async fn ensure_ide_session_for_node(&self, node_id: &NodeId) -> Result<(), IdeFileError> {
        if self.binding.is_some() {
            return self.bound_session(&node_id.0).await.map(|_| ());
        }
        self.acquire_ide_connection(node_id)
            .await
            .map(|_| ())
            .map_err(crate::node_sftp::map_route_error)
    }

    async fn acquire_ide_connection(
        &self,
        node_id: &NodeId,
    ) -> Result<ResolvedConnection, RouteError> {
        crate::node_sftp::check_node_ide_policy(&self.router, node_id)?;
        if let Some(scope) = &self.scope {
            return scope.acquire(node_id).await;
        }
        let session = self.ide_session_for_node(node_id);
        session.acquire_connection().await
    }

    async fn node_agent_rpc_session(
        &self,
        node_id: &NodeId,
    ) -> Result<Arc<AgentSession>, NodeAgentRpcError> {
        if !self.supports_symbols() {
            return Err(NodeAgentRpcError::Unavailable("Backend does not provide agent RPC".into()));
        }
        if self.binding.is_some() {
            return self.bound_session(&node_id.0).await.map_err(|_| {
                NodeAgentRpcError::Unavailable("Remote IDE session is unavailable".into())
            });
        }
        if self.mode == NodeAgentMode::Disabled {
            self.set_status_for_node(node_id, None, AgentStatus::SftpFallback);
            return Err(NodeAgentRpcError::Unavailable(
                "Agent deployment is disabled".to_string(),
            ));
        }
        if self.mode == NodeAgentMode::Enabled {
            let status = self.ensure_agent(node_id).await;
            if !status.is_ready() {
                return Err(NodeAgentRpcError::Unavailable(format!(
                    "Agent is not ready: {status:?}"
                )));
            }
        }

        let resolved = self
            .acquire_ide_connection(node_id)
            .await
            .map_err(|error| NodeAgentRpcError::Unavailable(error.to_string()))?;
        let Some(session) = self.registry.get(&resolved.connection_id) else {
            self.set_status_for_node(node_id, Some(&resolved.connection_id), AgentStatus::SftpFallback);
            return Err(NodeAgentRpcError::Unavailable(
                "Agent not deployed".to_string(),
            ));
        };
        if session.is_alive() {
            self.set_status_for_node(node_id, Some(&resolved.connection_id), session.status());
            Ok(session)
        } else {
            self.registry
                .remove_without_shutdown(&resolved.connection_id);
            self.set_status_for_node(
                node_id,
                Some(&resolved.connection_id),
                AgentStatus::SftpFallback,
            );
            Err(NodeAgentRpcError::Unavailable(
                "Agent channel closed".to_string(),
            ))
        }
    }

    fn handle_file_rpc_error(
        &self,
        node_id: &NodeId,
        error: AgentError,
        diagnostic: &str,
    ) -> Result<(), IdeFileError> {
        // Only automatic AI access may change backends after an operation fails.
        if self.binding.is_some() || self.access != RemoteAccess::Automatic {
            return Err(ide_error_from_agent_error(error));
        }
        warn!("[ide-agent] {} ({})", diagnostic, agent_error_log_label(&error));
        self.set_status_for_node(node_id, None, AgentStatus::SftpFallback);
        Ok(())
    }

    async fn agent_session(
        &self,
        node_id: &NodeId,
    ) -> Result<Option<Arc<AgentSession>>, IdeFileError> {
        // An unavailable shell is an error, never permission to resolve the host node.
        if self.binding.is_some() {
            return self.bound_session(&node_id.0).await.map(Some);
        }
        if self.access == RemoteAccess::Sftp || self.mode == NodeAgentMode::Disabled {
            self.set_status_for_node(node_id, None, AgentStatus::SftpFallback);
            return Ok(None);
        }
        if self.mode == NodeAgentMode::Enabled {
            let _ = self.ensure_agent(node_id).await;
        }
        let Ok(resolved) = self.acquire_ide_connection(node_id).await else {
            return Ok(None);
        };
        let Some(session) = self.registry.get(&resolved.connection_id) else {
            return Ok(None);
        };
        if session.is_alive() {
            self.set_status_for_node(node_id, Some(&resolved.connection_id), session.status());
            Ok(Some(session))
        } else {
            self.registry.remove_without_shutdown(&resolved.connection_id);
            self.set_status_for_node(node_id, Some(&resolved.connection_id), AgentStatus::SftpFallback);
            Ok(None)
        }
    }

    async fn ensure_agent(&self, node_id: &NodeId) -> AgentStatus {
        let _guard = self.deploy_lock.lock().await;
        if let Ok(resolved) = self.acquire_ide_connection(node_id).await
            && let Some(session) = self.registry.get(&resolved.connection_id)
        {
            if session.is_alive() {
                let status = session.status();
                self.set_status_for_node(node_id, Some(&resolved.connection_id), status.clone());
                return status;
            }
            self.registry.remove(&resolved.connection_id).await;
        }

        self.set_status_for_node(node_id, None, AgentStatus::Deploying);
        let status = match self.deploy_agent(node_id).await {
            Ok(status) => status,
            Err(error) => AgentStatus::Failed {
                reason: error.to_string(),
            },
        };
        self.set_status_for_node(node_id, None, status.clone());
        status
    }

    async fn deploy_agent(&self, node_id: &NodeId) -> Result<AgentStatus, AgentError> {
        let resolved = self.acquire_ide_connection(node_id).await?;
        let arch = detect_arch(&resolved.handle).await?;
        let remote_path = remote_agent_path();
        let target = arch_to_target(&arch);
        let install_state = probe_remote_install(&resolved.handle, &remote_path).await;

        match target {
            Ok(target) => {
                if !matches!(install_state, RemoteAgentInstallState::Current(_)) {
                    let binary = resolve_agent_binary(target)?;
                    upload_agent(
                        &resolved.handle,
                        &self.router,
                        node_id,
                        &remote_path,
                        &binary,
                    )
                    .await?;
                }
            }
            Err(AgentError::UnsupportedArch(_)) => match install_state {
                RemoteAgentInstallState::Missing => {
                    return Ok(AgentStatus::ManualUploadRequired { arch, remote_path });
                }
                RemoteAgentInstallState::Current(_) => {}
                RemoteAgentInstallState::Incompatible(version) => {
                    return Ok(AgentStatus::ManualUpdateRequired {
                        arch,
                        remote_path,
                        current_agent_version: version.version,
                        current_compatibility_version: version.compatibility_version,
                        expected_compatibility_version: CURRENT_AGENT_COMPATIBILITY_VERSION,
                    });
                }
            },
            Err(error) => {
                return Err(error);
            }
        }

        self.start_exec_agent(node_id, &resolved, None).await
    }

    async fn start_exec_agent(
        &self,
        node_id: &NodeId,
        resolved: &ResolvedConnection,
        expected: Option<AgentUpdate>,
    ) -> Result<AgentStatus, AgentError> {
        let channel =
            resolved.handle.open_exec_channel().await.map_err(|error| {
                AgentError::StartFailed(format!("Channel open failed: {error}"))
            })?;
        let transport = AgentTransport::new(channel, AGENT_REMOTE_PATH)
            .await
            .map_err(|error| AgentError::StartFailed(error.to_string()))?;
        let info = handshake_agent(&transport).await?;
        if expected.is_some_and(|pack| pack.version() != info.version) {
            return Err(AgentError::Handshake("Unexpected agent version".into()));
        }
        let status = AgentStatus::Ready {
            version: info.version.clone(),
            arch: info.arch.clone(),
            pid: info.pid,
        };
        self.registry.register(
            resolved.connection_id.clone(),
            AgentSession::new(transport, info),
        );
        self.set_status_for_node(node_id, Some(&resolved.connection_id), status.clone());
        Ok(status)
    }

    pub async fn update_agent_for_node(
        &self,
        node: String,
        update: AgentUpdate,
    ) -> Result<(), IdeFileError> {
        if self.is_bound() || self.mode == NodeAgentMode::Disabled {
            return Err(IdeFileError::new(
                IdeFileErrorKind::Unsupported,
                "Agent update unavailable",
            ));
        }
        let node = NodeId::new(node);
        let _guard = self.deploy_lock.lock().await;
        let resolved = self
            .acquire_ide_connection(&node)
            .await
            .map_err(crate::node_sftp::map_route_error)?;
        let session = self
            .registry
            .get(&resolved.connection_id)
            .filter(|s| AgentUpdate::for_status(&s.status()) == Some(update))
            .ok_or_else(|| ide_error_from_agent_error(AgentError::ChannelClosed))?;
        let path = remote_agent_path();
        let RemoteAgentInstallState::Current(current) =
            probe_remote_install(&resolved.handle, &path).await
        else {
            return Err(ide_error_from_agent_error(AgentError::ChannelClosed));
        };
        if update.newer_than(&current) {
            update
                .replace_exec_binary(&resolved.handle, &session.info.arch, &current)
                .await
                .map_err(ide_error_from_agent_error)?;
        } else if current != update.version() {
            return Err(ide_error_from_agent_error(AgentError::ChannelClosed));
        }
        // Swap only after handshake. Existing operations keep their Arc and
        // drain on the old channel without disconnecting the shared SSH node.
        let live = self
            .acquire_ide_connection(&node)
            .await
            .map_err(crate::node_sftp::map_route_error)?;
        if live.connection_id != resolved.connection_id {
            return Err(ide_error_from_agent_error(AgentError::ChannelClosed));
        }
        self.start_exec_agent(&node, &resolved, Some(update))
            .await
            .map(drop)
            .map_err(ide_error_from_agent_error)
    }

    async fn probe_agent_status(&self, node_id: &NodeId) -> Result<AgentStatus, AgentError> {
        let resolved = self.acquire_ide_connection(node_id).await?;
        if let Some(session) = self.registry.get(&resolved.connection_id) {
            // Mirrors Tauri's `node_agent_status`: the current connection's
            // agent session is authoritative even when the channel is already
            // closed, so the UI sees a failed agent instead of an install probe
            // result from the same node.
            return Ok(session.status());
        }

        let arch = detect_arch(&resolved.handle).await?;
        let remote_path = remote_agent_path();
        let install_state = probe_remote_install(&resolved.handle, &remote_path).await;
        match arch_to_target(&arch) {
            Ok(_) => Ok(AgentStatus::NotDeployed),
            Err(AgentError::UnsupportedArch(_)) => match install_state {
                RemoteAgentInstallState::Missing => {
                    Ok(AgentStatus::ManualUploadRequired { arch, remote_path })
                }
                RemoteAgentInstallState::Current(_) => Ok(AgentStatus::NotDeployed),
                RemoteAgentInstallState::Incompatible(version) => {
                    Ok(AgentStatus::ManualUpdateRequired {
                        arch,
                        remote_path,
                        current_agent_version: version.version,
                        current_compatibility_version: version.compatibility_version,
                        expected_compatibility_version: CURRENT_AGENT_COMPATIBILITY_VERSION,
                    })
                }
            },
            Err(error) => Err(error),
        }
    }

    fn ide_session_for_node(&self, node_id: &NodeId) -> Arc<IdeRemoteSessionInner> {
        let session_key = self.session_key(&node_id.0);
        self.ide_sessions
            .entry(session_key)
            .or_insert_with(|| {
                Arc::new(IdeRemoteSessionInner::new(
                    node_id.clone(),
                    self.router.clone(),
                ))
            })
            .clone()
    }

    fn set_status_for_node(
        &self,
        node_id: &NodeId,
        connection_id: Option<&str>,
        status: AgentStatus,
    ) {
        let connection_id = connection_id
            .map(ToOwned::to_owned)
            .or_else(|| {
                self.ide_sessions
                    .get(&self.session_key(&node_id.0))
                    .and_then(|session| session.connection_id())
            })
            .unwrap_or_else(|| "<unresolved>".to_string());
        let key = AgentStatusKey {
            node_id: node_id.0.clone(),
            connection_id,
        };
        self.agent_statuses.insert(key.clone(), status);
        self.latest_agent_status.insert(node_id.0.clone(), key);
    }
}

fn should_fallback_from_agent_fs_management(error: &AgentError) -> bool {
    match error {
        AgentError::Rpc { code, message } if is_agent_conflict_parts(*code, message) => false,
        // Older deployed agents may not expose new file-management methods.
        AgentError::Rpc { code: -32601, .. } => true,
        AgentError::ChannelClosed
        | AgentError::Timeout(_)
        | AgentError::Route(_)
        | AgentError::Ssh(_)
        | AgentError::Sftp(_)
        | AgentError::ExecFailed(_)
        | AgentError::StartFailed(_)
        | AgentError::Handshake(_)
        | AgentError::ArchDetection(_)
        | AgentError::UnsupportedArch(_)
        | AgentError::BinaryNotFound(_) => true,
        AgentError::Rpc { .. }
        | AgentError::Upload(_)
        | AgentError::LocalIo(_)
        | AgentError::Serialize(_)
        | AgentError::Deserialize(_) => false,
    }
}

fn node_agent_rpc_error_from_agent(error: AgentError) -> NodeAgentRpcError {
    match error {
        AgentError::Rpc { code, message } if is_agent_conflict_parts(code, &message) => {
            NodeAgentRpcError::Conflict(message)
        }
        AgentError::ChannelClosed
        | AgentError::Timeout(_)
        | AgentError::Route(_)
        | AgentError::StartFailed(_)
        | AgentError::Handshake(_)
        | AgentError::UnsupportedArch(_)
        | AgentError::BinaryNotFound(_) => NodeAgentRpcError::Unavailable(error.to_string()),
        other => NodeAgentRpcError::Other(other.to_string()),
    }
}

fn parse_grep_output(output: &str, matcher: &regex::Regex) -> Vec<IdeSearchMatch> {
    output.lines().filter_map(|line| {
        let (path, rest) = line.split_once(':')?;
        let (line_number, content) = rest.split_once(':')?;
        let found = matcher.find(content)?;
        Some(IdeSearchMatch::from_line(path.strip_prefix("./").unwrap_or(path),
            line_number.parse().ok()?, content, found.range()))
    }).collect()
}

fn normalize_agent_watch_path(path: &str) -> String {
    let trimmed = path.trim();
    if trimmed == "/" {
        "/".to_string()
    } else {
        trimmed.trim_end_matches('/').to_string()
    }
}

fn grep_include_patterns(globs: &[String]) -> String {
    globs
        .iter()
        .map(|glob| format!("--include='{}'", shell_single_quote(glob)))
        .collect::<Vec<_>>()
        .join(" ")
}

fn shell_cd_arg(path: &str) -> String {
    if path == "~" {
        "~".to_string()
    } else if let Some(rest) = path.strip_prefix("~/") {
        if rest.is_empty() {
            "~".to_string()
        } else {
            format!("~/'{}'", shell_single_quote(rest))
        }
    } else {
        format!("'{}'", shell_single_quote(path))
    }
}

impl AsyncIdeFileSystem for NodeAgentIdeFileSystem {
    fn capabilities(&self) -> FileSystemCapabilities {
        FileSystemCapabilities {
            atomic_write: true,
            directory_listing: true,
            conflict_detection: true,
        }
    }

    fn read_file<'a>(
        &'a self,
        location: &'a IdeLocation,
        encoding: Option<&'a str>,
    ) -> IdeFsFuture<'a, IdeFileData> {
        Box::pin(async move {
            let (node_id, path) = remote_location(location)?;

            let context = oxideterm_audit::AuditContext::current_request()
                .and_then(|_| self.file_audit_context(&node_id));
            let audit = oxideterm_audit::AuditOperation::in_context(
                context.as_ref(),
                oxideterm_audit::AuditCategory::File,
                "file_open",
                Some(&path),
            );
            let result = async {
            self.ensure_ide_session_for_node(&node_id).await?;
            if let Some(session) = self.agent_session(&node_id).await? {
                if self.binding.is_some() {
                    let prefix = session.read_file_prefix(&path).await.map_err(ide_error_from_agent_error)?;
                    crate::text::check_text_prefix(&prefix, encoding)?;
                }
                match session.read_file_bytes(&path).await {
                    Ok((bytes, version)) => return decode_file(&bytes, encoding, version),
                    Err(error) => self.handle_file_rpc_error(&node_id, error, "read via agent failed; falling back to SFTP")?,
                }
            }
            self.sftp.read_file(location, encoding).await
            }.await;
            audit.finish(
                if result.is_ok() { oxideterm_audit::AuditOutcome::Succeeded } else { oxideterm_audit::AuditOutcome::Failed },
                oxideterm_audit::AuditEvidence::Protocol,
                None,
                result.as_ref().ok().and_then(|file: &IdeFileData| file.version.size_bytes),
            );
            result
        })
    }

    fn stat<'a>(&'a self, location: &'a IdeLocation) -> IdeFsFuture<'a, FileStat> {
        Box::pin(async move {
            let (node_id, path) = remote_location(location)?;
            self.ensure_ide_session_for_node(&node_id).await?;
            if let Some(session) = self.agent_session(&node_id).await? {
                match session.stat(&path).await {
                    Ok(stat) if stat.exists => {
                        return Ok(FileStat {
                            version: version_from_agent_stat(&stat),
                            is_read_only: self.binding.is_none() && stat
                                .permissions
                                .as_deref()
                                .and_then(|raw| u32::from_str_radix(raw, 8).ok())
                                .map(|mode| mode & 0o200 == 0)
                                .unwrap_or(false),
                        });
                    }
                    Ok(_) => return Err(IdeFileError::new(IdeFileErrorKind::NotFound, path)),
                    Err(error) => self.handle_file_rpc_error(&node_id, error, "stat via agent failed; falling back to SFTP")?,
                }
            }
            self.sftp.stat(location).await
        })
    }

    fn list_dir<'a>(&'a self, location: &'a IdeLocation) -> IdeFsFuture<'a, Vec<FileTreeEntry>> {
        Box::pin(async move {
            let (node_id, path) = remote_location(location)?;

            let context = oxideterm_audit::AuditContext::current_request()
                .and_then(|_| self.file_audit_context(&node_id));
            let mut audit = oxideterm_audit::AuditOperation::in_context(
                context.as_ref(),
                oxideterm_audit::AuditCategory::File,
                "file_browse",
                Some(&path),
            );
            let result = async {
            self.ensure_ide_session_for_node(&node_id).await?;
            if let Some(session) = self.agent_session(&node_id).await? {
                match session.list_dir(&path).await {
                    Ok(entries) => {
                        return Ok(entries
                            .into_iter()
                            .map(|entry| file_tree_entry_from_agent(&node_id, entry))
                            .collect());
                    }
                    Err(error) => self.handle_file_rpc_error(&node_id, error, "directory listing via agent failed; falling back to SFTP")?,
                }
            }
            self.sftp.list_dir(location).await
            }.await;
            if let Ok(entries) = &result {
                audit.summary(&format!("path={path}; entries={}", entries.len()));
            }
            audit.result(&result);
            result
        })
    }

    fn write_file<'a>(
        &'a self,
        location: &'a IdeLocation,
        text: &'a oxideterm_ide_core::SharedText,
        format: &'a TextFileFormat,
        expected_version: Option<&'a SavedFileVersion>,
        mode: WriteMode,
    ) -> IdeFsFuture<'a, SavedFileVersion> {
        Box::pin(async move {
            let (node_id, path) = remote_location(location)?;

            let context = self.file_audit_context(&node_id);
            let audit = oxideterm_audit::AuditOperation::in_context(
                context.as_ref(),
                oxideterm_audit::AuditCategory::File,
                "file_save",
                Some(&format!("path={path}; mode={mode:?}; expected_version={}", expected_version.is_some())),
            );
            let child_context = context.map(|mut context| {
                context.parent_id = audit.id().map(str::to_owned);
                context
            });
            let task = async {
            if self.binding.is_some() {
                return self
                    .rpc_write(&node_id.0, &path, text, format, expected_version, mode)
                    .await;
            }
            self.ensure_ide_session_for_node(&node_id).await?;
            if mode == WriteMode::CreateNew {
                return self
                    .sftp
                    .write_file(location, text, format, expected_version, mode)
                    .await;
            }

            let expect_hash = expected_version.and_then(|version| version.etag.as_deref());
            if should_write_via_agent(expected_version)
                && let Some(session) = self.agent_session(&node_id).await?
            {
                let bytes = crate::text::encode_chunks(text.chunks(), format)?;
                match session.write_file_bytes(&path, &bytes, expect_hash).await {
                    Ok(result) => return Ok(version_from_agent_write(&result)),
                    // A retry through SFTP or the overwrite dialog could destroy
                    // the only remaining version. Surface the recovery path instead.
                    Err(AgentError::Rpc { code: commands::SAVE_RECOVERY_REQUIRED, message }) => {
                        return Err(IdeFileError::new(IdeFileErrorKind::Other, message));
                    }
                    Err(AgentError::Rpc { code, message })
                        if is_agent_conflict_parts(code, &message) =>
                    {
                        return Err(IdeFileError::new(IdeFileErrorKind::Conflict, message));
                    }
                    Err(error) => {
                        warn!(
                            "[ide-agent] write via agent failed ({}), falling back to SFTP",
                            agent_error_log_label(&error)
                        );
                        self.set_status_for_node(&node_id, None, AgentStatus::SftpFallback);
                    }
                }
            }

            self.sftp
                .write_file(location, text, format, expected_version, mode)
                .await
            };
            let result = if let Some(context) = child_context {
                context.scope(task).await
            } else {
                task.await
            };
            audit.finish(
                if result.is_ok() { oxideterm_audit::AuditOutcome::Succeeded } else { oxideterm_audit::AuditOutcome::Failed },
                oxideterm_audit::AuditEvidence::Protocol,
                None,
                result.as_ref().ok().and_then(|version| version.size_bytes),
            );
            result
        })
    }
}

impl NodeAgentIdeFileSystem {
    pub(super) async fn search_sftp(
        &self,
        node: &NodeId,
        query: &IdeSearchQuery,
        paths: &SearchPaths,
    ) -> Result<Vec<IdeSearchMatch>, IdeFileError> {
        let matcher = query.text_matcher()?;
        let mut directories = vec![query.root_path.clone()];
        let mut hits = Vec::new();
        while let Some(path) = directories.pop() {
            self.ensure_ide_session_for_node(node).await?;
            for entry in self
                .sftp
                .list_dir(&IdeLocation::remote(node.0.clone(), path))
                .await?
            {
                self.ensure_ide_session_for_node(node).await?;
                if !query.include_hidden && entry.name.starts_with('.') {
                    continue;
                }
                if entry.kind == FileKind::Directory {
                    if !entry.is_symlink
                        && !matches!(entry.name.as_str(), "node_modules" | "target" | ".git")
                    {
                        if let IdeLocation::Remote { path, .. } = entry.location {
                            directories.push(path);
                        }
                    }
                    continue;
                }
                if entry.kind != FileKind::File
                    || entry.version.size_bytes.unwrap_or(0)
                        > oxideterm_ide_core::MAX_EDITABLE_FILE_SIZE
                {
                    continue;
                }
                if let IdeLocation::Remote { path, .. } = &entry.location {
                    if !paths.allows(path) {
                        continue;
                    }
                }
                let file = match self.sftp.read_file(&entry.location, None).await {
                    Ok(file) => file,
                    Err(error)
                        if matches!(
                            error.kind,
                            IdeFileErrorKind::Binary | IdeFileErrorKind::Unsupported
                        ) =>
                    {
                        continue;
                    }
                    Err(error) => return Err(error),
                };
                let IdeLocation::Remote { path, .. } = entry.location else {
                    continue;
                };
                for (index, line) in file.text.lines().enumerate() {
                    if let Some(found) = matcher.find(line) {
                        hits.push(IdeSearchMatch::from_line(&path, index as u32 + 1, line, found.range()));
                        if hits.len() >= query.max_results as usize {
                            return Ok(hits);
                        }
                    }
                }
            }
        }
        Ok(hits)
    }
}
