use crate::{
    SettingsInput, SettingsSelect,
    components::{SettingsCalloutTone, SettingsControls, settings_mono_font_family},
    dialog::settings_dialog_transition,
    entity::{ManagedKeyDialogSnapshot, SettingsWorkspaceEntity},
    select_menu::{connection_duration_label, host_tools_sampling_interval_label},
    surface::nav::render_icon,
};
use gpui::{
    AnyElement, App, Context, Div, Entity, MouseButton, MouseDownEvent, Render, Rgba, ScrollHandle,
    Subscription, Window, div, prelude::*, px, relative, rgb, rgba,
};
use oxideterm_connections::{
    ConnectionImportDuplicateStrategy, ConnectionImportPreview, ConnectionImportSource,
    ConnectionStore, ImportedConnectionAuthType, ManagedSshKeyInfo, ManagedSshKeyOrigin,
    ManagedSshKeyUsage, SshConfigHost, list_available_ssh_keys, list_ssh_config_hosts,
};
use oxideterm_gpui_ui::{
    ConfirmDialogAction,
    button::{
        ButtonOptions, ButtonRadius, ButtonSize, ButtonVariant, IconButtonOptions,
        ToolbarButtonOptions, icon_button, toolbar_button,
    },
    modal::{
        dialog_content, dialog_description, dialog_footer, dialog_header, dialog_title,
        dismissible_dialog_backdrop,
    },
    scroll::ScrollableElement,
    switch::switch,
    text_input::TextInputContentAlign,
};
use oxideterm_i18n::I18n;
use oxideterm_settings::PersistedSettings;
use std::{collections::HashSet, ops::Deref, rc::Rc};
mod actions;
mod discovery;
mod importer;
pub use discovery::DiscoveryProviderChoice;
pub(crate) use discovery::{DiscoverySettingsState, SourceEditor};
pub use importer::{
    connection_import_duplicate_strategy_label, connection_import_source_label,
    connection_import_source_options,
};
const CONNECTION_IMPORT_SOURCE_BASIS: f32 = 220.0; // Match the desktop source column while allowing narrow panes to wrap.
const CONNECTION_IMPORT_PATH_BASIS: f32 = 420.0; // Give localized path actions room before they move below the source picker.
const CONNECTION_IMPORT_PREVIEW_ACTIONS_BASIS: f32 = 420.0; // Keep preview controls together until the toolbar wraps.
const CONNECTION_IMPORT_AUTH_WIDTH: f32 = 120.0; // Match the compact trailing authentication column from Tauri.
const SSH_KEY_HEADER_TEXT_BASIS: f32 = 320.0; // Let long localized descriptions wrap before key actions.
const SSH_CONFIG_IMPORT_DIALOG_WIDTH: f32 = 720.0;
const SSH_CONFIG_IMPORT_DIALOG_HEIGHT: f32 = 560.0;

#[derive(Clone)]
pub enum ConnectionRequest {
    LoadHosts(bool),
    SyncHosts(bool),
    ProxyCommand(bool),
    OpenSsh,
    CloseSsh,
    ExportSshConfig,
    SaveDiscovery {
        source: oxideterm_settings::DiscoverySource,
        secrets: Vec<(String, zeroize::Zeroizing<String>)>,
    },
    DeleteDiscovery(String),
    RefreshDiscovery(String),
    SetDiscoveryEnabled(String, bool),
    RunDiscoverySourceAction {
        source_id: String,
        action_id: String,
    },
    PickImport(bool),
    PickAiImportDocs,
    PickKey,
    GenerateKey,
    CloseKey,
    ClearFooterFocus,
    Local(ConnectionAction),
}

#[derive(Clone)]
pub enum ConnectionAction {
    ImportSelectedSsh,
    ImportSsh(String),
    PreviewImport,
    ApplyImport,
    CopyCsvAiPrompt,
    CopyAiSmartImportPrompt,
    CopyAiLocalScriptPrompt,
    PasteAiClipboard,
    ChooseAiImportJsonFile,
    CancelAiImport,
    OpenKeyFile,
    OpenKeyPaste,
    OpenKeyGenerate,
    SetKeyGenerateAlgorithm(oxideterm_connections::SshKeyGenerationAlgorithm),
    CopyKeyPublic(String, String),
    OpenKeyRename(String, String),
    OpenKeyDelete(ManagedSshKeyInfo),
    ImportKeyFile,
    ImportKeyPaste,
    RenameKey,
    DeleteKey,
}

pub struct ConnectionPage<'a> {
    pub controls: SettingsControls<'a>,
    pub state: &'a Entity<SettingsWorkspaceEntity>,
    pub store: &'a ConnectionStore,
    pub dispatch: Rc<dyn Fn(ConnectionRequest, &mut App)>,
    pub scroll: &'a dyn Fn(&str) -> ScrollHandle,
    pub footer_focus: Option<ConfirmDialogAction>,
}

impl<'a> Deref for ConnectionPage<'a> {
    type Target = SettingsControls<'a>;

    fn deref(&self) -> &Self::Target {
        &self.controls
    }
}

