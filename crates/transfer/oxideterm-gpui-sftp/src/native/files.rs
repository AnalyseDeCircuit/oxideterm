// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;

pub async fn load_remote_sftp_listing(
    backend: SftpRemoteBackend,
    path: &str,
) -> Result<RemoteSftpListing, String> {
    load_remote_sftp_listing_inner(backend, path, true, None).await
}

pub async fn load_remote_sftp_completion_listing(
    backend: SftpRemoteBackend,
    path: &str,
) -> Result<RemoteSftpListing, String> {
    // Typeahead is observational and must not replace the visible SFTP cwd.
    load_remote_sftp_listing_inner(backend, path, false, None).await
}

pub(super) async fn load_remote_sftp_listing_inner(
    backend: SftpRemoteBackend,
    path: &str,
    update_ready_path: bool,
    browse: Option<(
        &BrowseTicket,
        &delivery::ActiveDeliverySender<SftpWorkerResult>,
    )>,
) -> Result<RemoteSftpListing, String> {
    if let SftpRemoteBackend::Ftp { runtime } = &backend {
        if let Some((ticket, _)) = browse {
            ticket.observe_owner(&(Arc::downgrade(runtime) as std::sync::Weak<dyn Send + Sync>));
        }
        return runtime.listing(path).await;
    }
    if let SftpRemoteBackend::Container { runtime } = &backend {
        if let Some((ticket, _)) = browse {
            ticket.observe_owner(&(Arc::downgrade(runtime) as std::sync::Weak<dyn Send + Sync>));
        }
        return runtime.listing(path).await;
    }
    let current = || browse.is_none_or(|(ticket, _)| ticket.current());
    if !current() {
        return Err(SftpError::TransferCancelled.to_string());
    }
    let connection = backend.resolve_connection().await?;
    let route = match &backend {
        SftpRemoteBackend::Node {
            router,
            node_id,
            _route_lease,
            ..
        } => {
            let id = router
                .connection_id_for_node(node_id)
                .ok_or_else(|| "SFTP route disconnected".to_string())?;
            if _route_lease
                .as_ref()
                .is_some_and(|lease| lease.connection_id() != id)
            {
                return Err("SFTP route changed".into());
            }
            Some((router, node_id, id))
        }
        _ => None,
    };
    let mut retry = true;
    loop {
        if !current() {
            return Err(SftpError::TransferCancelled.to_string());
        }
        if !connection.has_physical() {
            return Err(
                SftpError::NotInitialized(connection.connection_id().to_owned()).to_string(),
            );
        }
        // Keep the backend's consumer lease alive, but borrow the shared mutex
        // only to snapshot the session. Network I/O is multiplexed by russh.
        let (session, generation, owner): (_, _, std::sync::Weak<dyn Send + Sync>) =
            if let SftpRemoteBackend::Elevated { handle } = &backend {
                (
                    handle.session.share(),
                    None,
                    Arc::downgrade(handle) as std::sync::Weak<dyn Send + Sync>,
                )
            } else {
                let shared = connection
                    .acquire_sftp_with_meta()
                    .await
                    .map_err(|e| e.to_string())?;
                let mut session = shared.session.lock().await.share();
                // A console may have changed the shared cwd. Browser-relative
                // paths must still resolve from the login directory.
                session.set_cwd(session.home().to_owned());
                if let Some((router, id, _)) = &route {
                    session = session.with_resolved_node_audit(router.audit_context(id).as_ref());
                }
                (
                    session,
                    Some(shared.generation),
                    Arc::downgrade(&shared.session) as std::sync::Weak<dyn Send + Sync>,
                )
            };

        let valid = || {
            current()
                && route.as_ref().is_none_or(|(router, node, id)| {
                    router.connection_id_for_node(node).as_ref() == Some(id)
                })
        };
        if !valid() {
            return Err("SFTP route changed".into());
        }
        if !session.is_closed()
            && let Some((ticket, tx)) = browse
        {
            ticket.preview(tx, &owner, path);
        }
        let result = if session.is_closed() {
            Err(SftpError::ChannelError("SFTP channel closed".into()))
        } else {
            if let Some((ticket, tx)) = browse {
                oxideterm_sftp::list_remote_sftp_preview(
                    &session,
                    path,
                    &valid,
                    Some(&|listing| {
                        if valid() && !session.is_closed() {
                            ticket.provisional(tx, listing);
                        }
                    }),
                )
                .await
            } else {
                oxideterm_sftp::list_remote_sftp_once(&session, path, &current).await
            }
        };
        if !valid() {
            return Err("SFTP browsing request retired".into());
        }
        if let Some(generation) = generation {
            if session.is_closed() {
                connection
                    .invalidate_sftp_if_generation(Some(generation))
                    .await;
                if retry
                    && result
                        .as_ref()
                        .is_err_and(SftpError::is_channel_recoverable)
                {
                    retry = false;
                    continue;
                }
                return Err(result
                    .err()
                    .unwrap_or_else(|| SftpError::ChannelError("SFTP channel closed".into()))
                    .to_string());
            }
            // A server STATUS failure need not mean the shared transport
            // died. Retry the read once without revoking other consumers.
            if retry
                && result
                    .as_ref()
                    .is_err_and(SftpError::is_channel_recoverable)
            {
                retry = false;
                continue;
            }
            if connection
                .acquire_existing_sftp_generation(generation)
                .await
                .is_none()
            {
                return Err("SFTP channel changed".into());
            }
        }
        if !valid() || session.is_closed() || !connection.has_physical() {
            return Err(result
                .err()
                .map_or_else(|| "SFTP channel changed".into(), |e| e.to_string()));
        }
        if let Some((ticket, _)) = browse {
            ticket.remember(&owner, path, &result);
        }
        let listing = result.map_err(|e| e.to_string())?;
        if update_ready_path && let Some((router, node, id)) = &route {
            router
                .mark_sftp_ready_from_listing(node, id, Some(listing.cwd.clone()))
                .map_err(|e| e.to_string())?;
        }
        return Ok(listing);
    }
}

