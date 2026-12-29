use super::*;
use oxideterm_gpui_settings_view::desktop_edits::Destination;
use oxideterm_gpui_settings_view::surface::SettingsLayoutData;

impl WorkspaceApp {
    pub(in crate::workspace) fn open_settings_destination(
        &mut self,
        destination: Destination,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.finish_settings_slider_drag(cx);
        self.settings_workspace.update(cx, |state, cx| {
            state.navigate_to_destination(destination, cx)
        });
        self.close_settings_select();
        self.focused_settings_input = None;
        self.clear_ime_selection();
        self.sync_settings_section_list_state(cx);
        self.settings_workspace
            .read(cx)
            .scroll_to_destination(destination, || self.settings_dynamic_section_counts(cx));
        self.open_settings(window, cx);
    }
    pub(in crate::workspace) fn open_appearance_settings(
        &mut self,
        scheme: Option<bool>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_settings_destination(Destination::Appearance(scheme), window, cx);
    }

    pub(in crate::workspace) fn open_settings(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.onboarding_disclaimer_locked() {
            return;
        }
        self.open_settings_tab(window, cx);
    }

    pub(in crate::workspace) fn open_connection_importers_settings(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_settings_destination(Destination::Import, window, cx);
    }

    pub(in crate::workspace) fn open_knowledge_settings(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_settings_destination(Destination::Knowledge, window, cx);
    }

    pub(in crate::workspace) fn close_settings(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let close_active_settings_tab = self
            .active_content_tab(cx)
            .is_some_and(|tab| tab.kind == TabKind::Settings);
        self.active_surface = ActiveSurface::Terminal;
        self.clear_terminal_trigger_input_focus(cx);
        self.blur_highlight_input(
            oxideterm_gpui_settings_view::highlight_page::is_highlight_input,
            cx,
        );
        self.close_settings_select();
        self.settings_workspace.update(cx, |settings, cx| {
            settings.terminal_triggers.pane = None;
            settings.terminal_triggers.shell_confirmation_pending = false;
            settings.terminal_triggers.cancel_edit();
            settings.close_navigation_editor(cx);
            settings.dismiss_ssh_login_editor(cx);
            settings.totp_draft = None;
            settings.totp_error = None;
            settings.close_settings_search(true, cx);
        });
        self.focused_settings_input = None;
        self.finish_settings_slider_drag(cx);
        if close_active_settings_tab {
            if let Some(tab_id) = self.active_content_tab_id(cx) {
                self.close_tab_by_id(tab_id, window, cx);
            }
            return;
        }
        self.focus_active_pane(window, cx);
        cx.notify();
    }

    pub(super) fn refresh_settings_tab_services(
        &mut self,
        tab: SettingsTab,
        cx: &mut Context<Self>,
    ) {
        match tab {
            SettingsTab::General => {
                self.refresh_cli_companion_status(cx);
                #[cfg(not(target_os = "macos"))]
                self.refresh_launch_at_login_status(cx);
                self.refresh_portable_settings_snapshot(true, cx);
            }
            _ => {}
        }
    }

    pub(in crate::workspace) fn render_settings_surface(&self) -> AnyElement {
        self.settings_views.surface.clone().into_any_element()
    }

    pub(in crate::workspace) fn sync_settings_section_list_state(&self, cx: &App) {
        let state = self.settings_workspace.read(cx);
        let mut data = SettingsLayoutData::default();
        let counts = self.settings_counts_for_layout(&mut data, cx);
        state.section_list.sync(
            state.route_snapshot().active_tab,
            counts,
            &self.settings_section_list_signatures(counts, &mut data, cx),
        );
    }

