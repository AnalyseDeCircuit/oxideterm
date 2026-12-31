use super::external::open_path_in_external_app;
use super::*;

impl WorkspaceApp {
    pub(in crate::workspace) fn handle_sftp_editor_search_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(editor) = self
            .embedded_sftp_sidebar_dialog_view(cx)
            .unwrap_or_else(|| self.sftp_view().read(cx))
            .preview_editor
            .clone()
        else {
            return false;
        };
        if event.keystroke.key == "escape" && editor.read(cx).search_is_open() {
            return editor.update(cx, |editor, cx| editor.close_search(window, cx));
        }
        if crate::keybindings::keystroke_matches_action(
            &event.keystroke,
            "editor.find",
            &self.settings_store.settings().keybindings.overrides,
        ) {
            return editor.update(cx, |editor, cx| editor.open_search(cx));
        }
        false
    }

    pub(in crate::workspace) fn open_or_preview_sftp_file(
        &mut self,
        pane: SftpPane,
        file: &SftpFileEntry,
        cx: &mut Context<Self>,
    ) {
        self.open_sftp_preview_or_edit(pane, file, false, cx);
    }

    pub(in crate::workspace::sftp) fn open_sftp_file_for_direct_edit(
        &mut self,
        pane: SftpPane,
        file: &SftpFileEntry,
        cx: &mut Context<Self>,
    ) {
        self.open_sftp_preview_or_edit(pane, file, true, cx);
    }

    pub(in crate::workspace::sftp) fn open_sftp_file_with_default_editor(
        &mut self,
        pane: SftpPane,
        file: &SftpFileEntry,
        cx: &mut Context<Self>,
    ) {
        if file.file_type == SftpFileType::Directory {
            return;
        }
        let sftp_settings = &self.settings_store.settings().sftp;
        let resolved = sftp_settings.resolve_editor_for_filename(&file.name);
        match resolved {
            oxideterm_settings::SftpDefaultEditor::BuiltIn => {
                self.open_sftp_file_for_direct_edit(pane, file, cx);
            }
            oxideterm_settings::SftpDefaultEditor::SystemDefault => {
                self.open_sftp_file_in_external_editor(
                    pane,
                    file,
                    oxideterm_sftp::SftpExternalEditTarget::SystemDefault,
                    cx,
                );
            }
            oxideterm_settings::SftpDefaultEditor::Custom { id } => {
                if let Some(editor) = sftp_settings.find_external_editor(&id).cloned() {
                    self.open_sftp_file_in_external_editor(
                        pane,
                        file,
                        oxideterm_sftp::SftpExternalEditTarget::Custom {
                            id: editor.id,
                            name: editor.name,
                            executable: editor.executable,
                            args: editor.args,
                        },
                        cx,
                    );
                } else {
                    self.open_sftp_file_for_direct_edit(pane, file, cx);
                }
            }
        }
    }

    pub(in crate::workspace::sftp) fn open_sftp_file_in_external_editor(
        &mut self,
        pane: SftpPane,
        file: &SftpFileEntry,
        target: oxideterm_sftp::SftpExternalEditTarget,
        cx: &mut Context<Self>,
    ) {
        if file.file_type == SftpFileType::Directory {
            return;
        }
        let remote_id = match pane {
            SftpPane::Local => self.sftp_pair_primary_remote_id(cx),
            SftpPane::Remote => self.visible_sftp_remote_id(cx),
        };
        let Some(remote_id) = remote_id else {
            return;
        };
        let Some(backend) = self.sftp_pane_backend(pane, &remote_id, cx) else {
            return;
        };
        // Hold an independent SSH consumer lease so external editing survives closing terminal panes.
        let route_lease = self.lease_elevation_consumer(&remote_id);
        let sftp_settings = &self.settings_store.settings().sftp;
        let auto_upload = sftp_settings.external_edit_auto_upload;
        let conflict_action = sftp_settings.external_edit_conflict_action;
        let delivery = self.sftp_view().read(cx).worker_sender();
        self.sftp_external_edits.start_session(
            self.forwarding_runtime.as_ref(),
            oxideterm_gpui_sftp::native::SftpExternalEditLaunch {
                remote_id,
                remote_path: file.path.clone(),
                file_name: file.name.clone(),
                target,
                backend,
                route_lease,
                auto_upload,
                conflict_action,
                delivery,
            },
        );
    }

    fn open_sftp_preview_or_edit(
        &mut self,
        pane: SftpPane,
        file: &SftpFileEntry,
        open_in_editor: bool,
        cx: &mut Context<Self>,
    ) {
        if file.file_type == SftpFileType::Directory {
            let base = match pane {
                SftpPane::Local => self.sftp_view().read(cx).local_path.clone(),
                SftpPane::Remote => self.sftp_view().read(cx).remote_path.clone(),
            };
            self.set_sftp_path(pane, join_sftp_path(&base, &file.name), cx);
        } else if !open_in_editor
            && std::path::Path::new(&file.name)
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| {
                    ext.eq_ignore_ascii_case("sqlite") || ext.eq_ignore_ascii_case("sqlite3")
                })
        {
            // Explicit SQLite extensions open directly in the built-in read-only workbench
            // (reusing SFTP SnapshotDir + WAL consistency checks) without touching PluginFilePreview.
            self.open_sftp_file_in_sqlite_active_window(pane, file, cx);
        } else if pane == SftpPane::Remote {
            // The backend may recognize an executable by its header even without an extension.
            let plugin_preview = {
                let plugins = self.plugin_entity.clone();
                let runtime = self.forwarding_runtime.clone();
                let tokens = self.tokens;
                let i18n = self.i18n.clone();
                Some(cx.new(|cx| {
                    super::super::super::plugin_preview::PluginFilePreview::new(
                        plugins, runtime, tokens, i18n, cx,
                    )
                }))
            };
            let plugin_preview = plugin_preview.map(|view| {
                SftpDocumentPreview::new(
                    view,
                    crate::workspace::plugin_preview::PluginFilePreview::set_source,
                )
            });
            let generation = self.sftp_view().update(cx, |sftp, cx| {
                if open_in_editor {
                    sftp.begin_remote_direct_edit(pane, file, plugin_preview, cx)
                } else {
                    sftp.begin_remote_preview(pane, file, plugin_preview, cx)
                }
            });
            self.spawn_remote_sftp_preview(file.path.clone(), generation, cx);
        }
    }

    pub(in crate::workspace::sftp) fn download_sftp_preview(
        &self,
        name: &str,
        cx: &mut Context<Self>,
    ) {
        let Some(remote_id) = self.visible_sftp_remote_id(cx) else {
            return;
        };
        let protocol = self.transfer_protocol_for_remote(&remote_id);
        if let Some(launch) = self.sftp_view().update(cx, |state, cx| {
            state.prepare_preview_download(
                remote_id,
                name,
                self.settings_store.settings().sftp.conflict_action,
                protocol,
                cx,
            )
        }) {
            self.spawn_sftp_transfer_launch(launch, cx);
        }
    }

    pub(in crate::workspace::sftp) fn open_sftp_preview_external(
        &mut self,
        path: &str,
        cx: &mut Context<Self>,
    ) {
        let audit = oxideterm_audit::AuditContext::current().map(|mut context| {
            context.source = oxideterm_audit::AuditSource::User;
            context.target = Some(oxideterm_audit::redact(path));
            context.operation(
                oxideterm_audit::AuditCategory::File,
                "file_external_open",
                Some("local_application_launch"),
            )
        });
        let result = open_path_in_external_app(path);
        if let Some(audit) = audit {
            audit.finish(
                if result.is_ok() {
                    oxideterm_audit::AuditOutcome::Sent
                } else {
                    oxideterm_audit::AuditOutcome::Failed
                },
                oxideterm_audit::AuditEvidence::Dispatch,
                None,
                None,
            );
        }
        if let Err(error) = result {
            let error = format!(
                "{}: {}",
                self.i18n.t("sftp.toast.open_external_failed"),
                error
            );
            self.sftp_view().update(cx, |sftp, cx| {
                sftp.preview_error = Some(error);
                cx.notify();
            });
        }
    }

    fn spawn_remote_sftp_preview(&self, path: String, generation: u64, cx: &mut Context<Self>) {
        let pane = self
            .sftp_view()
            .read(cx)
            .preview_pane
            .unwrap_or(SftpPane::Remote);
        let remote_id = match pane {
            SftpPane::Local => self.sftp_pair_primary_remote_id(cx),
            SftpPane::Remote => self.visible_sftp_remote_id(cx),
        };
        let Some(backend) = remote_id.and_then(|id| self.sftp_pane_backend(pane, &id, cx)) else {
            let message = self.i18n.t("sftp.preview.network_error");
            self.sftp_view().update(cx, |state, cx| {
                if generation == state.preview_generation {
                    state.preview_loading = false;
                    state.preview_hex_loading_more = false;
                    state.preview_error = Some(message);
                    cx.notify();
                }
            });
            return;
        };
        let tx = self.sftp_view().read(cx).worker_sender();
        let max_preview_size = self.settings_store.settings().sftp.sftp_preview_max_bytes();
        let task = self
            .sftp_workers(cx)
            .preview(backend, path, max_preview_size, generation, tx);
        self.sftp_view()
            .update(cx, |sftp, _| sftp.preview_load_task = Some(task));
    }

    pub(in crate::workspace::sftp) fn spawn_remote_sftp_preview_hex(
        &self,
        path: String,
        offset: u64,
        generation: u64,
        cx: &mut Context<Self>,
    ) {
        let pane = self
            .sftp_view()
            .read(cx)
            .preview_pane
            .unwrap_or(SftpPane::Remote);
        let remote_id = match pane {
            SftpPane::Local => self.sftp_pair_primary_remote_id(cx),
            SftpPane::Remote => self.visible_sftp_remote_id(cx),
        };
        let Some(backend) = remote_id.and_then(|id| self.sftp_pane_backend(pane, &id, cx)) else {
            let message = self.i18n.t("sftp.preview.network_error");
            self.sftp_view().update(cx, |state, cx| {
                if generation == state.preview_generation {
                    state.preview_loading = false;
                    state.preview_hex_loading_more = false;
                    state.preview_error = Some(message);
                    cx.notify();
                }
            });
            return;
        };
        let tx = self.sftp_view().read(cx).worker_sender();
        let task = self
            .sftp_workers(cx)
            .preview_hex(backend, path, offset, generation, tx);
        self.sftp_view()
            .update(cx, |state, _| state.preview_load_task = Some(task));
    }
    pub(in crate::workspace) fn spawn_remote_sftp_preview_save(
        &self,
        expected_version: Option<String>,
        path: String,
        content: Arc<str>,
        encoding: Arc<str>,
        line_ending: TextLineEnding,
        has_bom: bool,
        generation: u64,
        tx: delivery::ActiveDeliverySender<SftpWorkerResult>,
        cx: &App,
    ) -> bool {
        let pane = self
            .sftp_view()
            .read(cx)
            .preview_pane
            .unwrap_or(SftpPane::Remote);
        let remote_id = match pane {
            SftpPane::Local => self.sftp_pair_primary_remote_id(cx),
            SftpPane::Remote => self.visible_sftp_remote_id(cx),
        };
        let Some(remote_id) = remote_id else {
            return false;
        };
        let Some(backend) = self.sftp_pane_backend(pane, &remote_id, cx) else {
            return false;
        };
        self.sftp_workers(cx).preview_save(
            backend,
            expected_version,
            path,
            content,
            encoding,
            line_ending,
            has_bom,
            generation,
            tx,
        )
    }
}
