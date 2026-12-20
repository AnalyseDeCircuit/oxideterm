use super::*;
use oxideterm_sftp::{discard_sftp_relay_progress, update_stored_transfer_progress};

impl WorkspaceApp {
    pub(in crate::workspace::sftp) fn queue_quick_scp_download(&mut self, cx: &mut Context<Self>) {
        if !self.sftp_view().read(cx).editing_remote_path {
            // SCP cannot browse, so first place keyboard focus in the existing
            // remote path field and let the user provide one exact file path.
            self.start_sftp_path_edit(SftpPane::Remote, cx);
            self.push_sftp_toast(
                self.i18n.t("sftp.scp.enter_remote_file_path_error"),
                None,
                TerminalNoticeVariant::Default,
                cx,
            );
            return;
        }
        let Some(remote_id) = self.visible_sftp_remote_id(cx) else {
            return;
        };
        let conflict_action = self.settings_store.settings().sftp.conflict_action;
        let missing_path_error = self.i18n.t("sftp.scp.enter_remote_file_path_error");
        let Some((pending_transfers, resolved_actions)) =
            self.sftp_view().update(cx, |sftp, cx| {
                sftp.prepare_quick_scp_download(conflict_action, missing_path_error, cx)
            })
        else {
            return;
        };
        self.execute_sftp_pending_transfers(
            remote_id,
            pending_transfers,
            resolved_actions,
            None,
            cx,
        );
    }

    pub(in crate::workspace) fn resume_sftp_incomplete_transfer(
        &mut self,
        transfer_id: String,
        cx: &mut Context<Self>,
    ) {
        let Some(remote_id) = self.visible_sftp_remote_id(cx) else {
            return;
        };
        let launch = self.sftp_view().update(cx, |state, cx| {
            state.prepare_manual_resume(remote_id, &transfer_id, cx)
        });
        match launch {
            Some(SftpResumeLaunch::Transfer(launch)) => self.spawn_sftp_transfer_launch(launch, cx),
            Some(SftpResumeLaunch::Relay(launch)) => self.spawn_sftp_relay_launch(launch, cx),
            None => {}
        }
    }

    pub(in crate::workspace) fn discard_sftp_incomplete_transfer(
        &mut self,
        transfer_id: String,
        cx: &mut Context<Self>,
    ) {
        let Some(progress) = self
            .sftp_view()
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
            let tx = self.sftp_view().read(cx).worker_sender();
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
        let tx = self.sftp_view().read(cx).worker_sender();
        let Some((backend, lease)) =
            self.acquire_sftp_transfer_backend(&destination_remote_id, &cleanup_owner)
        else {
            let _ = tx.send(SftpWorkerResult::IncompleteTransferDiscarded {
                transfer_id,
                result: Err("SFTP destination endpoint is no longer available".to_string()),
            });
            return;
        };
        let progress_store = self.sftp_progress_store.clone();
        self.forwarding_runtime.spawn(async move {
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

    pub(in crate::workspace) fn request_sftp_transfer_resume_for_node(
        &self,
        node_id: NodeId,
        transfer_id: String,
        cx: &App,
    ) {
        self.sftp_workers().request_sftp_transfer_resume_for_node(
            node_id,
            transfer_id,
            self.node_router.clone(),
            self.sftp_view().read(cx).worker_sender(),
        );
    }
    pub(in crate::workspace::sftp) fn spawn_sftp_transfer_launch(
        &self,
        launch: SftpTransferLaunch,
        cx: &App,
    ) {
        let tx = self.sftp_view().read(cx).worker_sender();
        self.sftp_workers()
            .spawn_sftp_transfer_launch_with_sender(launch, tx);
    }

    pub(in crate::workspace::sftp) fn spawn_sftp_relay_launch(
        &self,
        launch: SftpRelayLaunch,
        cx: &App,
    ) {
        let tx = self.sftp_view().read(cx).worker_sender();
        self.sftp_workers().spawn_sftp_relay_launch(launch, tx);
    }
    pub(in crate::workspace) fn set_sftp_transfer_state(
        &mut self,
        id: u64,
        state: SftpTransferState,
        cx: &mut Context<Self>,
    ) {
        let Some(control) = self
            .sftp_view()
            .update(cx, |sftp, cx| sftp.set_transfer_state(id, state, cx))
        else {
            return;
        };
        match control {
            SftpTransferControl::Pause(transfer_id) => {
                self.sftp_transfer_manager.pause(&transfer_id);
                let progress_store = self.sftp_progress_store.clone();
                self.forwarding_runtime.spawn(async move {
                    let _ = update_stored_transfer_progress(
                        progress_store.as_ref(),
                        &transfer_id,
                        StoredTransferProgress::mark_paused,
                    )
                    .await;
                });
            }
            SftpTransferControl::Resume(transfer_id) => {
                self.sftp_transfer_manager.resume(&transfer_id);
                let progress_store = self.sftp_progress_store.clone();
                self.forwarding_runtime.spawn(async move {
                    let _ = update_stored_transfer_progress(
                        progress_store.as_ref(),
                        &transfer_id,
                        StoredTransferProgress::mark_active,
                    )
                    .await;
                });
            }
            SftpTransferControl::Cancel(transfer_id) => {
                self.sftp_transfer_manager.cancel(&transfer_id);
            }
        }
    }

    pub(in crate::workspace) fn cancel_or_remove_sftp_transfer(
        &mut self,
        id: u64,
        cx: &mut Context<Self>,
    ) {
        if let Some(SftpTransferControl::Cancel(transfer_id)) = self
            .sftp_view()
            .update(cx, |sftp, cx| sftp.cancel_or_remove_transfer(id, cx))
        {
            self.sftp_transfer_manager.cancel(&transfer_id);
        }
    }

    pub(in crate::workspace) fn interrupt_sftp_transfers_by_node(
        &mut self,
        node_id: &NodeId,
        error: String,
        cx: &mut Context<Self>,
    ) -> bool {
        // Runtime ownership is authoritative because reconnect can resume a
        // transfer without materializing a row in the currently visible view.
        let transfer_ids_to_interrupt = self
            .sftp_transfer_manager
            .interrupt_node(&node_id.0, error.clone());
        let mut changed = !transfer_ids_to_interrupt.is_empty();
        changed |= self.sftp_view().update(cx, |sftp, cx| {
            sftp.interrupt_transfers_by_remote(&SftpRemoteId::Node(node_id.clone()), &error, cx)
        });
        for transfer_id in transfer_ids_to_interrupt {
            let progress_store = self.sftp_progress_store.clone();
            let error = error.clone();
            self.forwarding_runtime.spawn(async move {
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
}
