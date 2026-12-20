// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;

impl WorkspaceApp {
    pub(super) fn render_native_plugin_package_manager(
        &self,
        has_background: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.tokens.ui;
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
                            .text_size(px(self.tokens.metrics.ui_text_sm))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(rgb(theme.text))
                            .child(self.i18n.t("plugin.url_install_title")),
                    )
                    .child(
                        div()
                            .text_size(px(self.tokens.metrics.ui_text_xs))
                            .line_height(px(18.0))
                            .text_color(rgb(theme.text_muted))
                            .child(self.i18n.t("plugin.url_install_desc")),
                    )
                    .child(
                        div()
                            .text_size(px(PLUGIN_MANAGER_HINT_TEXT_SIZE))
                            .line_height(px(18.0))
                            .text_color(rgb(theme.text_muted))
                            .child(self.i18n.t("plugin.url_version_hint")),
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
                            self.i18n.t("plugin.url_placeholder"),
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
                                    self.i18n.t("plugin.install"),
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
                            .child(self.i18n.t("plugin.url_checksum_label")),
                    )
                    .child(self.render_native_plugin_manager_labeled_input(
                        String::new(),
                        SettingsInput::NativePluginInstallChecksum,
                        self.i18n.t("plugin.url_checksum_placeholder"),
                        cx,
                    ))
                    .child(
                        div()
                            .text_size(px(PLUGIN_MANAGER_HINT_TEXT_SIZE))
                            .line_height(px(18.0))
                            .text_color(rgb(theme.text_muted))
                            .child(self.i18n.t("plugin.url_checksum_hint")),
                    ),
            )
            .when_some(pending_plugin_id, |panel, pending_plugin_id| {
                panel.child(
                    div()
                        .w_full()
                        .rounded(px(self.tokens.radii.md))
                        .border_1()
                        .border_color(rgb(theme.warning))
                        .bg(rgb(theme.bg_card))
                        .p(px(10.0))
                        .child(action_slot_row(
                            &self.tokens,
                            ActionSlotRowOptions::new().gap(10.0).trailing_gap(8.0),
                            None,
                            div()
                                .text_size(px(self.tokens.metrics.ui_text_xs))
                                .line_height(px(18.0))
                                .text_color(rgb(theme.warning))
                                .child(
                                    self.i18n
                                        .t("plugin.url_conflict_desc")
                                        .replace("{{pluginId}}", &pending_plugin_id),
                                )
                                .into_any_element(),
                            vec![
                                self.manager_style()
                                    .render_native_plugin_manager_text_button(
                                        self.i18n.t("common.actions.cancel"),
                                        false,
                                        cx.listener(|this, _event, _window, cx| {
                                            this.update_plugin_manager_state(cx, |manager| {
                                                manager.pending_overwrite = None;
                                                manager.operation_status =
                                                    NativePluginManagerOperationStatus::Idle;
                                            });
                                            this.process_native_plugin_install_queue(cx);
                                            cx.notify();
                                        }),
                                    ),
                                self.manager_style()
                                    .render_native_plugin_manager_text_button(
                                        self.i18n.t("plugin.url_conflict_confirm"),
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
        let theme = self.tokens.ui;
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
                    self.i18n.t("plugin.refresh"),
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
        let theme = self.tokens.ui;
        let button = div()
            .size(px(PLUGIN_MANAGER_ROW_ACTION_SIZE))
            .rounded(px(self.tokens.radii.md))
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
            .child(Self::render_lucide_icon(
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
        let theme = self.tokens.ui;
        div()
            .flex()
            .flex_col()
            .gap(px(5.0))
            .min_w(px(0.0))
            .when(!label.is_empty(), |field| {
                field.child(
                    div()
                        .text_size(px(self.tokens.metrics.ui_text_xs))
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
