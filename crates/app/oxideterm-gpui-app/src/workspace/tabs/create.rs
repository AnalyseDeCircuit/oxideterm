use super::*;
use crate::workspace::new_connection::{EtConnectionOptions, MoshConnectionOptions};
use oxideterm_connections::SavedUpstreamProxyPolicy;
use oxideterm_gpui_connections::EtJumphostConnectionOptions;
use oxideterm_gpui_ssh_runtime::runtime::terminal_open::{SavedRoute, TerminalRoute};
use oxideterm_gpui_terminal_tools::launch::StandaloneTransport;
use oxideterm_remote_desktop::{
    RemoteDesktopConnectionProfile, RemoteDesktopEndpoint, RemoteDesktopProtocol,
    RemoteDesktopSecret,
};
use oxideterm_session_adapter::upstream_proxy_config_from_saved_policy;
use oxideterm_ssh_launch::{RemoteDesktopLaunchProtocol, TemporaryRemoteDesktopLaunch};

#[cfg(test)]
use oxideterm_gpui_ssh_runtime::nodes::reusable_indexed_saved_node_for_config;
use oxideterm_gpui_ssh_runtime::nodes::{
    SavedNodeIndex, indexed_saved_node_matches_saved_connection,
};
use oxideterm_session_adapter::routes::{
    refresh_saved_node_for_connect, ssh_config_from_proxy_hop,
};

enum DuplicateTerminalTarget {
    Local {
        pane_id: PaneId,
        session_id: TerminalSessionId,
        group: Option<bool>,
    },
    Ssh {
        pane_id: PaneId,
        node_id: NodeId,
        group: Option<bool>,
    },
}

fn resolve_duplicated_local_cwd(
    is_wsl: bool,
    live_cwd: Option<(
        std::path::PathBuf,
        oxideterm_environment::CurrentDirectorySource,
    )>,
    fallback_cwd: Option<std::path::PathBuf>,
    mut is_existing_dir: impl FnMut(&std::path::Path) -> bool,
) -> Option<std::path::PathBuf> {
    if is_wsl {
        // ProcessFallback on Windows reflects the host wsl.exe wrapper process,
        // not the Linux shell inside WSL; only trust shell-reported or user CWDs.
        if let Some((path, source)) = live_cwd
            && source != oxideterm_environment::CurrentDirectorySource::ProcessFallback
            && !path.as_os_str().is_empty()
        {
            return Some(path);
        }
        return fallback_cwd.filter(|path| !path.as_os_str().is_empty());
    }
    if let Some((path, _)) = live_cwd
        && !path.as_os_str().is_empty()
        && is_existing_dir(&path)
    {
        return Some(path);
    }
    fallback_cwd.filter(|path| !path.as_os_str().is_empty() && is_existing_dir(path))
}

impl WorkspaceApp {
    pub(crate) fn open_native_connection_handoff(
        &mut self,
        handoff: oxideterm_ssh_launch::NativeConnectionHandoff,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        if self.app_lock.locked {
            self.defer_locked_launch(
                crate::workspace::window_intent::WindowIntentAction::OpenNativeConnection(handoff),
            );
            return Ok(());
        }
        let Some(parent_id) = handoff.audit_parent_id else {
            return self.open_native_connection_launch(handoff.launch, window, cx);
        };
        let context = oxideterm_audit::AuditContext::current().map(|mut context| {
            context.parent_id = Some(parent_id);
            context.source = oxideterm_audit::AuditSource::Cli;
            context
        });
        oxideterm_audit::AuditContext::with_sync_request(context.as_ref(), || {
            let audit = oxideterm_audit::AuditOperation::begin(
                oxideterm_audit::AuditCategory::Connection,
                "connection_dispatch_receive",
                None,
                None,
            );
            let result = self.open_native_connection_launch(handoff.launch, window, cx);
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
            result
        })
    }

    pub(crate) fn open_native_connection_launch(
        &mut self,
        launch: NativeConnectionLaunch,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        match launch {
            NativeConnectionLaunch::Local(launch) => {
                launch
                    .validate()
                    .map_err(|message| anyhow::anyhow!(message))?;
                let mut config = self.local_terminal_config();
                config.cwd = Some(launch.cwd);
                if let Some(program) = launch.program {
                    config.command = Some(oxideterm_terminal::LocalCommand {
                        program,
                        args: launch.args,
                    });
                    if let Some(path) = launch.path {
                        config.env.insert("PATH".into(), path.to_string());
                    }
                }
                // Keep commands out of tab titles, saved shell identities and split metadata.
                let title = self.local_terminal_tab_title();
                self.create_local_terminal_tab_with_owned_session(config, title, window, cx)
                    .map(|_| ())
            }
            NativeConnectionLaunch::SavedConnection(launch) => {
                self.open_saved_connection_with_sftp(
                    &launch.saved_connection_id,
                    false,
                    TerminalLaunchOrigin::Other,
                    window,
                    cx,
                );
                Ok(())
            }
            NativeConnectionLaunch::Ssh(launch) => self.open_temporary_ssh_launch(launch, cx),
            NativeConnectionLaunch::Telnet(launch) => {
                self.open_temporary_telnet_launch(launch, window, cx)
            }
            NativeConnectionLaunch::Mosh(launch) => self.open_temporary_mosh_launch(launch, cx),
            NativeConnectionLaunch::Et(launch) => self.open_temporary_et_launch(launch, cx),
            NativeConnectionLaunch::RemoteDesktop(launch) => {
                self.open_temporary_remote_desktop_launch(launch, window, cx);
                Ok(())
            }
        }
    }

    fn open_temporary_remote_desktop_launch(
        &mut self,
        launch: TemporaryRemoteDesktopLaunch,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let protocol = match launch.protocol {
            RemoteDesktopLaunchProtocol::Rdp => RemoteDesktopProtocol::Rdp,
            RemoteDesktopLaunchProtocol::Vnc => RemoteDesktopProtocol::Vnc,
            RemoteDesktopLaunchProtocol::Spice => RemoteDesktopProtocol::Spice,
        };
        let endpoint = RemoteDesktopEndpoint::new(launch.host, launch.port);
        let profile = RemoteDesktopConnectionProfile {
            pre_connect_command: None,
            id: format!("native-remote-desktop-{}", uuid::Uuid::new_v4()),
            label: format!(
                "{}://{}",
                launch.protocol.scheme(),
                endpoint.format_authority()
            ),
            protocol,
            endpoint,
            transport_endpoint: None,
            shared_folder: None,
            shared_folder_writable: false,
            socks_proxy: None,
            username: launch.username,
            domain: launch.domain,
            credential_ref: None,
            read_only: false,
            session_options: Default::default(),
        };
        // The remote-desktop tab becomes the sole runtime owner of the URI
        // password; it is never copied into the ephemeral profile or a store.
        let password = launch.password.map(RemoteDesktopSecret::from);
        self.open_remote_desktop_connection_tab(profile, password, window, cx);
    }

    pub(in crate::workspace) fn create_local_terminal_tab(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        self.start_manual_local_terminal(None, None, window, cx);
        Ok(())
    }

    pub(in crate::workspace) fn start_manual_local_terminal(
        &mut self,
        group: Option<bool>,
        command: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.onboarding_disclaimer_locked() || self.app_lock.locked {
            return;
        }
        let mut config = self.local_terminal_config();
        config.program_resume = self.settings_store.settings().terminal.local_resume;
        let instance = super::super::local_sessions::LocalTerminalInstance::new(
            &config,
            self.local_terminal_tab_title(),
        );
        self.start_local_build(
            config,
            instance,
            None,
            None,
            group,
            window,
            cx,
            move |workspace, instance, session, preferences, overrides, window, cx| {
                let (id, _) = workspace.mount_local_session(
                    instance,
                    group,
                    session,
                    preferences,
                    overrides,
                    window,
                    cx,
                );
                workspace.mark_manual_terminal_created(id, cx);
                if let Some(command) = command {
                    workspace.insert_ai_code_block_command(command, cx);
                }
                workspace.offer_previous_program(window, cx);
            },
        );
    }

    pub(in crate::workspace) fn start_local_build(
        &mut self,
        mut config: LocalPtyConfig,
        mut instance: super::super::local_sessions::LocalTerminalInstance,
        options: Option<oxideterm_connections::ConnectionTerminalOptions>,
        duplicate: Option<
            Option<(
                std::path::PathBuf,
                oxideterm_environment::CurrentDirectorySource,
            )>,
        >,
        group: Option<bool>,
        window: &mut Window,
        cx: &mut Context<Self>,
        mount: impl FnOnce(
            &mut Self,
            super::super::local_sessions::LocalTerminalInstance,
            SharedTerminalSession,
            TerminalUiPreferences,
            TerminalUiPreferenceOverrides,
            &mut Window,
            &mut Context<Self>,
        ) + 'static,
    ) {
        let epoch = self.app_lock.lock_enter_gen;
        if !self.accepts_launch(epoch, cx) {
            return;
        }
        let (preferences, overrides) = self.local_pane_preferences(&config, options, cx);
        // A split or a different group is not a reliable initial viewport.
        let grid = self
            .active_tab(cx)
            .filter(|tab| {
                group.is_none_or(|right| right == self.tab_host.read(cx).right_focused())
                    && tab
                        .root_pane
                        .as_ref()
                        .is_some_and(|root| root.pane_count() == 1)
            })
            .and_then(|_| self.active_pane(cx))
            .and_then(|pane| pane.read(cx).measured_grid());
        let launch = TerminalPane::prepare_local_session(&preferences, grid);
        let profile_id = instance.profile_id.clone();
        let audit = oxideterm_audit::AuditContext::current_request();
        let session = cx.background_executor().spawn(async move {
            if let Some(live) = duplicate {
                let is_wsl = config
                    .shell
                    .as_ref()
                    .is_some_and(|s| s.id.starts_with("wsl"));
                config.cwd =
                    resolve_duplicated_local_cwd(is_wsl, live, config.cwd.take(), |path| {
                        path.is_dir()
                    });
            }
            let cwd = config.cwd.clone();
            oxideterm_audit::AuditContext::with_sync_request(audit.as_ref(), || launch(config))
                .map(|session| (session, cwd))
        });
        let task = cx.spawn_in(window, async move |weak, cx| {
            let result = session.await;
            let _ = weak.update_in(cx, |workspace, window, cx| {
                if !workspace.accepts_launch(epoch, cx)
                    || instance.profile_id.as_ref().is_some_and(|id| {
                        !workspace
                            .connection_store
                            .local_terminal_profiles()
                            .iter()
                            .any(|profile| &profile.id == id)
                    })
                {
                    if let Ok((session, _)) = result {
                        session.lock().shutdown();
                    }
                    return;
                }
                match result {
                    Ok((session, cwd)) => {
                        instance.cwd = cwd;
                        mount(
                            workspace,
                            instance,
                            session,
                            preferences,
                            overrides,
                            window,
                            cx,
                        );
                    }
                    Err(error) => workspace.report_local_start_error(error, cx),
                }
            });
        });
        self.track_local_start(profile_id, task, cx);
    }

    fn offer_previous_program(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use std::sync::atomic::{AtomicBool, Ordering};
        static CHECKED: AtomicBool = AtomicBool::new(false);
        if !self.settings_store.settings().terminal.local_resume
            || self.app_lock.locked
            || self.privacy_mode
            || CHECKED.swap(true, Ordering::Relaxed)
        {
            return;
        }
        let launch_config = self.local_terminal_config();
        let load = cx
            .background_executor()
            .spawn(async move { oxideterm_terminal::resume::take_previous(&launch_config) });
        cx.spawn_in(window, async move |workspace, cx| {
            let candidate = match load.await {
                Ok(Some(candidate)) => candidate,
                Ok(None) => return,
                Err(_) => {
                    tracing::warn!("Could not read protected program resume data");
                    return;
                }
            };
            let _ = workspace.update(cx, |this, cx| {
                if this.app_lock.locked
                    || this.privacy_mode
                    || this.onboarding_disclaimer_locked()
                    || !this.settings_store.settings().terminal.local_resume
                {
                    return;
                }
                this.pending_program_resume = Some(candidate);
                this.reset_standard_confirm_focus();
                cx.notify();
            });
        })
        .detach();
    }

    pub(in crate::workspace) fn cancel_program_resume_confirm(&mut self, cx: &mut Context<Self>) {
        if self.pending_program_resume.take().is_some() {
            self.clear_standard_confirm_focus();
            cx.notify();
        }
    }

    pub(in crate::workspace) fn confirm_program_resume_confirm(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(candidate) = self.pending_program_resume.take() else {
            return;
        };
        self.clear_standard_confirm_focus();
        if self.app_lock.locked
            || self.privacy_mode
            || self.onboarding_disclaimer_locked()
            || !self.settings_store.settings().terminal.local_resume
        {
            cx.notify();
            return;
        }
        let mut config = self.local_terminal_config();
        config.program_resume = true;
        config.command = Some(candidate.command);
        if candidate.cwd.is_some() {
            config.cwd = candidate.cwd;
        }
        if self
            .create_local_terminal_tab_with_config(
                config,
                self.local_terminal_tab_title(),
                window,
                cx,
            )
            .is_err()
        {
            self.push_workspace_notice(
                TerminalNotice {
                    title: self.i18n.t("settings_view.terminal.resume_failed"),
                    description: None,
                    status_text: None,
                    progress: None,
                    variant: TerminalNoticeVariant::Warning,
                },
                cx,
            );
        }
        cx.notify();
    }

