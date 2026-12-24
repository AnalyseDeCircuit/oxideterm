// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;

impl AiProviderSettingsView {
    pub(super) fn headers_height(&self, index: usize) -> f32 {
        let count = self
            .provider(index)
            .map_or(0, |provider| provider.headers.len());
        // Header label + existing rows + add row + hint.
        28.0 + count as f32 * 42.0 + 40.0 + 24.0
    }

    pub(super) fn headers_fields(
        &self,
        index: usize,
        provider: &AiProviderView,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let key_input = SettingsInput::AiProviderNewHeaderKey(index);
        let value_input = SettingsInput::AiProviderNewHeaderValue(index);
        let (pending_key, pending_value) = (self.bindings.controls)(cx).map_or_else(
            || (String::new(), String::new()),
            |controls| {
                (
                    controls
                        .ime
                        .frame(key_input, "", cx)
                        .value
                        .trim()
                        .to_owned(),
                    controls
                        .ime
                        .frame(value_input, "", cx)
                        .value
                        .trim()
                        .to_owned(),
                )
            },
        );
        let can_add = oxideterm_ai::is_valid_provider_header(&pending_key, &pending_value);
        let provider_id = provider.id.clone();

        let mut section = div()
            .w_full()
            .min_w_0()
            .px(px(16.0))
            .pb(px(12.0))
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(
                div()
                    .text_size(px(self.tokens.metrics.ui_text_xs))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(rgb(self.tokens.ui.text_secondary))
                    .child(self.i18n.t("settings_view.mcp.extra_headers")),
            );

        for (header_name, _) in provider.headers.iter() {
            let remove_id = provider.id.clone();
            let remove_name = header_name.clone();
            section = section.child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .px(px(10.0))
                    .py(px(4.0))
                    .rounded(px(self.tokens.radii.md))
                    .border_1()
                    .border_color(rgba((self.tokens.ui.border << 8) | 0x66))
                    .bg(rgba((self.tokens.ui.bg_panel << 8) | 0x26))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(self.tokens.metrics.ui_text_xs))
                            .text_color(rgb(self.tokens.ui.text))
                            .child(header_name.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(self.tokens.metrics.ui_text_xs))
                            .text_color(rgb(self.tokens.ui.text_muted))
                            .child("••••••••"),
                    )
                    .child(self.workspace_toolbar_action_button(
                        self.i18n.t("settings_view.ai.remove"),
                        None,
                        ToolbarButtonOptions::compact_text(
                            ButtonVariant::Ghost,
                            ButtonRadius::Md,
                            24.0,
                            8.0,
                            self.tokens.metrics.ui_text_xs,
                        ),
                        cx.listener(move |this, _event, _window, cx| {
                            let id = remove_id.clone();
                            let name = remove_name.clone();
                            this.edit_settings(
                                move |settings| {
                                    oxideterm_ai::remove_provider_header(
                                        &mut settings.ai.providers,
                                        index,
                                        &id,
                                        &name,
                                    );
                                },
                                cx,
                            );
                            cx.stop_propagation();
                        }),
                    )),
            );
        }

        let mut add_options = ToolbarButtonOptions::compact_text(
            ButtonVariant::Outline,
            ButtonRadius::Md,
            32.0,
            10.0,
            self.tokens.metrics.ui_text_xs,
        );
        add_options.button.disabled = !can_add;

        section = section
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(div().flex_1().min_w_0().child(self.field(
                        key_input,
                        "",
                        self.i18n.t("settings_view.mcp.header_key_placeholder"),
                        false,
                        cx,
                    )))
                    .child(div().flex_1().min_w_0().child(self.field(
                        value_input,
                        "",
                        self.i18n.t("settings_view.mcp.header_value_placeholder"),
                        true,
                        cx,
                    )))
                    .child(self.workspace_toolbar_action_button(
                        self.i18n.t("settings_view.mcp.add_header"),
                        None,
                        add_options,
                        cx.listener(move |this, _event, _window, cx| {
                            let Some(controls) = (this.bindings.controls)(cx) else {
                                return;
                            };
                            let name = controls
                                .ime
                                .frame(key_input, "", cx)
                                .value
                                .trim()
                                .to_owned();
                            let value = controls
                                .ime
                                .frame(value_input, "", cx)
                                .value
                                .trim()
                                .to_owned();
                            let id = provider_id.clone();
                            if !oxideterm_ai::is_valid_provider_header(&name, &value)
                                || this.provider(index).is_none_or(|p| p.id != id)
                            {
                                return;
                            }
                            this.edit_settings(
                                move |settings| {
                                    oxideterm_ai::set_provider_header(
                                        &mut settings.ai.providers,
                                        index,
                                        &id,
                                        &name,
                                        &value,
                                    );
                                },
                                cx,
                            );
                            (this.bindings.request)(AiProviderRequest::ClearHeaderDraft(index), cx);
                            cx.stop_propagation();
                        }),
                    )),
            )
            .child(
                div()
                    .text_size(px(self.tokens.metrics.ui_text_xs))
                    .text_color(rgb(self.tokens.ui.text_muted))
                    .child(self.i18n.t("settings_view.ai.custom_headers_hint")),
            );

        section.into_any_element()
    }
}
