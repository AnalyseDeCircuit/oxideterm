// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

mod installed;
mod marketplace;
mod package;
mod pagination;
#[cfg(test)]
mod tests;

use super::presentation::ButtonListener;
use super::*;
use crate::plugin_entity::PluginWorkspaceEntity;
use gpui::{prelude::*, *};
use oxideterm_gpui_settings_view::{
    SettingsInput,
    plugin_manager::{
        PluginSection, parse_plugin_page_size, tab_index as native_plugin_manager_tab_index,
    },
};
use oxideterm_gpui_ui::{
    ActionSlotRowOptions, IconButtonOptions, action_slot_row, icons::LucideIcon,
};
use oxideterm_i18n::I18n;
use oxideterm_theme::ThemeTokens;
use std::rc::Rc;

// Tauri PluginManagerView uses text-[11px] for URL hints and legal copy.
const PLUGIN_MANAGER_HINT_TEXT_SIZE: f32 = 11.0;
// Keep row actions aligned with the installed-plugin list.
const PLUGIN_MANAGER_ACTION_ICON_SIZE: f32 = 14.0;
use oxideterm_gpui_settings_view::plugin_manager::PLUGIN_MANAGER_ROW_ACTION_SIZE;
const PLUGIN_MANAGER_INLINE_INPUT_BASIS: f32 = 280.0;
const PLUGIN_MANAGER_TW_ALPHA_10: u32 = 0x1a;
const PLUGIN_MANAGER_TW_ALPHA_20: u32 = 0x33;
const PLUGIN_MANAGER_TW_ALPHA_40: u32 = 0x66;
const OFFICIAL_PLUGIN_MARKETPLACE_HOME: &str =
    "https://github.com/AnalyseDeCircuit/oxideterm-plugins";

pub struct ManagerFrame {
    pub tokens: ThemeTokens,
    pub i18n: I18n,
    pub has_background: bool,
    pub sort: oxideterm_settings::PluginMarketplaceSort,
    pub mono_font: SharedString,
    pub transition: bool,
}

pub enum ManagerRequest {
    Import,
    ConfirmImport,
    OpenFolder,
    Refresh,
    Bootstrap { stop_et: bool },
    Uninstall(String),
    ProcessQueue,
    LoadCatalog,
    CommitJump,
    CommitSize,
    Scrolled,
    TabChanged(usize),
}

pub enum ManagerControl {
    Text(SettingsInput, String, Option<f32>),
    Number(SettingsInput, String, f32),
    Sort(String, f32),
    AcpSettings,
    PluginSettings(String),
}

pub struct ManagerTooltip {
    pub icon: LucideIcon,
    pub size: f32,
    pub color: Rgba,
    pub options: IconButtonOptions,
    pub label: String,
    pub id: &'static str,
    pub listener: ButtonListener,
}

// Focus, overlay anchors and worker shutdown belong to the window.
pub trait ManagerHost {
    fn dispatch(&self, request: ManagerRequest, cx: &mut App);
    fn control(&self, control: ManagerControl, cx: &mut App) -> AnyElement;
    fn tooltip(&self, button: ManagerTooltip, cx: &App) -> AnyElement;
    fn page_draft<'a>(&self, input: SettingsInput, cx: &'a App) -> Option<&'a str>;
    fn offline(&self, cx: &App) -> bool;
}

pub struct PluginViews {
    _subscription: Subscription,
    _toolbar_subscription: Subscription,
    manager: Option<Entity<ManagerPanel>>,
}

impl PluginViews {
    pub fn new(subscription: Subscription, toolbar_subscription: Subscription) -> Self {
        Self {
            _subscription: subscription,
            _toolbar_subscription: toolbar_subscription,
            manager: None,
        }
    }
    pub fn manager(
        &mut self,
        plugins: &Entity<PluginWorkspaceEntity>,
        frame: ManagerFrame,
        host: impl ManagerHost + 'static,
        cx: &mut App,
    ) -> AnyElement {
        if let Some(panel) = &self.manager {
            panel.update(cx, |panel, _| panel.frame = frame);
            return panel.clone().into_any_element();
        }
        let panel = cx.new(|cx: &mut Context<ManagerPanel>| {
            cx.subscribe(
                plugins,
                |_, _, _: &crate::plugin_entity::InstallProgress, cx| cx.notify(),
            )
            .detach();
            ManagerPanel {
                frame,
                plugin_entity: plugins.clone(),
                host: Box::new(host),
            }
        });
        self.manager = Some(panel.clone());
        panel.into_any_element()
    }
}

