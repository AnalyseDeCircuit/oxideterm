mod operations;
use super::*;
pub(super) use oxideterm_gpui_plugins::plugin_manager::NativePluginManagerTab;
use oxideterm_gpui_plugins::plugin_manager::{
    ManagerStyle, NativePluginInstallRequest, NativePluginInstallTarget,
    NativePluginManagerOperationStatus, NativePluginManagerState, NativePluginMarketplaceLoadState,
    view::{ManagerControl, ManagerFrame, ManagerHost, ManagerRequest, ManagerTooltip},
};
pub(in crate::workspace) use oxideterm_gpui_settings_view::plugin_manager::PLUGIN_MANAGER_TABBED_CONTENT_SECTION_INDEX;
use oxideterm_gpui_settings_view::plugin_manager::{
    parse_plugin_page_size, tab_index as native_plugin_manager_tab_index,
};
use oxideterm_gpui_ui::text_input::{TextInputContentAlign, TextInputView};
use std::process::Command;
#[cfg(windows)]
const PLUGIN_MANAGER_EXTERNAL_BRIDGE_CREATE_NO_WINDOW: u32 = 0x08000000;

impl WorkspaceApp {
    pub(in crate::workspace) fn plugin_manager_state<'a>(
        &self,
        cx: &'a App,
    ) -> &'a NativePluginManagerState {
        // The workspace reads manager presentation data without mirroring its
        // business state outside the plugin Entity.
        self.plugin_entity.read(cx).manager_state()
    }

    pub(in crate::workspace) fn update_plugin_manager_state<R>(
        &self,
        cx: &mut Context<Self>,
        update: impl FnOnce(&mut NativePluginManagerState) -> R,
    ) -> R {
        self.plugin_entity
            .update(cx, |plugins, _| plugins.manager_state_mut().update(update))
    }
    pub(super) fn open_plugin_manager_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.bootstrap_native_plugin_runtime(cx);
        let tab_id = if let Some(tab) = self
            .tabs(cx)
            .iter()
            .find(|tab| tab.kind == TabKind::PluginManager)
        {
            tab.id
        } else {
            let tab_id = self.alloc_tab_id(cx);
            self.insert_tab(
                Tab {
                    id: tab_id,
                    kind: TabKind::PluginManager,
                    title: self.i18n.t("plugin.manager_title"),
                    title_source: TabTitleSource::I18nKey("plugin.manager_title"),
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
        self.active_surface = ActiveSurface::Terminal;
        self.needs_active_pane_focus = false;
        window.focus(&self.focus_handle, cx);
        self.reveal_active_tab(window, cx);
        self.persist_sidebar_settings(cx);
        cx.notify();
    }

    pub(in crate::workspace) fn open_background_plugin_marketplace(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_plugin_manager_tab(window, cx);
        let tab_changed = self.update_plugin_manager_state(cx, |manager| {
            let changed = manager.active_tab != NativePluginManagerTab::Marketplace;
            manager.previous_tab = manager.active_tab;
            manager.active_tab = NativePluginManagerTab::Marketplace;
            manager.marketplace_tag = Some("backgrounds".into());
            manager.marketplace_search_draft.clear();
            manager.marketplace_updates_only = false;
            manager.pagination[1].page = 0;
            manager.section_list_state.splice(
                PLUGIN_MANAGER_TABBED_CONTENT_SECTION_INDEX
                    ..PLUGIN_MANAGER_TABBED_CONTENT_SECTION_INDEX + 1,
                1,
            );
            changed
        });
        if tab_changed {
            self.begin_user_segmented_control_transition(
                selection_motion::PLUGIN_MANAGER_SWITCHER_ID,
                native_plugin_manager_tab_index(NativePluginManagerTab::Marketplace),
                cx,
            );
        }
        self.start_native_plugin_marketplace_load(cx);
        cx.notify();
    }

    pub(super) fn open_language_plugin(
        &mut self,
        plugin_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(
            self.file_manager.read(cx).dialog,
            Some(super::file_manager::FileManagerDialog::Preview { .. })
        ) {
            self.close_file_manager_dialog(cx);
        }
        self.open_required_plugin(plugin_id, window, cx);
    }

    pub(super) fn open_remote_desktop_plugin(
        &mut self,
        protocol: oxideterm_remote_desktop::RemoteDesktopProtocol,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let plugin_id = self
            .plugin_entity
            .read(cx)
            .installed_remote_desktop_plugin_id(protocol)
            .map(str::to_owned)
            .unwrap_or_else(|| format!("com.oxideterm.remote-desktop.{}", protocol.provider_id()));
        self.open_required_plugin(&plugin_id, window, cx);
    }

    pub(in crate::workspace) fn open_required_plugin(
        &mut self,
        plugin_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let installed = self
            .plugin_entity
            .read(cx)
            .registry()
            .plugins()
            .iter()
            .position(|plugin| plugin.manifest.id == plugin_id);
        let category = self
            .plugin_entity
            .read(cx)
            .registry()
            .catalog_tags(plugin_id)
            .first()
            .cloned();
        self.open_plugin_manager_tab(window, cx);
        self.update_plugin_manager_state(cx, |manager| {
            manager.previous_tab = manager.active_tab;
            manager.active_tab = if installed.is_some() {
                NativePluginManagerTab::Installed
            } else {
                NativePluginManagerTab::Marketplace
            };
            manager.marketplace_search_draft = plugin_id.into();
            manager.marketplace_tag = category;
            manager.marketplace_updates_only = false;
            manager.pagination[1].page = 0;
            if let Some(index) = installed {
                manager.installed_tag = None;
                manager.pagination[0].page = index / manager.pagination[0].page_size;
                manager.expanded_plugin_ids.insert(plugin_id.into());
            }
            manager.section_list_state.splice(
                PLUGIN_MANAGER_TABBED_CONTENT_SECTION_INDEX
                    ..PLUGIN_MANAGER_TABBED_CONTENT_SECTION_INDEX + 1,
                1,
            );
        });
        if installed.is_none() {
            self.start_native_plugin_marketplace_load(cx);
        }
        cx.notify();
    }

    pub(in crate::workspace) fn plugin_requirement_message(
        &self,
        plugin_id: &str,
        plugin_name: &str,
        cx: &App,
    ) -> String {
        let installed = self
            .plugin_entity
            .read(cx)
            .registry()
            .plugins()
            .iter()
            .any(|plugin| plugin.manifest.id == plugin_id);
        self.i18n
            .t(if installed {
                "plugin.enable_required"
            } else {
                "plugin.install_required"
            })
            .replace(
                "{{name}}",
                if plugin_name.trim().is_empty() {
                    plugin_id
                } else {
                    plugin_name
                },
            )
    }

    pub(in crate::workspace) fn show_required_plugin_notice(
        &self,
        plugin_id: &str,
        plugin_name: &str,
        cx: &mut Context<Self>,
    ) {
        let installed = self
            .plugin_entity
            .read(cx)
            .registry()
            .plugins()
            .iter()
            .any(|plugin| plugin.manifest.id == plugin_id);
        self.apply_workspace_overlay_intent(
            WorkspaceOverlayIntent::PluginRequired {
                notice: TerminalNotice {
                    title: self.plugin_requirement_message(plugin_id, plugin_name, cx),
                    description: None,
                    status_text: None,
                    progress: None,
                    variant: TerminalNoticeVariant::Warning,
                },
                plugin_id: plugin_id.into(),
                label: self.i18n.t(if installed {
                    "remote_desktop.manage_plugin"
                } else {
                    "plugin.tab_marketplace"
                }),
                workspace: cx.entity().downgrade(),
            },
            cx,
        );
    }

    pub(super) fn render_plugin_manager_surface(&mut self, cx: &mut Context<Self>) -> AnyElement {
        self.bootstrap_native_plugin_runtime(cx);
        let has_background = self.background_surface_active("plugin_manager");
        let active_tab = self.plugin_manager_state(cx).active_tab;
        let frame = ManagerFrame {
            tokens: self.tokens,
            i18n: self.i18n.clone(),
            has_background,
            sort: self.settings_store.settings().plugin_marketplace_sort,
            mono_font: settings_mono_font_family(self.settings_store.settings()),
            transition: self.segmented_control_user_transition_active(
                selection_motion::PLUGIN_MANAGER_SWITCHER_ID,
                native_plugin_manager_tab_index(active_tab),
            ),
        };
        self.plugin_views.manager(
            &self.plugin_entity,
            frame,
            WorkspaceManagerHost(cx.weak_entity()),
            cx,
        )
    }
    fn manager_style(&self) -> ManagerStyle<'_> {
        ManagerStyle {
            tokens: self.tokens,
            i18n: &self.i18n,
        }
    }
    pub(super) fn render_plugin_sidebar_placeholder(&self) -> AnyElement {
        self.manager_style().render_plugin_sidebar_placeholder()
    }

    pub(in crate::workspace) fn set_plugin_marketplace_sort(
        &mut self,
        sort: oxideterm_settings::PluginMarketplaceSort,
        cx: &mut Context<Self>,
    ) {
        self.edit_settings(|settings| settings.plugin_marketplace_sort = sort, cx);
        self.change_plugin_page(NativePluginManagerTab::Marketplace, 0, None, cx);
    }

    pub(in crate::workspace) fn open_mosh_plugin(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_required_plugin("com.oxideterm.terminal.mosh", window, cx);
    }

    pub(in crate::workspace) fn open_et_plugin(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_required_plugin("com.oxideterm.terminal.et", window, cx);
    }

    pub(in crate::workspace) fn open_x11_plugin(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_required_plugin(plugin_host::NativePluginRegistry::VCXSRV_ID, window, cx);
    }

    pub(in crate::workspace) fn open_acp_plugin_manager(
        &mut self,
        add_custom: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if add_custom {
            self.edit_settings(oxideterm_settings_model::ai_add_acp_agent, cx);
            self.settings_workspace.update(cx, |state, cx| {
                state.ai_acp_expanded = true;
                cx.notify();
            });
        }
        self.open_plugin_manager_tab(window, cx);
        self.update_plugin_manager_state(cx, |manager| {
            manager.previous_tab = manager.active_tab;
            manager.active_tab = NativePluginManagerTab::Installed;
            manager.installed_tag = Some("acp".into());
            manager.pagination[0].page = 0;
            manager.section_list_state.splice(
                PLUGIN_MANAGER_TABBED_CONTENT_SECTION_INDEX
                    ..PLUGIN_MANAGER_TABBED_CONTENT_SECTION_INDEX + 1,
                1,
            );
        });
        cx.notify();
    }

    fn change_plugin_page(
        &self,
        tab: NativePluginManagerTab,
        page: usize,
        page_size: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        self.update_plugin_manager_state(cx, |manager| {
            manager.change_page(tab, page, page_size);
        });
        cx.notify();
    }

    pub(in crate::workspace) fn plugin_page_size(
        &self,
        tab: NativePluginManagerTab,
        cx: &Context<Self>,
    ) -> usize {
        self.plugin_manager_state(cx).pagination[native_plugin_manager_tab_index(tab)].page_size
    }

    pub(in crate::workspace) fn commit_plugin_page_size(&mut self, cx: &mut Context<Self>) {
        let tab = match self.focused_settings_input {
            Some(SettingsInput::NativePluginInstalledPageSize) => NativePluginManagerTab::Installed,
            Some(SettingsInput::NativePluginMarketplacePageSize) => {
                NativePluginManagerTab::Marketplace
            }
            _ => return,
        };
        if let Some(size) = parse_plugin_page_size(&self.settings_input_draft) {
            self.focused_settings_input = None;
            self.settings_input_draft.clear();
            self.clear_ime_selection();
            self.change_plugin_page(tab, 0, Some(size), cx);
        }
        cx.notify();
    }

    pub(in crate::workspace) fn plugin_page_number(
        &self,
        tab: NativePluginManagerTab,
        cx: &Context<Self>,
    ) -> usize {
        self.plugin_manager_state(cx).pagination[native_plugin_manager_tab_index(tab)].page + 1
    }

    pub(in crate::workspace) fn commit_plugin_page_jump(&mut self, cx: &mut Context<Self>) {
        let tab = match self.focused_settings_input {
            Some(SettingsInput::NativePluginInstalledPageJump) => NativePluginManagerTab::Installed,
            Some(SettingsInput::NativePluginMarketplacePageJump) => {
                NativePluginManagerTab::Marketplace
            }
            _ => return,
        };
        let pagination =
            self.plugin_manager_state(cx).pagination[native_plugin_manager_tab_index(tab)];
        if let Some(page) = pagination.jump_target(&self.settings_input_draft) {
            self.focused_settings_input = None;
            self.settings_input_draft.clear();
            self.clear_ime_selection();
            self.change_plugin_page(tab, page, None, cx);
        }
        cx.notify();
    }

    fn render_native_plugin_manager_text_input(
        &self,
        input: SettingsInput,
        placeholder: String,
        leading_padding: Option<f32>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let focused = self.focused_settings_input == Some(input);
        let display_value = if focused {
            self.settings_input_draft.clone()
        } else {
            self.current_settings_input_value(input, cx)
        };
        let target = WorkspaceImeTarget::Settings(input);
        // These fields are not persisted settings, but routing them through the
        // shared settings IME path keeps Plugin Manager text behavior consistent
        // with the other native form fields.
        self.text_input_with_workspace_ime(
            target,
            self.workspace_text_input_with_align(
                target,
                TextInputView {
                    value: &display_value,
                    placeholder,
                    focused,
                    caret_visible: self.input_caret.visible(),
                    secret: false,
                    selected_all: false,
                    selected_range: self.ime_selected_range_for_target(target, cx),
                    marked_text: self.marked_text_for_target(target, cx),
                },
                TextInputContentAlign::Start,
            )
            .w_full()
            .min_w(px(0.0))
            .when_some(leading_padding, |input, padding| input.pl(px(padding))),
            move |this, cx| {
                let current = this.current_settings_input_value(input, cx);
                this.focus_settings_input(input, current, cx);
            },
            cx,
        )
        .into_any_element()
    }
}

