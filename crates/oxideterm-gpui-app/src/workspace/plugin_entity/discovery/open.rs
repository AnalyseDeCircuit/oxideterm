use super::*;
use crate::workspace::discovery::DiscoveryReconnect;
use oxideterm_connections::ConnectionStore;
use oxideterm_gpui_connections::SshAuthTab;
use oxideterm_settings::{DiscoverySshAuth, DiscoverySshPreferences};

fn apply_discovered_ssh_preferences(
    prefs: &DiscoverySshPreferences,
    form: &mut NewConnectionForm,
    store: &ConnectionStore,
    passphrase: Option<zeroize::Zeroizing<String>>,
) -> Result<(), &'static str> {
    if let Some(id) = &prefs.shared_credential_id {
        store
            .ssh_login_credential(id)
            .and_then(|c| c.validate().ok())
            .ok_or("settings_view.ssh_login.unavailable")?;
        form.select_login_credential(Some(id.clone()));
        form.identity_agent = prefs.identity_agent.clone().unwrap_or_default();
    } else {
        form.select_login_credential(None);
        form.auth_tab = match &prefs.auth {
            DiscoverySshAuth::Password => SshAuthTab::Password,
            DiscoverySshAuth::DefaultKey => SshAuthTab::DefaultKey,
            DiscoverySshAuth::KeyFile(path) => {
                form.key_path.clone_from(path);
                SshAuthTab::SshKey
            }
            DiscoverySshAuth::Certificate {
                key_path,
                cert_path,
            } => {
                form.key_path.clone_from(key_path);
                form.cert_path.clone_from(cert_path);
                SshAuthTab::Certificate
            }
            DiscoverySshAuth::ManagedKey(id) => {
                store
                    .managed_ssh_key_metadata(id)
                    .map_err(|_| "ssh.form.managed_key_required")?;
                form.managed_key_id.clone_from(id);
                SshAuthTab::ManagedKey
            }
            DiscoverySshAuth::Agent => {
                form.identity_agent = prefs.identity_agent.clone().unwrap_or_default();
                SshAuthTab::Agent
            }
            DiscoverySshAuth::TwoFactor => SshAuthTab::TwoFactor,
        };
        if let Some(mut passphrase) = passphrase {
            form.passphrase = std::mem::take(&mut *passphrase);
        }
    }
    if let Some(id) = &prefs.totp_credential_id
        && !store
            .totp_credentials()
            .iter()
            .any(|entry| entry.enabled && entry.id == *id)
    {
        return Err("settings_view.totp.unavailable");
    }
    form.totp_credential_id
        .clone_from(&prefs.totp_credential_id);
    Ok(())
}

fn can_connect_with_preset(prefs: &DiscoverySshPreferences, login: Option<&str>) -> bool {
    prefs.skip_connection_form && login.is_some_and(|name| !name.trim().is_empty())
}

impl WorkspaceApp {
    pub(in crate::workspace) fn open_process_discovery_target(
        &mut self,
        source: DiscoverySource,
        target_id: String,
        open_request: Arc<()>,
        reconnect: Option<DiscoveryReconnect>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_process_discovery(source, target_id, open_request, reconnect, None, window, cx);
    }

