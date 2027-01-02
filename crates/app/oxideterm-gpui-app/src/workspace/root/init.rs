use super::super::*;
use oxideterm_terminal::TerminalSessionKind;

// Keep lookup and style reuse local to a single synchronous refresh. Mixed
// splits use the pane's actual protocol; a detached tree still owns its IDs.
#[derive(Default)]
pub(super) struct TerminalPreferenceBatch {
    locations: HashMap<PaneId, (TabKind, Option<TerminalSessionId>)>,
    bases: HashMap<&'static str, TerminalUiPreferences>,
}
impl TerminalPreferenceBatch {
    pub(super) fn for_pane(
        &mut self,
        app: &WorkspaceApp,
        pane_id: PaneId,
        cx: &App,
    ) -> (TerminalUiPreferences, Option<TerminalSessionId>) {
        let (kind, session_id) = self.locations.remove(&pane_id).unwrap_or_else(|| {
            (
                app.terminal_tab_kind_for_pane(pane_id, cx)
                    .unwrap_or(TabKind::LocalTerminal),
                app.tab_host.read(cx).terminal_session_id_for_pane(pane_id),
            )
        });
        let key = tab_background_key(&kind);
        let base = self
            .bases
            .entry(key)
            .or_insert_with(|| app.terminal_preferences_for_background_key(key, cx));
        (
            app.with_pane_history(base.clone(), pane_id, session_id, kind, cx),
            session_id,
        )
    }
}

pub(crate) struct WorkspaceStartup {
    settings_store: SettingsStore,
    connection_store: ConnectionStore,
    plugin_registry: plugin_host::NativePluginRegistry,
    local_shells: Vec<ShellInfo>,
    cloud_sync_store: oxideterm_cloud_sync::state::CloudSyncStateStore,
    standalone_connections: standalone_connections::StandaloneConnectionRegistry,
    session_tree: Option<oxideterm_ssh::NodeTreeSnapshot>,
    layout: Option<oxideterm_workspace::layout_persistence::WorkspaceLayoutSnapshot>,
    forwards: Option<SavedForwardStore>,
    trigger_snapshot: Option<oxideterm_terminal_triggers::TerminalTriggersSnapshot>,
}

impl WorkspaceApp {
    pub(crate) fn prepare_startup(store: Option<SettingsStore>) -> Result<WorkspaceStartup> {
        let mut settings_store = match store {
            Some(s) => s,
            None => SettingsStore::load_default()?,
        };
        let settings_path = settings_store.path().to_path_buf();
        std::thread::scope(|scope| -> Result<_> {
            // Manifest discovery is independent of the connection recovery journal.
            let discovery = std::thread::Builder::new()
                .name("workspace-catalog".into())
                .spawn_scoped(scope, move || {
                    let registry = plugin_host::NativePluginRegistry::discover(&settings_path);
                    (registry, scan_shells_fast())
                })?;
            let mut connection_store = ConnectionStore::load(default_connections_path())?;
            oxideterm_cloud_sync::sync_v3::RecoveryJournal::recover_pending(
                &mut connection_store,
                &mut settings_store,
                &default_saved_forwards_path(),
                &mut oxideterm_cloud_sync::secrets::CloudSyncKeychainSecretProvider::new(
                    Default::default(),
                ),
            )?;

            let cloud_sync_store = oxideterm_cloud_sync::state::CloudSyncStateStore::load(
                oxideterm_cloud_sync::state::default_cloud_sync_state_path(settings_store.path()),
            )?;

            let forwards = match SavedForwardStore::load(default_saved_forwards_path()) {
                Ok(store) => Some(store),
                Err(error) => {
                    tracing::warn!(error=%format!("{error:#}"),"failed to load saved forwards store");
                    None
                }
            };
            let session_tree =
                Self::load_session_tree_snapshot(&connection_store, settings_store.settings());
            let layout = workspace_layout::load(&settings_store);
            let standalone_connections =
                standalone_connections::StandaloneConnectionRegistry::restore(
                    default_session_tree_path().with_file_name("standalone_sessions.json"),
                    &connection_store,
                );
            let trigger_snapshot =
                oxideterm_terminal_triggers::load_snapshot(settings_store.path()).ok();
            let (plugin_registry, local_shells) = discovery
                .join()
                .map_err(|_| anyhow::anyhow!("workspace discovery failed"))?;
            Ok(WorkspaceStartup {
                settings_store,
                connection_store,
                plugin_registry,
                local_shells,
                cloud_sync_store,
                standalone_connections,
                session_tree,
                layout,
                forwards,
                trigger_snapshot,
            })
        })
    }

    pub(super) fn terminal_layout(
        &self,
        cx: &App,
    ) -> HashMap<PaneId, (TabKind, Option<TerminalSessionId>)> {
        let mut locations = HashMap::with_capacity(self.tab_host.read(cx).panes().len());
        for tab in self.tabs(cx) {
            if let Some(root) = &tab.root_pane {
                root.visit_leaves(&mut |id, session| {
                    locations.entry(id).or_insert_with(|| {
                        let kind = self
                            .terminal_tab_kind_for_pane(id, cx)
                            .unwrap_or_else(|| tab.kind.clone());
                        (kind, session)
                    });
                });
            }
        }
        locations
    }
    pub(super) fn terminal_preference_batch(&self, cx: &App) -> TerminalPreferenceBatch {
        TerminalPreferenceBatch {
            locations: self.terminal_layout(cx),
            bases: HashMap::new(),
        }
    }
    pub(super) fn pane_background(
        &self,
        background_key: &str,
        cx: &App,
    ) -> Option<TerminalBackgroundPreferences> {
        self.terminal_background_preferences(background_key)
            .map(|mut background| {
                background.on_failure = Some(self.background_failure_handler(cx));
                background
            })
    }
    const WORKSPACE_ASYNC_RUNTIME_WORKER_THREADS: usize = 2;

    #[cfg(test)]
    pub(crate) fn new(
        window: &mut Window,
        cx: &mut Context<Self>,
        desktop_presence_rx: Option<oxideterm_desktop_presence::DesktopPresenceReceiver>,
        single_instance_rx: Option<crate::single_instance::SingleInstanceReceiver>,
    ) -> Result<Self> {
        Self::with_startup(
            window,
            cx,
            desktop_presence_rx,
            single_instance_rx,
            Self::prepare_startup(None)?,
        )
    }

