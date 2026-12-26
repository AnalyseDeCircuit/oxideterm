// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use oxideterm_sftp::{
    discard_sftp_relay_progress, list_incomplete_browser_transfers, update_stored_transfer_progress,
};
impl SftpWorkers<'_> {
    pub fn discard_incomplete(
        &self,
        view: &Entity<SftpWorkspaceEntity>,
        transfer_id: String,
        cx: &App,
    ) {
        let Some(progress) = view
            .read(cx)
            .incomplete_transfers
            .iter()
            .find(|progress| progress.transfer_id == transfer_id)
            .cloned()
        else {
            return;
        };
        let Some(relay) = progress.remote_relay.as_ref() else {
            return;
        };
        let profile_revision_matches = self
            .connection_store
            .get_standalone_sftp_profile(&relay.profile_id)
            .is_some_and(|profile| profile.updated_at.to_rfc3339() == relay.profile_revision);
        if !profile_revision_matches {
            let tx = view.read(cx).worker_sender();
            let _ = tx.send(SftpWorkerResult::IncompleteTransferDiscarded {
                transfer_id,
                result: Err(self
                    .i18n
                    .t("sftp.errors.relay_config_changed_cleanup_skipped")),
            });
            return;
        }
        let destination_remote_id = SftpRemoteId::Standalone(relay.destination_endpoint_id.clone());
        let cleanup_owner = format!("discard-{}", progress.transfer_id);
        let tx = view.read(cx).worker_sender();
        let Some((backend, lease)) = self
            .routes
            .transfer_backend(&destination_remote_id, &cleanup_owner)
        else {
            let _ = tx.send(SftpWorkerResult::IncompleteTransferDiscarded {
                transfer_id,
                result: Err("SFTP destination endpoint is no longer available".to_string()),
            });
            return;
        };
        let progress_store = Arc::clone(self.progress);
        self.runtime.spawn(async move {
            // The cleanup lease owns the destination connection until the exact
            // transfer-owned staging sibling has been removed or rejected.
            let _lease = lease;
            let result = async {
                let destination = backend.acquire_transfer_sftp().await?;
                discard_sftp_relay_progress(&destination, progress_store.as_ref(), &progress)
                    .await
                    .map_err(|error| error.to_string())
            }
            .await;
            let _ = tx.send(SftpWorkerResult::IncompleteTransferDiscarded {
                transfer_id,
                result,
            });
        });
    }
    pub fn control_transfer(&self, control: SftpTransferControl) {
        match control {
            SftpTransferControl::Pause(transfer_id) => {
                self.transfers.pause(&transfer_id);
                let progress_store = Arc::clone(self.progress);
                self.runtime.spawn(async move {
                    let _ = update_stored_transfer_progress(
                        progress_store.as_ref(),
                        &transfer_id,
                        StoredTransferProgress::mark_paused,
                    )
                    .await;
                });
            }
            SftpTransferControl::Resume(transfer_id) => {
                self.transfers.resume(&transfer_id);
                let progress_store = Arc::clone(self.progress);
                self.runtime.spawn(async move {
                    let _ = update_stored_transfer_progress(
                        progress_store.as_ref(),
                        &transfer_id,
                        StoredTransferProgress::mark_active,
                    )
                    .await;
                });
            }
            SftpTransferControl::Cancel(transfer_id) => {
                self.transfers.cancel(&transfer_id);
            }
        }
    }
    pub fn interrupt_node(
        &self,
        view: &Entity<SftpWorkspaceEntity>,
        node_id: &NodeId,
        error: String,
        cx: &mut App,
    ) -> bool {
        // Runtime ownership is authoritative because reconnect can resume a
        // transfer without materializing a row in the currently visible view.
        let transfer_ids_to_interrupt = self.transfers.interrupt_node(&node_id.0, error.clone());
        let mut changed = !transfer_ids_to_interrupt.is_empty();
        changed |= view.update(cx, |sftp, cx| {
            sftp.interrupt_transfers_by_remote(&SftpRemoteId::Node(node_id.clone()), &error, cx)
        });
        for transfer_id in transfer_ids_to_interrupt {
            let progress_store = Arc::clone(self.progress);
            let error = error.clone();
            self.runtime.spawn(async move {
                let _ = update_stored_transfer_progress(
                    progress_store.as_ref(),
                    &transfer_id,
                    |progress| progress.mark_failed(error),
                )
                .await;
            });
        }
        changed
    }
    pub fn spawn_sftp_incomplete_load_with_sender(
        &self,
        remote_id: SftpRemoteId,
        generation: u64,
        tx: delivery::ActiveDeliverySender<SftpWorkerResult>,
    ) {
        let Some(backend) = self.routes.backend(&remote_id) else {
            let _ = tx.send(SftpWorkerResult::IncompleteTransfersLoaded {
                remote_id,
                generation,
                result: Err(SftpError::TransferCancelled.to_string()),
            });
            return;
        };
        let progress_store = self.progress.clone();
        let runtime = self.runtime.clone();
        runtime.spawn(async move {
            let result = async {
                let connection_id = match &backend {
                    SftpRemoteBackend::Ftp { .. } | SftpRemoteBackend::Container { .. } => {
                        remote_id.storage_key()
                    }
                    SftpRemoteBackend::Node {
                        router, node_id, ..
                    } => {
                        router
                            .resolve_connection(node_id)
                            .await
                            .map_err(|error| error.to_string())?
                            .connection_id
                    }
                    SftpRemoteBackend::Standalone { handle } => handle.connection_id().to_string(),
                    SftpRemoteBackend::Elevated { handle } => handle.connection_id.clone(),
                };
                list_incomplete_browser_transfers(
                    progress_store.as_ref(),
                    &connection_id,
                    remote_id.standalone_endpoint_id(),
                )
                .await
                .map_err(|error| error.to_string())
            }
            .await;
            let _ = tx.send(SftpWorkerResult::IncompleteTransfersLoaded {
                remote_id,
                generation,
                result,
            });
        });
    }

    pub fn spawn_sftp_background_transfer_load_with_sender(
        &self,
        remote_id: SftpRemoteId,
        generation: u64,
        tx: delivery::ActiveDeliverySender<SftpWorkerResult>,
    ) {
        let manager = self.transfers.clone();
        let changes = manager.subscribe_background_state_changes();
        let runtime = self.runtime.clone();
        runtime.spawn(async move {
            let snapshots = manager.list_background_transfers(Some(&remote_id.storage_key()));
            let _ = tx.send(SftpWorkerResult::BackgroundTransfersLoaded {
                remote_id,
                generation,
                changes,
                result: Ok(snapshots),
            });
        });
    }

    pub fn spawn_sftp_relay_launch(
        &self,
        mut launch: SftpRelayLaunch,
        tx: delivery::ActiveDeliverySender<SftpWorkerResult>,
    ) {
        let transfer_id = launch.request.transfer_id.clone();
        let id = launch.id;
        let secondary_remote_id = launch.remote_id.clone();
        let Some((source_backend, source_lease)) = self.pane_transfer_backend(
            if launch.source == secondary_remote_id {
                SftpPane::Remote
            } else {
                SftpPane::Local
            },
            &launch.source,
            &transfer_id,
        ) else {
            let _ = tx.send(SftpWorkerResult::TransferComplete {
                remote_id: secondary_remote_id,
                transfer_id,
                id,
                result: Err("SFTP source endpoint is no longer available".to_string()),
                destination: None,
            });
            return;
        };
        let Some((destination_backend, destination_lease)) = self.pane_transfer_backend(
            if launch.destination == secondary_remote_id {
                SftpPane::Remote
            } else {
                SftpPane::Local
            },
            &launch.destination,
            &transfer_id,
        ) else {
            let _ = tx.send(SftpWorkerResult::TransferComplete {
                remote_id: secondary_remote_id,
                transfer_id,
                id,
                result: Err("SFTP destination endpoint is no longer available".to_string()),
                destination: None,
            });
            return;
        };
        let manager = self.transfers.clone();
        let progress_store = self.progress.clone();
        let runtime = self.runtime.clone();
        let _control = manager.register_for_node(&transfer_id, launch.storage_key());
        let profile_revision = launch.profile_id.as_deref().and_then(|profile_id| {
            self.connection_store
                .get_standalone_sftp_profile(profile_id)
                .map(|profile| profile.updated_at.to_rfc3339())
        });
        launch.bind_profile_revision(profile_revision);
        let request = launch.request;
        let destination_change = SftpDirectoryChange::remote(
            launch.destination,
            oxideterm_sftp::remote_parent_path(&request.destination_path),
            &destination_backend,
        );
        runtime.spawn(async move {
            // Both leases outlive the tab and are released together when the relay finishes.
            let _source_lease = source_lease;
            let _destination_lease = destination_lease;
            let _control_guard = SftpTransferGuard::new(Some(&manager), transfer_id.clone());
            let _permit = manager.acquire_permit().await;
            let source = match source_backend.acquire_transfer_sftp().await {
                Ok(source) => source,
                Err(error) => {
                    let _ = tx.send(SftpWorkerResult::TransferComplete {
                        remote_id: secondary_remote_id,
                        transfer_id,
                        id,
                        result: Err(error),
                        destination: None,
                    });
                    return;
                }
            };
            let destination = match destination_backend.acquire_transfer_sftp().await {
                Ok(destination) => destination,
                Err(error) => {
                    let _ = tx.send(SftpWorkerResult::TransferComplete {
                        remote_id: secondary_remote_id,
                        transfer_id,
                        id,
                        result: Err(error),
                        destination: None,
                    });
                    return;
                }
            };
            let progress_delivery = tx.clone();
            let can_refresh = request.is_directory || request.context.is_some();
            let result = oxideterm_sftp::run_sftp_relay(
                source,
                destination,
                manager.clone(),
                progress_store,
                request,
                move |event| {
                    let _ =
                        progress_delivery.send(SftpWorkerResult::from_transfer_event(id, event));
                },
            )
            .await;
            let _ = tx.send(SftpWorkerResult::TransferComplete {
                remote_id: secondary_remote_id,
                transfer_id,
                id,
                result,
                destination: can_refresh.then_some(destination_change),
            });
        });
    }

    pub fn spawn_sftp_transfer_launch_with_sender(
        &self,
        launch: SftpTransferLaunch,
        tx: delivery::ActiveDeliverySender<SftpWorkerResult>,
    ) {
        self.launch_transfer(launch, tx, None);
    }

    pub fn launch_transfer(
        &self,
        launch: SftpTransferLaunch,
        tx: delivery::ActiveDeliverySender<SftpWorkerResult>,
        expected_connection: Option<String>,
    ) {
        let SftpTransferLaunch {
            id,
            transfer_id,
            remote_id,
            direction,
            is_directory,
            local_path,
            remote_path,
            resume_progress,
            download_disposition,
            protocol_override,
        } = launch;
        use oxideterm_sftp::{
            FtpTransferRequest, SshTransferError, SshTransferPreference, SshTransferRequest,
            run_ftp_transfer, run_ssh_transfer,
        };
        let preference = match self.preference {
            oxideterm_settings::FileTransferProtocolPreference::Auto => SshTransferPreference::Auto,
            oxideterm_settings::FileTransferProtocolPreference::Sftp => SshTransferPreference::Sftp,
            oxideterm_settings::FileTransferProtocolPreference::Scp => SshTransferPreference::Scp,
        };
        let scp_unavailable_error = self.i18n.t("sftp.errors.scp_unavailable");
        let transfer_protocol_unavailable_error =
            self.i18n.t("sftp.errors.transfer_protocol_unavailable");
        let Some((backend, standalone_lease)) =
            self.pane_transfer_backend(SftpPane::Remote, &remote_id, &transfer_id)
        else {
            let _ = tx.send(SftpWorkerResult::TransferComplete {
                remote_id,
                transfer_id,
                id,
                result: Err("SFTP endpoint is no longer available".to_string()),
                destination: None,
            });
            return;
        };
        let manager = self.transfers.clone();
        let progress_store = self.progress.clone();
        let runtime = self.runtime.clone();
        let request_audit = oxideterm_audit::AuditContext::current_request().or_else(|| {
            oxideterm_audit::AuditContext::current().map(|mut context| {
                context.source = oxideterm_audit::AuditSource::User;
                context
            })
        });
        // The runtime owns cancellation from enqueue through completion, even
        // while no SFTP tab is visible or a jump-chain reconnect is in flight.
        let destination = match direction {
            SftpTransferDirection::Upload => SftpDirectoryChange::remote(
                remote_id.clone(),
                oxideterm_sftp::remote_parent_path(&remote_path),
                &backend,
            ),
            SftpTransferDirection::Download => SftpDirectoryChange {
                remote: None,
                path: oxideterm_sftp::browser_files::parent_path(&local_path, false),
                elevation: None,
            },
        };
        let remote_storage_key = remote_id.storage_key();
        let Some(_control) =
            manager.try_register_browser_transfer(&transfer_id, remote_storage_key.clone())
        else {
            let _ = tx.send(SftpWorkerResult::TransferComplete {
                remote_id,
                transfer_id,
                id,
                result: Err("Transfer already in progress".into()),
                destination: None,
            });
            return;
        };
        manager.finish_recovery_owner(&transfer_id, false);
        let scoped_request = request_audit.clone();
        let task = async move {
            // The transfer lease keeps an independent SFTP endpoint alive after tab closure.
            let _standalone_lease = standalone_lease;
            let _control_guard = SftpTransferGuard::new(Some(&manager), transfer_id.clone());
            let _permit = manager.acquire_browser_permit(&_control).await;
            if let Err(error) = manager
                .check_browser_transfer_start(&transfer_id, progress_store.as_ref())
                .await
            {
                let _ = tx.send(SftpWorkerResult::TransferComplete {
                    remote_id,
                    transfer_id,
                    id,
                    result: Err(error.to_string()),
                    destination: None,
                });
                return;
            }
            if let SftpRemoteBackend::Ftp { runtime } = &backend {
                let result = run_ftp_transfer(
                    runtime,
                    &manager,
                    FtpTransferRequest {
                        transfer_id: &transfer_id,
                        direction,
                        directory: is_directory,
                        local: &local_path,
                        remote: &remote_path,
                        disposition: download_disposition,
                        owner: &remote_storage_key,
                        audit_context: request_audit.as_ref(),
                    },
                    |event| {
                        let _ = tx.send(SftpWorkerResult::from_transfer_event(id, event));
                    },
                )
                .await;
                let _ = tx.send(SftpWorkerResult::TransferComplete {
                    remote_id,
                    transfer_id,
                    id,
                    result,
                    destination: Some(destination),
                });
                return;
            }
            if let SftpRemoteBackend::Container { runtime } = &backend {
                let result = oxideterm_sftp::run_container_transfer(
                    runtime,
                    &manager,
                    oxideterm_sftp::ContainerTransferRequest {
                        transfer_id: &transfer_id,
                        direction,
                        directory: is_directory,
                        local: &local_path,
                        remote: &remote_path,
                        disposition: download_disposition,
                        owner: &remote_storage_key,
                        audit_context: request_audit.as_ref(),
                    },
                    |event| {
                        let _ = tx.send(SftpWorkerResult::from_transfer_event(id, event));
                    },
                )
                .await;
                let _ = tx.send(SftpWorkerResult::TransferComplete {
                    remote_id,
                    transfer_id,
                    id,
                    result,
                    destination: Some(destination),
                });
                return;
            }
            let resolved_handle = match backend.resolve_connection().await {
                Ok(handle) => handle,
                Err(error) => {
                    let _ = tx.send(SftpWorkerResult::TransferComplete {
                        remote_id,
                        transfer_id,
                        id,
                        result: Err(error),
                        destination: None,
                    });
                    return;
                }
            };
            let resolved_connection_id = resolved_handle.connection_id().to_string();
            if expected_connection
                .as_ref()
                .is_some_and(|expected| expected != &resolved_connection_id)
            {
                let _ = tx.send(SftpWorkerResult::TransferComplete {
                    remote_id,
                    transfer_id,
                    id,
                    result: Err("Transfer transport changed".into()),
                    destination: None,
                });
                return;
            }
            let transfer_audit = resolved_handle.audit_context().map(|context| {
                let request = match &backend {
                    SftpRemoteBackend::Node {
                        router, node_id, ..
                    } => router.audit_context(node_id).map(|node| {
                        request_audit
                            .as_ref()
                            .map_or(node.clone(), |request| node.with_request(request))
                    }),
                    SftpRemoteBackend::Elevated { handle } => {
                        let mut elevated = request_audit.clone().unwrap_or_else(|| context.clone());
                        elevated.protocol = Some("sftp-sudo".into());
                        elevated.remote_account = Some(zeroize::Zeroizing::new(format!(
                            "sudo:{}",
                            handle.info.target_user
                        )));
                        Some(elevated)
                    }
                    _ => request_audit.clone(),
                };
                request
                    .as_ref()
                    .map_or(context.clone(), |request| context.with_request(request))
            });
            let progress_delivery = tx.clone();
            let elevated_sftp_only = backend.is_elevated();
            let transfer_preference = if elevated_sftp_only {
                SshTransferPreference::Sftp
            } else {
                preference
            };
            if !elevated_sftp_only && let SftpRemoteId::Node(node) = &remote_id {
                manager.remember_recovery_owner(&transfer_id, &node.0, &resolved_connection_id);
            }
            let transfer = run_ssh_transfer(
                manager.clone(),
                progress_store,
                &resolved_handle,
                resolved_connection_id,
                || async {
                    let session = backend.acquire_transfer_sftp().await?;
                    if let (
                        Some(expected),
                        SftpRemoteBackend::Node {
                            router, node_id, ..
                        },
                    ) = (&expected_connection, &backend)
                        && router.connection_id_for_node(node_id).as_ref() != Some(expected)
                    {
                        return Err("Transfer transport changed".into());
                    }
                    Ok(session)
                },
                SshTransferRequest {
                    transfer_id: transfer_id.clone(),
                    owner: remote_storage_key,
                    direction,
                    is_directory,
                    local_path,
                    remote_path,
                    resume_progress,
                    download_disposition,
                    protocol_override: if elevated_sftp_only {
                        None
                    } else {
                        protocol_override
                    },
                    elevated_sftp_only,
                    preference: transfer_preference,
                    audit_context: transfer_audit,
                },
                move |event| {
                    let _ =
                        progress_delivery.send(SftpWorkerResult::from_transfer_event(id, event));
                },
            )
            .await;
            manager.finish_recovery_owner(
                &transfer_id,
                matches!(&transfer, Err(SshTransferError::Transfer(_)))
                    && !_control.is_paused()
                    && !_control.is_cancelled()
                    && (_control.interrupt_reason().is_some()
                        || !resolved_handle.has_open_transport()
                        || matches!(
                            resolved_handle.state(),
                            oxideterm_ssh::ConnectionState::LinkDown
                        )),
            );
            let started = matches!(transfer, Ok(()) | Err(SshTransferError::Transfer(_)));
            let result = match transfer {
                Ok(()) => Ok(()),
                Err(SshTransferError::LocalTargetExists(error)) => {
                    let _ = tx.send(SftpWorkerResult::LocalDownloadCollision {
                        id,
                        transfer_id,
                        remote_id,
                        error,
                    });
                    return;
                }
                Err(SshTransferError::ScpUnavailable) => Err(scp_unavailable_error),
                Err(SshTransferError::ProtocolUnavailable) => {
                    Err(transfer_protocol_unavailable_error)
                }
                Err(SshTransferError::OpenChannel(error) | SshTransferError::Transfer(error)) => {
                    Err(error)
                }
            };
            let _ = tx.send(SftpWorkerResult::TransferComplete {
                remote_id,
                transfer_id,
                id,
                result,
                destination: started.then_some(destination),
            });
        };
        runtime.spawn(async move {
            if let Some(context) = scoped_request {
                context.scope(task).await;
            } else {
                task.await;
            }
        });
    }
}