struct WorkspaceManagerHost(gpui::WeakEntity<WorkspaceApp>);

impl ManagerHost for WorkspaceManagerHost {
    fn offline(&self, cx: &App) -> bool {
        self.0
            .upgrade()
            .is_none_or(|owner| owner.read(cx).is_offline_mode())
    }
    fn page_draft<'a>(&self, input: SettingsInput, cx: &'a App) -> Option<&'a str> {
        let owner = self.0.upgrade()?;
        let this = owner.read(cx);
        (this.focused_settings_input == Some(input)).then_some(this.settings_input_draft.as_str())
    }
    fn tooltip(&self, button: ManagerTooltip, cx: &App) -> AnyElement {
        let Some(owner) = self.0.upgrade() else {
            return div().into_any_element();
        };
        let ManagerTooltip {
            icon,
            size,
            color,
            options,
            label,
            id,
            listener,
        } = button;
        owner.read(cx).workspace_tooltip_icon_button(
            icon,
            size,
            color,
            options,
            label,
            id,
            false,
            listener,
            owner.clone(),
        )
    }
    fn control(&self, control: ManagerControl, cx: &mut App) -> AnyElement {
        self.0
            .update(cx, |this, cx| match control {
                ManagerControl::Text(input, placeholder, padding) => {
                    this.render_native_plugin_manager_text_input(input, placeholder, padding, cx)
                }
                ManagerControl::Number(input, value, width) => {
                    this.number_input(input, value, width, cx)
                }
                ManagerControl::Sort(label, width) => this.settings_select_control(
                    SettingsSelect::PluginMarketplaceSort,
                    label,
                    false,
                    Some(width),
                    cx,
                ),
                ManagerControl::AcpSettings => {
                    this.settings_views.acp_settings.clone().into_any_element()
                }
                ManagerControl::PluginSettings(id) => this
                    .settings_views
                    .acp_plugin_settings(&id, cx)
                    .into_any_element(),
            })
            .unwrap_or_else(|_| div().into_any_element())
    }
    fn dispatch(&self, request: ManagerRequest, cx: &mut App) {
        let _ = self.0.update(cx, |this, cx| match request {
            ManagerRequest::Import => this.start_native_plugin_local_import(cx),
            ManagerRequest::ConfirmImport => this.confirm_native_plugin_local_install(cx),
            ManagerRequest::OpenFolder => {
                if let Err(error) = open_native_plugins_dir(this.settings_store.path(), &this.i18n)
                {
                    this.update_plugin_manager_state(cx, |manager| {
                        manager.operation_status = NativePluginManagerOperationStatus::Error(error);
                    });
                }
            }
            ManagerRequest::Refresh => {
                let registry =
                    plugin_host::NativePluginRegistry::discover(this.settings_store.path());
                this.plugin_entity.update(cx, |plugins, _cx| {
                    plugins.replace_registry(registry, _cx);
                });
                cx.notify();
            }
            ManagerRequest::Bootstrap { stop_et } => {
                if stop_et {
                    this.et_plugin_sessions.stop();
                }
                this.bootstrap_native_plugin_runtime(cx);
            }
            ManagerRequest::Uninstall(id) => this.uninstall_native_plugin(id, cx),
            ManagerRequest::ProcessQueue => this.process_native_plugin_install_queue(cx),
            ManagerRequest::LoadCatalog => this.start_native_plugin_marketplace_load(cx),
            ManagerRequest::CommitJump => this.commit_plugin_page_jump(cx),
            ManagerRequest::CommitSize => this.commit_plugin_page_size(cx),
            ManagerRequest::Scrolled => {
                if this.open_settings_select == Some(SettingsSelect::PluginMarketplaceSort) {
                    this.close_settings_select();
                    this.clear_settings_select_anchors();
                    cx.notify();
                }
            }
            ManagerRequest::TabChanged(index) => {
                this.begin_user_segmented_control_transition(
                    selection_motion::PLUGIN_MANAGER_SWITCHER_ID,
                    index,
                    cx,
                );
                cx.notify();
            }
        });
    }
}

