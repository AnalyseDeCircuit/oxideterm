use super::*;
use oxideterm_gpui_settings_view::connections_page::ConnectionRequest;

impl WorkspaceApp {
    pub(in crate::workspace) fn render_settings_managed_key_dialog(
        &self,
        cx: &App,
    ) -> Option<AnyElement> {
        self.settings_workspace
            .read(cx)
            .managed_key_dialog_open()
            .then(|| {
                self.settings_views
                    .managed_key_dialog_view
                    .clone()
                    .into_any_element()
            })
    }

    pub(in crate::workspace) fn render_settings_ssh_config_import_dialog(
        &self,
        cx: &App,
    ) -> Option<AnyElement> {
        self.settings_workspace
            .read(cx)
            .ssh_config_import_dialog_open()
            .then(|| {
                self.settings_views
                    .ssh_import_dialog_view
                    .clone()
                    .into_any_element()
            })
    }

    fn prepare_discovery_edit(
        &mut self,
        source: &mut oxideterm_discovery::DiscoverySource,
        cx: &mut Context<Self>,
    ) -> bool {
        if source.id.is_empty() {
            source.id = uuid::Uuid::new_v4().to_string();
            return true;
        }
        // A second window may have deleted the source while this editor was open.
        if self
            .discovery
            .source(&source.id)
            .is_some_and(|saved| !saved.removal_pending)
        {
            return true;
        }
        self.report_discovery_failure(oxideterm_discovery::DiscoveryFailure::StaleTarget, cx);
        false
    }

    pub(super) fn handle_connection_page_request(
        &mut self,
        request: ConnectionRequest,
        cx: &mut Context<Self>,
    ) {
        match request {
            ConnectionRequest::SaveDiscovery {
                mut source,
                secrets,
            } => {
                if self.prepare_discovery_edit(&mut source, cx) {
                    self.save_discovery_source(source, secrets, cx);
                }
            }
            ConnectionRequest::RunDiscoverySourceAction {
                source_id,
                action_id,
            } => self.run_discovery_source_action(source_id, action_id, cx),
            ConnectionRequest::DeleteDiscovery(id) => self.delete_discovery_source(&id, cx),
            ConnectionRequest::SetDiscoveryEnabled(id, enabled) => {
                let mut saved = self.settings_store.clone();
                if saved.set_discovery_source_enabled(&id, enabled).is_ok() {
                    self.reconcile_discovery_sources(cx);
                    cx.notify();
                } else {
                    self.push_command_palette_toast(
                        self.i18n.t("settings_view.discovery.title"),
                        Some(self.i18n.t("settings_view.discovery.toggle_failed")),
                        TerminalNoticeVariant::Error,
                        cx,
                    );
                }
            }
            ConnectionRequest::RefreshDiscovery(id) => self.discovery.request_directory(&id, true),
            ConnectionRequest::LoadHosts(enabled) => {
                self.edit_settings(
                    |settings| set_ssh_config_auto_load_hosts(settings, enabled),
                    cx,
                );
                self.refresh_session_manager_ssh_config_hosts(cx);
                if self.command_palette.read(cx).is_open() {
                    self.load_command_palette_ssh_config_hosts(cx);
                }
            }
            ConnectionRequest::UseSshAgent(enabled) => {
                self.edit_settings(|settings| settings.ssh_config.use_ssh_agent = enabled, cx);
                self.sync_ssh_config_sync_service();
            }
            ConnectionRequest::SyncHosts(enabled) => {
                self.edit_settings(
                    |settings| set_ssh_config_auto_sync_hosts(settings, enabled),
                    cx,
                );
                self.sync_ssh_config_sync_service();
            }
            ConnectionRequest::ProxyCommand(enabled) => {
                self.edit_settings(
                    |settings| set_ssh_config_allow_proxy_command(settings, enabled),
                    cx,
                );
            }
            ConnectionRequest::OpenSsh => self.open_settings_ssh_config_import_dialog(cx),
            ConnectionRequest::CloseSsh => self.close_settings_ssh_config_import_dialog(cx),
            ConnectionRequest::ExportSshConfig => {
                let connections = self.connection_store.connections().to_vec();
                let logins = self
                    .connection_store
                    .ssh_login_credentials()
                    .iter()
                    .map(|p| p.portable())
                    .collect();
                self.settings_workspace.update(cx, |s, cx| {
                    s.export_ssh_config(connections, logins, &self.i18n, cx)
                });
            }
            ConnectionRequest::CloseKey => self.close_managed_key_dialog(cx),
            ConnectionRequest::PickKey => self
                .settings_workspace
                .update(cx, |s, cx| s.pick_managed_key_file(&self.i18n, cx)),
            ConnectionRequest::GenerateKey => self.start_settings_managed_key_generate(cx),
            ConnectionRequest::PickImport(directory) => {
                self.settings_workspace.update(cx, |s, cx| {
                    s.pick_connection_import(&self.i18n, directory, cx)
                })
            }
            ConnectionRequest::PickAiImportDocs => self
                .settings_workspace
                .update(cx, |s, cx| s.pick_ai_import_docs(&self.i18n, cx)),
            ConnectionRequest::ClearFooterFocus => self.clear_standard_confirm_focus(),
            ConnectionRequest::Local(action) => {
                let ai_settings = self.settings_store.settings().ai.clone();
                let runtime = self.forwarding_runtime.clone();
                let changed = self.settings_workspace.update(cx, |settings, cx| {
                    settings.apply_connection_action(
                        action,
                        &mut self.connection_store,
                        &ai_settings,
                        self.settings_store.settings().ssh_config.use_ssh_agent,
                        runtime,
                        &self.i18n,
                        cx,
                    )
                });
                if changed {
                    self.queue_cloud_sync_dirty_refresh(cx);
                }
            }
        }
    }
    pub(in crate::workspace) fn sync_ssh_config_sync_service(&mut self) {
        let settings = &self.settings_store.settings().ssh_config;
        let enabled = settings.auto_sync_hosts;
        let use_agent = settings.use_ssh_agent;
        if self.ssh_config_sync_service.as_ref().map(|s| s.use_agent)
            == enabled.then_some(use_agent)
        {
            return;
        }
        self.ssh_config_sync_service.take();
        self.ssh_config_sync_service = enabled.then(|| {
            oxideterm_connections::SshConfigSyncService::start_with_policy(
                self.connection_store.path().to_path_buf(),
                oxideterm_connections::default_ssh_config_path(),
                Duration::from_secs(10),
                use_agent,
            )
        });
    }