    pub(crate) fn with_startup(
        window: &mut Window,
        cx: &mut Context<Self>,
        desktop_presence_rx: Option<oxideterm_desktop_presence::DesktopPresenceReceiver>,
        single_instance_rx: Option<crate::single_instance::SingleInstanceReceiver>,
        startup: WorkspaceStartup,
    ) -> Result<Self> {
        let WorkspaceStartup {
            settings_store,
            connection_store,
            plugin_registry,
            local_shells,
            cloud_sync_store,
            mut standalone_connections,
            session_tree,
            layout,
            forwards,
            trigger_snapshot,
        } = startup;
        let focus_handle = cx.focus_handle();
        window.focus(&focus_handle, cx);
        let window_registry = window_registry::WorkspaceWindowRegistry::default();
        let window_intents = cx.new(|cx| {
            WorkspaceWindowIntentEntity::new(desktop_presence_rx, single_instance_rx, cx)
        });
        let window_intent_subscription = cx.subscribe(
            &window_intents,
            |workspace, _window_intents, intent: &window_intent::WindowIntent, cx| {
                workspace.enqueue_window_intent(intent, cx);
            },
        );
        let window_button_layout_subscription =
            cx.observe_button_layout_changed(window, |_workspace, _window, cx| cx.notify());
        let audit_state =
            oxideterm_gpui_audit::AuditState::new(oxideterm_audit::AuditService::start(
                settings_store.path().with_file_name("audit.sqlite3"),
            ));
        let settings = settings_store.settings();
        let i18n = I18n::new(locale_from_settings(settings.general.language));
        let (terminal_history_store, history_updates) = TerminalHistoryStore::new(
            settings_store
                .path()
                .with_file_name("command-history.sqlite"),
        )?;
        terminal_history_store.configure(
            settings.terminal.autosuggest.save_history,
            settings.terminal.autosuggest.history_retention_days,
        );
        let terminal_history_updates = cx.spawn(async move |workspace, cx| {
            while history_updates.recv().await.is_ok() {
                if workspace.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        });
        let session_log_directory = settings::terminal_session_log_root_directory(
            settings_store.path(),
            settings.terminal.session_log.directory.as_deref(),
        );
        let session_log_retention_days = settings.terminal.session_log.retention_days.max(0) as u64;
        if settings.terminal.session_log.directory_cleanup_safe {
            cx.background_executor()
                .spawn(async move {
                    let _ = prune_terminal_session_logs(
                        &session_log_directory,
                        session_log_retention_days,
                    );
                })
                .detach();
        }
        oxideterm_network_proxy::install_application_proxy_policy_from_settings(
            settings,
            &connection_store,
        );
        oxideterm_ai::provider_proxy::configure(settings, &connection_store);
        // Capture one stable root for this window. Shell `cd` must not silently
        // replace the available workflow catalog.
        let skill_workspace_root = std::env::current_dir().ok();
        let plugin_roots = plugin_registry
            .plugins()
            .iter()
            .filter(|plugin| {
                matches!(
                    plugin.state,
                    plugin_host::NativePluginState::ReadyManifestOnly
                        | plugin_host::NativePluginState::ReadyWasm
                        | plugin_host::NativePluginState::ReadyProcess
                        | plugin_host::NativePluginState::Active
                )
            })
            .map(|plugin| plugin.install_dir.clone())
            .collect();
        let disabled_paths = settings
            .ai
            .skills
            .disabled_paths
            .iter()
            .map(std::path::PathBuf::from)
            .collect();
        let skill_registry = oxideterm_gpui_ai::state::skills::AiSkillCatalog::discover(
            oxideterm_skills::SkillDiscoveryOptions {
                workspace_root: skill_workspace_root,
                settings_path: Some(settings_store.path().to_path_buf()),
                plugin_roots,
                disabled_paths,
            },
        );
        let system_dark = matches!(
            window.appearance(),
            gpui::WindowAppearance::Dark | gpui::WindowAppearance::VibrantDark
        );
        let tokens = tokens_from_settings(settings, system_dark);
        oxideterm_gpui_ui::app_prompt::install_app_prompt_builder(tokens, cx);
        let audit = Self::mount_audit(audit_state, tokens, &i18n, cx);
        let mut rails =
            WorkspaceRails::from_settings(&settings.sidebar_ui, settings.ai.enabled, true, &tokens);
        // Extension panel identities belong to the running plugin registry.
        if rails.section == SidebarSection::Extensions {
            rails.section = SidebarSection::Sessions;
        }
        rails.fit(current_window_size(window).0, &tokens);
        let overlay_exit_duration = oxideterm_gpui_ui::motion::duration(
            &tokens,
            oxideterm_gpui_ui::motion::MotionDuration::Control,
        );
        let overlay = cx.new(|cx| WorkspaceOverlayEntity::new(overlay_exit_duration, cx));
        let overlay_observation = cx.observe(&overlay, |_workspace, _overlay, cx| {
            // Entity-owned timers and delivery repaint the mounted window portal.
            cx.notify();
        });
        let input_caret = ime::WorkspaceCaretVisibility::default();
        let workspace_input = cx.new({
            let input_caret = input_caret.clone();
            move |_cx| ime::WorkspaceInputEntity::new(input_caret)
        });
        let workspace_input_observation = cx.observe(&workspace_input, |workspace, _, cx| {
            if let Some(target) = workspace.active_ime_target(cx) {
                workspace.notify_ime_target(target, cx);
            } else {
                cx.notify();
            }
        });
        let detected_graphics = detect_graphics(window);
        let render_profile_override = render_profile_from_env();
        let render_policy = compute_render_policy(
            render_profile_override.unwrap_or(settings.appearance.render_profile),
            &detected_graphics,
        );
        // Tauri drops backdrop-blur classes under safe render profiles; keep
        // the GPUI shared backdrop layer tied to the same render-policy switch.
        set_tauri_backdrop_blur_allowed(render_policy.allow_background_blur);
        set_in_app_frosted_glass_state(
            settings.appearance.in_app_frosted_glass,
            settings.appearance.in_app_frosted_glass_opacity as f32,
            settings.appearance.in_app_frosted_glass_blur_strength as f32,
        );
        let ssh_registry = SshConnectionRegistry::new(ConnectionPoolConfig {
            idle_timeout: settings.connection_pool.idle_timeout(),
            ..ConnectionPoolConfig::default()
        });
        let forwarding_runtime = Arc::new(
            tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .thread_name("oxideterm-forwarding")
                // Most workspace backend jobs are async IO; keep idle thread
                // stacks bounded. Features that need CPU-heavy parallelism
                // should use a dedicated pool instead of expanding this
                // shared runtime.
                .worker_threads(Self::WORKSPACE_ASYNC_RUNTIME_WORKER_THREADS)
                .build()?,
        );
        let discovery = oxideterm_discovery::DiscoveryService::shared(
            connection_store.path(),
            &forwarding_runtime,
        );
        let mut discovery_changes = discovery.subscribe();
        let discovery_updates = cx.spawn(async move |workspace, cx| {
            while discovery_changes.changed().await.is_ok() {
                if workspace
                    .update(cx, |workspace, cx| workspace.publish_discovery_catalog(cx))
                    .is_err()
                {
                    break;
                }
            }
        });
        cx.set_http_client(Arc::new(
            oxideterm_gpui_platform::http_client::AssetHttpClient::new(forwarding_runtime.clone())?,
        ));
        // The SSH pool idle timer is long-lived backend work, matching Tauri's
        // registry-owned timeout task rather than tying disconnects to a GPUI
        // render/update turn.
        ssh_registry.set_task_runtime(forwarding_runtime.handle().clone());
        let forwarding_delivery_wake = delivery::ActiveDeliveryWake::default();
        let (forwarding_event_tx, forwarding_event_rx) = std::sync::mpsc::channel();
        let event_wake = forwarding_delivery_wake.clone();
        let forwarding_event_tx = ForwardEventDeliverySender::with_wake(
            forwarding_event_tx,
            Arc::new(move || event_wake.mark()),
        );
        let forwarding_registry = match forwards {
            Some(store) => {
                ForwardingRegistry::new_with_event_delivery_and_store(forwarding_event_tx, store)
            }
            None => ForwardingRegistry::new_with_event_delivery(forwarding_event_tx),
        };
        // Mirror Tauri's split between SessionTree runtime state and NodeRouter:
        // the router resolves capabilities from this shared node runtime store
        // instead of owning the node lifecycle itself.
        let node_runtime_store = NodeRuntimeStore::default();
        let node_router = NodeRouter::with_runtime_store(ssh_registry.clone(), node_runtime_store);
        let forwarding_service = forwards::ForwardingRuntimeService::new(
            forwarding_registry,
            ssh_registry.clone(),
            node_router.clone(),
            forwarding_runtime.clone(),
            i18n.t("ssh.form.single_channel_forwarding_unavailable"),
        );
        let connections = oxideterm_gpui_connections::views::ConnectionsViews::new(
            Self::connections_view_bindings(cx.weak_entity()),
            oxideterm_gpui_connections::views::ConnectionsEnvironment {
                tokens,
                i18n: i18n.clone(),
            },
            &connection_store,
            forwarding_runtime.handle().clone(),
            cx,
        );
        let connection_flow = connections.flow.clone();
        let settings_path = settings_store.path().to_path_buf();
        let connections_path = connection_store.path().to_path_buf();
        let appearance_edit_dark = settings
            .appearance
            .active_scheme(system_dark)
            .map(oxideterm_settings::AppearanceScheme::is_dark);
        let settings_workspace = cx.new(move |cx| {
            let mut settings = settings::SettingsWorkspaceEntity::new(cx);
            settings.appearance_edit_dark = appearance_edit_dark;
            settings.terminal_triggers = settings::TerminalTriggersSettingsState::from_loaded(
                &settings_path,
                trigger_snapshot,
            );
            settings.start_external_store_watch(settings_path, connections_path, cx);
            settings
        });
        let (navigation_frame, finish_navigation) = Self::navigation_editor_bindings(cx);
        let (portable_frame, finish_portable) = Self::portable_password_bindings(cx);
        let (theme_picker_frame, apply_theme) = Self::theme_picker_bindings(cx);
        let settings_views = oxideterm_gpui_settings_view::views::SettingsViews::new(
            &settings_workspace,
            oxideterm_gpui_settings_view::views::SettingsViewBindings {
                ai_providers: Self::ai_provider_settings_bindings(cx),
                ai_mcp: Self::ai_mcp_settings_bindings(cx),
                acp_probe_status: Rc::new({
                    let owner = cx.weak_entity();
                    move |id, cx| {
                        owner.upgrade().is_some_and(|app| {
                            app.read(cx)
                                .ai
                                .state
                                .read(cx)
                                .acp_agent_probe_is_pending(id)
                        })
                    }
                }),
                surface: Self::settings_surface_bindings(cx),
                native_update_notice: Self::native_update_notice_bindings(cx),
                theme_editor: Self::theme_editor_bindings(cx),
                command_specs: Self::command_specs_bindings(cx),
                navigation_frame,
                finish_navigation,
                portable_frame,
                portable_controls: oxideterm_gpui_settings_view::surface::settings_controls_source(
                    cx.entity().downgrade(),
                ),
                finish_portable,
                vault_dispatch: Rc::new({
                    let owner = cx.weak_entity();
                    move |request, cx| {
                        let _ = owner
                            .update(cx, |app, cx| app.handle_vault_settings_request(request, cx));
                    }
                }),
                release_history_frame: Rc::new({
                    let owner = cx.weak_entity();
                    move |cx| {
                        let owner = owner.upgrade()?;
                        let app = owner.read(cx);
                        Some(
                            oxideterm_gpui_settings_view::help_page::ReleaseHistoryDialogFrame {
                                tokens: app.tokens,
                                i18n: app.i18n.clone(),
                                markdown_options: app.localized_markdown_options(),
                                markdown_actions: MarkdownCodeBlockActions {
                                    on_run: None,
                                    on_mermaid_zoom: Some(
                                        Self::mermaid_zoom_handler_for_workspace(owner),
                                    ),
                                    ..Default::default()
                                },
                                current_version: oxideterm_environment::app_version(),
                            },
                        )
                    }
                }),
                release_history_dispatch: Rc::new({
                    let owner = cx.weak_entity();
                    move |request, cx| {
                        let _ = owner.update(cx, |app, cx| {
                            app.handle_release_history_request(request, cx)
                        });
                    }
                }),
                theme_picker_frame,
                apply_theme,
            },
            cx,
        );
        let onboarding_view = onboarding::create_onboarding_view(
            &settings_workspace,
            &settings_views.theme_picker,
            cx,
        );
        cx.subscribe(&settings_views.ai_confirm, |workspace, _, intent, cx| {
            workspace.apply_ai_settings_confirmation(intent, cx);
        })
        .detach();
        let settings_workspace_subscription = cx.subscribe(
            &settings_workspace,
            |workspace, settings, event: &settings::SettingsWorkspaceEvent, cx| {
                workspace.handle_settings_workspace_event(settings, event, cx);
            },
        );
        let ssh_worker_tx = connection_flow.read(cx).ssh_worker_sender();
        let workspace_runtime = cx.new(|cx| {
            runtime_entity::WorkspaceRuntimeEntity::new_with_ssh_worker_sender(
                ssh_worker_tx,
                ssh_registry.clone(),
                node_router.clone(),
                forwarding_runtime.clone(),
                settings.reconnect.enabled,
                reconnect_timing_from_settings(settings),
                reconnect_max_attempts_from_settings(settings),
                cx,
            )
        });
        workspace_runtime.update(cx, |runtime, cx| {
            runtime.configure_ssh_latency(
                settings.terminal.command_bar.enabled && settings.terminal.command_bar.ssh_latency,
                settings.terminal.command_bar.ssh_latency_interval_secs,
                cx,
            );
            runtime.configure_remote_shell_integration(
                settings.terminal.remote_shell_integration_mode,
                settings.terminal.command_bar.current_directory_awareness,
                settings.terminal.remote_shell_integration_deferred.clone(),
            );
        });
        let ssh_consumer_prompt_handler = workspace_runtime.read(cx).native_ssh_prompt_handler();
        let ssh_consumer_managed_key_resolver = managed_key_resolver_from_store(&connection_store);
        let workspace_runtime_subscription = cx.subscribe(
            &workspace_runtime,
            |workspace, _runtime, event: &runtime_entity::WorkspaceRuntimeEvent, cx| {
                workspace.enqueue_runtime_window_effect(*event, cx);
            },
        );
        let (forwarding_worker_tx, forwarding_worker_rx) =
            delivery::ActiveDeliverySender::channel_with_wake(forwarding_delivery_wake);
        let forwarding = cx.new(|cx| {
            forwards::ForwardingWorkspaceEntity::new(
                forwarding_worker_tx,
                forwarding_worker_rx,
                forwarding_event_rx,
                forwarding_service.clone(),
                cx,
            )
        });
        let forwarding_subscription = cx.subscribe(
            &forwarding,
            |workspace, _forwarding, event: &forwards::ForwardingWorkspaceEvent, cx| {
                workspace.handle_forwarding_workspace_event(*event, cx);
                if matches!(event, forwards::ForwardingWorkspaceEvent::DeliveryReady) {
                    workspace.sync_session_retention(cx);
                }
            },
        );
        let sftp_view = cx.new(sftp::SftpWorkspaceEntity::new);
        let sftp_bookmarks = cx
            .new(|_| oxideterm_gpui_sftp::SftpBookmarks::new(settings_store.path().to_path_buf()));
        let sftp_subscription = cx.subscribe(
            &sftp_view,
            |workspace, _, event: &sftp::SftpWorkspaceEvent, cx| {
                workspace.handle_sftp_surface_event(sftp::SftpSurfaceId::Sidebar, event, cx);
            },
        );
        let terminal = cx.new(|_| WorkspaceTerminalEntity::new(settings_store.path()));
        let terminal_tools =
            cx.new(|cx| TerminalTools::new(forwarding_runtime.clone(), node_router.clone(), cx));
        let terminal_subscription = cx.subscribe(
            &terminal_tools,
            |workspace, _terminal, event: &WorkspaceTerminalEvent, cx| {
                workspace.handle_workspace_terminal_event(event, cx);
            },
        );
        let connection_flow_subscription = cx.subscribe(
            &connection_flow,
            move |workspace, _connection_flow, event: &ConnectionFlowEvent, cx| {
                match event {
                    ConnectionFlowEvent::ConnectionFormClosed => {
                        // Apply runtime cleanup after the Entity has already cleared ownership.
                        workspace.cleanup_cancelled_proxy_connect_runs(cx);
                        workspace.sync_session_retention(cx);
                        if workspace.active_pane(cx).is_some() {
                            workspace.needs_active_pane_focus = true;
                        }
                        cx.notify();
                    }
                    ConnectionFlowEvent::LoginInputFocusChanged => {
                        workspace.clear_ime_selection();
                        workspace.ime_marked_text = None;
                    }
                    ConnectionFlowEvent::WorkerResultsReady => {
                        workspace.enqueue_connection_flow_window_effect(cx);
                    }
                    ConnectionFlowEvent::ModalBoundaryChanged => {
                        // Window shortcuts and connection cards follow modal presence, not prompt edits.
                        cx.notify();
                    }
                }
            },
        );
        let (profiler_update_tx, profiler_update_rx) = tokio::sync::mpsc::channel(1);
        let host_tools_messages = HostToolsMessages::from_i18n(&i18n);
        node_router
            .runtime_store()
            .set_host_tool_defaults(&settings_store.settings().host_tools);
        let host_tools = cx.new(|cx| {
            let mut host_tools = HostToolsEntity::new(
                profiler_update_tx,
                profiler_update_rx,
                ssh_registry.clone(),
                cx,
            );
            host_tools
                .set_ssh_consumer_context(node_router.clone(), ssh_consumer_prompt_handler.clone());
            host_tools.set_sudo_credentials_bridge(std::sync::Arc::new(
                crate::workspace::connection_monitor::HostMuxSudoCredentialsBridge::new(
                    connection_store.clone(),
                    node_router.clone(),
                ),
            ));
            host_tools.set_messages(host_tools_messages);
            host_tools.select_tool(
                ContextSidebarTool::from_preference(&settings.sidebar_ui.host_tool),
                cx,
            );
            host_tools
        });
        let host_tools_panel = Self::mount_host_tools_panel(host_tools.clone(), cx);
        let host_tool_dialogs = Self::mount_host_tool_dialogs(
            host_tools.clone(),
            tokens,
            i18n.clone(),
            settings_mono_font_family(settings),
            cx,
        );
        let session_manager = connections.session_manager.clone();
        let session_manager_subscription = cx.subscribe(
            &session_manager,
            |workspace, _session_manager, event: &SessionManagerWorkspaceEvent, cx| {
                workspace.handle_session_manager_workspace_event(event, cx);
            },
        );
        let remote_desktop = cx.new(|_cx| remote_desktop::RemoteDesktopWorkspaceEntity::new());
        let graphics_backend = Arc::new(oxideterm_wsl_graphics::WslGraphicsState::new());
        let graphics = cx.new(|cx| {
            GraphicsWorkspaceEntity::new(graphics_backend, forwarding_runtime.clone(), cx)
        });
        let graphics_owner = cx.weak_entity();
        let graphics_surface = cx.new(|cx| {
            graphics::GraphicsSurfaceView::new(
                graphics.clone(),
                graphics::WorkspaceGraphicsHost(graphics_owner),
                cx,
            )
        });
        let graphics_subscription = cx.subscribe(
            &graphics,
            |workspace, _graphics, event: &graphics::GraphicsWorkspaceEvent, cx| match event {
                graphics::GraphicsWorkspaceEvent::WorkerResultsReady => {
                    workspace.enqueue_graphics_window_effect(cx);
                }
            },
        );
        let host_tools_subscription = cx.subscribe_in(
            &host_tools,
            window,
            |workspace, _host_tools, event: &HostToolsEvent, window, cx| match event {
                HostToolsEvent::ShowNotice(notice) => {
                    workspace.push_host_tools_notice(notice.clone(), cx);
                }
                HostToolsEvent::ToolSelected => {
                    workspace.persist_sidebar_settings(cx);
                    workspace.clear_ime_selection();
                    workspace.ime_marked_text = None;
                    cx.notify();
                }
                HostToolsEvent::FocusModalInput => {
                    // Background sudo prompts have no click handler to focus the
                    // window. Transfer focus to the workspace root and drop any
                    // pending platform text commit so the old editor's input
                    // handler cannot receive the first password character.
                    workspace.pending_platform_text_commit = None;
                    workspace.ime_marked_text = None;
                    workspace.clear_ime_selection();
                    window.focus(&workspace.focus_handle, cx);
                    workspace.workspace_input.update(cx, |_, cx| cx.notify());
                    workspace.host_tool_dialogs.update(cx, |_, cx| cx.notify());
                    cx.notify();
                }
            },
        );
        let sftp_transfer_manager = Arc::new(SftpTransferManager::new());
        let public_mcp = public_mcp::PublicMcpWorkspaceBridge::start(
            settings_store.path(),
            forwarding_runtime.handle(),
            node_router.clone(),
            sftp_transfer_manager.clone(),
            Arc::new(forwarding_service.clone()),
        );
        sftp_transfer_manager.apply_settings(sftp_runtime_settings_from_settings(settings));
        let background_transfer_observation =
            Self::observe_background_transfers(sftp_transfer_manager.clone(), cx);
        let sftp_progress_store: Arc<dyn ProgressStore> = {
            let path = default_settings_path()
                .parent()
                .map(|parent| parent.join("sftp_progress.redb"))
                .unwrap_or_else(|| std::path::PathBuf::from("sftp_progress.redb"));
            // Opening redb can allocate and rebuild indexes, so defer it until
            // a transfer actually needs persisted progress.
            Arc::new(LazyProgressStore::new(path))
        };
        let ai_agent_fs = NodeAgentIdeFileSystem::new(
            node_router.clone(),
            crate::workspace::ide::node_agent_mode_from_settings(settings),
        );
        let cloud_sync =
            cx.new(|cx| cloud_sync::CloudSyncWorkspaceEntity::new(cloud_sync_store, cx));
        let cloud_sync_panel = Self::mount_cloud_sync_panel(&cloud_sync, cx);
        let cloud_sync_confirm = Self::mount_cloud_sync_confirm(&cloud_sync, cx);
        let cloud_sync_subscription = cx.subscribe(
            &cloud_sync,
            |workspace, _cloud_sync, event: &cloud_sync::CloudSyncWorkspaceEvent, cx| {
                workspace.enqueue_cloud_sync_window_effect(event.clone(), cx);
            },
        );
        let gallery_path = settings_store.path().to_path_buf();
        let active_path = settings.terminal.background_image.clone();
        let initial = active_path.iter().cloned().collect::<Vec<_>>();
        let original =
            settings_workspace.update(cx, |settings, _| settings.begin_background_gallery(initial));
        let owner = settings_workspace.downgrade();
        let gallery = cx.background_executor().spawn(async move {
            if let Err(error) = ensure_bundled_workspace_backgrounds(&gallery_path) {
                // A background-gallery failure must not prevent the workspace from opening.
                tracing::warn!(
                    error = %format!("{error:#}"),
                    "failed to install built-in workspace backgrounds"
                );
            }

            let mut background_images = match list_background_images(&gallery_path) {
                Ok(paths) => paths
                    .into_iter()
                    .map(|path| path.to_string_lossy().to_string())
                    .collect::<Vec<_>>(),
                Err(error) => {
                    tracing::warn!(
                        error = %format!("{error:#}"),
                        "failed to load background image gallery"
                    );
                    Vec::new()
                }
            };
            if let Some(active_path) = active_path.as_ref()
                && !background_images.contains(active_path)
            {
                // A pre-gallery GPUI setting may still point directly at a user file.
                background_images.insert(0, active_path.clone());
            }

            background_images
        });
        cx.spawn(async move |_, cx| {
            let images = gallery.await;
            let _ = owner.update(cx, |settings, cx| {
                settings.finish_background_gallery(original, images, cx)
            });
        })
        .detach();
        let app_lock = app_lock::AppLockState::load(
            oxideterm_app_lock::AppLockStore::new(),
            settings_store.path(),
        );
        let ai_key_store = oxideterm_ai::AiProviderKeyStore::new();
        let ai_entity = cx.new(|cx| {
            let mut entity =
                ai_state::AiWorkspaceEntity::new(forwarding_runtime.clone(), ai_key_store, cx);
            entity.replace_overlay_window_size(current_window_size(window));
            entity
        });
        let knowledge_page = ai_entity.read(cx).knowledge_page().clone();
        settings_views.surface.update(cx, |surface, cx| {
            surface.follow_knowledge_progress(&knowledge_page, cx);
        });
        cx.subscribe(&knowledge_page, |app, _, event, cx| {
            use oxideterm_gpui_ai::knowledge::page::KnowledgePageEvent;
            match event {
                KnowledgePageEvent::ModalClosed => cx.notify(),
                KnowledgePageEvent::ReindexFailed => app.push_ai_settings_toast(
                    app.i18n.t("settings_view.knowledge.error_reindex"),
                    TerminalNoticeVariant::Error,
                    cx,
                ),
            }
        })
        .detach();
        let chat_header = Self::mount_ai_chat_header(&ai_entity, cx);
        let (composer_editor, message_editor) = Self::mount_ai_editors(&ai_entity, cx);
        let model_picker = Self::mount_ai_model_picker(&ai_entity, cx);
        let ai_entity_subscription = oxideterm_gpui_ai::conversation::runtime::follow_chat(
            &ai_entity,
            Self::enqueue_ai_window_effect,
            cx,
        );
        let acp_entity =
            cx.new(|cx| acp_workspace::new_acp_workspace(forwarding_runtime.clone(), cx));
        ai_entity.update(cx, |_, cx| {
            ai_state::AiWorkspaceEntity::follow_acp(&acp_entity, cx);
        });
        cx.subscribe(
            &ai_entity,
            |workspace, _, event: &oxideterm_gpui_ai::acp::AcpWindowRequest, cx| match event {
                oxideterm_gpui_ai::acp::AcpWindowRequest::NotifyControlFailure => {
                    workspace.push_ai_settings_toast(
                        workspace.i18n.t("settings_view.ai.acp_agent_error_unknown"),
                        TerminalNoticeVariant::Error,
                        cx,
                    );
                }
            },
        )
        .detach();
        let ai_background_tasks = cx.new(|cx| {
            ai_background_tasks::AiBackgroundTaskEntity::new(forwarding_runtime.clone(), cx)
        });
        let ai_background_tasks_subscription = cx.subscribe(
            &ai_background_tasks,
            |workspace, _tasks, event: &ai_background_tasks::AiBackgroundTaskEvent, cx| {
                workspace.handle_ai_background_task_event(*event, cx);
            },
        );
        let background_owner = cx.weak_entity();
        let background_view = cx.new(|cx| {
            use oxideterm_gpui_ai::background::{AiBackgroundTaskFrame, AiBackgroundTaskView};
            let initial = AiBackgroundTaskFrame {
                tokens,
                i18n: i18n.clone(),
                background: rgb(tokens.ui.shell_bg()),
            };
            AiBackgroundTaskView::new(
                ai_entity.clone(),
                ai_background_tasks.clone(),
                Rc::new(move |cx| {
                    let workspace = background_owner.upgrade()?;
                    let workspace = workspace.read(cx);
                    Some(AiBackgroundTaskFrame {
                        tokens: workspace.tokens,
                        i18n: workspace.i18n.clone(),
                        background: workspace.context_sidebar_content_background(
                            workspace.context_sidebar_base_color(),
                        ),
                    })
                }),
                initial,
                cx,
            )
        });
        let transcript = Self::mount_ai_transcript(
            &ai_entity,
            message_editor,
            oxideterm_gpui_ai::sidebar::transcript::AiSidebarChildren {
                header: chat_header,
                background: background_view,
                model_trigger: model_picker.sidebar.clone(),
                composer: composer_editor.into(),
            },
            tokens,
            i18n.clone(),
            forwarding_runtime.clone(),
            cx,
        );
        let inline_owner = cx.weak_entity();
        let floating_approval_owner = inline_owner.clone();
        let floating_mcp_resolve_owner = inline_owner.clone();
        let floating_approval = cx.new(|cx| {
            use oxideterm_gpui_ai::floating_approval::{
                FloatingApprovalFrame, FloatingApprovalOverlay,
            };
            FloatingApprovalOverlay::new(
                ai_entity.clone(),
                FloatingApprovalFrame {
                    ai_sidebar_visible: false,
                    remote_desktop_fullscreen: false,
                    right_offset: 0.0,
                    tokens,
                    i18n: i18n.clone(),
                    external_approvals: Vec::new(),
                },
                Rc::new(move |conversation_id, agent_run_id, cx| {
                    let _ = floating_approval_owner.update(cx, |workspace, cx| {
                        workspace.inspect_ai_floating_approval(conversation_id, agent_run_id, cx);
                    });
                }),
                Rc::new(move |id, approved, cx| {
                    let _ = floating_mcp_resolve_owner.update(cx, |workspace, cx| {
                        workspace.resolve_public_mcp_floating_approval(&id, approved, cx);
                    });
                }),
                cx,
            )
        });
        let inline_request_owner = inline_owner.clone();
        let inline_anchor_owner = inline_owner.clone();
        let inline_target = ime::WorkspaceImeTarget::AiInlinePrompt;
        let inline_panel = cx.new(|cx| {
            use oxideterm_gpui_ai::inline::{
                AiInlineCursorAnchor, AiInlinePanelFrame, AiInlinePanelView, AiInlineWindowRequest,
            };
            AiInlinePanelView::new(
                ai_entity.clone(),
                model_picker.inline.clone(),
                model_picker.menu.clone(),
                Rc::new(move |anchor, window, cx| {
                    let owner = inline_anchor_owner.clone();
                    window.defer(cx, move |_, cx| {
                        let _ =
                            owner.update(cx, |app, cx| app.update_text_input_anchor(anchor, cx));
                    });
                }),
                Rc::new(move |cx| {
                    let workspace = inline_owner.upgrade()?;
                    let workspace = workspace.read(cx);
                    Some(AiInlinePanelFrame {
                        tokens: workspace.tokens,
                        i18n: workspace.i18n.clone(),
                        mono_font: settings_mono_font_family(workspace.settings_store.settings()),
                        cursor: workspace
                            .terminal_ai_inline_target_pane(cx)
                            .and_then(|pane| pane.read(cx).cursor_anchor())
                            .map(|anchor| AiInlineCursorAnchor {
                                y: anchor.y,
                                line_height: anchor.line_height,
                                container_width: anchor.container_width,
                                container_height: anchor.container_height,
                            }),
                        submit_label: workspace.terminal_ai_keybinding_label("terminal.aiSubmit"),
                        insert_label: workspace.terminal_ai_keybinding_label("terminal.aiInsert"),
                        input_anchor: inline_target.anchor_id(),
                        viewport: workspace
                            .text_input_anchors
                            .viewport(inline_target.anchor_id()),
                        active_offset: workspace.ime_active_offset_for_target(inline_target, cx),
                        selected_range: workspace.ime_selected_range_for_target(inline_target, cx),
                        marked_text: workspace
                            .marked_text_for_target(inline_target, cx)
                            .map(str::to_owned),
                        caret_visible: workspace.input_caret.visible(),
                    })
                }),
                Rc::new(move |request, window, cx| {
                    let _ = inline_request_owner.update(cx, |workspace, cx| match request {
                        AiInlineWindowRequest::Close => {
                            workspace.close_terminal_ai_inline_panel(window, cx)
                        }
                        AiInlineWindowRequest::PromptPointer(event) => {
                            workspace.ime_marked_text = None;
                            window.focus(&workspace.focus_handle, cx);
                            workspace.begin_ime_selection_from_mouse_down(
                                inline_target,
                                &event,
                                window,
                                cx,
                            );
                        }
                        AiInlineWindowRequest::PromptDrag(event) => {
                            workspace.update_ime_selection_drag_from_mouse_move(&event, window, cx);
                        }

                        AiInlineWindowRequest::Insert => {
                            workspace.insert_terminal_ai_inline_response(window, cx);
                        }
                        AiInlineWindowRequest::Execute => {
                            workspace.execute_terminal_ai_inline_response(window, cx);
                        }
                        AiInlineWindowRequest::Regenerate => {
                            workspace.regenerate_terminal_ai_inline_response(cx);
                        }
                    });
                }),
                tokens,
                i18n.clone(),
                cx,
            )
        });
        let ai_runtime_context = oxideterm_gpui_ai::conversation::runtime::new_authority(cx);
        standalone_connections.use_background_writer(forwarding_runtime.handle().clone());
        let plugin_task_runtime = forwarding_runtime.clone();
        oxideterm_gpui_editor::EditorLanguagePlugins::set_labels(
            i18n.t("plugin.language_missing"),
            i18n.t("plugin.load_failed_default"),
            i18n.t("plugin.language_manage"),
            i18n.t("plugin.language_dismiss"),
            cx,
        );
        let (ble_notification_router, ble_notification_registrations) =
            plugin_lifecycle::BleNotificationRouter::new();
        let (plugin_deactivation_tx, plugin_deactivation_rx) =
            tokio::sync::mpsc::unbounded_channel();
        let plugin_entity = cx.new(move |cx| {
            plugin_entity::PluginWorkspaceEntity::new(plugin_task_runtime, plugin_registry, cx)
        });
        plugin_entity.update(cx, |plugins, _cx| {
            #[cfg(windows)]
            plugins.bind_x11_runtime(ssh_registry.x11_runtime().clone());
            plugins.set_plugin_deactivation_sink(plugin_deactivation_tx);
            // Toolbar plugins are mode-gated: the generic toolbar surface
            // starts their runtimes from pane states on demand, so they must
            // not start with the supervisor bootstrap.
            let toolbar_plugin_ids = plugins
                .registry()
                .contributions()
                .terminal_toolbar_actions
                .iter()
                .map(|entry| entry.plugin_id.clone())
                .collect::<std::collections::HashSet<_>>();
            for plugin_id in toolbar_plugin_ids {
                plugins.defer_bootstrap_activation(plugin_id);
            }
        });
        plugin_lifecycle::spawn_ble_notification_dispatcher(
            ble_notification_router.clone(),
            ble_notification_registrations,
            plugin_deactivation_rx,
            cx,
        )
        .detach();
        let toolbar_subscription = cx.subscribe(
            &plugin_entity,
            |workspace, _, _: &plugin_entity::toolbar::ToolbarChanged, cx| {
                workspace.sync_plugin_toolbar_state(cx);
            },
        );
        let plugin_entity_subscription = cx.subscribe(
            &plugin_entity,
            |workspace, _plugin_entity, event: &plugin_entity::PluginWorkspaceEvent, cx| {
                workspace.enqueue_plugin_window_effect(event, cx);
            },
        );
        let offline_mode = settings_store.settings().general.effective_offline_mode();
        oxideterm_ai::set_models_dev_catalog_sync_policy(
            settings_store.settings().ai.model_catalog_sync_enabled,
            offline_mode,
        );
        if !offline_mode {
            plugin_entity.update(cx, |plugins, _cx| plugins.start_compatibility_refresh());
        }
        let text_input_anchors = TextInputAnchorStore::default();
        quick_commands::mount(
            &terminal,
            tokens,
            &i18n,
            settings_store.settings(),
            &focus_handle,
            &text_input_anchors,
            cx,
        );
        let file_manager = file_manager::mount(
            &settings_store,
            tokens,
            &i18n,
            &text_input_anchors,
            &plugin_entity,
            &forwarding_runtime,
            cx,
        );
        let tab_host = cx.new(|_| tabs::WorkspaceTabHostEntity::new());
        let tab_host_subscription = cx.subscribe(
            &tab_host,
            |workspace, _tab_host, event: &tabs::WorkspaceTabHostEvent, cx| {
                workspace.enqueue_tab_host_window_effect(event.clone(), cx);
            },
        );
        let command_palette =
            cx.new(|_| command_palette::CommandPaletteEntity::new(forwarding_runtime.clone()));
        let palette_surface = Self::palette_surface(&command_palette, cx);
        let command_palette_observation = cx.subscribe_in(
            &command_palette,
            window,
            |app, palette, _: &oxideterm_gpui_shell::palette::PaletteClosed, window, cx| {
                if !palette.read(cx).is_open() {
                    let restore = app.active_window_modal_owner(cx).is_none();
                    palette.update(cx, |p, cx| {
                        if restore {
                            p.focus.restore(&app.focus_handle, window, cx)
                        } else {
                            p.focus.forget()
                        }
                    });
                }
                cx.notify();
            },
        );
        let sender_context_menu_labels = oxideterm_gpui_editor::EditorContextMenuLabels {
            copy: i18n.t("menu.copy"),
            cut: i18n.t("fileManager.cut"),
            paste: i18n.t("menu.paste"),
            select_all: i18n.t("fileManager.selectAll"),
        };
        let compact_sender_placeholder = i18n.t("terminal.command_bar.command_placeholder");
        let expanded_sender_placeholder = i18n.t("terminal.sender.placeholder");
        let show_command_sender = settings_store
            .settings()
            .terminal
            .command_bar
            .show_command_sender;
        let terminal_command_sender = cx.new(|cx| {
            let mut sender = terminal_command_sender::TerminalCommandSenderEntity::new(
                tokens,
                compact_sender_placeholder,
                expanded_sender_placeholder,
                sender_context_menu_labels,
                cx,
            );
            sender.set_visible(show_command_sender, cx);
            sender
        });
        let sender_views =
            terminal_command_sender::compact::SenderViews::new(&terminal_command_sender, cx);
        let ide_preview_bridge = oxideterm_gpui_ide::IdePreviewBridge {
            plugin_mime_for_path: std::rc::Rc::new({
                let plugins = plugin_entity.clone();
                move |path, cx| {
                    let mime = oxideterm_preview::guess_mime_type(path);
                    plugins
                        .read(cx)
                        .registry()
                        .file_preview_provider(&mime)
                        .map(|_| mime)
                }
            }),
            has_plugin_provider: std::rc::Rc::new({
                let plugins = plugin_entity.clone();
                move |mime, cx| {
                    plugins
                        .read(cx)
                        .registry()
                        .file_preview_provider(mime)
                        .is_some()
                }
            }),
            create_plugin_preview: std::rc::Rc::new({
                let plugins = plugin_entity.clone();
                let runtime = forwarding_runtime.clone();
                move |owner, tokens, i18n, cx| {
                    let view = cx.new(|cx| {
                        plugin_preview::PluginFilePreview::new(
                            plugins.clone(),
                            runtime.clone(),
                            tokens,
                            i18n,
                            cx,
                        )
                    });
                    view.update(cx, |view, cx| view.set_source(owner, cx));
                    let weak = view.downgrade();
                    let update_appearance: std::rc::Rc<
                        dyn Fn(ThemeTokens, oxideterm_i18n::I18n, &mut App),
                    > = std::rc::Rc::new(move |tokens, i18n, cx| {
                        let _ = weak.update(cx, |view, cx| view.set_appearance(tokens, i18n, cx));
                    });
                    (view.into(), update_appearance)
                }
            }),
        };
        let ide_workspace = cx.new({
            let fs = ai_agent_fs;
            let backend_runtime = forwarding_runtime.clone();
            move |_| {
                ide::IdeWorkspaceEntity::new(fs, backend_runtime)
                    .with_preview_bridge(ide_preview_bridge)
            }
        });
        let ide_workspace_subscription = cx.subscribe(
            &ide_workspace,
            |workspace, _ide_workspace, event: &ide::IdeWorkspaceEvent, cx| {
                workspace.handle_ide_workspace_event(event, cx);
            },
        );
        // The Knowledge workspace is tab-owned so its navigator and editor survive activity-bar
        // navigation without occupying the global context sidebar.
        let knowledge_bindings = Self::knowledge_bindings(knowledge_page, cx);
        let knowledge_state = cx
            .new(|_| oxideterm_gpui_ai::knowledge::workspace::KnowledgeWorkspaceEntity::default());
        let knowledge_view = cx.new(|cx| {
            oxideterm_gpui_ai::knowledge::workspace::KnowledgeWorkspaceView::new(
                knowledge_state.clone(),
                knowledge_bindings,
                focus_handle.clone(),
                cx,
            )
        });
        let knowledge_workspace = oxideterm_gpui_ai::knowledge::workspace::KnowledgeViews {
            state: knowledge_state,
            view: knowledge_view,
        };
        let sqlite = sqlite::SqliteWorkbenchHandle::new(
            tokens,
            i18n.clone(),
            oxideterm_gpui_settings_view::components::settings_mono_font_family(
                settings_store.settings(),
            ),
            window.window_handle(),
            cx,
        );
        let mut make_strip = |right: bool| {
            let host = cx.weak_entity();
            let request_host = host.clone();
            let drop_host = host.clone();
            cx.new(|_| {
                MeasuredTabStrip::new(
                    move |state, window, cx| {
                        host.update(cx, |host, cx| {
                            host.tab_strip_frame(right, state, window, cx)
                        })
                        .ok()
                    },
                    move |request, window, cx| {
                        let _ = request_host
                            .update(cx, |host, cx| host.handle_tab_request(request, window, cx));
                    },
                )
                .with_content_drop(move |event, window, cx| {
                    use oxideterm_gpui_shell::tabs::strip::TabContentDrop;
                    drop_host
                        .update(cx, |host, cx| match event {
                            TabContentDrop::Probe(drag, event) => {
                                let previous = host.split_drop_target;
                                let over =
                                    host.update_tab_split_destination(drag, event, window, cx);
                                if host.split_drop_target != previous {
                                    cx.notify()
                                }
                                over
                            }
                            TabContentDrop::Commit(tab, point) => {
                                host.finish_tab_split_drop(tab, point, window, cx)
                            }
                        })
                        .unwrap_or(false)
                })
            })
        };
        let main_window_tabs = make_strip(false);
        let right_window_tabs = make_strip(true);
        let mut workspace = Self {
            chrome_menu: None,
            focus_handle,
            main_window_tabs,
            right_window_tabs,
            group_resize: None,
            tab_context_menu: None,
            tab_rename_dialog: None,
            detached_tab_return_drag: None,
            detached_tab_return_handoff: None,
            next_tab_window_handoff_generation: 0,
            tab_strip_window_origin: None,
            split_drop_regions: Rc::new(RefCell::new(Vec::new())),
            split_drop_target: None,
            pending_auto_close_terminal_sessions: HashSet::new(),
            auto_close_terminal_sessions_scheduled: false,
            tab_host,
            workspace_layout: Default::default(),
            _tab_host_subscription: tab_host_subscription,
            search: actions::TerminalSearchState::default(),
            terminal_recording_menu_open: false,
            privilege_credential_picker: None,
            pending_privilege_totp: None,
            privilege_prompt_sync_task: None,
            terminal_options: Default::default(),
            terminal_trigger_runtime:
                terminal_triggers_runtime::TerminalTriggerRuntimeState::default(),
            terminal_saved_connection_refs: HashMap::new(),
            terminal_command_sender,
            sender_views,
            local_terminal_histories: Default::default(),
            terminal_history_store,
            _terminal_history_updates: terminal_history_updates,
            terminal_history_all_connections: false,
            ssh_terminal_command_histories: HashMap::new(),
            detached_local_terminals: HashMap::new(),
            detached_local_terminal_order: Vec::new(),
            serial_terminal_configs: HashMap::new(),
            telnet_terminal_profile_ids: HashMap::new(),
            session_retention: Default::default(),
            standalone_connections,
            detached_local_terminals_popover_open: false,
            command_palette,
            palette_surface,
            _command_palette_observation: command_palette_observation,
            modern_ui_prompt_open: Self::should_open_modern_ui_prompt(settings),
            modern_ui_prompt_initial_style: settings.appearance.ui_style,
            onboarding: OnboardingState::from_settings(settings),
            onboarding_view,
            shortcuts_modal: ShortcutsModalState {
                open: false,
                presence: oxideterm_gpui_ui::motion::ExitPresence::visible(),
                motion_generation: 0,
                exit_task: None,
                query: String::new(),
                scroll_handle: UniformListScrollHandle::new(),
            },
            settings_workspace,
            settings_views,
            _settings_workspace_subscription: settings_workspace_subscription,
            segmented_control_user_motion:
                selection_motion::UserSegmentedControlMotionState::default(),
            // Detached local terminals are a bounded popover list, but the
            // number of retained background shells is user-driven, so keep it
            // on the same ListState path as other browser-style popovers.
            detached_local_terminal_list_state: ListState::new(
                DETACHED_LOCAL_TERMINAL_LIST_INITIAL_ITEM_COUNT,
                ListAlignment::Top,
                TauriVirtualListSpec::new(
                    px(DETACHED_LOCAL_TERMINAL_LIST_ESTIMATED_HEIGHT),
                    DETACHED_LOCAL_TERMINAL_LIST_OVERSCAN,
                )
                .overdraw(),
            )
            .measure_all(),
            detached_local_terminal_list_cache: RefCell::new(VirtualListSignatureCache::default()),
            plugin_entity,
            ble_gatt_handles: Arc::new(std::sync::Mutex::new(HashMap::new())),
            ble_notification_router,
            plugin_views: oxideterm_gpui_plugins::plugin_manager::view::PluginViews::new(
                plugin_entity_subscription,
                toolbar_subscription,
            ),
            split_drag: None,
            disclosure_motions: disclosure_motion::DisclosureMotions::default(),
            rails,
            embedded_sftp_sidebar_resizing: false,
            zen_exit: zen_exit::ZenExitAffordance::default(),
            ai: AiWorkspaceViews {
                conversations: oxideterm_gpui_ai::conversation::AiConversationController::new(
                    ai_entity.clone(),
                    ai_runtime_context.clone(),
                    acp_entity.clone(),
                    ai_background_tasks.clone(),
                ),
                state: ai_entity,
                acp: acp_entity,
                background: ai_background_tasks,
                inline_panel,
                floating_approval,
                transcript,
                model_picker,
                authority: ai_runtime_context,
                skills: skill_registry,
                _state_subscription: ai_entity_subscription,
                _background_subscription: ai_background_tasks_subscription,
            },
            mosh_plugin_sessions: Arc::new(oxideterm_mosh::MoshPluginSessions::default()),
            et_plugin_sessions: Arc::new(oxideterm_et::EtPluginSessions::default()),
            needs_active_pane_focus: false,
            active_surface: ActiveSurface::Terminal,
            active_sessions: oxideterm_gpui_connections::active_sessions::ActiveSessions::new(
                cx.weak_entity(),
                cx,
            ),
            session_sort_menu_open: false,
            context_tools_menu: None,
            context_tools_menu_scroll: ScrollHandle::new(),
            session_search_open: false,
            session_search_query: String::new(),
            privacy_mode: false,
            privacy_curtain: false,
            session_manager_handoff_to_sidebar: false,
            open_settings_select: None,
            open_settings_select_owner_window_id: None,
            settings_select_focus_origin: None,
            standard_confirm_focused_action: None,
            pending_program_resume: None,
            skip_future_ssh_close_confirmations: false,
            select_anchors: HashMap::new(),
            settings_select_anchors: HashMap::new(),
            text_input_anchors,
            selectable_text_values: HashMap::new(),
            selectable_text_layouts: HashMap::new(),
            selectable_text_fragments: Default::default(),
            selectable_text_pending_updates: Rc::new(RefCell::new(
                selectable_text::SelectableTextFrameUpdates::default(),
            )),
            selectable_text_flush_scheduled: Rc::new(Cell::new(false)),
            selectable_text_scroll: Default::default(),
            mermaid_zoom: None,
            ime_marked_text: None,
            pending_platform_text_commit: None,
            next_platform_text_commit_generation: 0,
            selected_ime_target: None,
            selected_ime_range: None,
            ime_drag_selection: None,
            focused_settings_input: None,
            settings_input_draft: String::new(),
            workspace_input,
            _workspace_input_observation: workspace_input_observation,
            input_caret,
            _window_intents: window_intents,
            _window_intent_subscription: window_intent_subscription,
            _window_button_layout_subscription: window_button_layout_subscription,
            window_registry,
            window_effect_delivery_scheduled: false,
            connections,
            _connection_flow_subscription: connection_flow_subscription,
            workspace_runtime,
            _workspace_runtime_subscription: workspace_runtime_subscription,
            public_mcp,
            ssh_registry,
            forwarding_service,
            forwarding_runtime,
            sftp_transfer_manager,
            sftp_external_edits: oxideterm_gpui_sftp::native::SftpExternalEditManager::default(),
            background_transfers: Vec::new(),
            _background_transfer_observation: background_transfer_observation,
            sftp_progress_store,
            node_router,
            notification_center: NotificationCenterState::default(),
            audit,
            notification_surface: RefCell::default(),
            ssh_nodes: HashMap::new(),
            saved_ssh_nodes: HashMap::new(),
            expanded_ssh_nodes: HashSet::new(),
            expanded_standalone_connections: HashSet::new(),
            active_ssh_node_id: None,
            next_ssh_node_id: 1,
            forwarding,
            _forwarding_subscription: forwarding_subscription,
            file_manager,
            sftp_tab_nodes: HashMap::new(),
            sftp_surface_leases: HashMap::new(),
            standalone_sftp_tabs: HashMap::new(),
            standalone_sftp_sessions: HashMap::new(),
            sftp_consoles: HashMap::new(),
            ftp_sessions: HashMap::new(),
            container_file_sessions: HashMap::new(),
            dedicated_sftp_connections: Arc::new(parking_lot::Mutex::new(HashMap::new())),
            ssh_consumer_prompt_handler,
            ssh_consumer_managed_key_resolver,
            embedded_sftp: Default::default(),
            sftp_presentation_request: None,
            ide_workspace,
            _ide_workspace_subscription: ide_workspace_subscription,
            knowledge_workspace,
            sqlite,
            sftp_view,
            sftp_pages: HashMap::new(),
            sftp_dispatch_surface: Rc::new(Cell::new(None)),
            sftp_focused_surface: sftp::SftpSurfaceId::Sidebar,
            sftp_bookmarks,
            _sftp_subscription: sftp_subscription,
            graphics,
            graphics_surface,
            _graphics_subscription: graphics_subscription,
            host_tools,
            host_tools_panel,
            host_tool_dialogs,
            _host_tools_subscription: host_tools_subscription,
            cloud_sync,
            cloud_sync_panel,
            cloud_sync_confirm,
            _cloud_sync_subscription: cloud_sync_subscription,
            i18n,
            tokens,
            theme_transition: None,
            system_dark,
            active_background: settings.resolved_background(system_dark),
            detected_graphics,
            render_profile_override,
            render_policy,
            // The native window shell applies the selected mode before the
            // first workspace render and replaces this neutral diagnostic.
            vibrancy_support: VibrancySupport::Supported,
            app_lock,
            settings_store,
            pending_window_ui_state: None,
            window_state_save_task: None,
            connection_store,
            ssh_config_sync_service: None,
            discovery,
            pending_discovery_opens: HashMap::new(),
            _discovery_updates: discovery_updates,
            _session_manager_subscription: session_manager_subscription,
            remote_desktop,
            local_shells,
            #[cfg(target_os = "windows")]
            local_shells_scan: None,
            local_shell_launcher_open: false,
            local_shell_launcher_selected_id: None,
            archive_command: None,
            ssh_tunnels: ssh_tunnels::SshTunnels::default(),
            terminal,
            terminal_tools,
            _terminal_subscription: terminal_subscription,
            overlay,
            _overlay_observation: overlay_observation,
        };
        let workspace_window_bounds = cx.observe_window_bounds(window, |this, window, cx| {
            this.rails.fit(current_window_size(window).0, &this.tokens);
            this.update_ai_sidebar_overlay_for_window_bounds(window, cx);
            this.capture_main_window_state(window, cx);
        });
        let workspace_window_activation =
            cx.observe_window_activation(window, |this, window, cx| {
                this.handle_window_activation_change(
                    window.is_window_active(),
                    window.is_visible(),
                    cx,
                );
                if window.is_window_active() {
                    this.knowledge_sync_external_edit(false, cx);
                } else {
                    // A release in another window need not reach this workspace.
                    this.finish_rail_resize(cx);
                }
            });
        cx.observe_window_visibility(window, |this, visibility, window, cx| {
            let window_id = window.window_handle().window_id();
            let visible = visibility.is_visible();
            this.handle_window_visibility_change(window_id, visible, cx);
            this.handle_window_activation_change(window.is_window_active(), visible, cx);
        })
        .detach();
        // Only the workspace itself can combine arbitrary changes in one notification.
        use plugin_entity::PluginSubscriptionSample as Sample;
        cx.observe(&cx.entity(), |this, _, cx| {
            this.plugin_entity.read(cx).request_subscription_sample();
        })
        .detach();
        cx.observe(&workspace.tab_host, |this, _, cx| {
            this.schedule_workspace_layout_save(cx);
            this.plugin_entity.read(cx).request_subscription_samples(&[
                Sample::Layout,
                Sample::Sessions,
                Sample::Ide,
            ]);
        })
        .detach();
        cx.observe(&workspace.workspace_runtime, |this, _, cx| {
            this.plugin_entity.read(cx).request_subscription_samples(&[
                Sample::Sessions,
                Sample::SavedForwards,
                Sample::Profiler,
            ]);
        })
        .detach();
        cx.observe(&workspace.host_tools, |this, _, cx| {
            this.plugin_entity
                .read(cx)
                .request_subscription_samples(&[Sample::Profiler]);
        })
        .detach();
        cx.observe(&workspace.ide_workspace, |this, _, cx| {
            this.plugin_entity
                .read(cx)
                .request_subscription_samples(&[Sample::Ide]);
        })
        .detach();
        let mut attention = workspace.ai.state.read(cx).sidebar_attention();
        cx.observe(&workspace.ai.state, move |this, ai, cx| {
            let next = ai.read(cx).sidebar_attention();
            if attention != next {
                attention = next;
                cx.notify();
            }
            this.plugin_entity
                .read(cx)
                .request_subscription_samples(&[Sample::Ai]);
        })
        .detach();
        workspace.ai.state.update(cx, |ai, _cx| {
            ai.retain_window_observers(workspace_window_bounds, workspace_window_activation);
        });
        let main_window_id = window.window_handle().window_id();
        workspace.handle_window_visibility_change(main_window_id, window.is_visible(), cx);
        workspace.handle_window_activation_change(
            window.is_window_active(),
            window.is_visible(),
            cx,
        );
        workspace.inspect_app_lock_configuration(window, cx);
        if workspace.app_lock.locked {
            workspace.focus_app_lock_screen(window, cx);
        }
        workspace.sync_ai_workspace_visibility(cx);
        if workspace.ai_sidebar_visible() {
            workspace.ensure_ai_chat_initialized(cx);
            workspace.bootstrap_ai_mcp_registry(cx);
        }
        workspace.bootstrap_cloud_sync_controller(cx);
        workspace.sync_et_plugin_availability(cx);
        workspace.start_public_mcp_delivery(cx);
        workspace.sync_ssh_config_sync_service();
        workspace.reconcile_discovery_sources(cx);
        workspace.apply_host_list_expand_groups_default(cx);
        if workspace.rails.section == SidebarSection::Connections
            && !workspace.rails.left.collapsed()
        {
            workspace.refresh_session_manager_ssh_config_hosts(cx);
            workspace.discovery.ensure_visible();
        }
        if let Some(tree) = session_tree {
            workspace.restore_session_tree_snapshot(tree);
        }
        workspace.initialize_workspace_layout(layout, window, cx);
        workspace.start_startup_ssh_tunnels(window, cx);
        if workspace.onboarding.open {
            workspace.ensure_onboarding_tab(Some(window), cx);
        }
        workspace.configure_session_retention(cx);
        workspace.sync_terminal_command_sender_appearance(cx);
        workspace.sync_active_terminal_metadata_context(cx);
        workspace.sync_active_terminal_recording_elapsed_tick(cx);
        workspace.sync_active_privilege_prompt_inline_hint(cx);
        workspace.refresh_terminal_trigger_runtime(cx);
        workspace.schedule_automatic_native_update_check(cx);
        // Direct launch can bypass the shell picker. Start discovery immediately
        // for saved WSL targets, including profiles restored at startup.
        #[cfg(target_os = "windows")]
        if workspace
            .settings_store
            .settings()
            .local_terminal
            .default_shell_id
            .as_deref()
            .is_some_and(|id| id.starts_with("wsl-"))
            || workspace
                .connection_store
                .local_terminal_profiles()
                .iter()
                .any(|profile| {
                    profile
                        .shell_id
                        .as_deref()
                        .is_some_and(|id| id.starts_with("wsl-"))
                })
        {
            workspace.ensure_wsl_shells(cx);
        }
        cx.on_release(|workspace, cx| {
            if !workspace.session_retention.shutting_down {
                workspace.mosh_plugin_sessions.set_available(false);
                workspace.et_plugin_sessions.set_available(false);
                workspace.flush_ssh_open_writes(cx);
                workspace.flush_main_window_state(cx);
                workspace.flush_workspace_layout(cx);
                workspace.flush_palette_mru(cx);
                workspace.shutdown_terminal_trigger_runtime();
                // Shutdown ordering is security-sensitive: late broker callbacks
                // fail before user-decision waiters and owner projections disappear.
                workspace.ai.authority.update(cx, |runtime, _cx| {
                    runtime.stop_accepting_and_finish_tool_sessions();
                });
                workspace.ai.state.update(cx, |ai, _cx| {
                    ai.cancel_chat_stream();
                });
            }
            workspace.ai.authority.update(cx, |runtime, _cx| {
                runtime.revoke_registered_owner_projections();
            });
        })
        .detach();
        Ok(workspace)
    }

    pub(crate) fn prepare_terminal_preferences_for_tab_kind(
        &self,
        kind: &TabKind,
        cx: &mut Context<Self>,
    ) -> TerminalUiPreferences {
        // Explicit choices must be available before measuring the primary font.
        let settings = self.settings_store.settings();
        if let Err(error) =
            bundled_fonts::load_terminal_font_open_critical(settings, &cx.text_system())
        {
            tracing::warn!(%error, "failed to load selected bundled terminal font");
        }
        self.terminal_preferences_for_background_key(tab_background_key(kind), cx)
    }

    pub(crate) fn terminal_preferences_for_pane(
        &self,
        pane_id: PaneId,
        cx: &App,
    ) -> TerminalUiPreferences {
        let location = self.tabs(cx).iter().find_map(|tab| {
            let root = tab.root_pane.as_ref()?;
            root.contains_pane(pane_id)
                .then(|| (tab.kind.clone(), root.session_id_for_pane(pane_id)))
        });
        let (kind, session_id) = location
            .map(|(kind, id)| {
                (
                    self.terminal_tab_kind_for_pane(pane_id, cx).unwrap_or(kind),
                    id,
                )
            })
            .unwrap_or((TabKind::LocalTerminal, None));
        let preferences =
            self.terminal_preferences_for_background_key(tab_background_key(&kind), cx);
        self.with_pane_history(preferences, pane_id, session_id, kind, cx)
    }

    pub(super) fn with_pane_history(
        &self,
        mut preferences: TerminalUiPreferences,
        pane_id: PaneId,
        session_id: Option<TerminalSessionId>,
        kind: TabKind,
        cx: &App,
    ) -> TerminalUiPreferences {
        if let Some(history) = self
            .tab_host
            .read(cx)
            .panes()
            .get(&pane_id)
            .map(|pane| pane.read(cx))
            .filter(|pane| {
                matches!(
                    pane.session_kind(),
                    TerminalSessionKind::LocalPty
                        | TerminalSessionKind::Telnet
                        | TerminalSessionKind::Serial
                        | TerminalSessionKind::Ble
                        | TerminalSessionKind::Mosh
                        | TerminalSessionKind::Et
                )
            })
            .map(|pane| pane.command_history())
        {
            preferences.command_history = history;
            return preferences;
        }
        preferences.command_history = match kind {
            TabKind::SshTerminal => session_id
                .and_then(|session_id| {
                    self.workspace_runtime
                        .read(cx)
                        .ssh_terminal_node_id(session_id)
                })
                .and_then(|node_id| self.ssh_command_history(&node_id))
                .unwrap_or_default(),
            _ => SharedTerminalCommandHistory::default(),
        };
        preferences
    }

    pub(in crate::workspace) fn terminal_preference_overrides_for_saved_connection(
        &self,
        saved_connection_id: Option<&str>,
    ) -> TerminalUiPreferenceOverrides {
        let Some(connection) = saved_connection_id
            .and_then(|saved_connection_id| self.connection_store.get(saved_connection_id))
        else {
            return TerminalUiPreferenceOverrides::default();
        };
        let mut overrides = terminal_preference_overrides(
            connection.options.ssh_terminal(),
            &self.settings_store.settings().terminal,
        );
        overrides.session_log_context = Some(TerminalSessionLogContext {
            session: connection.name.clone(),
            host: connection.host.clone(),
            username: connection.username.clone(),
            protocol: "ssh".to_string(),
        });
        overrides
    }

    pub(in crate::workspace) fn terminal_preference_overrides_for_local_shell(
        &self,
        shell: Option<&ShellInfo>,
    ) -> TerminalUiPreferenceOverrides {
        let fallback_shell;
        let shell = if let Some(shell) = shell {
            shell
        } else {
            fallback_shell = oxideterm_terminal::default_shell();
            &fallback_shell
        };
        let settings = self.settings_store.settings();
        let semantic_scheme_id = settings
            .local_terminal
            .semantic_scheme_for_shell(&shell.id)
            .map(str::to_string);
        let semantic_scheme = semantic_scheme_id
            .as_ref()
            .map(|scheme_id| ConnectionTerminalOptions {
                semantic_scheme: Some(scheme_id.to_string()),
                ..ConnectionTerminalOptions::default()
            })
            .map(|options| terminal_preference_overrides(options, &settings.terminal))
            .and_then(|overrides| overrides.semantic_scheme);

        TerminalUiPreferenceOverrides {
            semantic_scheme,
            semantic_scheme_id,
            semantic_shell: Some(semantic_shell_dialect(&shell.id)),
            local_shell_id: Some(shell.id.clone()),
            session_log_context: Some(TerminalSessionLogContext {
                session: shell.label.clone(),
                host: "localhost".to_string(),
                username: String::new(),
                protocol: "local".to_string(),
            }),
            ..TerminalUiPreferenceOverrides::default()
        }
    }

    pub(in crate::workspace) fn terminal_preference_overrides_for_ssh_node(
        &self,
        node_id: &NodeId,
    ) -> TerminalUiPreferenceOverrides {
        let Some(node) = self.ssh_nodes.get(node_id) else {
            return TerminalUiPreferenceOverrides::default();
        };
        if let Some(saved_connection_id) = node.saved_connection_id.as_deref() {
            return self
                .terminal_preference_overrides_for_saved_connection(Some(saved_connection_id));
        }
        let mut overrides = terminal_preference_overrides(
            node.terminal_options.clone(),
            &self.settings_store.settings().terminal,
        );
        overrides.session_log_context = Some(TerminalSessionLogContext {
            session: node.title.clone(),
            host: node.endpoint.host.clone(),
            username: node.endpoint.username.clone(),
            protocol: "ssh".to_string(),
        });
        overrides
    }

    pub(in crate::workspace) fn apply_saved_connection_terminal_preferences(
        &mut self,
        saved_connection_id: &str,
        cx: &mut Context<Self>,
    ) {
        let preference_overrides =
            self.terminal_preference_overrides_for_saved_connection(Some(saved_connection_id));
        let session_ids = self
            .ssh_nodes
            .values()
            .filter(|node| node.saved_connection_id.as_deref() == Some(saved_connection_id))
            .flat_map(|node| node.terminal_ids.iter().copied())
            .collect::<Vec<_>>();
        let panes = session_ids
            .into_iter()
            .filter_map(|session_id| {
                let location = self.tab_host.read(cx).terminal_location(session_id)?;
                let pane = self
                    .tab_host
                    .read(cx)
                    .panes()
                    .get(&location.pane_id)
                    .cloned()?;
                Some((location.pane_id, pane))
            })
            .collect::<Vec<_>>();
        if panes.is_empty() {
            return;
        }
        let mut batch = self.terminal_preference_batch(cx);
        for (pane_id, pane) in panes {
            let (application_preferences, _) = batch.for_pane(self, pane_id, cx);
            pane.update(cx, |pane, cx| {
                pane.set_preference_overrides(
                    preference_overrides.clone(),
                    application_preferences,
                    cx,
                );
            });
        }
    }

    pub(in crate::workspace) fn terminal_preferences_for_background_key(
        &self,
        background_key: &str,
        cx: &App,
    ) -> TerminalUiPreferences {
        let settings = self.settings_store.settings();
        let terminal = &settings.terminal;
        let clear_screen_shortcut = crate::keybindings::action_definition("terminal.clearScreen")
            .and_then(|definition| {
                crate::keybindings::effective_combo(
                    definition,
                    &settings.keybindings.overrides,
                    crate::keybindings::KeybindingSide::current(),
                )
            });
        let clear_screen_shortcut = clear_screen_shortcut
            .as_ref()
            .map(crate::keybindings::format_combo);
        let session_log_settings = &terminal.session_log;
        let session_log_directory = settings::terminal_session_log_root_directory(
            self.settings_store.path(),
            session_log_settings.directory.as_deref(),
        );
        let (transparent_background, workbench_canvas_tint) = self.terminal_canvas_flags();
        TerminalUiPreferences::from_settings(
            settings,
            &self.i18n,
            oxideterm_gpui_terminal::terminal_ui::TerminalWindowPreferences {
                render_policy: self.render_policy,
                background: self.pane_background(background_key, cx),
                transparent_background,
                workbench_canvas_tint,
                theme: TerminalUiTheme::from_tokens(self.tokens),
                terminal_encoding: session_terminal_encoding(terminal.terminal_encoding),
                session_log_directory,
                clear_screen_shortcut,
                selection_shortcut: {
                    let shortcuts = ["terminal.suggestPrevious", "terminal.suggestNext"]
                        .into_iter()
                        .filter_map(crate::keybindings::action_definition)
                        .flat_map(|definition| {
                            crate::keybindings::effective_combos(
                                definition,
                                &settings.keybindings.overrides,
                                crate::keybindings::KeybindingSide::current(),
                            )
                        })
                        .map(|combo| crate::keybindings::format_combo(&combo))
                        .collect::<Vec<_>>();
                    if shortcuts.is_empty() {
                        self.i18n.t("settings_view.keybindings.unbound")
                    } else {
                        shortcuts.join(" / ")
                    }
                },
                select_all_shortcut: tabs::effective_shortcut_label(
                    "terminal.selectAll",
                    &settings.keybindings.overrides,
                ),
                copy_all_shortcut: tabs::effective_shortcut_label(
                    "terminal.copyAll",
                    &settings.keybindings.overrides,
                ),
                notice_sink: {
                    let tx = self.overlay.read(cx).notice_sender();
                    Arc::new(move |notice| {
                        let _ = tx.send(notice);
                    })
                },
            },
        )
    }

    pub(in crate::workspace) fn terminal_background_preferences(
        &self,
        background_key: &str,
    ) -> Option<TerminalBackgroundPreferences> {
        let terminal = &self.active_background;
        if !background_scope_includes_content(
            terminal.scope,
            &terminal.enabled_tabs,
            background_key,
        ) {
            return None;
        }
        self.background_image_preferences()
    }

    pub(in crate::workspace) fn terminal_canvas_flags(&self) -> (bool, bool) {
        // A transparent pane exposes the window wallpaper. Glass without a
        // wallpaper uses a single tinted terminal base instead.
        let wallpaper = self.window_background_active();
        let tint = !wallpaper && self.workbench_glass_enabled();
        (wallpaper, tint)
    }

    // Check the source without cloning its path or building playback preferences.
    pub(in crate::workspace) fn window_background_active(&self) -> bool {
        let style = &self.active_background;
        self.render_policy.allow_background_images
            && background_scope_includes_window(style.scope)
            && style.enabled
            && (style.image.is_some() || style.effect.is_some())
    }

    pub(in crate::workspace) fn window_background_preferences(
        &self,
    ) -> Option<TerminalBackgroundPreferences> {
        if !self.window_background_active() {
            return None;
        }
        self.background_image_preferences()
    }

    pub(in crate::workspace) fn background_surface_active(&self, background_key: &str) -> bool {
        self.window_background_active()
            || self
                .terminal_background_preferences(background_key)
                .is_some()
            || self.workbench_glass_enabled()
            || self.native_vibrancy_active()
    }

    pub(in crate::workspace) fn workspace_chrome_divider(&self) -> Rgba {
        self.workspace_divider_color(self.tokens.ui.border, 0x45)
    }

    pub(in crate::workspace) fn workspace_divider_color(
        &self,
        color: u32,
        opaque_alpha: u32,
    ) -> Rgba {
        let appearance = &self.settings_store.settings().appearance;
        let background = &self.active_background;
        let translucent = appearance.window_opacity < 1.0
            || appearance.frosted_glass != FrostedGlassMode::Off
            || appearance.in_app_frosted_glass
            || (background.enabled && (background.image.is_some() || background.effect.is_some()));
        // Decorative seams should not cut through translucent surfaces like control outlines.
        let alpha = if translucent {
            opaque_alpha.min(0x20)
        } else {
            opaque_alpha
        };
        rgba((color << 8) | alpha)
    }

    pub(in crate::workspace) fn workspace_chrome_background(&self, color: u32) -> Rgba {
        self.workspace_sidebar_background(color)
    }

    pub(in crate::workspace) fn effective_vibrancy_mode(&self) -> NativeVibrancyMode {
        if !self.render_policy.allow_vibrancy || self.window_background_active() {
            NativeVibrancyMode::Off
        } else {
            super::helpers::native_vibrancy_mode(
                self.settings_store.settings().appearance.frosted_glass,
            )
        }
    }

    pub(in crate::workspace) fn native_vibrancy_active(&self) -> bool {
        !matches!(self.vibrancy_support, VibrancySupport::Unsupported { .. })
            && self.effective_vibrancy_mode() != NativeVibrancyMode::Off
    }

    pub(in crate::workspace) fn workbench_glass_enabled(&self) -> bool {
        if cfg!(target_os = "macos") {
            !self.window_background_active() && oxideterm_gpui_ui::in_app_frosted_glass_enabled()
        } else {
            cfg!(any(target_os = "windows", target_os = "linux")) && self.native_vibrancy_active()
        }
    }

    pub(in crate::workspace) fn workspace_sidebar_background(&self, color: u32) -> Rgba {
        if self.window_background_active() {
            return sidebar_surface_background(
                color,
                true,
                self.tokens.metrics.sidebar_vibrancy_alpha,
            );
        }
        let glass = oxideterm_gpui_ui::in_app_frosted_glass_enabled();
        let native = self.native_vibrancy_active();
        if cfg!(target_os = "macos") && !glass && native {
            // Root already paints the window vibrancy tint; stacking another fill
            // on top would compound alpha and hide the native material.
            return rgba(0x00000000);
        }
        let alpha = oxideterm_gpui_ui::surface::glass_panel_opacity(&self.tokens);
        sidebar_surface_background(color, glass || native, alpha)
    }

    pub(in crate::workspace) fn rail_surface_background(&self, side: RailSide, color: u32) -> Rgba {
        if self.rails.rail(side).floating() {
            rgba(0x00000000)
        } else {
            self.workspace_sidebar_background(color)
        }
    }

    pub(in crate::workspace) fn context_sidebar_content_background(&self, color: u32) -> Rgba {
        // The context sidebar frame (or floating overlay) owns the sole full-height tint.
        // Nested AI and Host Tools roots stay transparent so opacity cannot stack.
        context_sidebar_inner_surface_background(
            color,
            self.rails.right.floating()
                || self.window_background_active()
                || oxideterm_gpui_ui::in_app_frosted_glass_enabled()
                || self.native_vibrancy_active(),
        )
    }

    pub(in crate::workspace) fn background_failure_handler(
        &self,
        cx: &App,
    ) -> Arc<dyn Fn(oxideterm_gpui_background::BackgroundFailure) + Send + Sync> {
        let tx = self.overlay.read(cx).notice_sender();
        let i18n = self.i18n.clone();
        Arc::new(move |failure| {
            let key = match failure {
                oxideterm_gpui_background::BackgroundFailure::Unsupported => "bg_unsupported",
                oxideterm_gpui_background::BackgroundFailure::Decode => "bg_decode_failed",
                oxideterm_gpui_background::BackgroundFailure::ResourceExhausted => {
                    "bg_resource_exhausted"
                }
                oxideterm_gpui_background::BackgroundFailure::InvalidOutput => "bg_limits_hint",
            };
            let _ = tx.send(TerminalNotice {
                title: i18n.t(&format!("settings_view.terminal.{key}")),
                description: None,
                status_text: None,
                progress: None,
                variant: TerminalNoticeVariant::Error,
            });
        })
    }

    fn background_image_preferences(&self) -> Option<TerminalBackgroundPreferences> {
        if !self.render_policy.allow_background_images {
            return None;
        }
        oxideterm_gpui_settings_view::appearance_page::background_preferences_for_style(
            &self.active_background,
            &self.tokens,
        )
    }
}

pub(in crate::workspace) use oxideterm_gpui_terminal_tools::launch::terminal_preference_overrides;

pub(in crate::workspace) fn terminal_highlight_rules(
    rules: &[HighlightRule],
) -> Arc<[UiHighlightRule]> {
    oxideterm_gpui_terminal::terminal_highlight_rules(rules)
}

fn semantic_shell_dialect(shell_id: &str) -> SemanticShellDialect {
    let shell_id = shell_id.to_ascii_lowercase();
    if shell_id.contains("powershell") || shell_id == "pwsh" {
        SemanticShellDialect::PowerShell
    } else if shell_id.contains("zsh") {
        SemanticShellDialect::Zsh
    } else if shell_id.contains("fish") {
        SemanticShellDialect::Fish
    } else if shell_id.contains("bash") || shell_id.starts_with("wsl") {
        SemanticShellDialect::Bash
    } else {
        SemanticShellDialect::Auto
    }
}

#[cfg(test)]
mod semantic_scheme_tests {
    use super::*;
    use oxideterm_connections::ConnectionTerminalSessionLogPolicy;

