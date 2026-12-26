use super::*;
use oxideterm_gpui_settings_view::{
    appearance_page::AppearancePageData,
    components::SettingsControls,
    knowledge_page::KnowledgeSection,
    mcp_page::McpSettingsFrame,
    surface::{
        KnowledgePageData, McpTargetLabel, PreparedSettingsPage, SettingsDocumentText,
        SettingsLayoutData, SettingsPageAction, SettingsPageWindowAction, SettingsSurfaceBindings,
        SettingsSurfaceHost, SettingsSurfaceRequest, TriggerPageRuntime,
    },
};

impl WorkspaceApp {
    fn legacy_vault_targets(
        &self,
        cx: &App,
    ) -> Result<
        Vec<oxideterm_secret_store::LegacyVaultTarget>,
        oxideterm_secret_store::vault::VaultError,
    > {
        use oxideterm_secret_store::vault::VaultError;
        let settings = self.settings_store.settings();
        let global_proxy_id =
            settings
                .network
                .upstream_proxy
                .as_ref()
                .and_then(|p| match &p.auth {
                    oxideterm_settings::SettingsUpstreamProxyAuth::Password {
                        keychain_id, ..
                    } => keychain_id.as_deref(),
                    _ => None,
                });
        let mut targets = self.connection_store.legacy_vault_targets(global_proxy_id);
        let ai = self.ai.state.read(cx).key_store();
        targets.extend(
            oxideterm_ai::provider_views(&settings.ai.providers)
                .iter()
                .map(|p| ai.legacy_vault_target(&p.id)),
        );
        for source in &settings.discovery_sources {
            for binding in source.deletion_bindings() {
                let plugin = source
                    .plugin_id
                    .as_deref()
                    .ok_or(VaultError::InvalidOperation("missing discovery provider"))?;
                let id = crate::workspace::discovery::discovery_secret_account(plugin, &binding)
                    .map_err(|_| {
                        VaultError::InvalidOperation("invalid discovery credential reference")
                    })?;
                targets.push(ai.legacy_vault_target(&id));
            }
        }
        targets.push(oxideterm_app_lock::AppLockStore::new().legacy_vault_target());
        let cloud = self.cloud_sync.read(cx).controller.store.state();
        targets.extend(
            oxideterm_cloud_sync::secrets::CloudSyncKeychainSecretProvider::new(
                cloud.secret_hints.clone(),
            )
            .legacy_vault_targets(cloud.settings.sync_password_ref.as_deref()),
        );
        Ok(targets)
    }

    pub(in crate::workspace) fn handle_vault_settings_request(
        &mut self,
        request: oxideterm_gpui_settings_view::entity::VaultSettingsRequest,
        cx: &mut Context<Self>,
    ) {
        self.ime_marked_text = None;
        self.clear_ime_selection();
        self.clear_standard_confirm_focus();
        let delay = oxideterm_gpui_ui::motion::duration(
            &self.tokens,
            oxideterm_gpui_ui::motion::MotionDuration::Overlay,
        );
        let runtime = self.forwarding_runtime.clone();
        self.settings_workspace.update(cx, |settings, cx| {
            settings.handle_vault_request(
                request,
                runtime,
                delay,
                |cx| self.legacy_vault_targets(cx),
                &self.i18n,
                cx,
            )
        });
    }

    pub(in crate::workspace) fn settings_surface_bindings(
        cx: &Context<Self>,
    ) -> SettingsSurfaceBindings {
        SettingsSurfaceBindings::for_host(cx.entity().downgrade())
    }
}