    pub(in crate::workspace) fn open_process_discovery(
        &mut self,
        mut source: DiscoverySource,
        target_id: String,
        open_request: Arc<()>,
        reconnect: Option<DiscoveryReconnect>,
        mcp: Option<oxideterm_public_mcp_host::DiscoveryTerminalOpen>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(plugin) = source.plugin_id.as_deref() else {
            if let Some(op) = &mcp {
                op.fail("The discovery provider is unavailable");
            }
            return;
        };
        let Some(process) = self
            .plugin_entity
            .read(cx)
            .discovery_process(plugin, &source.provider_id)
        else {
            if let Some(op) = &mcp {
                op.fail("The discovery provider is unavailable");
            }
            return self.report_discovery_open_failure(DiscoveryFailure::Unavailable, cx);
        };
        source.apply_ssh_policy(&process.definition);
        let Some(epoch) = self.discovery.epoch(&source.id) else {
            if let Some(op) = &mcp {
                op.fail("Access to the discovery provider is no longer available");
            }
            return self.report_discovery_open_failure(DiscoveryFailure::PermissionDenied, cx);
        };
        let Some(target) = self
            .discovery
            .snapshot(&source.id)
            .and_then(|s| s.targets.iter().find(|t| t.id == target_id).cloned())
        else {
            if let Some(op) = &mcp {
                op.fail("The discovery target is no longer available");
            }
            return self.report_discovery_open_failure(DiscoveryFailure::StaleTarget, cx);
        };
        // Selections and the handoff must keep the directory grant that started this request.
        let selected_origin =
            oxideterm_discovery::DiscoveryOrigin::new(source.id.clone(), target_id.clone(), epoch)
                .with_target_revision(&self.discovery, target.target_revision.clone());
        let Some(tracking) = self.discovery.track_open(&source.id, epoch) else {
            if let Some(op) = &mcp {
                op.fail("The discovery target is no longer available");
            }
            return self.report_discovery_open_failure(DiscoveryFailure::StaleTarget, cx);
        };
        let instance_id = selected_origin.instance_id.clone();
        if let Some(op) = &mcp {
            if !op.target.is_current() || op.is_finished() {
                return;
            }
            op.bind_instance(instance_id.clone());
        }
        let lifetime = Arc::new(());
        let validity = match &reconnect {
            Some(DiscoveryReconnect::Ssh(_, _, token)) => token.child_token(),
            _ => mcp
                .as_ref()
                .map(|op| op.cancel_transport.child_token())
                .unwrap_or_default(),
        };
        let waiting_pane = if let Some(DiscoveryReconnect::Terminal(pane_id, session)) = &reconnect
        {
            let Some(pane) = self
                .tab_host
                .read(cx)
                .terminal_pane_for_target(*pane_id, *session)
            else {
                return;
            };
            let cancel = validity.clone();
            let subscription = pane.update(cx, |pane, cx| {
                pane.set_ssh_reconnect_pending(true, cx);
                cx.on_release(move |_, _| cancel.cancel())
            });
            Some((pane.downgrade(), subscription))
        } else {
            None
        };
        self.plugin_entity.update(cx, |entity, _| {
            let entries = &mut entity.discovery_instances.entries;
            entries.retain(|_, e| e.owner.strong_count() != 0 || e.terminal.is_some());
            entries.insert(
                instance_id.clone(),
                OpenInstance {
                    plugin: process.plugin.clone(),
                    generation: process.generation,
                    target: target_id.clone(),
                    provider: source.provider_id.clone(),
                    source: source.id.clone(),
                    cancel: validity.clone(),
                    terminal: None,
                    cleanup: None,
                    owner: Arc::downgrade(&lifetime),
                    host_ssh: None,
                },
            );
        });
        let mut cleanup = InstanceCleanup {
            _lifetime: lifetime,
            process: process.clone(),
            source_id: source.id.clone(),
            instance_id: instance_id.clone(),
            stage: CleanupStage::None,
            tracking: Some(tracking),
        };
        let i18n = self.i18n.clone();
        let discovery = self.discovery.clone();
        let secret_store = self.ai.state.read(cx).key_store().clone();
        let op_token = validity.child_token();
        let operation = op_token.clone().drop_guard();
        let mut seen = HashSet::new();
        let mut selection = None::<(String, String)>;
        let open = cx.spawn_in(window, async move |workspace, cx| {
            let _operation = operation;
            let current = || {
                !validity.is_cancelled()
                    && !process.live.is_cancelled()
                    && selected_origin.can_handshake()
            };
            let invalidated = async {
                tokio::select! {
                    _ = validity.cancelled() => {},
                    _ = process.live.cancelled() => {},
                    _ = selected_origin.binding_changed() => {},
                }
                op_token.cancel();
            };
            tokio::pin!(invalidated);
            let failure = loop {
                if !current() {
                    break DiscoveryFailure::StaleTarget;
                }
                let (continuation, option_id) = selection.take().unzip();
                let request = DiscoveryRequest::PrepareOpen {
                    instance_id: instance_id.clone(),
                    target_id: target_id.clone(),
                    config: source.config.clone(),
                    continuation,
                    option_id,
                };
                cleanup.stage = CleanupStage::Choosing;
                let response = tokio::select! {
                    _ = &mut invalidated => break DiscoveryFailure::StaleTarget,
                    value = process.call_cancellable(&source.id, request, NATIVE_PLUGIN_LIFECYCLE_TIMEOUT,
                        Some(op_token.clone())) => value,
                };
                let open = match response {
                    Ok(DiscoveryReply::Open(open)) => open,
                    failure => {
                        if !current() {
                            break DiscoveryFailure::StaleTarget;
                        }
                        let reason = failure
                            .err()
                            .unwrap_or(DiscoveryFailure::InvalidResponse);
                        discovery.report_failure(&source.id, epoch, reason.clone());
                        break reason;
                    }
                };
                match open {
                    DiscoveryOpen::Choose {
                        title_key,
                        continuation,
                        options,
                    } => {
                        if !current() {
                            break DiscoveryFailure::StaleTarget;
                        }
                        if !seen.insert(continuation.clone()) {
                            break DiscoveryFailure::InvalidResponse;
                        }
                        let translations = &process.definition.form.translations;
                        let title = translations
                            .get(plugin_ui::native_plugin_locale_tag(i18n.locale()))
                            .or_else(|| translations.get("en"))
                            .and_then(|messages| messages.get(title_key.trim_start_matches('@')))
                            .cloned()
                            .unwrap_or(title_key);
                        let answer = if let Some(op) = &mcp {
                            let prompt = workspace.update_in(cx, |this, window, cx| {
                                if this.public_discovery_prompt_busy(window, None, cx) {
                                    return None;
                                }
                                use oxideterm_gpui_ui::choice_dialog::{ChoiceDialog, try_cancellable_choice_dialog};
                                try_cancellable_choice_dialog(this.tokens, ChoiceDialog {
                                    title, description: Some(source.name.clone()),
                                    choices: options.iter().map(|option| option.label.clone()).collect(),
                                    cancel: i18n.t("common.actions.cancel"),
                                    confirm: i18n.t("common.actions.confirm"),
                                }, window, cx)
                            });
                            let Ok(Some((response, dismiss))) = prompt else {
                                op.fail("The workspace is busy with another prompt");
                                return;
                            };
                            op.set_stage("waiting_for_user");
                            tokio::select! {
                                _ = &mut invalidated => {
                                    let _ = workspace.update(cx, |_, cx| dismiss(cx));
                                    break DiscoveryFailure::StaleTarget;
                                }
                                answer = response => answer,
                            }
                        } else {
                            let prompt = workspace.update_in(cx, |_, window, cx| {
                                let cancel = i18n.t("common.actions.cancel");
                                let mut answers = options.iter().map(|o| o.label.as_str()).collect::<Vec<_>>();
                                answers.push(&cancel);
                                window.prompt(gpui::PromptLevel::Info, &title, Some(&source.name), &answers, cx)
                            });
                            let Ok(prompt) = prompt else { return; };
                            tokio::select! {
                                _ = &mut invalidated => break DiscoveryFailure::StaleTarget,
                                answer = prompt => answer.ok(),
                            }
                        };
                        let Some(option) = answer.and_then(|n| options.get(n)) else {
                            if let Some(op) = &mcp { op.cancel(); }
                            return;
                        };
                        selection = Some((continuation, option.id.clone()));
                    }
                    DiscoveryOpen::Ready { owner, launch } => {
                        cleanup.stage = match owner {
                            DiscoveryOwner::Host => CleanupStage::None,
                            DiscoveryOwner::Provider => CleanupStage::Provider,
                        };
                        if !current() {
                            break DiscoveryFailure::StaleTarget;
                        }
                        let mut reconnect_from = None;
                        if matches!((&reconnect, &launch), (Some(DiscoveryReconnect::Terminal(..)), DiscoveryLaunch::Ssh { .. })) {
                            break DiscoveryFailure::InvalidResponse;
                        }
                        if let Some(DiscoveryReconnect::Ssh(node, previous, _)) = &reconnect {
                            let comparison = match &launch {
                                DiscoveryLaunch::Ssh { session_identity, .. } =>
                                    previous.same_access_identity(&selected_origin.clone().with_session_identity(session_identity.clone())),
                                DiscoveryLaunch::Terminal { .. } => None,
                            };
                            if comparison == Some(true) {
                                reconnect_from = Some((node.0.clone(), previous.instance_id.clone()));
                            } else if comparison != Some(false) || seen.is_empty() {
                                let Ok(prompt) = workspace.update_in(cx, |_, window, cx| {
                                    let cancel = i18n.t("common.actions.cancel");
                                    let open = i18n.t("settings_view.discovery.separate_session");
                                    window.prompt(gpui::PromptLevel::Info, &i18n.t("settings_view.discovery.identity_changed"),
                                        Some(&target.label), &[cancel.as_str(), open.as_str()], cx)
                                }) else { return; };
                                tokio::select! {
                                    _ = &mut invalidated => break DiscoveryFailure::StaleTarget,
                                    answer = prompt => if !matches!(answer, Ok(1)) { return; }
                                }
                            }
                            if !workspace.update_in(cx, |this, _, _| {
                                !this.node_connection_is_active_or_connecting(node)
                                    && this.node_router.runtime_store().discovery_origin(node).as_ref() == Some(previous)
                            }).unwrap_or(false) || !current() {
                                break DiscoveryFailure::StaleTarget;
                            }
                        }
                        let title = match &mcp {
                            Some(op) => op.title.clone().unwrap_or_else(|| format!("{} · {}", op.target.source_name, op.target.label)),
                            None => format!("{} · {}", source.name, target.label),
                        };
                        match launch {
                            DiscoveryLaunch::Terminal { args } => {
                                let _ = workspace.update_in(cx, |this, window, cx| {
                                    if !current() {
                                        if let Some(op) = &mcp { op.fail("The discovery target is no longer available"); }
                                        return this.report_discovery_open_failure(DiscoveryFailure::StaleTarget, cx);
                                    }
                                    let Some(lease) = this.discovery.acquire(&source.id, epoch) else {
                                        if let Some(op) = &mcp { op.fail("The discovery target is no longer available"); }
                                        return this.report_discovery_open_failure(DiscoveryFailure::StaleTarget, cx);
                                    };
                                    let path = this
                                        .plugin_entity
                                        .read(cx)
                                        .registry()
                                        .plugins()
                                        .iter()
                                        .find(|p| p.manifest.id == process.plugin)
                                        .and_then(|p| {
                                            plugin_runtime::resolve_process_runtime_entry(
                                                &p.install_dir,
                                                process.definition.terminal_entry.as_deref()?,
                                            )
                                            .ok()
                                        });
                                    let Some(path) = path else {
                                        if let Some(op) = &mcp { op.fail("The discovery terminal program is unavailable"); }
                                        return this
                                            .report_discovery_open_failure(DiscoveryFailure::Unavailable, cx);
                                    };
                                    let shell =
                                        oxideterm_terminal::ShellInfo::new(&process.plugin, &title, path)
                                            .with_args(args);
                                    let config = LocalPtyConfig {
                                        shell: Some(shell),
                                        load_profile: false,
                                        ..Default::default()
                                    };
                                    let fresh = reconnect.is_none();
                                    let state = this.public_mcp.state.clone();
                                    let mut opened_session = None;
                                    let launch = |this: &mut WorkspaceApp, window: &mut Window, cx: &mut Context<WorkspaceApp>| {
                                        let (session, terminal) = if let Some(DiscoveryReconnect::Terminal(pane, session)) = reconnect {
                                            this.reconnect_discovery_terminal(pane, session, config, cx)
                                                .map(|terminal| (session, terminal))
                                        } else {
                                            this.create_discovery_terminal_tab(config, &source, target.label.clone(), title.clone(), window, cx)
                                                .map_err(|_| DiscoveryFailure::Unavailable)
                                        }?;
                                        opened_session = Some(session);
                                        this.plugin_entity.update(cx, |entity, _| {
                                            let Some(entry) = entity.discovery_instances.entries.get_mut(&instance_id) else {
                                                terminal.lock().shutdown();
                                                return Err(DiscoveryFailure::StaleTarget);
                                            };
                                            entry.terminal = Some(terminal);
                                            entry.cleanup = Some((cleanup, lease));
                                            Ok(())
                                        })?;
                                        Ok::<_, DiscoveryFailure>(session)
                                    };
                                    if let Some(op) = &mcp {
                                        // Cancellation and launch share one decision. A cancelled request cannot spawn a PTY.
                                        let delivered = op.finish(&state, || {
                                            let session = launch(this, window, cx)
                                                .map_err(|_| "The discovery provider terminal could not be opened")?;
                                            this.mark_public_mcp_terminal_created(session, &op.client, cx);
                                            let pane = this.terminal_pane_for_session(session, cx).ok_or("The new terminal is unavailable")?;
                                            let (cols, rows) = op.grid;
                                            pane.update(cx, |pane, cx| pane.resize_grid(cols.into(), rows.into(), cx))
                                                .map_err(|_| "The terminal could not apply its requested size")?;
                                            op.pty_delivery_authority(&state)?;
                                            this.register_public_mcp_discovery_terminal(&op.client, session, title.clone(), cx)
                                                .map_err(|_| "The new terminal could not be delivered")
                                        });
                                        if !delivered {
                                            if let Some(session) = opened_session { this.close_terminal_session(session, window, cx); }
                                            return;
                                        }
                                    } else {
                                        match launch(this, window, cx) {
                                            Ok(session) if fresh => this.mark_manual_terminal_created(session, cx),
                                            Ok(_) => {},
                                            Err(reason) => return this.report_discovery_open_failure(reason, cx),
                                        }
                                    }
                                    let Some(session_id) = opened_session else { return; };
                                    if let Some(location) =
                                        this.tab_host.read(cx).terminal_location(session_id)
                                        && let Some(pane) = this
                                            .tab_host
                                            .read(cx)
                                            .terminal_pane_for_target(location.pane_id, session_id)
                                    {
                                        pane.update(cx, |pane, cx| {
                                            pane.set_discovery_reopen_label(
                                                i18n.t("settings_view.discovery.reopen"),
                                                cx,
                                            )
                                        });
                                        this.refresh_terminal_trigger_pane(location.pane_id, cx);
                                    }
                                });
                            }
                            DiscoveryLaunch::Ssh {
                                endpoint,
                                username: login,
                                allow_reuse_on_open,
                                asset_session,
                                session_identity,
                            } => {
                                if let Some(op) = &mcp {
                                    if !workspace.update(cx, |this, _| op.require_ssh(&this.public_mcp.state)).unwrap_or(false) {
                                        return;
                                    }
                                    op.set_stage("connecting");
                                }
                                let (host, port) = (endpoint.host, endpoint.port.get());
                                let passphrase = if let Some(account) = source.ssh_preferences.passphrase_account(&source.id) {
                                    let store = secret_store.clone();
                                    match process.runtime.spawn_blocking(move || store.get_provider_key(&account)).await {
                                        Ok(Ok(Some(value))) => Some(value),
                                        _ => {
                                            if let Some(op) = &mcp { op.fail("The configured SSH credential is unavailable"); }
                                            let _ = workspace.update_in(cx, |this, _, cx| {
                                                if current() {
                                                    this.report_discovery_open_error(i18n.t("settings_view.discovery.passphrase_unavailable"), cx);
                                                }
                                            });
                                            return;
                                        }
                                    }
                                } else {
                                    None
                                };
                                let use_preset = can_connect_with_preset(
                                    &source.ssh_preferences, login.as_deref(),
                                );
                                let _ = workspace.update_in(cx, |this, window, cx| {
                                    if !current() {
                                        if let Some(op) = &mcp { op.fail("The discovery target is no longer available"); }
                                        return this.report_discovery_open_failure(DiscoveryFailure::StaleTarget, cx);
                                    }
                                    let mut form = NewConnectionForm::default();
                                    if let Err(key) = apply_discovered_ssh_preferences(&source.ssh_preferences, &mut form, &this.connection_store, passphrase)
                                    {
                                        if let Some(op) = &mcp { op.fail("The discovery SSH configuration is unavailable"); }
                                        return this.report_discovery_open_error(i18n.t(key), cx);
                                    }
                                    form.host = host.clone();
                                    form.port = port.to_string();
                                    form.name = title;
                                    form.username = login.clone().unwrap_or_default();
                                    form.save_connection = false;
                                    form.save_password = false;
                                    let resources: Arc<dyn Send + Sync> = match owner {
                                        // A host-owned transport keeps its source reservation without retaining the plugin runtime.
                                        DiscoveryOwner::Host => Arc::new((cleanup._lifetime.clone(), cleanup.tracking.take())),
                                        DiscoveryOwner::Provider => Arc::new(cleanup),
                                    };
                                    let mut origin = selected_origin
                                        .clone()
                                        .with_instance(
                                            instance_id.clone(),
                                            validity.clone(),
                                            resources,
                                        )
                                        .with_directory_reuse(allow_reuse_on_open, process.live.clone())
                                        .with_asset_session(asset_session)
                                        .with_session_identity(session_identity)
                                        .with_open_request(open_request, mcp.as_ref().map(|op| Arc::new(op.clone()) as Arc<dyn oxideterm_discovery::DiscoveryOpenObserver>))
                                        .with_endpoint(host, port, login);
                                    origin.reconnect_from = reconnect_from;
                                    if owner == DiscoveryOwner::Host {
                                        this.plugin_entity.update(cx, |entity, _| {
                                            if let Some(instance) = entity.discovery_instances.entries.get_mut(&instance_id) {
                                                instance.host_ssh = Some(origin.observe_establishment());
                                            }
                                        });
                                    }
                                    form.discovery_origin = Some(origin);
                                    if use_preset {
                                        return this.connect_discovery_with_preset(form, window, cx);
                                    }
                                    if let Some(op) = &mcp {
                                        if this.public_discovery_prompt_busy(window, None, cx) {
                                            return op.fail("The workspace is busy with another prompt");
                                        }
                                        op.set_stage("waiting_for_user");
                                    }
                                    this.prepare_modal_interaction_boundary(cx);
                                    this.update_connection_form_state(cx, |state| {
                                        state.replace_with_new_form(form)
                                    });
                                    this.show_active_input_caret(cx);
                                    this.needs_active_pane_focus = false;
                                    window.focus(&this.focus_handle, cx);
                                    cx.notify();
                                });
                            }
                        }
                        return;
                    }
                }
            };
            if let Some(op) = &mcp {
                op.fail(match &failure {
                    DiscoveryFailure::Unavailable => "The discovery provider is unavailable",
                    DiscoveryFailure::StaleTarget => "The discovery target is no longer available",
                    DiscoveryFailure::PermissionDenied => "Access to the discovery provider is no longer available",
                    DiscoveryFailure::InvalidResponse => "The discovery provider returned an invalid launch",
                    DiscoveryFailure::Provider(_) => "The discovery provider could not prepare this target",
                });
            }
            let _ = workspace.update_in(cx, |this, _, cx| this.report_discovery_open_failure(failure, cx));
        });
        if let Some((pane, release)) = waiting_pane {
            cx.spawn(async move |_, cx| {
                let _release = release;
                open.await;
                let _ = pane.update(cx, |pane, cx| pane.clear_ssh_reconnect_waiting(cx));
            })
            .detach();
        } else {
            open.detach();
        }
    }