    pub(in crate::workspace) fn settings_section_list_signatures(
        &self,
        counts: SettingsDynamicSectionCounts,
        data: &mut SettingsLayoutData,
        cx: &App,
    ) -> Vec<u64> {
        let state = self.settings_workspace.read(cx);
        let settings = self.settings_store.settings();
        let route = state.route_snapshot();
        if route.active_tab == SettingsTab::Ai
            && route.ai_page == oxideterm_settings_model::AiSettingsPage::Mcp
        {
            data.clients = self.public_mcp.clients().into();
            data.approvals = self.public_mcp.approvals().into();
        }
        oxideterm_gpui_settings_view::surface::SettingsSectionLayout {
            state,
            settings,
            connections: &self.connection_store,
            app_lock_configured: self.app_lock.configured,
            shell_count: self.local_shells.len(),
            mcp_clients: &data.clients,
            mcp_approvals: &data.approvals,
            mcp_credential_owner: self.public_mcp.credential_owner().map(|id| id.as_str()),
            mcp_startup_error: self.public_mcp.startup_error().is_some(),
        }
        .signatures(counts, |tab, section, hasher| {
            self.hash_runtime_settings_layout(tab, section, hasher, cx);
        })
    }

    fn hash_runtime_settings_layout(
        &self,
        tab: SettingsTab,
        section: Option<SettingsSectionId>,
        hasher: &mut DefaultHasher,
        cx: &App,
    ) {
        match tab {
            SettingsTab::Ai => {
                oxideterm_gpui_settings_view::ai::hash_section_layout(
                    section,
                    self.settings_workspace.read(cx),
                    self.settings_store.settings(),
                    self.settings_views.ai_providers.read(cx),
                    &self.ai.skills.read(),
                    hasher,
                );
            }
            SettingsTab::Knowledge => {
                let ai = self.knowledge_page(cx).read(cx);
                ai.knowledge_selected_collection_id().hash(hasher);
                ai.knowledge_document_page_index().hash(hasher);
                ai.knowledge_stats_cache_key().hash(hasher);
                ai.knowledge_embedding_config_expanded().hash(hasher);
                ai.knowledge_error().is_some().hash(hasher);
                // Counters repaint in place. Only a change in label width can reflow the toolbar.
                for progress in [
                    ai.knowledge_import_progress(),
                    ai.knowledge_embedding_progress(),
                    ai.knowledge_reindex_progress(),
                ] {
                    progress
                        .map(|(current, total)| (current.max(1).ilog10(), total))
                        .hash(hasher);
                }
            }
            SettingsTab::Keybindings => {
                for entry in &self
                    .plugin_entity
                    .read(cx)
                    .registry()
                    .contributions()
                    .runtime_keybindings
                {
                    entry.plugin_id.hash(hasher);
                    entry.normalized_keybinding.hash(hasher);
                    entry.label.hash(hasher);
                }
            }
            _ => {}
        }
    }

    pub(in crate::workspace) fn settings_dynamic_section_counts(
        &self,
        cx: &App,
    ) -> SettingsDynamicSectionCounts {
        self.settings_counts_for_layout(&mut SettingsLayoutData::default(), cx)
    }

    pub(super) fn settings_counts_for_layout(
        &self,
        data: &mut SettingsLayoutData,
        cx: &App,
    ) -> SettingsDynamicSectionCounts {
        let route = self.settings_workspace.read(cx).route_snapshot();
        if route.active_tab == SettingsTab::Knowledge {
            data.collections = self.settings_collections(cx);
        }
        SettingsDynamicSectionCounts {
            connections_page: route.connections_page,
            terminal_page: route.terminal_page,
            ai_page: route.ai_page,
            visible_keybinding_scope_count: self.visible_keybinding_scope_count(cx),
            knowledge_has_error: self.knowledge_page(cx).read(cx).knowledge_error().is_some(),
            knowledge_has_selected_collection: !data.collections.is_empty(),
        }
    }

    pub(in crate::workspace) fn visible_keybinding_scope_count(&self, cx: &App) -> usize {
        oxideterm_gpui_settings_view::keybinding_page::visible_scope_count(
            || self.keybinding_definitions(cx),
            self.settings_workspace.read(cx),
            |definition| self.keybinding_label(definition),
        )
    }

