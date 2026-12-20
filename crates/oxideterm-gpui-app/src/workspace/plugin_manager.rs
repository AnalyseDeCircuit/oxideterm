mod installed;
mod operations;
mod package;
use super::*;
use gpui::Div;
use oxideterm_gpui_ui::{
    ActionSlotRowOptions, action_slot_row,
    text_input::{TextInputContentAlign, TextInputView},
};
use std::process::Command;
use zeroize::Zeroizing;

pub(super) use oxideterm_gpui_plugins::plugin_manager::NativePluginManagerTab;
use oxideterm_gpui_plugins::plugin_manager::{
    ManagerAction, ManagerStyle, ManagerView, NativePluginDiagnosticKey,
    NativePluginInstallRequest, NativePluginInstallTarget, NativePluginManagerOperationStatus,
    NativePluginManagerState, NativePluginMarketplaceLoadState, format_local_archive_size,
    native_plugin_diagnostic_is_visible, native_plugin_diagnostic_message,
    native_plugin_filter_tags, native_plugin_marketplace_entry_visible, native_plugin_status_badge,
    native_plugin_tag_matches, native_plugin_tags_for_id, native_plugin_visible_error,
    normalized_optional_string, plugin_manager_palette_alpha, plugin_manager_theme_alpha,
    sort_plugin_marketplace_entries,
};
pub(in crate::workspace) use oxideterm_gpui_settings_view::plugin_manager::PLUGIN_MANAGER_TABBED_CONTENT_SECTION_INDEX;
use oxideterm_gpui_settings_view::plugin_manager::{
    PluginPage, PluginSection, parse_plugin_page_size, plugin_manager_theme_border_half,
    tab_index as native_plugin_manager_tab_index,
};
// Tauri PluginManagerView uses text-[11px] for URL hints and legal copy.
const PLUGIN_MANAGER_HINT_TEXT_SIZE: f32 = 11.0;
// Keep row actions aligned with the installed-plugin list.
const PLUGIN_MANAGER_ACTION_ICON_SIZE: f32 = 14.0;
use oxideterm_gpui_settings_view::plugin_manager::PLUGIN_MANAGER_ROW_ACTION_SIZE;
const PLUGIN_MANAGER_INLINE_INPUT_BASIS: f32 = 280.0;
#[cfg(windows)]
const PLUGIN_MANAGER_EXTERNAL_BRIDGE_CREATE_NO_WINDOW: u32 = 0x08000000;
const PLUGIN_MANAGER_TW_ALPHA_10: u32 = 0x1a;
const PLUGIN_MANAGER_TW_ALPHA_20: u32 = 0x33;
const PLUGIN_MANAGER_TW_ALPHA_40: u32 = 0x66;
const OFFICIAL_PLUGIN_MARKETPLACE_HOME: &str =
    "https://github.com/AnalyseDeCircuit/oxideterm-plugins";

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

    fn plugin_page(&self) -> PluginPage<'_> {
        PluginPage {
            tokens: self.tokens,
            i18n: &self.i18n,
        }
    }
    pub(super) fn render_plugin_manager_surface(&mut self, cx: &mut Context<Self>) -> AnyElement {
        self.bootstrap_native_plugin_runtime(cx);
        let has_background = self.background_surface_active("plugin_manager");
        let state = self.plugin_manager_state(cx).section_list_state.clone();
        let workspace = cx.entity();
        self.plugin_page().render(
            state,
            has_background,
            cx.listener(|this, _event, _window, cx| {
                if this.open_settings_select == Some(SettingsSelect::PluginMarketplaceSort) {
                    this.close_settings_select();
                    this.clear_settings_select_anchors();
                    cx.notify();
                }
            }),
            move |slot, cx| {
                workspace.update(cx, |this, cx| {
                    let background = this.background_surface_active("plugin_manager");
                    match slot {
                        PluginSection::Header => this.plugin_header(background, cx),
                        PluginSection::Actions => {
                            this.render_native_plugin_actions_card(background, cx)
                        }
                        PluginSection::Content => {
                            this.render_native_plugin_tabbed_content(background, cx)
                        }
                        PluginSection::Compatibility => this
                            .manager_style()
                            .render_native_plugin_compatibility_notice(background),
                        PluginSection::Divider => div().into_any_element(),
                    }
                })
            },
        )
    }
    fn manager_style(&self) -> ManagerStyle<'_> {
        ManagerStyle {
            tokens: self.tokens,
            i18n: &self.i18n,
        }
    }
    fn manager_view<'a>(&'a self, cx: &'a Context<Self>) -> ManagerView<'a> {
        let owner = cx.entity();
        let weak = owner.downgrade();
        ManagerView {
            style: self.manager_style(),
            entity: self.plugin_entity.read(cx),
            button: Box::new(move |icon, size, color, options, label, id, listener| {
                self.workspace_tooltip_icon_button(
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
            }),
            dispatch: Rc::new(move |action, cx| {
                let _ = weak.update(cx, |this, cx| match action {
                    ManagerAction::Details(id) => {
                        this.update_plugin_manager_state(cx, |manager| {
                            if !manager.marketplace_expanded_ids.insert(id.clone()) {
                                manager.marketplace_expanded_ids.remove(&id);
                            }
                        });
                        cx.notify();
                    }
                    ManagerAction::Cancel(id) => {
                        this.update_plugin_manager_state(cx, |manager| {
                            manager.cancel_queued_install(id.as_deref())
                        });
                        cx.notify();
                    }
                    ManagerAction::Install {
                        expected_id,
                        download_url,
                        checksum,
                        overwrite,
                    } => this.start_native_plugin_package_install(
                        Some(expected_id),
                        download_url,
                        Some(checksum),
                        overwrite,
                        cx,
                    ),
                });
            }),
        }
    }
    pub(super) fn render_plugin_sidebar_placeholder(&self) -> AnyElement {
        self.manager_style().render_plugin_sidebar_placeholder()
    }

    fn render_native_plugin_actions_card(
        &self,
        _has_background: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (plugin_count, active_count) = {
            let plugins = self.plugin_entity.read(cx);
            let plugin_rows = plugins.registry().plugins();
            (
                plugin_rows.len(),
                plugin_rows
                    .iter()
                    .filter(|plugin| plugin.state == plugin_host::NativePluginState::Active)
                    .count(),
            )
        };
        self.plugin_page()
            .actions(plugin_count, active_count, |actions| {
                actions
                    .child(self.render_native_plugin_action_button(
                        LucideIcon::Upload,
                        self.i18n.t("plugin.local_import"),
                        self.plugin_entity.read(cx).manager_operation_in_flight(),
                        cx.listener(|this, _event, _window, cx| {
                            this.start_native_plugin_local_import(cx);
                            cx.stop_propagation();
                        }),
                    ))
                    .child(self.render_native_plugin_action_button(
                        LucideIcon::FolderOpen,
                        self.i18n.t("plugin.open_plugins_dir"),
                        false,
                        cx.listener(|this, _event, _window, cx| {
                            if let Err(error) =
                                open_native_plugins_dir(this.settings_store.path(), &this.i18n)
                            {
                                this.update_plugin_manager_state(cx, |manager| {
                                    manager.operation_status =
                                        NativePluginManagerOperationStatus::Error(error);
                                });
                            }
                            cx.stop_propagation();
                            cx.notify();
                        }),
                    ))
                    .when(
                        self.plugin_manager_state(cx).active_tab
                            == NativePluginManagerTab::Installed,
                        |actions| {
                            actions.child(self.render_native_plugin_action_button(
                                LucideIcon::RefreshCw,
                                self.i18n.t("plugin.refresh"),
                                false,
                                cx.listener(|this, _event, _window, cx| {
                                    let registry = plugin_host::NativePluginRegistry::discover(
                                        this.settings_store.path(),
                                    );
                                    this.plugin_entity.update(cx, |plugins, _cx| {
                                        plugins.replace_registry(registry, _cx);
                                    });
                                    let refreshed = this.i18n.t("plugin.refresh");
                                    this.update_plugin_manager_state(cx, |manager| {
                                        manager.operation_status =
                                            NativePluginManagerOperationStatus::Success(refreshed);
                                    });
                                    cx.notify();
                                }),
                            ))
                        },
                    )
                    .when(
                        self.plugin_manager_state(cx).active_tab
                            == NativePluginManagerTab::Marketplace,
                        |actions| {
                            actions
                                .child(self.render_native_plugin_action_button(
                                    LucideIcon::ExternalLink,
                                    self.i18n.t("plugin.marketplace_repository"),
                                    false,
                                    |_event, _window, cx| {
                                        cx.open_url(OFFICIAL_PLUGIN_MARKETPLACE_HOME);
                                    },
                                ))
                                .child(
                                    self.render_native_plugin_action_button(
                                        LucideIcon::RefreshCw,
                                        self.i18n.t("plugin.refresh"),
                                        self.is_offline_mode()
                                            || self
                                                .plugin_entity
                                                .read(cx)
                                                .manager_state()
                                                .marketplace_load_state
                                                == NativePluginMarketplaceLoadState::Loading,
                                        cx.listener(|this, _event, _window, cx| {
                                            this.start_native_plugin_marketplace_load(cx);
                                            cx.stop_propagation();
                                        }),
                                    ),
                                )
                        },
                    )
            })
            .when_some(
                {
                    let view = self.manager_view(cx);
                    view.render_native_plugin_manager_status()
                },
                |panel, status| panel.child(status),
            )
            .when_some(
                self.render_native_plugin_local_install_preview(cx),
                |panel, preview| panel.child(preview),
            )
            .into_any_element()
    }

    fn render_native_plugin_local_install_preview(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let theme = self.tokens.ui;
        let busy = self.plugin_entity.read(cx).manager_operation_in_flight();
        let (
            source_name,
            plugin_id,
            plugin_name,
            version,
            description,
            author,
            format_label,
            size_label,
            sha256_short,
            capabilities,
            installed_version,
        ) = {
            let pending = self
                .plugin_manager_state(cx)
                .pending_local_install
                .as_ref()?;
            let manifest = &pending.preview.manifest;
            let format_label = match pending.preview.archive_format {
                plugin_host::NativePluginArchiveFormat::Zip => "ZIP",
                plugin_host::NativePluginArchiveFormat::TarGz => "TAR.GZ",
            };
            let sha256_short = pending.preview.sha256.chars().take(16).collect::<String>();
            (
                pending.source_name.clone(),
                manifest.id.clone(),
                manifest.name.clone(),
                manifest.version.clone(),
                manifest
                    .description
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToOwned::to_owned),
                manifest
                    .author
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToOwned::to_owned),
                format_label,
                format_local_archive_size(pending.preview.archive_size_bytes),
                sha256_short,
                manifest.permissions.capabilities.clone(),
                pending.installed_version.clone(),
            )
        };
        let is_replace = installed_version.is_some();
        let mono_font = settings_mono_font_family(self.settings_store.settings());
        let border_color = if is_replace {
            theme.warning
        } else {
            theme.accent
        };
        let confirm_label = if is_replace {
            self.i18n.t("plugin.local_import_replace_confirm")
        } else {
            self.i18n.t("plugin.local_import_confirm")
        };

        Some(
            div()
                .w_full()
                .rounded(px(self.tokens.radii.md))
                .border_1()
                .border_color(rgba((border_color << 8) | 0x99))
                .bg(rgb(theme.bg_panel))
                .p(px(14.0))
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap(px(8.0))
                                .child(Self::render_lucide_icon(
                                    LucideIcon::FileArchive,
                                    16.0,
                                    rgb(border_color),
                                ))
                                .child(
                                    div()
                                        .text_size(px(self.tokens.metrics.ui_text_sm))
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(rgb(theme.text_heading))
                                        .child(plugin_name),
                                )
                                .child(
                                    div()
                                        .rounded(px(self.tokens.radii.sm))
                                        .border_1()
                                        .border_color(rgba((border_color << 8) | 0x66))
                                        .bg(rgba((border_color << 8) | 0x1a))
                                        .px(px(6.0))
                                        .py(px(1.0))
                                        .text_size(px(self.tokens.metrics.ui_text_xs))
                                        .font_family(mono_font.clone())
                                        .text_color(rgb(border_color))
                                        .child(match &installed_version {
                                            Some(existing) => format!("v{existing} → v{version}"),
                                            None => format!("v{version}"),
                                        }),
                                )
                                .child(
                                    div()
                                        .rounded(px(self.tokens.radii.sm))
                                        .bg(rgb(theme.bg_card))
                                        .px(px(6.0))
                                        .py(px(1.0))
                                        .text_size(px(self.tokens.metrics.ui_text_xs))
                                        .font_family(mono_font.clone())
                                        .text_color(rgb(theme.text_muted))
                                        .child(format!("{format_label} · {size_label}")),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    self.manager_style()
                                        .render_native_plugin_manager_text_button(
                                            self.i18n.t("common.actions.cancel"),
                                            busy,
                                            cx.listener(|this, _event, _window, cx| {
                                                this.update_plugin_manager_state(cx, |manager| {
                                                    manager.pending_local_install = None;
                                                    manager.operation_status =
                                                        NativePluginManagerOperationStatus::Idle;
                                                    manager.section_list_state.splice(0..1, 1);
                                                });
                                                cx.notify();
                                            }),
                                        ),
                                )
                                .child(self.manager_style().render_native_plugin_manager_button(
                                    LucideIcon::Download,
                                    confirm_label,
                                    busy,
                                    cx.listener(|this, _event, _window, cx| {
                                        this.confirm_native_plugin_local_install(cx);
                                    }),
                                )),
                        ),
                )
                .when_some(description, |card, desc| {
                    card.child(
                        div()
                            .text_size(px(self.tokens.metrics.ui_text_xs))
                            .line_height(px(18.0))
                            .text_color(rgb(theme.text_muted))
                            .child(desc),
                    )
                })
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(12.0))
                        .text_size(px(self.tokens.metrics.ui_text_xs))
                        .text_color(rgb(theme.text_muted))
                        .child(div().font_family(mono_font.clone()).child(plugin_id))
                        .when_some(author, |meta, author| meta.child(author))
                        .child(source_name)
                        .child(
                            div()
                                .font_family(mono_font.clone())
                                .child(format!("SHA-256 {sha256_short}…")),
                        ),
                )
                .when(!capabilities.is_empty(), |card| {
                    card.child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .text_size(px(self.tokens.metrics.ui_text_xs))
                                    .text_color(rgb(theme.text_muted))
                                    .child(self.i18n.t("plugin.local_import_permissions")),
                            )
                            .children(capabilities.into_iter().map(|cap| {
                                div()
                                    .rounded(px(self.tokens.radii.sm))
                                    .border_1()
                                    .border_color(rgba((theme.border << 8) | 0x99))
                                    .bg(rgb(theme.bg_card))
                                    .px(px(6.0))
                                    .py(px(1.0))
                                    .text_size(px(self.tokens.metrics.ui_text_xs))
                                    .font_family(mono_font.clone())
                                    .text_color(rgb(theme.text))
                                    .child(cap)
                            })),
                    )
                })
                .into_any_element(),
        )
    }

    fn render_native_plugin_tabbed_content(
        &self,
        has_background: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match self.plugin_manager_state(cx).active_tab {
            NativePluginManagerTab::Installed => {
                self.render_native_plugin_installed_card(has_background, cx)
            }
            NativePluginManagerTab::Marketplace => {
                self.render_native_plugin_marketplace_content(has_background, cx)
            }
        }
    }

    fn plugin_header(&self, has_background: bool, cx: &mut Context<Self>) -> AnyElement {
        let plugin_count = self.plugin_entity.read(cx).registry().plugins().len();
        let (update_count, active_tab, previous_tab) = {
            let manager = self.plugin_manager_state(cx);
            (
                manager.available_updates.len(),
                manager.active_tab,
                manager.previous_tab,
            )
        };
        let owner = cx.entity();
        let transition = self.segmented_control_user_transition_active(
            selection_motion::PLUGIN_MANAGER_SWITCHER_ID,
            native_plugin_manager_tab_index(active_tab),
        );
        let description = match active_tab {
            NativePluginManagerTab::Installed => "plugin.manager_description",
            NativePluginManagerTab::Marketplace => "plugin.marketplace_description",
        };
        self.plugin_page().header(
            active_tab,
            previous_tab,
            plugin_count,
            update_count,
            has_background,
            transition,
            Some(description),
            move |tab, _, cx| {
                owner.update(cx, |this, cx| {
                    let changed = this.update_plugin_manager_state(cx, |manager| {
                        if manager.active_tab == tab {
                            return false;
                        }
                        manager.previous_tab = manager.active_tab;
                        manager.active_tab = tab;
                        true
                    });
                    if changed {
                        this.begin_user_segmented_control_transition(
                            selection_motion::PLUGIN_MANAGER_SWITCHER_ID,
                            native_plugin_manager_tab_index(tab),
                            cx,
                        );
                        if tab == NativePluginManagerTab::Marketplace
                            && !this.is_offline_mode()
                            && matches!(
                                this.plugin_manager_state(cx).marketplace_load_state,
                                NativePluginMarketplaceLoadState::NotLoaded
                                    | NativePluginMarketplaceLoadState::Cached
                                    | NativePluginMarketplaceLoadState::Failed
                            )
                        {
                            this.start_native_plugin_marketplace_load(cx);
                        }
                    }
                    cx.notify();
                })
            },
        )
    }

    fn render_native_plugin_installed_card(
        &self,
        has_background: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (plugin_rows, diagnostics) = {
            let plugins = self.plugin_entity.read(cx);
            let registry = plugins.registry();
            let dismissed_diagnostic_keys = &plugins.manager_state().dismissed_diagnostic_keys;
            (
                registry
                    .plugins()
                    .iter()
                    .filter(|plugin| {
                        native_plugin_tag_matches(
                            native_plugin_tags_for_id(
                                &plugin.manifest.id,
                                &plugins.manager_state().marketplace_entries,
                                registry,
                            ),
                            plugins.manager_state().installed_tag.as_deref(),
                        )
                    })
                    .cloned()
                    .collect::<Vec<_>>(),
                registry
                    .diagnostics()
                    .iter()
                    .filter(|diagnostic| {
                        native_plugin_diagnostic_is_visible(diagnostic, dismissed_diagnostic_keys)
                    })
                    .cloned()
                    .collect::<Vec<_>>(),
            )
        };
        let installed_filter_active = self.plugin_manager_state(cx).installed_tag.is_some();
        let card = self
            .plugin_page()
            .installed(self.render_plugin_tag_filter(NativePluginManagerTab::Installed, cx))
            .when(
                self.plugin_manager_state(cx).installed_tag.as_deref() == Some("acp"),
                |card| card.child(self.settings_views.acp_settings.clone()),
            );
        let range = self.update_plugin_manager_state(cx, |manager| {
            manager.pagination[0].range(plugin_rows.len())
        });

        if plugin_rows.is_empty() && diagnostics.is_empty() {
            return self.plugin_page().empty_installed(
                card,
                installed_filter_active,
                "plugin.empty_description",
            );
        }

        card.children(
            diagnostics
                .iter()
                .map(|diagnostic| self.render_native_plugin_diagnostic_row(diagnostic, cx)),
        )
        .child(
            div()
                .w_full()
                .min_w(px(0.0))
                .flex()
                .flex_col()
                .child(self.render_plugin_pagination(
                    NativePluginManagerTab::Installed,
                    plugin_rows.len(),
                    false,
                    cx,
                ))
                .children(plugin_rows[range].iter().map(|plugin| {
                    self.render_native_plugin_registry_row(plugin, has_background, cx)
                }))
                .child(self.render_plugin_pagination(
                    NativePluginManagerTab::Installed,
                    plugin_rows.len(),
                    true,
                    cx,
                )),
        )
        .into_any_element()
    }

    fn render_native_plugin_marketplace_content(
        &self,
        has_background: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.is_offline_mode() {
            let theme = self.tokens.ui;
            return self
                .manager_style()
                .native_plugin_card_surface(has_background)
                .py(px(28.0))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(10.0))
                .child(Self::render_lucide_icon(
                    LucideIcon::WifiOff,
                    24.0,
                    rgb(theme.text_muted),
                ))
                .child(
                    div()
                        .text_size(px(self.tokens.metrics.ui_text_sm))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(rgb(theme.text_heading))
                        .child(self.i18n.t("plugin.offline_marketplace_title")),
                )
                .child(
                    div()
                        .max_w(px(420.0))
                        .text_center()
                        .text_size(px(self.tokens.metrics.ui_text_xs))
                        .line_height(px(18.0))
                        .text_color(rgb(theme.text_muted))
                        .child(self.i18n.t("plugin.offline_marketplace_desc")),
                )
                .child(div().pt(px(4.0)).child(
                    self.manager_style().render_native_plugin_manager_button(
                        LucideIcon::Upload,
                        self.i18n.t("plugin.local_import"),
                        self.plugin_entity.read(cx).manager_operation_in_flight(),
                        cx.listener(|this, _event, _window, cx| {
                            this.start_native_plugin_local_import(cx);
                        }),
                    ),
                ))
                .into_any_element();
        }
        let expanded = self.plugin_manager_state(cx).package_manager_expanded
            || self.plugin_manager_state(cx).pending_overwrite.is_some();
        div()
            .w_full()
            .min_w(px(0.0))
            .flex()
            .flex_col()
            .gap(px(16.0))
            .child(self.render_native_plugin_marketplace(has_background, cx))
            .child(self.render_native_plugin_action_button(
                if expanded {
                    LucideIcon::ChevronDown
                } else {
                    LucideIcon::ChevronRight
                },
                self.i18n.t("plugin.url_install_title"),
                false,
                cx.listener(|this, _event, _window, cx| {
                    this.update_plugin_manager_state(cx, |manager| {
                        manager.package_manager_expanded = !manager.package_manager_expanded;
                    });
                    cx.notify();
                }),
            ))
            .when(expanded, |content| {
                content
                    .child(self.render_native_plugin_package_manager(has_background, cx))
                    .child(self.manager_style().render_native_plugin_url_disclaimer())
            })
            .into_any_element()
    }

    fn render_native_plugin_marketplace(
        &self,
        has_background: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let (entries, query, tag, updates_only, load_state) = {
            let manager = self.plugin_manager_state(cx);
            (
                manager.marketplace_entries.clone(),
                manager.marketplace_search_draft.clone(),
                manager.marketplace_tag.clone(),
                manager.marketplace_updates_only,
                manager.marketplace_load_state,
            )
        };
        let query = query.trim().to_lowercase();
        let plugins = self.plugin_entity.read(cx).registry().plugins();
        let mut visible_entries = entries
            .into_iter()
            .filter(|entry| {
                let installed_version = plugins
                    .iter()
                    .find(|plugin| plugin.manifest.id == entry.id)
                    .map(|plugin| plugin.manifest.version.as_str());
                native_plugin_marketplace_entry_visible(
                    entry,
                    &query,
                    tag.as_deref(),
                    updates_only,
                    installed_version,
                )
            })
            .collect::<Vec<_>>();
        let sort = self.settings_store.settings().plugin_marketplace_sort;
        sort_plugin_marketplace_entries(&mut visible_entries, sort);
        let entry_count = visible_entries.len();
        let range = self
            .update_plugin_manager_state(cx, |manager| manager.pagination[1].range(entry_count));
        let requested = visible_entries[range.clone()]
            .iter()
            .map(|entry| entry.id.clone())
            .collect();
        self.plugin_entity
            .update(cx, |entity, _| entity.start_catalog_history_load(requested));

        let card = self.plugin_page().marketplace(
            self.render_native_plugin_manager_icon_input(
                LucideIcon::Search,
                SettingsInput::NativePluginMarketplaceSearch,
                self.i18n.t("plugin.search_placeholder"),
                cx,
            )
            .min_w(px(200.0))
            .flex_1(),
            {
                let page = self.plugin_page();
                self.settings_select_control(
                    SettingsSelect::PluginMarketplaceSort,
                    page.sort_label(sort),
                    false,
                    Some(page.sort_width()),
                    cx,
                )
            },
            self.render_plugin_tag_filter(NativePluginManagerTab::Marketplace, cx),
            Some(self.render_native_plugin_marketplace_filter(
                self.i18n.t("plugin.marketplace_updates_only"),
                updates_only,
                cx.listener(|this, _event, _window, cx| {
                    this.update_plugin_manager_state(cx, |manager| {
                        manager.marketplace_updates_only = !manager.marketplace_updates_only
                    });
                    cx.notify();
                }),
            )),
        );

        if visible_entries.is_empty() {
            let (icon, message, color) = match load_state {
                NativePluginMarketplaceLoadState::NotLoaded
                | NativePluginMarketplaceLoadState::Cached
                | NativePluginMarketplaceLoadState::Loading => (
                    LucideIcon::RefreshCw,
                    self.i18n.t("plugin.loading_marketplace"),
                    theme.text_muted,
                ),
                NativePluginMarketplaceLoadState::Failed => (
                    LucideIcon::ShieldAlert,
                    self.i18n.t("plugin.marketplace_load_error"),
                    theme.error,
                ),
                NativePluginMarketplaceLoadState::Loaded
                    if query.is_empty() && tag.is_none() && !updates_only =>
                {
                    (
                        LucideIcon::Puzzle,
                        self.i18n.t("plugin.marketplace_empty"),
                        theme.text_muted,
                    )
                }
                NativePluginMarketplaceLoadState::Loaded => (
                    LucideIcon::Search,
                    self.i18n.t("plugin.no_search_results"),
                    theme.text_muted,
                ),
            };
            return self
                .plugin_page()
                .empty_marketplace(card, icon, message, color);
        }
        let top = self.render_plugin_pagination(
            NativePluginManagerTab::Marketplace,
            entry_count,
            false,
            cx,
        );
        let rows = {
            let view = self.manager_view(cx);
            visible_entries[range]
                .iter()
                .map(|entry| view.render_native_plugin_marketplace_row(entry, has_background))
                .collect::<Vec<_>>()
        };
        let footer = self.render_plugin_pagination(
            NativePluginManagerTab::Marketplace,
            entry_count,
            true,
            cx,
        );
        self.plugin_page().results(card, top, rows, footer)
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

    fn render_plugin_tag_filter(
        &self,
        tab: NativePluginManagerTab,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let plugins = self.plugin_entity.read(cx);
        let manager = plugins.manager_state();
        let registry = plugins.registry();
        let (tag, tag_lists) = match tab {
            NativePluginManagerTab::Installed => (
                &manager.installed_tag,
                registry
                    .plugins()
                    .iter()
                    .map(|plugin| {
                        native_plugin_tags_for_id(
                            &plugin.manifest.id,
                            &manager.marketplace_entries,
                            registry,
                        )
                    })
                    .collect::<Vec<_>>(),
            ),
            NativePluginManagerTab::Marketplace => (
                &manager.marketplace_tag,
                manager
                    .marketplace_entries
                    .iter()
                    .map(|entry| entry.tags.as_deref().unwrap_or_default())
                    .collect(),
            ),
        };
        let tags = native_plugin_filter_tags(tag_lists.into_iter().flatten().map(String::as_str));
        let owner = cx.entity();
        self.plugin_page().tags(tags, tag, move |value, _, cx| {
            owner.update(cx, |this, cx| {
                this.update_plugin_manager_state(cx, |manager| {
                    match tab {
                        NativePluginManagerTab::Installed => manager.installed_tag = value.clone(),
                        NativePluginManagerTab::Marketplace => {
                            manager.marketplace_tag = value.clone()
                        }
                    }
                    manager.pagination[native_plugin_manager_tab_index(tab)].page = 0;
                    manager.section_list_state.splice(
                        PLUGIN_MANAGER_TABBED_CONTENT_SECTION_INDEX
                            ..PLUGIN_MANAGER_TABBED_CONTENT_SECTION_INDEX + 1,
                        1,
                    );
                });
                cx.notify();
            })
        })
    }

    fn change_plugin_page(
        &self,
        tab: NativePluginManagerTab,
        page: usize,
        page_size: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        self.update_plugin_manager_state(cx, |manager| {
            let pagination = &mut manager.pagination[native_plugin_manager_tab_index(tab)];
            if let Some(page_size) = page_size {
                pagination.set_page_size(page_size);
            } else {
                pagination.page = page;
            }
            manager.section_list_state.splice(
                PLUGIN_MANAGER_TABBED_CONTENT_SECTION_INDEX
                    ..PLUGIN_MANAGER_TABBED_CONTENT_SECTION_INDEX + 1,
                1,
            );
            manager.section_list_state.scroll_to(gpui::ListOffset {
                item_ix: PLUGIN_MANAGER_TABBED_CONTENT_SECTION_INDEX,
                offset_in_item: px(0.0),
            });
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

    fn render_plugin_pagination(
        &self,
        tab: NativePluginManagerTab,
        total: usize,
        is_footer: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let pagination =
            self.plugin_manager_state(cx).pagination[native_plugin_manager_tab_index(tab)];
        let page = pagination.page;
        let page_count = pagination.page_count();
        let input = match tab {
            NativePluginManagerTab::Installed => SettingsInput::NativePluginInstalledPageSize,
            NativePluginManagerTab::Marketplace => SettingsInput::NativePluginMarketplacePageSize,
        };
        let focused = self.focused_settings_input == Some(input);
        let invalid = focused && parse_plugin_page_size(&self.settings_input_draft).is_none();
        let jump = is_footer.then(|| {
            let jump_input = match tab {
                NativePluginManagerTab::Installed => SettingsInput::NativePluginInstalledPageJump,
                NativePluginManagerTab::Marketplace => {
                    SettingsInput::NativePluginMarketplacePageJump
                }
            };
            let jump_focused = self.focused_settings_input == Some(jump_input);
            let jump_invalid =
                jump_focused && pagination.jump_target(&self.settings_input_draft).is_none();
            self.plugin_page().jump_input(
                page_count,
                self.number_input(jump_input, (page + 1).to_string(), 64.0, cx)
                    .into_any_element(),
                jump_focused,
                jump_invalid,
                cx.listener(|this, _, _, cx| this.commit_plugin_page_jump(cx)),
            )
        });
        let size = is_footer.then(|| {
            self.plugin_page().size_input(
                self.number_input(input, pagination.page_size.to_string(), 76.0, cx)
                    .into_any_element(),
                focused,
                invalid,
                cx.listener(|this, _, _, cx| this.commit_plugin_page_size(cx)),
            )
        });
        let owner = cx.entity();
        self.plugin_page().pagination(
            total,
            page,
            page_count,
            pagination.page_size,
            jump,
            size,
            move |index, _, cx| {
                owner.update(cx, |this, cx| this.change_plugin_page(tab, index, None, cx))
            },
        )
    }

    fn render_native_plugin_marketplace_filter(
        &self,
        label: String,
        active: bool,
        listener: impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        self.plugin_page().filter(label, active, listener)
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
