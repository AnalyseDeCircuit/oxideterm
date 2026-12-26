use super::*;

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
        let missing_path_error = self.i18n.t("sftp.scp.enter_remote_file_path_error");
        let Some(pending) = self.sftp_view().update(cx, |sftp, cx| {
            sftp.prepare_quick_scp_download(missing_path_error, cx)
        }) else {
            return;
        };
        self.queue_interactive_sftp_transfers(remote_id, vec![pending], None, cx);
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
        self.sftp_workers_normal()
            .discard_incomplete(self.sftp_view(), transfer_id, cx);
    }

    pub(in crate::workspace) fn request_sftp_transfer_resume_for_node(
        &mut self,
        node_id: NodeId,
        transfer_id: String,
        cx: &mut Context<Self>,
    ) {
        let Some(job) = self.workspace_runtime.read(cx).recovery_job(&node_id) else {
            return;
        };
        let old = job
            .snapshot
            .old_connections_by_node
            .iter()
            .find(|e| e.node_id == node_id.0)
            .map(|e| e.old_connection_id.clone());
        let Some(connection) = self.node_router.connection_id_for_node(&node_id) else {
            self.on_sftp_transfer_finished_for_reconnect(&node_id, &transfer_id, None, false, cx);
            return;
        };
        let store = self.sftp_progress_store.clone();
        let router = self.node_router.clone();
        let owner = node_id.clone();
        let job_id = job.job_id;
        let key = transfer_id.clone();
        let load =
            tokio_util::task::AbortOnDropHandle::new(self.forwarding_runtime.spawn(async move {
                if !router
                    .available_node_ssh_tools(&owner)
                    .is_some_and(|t| t.sftp)
                {
                    return None;
                }
                let item = store.load(&key).await.ok()??;
                if item.transfer_id != key || !item.can_recover_interrupted() {
                    return None;
                }
                let _ = router.acquire_sftp(&owner).await;
                Some(item)
            }));
        let root = node_id.clone();
        let task = cx.spawn(async move |weak, cx| {
            let progress = load.await.ok().flatten();
            let _ = weak.update(cx, |ws, cx| {
                if !ws
                    .workspace_runtime
                    .read(cx)
                    .reconnect_job_is_current(&node_id, &job_id)
                {
                    return;
                }
                if let Some(progress) = progress
                    && ws.node_router.connection_id_for_node(&node_id).as_ref() == Some(&connection)
                    && ws.node_allows_sftp(&node_id)
                    && old.as_deref().is_some_and(|connection| {
                        ws.sftp_transfer_manager
                            .owns_recovery(&transfer_id, &node_id.0, connection)
                    })
                    && ws.sftp_transfer_manager.get_control(&transfer_id).is_none()
                    && let Some(launch) = ws.sftp_view().update(cx, |view, _| {
                        let remote = SftpRemoteId::Node(node_id.clone());
                        let show = view.current_remote_id.as_ref() == Some(&remote);
                        view.prepare_reconnect_resume(remote, progress, show)
                    })
                {
                    let id = launch.id;
                    let delivery = ws.sftp_view().read(cx).worker_sender();
                    ws.sftp_workers_normal()
                        .launch_transfer(launch, delivery, Some(connection));
                    let control = ws.sftp_transfer_manager.get_control(&transfer_id);
                    ws.workspace_runtime.update(cx, |runtime, _| {
                        runtime.bind_resumed_transfer(&node_id, &transfer_id, id, control)
                    });
                } else {
                    ws.on_sftp_transfer_finished_for_reconnect(
                        &node_id,
                        &transfer_id,
                        None,
                        false,
                        cx,
                    );
                }
            });
        });
        self.workspace_runtime
            .update(cx, |runtime, _| runtime.track_recovery_task(&root, task));
    }
    pub(in crate::workspace::sftp) fn spawn_sftp_transfer_launch(
        &self,
        launch: SftpTransferLaunch,
        cx: &App,
    ) {
        let tx = self.sftp_view().read(cx).worker_sender();
        self.sftp_workers(cx)
            .spawn_sftp_transfer_launch_with_sender(launch, tx);
    }

    pub(in crate::workspace::sftp) fn spawn_sftp_relay_launch(
        &self,
        launch: SftpRelayLaunch,
        cx: &App,
    ) {
        let tx = self.sftp_view().read(cx).worker_sender();
        self.sftp_workers(cx).spawn_sftp_relay_launch(launch, tx);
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
        self.sftp_workers_normal().control_transfer(control);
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
        self.sftp_workers_normal()
            .interrupt_node(self.sftp_view(), node_id, error, cx)
    }
}