fn open_native_plugins_dir(settings_path: &std::path::Path, i18n: &I18n) -> Result<(), String> {
    let plugins_dir = plugin_host::native_plugins_dir(settings_path);
    std::fs::create_dir_all(&plugins_dir).map_err(|error| {
        i18n.t("plugin.open_dir_create_failed")
            .replace("{{message}}", &error.to_string())
    })?;
    let status = if cfg!(target_os = "macos") {
        Command::new("open").arg(&plugins_dir).status()
    } else if cfg!(target_os = "windows") {
        let mut command = Command::new("explorer");
        configure_plugin_manager_external_bridge(&mut command);
        command.arg(&plugins_dir).status()
    } else {
        Command::new("xdg-open").arg(&plugins_dir).status()
    }
    .map_err(|error| {
        i18n.t("plugin.open_dir_failed")
            .replace("{{message}}", &error.to_string())
    })?;
    if status.success() {
        Ok(())
    } else {
        Err(i18n
            .t("plugin.open_dir_status_failed")
            .replace("{{status}}", &status.to_string()))
    }
}

#[cfg(target_os = "windows")]
fn configure_plugin_manager_external_bridge(command: &mut Command) {
    use std::os::windows::process::CommandExt;

    // Explorer is the visible target; hide the short-lived launcher process so
    // opening the plugins directory does not flash a console.
    command.creation_flags(PLUGIN_MANAGER_EXTERNAL_BRIDGE_CREATE_NO_WINDOW);
}