    pub(in crate::workspace) fn knowledge_has_selected_collection(&self, cx: &App) -> bool {
        !self.settings_collections(cx).is_empty()
    }

    fn settings_collections(&self, cx: &App) -> std::rc::Rc<[oxideterm_ai::RagCollectionResponse]> {
        self.knowledge_page(cx)
            .read(cx)
            .settings_collections()
            .unwrap_or_default()
    }

    pub(in crate::workspace) fn clear_settings_select_anchors(&mut self) {
        self.select_anchors
            .retain(|id, _| matches!(id, SelectAnchorId::NewConnectionGroup));
    }

    pub(in crate::workspace) fn pause_settings_caret_blink_during_scroll(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        if self.focused_settings_input.is_none() {
            return;
        }
        // Browser caret blinking is compositor-local. Native blinking repaints
        // the workspace, so keep the caret visible while a settings scroll is
        // active and let blinking resume shortly after inertial scrolling stops.
        let pause_until = Instant::now() + Duration::from_millis(SETTINGS_SCROLL_CARET_PAUSE_MS);
        self.workspace_input.update(cx, |input, cx| {
            input.pause_settings_caret_until(pause_until, cx);
        });
    }

    pub(in crate::workspace) fn edit_settings(
        &mut self,
        edit: impl FnOnce(&mut PersistedSettings),
        cx: &mut Context<Self>,
    ) {
        if self.settings_workspace.read(cx).slider_baseline.is_some() {
            self.finish_settings_slider_drag(cx);
        }
        let previous = self.settings_store.snapshot();
        edit(self.settings_store.settings_mut());
        self.commit_settings_edit(previous, false, cx);
    }

    pub(super) fn commit_settings_edit(
        &mut self,
        previous_settings: std::sync::Arc<PersistedSettings>,
        previewed: bool,
        cx: &mut Context<Self>,
    ) {
        let providers_changed =
            previous_settings.ai.providers != self.settings_store.settings().ai.providers;
        if self.settings_store.save_current().is_err() {
            if previewed {
                let preview = self.settings_store.snapshot();
                // A window geometry save may have occurred independently during a drag.
                let previous = std::sync::Arc::unwrap_or_clone(previous_settings);
                let current = self.settings_store.settings_mut();
                current.terminal = previous.terminal;
                current.appearance = previous.appearance;
                let restored = self.settings_store.snapshot();
                self.apply_loaded_settings_to_runtime(&preview, &restored, cx);
                cx.refresh_windows();
            } else {
                *self.settings_store.settings_mut() =
                    std::sync::Arc::unwrap_or_clone(previous_settings);
            }
            let message = if providers_changed {
                self.i18n.t("settings_view.ai.provider_save_failed")
            } else {
                self.i18n.t("settings_view.save_failed")
            };
            self.send_settings_notice(message, TerminalNoticeVariant::Error, cx);
            cx.notify();
            return;
        }
        let settings = self.settings_store.snapshot();
        if providers_changed {
            let retired =
                oxideterm_ai::provider_proxy::retired_passwords(&previous_settings, &settings);
            if !retired.is_empty() {
                cx.background_executor()
                    .spawn(async move {
                        for (id, config) in retired {
                            if oxideterm_ai::provider_proxy::delete_password(&id, &config).is_err()
                            {
                                tracing::warn!("failed to remove retired AI proxy credential");
                            }
                        }
                    })
                    .detach();
            }
        }
        self.apply_loaded_settings_to_runtime(&previous_settings, &settings, cx);
        self.settings_workspace
            .update(cx, |state, _| state.acknowledge_external_store_state());
        self.refresh_ai_settings_views(&previous_settings, &settings, cx);
        self.emit_native_plugin_settings_events(&previous_settings, &settings, cx);
        if previous_settings.general.language != settings.general.language {
            self.sync_tab_titles(cx);
        }
        self.notify_onboarding_view(cx);
        cx.notify();
    }

