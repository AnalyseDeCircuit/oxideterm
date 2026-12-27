// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::plugin_entity::PluginWorkspaceEntity;
use gpui::{prelude::*, *};
use oxideterm_gpui_settings_view::plugin_manager::{
    Listing, PLUGIN_MANAGER_ROW_ACTION_SIZE,
    capabilities_label as native_plugin_registry_capabilities_label, plugin_manager_classic_border,
    plugin_manager_panel_fill, plugin_manager_theme_border_half,
};
use oxideterm_gpui_ui::{
    ActionSlotRowOptions, IconButtonOptions, StatusTone, SurfaceKind, SurfaceOptions,
    SurfacePadding, action_slot_row, icons::LucideIcon, semantic_surface,
};
use oxideterm_i18n::I18n;
use oxideterm_theme::ThemeTokens;
use std::rc::Rc;
// Tauri PluginManagerView uses text-[11px] for URL hints and legal copy.
const PLUGIN_MANAGER_HINT_TEXT_SIZE: f32 = 11.0;
// Keep row actions aligned with the installed-plugin list.
const PLUGIN_MANAGER_ACTION_ICON_SIZE: f32 = 14.0;
const PLUGIN_MANAGER_TW_ALPHA_30: u32 = 0x4d;
const PLUGIN_MANAGER_TW_ALPHA_40: u32 = 0x66;

