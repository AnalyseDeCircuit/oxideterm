use super::*;

impl WorkspaceApp {
    pub(in crate::workspace::sftp) fn push_sftp_toast(
        &self,
        title: String,
        description: Option<String>,
        variant: TerminalNoticeVariant,
        cx: &App,
    ) {
        self.push_workspace_notice(
            TerminalNotice {
                title,
                description,
                status_text: None,
                progress: None,
                variant,
            },
            cx,
        );
    }

    pub(in crate::workspace::sftp) fn close_sftp_dialog(&mut self, cx: &mut Context<Self>) {
        let delay = oxideterm_gpui_ui::motion::duration(
            &self.tokens,
            oxideterm_gpui_ui::motion::MotionDuration::Control,
        );
        if self
            .sftp_view()
            .update(cx, |sftp, cx| sftp.begin_dialog_exit(delay, cx))
        {
            self.ime_marked_text = None;
        }
    }

    pub(in crate::workspace::sftp) fn accept_sftp_dialog(&mut self, cx: &mut Context<Self>) {
        let submission = self
            .sftp_view()
            .update(cx, |state, cx| state.submit_dialog(&self.i18n, cx));
        match submission {
            SftpDialogSubmission::Wait => return,
            SftpDialogSubmission::Close => {}
            SftpDialogSubmission::ResolveConflict => {
                self.resolve_sftp_transfer_conflict(SftpConflictResolution::Rename, cx);
                return;
            }
            SftpDialogSubmission::UpdateBookmark {
                id,
                name,
                local_path,
                remote_path,
                sync_browsing,
            } => {
                let result = self.sftp_bookmarks.update(cx, |bookmarks, cx| {
                    bookmarks.update_bookmark(&id, name, local_path, remote_path, sync_browsing, cx)
                });
                if !self.sftp_bookmark_write_result(result, cx) {
                    return;
                }
            }
            SftpDialogSubmission::LocalNotice(notice) => self.push_workspace_notice(notice, cx),
            SftpDialogSubmission::Remote(mutation) => {
                let remote = match mutation.pane {
                    SftpPane::Local => self.sftp_pair_primary_remote_id(cx),
                    SftpPane::Remote => self.visible_sftp_remote_id(cx),
                };
                if let Some(backend) = remote
                    .as_ref()
                    .and_then(|remote| self.sftp_pane_backend(mutation.pane, remote, cx))
                {
                    let sender = self.sftp_view().read(cx).worker_sender();
                    if mutation.clear_selection {
                        self.clear_sftp_selection(mutation.pane, cx);
                    }
                    self.forwarding_runtime.spawn(async move {
                        let session = backend.mutation_session().await;
                        let _ = sender.send(mutation.execute(session).await);
                    });
                }
            }
            SftpDialogSubmission::Elevate {
                pane,
                remote_id,
                config,
                password,
                saved_credential,
            } => {
                let resolved_password = if let Some((scope_id, credential_id)) = saved_credential {
                    match self
                        .connection_store
                        .get_privilege_credential_secret(&scope_id, &credential_id)
                    {
                        Ok(secret) => {
                            let password =
                                zeroize::Zeroizing::new(secret.expose_secret().to_owned());
                            drop(secret);
                            Some(password)
                        }
                        Err(err) => {
                            self.sftp_view().update(cx, |sftp, cx| {
                                if let Some(SftpDialog::Elevate {
                                    submitting, error, ..
                                }) = sftp.dialog.as_mut()
                                {
                                    *submitting = false;
                                    *error = Some(oxideterm_sftp::SftpElevationError::Transport(
                                        err.to_string(),
                                    ));
                                }
                                cx.notify();
                            });
                            return;
                        }
                    }
                } else {
                    password
                };
                let (surface_id, view_generation, tx) = {
                    let sftp = self.sftp_view().read(cx);
                    let Some(surface_id) = sftp.current_surface_id else {
                        return;
                    };
                    (surface_id, sftp.view_generation, sftp.worker_sender())
                };
                self.sftp_workers(cx).spawn_sftp_elevation(
                    surface_id,
                    pane,
                    remote_id,
                    view_generation,
                    config,
                    resolved_password,
                    tx,
                );
                // Keep the dialog open in submitting state until `ElevationComplete` resolves.
                return;
            }
        }
        self.close_sftp_dialog(cx);
    }
}