struct ManagerPanel {
    frame: ManagerFrame,
    plugin_entity: Entity<PluginWorkspaceEntity>,
    host: Box<dyn ManagerHost>,
}

impl Render for ManagerPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = self.plugin_manager_state(cx).section_list_state.clone();
        let owner = cx.entity();
        self.plugin_page().render(
            state,
            self.frame.has_background,
            cx.listener(|this, _, _, cx| this.host.dispatch(ManagerRequest::Scrolled, cx)),
            move |slot, cx| {
                owner.update(cx, |this, cx| {
                    let background = this.frame.has_background;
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
}

impl ManagerPanel {
    fn plugin_manager_state<'a>(&self, cx: &'a App) -> &'a NativePluginManagerState {
        self.plugin_entity.read(cx).manager_state()
    }

    fn update_plugin_manager_state<R>(
        &self,
        cx: &mut Context<Self>,
        update: impl FnOnce(&mut NativePluginManagerState) -> R,
    ) -> R {
        self.plugin_entity
            .update(cx, |plugins, _| plugins.manager_state_mut().update(update))
    }
    fn plugin_page(&self) -> PluginPage<'_> {
        PluginPage {
            tokens: self.frame.tokens,
            i18n: &self.frame.i18n,
        }
    }
    fn manager_style(&self) -> ManagerStyle<'_> {
        ManagerStyle {
            tokens: self.frame.tokens,
            i18n: &self.frame.i18n,
        }
    }
    fn manager_view<'a>(&'a self, cx: &'a Context<Self>) -> ManagerView<'a> {
        let owner = cx.entity();
        let weak = owner.downgrade();
        ManagerView {
            style: self.manager_style(),
            entity: self.plugin_entity.read(cx),
            button: Box::new(move |icon, size, color, options, label, id, listener| {
                self.host.tooltip(
                    ManagerTooltip {
                        icon,
                        size,
                        color,
                        options,
                        label,
                        id,
                        listener,
                    },
                    cx,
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
                        this.host.dispatch(ManagerRequest::ProcessQueue, cx);
                        cx.notify();
                    }
                    ManagerAction::RetryHistory(id) => {
                        this.plugin_entity
                            .update(cx, |entity, _| entity.retry_history(&id));
                        cx.notify();
                    }
                    ManagerAction::Install {
                        expected_id,
                        release,
                        download_url,
                        checksum,
                        overwrite,
                    } => this.start_native_plugin_package_install(
                        Some(expected_id),
                        Some(release),
                        download_url,
                        Some(checksum),
                        overwrite,
                        cx,
                    ),
                });
            }),
        }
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
                        self.frame.i18n.t("plugin.local_import"),
                        self.plugin_entity.read(cx).manager_operation_in_flight(),
                        cx.listener(|this, _event, _window, cx| {
                            this.host.dispatch(ManagerRequest::Import, cx);
                            cx.stop_propagation();
                        }),
                    ))
                    .child(self.render_native_plugin_action_button(
                        LucideIcon::FolderOpen,
                        self.frame.i18n.t("plugin.open_plugins_dir"),
                        false,
                        cx.listener(|this, _event, _window, cx| {
                            this.host.dispatch(ManagerRequest::OpenFolder, cx);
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
                                self.frame.i18n.t("plugin.refresh"),
                                false,
                                cx.listener(|this, _event, _window, cx| {
                                    this.host.dispatch(ManagerRequest::Refresh, cx);
                                    let refreshed = this.frame.i18n.t("plugin.refresh");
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
                                    self.frame.i18n.t("plugin.marketplace_repository"),
                                    false,
                                    |_event, _window, cx| {
                                        cx.open_url(OFFICIAL_PLUGIN_MARKETPLACE_HOME);
                                    },
                                ))
                                .child(
                                    self.render_native_plugin_action_button(
                                        LucideIcon::RefreshCw,
                                        self.frame.i18n.t("plugin.refresh"),
                                        self.host.offline(cx)
                                            || self
                                                .plugin_entity
                                                .read(cx)
                                                .manager_state()
                                                .marketplace_load_state
                                                == NativePluginMarketplaceLoadState::Loading,
                                        cx.listener(|this, _event, _window, cx| {
                                            this.host.dispatch(ManagerRequest::LoadCatalog, cx);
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
        let theme = self.frame.tokens.ui;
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
        let mono_font = self.frame.mono_font.clone();
        let border_color = if is_replace {
            theme.warning
        } else {
            theme.accent
        };
        let confirm_label = if is_replace {
            self.frame.i18n.t("plugin.local_import_replace_confirm")
        } else {
            self.frame.i18n.t("plugin.local_import_confirm")
        };

        let modern = self.frame.tokens.is_modern_shell();
        Some(
            div()
                .w_full()
                .rounded(px(if modern {
                    self.frame.tokens.radii.lg
                } else {
                    self.frame.tokens.radii.lg
                }))
                .border_1()
                .border_color(rgba((border_color << 8) | 0x66))
                .bg(rgb(theme.bg_card))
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
                                .child(ManagerStyle::render_lucide_icon(
                                    LucideIcon::FileArchive,
                                    16.0,
                                    rgb(border_color),
                                ))
                                .child(
                                    div()
                                        .text_size(px(self.frame.tokens.metrics.ui_text_sm))
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(rgb(theme.text_heading))
                                        .child(plugin_name),
                                )
                                .child(
                                    div()
                                        .rounded(px(self.frame.tokens.radii.sm))
                                        .border_1()
                                        .border_color(rgba((border_color << 8) | 0x66))
                                        .bg(rgba((border_color << 8) | 0x1a))
                                        .px(px(6.0))
                                        .py(px(1.0))
                                        .text_size(px(self.frame.tokens.metrics.ui_text_xs))
                                        .font_family(mono_font.clone())
                                        .text_color(rgb(border_color))
                                        .child(match &installed_version {
                                            Some(existing) => format!("v{existing} → v{version}"),
                                            None => format!("v{version}"),
                                        }),
                                )
                                .child(
                                    div()
                                        .rounded(px(self.frame.tokens.radii.sm))
                                        .bg(rgb(theme.bg_card))
                                        .px(px(6.0))
                                        .py(px(1.0))
                                        .text_size(px(self.frame.tokens.metrics.ui_text_xs))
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
                                            self.frame.i18n.t("common.actions.cancel"),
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
                                        this.host.dispatch(ManagerRequest::ConfirmImport, cx);
                                    }),
                                )),
                        ),
                )
                .when_some(description, |card, desc| {
                    card.child(
                        div()
                            .text_size(px(self.frame.tokens.metrics.ui_text_xs))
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
                        .text_size(px(self.frame.tokens.metrics.ui_text_xs))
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
                                    .text_size(px(self.frame.tokens.metrics.ui_text_xs))
                                    .text_color(rgb(theme.text_muted))
                                    .child(self.frame.i18n.t("plugin.local_import_permissions")),
                            )
                            .children(capabilities.into_iter().map(|cap| {
                                div()
                                    .rounded(px(self.frame.tokens.radii.sm))
                                    .border_1()
                                    .border_color(oxideterm_gpui_ui::chrome_seam_color(
                                        &self.frame.tokens,
                                        false,
                                    ))
                                    .bg(rgb(theme.bg_card))
                                    .px(px(6.0))
                                    .py(px(1.0))
                                    .text_size(px(self.frame.tokens.metrics.ui_text_xs))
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
        let transition = self.frame.transition;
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
                        this.host.dispatch(
                            ManagerRequest::TabChanged(native_plugin_manager_tab_index(tab)),
                            cx,
                        );
                        if tab == NativePluginManagerTab::Marketplace
                            && !this.host.offline(cx)
                            && matches!(
                                this.plugin_manager_state(cx).marketplace_load_state,
                                NativePluginMarketplaceLoadState::NotLoaded
                                    | NativePluginMarketplaceLoadState::Cached
                                    | NativePluginMarketplaceLoadState::Failed
                            )
                        {
                            this.host.dispatch(ManagerRequest::LoadCatalog, cx);
                        }
                    }
                    cx.notify();
                })
            },
        )
    }
}
