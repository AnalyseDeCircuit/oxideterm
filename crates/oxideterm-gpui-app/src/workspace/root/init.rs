use super::super::*;
use oxideterm_terminal::TerminalSessionKind;

impl WorkspaceApp {
    const WORKSPACE_ASYNC_RUNTIME_WORKER_THREADS: usize = 2;

    pub(crate) fn new(
        window: &mut Window,
        cx: &mut Context<Self>,
        desktop_presence_rx: Option<oxideterm_desktop_presence::DesktopPresenceReceiver>,
        single_instance_rx: Option<crate::single_instance::SingleInstanceReceiver>,
    ) -> Result<Self> {
        Self::with_settings(
            window,
            cx,
            desktop_presence_rx,
            single_instance_rx,
            SettingsStore::load_default()?,
        )
    }

    pub(crate) fn with_settings(
        window: &mut Window,
        cx: &mut Context<Self>,
        desktop_presence_rx: Option<oxideterm_desktop_presence::DesktopPresenceReceiver>,
        single_instance_rx: Option<crate::single_instance::SingleInstanceReceiver>,
        mut settings_store: SettingsStore,
    ) -> Result<Self> {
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
        let mut connection_store = ConnectionStore::load(default_connections_path())?;
        oxideterm_cloud_sync::sync_v3::RecoveryJournal::recover_pending(
            &mut connection_store,
            &mut settings_store,
            &default_saved_forwards_path(),
            &mut oxideterm_cloud_sync::secrets::CloudSyncKeychainSecretProvider::new(
                Default::default(),
            ),
        )?;
        settings_store.settings_mut().sidebar_ui.zen_mode = false;
        if let Err(error) = ensure_bundled_workspace_backgrounds(settings_store.path()) {
            // A background-gallery failure must not prevent the workspace from opening.
            tracing::warn!(
                error = %format!("{error:#}"),
                "failed to install built-in workspace backgrounds"
            );
        }
        let version_migration = VersionMigrationState::from_settings_path(
            settings_store.path(),
            settings_store.settings().onboarding_completed,
        )?;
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
        // Native plugin discovery intentionally stops at manifest parsing.
        // Legacy Tauri ESM plugins remain visible in Plugin Manager, but
        // the native path never evaluates JS or creates a WebView runtime.
        let plugin_registry = plugin_host::NativePluginRegistry::discover(settings_store.path());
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
        // Use fast filesystem/PATH discovery before first frame so external probes
        // (e.g. wsl.exe) cannot block UI startup.
        let local_shells = scan_shells_fast();
        let system_dark = matches!(
            window.appearance(),
            gpui::WindowAppearance::Dark | gpui::WindowAppearance::VibrantDark
        );
        let tokens = tokens_from_settings(settings, system_dark);
        let audit = Self::mount_audit(audit_state, tokens, &i18n, cx);
        let initial_viewport_width = current_window_size(window).0;
        let initial_sidebar_width = sidebar::clamp_responsive_sidebar_width(
            settings.sidebar_ui.width as f32,
            initial_viewport_width,
            tokens.metrics.sidebar_min_width,
            tokens.metrics.sidebar_max_width,
        );
        let initial_context_sidebar_width = sidebar::clamp_responsive_sidebar_width(
            settings.sidebar_ui.ai_sidebar_width as f32,
            initial_viewport_width,
            AI_SIDEBAR_ABSOLUTE_MIN_WIDTH,
            AI_SIDEBAR_ABSOLUTE_MAX_WIDTH,
        );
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
        let forwarding_registry = match SavedForwardStore::load(default_saved_forwards_path()) {
            Ok(store) => {
                ForwardingRegistry::new_with_event_delivery_and_store(forwarding_event_tx, store)
            }
            Err(error) => {
                tracing::warn!(
                    error = %format!("{error:#}"),
                    "failed to load saved forwards store"
                );
                ForwardingRegistry::new_with_event_delivery(forwarding_event_tx)
            }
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
            settings.terminal_triggers =
                settings::TerminalTriggersSettingsState::load(&settings_path);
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
        let terminal = cx.new(|cx| {
            WorkspaceTerminalEntity::new(
                forwarding_runtime.clone(),
                node_router.clone(),
                settings_store.path(),
                cx,
            )
        });
        let terminal_subscription = cx.subscribe(
            &terminal,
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
        let host_tools = cx.new(|cx| {
            let mut host_tools = HostToolsEntity::new(
                profiler_update_tx,
                profiler_update_rx,
                ssh_registry.clone(),
                cx,
            );
            host_tools.set_ssh_consumer_context(
                node_router.clone(),
                ssh_consumer_prompt_handler.clone(),
                ssh_consumer_managed_key_resolver.clone(),
            );
            host_tools.set_messages(host_tools_messages);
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
        let graphics_surface =
            cx.new(|cx| graphics::GraphicsSurfaceView::new(graphics.clone(), graphics_owner, cx));
        let graphics_subscription = cx.subscribe(
            &graphics,
            |workspace, _graphics, event: &graphics::GraphicsWorkspaceEvent, cx| match event {
                graphics::GraphicsWorkspaceEvent::WorkerResultsReady => {
                    workspace.enqueue_graphics_window_effect(cx);
                }
            },
        );
        let host_tools_subscription = cx.subscribe(
            &host_tools,
            |workspace, _host_tools, event: &HostToolsEvent, cx| match event {
                HostToolsEvent::ShowNotice(notice) => {
                    workspace.push_host_tools_notice(notice.clone(), cx);
                }
                HostToolsEvent::ToolSelected => {
                    workspace.clear_ime_selection();
                    workspace.ime_marked_text = None;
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
        let cloud_sync_store = oxideterm_cloud_sync::state::CloudSyncStateStore::load(
            oxideterm_cloud_sync::state::default_cloud_sync_state_path(settings_store.path()),
        )?;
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
        let mut background_images = match list_background_images(settings_store.path()) {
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
        if let Some(active_path) = settings.terminal.background_image.as_ref()
            && !background_images.contains(active_path)
        {
            // A pre-gallery GPUI setting may still point directly at a user file.
            background_images.insert(0, active_path.clone());
        }
        settings_workspace.update(cx, |settings, _cx| {
            settings.initialize_background_gallery(background_images);
        });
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
        let stream_owner = cx.weak_entity();
        ai_entity.update(cx, |ai, _| {
            ai.set_chat_stream_frame(Rc::new(move |cx| {
                let workspace = stream_owner.upgrade()?.read(cx);
                let settings = &workspace.settings_store.settings().ai;
                Some(oxideterm_gpui_ai::stream::AiChatStreamFrame {
                    i18n: workspace.i18n.clone(),
                    tool_use_enabled: settings.tool_use.enabled,
                    provider_id: settings.active_provider_id.clone(),
                    model: settings.active_model.clone(),
                })
            }));
        });
        let ai_entity_subscription = cx.subscribe(
            &ai_entity,
            |workspace, ai_entity, event: &ai_state::AiWorkspaceEvent, cx| match event {
                ai_state::AiWorkspaceEvent::CompactionDeliveryReady => {
                    let deliveries =
                        ai_entity.update(cx, |state, _| state.take_compaction_deliveries());
                    workspace.apply_ai_compaction_deliveries(deliveries, cx);
                }
                ai_state::AiWorkspaceEvent::CompactionStateChanged => {}
                _ => workspace.enqueue_ai_window_effect(event, cx),
            },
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
                        background: workspace
                            .context_sidebar_content_background(workspace.tokens.ui.shell_bg()),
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
        let floating_mcp_inspect_owner = inline_owner.clone();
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
                Rc::new(move |_id, window, cx| {
                    let _ = floating_mcp_inspect_owner.update(cx, |workspace, cx| {
                        workspace.open_public_mcp_settings(window, cx);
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
        let ai_runtime_context = cx.new(|cx| {
            cx.on_release(
                |authority: &mut ai_runtime_context::AiRuntimeContextEntity, _| {
                    authority.shutdown()
                },
            )
            .detach();
            ai_runtime_context::AiRuntimeContextEntity::new()
        });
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
        let terminal_command_sender = cx.new(|cx| {
            terminal_command_sender::TerminalCommandSenderEntity::new(
                tokens,
                compact_sender_placeholder,
                expanded_sender_placeholder,
                sender_context_menu_labels,
                cx,
            )
        });
        let terminal_command_sender_observation =
            cx.observe(&terminal_command_sender, |_, _, cx| cx.notify());
        let ide_workspace = cx.new({
            let fs = ai_agent_fs;
            let backend_runtime = forwarding_runtime.clone();
            move |_| ide::IdeWorkspaceEntity::new(fs, backend_runtime)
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
            _tab_host_subscription: tab_host_subscription,
            search: actions::TerminalSearchState::default(),
            terminal_recording_menu_open: false,
            privilege_credential_picker: None,
            pending_privilege_totp: None,
            privilege_prompt_sync_task: None,
            terminal_highlight_popover_open: false,
            terminal_trigger_runtime:
                terminal_triggers_runtime::TerminalTriggerRuntimeState::default(),
            terminal_saved_connection_refs: HashMap::new(),
            terminal_semantic_highlight_section_expanded: true,
            terminal_rule_highlight_section_expanded: true,
            terminal_command_context_highlight_section_expanded: true,
            terminal_selection_highlight_section_expanded: true,
            terminal_command_sender,
            _terminal_command_sender_observation: terminal_command_sender_observation,
            local_terminal_histories: HashMap::new(),
            terminal_history_store,
            _terminal_history_updates: terminal_history_updates,
            terminal_history_all_connections: false,
            ssh_terminal_command_histories: HashMap::new(),
            detached_local_terminals: HashMap::new(),
            detached_local_terminal_order: Vec::new(),
            serial_terminal_configs: HashMap::new(),
            telnet_terminal_profile_ids: HashMap::new(),
            session_retention: Default::default(),
            standalone_connections: standalone_connections::StandaloneConnectionRegistry::default(),
            detached_local_terminals_popover_open: false,
            command_palette,
            palette_surface,
            _command_palette_observation: command_palette_observation,
            version_migration,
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
            _plugin_entity_subscription: plugin_entity_subscription,
            split_drag: None,
            disclosure_motions: disclosure_motion::DisclosureMotions::default(),
            rails: WorkspaceRails::new(
                RailState::new(
                    RailSide::Left,
                    initial_sidebar_width,
                    settings.sidebar_ui.collapsed,
                    !settings.sidebar_ui.collapsed,
                    &tokens,
                ),
                RailState::new(
                    RailSide::Right,
                    initial_context_sidebar_width,
                    settings.sidebar_ui.ai_sidebar_collapsed,
                    !settings.sidebar_ui.ai_sidebar_collapsed
                        && !settings.sidebar_ui.zen_mode
                        && settings.ai.enabled,
                    &tokens,
                ),
                SidebarSection::from_settings_key(&settings.sidebar_ui.active_section),
                ContextSidebarPanel::Assistant,
            ),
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
            plugin_overlay_members: HashMap::new(),
            plugin_overlay_generation: 0,
            plugin_toolbar_states: HashMap::new(),
            needs_active_pane_focus: false,
            active_surface: ActiveSurface::Terminal,
            active_session_sidebar_view_mode: ActiveSessionSidebarViewMode::Tree,
            session_sort_menu_open: false,
            context_tools_menu: None,
            context_tools_menu_scroll: ScrollHandle::new(),
            session_search_open: false,
            session_search_query: String::new(),
            privacy_mode: false,
            session_manager_handoff_to_sidebar: false,
            // Mode-specific row signatures invalidate stale measurements
            // when switching between tree and host layouts.
            active_session_sidebar_list_state: ListState::new(
                ACTIVE_SESSION_SIDEBAR_LIST_INITIAL_ITEM_COUNT,
                ListAlignment::Top,
                TauriVirtualListSpec::new(
                    px(ACTIVE_SESSION_SIDEBAR_LIST_ESTIMATED_HEIGHT),
                    ACTIVE_SESSION_SIDEBAR_LIST_OVERSCAN,
                )
                .overdraw(),
            )
            .measure_all(),
            active_session_sidebar_list_cache: RefCell::new(VirtualListSignatureCache::default()),
            open_settings_select: None,
            open_settings_select_owner_window_id: None,
            settings_select_focus_origin: None,
            standard_confirm_focused_action: None,
            skip_future_ssh_close_confirmations: false,
            select_anchors: HashMap::new(),
            settings_select_anchors: HashMap::new(),
            text_input_anchors,
            selectable_text_values: HashMap::new(),
            selectable_text_layouts: HashMap::new(),
            selectable_text_fragments: HashMap::new(),
            selectable_text_generation: 0,
            selectable_text_pending_updates: Rc::new(RefCell::new(
                selectable_text::SelectableTextFrameUpdates::default(),
            )),
            selectable_text_flush_scheduled: Rc::new(Cell::new(false)),
            selectable_text_autoscroll_position: None,
            selectable_text_autoscroll_scheduled: false,
            selectable_text_scroll_handles: RefCell::new(HashMap::new()),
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
            session_group_expanded: HashMap::new(),
            expanded_standalone_connections: HashSet::new(),
            local_session_group_expanded: true,
            active_ssh_node_id: None,
            active_session_selection: HashSet::new(),
            active_session_selection_anchor: None,
            active_session_selection_summary: None,
            active_session_context_menu: None,
            next_ssh_node_id: 1,
            forwarding,
            _forwarding_subscription: forwarding_subscription,
            file_manager,
            sftp_tab_nodes: HashMap::new(),
            sftp_surface_leases: HashMap::new(),
            standalone_sftp_tabs: HashMap::new(),
            standalone_sftp_sessions: HashMap::new(),
            sftp_consoles: HashMap::new(),
            pending_sftp_console_standalone_profiles: HashSet::new(),
            ftp_sessions: HashMap::new(),
            container_file_sessions: HashMap::new(),
            dedicated_sftp_connections: Arc::new(parking_lot::Mutex::new(HashMap::new())),
            ssh_consumer_prompt_handler,
            ssh_consumer_managed_key_resolver,
            embedded_sftp_node_id: None,
            embedded_sftp_pinned: false,
            sftp_presentation_request: None,
            ide_workspace,
            _ide_workspace_subscription: ide_workspace_subscription,
            knowledge_workspace,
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
            _terminal_subscription: terminal_subscription,
            overlay,
            _overlay_observation: overlay_observation,
        };
        let workspace_window_bounds = cx.observe_window_bounds(window, |this, window, cx| {
            this.clamp_sidebar_widths_to_viewport(current_window_size(window).0, cx);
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
        // Wake event-driven plugin subscription sampling whenever core workspace
        // entities notify, avoiding periodic background polling while idle.
        cx.observe(&cx.entity(), |this, _, cx| {
            this.plugin_entity.read(cx).request_subscription_sample();
        })
        .detach();
        cx.observe(&workspace.tab_host, |this, _, cx| {
            this.plugin_entity.read(cx).request_subscription_sample();
        })
        .detach();
        cx.observe(&workspace.workspace_runtime, |this, _, cx| {
            this.plugin_entity.read(cx).request_subscription_sample();
        })
        .detach();
        cx.observe(&workspace.host_tools, |this, _, cx| {
            this.plugin_entity.read(cx).request_subscription_sample();
        })
        .detach();
        cx.observe(&workspace.ai.state, |this, _, cx| {
            this.plugin_entity.read(cx).request_subscription_sample();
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
        if workspace.app_lock.locked {
            workspace.focus_app_lock_screen(window, cx);
        }
        workspace.sync_ai_workspace_visibility(cx);
        if workspace.ai_sidebar_visible() {
            workspace.ensure_ai_chat_initialized(cx);
            workspace.bootstrap_ai_mcp_registry(cx);
        }
        if workspace.version_migration.open {
            workspace.refresh_cli_companion_status(cx);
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
        workspace.restore_session_tree_snapshot();
        workspace.start_startup_ssh_tunnels(window, cx);
        if workspace.onboarding.open {
            workspace.ensure_onboarding_tab(Some(window), cx);
        }
        workspace.standalone_connections =
            standalone_connections::StandaloneConnectionRegistry::restore(
                default_session_tree_path().with_file_name("standalone_sessions.json"),
                &workspace.connection_store,
            );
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
            workspace.mosh_plugin_sessions.set_available(false);
            workspace.et_plugin_sessions.set_available(false);
            workspace.flush_main_window_state(cx);
            workspace.shutdown_terminal_trigger_runtime();
            // Shutdown ordering is security-sensitive: late broker callbacks
            // fail before user-decision waiters and owner projections disappear.
            workspace.ai.authority.update(cx, |runtime, _cx| {
                runtime.stop_accepting_and_finish_tool_sessions();
            });
            workspace.ai.state.update(cx, |ai, _cx| {
                ai.cancel_chat_stream();
            });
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
        let (key, session_id, kind) = self
            .tabs(cx)
            .iter()
            .find_map(|tab| {
                let root = tab.root_pane.as_ref()?;
                root.contains_pane(pane_id).then(|| {
                    (
                        tab_background_key(
                            &self
                                .terminal_tab_kind_for_pane(pane_id, cx)
                                .unwrap_or_else(|| tab.kind.clone()),
                        ),
                        root.session_id_for_pane(pane_id),
                        self.terminal_tab_kind_for_pane(pane_id, cx)
                            .unwrap_or_else(|| tab.kind.clone()),
                    )
                })
            })
            .unwrap_or(("local_terminal", None, TabKind::LocalTerminal));
        let mut preferences = self.terminal_preferences_for_background_key(key, cx);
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
            connection.options.terminal.clone(),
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
        for (pane_id, pane) in panes {
            let application_preferences = self.terminal_preferences_for_pane(pane_id, cx);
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
        let in_band_transfer = &terminal.in_band_transfer;
        let trzsz_policy =
            (in_band_transfer.enabled && in_band_transfer.provider == "trzsz").then(|| {
                oxideterm_terminal::TrzszTransferPolicy {
                    allow_directory: in_band_transfer.allow_directory,
                    max_chunk_bytes: in_band_transfer.max_chunk_bytes.max(1) as usize,
                    max_file_count: in_band_transfer.max_file_count.max(1) as usize,
                    max_total_bytes: in_band_transfer.max_total_bytes.max(1) as u64,
                }
            });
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
        TerminalUiPreferences {
            processing_failed_message: self.i18n.t("terminal.processing_failed"),
            reconnect_label: self.i18n.t("sessions.actions.reconnect"),
            reconnect_hint: self.i18n.t("terminal.reconnect_hint"),
            archive_link_hint: self.i18n.t("terminal.archive.open_hint"),
            archive_link_modifier_hint: self.i18n.t("terminal.archive.open_modifier_hint"),
            reconnecting_label: self.i18n.t("connections.monitor.reconnecting"),
            font_family: terminal
                .font_family
                .terminal_family_name(&terminal.custom_font_family),
            cjk_font_family: terminal_cjk_font_family_preference(&terminal.cjk_font_family),
            font_ligatures: terminal.font_ligatures,
            font_size: terminal.font_size as f32,
            font_weight: terminal.font_weight as f32,
            character_spacing: terminal.character_spacing as f32,
            line_height: terminal.line_height as f32,
            padding_horizontal: terminal.padding_horizontal as f32,
            padding_vertical: terminal.padding_vertical as f32,
            cursor_shape: match terminal.cursor_style {
                SettingsCursorStyle::Block => TerminalCursorShape::Block,
                SettingsCursorStyle::Underline => TerminalCursorShape::Underline,
                SettingsCursorStyle::Bar => TerminalCursorShape::Bar,
            },
            cursor_blink: terminal.cursor_blink,
            cursor_trail: terminal.cursor_trail.clone(),
            scrollback_lines: terminal.scrollback.clamp(
                oxideterm_settings::TERMINAL_SCROLLBACK_MIN,
                oxideterm_settings::TERMINAL_SCROLLBACK_MAX,
            ) as usize,
            smooth_scroll: terminal.smooth_scroll,
            optical_bloom: terminal.optical_bloom,
            crt_effect: terminal.crt_effect,
            bell_style: match terminal.bell_style {
                SettingsTerminalBellStyle::Off => TerminalBellStyle::Off,
                SettingsTerminalBellStyle::SoftFlash => TerminalBellStyle::SoftFlash,
                SettingsTerminalBellStyle::EdgeGlow => TerminalBellStyle::EdgeGlow,
                SettingsTerminalBellStyle::CursorPulse => TerminalBellStyle::CursorPulse,
                SettingsTerminalBellStyle::HeaderStrip => TerminalBellStyle::HeaderStrip,
            },
            bell_policy: TerminalBellPolicy::Inherit,
            paste_protection: terminal.paste_protection,
            smart_copy: terminal.smart_copy,
            osc52_clipboard: terminal.osc52_clipboard,
            osc52_clipboard_read: terminal.osc52_clipboard_read,
            copy_on_select: terminal.copy_on_select,
            middle_click_paste: terminal.middle_click_paste,
            right_click_action: terminal.right_click_action(),
            open_links_with_modifier: terminal.open_links_with_modifier,
            detect_file_paths_as_links: terminal.detect_file_paths_as_links,
            timestamp_hover: terminal.timestamp_hover,
            semantic_coloring: terminal.semantic_coloring,
            selection_highlighting: terminal.selection_highlighting,
            semantic_scheme: TerminalSemanticSchemeSource::new(
                terminal.semantic_scheme,
                terminal.active_custom_semantic_scheme(),
            ),
            semantic_shell: SemanticShellDialect::Auto,
            application_mouse_first: terminal.application_mouse_first,
            selection_requires_shift: terminal.selection_requires_shift,
            free_type_mode: terminal.free_type_mode,
            autosuggest_enabled: terminal.autosuggest.enabled,
            ssh_client_side_history_fallback: terminal.autosuggest.ssh_client_side_history_fallback,
            backspace_sequence: terminal.backspace_sequence,
            delete_sequence: terminal.delete_sequence,
            bidi_enabled: terminal.unicode.bidi_enabled,
            unicode_width_policy: match terminal.unicode.width_mode {
                oxideterm_settings::TerminalUnicodeWidthMode::Auto => {
                    oxideterm_terminal::UnicodeWidthPolicy::Auto
                }
                oxideterm_settings::TerminalUnicodeWidthMode::Codepoint => {
                    oxideterm_terminal::UnicodeWidthPolicy::Codepoint
                }
                oxideterm_settings::TerminalUnicodeWidthMode::Grapheme => {
                    oxideterm_terminal::UnicodeWidthPolicy::Grapheme
                }
            },
            current_directory_awareness_enabled: terminal.command_bar.current_directory_awareness,
            command_marks_enabled: terminal.command_marks.enabled,
            command_folding_enabled: terminal.command_marks.folding_enabled,
            command_marks_user_input_observed: terminal.command_marks.user_input_observed,
            command_marks_heuristic_detection: terminal.command_marks.heuristic_detection,
            command_marks_show_hover_actions: terminal.command_marks.show_hover_actions,
            command_history: SharedTerminalCommandHistory::default(),
            terminal_encoding: session_terminal_encoding(terminal.terminal_encoding),
            show_performance_overlay: terminal.show_fps_overlay,
            performance_overlay_labels: TerminalPerformanceOverlayLabels {
                tier_boost: self.i18n.t("terminal.performance_overlay.tier_boost"),
                tier_normal: self.i18n.t("terminal.performance_overlay.tier_normal"),
                tier_idle: self.i18n.t("terminal.performance_overlay.tier_idle"),
                backend_local: self.i18n.t("terminal.performance_overlay.backend_local"),
                backend_ssh: self.i18n.t("terminal.performance_overlay.backend_ssh"),
                backend_telnet: self.i18n.t("terminal.performance_overlay.backend_telnet"),
                backend_mosh: self.i18n.t("terminal.performance_overlay.backend_mosh"),
                backend_et: self.i18n.t("terminal.performance_overlay.backend_et"),
                backend_serial: self.i18n.t("terminal.performance_overlay.backend_serial"),
                backend_ble: self.i18n.t("terminal.performance_overlay.backend_ble"),
                backend_container: self
                    .i18n
                    .t("terminal.performance_overlay.backend_container"),
                backend_sftp_console: self
                    .i18n
                    .t("terminal.performance_overlay.backend_sftp_console"),
                expand: self.i18n.t("terminal.performance_overlay.expand"),
                collapse: self.i18n.t("terminal.performance_overlay.collapse"),
                copy: self.i18n.t("terminal.performance_overlay.copy"),
                copied: self.i18n.t("terminal.performance_overlay.copied"),
                section_render: self.i18n.t("terminal.performance_overlay.section_render"),
                section_input: self.i18n.t("terminal.performance_overlay.section_input"),
                section_io: self.i18n.t("terminal.performance_overlay.section_io"),
                section_activity: self.i18n.t("terminal.performance_overlay.section_activity"),
                frame: self.i18n.t("terminal.performance_overlay.frame"),
                snapshot: self.i18n.t("terminal.performance_overlay.snapshot"),
                layout: self.i18n.t("terminal.performance_overlay.layout"),
                paint: self.i18n.t("terminal.performance_overlay.paint"),
                cache_hit: self.i18n.t("terminal.performance_overlay.cache_hit"),
                scrollback: self.i18n.t("terminal.performance_overlay.scrollback"),
                memory: self.i18n.t("terminal.performance_overlay.memory"),
                writes_per_sec: self.i18n.t("terminal.performance_overlay.writes_per_sec"),
                pending: self.i18n.t("terminal.performance_overlay.pending"),
                drained: self.i18n.t("terminal.performance_overlay.drained"),
                max_chunk: self.i18n.t("terminal.performance_overlay.max_chunk"),
                drain: self.i18n.t("terminal.performance_overlay.drain"),
                drain_p95: self.i18n.t("terminal.performance_overlay.drain_p95"),
                processing: self.i18n.t("terminal.performance_overlay.processing"),
                lock_wait: self.i18n.t("terminal.performance_overlay.lock_wait"),
                scroll_snapshot: self.i18n.t("terminal.performance_overlay.scroll_snapshot"),
                search: self.i18n.t("terminal.performance_overlay.search"),
                image_prepare: self.i18n.t("terminal.performance_overlay.image_prepare"),
                lines_unit: self.i18n.t("terminal.performance_overlay.lines_unit"),
            },
            render_policy: self.render_policy,
            background: self.terminal_background_preferences(background_key).map(
                |mut background| {
                    background.on_failure = Some(self.background_failure_handler(cx));
                    background
                },
            ),
            transparent_background: self.window_background_preferences().is_some(),
            paste_labels: TerminalPasteLabels {
                edit_title: self.i18n.t("terminal.paste.edit_title"),
                strip_fence: self.i18n.t("terminal.paste.strip_fence"),
                send_by_line: self.i18n.t("terminal.paste.send_by_line"),
                stop_sending: self.i18n.t("terminal.paste.stop_sending"),
                interrupted: self.i18n.t("terminal.paste.interrupted"),
                undo: self.i18n.t("terminal.paste.undo"),
                redo: self.i18n.t("terminal.paste.redo"),
                editor_menu: oxideterm_gpui_editor::EditorContextMenuLabels {
                    copy: self.i18n.t("menu.copy"),
                    cut: self.i18n.t("fileManager.cut"),
                    paste: self.i18n.t("menu.paste"),
                    select_all: self.i18n.t("fileManager.selectAll"),
                },
                cancel: self.i18n.t("terminal.paste.cancel"),
                paste: self.i18n.t("terminal.paste.paste"),
            },
            kitty_file_transmission_labels: TerminalKittyFileTransmissionLabels {
                title: self.i18n.t("terminal.kitty_file_transmission.title"),
                description: self.i18n.t("terminal.kitty_file_transmission.description"),
                cancel: self.i18n.t("terminal.kitty_file_transmission.cancel"),
                allow: self.i18n.t("terminal.kitty_file_transmission.allow"),
                allowed_title: self
                    .i18n
                    .t("terminal.kitty_file_transmission.allowed_title"),
                allowed_description: self
                    .i18n
                    .t("terminal.kitty_file_transmission.allowed_description"),
                failed_title: self.i18n.t("terminal.kitty_file_transmission.failed_title"),
                failed_description: self
                    .i18n
                    .t("terminal.kitty_file_transmission.failed_description"),
            },
            autosuggest_labels: TerminalAutosuggestLabels {
                selection_shortcut: Some({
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
                }),
                history_source: self.i18n.t("terminal.command_bar.source_history"),
                matches: self.i18n.t("terminal.autosuggest.matches"),
                navigation_hint: self.i18n.t("terminal.autosuggest.navigation_hint"),
                dismiss_hint: self.i18n.t("terminal.autosuggest.dismiss_hint"),
            },
            command_selection_labels: TerminalCommandSelectionLabels {
                actions: self.i18n.t("terminal.command_selection.actions"),
                open_link: self.i18n.t("terminal.command_selection.open_link"),
                copy: self.i18n.t("terminal.command_selection.copy"),
                select_all: self
                    .i18n
                    .t("settings_view.keybindings.actions.terminal.selectAll"),
                select_all_shortcut: tabs::effective_shortcut_label(
                    "terminal.selectAll",
                    &settings.keybindings.overrides,
                ),
                copy_all: self
                    .i18n
                    .t("settings_view.keybindings.actions.terminal.copyAll"),
                copy_all_shortcut: tabs::effective_shortcut_label(
                    "terminal.copyAll",
                    &settings.keybindings.overrides,
                ),
                copy_title: self.i18n.t("terminal.command_selection.copy_title"),
                copy_command: self.i18n.t("terminal.command_selection.copy_command"),
                copy_command_and_output: self
                    .i18n
                    .t("terminal.command_selection.copy_command_and_output"),
                copy_options: self.i18n.t("terminal.command_selection.copy_options"),
                shell_ide: self.i18n.t("terminal.shell_ide.convert"),
                shell_ide_preparing: self.i18n.t("terminal.shell_ide.preparing"),
                send_to_ai: self.i18n.t("terminal.command_selection.send_to_ai"),
                fill_command_bar: self.i18n.t("terminal.command_selection.fill_command_bar"),
                insert_selection_into_command: self
                    .i18n
                    .t("terminal.command_selection.insert_selection_into_command"),
                replace_command_with_selection: self
                    .i18n
                    .t("terminal.command_selection.replace_command_with_selection"),
                find: self.i18n.t("terminal.command_selection.find"),
                manage_triggers: self.i18n.t("terminal.command_selection.manage_triggers"),
                select_command: self.i18n.t("terminal.command_selection.select_command"),
                collapse_output: self.i18n.t("terminal.command_selection.collapse_output"),
                expand_output: self.i18n.t("terminal.command_selection.expand_output"),
                folded_output: self.i18n.t("terminal.command_selection.folded_output"),
                folded_exit_code: self.i18n.t("terminal.command_selection.folded_exit_code"),
                previous_command: self.i18n.t("terminal.command_selection.previous_command"),
                next_command: self.i18n.t("terminal.command_selection.next_command"),
                clear_screen: self.i18n.t("terminal.command_selection.clear_screen"),
                clear_screen_shortcut,
                long_line_view: self.i18n.t("terminal.long_line_view.menu"),
            },
            modem_labels: TerminalModemLabels {
                binary_transfer: self.i18n.t("terminal.modem.binary_transfer"),
                xmodem_upload: self.i18n.t("terminal.modem.xmodem_upload"),
                xmodem_receive: self.i18n.t("terminal.modem.xmodem_receive"),
                ymodem_upload: self.i18n.t("terminal.modem.ymodem_upload"),
                ymodem_receive: self.i18n.t("terminal.modem.ymodem_receive"),
                zmodem_upload: self.i18n.t("terminal.modem.zmodem_upload"),
                zmodem_receive: self.i18n.t("terminal.modem.zmodem_receive"),
                kermit_upload: self.i18n.t("terminal.modem.kermit_upload"),
                kermit_receive: self.i18n.t("terminal.modem.kermit_receive"),
                kermit_options: self.i18n.t("terminal.modem.kermit_options"),
                kermit_binary: self.i18n.t("terminal.modem.kermit_binary"),
                kermit_utf8: self.i18n.t("terminal.modem.kermit_utf8"),
                kermit_latin1: self.i18n.t("terminal.modem.kermit_latin1"),
                kermit_rename: self.i18n.t("terminal.modem.kermit_rename"),
                kermit_skip: self.i18n.t("terminal.modem.kermit_skip"),
                kermit_replace: self.i18n.t("terminal.modem.kermit_replace"),
                kermit_recursive: self.i18n.t("terminal.modem.kermit_recursive"),
                kermit_resume: self.i18n.t("terminal.modem.kermit_resume"),
                kermit_streaming: self.i18n.t("terminal.modem.kermit_streaming"),
                timeout: self.i18n.t("terminal.modem.timeout"),
                protocol_error: self.i18n.t("terminal.modem.protocol_error"),
                file_error: self.i18n.t("terminal.modem.file_error"),
                file_too_large: self.i18n.t("terminal.modem.file_too_large"),
                buffer_overflow: self.i18n.t("terminal.modem.buffer_overflow"),
                remote_skipped: self.i18n.t("terminal.modem.remote_skipped"),
                worker_stopped: self.i18n.t("terminal.modem.worker_stopped"),
            },
            control_bar_expand_label: self.i18n.t("terminal.control_bar.show_controls"),
            control_bar_collapse_label: self.i18n.t("terminal.control_bar.hide_controls"),
            serial_control_labels: TerminalSerialControlLabels {
                serial: self.i18n.t("terminal.serial_control.serial"),
                ble: self.i18n.t("modals.new_connection.transport_ble"),
                connected: self.i18n.t("terminal.serial_control.connected"),
                connecting: self.i18n.t("common.status_connecting"),
                disconnected: self.i18n.t("terminal.serial_control.disconnected"),
                closed: self.i18n.t("terminal.serial_control.closed"),
                port_available: self.i18n.t("terminal.serial_control.port_available"),
                port_missing: self.i18n.t("terminal.serial_control.port_missing"),
                port_unknown: self.i18n.t("terminal.serial_control.port_unknown"),
                refresh: self.i18n.t("terminal.serial_control.refresh"),
                send_break: self.i18n.t("terminal.serial_control.send_break"),
                dtr: self.i18n.t("terminal.serial_control.dtr"),
                rts: self.i18n.t("terminal.serial_control.rts"),
                on: self.i18n.t("terminal.serial_control.on"),
                off: self.i18n.t("terminal.serial_control.off"),
                flow_none: self.i18n.t("terminal.serial_control.flow_none"),
                flow_software: self.i18n.t("terminal.serial_control.flow_software"),
                flow_hardware: self.i18n.t("terminal.serial_control.flow_hardware"),
                send_mode: self.i18n.t("terminal.serial_control.send_mode"),
                display_mode: self.i18n.t("terminal.serial_control.display_mode"),
                line_ending: self.i18n.t("terminal.serial_control.line_ending"),
                output_line_ending: self.i18n.t("terminal.serial_control.output_line_ending"),
                local_echo: self.i18n.t("terminal.serial_control.local_echo"),
                text_mode: self.i18n.t("terminal.serial_control.text_mode"),
                hex_mode: self.i18n.t("terminal.serial_control.hex_mode"),
                mixed_mode: self.i18n.t("terminal.serial_control.mixed_mode"),
                line_ending_lf: self.i18n.t("terminal.serial_control.line_ending_lf"),
                line_ending_crlf: self.i18n.t("terminal.serial_control.line_ending_crlf"),
                line_ending_cr: self.i18n.t("terminal.serial_control.line_ending_cr"),
                line_ending_none: self.i18n.t("terminal.serial_control.line_ending_none"),
            },
            tmux_labels: TerminalTmuxLabels {
                tmux: self.i18n.t("terminal.tmux.tmux"),
                initializing: self.i18n.t("terminal.tmux.initializing"),
                previous_window: self.i18n.t("terminal.tmux.previous_window"),
                next_window: self.i18n.t("terminal.tmux.next_window"),
                new_session: self.i18n.t("terminal.tmux.new_session"),
                close_session: self.i18n.t("terminal.tmux.close_session"),
                new_window: self.i18n.t("terminal.tmux.new_window"),
                split_horizontal: self.i18n.t("terminal.tmux.split_horizontal"),
                split_vertical: self.i18n.t("terminal.tmux.split_vertical"),
                close_pane: self.i18n.t("terminal.tmux.close_pane"),
                close_window: self.i18n.t("terminal.tmux.close_window"),
                detach: self.i18n.t("terminal.tmux.detach"),
                resize_left: self.i18n.t("terminal.tmux.resize_left"),
                resize_right: self.i18n.t("terminal.tmux.resize_right"),
                resize_up: self.i18n.t("terminal.tmux.resize_up"),
                resize_down: self.i18n.t("terminal.tmux.resize_down"),
                cancel_mode: self.i18n.t("terminal.tmux.cancel_mode"),
                command_failed: self.i18n.t("terminal.tmux.command_failed"),
                rename_session: self.i18n.t("terminal.tmux.rename_session"),
                rename_window: self.i18n.t("terminal.tmux.rename_window"),
                command: self.i18n.t("terminal.tmux.command"),
                command_prompt: self.i18n.t("terminal.tmux.command_prompt"),
                command_placeholder: self.i18n.t("terminal.tmux.command_placeholder"),
                name_placeholder: self.i18n.t("terminal.tmux.name_placeholder"),
                confirm: self.i18n.t("terminal.tmux.confirm"),
                cancel: self.i18n.t("terminal.tmux.cancel"),
            },
            session_log_options: Some(TerminalSessionLogOptions {
                directory: session_log_directory,
                directory_template: session_log_settings.directory_template.clone(),
                include_control_sequences: session_log_settings.include_control_sequences,
                retention_days: session_log_settings.retention_days.max(0) as u64,
                allow_retention_cleanup: session_log_settings.directory_cleanup_safe,
                // Zero is the explicit unlimited setting; positive values keep a byte boundary.
                max_file_bytes: u64::try_from(session_log_settings.max_file_size_mib)
                    .ok()
                    .filter(|size_mib| *size_mib > 0)
                    .map(|size_mib| size_mib.saturating_mul(1024 * 1024)),
                file_name_template: session_log_settings.file_name_template.clone(),
                content_template: session_log_settings.content_template.clone(),
                file_mode: session_log_settings.file_mode,
                context: TerminalSessionLogContext::default(),
            }),
            session_log_automatic: session_log_settings.automatic,
            session_log_labels: TerminalSessionLogLabels {
                start_failed: self.i18n.t("terminal.session_log.start_failed"),
                write_failed: self.i18n.t("terminal.session_log.write_failed"),
            },
            trzsz_labels: TerminalTrzszLabels {
                select_upload_directory_title: self
                    .i18n
                    .t("terminal.trzsz.select_upload_directory_title"),
                select_upload_directory_description: self
                    .i18n
                    .t("terminal.trzsz.select_upload_directory_description"),
                select_upload_files_title: self.i18n.t("terminal.trzsz.select_upload_files_title"),
                select_upload_files_description: self
                    .i18n
                    .t("terminal.trzsz.select_upload_files_description"),
                select_download_directory_title: self
                    .i18n
                    .t("terminal.trzsz.select_download_directory_title"),
                select_download_directory_description: self
                    .i18n
                    .t("terminal.trzsz.select_download_directory_description"),
                cancelled_title: self.i18n.t("terminal.trzsz.cancelled_title"),
                cancelled_description: self.i18n.t("terminal.trzsz.cancelled_description"),
                completed_title: self.i18n.t("terminal.trzsz.completed_title"),
                completed_description: self.i18n.t("terminal.trzsz.completed_description"),
                failed_title: self.i18n.t("terminal.trzsz.failed_title"),
                failed_description: self.i18n.t("terminal.trzsz.failed_description"),
                connection_lost_title: self.i18n.t("terminal.trzsz.connection_lost_title"),
                connection_lost_description: self
                    .i18n
                    .t("terminal.trzsz.connection_lost_description"),
                partial_cleanup_title: self.i18n.t("terminal.trzsz.partial_cleanup_title"),
                partial_cleanup_description: self
                    .i18n
                    .t("terminal.trzsz.partial_cleanup_description"),
                version_mismatch_title: self.i18n.t("terminal.trzsz.version_mismatch_title"),
                version_mismatch_description: self
                    .i18n
                    .t("terminal.trzsz.version_mismatch_description"),
                path_invalid_title: self.i18n.t("terminal.trzsz.path_invalid_title"),
                path_invalid_description: self.i18n.t("terminal.trzsz.path_invalid_description"),
                symlink_not_supported_title: self
                    .i18n
                    .t("terminal.trzsz.symlink_not_supported_title"),
                symlink_not_supported_description: self
                    .i18n
                    .t("terminal.trzsz.symlink_not_supported_description"),
                conflict_detected_title: self.i18n.t("terminal.trzsz.conflict_detected_title"),
                conflict_detected_description: self
                    .i18n
                    .t("terminal.trzsz.conflict_detected_description"),
                directory_not_allowed_title: self
                    .i18n
                    .t("terminal.trzsz.directory_not_allowed_title"),
                directory_not_allowed_description: self
                    .i18n
                    .t("terminal.trzsz.directory_not_allowed_description"),
                max_file_count_title: self.i18n.t("terminal.trzsz.max_file_count_title"),
                max_file_count_description: self
                    .i18n
                    .t("terminal.trzsz.max_file_count_description"),
                max_total_bytes_title: self.i18n.t("terminal.trzsz.max_total_bytes_title"),
                max_total_bytes_description: self
                    .i18n
                    .t("terminal.trzsz.max_total_bytes_description"),
                disabled_title: self.i18n.t("terminal.trzsz.disabled_title"),
                disabled_description: self.i18n.t("terminal.trzsz.disabled_description"),
            },
            notice_sink: Some({
                let tx = self.overlay.read(cx).notice_sender();
                Arc::new(move |notice| {
                    let _ = tx.send(notice);
                })
            }),
            highlight_rules: terminal_highlight_rules(terminal.effective_highlight_rules()),
            trzsz_policy,
            xmodem_block_size: terminal.xmodem_block_size,
            drop_fallback_labels: oxideterm_gpui_terminal::TerminalDropFallbackLabels {
                confirm_title: self.i18n.t("terminal.drop_fallback.confirm_title"),
                confirm_description: self.i18n.t("terminal.drop_fallback.confirm_description"),
                confirm_action: self.i18n.t("terminal.drop_fallback.confirm_action"),
                cancel: self.i18n.t("terminal.drop_fallback.cancel"),
                directory_unsupported: self.i18n.t("terminal.drop_fallback.directory_unsupported"),
                single_file_only: self.i18n.t("terminal.drop_fallback.single_file_only"),
                terminal_busy: self.i18n.t("terminal.drop_fallback.terminal_busy"),
                trzsz_disabled: self.i18n.t("terminal.drop_fallback.trzsz_disabled"),
                handshake_timeout: self.i18n.t("terminal.drop_fallback.handshake_timeout"),
                write_failed: self.i18n.t("terminal.drop_fallback.write_failed"),
            },
            theme: TerminalUiTheme::from_tokens(self.tokens),
        }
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

    pub(in crate::workspace) fn window_background_preferences(
        &self,
    ) -> Option<TerminalBackgroundPreferences> {
        if !background_scope_includes_window(self.active_background.scope) {
            return None;
        }
        self.background_image_preferences()
    }

    pub(in crate::workspace) fn background_surface_active(&self, background_key: &str) -> bool {
        self.window_background_preferences().is_some()
            || self
                .terminal_background_preferences(background_key)
                .is_some()
    }

    pub(in crate::workspace) fn workspace_chrome_divider(&self) -> Rgba {
        self.workspace_divider_color(self.tokens.ui.border, 0x66)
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
            opaque_alpha.min(0x26)
        } else {
            opaque_alpha
        };
        rgba((color << 8) | alpha)
    }

    pub(in crate::workspace) fn workspace_chrome_background(&self, color: u32) -> Rgba {
        self.workspace_sidebar_background(color)
    }

    pub(in crate::workspace) fn workspace_sidebar_background(&self, color: u32) -> Rgba {
        let glass = oxideterm_gpui_ui::in_app_frosted_glass_enabled();
        let alpha = if glass {
            oxideterm_gpui_ui::in_app_frosted_glass_opacity()
        } else {
            self.tokens.metrics.sidebar_vibrancy_alpha
        };
        sidebar_surface_background(
            color,
            self.window_background_preferences().is_some() || glass,
            alpha,
        )
    }

    pub(in crate::workspace) fn context_sidebar_content_background(&self, color: u32) -> Rgba {
        // The context sidebar frame owns the sole full-height tint. Nested AI
        // and Host Tools roots stay transparent so opacity cannot stack.
        context_sidebar_inner_surface_background(
            color,
            self.window_background_preferences().is_some()
                || oxideterm_gpui_ui::in_app_frosted_glass_enabled(),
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

pub(in crate::workspace) fn terminal_preference_overrides(
    options: ConnectionTerminalOptions,
    terminal_settings: &oxideterm_settings::TerminalSettings,
) -> TerminalUiPreferenceOverrides {
    let semantic_scheme_id = options.semantic_scheme.clone();
    let semantic_scheme = options.semantic_scheme.as_deref().and_then(|id| match id {
        "balanced" => Some(TerminalSemanticSchemeSource::new(
            oxideterm_settings::TerminalSemanticScheme::Balanced,
            None,
        )),
        "conservative" => Some(TerminalSemanticSchemeSource::new(
            oxideterm_settings::TerminalSemanticScheme::Conservative,
            None,
        )),
        custom_id => terminal_settings
            .custom_semantic_schemes
            .iter()
            .find(|scheme| scheme.id == custom_id)
            .map(|scheme| {
                TerminalSemanticSchemeSource::new(
                    oxideterm_settings::TerminalSemanticScheme::Balanced,
                    Some(scheme),
                )
            }),
    });
    let highlight_rule_set = options
        .highlight_rule_set
        .as_deref()
        .and_then(|id| terminal_settings.highlight_rule_set(id));
    let highlight_rule_set_id = highlight_rule_set.map(|rule_set| rule_set.id.clone());
    let highlight_rules =
        highlight_rule_set.map(|rule_set| terminal_highlight_rules(&rule_set.rules));
    TerminalUiPreferenceOverrides {
        terminal_encoding: options.encoding.map(terminal_encoding_from_connection),
        backspace_sequence: options
            .backspace_sequence
            .map(terminal_backspace_sequence_from_connection),
        delete_sequence: options
            .delete_sequence
            .map(terminal_delete_sequence_from_connection),
        semantic_scheme,
        semantic_scheme_id,
        highlight_rules,
        highlight_rule_set_id,
        semantic_shell: None,
        local_shell_id: None,
        session_log_available: match options.session_log_policy {
            ConnectionTerminalSessionLogPolicy::Disabled => Some(false),
            ConnectionTerminalSessionLogPolicy::Automatic
            | ConnectionTerminalSessionLogPolicy::Manual => Some(true),
            ConnectionTerminalSessionLogPolicy::Inherit => None,
        },
        session_log_automatic: match options.session_log_policy {
            ConnectionTerminalSessionLogPolicy::Disabled => Some(false),
            ConnectionTerminalSessionLogPolicy::Automatic => Some(true),
            ConnectionTerminalSessionLogPolicy::Manual => Some(false),
            ConnectionTerminalSessionLogPolicy::Inherit => None,
        },
        session_log_context: None,
        bell_policy: Some(match options.bell_policy {
            ConnectionTerminalBellPolicy::Inherit => TerminalBellPolicy::Inherit,
            ConnectionTerminalBellPolicy::Silent => TerminalBellPolicy::Silent,
            ConnectionTerminalBellPolicy::TabHighlight => TerminalBellPolicy::TabHighlight,
            ConnectionTerminalBellPolicy::SoftFlash => TerminalBellPolicy::SoftFlash,
            ConnectionTerminalBellPolicy::EdgeGlow => TerminalBellPolicy::EdgeGlow,
            ConnectionTerminalBellPolicy::CursorPulse => TerminalBellPolicy::CursorPulse,
            ConnectionTerminalBellPolicy::HeaderStrip => TerminalBellPolicy::HeaderStrip,
        }),
    }
}

pub(in crate::workspace) fn terminal_highlight_rules(
    rules: &[HighlightRule],
) -> Arc<[UiHighlightRule]> {
    Arc::from(
        rules
            .iter()
            .map(|rule| UiHighlightRule {
                id: rule.id.clone(),
                pattern: rule.pattern.clone(),
                is_regex: rule.is_regex,
                case_sensitive: rule.case_sensitive,
                foreground: rule.foreground.clone(),
                background: rule.background.clone(),
                render_mode: match rule.render_mode {
                    HighlightRuleRenderMode::Background => TerminalHighlightRenderMode::Background,
                    HighlightRuleRenderMode::Underline => TerminalHighlightRenderMode::Underline,
                    HighlightRuleRenderMode::Outline => TerminalHighlightRenderMode::Outline,
                },
                match_scope: match rule.match_scope {
                    HighlightRuleMatchScope::Match => TerminalHighlightMatchScope::Match,
                    HighlightRuleMatchScope::LogicalLine => {
                        TerminalHighlightMatchScope::LogicalLine
                    }
                },
                preserve_background: rule.preserve_background,
                enabled: rule.enabled,
                priority: rule.priority,
            })
            .collect::<Vec<_>>(),
    )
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