pub struct ManagerStyle<'a> {
    pub tokens: ThemeTokens,
    pub i18n: &'a I18n,
}
impl ManagerStyle<'_> {
    fn plugin_page(&self) -> PluginPage<'_> {
        PluginPage {
            tokens: self.tokens,
            i18n: self.i18n,
        }
    }
    pub(super) fn render_lucide_icon(icon: LucideIcon, size: f32, color: Rgba) -> AnyElement {
        svg()
            .path(icon.path())
            .size(px(size))
            .text_color(color)
            .into_any_element()
    }
    fn render_loading_icon(&self, id: SharedString, size: f32, color: Rgba) -> AnyElement {
        oxideterm_gpui_ui::motion::animated_spinner(
            &self.tokens,
            id,
            svg()
                .path(LucideIcon::LoaderCircle.path())
                .size(px(size))
                .text_color(color),
        )
    }

    pub fn render_native_plugin_compatibility_notice(&self, has_background: bool) -> AnyElement {
        let theme = self.tokens.ui;
        let modern = self.tokens.is_modern_shell();
        let radius = if modern {
            self.tokens.radii.md
        } else {
            self.tokens.radii.md
        };
        div()
            .w_full()
            .min_w(px(0.0))
            .rounded(px(radius))
            .border_1()
            .border_color(if modern {
                oxideterm_gpui_ui::hairline_divider_color(&self.tokens, has_background)
            } else {
                plugin_manager_theme_border_half(theme.border, has_background)
            })
            .bg(if modern {
                if has_background {
                    plugin_manager_theme_alpha(theme.bg_secondary, 0x66)
                } else {
                    rgb(theme.bg_secondary)
                }
            } else {
                plugin_manager_panel_fill(theme.bg_panel, has_background)
            })
            .px(px(if modern { 14.0 } else { 12.0 }))
            .py(px(10.0))
            .flex()
            .items_start()
            .gap(px(10.0))
            .child(div().pt(px(2.0)).child(Self::render_lucide_icon(
                LucideIcon::Info,
                15.0,
                rgb(if modern {
                    theme.text_muted
                } else {
                    theme.accent
                }),
            )))
            .child(
                div()
                    .min_w(px(0.0))
                    .flex_1()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        div()
                            .text_size(px(self.tokens.metrics.ui_text_xs))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(rgb(theme.text))
                            .child(self.i18n.t("plugin.compatibility_title")),
                    )
                    .child(
                        div()
                            .text_size(px(PLUGIN_MANAGER_HINT_TEXT_SIZE))
                            .line_height(px(17.0))
                            .text_color(rgb(theme.text_muted))
                            .child(self.i18n.t("plugin.manager_compatibility_notice")),
                    ),
            )
            .into_any_element()
    }

    pub fn native_plugin_card_surface(&self, has_background: bool) -> Div {
        let modern = self.tokens.is_modern_shell();
        let card = semantic_surface(
            &self.tokens,
            SurfaceOptions::new(SurfaceKind::Inspector)
                .padding(SurfacePadding::Spacious)
                .has_background_image(has_background),
        )
        .border_color(if modern {
            oxideterm_gpui_ui::chrome_seam_color(&self.tokens, has_background)
        } else {
            plugin_manager_classic_border(self.tokens.ui.border, has_background)
        })
        .w_full()
        .min_w(px(0.0));
        if modern && !has_background {
            oxideterm_gpui_ui::theme_card_surface_shadow(card, &self.tokens)
        } else {
            card
        }
    }

    pub fn render_native_plugin_url_disclaimer(&self) -> AnyElement {
        let theme = self.tokens.ui;
        div()
            .w_full()
            .rounded(px(self.tokens.radii.lg))
            .border_1()
            .border_color(plugin_manager_theme_alpha(
                theme.border,
                PLUGIN_MANAGER_TW_ALPHA_40,
            ))
            .bg(plugin_manager_theme_alpha(
                theme.bg_panel,
                PLUGIN_MANAGER_TW_ALPHA_30,
            ))
            .p(px(16.0))
            .text_size(px(PLUGIN_MANAGER_HINT_TEXT_SIZE))
            .line_height(px(18.0))
            .text_color(rgb(theme.text_muted))
            .child(self.i18n.t("plugin.url_disclaimer"))
            .into_any_element()
    }

    pub fn render_native_plugin_manager_button(
        &self,
        icon: LucideIcon,
        label: String,
        disabled: bool,
        listener: impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let modern = self.tokens.is_modern_shell();
        let radius = if modern {
            self.tokens.radii.md
        } else {
            self.tokens.radii.md
        };
        let is_installed_check = disabled && matches!(icon, LucideIcon::CheckCircle);
        if is_installed_check {
            // Render already-installed state as a quiet status indicator rather
            // than a disabled button frame so primary Install/Update CTAs stand out.
            return div()
                .flex_none()
                .h(px(PLUGIN_MANAGER_ROW_ACTION_SIZE))
                .px(px(6.0))
                .flex()
                .items_center()
                .gap(px(5.0))
                .whitespace_nowrap()
                .text_size(px(self.tokens.metrics.ui_text_xs))
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(rgb(theme.text_secondary))
                .child(Self::render_lucide_icon(icon, 13.0, rgb(theme.success)))
                .child(label)
                .into_any_element();
        }
        div()
            .flex_none()
            .h(px(PLUGIN_MANAGER_ROW_ACTION_SIZE))
            .rounded(px(radius))
            .border_1()
            .border_color(if disabled {
                if modern {
                    oxideterm_gpui_ui::hairline_divider_color(&self.tokens, false)
                } else {
                    rgb(theme.border)
                }
            } else {
                rgb(theme.accent)
            })
            .bg(if disabled {
                if modern {
                    oxideterm_gpui_ui::control_soft_fill_color(&self.tokens)
                } else {
                    rgb(theme.bg_card)
                }
            } else {
                rgb(theme.accent)
            })
            .px(px(11.0))
            .flex()
            .items_center()
            .gap(px(6.0))
            .whitespace_nowrap()
            .text_size(px(self.tokens.metrics.ui_text_xs))
            .font_weight(gpui::FontWeight::MEDIUM)
            .text_color(rgb(if disabled {
                theme.text_muted
            } else {
                theme.accent_text
            }))
            .cursor(if disabled {
                CursorStyle::Arrow
            } else {
                CursorStyle::PointingHand
            })
            .when(!disabled, |button| {
                button
                    .hover(move |style| style.bg(rgb(theme.accent_hover)))
                    .on_mouse_down(MouseButton::Left, listener)
            })
            .child(Self::render_lucide_icon(
                icon,
                13.0,
                rgb(if disabled {
                    theme.text_muted
                } else {
                    theme.accent_text
                }),
            ))
            .child(label)
            .into_any_element()
    }

    pub fn render_native_plugin_manager_text_button(
        &self,
        label: String,
        disabled: bool,
        listener: impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let modern = self.tokens.is_modern_shell();
        let radius = if modern {
            self.tokens.radii.md
        } else {
            self.tokens.radii.md
        };
        let hover_bg = if modern {
            oxideterm_gpui_ui::control_soft_hover_color(&self.tokens)
        } else {
            rgb(theme.bg_hover)
        };
        div()
            .h(px(PLUGIN_MANAGER_ROW_ACTION_SIZE))
            .rounded(px(radius))
            .border_1()
            .border_color(if modern {
                oxideterm_gpui_ui::control_border_color(&self.tokens)
            } else {
                rgb(theme.border)
            })
            .bg(if modern {
                oxideterm_gpui_ui::control_soft_fill_color(&self.tokens)
            } else {
                rgb(theme.bg_card)
            })
            .px(px(11.0))
            .flex()
            .items_center()
            .text_size(px(self.tokens.metrics.ui_text_xs))
            .font_weight(gpui::FontWeight::MEDIUM)
            .text_color(rgb(if disabled {
                theme.text_muted
            } else {
                theme.text
            }))
            .cursor(if disabled {
                CursorStyle::Arrow
            } else {
                CursorStyle::PointingHand
            })
            .when(!disabled, |button| {
                button
                    .hover(move |style| style.bg(hover_bg))
                    .on_mouse_down(MouseButton::Left, listener)
            })
            .child(label)
            .into_any_element()
    }

    pub fn render_native_plugin_expanded_details(
        &self,
        plugin: &plugin_host::NativePluginInfo,
        has_background: bool,
        acp: impl FnOnce(&str) -> AnyElement,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let modern = self.tokens.is_modern_shell();
        let section_divider = if modern {
            oxideterm_gpui_ui::hairline_divider_color(&self.tokens, has_background)
        } else {
            plugin_manager_theme_border_half(theme.border, has_background)
        };
        let manifest = &plugin.manifest;
        let contribution_labels = native_plugin_contribution_labels(&self.i18n, manifest);
        let NativePluginPermissionDetails {
            capabilities: permission_capabilities,
            requires_review: permission_requires_review,
        } = native_plugin_permission_details(plugin);
        let main_entry = manifest
            .main
            .as_deref()
            .map(str::trim)
            .filter(|entry| !entry.is_empty() && *entry != "-")
            .map(ToOwned::to_owned);
        let required_version = manifest
            .engines
            .as_ref()
            .and_then(|engines| engines.oxideterm.clone());
        let chip_radius = if modern {
            self.tokens.radii.xs.min(6.0)
        } else {
            self.tokens.radii.sm
        };
        let section_label_color = if modern { theme.text_muted } else { theme.text };

        oxideterm_gpui_settings_view::plugin_manager::plugin_inset_details_tray(
            &self.tokens,
            has_background,
        )
        .mt(px(4.0))
        .flex()
        .flex_col()
        .gap(px(if modern { 10.0 } else { 8.0 }))
        .text_size(px(self.tokens.metrics.ui_text_xs))
        .line_height(px(18.0))
        .text_color(rgb(theme.text_muted))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(
                    self.plugin_page()
                        .detail(self.i18n.t("plugin.create_plugin_id"), manifest.id.clone()),
                )
                .when_some(main_entry, |details, entry| {
                    details.child(
                        self.plugin_page()
                            .detail(self.i18n.t("plugin.detail_entry"), entry),
                    )
                })
                .when_some(
                    manifest
                        .author
                        .as_deref()
                        .map(str::trim)
                        .filter(|author| !author.is_empty())
                        .map(ToOwned::to_owned),
                    |details, author| {
                        details.child(
                            self.plugin_page()
                                .detail(self.i18n.t("plugin.detail_author"), author),
                        )
                    },
                )
                .child(
                    self.plugin_page().license_detail_row(
                        manifest.license.as_deref(),
                        native_plugin_package_document_url(
                            &plugin.install_dir,
                            &["LICENSE", "LICENSE.md", "LICENSE.txt", "COPYING"],
                        )
                        .or_else(|| {
                            manifest
                                .license_url
                                .as_deref()
                                .and_then(native_plugin_safe_https_url)
                        }),
                        native_plugin_package_document_url(
                            &plugin.install_dir,
                            &[
                                "THIRD_PARTY_NOTICES.txt",
                                "THIRD_PARTY_NOTICES.md",
                                "THIRD_PARTY_NOTICES",
                                "NOTICE",
                                "NOTICES",
                                "licenses",
                            ],
                        ),
                    ),
                )
                .when_some(required_version, |details, version| {
                    details.child(self.plugin_page().detail(
                        self.i18n.t("plugin.detail_requires"),
                        format!("OxideTerm {version}"),
                    ))
                }),
        )
        .when(!contribution_labels.is_empty(), |panel| {
            panel.child(
                div()
                    .pt(px(if modern { 10.0 } else { 8.0 }))
                    .border_t_1()
                    .border_color(section_divider)
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        div()
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(rgb(section_label_color))
                            .child(self.i18n.t("plugin.detail_contributes")),
                    )
                    .child(
                        div()
                            .when(modern, |el| el.text_color(rgb(theme.text)))
                            .child(contribution_labels.join(" · ")),
                    ),
            )
        })
        .child(
            div()
                .pt(px(if modern { 10.0 } else { 8.0 }))
                .border_t_1()
                .border_color(section_divider)
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(
                    div()
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(rgb(section_label_color))
                        .child(self.i18n.t("plugin.detail_permissions")),
                )
                .when(permission_capabilities.is_empty(), |permissions| {
                    permissions.child(self.i18n.t("plugin.permission_none"))
                })
                .when(!permission_capabilities.is_empty(), |permissions| {
                    permissions.child(
                        div()
                            .min_w(px(0.0))
                            .flex()
                            .flex_wrap()
                            .gap(px(6.0))
                            .children(permission_capabilities.into_iter().map(|capability| {
                                let (label, is_trusted_process) = if capability
                                    == plugin_host::NATIVE_PLUGIN_TRUSTED_PROCESS_CAPABILITY
                                {
                                    (self.i18n.t("plugin.permission_trusted_process"), true)
                                } else {
                                    (capability, false)
                                };
                                let chip_bg = if is_trusted_process {
                                    plugin_manager_theme_alpha(
                                        theme.warning,
                                        if modern { 0x16 } else { 0x1a },
                                    )
                                } else if modern {
                                    oxideterm_gpui_ui::control_soft_fill_color(&self.tokens)
                                } else {
                                    rgb(theme.bg_card)
                                };
                                let chip_border = if is_trusted_process {
                                    plugin_manager_theme_alpha(
                                        theme.warning,
                                        if modern { 0x45 } else { 0x4d },
                                    )
                                } else if modern {
                                    oxideterm_gpui_ui::control_border_color(&self.tokens)
                                } else {
                                    section_divider
                                };
                                div()
                                    .rounded(px(chip_radius))
                                    .border_1()
                                    .border_color(chip_border)
                                    .bg(chip_bg)
                                    .px(px(if modern { 8.0 } else { 7.0 }))
                                    .py(px(if modern { 3.0 } else { 2.0 }))
                                    .flex()
                                    .items_center()
                                    .gap(px(5.0))
                                    .text_size(px(11.0))
                                    .line_height(px(15.0))
                                    .text_color(rgb(if is_trusted_process {
                                        theme.warning
                                    } else if modern {
                                        theme.text_secondary
                                    } else {
                                        theme.text
                                    }))
                                    .when(modern && is_trusted_process, |chip| {
                                        chip.child(Self::render_lucide_icon(
                                            LucideIcon::ShieldAlert,
                                            12.0,
                                            rgb(theme.warning),
                                        ))
                                    })
                                    .child(label)
                            })),
                    )
                })
                .when(permission_requires_review, |permissions| {
                    permissions.child(
                        div()
                            .mt(px(2.0))
                            .flex()
                            .items_start()
                            .gap(px(8.0))
                            .text_color(rgb(theme.warning))
                            .child(Self::render_lucide_icon(
                                LucideIcon::AlertTriangle,
                                14.0,
                                rgb(theme.warning),
                            ))
                            .child(
                                div()
                                    .min_w(px(0.0))
                                    .flex_1()
                                    .whitespace_normal()
                                    .child(self.i18n.t("plugin.permission_review_warning")),
                            ),
                    )
                }),
        )
        .when(
            plugin.runtime_plan.helper_entry("acp", "acp", 1).is_some(),
            |details| {
                details
                    .child(
                        div()
                            .min_w_0()
                            .whitespace_normal()
                            .text_color(rgb(theme.text_muted))
                            .child(self.i18n.t("plugin.acp_setup_hint")),
                    )
                    .child(acp(&manifest.id))
            },
        )
        .into_any_element()
    }

    pub fn render_plugin_sidebar_placeholder(&self) -> AnyElement {
        let theme = self.tokens.ui;
        div()
            .flex_1()
            .w_full()
            .flex()
            .flex_col()
            .items_center()
            .px(px(self.tokens.metrics.empty_sidebar_padding_x))
            .text_color(rgb(theme.text_muted))
            .child(
                div()
                    .w_full()
                    .h(px(self.tokens.metrics.empty_sidebar_height))
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .child(div().mb_3().child(Self::render_lucide_icon(
                        LucideIcon::Puzzle,
                        self.tokens.metrics.empty_sidebar_icon_size,
                        rgb(theme.text_muted),
                    )))
                    .child(
                        div()
                            .w_full()
                            .text_center()
                            .text_size(px(self.tokens.metrics.empty_sidebar_title_font_size))
                            .text_color(rgb(theme.text_muted))
                            .child(self.i18n.t("plugin.native_sidebar_empty_title")),
                    )
                    .child(
                        div()
                            .mt_1()
                            .w_full()
                            .text_center()
                            .text_size(px(self.tokens.metrics.empty_sidebar_subtitle_font_size))
                            .text_color(rgb(theme.text_muted))
                            .child(self.i18n.t("plugin.native_sidebar_empty_description")),
                    ),
            )
            .into_any_element()
    }
}
pub enum ManagerAction {
    Details(String),
    Cancel(Option<String>),
    RetryHistory(String),
    Install {
        expected_id: String,
        release: (String, Option<u64>),
        download_url: Zeroizing<String>,
        checksum: String,
        overwrite: bool,
    },
}
pub type ButtonListener = Box<dyn Fn(&MouseDownEvent, &mut Window, &mut App)>;
pub struct ManagerView<'a> {
    pub style: ManagerStyle<'a>,
    pub entity: &'a PluginWorkspaceEntity,
    pub dispatch: Rc<dyn Fn(ManagerAction, &mut App)>,
    pub button: Box<
        dyn Fn(
                LucideIcon,
                f32,
                Rgba,
                IconButtonOptions,
                String,
                &'static str,
                ButtonListener,
            ) -> AnyElement
            + 'a,
    >,
}
impl<'a> std::ops::Deref for ManagerView<'a> {
    type Target = ManagerStyle<'a>;
    fn deref(&self) -> &Self::Target {
        &self.style
    }
}
impl ManagerView<'_> {
    pub fn render_native_plugin_marketplace_row(
        &self,
        entry: &plugin_host::NativePluginRegistryEntry,
        installed_version: Option<&str>,
        has_background: bool,
    ) -> (bool, AnyElement) {
        let theme = self.tokens.ui;
        let listing = self.entity.manager_state().listing(entry);
        let entry = &listing.entry;
        let newer_requirement = listing.newer.as_ref().map(|(version, requirement)| {
            self.i18n
                .t("plugin.marketplace_newer_requires")
                .replace("{{version}}", version)
                .replace("{{requirement}}", requirement)
        });
        let installed_version = installed_version.map(str::to_owned);
        let host_supported = !entry.packages.is_empty();
        let version_supported =
            plugin_host::NativePluginRegistry::registry_entry_supports_current_version(entry);
        let update_available = host_supported
            && version_supported
            && installed_version.as_deref().is_some_and(|v| {
                plugin_host::NativePluginRegistry::registry_entry_is_update(entry, v)
            });
        let package_verified = entry
            .packages
            .first()
            .is_some_and(|package| !package.checksum.trim().is_empty());
        let installed = installed_version.is_some();
        let action_disabled = self.entity.manager_state().catalog_preview
            || !host_supported
            || !version_supported
            || !package_verified
            || (installed && !update_available)
            || self
                .entity
                .manager_state()
                .pending_overwrite
                .as_ref()
                .is_some_and(|pending| pending.expected_id.as_deref() == Some(&entry.id));
        let retry_history = entry.history_pending()
            && self
                .entity
                .manager_state()
                .failed_histories
                .contains(&entry.id);
        let failed = retry_history
            || self
                .entity
                .manager_state()
                .failed_install_ids
                .contains(&entry.id);
        let (action_label, action_icon) = if failed {
            (self.i18n.t("common.actions.retry"), LucideIcon::RefreshCw)
        } else if update_available {
            (self.i18n.t("plugin.update"), LucideIcon::RefreshCw)
        } else if installed {
            (self.i18n.t("plugin.installed"), LucideIcon::CheckCircle)
        } else {
            (self.i18n.t("plugin.install"), LucideIcon::Download)
        };
        let availability = if entry.history_pending() {
            Some((
                self.i18n.t(
                    if self
                        .entity
                        .manager_state()
                        .failed_histories
                        .contains(&entry.id)
                    {
                        "plugin.marketplace_load_error"
                    } else {
                        "plugin.loading_marketplace"
                    },
                ),
                StatusTone::Info,
            ))
        } else if !host_supported {
            Some((
                self.i18n.t("plugin.marketplace_platform_unavailable"),
                StatusTone::Warning,
            ))
        } else if !version_supported {
            Some((
                entry
                    .min_oxideterm_version
                    .as_ref()
                    .map(|version| {
                        self.i18n
                            .t("plugin.marketplace_requires_version")
                            .replace("{{version}}", version)
                    })
                    .unwrap_or_else(|| self.i18n.t("plugin.marketplace_incompatible")),
                StatusTone::Warning,
            ))
        } else if !package_verified {
            Some((
                self.i18n.t("plugin.marketplace_unverified"),
                StatusTone::Error,
            ))
        } else {
            None
        };
        let expanded = self
            .entity
            .manager_state()
            .marketplace_expanded_ids
            .contains(&entry.id);
        let detail_id = entry.id.clone();
        let expected_id = entry.id.clone();
        let version = entry.version.clone();
        let package_for_install = listing.clone();
        let homepage = entry
            .homepage
            .as_deref()
            .and_then(native_plugin_safe_https_url);
        let header_action = Some(
            (self.button)(
                if expanded {
                    LucideIcon::ChevronDown
                } else {
                    LucideIcon::ChevronRight
                },
                self.tokens.metrics.ui_menu_icon_size,
                rgb(theme.text_muted),
                oxideterm_gpui_ui::IconButtonOptions::compact(PLUGIN_MANAGER_ROW_ACTION_SIZE),
                self.i18n.t(if expanded {
                    "plugin.hide_details"
                } else {
                    "plugin.show_details"
                }),
                "plugin-marketplace-details",
                Box::new({
                    let dispatch = self.dispatch.clone();
                    move |_, _, cx| dispatch(ManagerAction::Details(detail_id.clone()), cx)
                }),
            )
            .into_any_element(),
        );
        let actions = vec![
            self.render_native_plugin_install_activity(Some(&entry.id))
                .unwrap_or_else(|| {
                    self.render_native_plugin_manager_button(
                        action_icon,
                        action_label,
                        action_disabled && !retry_history,
                        {
                            let dispatch = self.dispatch.clone();
                            move |_, _, cx| {
                                if retry_history {
                                    dispatch(ManagerAction::RetryHistory(expected_id.clone()), cx);
                                } else if let Some(package) =
                                    package_for_install.entry.packages.first().cloned()
                                {
                                    dispatch(
                                        ManagerAction::Install {
                                            expected_id: expected_id.clone(),
                                            release: (version.clone(), package.size),
                                            download_url: Zeroizing::new(package.download_url),
                                            checksum: package.checksum,
                                            overwrite: installed,
                                        },
                                        cx,
                                    )
                                }
                            }
                        },
                    )
                }),
        ];

        let notice = newer_requirement
            .map(|message| (message, theme.warning))
            .or_else(|| {
                availability.map(|(message, tone)| {
                    (
                        message,
                        if tone == StatusTone::Error {
                            theme.error
                        } else {
                            theme.warning
                        },
                    )
                })
            });
        let element = self.plugin_page().listing(
            Listing {
                entry,
                expanded,
                installed_version,
                update_available,
                homepage,
                license_url: entry
                    .license_url
                    .as_deref()
                    .and_then(native_plugin_safe_https_url),
                failed,
                notice,
                header_action,
                actions,
            },
            has_background,
        );
        (expanded, element)
    }

    pub fn render_native_plugin_update_row(
        &self,
        entry: &plugin_host::NativePluginRegistryEntry,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let package = plugin_host::NativePluginRegistry::resolve_registry_package(entry).ok();
        let expected_id = entry.id.clone();
        let version = entry.version.clone();
        let package_available = package
            .as_ref()
            .is_some_and(|package| !package.checksum.trim().is_empty());
        let capabilities = native_plugin_registry_capabilities_label(&self.i18n, entry);
        div()
            .id(format!("plugin-update-row-{}", entry.id))
            .w_full()
            .rounded(px(self.tokens.radii.md))
            .border_1()
            .border_color(oxideterm_gpui_ui::control_border_color(&self.tokens))
            .bg(rgb(theme.bg_card))
            .p(px(10.0))
            .child(action_slot_row(
                &self.tokens,
                ActionSlotRowOptions::new().gap(10.0),
                None,
                div()
                    .flex()
                    .flex_col()
                    .gap(px(3.0))
                    .child(
                        div()
                            .text_size(px(self.tokens.metrics.ui_text_sm))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(rgb(theme.text))
                            .child(format!("{} v{}", entry.name, entry.version)),
                    )
                    .when_some(entry.description.as_ref(), |label, description| {
                        label.child(
                            div()
                                .text_size(px(self.tokens.metrics.ui_text_xs))
                                .line_height(px(18.0))
                                .text_color(rgb(theme.text_muted))
                                .child(description.clone()),
                        )
                    })
                    .when_some(capabilities, |label, capabilities| {
                        label.child(
                            div()
                                .text_size(px(self.tokens.metrics.ui_text_xs))
                                .line_height(px(18.0))
                                .text_color(rgb(theme.text_muted))
                                .child(capabilities),
                        )
                    })
                    .into_any_element(),
                vec![
                    self.render_native_plugin_install_activity(Some(&entry.id))
                        .unwrap_or_else(|| {
                            self.render_native_plugin_manager_button(
                                LucideIcon::Download,
                                self.i18n.t("plugin.update"),
                                !package_available,
                                {
                                    let dispatch = self.dispatch.clone();
                                    move |_, _, cx| {
                                        if let Some(package) = package.clone() {
                                            dispatch(
                                                ManagerAction::Install {
                                                    expected_id: expected_id.clone(),
                                                    release: (version.clone(), package.size),
                                                    download_url: Zeroizing::new(
                                                        package.download_url,
                                                    ),
                                                    checksum: package.checksum,
                                                    overwrite: false,
                                                },
                                                cx,
                                            )
                                        }
                                    }
                                },
                            )
                        }),
                ],
            ))
            .into_any_element()
    }

    pub fn render_native_plugin_install_activity(&self, id: Option<&str>) -> Option<AnyElement> {
        let manager = self.entity.manager_state();
        let active = manager
            .active_install
            .as_ref()
            .is_some_and(|active| active.expected_id.as_deref() == id);
        let position = manager
            .install_queue
            .iter()
            .position(|request| request.expected_id.as_deref() == id);
        let preparation =
            position.and_then(|index| manager.install_queue[index].preparation.as_ref());
        if !active && position.is_none() {
            return None;
        }
        let color = rgb(self.tokens.ui.accent);
        let id = id.map(str::to_owned);
        let content = div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(self.tokens.spacing.two))
            .text_size(px(self.tokens.metrics.ui_text_xs))
            .text_color(color);
        if active {
            Some(
                content
                    .child(self.render_loading_icon(
                        SharedString::from(format!(
                            "plugin-install-{}",
                            id.as_deref().unwrap_or("url")
                        )),
                        PLUGIN_MANAGER_ACTION_ICON_SIZE,
                        color,
                    ))
                    .child(self.i18n.t("plugin.installing"))
                    .into_any_element(),
            )
        } else {
            Some(
                content
                    .child(match preparation {
                        Some(job) if job.ready.is_some() => self.i18n.t("plugin.install_ready"),
                        Some(job) => match job.progress {
                            Some((done, Some(total))) if total > 0 => format!(
                                "{} {}%",
                                self.i18n.t("plugin.install_downloading"),
                                (done * 100 / total).min(100)
                            ),
                            Some((done, _)) => format!(
                                "{} {}",
                                self.i18n.t("plugin.install_downloading"),
                                format_local_archive_size(done)
                            ),
                            None => self.i18n.t("plugin.install_downloading"),
                        },
                        None => self
                            .i18n
                            .t("plugin.install_queued")
                            .replace("{{position}}", &(position.unwrap() + 1).to_string()),
                    })
                    .child((self.button)(
                        LucideIcon::X,
                        PLUGIN_MANAGER_ACTION_ICON_SIZE,
                        color,
                        oxideterm_gpui_ui::IconButtonOptions::compact(
                            PLUGIN_MANAGER_ROW_ACTION_SIZE,
                        ),
                        self.i18n.t("common.actions.cancel"),
                        "plugin-cancel-install",
                        Box::new({
                            let dispatch = self.dispatch.clone();
                            move |_, _, cx| {
                                dispatch(ManagerAction::Cancel(id.clone()), cx);
                                cx.stop_propagation();
                            }
                        }),
                    ))
                    .into_any_element(),
            )
        }
    }

    pub fn render_native_plugin_manager_status(&self) -> Option<AnyElement> {
        let theme = self.tokens.ui;
        let manager = self.entity.manager_state();
        let queue_message = (!manager.install_queue.is_empty()).then(|| {
            self.i18n
                .t("plugin.install_queue_count")
                .replace("{{count}}", &manager.install_queue.len().to_string())
        });
        let (icon, color, message) = if let Some(active) = &manager.active_install {
            let name = active
                .name
                .clone()
                .or_else(|| active.expected_id.clone())
                .unwrap_or_else(|| self.i18n.t("plugin.url_install_title"));
            let mut message = self
                .i18n
                .t("plugin.installing_named")
                .replace("{{name}}", &name);
            if let Some(queued) = queue_message {
                message.push_str(" · ");
                message.push_str(&queued);
            }
            (LucideIcon::LoaderCircle, theme.accent, message)
        } else if let Some(queued) = queue_message {
            (LucideIcon::Clock, theme.text_muted, queued)
        } else {
            match &manager.operation_status {
                // The dedicated disclaimer card below already owns the idle-state guidance.
                NativePluginManagerOperationStatus::Idle => return None,
                NativePluginManagerOperationStatus::Busy(message) => {
                    (LucideIcon::RefreshCw, theme.warning, message.clone())
                }
                NativePluginManagerOperationStatus::Success(message) => {
                    (LucideIcon::CheckCircle, theme.success, message.clone())
                }
                NativePluginManagerOperationStatus::Error(message) => {
                    (LucideIcon::ShieldAlert, theme.error, message.clone())
                }
            }
        };
        Some(
            div()
                .w_full()
                .flex()
                .items_center()
                .gap(px(8.0))
                .text_size(px(self.tokens.metrics.ui_text_xs))
                .line_height(px(18.0))
                .text_color(rgb(color))
                .child(ManagerStyle::render_lucide_icon(icon, 14.0, rgb(color)))
                .child(message)
                .into_any_element(),
        )
    }
}
