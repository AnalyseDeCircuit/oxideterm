// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;

impl WorkspaceApp {
    pub(super) fn render_native_plugin_diagnostic_row(
        &self,
        diagnostic: &plugin_host::NativePluginDiagnostic,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let diagnostic_key = NativePluginDiagnosticKey::from(diagnostic);
        let title = diagnostic
            .plugin_id
            .clone()
            .unwrap_or_else(|| diagnostic.plugin_dir.display().to_string());
        let message = native_plugin_diagnostic_message(&self.i18n, &diagnostic.message);
        div()
            .w_full()
            .rounded(px(self.tokens.radii.md))
            .border_1()
            .border_color(rgb(theme.error))
            .bg(rgb(theme.bg_panel))
            .p(px(14.0))
            .child(action_slot_row(
                &self.tokens,
                ActionSlotRowOptions::new().align_start().gap(10.0),
                Some(Self::render_lucide_icon(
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
                            .text_size(px(self.tokens.metrics.ui_text_sm))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(rgb(theme.text))
                            .child(title),
                    )
                    .child(
                        div()
                            .text_size(px(self.tokens.metrics.ui_text_xs))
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
        has_background: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let is_background_pack = plugin
            .manifest
            .contributes
            .as_ref()
            .is_some_and(|value| value.backgrounds.is_some());
        let (state_label, state_tone) = native_plugin_status_badge(&self.i18n, plugin);
        let state_label = if is_background_pack
            && !plugin_host::native_plugin_state_is_error_like(plugin.state)
        {
            self.i18n.t("plugin.installed")
        } else {
            state_label
        };
        let error_message = native_plugin_visible_error(&self.i18n, plugin);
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
        let mut row = div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(self.tokens.spacing.two))
            .py(px(self.tokens.spacing.three))
            .border_b_1()
            .border_color(plugin_manager_theme_border_half(
                theme.border,
                has_background,
            ))
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_start()
                    .gap(px(self.tokens.spacing.three))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .overflow_hidden()
                            .flex()
                            .items_start()
                            .gap(px(self.tokens.spacing.three))
                            .child(div().flex_shrink_0().child(Self::render_lucide_icon(
                                if is_background_pack {
                                    LucideIcon::Image
                                } else {
                                    LucideIcon::Puzzle
                                },
                                self.tokens.metrics.ui_menu_icon_size,
                                rgb(theme.text_muted),
                            )))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .overflow_hidden()
                                    .flex()
                                    .flex_col()
                                    .gap(px(self.tokens.spacing.one))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_wrap()
                                            .items_center()
                                            .gap(px(self.tokens.spacing.two))
                                            .child(
                                                div()
                                                    .min_w(px(0.0))
                                                    .truncate()
                                                    .text_size(px(self.tokens.metrics.ui_text_sm))
                                                    .font_weight(gpui::FontWeight::MEDIUM)
                                                    .text_color(rgb(theme.text))
                                                    .child(plugin.manifest.name.clone()),
                                            )
                                            .child(
                                                div()
                                                    .flex_none()
                                                    .text_size(px(self.tokens.metrics.ui_text_xs))
                                                    .text_color(rgb(theme.text_muted))
                                                    .child(format!("v{}", plugin.manifest.version)),
                                            )
                                            .child(
                                                div()
                                                    .flex_none()
                                                    .text_size(px(self.tokens.metrics.ui_text_xs))
                                                    .text_color(
                                                        oxideterm_gpui_ui::status_pill_colors(
                                                            &self.tokens,
                                                            state_tone,
                                                            false,
                                                        )
                                                        .text,
                                                    )
                                                    .child(state_label),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .min_w(px(0.0))
                                            .when(!is_expanded, |description| {
                                                description.line_clamp(2)
                                            })
                                            .text_size(px(self.tokens.metrics.ui_text_xs))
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
                                                .text_size(px(self.tokens.metrics.ui_text_xs))
                                                .text_color(rgb(theme.text_muted))
                                                .child(self.i18n.t("plugin.background_pack_hint")),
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
                            .gap(px(self.tokens.spacing.two))
                            .when_some(install_activity, |actions, activity| {
                                actions.child(activity)
                            })
                            .child(self.workspace_tooltip_icon_button(
                                if is_expanded {
                                    LucideIcon::ChevronDown
                                } else {
                                    LucideIcon::ChevronRight
                                },
                                self.tokens.metrics.ui_menu_icon_size,
                                rgb(theme.text_muted),
                                oxideterm_gpui_ui::IconButtonOptions::compact(
                                    PLUGIN_MANAGER_ROW_ACTION_SIZE,
                                ),
                                self.i18n.t(if is_expanded {
                                    "plugin.hide_details"
                                } else {
                                    "plugin.show_details"
                                }),
                                "plugin-installed-details",
                                false,
                                cx.listener(move |this, _event, _window, cx| {
                                    this.update_plugin_manager_state(cx, |manager| {
                                        if !manager
                                            .expanded_plugin_ids
                                            .insert(expand_plugin_id.clone())
                                        {
                                            manager.expanded_plugin_ids.remove(&expand_plugin_id);
                                        }
                                    });
                                    cx.stop_propagation();
                                    cx.notify();
                                }),
                                cx.entity(),
                            ))
                            .when(!is_background_pack && (is_error || is_active), |right| {
                                right.child(self.render_native_plugin_row_icon_button(
                                    LucideIcon::RefreshCw,
                                    theme.text_muted,
                                    (!locked).then_some(cx.listener(
                                        move |this, _event, _window, cx| {
                                            let registry =
                                                plugin_host::NativePluginRegistry::discover(
                                                    this.settings_store.path(),
                                                );
                                            this.plugin_entity.update(cx, |plugins, _cx| {
                                                plugins.replace_registry(registry, _cx);
                                            });
                                            this.bootstrap_native_plugin_runtime(cx);
                                            let success_template =
                                                this.i18n.t("plugin.reload_success");
                                            this.update_plugin_manager_state(cx, |manager| {
                                                manager.operation_status =
                                                    NativePluginManagerOperationStatus::Success(
                                                        success_template.replace(
                                                            "{{name}}",
                                                            &reload_plugin_name,
                                                        ),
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
                                                    plugins.registry_mut().record_manager_error(
                                                        plugin_id.clone(),
                                                        error,
                                                    );
                                                });
                                            } else {
                                                if !next_enabled
                                                    && plugin_id == "com.oxideterm.terminal.et"
                                                {
                                                    this.et_plugin_sessions.stop();
                                                }
                                                this.bootstrap_native_plugin_runtime(cx);
                                                let success_key = if next_enabled {
                                                    "plugin.enable_success"
                                                } else {
                                                    "plugin.disable_success"
                                                };
                                                let message = this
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
                                (!locked).then_some(cx.listener(
                                    move |this, _event, _window, cx| {
                                        // Tauri's row deletes through the plugin API and leaves
                                        // storage cleanup to the manager flow. Native mirrors the
                                        // file removal path while preserving settings for now.
                                        if this
                                            .plugin_entity
                                            .read(cx)
                                            .plugin_change_in_flight(&uninstall_plugin_id)
                                        {
                                            return;
                                        }
                                        this.stop_acp_plugin(Some(&uninstall_plugin_id), cx);
                                        let _ = this.plugin_entity.update(cx, |plugins, cx| {
                                            let result = plugins.set_plugin_enabled(
                                                &uninstall_plugin_id,
                                                false,
                                                cx,
                                            );
                                            if result.is_ok() {
                                                plugins.begin_remote_desktop_removal(
                                                    &uninstall_plugin_id,
                                                );
                                            }
                                            result
                                        });
                                        let mut workers =
                                            this.remote_desktop.update(cx, |desktops, cx| {
                                                desktops
                                                    .stop_plugins(Some(&uninstall_plugin_id), cx)
                                            });
                                        if uninstall_plugin_id == "com.oxideterm.terminal.mosh" {
                                            workers.push(this.mosh_plugin_sessions.stop());
                                        }
                                        if uninstall_plugin_id == "com.oxideterm.terminal.et" {
                                            workers.push(this.et_plugin_sessions.stop());
                                        }
                                        if let Some(worker) =
                                            this.plugin_entity.update(cx, |plugins, _| {
                                                plugins
                                                    .retire_security_key(Some(&uninstall_plugin_id))
                                            })
                                        {
                                            workers.push(worker);
                                        }
                                        let uninstall_plugin_id = uninstall_plugin_id.clone();
                                        let receiver =
                                            this.plugin_entity.update(cx, |plugins, cx| {
                                                plugins.start_plugin_uninstall(
                                                    uninstall_plugin_id.clone(),
                                                    false,
                                                    workers,
                                                    cx,
                                                )
                                            });
                                        cx.spawn(async move |workspace, cx| {
                                            let result = receiver.await;
                                            let _ = workspace.update(cx, |this, cx| {
                                                if let Ok(Err(error)) = result {
                                                    this.plugin_entity.update(
                                                        cx,
                                                        |plugins, _cx| {
                                                            plugins
                                                                .registry_mut()
                                                                .record_manager_error(
                                                                    uninstall_plugin_id,
                                                                    error,
                                                                )
                                                        },
                                                    );
                                                }
                                                this.bootstrap_native_plugin_runtime(cx);
                                                this.process_native_plugin_install_queue(cx);
                                                cx.notify();
                                            });
                                        })
                                        .detach();
                                        cx.stop_propagation();
                                        cx.notify();
                                    },
                                )),
                            )),
                    ),
            );
        if let Some(error_message) = error_message {
            let copy_error_message = error_message.clone();
            row = row.child(
                div()
                    .ml(px(
                        self.tokens.metrics.ui_menu_icon_size + self.tokens.spacing.three
                    ))
                    .rounded(px(self.tokens.radii.md))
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
                    .text_size(px(self.tokens.metrics.ui_text_xs))
                    .line_height(px(18.0))
                    .text_color(rgb(theme.error))
                    .child(Self::render_lucide_icon(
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
                            let message = this.i18n.t("plugin.error_copied");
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
                |id| {
                    self.settings_views
                        .acp_plugin_settings(id, cx)
                        .into_any_element()
                },
            ));
        }
        row.into_any_element()
    }
}