    pub(in crate::workspace) fn handle_program_resume_confirm_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.pending_program_resume.is_none() {
            return false;
        }
        match self.handle_standard_confirm_key(event, cx) {
            Some(super::ConfirmKeyboardAction::Cancel) => {
                self.cancel_program_resume_confirm(cx);
                true
            }
            Some(super::ConfirmKeyboardAction::Confirm) => {
                self.confirm_program_resume_confirm(window, cx);
                true
            }
            Some(super::ConfirmKeyboardAction::Handled) => true,
            None => false,
        }
    }

    pub(in crate::workspace) fn render_program_resume_confirm_dialog(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self.app_lock.locked || self.privacy_mode {
            return None;
        }
        let candidate = self.pending_program_resume.as_ref()?;
        let theme = self.tokens.ui;
        let modern = self.tokens.is_modern_shell();
        let mono_font = settings_mono_font_family(self.settings_store.settings());
        // Preserve argument boundaries and escape direction controls before approval.
        let mut command_line = format!("{:?}", candidate.command.program);
        for arg in candidate.command.args.iter() {
            command_line.push(' ');
            command_line.push_str(&format!("{arg:?}"));
        }
        let cwd_line = candidate.cwd.as_ref().map(|cwd| format!("{cwd:?}"));
        let card_bg = if modern {
            oxideterm_gpui_ui::control_soft_fill_color(&self.tokens)
        } else {
            rgba((theme.bg_hover << 8) | 0x99)
        };
        let card_border = if modern {
            oxideterm_gpui_ui::control_border_color(&self.tokens)
        } else {
            rgba((theme.border << 8) | 0xaa)
        };
        let card_radius = if modern {
            self.tokens.radii.modern_scaled(8.0, 10.0)
        } else {
            self.tokens.radii.sm
        };
        let description = div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .p(px(10.0))
            .rounded(px(card_radius))
            .bg(card_bg)
            .border_1()
            .border_color(card_border)
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(8.0))
                    .child(
                        div().pt(px(2.0)).flex_none().child(
                            svg()
                                .path(LucideIcon::Terminal.path())
                                .size(px(13.0))
                                .text_color(rgb(theme.accent)),
                        ),
                    )
                    .child(
                        div()
                            .min_w(px(0.0))
                            .flex_1()
                            .font_family(mono_font.clone())
                            .text_size(px(12.0))
                            .line_height(px(17.0))
                            .text_color(rgb(theme.text))
                            .child(command_line),
                    ),
            )
            .when_some(cwd_line, |card, cwd| {
                card.child(
                    div()
                        .pt(px(6.0))
                        .border_t_1()
                        .border_color(card_border)
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            svg()
                                .path(LucideIcon::Folder.path())
                                .size(px(12.0))
                                .flex_none()
                                .text_color(rgb(theme.text_muted)),
                        )
                        .child(
                            div()
                                .min_w(px(0.0))
                                .flex_1()
                                .truncate()
                                .font_family(mono_font)
                                .text_size(px(11.5))
                                .text_color(rgb(theme.text_muted))
                                .child(cwd),
                        ),
                )
            })
            .into_any_element();

        Some(
            oxideterm_gpui_ui::confirm::confirm_dialog_with_focus(
                &self.tokens,
                ConfirmDialogView {
                    variant: ConfirmDialogVariant::Default,
                    title: div()
                        .child(self.i18n.t("settings_view.terminal.resume_confirm"))
                        .into_any_element(),
                    description: Some(description),
                    cancel_label: div()
                        .child(self.i18n.t("common.actions.cancel"))
                        .into_any_element(),
                    confirm_label: div()
                        .child(self.i18n.t("settings_view.terminal.resume_action"))
                        .into_any_element(),
                },
                self.standard_confirm_focus(),
                cx.listener(|this, _event, _window, cx| {
                    this.cancel_program_resume_confirm(cx);
                    cx.stop_propagation();
                }),
                cx.listener(|this, _event, window, cx| {
                    this.confirm_program_resume_confirm(window, cx);
                    cx.stop_propagation();
                }),
            )
            .into_any_element(),
        )
    }

    pub(in crate::workspace) fn create_local_terminal_tab_with_config(
        &mut self,
        terminal_config: LocalPtyConfig,
        title: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let (id, _) =
            self.create_local_terminal_tab_with_owned_session(terminal_config, title, window, cx)?;
        self.mark_manual_terminal_created(id, cx);
        Ok(())
    }

    pub(in crate::workspace) fn create_agent_local_terminal_tab(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        if self.onboarding_disclaimer_locked() {
            return Ok(());
        }
        self.create_local_terminal_tab_with_owned_session(
            self.local_terminal_config(),
            self.local_terminal_tab_title(),
            window,
            cx,
        )
        .map(|_| ())
    }

    pub(in crate::workspace) fn create_local_terminal_tab_with_owned_session(
        &mut self,
        terminal_config: LocalPtyConfig,
        title: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(TerminalSessionId, SharedTerminalSession)> {
        self.create_local_terminal_tab_with_terminal_options(
            terminal_config,
            title,
            None,
            window,
            cx,
        )
    }

    pub(in crate::workspace) fn create_local_terminal_tab_with_terminal_options(
        &mut self,
        terminal_config: LocalPtyConfig,
        title: String,
        terminal_options: Option<oxideterm_connections::ConnectionTerminalOptions>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(TerminalSessionId, SharedTerminalSession)> {
        let instance =
            super::super::local_sessions::LocalTerminalInstance::new(&terminal_config, title);
        self.create_terminal_tab_for_pty_with_options(
            terminal_config,
            instance,
            terminal_options,
            None,
            window,
            cx,
        )
    }

    pub(in crate::workspace) fn create_discovery_terminal_tab(
        &mut self,
        terminal_config: LocalPtyConfig,
        source: &oxideterm_discovery::DiscoverySource,
        target_label: String,
        title: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(TerminalSessionId, SharedTerminalSession)> {
        use super::super::local_sessions::{DiscoveryTerminalDisplay, LocalTerminalInstance};
        // Retain presentation metadata only; the provider launch arguments belong to this PTY.
        let instance = LocalTerminalInstance {
            profile_id: None,
            discovery: Some(DiscoveryTerminalDisplay {
                source_id: source.id.clone(),
                source_name: source.name.clone(),
                target_label,
            }),
            title,
            shell: None,
            cwd: None,
            remove_env: Vec::new(),
        };
        let session =
            self.create_terminal_tab_for_pty(terminal_config, instance, None, window, cx)?;
        self.expanded_ssh_nodes
            .insert(DiscoveryTerminalDisplay::group_id(&source.id));
        Ok(session)
    }

    pub(in crate::workspace) fn new_terminal_in_group(
        &mut self,
        right: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.start_manual_local_terminal(Some(right), None, window, cx);
    }

    pub(in crate::workspace) fn can_duplicate_terminal_for_tab(
        &self,
        tab_id: TabId,
        cx: &App,
    ) -> bool {
        self.duplicate_target_for_tab(tab_id, cx).is_some()
    }

    pub(in crate::workspace) fn duplicate_active_terminal(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.onboarding_disclaimer_locked() {
            return;
        }
        let Some(tab_id) = self.active_tab_id(cx) else {
            return;
        };
        self.duplicate_terminal_for_tab(tab_id, window, cx);
    }

    pub(in crate::workspace) fn duplicate_terminal_for_tab(
        &mut self,
        tab_id: TabId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.onboarding_disclaimer_locked() {
            return;
        }
        let Some(target) = self.duplicate_target_for_tab(tab_id, cx) else {
            return;
        };
        match target {
            DuplicateTerminalTarget::Local {
                pane_id,
                session_id,
                group,
            } => {
                let (config, instance, live) =
                    self.duplicated_local_terminal_launch(pane_id, session_id, cx);
                self.start_local_build(
                    config,
                    instance,
                    None,
                    Some(live),
                    group,
                    window,
                    cx,
                    move |ws, instance, session, prefs, overrides, window, cx| {
                        let profile = instance.profile_id.clone();
                        let (id, _) = ws.mount_local_session(
                            instance, group, session, prefs, overrides, window, cx,
                        );
                        ws.mark_manual_terminal_created(id, cx);
                        if let Some(profile) = profile {
                            ws.bind_local_profile(id, Some(profile), cx);
                        }
                    },
                );
            }
            DuplicateTerminalTarget::Ssh {
                pane_id,
                node_id,
                group,
            } => {
                if !self.allow_discovery_channel_request(&node_id, window, cx) {
                    return;
                }
                let Some(title) = self.ssh_nodes.get(&node_id).map(|node| node.title.clone())
                else {
                    return;
                };
                let post_connect_command = self.ssh_node_post_connect_command(&node_id);
                let remote_cwd = self
                    .tab_host
                    .read(cx)
                    .panes()
                    .get(&pane_id)
                    .and_then(|pane| {
                        super::super::terminal_cwd::terminal_cwd_snapshot_from_pane(
                            oxideterm_environment::CurrentDirectoryScope::ssh_node(
                                node_id.0.clone(),
                            ),
                            pane.read(cx),
                        )
                    })
                    .map(|snapshot| snapshot.path().to_string());
                match self.create_ssh_terminal_tab_for_existing_node_in_group(
                    &node_id,
                    post_connect_command,
                    remote_cwd,
                    title,
                    group,
                    window,
                    cx,
                ) {
                    Ok(new_session_id) => {
                        self.mark_manual_terminal_created(new_session_id, cx);
                    }
                    Err(error) => {
                        tracing::warn!(
                            node_id = %node_id.0,
                            %error,
                            "could not duplicate ssh terminal"
                        );
                    }
                }
            }
        }
    }

    fn duplicate_target_for_tab(&self, tab_id: TabId, cx: &App) -> Option<DuplicateTerminalTarget> {
        let tab = self.tab_by_id(tab_id, cx)?;
        let pane_id = tab.active_pane_id?;
        let session_id = tab.root_pane.as_ref()?.session_id_for_pane(pane_id)?;
        let kind = self.terminal_kind_for_pane(pane_id, cx)?;
        let host = self.tab_host.read(cx);
        let group = (!host.is_outside_main_window(tab_id)).then(|| host.in_right_group(tab_id));
        match kind {
            oxideterm_terminal::TerminalSessionKind::LocalPty => {
                let pane = host.panes().get(&pane_id)?;
                // Discovery PTYs require a fresh provider authorization per launch.
                if self
                    .plugin_entity
                    .read(cx)
                    .discovery_terminal(&pane.read(cx).shared_session())
                {
                    return None;
                }
                Some(DuplicateTerminalTarget::Local {
                    pane_id,
                    session_id,
                    group,
                })
            }
            oxideterm_terminal::TerminalSessionKind::SshPty => {
                let node_id = self
                    .workspace_runtime
                    .read(cx)
                    .ssh_terminal_node_id(session_id)?;
                if !self.node_is_ready_for_terminal(&node_id) {
                    return None;
                }
                Some(DuplicateTerminalTarget::Ssh {
                    pane_id,
                    node_id,
                    group,
                })
            }
            _ => None,
        }
    }

    pub(in crate::workspace) fn duplicated_local_terminal_launch(
        &self,
        pane_id: PaneId,
        session_id: TerminalSessionId,
        cx: &App,
    ) -> (
        LocalPtyConfig,
        super::super::local_sessions::LocalTerminalInstance,
        Option<(
            std::path::PathBuf,
            oxideterm_environment::CurrentDirectorySource,
        )>,
    ) {
        let host = self.tab_host.read(cx);
        let source_instance = host.local_sessions.get(&session_id).cloned();
        let mut local_config = self.local_terminal_config();
        if let Some(instance) = &source_instance {
            local_config.shell = instance.shell.clone();
            local_config.cwd = instance.cwd.clone();
            local_config.remove_env = instance.remove_env.clone();
        }
        let live_cwd = host.panes().get(&pane_id).and_then(|pane| {
            super::super::terminal_cwd::terminal_cwd_snapshot_from_pane(
                oxideterm_environment::CurrentDirectoryScope::Local,
                pane.read(cx),
            )
            .map(|snapshot| (std::path::PathBuf::from(snapshot.path()), snapshot.source()))
        });
        let instance = source_instance.unwrap_or_else(|| {
            super::super::local_sessions::LocalTerminalInstance::new(
                &local_config,
                self.local_terminal_tab_title(),
            )
        });
        (local_config, instance, live_cwd)
    }

    fn create_terminal_tab_for_pty(
        &mut self,
        terminal_config: LocalPtyConfig,
        instance: super::super::local_sessions::LocalTerminalInstance,
        group: Option<bool>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(TerminalSessionId, SharedTerminalSession)> {
        self.create_terminal_tab_for_pty_with_options(
            terminal_config,
            instance,
            None,
            group,
            window,
            cx,
        )
    }

    fn local_pane_preferences(
        &self,
        terminal_config: &LocalPtyConfig,
        terminal_options: Option<oxideterm_connections::ConnectionTerminalOptions>,
        cx: &mut Context<Self>,
    ) -> (TerminalUiPreferences, TerminalUiPreferenceOverrides) {
        let shell_overrides =
            self.terminal_preference_overrides_for_local_shell(terminal_config.shell.as_ref());
        let preference_overrides = if let Some(options) = terminal_options {
            let mut overrides =
                oxideterm_gpui_terminal_tools::launch::terminal_preference_overrides(
                    options,
                    &self.settings_store.settings().terminal,
                );
            overrides.semantic_shell = shell_overrides.semantic_shell;
            overrides.local_shell_id = shell_overrides.local_shell_id;
            if overrides.semantic_scheme.is_none() {
                overrides.semantic_scheme = shell_overrides.semantic_scheme;
                overrides.semantic_scheme_id = shell_overrides.semantic_scheme_id;
            }
            overrides
        } else {
            shell_overrides
        };
        let mut preferences =
            self.prepare_terminal_preferences_for_tab_kind(&TabKind::LocalTerminal, cx);
        preference_overrides.apply_to(&mut preferences);

        (preferences, preference_overrides)
    }

    fn create_terminal_tab_for_pty_with_options(
        &mut self,
        terminal_config: LocalPtyConfig,
        instance: super::super::local_sessions::LocalTerminalInstance,
        terminal_options: Option<oxideterm_connections::ConnectionTerminalOptions>,
        group: Option<bool>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(TerminalSessionId, SharedTerminalSession)> {
        // Shell Launcher selections must use the same tab and pane lifecycle as
        // the default-shell shortcut; only the PTY configuration differs.
        let (preferences, preference_overrides) =
            self.local_pane_preferences(&terminal_config, terminal_options, cx);
        let shared_session = TerminalPane::local_shared_session(terminal_config, &preferences)?;
        Ok(self.mount_local_session(
            instance,
            group,
            shared_session,
            preferences,
            preference_overrides,
            window,
            cx,
        ))
    }

    pub(in crate::workspace) fn mount_local_session(
        &mut self,
        instance: super::super::local_sessions::LocalTerminalInstance,
        group: Option<bool>,
        shared_session: SharedTerminalSession,
        preferences: TerminalUiPreferences,
        preference_overrides: TerminalUiPreferenceOverrides,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (TerminalSessionId, SharedTerminalSession) {
        let title = instance.title.clone();
        let tab_id = self.alloc_tab_id(cx);
        let pane_id = self.alloc_pane_id(cx);
        let session_id = self.alloc_session_id(cx);
        let pane = cx.new(|cx| {
            TerminalPane::from_shared_session(shared_session.clone(), preferences, window, cx)
                .expect("failed to initialize terminal view")
                .with_preference_overrides(preference_overrides)
        });
        self.tab_host.update(cx, |host, _| {
            host.local_sessions.insert(session_id, instance);
        });

        self.register_terminal_pane(pane_id, session_id, pane.clone(), window, cx);
        self.insert_tab_in_group(
            Tab {
                id: tab_id,
                kind: TabKind::LocalTerminal,
                title,
                title_source: TabTitleSource::Static,
                root_pane: Some(PaneNode::leaf(pane_id, session_id)),
                active_pane_id: Some(pane_id),
            },
            group,
            cx,
        );
        self.bind_terminal_location(tab_id, pane_id, session_id, cx);
        self.set_main_window_active_tab(Some(tab_id), cx);
        self.active_surface = ActiveSurface::Terminal;
        // Creation bypasses sync_active_tab_surface, so node ownership must be
        // re-derived here; otherwise a previously highlighted host row stays
        // lit after the new terminal tab takes over.
        self.sync_active_ssh_node_from_terminal_session(cx);
        self.needs_active_pane_focus = true;
        pane.update(cx, |pane, cx| pane.focus(window, cx));
        self.reveal_active_tab(window, cx);
        cx.notify();
        (session_id, shared_session)
    }

    pub(in crate::workspace) fn create_telnet_terminal_tab(
        &mut self,
        config: TelnetSessionConfig,
        upstream_proxy: SavedUpstreamProxyPolicy,
        terminal_options: ConnectionTerminalOptions,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<TerminalSessionId> {
        let title = format!("Telnet {}", config.endpoint_label());
        let session = self.create_telnet_terminal_tab_with_title(
            config,
            upstream_proxy,
            terminal_options,
            title,
            window,
            cx,
        )?;
        self.mark_manual_terminal_created(session, cx);
        Ok(session)
    }

    pub(in crate::workspace) fn create_telnet_terminal_tab_with_title(
        &mut self,
        config: TelnetSessionConfig,
        upstream_proxy: SavedUpstreamProxyPolicy,
        terminal_options: ConnectionTerminalOptions,
        title: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<TerminalSessionId> {
        self.create_telnet_terminal_tab_with_login(
            config,
            upstream_proxy,
            None,
            terminal_options,
            title,
            window,
            cx,
        )
    }

    fn create_telnet_terminal_tab_with_login(
        &mut self,
        config: TelnetSessionConfig,
        upstream_proxy: SavedUpstreamProxyPolicy,
        login: Option<oxideterm_terminal::TelnetLoginCredentials>,
        terminal_options: ConnectionTerminalOptions,
        title: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<TerminalSessionId> {
        self.create_telnet_terminal_tab_for_connection(
            config,
            upstream_proxy,
            login,
            terminal_options,
            title,
            None,
            window,
            cx,
        )
    }

    fn mount_standalone_terminal(
        &mut self,
        tab_id: TabId,
        pane_id: PaneId,
        session_id: TerminalSessionId,
        pane: Entity<TerminalPane>,
        kind: TabKind,
        title: String,
        manual: bool,
        attempt: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.insert_tab(
            Tab {
                id: tab_id,
                kind,
                title,
                title_source: TabTitleSource::Static,
                root_pane: Some(PaneNode::leaf(pane_id, session_id)),
                active_pane_id: Some(pane_id),
            },
            cx,
        );
        self.bind_terminal_location(tab_id, pane_id, session_id, cx);
        if manual {
            self.mark_manual_terminal_created(session_id, cx);
        }
        if let Some(connection_attempt_id) = attempt {
            let surface = standalone_connections::StandaloneConnectionSurface::Terminal(session_id);
            self.standalone_connections
                .bind_surface_for_attempt(connection_attempt_id, surface);
        }
        self.set_main_window_active_tab(Some(tab_id), cx);
        self.active_surface = ActiveSurface::Terminal;
        // Creation bypasses sync_active_tab_surface, so node ownership must be
        // re-derived here; otherwise a previously highlighted host row stays
        // lit after the new terminal tab takes over.
        self.sync_active_ssh_node_from_terminal_session(cx);
        self.needs_active_pane_focus = true;
        pane.update(cx, |pane, cx| pane.focus(window, cx));
        self.reveal_active_tab(window, cx);
        cx.notify();
    }
    pub(in crate::workspace) fn create_telnet_terminal_tab_for_connection(
        &mut self,
        config: TelnetSessionConfig,
        upstream_proxy: SavedUpstreamProxyPolicy,
        login: Option<oxideterm_terminal::TelnetLoginCredentials>,
        terminal_options: ConnectionTerminalOptions,
        title: String,
        connection_attempt_id: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<TerminalSessionId> {
        let runtime_proxy = upstream_proxy_config_from_saved_policy(
            &self.connection_store,
            self.settings_store.settings(),
            &upstream_proxy,
        )
        .map_err(anyhow::Error::msg)?;
        let tab_id = self.alloc_tab_id(cx);
        let pane_id = self.alloc_pane_id(cx);
        let session_id = self.alloc_session_id(cx);
        let reconnect_terminal_options = terminal_options.clone();
        let reconnect_config = config.clone();
        let connection_attempt_id = connection_attempt_id.unwrap_or_else(|| {
            self.standalone_connections.insert_pending(
                standalone_connections::StandaloneConnectionKind::Telnet,
                title.clone(),
                standalone_connections::StandaloneConnectionLaunch::Telnet {
                    config: reconnect_config,
                    upstream_proxy,
                    terminal_options: reconnect_terminal_options,
                },
            )
        });
        let transport = StandaloneTransport::Telnet(&config.host);
        let kind = transport.tab_kind();
        let manual = transport.marks_manual_session();
        let base = self.prepare_terminal_preferences_for_tab_kind(&kind, cx);
        let (preferences, preference_overrides) = transport.configure(
            &title,
            terminal_options,
            &self.settings_store.settings().terminal,
            base,
        );
        let pane_config = config;
        let pane = cx.new(|cx| {
            TerminalPane::new_telnet_with_login_preferences(
                pane_config,
                login,
                runtime_proxy,
                preferences,
                window,
                cx,
            )
            .expect("failed to initialize Telnet terminal pane")
            .with_preference_overrides(preference_overrides)
        });

        // Telnet is a local transport in the plugin API: it owns no SSH node,
        // but it still participates in the normal tab/pane/session registry.
        self.register_terminal_pane(pane_id, session_id, pane.clone(), window, cx);
        self.mount_standalone_terminal(
            tab_id,
            pane_id,
            session_id,
            pane,
            kind,
            title,
            manual,
            Some(&connection_attempt_id),
            window,
            cx,
        );
        Ok(session_id)
    }

    /// Opens a container exec terminal (Docker socket or kube pod). Container
    /// identities are volatile, so records keep the resolved launch config; a
    /// record whose profile or target is reopened reuses its row instead of
    /// stacking a duplicate.
    pub(in crate::workspace) fn create_container_terminal_tab_for_connection(
        &mut self,
        config: oxideterm_docker::ContainerConnectionConfig,
        terminal_options: ConnectionTerminalOptions,
        title: String,
        connection_attempt_id: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        if let Some(id) = connection_attempt_id.as_deref()
            && !self.standalone_connections.is_connecting_attempt(id)
        {
            anyhow::bail!("Container connection attempt is no longer active");
        }
        if matches!(config.launch, oxideterm_docker::ContainerLaunchMode::Files) {
            if let Some(attempt_id) = connection_attempt_id.as_deref() {
                self.standalone_connections.remove_attempt(attempt_id);
            }
            let endpoint_id = Self::container_files_endpoint_id(&config);
            self.container_file_sessions.insert(
                endpoint_id.clone(),
                Arc::new(oxideterm_sftp::ContainerRuntime::new(config)),
            );
            self.open_standalone_sftp_tab_surface(endpoint_id, title, Some("/".to_string()), cx);
            return Ok(());
        }
        // Reopening an identical container target focuses the live session
        // instead of stacking a duplicate tab and active-session row, matching
        // the SSH saved-connection reuse behavior.
        let matching = self
            .standalone_connections
            .records()
            .iter()
            .find_map(|record| {
                use standalone_connections::{
                    StandaloneConnectionLaunch as Launch, StandaloneConnectionSurface as Surface,
                };
                let Surface::Terminal(id) = record.surface? else {
                    return None;
                };
                let existing = match &record.launch {
                    Launch::Container { config, .. } | Launch::SavedContainer { config, .. } => {
                        config
                    }
                    _ => return None,
                };
                if existing.launch_identity() != config.launch_identity() {
                    return None;
                }
                self.terminal_pane_for_session(id, cx)?
                    .read(cx)
                    .lifecycle()
                    .is_running()
                    .then_some(id)
            });
        if let Some(session_id) = matching
            && self.focus_terminal_session(session_id, window, cx)
        {
            if let Some(attempt_id) = &connection_attempt_id {
                let surface =
                    standalone_connections::StandaloneConnectionSurface::Terminal(session_id);
                self.standalone_connections
                    .adopt_existing_surface_for_attempt(attempt_id, surface);
            }
            return Ok(());
        }
        let tab_id = self.alloc_tab_id(cx);
        let pane_id = self.alloc_pane_id(cx);
        let session_id = self.alloc_session_id(cx);
        // BLE-style revive: a closed tab leaves its released row until
        // retention prunes it, so a form reopen reuses that row instead of
        // stacking a second active-session record for the same target.
        let connection_attempt_id = match connection_attempt_id {
            Some(attempt_id) => attempt_id,
            None => self
                .standalone_connections
                .released_container_record(&config)
                .and_then(|record_id| self.begin_standalone_reconnect(&record_id, cx))
                .unwrap_or_else(|| {
                    self.standalone_connections.insert_pending(
                        standalone_connections::StandaloneConnectionKind::Container,
                        title.clone(),
                        standalone_connections::StandaloneConnectionLaunch::Container {
                            config: config.clone(),
                            terminal_options: terminal_options.clone(),
                        },
                    )
                }),
        };
        // Sync the resolved identity onto the row (the profile-backed draft is
        // name-keyed) so later reopens match the live pane's config, and keep
        // the row title aligned with the fresh tab label.
        self.standalone_connections.set_attempt_container_config(
            &connection_attempt_id,
            &config,
            &title,
        );
        let transport = StandaloneTransport::Container(match &config.engine {
            oxideterm_docker::EngineTarget::DockerSocket { socket_path } => socket_path,
            oxideterm_docker::EngineTarget::Kube { namespace, .. } => namespace,
        });
        let kind = transport.tab_kind();
        let manual = transport.marks_manual_session();
        let base = self.prepare_terminal_preferences_for_tab_kind(&kind, cx);
        let (preferences, preference_overrides) = transport.configure(
            &title,
            terminal_options,
            &self.settings_store.settings().terminal,
            base,
        );
        let pane_config = oxideterm_terminal::DockerExecSessionConfig { connection: config };
        let pane = cx.new(|cx| {
            TerminalPane::new_container_exec_with_preferences(pane_config, preferences, window, cx)
                .expect("failed to initialize container terminal pane")
                .with_preference_overrides(preference_overrides)
        });

        // Same local-transport treatment as Telnet: no SSH node ownership, but
        // full tab/pane/session registry participation.
        self.register_terminal_pane(pane_id, session_id, pane.clone(), window, cx);
        self.mount_standalone_terminal(
            tab_id,
            pane_id,
            session_id,
            pane,
            kind,
            title,
            manual,
            Some(&connection_attempt_id),
            window,
            cx,
        );
        Ok(())
    }

    fn container_files_endpoint_id(config: &oxideterm_docker::ContainerConnectionConfig) -> String {
        let engine_key = match &config.engine {
            oxideterm_docker::EngineTarget::DockerSocket { socket_path } => {
                format!("docker:{socket_path}")
            }
            oxideterm_docker::EngineTarget::Kube { context, namespace } => format!(
                "kube:{}:{namespace}",
                context.as_deref().unwrap_or("default")
            ),
        };
        match config.pod_container.as_deref() {
            Some(container) => format!("{engine_key}:{}:{container}", config.container_id),
            None => format!("{engine_key}:{}", config.container_id),
        }
    }

    pub(in crate::workspace) fn preflight_serial(
        &mut self,
        config: SerialSessionConfig,
        window: &mut Window,
        cx: &mut Context<Self>,
        finish: impl FnOnce(
            &mut Self,
            Result<oxideterm_terminal::CheckedSerialConfig>,
            &mut Window,
            &mut Context<Self>,
        ) + 'static,
    ) {
        let epoch = self.app_lock.lock_enter_gen;
        let audit = oxideterm_audit::AuditContext::current_request();
        let request = audit.clone();
        let check = cx.background_executor().spawn(async move {
            oxideterm_audit::AuditContext::with_sync_request(request.as_ref(), || {
                config.check_port()
            })
        });
        cx.spawn_in(window, async move |weak, cx| {
            let result = check.await;
            let _ = weak.update_in(cx, |app, window, cx| {
                let result = if app.accepts_launch(epoch, cx) {
                    result.map_err(anyhow::Error::new)
                } else {
                    Err(std::io::Error::from(std::io::ErrorKind::Interrupted).into())
                };
                oxideterm_audit::AuditContext::with_sync_request(audit.as_ref(), || {
                    finish(app, result, window, cx)
                });
            });
        })
        .detach();
    }

    pub(in crate::workspace) fn create_serial_terminal_tab(
        &mut self,
        config: oxideterm_terminal::CheckedSerialConfig,
        name: &str,
        terminal_options: ConnectionTerminalOptions,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<TerminalSessionId> {
        let title = if name.trim().is_empty() {
            format!("Serial {}", config.config().port_path)
        } else {
            name.trim().to_owned()
        };
        self.create_serial_terminal_tab_with_title(config, terminal_options, title, window, cx)
    }

    pub(in crate::workspace) fn create_serial_terminal_tab_with_title(
        &mut self,
        config: oxideterm_terminal::CheckedSerialConfig,
        terminal_options: ConnectionTerminalOptions,
        title: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<TerminalSessionId> {
        self.create_serial_terminal_tab_for_connection(
            config,
            terminal_options,
            title,
            None,
            window,
            cx,
        )
    }

    pub(in crate::workspace) fn create_serial_terminal_tab_for_connection(
        &mut self,
        checked: oxideterm_terminal::CheckedSerialConfig,
        terminal_options: ConnectionTerminalOptions,
        title: String,
        connection_attempt_id: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<TerminalSessionId> {
        let tab_id = self.alloc_tab_id(cx);
        let pane_id = self.alloc_pane_id(cx);
        let session_id = self.alloc_session_id(cx);
        let config = checked.config().clone();
        let reconnect_config = config.clone();
        let reconnect_terminal_options = terminal_options.clone();
        let connection_attempt_id = connection_attempt_id.unwrap_or_else(|| {
            self.standalone_connections.insert_pending(
                standalone_connections::StandaloneConnectionKind::Serial,
                title.clone(),
                standalone_connections::StandaloneConnectionLaunch::Serial {
                    config: reconnect_config,
                    terminal_options: reconnect_terminal_options,
                },
            )
        });
        let transport = StandaloneTransport::Serial(&config.port_path);
        let kind = transport.tab_kind();
        let manual = transport.marks_manual_session();
        let base = self.prepare_terminal_preferences_for_tab_kind(&kind, cx);
        let (preferences, preference_overrides) = transport.configure(
            &title,
            terminal_options,
            &self.settings_store.settings().terminal,
            base,
        );
        let pane_config = config.clone();
        let serial_session = match TerminalPane::open_checked_serial_session(checked, &preferences)
        {
            Ok(session) => session,
            Err(error) => {
                self.standalone_connections
                    .mark_attempt_error(&connection_attempt_id);
                cx.notify();
                return Err(error);
            }
        };
        let pane = cx.new(|cx| {
            TerminalPane::from_shared_session(serial_session, preferences, window, cx)
                .expect("failed to initialize pre-opened Serial terminal pane")
                .with_serial_session_config(pane_config)
                .with_preference_overrides(preference_overrides)
        });

        // Serial owns no SSH node and must not expose SFTP, forwarding, or ProxyJump.
        self.register_terminal_pane(pane_id, session_id, pane.clone(), window, cx);
        self.serial_terminal_configs.insert(session_id, config);
        self.mount_standalone_terminal(
            tab_id,
            pane_id,
            session_id,
            pane,
            kind,
            title,
            manual,
            Some(&connection_attempt_id),
            window,
            cx,
        );
        Ok(session_id)
    }

    pub(in crate::workspace) fn create_ble_terminal_tab(
        &mut self,
        config: BleSessionConfig,
        adapter_guard: Option<oxideterm_ble::BleAdapterGuard>,
        resolved_link: Option<oxideterm_terminal::BleResolvedLink>,
        terminal_options: ConnectionTerminalOptions,
        title: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<TerminalSessionId> {
        let tab_id = self.alloc_tab_id(cx);
        let pane_id = self.alloc_pane_id(cx);
        let session_id = self.alloc_session_id(cx);
        let transport = StandaloneTransport::Ble(&config.device_label);
        let kind = transport.tab_kind();
        let manual = transport.marks_manual_session();
        let base = self.prepare_terminal_preferences_for_tab_kind(&kind, cx);
        let (preferences, preference_overrides) = transport.configure(
            &title,
            terminal_options,
            &self.settings_store.settings().terminal,
            base,
        );
        let pane = cx.new(|cx| {
            TerminalPane::new_ble_with_preferences(
                config.clone(),
                adapter_guard,
                resolved_link,
                preferences,
                window,
                cx,
                self.i18n.clone(),
            )
            .expect("failed to initialize BLE terminal pane")
            .with_preference_overrides(preference_overrides)
        });

        // BLE owns no SSH node and is intentionally not persistable. GATT
        // handle publishing and plugin hook refresh happen inside the shared
        // registration funnel.
        self.register_terminal_pane(pane_id, session_id, pane.clone(), window, cx);
        self.mount_standalone_terminal(
            tab_id, pane_id, session_id, pane, kind, title, manual, None, window, cx,
        );
        Ok(session_id)
    }

    pub(in crate::workspace) fn create_mosh_terminal_tab_for_connection(
        &mut self,
        mut config: MoshTerminalConfig,
        terminal_options: ConnectionTerminalOptions,
        title: String,
        connection_attempt_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<TerminalSessionId> {
        let tab_id = self.alloc_tab_id(cx);
        let pane_id = self.alloc_pane_id(cx);
        let session_id = self.alloc_session_id(cx);
        // The bootstrap consumer identifier is local runtime metadata, not a remote session name.
        config.bootstrap.session_id = format!("mosh-{}", session_id.0);
        let transport = StandaloneTransport::Mosh;
        let kind = transport.tab_kind();
        let manual = transport.marks_manual_session();
        let base = self.prepare_terminal_preferences_for_tab_kind(&kind, cx);
        let (preferences, preference_overrides) = transport.configure(
            &title,
            terminal_options,
            &self.settings_store.settings().terminal,
            base,
        );
        let pane = cx.new(|cx| {
            TerminalPane::new_mosh_with_preferences(config, preferences, window, cx)
                .expect("failed to initialize Mosh terminal pane")
                .with_preference_overrides(preference_overrides)
        });

        // Mosh owns one UDP terminal and deliberately has no SSH node capabilities.
        self.register_terminal_pane(pane_id, session_id, pane.clone(), window, cx);
        self.mount_standalone_terminal(
            tab_id,
            pane_id,
            session_id,
            pane,
            kind,
            title,
            manual,
            Some(&connection_attempt_id),
            window,
            cx,
        );
        Ok(session_id)
    }

    pub(in crate::workspace) fn create_et_terminal_tab_for_connection(
        &mut self,
        mut config: EtTerminalConfig,
        terminal_options: ConnectionTerminalOptions,
        title: String,
        connection_attempt_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<TerminalSessionId> {
        let tab_id = self.alloc_tab_id(cx);
        let pane_id = self.alloc_pane_id(cx);
        let session_id = self.alloc_session_id(cx);
        // The bootstrap consumer identifier is local runtime metadata, not a remote session name.
        config.bootstrap.session_id = format!("et-{}", session_id.0);
        let transport = StandaloneTransport::Et;
        let kind = transport.tab_kind();
        let manual = transport.marks_manual_session();
        let base = self.prepare_terminal_preferences_for_tab_kind(&kind, cx);
        let (preferences, preference_overrides) = transport.configure(
            &title,
            terminal_options,
            &self.settings_store.settings().terminal,
            base,
        );
        let pane = cx.new(|cx| {
            TerminalPane::new_et_with_preferences(config, preferences, window, cx)
                .expect("failed to initialize Eternal Terminal pane")
                .with_preference_overrides(preference_overrides)
        });

        // ET uses SSH only for bootstrap and does not register a workspace SSH node.
        self.register_terminal_pane(pane_id, session_id, pane.clone(), window, cx);
        self.mount_standalone_terminal(
            tab_id,
            pane_id,
            session_id,
            pane,
            kind,
            title,
            manual,
            Some(connection_attempt_id),
            window,
            cx,
        );
        Ok(session_id)
    }

    pub(in crate::workspace) fn resolve_open_sftp_on_connect(
        &self,
        saved_connection_id: Option<&str>,
        ctrl_override: bool,
    ) -> bool {
        let global = self.settings_store.settings().sftp.auto_open_on_connect;
        saved_connection_id
            .and_then(|id| self.connection_store.get(id))
            .map_or(ctrl_override || global, |connection| {
                connection.options.ssh_tools.sftp
                    && (ctrl_override || connection.options.resolves_open_sftp_on_connect(global))
            })
    }

    pub(in crate::workspace) fn open_or_create_saved_ssh_terminal_tab(
        &mut self,
        saved_connection_id: String,
        origin: TerminalLaunchOrigin,
        config: SshConfig,
        title: String,
        mut auth_save_target: Option<new_connection::SavedAuthSaveTarget>,
        open_sftp_on_connect_override: bool,
        preflight: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let open_sftp_on_connect = self.resolve_open_sftp_on_connect(
            Some(&saved_connection_id),
            open_sftp_on_connect_override,
        );
        let route = SavedNodeIndex {
            ssh_nodes: &mut self.ssh_nodes,
            saved_ssh_nodes: &mut self.saved_ssh_nodes,
            node_router: &self.node_router,
        }
        .route_for_open(&saved_connection_id, &config);
        enum Opened {
            Reused,
            Created,
            Expanded,
        }
        let mut owner = Some(saved_connection_id.clone());
        let mut title = title;
        let post_connect_command = config.post_connect_command.clone();
        let refresh = |router: &oxideterm_ssh::NodeRouter, id: &NodeId, config: &SshConfig| {
            refresh_saved_node_for_connect(router, id, config)
                .ok_or_else(|| anyhow::anyhow!("SSH node {} has no runtime config", id.0))
        };
        let (node_id, source) = match route {
            SavedRoute::Proxy => {
                // Each hop must remain a real ancestor of the target in the runtime tree.
                let expansion = self.expand_ssh_connection_tree(
                    Some(&saved_connection_id),
                    config,
                    title.clone(),
                )?;
                let id = expansion.target_node_id;
                if !self.node_router.contains_node(&id) {
                    anyhow::bail!("target node was not materialized");
                }
                self.arm_saved_auth_save(&id, auth_save_target.take());
                (id, Opened::Expanded)
            }
            SavedRoute::Indexed(id) => {
                self.associate_existing_node_with_saved_connection(&id, &saved_connection_id);
                self.arm_saved_auth_save(&id, auth_save_target.take());
                refresh(&self.node_router, &id, &config)?;
                (id, Opened::Reused)
            }
            SavedRoute::Direct(id) => {
                self.ensure_workspace_ssh_node_from_runtime(&id);
                self.arm_saved_auth_save(&id, auth_save_target.take());
                self.associate_existing_node_with_saved_connection(&id, &saved_connection_id);
                if let Some(node) = self.ssh_nodes.get(&id) {
                    title = node.title.clone();
                    owner = node.saved_connection_id.clone();
                    refresh(&self.node_router, &id, &config)?;
                    (id, Opened::Reused)
                } else {
                    let id = self.materialize_ssh_root_node(config, title.clone(), owner.clone());
                    (id, Opened::Created)
                }
            }
            SavedRoute::Fresh => {
                let id = self.materialize_ssh_root_node(config, title.clone(), owner.clone());
                self.arm_saved_auth_save(&id, auth_save_target.take());
                (id, Opened::Created)
            }
        };
        if let Some(node) = self.ssh_nodes.get_mut(&node_id) {
            node.apply_saved_terminal_policy(&self.connection_store, &saved_connection_id);
        }
        let cleanup_node_id = matches!(source, Opened::Created).then(|| node_id.clone());
        self.queue_ssh_terminal_tab_for_node_with_mark_used(
            origin,
            node_id,
            SshOpenPreflight::Verified(preflight),
            post_connect_command,
            title,
            owner,
            Some(saved_connection_id),
            None,
            open_sftp_on_connect,
            window,
            cx,
        )?;
        if let Some(cleanup_node_id) = cleanup_node_id {
            self.workspace_runtime.update(cx, |runtime, _cx| {
                runtime.mark_pending_ssh_terminal_open_cleanup(
                    &cleanup_node_id,
                    cleanup_node_id.clone(),
                );
            });
        }
        Ok(())
    }

    pub(in crate::workspace) fn associate_existing_node_with_saved_connection(
        &mut self,
        node_id: &NodeId,
        saved_connection_id: &str,
    ) {
        let changed = SavedNodeIndex {
            ssh_nodes: &mut self.ssh_nodes,
            saved_ssh_nodes: &mut self.saved_ssh_nodes,
            node_router: &self.node_router,
        }
        .associate(node_id, saved_connection_id);
        if changed {
            self.schedule_tree_write();
        }
    }

    pub(in crate::workspace) fn saved_terminal_for_node(
        &self,
        node_id: &NodeId,
        cx: &App,
    ) -> Option<(TerminalSessionId, Entity<TerminalPane>)> {
        self.workspace_runtime.read(cx).preferred_terminal(
            node_id,
            |id| self.terminal_pane_for_session(id, cx),
            cx,
        )
    }

    pub(in crate::workspace) fn manual_sidebar_origin(&self) -> TerminalLaunchOrigin {
        self.rails
            .left
            .overlay_generation()
            .map_or(TerminalLaunchOrigin::Manual, TerminalLaunchOrigin::Sidebar)
    }

    pub(in crate::workspace) fn try_reuse_active_saved_connection_terminal(
        &mut self,
        saved_connection_id: &str,
        connection: &oxideterm_connections::SavedConnection,
        open_sftp_on_connect: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let indexed = self.saved_ssh_nodes.get(saved_connection_id);
        let Some((node_id, session_id)) = indexed
            .into_iter()
            .filter_map(|id| self.ssh_nodes.get_key_value(id))
            .chain(self.ssh_nodes.iter().filter(|(id, _)| Some(*id) != indexed))
            .find_map(|(node_id, node)| {
                // Missing credentials may focus only the terminal already owned by
                // this exact saved route; endpoint equality cannot establish ownership.
                let matching_saved_node = indexed_saved_node_matches_saved_connection(
                    &self.node_router,
                    &self.connection_store,
                    node_id,
                    node,
                    connection,
                    saved_connection_id,
                );
                if !matching_saved_node || !self.node_is_ready_for_terminal(node_id) {
                    return None;
                }
                let (session, pane) = self.saved_terminal_for_node(node_id, cx)?;
                let pane = pane.read(cx);
                (pane.lifecycle().is_running() || pane.ssh_reconnect_starting())
                    .then(|| (node_id.clone(), session))
            })
        else {
            return false;
        };

        if !self.focus_terminal_session(session_id, window, cx) {
            return false;
        }
        self.queue_ssh_open_writes(
            vec![(node_id.clone(), saved_connection_id.to_owned())],
            false,
            cx,
        );
        self.maybe_open_sftp_after_terminal_open(
            self.manual_sidebar_origin(),
            &node_id,
            session_id,
            open_sftp_on_connect,
            window,
            cx,
        );
        true
    }

    pub(in crate::workspace) fn indexed_saved_ssh_node_for_connection(
        &self,
        saved_connection_id: &str,
        connection: &oxideterm_connections::SavedConnection,
    ) -> Option<NodeId> {
        let node_id = self.saved_ssh_nodes.get(saved_connection_id)?;
        let node = self.ssh_nodes.get(node_id)?;
        indexed_saved_node_matches_saved_connection(
            &self.node_router,
            &self.connection_store,
            node_id,
            node,
            connection,
            saved_connection_id,
        )
        .then(|| node_id.clone())
    }

    pub(in crate::workspace) fn materialize_ssh_root_node(
        &mut self,
        config: SshConfig,
        title: String,
        saved_connection_id: Option<String>,
    ) -> NodeId {
        let (node_id, changed) = SavedNodeIndex {
            ssh_nodes: &mut self.ssh_nodes,
            saved_ssh_nodes: &mut self.saved_ssh_nodes,
            node_router: &self.node_router,
        }
        .materialize_root(
            &mut self.next_ssh_node_id,
            config,
            title,
            saved_connection_id,
        );
        if changed {
            self.schedule_tree_write();
        }
        node_id
    }

    pub(crate) fn open_temporary_ssh_launch(
        &mut self,
        launch: TemporarySshLaunch,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let title = launch.title();
        let auth = match launch.password {
            Some(password) => AuthMethod::password_secret(password),
            None => AuthMethod::Agent,
        };
        let config = SshConfig {
            host: launch.host,
            port: launch.port,
            username: launch.username,
            auth,
            strict_host_key_checking: true,
            ..SshConfig::default()
        };
        // CLI launches must ask for host-key trust before starting the node-owned
        // transport, just like an unsaved connection opened from the UI.
        self.start_ssh_preflight(config, title, SshConnectionIntent::ConnectTemporary, cx);
        cx.notify();
        Ok(())
    }

    pub(in crate::workspace) fn connect_verified_temporary_ssh(
        &mut self,
        config: SshConfig,
        title: String,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let node_id = self.materialize_ssh_root_node(config, title.clone(), None);
        let open_sftp_on_connect = self.resolve_open_sftp_on_connect(None, false);
        let queue_outcome = self.workspace_runtime.update(cx, |runtime, runtime_cx| {
            runtime.queue_ssh_terminal_open(
                runtime_entity::PendingSshTerminalOpen {
                    origin: TerminalLaunchOrigin::Other,
                    reconnect_session_id: None,
                    node_id: node_id.clone(),
                    post_connect_command: None,
                    mark_used_connection_id: None,
                    save_after_open: None,
                    cleanup_node_id: Some(node_id.clone()),
                    title,
                    open_sftp_on_connect,
                },
                runtime_cx,
            )
        });
        if queue_outcome == runtime_entity::QueueSshTerminalOpenOutcome::WorkspaceShuttingDown {
            return Err(anyhow::anyhow!("workspace runtime is shutting down"));
        }
        self.ensure_node_connection_started(&node_id, cx);
        cx.notify();
        Ok(())
    }

    fn open_temporary_telnet_launch(
        &mut self,
        launch: TemporaryTelnetLaunch,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let title = launch.title();
        let config = TelnetSessionConfig {
            pre_connect_command: None,
            line_endings: Default::default(),
            host: launch.host,
            port: launch.port,
            term_type: None,
        };
        let login = launch.username.map(|username| {
            // URI user information is consumed by the Telnet worker and never enters the store.
            oxideterm_terminal::TelnetLoginCredentials {
                username,
                password: launch.password,
            }
        });
        self.create_telnet_terminal_tab_with_login(
            config,
            SavedUpstreamProxyPolicy::Direct,
            login,
            ConnectionTerminalOptions::default(),
            title,
            window,
            cx,
        )?;
        Ok(())
    }

    fn open_temporary_mosh_launch(
        &mut self,
        launch: TemporaryMoshLaunch,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let title = launch.title();
        let auth = match launch.password {
            Some(password) => AuthMethod::password_secret(password),
            None => AuthMethod::Agent,
        };
        let config = SshConfig {
            host: launch.host,
            port: launch.ssh_port,
            username: launch.username,
            auth,
            strict_host_key_checking: true,
            ..SshConfig::default()
        };
        self.start_ssh_preflight(
            config,
            title,
            SshConnectionIntent::Mosh(MoshConnectionOptions {
                origin: TerminalLaunchOrigin::Other,
                saved_profile_id: None,
                server_executable: oxideterm_mosh::DEFAULT_MOSH_SERVER_EXECUTABLE.to_string(),
                default_project_directory: None,
                udp_host_override: None,
                udp_port: SavedMoshUdpPortSelection::Automatic,
                ip_family: SavedMoshIpFamily::Auto,
                prediction: MoshPredictionMode::Adaptive,
                locale: None,
                terminal: ConnectionTerminalOptions::default(),
                public_mcp_open_token: None,
                runtime_connection_attempt_id: None,
            }),
            cx,
        );
        cx.notify();
        Ok(())
    }

    fn open_temporary_et_launch(
        &mut self,
        launch: TemporaryEtLaunch,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let title = launch.title();
        let auth = match launch.password {
            Some(password) => AuthMethod::password_secret(password),
            None => AuthMethod::Agent,
        };
        let config = SshConfig {
            host: launch.host,
            port: launch.ssh_port,
            username: launch.username,
            auth,
            strict_host_key_checking: true,
            ..SshConfig::default()
        };
        self.start_ssh_preflight(
            config,
            title,
            SshConnectionIntent::Et(EtConnectionOptions {
                origin: TerminalLaunchOrigin::Other,
                saved_profile_id: None,
                et_port: launch.et_port,
                et_host_override: None,
                server_executable: oxideterm_et::DEFAULT_ETTERMINAL_EXECUTABLE.to_string(),
                server_fifo: None,
                ip_family: oxideterm_connections::EtIpFamily::Auto,
                disconnect_timeout_secs: None,
                jumphost: launch.jumphost.map(|jump| {
                    EtJumphostConnectionOptions::new(
                        jump.et_port,
                        SshConfig {
                            host: jump.host,
                            port: jump.ssh_port,
                            username: jump.username,
                            auth: AuthMethod::Agent,
                            strict_host_key_checking: true,
                            ..SshConfig::default()
                        },
                        oxideterm_et::DEFAULT_ETTERMINAL_EXECUTABLE.to_string(),
                        None,
                    )
                }),
                tunnels: Vec::new(),
                reverse_tunnels: Vec::new(),
                post_connect_command: None,
                default_project_directory: None,
                terminal: ConnectionTerminalOptions::default(),
                public_mcp_open_token: None,
                runtime_connection_attempt_id: None,
            }),
            cx,
        );
        cx.notify();
        Ok(())
    }

    pub(in crate::workspace) fn expand_ssh_connection_tree(
        &mut self,
        saved_connection_id: Option<&str>,
        mut config: SshConfig,
        target_title: String,
    ) -> Result<NodeTreeExpansion> {
        let proxy_chain = config.proxy_chain.take().unwrap_or_default();
        // Consume the detached chain so runtime authentication material is not cloned.
        let hops = proxy_chain
            .into_iter()
            .map(|hop| ssh_config_from_proxy_hop(hop, &config))
            .collect::<Vec<_>>();
        let expansion = match saved_connection_id {
            Some(id) => self.node_router.expand_manual_preset(id, hops, config)?,
            None => self.node_router.expand_temporary_chain(hops, config)?,
        };
        self.register_expanded_tree_nodes(saved_connection_id, &expansion, target_title);
        self.schedule_tree_write();
        Ok(expansion)
    }

    pub(in crate::workspace) fn expand_saved_connection_tree_under_parent(
        &mut self,
        parent_node_id: NodeId,
        saved_connection_id: &str,
        mut config: SshConfig,
        target_title: String,
    ) -> Result<NodeTreeExpansion> {
        let proxy_chain = config.proxy_chain.take().unwrap_or_default();
        // Consume the detached chain so runtime authentication material is not cloned.
        let hops = proxy_chain
            .into_iter()
            .map(|hop| ssh_config_from_proxy_hop(hop, &config))
            .collect::<Vec<_>>();
        let expansion = self.node_router.expand_manual_preset_under_parent(
            parent_node_id.clone(),
            saved_connection_id,
            hops,
            config,
        )?;
        self.register_expanded_tree_nodes(None, &expansion, target_title);
        self.expanded_ssh_nodes.insert(parent_node_id);
        for node_id in &expansion.path_node_ids {
            self.expanded_ssh_nodes.insert(node_id.clone());
        }
        // A saved next hop is scoped to its current parent node. Keep the
        // per-node saved id, but do not replace the root saved-connection
        // reuse index with a context-specific child path.
        self.schedule_tree_write();
        Ok(expansion)
    }

    fn register_expanded_tree_nodes(
        &mut self,
        index_saved_target: Option<&str>,
        expansion: &NodeTreeExpansion,
        target_title: String,
    ) {
        SavedNodeIndex {
            ssh_nodes: &mut self.ssh_nodes,
            saved_ssh_nodes: &mut self.saved_ssh_nodes,
            node_router: &self.node_router,
        }
        .register_expansion(
            &self.connection_store,
            index_saved_target,
            expansion,
            target_title,
        );
    }

    pub(in crate::workspace) fn allow_discovery_channel_request(
        &mut self,
        node_id: &NodeId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(origin) = self.node_router.runtime_store().discovery_origin(node_id) else {
            return true;
        };
        if origin.allows_asset_channels() {
            return true;
        }
        if self
            .discovery
            .can_open(&origin.source_id, &origin.target_id)
        {
            self.prompt_reopen_discovery_target(node_id, window, cx);
        } else {
            self.report_discovery_open_failure(
                oxideterm_discovery::DiscoveryFailure::StaleTarget,
                cx,
            );
        }
        false
    }

    pub(in crate::workspace) fn ssh_terminal_session_config(
        &mut self,
        node_id: &NodeId,
        session_id: TerminalSessionId,
        reuse_connection_id: Option<String>,
        post_connect_command: Option<String>,
        allow_dedicated_connection: bool,
        cx: &mut Context<Self>,
    ) -> Result<SshSessionConfig> {
        self.ssh_terminal_session_config_with_directory(
            node_id,
            session_id,
            reuse_connection_id,
            post_connect_command,
            None,
            allow_dedicated_connection,
            cx,
        )
    }

    fn ssh_terminal_session_config_with_directory(
        &mut self,
        node_id: &NodeId,
        session_id: TerminalSessionId,
        reuse_connection_id: Option<String>,
        post_connect_command: Option<String>,
        working_directory_override: Option<String>,
        allow_dedicated_connection: bool,
        cx: &mut Context<Self>,
    ) -> Result<SshSessionConfig> {
        let route = TerminalRoute::resolve(
            &self.ssh_nodes,
            &self.node_router,
            &self.connection_store,
            node_id,
            reuse_connection_id,
            allow_dedicated_connection,
        )?;

        let session_config = route
            .session(
                self.workspace_runtime.read(cx),
                &self.connection_store,
                &self.i18n,
                session_id,
            )?
            .with_terminal_type(self.ssh_nodes.get(node_id).and_then(|node| {
                // Restored and expanded routes can precede loading the node's UI policy.
                node.terminal_options.term_type.clone().or_else(|| {
                    self.connection_store
                        .get(node.saved_connection_id.as_deref()?)
                        .and_then(|saved| saved.options.term_type.clone())
                })
            }))
            .with_post_connect_command(post_connect_command)
            .with_default_project_directory(
                working_directory_override
                    .filter(|dir| !dir.trim().is_empty())
                    .or_else(|| self.ssh_node_default_project_directory(node_id)),
            )
            // Both policies keep remounted tabs on the deferred PTY boundary
            // so authentication cannot briefly start at a fallback size.
            .with_deferred_pty(true)
            .with_runtime(self.forwarding_runtime.clone())
            .with_trzsz_policy(oxideterm_gpui_terminal::terminal_ui::TerminalUiPreferences::trzsz_policy_from_settings(self.settings_store.settings()));
        if self
            .node_router
            .runtime_store()
            .discovery_origin(node_id)
            .is_none()
            && let Some(saved) = self
                .ssh_privilege_scope_id_for_node(node_id)
                .and_then(|id| self.connection_store.get(&id))
        {
            return oxideterm_gpui_connections::login_actions::configure(
                session_config,
                saved,
                &self.i18n,
            );
        }
        Ok(session_config)
    }

    pub(in crate::workspace) fn create_ssh_terminal_pane_for_existing_node(
        &mut self,
        node_id: &NodeId,
        post_connect_command: Option<String>,
        allow_dedicated_connection: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(PaneId, TerminalSessionId)> {
        self.create_ssh_terminal_pane_for_existing_node_with_directory(
            node_id,
            post_connect_command,
            None,
            allow_dedicated_connection,
            window,
            cx,
        )
    }

    fn create_ssh_terminal_pane_for_existing_node_with_directory(
        &mut self,
        node_id: &NodeId,
        post_connect_command: Option<String>,
        working_directory_override: Option<String>,
        allow_dedicated_connection: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(PaneId, TerminalSessionId)> {
        if allow_dedicated_connection && !self.allow_discovery_channel_request(node_id, window, cx)
        {
            anyhow::bail!(self.i18n.t("settings_view.discovery.reopen"));
        }
        let pane_id = self.alloc_pane_id(cx);
        let session_id = self.alloc_session_id(cx);
        let session_config = self.ssh_terminal_session_config_with_directory(
            node_id,
            session_id,
            None,
            post_connect_command,
            working_directory_override,
            allow_dedicated_connection,
            cx,
        )?;
        let preference_overrides = self.terminal_preference_overrides_for_ssh_node(node_id);
        let mut preferences =
            self.prepare_terminal_preferences_for_tab_kind(&TabKind::SshTerminal, cx);
        preferences.command_history = self.ssh_command_history(node_id).unwrap_or_default();
        self.ssh_terminal_command_histories
            .insert(node_id.clone(), preferences.command_history.clone());
        preference_overrides.apply_to(&mut preferences);
        self.register_existing_ssh_terminal_session(node_id, session_id, cx)?;
        let shared_session = TerminalPane::ssh_shared_session(session_config, &preferences);
        self.register_terminal_endpoint_session(node_id, session_id, shared_session.clone(), cx);
        let pane = cx.new(|cx| {
            TerminalPane::from_fresh_ssh(shared_session, preferences, window, cx)
                .expect("failed to remount ssh terminal pane")
                .with_preference_overrides(preference_overrides)
        });
        self.register_terminal_pane(pane_id, session_id, pane, window, cx);
        if let Some(saved_connection_id) = self
            .ssh_nodes
            .get(node_id)
            .and_then(|node| node.saved_connection_id.clone())
        {
            self.register_terminal_saved_connection(
                session_id,
                oxideterm_terminal_triggers::SavedConnectionKind::Ssh,
                saved_connection_id,
                cx,
            );
        }
        Ok((pane_id, session_id))
    }

    pub(in crate::workspace) fn create_ssh_terminal_tab_for_existing_node(
        &mut self,
        node_id: &NodeId,
        post_connect_command: Option<String>,
        title: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<TerminalSessionId> {
        self.create_ssh_terminal_tab_for_existing_node_with_policy(
            node_id,
            post_connect_command,
            title,
            true,
            window,
            cx,
        )
    }

    fn create_initial_ssh_terminal_tab_for_existing_node(
        &mut self,
        launch_origin: TerminalLaunchOrigin,
        node_id: &NodeId,
        post_connect_command: Option<String>,
        title: String,
        open_sftp_on_connect: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<TerminalSessionId> {
        let origin = self.node_router.runtime_store().discovery_origin(node_id);
        // Revocation removes the public operation before an already queued UI result can arrive.
        if origin.as_ref().is_some_and(|origin| !origin.usable()) {
            anyhow::bail!("The discovery open is no longer authorized");
        }
        let mcp = origin
            .as_ref()
            .and_then(|origin| {
                self.public_mcp
                    .discovery_open_for_instance(&origin.instance_id)
            })
            .filter(|op| op.session().is_none());
        if mcp
            .as_ref()
            .is_some_and(|op| op.is_finished() || !op.target.is_current())
        {
            anyhow::bail!("The discovery open is no longer authorized");
        }
        let session_id = self
            .create_ssh_terminal_tab_for_existing_node_with_policy(
                node_id,
                post_connect_command,
                title,
                false,
                window,
                cx,
            )
            .inspect_err(|_| {
                if let Some(op) = &mcp {
                    op.fail("The discovery SSH terminal could not be created");
                }
                if let Some(origin) = self.node_router.runtime_store().discovery_origin(node_id) {
                    origin.finish_open_request();
                }
            })?;
        if let Some(op) = mcp {
            self.bind_public_discovery_terminal(&op, session_id, cx);
            return Ok(session_id);
        } else if matches!(
            launch_origin,
            TerminalLaunchOrigin::Manual | TerminalLaunchOrigin::Sidebar(_)
        ) {
            self.mark_manual_terminal_created(session_id, cx);
        }
        self.maybe_open_sftp_after_terminal_open(
            launch_origin,
            node_id,
            session_id,
            open_sftp_on_connect,
            window,
            cx,
        );
        Ok(session_id)
    }

    /// Open SFTP for a freshly-created terminal when requested, then restore the
    /// terminal tab so the user keeps typing where the connection started.
    pub(in crate::workspace) fn maybe_open_sftp_after_terminal_open(
        &mut self,
        origin: TerminalLaunchOrigin,
        node_id: &NodeId,
        session_id: TerminalSessionId,
        open_sftp_on_connect: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let current = match origin {
            TerminalLaunchOrigin::Sidebar(generation) => {
                self.rails.left.overlay_generation() == Some(generation)
            }
            _ => self.rails.overlay().is_none(),
        };
        if !open_sftp_on_connect || !self.node_allows_sftp(node_id) {
            if current && matches!(origin, TerminalLaunchOrigin::Sidebar(_)) {
                self.dismiss_sidebar_overlay(cx);
            }
            return;
        }
        // A late completion can still open an independent tab, but must not
        // replace the user's newer sidebar or prompt for a stale destination.
        if !current
            && self.sftp_presentation_for_node(
                node_id,
                self.settings_store.settings().sftp.presentation,
                cx,
            ) != oxideterm_settings::SftpPresentationPreference::Tab
        {
            return;
        }
        let terminal_tab_id = self
            .tab_host
            .read(cx)
            .terminal_location(session_id)
            .map(|location| location.tab_id);
        if current {
            self.open_sftp_tab(node_id.clone(), window, cx);
        } else {
            let path = self
                .active_ssh_terminal_cwd_path_for_node(node_id, cx)
                .or_else(|| self.ssh_node_default_project_directory(node_id));
            self.open_sftp_tab_surface(node_id.clone(), path, cx);
        }
        if let Some(tab_id) = terminal_tab_id
            && !self.tab_host.read(cx).is_outside_main_window(tab_id)
        {
            self.set_main_window_active_tab(Some(tab_id), cx);
            self.focus_active_pane(window, cx);
        }
    }

    fn create_ssh_terminal_tab_for_existing_node_in_group(
        &mut self,
        node_id: &NodeId,
        post_connect_command: Option<String>,
        working_directory_override: Option<String>,
        title: String,
        group: Option<bool>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<TerminalSessionId> {
        self.create_ssh_terminal_tab_for_existing_node_with_options(
            node_id,
            post_connect_command,
            working_directory_override,
            title,
            group,
            true,
            window,
            cx,
        )
    }

    fn create_ssh_terminal_tab_for_existing_node_with_policy(
        &mut self,
        node_id: &NodeId,
        post_connect_command: Option<String>,
        title: String,
        allow_dedicated_connection: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<TerminalSessionId> {
        self.create_ssh_terminal_tab_for_existing_node_with_options(
            node_id,
            post_connect_command,
            None,
            title,
            None,
            allow_dedicated_connection,
            window,
            cx,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn create_ssh_terminal_tab_for_existing_node_with_options(
        &mut self,
        node_id: &NodeId,
        post_connect_command: Option<String>,
        working_directory_override: Option<String>,
        title: String,
        group: Option<bool>,
        allow_dedicated_connection: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<TerminalSessionId> {
        let tab_id = self.alloc_tab_id(cx);
        let (pane_id, session_id) = self
            .create_ssh_terminal_pane_for_existing_node_with_directory(
                node_id,
                post_connect_command,
                working_directory_override,
                allow_dedicated_connection,
                window,
                cx,
            )?;
        self.insert_tab_in_group(
            Tab {
                id: tab_id,
                kind: TabKind::SshTerminal,
                title,
                title_source: TabTitleSource::Static,
                root_pane: Some(PaneNode::leaf(pane_id, session_id)),
                active_pane_id: Some(pane_id),
            },
            group,
            cx,
        );
        self.bind_terminal_location(tab_id, pane_id, session_id, cx);
        self.set_main_window_active_tab(Some(tab_id), cx);
        self.active_surface = ActiveSurface::Terminal;
        // Creation bypasses sync_active_tab_surface, so node ownership must be
        // re-derived here; otherwise a previously highlighted host row stays
        // lit after the new terminal tab takes over.
        self.sync_active_ssh_node_from_terminal_session(cx);
        self.needs_active_pane_focus = true;
        self.focus_active_pane(window, cx);
        self.reveal_active_tab(window, cx);
        // Attaching a terminal changes no persisted route fields.
        // The node remains the route owner even when the new tab has a
        // dedicated physical connection.
        self.start_remote_shell_integration_terminal_gate(node_id.clone(), false, cx);
        cx.notify();
        Ok(session_id)
    }

    pub(in crate::workspace) fn queue_ssh_terminal_tab_for_existing_node(
        &mut self,
        node_id: NodeId,
        post_connect_command: Option<String>,
        title: String,
        open_sftp_on_connect: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        if !self.node_is_ready_for_terminal(&node_id) {
            return Err(anyhow::anyhow!("SSH node {} is not ready", node_id.0));
        }
        let open_sftp_on_connect = self.resolve_open_sftp_on_connect(
            self.ssh_nodes
                .get(&node_id)
                .and_then(|node| node.saved_connection_id.as_deref()),
            open_sftp_on_connect,
        );
        let session_id = self.create_ssh_terminal_tab_for_existing_node(
            &node_id,
            post_connect_command,
            title,
            window,
            cx,
        )?;
        self.mark_manual_terminal_created(session_id, cx);
        self.maybe_open_sftp_after_terminal_open(
            self.manual_sidebar_origin(),
            &node_id,
            session_id,
            open_sftp_on_connect,
            window,
            cx,
        );
        Ok(())
    }

    fn save_connection_after_terminal_open(
        &mut self,
        request: SaveConnectionWithSftpPolicy,
        cx: &mut Context<Self>,
    ) {
        // Tauri opens the terminal first and treats save failures as a toast,
        // not as a failed SSH connection attempt.
        if let Err(error) = self.connection_store.upsert(request) {
            self.push_command_palette_toast(
                self.i18n.t("modals.new_connection.save_failed"),
                Some(error.to_string()),
                TerminalNoticeVariant::Error,
                cx,
            );
            cx.notify();
            return;
        }
        self.queue_cloud_sync_dirty_refresh(cx);
    }

    pub(in crate::workspace) fn queue_ssh_terminal_tab_for_node_with_mark_used(
        &mut self,
        origin: TerminalLaunchOrigin,
        node_id: NodeId,
        preflight: SshOpenPreflight<'_>,
        post_connect_command: Option<String>,
        title: String,
        saved_connection_id: Option<String>,
        mark_used_connection_id: Option<String>,
        mut save_after_open: Option<SaveConnectionWithSftpPolicy>,
        open_sftp_on_connect: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        if !self.ssh_nodes.contains_key(&node_id)
            && !self.ensure_workspace_ssh_node_from_runtime(&node_id)
        {
            anyhow::bail!("SSH node {} has no runtime config", node_id.0);
        }
        if let Some(saved_connection_id) = saved_connection_id.as_deref() {
            self.associate_existing_node_with_saved_connection(&node_id, saved_connection_id);
            self.remember_node_icon(&node_id, cx);
            self.sync_ssh_tool_policies(Some(&node_id), cx);
        }
        // An explicit "new terminal" on a saved node still needs a fresh shell.
        let existing = mark_used_connection_id
            .as_ref()
            .and_then(|_| self.saved_terminal_for_node(&node_id, cx))
            .filter(|(session, _)| self.focus_terminal_session(*session, window, cx));
        if self.node_is_ready_for_terminal(&node_id) {
            if let Some((session, _)) = existing {
                if !self.ensure_ssh_terminal_session_running(&node_id, session, cx) {
                    return Ok(());
                }
                self.maybe_open_sftp_after_terminal_open(
                    origin,
                    &node_id,
                    session,
                    open_sftp_on_connect,
                    window,
                    cx,
                );
            } else {
                self.create_initial_ssh_terminal_tab_for_existing_node(
                    origin,
                    &node_id,
                    post_connect_command,
                    title,
                    open_sftp_on_connect,
                    window,
                    cx,
                )?;
            }
            if let Some(request) = save_after_open {
                self.save_connection_after_terminal_open(request, cx);
            }
            if let Some(connection_id) = mark_used_connection_id {
                self.queue_ssh_open_writes(vec![(node_id, connection_id)], false, cx);
            }
            return Ok(());
        }
        let (intent, preflight) = preflight.resolve(
            &self.node_router,
            &node_id,
            || {
                self.workspace_runtime
                    .read(cx)
                    .node_has_in_flight_connection(&node_id)
                    || self.node_connection_is_active_or_connecting(&node_id)
            },
            origin,
            mark_used_connection_id.as_deref(),
            saved_connection_id,
            open_sftp_on_connect,
            self.ssh_nodes.get(&node_id),
        );
        if let Some(intent) = intent {
            if self.start_existing_session_tree_connect(
                node_id.clone(),
                title.clone(),
                intent,
                &mut save_after_open,
                window,
                cx,
            ) {
                cx.notify();
                return Ok(());
            }
        }
        let queue_outcome = self.workspace_runtime.update(cx, |runtime, runtime_cx| {
            runtime.queue_ssh_terminal_open(
                runtime_entity::PendingSshTerminalOpen {
                    origin,
                    reconnect_session_id: existing.as_ref().map(|(session, _)| *session),
                    node_id: node_id.clone(),
                    post_connect_command,
                    mark_used_connection_id,
                    save_after_open,
                    cleanup_node_id: None,
                    title,
                    open_sftp_on_connect,
                },
                runtime_cx,
            )
        });
        if queue_outcome == runtime_entity::QueueSshTerminalOpenOutcome::WorkspaceShuttingDown {
            return Err(anyhow::anyhow!("workspace runtime is shutting down"));
        }
        if queue_outcome == runtime_entity::QueueSshTerminalOpenOutcome::Ready {
            cx.notify();
            return Ok(());
        }
        if let Some((_, pane)) = &existing
            && pane.read(cx).can_reconnect_ssh()
        {
            pane.update(cx, |pane, cx| pane.set_ssh_reconnect_pending(true, cx));
        }
        if !self
            .workspace_runtime
            .read(cx)
            .node_has_in_flight_connection(&node_id)
            && !self.ensure_node_connection_started_for_open(&node_id, preflight, cx)
        {
            if let Some((session, pane)) = existing {
                self.workspace_runtime.update(cx, |runtime, _| {
                    runtime.remove_pending_ssh_terminal_reconnect(&node_id, session);
                });
                pane.update(cx, |pane, cx| pane.clear_ssh_reconnect_waiting(cx));
            }
            if let Some(node) = self.ssh_nodes.get_mut(&node_id) {
                node.pending_auth_save_target = None;
            }
        }
        cx.notify();
        Ok(())
    }

    fn ensure_ssh_terminal_session_running(
        &mut self,
        node_id: &NodeId,
        session: TerminalSessionId,
        cx: &mut Context<Self>,
    ) -> bool {
        // Automatic recovery can restore this exact pane before a queued open arrives.
        let Some(pane) = self.terminal_pane_for_session(session, cx) else {
            return false;
        };
        pane.read(cx).ssh_reconnect_starting()
            || pane.read(cx).lifecycle().is_running()
            || self.reconnect_ssh_terminal_session(session, node_id, false, cx)
    }

    pub(in crate::workspace) fn open_ready_ssh_terminal_requests(
        &mut self,
        requests: Vec<runtime_entity::PendingSshTerminalOpen>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let mut opened = false;
        let mut used = Vec::new();
        for request in requests {
            if let Some(session_id) = request.reconnect_session_id {
                if !self.ensure_ssh_terminal_session_running(&request.node_id, session_id, cx) {
                    continue;
                }
                self.maybe_open_sftp_after_terminal_open(
                    request.origin,
                    &request.node_id,
                    session_id,
                    request.open_sftp_on_connect,
                    window,
                    cx,
                );
            } else if let Err(error) = self.create_initial_ssh_terminal_tab_for_existing_node(
                request.origin,
                &request.node_id,
                request.post_connect_command,
                request.title,
                request.open_sftp_on_connect,
                window,
                cx,
            ) {
                if self
                    .node_router
                    .runtime_store()
                    .discovery_origin(&request.node_id)
                    .is_some()
                {
                    self.report_discovery_open_error(error.to_string(), cx);
                }
                continue;
            }
            if let Some(save_request) = request.save_after_open {
                self.queue_ssh_open_writes(std::mem::take(&mut used), false, cx);
                self.flush_ssh_open_writes(cx);
                self.save_connection_after_terminal_open(save_request, cx);
            }
            if let Some(connection_id) = request.mark_used_connection_id {
                used.push((request.node_id, connection_id));
            }
            opened = true;
        }
        self.queue_ssh_open_writes(used, false, cx);
        opened
    }

    pub(in crate::workspace) fn node_is_ready_for_terminal(&self, node_id: &NodeId) -> bool {
        self.node_router
            .node_state(node_id)
            .is_ok_and(|snapshot| snapshot.state.readiness == NodeReadiness::Ready)
    }

    pub(in crate::workspace) fn register_terminal_endpoint_session(
        &mut self,
        node_id: &NodeId,
        session_id: TerminalSessionId,
        session: SharedTerminalSession,
        cx: &mut Context<Self>,
    ) {
        let endpoint = TerminalEndpoint {
            // Native GPUI does not need a loopback WebSocket, but the owner
            // boundary mirrors Tauri: NodeRouter exposes a stable terminal
            // endpoint and GPUI panes consume the session by id instead of
            // being the authoritative terminal owner.
            ws_port: 0,
            ws_token: zeroize::Zeroizing::new(format!("native-terminal-{}", session_id.0)),
            session_id: session_id.0.to_string(),
        };
        let retained = self.workspace_runtime.update(cx, |runtime, _cx| {
            runtime.retain_terminal_endpoint_session(session_id, session)
        });
        debug_assert!(
            retained,
            "registered SSH terminal must retain its endpoint session"
        );
        // Register every endpoint. NodeRouter keeps the first endpoint primary
        // and can elect another live endpoint when that terminal closes.
        self.workspace_runtime
            .read(cx)
            .bind_ssh_terminal_endpoint(node_id, endpoint);
    }

    pub(in crate::workspace) fn open_settings_tab(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tab_id = if let Some(tab) = self
            .tabs(cx)
            .iter()
            .find(|tab| tab.kind == TabKind::Settings)
        {
            tab.id
        } else {
            let tab_id = self.alloc_tab_id(cx);
            self.insert_tab(
                Tab {
                    id: tab_id,
                    kind: TabKind::Settings,
                    title: self.i18n.t("settings_view.title"),
                    title_source: TabTitleSource::I18nKey("settings_view.title"),
                    root_pane: None,
                    active_pane_id: None,
                },
                cx,
            );
            tab_id
        };
        if self.focus_detached_tab_window(tab_id, cx) {
            return;
        }
        self.set_main_window_active_tab(Some(tab_id), cx);
        self.active_surface = ActiveSurface::Settings;
        self.needs_active_pane_focus = false;
        // Opening Settings must preserve the user's current primary-sidebar state.
        self.reveal_active_tab(window, cx);
        if self.settings_workspace.read(cx).route_snapshot().active_tab == SettingsTab::General {
            self.refresh_cli_companion_status(cx);
            #[cfg(not(target_os = "macos"))]
            self.refresh_launch_at_login_status(cx);
        }
        cx.notify();
    }
}

#[cfg(test)]
mod create_tests {
    use super::*;

    use oxideterm_gpui_ssh_runtime::nodes::prepare_saved_proxy_reuse;
    use oxideterm_session_adapter::restore::{deduplicate_restored_routes, saved_origin_config};
    fn saved_connection_metadata(id: &str) -> oxideterm_connections::SavedConnection {
        // This fixture deliberately has no runtime credential so reuse can be
        // verified against persisted route identity alone.
        serde_json::from_value(serde_json::json!({
            "id": id,
            "name": "Saved connection",
            "host": "shared.example.com",
            "port": 22,
            "username": "ops",
            "auth": { "type": "password" },
            "created_at": "2026-01-01T00:00:00Z"
        }))
        .expect("valid saved connection fixture")
    }

    #[test]
    fn restored_saved_proxy_route_preserves_hop_names_and_reuse_identity() {
        let directory = tempfile::tempdir().unwrap();
        let mut store =
            oxideterm_connections::ConnectionStore::load(directory.path().join("connections.json"))
                .unwrap();
        let mut jump = saved_connection_metadata("jump");
        jump.name = "Saved\tjump".into();
        jump.host = "jump.example.com".into();
        jump.auth = oxideterm_connections::SavedAuth::Agent;
        store.upsert_imported_connection(jump).unwrap();
        let mut target = saved_connection_metadata("destination");
        target.name = "Saved\tdestination".into();
        target.auth = oxideterm_connections::SavedAuth::Agent;
        target.options.jump_host = Some("jump".into());
        target.upstream_proxy = SavedUpstreamProxyPolicy::Custom {
            proxy: oxideterm_connections::SavedUpstreamProxyConfig {
                protocol: oxideterm_connections::SavedUpstreamProxyProtocol::Socks5,
                host: "proxy.example.com".into(),
                port: 1080,
                auth: oxideterm_connections::SavedUpstreamProxyAuth::None,
                remote_dns: true,
                no_proxy: String::new(),
            },
        };
        store.upsert_imported_connection(target.clone()).unwrap();
        let settings = PersistedSettings::default();
        let requested =
            oxideterm_session_adapter::ssh_config_from_saved_connection(&store, &settings, &target)
                .unwrap();
        let mut config = requested.clone();
        let hops = config
            .proxy_chain
            .take()
            .unwrap()
            .into_iter()
            .map(|hop| ssh_config_from_proxy_hop(hop, &config))
            .collect();
        let router = NodeRouter::new(SshConnectionRegistry::new(ConnectionPoolConfig::default()));
        let route = router
            .expand_manual_preset("destination", hops, config)
            .unwrap();
        let titles = |router: &NodeRouter| {
            route
                .path_node_ids
                .iter()
                .map(|id| {
                    let node = router.node_metadata(id).unwrap();
                    saved_tree_node_title(&store, &node.origin, &node.username, &node.host)
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(titles(&router), ["Saved jump", "Saved destination"]);
        assert_eq!(
            router
                .node_runtime_snapshot(&route.path_node_ids[0])
                .unwrap()
                .config
                .upstream_proxy
                .unwrap()
                .host,
            "proxy.example.com"
        );

        let bytes = serde_json::to_vec(&router.export_persistence_snapshot()).unwrap();
        let persisted: NodeTreePersistenceSnapshot = serde_json::from_slice(&bytes).unwrap();
        let mut snapshot = router.export_tree_snapshot();
        for node in &mut snapshot.nodes {
            let saved = persisted
                .nodes
                .iter()
                .find(|saved| saved.id == node.id)
                .unwrap();
            assert!(saved.config.is_none());
            // Pre-role snapshots carry only the saved id and hop index.
            let mut legacy = serde_json::to_value(&saved.origin).unwrap();
            legacy.as_object_mut().unwrap().remove("is_target");
            node.origin = serde_json::from_value(legacy).unwrap();
            node.config = saved_origin_config(&store, &settings, &mut node.origin).unwrap();
            assert_eq!(
                node.origin.saved_target_id(),
                (node.id == route.target_node_id).then_some("destination")
            );
        }
        let restored = NodeRouter::new(SshConnectionRegistry::new(ConnectionPoolConfig::default()));
        restored.apply_tree_snapshot(snapshot).unwrap();
        assert_eq!(titles(&restored), ["Saved jump", "Saved destination"]);
        assert_eq!(
            restored
                .node_metadata(&route.path_node_ids[0])
                .unwrap()
                .host,
            "jump.example.com"
        );
        assert_eq!(
            restored.path_to_node(&route.target_node_id).unwrap(),
            route.path_node_ids
        );
        let nodes = HashMap::from([(
            route.target_node_id.clone(),
            WorkspaceSshNode::new(
                Some("destination".into()),
                &requested,
                "Saved destination".into(),
                Vec::new(),
                NodeReadiness::Disconnected,
            ),
        )]);
        let index = HashMap::from([("destination".into(), route.target_node_id.clone())]);
        assert_eq!(
            reusable_indexed_saved_node_for_config(
                &index,
                &nodes,
                &restored,
                "destination",
                &requested,
            ),
            Some(route.target_node_id)
        );
    }

    fn attach_failing_ssh_terminal(
        ws: &mut WorkspaceApp,
        node: &NodeId,
        window: &mut Window,
        cx: &mut Context<WorkspaceApp>,
    ) -> TerminalSessionId {
        // The registry binding is ready, but the in-memory transport cannot open a
        // shell channel. This leaves a real exited SSH pane without dialing a host.
        let config = ws.node_router.node_runtime_snapshot(node).unwrap().config;
        let handle = ws
            .ssh_registry
            .acquire(config, ConnectionConsumer::NodeRouter(node.0.clone()));
        handle.set_physical(Arc::new(()));
        ws.ssh_registry
            .mark_state(handle.connection_id(), ConnectionState::Active);
        ws.node_router
            .bind_connection(node, handle.connection_id())
            .unwrap();
        ws.create_ssh_terminal_tab_for_existing_node_with_policy(
            node,
            None,
            "Existing".into(),
            false,
            window,
            cx,
        )
        .unwrap()
    }

    #[gpui::test]
    async fn saved_open_restarts_an_exited_shell_once_and_retries_offline_in_place(
        cx: &mut gpui::TestAppContext,
    ) {
        use crate::workspace::session_manager::tests::isolated_workspace_fixture;

        let Some(_dir) = isolated_workspace_fixture(cx, "OXIDETERM_SAVED_REOPEN_DIR") else {
            return;
        };
        cx.executor().allow_parking();
        let (shell, cx) = cx.add_window_view(|window, cx| {
            let ws = cx.new(|cx| WorkspaceApp::new(window, cx, None, None).unwrap());
            WorkspaceWindowShell::new(ws, window, cx)
        });
        let ws = shell.read_with(cx, |shell, _| shell.session_entity());
        let saved = saved_connection_metadata("reopen");
        let config = SshConfig {
            host: saved.host.clone(),
            username: saved.username.clone(),
            pre_connect_command: Some("exit 37".into()),
            proxy_command: Some(oxideterm_ssh::ProxyCommandConfig::Unavailable),
            ..Default::default()
        };
        let (node, session, pane, tab) = cx.update(|window, cx| {
            ws.update(cx, |ws, cx| {
                ws.connection_store
                    .upsert_imported_connection(saved.clone())
                    .unwrap();
                let node = ws.materialize_ssh_root_node(
                    config.clone(),
                    saved.name.clone(),
                    Some(saved.id.clone()),
                );
                let session = attach_failing_ssh_terminal(ws, &node, window, cx);
                let pane = ws.terminal_pane_for_session(session, cx).unwrap();
                (node, session, pane, ws.active_tab_id(cx).unwrap())
            })
        });
        let reopen = |ws: &mut WorkspaceApp,
                      attempt: &str,
                      window: &mut Window,
                      cx: &mut Context<WorkspaceApp>| {
            ws.open_or_create_saved_ssh_terminal_tab(
                saved.id.clone(),
                TerminalLaunchOrigin::Manual,
                config.clone(),
                saved.name.clone(),
                None,
                false,
                Some(attempt),
                window,
                cx,
            )
            .unwrap();
        };
        cx.condition(&pane, |pane, _| pane.can_reconnect_ssh())
            .await;
        cx.update(|window, cx| {
            ws.update(cx, |ws, cx| {
                ws.open_settings_tab(window, cx);
                assert!(!ws.try_reuse_active_saved_connection_terminal(
                    &saved.id, &saved, false, window, cx,
                ));
                reopen(ws, "restart", window, cx);
                reopen(ws, "duplicate", window, cx);
                assert_eq!(ws.active_tab_id(cx), Some(tab));
                assert_eq!(pane.read(cx).ssh_reconnect_generation(), 1);
            })
        });
        cx.condition(&pane, |pane, _| pane.can_reconnect_ssh())
            .await;
        cx.update(|window, cx| {
            ws.update(cx, |ws, cx| {
                ws.workspace_runtime
                    .update(cx, |runtime, _| runtime.reset_node_connection(&node));
                reopen(ws, "offline", window, cx);
                reopen(ws, "duplicate", window, cx);
                let runtime = ws.workspace_runtime.read(cx);
                assert!(runtime.has_trace_attempt("offline"));
                assert!(!runtime.has_trace_attempt("duplicate"));
                assert!(!pane.read(cx).can_reconnect_ssh());
            })
        });
        cx.condition(&pane, |pane, _| pane.can_reconnect_ssh())
            .await;
        ws.read_with(cx, |ws, cx| {
            let runtime = ws.workspace_runtime.read(cx);
            assert_eq!(runtime.ssh_terminal_session_ids_for_node(&node), [session]);
            assert!(!runtime.node_has_in_flight_connection(&node));
        });
        // Unlike the verified saved-open path above, a sidebar click must
        // stage the root before any transport starts. The failed gate keeps
        // this fixture local even if the worker runs before the assertion.
        cx.update(|window, cx| {
            ws.update(cx, |ws, cx| {
                ws.queue_ssh_terminal_tab_for_sidebar_node(node.clone(), window, cx)
                    .unwrap();
                let flow = ws.connections.flow.read(cx);
                let (step, _) = flow.active_proxy_step().expect("direct preflight");
                assert_eq!(step.node_id, node);
                assert!(!step.can_connect_without_preflight());
                assert!(
                    !ws.workspace_runtime
                        .read(cx)
                        .node_has_in_flight_connection(&node)
                );
            })
        });
    }

    fn saved_proxy_destination() -> oxideterm_connections::SavedConnection {
        let mut target = saved_connection_metadata("destination");
        target.upstream_proxy = SavedUpstreamProxyPolicy::Direct;
        target.auth = oxideterm_connections::SavedAuth::Agent;
        target.proxy_chain.push(
            serde_json::from_value(serde_json::json!({
                "saved_connection_id": "jump",
                "host": "jump.example.com",
                "username": "ops",
                "auth": { "type": "agent" }
            }))
            .unwrap(),
        );
        target
    }

    #[gpui::test]
    async fn saved_proxy_open_refreshes_existing_route_without_replacing_consumers(
        cx: &mut gpui::TestAppContext,
    ) {
        use crate::workspace::session_manager::tests::isolated_workspace_fixture;

        let Some(_dir) = isolated_workspace_fixture(cx, "OXIDETERM_PROXY_REUSE_DIR") else {
            return;
        };
        cx.executor().allow_parking();
        let (shell, cx) = cx.add_window_view(|window, cx| {
            let ws = cx.new(|cx| WorkspaceApp::new(window, cx, None, None).unwrap());
            WorkspaceWindowShell::new(ws, window, cx)
        });
        let ws = shell.read_with(cx, |shell, _| shell.session_entity());
        cx.update(|window, cx| {
            ws.update(cx, |ws, cx| {
                let target = saved_proxy_destination();
                ws.connection_store
                    .upsert_imported_connection(target.clone())
                    .unwrap();
                let mut requested = oxideterm_session_adapter::ssh_config_from_saved_connection(
                    &ws.connection_store,
                    ws.settings_store.settings(),
                    &target,
                )
                .unwrap();
                let route = ws
                    .expand_ssh_connection_tree(
                        Some(&target.id),
                        requested.clone(),
                        "Old name".into(),
                    )
                    .unwrap();
                let hop = &route.path_node_ids[0];
                let destination = &route.target_node_id;
                assert_eq!(ws.ssh_nodes[hop].title, "ops@jump.example.com");
                let mut jump = saved_connection_metadata("jump");
                jump.host = "jump.example.com".into();
                jump.name = "Production bastion".into();
                jump.auth = oxideterm_connections::SavedAuth::Agent;
                ws.connection_store
                    .upsert_imported_connection(jump)
                    .unwrap();
                requested.auth = AuthMethod::password("current-target");
                requested.proxy_chain.as_mut().unwrap()[0].auth =
                    AuthMethod::password("current-hop");
                attach_failing_ssh_terminal(ws, destination, window, cx);
                ws.workspace_runtime.update(cx, |runtime, _| {
                    runtime.reset_node_connection(destination);
                });
                // Stop at the existing route's lock, before any network preflight.
                ws.workspace_runtime.update(cx, |runtime, _| {
                    assert!(runtime.try_lock_connecting_node(hop));
                });
                ws.start_saved_connection_flow(
                    target.id.clone(),
                    TerminalLaunchOrigin::Manual,
                    requested.clone(),
                    target.name.clone(),
                    None,
                    false,
                    window,
                    cx,
                );
                ws.workspace_runtime
                    .update(cx, |runtime, _| runtime.unlock_connecting_node(hop));
                assert!(
                    ws.connections
                        .session_manager
                        .read(cx)
                        .status
                        .as_deref()
                        .is_some_and(|status| status.contains("NODE_LOCK_BUSY"))
                );
                assert_eq!(&ws.saved_ssh_nodes[&target.id], destination);
                assert_eq!(ws.node_router.root_node_ids(), [hop.clone()]);
                assert_eq!(ws.ssh_nodes[hop].title, "Production bastion");
                assert_eq!(ws.ssh_nodes[destination].title, target.name);
                ws.connection_store.delete("jump").unwrap();
                let metadata = ws.node_router.node_metadata(hop).unwrap();
                assert_eq!(
                    saved_tree_node_title(
                        &ws.connection_store,
                        &metadata.origin,
                        &metadata.username,
                        &metadata.host
                    ),
                    "ops@jump.example.com"
                );
                for (node, expected) in [(hop, "current-hop"), (destination, "current-target")] {
                    assert_eq!(
                        ws.node_router
                            .node_runtime_snapshot(node)
                            .unwrap()
                            .config
                            .auth,
                        AuthMethod::password(expected)
                    );
                }
                ws.node_router
                    .bind_sftp_session(destination, "files", None)
                    .unwrap();
                requested.proxy_chain.as_mut().unwrap()[0].host = "other.example.com".into();
                assert!(
                    prepare_saved_proxy_reuse(
                        &mut ws.saved_ssh_nodes,
                        &mut ws.ssh_nodes,
                        &ws.node_router,
                        &ws.connection_store,
                        &target.id,
                        &requested,
                        &target.name,
                    )
                    .is_none()
                );
                assert!(!ws.saved_ssh_nodes.contains_key(&target.id));
                assert_eq!(ws.ssh_nodes[destination].title, target.name);
                assert_eq!(
                    ws.node_router.path_to_node(destination).unwrap(),
                    route.path_node_ids
                );
                assert_eq!(
                    ws.node_router
                        .node_metadata(destination)
                        .unwrap()
                        .sftp_session_id
                        .as_deref(),
                    Some("files")
                );
            });
        });
    }

    #[test]
    fn restored_proxy_routes_prefer_current_chain_and_keep_independent_children() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = ConnectionStore::load(dir.path().join("connections.json")).unwrap();
        let mut target = saved_proxy_destination();
        target.proxy_chain[0].saved_connection_id = None;
        store.upsert_imported_connection(target).unwrap();
        let mut jump = saved_connection_metadata("same-endpoint");
        jump.host = "jump.example.com".into();
        jump.auth = oxideterm_connections::SavedAuth::Agent;
        store.upsert_imported_connection(jump).unwrap();
        let router = NodeRouter::new(SshConnectionRegistry::default());
        let expand = |host| {
            router
                .expand_manual_preset(
                    "destination",
                    vec![SshConfig::password(host, 22, "ops", "hop")],
                    SshConfig::password("shared.example.com", 22, "ops", "target"),
                )
                .unwrap()
        };
        let current = expand("jump.example.com");
        let older = expand("jump.example.com");
        let obsolete = expand("obsolete.example.com");
        let retained = expand("other.example.com");
        let child = NodeId::new("independent");
        router
            .runtime_store()
            .upsert_child_node_with_origin(
                retained.target_node_id.clone(),
                child.clone(),
                SshConfig::password("child.example.com", 22, "ops", "child"),
                NodeOrigin::DrillDown {
                    timestamp: 0,
                    saved_connection_id: None,
                    saved_prefix_count: None,
                },
            )
            .unwrap();
        let mut snapshot = router.export_tree_snapshot();
        for node in &mut snapshot.nodes {
            node.created_at_ms = if node.id == current.target_node_id {
                2
            } else if node.id == older.target_node_id {
                1
            } else {
                3
            };
        }
        let winners = deduplicate_restored_routes(&mut snapshot, &store);
        assert_eq!(winners["destination"], current.target_node_id);
        assert_eq!(
            snapshot.root_ids,
            [
                current.path_node_ids[0].clone(),
                retained.path_node_ids[0].clone()
            ]
        );
        let restored = NodeRouter::new(SshConnectionRegistry::default());
        restored.apply_tree_snapshot(snapshot).unwrap();
        for id in older.path_node_ids.iter().chain(&obsolete.path_node_ids) {
            assert!(!restored.contains_node(id));
        }
        let mut path = retained.path_node_ids;
        path.push(child.clone());
        assert_eq!(restored.path_to_node(&child).unwrap(), path);
        let hop = restored.node_metadata(&current.path_node_ids[0]).unwrap();
        assert_eq!(
            saved_tree_node_title(&store, &hop.origin, &hop.username, &hop.host),
            "ops@jump.example.com"
        );
    }

    #[test]
    fn metadata_only_saved_reuse_requires_owner_and_current_route() {
        let router = NodeRouter::new(SshConnectionRegistry::new(ConnectionPoolConfig::default()));
        let node_id = NodeId::new("saved-node");
        router.upsert_node_with_origin(
            node_id.clone(),
            SshConfig::password("shared.example.com", 22, "ops", "runtime-secret"),
            NodeOrigin::Restored {
                saved_connection_id: "saved-a".to_string(),
            },
        );
        let requested = SshConfig::password("shared.example.com", 22, "ops", "runtime-secret");
        let node = WorkspaceSshNode::new(
            Some("saved-a".to_string()),
            &requested,
            "Saved A".to_string(),
            Vec::new(),
            NodeReadiness::Ready,
        );
        let store_path = std::env::temp_dir().join(format!(
            "oxideterm-saved-reuse-{}.json",
            uuid::Uuid::new_v4()
        ));
        let store = oxideterm_connections::ConnectionStore::load_read_only(store_path)
            .expect("empty read-only connection store");
        let mut connection = saved_connection_metadata("saved-a");

        assert!(indexed_saved_node_matches_saved_connection(
            &router,
            &store,
            &node_id,
            &node,
            &connection,
            "saved-a",
        ));
        assert!(!indexed_saved_node_matches_saved_connection(
            &router,
            &store,
            &node_id,
            &node,
            &connection,
            "saved-b",
        ));

        connection
            .proxy_chain
            .push(oxideterm_connections::SavedProxyHop {
                saved_connection_id: None,
                totp_credential_id: None,
                host: "jump.example.com".to_string(),
                port: 22,
                username: "ops".to_string(),
                auth: oxideterm_connections::SavedAuth::Agent,
                agent_forwarding: false,
                identity_agent: None,
                agent_forwarding_socket: None,
                legacy_ssh_compatibility: false,
                ssh_algorithms: oxideterm_connections::SshAlgorithmPreferences::default(),
            });
        assert!(!indexed_saved_node_matches_saved_connection(
            &router,
            &store,
            &node_id,
            &node,
            &connection,
            "saved-a",
        ));
    }

    #[test]
    fn duplicated_local_cwd_preserves_wsl_shell_cwd_skips_host_process_fallback_and_falls_back_on_missing_local_dir()
     {
        use oxideterm_environment::CurrentDirectorySource;
        use std::path::PathBuf;

        // WSL keeps shell-reported Linux paths without running host Path::is_dir().
        assert_eq!(
            resolve_duplicated_local_cwd(
                true,
                Some((
                    PathBuf::from("/home/alice/project"),
                    CurrentDirectorySource::ShellIntegration,
                )),
                Some(PathBuf::from("/srv/fallback")),
                |_| false,
            ),
            Some(PathBuf::from("/home/alice/project")),
        );

        // WSL ignores host wsl.exe ProcessFallback and preserves the profile fallback or None (--cd ~).
        assert_eq!(
            resolve_duplicated_local_cwd(
                true,
                Some((
                    PathBuf::from(r"C:\Windows\System32"),
                    CurrentDirectorySource::ProcessFallback,
                )),
                Some(PathBuf::from("/srv/fallback")),
                |_| true,
            ),
            Some(PathBuf::from("/srv/fallback")),
        );
        assert_eq!(
            resolve_duplicated_local_cwd(
                true,
                Some((
                    PathBuf::from(r"C:\Windows\System32"),
                    CurrentDirectorySource::ProcessFallback,
                )),
                None,
                |_| true,
            ),
            None,
        );

        // Non-WSL local shells keep an existing live directory and fall back when deleted.
        let existing = PathBuf::from("/tmp/existing");
        let fallback = PathBuf::from("/tmp/fallback");
        let deleted = PathBuf::from("/tmp/deleted");
        assert_eq!(
            resolve_duplicated_local_cwd(
                false,
                Some((existing.clone(), CurrentDirectorySource::ProcessFallback)),
                Some(fallback.clone()),
                |path| path == existing.as_path() || path == fallback.as_path(),
            ),
            Some(existing.clone()),
        );
        assert_eq!(
            resolve_duplicated_local_cwd(
                false,
                Some((deleted.clone(), CurrentDirectorySource::ShellIntegration)),
                Some(fallback.clone()),
                |path| path == fallback.as_path(),
            ),
            Some(fallback.clone()),
        );
        assert_eq!(
            resolve_duplicated_local_cwd(
                false,
                Some((deleted, CurrentDirectorySource::ShellIntegration)),
                Some(PathBuf::from("/tmp/also-missing")),
                |_| false,
            ),
            None,
        );
    }
}
