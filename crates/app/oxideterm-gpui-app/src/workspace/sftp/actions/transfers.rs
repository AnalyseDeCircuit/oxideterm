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
        self.sftp_workers()
            .discard_incomplete(self.sftp_view(), transfer_id, cx);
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
        self.sftp_workers().control_transfer(control);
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
        self.sftp_workers()
            .interrupt_node(self.sftp_view(), node_id, error, cx)
    }
}
