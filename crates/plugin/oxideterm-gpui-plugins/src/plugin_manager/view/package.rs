// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;

impl ManagerPanel {
    pub(super) fn render_native_plugin_package_manager(
        &self,
        has_background: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.frame.tokens.ui;
        let (busy, install_url_empty, pending_plugin_id, available_updates) = {
            let manager = self.plugin_manager_state(cx);
            (
                manager.install_pending(None),
                manager.install_url_draft.trim().is_empty(),
                manager
                    .pending_overwrite
                    .as_ref()
                    .map(|pending| pending.plugin_id.clone()),
                manager.available_updates.clone(),
            )
        };
        self.manager_style()
            .native_plugin_card_surface(has_background)
            .flex()
            .flex_col()
            .gap(px(14.0))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .text_size(px(self.frame.tokens.metrics.ui_text_sm))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(rgb(theme.text))
                            .child(self.frame.i18n.t("plugin.url_install_title")),
                    )
                    .child(
                        div()
                            .text_size(px(self.frame.tokens.metrics.ui_text_xs))
                            .line_height(px(18.0))
                            .text_color(rgb(theme.text_muted))
                            .child(self.frame.i18n.t("plugin.url_install_desc")),
                    )
                    .child(
                        div()
                            .text_size(px(PLUGIN_MANAGER_HINT_TEXT_SIZE))
                            .line_height(px(18.0))
                            .text_color(rgb(theme.text_muted))
                            .child(self.frame.i18n.t("plugin.url_version_hint")),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .min_w(px(0.0))
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.0))
                    // The wrapping basis belongs to this horizontal form, not the shared input.
                    .child(
                        self.render_native_plugin_manager_icon_input(
                            LucideIcon::Download,
                            SettingsInput::NativePluginInstallUrl,
                            self.frame.i18n.t("plugin.url_placeholder"),
                            cx,
                        )
                        .flex_1()
                        .flex_basis(px(PLUGIN_MANAGER_INLINE_INPUT_BASIS)),
                    )
                    .child(
                        div().ml_auto().flex_none().child(
                            {
                                let view = self.manager_view(cx);
                                view.render_native_plugin_install_activity(None)
                            }
                            .unwrap_or_else(|| {
                                self.manager_style().render_native_plugin_manager_button(
                                    LucideIcon::Download,
                                    self.frame.i18n.t("plugin.install"),
                                    busy || install_url_empty,
                                    cx.listener(|this, _event, _window, cx| {
                                        let (download_url, checksum) = this
                                            .update_plugin_manager_state(cx, |manager| {
                                                let download_url = Zeroizing::new(std::mem::take(
                                                    &mut manager.install_url_draft,
                                                ));
                                                let checksum = normalized_optional_string(
                                                    &manager.install_checksum_draft,
                                                );
                                                manager.install_checksum_draft.clear();
                                                (download_url, checksum)
                                            });
                                        this.start_native_plugin_package_install(
                                            None,
                                            download_url,
                                            checksum,
                                            false,
                                            cx,
                                        );
                                    }),
                                )
                            }),
                        ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_size(px(PLUGIN_MANAGER_HINT_TEXT_SIZE))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(rgb(theme.text_muted))
                            .child(self.frame.i18n.t("plugin.url_checksum_label")),
                    )
                    .child(self.render_native_plugin_manager_labeled_input(
                        String::new(),
                        SettingsInput::NativePluginInstallChecksum,
                        self.frame.i18n.t("plugin.url_checksum_placeholder"),
                        cx,
                    ))
                    .child(
                        div()
                            .text_size(px(PLUGIN_MANAGER_HINT_TEXT_SIZE))
                            .line_height(px(18.0))
                            .text_color(rgb(theme.text_muted))
                            .child(self.frame.i18n.t("plugin.url_checksum_hint")),
                    ),
            )
            .when_some(pending_plugin_id, |panel, pending_plugin_id| {
                panel.child(
                    div()
                        .w_full()
                        .rounded(px(self.frame.tokens.radii.md))
                        .border_1()
                        .border_color(rgb(theme.warning))
                        .bg(rgb(theme.bg_card))
                        .p(px(10.0))
                        .child(action_slot_row(
                            &self.frame.tokens,
                            ActionSlotRowOptions::new().gap(10.0).trailing_gap(8.0),
                            None,
                            div()
                                .text_size(px(self.frame.tokens.metrics.ui_text_xs))
                                .line_height(px(18.0))
                                .text_color(rgb(theme.warning))
                                .child(
                                    self.frame
                                        .i18n
                                        .t("plugin.url_conflict_desc")
                                        .replace("{{pluginId}}", &pending_plugin_id),
                                )
                                .into_any_element(),
                            vec![
                                self.manager_style()
                                    .render_native_plugin_manager_text_button(
                                        self.frame.i18n.t("common.actions.cancel"),
                                        false,
                                        cx.listener(|this, _event, _window, cx| {
                                            this.update_plugin_manager_state(cx, |manager| {
                                                manager.pending_overwrite = None;
                                                manager.operation_status =
                                                    NativePluginManagerOperationStatus::Idle;
                                            });
                                            this.host.dispatch(ManagerRequest::ProcessQueue, cx);
                                            cx.notify();
                                        }),
                                    ),
                                self.manager_style()
                                    .render_native_plugin_manager_text_button(
                                        self.frame.i18n.t("plugin.url_conflict_confirm"),
                                        self.plugin_entity.read(cx).manager_operation_in_flight(),
                                        cx.listener(|this, _event, _window, cx| {
                                            let pending = this
                                                .update_plugin_manager_state(cx, |manager| {
                                                    manager.pending_overwrite.take()
                                                });
                                            let Some(pending) = pending else {
                                                return;
                                            };
                                            this.start_native_plugin_package_install(
                                                pending.expected_id,
                                                pending.download_url,
                                                pending.checksum,
                                                true,
                                                cx,
                                            );
                                        }),
                                    ),
                            ],
                        )),
                )
            })
            .child(self.render_native_plugin_registry_fetch_row(cx))
            .when(!available_updates.is_empty(), |panel| {
                let view = self.manager_view(cx);
                panel.child(
                    div().w_full().flex().flex_col().gap(px(8.0)).children(
                        available_updates
                            .iter()
                            .map(|entry| view.render_native_plugin_update_row(entry)),
                    ),
                )
            })
            .into_any_element()
    }

    fn render_native_plugin_registry_fetch_row(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = self.frame.tokens.ui;
        let manager = self.plugin_manager_state(cx);
        let busy = matches!(
            manager.operation_status,
            NativePluginManagerOperationStatus::Busy(_)
        );
        let registry_url_empty = manager.registry_url_draft.trim().is_empty();
        div()
            .w_full()
            .min_w(px(0.0))
            .pt(px(8.0))
            .border_t_1()
            .border_color(plugin_manager_theme_alpha(
                theme.border,
                PLUGIN_MANAGER_TW_ALPHA_40,
            ))
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(12.0))
            .child(
                self.render_native_plugin_manager_icon_input(
                    LucideIcon::Search,
                    SettingsInput::NativePluginRegistryUrl,
                    "https://example.com/registry.json".to_string(),
                    cx,
                )
                .flex_1()
                .flex_basis(px(PLUGIN_MANAGER_INLINE_INPUT_BASIS)),
            )
            .child(div().ml_auto().flex_none().child(
                self.manager_style().render_native_plugin_manager_button(
                    LucideIcon::RefreshCw,
                    self.frame.i18n.t("plugin.refresh"),
                    busy || registry_url_empty,
                    cx.listener(|this, _event, _window, cx| {
                        this.start_native_plugin_update_check(cx);
                    }),
                ),
            ))
            .into_any_element()
    }

    pub(super) fn render_native_plugin_action_button(
        &self,
        icon: LucideIcon,
        label: String,
        disabled: bool,
        listener: impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> Div {
        self.plugin_page().action(icon, label, disabled, listener)
    }

    pub(super) fn render_native_plugin_row_icon_button(
        &self,
        icon: LucideIcon,
        color: u32,
        listener: Option<impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static>,
    ) -> AnyElement {
        let theme = self.frame.tokens.ui;
        let button = div()
            .size(px(PLUGIN_MANAGER_ROW_ACTION_SIZE))
            .rounded(px(self.frame.tokens.radii.md))
            .flex()
            .items_center()
            .justify_center()
            .text_color(rgb(color))
            .cursor(if listener.is_some() {
                CursorStyle::PointingHand
            } else {
                CursorStyle::Arrow
            })
            .when(listener.is_none(), |button| button.opacity(0.45))
            .hover(move |button| button.bg(rgb(theme.bg_hover)))
            .child(ManagerStyle::render_lucide_icon(
                icon,
                PLUGIN_MANAGER_ACTION_ICON_SIZE,
                rgb(color),
            ));
        if let Some(listener) = listener {
            button
                .on_mouse_down(MouseButton::Left, listener)
                .into_any_element()
        } else {
            button.into_any_element()
        }
    }

    fn render_native_plugin_manager_labeled_input(
        &self,
        label: String,
        input: SettingsInput,
        placeholder: String,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.frame.tokens.ui;
        div()
            .flex()
            .flex_col()
            .gap(px(5.0))
            .min_w(px(0.0))
            .when(!label.is_empty(), |field| {
                field.child(
                    div()
                        .text_size(px(self.frame.tokens.metrics.ui_text_xs))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(rgb(theme.text_muted))
                        .child(label),
                )
            })
            .child(self.render_native_plugin_manager_text_input(input, placeholder, None, cx))
            .into_any_element()
    }

    pub(super) fn render_native_plugin_manager_icon_input(
        &self,
        icon: LucideIcon,
        input: SettingsInput,
        placeholder: String,
        cx: &mut Context<Self>,
    ) -> Div {
        self.plugin_page().icon_input(icon, |padding| {
            self.render_native_plugin_manager_text_input(input, placeholder, Some(padding), cx)
        })
    }

    fn render_native_plugin_manager_text_input(
        &self,
        input: SettingsInput,
        placeholder: String,
        leading_padding: Option<f32>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.host.control(
            ManagerControl::Text(input, placeholder, leading_padding),
            cx,
        )
    }
    pub(super) fn start_native_plugin_package_install(
        &mut self,
        expected_id: Option<String>,
        download_url: Zeroizing<String>,
        checksum: Option<String>,
        overwrite: bool,
        cx: &mut Context<Self>,
    ) {
        if self.host.offline(cx) {
            let message = self
                .frame
                .i18n
                .t("settings_view.general.offline_mode_blocked");
            self.update_plugin_manager_state(cx, |manager| {
                manager.operation_status = NativePluginManagerOperationStatus::Error(message);
            });
            cx.notify();
            return;
        }
        if download_url.trim().is_empty() {
            let message = self.frame.i18n.t("plugin.url_invalid");
            self.update_plugin_manager_state(cx, |manager| {
                manager.operation_status = NativePluginManagerOperationStatus::Error(message);
            });
            cx.notify();
            return;
        }
        self.update_plugin_manager_state(cx, |manager| {
            manager.enqueue_install(NativePluginInstallRequest {
                expected_id,
                download_url,
                checksum,
                overwrite,
            });
        });
        self.host.dispatch(ManagerRequest::ProcessQueue, cx);
        cx.notify();
    }

    pub(super) fn start_native_plugin_update_check(&mut self, cx: &mut Context<Self>) {
        if self.host.offline(cx) {
            let message = self
                .frame
                .i18n
                .t("settings_view.general.offline_mode_blocked");
            self.update_plugin_manager_state(cx, |manager| {
                manager.operation_status = NativePluginManagerOperationStatus::Error(message);
            });
            cx.notify();
            return;
        }
        let registry_url = self.update_plugin_manager_state(cx, |manager| {
            Zeroizing::new(std::mem::take(&mut manager.registry_url_draft))
        });
        if registry_url.trim().is_empty() {
            let message = self.frame.i18n.t("plugin.registry_error");
            self.update_plugin_manager_state(cx, |manager| {
                manager.operation_status = NativePluginManagerOperationStatus::Error(message);
            });
            cx.notify();
            return;
        }
        if self.plugin_entity.read(cx).manager_operation_in_flight() {
            let message = self.frame.i18n.t("plugin.loading_registry");
            self.update_plugin_manager_state(cx, |manager| {
                manager.operation_status = NativePluginManagerOperationStatus::Busy(message);
            });
            cx.notify();
            return;
        }

        let installed = self
            .plugin_entity
            .read(cx)
            .registry()
            .plugins()
            .iter()
            .map(|plugin| plugin_host::NativePluginInstalledInfo {
                id: plugin.manifest.id.clone(),
                version: plugin.manifest.version.clone(),
            })
            .collect::<Vec<_>>();
        let message = self.frame.i18n.t("plugin.loading_registry");
        self.update_plugin_manager_state(cx, |manager| {
            manager.operation_status = NativePluginManagerOperationStatus::Busy(message);
        });
        let started = self.plugin_entity.update(cx, |plugins, _cx| {
            plugins.start_update_check(registry_url, installed)
        });
        debug_assert!(started, "manager operation gate changed before start");
    }
}
