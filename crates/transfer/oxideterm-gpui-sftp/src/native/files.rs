// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;

pub async fn load_remote_sftp_listing(
    backend: SftpRemoteBackend,
    path: &str,
) -> Result<RemoteSftpListing, String> {
    load_remote_sftp_listing_inner(backend, path, true).await
}

pub async fn load_remote_sftp_completion_listing(
    backend: SftpRemoteBackend,
    path: &str,
) -> Result<RemoteSftpListing, String> {
    // Typeahead is observational and must not replace the visible SFTP cwd.
    load_remote_sftp_listing_inner(backend, path, false).await
}

async fn load_remote_sftp_listing_inner(
    backend: SftpRemoteBackend,
    path: &str,
    update_ready_path: bool,
) -> Result<RemoteSftpListing, String> {
    if let SftpRemoteBackend::Ftp { runtime } = &backend {
        return runtime.listing(path).await;
    }
    if let SftpRemoteBackend::Container { runtime } = &backend {
        return runtime.listing(path).await;
    }
    let listing =
        oxideterm_sftp::load_sftp_listing(|| backend.acquire_transfer_sftp(), path).await?;
    if update_ready_path
        && let SftpRemoteBackend::Node {
            router, node_id, ..
        } = &backend
    {
        let connection = router
            .resolve_connection(node_id)
            .await
            .map_err(|error| error.to_string())?;
        router
            .mark_sftp_ready_from_listing(
                node_id,
                connection.handle.connection_id(),
                Some(listing.cwd.clone()),
            )
            .map_err(|error| error.to_string())?;
    }
    Ok(listing)
}

pub async fn load_remote_sftp_preview(
    backend: SftpRemoteBackend,
    path: &str,
) -> Result<PreviewContent, String> {
    if let SftpRemoteBackend::Ftp { runtime } = &backend {
        return runtime.preview(path, 0).await;
    }
    if let SftpRemoteBackend::Container { runtime } = &backend {
        return runtime.preview(path, 0).await;
    }
    oxideterm_sftp::load_sftp_preview(|| backend.acquire_transfer_sftp(), path, None).await
}

pub async fn load_remote_sftp_preview_hex(
    backend: SftpRemoteBackend,
    path: &str,
    offset: u64,
) -> Result<PreviewContent, String> {
    if let SftpRemoteBackend::Ftp { runtime } = &backend {
        return runtime.preview(path, offset).await;
    }
    if let SftpRemoteBackend::Container { runtime } = &backend {
        return runtime.preview(path, offset).await;
    }
    oxideterm_sftp::load_sftp_preview(|| backend.acquire_transfer_sftp(), path, Some(offset)).await
}

pub async fn save_remote_sftp_preview(
    backend: SftpRemoteBackend,
    path: &str,
    expected_version: Option<&str>,
    content: &str,
    encoding: &str,
    line_ending: TextLineEnding,
) -> Result<SftpPreviewSaveResult, SftpError> {
    let (encoded, encoding) = oxideterm_sftp::encode_preview_text(content, encoding, line_ending);
    if let SftpRemoteBackend::Ftp { runtime } = &backend {
        return runtime
            .save(path, &encoded, encoding)
            .await
            .map_err(SftpError::WriteError);
    }
    if let SftpRemoteBackend::Container { runtime } = &backend {
        return runtime
            .save(path, &encoded, encoding)
            .await
            .map_err(SftpError::WriteError);
    }
    let session = backend
        .acquire_transfer_sftp()
        .await
        .map_err(SftpError::ChannelError)?;
    oxideterm_sftp::write_sftp_preview(&session, path, &encoded, expected_version, encoding).await
}