#[cfg(not(target_os = "windows"))]
fn configure_plugin_manager_external_bridge(command: &mut Command) {
    let _ = command;
}

#[cfg(test)]
mod tests {
    use super::*;
    #[gpui::test]
    fn plugin_manager_fields_receive_platform_text(cx: &mut gpui::TestAppContext) {
        let executable = std::env::current_exe().unwrap();
        let fixture_key = "OXIDETERM_PLUGIN_INPUT_TEST_DIR";
        let Some(fixture_dir) = std::env::var_os(fixture_key) else {
            // Workspace startup must not discover the user's settings or installed plugins.
            let directory = tempfile::tempdir_in(executable.parent().unwrap()).unwrap();
            let child = directory.path().join(executable.file_name().unwrap());
            std::fs::hard_link(&executable, &child).unwrap();
            std::fs::write(directory.path().join("portable"), []).unwrap();
            let output = std::process::Command::new(child)
                .arg(cx.test_function_name().unwrap())
                .arg("--nocapture")
                .env(fixture_key, directory.path())
                .env_remove("APPIMAGE")
                .current_dir(directory.path())
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "plugin input regression failed:\n{}\n{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            return;
        };
        let settings_path = default_settings_path();
        assert!(settings_path.starts_with(std::path::PathBuf::from(fixture_dir)));
        let mut settings = SettingsStore::load_from_path(settings_path).unwrap();
        settings.settings_mut().ssh_config.auto_load_hosts = false;
        settings.settings_mut().onboarding_completed = true;
        settings.save().unwrap();
        let (shell, cx) = cx.add_window_view(|window, cx| {
            let workspace = cx.new(|cx| WorkspaceApp::new(window, cx, None, None).unwrap());
            WorkspaceWindowShell::new(workspace, window, cx)
        });
        let workspace = shell.read_with(cx, |shell, _| shell.session_entity());
        cx.update(|window, cx| {
            workspace.update(cx, |workspace, cx| {
                workspace.open_plugin_manager_tab(window, cx);
                workspace.update_plugin_manager_state(cx, |manager| {
                    manager.active_install = Some(NativePluginInstallTarget {
                        expected_id: Some("com.example.installing".into()),
                        name: Some("Installing fixture".into()),
                    });
                });
                workspace.focus_settings_input(
                    SettingsInput::NativePluginMarketplaceSearch,
                    String::new(),
                    cx,
                );
            });
            window.draw(cx).clear(cx);
        });
        cx.simulate_input("rust语言");
        workspace.read_with(cx, |workspace, cx| {
            assert_eq!(
                workspace.plugin_manager_state(cx).marketplace_search_draft,
                "rust语言"
            );
        });
        cx.simulate_keystrokes("backspace");
        workspace.read_with(cx, |workspace, cx| {
            assert_eq!(
                workspace.plugin_manager_state(cx).marketplace_search_draft,
                "rust语"
            );
        });
        for input in [
            SettingsInput::NativePluginInstalledPageSize,
            SettingsInput::NativePluginMarketplacePageSize,
        ] {
            workspace.update(cx, |workspace, cx| {
                workspace.focus_settings_input(input, String::new(), cx);
            });
            cx.update(|window, cx| window.draw(cx).clear(cx));
            cx.simulate_input("25");
            cx.simulate_keystrokes("enter");
            workspace.update(cx, |workspace, cx| {
                assert_eq!(workspace.current_settings_input_value(input, cx), "25");
            });
        }
        let agent_index = cx.update(|window, cx| {
            workspace.update(cx, |workspace, cx| {
                workspace.update_plugin_manager_state(cx, |manager| manager.active_install = None);
                workspace.open_acp_plugin_manager(true, window, cx);
                let index = workspace.settings_store.settings().ai.acp_agents.len() - 1;
                workspace.focus_settings_input(
                    SettingsInput::AiAcpAgentDisplayName(index),
                    String::new(),
                    cx,
                );
                index
            })
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.simulate_input("测试代理");
        cx.simulate_keystrokes("enter");
        workspace.read_with(cx, |workspace, _cx| {
            assert_eq!(
                workspace.settings_store.settings().ai.acp_agents[agent_index].display_name,
                "测试代理"
            );
        });
    }
}