    pub(super) fn reconnect_discovery_terminal(
        &mut self,
        pane_id: PaneId,
        session: TerminalSessionId,
        config: LocalPtyConfig,
        cx: &mut Context<Self>,
    ) -> Result<SharedTerminalSession, DiscoveryFailure> {
        let pane = self
            .tab_host
            .read(cx)
            .terminal_pane_for_target(pane_id, session)
            .ok_or(DiscoveryFailure::StaleTarget)?;
        let old = pane.read(cx).shared_session();
        let next = pane
            .update(cx, |pane, cx| pane.reconnect_discovery_pty(config, cx))
            .map_err(|_| DiscoveryFailure::Unavailable)?;
        self.stop_public_mcp_recordings_for_session(session, cx);
        self.plugin_entity
            .update(cx, |plugins, _| plugins.release_discovery_terminal(&old));
        self.refresh_native_plugin_terminal_hooks(cx);
        Ok(next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxideterm_gpui_connections::{
        configuration::RuntimeSecretHandoff, conversion::build_ssh_config,
    };

    #[test]
    fn discovery_ssh_preset_resolves_shared_login_and_checks_totp() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("connections.json");
        std::fs::write(&path, serde_json::json!({"ssh_login_credentials":[{
            "id":"source-login","name":"Source login","revision":"first","auth":{"type":"agent"}
        }],"totp_credentials":[{
            "id":"gateway-mfa","name":"Gateway MFA","enabled":true,
            "parameters":{"algorithm":"Sha1","digits":6,"period":30},
            "prompt_pattern":"OTP","updated_at":"2026-01-01T00:00:00Z","secret_revision":"fixture"
        }]}).to_string()).unwrap();
        let store = ConnectionStore::load_read_only(&path).unwrap();
        let mut prefs = DiscoverySshPreferences {
            auth: DiscoverySshAuth::TwoFactor,
            totp_credential_id: Some("gateway-mfa".into()),
            skip_connection_form: true,
            ..Default::default()
        };
        let login = Some("alice@ops@asset");
        assert!(can_connect_with_preset(&prefs, login));
        assert!(!can_connect_with_preset(
            &DiscoverySshPreferences::default(),
            login
        ));
        assert!(!can_connect_with_preset(&prefs, None));
        let mut form = NewConnectionForm::default();
        form.host = "gateway.example".into();
        form.username = "alice@ops@asset".into();
        apply_discovered_ssh_preferences(&prefs, &mut form, &store, None).unwrap();
        let (config, _) = build_ssh_config(
            &mut form,
            &store,
            &Default::default(),
            &Default::default(),
            RuntimeSecretHandoff::Move,
        )
        .unwrap();
        assert!(matches!(
            config.auth,
            oxideterm_ssh::AuthMethod::KeyboardInteractive
        ));
        assert_eq!(config.totp.unwrap().credential_id, "gateway-mfa");
        for (auth, certificate) in [
            (DiscoverySshAuth::KeyFile("fixture/key".into()), false),
            (
                DiscoverySshAuth::Certificate {
                    key_path: "fixture/key".into(),
                    cert_path: "fixture/cert.pub".into(),
                },
                true,
            ),
        ] {
            prefs.auth = auth;
            apply_discovered_ssh_preferences(
                &prefs,
                &mut form,
                &store,
                Some(zeroize::Zeroizing::new("fixture-unlock".into())),
            )
            .unwrap();
            let (config, _) = build_ssh_config(
                &mut form,
                &store,
                &Default::default(),
                &Default::default(),
                RuntimeSecretHandoff::Move,
            )
            .unwrap();
            match config.auth {
                oxideterm_ssh::AuthMethod::Key {
                    key_path,
                    passphrase,
                } if !certificate => {
                    assert_eq!(key_path, "fixture/key");
                    assert_eq!(passphrase.unwrap().as_str(), "fixture-unlock");
                }
                oxideterm_ssh::AuthMethod::Certificate {
                    key_path,
                    cert_path,
                    passphrase,
                } if certificate => {
                    assert_eq!(
                        (key_path.as_str(), cert_path.as_str()),
                        ("fixture/key", "fixture/cert.pub")
                    );
                    assert_eq!(passphrase.unwrap().as_str(), "fixture-unlock");
                }
                _ => panic!("discovery lost the selected key source"),
            }
            assert_eq!(config.totp.unwrap().credential_id, "gateway-mfa");
        }
        prefs.shared_credential_id = Some("source-login".into());
        prefs.passphrase_revision = Some(uuid::Uuid::new_v4());
        assert!(prefs.passphrase_account("inventory").is_none());
        apply_discovered_ssh_preferences(
            &prefs,
            &mut form,
            &store,
            Some(zeroize::Zeroizing::new("old local passphrase".into())),
        )
        .unwrap();
        assert!(form.passphrase.is_empty());
        let (config, _) = build_ssh_config(
            &mut form,
            &store,
            &Default::default(),
            &Default::default(),
            RuntimeSecretHandoff::Move,
        )
        .unwrap();
        assert!(
            matches!(config.auth, oxideterm_ssh::AuthMethod::Shared(binding) if binding.credential_id() == "source-login")
        );
        assert_eq!(config.totp.unwrap().credential_id, "gateway-mfa");
        prefs.shared_credential_id = Some("absent".into());
        assert_eq!(
            apply_discovered_ssh_preferences(&prefs, &mut form, &store, None),
            Err("settings_view.ssh_login.unavailable")
        );
        prefs.shared_credential_id = None;
        prefs.totp_credential_id = Some("removed-mfa".into());
        assert_eq!(
            apply_discovered_ssh_preferences(&prefs, &mut form, &store, None),
            Err("settings_view.totp.unavailable")
        );
    }
}
