// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use oxideterm_session_adapter::ssh_config_from_saved_connection;

impl WorkspaceApp {
    pub(in crate::workspace) fn show_missing_remote_desktop_plugin(
        &self,
        protocol: RemoteDesktopProtocol,
        cx: &mut Context<Self>,
    ) {
        let plugin_id = self
            .plugin_entity
            .read(cx)
            .installed_remote_desktop_plugin_id(protocol)
            .map(str::to_owned)
            .unwrap_or_else(|| format!("com.oxideterm.remote-desktop.{}", protocol.provider_id()));
        self.show_required_plugin_notice(&plugin_id, &protocol.provider_id().to_uppercase(), cx);
    }
    pub(in crate::workspace) fn remote_desktop_provider(
        &self,
        protocol: RemoteDesktopProtocol,
        cx: &App,
    ) -> Option<RemoteDesktopProviderManifest> {
        self.plugin_entity
            .read(cx)
            .remote_desktop_providers()
            .into_iter()
            .find(|provider| provider.protocol == protocol)
    }

    /// Opens a remote desktop profile. Returns the created tab when the tab
    /// exists synchronously; deferred paths (pre-connect commands, SSH gateway
    /// tunnels) open their tab later and return `None`.
    pub(in crate::workspace) fn open_remote_desktop_connection_for_connection(
        &mut self,
        profile: RemoteDesktopConnectionProfile,
        password: Option<RemoteDesktopSecret>,
        ssh_gateway_connection_id: Option<String>,
        connection_attempt_id: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<TabId> {
        self.launch_remote_desktop(
            profile,
            password,
            ssh_gateway_connection_id,
            connection_attempt_id,
            false,
            window,
            cx,
        )
    }
    fn launch_remote_desktop(
        &mut self,
        mut profile: RemoteDesktopConnectionProfile,
        password: Option<RemoteDesktopSecret>,
        ssh_gateway_connection_id: Option<String>,
        mut connection_attempt_id: Option<String>,
        gate_passed: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<TabId> {
        let epoch = self.app_lock.lock_enter_gen;
        if connection_attempt_id
            .as_ref()
            .is_some_and(|id| !self.standalone_connections.is_connecting_attempt(id))
        {
            return None;
        }
        let Some(provider) = self.remote_desktop_provider(profile.protocol, cx) else {
            if let Some(attempt) = connection_attempt_id.as_deref() {
                self.standalone_connections.mark_attempt_error(attempt);
            }
            self.show_missing_remote_desktop_plugin(profile.protocol, cx);
            return None;
        };
        if connection_attempt_id.is_none()
            && (profile.pre_connect_command.is_some() || ssh_gateway_connection_id.is_some())
        {
            let kind =
                standalone_connections::StandaloneConnectionKind::remote_desktop(profile.protocol);
            let launch = standalone_connections::StandaloneConnectionLaunch::remote_desktop(
                &self.connection_store,
                &profile,
                &provider,
                password.as_ref(),
                ssh_gateway_connection_id.as_deref(),
            );
            connection_attempt_id = Some(self.standalone_connections.insert_pending(
                kind,
                profile.label.clone(),
                launch,
            ));
        }
        if !gate_passed && let Some(command) = profile.pre_connect_command.clone() {
            // The desktop provider must not open before the local precondition
            // succeeds; the attempt continues through the same path afterwards.
            let window_handle = window.window_handle();
            let i18n = self.i18n.clone();
            let (gate, window_close) = self.spawn_window_pre_connect(command, window, cx);
            let owner = connection_attempt_id.clone();
            let task = cx.spawn(async move |workspace, cx| {
                let _window_close = window_close;
                let Ok(result) = gate.await else {
                    return;
                };
                let failure = result.err();
                let _ = cx.update_window(window_handle, move |_, window, cx| {
                    let _ = workspace.update(cx, |workspace, cx| {
                        if connection_attempt_id.as_deref().is_none_or(|id| {
                            !workspace.standalone_connections.is_connecting_attempt(id)
                        }) {
                            return;
                        }
                        if !workspace.accepts_launch(epoch, cx) {
                            if let Some(id) = connection_attempt_id.as_deref() {
                                workspace.standalone_connections.cancel_attempt(id);
                            }
                            return;
                        }
                        if let Some(failure) = failure {
                            let message = oxideterm_terminal::pre_connect_failure_message(
                                Some(&i18n),
                                failure,
                            );
                            if let Some(attempt) = connection_attempt_id.as_deref() {
                                workspace.standalone_connections.mark_attempt_error(attempt);
                            }
                            workspace
                                .connections
                                .session_manager
                                .update(cx, |manager, cx| manager.set_status(Some(message), cx));
                            cx.notify();
                            return;
                        }
                        workspace.launch_remote_desktop(
                            profile,
                            password,
                            ssh_gateway_connection_id,
                            connection_attempt_id,
                            true,
                            window,
                            cx,
                        );
                    });
                });
            });
            self.standalone_connections
                .track_start(owner.as_deref(), task);
            return None;
        }
        if let Some(attempt) = connection_attempt_id.as_deref() {
            let launch = standalone_connections::StandaloneConnectionLaunch::remote_desktop(
                &self.connection_store,
                &profile,
                &provider,
                password.as_ref(),
                ssh_gateway_connection_id.as_deref(),
            );
            self.standalone_connections.replace_launch_for_attempt(
                attempt,
                profile.label.clone(),
                launch,
            );
        }
        // The launch record owns the gate; it is never part of the provider payload.
        profile.pre_connect_command = None;
        let Some(ssh_gateway_connection_id) = ssh_gateway_connection_id else {
            return self.open_remote_desktop_connection_tab_for_connection(
                profile,
                password,
                None,
                None,
                connection_attempt_id,
                window,
                cx,
            );
        };
        // Gateway transport has one route owner; never proxy the loopback tunnel again.
        profile.socks_proxy = None;
        let reconnect_gateway_connection_id = ssh_gateway_connection_id.clone();
        let pending_tunnel =
            match self.start_remote_desktop_ssh_tunnel(ssh_gateway_connection_id, &profile, cx) {
                Ok(pending_tunnel) => pending_tunnel,
                Err(error) => {
                    self.report_remote_desktop_ssh_gateway_error(error, cx);
                    if let Some(connection_attempt_id) = connection_attempt_id.as_deref() {
                        self.standalone_connections
                            .mark_attempt_error(connection_attempt_id);
                    }
                    return None;
                }
            };
        let window_handle = window.window_handle();
        let owner = connection_attempt_id.clone();
        let task = cx.spawn(async move |workspace, cx| {
            match pending_tunnel.finish().await {
                Ok((transport_endpoint, lease)) => {
                    profile.transport_endpoint = Some(transport_endpoint);
                    let _ = cx.update_window(window_handle, move |_, window, cx| {
                        let _ = workspace.update(cx, |workspace, cx| {
                            if !workspace.accepts_launch(epoch, cx) {
                                if let Some(id) = connection_attempt_id.as_deref() {
                                    workspace.standalone_connections.cancel_attempt(id);
                                }
                                return;
                            }
                            if connection_attempt_id.as_deref().is_some_and(|attempt_id| {
                                !workspace
                                    .standalone_connections
                                    .is_connecting_attempt(attempt_id)
                            }) {
                                // A disconnect during tunnel setup must not resurrect the session.
                                return;
                            }
                            workspace.open_remote_desktop_connection_tab_for_connection(
                                profile,
                                password,
                                Some(lease),
                                Some(reconnect_gateway_connection_id),
                                connection_attempt_id,
                                window,
                                cx,
                            );
                        });
                    });
                    // If the target window vanished, dropping the captured lease
                    // above tears down the listener without exposing the secret.
                }
                Err(error) => {
                    let _ = workspace.update(cx, |workspace, cx| {
                        if !workspace.accepts_launch(epoch, cx)
                            || connection_attempt_id.as_deref().is_none_or(|id| {
                                !workspace.standalone_connections.is_connecting_attempt(id)
                            })
                        {
                            return;
                        }
                        workspace.report_remote_desktop_ssh_gateway_error(error, cx);
                        if let Some(connection_attempt_id) = connection_attempt_id.as_deref() {
                            workspace
                                .standalone_connections
                                .mark_attempt_error(connection_attempt_id);
                        }
                    });
                }
            }
        });
        self.standalone_connections
            .track_start(owner.as_deref(), task);
        None
    }

    pub(in crate::workspace) fn start_remote_desktop_ssh_tunnel(
        &mut self,
        ssh_gateway_connection_id: String,
        profile: &RemoteDesktopConnectionProfile,
        cx: &mut Context<Self>,
    ) -> Result<PendingRemoteDesktopSshTunnel, String> {
        let runtime = self.forwarding_runtime.clone();
        let (ready, listener) = tokio::sync::watch::channel(false);
        PendingRemoteDesktopSshTunnel::start(profile, &runtime, |target_endpoint| {
            let Some(gateway) = self
                .connection_store
                .get(&ssh_gateway_connection_id)
                .cloned()
            else {
                return Err(self
                    .i18n
                    .t("modals.new_connection.remote_desktop_ssh_gateway_missing"));
            };
            let Some(config) = ssh_config_from_saved_connection(
                &self.connection_store,
                self.settings_store.settings(),
                &gateway,
            ) else {
                return Err(self
                    .i18n
                    .t("modals.new_connection.remote_desktop_ssh_gateway_credentials_missing"));
            };
            let node_id = if config
                .proxy_chain
                .as_ref()
                .is_some_and(|chain| !chain.is_empty())
            {
                match self.expand_ssh_connection_tree(
                    Some(&ssh_gateway_connection_id),
                    config,
                    gateway.name,
                ) {
                    Ok(expansion) => expansion.target_node_id,
                    Err(error) => {
                        return Err(error.to_string());
                    }
                }
            } else {
                self.materialize_ssh_root_node(
                    config,
                    gateway.name,
                    Some(ssh_gateway_connection_id.clone()),
                )
            };
            if !self.ensure_node_connection_started(&node_id, cx) {
                return Err(self
                    .i18n
                    .t("modals.new_connection.remote_desktop_ssh_gateway_connect_failed"));
            }
            let _ = self.connection_store.mark_used(&ssh_gateway_connection_id);

            let lease_id = uuid::Uuid::new_v4().to_string();
            let forwarding_service = self.forwarding_service.clone();
            let worker_service = forwarding_service.clone();
            let worker_lease_id = lease_id.clone();
            let open = async move {
                worker_service
                    .open_remote_desktop_tunnel(
                        worker_lease_id,
                        &node_id,
                        &ssh_gateway_connection_id,
                        ready,
                        target_endpoint.host,
                        target_endpoint.port,
                    )
                    .await
                    .map(|(host, port)| {
                        oxideterm_remote_desktop::RemoteDesktopEndpoint::new(host, port)
                    })
            };
            Ok((open, move || {
                forwarding_service.close_remote_desktop_tunnel(lease_id)
            }))
        })
        .map(|pending| pending.with_readiness(listener))
    }

    fn report_remote_desktop_ssh_gateway_error(&mut self, detail: String, cx: &mut Context<Self>) {
        let title = self
            .i18n
            .t("modals.new_connection.remote_desktop_ssh_gateway_connect_failed");
        self.push_command_palette_toast(
            title,
            Some(detail.clone()),
            TerminalNoticeVariant::Error,
            cx,
        );
        self.connections
            .session_manager
            .update(cx, |session_manager, cx| {
                session_manager.set_status(Some(detail), cx);
            });
        cx.notify();
    }

    pub(in crate::workspace) fn open_remote_desktop_preview_tab(
        &mut self,
        protocol: RemoteDesktopProtocol,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let profile = preview_remote_desktop_profile(protocol);
        let provider = match builtin_preview_provider_registry()
            .ok()
            .and_then(|registry| registry.get_for_protocol(protocol).cloned())
        {
            Some(provider) => provider,
            None => {
                self.push_command_palette_toast(
                    self.i18n.t("remote_desktop.provider_missing"),
                    None,
                    TerminalNoticeVariant::Error,
                    cx,
                );
                return;
            }
        };
        let title = self.remote_desktop_preview_tab_title(protocol);

        self.open_remote_desktop_tab(profile, provider, title, None, window, cx);
    }

    pub(in crate::workspace) fn open_remote_desktop_connection_tab(
        &mut self,
        profile: RemoteDesktopConnectionProfile,
        password: Option<RemoteDesktopSecret>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_remote_desktop_connection_tab_with_tunnel(profile, password, None, window, cx);
    }

    pub(in crate::workspace) fn open_remote_desktop_connection_tab_with_tunnel(
        &mut self,
        profile: RemoteDesktopConnectionProfile,
        password: Option<RemoteDesktopSecret>,
        ssh_tunnel: Option<RemoteDesktopSshTunnelLease>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_remote_desktop_connection_tab_for_connection(
            profile, password, ssh_tunnel, None, None, window, cx,
        );
    }

    pub(in crate::workspace) fn open_remote_desktop_connection_tab_for_connection(
        &mut self,
        profile: RemoteDesktopConnectionProfile,
        password: Option<RemoteDesktopSecret>,
        ssh_tunnel: Option<RemoteDesktopSshTunnelLease>,
        ssh_gateway_connection_id: Option<String>,
        connection_attempt_id: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<TabId> {
        let provider = match self.remote_desktop_provider(profile.protocol, cx) {
            Some(provider) => provider,
            None => {
                self.show_missing_remote_desktop_plugin(profile.protocol, cx);
                if let Some(connection_attempt_id) = connection_attempt_id.as_deref() {
                    self.standalone_connections
                        .mark_attempt_error(connection_attempt_id);
                }
                return None;
            }
        };
        let title = profile.label.clone();

        Some(self.open_remote_desktop_tab_for_connection(
            profile,
            provider,
            title,
            password,
            ssh_tunnel,
            ssh_gateway_connection_id,
            connection_attempt_id,
            window,
            cx,
        ))
    }

    pub(in crate::workspace) fn open_remote_desktop_tab(
        &mut self,
        profile: RemoteDesktopConnectionProfile,
        provider: RemoteDesktopProviderManifest,
        title: String,
        password: Option<RemoteDesktopSecret>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> TabId {
        self.open_remote_desktop_tab_with_tunnel(
            profile, provider, title, password, None, window, cx,
        )
    }

    pub(in crate::workspace) fn open_remote_desktop_tab_with_tunnel(
        &mut self,
        profile: RemoteDesktopConnectionProfile,
        provider: RemoteDesktopProviderManifest,
        title: String,
        password: Option<RemoteDesktopSecret>,
        ssh_tunnel: Option<RemoteDesktopSshTunnelLease>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> TabId {
        self.open_remote_desktop_tab_for_connection(
            profile, provider, title, password, ssh_tunnel, None, None, window, cx,
        )
    }

    pub(in crate::workspace) fn open_remote_desktop_tab_for_connection(
        &mut self,
        profile: RemoteDesktopConnectionProfile,
        provider: RemoteDesktopProviderManifest,
        title: String,
        password: Option<RemoteDesktopSecret>,
        ssh_tunnel: Option<RemoteDesktopSshTunnelLease>,
        ssh_gateway_connection_id: Option<String>,
        connection_attempt_id: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> TabId {
        let tab_id = self.alloc_tab_id(cx);
        let registration = connection_attempt_id.is_none().then(|| {
            (
                standalone_connections::StandaloneConnectionKind::remote_desktop(profile.protocol),
                standalone_connections::StandaloneConnectionLaunch::remote_desktop(
                    &self.connection_store,
                    &profile,
                    &provider,
                    password.as_ref(),
                    ssh_gateway_connection_id.as_deref(),
                ),
            )
        });
        let plugins = self.plugin_entity.downgrade();
        let mut usage = self
            .connection_store
            .get_remote_desktop_profile(&profile.id)
            .map(|p| p.id.clone());
        let session = RemoteDesktopSessionEntity::open(
            tab_id,
            profile,
            provider,
            password,
            ssh_tunnel,
            self.settings_store.path(),
            move |id, cx| {
                plugins.upgrade().and_then(|plugins| {
                    plugins
                        .read(cx)
                        .remote_desktop_providers()
                        .into_iter()
                        .find(|provider| provider.id == id)
                })
            },
            window.window_handle(),
            cx,
        );
        let network = self.workspace_runtime.read(cx).network_availability();
        session.update(cx, |s, _| s.set_network_availability(network));
        let session_subscription = cx.subscribe(
            &session,
            move |workspace, session, event: &RemoteDesktopSessionEvent, cx| {
                workspace.handle_remote_desktop_session_event(&session, event, cx);
            },
        );
        let keyboard_settings = self
            .settings_store
            .settings()
            .keybindings
            .remote_desktop
            .clone();
        session.update(cx, |session, cx| {
            session.set_keyboard_settings(keyboard_settings, cx);
        });
        Self::mount_remote_desktop_panel(tab_id, &session, &self.remote_desktop, cx);
        let mut previous_status = session.read(cx).active_session_status();
        if previous_status == oxideterm_remote_desktop::RemoteDesktopSessionStatus::Connected
            && let Some(id) = usage.take()
        {
            self.record_profile_usage(oxideterm_connections::UsageKind::Desktop, id, cx);
        }
        let sidebar_observation = cx.observe(&session, move |workspace, session, cx| {
            // Only liveness is shown outside the desktop tab.
            let status = session.read(cx).active_session_status();
            if status != previous_status {
                previous_status = status;
                if status == oxideterm_remote_desktop::RemoteDesktopSessionStatus::Connected
                    && let Some(id) = usage.take()
                {
                    workspace.record_profile_usage(
                        oxideterm_connections::UsageKind::Desktop,
                        id,
                        cx,
                    );
                }
                cx.notify();
            }
        });

        if let Some(previous_tab_id) = self.active_tab_id(cx) {
            self.release_remote_desktop_inputs_for_tab(previous_tab_id, cx);
        }
        self.remote_desktop.update(cx, |remote_desktop, _cx| {
            remote_desktop.insert(
                tab_id,
                session,
                vec![session_subscription, sidebar_observation],
            );
        });
        self.insert_tab(
            Tab {
                id: tab_id,
                kind: TabKind::RemoteDesktop,
                title: title.clone(),
                title_source: TabTitleSource::Static,
                root_pane: None,
                active_pane_id: None,
            },
            cx,
        );
        let surface = standalone_connections::StandaloneConnectionSurface::RemoteDesktop(tab_id);
        if let Some(connection_attempt_id) = connection_attempt_id {
            self.standalone_connections
                .bind_surface_for_attempt(&connection_attempt_id, surface);
        } else if let Some((kind, launch)) = registration {
            self.standalone_connections
                .insert(kind, title, launch, surface);
        }
        self.set_main_window_active_tab(Some(tab_id), cx);
        self.active_surface = ActiveSurface::Terminal;
        self.needs_active_pane_focus = false;
        self.focus_remote_desktop_keyboard(tab_id, window, cx);
        self.reveal_active_tab(window, cx);
        if let Some(session) = self.remote_desktop_session_entity(tab_id, cx) {
            let initial_scale_factor = remote_desktop_scale_factor_percent(window.scale_factor());
            session.update(cx, |session, cx| {
                session.schedule_initial_layout_probe(initial_scale_factor, cx);
            });
        }
        cx.notify();
        tab_id
    }

    pub(in crate::workspace) fn render_remote_desktop_surface(
        &mut self,
        tab_id: TabId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.bind_remote_desktop_window(tab_id, window.window_handle(), cx);
        self.sync_remote_desktop_frame_visibility(tab_id, cx);
        let Some(panel) = self
            .remote_desktop_session_entity(tab_id, cx)
            .and_then(|session| session.read(cx).panel())
        else {
            return div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .text_color(rgb(self.tokens.ui.text_muted))
                .child(self.i18n.t("remote_desktop.session_missing"))
                .into_any_element();
        };
        panel.into_any_element()
    }

    fn mount_remote_desktop_panel(
        tab_id: TabId,
        session: &Entity<RemoteDesktopSessionEntity>,
        desktops: &Entity<RemoteDesktopWorkspaceEntity>,
        cx: &mut Context<Self>,
    ) {
        let owner = cx.entity().downgrade();
        let appearance_owner = owner.clone();
        let certificate_owner = owner.clone();
        RemoteDesktopPanelView::mount(
            session,
            desktops,
            move |cx| {
                let owner = appearance_owner.upgrade()?;
                let app = owner.read(cx);
                let edges = app.modern_sheet_edges_for_main_tab(tab_id, cx);
                let corner_insets =
                    if edges.clearance > 0.0 && edges.top && (edges.left || edges.right) {
                        // Frame the remote desktop symmetrically when its top
                        // touches a bare Modern rounded sheet corner so guest OS
                        // corner controls remain unclipped and centered.
                        RemoteDesktopCornerInsets {
                            top: edges.clearance,
                            left: edges.clearance,
                            right: edges.clearance,
                        }
                    } else {
                        RemoteDesktopCornerInsets::default()
                    };
                Some(RemoteDesktopPanelAppearance {
                    tokens: app.tokens,
                    i18n: app.i18n.clone(),
                    has_background: app.background_surface_active("remote_desktop"),
                    corner_insets,
                })
            },
            move |cx| {
                certificate_owner
                    .upgrade()
                    .map(|owner| {
                        settings_mono_font_family(owner.read(cx).settings_store.settings())
                    })
                    .unwrap_or_default()
            },
            move |action, window, cx| {
                let _ = owner.update(cx, |app, cx| match action {
                    DesktopWindowAction::CertificateSaveFailed => app.push_command_palette_toast(
                        app.i18n.t("remote_desktop.certificate_save_failed"),
                        None,
                        TerminalNoticeVariant::Error,
                        cx,
                    ),
                    DesktopWindowAction::FocusKeyboard(tab_id) => {
                        app.focus_remote_desktop_keyboard(tab_id, window, cx)
                    }
                    DesktopWindowAction::OpenKeyMappingSettings => {
                        app.settings_workspace.update(cx, |settings, cx| {
                            settings.set_active_tab(SettingsTab::Keybindings, cx);
                            settings.set_keybinding_scope_filter(
                                oxideterm_gpui_settings_view::SettingsKeybindingScopeFilter::RemoteDesktop,
                                cx,
                            );
                        });
                        app.open_settings(window, cx);
                    }
                    DesktopWindowAction::Reconnect(tab_id) => {
                        app.reconnect_remote_desktop(tab_id, window, cx);
                        cx.notify();
                    }
                    DesktopWindowAction::Disconnect(tab_id) => {
                        app.release_remote_desktop_inputs_for_tab(tab_id, cx);
                        app.disconnect_remote_desktop(tab_id, window, cx);
                        cx.notify();
                    }
                    DesktopWindowAction::DismissOverlays => {
                        app.dismiss_transient_workspace_overlays_from_outside_pointer(window, cx);
                        cx.stop_propagation();
                    }
                    DesktopWindowAction::ShowCapabilityTooltip { text, position } => {
                        app.queue_workspace_tooltip(
                            "remote-desktop-vnc-capabilities",
                            text,
                            f32::from(position.x) + 12.0,
                            f32::from(position.y) + 16.0,
                            cx,
                        );
                    }
                    DesktopWindowAction::ClearCapabilityTooltip => {
                        app.clear_workspace_tooltip("remote-desktop-vnc-capabilities", cx);
                    }
                });
            },
            cx,
        )
    }
}