impl SettingsSurfaceHost for WorkspaceApp {
    fn ai_mcp(&self) -> Entity<oxideterm_gpui_settings_view::ai::mcp::AiMcpSettingsView> {
        self.settings_views.ai_mcp.clone()
    }
    fn ai_providers(
        &self,
    ) -> Entity<oxideterm_gpui_settings_view::ai::providers::AiProviderSettingsView> {
        self.settings_views.ai_providers.clone()
    }
    fn ai_skills(&self) -> oxideterm_gpui_settings_view::ai::AiSkillData {
        let registry = self.ai.skills.read();
        oxideterm_gpui_settings_view::ai::AiSkillData {
            records: registry.records().cloned().collect(),
            diagnostics: registry.diagnostics().to_vec(),
        }
    }
    fn settings_state(&self) -> &Entity<SettingsWorkspaceEntity> {
        &self.settings_workspace
    }
    fn controls(&self, owner: Entity<Self>, cx: &App) -> SettingsControls<'_> {
        self.settings_controls_for(owner, cx)
    }
    fn document_text(&self, owner: Entity<Self>, cx: &App) -> SettingsDocumentText {
        self.settings_document_text(owner, cx)
    }
    fn scroll_handle(&self, key: &str) -> ScrollHandle {
        self.selectable_text_scroll_handle(key)
    }
    fn connections(&self) -> &ConnectionStore {
        &self.connection_store
    }
    fn settings_path(&self) -> &Path {
        self.settings_store.path()
    }
    fn footer_focus(&self) -> Option<ConfirmDialogAction> {
        self.standard_confirm_focus()
    }
    fn layout(
        &self,
        data: &mut SettingsLayoutData,
        cx: &App,
    ) -> (SettingsDynamicSectionCounts, Vec<u64>, Rgba) {
        let counts = self.settings_counts_for_layout(data, cx);
        (
            counts,
            self.settings_section_list_signatures(counts, data, cx),
            self.workspace_chrome_divider(),
        )
    }
    fn data_directory(&self) -> oxideterm_settings::DataDirectoryInfo {
        self.settings_data_directory_info()
    }
    fn history_failed(&self) -> bool {
        self.terminal_history_store.failed()
    }
    fn components(&self) -> oxideterm_gpui_settings_view::components::SettingsComponents<'_> {
        self.settings_components()
    }
    fn local_shells(&self) -> Vec<ShellInfo> {
        self.effective_local_shells_for_settings(self.settings_store.settings())
    }
    fn focused_input(&self) -> Option<(SettingsInput, &str)> {
        self.focused_settings_input
            .map(|input| (input, self.settings_input_draft.as_str()))
    }
    fn app_lock(&self) -> (bool, bool, Option<String>) {
        self.settings_app_lock_state()
    }
    fn appearance(&self, cx: &App) -> AppearancePageData {
        self.appearance_page_data(cx)
    }
    fn background_is_bundled(&self) -> Rc<dyn Fn(&Path) -> bool> {
        let path = self.settings_store.path().to_path_buf();
        Rc::new(move |candidate| is_bundled_workspace_background(&path, candidate))
    }
    fn remote_shell(&self, cx: &App) -> (Option<String>, RemoteShellIntegrationCardSnapshot) {
        let node = self.active_ssh_node_id.as_ref();
        (
            node.and_then(|node| self.ssh_nodes.get(node))
                .map(|node| node.title.clone()),
            self.workspace_runtime
                .read(cx)
                .remote_shell_integration_card_snapshot(node),
        )
    }
    fn triggers(&self, owner: gpui::WeakEntity<Self>) -> TriggerPageRuntime<'_> {
        TriggerPageRuntime {
            store: &self.connection_store,
            pane_exists: Rc::new({
                let host = self.tab_host.clone();
                move |pane, cx| host.read(cx).panes().contains_key(&pane)
            }),
            applies: Rc::new({
                let weak = owner.clone();
                move |pane, trigger, cx| {
                    weak.upgrade().is_some_and(|app| {
                        app.read(cx)
                            .terminal_trigger_applies_to_pane(pane, trigger, cx)
                    })
                }
            }),
            enabled: Rc::new({
                let weak = owner;
                move |pane, trigger, cx| {
                    weak.upgrade().is_some_and(|app| {
                        app.read(cx)
                            .terminal_trigger_effective_enabled_for_pane(pane, trigger, cx)
                    })
                }
            }),
            command_label: Rc::new({
                let terminal = self.terminal.clone();
                move |id, cx| {
                    terminal
                        .read(cx)
                        .quick_commands
                        .store
                        .commands
                        .iter()
                        .find(|command| command.id == id)
                        .map(|command| command.name.clone())
                }
            }),
        }
    }
    fn public_mcp(
        &self,
        owner: gpui::WeakEntity<Self>,
        prepared: Option<PreparedSettingsPage>,
    ) -> (McpSettingsFrame<'_>, McpTargetLabel) {
        let (clients, approvals) = match prepared {
            Some(PreparedSettingsPage::Mcp(clients, approvals)) => (clients, approvals),
            // The independent client editor only needs the latest clients.
            _ => (self.public_mcp.clients().into(), Rc::default()),
        };
        (
            oxideterm_gpui_settings_view::mcp_page::McpSettingsFrame {
                endpoint: self.public_mcp.endpoint_url(),
                startup_error: self.public_mcp.startup_error(),
                clients,
                approvals,
                port_draft: self.public_mcp.port_draft(),
                credential_ready: self.public_mcp.revealed_credential().is_some(),
            },
            Rc::new({
                let weak = owner;
                move |client, target, cx| {
                    weak.upgrade()
                        .map(|owner| owner.read(cx).public_mcp_target_label(client, target, cx))
                        .unwrap_or_else(|| target.to_owned())
                }
            }),
        )
    }
    fn knowledge<'a>(
        &'a self,
        owner: gpui::WeakEntity<Self>,
        cx: &'a App,
    ) -> KnowledgePageData<'a> {
        self.knowledge_settings_page_data(owner, cx)
    }
    fn knowledge_available(&self, cx: &App) -> bool {
        self.knowledge_has_selected_collection(cx)
    }
    fn remote_agent_installed(&self, _cx: &App) -> bool {
        oxideterm_ide_fs::has_plugin_remote_agents()
    }
    fn terminal_font(
        &self,
        cx: &App,
    ) -> oxideterm_gpui_settings_view::components::TerminalPreviewFont {
        oxideterm_gpui_settings_view::components::TerminalPreviewFont::resolve(
            self.settings_store.settings(),
            cx,
        )
    }
    #[cfg(target_os = "windows")]
    fn prepare_local_shells(&mut self, cx: &mut Context<Self>) {
        self.ensure_wsl_shells(cx);
    }
    fn prepare_portable(&mut self, cx: &mut Context<Self>) {
        self.ensure_portable_settings_snapshot(cx);
    }
    fn prepare_knowledge(
        &mut self,
        data: &SettingsLayoutData,
        section: SettingsSectionId,
        cx: &mut Context<Self>,
    ) -> KnowledgeSection {
        self.prepare_knowledge_settings(section, &data.collections, cx)
    }
    fn active_theme_preview(&self, cx: &App) -> Option<String> {
        self.settings_views
            .theme_picker
            .read(cx)
            .preview()
            .map(str::to_owned)
    }
    fn keybinding_note(&mut self, note: String, color: u32, cx: &mut Context<Self>) -> AnyElement {
        self.render_selectable_text_scoped(
            "settings-keybindings-note",
            "keybindings",
            note,
            color,
            cx,
        )
    }
    fn on_scroll(&mut self, cx: &mut Context<Self>) {
        self.pause_settings_caret_blink_during_scroll(cx);
        if self.open_settings_select.is_some() {
            self.close_settings_select();
            self.clear_settings_select_anchors();
            cx.notify();
        }
    }
    fn page_action(&mut self, action: SettingsPageAction<'_>, cx: &mut Context<Self>) {
        match action {
            SettingsPageAction::AiSkills(request) => {
                use oxideterm_gpui_settings_view::ai::AiSkillAction;
                if let AiSkillAction::EditAndRefresh(edit) = request {
                    self.edit_settings(edit, cx);
                }
                self.refresh_ai_skill_registry(cx);
                self.settings_views.surface.update(cx, |_, cx| cx.notify());
            }
            SettingsPageAction::Connection(request) => {
                self.handle_connection_page_request(request, cx)
            }
            SettingsPageAction::Credential(request) => self.handle_credential_request(request, cx),
            SettingsPageAction::Proxy(request) => self.handle_proxy_request(request, cx),
            SettingsPageAction::Help(request) => self.handle_help_request(request, cx),
            SettingsPageAction::Appearance(request) => self.handle_appearance_request(request, cx),
            SettingsPageAction::EditBackground(edit) => self.edit_background_style(edit, cx),
            SettingsPageAction::Keybindings(request) => self.handle_keybinding_request(request, cx),
            SettingsPageAction::Portable(request) => {
                self.handle_portable_settings_action(request, cx)
            }
            SettingsPageAction::Vault(request) => self.handle_vault_settings_request(request, cx),
            SettingsPageAction::RemoteShell(request) => {
                self.handle_remote_shell_request(request, cx)
            }
            SettingsPageAction::Mcp(request) => self.handle_mcp_settings_request(request, cx),
            SettingsPageAction::ToggleFocusHandoff(name) => {
                self.toggle_focus_handoff_command(name, cx)
            }
            SettingsPageAction::OpenKnownHostsFile(path) => {
                if let Ok(url) = url::Url::from_file_path(path) {
                    cx.open_url(url.as_str());
                }
            }
        }
    }
    fn window_action(
        &mut self,
        action: SettingsPageWindowAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            SettingsPageWindowAction::General(request) => {
                self.handle_general_settings_request(request, window, cx)
            }
            SettingsPageWindowAction::Highlight(request) => {
                self.handle_highlight_request(request, window, cx)
            }
            SettingsPageWindowAction::Knowledge(request, pos) => {
                self.handle_knowledge_settings_request(request, pos, window, cx)
            }
            SettingsPageWindowAction::Background(request) => {
                self.handle_background_request(request, window, cx)
            }
            SettingsPageWindowAction::AppLock(dialog) => {
                self.open_app_lock_dialog(dialog, false, window, cx)
            }
            SettingsPageWindowAction::Trigger(request) => {
                self.handle_terminal_trigger_request(request, window, cx)
            }
            SettingsPageWindowAction::LocalTerminal(request) => {
                self.handle_local_terminal_settings_request(request, window, cx)
            }
        }
    }
    fn surface_request(
        &mut self,
        request: SettingsSurfaceRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match request {
            SettingsSurfaceRequest::ToggleSearch => self.toggle_settings_search(window, cx),
            SettingsSurfaceRequest::ClearSearch => {
                self.settings_workspace
                    .update(cx, |settings, cx| settings.clear_settings_search_query(cx));
                self.clear_ime_selection();
                self.show_active_input_caret(cx);
            }
            SettingsSurfaceRequest::SearchResult(result) => {
                self.activate_settings_search_result(result, cx)
            }
            SettingsSurfaceRequest::OpenNavigationEditor => {
                self.open_settings_navigation_editor(cx)
            }
            SettingsSurfaceRequest::SelectedTab(tab) => {
                let had_select = self.open_settings_select.is_some();
                self.close_settings_select();
                self.focused_settings_input = None;
                self.finish_settings_slider_drag(cx);
                self.clear_ime_selection();
                self.refresh_settings_tab_services(tab, cx);
                if had_select {
                    cx.notify();
                }
            }
            SettingsSurfaceRequest::Tooltip(text, Some(position)) => {
                self.queue_workspace_tooltip(
                    text.clone(),
                    text,
                    f32::from(position.x) + 12.0,
                    f32::from(position.y) + 16.0,
                    cx,
                );
            }
            SettingsSurfaceRequest::Tooltip(text, None) => self.clear_workspace_tooltip(&text, cx),
        }
    }
}