    pub(in crate::workspace) fn reload_after_external_sync(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        self.reload_watched_stores(
            oxideterm_gpui_settings_view::entity::ExternalStoreChange {
                settings: true,
                connections: true,
            },
            cx,
        )?;
        self.settings_workspace.update(cx, |settings, _cx| {
            settings.acknowledge_external_store_state()
        });
        Ok(())
    }

    pub(super) fn reload_watched_stores(
        &mut self,
        change: oxideterm_gpui_settings_view::entity::ExternalStoreChange,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let previous_settings = self.settings_store.snapshot();
        let next_settings = change
            .settings
            .then(|| {
                SettingsStore::load_from_path(self.settings_store.path().to_path_buf()).map_err(
                    |error| format!("Failed to reload settings after external sync: {error}"),
                )
            })
            .transpose()?;
        let next_connections = change
            .connections
            .then(|| {
                self.connection_store
                    .reload_after_external_change()
                    .map_err(|error| {
                        format!("Failed to reload connections after external sync: {error}")
                    })
            })
            .transpose()?;
        if let Some(next_settings) = next_settings {
            // An external replacement owns the new preferences. Never write a stale
            // preview over it when the pointer is released.
            self.settings_workspace.update(cx, |state, _| {
                if state.slider_baseline.take().is_some() || state.slider_drag().is_some() {
                    state.set_slider_drag(None);
                }
            });
            self.settings_store = next_settings;
        }
        if let Some(next_connections) = next_connections {
            self.connection_store = next_connections;
            self.sync_saved_ssh_tools(cx);
        }
        let settings = self.settings_store.snapshot();
        if !change.connections && settings == previous_settings {
            return Ok(());
        }
        self.sync_ssh_config_sync_service();
        self.reconcile_discovery_sources(cx);
        // External sync mutates persisted stores outside the GPUI controls.
        // Re-apply the same runtime side effects used by edit_settings instead
        // of relying on stale in-memory settings or browser-style stores.
        if change.connections && previous_settings.network == settings.network {
            // A peer may have rotated a shared password in the same keychain slot.
            oxideterm_network_proxy::install_application_proxy_policy_from_settings(
                &settings,
                &self.connection_store,
            );
            oxideterm_ai::provider_proxy::configure(&settings, &self.connection_store);
        }
        self.apply_settings_changes(&previous_settings, &settings, change.connections, cx);
        self.refresh_ai_settings_views(&previous_settings, &settings, cx);
        self.refresh_ai_skill_registry(cx);
        self.emit_native_plugin_settings_events(&previous_settings, &settings, cx);
        self.queue_cloud_sync_dirty_refresh(cx);
        self.sync_tab_titles(cx);
        if previous_settings.appearance.window_opacity != settings.appearance.window_opacity
            || previous_settings.appearance.use_system_titlebar
                != settings.appearance.use_system_titlebar
            || previous_settings.appearance.show_window_titlebar
                != settings.appearance.show_window_titlebar
        {
            // Detached native windows are separate render roots and need an
            // explicit refresh when CLI or cloud sync changes shared chrome.
            cx.refresh_windows();
        }
        cx.notify();
        Ok(())
    }

    fn refresh_ai_settings_views(
        &self,
        previous: &PersistedSettings,
        settings: &PersistedSettings,
        cx: &mut Context<Self>,
    ) {
        if previous.ai.providers != settings.ai.providers {
            // The provider card can be the origin of this edit and is already borrowed.
            App::notify(cx, self.settings_views.ai_providers.entity_id());
        }
        if settings.ai != previous.ai {
            self.settings_workspace.update(cx, |_, cx| cx.notify());
            self.settings_views.ai_mcp.update(cx, |_, cx| cx.notify());
        }
    }
}