pub async fn load_remote_sftp_preview(
    backend: SftpRemoteBackend,
    path: &str,
    max_preview_size: u64,
) -> Result<PreviewContent, String> {
    if let SftpRemoteBackend::Ftp { runtime } = &backend {
        return runtime.preview(path, 0).await;
    }
    if let SftpRemoteBackend::Container { runtime } = &backend {
        return runtime.preview(path, 0).await;
    }
    oxideterm_sftp::load_sftp_preview_with_max_size(
        || backend.acquire_transfer_sftp(),
        path,
        None,
        max_preview_size,
    )
    .await
}

pub async fn load_remote_sftp_preview_hex(
    backend: SftpRemoteBackend,
    path: &str,
    offset: u64,
) -> Result<PreviewContent, String> {
    // Snapshot transports serve subsequent pages from the preview's own buffer.
    oxideterm_sftp::load_sftp_preview(|| backend.acquire_transfer_sftp(), path, Some(offset)).await
}

pub async fn save_remote_sftp_preview(
    backend: SftpRemoteBackend,
    path: &str,
    expected_version: Option<&str>,
    content: &str,
    encoding: &str,
    line_ending: TextLineEnding,
    has_bom: bool,
    encoding_error: String,
) -> Result<SftpPreviewSaveResult, SftpError> {
    let (encoded, encoding) =
        oxideterm_sftp::encode_preview_text(content, encoding, line_ending, has_bom)
            .ok_or(SftpError::WriteError(encoding_error))?;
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
            ticket,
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
            ticket.finish(
                &tx,
                SftpWorkerResult::RemoteList {
                    surface_id,
                    remote_id,
                    view_generation,
                    session_id,
                    path,
                    result: Err("SFTP endpoint is no longer available".to_string()),
                },
            );
            return;
        };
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
            let listing = oxideterm_sftp::audit_browser_listing(
                &path,
                audit_context,
                load_remote_sftp_listing_inner(backend, &path, true, Some((&ticket, &tx))),
            );
            let result = ticket.run(&tx, listing).await;
            ticket.finish(
                &tx,
                SftpWorkerResult::RemoteList {
                    surface_id,
                    remote_id,
                    view_generation,
                    session_id,
                    path,
                    result,
                },
            );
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
        max_preview_size: u64,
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
            let task = load_remote_sftp_preview(backend, &path, max_preview_size);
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
    ) -> tokio::task::AbortHandle {
        let error_prefix = self.i18n.t("sftp.toast.load_more_failed");
        let runtime = self.runtime.clone();
        let audit_request = oxideterm_audit::AuditContext::current_request().or_else(|| {
            oxideterm_audit::AuditContext::current().map(|mut context| {
                context.source = oxideterm_audit::AuditSource::User;
                context
            })
        });
        let job = runtime.spawn(async move {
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
        job.abort_handle()
    }

    pub fn preview_save(
        &self,
        backend: SftpRemoteBackend,
        expected_version: Option<String>,
        path: String,
        content: Arc<str>,
        encoding: Arc<str>,
        line_ending: TextLineEnding,
        has_bom: bool,
        generation: u64,
        tx: delivery::ActiveDeliverySender<SftpWorkerResult>,
    ) -> bool {
        let encoding_error = self.i18n.t("sftp.preview.unrepresentable");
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
                has_bom,
                encoding_error,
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