impl SftpWorkers<'_> {
    pub fn spawn_sftp_remote_load(
        &self,
        request: SftpRemoteLoadRequest,
        tx: delivery::ActiveDeliverySender<SftpWorkerResult>,
    ) {
        let SftpRemoteLoadRequest {
            surface_id,
            remote_id,
            path,
            view_generation,
            audit_request,
        } = request;
        let session_id = format!("{}:sftp", remote_id.storage_key());
        let runtime = self.runtime.clone();
        let Some(backend) = self.pane_backend(SftpPane::Remote, &remote_id) else {
            if let Some(context) = audit_request {
                context
                    .operation(
                        oxideterm_audit::AuditCategory::File,
                        "file_browse",
                        Some(&path),
                    )
                    .finish(
                        oxideterm_audit::AuditOutcome::Failed,
                        oxideterm_audit::AuditEvidence::Lifecycle,
                        None,
                        None,
                    );
            }
            let _ = tx.send(SftpWorkerResult::RemoteList {
                surface_id,
                remote_id,
                view_generation,
                session_id,
                path,
                result: Err("SFTP endpoint is no longer available".to_string()),
            });
            return;
        };
        if !matches!(
            &backend,
            SftpRemoteBackend::Ftp { .. }
                | SftpRemoteBackend::Container { .. }
                | SftpRemoteBackend::Elevated { .. }
        ) {
            let owner_backend = backend.clone();
            runtime.spawn(async move {
                // The visible surface creates one shared SFTP channel through its explicit owner.
                let _ = owner_backend.acquire_sftp().await;
            });
        }
        runtime.spawn(async move {
            let audit_context = audit_request.map(|request| {
                let owner = match &backend {
                    SftpRemoteBackend::Node {
                        router, node_id, ..
                    } => router.audit_context(node_id),
                    SftpRemoteBackend::Standalone { handle } => handle.audit_context(),
                    SftpRemoteBackend::Ftp { runtime } => {
                        Some(runtime.endpoint_audit_context(request.clone()))
                    }
                    SftpRemoteBackend::Container { runtime } => {
                        Some(runtime.endpoint_audit_context(request.clone()))
                    }
                    SftpRemoteBackend::Elevated { handle } => {
                        handle.connection.audit_context().map(|mut context| {
                            context.protocol = Some("sftp-sudo".into());
                            context.remote_account = Some(zeroize::Zeroizing::new(format!(
                                "sudo:{}",
                                handle.info.target_user
                            )));
                            context
                        })
                    }
                };
                owner.map_or(request.clone(), |owner| owner.with_request(&request))
            });
            let result = oxideterm_sftp::audit_browser_listing(
                &path,
                audit_context,
                load_remote_sftp_listing(backend, &path),
            )
            .await;
            let _ = tx.send(SftpWorkerResult::RemoteList {
                surface_id,
                remote_id,
                view_generation,
                session_id,
                path,
                result,
            });
        });
    }

    pub fn spawn_sftp_tree_children_load(
        &self,
        surface_id: SftpSurfaceId,
        remote_id: SftpRemoteId,
        view_generation: u64,
        tree_generation: u64,
        path: String,
        tx: delivery::ActiveDeliverySender<SftpWorkerResult>,
    ) {
        let runtime = self.runtime.clone();
        let Some(backend) = self.pane_backend(SftpPane::Remote, &remote_id) else {
            let _ = tx.send(SftpWorkerResult::TreeChildren {
                surface_id,
                remote_id,
                view_generation,
                tree_generation,
                path,
                result: Err("SFTP endpoint is no longer available".to_string()),
            });
            return;
        };
        runtime.spawn(async move {
            // Observational listing: expanding a node must not move the node's
            // SFTP ready cwd to the expanded directory.
            let result = load_remote_sftp_completion_listing(backend, &path).await;
            let _ = tx.send(SftpWorkerResult::TreeChildren {
                surface_id,
                remote_id,
                view_generation,
                tree_generation,
                path,
                result,
            });
        });
    }

    pub fn preview(
        &self,
        backend: SftpRemoteBackend,
        path: String,
        generation: u64,
        tx: delivery::ActiveDeliverySender<SftpWorkerResult>,
    ) -> tokio::task::AbortHandle {
        let runtime = self.runtime.clone();
        let audit_request = oxideterm_audit::AuditContext::current_request().or_else(|| {
            oxideterm_audit::AuditContext::current().map(|mut context| {
                context.source = oxideterm_audit::AuditSource::User;
                context
            })
        });
        let task = runtime.spawn(async move {
            let task = load_remote_sftp_preview(backend, &path);
            let result = if let Some(context) = audit_request {
                context.scope(task).await
            } else {
                task.await
            };
            let _ = tx.send(SftpWorkerResult::PreviewLoaded {
                asset_owner: result
                    .as_ref()
                    .ok()
                    .and_then(PreviewAssetOwner::from_asset_content_owned_temp),
                generation,
                path,
                result,
            });
        });
        task.abort_handle()
    }
    pub fn preview_hex(
        &self,
        backend: SftpRemoteBackend,
        path: String,
        offset: u64,
        generation: u64,
        tx: delivery::ActiveDeliverySender<SftpWorkerResult>,
    ) {
        let error_prefix = self.i18n.t("sftp.toast.load_more_failed");
        let runtime = self.runtime.clone();
        let audit_request = oxideterm_audit::AuditContext::current_request().or_else(|| {
            oxideterm_audit::AuditContext::current().map(|mut context| {
                context.source = oxideterm_audit::AuditSource::User;
                context
            })
        });
        runtime.spawn(async move {
            let task = load_remote_sftp_preview_hex(backend, &path, offset);
            let result = if let Some(context) = audit_request {
                context.scope(task).await
            } else {
                task.await
            };
            let _ = tx.send(SftpWorkerResult::PreviewHexLoaded {
                generation,
                path,
                error_prefix,
                result,
            });
        });
    }

    pub fn preview_save(
        &self,
        backend: SftpRemoteBackend,
        expected_version: Option<String>,
        path: String,
        content: Arc<str>,
        encoding: Arc<str>,
        line_ending: TextLineEnding,
        generation: u64,
        tx: delivery::ActiveDeliverySender<SftpWorkerResult>,
    ) -> bool {
        let network_error_message = self.i18n.t("sftp.preview.network_error");
        let conflict_message = self
            .i18n
            .t("ide.conflict_desc")
            .replace("{{fileName}}", &oxideterm_sftp::display_remote_path(&path));
        let runtime = self.runtime.clone();
        let audit_request = oxideterm_audit::AuditContext::current_request().or_else(|| {
            oxideterm_audit::AuditContext::current().map(|mut context| {
                context.source = oxideterm_audit::AuditSource::User;
                context
            })
        });
        runtime.spawn(async move {
            let task = save_remote_sftp_preview(
                backend,
                &path,
                expected_version.as_deref(),
                content.as_ref(),
                encoding.as_ref(),
                line_ending,
            );
            let result = if let Some(context) = audit_request {
                context.scope(task).await
            } else {
                task.await
            }
            .map_err(|error| match error {
                oxideterm_sftp::SftpError::Conflict(_) => conflict_message,
                error => error.to_string(),
            });
            let _ = tx.send(SftpWorkerResult::PreviewSaved {
                generation,
                path,
                content,
                network_error_message,
                result,
            });
        });
        true
    }
}