    pub(in crate::workspace) fn open_settings_ssh_config_import_dialog(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        self.settings_workspace.update(cx, |settings, cx| {
            settings.open_ssh_config_import_dialog(cx);
        });
        self.reset_standard_confirm_focus();
    }

    pub(in crate::workspace) fn close_settings_ssh_config_import_dialog(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        self.clear_standard_confirm_focus();
        let delay = oxideterm_gpui_ui::motion::duration(
            &self.tokens,
            oxideterm_gpui_ui::motion::MotionDuration::Overlay,
        );
        self.settings_workspace.update(cx, |settings, cx| {
            settings.close_ssh_config_import_dialog(delay, cx);
        });
    }

    pub(in crate::workspace) fn close_managed_key_dialog(&mut self, cx: &mut Context<Self>) {
        self.clear_standard_confirm_focus();
        let delay = oxideterm_gpui_ui::motion::duration(
            &self.tokens,
            oxideterm_gpui_ui::motion::MotionDuration::Overlay,
        );
        self.settings_workspace.update(cx, |settings, cx| {
            settings.close_managed_key_dialog(delay, cx);
        });
    }

    pub(in crate::workspace) fn start_settings_managed_key_generate(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        let Some(request) = self
            .settings_workspace
            .update(cx, |settings, cx| settings.begin_managed_key_generate(cx))
        else {
            return;
        };
        let algorithm = request.algorithm;
        let name = request.name;
        let comment = request.comment;
        let passphrase = request.passphrase;
        cx.spawn(async move |workspace, cx| {
            // Run cryptographic key generation off the UI thread so RSA-4096 never stalls frames.
            let generated = cx
                .background_executor()
                .spawn(async move {
                    let material = oxideterm_connections::generate_openssh_keypair(
                        algorithm,
                        comment.as_deref(),
                        passphrase.as_ref(),
                    )?;
                    Ok::<_, anyhow::Error>((material.private_key, passphrase))
                })
                .await;
            let _ = workspace.update(cx, |app, cx| {
                let outcome = generated
                    .and_then(|(private_key, passphrase)| {
                        app.connection_store.create_generated_managed_ssh_key(
                            private_key,
                            name,
                            passphrase,
                        )
                    })
                    .map(|info| {
                        app.queue_cloud_sync_dirty_refresh(cx);
                        app.i18n
                            .t("settings_view.ssh_keys.generate_success")
                            .replace("{{name}}", &info.name)
                    })
                    .map_err(|error| error.to_string());
                app.settings_workspace.update(cx, |settings, cx| {
                    settings.finish_managed_key_generate(outcome, cx);
                });
                cx.notify();
            });
        })
        .detach();
    }
}
