// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;

impl ManagerPanel {
    pub(super) fn render_native_plugin_installed_card(
        &self,
        has_background: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (tags, plugin_rows, diagnostics, installed_filter_active) = {
            let plugins = self.plugin_entity.read(cx);
            let registry = plugins.registry_snapshot();
            let manager = plugins.manager_state();
            let tag_index = native_plugin_tag_index(&manager.marketplace_entries);
            let mut all_tags = Vec::new();
            let plugin_rows = registry
                .plugins()
                .iter()
                .filter_map(|plugin| {
                    let id = plugin.manifest.id.as_str();
                    let values = tag_index
                        .get(id)
                        .copied()
                        .unwrap_or_else(|| registry.installed_tags(plugin));
                    all_tags.extend(values.iter().map(String::as_str));
                    native_plugin_tag_matches(values, manager.installed_tag.as_deref())
                        .then(|| (plugin.clone(), values.to_vec()))
                })
                .collect::<Vec<_>>();
            let tags = native_plugin_filter_tags(all_tags.into_iter());
            let diagnostics = registry
                .diagnostics()
                .iter()
                .filter(|diagnostic| {
                    native_plugin_diagnostic_is_visible(
                        diagnostic,
                        &manager.dismissed_diagnostic_keys,
                    )
                })
                .cloned()
                .collect::<Vec<_>>();
            (
                tags,
                plugin_rows,
                diagnostics,
                manager.installed_tag.is_some(),
            )
        };
        let card = self
            .plugin_page()
            .installed(
                self.render_plugin_tag_filter(NativePluginManagerTab::Installed, tags, cx),
                has_background,
            )
            .when(
                self.plugin_manager_state(cx).installed_tag.as_deref() == Some("acp"),
                |card| card.child(self.host.control(ManagerControl::AcpSettings, cx)),
            );
        let range = self.update_plugin_manager_state(cx, |manager| {
            manager.pagination[0].range(plugin_rows.len())
        });

        if plugin_rows.is_empty() && diagnostics.is_empty() {
            return self.plugin_page().empty_installed(
                card,
                installed_filter_active,
                "plugin.empty_description",
                has_background,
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
                .gap(px(10.0))
                .children(plugin_rows[range].iter().map(|(plugin, row_tags)| {
                    self.render_native_plugin_registry_row(plugin, row_tags, has_background, cx)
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

    pub(super) fn render_native_plugin_diagnostic_row(
        &self,
        diagnostic: &plugin_host::NativePluginDiagnostic,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.frame.tokens.ui;
        let diagnostic_key = NativePluginDiagnosticKey::from(diagnostic);
        let title = diagnostic
            .plugin_id
            .clone()
            .unwrap_or_else(|| diagnostic.plugin_dir.display().to_string());
        let message = native_plugin_diagnostic_message(&self.frame.i18n, &diagnostic.message);
        div()
            .w_full()
            .rounded(px(self.frame.tokens.radii.md))
            .border_1()
            .border_color(rgb(theme.error))
            .bg(rgb(theme.bg_panel))
            .p(px(14.0))
            .child(action_slot_row(
                &self.frame.tokens,
                ActionSlotRowOptions::new().align_start().gap(10.0),
                Some(ManagerStyle::render_lucide_icon(
                    LucideIcon::AlertTriangle,
                    16.0,
                    rgb(theme.error),
                )),
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .text_size(px(self.frame.tokens.metrics.ui_text_sm))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(rgb(theme.text))
                            .child(title),
                    )
                    .child(
                        div()
                            .text_size(px(self.frame.tokens.metrics.ui_text_xs))
                            .line_height(px(18.0))
                            .text_color(rgb(theme.error))
                            .child(message),
                    )
                    .into_any_element(),
                vec![self.render_native_plugin_row_icon_button(
                    LucideIcon::X,
                    theme.text_muted,
                    Some(cx.listener(move |this, _event, _window, cx| {
                        this.update_plugin_manager_state(cx, |manager| {
                            manager
                                .dismissed_diagnostic_keys
                                .insert(diagnostic_key.clone());
                            // Re-measure only the installed/browse content row after its alert count changes.
                            manager.section_list_state.splice(
                                PLUGIN_MANAGER_TABBED_CONTENT_SECTION_INDEX
                                    ..PLUGIN_MANAGER_TABBED_CONTENT_SECTION_INDEX + 1,
                                1,
                            );
                        });
                        cx.stop_propagation();
                        cx.notify();
                    })),
                )],
            ))
            .into_any_element()
    }

    pub(super) fn render_native_plugin_registry_row(
        &self,
        plugin: &plugin_host::NativePluginInfo,
        tags: &[String],
        has_background: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.frame.tokens.ui;
        let is_background_pack = plugin
            .manifest
            .contributes
            .as_ref()
            .is_some_and(|value| value.backgrounds.is_some());
        let (state_label, state_tone) = native_plugin_status_badge(&self.frame.i18n, plugin);
        let state_label = if is_background_pack
            && !plugin_host::native_plugin_state_is_error_like(plugin.state)
        {
            self.frame.i18n.t("plugin.installed")
        } else {
            state_label
        };
        let error_message = native_plugin_visible_error(&self.frame.i18n, plugin);
        let is_expanded = self
            .plugin_manager_state(cx)
            .expanded_plugin_ids
            .contains(&plugin.manifest.id);
        let is_active = plugin_host::native_plugin_state_is_active_like(plugin.state);
        let is_disabled = plugin.state == plugin_host::NativePluginState::Disabled;
        let is_error = plugin_host::native_plugin_state_is_error_like(plugin.state);
        let next_enabled = if !is_active && !is_disabled {
            false
        } else {
            is_disabled
        };
        let toggle_color = if next_enabled {
            theme.text_muted
        } else if is_active {
            theme.success
        } else {
            theme.text_muted
        };
        let plugin_id = plugin.manifest.id.clone();
        let plugin_name = plugin.manifest.name.clone();
        let expand_plugin_id = plugin.manifest.id.clone();
        let uninstall_plugin_id = plugin.manifest.id.clone();
        let reload_plugin_name = plugin.manifest.name.clone();
        let locked = self
            .plugin_entity
            .read(cx)
            .plugin_change_in_flight(&plugin.manifest.id);
        let install_activity = self
            .manager_view(cx)
            .render_native_plugin_install_activity(Some(&plugin.manifest.id));
        let (icon, icon_tint) = if is_background_pack {
            (LucideIcon::Image, theme.accent)
        } else {
            oxideterm_gpui_settings_view::plugin_manager::plugin_category_icon_and_color(
                &self.frame.tokens,
                tags,
            )
        };
        let modern = self.frame.tokens.is_modern_shell();
        let pill_colors =
            oxideterm_gpui_ui::status_pill_colors(&self.frame.tokens, state_tone, false);
        let mut row = oxideterm_gpui_settings_view::plugin_manager::plugin_card_container(
            &self.frame.tokens,
            has_background,
        )
        .id(format!("plugin-installed-row-{}", plugin.manifest.id))
        .w_full()
        .min_w_0()
        .px(px(if modern { 16.0 } else { 12.0 }))
        .py(px(if modern { 14.0 } else { 10.0 }))
        .flex()
        .flex_col()
        .gap(px(self.frame.tokens.spacing.two))
        .when(is_disabled, |card| card.opacity(0.84))
        .child(
            div()
                .w_full()
                .flex()
                .items_start()
                .gap(px(self.frame.tokens.spacing.three))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .overflow_hidden()
                        .flex()
                        .items_start()
                        .gap(px(if modern { 12.0 } else { 10.0 }))
                        .child(
                            oxideterm_gpui_settings_view::plugin_manager::plugin_icon_tile(
                                &self.frame.tokens,
                                icon,
                                icon_tint,
                            ),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.0))
                                .overflow_hidden()
                                .flex()
                                .flex_col()
                                .gap(px(self.frame.tokens.spacing.one))
                                .child(
                                    div()
                                        .flex()
                                        .flex_wrap()
                                        .items_center()
                                        .gap(px(self.frame.tokens.spacing.two))
                                        .child(
                                            div()
                                                .min_w(px(0.0))
                                                .truncate()
                                                .text_size(px(self.frame.tokens.metrics.ui_text_sm))
                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                .text_color(rgb(theme.text_heading))
                                                .child(plugin.manifest.name.clone()),
                                        )
                                        .child(if modern {
                                            div()
                                                .flex_none()
                                                .text_size(px(11.0))
                                                .font_features(
                                                    oxideterm_gpui_ui::tabular_nums_features(),
                                                )
                                                .text_color(rgb(theme.text_muted))
                                                .child(format!("v{}", plugin.manifest.version))
                                        } else {
                                            div()
                                                .flex_none()
                                                .rounded(px(self.frame.tokens.radii.sm))
                                                .border_1()
                                                .border_color(
                                                    oxideterm_gpui_settings_view::plugin_manager::plugin_manager_theme_border_half(
                                                        theme.border,
                                                        has_background,
                                                    ),
                                                )
                                                .bg(rgb(theme.bg_panel))
                                                .px(px(6.0))
                                                .py(px(1.0))
                                                .text_size(px(11.0))
                                                .font_features(
                                                    oxideterm_gpui_ui::tabular_nums_features(),
                                                )
                                                .text_color(rgb(theme.text_muted))
                                                .child(format!("v{}", plugin.manifest.version))
                                        })
                                        .child(if modern {
                                            div()
                                                .flex_none()
                                                .rounded(px(self
                                                    .frame
                                                    .tokens
                                                    .radii
                                                    .modern_capsule(18.0)))
                                                .bg(pill_colors.background)
                                                .px(px(7.0))
                                                .py(px(1.0))
                                                .text_size(px(11.0))
                                                .font_weight(gpui::FontWeight::MEDIUM)
                                                .text_color(pill_colors.text)
                                                .child(state_label)
                                        } else {
                                            div()
                                                .flex_none()
                                                .rounded(px(self.frame.tokens.radii.sm))
                                                .border_1()
                                                .border_color(pill_colors.border)
                                                .bg(pill_colors.background)
                                                .px(px(6.0))
                                                .py(px(1.0))
                                                .text_size(px(11.0))
                                                .font_weight(gpui::FontWeight::MEDIUM)
                                                .text_color(pill_colors.text)
                                                .child(state_label)
                                        }),
                                )
                                .child(
                                    div()
                                        .min_w(px(0.0))
                                        .when(!is_expanded, |description| description.line_clamp(2))
                                        .text_size(px(self.frame.tokens.metrics.ui_text_xs))
                                        .line_height(px(18.0))
                                        .text_color(rgb(theme.text_muted))
                                        .child(
                                            plugin
                                                .manifest
                                                .description
                                                .clone()
                                                .unwrap_or_else(|| plugin.manifest.id.clone()),
                                        ),
                                )
                                .when(is_background_pack, |description| {
                                    description.child(
                                        div()
                                            .text_size(px(self.frame.tokens.metrics.ui_text_xs))
                                            .text_color(rgb(theme.text_muted))
                                            .child(
                                                self.frame.i18n.t("plugin.background_pack_hint"),
                                            ),
                                    )
                                }),
                        ),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_end()
                        .gap(px(self.frame.tokens.spacing.two))
                        .when_some(install_activity, |actions, activity| {
                            actions.child(activity)
                        })
                        .child((self.manager_view(cx).button)(
                            if is_expanded {
                                LucideIcon::ChevronDown
                            } else {
                                LucideIcon::ChevronRight
                            },
                            self.frame.tokens.metrics.ui_menu_icon_size,
                            rgb(theme.text_muted),
                            oxideterm_gpui_ui::IconButtonOptions::compact(
                                PLUGIN_MANAGER_ROW_ACTION_SIZE,
                            ),
                            self.frame.i18n.t(if is_expanded {
                                "plugin.hide_details"
                            } else {
                                "plugin.show_details"
                            }),
                            "plugin-installed-details",
                            Box::new(cx.listener(move |this, _event, _window, cx| {
                                this.update_plugin_manager_state(cx, |manager| {
                                    if !manager.expanded_plugin_ids.insert(expand_plugin_id.clone())
                                    {
                                        manager.expanded_plugin_ids.remove(&expand_plugin_id);
                                    }
                                });
                                cx.stop_propagation();
                                cx.notify();
                            })),
                        ))
                        .when(!is_background_pack && (is_error || is_active), |right| {
                            right.child(self.render_native_plugin_row_icon_button(
                                LucideIcon::RefreshCw,
                                theme.text_muted,
                                (!locked).then_some(cx.listener(
                                    move |this, _event, _window, cx| {
                                        this.host.dispatch(ManagerRequest::Refresh, cx);
                                        this.host.dispatch(
                                            ManagerRequest::Bootstrap { stop_et: false },
                                            cx,
                                        );
                                        let success_template =
                                            this.frame.i18n.t("plugin.reload_success");
                                        this.update_plugin_manager_state(cx, |manager| {
                                            manager.operation_status =
                                                NativePluginManagerOperationStatus::Success(
                                                    success_template
                                                        .replace("{{name}}", &reload_plugin_name),
                                                );
                                        });
                                        cx.stop_propagation();
                                        cx.notify();
                                    },
                                )),
                            ))
                        })
                        .when(!is_background_pack, |actions| {
                            actions.child(self.render_native_plugin_row_icon_button(
                                LucideIcon::Power,
                                toggle_color,
                                (!locked).then_some(cx.listener(
                                    move |this, _event, _window, cx| {
                                        let result =
                                            this.plugin_entity.update(cx, |plugins, _cx| {
                                                plugins.set_plugin_enabled(
                                                    &plugin_id,
                                                    next_enabled,
                                                    _cx,
                                                )
                                            });
                                        if let Err(error) = result {
                                            this.update_plugin_manager_state(cx, |manager| {
                                                manager.operation_status =
                                                    NativePluginManagerOperationStatus::Error(
                                                        error.clone(),
                                                    );
                                            });
                                            this.plugin_entity.update(cx, |plugins, _cx| {
                                                plugins
                                                    .registry_mut()
                                                    .record_manager_error(plugin_id.clone(), error);
                                            });
                                        } else {
                                            this.host.dispatch(
                                                ManagerRequest::Bootstrap {
                                                    stop_et: !next_enabled
                                                        && plugin_id == "com.oxideterm.terminal.et",
                                                },
                                                cx,
                                            );
                                            let success_key = if next_enabled {
                                                "plugin.enable_success"
                                            } else {
                                                "plugin.disable_success"
                                            };
                                            let message = this
                                                .frame
                                                .i18n
                                                .t(success_key)
                                                .replace("{{name}}", &plugin_name);
                                            this.update_plugin_manager_state(cx, |manager| {
                                                manager.operation_status =
                                                    NativePluginManagerOperationStatus::Success(
                                                        message,
                                                    );
                                            });
                                        }
                                        cx.stop_propagation();
                                        cx.notify();
                                    },
                                )),
                            ))
                        })
                        .child(self.render_native_plugin_row_icon_button(
                            LucideIcon::Trash2,
                            theme.text_muted,
                            (!locked).then_some(cx.listener(move |this, _event, _window, cx| {
                                this.host.dispatch(
                                    ManagerRequest::Uninstall(uninstall_plugin_id.clone()),
                                    cx,
                                );
                                cx.stop_propagation();
                                cx.notify();
                            })),
                        )),
                ),
        );
        if let Some(error_message) = error_message {
            let copy_error_message = error_message.clone();
            row = row.child(
                div()
                    .ml(px(self.frame.tokens.metrics.ui_menu_icon_size
                        + self.frame.tokens.spacing.three))
                    .rounded(px(self.frame.tokens.radii.md))
                    .border_1()
                    .border_color(plugin_manager_palette_alpha(
                        theme.error,
                        PLUGIN_MANAGER_TW_ALPHA_20,
                    ))
                    .bg(plugin_manager_palette_alpha(
                        theme.error,
                        PLUGIN_MANAGER_TW_ALPHA_10,
                    ))
                    .px(px(12.0))
                    .py(px(10.0))
                    .flex()
                    .items_start()
                    .gap(px(8.0))
                    .text_size(px(self.frame.tokens.metrics.ui_text_xs))
                    .line_height(px(18.0))
                    .text_color(rgb(theme.error))
                    .child(ManagerStyle::render_lucide_icon(
                        LucideIcon::AlertTriangle,
                        14.0,
                        rgb(theme.error),
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .whitespace_normal()
                            .child(error_message),
                    )
                    .child(self.render_native_plugin_row_icon_button(
                        LucideIcon::Copy,
                        theme.error,
                        Some(cx.listener(move |this, _event, _window, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(
                                copy_error_message.clone(),
                            ));
                            let message = this.frame.i18n.t("plugin.error_copied");
                            this.update_plugin_manager_state(cx, |manager| {
                                manager.operation_status =
                                    NativePluginManagerOperationStatus::Success(message);
                            });
                            cx.stop_propagation();
                            cx.notify();
                        })),
                    )),
            );
        }
        if is_expanded {
            row = row.child(self.manager_style().render_native_plugin_expanded_details(
                plugin,
                has_background,
                |id| {
                    self.host
                        .control(ManagerControl::PluginSettings(id.to_owned()), cx)
                },
            ));
        }
        row.into_any_element()
    }
}