impl ConnectionPage<'_> {
    pub fn section(
        &self,
        section: oxideterm_settings_model::SettingsSectionId,
        cx: &App,
    ) -> AnyElement {
        use oxideterm_settings_model::SettingsSectionId::*;
        match section {
            ConnectionsDefaults => self.settings_card(
                "settings_view.connections.title",
                "settings_view.connections.description",
                self.separated_settings_rows(vec![
                    self.connection_labeled_input(
                        "settings_view.connections.default_username",
                        SettingsInput::ConnectionDefaultUsername,
                        self.settings.connection_defaults.username.clone(),
                        self.settings.connection_defaults.username.clone(),
                        cx,
                    ),
                    self.connection_labeled_input(
                        "settings_view.connections.default_port",
                        SettingsInput::ConnectionDefaultPort,
                        self.settings.connection_defaults.port.to_string(),
                        "22".to_string(),
                        cx,
                    ),
                ]),
            ),
            ConnectionsGroups => self.settings_card(
                "settings_view.connections.groups.title",
                "",
                vec![self.bool_row(
                    "settings_view.connections.expand_groups_by_default",
                    "",
                    self.settings.sidebar_ui.expand_groups_by_default,
                    |settings, enabled| settings.sidebar_ui.expand_groups_by_default = enabled,
                    cx,
                )],
            ),
            ConnectionsDisplay => self.settings_card(
                "settings_view.connections.display.title",
                "",
                vec![self.bool_row(
                    "settings_view.connections.show_connection_type_badges",
                    "settings_view.connections.show_connection_type_badges_hint",
                    self.settings.sidebar_ui.show_connection_type_badges,
                    |settings, enabled| settings.sidebar_ui.show_connection_type_badges = enabled,
                    cx,
                )],
            ),
            ConnectionsIdleTimeout => self.settings_card(
                "settings_view.connections.idle_timeout.title",
                "settings_view.connections.idle_timeout.description",
                vec![self.connection_idle_timeout_control(self.settings, cx)],
            ),
            ConnectionsRetention => {
                let seconds = self.settings.sidebar_ui.closed_session_retention_secs;
                let select_id = SettingsSelect::ClosedSessionRetention;
                let value = connection_duration_label(select_id, seconds, &self.i18n);
                let control = self.settings_select_control(
                    select_id,
                    value,
                    false,
                    Some(self.tokens.metrics.settings_select_width),
                    cx,
                );
                self.settings_card(
                    "sidebar.active_sessions",
                    "",
                    vec![self.setting_row(
                        "settings_view.connections.retention.label",
                        "settings_view.connections.retention.hint",
                        control,
                        cx,
                    )],
                )
            }
            ConnectionsHostTools => {
                let host_tools = &self.settings.host_tools;
                let width = self.tokens.metrics.settings_select_width;
                let rows = [
                    (
                        "settings_view.connections.host_tools.monitor_interval",
                        "settings_view.connections.host_tools.monitor_interval_hint",
                        SettingsSelect::MonitorSamplingInterval,
                        host_tools.monitor_sampling_interval_secs,
                    ),
                    (
                        "settings_view.connections.host_tools.gpu_interval",
                        "settings_view.connections.host_tools.gpu_interval_hint",
                        SettingsSelect::GpuSamplingInterval,
                        host_tools.gpu_sampling_interval_secs,
                    ),
                    (
                        "settings_view.connections.host_tools.processes_interval",
                        "settings_view.connections.host_tools.processes_interval_hint",
                        SettingsSelect::ProcessesSamplingInterval,
                        host_tools.processes_sampling_interval_secs,
                    ),
                    (
                        "settings_view.connections.host_tools.container_interval",
                        "settings_view.connections.host_tools.container_interval_hint",
                        SettingsSelect::ContainerSamplingInterval,
                        host_tools.container_sampling_interval_secs,
                    ),
                    (
                        "settings_view.connections.host_tools.services_interval",
                        "settings_view.connections.host_tools.services_interval_hint",
                        SettingsSelect::ServicesSamplingInterval,
                        host_tools.services_sampling_interval_secs,
                    ),
                    (
                        "settings_view.connections.host_tools.logs_interval",
                        "settings_view.connections.host_tools.logs_interval_hint",
                        SettingsSelect::LogsSamplingInterval,
                        host_tools.logs_sampling_interval_secs,
                    ),
                    (
                        "settings_view.connections.host_tools.ports_interval",
                        "settings_view.connections.host_tools.ports_interval_hint",
                        SettingsSelect::PortsSamplingInterval,
                        host_tools.ports_sampling_interval_secs,
                    ),
                    (
                        "settings_view.connections.host_tools.filesystems_interval",
                        "settings_view.connections.host_tools.filesystems_interval_hint",
                        SettingsSelect::FilesystemsSamplingInterval,
                        host_tools.filesystems_sampling_interval_secs,
                    ),
                ]
                .into_iter()
                .map(|(label_key, hint_key, select_id, secs)| {
                    self.select_setting_row(
                        label_key,
                        hint_key,
                        select_id,
                        host_tools_sampling_interval_label(secs, &self.i18n),
                        width,
                        cx,
                    )
                })
                .collect();
                self.settings_card(
                    "settings_view.connections.host_tools.title",
                    "settings_view.connections.host_tools.description",
                    self.separated_settings_rows(rows),
                )
            }
            ConnectionsSshKeys => self.settings_ssh_section(0, cx),
            ConnectionsSshConfigImport => self.ssh_config_import_section(cx),
            DiscoverySources => self.discovery_section(cx),
            ConnectionsImporters => self.connection_importers_section(cx),
            _ => div().into_any_element(),
        }
    }

    fn press(
        &self,
        request: ConnectionRequest,
    ) -> impl Fn(&MouseDownEvent, &mut Window, &mut App) + use<> {
        let dispatch = self.dispatch.clone();
        move |_, _, cx| {
            dispatch(request.clone(), cx);
            cx.stop_propagation();
        }
    }

    fn select<F>(&self, update: F) -> impl Fn(&MouseDownEvent, &mut Window, &mut App) + use<F>
    where
        F: Fn(&mut SettingsWorkspaceEntity, &mut Context<SettingsWorkspaceEntity>) + 'static,
    {
        let state = self.state.downgrade();
        move |_, _, cx| {
            let _ = state.update(cx, |state, cx| update(state, cx));
            cx.stop_propagation();
        }
    }

    fn workspace_toolbar_action_button(
        &self,
        title: String,
        icon: Option<AnyElement>,
        options: ToolbarButtonOptions,
        press: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> Div {
        let enabled = !(options.button.disabled || options.loading);
        toolbar_button(self.tokens, title, icon, options).on_mouse_down(
            MouseButton::Left,
            move |event, window, cx| {
                if enabled {
                    press(event, window, cx);
                } else {
                    cx.stop_propagation();
                }
            },
        )
    }

    fn workspace_icon_action_button(
        &self,
        asset: &'static str,
        size: f32,
        color: Rgba,
        options: IconButtonOptions,
        press: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
        _: &App,
    ) -> Div {
        let enabled = !(options.disabled || options.loading);
        icon_button(self.tokens, render_icon(asset, size, color), options).on_mouse_down(
            MouseButton::Left,
            move |event, window, cx| {
                if enabled {
                    press(event, window, cx);
                } else {
                    cx.stop_propagation();
                }
            },
        )
    }

    fn standard_footer_action_button(
        &self,
        label: String,
        variant: ButtonVariant,
        action: ConfirmDialogAction,
        disabled: bool,
        press: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
        _: &App,
    ) -> Div {
        let dispatch = self.dispatch.clone();
        self.workspace_toolbar_action_button(
            label,
            None,
            ToolbarButtonOptions {
                button: ButtonOptions {
                    variant,
                    disabled,
                    size: ButtonSize::Sm,
                    radius: ButtonRadius::Md,
                },
                focus_visible: self.footer_focus == Some(action),
                ..Default::default()
            },
            move |event, window, cx| {
                dispatch(ConnectionRequest::ClearFooterFocus, cx);
                press(event, window, cx);
                cx.stop_propagation();
            },
        )
    }

    pub fn settings_ssh_section(&self, section_index: usize, cx: &App) -> AnyElement {
        if section_index != 0 {
            return div().into_any_element();
        }
        let keys = list_available_ssh_keys();
        let managed_keys = self.store.managed_ssh_keys();
        let mut local_list = div().w_full().min_w_0().flex().flex_col();
        if keys.is_empty() {
            local_list = local_list.child(self.ssh_keys_empty_state());
        } else {
            let key_count = keys.len();
            for (index, key) in keys.into_iter().enumerate() {
                local_list = local_list.child(self.ssh_key_row(key));
                if index + 1 < key_count {
                    local_list = local_list.child(self.card_separator());
                }
            }
        }
        let managed_key_count = managed_keys.len();
        let mut managed_list = div().w_full().min_w_0().flex().flex_col();
        for (index, key) in managed_keys.into_iter().enumerate() {
            managed_list = managed_list.child(self.managed_ssh_key_row(key, cx));
            if index + 1 < managed_key_count {
                managed_list = managed_list.child(self.card_separator());
            }
        }
        let content = div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(self.tokens.metrics.settings_card_gap))
            .child(self.ssh_key_section_header(
                "settings_view.ssh_keys.local_section",
                "settings_view.ssh_keys.local_description",
                None,
            ))
            .child(local_list)
            .child(self.card_separator())
            .child(self.ssh_key_section_header(
                "settings_view.ssh_keys.managed_section",
                "settings_view.ssh_keys.managed_description",
                Some(self.managed_ssh_key_toolbar(cx)),
            ))
            .when_some(
                self.state.read(cx).managed_key_status().map(str::to_string),
                |section, status| section.child(self.connection_status_row(status)),
            )
            .child(if self.store.managed_ssh_keys().is_empty() {
                self.managed_ssh_keys_empty_state()
            } else {
                managed_list.into_any_element()
            });

        self.settings_card(
            "settings_view.ssh_keys.title",
            "settings_view.ssh_keys.description",
            vec![content.into_any_element()],
        )
    }

    pub fn connection_defaults_section(
        &self,
        settings: &PersistedSettings,
        cx: &App,
    ) -> AnyElement {
        div()
            .w_full()
            .min_w_0()
            .children(self.separated_settings_rows(vec![
                self.connection_labeled_input(
                    "settings_view.connections.default_username",
                    SettingsInput::ConnectionDefaultUsername,
                    settings.connection_defaults.username.clone(),
                    settings.connection_defaults.username.clone(),
                    cx,
                ),
                self.connection_labeled_input(
                    "settings_view.connections.default_port",
                    SettingsInput::ConnectionDefaultPort,
                    settings.connection_defaults.port.to_string(),
                    "22".to_string(),
                    cx,
                ),
            ]))
            .into_any_element()
    }

    fn connection_labeled_input(
        &self,
        label_key: &str,
        input: SettingsInput,
        value: String,
        placeholder: String,
        cx: &App,
    ) -> AnyElement {
        let width = if input == SettingsInput::ConnectionDefaultPort {
            self.tokens.metrics.settings_number_input_width
        } else {
            self.tokens.metrics.settings_select_width
        };
        self.setting_row(
            label_key,
            "",
            self.settings_text_input_control(input, value, placeholder, width, cx),
            cx,
        )
    }

    pub fn connection_idle_timeout_control(
        &self,
        settings: &PersistedSettings,
        cx: &App,
    ) -> AnyElement {
        let select_id = SettingsSelect::ConnectionIdleTimeout;
        let value = connection_duration_label(
            select_id,
            settings.connection_pool.idle_timeout_secs,
            &self.i18n,
        );
        let control = self.settings_select_control(
            select_id,
            value,
            false,
            Some(self.tokens.metrics.settings_select_width),
            cx,
        );

        self.setting_row(
            "settings_view.connections.idle_timeout.label",
            "settings_view.connections.idle_timeout.hint",
            control,
            cx,
        )
    }

    pub fn ssh_config_import_section(&self, cx: &App) -> AnyElement {
        let auto_load_hosts = self.settings.ssh_config.auto_load_hosts;
        let auto_sync_hosts = self.settings.ssh_config.auto_sync_hosts;
        let allow_proxy_command = self.settings.ssh_config.allow_proxy_command;
        self.connection_section(
            "settings_view.connections.ssh_config.title",
            "",
            self.separated_settings_rows(vec![
                div()
                    .text_size(px(self.tokens.metrics.ui_text_xs))
                    .text_color(rgb(self.tokens.ui.text_muted))
                    .child(self.ssh_config_source_description())
                    .into_any_element(),
                self.setting_row(
                    "settings_view.connections.ssh_config.auto_load",
                    "settings_view.connections.ssh_config.auto_load_hint",
                    switch(
                        &self.tokens,
                        "ssh-config-auto-load",
                        String::new(),
                        auto_load_hosts,
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        self.press(ConnectionRequest::LoadHosts(!auto_load_hosts)),
                    )
                    .into_any_element(),
                    cx,
                ),
                self.setting_row(
                    "settings_view.connections.ssh_config.auto_sync",
                    "settings_view.connections.ssh_config.auto_sync_hint",
                    switch(
                        &self.tokens,
                        "ssh-config-auto-sync",
                        String::new(),
                        auto_sync_hosts,
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        self.press(ConnectionRequest::SyncHosts(!auto_sync_hosts)),
                    )
                    .into_any_element(),
                    cx,
                ),
                self.setting_row(
                    "settings_view.connections.ssh_config.allow_proxy_command",
                    "settings_view.connections.ssh_config.allow_proxy_command_hint",
                    switch(
                        &self.tokens,
                        "ssh-config-allow-proxy-command",
                        String::new(),
                        allow_proxy_command,
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        self.press(ConnectionRequest::ProxyCommand(!allow_proxy_command)),
                    )
                    .into_any_element(),
                    cx,
                ),
                {
                    let has_saved_connections = !self.store.connections().is_empty();
                    let mut actions = div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(8.0))
                        .child(self.workspace_toolbar_action_button(
                            self.i18n.t("settings_view.connections.ssh_config.open"),
                            Some(render_icon(
                                "lucide/folder-input.svg",
                                16.0,
                                rgb(self.tokens.ui.text),
                            )),
                            self.connection_import_secondary_button_options(false),
                            self.press(ConnectionRequest::OpenSsh),
                        ))
                        .child(self.workspace_toolbar_action_button(
                            self.i18n.t("settings_view.connections.ssh_config.export"),
                            Some(render_icon(
                                "lucide/download.svg",
                                16.0,
                                rgb(self.tokens.ui.text),
                            )),
                            self.connection_import_secondary_button_options(!has_saved_connections),
                            self.press(ConnectionRequest::ExportSshConfig),
                        ));
                    if let Some(status) = self.state.read(cx).ssh_config_export_status() {
                        actions = div()
                            .flex()
                            .flex_col()
                            .gap(px(8.0))
                            .child(actions)
                            .child(self.connection_status_row(status.to_owned()));
                    }
                    actions.into_any_element()
                },
            ]),
        )
    }

    pub fn render_settings_ssh_config_import_dialog(&self, cx: &App) -> Option<AnyElement> {
        let dialog = self.state.read(cx).ssh_config_import_snapshot();
        if !dialog.open {
            return None;
        }

        let ssh_hosts = self.settings_ssh_config_hosts();
        let selectable_hosts = ssh_hosts
            .iter()
            .filter(|host| !host.already_imported)
            .map(|host| host.alias.clone())
            .collect::<HashSet<_>>();
        let importable_count = ssh_hosts
            .iter()
            .filter(|host| !host.already_imported)
            .count();
        let selected_count = dialog.selected_hosts.len();
        let all_selected = importable_count > 0 && selected_count == importable_count;
        let backdrop = dismissible_dialog_backdrop()
            .on_mouse_down(MouseButton::Left, self.press(ConnectionRequest::CloseSsh));

        let mut list = div()
            .id("settings-ssh-config-dialog-scroll")
            .w_full()
            .min_w_0()
            .flex_1()
            .min_h(px(0.0))
            .overflow_y_scroll()
            .track_scroll(&(self.scroll)("settings-ssh-config-dialog-scroll"))
            .rounded(px(self.tokens.radii.md))
            .border_1()
            .border_color(rgb(self.tokens.ui.border))
            .bg(self.settings_panel_background(self.tokens.ui.bg_panel))
            .p(px(8.0));
        if ssh_hosts.is_empty() {
            list = list.child(self.ssh_config_empty_state());
        } else {
            for host in ssh_hosts {
                let selected = dialog.selected_hosts.contains(&host.alias);
                list = list.child(self.ssh_config_host_row(host, selected, cx));
            }
        }

        let body = div()
            .flex_1()
            .min_h(px(0.0))
            .px(px(24.0))
            .py(px(18.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .when(importable_count > 0, |body| {
                body.child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(12.0))
                        .child(self.ssh_config_toggle_all_button(
                            all_selected,
                            selectable_hosts,
                            cx,
                        ))
                        .when(selected_count > 0, |toolbar| {
                            toolbar.child(self.ssh_config_batch_import_button(selected_count, cx))
                        }),
                )
            })
            .when_some(dialog.status, |body, status| {
                body.child(self.connection_status_row(status))
            })
            .child(list);

        let form = dialog_content(&self.tokens)
            .w(px(SSH_CONFIG_IMPORT_DIALOG_WIDTH))
            .max_w(relative(0.92))
            .h(px(SSH_CONFIG_IMPORT_DIALOG_HEIGHT))
            .max_h(relative(0.88))
            .flex()
            .flex_col()
            .on_mouse_down(MouseButton::Left, |_event, _window, cx| {
                cx.stop_propagation();
            })
            .child(
                dialog_header(&self.tokens)
                    .child(dialog_title(
                        &self.tokens,
                        self.i18n.t("settings_view.connections.ssh_config.title"),
                    ))
                    .child(dialog_description(
                        &self.tokens,
                        self.ssh_config_source_description(),
                    )),
            )
            .child(body)
            .child(
                dialog_footer(&self.tokens).child(self.standard_footer_action_button(
                    self.i18n.t("settings_view.connections.ssh_config.close"),
                    ButtonVariant::Secondary,
                    ConfirmDialogAction::Cancel,
                    false,
                    self.press(ConnectionRequest::CloseSsh),
                    cx,
                )),
            );

        Some(settings_dialog_transition(
            &self.tokens,
            "ssh-config-import-dialog-form",
            backdrop,
            form,
            dialog.presence.phase(),
        ))
    }

    fn settings_ssh_config_hosts(&self) -> Vec<SshConfigHost> {
        let existing_names = self
            .store
            .connections()
            .iter()
            .map(|connection| connection.name.clone())
            .collect::<HashSet<_>>();
        list_ssh_config_hosts(&existing_names).unwrap_or_default()
    }

    pub(super) fn connection_section(
        &self,
        title_key: &str,
        description_key: &str,
        rows: Vec<AnyElement>,
    ) -> AnyElement {
        self.settings_card(title_key, description_key, rows)
    }

    fn ssh_config_toggle_all_button(
        &self,
        all_selected: bool,
        selectable_hosts: HashSet<String>,
        _cx: &App,
    ) -> AnyElement {
        let disabled = selectable_hosts.is_empty();
        let label = if all_selected {
            self.i18n
                .t("settings_view.connections.ssh_config.deselect_all")
        } else {
            self.i18n
                .t("settings_view.connections.ssh_config.select_all")
        };
        div()
            .text_size(px(self.tokens.metrics.ui_text_xs))
            .text_color(rgb(self.tokens.ui.accent_secondary))
            .opacity(if disabled { 0.45 } else { 1.0 })
            .cursor_pointer()
            .hover(|style| style.text_color(rgb(self.tokens.ui.accent_hover)))
            .child(label)
            .when(!disabled, |button| {
                button.on_mouse_down(
                    MouseButton::Left,
                    self.select(move |state, cx| {
                        if all_selected {
                            state.clear_ssh_config_host_selection(cx);
                        } else {
                            state.set_selected_ssh_config_hosts(selectable_hosts.clone(), cx);
                        }
                    }),
                )
            })
            .into_any_element()
    }

    fn ssh_config_batch_import_button(&self, selected_count: usize, _cx: &App) -> AnyElement {
        let label = self
            .i18n
            .t("settings_view.connections.ssh_config.import_selected")
            .replace("{{count}}", &selected_count.to_string());
        // This is the same compact outline action chrome as other migrated
        // settings toolbars; keep it on the workspace action wrapper so click
        // dispatch shares the disabled/loading guard with other Buttons.
        self.workspace_toolbar_action_button(
            label,
            Some(render_icon(
                "lucide/folder-input.svg",
                14.0,
                rgb(self.tokens.ui.text),
            )),
            ToolbarButtonOptions {
                button: ButtonOptions {
                    variant: ButtonVariant::Outline,
                    size: ButtonSize::Sm,
                    radius: ButtonRadius::Md,
                    disabled: false,
                },
                background: Some(self.settings_panel_background(self.tokens.ui.bg_panel)),
                border: Some(rgb(self.tokens.ui.border)),
                text_color: Some(rgb(self.tokens.ui.text)),
                hover_background: Some(rgb(self.tokens.ui.bg_hover)),
                height: Some(28.0),
                padding_x: Some(10.0),
                font_size: Some(self.tokens.metrics.ui_text_xs),
                ..ToolbarButtonOptions::default()
            },
            self.press(ConnectionRequest::Local(
                ConnectionAction::ImportSelectedSsh,
            )),
        )
        .into_any_element()
    }

    fn ssh_config_host_row(&self, host: SshConfigHost, selected: bool, _: &App) -> AnyElement {
        let alias = host.alias.clone();
        let detail = format!(
            "{}@{}:{}",
            host.user.as_deref().unwrap_or_default(),
            host.hostname.as_deref().unwrap_or(&alias),
            host.port.unwrap_or(22)
        );
        crate::ssh_import::host_row(
            &self.tokens,
            &self.i18n,
            host.alias.clone(),
            detail,
            selected,
            host.already_imported,
            self.select(move |state, cx| state.toggle_ssh_config_host(alias.clone(), cx)),
            self.press(ConnectionRequest::Local(ConnectionAction::ImportSsh(
                host.alias,
            ))),
        )
    }

    fn ssh_config_checkbox(&self, checked: bool) -> AnyElement {
        crate::ssh_import::check(&self.tokens, checked)
    }

    fn ssh_config_source_description(&self) -> String {
        self.i18n
            .t("settings_view.connections.ssh_config.description")
            .replace(
                "{{path}}",
                &oxideterm_connections::default_ssh_config_path()
                    .display()
                    .to_string(),
            )
    }

    fn ssh_config_empty_state(&self) -> AnyElement {
        div()
            .w_full()
            .max_w(px(672.0))
            .h(px(256.0))
            .rounded(px(self.tokens.radii.md))
            .border_1()
            .border_color(rgb(self.tokens.ui.border))
            .bg(self.settings_panel_background(self.tokens.ui.bg_panel))
            .p(px(8.0))
            .flex()
            .items_center()
            .justify_center()
            .text_align(gpui::TextAlign::Center)
            .text_size(px(self.tokens.metrics.ui_text_sm))
            .text_color(rgb(self.tokens.ui.text_muted))
            .child(self.i18n.t("settings_view.connections.ssh_config.no_hosts"))
            .into_any_element()
    }

    fn ssh_key_row(&self, key: oxideterm_connections::SshKeyInfo) -> AnyElement {
        let theme = self.tokens.ui;
        div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(16.0))
            .px(px(4.0))
            .py(px(12.0))
            .child(
                div()
                    .min_w(px(0.0))
                    .flex_1()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(12.0))
                    .child(
                        div()
                            .size(px(40.0))
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_full()
                            .bg(rgba((theme.accent << 8) | 0x1a))
                            .child(render_icon("lucide/key.svg", 18.0, rgb(theme.accent))),
                    )
                    .child(
                        div()
                            .min_w(px(0.0))
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(self.tokens.metrics.ui_text_sm))
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(rgb(theme.text))
                                    .child(key.name),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(self.tokens.metrics.ui_text_xs))
                                    .text_color(rgb(theme.text_muted))
                                    .child(format!("{} · {}", key.key_type, key.path)),
                            ),
                    ),
            )
            .when(key.has_passphrase, |row| {
                row.child(div().flex_none().child(self.text_badge(
                    self.i18n.t("settings_view.ssh_keys.encrypted"),
                    theme.warning,
                )))
            })
            .into_any_element()
    }

    fn ssh_key_section_header(
        &self,
        title_key: &str,
        description_key: &str,
        actions: Option<AnyElement>,
    ) -> AnyElement {
        div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_start()
            .justify_between()
            .gap(px(12.0))
            .child(
                div()
                    .min_w(px(0.0))
                    .flex_1()
                    .flex_basis(px(SSH_KEY_HEADER_TEXT_BASIS))
                    .child(self.card_subsection_header(
                        self.i18n.t(title_key),
                        Some(self.i18n.t(description_key)),
                    )),
            )
            .when_some(actions, |header, actions| header.child(actions))
            .into_any_element()
    }

    fn managed_ssh_key_toolbar(&self, cx: &App) -> AnyElement {
        div()
            .max_w_full()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .justify_end()
            .gap(px(8.0))
            .child(self.managed_key_action_button(
                "lucide/key-round.svg",
                "settings_view.ssh_keys.generate_key",
                ButtonVariant::Outline,
                cx,
                self.press(ConnectionRequest::Local(ConnectionAction::OpenKeyGenerate)),
            ))
            .child(self.managed_key_action_button(
                "lucide/file-lock.svg",
                "settings_view.ssh_keys.import_file",
                ButtonVariant::Outline,
                cx,
                self.press(ConnectionRequest::Local(ConnectionAction::OpenKeyFile)),
            ))
            .child(self.managed_key_action_button(
                "lucide/shield-check.svg",
                "settings_view.ssh_keys.paste_key",
                ButtonVariant::Outline,
                cx,
                self.press(ConnectionRequest::Local(ConnectionAction::OpenKeyPaste)),
            ))
            .child(self.managed_key_action_button(
                "lucide/refresh-cw.svg",
                "settings_view.ssh_keys.refresh",
                ButtonVariant::Ghost,
                cx,
                self.select(|settings, cx| settings.clear_managed_key_status(cx)),
            ))
            .into_any_element()
    }

    fn managed_key_action_button(
        &self,
        icon: &'static str,
        label_key: &'static str,
        variant: ButtonVariant,
        _cx: &App,
        handler: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        self.workspace_toolbar_action_button(
            self.i18n.t(label_key),
            Some(render_icon(icon, 14.0, rgb(self.tokens.ui.text))),
            ToolbarButtonOptions {
                button: ButtonOptions {
                    variant,
                    size: ButtonSize::Sm,
                    radius: ButtonRadius::Md,
                    disabled: false,
                },
                background: Some(self.settings_panel_background(self.tokens.ui.bg_panel)),
                border: Some(rgb(self.tokens.ui.border)),
                text_color: Some(rgb(self.tokens.ui.text)),
                hover_background: Some(rgb(self.tokens.ui.bg_hover)),
                height: Some(28.0),
                padding_x: Some(10.0),
                font_size: Some(self.tokens.metrics.ui_text_xs),
                ..ToolbarButtonOptions::default()
            },
            handler,
        )
        .into_any_element()
    }

    fn managed_ssh_key_row(&self, key: ManagedSshKeyInfo, cx: &App) -> AnyElement {
        let theme = self.tokens.ui;
        let usage = self
            .store
            .managed_ssh_key_usage(&key.id)
            .map(|usage| usage.count)
            .unwrap_or(0);
        let detail = format!(
            "{} · {} · {}",
            self.managed_key_origin_label(&key.origin),
            if key.requires_passphrase {
                self.i18n.t("settings_view.ssh_keys.passphrase_required")
            } else {
                self.i18n
                    .t("settings_view.ssh_keys.passphrase_not_required")
            },
            self.i18n
                .t("settings_view.ssh_keys.used_by")
                .replace("{{count}}", &usage.to_string())
        );
        div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(16.0))
            .px(px(4.0))
            .py(px(12.0))
            .child(
                div()
                    .min_w(px(0.0))
                    .flex_1()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(12.0))
                    .child(
                        div()
                            .size(px(40.0))
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_full()
                            .bg(rgba((theme.accent << 8) | 0x1a))
                            .child(render_icon(
                                "lucide/shield-check.svg",
                                18.0,
                                rgb(theme.accent),
                            )),
                    )
                    .child(
                        div()
                            .min_w(px(0.0))
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(self.tokens.metrics.ui_text_sm))
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(rgb(theme.text))
                                    .child(key.name.clone()),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .font_family(settings_mono_font_family(self.settings))
                                    .text_size(px(self.tokens.metrics.ui_text_xs))
                                    .text_color(rgb(theme.text_muted))
                                    .child(key.fingerprint.clone()),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(self.tokens.metrics.ui_text_xs))
                                    .text_color(rgb(theme.text_muted))
                                    .child(detail),
                            ),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .child(self.workspace_icon_action_button(
                        "lucide/copy.svg",
                        14.0,
                        rgb(theme.text),
                        IconButtonOptions::opaque_toolbar(30.0, ButtonRadius::Md),
                        self.press(ConnectionRequest::Local(ConnectionAction::CopyKeyPublic(
                            key.name.clone(),
                            key.public_key.clone(),
                        ))),
                        cx,
                    ))
                    .child(self.workspace_icon_action_button(
                        "lucide/pencil.svg",
                        14.0,
                        rgb(theme.text),
                        IconButtonOptions::opaque_toolbar(30.0, ButtonRadius::Md),
                        self.press(ConnectionRequest::Local(ConnectionAction::OpenKeyRename(
                            key.id.clone(),
                            key.name.clone(),
                        ))),
                        cx,
                    ))
                    .child(self.workspace_icon_action_button(
                        "lucide/trash-2.svg",
                        14.0,
                        rgb(theme.error),
                        IconButtonOptions {
                            hover_background: Some(rgba((theme.error << 8) | 0x14)),
                            ..IconButtonOptions::opaque_toolbar(30.0, ButtonRadius::Md)
                        },
                        self.press(ConnectionRequest::Local(ConnectionAction::OpenKeyDelete(
                            key,
                        ))),
                        cx,
                    )),
            )
            .into_any_element()
    }

    fn managed_ssh_keys_empty_state(&self) -> AnyElement {
        div()
            .w_full()
            .min_w_0()
            .py(px(24.0))
            .text_align(gpui::TextAlign::Center)
            .text_size(px(self.tokens.metrics.ui_text_sm))
            .text_color(rgb(self.tokens.ui.text_muted))
            .child(self.i18n.t("settings_view.ssh_keys.no_managed_keys"))
            .into_any_element()
    }

    fn managed_key_origin_label(&self, origin: &ManagedSshKeyOrigin) -> String {
        match origin {
            ManagedSshKeyOrigin::ImportedFile => {
                self.i18n.t("settings_view.ssh_keys.origin_imported_file")
            }
            ManagedSshKeyOrigin::PastedText => {
                self.i18n.t("settings_view.ssh_keys.origin_pasted_text")
            }
            ManagedSshKeyOrigin::OxideImport => {
                self.i18n.t("settings_view.ssh_keys.origin_oxide_import")
            }
            ManagedSshKeyOrigin::Generated => {
                self.i18n.t("settings_view.ssh_keys.origin_generated")
            }
        }
    }

    pub fn render_settings_managed_key_dialog(&self, cx: &App) -> Option<AnyElement> {
        match self.state.read(cx).managed_key_dialog_snapshot()? {
            ManagedKeyDialogSnapshot::ImportFile {
                file_path,
                file_name,
                presence,
            } => Some(self.render_settings_managed_key_import_file_dialog(
                file_path, file_name, presence, cx,
            )),
            ManagedKeyDialogSnapshot::Paste {
                name,
                private_key_present,
                presence,
            } => Some(self.render_settings_managed_key_paste_dialog(
                name,
                private_key_present,
                presence,
                cx,
            )),
            ManagedKeyDialogSnapshot::Generate {
                name,
                comment,
                algorithm,
                pending,
                presence,
            } => Some(self.render_settings_managed_key_generate_dialog(
                name, comment, algorithm, pending, presence, cx,
            )),
            ManagedKeyDialogSnapshot::Rename { name, presence } => {
                Some(self.render_settings_managed_key_rename_dialog(name, presence, cx))
            }
            ManagedKeyDialogSnapshot::Delete {
                key,
                usage,
                presence,
            } => Some(self.render_settings_managed_key_delete_dialog(key, usage, presence, cx)),
        }
    }

    fn render_settings_managed_key_import_file_dialog(
        &self,
        file_path: String,
        file_name: String,
        presence: oxideterm_gpui_ui::motion::ExitPresence,
        cx: &App,
    ) -> AnyElement {
        let can_import = !file_path.trim().is_empty();
        self.settings_managed_key_dialog_frame(
            "modals.managed_key.import_file.title",
            "modals.managed_key.import_file.description",
            vec![
                self.settings_managed_key_input_field(
                    "modals.managed_key.import_file.path",
                    SettingsInput::ManagedKeyFilePath,
                    file_path,
                    "~/.ssh/id_ed25519".to_string(),
                    420.0,
                    cx,
                ),
                div()
                    .flex()
                    .justify_start()
                    .child(self.managed_key_dialog_button(
                        self.i18n.t("modals.managed_key.import_file.browse_title"),
                        ButtonVariant::Outline,
                        false,
                        self.press(ConnectionRequest::PickKey),
                        cx,
                    ))
                    .into_any_element(),
                self.settings_managed_key_input_field(
                    "modals.managed_key.display_name",
                    SettingsInput::ManagedKeyFileName,
                    file_name,
                    "Managed SSH Key".to_string(),
                    420.0,
                    cx,
                ),
                self.settings_managed_key_secret_input_field(
                    "modals.managed_key.passphrase",
                    SettingsInput::ManagedKeyFilePassphrase,
                    String::new(),
                    self.i18n.t("modals.managed_key.passphrase_placeholder"),
                    420.0,
                    cx,
                ),
                self.settings_managed_key_hint("modals.managed_key.custody_hint"),
            ],
            self.i18n.t("modals.managed_key.import"),
            can_import,
            self.press(ConnectionRequest::Local(ConnectionAction::ImportKeyFile)),
            presence.phase(),
            cx,
        )
    }

    fn render_settings_managed_key_paste_dialog(
        &self,
        name: String,
        private_key_present: bool,
        presence: oxideterm_gpui_ui::motion::ExitPresence,
        cx: &App,
    ) -> AnyElement {
        let can_import = private_key_present;
        self.settings_managed_key_dialog_frame(
            "modals.managed_key.paste.title",
            "modals.managed_key.paste.description",
            vec![
                self.settings_managed_key_input_field(
                    "modals.managed_key.display_name",
                    SettingsInput::ManagedKeyPasteName,
                    name,
                    "Managed SSH Key".to_string(),
                    420.0,
                    cx,
                ),
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_size(px(self.tokens.metrics.ui_text_sm))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(rgb(self.tokens.ui.text))
                            .child(self.i18n.t("modals.managed_key.paste.private_key")),
                    )
                    .child({
                        let input = SettingsInput::ManagedKeyPastePrivateKey;
                        let state = self.state.read(cx);
                        let value = state
                            .settings_entity_input_value(input)
                            .expect("managed private-key draft belongs to settings");
                        let frame = self.ime.frame(input, value, cx);
                        let scroll =
                            (self.scroll)(&format!("multiline-input-{}", frame.anchor_id.0));
                        crate::components::settings_multiline_field(
                            self.tokens,
                            frame,
                            crate::components::settings_mono_font_family(self.settings),
                            &scroll,
                            self.controls.dispatch.clone(),
                        )
                    })
                    .into_any_element(),
                self.settings_managed_key_secret_input_field(
                    "modals.managed_key.passphrase",
                    SettingsInput::ManagedKeyPastePassphrase,
                    String::new(),
                    self.i18n.t("modals.managed_key.passphrase_placeholder"),
                    420.0,
                    cx,
                ),
                self.settings_managed_key_hint("modals.managed_key.custody_hint"),
            ],
            self.i18n.t("modals.managed_key.import"),
            can_import,
            self.press(ConnectionRequest::Local(ConnectionAction::ImportKeyPaste)),
            presence.phase(),
            cx,
        )
    }

    fn render_settings_managed_key_generate_dialog(
        &self,
        name: String,
        comment: String,
        algorithm: oxideterm_connections::SshKeyGenerationAlgorithm,
        pending: bool,
        presence: oxideterm_gpui_ui::motion::ExitPresence,
        cx: &App,
    ) -> AnyElement {
        use oxideterm_connections::SshKeyGenerationAlgorithm as Alg;
        let theme = self.tokens.ui;
        let mut alg_row = div().w_full().flex().flex_row().items_center().gap(px(6.0));
        for (option, label) in [
            (Alg::Ed25519, "Ed25519"),
            (Alg::EcdsaP256, "ECDSA P-256"),
            (Alg::Rsa4096, "RSA 4096"),
        ] {
            let selected = option == algorithm;
            let handler = self.press(ConnectionRequest::Local(
                ConnectionAction::SetKeyGenerateAlgorithm(option),
            ));
            alg_row = alg_row.child(
                div()
                    .flex_1()
                    .h(px(32.0))
                    .rounded(px(self.tokens.radii.md))
                    .border_1()
                    .border_color(if selected {
                        rgb(theme.accent)
                    } else {
                        rgb(theme.border)
                    })
                    .bg(if selected {
                        rgba((theme.accent << 8) | 0x22)
                    } else {
                        rgb(theme.bg_panel)
                    })
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(self.tokens.metrics.ui_text_xs))
                    .font_weight(if selected {
                        gpui::FontWeight::SEMIBOLD
                    } else {
                        gpui::FontWeight::MEDIUM
                    })
                    .text_color(if selected {
                        rgb(theme.accent)
                    } else {
                        rgb(theme.text)
                    })
                    .when(!pending, |el| {
                        el.cursor_pointer()
                            .hover(|row| row.bg(rgb(theme.bg_hover)))
                            .on_mouse_down(MouseButton::Left, handler)
                    })
                    .when(pending, |el| el.opacity(0.5))
                    .child(label),
            );
        }
        let algorithm_field = div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(
                div()
                    .text_size(px(self.tokens.metrics.ui_text_sm))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(rgb(theme.text))
                    .child(self.i18n.t("modals.managed_key.generate.algorithm")),
            )
            .child(alg_row)
            .into_any_element();

        let confirm_label = if pending {
            self.i18n.t("modals.managed_key.generate.generating")
        } else {
            self.i18n.t("modals.managed_key.generate.confirm")
        };

        self.settings_managed_key_dialog_frame(
            "modals.managed_key.generate.title",
            "modals.managed_key.generate.description",
            vec![
                algorithm_field,
                self.settings_managed_key_input_field(
                    "modals.managed_key.display_name",
                    SettingsInput::ManagedKeyGenerateName,
                    name,
                    self.i18n.t("modals.managed_key.generate.name_placeholder"),
                    420.0,
                    cx,
                ),
                self.settings_managed_key_input_field(
                    "modals.managed_key.generate.comment",
                    SettingsInput::ManagedKeyGenerateComment,
                    comment,
                    self.i18n
                        .t("modals.managed_key.generate.comment_placeholder"),
                    420.0,
                    cx,
                ),
                self.settings_managed_key_secret_input_field(
                    "modals.managed_key.passphrase",
                    SettingsInput::ManagedKeyGeneratePassphrase,
                    String::new(),
                    self.i18n.t("modals.managed_key.passphrase_placeholder"),
                    420.0,
                    cx,
                ),
                self.settings_managed_key_hint("modals.managed_key.custody_hint"),
            ],
            confirm_label,
            !pending,
            self.press(ConnectionRequest::GenerateKey),
            presence.phase(),
            cx,
        )
    }

    fn render_settings_managed_key_rename_dialog(
        &self,
        name: String,
        presence: oxideterm_gpui_ui::motion::ExitPresence,
        cx: &App,
    ) -> AnyElement {
        let can_save = !name.trim().is_empty();
        self.settings_managed_key_dialog_frame(
            "settings_view.ssh_keys.rename_title",
            "settings_view.ssh_keys.managed_description",
            vec![self.settings_managed_key_input_field(
                "settings_view.ssh_keys.rename_name",
                SettingsInput::ManagedKeyRenameName,
                name,
                "Managed SSH Key".to_string(),
                420.0,
                cx,
            )],
            self.i18n.t("settings_view.ssh_keys.rename"),
            can_save,
            self.press(ConnectionRequest::Local(ConnectionAction::RenameKey)),
            presence.phase(),
            cx,
        )
    }

    fn render_settings_managed_key_delete_dialog(
        &self,
        key: ManagedSshKeyInfo,
        usage: ManagedSshKeyUsage,
        presence: oxideterm_gpui_ui::motion::ExitPresence,
        cx: &App,
    ) -> AnyElement {
        let can_delete = usage.count == 0;
        let mut description = if can_delete {
            self.i18n
                .t("settings_view.ssh_keys.delete_unused_description")
                .replace("{{name}}", &key.name)
        } else {
            self.i18n
                .t("settings_view.ssh_keys.delete_blocked_description")
                .replace("{{count}}", &usage.count.to_string())
        };
        if !usage.items.is_empty() {
            let used_by = usage
                .items
                .iter()
                .map(|item| {
                    let location = if item.location == "ssh_login_credential" {
                        self.i18n.t("settings_view.ssh_login.connection_label")
                    } else {
                        item.location.clone()
                    };
                    format!("{} ({location})", item.connection_name)
                })
                .collect::<Vec<_>>()
                .join(", ");
            description.push_str("\n");
            description.push_str(&used_by);
        }
        self.settings_managed_key_dialog_frame(
            "settings_view.ssh_keys.delete_title",
            "",
            vec![
                div()
                    .text_size(px(self.tokens.metrics.ui_text_sm))
                    .text_color(rgb(self.tokens.ui.text_muted))
                    .child(description)
                    .into_any_element(),
            ],
            self.i18n.t("settings_view.ssh_keys.delete"),
            can_delete,
            self.press(ConnectionRequest::Local(ConnectionAction::DeleteKey)),
            presence.phase(),
            cx,
        )
    }

    fn settings_managed_key_dialog_frame(
        &self,
        title_key: &str,
        description_key: &str,
        rows: Vec<AnyElement>,
        confirm_label: String,
        can_confirm: bool,
        confirm: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
        phase: oxideterm_gpui_ui::motion::ExitPhase,
        cx: &App,
    ) -> AnyElement {
        let backdrop = dismissible_dialog_backdrop()
            .on_mouse_down(MouseButton::Left, self.press(ConnectionRequest::CloseKey));
        let form = dialog_content(&self.tokens)
            .w(px(520.0))
            .max_w(relative(0.92))
            .max_h(relative(0.90))
            .flex()
            .flex_col()
            .on_mouse_down(MouseButton::Left, |_event, _window, cx| {
                cx.stop_propagation();
            })
            .child(
                dialog_header(&self.tokens)
                    .flex_shrink_0()
                    .child(dialog_title(&self.tokens, self.i18n.t(title_key)))
                    .when(!description_key.is_empty(), |header| {
                        header.child(dialog_description(
                            &self.tokens,
                            self.i18n.t(description_key),
                        ))
                    }),
            )
            .child(
                div()
                    .id("managed-key-dialog-scroll")
                    .min_h(px(0.0))
                    .overflow_y_scroll()
                    .track_scroll(&(self.scroll)("managed-key-dialog-scroll"))
                    .vertical_scrollbar(&(self.scroll)("managed-key-dialog-scroll"))
                    .px(px(24.0))
                    .py(px(18.0))
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .children(rows),
            )
            .child(
                dialog_footer(&self.tokens)
                    .flex_shrink_0()
                    .child(self.standard_footer_action_button(
                        self.i18n.t("common.actions.cancel"),
                        ButtonVariant::Outline,
                        ConfirmDialogAction::Cancel,
                        false,
                        self.press(ConnectionRequest::CloseKey),
                        cx,
                    ))
                    .child(
                        self.standard_footer_action_button(
                            confirm_label,
                            ButtonVariant::Default,
                            ConfirmDialogAction::Confirm,
                            !can_confirm,
                            confirm,
                            cx,
                        )
                        .debug_selector(|| "managed-key-confirm".into()),
                    ),
            );
        settings_dialog_transition(
            &self.tokens,
            "managed-key-dialog-form",
            backdrop,
            form,
            phase,
        )
    }

    fn settings_managed_key_input_field(
        &self,
        label_key: &str,
        input: SettingsInput,
        value: impl AsRef<str>,
        placeholder: String,
        width: f32,
        cx: &App,
    ) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(
                div()
                    .text_size(px(self.tokens.metrics.ui_text_sm))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(rgb(self.tokens.ui.text))
                    .child(self.i18n.t(label_key)),
            )
            .child(self.settings_text_input_control(input, value.as_ref(), placeholder, width, cx))
            .into_any_element()
    }

    fn settings_managed_key_secret_input_field(
        &self,
        label_key: &str,
        input: SettingsInput,
        value: impl AsRef<str>,
        placeholder: String,
        width: f32,
        cx: &App,
    ) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(
                div()
                    .text_size(px(self.tokens.metrics.ui_text_sm))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(rgb(self.tokens.ui.text))
                    .child(self.i18n.t(label_key)),
            )
            .child(self.field(
                input,
                value.as_ref(),
                placeholder,
                Some(width),
                TextInputContentAlign::Start,
                true,
                cx,
            ))
            .into_any_element()
    }

    fn settings_managed_key_hint(&self, label_key: &str) -> AnyElement {
        div()
            .text_size(px(self.tokens.metrics.ui_text_xs))
            .text_color(rgb(self.tokens.ui.text_muted))
            .child(self.i18n.t(label_key))
            .into_any_element()
    }

    fn managed_key_dialog_button(
        &self,
        label: String,
        variant: ButtonVariant,
        disabled: bool,
        listener: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
        _cx: &App,
    ) -> Div {
        self.workspace_toolbar_action_button(
            label,
            None,
            ToolbarButtonOptions {
                button: ButtonOptions {
                    variant,
                    size: ButtonSize::Sm,
                    radius: ButtonRadius::Md,
                    disabled,
                },
                ..ToolbarButtonOptions::default()
            },
            listener,
        )
    }

    fn ssh_keys_empty_state(&self) -> AnyElement {
        div()
            .w_full()
            .py(px(24.0))
            .text_align(gpui::TextAlign::Center)
            .text_size(px(self.tokens.metrics.ui_text_sm))
            .text_color(rgb(self.tokens.ui.text_muted))
            .child(self.i18n.t("settings_view.ssh_keys.no_keys"))
            .into_any_element()
    }

    fn connection_status_row(&self, status: String) -> AnyElement {
        self.settings_callout(
            SettingsCalloutTone::Info,
            None,
            div()
                .text_size(px(self.tokens.metrics.ui_text_xs))
                .child(status)
                .into_any_element(),
        )
    }
}

pub struct ConnectionDialog {
    body: Rc<dyn Fn(&App) -> Option<AnyElement>>,
    _state_changed: Subscription,
}

impl ConnectionDialog {
    pub fn new(
        settings: &Entity<SettingsWorkspaceEntity>,
        is_open: fn(&SettingsWorkspaceEntity) -> bool,
        body: Rc<dyn Fn(&App) -> Option<AnyElement>>,
        cx: &mut Context<Self>,
    ) -> Self {
        let state_changed = cx.observe(settings, move |_, state, cx| {
            let state = state.read(cx);
            if is_open(state) {
                cx.notify();
            }
        });
        Self {
            body,
            _state_changed: state_changed,
        }
    }
}

impl Render for ConnectionDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        (self.body)(cx).unwrap_or_else(|| div().into_any_element())
    }
}