    #[test]
    fn connection_highlight_rule_set_resolves_to_terminal_override() {
        let mut terminal = oxideterm_settings::TerminalSettings::default();
        terminal
            .highlight_rule_sets
            .push(oxideterm_settings::HighlightRuleSet {
                id: "operations".to_string(),
                name: "Operations".to_string(),
                rules: vec![HighlightRule {
                    id: "error".to_string(),
                    pattern: "ERROR".to_string(),
                    ..HighlightRule::default()
                }],
            });

        let overrides = terminal_preference_overrides(
            ConnectionTerminalOptions {
                highlight_rule_set: Some("operations".to_string()),
                ..ConnectionTerminalOptions::default()
            },
            &terminal,
        );

        assert_eq!(
            overrides.highlight_rule_set_id.as_deref(),
            Some("operations")
        );
        assert_eq!(
            overrides
                .highlight_rules
                .as_deref()
                .and_then(|rules| rules.first())
                .map(|rule| rule.pattern.as_str()),
            Some("ERROR")
        );
    }

    #[test]
    fn connection_session_log_policy_controls_availability_and_automatic_start() {
        let terminal = oxideterm_settings::TerminalSettings::default();
        let automatic = terminal_preference_overrides(
            ConnectionTerminalOptions {
                session_log_policy: ConnectionTerminalSessionLogPolicy::Automatic,
                ..ConnectionTerminalOptions::default()
            },
            &terminal,
        );
        assert_eq!(automatic.session_log_available, Some(true));
        assert_eq!(automatic.session_log_automatic, Some(true));

        let manual = terminal_preference_overrides(
            ConnectionTerminalOptions {
                session_log_policy: ConnectionTerminalSessionLogPolicy::Manual,
                ..ConnectionTerminalOptions::default()
            },
            &terminal,
        );
        assert_eq!(manual.session_log_available, Some(true));
        assert_eq!(manual.session_log_automatic, Some(false));

        let disabled = terminal_preference_overrides(
            ConnectionTerminalOptions {
                session_log_policy: ConnectionTerminalSessionLogPolicy::Disabled,
                ..ConnectionTerminalOptions::default()
            },
            &terminal,
        );
        assert_eq!(disabled.session_log_available, Some(false));
        assert_eq!(disabled.session_log_automatic, Some(false));

        let inherited =
            terminal_preference_overrides(ConnectionTerminalOptions::default(), &terminal);
        assert_eq!(inherited.session_log_available, None);
        assert_eq!(inherited.session_log_automatic, None);
    }
}
